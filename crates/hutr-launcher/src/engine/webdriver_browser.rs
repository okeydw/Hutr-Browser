use super::{webdriver_keys, webdriver_script, Browser};
use anyhow::{Context, Result};
use serde_json::{json, Value};

#[derive(Debug)]
pub struct DriverError {
    pub code: String,
    pub alert_text: Option<String>,
    message: String,
}

impl DriverError {
    pub fn new(code: &str, message: &str) -> Self {
        Self { code: code.to_owned(), message: message.to_owned(), alert_text: None }
    }
}

impl std::fmt::Display for DriverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}

impl std::error::Error for DriverError {}

pub(super) fn dom_function() -> &'static str {
    concat!("async function(command, args) {\n", include_str!("webdriver_actions.js"), "\n",
        include_str!("webdriver_text.js"), "\n", include_str!("webdriver_dom.js"), "\n}")
}

pub(super) fn frame_in_tree<'a>(tree: &'a Value, frame: &str) -> Option<&'a Value> {
    if tree["frame"]["id"].as_str() == Some(frame) { return tree.get("frame"); }
    tree.get("childFrames")?.as_array()?.iter().find_map(|child| frame_in_tree(child, frame))
}

fn checked_envelope(reply: &Value) -> Result<&Value> {
    if let Some(code) = reply["error"].as_str() {
        return Err(DriverError::new(code, reply["message"].as_str().unwrap_or(code)).into());
    }
    Ok(reply)
}

impl Browser {
    pub(super) async fn set_driver_permission(&self, session: &str, name: &str, state: &str) -> Result<Value> {
        let reply = self.cdp.call(Some(session), "Page.getFrameTree", json!({})).await?;
        let tree = &reply["frameTree"];
        let top = &tree["frame"];
        let selected = self.driver_frame.lock().unwrap().clone();
        let current = match selected {
            Some(id) => frame_in_tree(tree, &id).ok_or_else(|| DriverError::new("no such frame", "Выбранный фрейм закрыт"))?,
            None => top,
        };
        let origin = |frame: &Value| {
            frame["securityOrigin"].as_str().and_then(|value| hutr_core::model::web_url(value).ok())
                .map(|url| url.origin().ascii_serialization())
                .ok_or_else(|| DriverError::new("invalid argument", "У документа нет HTTP(S) origin для разрешения"))
        };
        self.cdp.call(None, "Browser.setPermission", json!({
            "permission":{"name":name}, "setting":state, "origin":origin(top)?, "embeddedOrigin":origin(current)?
        })).await?;
        Ok(Value::Null)
    }

    pub(super) async fn driver_world(&self, session: &str) -> Result<(String, i64)> {
        let tree = self.cdp.call(Some(session), "Page.getFrameTree", json!({})).await?;
        let selected = self.driver_frame.lock().unwrap().clone();
        let frame = selected.as_deref().or(tree["frameTree"]["frame"]["id"].as_str())
            .context("Chromium не вернул текущий фрейм")?;
        if frame_in_tree(&tree["frameTree"], frame).is_none() {
            return Err(DriverError::new("no such frame", "Выбранный фрейм больше не доступен").into());
        }
        let world = self.cdp.call(Some(session), "Page.createIsolatedWorld",
            json!({"frameId":frame,"worldName":"hutr-webdriver-dom"})).await?;
        Ok((frame.to_owned(), world["executionContextId"].as_i64().context("Chromium не вернул контекст DOM")?))
    }

    async fn dom_reply(&self, session: &str, world: i64, command: &str, args: Value) -> Result<Value> {
        let output = self.cdp.call(Some(session), "Runtime.callFunctionOn", json!({
            "executionContextId":world,"functionDeclaration":dom_function(),
            "arguments":[{"value":command},{"value":args}],"awaitPromise":true,"returnByValue":true
        })).await?;
        if output.get("exceptionDetails").is_some() {
            return Err(DriverError::new("javascript error", "Chromium не выполнил операцию с DOM").into());
        }
        Ok(checked_envelope(&output["result"]["value"])?.clone())
    }

