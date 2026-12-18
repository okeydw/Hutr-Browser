use super::{Tab, actions};
use crate::manager::Manager;
use anyhow::{Context, Result, ensure};
use ring::hmac;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};
use uuid::Uuid;

#[cfg(test)]
#[path = "../../tests/unit/mcp_shared.rs"]
mod tests;

pub(super) const SESSION: &str = "HUTR_MCP_SHARE";
const MAX_RESULT: usize = 9 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(30 * 60);

pub(crate) struct Share {
    pub id: Uuid,
    pub profile: Uuid,
    pub tab: Tab,
    pub started: Instant,
    address: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Share {
    pub fn server_name(&self) -> String {
        format!("hutr-{}", &self.id.simple().to_string()[..12])
    }

    pub fn matches(&self, tab: &Tab) -> bool {
        self.tab.instance == tab.instance && self.tab.target == tab.target
    }

    pub fn finished(&self) -> bool {
        self.task.is_finished() || self.started.elapsed() >= TTL
    }

    pub fn config(&self, data: &Path) -> Result<String> {
        let mut config: Value = serde_json::from_str(&super::config(data)?)?;
        let mut server = config["mcpServers"]["hutr"].take();
        server["env"][SESSION] = json!(self.address);
        config["mcpServers"] = json!({(self.server_name()):server});
        Ok(serde_json::to_string_pretty(&config)?)
    }

    pub fn coordinator(data: &Path, grants: &[Self]) -> Result<String> {
        let mut servers = serde_json::Map::new();
        for grant in grants.iter().filter(|s| !s.finished()) {
            let config: Value = serde_json::from_str(&grant.config(data)?)?;
            let key = grant.server_name();
            let server = config["mcpServers"][&key].clone();
            ensure!(servers.insert(key, server).is_none(), "Совпадение ID вкладок");
        }
        ensure!(!servers.is_empty(), "Нет активных разрешений");
        Ok(serde_json::to_string_pretty(&json!({"mcpServers": servers}))?)
    }

    pub fn start(
        manager: Arc<Manager>,
        profile: Uuid,
        tab: Tab,
        rt: &tokio::runtime::Handle,
    ) -> Result<Self> {
        let _entered = rt.enter();
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let listener = TcpListener::from_std(listener)?;
        let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let address = format!("{port}:{secret}");
        let approved = tab.clone();
        let started = Instant::now();
        let task = rt.spawn(async move {
            let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
            let _ = timeout(TTL, async {
                loop {
                    let socket = tokio::select! {
                        peer=listener.accept()=> match peer { Ok((s,_))=>s,Err(_)=>break },
                        _=tokio::time::sleep(Duration::from_secs(2))=>{
                            if !manager.shared_tab_active(profile,&approved).await { break; }
                            continue;
                        }
                    };
                    let result = timeout(
                        Duration::from_secs(10),
                        handle(socket, &key, &manager, profile, &approved),
                    )
                    .await;
                    if matches!(result, Ok(Ok(true)))
                        || !manager.shared_tab_active(profile, &approved).await
                    {
                        break;
                    }
                }
            })
            .await;
        });
        Ok(Self {
            id: Uuid::new_v4(),
            profile,
            tab,
            started,
            address,
            task,
        })
    }
}

async fn handle(
    mut stream: tokio::net::TcpStream,
    key: &hmac::Key,
    manager: &Manager,
    profile: Uuid,
    tab: &Tab,
) -> Result<bool> {
    let request = timeout(Duration::from_secs(2), async {
        let mut nonce = [0u8; 16];
        stream.read_exact(&mut nonce).await?;
        stream.write_all(hmac::sign(key, &nonce).as_ref()).await?;
        let challenge = Uuid::new_v4();
        stream.write_all(challenge.as_bytes()).await?;
        let size = stream.read_u32().await? as usize;
        ensure!(size <= super::LIMIT as usize, "MCP request too large");
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes).await?;
        let mut mac = [0; 32];
        stream.read_exact(&mut mac).await?;
        let signed = [&challenge.as_bytes()[..], &bytes].concat();
        hmac::verify(key, &signed, &mac).map_err(|_| anyhow::anyhow!("MCP access denied"))?;
        actions::parse(&serde_json::from_slice(&bytes)?)
    })
    .await??;
    let stop = matches!(request, actions::Action::BrowserRelease {});
    let reply = if stop {
        json!({"released":true})
    } else {
        match manager.shared_action(profile, tab, request).await {
            Ok(value) => value,
            Err(e) => json!({"error":e.to_string()}),
        }
    };
    let bytes = serde_json::to_vec(&reply)?;
    ensure!(bytes.len() <= MAX_RESULT, "MCP response too large");
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    Ok(stop)
}

fn exchange(address: &str, request: &Value) -> Result<Value> {
    let (port, secret) = address.split_once(':').context("MCP")?;
    ensure!(
        secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()),
        "MCP"
    );
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse::<u16>()?));
    let mut socket =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).context("MCP connect")?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(12)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let nonce = Uuid::new_v4();
    socket.write_all(nonce.as_bytes())?;
    let mut proof = [0; 32];
    socket.read_exact(&mut proof).context("MCP handshake")?;
    hmac::verify(&key, nonce.as_bytes(), &proof).map_err(|_| anyhow::anyhow!("MCP"))?;
    let mut challenge = [0; 16];
    socket.read_exact(&mut challenge)?;
    let bytes = serde_json::to_vec(request)?;
    ensure!(bytes.len() <= super::LIMIT as usize, "MCP");
    socket.write_all(&(bytes.len() as u32).to_be_bytes())?;
    socket.write_all(&bytes)?;
    let signed = [&challenge[..], &bytes].concat();
    socket.write_all(hmac::sign(&key, &signed).as_ref())?;
    let mut len = [0; 4];
    socket.read_exact(&mut len).context("MCP reply")?;
    let size = u32::from_be_bytes(len) as usize;
    ensure!(size <= MAX_RESULT, "MCP");
    let mut data = vec![0; size];
    socket.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}

pub(super) fn call(address: &str, request: &Value) -> Value {
    let response = exchange(address, request).ok();
    content(response.unwrap_or_else(||json!({"error":"Нет совместного доступа. Выберите вкладку в Настройки → MCP и подключите клиент с её конфигурацией."})))
}

pub(super) fn content(value: Value) -> Value {
    if let Some(message) = value["error"].as_str() {
        return json!({"isError":true,"content":[{"type":"text","text":message}]});
    }
    if let Some(image) = value["image"].as_str() {
        return json!({"content":[{"type":"text","text":value["viewport"].to_string()},{"type":"image","mimeType":"image/jpeg","data":image}]});
    }
    json!({"content":[{"type":"text","text":value.to_string()}]})
}
