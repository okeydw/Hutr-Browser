use super::{invalid, result};
use crate::{api::App, engine::DriverCommand};
use axum::{extract::{Path, State}, routing::{get, post, MethodRouter}, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
struct ContextPath {
    id: Uuid,
    element: Option<String>,
    shadow: Option<String>,
    name: Option<String>,
}

impl ContextPath {
    fn args(&self) -> Value {
        let mut args = json!({});
        if let Some(element) = &self.element { args["element"] = json!(element); }
        if let Some(shadow) = &self.shadow { args["shadow"] = json!(shadow); }
        if let Some(name) = &self.name { args["name"] = json!(name); }
        args
    }
}

fn find(many: bool) -> MethodRouter<App> {
    post(move |State(app): State<App>, Path(path): Path<ContextPath>, Json(body): Json<Value>| async move {
        let (Some(using), Some(value)) = (body["using"].as_str(), body["value"].as_str()) else {
            return invalid("Для поиска нужны строковые поля using и value");
        };
        let mut args = path.args();
        args["using"] = json!(using);
        args["value"] = json!(value);
        args["many"] = json!(many);
        result(app.manager.driver_command(path.id, DriverCommand::Dom("find", args)).await)
    })
}

fn read(command: &'static str) -> MethodRouter<App> {
    get(move |State(app): State<App>, Path(path): Path<ContextPath>| async move {
        result(app.manager.driver_command(path.id, DriverCommand::Dom(command, path.args())).await)
    })
}

fn action(action: &'static str) -> MethodRouter<App> {
    post(move |State(app): State<App>, Path(path): Path<ContextPath>, Json(body): Json<Value>| async move {
        let mut args = path.args();
        args["action"] = json!(action);
        if action == "keys" {
            let Some(text) = body["text"].as_str() else { return invalid("Требуется строка text") };
            args["text"] = json!(text);
        }
        result(app.manager.driver_command(path.id, DriverCommand::Dom("actions", args)).await)
    })
}

pub(super) fn routes() -> Router<App> {
    let session = Router::new()
        .route("/se/file", post(upload).layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024)))
        .route("/element", find(false))
        .route("/element/active", read("active"))
        .route("/elements", find(true))
        .route("/element/{element}/element", find(false))
        .route("/element/{element}/elements", find(true))
        .route("/shadow/{shadow}/element", find(false))
        .route("/shadow/{shadow}/elements", find(true))
        .route("/element/{element}/text", read("text"))
        .route("/element/{element}/name", read("name"))
        .route("/element/{element}/rect", read("rect"))
        .route("/element/{element}/screenshot", read("screenshot"))
        .route("/element/{element}/computedrole", read("computedrole"))
        .route("/element/{element}/computedlabel", read("computedlabel"))
        .route("/element/{element}/selected", read("selected"))
        .route("/element/{element}/enabled", read("enabled"))
        .route("/element/{element}/shadow", read("shadow"))
        .route("/element/{element}/attribute/{name}", read("attribute"))
        .route("/element/{element}/property/{name}", read("property"))
        .route("/element/{element}/css/{name}", read("css"))
        .route("/element/{element}/click", action("click"))
        .route("/element/{element}/clear", action("clear"))
        .route("/element/{element}/value", action("keys"))
        .route("/frame", post(|State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>| async move {
            let Some(frame) = body.get("id") else { return invalid("Требуется поле id") };
            result(app.manager.driver_command(id, DriverCommand::Frame(frame.clone())).await)
        }))
        .route("/frame/parent", post(|State(app): State<App>, Path(id): Path<Uuid>| async move {
            result(app.manager.driver_command(id, DriverCommand::ParentFrame).await)
        }))
        .route("/execute/sync", execute(false))
        .route("/execute/async", execute(true))
        .route("/timeouts", get(|State(app): State<App>, Path(id): Path<Uuid>| async move {
            result(app.manager.driver_command(id, DriverCommand::GetTimeouts).await)
        }).post(|State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>| async move {
            result(app.manager.driver_command(id, DriverCommand::SetTimeouts(body)).await)
        }));
    Router::new().nest("/session/{id}", session)
}

#[derive(Deserialize)]
struct FileUpload {
    file: String,
}

async fn upload(
    State(app): State<App>,
    Path(id): Path<Uuid>,
    body: Result<Json<FileUpload>, axum::extract::rejection::JsonRejection>,
) -> axum::response::Response {
    let Ok(Json(body)) = body else {
        return invalid("Требуется строка file, размер запроса до 6 МиБ");
    };
    result(app.manager.driver_command(id, DriverCommand::Upload(body.file)).await)
}

fn execute(asynchronous: bool) -> MethodRouter<App> {
    post(move |State(app): State<App>, Path(id): Path<Uuid>, Json(body): Json<Value>| async move {
        let (Some(script), Some(args)) = (body["script"].as_str(), body["args"].as_array()) else {
            return invalid("Требуются строка script и массив args");
        };
        let command = DriverCommand::Execute { script:script.to_owned(), args:args.clone(), asynchronous };
        result(app.manager.driver_command(id, command).await)
    })
}
