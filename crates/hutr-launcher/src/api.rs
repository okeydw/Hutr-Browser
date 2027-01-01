use crate::{
    commands::{dispatch, Rpc},
    manager::Manager,
    media_import, webdriver,
};
use anyhow::{ensure, Result};
use axum::{
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures_util::StreamExt;
use serde_json::json;
use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};
use tokio::net::TcpListener;
use tokio_stream::wrappers::BroadcastStream;
use uuid::Uuid;

mod operations;

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum ApiRequest {
    Direct(Rpc),
    Operation(operations::Request),
}

#[derive(Clone)]
pub struct App {
    operations: Arc<operations::Registry>,
    pub(crate) media_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) manager: Arc<Manager>,
    host: String,
    origin: String,
    authorization: String,
    loopback_only: bool,
}

impl App {
    pub(crate) fn media_dir(&self) -> PathBuf {
        hutr_core::paths::AppDirs::load(self.manager.data_dir()).media_dir()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/organization_sdk.rs"]
mod organization_sdk;

#[cfg(all(test, windows))]
#[path = "../../../tests/unit/isolated_webdriver.rs"]
mod isolated_webdriver_test;

pub struct Server {
    operations: Arc<operations::Registry>,
    stop: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    registry: crate::SessionRegistry,
}

impl Server {
    pub async fn shutdown(mut self) -> Result<()> {
        self.registry.remove_api_endpoint();
        let _ = self.stop.send(());
        self.operations.shutdown().await;
        if let Ok(result) =
            tokio::time::timeout(std::time::Duration::from_secs(2), &mut self.task).await
        {
            result??;
        } else {
            self.task.abort();
        }
        Ok(())
    }
}

fn resolve_token(raw: Option<String>) -> Result<String> {
    match raw.filter(|value| !value.is_empty()) {
        Some(value) => {
            ensure!(
                value.len() == 64
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "HUTR_TOKEN должен содержать ровно 64 шестнадцатеричных символа в нижнем регистре"
            );
            Ok(value)
        }
        None => Ok(Uuid::new_v4().simple().to_string() + &Uuid::new_v4().simple().to_string()),
    }
}

pub async fn start(manager: Arc<Manager>, data: &std::path::Path) -> Result<Server> {
    let bind_ip: IpAddr = match std::env::var("HUTR_BIND") {
        Ok(value) if !value.trim().is_empty() => value.trim().parse()?,
        _ => IpAddr::V4(Ipv4Addr::LOCALHOST),
    };
    let port = std::env::var("HUTR_PORT")
        .ok()
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(0);
    let listener = TcpListener::bind(SocketAddr::from((bind_ip, port))).await?;
    let local_addr = listener.local_addr()?;
    let advertised = if bind_ip.is_unspecified() {
        SocketAddr::from((Ipv4Addr::LOCALHOST, local_addr.port()))
    } else {
        local_addr
    };
    let host = advertised.to_string();
    let origin = format!("http://{host}");
    let token = resolve_token(std::env::var("HUTR_TOKEN").ok())?;
    let registry = crate::SessionRegistry::new(data);
    registry.write_api_endpoint(&origin, &token);
    let operations = Arc::new(operations::Registry::default());
    let app = App {
        operations: operations.clone(),
        manager: manager.clone(),
        host,
        origin: origin.clone(),
        authorization: format!("Bearer {token}"),
        media_slots: Arc::new(tokio::sync::Semaphore::new(1)),
        loopback_only: bind_ip.is_loopback(),
    };
    let router = Router::new()
        .route("/api/v1", post(rpc))
        .route("/api/v1/events", get(events))
        .route("/api/v1/media", post(media_import::handle))
        .nest("/webdriver", webdriver::routes(&app))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .with_state(app);
    println!("Hutr Browser: {origin}/#{token}");
    let (stop, closed) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = closed.await;
            })
            .await
    });
    Ok(Server { stop, task: server, operations, registry })
}

