use std::{collections::HashMap, net::Ipv4Addr};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream},
    net::TcpStream,
    sync::mpsc,
    task::JoinSet,
};

const CHUNK: usize = 32768;
const MAX_CONNECTIONS: usize = 128;
type Packet = (u32, Vec<u8>);

#[derive(Default, Clone, Copy)]
pub(crate) struct Services {
    pub gateway: Option<u16>,
    pub keeper: Option<u16>,
}

impl Services {
    pub fn configure(&self, command: &mut std::process::Command) -> bool {
        if let Some(port) = self.gateway {
            command.arg("--gateway-port").arg(port.to_string());
        }
        if let Some(port) = self.keeper {
            command.arg("--keeper-port").arg(port.to_string());
        }
        self.gateway.is_some() || self.keeper.is_some()
    }

    pub fn connect(
        self,
        mut input: impl AsyncRead + Unpin + Send + 'static,
        mut output: impl AsyncWrite + Unpin + Send + 'static,
    ) -> DuplexStream {
        let (client, local) = tokio::io::duplex(CHUNK * 4);
        let (mut commands, mut events) = tokio::io::split(local);
        tokio::spawn(async move {
            let mut handshake = [0; 9];
            let hello = tokio::time::timeout(
                std::time::Duration::from_secs(120),
                input.read_exact(&mut handshake),
            );
            if !matches!(hello.await, Ok(Ok(_))) || handshake != *b"HUTR-MUX1" {
                return;
            }
            let (send, mut recv) = mpsc::channel::<Packet>(128);
            let read = async {
                let mut connections = HashMap::<u32, mpsc::Sender<Vec<u8>>>::new();
                let mut tasks = JoinSet::new();
                let mut last = 0;
                loop {
                    let mut header = [0; 9];
                    if input.read_exact(&mut header).await.is_err() {
                        break;
                    }
                    let kind = header[0];
                    let id = u32::from_be_bytes(header[1..5].try_into().unwrap());
                    let size = u32::from_be_bytes(header[5..9].try_into().unwrap()) as usize;
                    if size > CHUNK {
                        break;
                    }
                    let mut body = vec![0; size];
                    if input.read_exact(&mut body).await.is_err() {
                        break;
                    }
                    while let Some(done) = tasks.try_join_next() {
                        if let Ok(key) = done {
                            connections.remove(&key);
                        }
                    }
                    match (kind, id, size) {
                        (0, 0, 1..) => {
                            if events.write_all(&body).await.is_err() {
                                break;
                            }
                        }
                        (0, _, 1..) => {
                            if let Some(pipe) = connections.get(&id) {
                                if !matches!(
                                    tokio::time::timeout(
                                        std::time::Duration::from_secs(3),
                                        pipe.send(body)
                                    )
                                    .await,
                                    Ok(Ok(()))
                                ) {
                                    connections.remove(&id);
                                }
                            }
                        }
                        (1 | 2, _, 0) if id > last => {
                            last = id;
                            let Some(port) = (if kind == 1 { self.gateway } else { self.keeper })
                            else {
                                break;
                            };
                            if tasks.len() >= MAX_CONNECTIONS {
                                if send.send((id, vec![])).await.is_err() {
                                    break;
                                }
                                continue;
                            }
                            let (tx, rx) = mpsc::channel(16);
                            connections.insert(id, tx);
                            let reply = send.clone();
                            tasks.spawn(async move {
                                forward(id, port, rx, &reply).await;
                                let _ = reply.send((id, vec![])).await;
                                id
                            });
                        }
                        (3, 1.., 0) => {
                            connections.remove(&id);
                        }
                        _ => break,
                    }
                }
            };
            let write = async {
                while let Some((id, data)) = recv.recv().await {
                    let mut bytes = Vec::with_capacity(data.len() + 9);
                    bytes.push(if data.is_empty() { 3 } else { 0 });
                    bytes.extend_from_slice(&id.to_be_bytes());
                    bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
                    bytes.extend_from_slice(&data);
                    if output.write_all(&bytes).await.is_err() || output.flush().await.is_err() {
                        break;
                    }
                }
            };
            let control = async {
                let mut buf = vec![0; CHUNK];
                while let Ok(n @ 1..) = commands.read(&mut buf).await {
                    if send.send((0, buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            };
            tokio::select! { _ = read => {}, _ = write => {}, _ = control => {} }
        });
        client
    }
}

async fn forward(id: u32, port: u16, mut rx: mpsc::Receiver<Vec<u8>>, send: &mpsc::Sender<Packet>) {
    let Ok(mut stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await else {
        return;
    };
    let (mut reader, mut writer) = stream.split();
    let upload = async {
        while let Some(data) = rx.recv().await {
            if writer.write_all(&data).await.is_err() {
                break;
            }
        }
    };
    let download = async {
        let mut buf = vec![0; CHUNK];
        while let Ok(n @ 1..) = reader.read(&mut buf).await {
            if send.send((id, buf[..n].to_vec())).await.is_err() {
                break;
            }
        }
    };
    tokio::select! { _ = upload => {}, _ = download => {} }
}

#[cfg(test)]
#[path = "../../../../tests/unit/isolated_relay.rs"]
mod tests;
