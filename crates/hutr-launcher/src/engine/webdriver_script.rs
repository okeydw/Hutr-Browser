use super::{dom_function, Browser, DriverError};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

const WINDOW: &str = "window-fcc6-11e5-b4f8-330a88ab9d7f";
const FRAME: &str = "frame-075b-4da1-b6ba-e579c2d3230a";
const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";
const SHADOW: &str = "shadow-6066-11e4-a52e-4f735466cecf";

struct Script<'a> {
    browser: &'a Browser,
    session: &'a str,
    frame: &'a str,
    world: i64,
    group: String,
}

impl Drop for Script<'_> {
    fn drop(&mut self) {
        if self.group.is_empty() { return; }
        let cdp = &self.browser.cdp;
        if let Ok((_, frame)) = cdp.encode_command(Some(self.session), "Runtime.releaseObjectGroup", json!({"objectGroup":self.group})) {
            let _ = cdp.tx.try_send(frame);
        }
    }
}

fn object_id(remote: &Value) -> Result<&str> {
    remote["objectId"]
        .as_str()
        .context("Chromium не вернул ссылку на объект")
}

fn js_error(message: &str) -> anyhow::Error {
    DriverError::new("javascript error", message).into()
}

fn runtime_result(reply: Value) -> Result<Value> {
    if let Some(exception) = reply.get("exceptionDetails") {
        return Err(js_error(
            exception["exception"]["description"]
                .as_str()
                .or(exception["text"].as_str())
                .unwrap_or("Ошибка при выполнении JavaScript"),
        ));
    }
    Ok(reply["result"].clone())
}

fn check_dom(result: &Value) -> Result<()> {
    if let Some(code) = result["error"].as_str() {
        return Err(DriverError::new(code, result["message"].as_str().unwrap_or(code)).into());
    }
    Ok(())
}

fn references(
    value: &Value,
    path: &mut Vec<String>,
    found: &mut Vec<(Vec<String>, Value)>,
) -> Result<()> {
    if let Some(obj) = value.as_object() {
        for (key, kind) in [
            (ELEMENT, "element"),
            (SHADOW, "shadow"),
            (WINDOW, "window"),
            (FRAME, "frame"),
        ] {
            if let Some(id) = obj.get(key) {
                let id = id.as_str().ok_or_else(|| {
                    DriverError::new(
                        "invalid argument",
                        "Идентификатор ссылки WebDriver должен быть строкой",
                    )
                })?;
                found.push((path.clone(), json!({(kind):id})));
                return Ok(());
            }
        }
        for (key, child) in obj {
            path.push(key.clone());
            references(child, path, found)?;
            path.pop();
        }
    } else if let Some(list) = value.as_array() {
        for (index, child) in list.iter().enumerate() {
            path.push(index.to_string());
            references(child, path, found)?;
            path.pop();
        }
    }
    Ok(())
}

