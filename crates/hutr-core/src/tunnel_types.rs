use anyhow::{Context, Result, ensure};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Vless,
    Hysteria2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transport {
    #[default]
    Standard,
    XhttpReality,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelRecord {
    #[serde(flatten)]
    pub endpoint: Endpoint,
    pub credential: Uuid,
    pub persisted: bool,
}

fn valid_host(value: &str) -> bool {
    value.parse::<std::net::IpAddr>().is_ok()
        || (value.len() <= 253
            && value.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }))
}

impl Endpoint {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.transport == Transport::Standard || self.protocol == Protocol::Vless,
            "XHTTP/REALITY требует VLESS"
        );
        ensure!(
            !self.name.trim().is_empty() && self.name.len() <= 200,
            "Укажите название туннеля"
        );
        ensure!(
            valid_host(&self.host) && self.port > 0,
            "Некорректный адрес сервера туннеля"
        );
        ensure!(
            self.server_name.as_deref().is_none_or(valid_host),
            "Некорректное имя сервера TLS"
        );
        Ok(())
    }

    pub fn same_server(&self, other: &Self) -> bool {
        self.protocol == other.protocol
            && self.transport == other.transport
            && self.host == other.host
            && self.port == other.port
            && self.server_name == other.server_name
    }

    pub fn validate_secret(&self, secret: &str) -> Result<()> {
        if self.transport == Transport::XhttpReality {
            ensure!(
                secret.len() <= 8192 && !secret.chars().any(|c| c.is_control() || c.is_whitespace()),
                "Некорректная ссылка VLESS"
            );
            let link = url::Url::parse(secret)
                .map_err(|_| anyhow::anyhow!("Некорректная ссылка VLESS"))?;
            let params: std::collections::BTreeMap<_, _> = link.query_pairs().collect();
            ensure!(
                params.len() == link.query_pairs().count()
                    && link.scheme() == "vless"
                    && link.password().is_none()
                    && matches!(link.path(), "" | "/")
                    && !params.values().any(|text| text.chars().any(char::is_control))
                    && Uuid::parse_str(link.username()).is_ok()
                    && link.host_str().map(|h| h.trim_matches(['[', ']'])) == Some(self.host.as_str())
                    && link.port().unwrap_or(443) == self.port
                    && params.get("security").is_some_and(|s| s == "reality")
                    && params.get("type").is_some_and(|s| s == "xhttp")
                    && params.get("sni").map(|s| s.as_ref()) == self.server_name.as_deref(),
                "Ссылка не соответствует полям XHTTP/REALITY"
            );
            self.xray_outbound(&link)?;
            return Ok(());
        }
        ensure!(
            !secret.is_empty() && secret.len() <= 2048 && !secret.chars().any(char::is_control),
            "Некорректный секрет туннеля"
        );
        if self.protocol == Protocol::Vless {
            ensure!(Uuid::parse_str(secret).is_ok(), "Для VLESS требуется UUID");
        }
        Ok(())
    }

    pub fn xray_outbound(&self, link: &url::Url) -> Result<Value> {
        let params: std::collections::BTreeMap<_, _> = link.query_pairs().collect();
        ensure!(
            params.keys().all(|k| matches!(
                k.as_ref(),
                "type"
                    | "encryption"
                    | "security"
                    | "sni"
                    | "fp"
                    | "host"
                    | "path"
                    | "mode"
                    | "pbk"
                    | "sid"
                    | "spx"
                    | "extra"
                    | "x_padding_bytes"
                    | "support-x25519mlkem768"
            )),
            "В ссылке XHTTP присутствует неизвестный параметр"
        );
        let get = |key| params.get(key).map(|v| v.as_ref());
        ensure!(
            matches!(get("encryption"), None | Some("none"))
                && matches!(get("support-x25519mlkem768"), None | Some("true")),
            "Параметры шифрования не поддерживаются"
        );
        let pbk = get("pbk").context("В ссылке REALITY отсутствует pbk")?;
        ensure!(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(pbk)
                .is_ok_and(|bytes| bytes.len() == 32),
            "Некорректный публичный ключ REALITY"
        );
        let sid = get("sid").unwrap_or("");
        ensure!(
            sid.len() <= 16 && sid.len() % 2 == 0 && sid.bytes().all(|b| b.is_ascii_hexdigit()),
            "Некорректный short ID REALITY"
        );
        let extra: serde_json::Map<String, Value> =
            serde_json::from_str(get("extra").unwrap_or("{}"))
                .context("Некорректный JSON параметра extra")?;
        ensure!(
            extra.keys().all(|key| matches!(key.as_str(), "mode" | "xPaddingBytes"))
                && extra.values().all(Value::is_string),
            "Параметры extra не поддерживаются"
        );
        let consistent = |top: Option<&str>, key: &str| -> Result<Option<String>> {
            let other = extra.get(key).and_then(Value::as_str);
            ensure!(
                !matches!((top, other), (Some(a), Some(b)) if a != b),
                "Противоречащие друг другу параметры XHTTP"
            );
            Ok(top.or(other).map(str::to_owned))
        };
        let mode = consistent(get("mode"), "mode")?.unwrap_or_else(|| "auto".into());
        ensure!(
            matches!(mode.as_str(), "auto" | "stream-up" | "stream-one" | "packet-up"),
            "Некорректный режим XHTTP"
        );
        let mut xhttp = json!({"mode": mode, "host": get("host").unwrap_or(""), "path": get("path").unwrap_or("/")});
        if let Some(padding) = consistent(get("x_padding_bytes"), "xPaddingBytes")? {
            let (low, high) = padding.split_once('-').unwrap_or((&padding, &padding));
            ensure!(
                matches!((low.parse::<u16>(), high.parse::<u16>()), (Ok(a), Ok(b)) if a > 0 && a <= b),
                "Некорректный диапазон xPaddingBytes"
            );
            xhttp["xPaddingBytes"] = json!(padding);
        }
        Ok(json!({
            "protocol": "vless",
            "settings": {"vnext": [{"address": self.host, "port": self.port, "users": [{"id": link.username(), "encryption": "none"}]}]},
            "streamSettings": {
                "network": "xhttp",
                "security": "reality",
                "xhttpSettings": xhttp,
                "realitySettings": {
                    "serverName": self.server_name.as_deref().unwrap_or(&self.host),
                    "password": pbk,
                    "shortId": sid,
                    "fingerprint": get("fp").unwrap_or("chrome"),
                    "spiderX": get("spx").unwrap_or("/")
                }
            }
        }))
    }

    pub fn config(&self, secret: &str, user: &str, password: &str, ca: Option<PathBuf>) -> Result<Value> {
        let mut tls = json!({"enabled": true, "server_name": self.server_name.as_ref().unwrap_or(&self.host)});
        if let Some(path) = ca {
            ensure!(
                path.is_absolute() && path.is_file(),
                "HUTR_TUNNEL_CA_FILE должен указывать на файл PEM по абсолютному пути"
            );
            tls["certificate_path"] = json!(path);
        }
        let mut upstream = json!({"type": self.protocol, "tag": "profile-egress", "server": self.host, "server_port": self.port, "tls": tls});
        match self.protocol {
            Protocol::Vless => upstream["uuid"] = json!(secret),
            Protocol::Hysteria2 => upstream["password"] = json!(secret),
        }
        let mut config = json!({
            "log": {"level": "info", "output": "stderr"},
            "inbounds": [{"type": "socks", "tag": "profile-entry", "listen": "127.0.0.1", "listen_port": 0, "users": [{"username": user, "password": password}]}],
            "outbounds": [upstream],
            "route": {"final": "profile-egress"}
        });
        if self.host.parse::<std::net::IpAddr>().is_err() {
            config["dns"] = json!({"servers": [{"type": "local", "tag": "bootstrap"}]});
            config["outbounds"][0]["domain_resolver"] = json!("bootstrap");
        }
        Ok(config)
    }
}
