use crate::{model::{Proxy, Scheme}, proxy::{Gateway, Route}};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{net::{Ipv4Addr, SocketAddr}, path::PathBuf, process::Stdio, sync::Arc, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader}, process::Command, sync::oneshot, task::JoinHandle, time::timeout};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol { Vless, Hysteria2 }

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transport { #[default] Standard, XhttpReality }

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Endpoint {
    pub name: String,
    pub protocol: Protocol,
    #[serde(default)]
    pub transport: Transport,
    pub host: String,
    pub port: u16,
    pub server_name: Option<String>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelRecord {
    #[serde(flatten)]
    pub endpoint: Endpoint,
    pub credential: Uuid,
    pub persisted: bool,
}

fn valid_host(value: &str) -> bool {
    value.parse::<std::net::IpAddr>().is_ok() || (value.len() <= 253 && value.split('.').all(|label|
        !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-')
        && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')))
}

impl Endpoint {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.transport == Transport::Standard || self.protocol == Protocol::Vless, "XHTTP/REALITY требует VLESS");
        ensure!(!self.name.trim().is_empty() && self.name.len() <= 200, "Укажите название туннеля");
        ensure!(valid_host(&self.host) && self.port > 0, "Некорректный адрес сервера туннеля");
        ensure!(self.server_name.as_deref().is_none_or(valid_host), "Некорректное имя сервера TLS");
        Ok(())
    }

    pub fn same_server(&self, other: &Self) -> bool {
        self.protocol == other.protocol && self.transport == other.transport && self.host == other.host && self.port == other.port && self.server_name == other.server_name
    }

    pub fn validate_secret(&self, secret: &str) -> Result<()> {
        if self.transport == Transport::XhttpReality {
            ensure!(secret.len() <= 8192 && !secret.chars().any(|c| c.is_control() || c.is_whitespace()), "Некорректная ссылка VLESS");
            let link = url::Url::parse(secret).map_err(|_| anyhow::anyhow!("Некорректная ссылка VLESS"))?;
            let params: std::collections::BTreeMap<_, _> = link.query_pairs().collect();
            ensure!(params.len() == link.query_pairs().count() && link.scheme() == "vless" && link.password().is_none()
                && matches!(link.path(), "" | "/") && !params.values().any(|text| text.chars().any(char::is_control))
                && Uuid::parse_str(link.username()).is_ok() && link.host_str().map(|h| h.trim_matches(['[',']'])) == Some(self.host.as_str())
                && link.port().unwrap_or(443) == self.port && params.get("security").is_some_and(|s| s == "reality")
                && params.get("type").is_some_and(|s| s == "xhttp")
                && params.get("sni").map(|s| s.as_ref()) == self.server_name.as_deref(),
                "Ссылка не соответствует полям XHTTP/REALITY");
            self.xray_outbound(&link)?;
            return Ok(());
        }
        ensure!(!secret.is_empty() && secret.len() <= 2048 && !secret.chars().any(char::is_control), "Некорректный секрет туннеля");
        if self.protocol == Protocol::Vless {
            ensure!(Uuid::parse_str(secret).is_ok(), "Для VLESS требуется UUID");
        }
        Ok(())
    }

    fn xray_outbound(&self, link: &url::Url) -> Result<Value> {
        let params: std::collections::BTreeMap<_, _> = link.query_pairs().collect();
        ensure!(params.keys().all(|k| matches!(k.as_ref(), "type" | "encryption" | "security" | "sni" | "fp" | "host"
            | "path" | "mode" | "pbk" | "sid" | "spx" | "extra" | "x_padding_bytes" | "support-x25519mlkem768")),
            "В ссылке XHTTP присутствует неизвестный параметр");
        let get = |key| params.get(key).map(|v| v.as_ref());
        ensure!(matches!(get("encryption"), None | Some("none")) && matches!(get("support-x25519mlkem768"), None | Some("true")),
            "Параметры шифрования не поддерживаются");
        let pbk = get("pbk").context("В ссылке REALITY отсутствует pbk")?;
        use base64::Engine;
        ensure!(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(pbk).is_ok_and(|bytes| bytes.len() == 32), "Некорректный публичный ключ REALITY");
        let sid = get("sid").unwrap_or("");
        ensure!(sid.len() <= 16 && sid.len() % 2 == 0 && sid.bytes().all(|b| b.is_ascii_hexdigit()), "Некорректный short ID REALITY");
        let extra: serde_json::Map<String, Value> = serde_json::from_str(get("extra").unwrap_or("{}")).context("Некорректный JSON параметра extra")?;
        ensure!(extra.keys().all(|key| matches!(key.as_str(),"mode" | "xPaddingBytes")) && extra.values().all(Value::is_string),
            "Параметры extra не поддерживаются");
        let consistent = |top: Option<&str>, key: &str| -> Result<Option<String>> {
            let other = extra.get(key).and_then(Value::as_str);
            ensure!(!matches!((top,other),(Some(a),Some(b)) if a!=b), "Противоречащие друг другу параметры XHTTP");
            Ok(top.or(other).map(str::to_owned))
        };
        let mode = consistent(get("mode"), "mode")?.unwrap_or_else(|| "auto".into());
        ensure!(matches!(mode.as_str(), "auto" | "stream-up" | "stream-one" | "packet-up"), "Некорректный режим XHTTP");
        let mut xhttp = json!({"mode":mode, "host":get("host").unwrap_or(""), "path":get("path").unwrap_or("/")});
        if let Some(padding) = consistent(get("x_padding_bytes"), "xPaddingBytes")? {
            let (low, high) = padding.split_once('-').unwrap_or((&padding, &padding));
            ensure!(matches!((low.parse::<u16>(), high.parse::<u16>()), (Ok(a), Ok(b)) if a > 0 && a <= b), "Некорректный диапазон xPaddingBytes");
            xhttp["xPaddingBytes"] = json!(padding);
        }
        Ok(json!({"protocol":"vless", "settings":{"vnext":[{"address":self.host,"port":self.port,
            "users":[{"id":link.username(),"encryption":"none"}]}]},
            "streamSettings":{"network":"xhttp","security":"reality","xhttpSettings":xhttp,
            "realitySettings":{"serverName":self.server_name.as_deref().unwrap_or(&self.host),"password":pbk, "shortId":sid,
            "fingerprint":get("fp").unwrap_or("chrome"), "spiderX":get("spx").unwrap_or("/")}}}))
    }

    fn config(&self, secret: &str, user: &str, password: &str, ca: Option<PathBuf>) -> Result<Value> {
        let mut tls = json!({"enabled":true, "server_name":self.server_name.as_ref().unwrap_or(&self.host)});
        if let Some(path) = ca {
            ensure!(path.is_absolute() && path.is_file(), "HUTR_TUNNEL_CA_FILE должен указывать на файл PEM по абсолютному пути");
            tls["certificate_path"] = json!(path);
        }
        let mut upstream = json!({"type":self.protocol, "tag":"profile-egress", "server":self.host,"server_port":self.port,"tls":tls});
        match self.protocol {
            Protocol::Vless => upstream["uuid"] = json!(secret),
            Protocol::Hysteria2 => upstream["password"] = json!(secret),
        }
        let mut config = json!({"log":{"level":"info","output":"stderr"},
            "inbounds":[{"type":"socks","tag":"profile-entry","listen":"127.0.0.1","listen_port":0,
                         "users":[{"username":user,"password":password}]}],
            "outbounds":[upstream], "route":{"final":"profile-egress"}});
        if self.host.parse::<std::net::IpAddr>().is_err() {
            config["dns"] = json!({"servers":[{"type":"local","tag":"bootstrap"}]});
            config["outbounds"][0]["domain_resolver"] = json!("bootstrap");
        }
        Ok(config)
    }
}

pub struct RunningTunnel {
    stop: tokio::sync::Mutex<Option<oneshot::Sender<()>>>,
    task: tokio::sync::Mutex<Option<JoinHandle<()>>>,
}

#[cfg(windows)]
fn lifetime_job(child: &tokio::process::Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject,
        JobObjectExtendedLimitInformation, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() { return Err(std::io::Error::last_os_error().into()); }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let ok = unsafe { SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation,
        (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), std::mem::size_of_val(&limits) as u32) };
    if ok == 0 { return Err(std::io::Error::last_os_error().into()); }
    let process = child.raw_handle().context("Нет дескриптора процесса sing-box")?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(job)
}

impl RunningTunnel {
    pub async fn start(id: Uuid, endpoint: &Endpoint, secret: &str, bundled: Option<PathBuf>) -> Result<(Self, Arc<Gateway>)> {
        let xray = endpoint.transport == Transport::XhttpReality;
        let (client, variable) = if xray { ("xray", "HUTR_XRAY") } else { ("sing-box", "HUTR_SING_BOX") };
        let binary = match std::env::var_os(variable) {
            Some(path) => PathBuf::from(path),
            None if !xray && bundled.is_some() => bundled.unwrap(),
            None => std::env::current_exe()?.with_file_name(format!("{client}{}", std::env::consts::EXE_SUFFIX)),
        };
        ensure!(binary.is_absolute() && binary.is_file(), "Поместите {client} рядом с Hutr или задайте абсолютный путь в {variable}");
        let user = Uuid::new_v4().simple().to_string();
        let password = Uuid::new_v4().simple().to_string();
        let config = if xray {
            endpoint.validate_secret(secret)?;
            let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
            let outbound = endpoint.xray_outbound(&url::Url::parse(secret)?)?;
            json!({"log":{"loglevel":"info","access":"none"}, "inbounds":[{"listen":"127.0.0.1","port":port,"protocol":"socks",
                "settings":{"auth":"password","accounts":[{"user":user,"pass":password}],"udp":false}}],"outbounds":[outbound]})
        } else {
            endpoint.config(secret, &user, &password, std::env::var_os("HUTR_TUNNEL_CA_FILE").map(PathBuf::from))?
        };
        let mut command = Command::new(binary);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        #[cfg(target_os = "linux")]
        unsafe {
            let parent = std::process::id();
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 { return Err(std::io::Error::last_os_error()); }
                if libc::getppid() as u32 != parent { return Err(std::io::Error::from_raw_os_error(libc::ESRCH)); }
                Ok(())
            });
        }
        if xray {
            command.args(["run", "-format", "json", "-c", "stdin:"]).stdout(Stdio::piped()).stderr(Stdio::null());
        } else {
            command.args(["run", "-c", "stdin"]).stdout(Stdio::null()).stderr(Stdio::piped());
        }
        let mut child = command.stdin(Stdio::piped()).kill_on_drop(true).spawn().with_context(|| format!("Не удалось запустить {client}"))?;
        #[cfg(windows)]
        let job = lifetime_job(&child).context("Не удалось связать время жизни туннеля с Hutr")?;
        let mut input = child.stdin.take().context("Нет входного канала клиента")?;
        input.write_all(&serde_json::to_vec(&config)?).await?;
        drop(input);
        let reader: Box<dyn AsyncRead + Send + Unpin> = if xray { Box::new(child.stdout.take().context("Нет stdout Xray")?) }
            else { Box::new(child.stderr.take().context("Нет stderr sing-box")?) };
        let marker = if xray { "listening TCP on " } else { "inbound/socks[profile-entry]: tcp server started at " };
        let mut log = BufReader::new(reader).lines();
        let address = timeout(Duration::from_secs(10), async {
            while let Some(line) = log.next_line().await? {
                if let Some((_, addr)) = line.split_once(marker) {
                    let address: SocketAddr = addr.trim().parse()?;
                    ensure!(address.ip() == Ipv4Addr::LOCALHOST && address.port() != 0, "Недопустимый адрес входа туннеля");
                    return Ok(address);
                }
            }
            bail!("{client} не запустил профильный вход. Проверьте параметры подключения и поддержку протокола")
        }).await.with_context(|| format!("Истекло время запуска {client}"))??;
        let route = Route { id, proxy: Proxy { label: endpoint.name.clone(), scheme: Scheme::Socks5,
            host: address.ip().to_string(), port: address.port(), username: Some(user), credential: None, persisted: None, enabled:true }, password:Some(password) };
        let gateway = Arc::new(Gateway::listen(Some(route)).await?);
        let weak = Arc::downgrade(&gateway);
        let (stop, closed) = oneshot::channel();
        let task = tokio::spawn(async move {
            #[cfg(windows)]
            let _job = job;
            let drain = async { while let Ok(Some(_)) = log.next_line().await {} };
            let supervise = async {
                tokio::select! {
                    _ = child.wait() => {},
                    _ = closed => { let _ = child.kill().await; }
                }
                if let Some(gateway) = weak.upgrade() { gateway.switch(None); }
            };
            tokio::join!(drain, supervise);
        });
        Ok((Self { stop: Some(stop).into(), task: Some(task).into() }, gateway))
    }

    pub async fn stop(&self) {
        if let Some(signal) = self.stop.lock().await.take() { let _ = signal.send(()); }
        if let Some(task) = self.task.lock().await.take() { let _ = task.await; }
    }
}
