use super::{invalid, result};
use crate::{
    engine::{AlertCommand, DriverCommand},
    api::App,
};
use axum::{
    extract::{Path, State},
    routing::{get, post, MethodRouter},
    Json, Router,
};
use serde_json::Value;
use uuid::Uuid;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/session/{id}/alert/text",
            get(|State(app): State<App>, Path(id): Path<Uuid>| async move {
                result(
                    app.manager
                        .driver_command(id, DriverCommand::Alert(AlertCommand::Read))
                        .await,
                )
            })
            .post(
                |State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>| async move {
                    let Some(text) = body["text"].as_str() else {
                        return invalid("Требуется строка text");
                    };
                    result(
                        app.manager
                            .driver_command(
                                id,
                                DriverCommand::Alert(AlertCommand::Type(text.into())),
                            )
                            .await,
                    )
                },
            ),
        )
        .route("/session/{id}/alert/accept", respond(true))
        .route("/session/{id}/alert/dismiss", respond(false))
}

fn respond(accept: bool) -> MethodRouter<App> {
    post(
        move |State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>| async move {
            if !body.is_object() {
                return invalid("Ожидается объект параметров диалога");
            }
            let action = if accept {
                AlertCommand::Accept
            } else {
                AlertCommand::Dismiss
            };
            result(
                app.manager
                    .driver_command(id, DriverCommand::Alert(action))
                    .await,
            )
        },
    )
}
