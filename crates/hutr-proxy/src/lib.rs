pub mod error;
pub mod ip_probe;
pub mod tunnel;

pub use error::ProxyError;
pub use ip_probe::probe_exit_ip;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hutr_core::model::{Probe, Proxy, Scheme};
use hyper::{
    Method, Request, Response, StatusCode, Uri,
    body::Incoming,
    header::{CONNECTION, HOST, HeaderMap, HeaderValue, PROXY_AUTHORIZATION, UPGRADE},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{self, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, pki_types::ServerName},
};
use uuid::Uuid;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

type Body = UnsyncBoxBody<Bytes, hyper::Error>;
trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}
type Stream = Box<dyn Duplex>;

#[derive(Clone)]
pub struct Route {
    pub id: Uuid,
    pub proxy: Proxy,
    pub password: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeResult {
    Healthy { latency_ms: u64 },
    TransportError,
    CheckUnavailable,
}

pub async fn probe(route: &Route, probes: &[Probe]) -> ProbeResult {
    if probes.is_empty() {
        return ProbeResult::CheckUnavailable;
    }
    let host = if route.proxy.host.contains(':') {
        format!("[{}]", route.proxy.host)
    } else {
        route.proxy.host.clone()
    };
    let scheme = match route.proxy.scheme {
        Scheme::Http => "http",
        Scheme::Https => "https",
        Scheme::Socks5 => "socks5h",
    };
    let client = (|| -> Result<_> {
        let mut address = url::Url::parse(&format!("{scheme}://{host}:{}", route.proxy.port))?;
        if let (Some(username), Some(password)) = (&route.proxy.username, &route.password) {
            address
                .set_username(username)
                .map_err(|_| anyhow::anyhow!("Некорректный логин прокси"))?;
            address
                .set_password(Some(password))
                .map_err(|_| anyhow::anyhow!("Некорректный пароль прокси"))?;
        }
        Ok(reqwest::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(address.as_str())?)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()?)
    })();
    let Ok(client) = client else {
        return ProbeResult::TransportError;
    };
    let mut received = false;
    for check in probes {
        let start = Instant::now();
        if let Ok(response) = client.get(&check.url).send().await {
            if response.status().as_u16() == check.status {
                return ProbeResult::Healthy {
                    latency_ms: start.elapsed().as_millis() as u64,
                };
            }
            received |= response.status() != StatusCode::PROXY_AUTHENTICATION_REQUIRED;
        }
    }
    if received {
        ProbeResult::CheckUnavailable
    } else {
        ProbeResult::TransportError
    }
}

pub struct Gateway {
    address: std::net::SocketAddr,
    route: watch::Sender<Option<Route>>,
    listener: JoinHandle<()>,
    generation: AtomicU64,
}

impl Gateway {
    pub async fn listen(initial: Option<Route>) -> Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let (route, receiver) = watch::channel(initial);
        let tls = TlsConnector::from(Arc::new(
            #[allow(deprecated)]
            ClientConfig::builder()
                .with_root_certificates(RootCertStore::from_iter(
                    webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                ))
                .with_no_client_auth(),
        ));
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let route = receiver.clone();
                let tls = tls.clone();
                tokio::spawn(async move {
                    let mut changed = route.clone();
                    changed.borrow_and_update();
                    let service =
                        service_fn(move |request| serve(request, route.clone(), tls.clone()));
                    let http = hyper::server::conn::http1::Builder::new();
                    tokio::select! {
                        _ = http.serve_connection(TokioIo::new(socket), service).with_upgrades() => {}
                        _ = changed.changed() => {}
                    }
                });
            }
        });
        Ok(Self {
            address,
            route,
            listener: task,
            generation: AtomicU64::new(0),
        })
    }

    pub fn address(&self) -> std::net::SocketAddr {
        self.address
    }

    pub async fn probe(&self, probes: &[Probe]) -> ProbeResult {
        let route = self.route.borrow().clone();
        match route {
            Some(route) => probe(&route, probes).await,
            None => ProbeResult::TransportError,
        }
    }

    pub fn active(&self) -> Option<Uuid> {
        self.route.borrow().as_ref().map(|value| value.id)
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn switch(&self, next: Option<Route>) {
        if self.active() != next.as_ref().map(|value| value.id) {
            self.route.send_replace(next);
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.route.send_replace(None);
        self.listener.abort();
    }
}

async fn serve(
    request: Request<Incoming>,
    mut route: watch::Receiver<Option<Route>>,
    tls: TlsConnector,
) -> Result<Response<Body>, Infallible> {
    let current = route.borrow_and_update().clone();
    let Some(current) = current else {
        return Ok(text_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Hutr Browser: waiting for proxy",
        ));
    };
    let routed = route.clone();
    let response = tokio::select! {
        result = forward(request, current, routed, tls) => result,
        _ = route.changed() => return Ok(text_response(StatusCode::SERVICE_UNAVAILABLE, "Hutr Browser: route changed")),
    };
    Ok(response.unwrap_or_else(|_| {
        text_response(
            StatusCode::BAD_GATEWAY,
            "Hutr Browser: upstream proxy failed",
        )
    }))
}

