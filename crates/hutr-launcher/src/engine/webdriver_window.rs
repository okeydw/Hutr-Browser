use super::{Browser, DriverError, NoSuchWindow};
use anyhow::{Context, Result};
use futures_util::{stream, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::{sleep, timeout, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct WindowRect {
    x: Option<i32>,
    y: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
}

impl WindowRect {
    pub fn parse(body: Value) -> Result<Self, &'static str> {
        if !body.is_object() {
            return Err("Ожидается объект с размерами или положением окна");
        }
        let rect: Self = serde_json::from_value(body)
            .map_err(|_| "Укажите целые координаты и неотрицательные размеры окна")?;
        if rect.width.into_iter().chain(rect.height).any(|n| n > 8192) {
            return Err("Размеры окна Hutr не должны превышать 8192 пикселя");
        }
        Ok(rect)
    }

    fn adjusted_size(&self, actual: &Bounds) -> Option<Value> {
        let (width, height) = (self.width?, self.height?);
        if (width, height) == (actual.width, actual.height) || actual.window_state != "normal" {
            return None;
        }
        let compensate = |requested: u32, observed: u32| {
            if requested.abs_diff(observed) > 4 {
                return None;
            }
            (requested * 2)
                .checked_sub(observed)
                .filter(|n| (1..=8192).contains(n))
        };
        let width = compensate(width, actual.width)?;
        let height = compensate(height, actual.height)?;
        Some(json!({"width":width,"height":height}))
    }

    fn bounds(&self) -> Value {
        let mut bounds = json!({});
        if let (Some(x), Some(y)) = (self.x, self.y) {
            bounds["left"] = json!(x);
            bounds["top"] = json!(y);
        }
        if let (Some(width), Some(height)) = (self.width, self.height) {
            bounds["width"] = json!(width);
            bounds["height"] = json!(height);
        }
        bounds
    }
}

#[derive(Clone, Copy)]
pub enum WindowCommand {
    Read,
    Set(WindowRect),
    Maximize,
    Minimize,
    Fullscreen,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bounds {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    window_state: String,
}

impl Bounds {
    fn rect(&self) -> Value {
        json!({"x": self.left, "y": self.top, "width": self.width, "height": self.height})
    }
}

impl Browser {
    async fn top_window_name(&self, handle: &str) -> Result<String> {
        let session = self.tab(Some(handle)).await?;
        let tree = self
            .cdp
            .call(Some(&session), "Page.getFrameTree", json!({}))
            .await?;
        let top = &tree["frameTree"]["frame"];
        if let Some(name) = top["name"].as_str() {
            return Ok(name.to_owned());
        }
        let frame = top["id"].as_str().context("У окна нет главного фрейма")?;
        let world = self
            .cdp
            .call(
                Some(&session),
                "Page.createIsolatedWorld",
                json!({"frameId":frame, "worldName":"hutr-webdriver-dom"}),
            )
            .await?;
        let context = world["executionContextId"]
            .as_i64()
            .context("Нет контекста окна")?;
        let name = self.eval(&session, "window.name", Some(context)).await?;
        name.as_str()
            .map(str::to_owned)
            .context("Не удалось прочитать имя окна")
    }

    async fn resolve_driver_window(&self, value: &str) -> Result<String> {
        if value.is_empty() {
            return Err(NoSuchWindow.into());
        }
        let mut handles = self.window_handles().await?;
        if handles.iter().any(|id| id == value) {
            return Ok(value.to_owned());
        }
        let active = self.driver_tab.lock().unwrap().clone();
        if let Some(index) = handles.iter().position(|id| id == &active) {
            handles[..=index].rotate_right(1);
        }
        let lookup = stream::iter(handles)
            .map(|handle| async move {
                let name = timeout(Duration::from_millis(500), self.top_window_name(&handle)).await;
                match name {
                    Ok(Ok(name)) if name == value => Some(handle),
                    _ => None,
                }
            })
            .buffered(8)
            .filter_map(std::future::ready);
        tokio::pin!(lookup);
        timeout(Duration::from_secs(2), lookup.next())
            .await
            .ok()
            .flatten()
            .ok_or_else(|| NoSuchWindow.into())
    }

    pub(super) async fn switch_driver_window(&self, value: &str) -> Result<Value> {
        let handle = self.resolve_driver_window(value).await?;
        if let Err(error) = self
            .cdp
            .call(None, "Target.activateTarget", json!({"targetId":handle}))
            .await
        {
            if self
                .window_handles()
                .await
                .is_ok_and(|handles| !handles.contains(&handle))
            {
                return Err(NoSuchWindow.into());
            }
            return Err(error);
        }
        *self.driver_tab.lock().unwrap() = handle;
        *self.driver_frame.lock().unwrap() = None;
        Ok(Value::Null)
    }

    async fn apply_bounds(&self, id: i64, changes: Value) -> Result<Bounds> {
        let fields = changes.as_object().context("Ожидаются параметры окна")?;
        self.cdp
            .call(
                None,
                "Browser.setWindowBounds",
                json!({"windowId":id, "bounds":changes}),
            )
            .await?;
        let until = Instant::now() + Duration::from_secs(2);
        let mut previous = Value::Null;
        let mut stable = 0;
        loop {
            let mut reply = self
                .cdp
                .call(None, "Browser.getWindowBounds", json!({"windowId":id}))
                .await?;
            let actual = &reply["bounds"];
            let matches = fields.iter().all(|(key, value)| actual[key] == *value);
            if !fields.contains_key("windowState") {
                if *actual == previous {
                    stable += 1;
                } else {
                    stable = 0;
                    previous = actual.clone();
                }
            }
            if matches || stable >= 3 || Instant::now() >= until {
                if !matches && changes.get("windowState").is_some() {
                    return Err(DriverError::new(
                        "unsupported operation",
                        "Оконная система не применила запрошенное состояние",
                    )
                    .into());
                }
                return Ok(serde_json::from_value(reply["bounds"].take())?);
            }
            sleep(Duration::from_millis(25)).await;
        }
    }

    #[cfg(any(not(windows), test))]
    pub(crate) async fn show_chromium_window(&self) -> Result<()> {
        let handles = self.window_handles().await?;
        let mut selected = handles.first().context("У профиля нет окна")?;
        for handle in &handles {
            let session = self.tabs.lock().unwrap().get(handle).cloned();
            if let Some(session) = session {
                let visible = self.cdp.call_with_timeout(Some(&session), "Runtime.evaluate",
                    json!({"expression":"document.visibilityState === 'visible'", "returnByValue":true, "throwOnSideEffect":true}),
                    Duration::from_millis(100)).await;
                if visible.is_ok_and(|reply| reply["result"]["value"] == true) {
                    selected = handle;
                    break;
                }
            }
        }
        let info = self
            .cdp
            .call(
                None,
                "Browser.getWindowForTarget",
                json!({"targetId":selected}),
            )
            .await?;
        if info["bounds"]["windowState"] == "minimized" {
            let id = info["windowId"]
                .as_i64()
                .context("Нет идентификатора окна")?;
            self.apply_bounds(id, json!({"windowState":"normal"}))
                .await?;
        }
        self.cdp
            .call(None, "Target.activateTarget", json!({"targetId":selected}))
            .await?;
        Ok(())
    }

    #[cfg(not(windows))]
    pub async fn show_window(&self) -> Result<()> {
        self.show_chromium_window().await
    }

    pub(super) async fn driver_window(&self, command: WindowCommand) -> Result<Value> {
        let handle = self.current_window().await?;
        let operation = async {
            let mut info = self
                .cdp
                .call(
                    None,
                    "Browser.getWindowForTarget",
                    json!({"targetId":handle}),
                )
                .await?;
            let id = info["windowId"]
                .as_i64()
                .context("Chromium не вернул идентификатор окна")?;
            let mut current: Bounds = serde_json::from_value(info["bounds"].take())?;
            let changes = match command {
                WindowCommand::Read => return Ok(current.rect()),
                WindowCommand::Set(rect) => rect.bounds(),
                WindowCommand::Maximize => json!({"windowState":"maximized"}),
                WindowCommand::Minimize => json!({"windowState":"minimized"}),
                WindowCommand::Fullscreen => json!({"windowState":"fullscreen"}),
            };
            if changes["windowState"] == current.window_state {
                return Ok(current.rect());
            }
            if current.window_state != "normal" {
                current = self
                    .apply_bounds(id, json!({"windowState":"normal"}))
                    .await?;
            }
            if changes.as_object().is_some_and(|fields| !fields.is_empty()) {
                current = self.apply_bounds(id, changes).await?;
                if let WindowCommand::Set(rect) = command {
                    if let Some(adjusted) = rect.adjusted_size(&current) {
                        current = self.apply_bounds(id, adjusted).await?;
                    }
                }
            }
            Ok(current.rect())
        }
        .await;
        if operation.is_err()
            && self
                .window_handles()
                .await
                .is_ok_and(|handles| !handles.contains(&handle))
        {
            return Err(NoSuchWindow.into());
        }
        operation
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/webdriver_window.rs"]
mod tests;
