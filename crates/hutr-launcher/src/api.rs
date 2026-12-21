use crate::{
    commands::{dispatch, Rpc},
    manager::Manager,
    media_import, webdriver,
};
use anyhow::Result;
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
    net::{Ipv4Addr, SocketAddr},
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
    pub(crate) media_dir: PathBuf,
    pub(crate) media_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) manager: Arc<Manager>,
    host: String,
    origin: String,
    authorization: String,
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

pub async fn start(manager: Arc<Manager>, data: &std::path::Path) -> Result<Server> {
    let port = std::env::var("HUTR_PORT")
        .ok()
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(0);
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let host = listener.local_addr()?.to_string();
    let origin = format!("http://{host}");
    let token = Uuid::new_v4().simple().to_string() + &Uuid::new_v4().simple().to_string();
    let registry = crate::SessionRegistry::new(data);
    registry.write_api_endpoint(&origin, &token);
    let operations = Arc::new(operations::Registry::default());
    let app = App {
        operations: operations.clone(),
        manager: manager.clone(),
        host,
        origin: origin.clone(),
        authorization: format!("Bearer {token}"),
        media_dir: data.join("media"),
        media_slots: Arc::new(tokio::sync::Semaphore::new(1)),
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

fn local_request(app: &App, headers: &HeaderMap) -> bool {
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        == Some(app.host.as_str())
        && headers
            .get(header::ORIGIN)
            .is_none_or(|value| value.as_bytes() == app.origin.as_bytes())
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