async fn forward(
    mut request: Request<Incoming>,
    route: Route,
    changes: watch::Receiver<Option<Route>>,
    tls: TlsConnector,
) -> Result<Response<Body>> {
    if request.method() == Method::CONNECT {
        let target = request
            .uri()
            .authority()
            .context("Missing CONNECT authority")?;
        let host = target.host().trim_matches(['[', ']']);
        let port = target.port_u16().context("Missing CONNECT port")?;
        let upstream = timeout(CONNECT_TIMEOUT, tunnel(&route, host, port, &tls)).await??;
        let downstream = hyper::upgrade::on(&mut request);
        tokio::spawn(async move {
            if let Ok(socket) = downstream.await {
                relay(TokioIo::new(socket), upstream, changes).await;
            }
        });
        return Ok(text_response(StatusCode::OK, ""));
    }

    let uri = request.uri().clone();
    ensure!(
        matches!(uri.scheme_str(), Some("http" | "ws")),
        "Expected an absolute HTTP URL"
    );
    let authority = uri.authority().context("Missing destination authority")?;
    let host = authority.host().trim_matches(['[', ']']);
    let port = authority.port_u16().unwrap_or(80);
    let upgrade = request
        .headers()
        .get(UPGRADE)
        .filter(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket"))
        .cloned();
    let downstream = upgrade.as_ref().map(|_| hyper::upgrade::on(&mut request));
    clean_headers(request.headers_mut(), upgrade.clone());
    request
        .headers_mut()
        .insert(HOST, HeaderValue::from_str(authority.as_str())?);

    let mut upstream = timeout(CONNECT_TIMEOUT, open_proxy(&route, &tls)).await??;
    if route.proxy.scheme == Scheme::Socks5 {
        timeout(
            CONNECT_TIMEOUT,
            socks_connect(&mut upstream, &route, host, port),
        )
        .await??;
        *request.uri_mut() = uri
            .path_and_query()
            .map(|path| path.as_str())
            .unwrap_or("/")
            .parse::<Uri>()?;
    } else if let Some(auth) = authorization(&route) {
        request
            .headers_mut()
            .insert(PROXY_AUTHORIZATION, HeaderValue::from_str(&auth)?);
    }

    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(TokioIo::new(upstream)).await?;
    let mut watch_connection = changes.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = connection.with_upgrades() => {}
            _ = watch_connection.changed() => {}
        }
    });
    let mut response = timeout(CONNECT_TIMEOUT, sender.send_request(request)).await??;
    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
        let downstream = downstream.context("Unexpected upstream upgrade")?;
        let upstream = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let Ok((client, proxy)) = tokio::try_join!(downstream, upstream) {
                relay(TokioIo::new(client), TokioIo::new(proxy), changes).await;
            }
        });
        return Ok(response.map(BodyExt::boxed_unsync));
    }
    let (mut parts, incoming) = response.into_parts();
    clean_headers(&mut parts.headers, None);
    Ok(Response::from_parts(parts, incoming.boxed_unsync()))
}

async fn relay<A, B>(mut a: A, mut b: B, mut route: watch::Receiver<Option<Route>>)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    tokio::select! {
        _ = io::copy_bidirectional(&mut a, &mut b) => {}
        _ = route.changed() => {}
    }
}

