use crate::{api::{authorized, App}, engine::{DriverCommand, DriverRequest, Navigation}};
use hutr_core::model::web_url;
use axum::{
    extract::{Path, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde_json::{json, Value};
use uuid::Uuid;
mod elements;
mod alerts;
mod windows;

pub fn routes(app: &App) -> Router<App> {
    Router::new()
        .merge(elements::routes())
        .merge(alerts::routes())
        .merge(windows::routes())
        .route("/status", get(status))
        .route("/session", post(new_session))
        .route("/session/{id}", delete(quit))
        .route("/session/{id}/url", get(url).post(navigate))
        .route("/session/{id}/back", post(back))
        .route("/session/{id}/forward", post(forward))
        .route("/session/{id}/refresh", post(refresh))
        .route("/session/{id}/title", get(title))
        .route("/session/{id}/source", get(source))
        .route("/session/{id}/screenshot", get(screenshot))
        .route("/session/{id}/print", post(print_page))
        .route("/session/{id}/actions", post(perform_actions).delete(release_actions))
        .route("/session/{id}/permissions", post(set_permission))
        .fallback(|| async { error(StatusCode::NOT_FOUND, "unknown command", "Команда WebDriver не поддерживается") })
        .layer(middleware::from_fn_with_state(app.clone(), authenticate))
}

async fn authenticate(State(app): State<App>, request: Request, next: Next) -> Response {
    if authorized(&app, request.headers()) { next.run(request).await }
    else { error(StatusCode::UNAUTHORIZED, "unknown error", "Требуется токен локальной панели Hutr") }
}

fn ok(value: Value) -> Response {
    Json(json!({"value":value})).into_response()
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"value":{"error":code,"message":message,"stacktrace":""}}))).into_response()
}

fn invalid(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "invalid argument", message)
}

async fn status(State(app): State<App>) -> Response {
    let slots = app.manager.available_slots();
    let message = if slots == 0 { "Достигнут лимит открытых профилей" } else { "Hutr Browser" };
    ok(json!({"ready":slots > 0,"message":message,"hutr:availableSlots":slots}))
}

async fn new_session(State(app): State<App>, Json(body): Json<Value>) -> Response {
    let request = match DriverRequest::parse(&body) {
        Ok(request) => request,
        Err(error) => return invalid(&error.to_string()),
    };
    match app.manager.start_driver(request).await {
        Ok(session) => ok(session),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, "session not created", &err.to_string()),
    }
}

fn result(value: anyhow::Result<Option<Value>>) -> Response {
    match value {
        Ok(Some(value)) => ok(value),
        Ok(None) => error(StatusCode::NOT_FOUND, "invalid session id", "Сессия WebDriver завершена"),
        Err(err) if err.is::<crate::engine::NoSuchWindow>() => error(StatusCode::NOT_FOUND, "no such window", &err.to_string()),
        Err(err) if err.is::<crate::engine::DriverError>() => {
            let failure = err.downcast_ref::<crate::engine::DriverError>().unwrap();
            let status = match failure.code.as_str() {
                "invalid argument" | "invalid selector" | "element not interactable" | "invalid element state" |
                "element click intercepted" => StatusCode::BAD_REQUEST,
                "no such element" | "no such frame" | "no such shadow root" | "stale element reference" |
                "detached shadow root" | "no such window" | "no such alert" => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            if let Some(text) = &failure.alert_text {
                return (status, Json(json!({"value":{"error":failure.code, "message":failure.to_string(),
                    "stacktrace":"", "data":{"text":text}}}))).into_response();
            }
            error(status, &failure.code, &failure.to_string())
        }
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, "unknown error", &err.to_string()),
    }
}

async fn quit(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.stop_driver(id).await)
}

async fn title(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Title).await)
}

async fn source(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Source).await)
}

async fn screenshot(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Screenshot).await)
}

async fn print_page(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Print(body)).await)
}

async fn perform_actions(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Actions(Some(body))).await)
}

async fn release_actions(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Actions(None)).await)
}

async fn set_permission(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    let Some(descriptor) = body["descriptor"].as_object() else { return invalid("Требуется объект descriptor") };
    let Some(name @ ("camera" | "microphone")) = descriptor.get("name").and_then(Value::as_str) else {
        return invalid("Поддерживаются разрешения camera и microphone");
    };
    if descriptor.len() != 1 || body.as_object().is_none_or(|fields| fields.len() != 2) {
        return invalid("Команда принимает descriptor.name и state для выбранного документа");
    }
    let Some(state @ ("granted" | "denied" | "prompt")) = body["state"].as_str() else {
        return invalid("Ожидается granted, denied или prompt");
    };
    result(app.manager.driver_command(id, DriverCommand::SetPermission { name: name.into(), state: state.into() }).await)
}

async fn url(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Url).await)
}

async fn navigate(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    let Some(url) = body["url"].as_str() else { return invalid("Ожидается поле url") };
    if let Err(err) = web_url(url) { return invalid(&err.to_string()); }
    result(app.manager.driver_command(id, DriverCommand::Navigate(Navigation::Get(url.to_owned()))).await)
}

async fn back(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    if !body.is_object() { return invalid("Ожидается объект параметров навигации"); }
    result(app.manager.driver_command(id, DriverCommand::Navigate(Navigation::Back)).await)
}

async fn forward(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    if !body.is_object() { return invalid("Ожидается объект параметров навигации"); }
    result(app.manager.driver_command(id, DriverCommand::Navigate(Navigation::Forward)).await)
}

async fn refresh(State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>) -> Response {
    if !body.is_object() { return invalid("Ожидается объект параметров навигации"); }
    result(app.manager.driver_command(id, DriverCommand::Navigate(Navigation::Refresh)).await)
}
