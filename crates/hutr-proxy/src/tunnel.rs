pub use hutr_core::tunnel_types::{Endpoint, Protocol, Transport, TunnelRecord};

use crate::{Gateway, Route};
use anyhow::{Context, Result, bail, ensure};
use hutr_core::model::{Proxy, Scheme};
use serde_json::json;
use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    process::Command,
    sync::oneshot,
    task::JoinHandle,
    time::timeout,
};
use uuid::Uuid;

pub struct RunningTunnel {
    stop: tokio::sync::Mutex<Option<oneshot::Sender<()>>>,
    task: tokio::sync::Mutex<Option<JoinHandle<()>>>,
}

#[cfg(windows)]
fn lifetime_job(child: &tokio::process::Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let process = child
        .raw_handle()
        .context("Нет дескриптора процесса sing-box")?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(job)
}

impl RunningTunnel {
    pub async fn start(
        id: Uuid,
        endpoint: &Endpoint,
        secret: &str,
        bundled: Option<PathBuf>,
    ) -> Result<(Self, Arc<Gateway>)> {
        let xray = endpoint.transport == Transport::XhttpReality;
        let (client, variable) = if xray {
            ("xray", "HUTR_XRAY")
        } else {
            ("sing-box", "HUTR_SING_BOX")
        };
        let binary = match std::env::var_os(variable) {
            Some(path) => PathBuf::from(path),
            None if !xray && bundled.is_some() => bundled.unwrap(),
            None => std::env::current_exe()?
                .with_file_name(format!("{client}{}", std::env::consts::EXE_SUFFIX)),
        };
        ensure!(
            binary.is_absolute() && binary.is_file(),
            "Поместите {client} рядом с Hutr или задайте абсолютный путь в {variable}"
        );
        let user = Uuid::new_v4().simple().to_string();
        let password = Uuid::new_v4().simple().to_string();
        let config = if xray {
            endpoint.validate_secret(secret)?;
            let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
                .local_addr()?
                .port();
            let outbound = endpoint.xray_outbound(&url::Url::parse(secret)?)?;
            json!({
                "log": {"loglevel": "info", "access": "none"},
                "inbounds": [{"listen": "127.0.0.1", "port": port, "protocol": "socks",
                    "settings": {"auth": "password", "accounts": [{"user": user, "pass": password}], "udp": false}}],
                "outbounds": [outbound]
            })
        } else {
            endpoint.config(
                secret,
                &user,
                &password,
                std::env::var_os("HUTR_TUNNEL_CA_FILE").map(PathBuf::from),
            )?
        };
        let mut command = Command::new(binary);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        #[cfg(target_os = "linux")]
        unsafe {
            let parent = std::process::id();
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        if xray {
            command
                .args(["run", "-format", "json", "-c", "stdin:"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
        } else {
            command
                .args(["run", "-c", "stdin"])
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
        }
        let mut child = command
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Не удалось запустить {client}"))?;
        #[cfg(windows)]
        let job = lifetime_job(&child).context("Не удалось связать время жизни туннеля с Hutr")?;
        let mut input = child.stdin.take().context("Нет входного канала клиента")?;
        input.write_all(&serde_json::to_vec(&config)?).await?;
        drop(input);
        let reader: Box<dyn AsyncRead + Send + Unpin> = if xray {
            Box::new(child.stdout.take().context("Нет stdout Xray")?)
        } else {
            Box::new(child.stderr.take().context("Нет stderr sing-box")?)
        };
        let marker = if xray {
            "listening TCP on "
        } else {
            "inbound/socks[profile-entry]: tcp server started at "
        };
        let mut log = BufReader::new(reader).lines();
        let address = timeout(Duration::from_secs(10), async {
            while let Some(line) = log.next_line().await? {
                if let Some((_, addr)) = line.split_once(marker) {
                    let address: SocketAddr = addr.trim().parse()?;
                    ensure!(
                        address.ip() == Ipv4Addr::LOCALHOST && address.port() != 0,
                        "Недопустимый адрес входа туннеля"
                    );
                    return Ok(address);
                }
            }
            bail!("{client} не запустил профильный вход. Проверьте параметры подключения и поддержку протокола")
        })
        .await
        .with_context(|| format!("Истекло время запуска {client}"))??;
        let route = Route {
            id,
            proxy: Proxy {
                label: endpoint.name.clone(),
                scheme: Scheme::Socks5,
                host: address.ip().to_string(),
                port: address.port(),
                username: Some(user),
                credential: None,
                persisted: None,
                enabled: true,
            },
            password: Some(password),
        };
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
                if let Some(gateway) = weak.upgrade() {
                    gateway.switch(None);
                }
            };
            tokio::join!(drain, supervise);
        });
        Ok((
            Self {
                stop: Some(stop).into(),
                task: Some(task).into(),
            },
            gateway,
        ))
    }

    pub async fn stop(&self) {
        if let Some(signal) = self.stop.lock().await.take() {
            let _ = signal.send(());
        }
        if let Some(task) = self.task.lock().await.take() {
            let _ = task.await;
        }
    }
}