fn clean_headers(headers: &mut HeaderMap, upgrade: Option<HeaderValue>) {
    let named: Vec<_> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| name.trim().parse::<hyper::header::HeaderName>().ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in [
        "connection",
        "proxy-connection",
        "proxy-authorization",
        "proxy-authenticate",
        "keep-alive",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
    if let Some(value) = upgrade {
        headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(UPGRADE, value);
    }
}

fn text_response(status: StatusCode, text: &'static str) -> Response<Body> {
    let mut response = Response::new(
        Full::new(Bytes::from_static(text.as_bytes()))
            .map_err(|never| match never {})
            .boxed_unsync(),
    );
    *response.status_mut() = status;
    response
}

fn authorization(route: &Route) -> Option<String> {
    route
        .proxy
        .username
        .as_ref()
        .zip(route.password.as_ref())
        .map(|(user, pass)| format!("Basic {}", STANDARD.encode(format!("{user}:{pass}"))))
}

async fn open_proxy(route: &Route, tls: &TlsConnector) -> Result<Stream> {
    let socket = TcpStream::connect((route.proxy.host.as_str(), route.proxy.port)).await?;
    if route.proxy.scheme == Scheme::Https {
        let name = ServerName::try_from(route.proxy.host.clone())?;
        return Ok(Box::new(tls.connect(name, socket).await?));
    }
    Ok(Box::new(socket))
}

async fn tunnel(route: &Route, host: &str, port: u16, tls: &TlsConnector) -> Result<Stream> {
    let mut socket = open_proxy(route, tls).await?;
    if route.proxy.scheme == Scheme::Socks5 {
        socks_connect(&mut socket, route, host, port).await?;
        return Ok(socket);
    }
    let destination = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let auth = authorization(route)
        .map(|value| format!("Proxy-Authorization: {value}\r\n"))
        .unwrap_or_default();
    socket
        .write_all(format!("CONNECT {destination} HTTP/1.1\r\nHost: {destination}\r\n{auth}\r\n").as_bytes())
        .await?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        ensure!(head.len() < 16 * 1024, "Proxy CONNECT response too large");
        head.push(socket.read_u8().await?);
    }
    let status = std::str::from_utf8(&head)?
        .split_whitespace()
        .nth(1)
        .context("Invalid CONNECT response")?;
    ensure!(status == "200", "Upstream refused CONNECT");
    Ok(socket)
}

async fn socks_connect(socket: &mut Stream, route: &Route, host: &str, port: u16) -> Result<()> {
    let credentials = route.proxy.username.as_ref().zip(route.password.as_ref());
    let method = if credentials.is_some() { 2 } else { 0 };
    socket.write_all(&[5, 1, method]).await?;
    let mut reply = [0; 2];
    socket.read_exact(&mut reply).await?;
    ensure!(reply == [5, method], "SOCKS5 rejected authentication method");
    if let Some((user, pass)) = credentials {
        let mut auth = vec![1, user.len().try_into()?];
        auth.extend_from_slice(user.as_bytes());
        auth.push(pass.len().try_into()?);
        auth.extend_from_slice(pass.as_bytes());
        socket.write_all(&auth).await?;
        socket.read_exact(&mut reply).await?;
        ensure!(reply == [1, 0], "SOCKS5 rejected credentials");
    }
    let mut command = vec![5, 1, 0];
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(address)) => {
            command.push(1);
            command.extend(address.octets());
        }
        Ok(std::net::IpAddr::V6(address)) => {
            command.push(4);
            command.extend(address.octets());
        }
        Err(_) => {
            command.extend([3, host.len().try_into()?]);
            command.extend_from_slice(host.as_bytes());
        }
    }
    command.extend(port.to_be_bytes());
    socket.write_all(&command).await?;
    let mut response = [0; 4];
    socket.read_exact(&mut response).await?;
    ensure!(response[0..3] == [5, 0, 0], "SOCKS5 refused CONNECT");
    let address_bytes = match response[3] {
        1 => 4,
        3 => socket.read_u8().await? as usize,
        4 => 16,
        _ => bail!("Unknown SOCKS5 address type"),
    };
    socket.read_exact(&mut vec![0; address_bytes + 2]).await?;
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/proxy.rs"]
mod tests;