impl Script<'_> {
    async fn call(
        &self,
        receiver: Option<&str>,
        function: &str,
        args: Vec<Value>,
        by_value: bool,
    ) -> Result<Value> {
        let mut params = json!({"functionDeclaration":function, "arguments":args,
            "returnByValue":by_value, "awaitPromise":true, "objectGroup":self.group});
        if let Some(id) = receiver {
            params["objectId"] = json!(id);
        } else {
            params["executionContextId"] = json!(self.world);
        }
        runtime_result(
            self.browser
                .cdp
                .call(Some(self.session), "Runtime.callFunctionOn", params)
                .await?,
        )
    }

    async fn transfer_node(&self, node: &Value, isolated: bool) -> Result<Value> {
        let description = self
            .browser
            .cdp
            .call(
                Some(self.session),
                "DOM.describeNode",
                json!({"objectId":object_id(node)?,"depth":0}),
            )
            .await?;
        let mut params =
            json!({"backendNodeId":description["node"]["backendNodeId"],"objectGroup":self.group});
        if isolated {
            params["executionContextId"] = json!(self.world);
        }
        let resolved = self
            .browser
            .cdp
            .call(Some(self.session), "DOM.resolveNode", params)
            .await?;
        Ok(resolved["object"].clone())
    }

    async fn window_handles(&self, receiver: &str, function: &str) -> Result<Vec<String>> {
        let reply = self
            .browser
            .cdp
            .call(
                Some(self.session),
                "Runtime.callFunctionOn",
                json!({
                    "objectId":receiver, "functionDeclaration":function, "objectGroup":self.group,
                    "serializationOptions":{"serialization":"deep","maxDepth":2}
                }),
            )
            .await?;
        let remote = runtime_result(reply)?;
        let items = remote["deepSerializedValue"]["value"]
            .as_array()
            .ok_or_else(|| js_error("Chromium не вернул список окон"))?;
        items
            .iter()
            .map(|item| {
                item["value"]["context"]
                    .as_str()
                    .filter(|_| item["type"] == "window")
                    .map(str::to_owned)
                    .ok_or_else(|| js_error("Chromium не распознал окно"))
            })
            .collect()
    }

    async fn input_windows(&self, main: &str) -> Result<(String, Vec<String>)> {
        let array = self
            .call(
                Some(main),
                r#"function(){
            const windows = new Set([top]);
            for (const w of windows) {
                for (let i=0, len=w.length; i<len; ++i) {
                    const child=w[i];
                    if (child && !child.closed) windows.add(child);
                }
            }
            return Array.from(windows);
        }"#,
                vec![],
                false,
            )
            .await?;
        let id = object_id(&array)?;
        let handles = self.window_handles(id, "function(){return this}").await?;
        Ok((id.to_owned(), handles))
    }

    async fn output_windows(&self, packed: &str, paths: &[Value], value: &mut Value) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let ids = self
            .window_handles(packed, "function(){return this.windows}")
            .await?;
        if ids.len() != paths.len() {
            return Err(js_error("Список окон изменился"));
        }
        let tabs = self.browser.window_handles().await?;
        let tree = if ids.iter().any(|id| !tabs.contains(id)) {
            self.browser
                .cdp
                .call(Some(self.session), "Page.getFrameTree", json!({}))
                .await?
        } else {
            Value::Null
        };
        for (handle, group) in ids.iter().zip(paths) {
            let kind = if tabs.contains(handle) {
                WINDOW
            } else if super::webdriver_browser::frame_in_tree(&tree["frameTree"], handle).is_some()
            {
                FRAME
            } else {
                return Err(DriverError::new(
                    "no such frame",
                    "Фрейм закрыт или принадлежит другому окну",
                )
                .into());
            };
            for path in group
                .as_array()
                .context("Некорректный список ссылок на окно")?
            {
                let ptr = path.as_str().context("Некорректный путь к окну")?;
                *value
                    .pointer_mut(ptr)
                    .context("Не найдено окно в результате JavaScript")? = json!({(kind):handle});
            }
        }
        Ok(())
    }

    async fn run(&self, script: &str, args: &[Value], asynchronous: bool) -> Result<Value> {
        let document = self
            .call(None, "function(){return document}", vec![], false)
            .await?;
        let document = self.transfer_node(&document, false).await?;
        let main = object_id(&document)?;
        let valid = self
            .call(
                Some(main),
                "function(){return document === this && globalThis === this.defaultView}",
                vec![],
                true,
            )
            .await?;
        if valid["value"] != true {
            return Err(DriverError::new("no such frame", "Контекст документа изменился").into());
        }
        let mut nodes = Vec::new();
        references(&json!(args), &mut Vec::new(), &mut nodes)?;
        let paths: Vec<_> = nodes.iter().map(|(path, _)| path).collect();
        let mut inputs = vec![json!({"value":args}), json!({"value":paths})];
        let mut windows = None;
        for (_, mut arg) in nodes {
            if let Some(handle) = arg["window"].as_str().or_else(|| arg["frame"].as_str()) {
                if windows.is_none() {
                    windows = Some(self.input_windows(main).await?);
                }
                let (array, handles) = windows.as_ref().context("Нет доступных окон")?;
                let top = arg["window"].is_string();
                let index = handles
                    .iter()
                    .enumerate()
                    .find_map(|(i, id)| (id == handle && (i == 0) == top).then_some(i))
                    .ok_or_else(|| {
                        if top {
                            DriverError::new("no such window", "Окно недоступно в текущей вкладке")
                        } else {
                            DriverError::new("no such frame", "Фрейм недоступен в текущей вкладке")
                        }
                    })?;
                let window = self
                    .call(
                        Some(array),
                        "function(i){return this[i]}",
                        vec![json!({"value":index})],
                        false,
                    )
                    .await?;
                inputs.push(json!({"objectId":object_id(&window)?}));
                continue;
            }
            arg["context"] = json!(self.frame);
            let reference = self
                .call(
                    None,
                    &dom_function(),
                    vec![json!({"value":"resolve"}), json!({"value":arg})],
                    false,
                )
                .await?;
            let id = object_id(&reference)?;
            let error = self
                .call(
                    Some(id),
                    "function(){return {error:this.error,message:this.message}}",
                    vec![],
                    true,
                )
                .await?;
            check_dom(&error["value"])?;
            let node = self
                .call(Some(id), "function(){return this.value}", vec![], false)
                .await?;
            let main_node = self.transfer_node(&node, false).await?;
            inputs.push(json!({"objectId":object_id(&main_node)?}));
        }
        let arguments = self.call(Some(main), r#"function(args,paths,...nodes){
            for(let i=0;i<paths.length;i++){
                const path=paths[i]; let parent=args;
                for(let j=0;j<path.length-1;j++)parent=parent[path[j]];
                Object.defineProperty(parent,path[path.length-1],{value:nodes[i],enumerable:true,writable:true,configurable:true});
            }
            return args;
        }"#, inputs, false).await?;
        let mode = if asynchronous {
            r#"new Promise((resolve,reject)=>{
                const result=fn.apply(globalThis,[...this,resolve]);
                if (result != null && typeof result.then === 'function') Promise.resolve(result).then(resolve,reject);
            })"#
        } else {
            "fn.apply(globalThis,this)"
        };
        let invoke = format!("async function(){{ const fn = function(){{\n{script}\n}}; const value=await ({mode}); return ({})(value); }}", include_str!("webdriver_script.js"));
        let limit = Duration::from_millis(self.browser.driver_timeouts.lock().unwrap().script);
        let params = json!({"functionDeclaration":invoke, "objectId":object_id(&arguments)?,
            "returnByValue":false,"awaitPromise":true,"objectGroup":self.group});
        let call = self.browser.cdp.call_with_timeout(
            Some(self.session),
            "Runtime.callFunctionOn",
            params,
            limit.saturating_add(Duration::from_secs(1)),
        );
        let reply = tokio::time::timeout(limit, call).await.map_err(|_| {
            DriverError::new("script timeout", "Истекло время выполнения JavaScript")
        })??;
        let packed = runtime_result(reply)?;
        let packed_id = object_id(&packed)?;
        let envelope = self.call(Some(packed_id), "function(){return {value:this.value,paths:this.paths,windowPaths:this.windowPaths}}", vec![], true).await?;
        let mut value = envelope["value"]["value"].clone();
        let windows = envelope["value"]["windowPaths"]
            .as_array()
            .context("Некорректный список окон")?;
        self.output_windows(packed_id, windows, &mut value).await?;
        let paths = envelope["value"]["paths"]
            .as_array()
            .context("Некорректный результат JavaScript")?;
        let serialize = format!(
            "function(frame){{return ({})('serialize',{{context:frame,node:this}})}}",
            dom_function()
        );
        for (index, path) in paths.iter().enumerate() {
            let node = self
                .call(
                    Some(packed_id),
                    "function(i){return this.nodes[i]}",
                    vec![json!({"value":index})],
                    false,
                )
                .await?;
            let isolated_node = self.transfer_node(&node, true).await?;
            let result = self
                .call(
                    Some(object_id(&isolated_node)?),
                    &serialize,
                    vec![json!({"value":self.frame})],
                    true,
                )
                .await?;
            check_dom(&result["value"])?;
            let ptr = path.as_str().context("Некорректный путь к узлу")?;
            *value
                .pointer_mut(ptr)
                .context("Не найден узел в результате JavaScript")? =
                result["value"]["value"].clone();
        }
        Ok(value)
    }
}

pub(super) async fn execute(
    browser: &Browser,
    session: &str,
    frame: &str,
    world: i64,
    script: &str,
    args: &[Value],
    asynchronous: bool,
) -> Result<Value> {
    let mut task = Script {
        browser,
        session,
        frame,
        world,
        group: Uuid::new_v4().to_string(),
    };
    let result = task.run(script, args, asynchronous).await;
    let _ = browser
        .cdp
        .call(
            Some(session),
            "Runtime.releaseObjectGroup",
            json!({"objectGroup":task.group}),
        )
        .await;
    task.group.clear();
    result
}
