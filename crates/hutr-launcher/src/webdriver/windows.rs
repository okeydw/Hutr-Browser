use super::{invalid, result};
use crate::{
    engine::{DriverCommand, WindowCommand, WindowRect},
    api::App,
};
use axum::{
    extract::{Path, State},
    response::Response,
    routing::{get, post, MethodRouter},
    Json, Router,
};
use serde_json::Value;
use uuid::Uuid;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/session/{id}/window",
            get(window).post(switch_window).delete(close_window),
        )
        .route("/session/{id}/window/handles", get(handles))
        .route("/session/{id}/window/new", post(new_window))
        .route("/session/{id}/window/rect", get(rect).post(set_rect))
        .route(
            "/session/{id}/window/maximize",
            change(WindowCommand::Maximize),
        )
        .route(
            "/session/{id}/window/minimize",
            change(WindowCommand::Minimize),
        )
        .route(
            "/session/{id}/window/fullscreen",
            change(WindowCommand::Fullscreen),
        )
}

async fn rect(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(
        app.manager
            .driver_command(id, DriverCommand::Window(WindowCommand::Read))
            .await,
    )
}

async fn set_rect(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Response {
    let rect = match WindowRect::parse(body) {
        Ok(value) => value,
        Err(message) => return invalid(message),
    };
    result(
        app.manager
            .driver_command(id, DriverCommand::Window(WindowCommand::Set(rect)))
            .await,
    )
}

fn change(command: WindowCommand) -> MethodRouter<App> {
    post(
        move |State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>| async move {
            if !body.is_object() {
                return invalid("Ожидается объект параметров окна");
            }
            result(
                app.manager
                    .driver_command(id, DriverCommand::Window(command))
                    .await,
            )
        },
    )
}

async fn window(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Handle).await)
}

async fn handles(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.driver_command(id, DriverCommand::Handles).await)
}

async fn switch_window(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Response {
    let Some(handle) = body["handle"].as_str() else {
        return invalid("Требуется строка handle");
    };
    result(
        app.manager
            .driver_command(id, DriverCommand::Switch(handle.to_owned()))
            .await,
    )
}

async fn new_window(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Response {
    let Some(options) = body.as_object() else {
        return invalid("Ожидается объект параметров окна");
    };
    let separate = options.get("type").and_then(Value::as_str) == Some("window");
    result(
        app.manager
            .driver_command(id, DriverCommand::NewWindow { separate })
            .await,
    )
}

async fn close_window(State(app): State<App>, Path(id): Path<Uuid>) -> Response {
    result(app.manager.close_driver_window(id).await)
}