fn host_matches_origin(host: &str, origin: &str) -> bool {
    let http = format!("http://{host}");
    let https = format!("https://{host}");
    origin == http || origin == https
}

fn local_request(app: &App, headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|value| value.to_str().ok()) else {
        return false;
    };
    if app.loopback_only {
        host == app.host
            && headers
                .get(header::ORIGIN)
                .is_none_or(|value| value.as_bytes() == app.origin.as_bytes())
    } else {
        !host.is_empty()
            && headers
                .get(header::ORIGIN)
                .is_none_or(|value| value.to_str().is_ok_and(|origin| host_matches_origin(host, origin)))
    }
}

pub(crate) fn authorized(app: &App, headers: &HeaderMap) -> bool {
    local_request(app, headers)
        && headers
            .get(header::AUTHORIZATION)
            .is_some_and(|value| value.as_bytes() == app.authorization.as_bytes())
}

async fn events(State(app): State<App>, headers: HeaderMap) -> Response {
    if !authorized(&app, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let stream =
        BroadcastStream::new(app.manager.events.subscribe()).filter_map(|event| async move {
            event.ok().and_then(|value| {
                let id = value["id"].as_str()?.to_string();
                Some(Ok::<_, Infallible>(
                    Event::default().id(id).data(value.to_string()),
                ))
            })
        });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

async fn rpc(State(app): State<App>, headers: HeaderMap, Json(request): Json<ApiRequest>) -> Response {
    if !authorized(&app, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let result = match request {
        ApiRequest::Direct(command) => dispatch(app.manager, command).await,
        ApiRequest::Operation(action) => app.operations.handle(app.manager, action).await,
    };
    let mut response = match result {
        Ok(value) => Json(value).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":error.to_string()})),
        )
            .into_response(),
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

#[cfg(test)]
mod api_config_tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn token_validation_accepts_64_lower_hex_only() {
        let valid = "a".repeat(64);
        assert_eq!(resolve_token(Some(valid.clone())).unwrap(), valid);
        assert_eq!(resolve_token(None).unwrap().len(), 64);
        assert_eq!(resolve_token(Some(String::new())).unwrap().len(), 64);
        assert!(resolve_token(Some("short".into())).is_err());
        assert!(resolve_token(Some("A".repeat(64))).is_err());
        assert!(resolve_token(Some("z".repeat(64))).is_err());
    }

    #[test]
    fn host_and_origin_validation_respects_loopback_mode() {
        assert!(host_matches_origin("hutr.local:47777", "http://hutr.local:47777"));
        assert!(host_matches_origin("hutr.local:47777", "https://hutr.local:47777"));
        assert!(!host_matches_origin("hutr.local:47777", "https://evil.example"));
        let dir = tempfile::tempdir().unwrap();
        let manager = Manager::open(dir.path().into(), None, true, 1).unwrap();
        let make_app = |loopback_only| App {
            operations: Arc::new(operations::Registry::default()),
            media_slots: Arc::new(tokio::sync::Semaphore::new(1)),
            manager: manager.clone(),
            host: "127.0.0.1:47777".into(),
            origin: "http://127.0.0.1:47777".into(),
            authorization: format!("Bearer {}", "0".repeat(64)),
            loopback_only,
        };
        let mut remote_headers = HeaderMap::new();
        remote_headers.insert(header::HOST, HeaderValue::from_static("10.0.0.5:47777"));
        remote_headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}", "0".repeat(64))).unwrap(),
        );
        assert!(!authorized(&make_app(true), &remote_headers));
        assert!(authorized(&make_app(false), &remote_headers));
        remote_headers.insert(header::ORIGIN, HeaderValue::from_static("https://evil.example"));
        assert!(!authorized(&make_app(false), &remote_headers));
        remote_headers.insert(header::ORIGIN, HeaderValue::from_static("http://10.0.0.5:47777"));
        assert!(authorized(&make_app(false), &remote_headers));
    }
}