    pub(super) async fn dom_command(&self, session: &str, command: &str, mut args: Value) -> Result<Value> {
        let (frame, world) = self.driver_world(session).await?;
        if matches!(command, "computedrole" | "computedlabel") {
            let node = self.describe_element(session, world, &frame, &args["element"]).await?;
            let backend = node["backendNodeId"].as_i64().context("Chromium не вернул идентификатор DOM-узла")?;
            let tree = self.cdp.call(Some(session), "Accessibility.getPartialAXTree",
                json!({"backendNodeId":backend,"fetchRelatives":false})).await?;
            let ax = tree["nodes"].as_array().context("Chromium не вернул дерево доступности")?
                .iter().find(|item| item["backendDOMNodeId"].as_i64() == Some(backend));
            let (field, fallback) = if command == "computedrole" { ("role", "none") } else { ("name", "") };
            return Ok(json!(ax.and_then(|item| item[field]["value"].as_str()).unwrap_or(fallback)));
        }
        if command == "property" {
            return webdriver_script::execute(self, session, &frame, world, "return arguments[0][arguments[1]]",
                &[json!({"element-6066-11e4-a52e-4f735466cecf":args["element"]}), args["name"].clone()], false).await;
        }
        if command == "actions" && args["action"] == "keys" {
            self.driver_uploads.lock().unwrap().attach(&mut args)?;
            webdriver_keys::validate_keys(args["text"].as_str().context("Нет строки для ввода")?)?;
        }
        args["context"] = json!(frame);
        let result = self.dom_reply(session, world, command, args).await?;
        if command == "screenshot" {
            let clip = result.get("clip").context("Не указана область снимка элемента")?;
            let screenshot = self.cdp.call(Some(session), "Page.captureScreenshot", json!({
                "format":"png", "fromSurface":true, "clip":clip, "captureBeyondViewport":false
            })).await;
            let failure = || DriverError::new("unable to capture screen", "Chromium не вернул снимок элемента");
            let mut screenshot = screenshot.map_err(|_| failure())?;
            if !screenshot["data"].is_string() { return Err(failure().into()); }
            return Ok(screenshot["data"].take());
        }
        if let Some(value) = result.get("value") { return Ok(value.clone()); }
        let input = &result["input"];
        match input["kind"].as_str() {
            Some("click") => {
                let x = input["x"].as_f64().context("Нет координаты клика по горизонтали")?;
                let y = input["y"].as_f64().context("Нет координаты клика по вертикали")?;
                let modifiers = self.element_modifiers(session, false).await;
                self.cdp.call(Some(session), "Input.dispatchMouseEvent", json!({"type":"mouseMoved","x":x,"y":y,"modifiers":modifiers})).await?;
                for (event, buttons) in [("mousePressed", 1), ("mouseReleased", 0)] {
                    self.cdp.call(Some(session), "Input.dispatchMouseEvent", json!({
                        "type":event,"x":x,"y":y,"button":"left","buttons":buttons,"clickCount":1,"modifiers":modifiers
                    })).await?;
                }
            }
            Some("keys") => {
                let text = input["text"].as_str().context("Нет текста для ввода")?;
                let modifiers = self.element_modifiers(session, true).await;
                webdriver_keys::send_keys(self, session, text, modifiers).await?;
            }
            _ => anyhow::bail!("Chromium вернул неожиданный результат операции с DOM"),
        }
        Ok(Value::Null)
    }

    async fn describe_element(&self, session: &str, world: i64, frame: &str, element: &Value) -> Result<Value> {
        let declaration = format!("async function(args) {{const r=await ({})('resolve', args); return r.error ? JSON.stringify(r) : r.value}}", dom_function());
        let reply = self.cdp.call(Some(session), "Runtime.callFunctionOn", json!({
            "executionContextId":world,"functionDeclaration":declaration,"awaitPromise":true,
            "arguments":[{"value":{"context":frame,"element":element}}]
        })).await?;
        if let Some(message) = reply["result"]["value"].as_str() {
            checked_envelope(&serde_json::from_str(message)?)?;
        }
        let object = reply["result"]["objectId"].as_str().context("Chromium не вернул ссылку на DOM-узел")?;
        let description = self.cdp.call(Some(session), "DOM.describeNode", json!({"objectId":object})).await;
        let _ = self.cdp.call(Some(session), "Runtime.releaseObject", json!({"objectId":object})).await;
        Ok(description?["node"].take())
    }

    pub(super) async fn switch_frame(&self, session: &str, id: Value) -> Result<Value> {
        if id.is_null() {
            *self.driver_frame.lock().unwrap() = None;
            return Ok(Value::Null);
        }
        let (frame, world) = self.driver_world(session).await?;
        let reference = self.dom_reply(session, world, "frame", json!({"context":frame,"id":id})).await?;
        let missing = || DriverError::new("no such frame", "Дочерний фрейм больше не доступен");
        let child = self.describe_element(session, world, &frame, &reference["value"]).await.map_err(|error| {
            if error.downcast_ref::<DriverError>().is_some_and(|e| matches!(e.code.as_str(), "no such element" | "stale element reference")) {
                missing().into()
            } else {
                error
            }
        })?;
        let target = child["frameId"].as_str().ok_or_else(missing)?;
        let tree = self.cdp.call(Some(session), "Page.getFrameTree", json!({})).await?;
        if frame_in_tree(&tree["frameTree"], target).is_none() {
            return Err(DriverError::new("unsupported operation", "Этот фрейм находится в отдельном процессе Chromium").into());
        }
        *self.driver_frame.lock().unwrap() = Some(target.to_owned());
        Ok(Value::Null)
    }

    pub(super) async fn parent_frame(&self, session: &str) -> Result<Value> {
        let selected = self.driver_frame.lock().unwrap().clone();
        if let Some(frame) = selected {
            let tree = self.cdp.call(Some(session), "Page.getFrameTree", json!({})).await?;
            let current = frame_in_tree(&tree["frameTree"], &frame)
                .ok_or_else(|| DriverError::new("no such frame", "Выбранный фрейм закрыт"))?;
            *self.driver_frame.lock().unwrap() = current["parentId"].as_str()
                .filter(|id| Some(*id) != tree["frameTree"]["frame"]["id"].as_str()).map(str::to_owned);
        }
        Ok(Value::Null)
    }
}
