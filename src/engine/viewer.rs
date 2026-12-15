use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::Cursor;

#[derive(Clone)]
pub(crate) struct Tab {
    pub id: String,
    pub title: String,
}

#[derive(Default)]
pub(super) struct Tabs {
    entries: Vec<(String, Tab)>,
    last_title: Option<(String, std::time::Instant)>,
}

impl Tabs {
    pub(super) fn update(&mut self, method: &str, params: &Value) {
        let session = params["sessionId"].as_str().unwrap_or_default();
        if method == "Target.detachedFromTarget" {
            self.entries.retain(|(owner, _)| owner != session);
            return;
        }
        let info = &params["targetInfo"];
        let Some(id) = info["targetId"].as_str() else {
            return;
        };
        let raw = info["title"].as_str().unwrap_or_default().trim();
        let title = if raw.starts_with("data:") || raw == "about:blank" || info["url"] == raw {
            String::new()
        } else {
            raw.chars().filter(|c| !c.is_control()).take(120).collect()
        };
        if let Some((owner, tab)) = self.entries.iter_mut().find(|(_, tab)| tab.id == id) {
            if !session.is_empty() {
                *owner = session.to_owned();
            }
            if !title.is_empty() {
                tab.title = title;
            }
        } else if method == "Target.attachedToTarget" && !session.is_empty() {
            self.entries.push((
                session.to_owned(),
                Tab {
                    id: id.to_owned(),
                    title,
                },
            ));
        }
    }
}

pub(crate) enum Input {
    Move(f32, f32, bool),
    Button(f32, f32, bool),
    Wheel(f32, f32, f32, f32),
    Text(String),
    Key(&'static str, u8, bool),
}

pub(crate) struct Snapshot {
    pub target: String,
    pub tabs: Vec<Tab>,
    pub viewport: [f32; 2],
    pub jpeg: Arc<str>,
}

impl Snapshot {
    pub(crate) fn pixels(&self) -> Result<image::RgbImage> {
        let data = &*self.jpeg;
        ensure!(data.len() <= 8 * 1024 * 1024, "Кадр слишком большой");
        let mut reader = image::ImageReader::with_format(
            Cursor::new(STANDARD.decode(data)?),
            image::ImageFormat::Jpeg,
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(1920);
        limits.max_image_height = Some(1200);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        Ok(reader.decode()?.into_rgb8())
    }
}

impl Browser {
    async fn viewer_title(&self, session: &str) {
        let Some(tabs) = &self.viewer_tabs else {
            return;
        };
        {
            let mut tabs = tabs.lock().unwrap();
            if tabs.last_title.as_ref().is_some_and(|(owner, when)| {
                owner == session && when.elapsed() < Duration::from_millis(300)
            }) {
                return;
            }
            tabs.last_title = Some((session.to_owned(), std::time::Instant::now()));
        }
        let Ok(value)=self.cdp.call_with_timeout(Some(session),"Runtime.evaluate",json!({
            "expression":"document.title.slice(0, 120)", "throwOnSideEffect":true,"silent":true,"timeout":100
        }),Duration::from_millis(250)).await else {return};
        let Some(raw) = value["result"]["value"].as_str() else {
            return;
        };
        if let Some((_, tab)) = tabs
            .lock()
            .unwrap()
            .entries
            .iter_mut()
            .find(|(owner, _)| owner == session)
        {
            tab.title = raw
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect();
        }
    }

    fn viewer_pages(&self) -> Vec<Tab> {
        let ready = self.tabs.lock().unwrap();
        let mut pages: Vec<_> = self
            .viewer_tabs
            .as_ref()
            .map(|viewer| {
                viewer
                    .lock()
                    .unwrap()
                    .entries
                    .iter()
                    .filter(|(owner, tab)| ready.get(&tab.id) == Some(owner))
                    .map(|(_, tab)| tab.clone())
                    .collect()
            })
            .unwrap_or_default();
        for id in ready.keys() {
            if !pages.iter().any(|page| page.id == *id) {
                pages.push(Tab {
                    id: id.clone(),
                    title: String::new(),
                });
            }
        }
        pages
    }

    pub(crate) async fn viewer_activate(&self, id: &str) -> Result<()> {
        ensure!(self.has_target(id), "Вкладка закрыта");
        self.cdp
            .call(None, "Target.activateTarget", json!({"targetId":id}))
            .await?;
        *self.driver_tab.lock().unwrap() = id.to_owned();
        Ok(())
    }

    pub(crate) async fn viewer_close(&self, id: &str) -> Result<Option<String>> {
        let pages = self.viewer_pages();
        let index = pages
            .iter()
            .position(|tab| tab.id == id)
            .context("Вкладка закрыта")?;
        let current = self.default_target();
        self.cdp
            .call(None, "Target.closeTarget", json!({"targetId":id}))
            .await?;
        timeout(Duration::from_secs(5), self.wait_for_tab_close(id))
            .await
            .context("Chromium не подтвердил закрытие вкладки")?;
        if let Some(current) = current.filter(|s| s != id && self.has_target(s)) {
            return Ok(Some(current));
        }
        let next = pages
            .iter()
            .skip(index + 1)
            .chain(pages[..index].iter().rev())
            .find(|tab| self.has_target(&tab.id))
            .map(|tab| tab.id.clone())
            .or_else(|| self.default_target());
        if let Some(next) = &next {
            self.viewer_activate(next).await?;
        }
        Ok(next)
    }

    pub(crate) async fn viewer_open(&self, bytes: Vec<u8>) -> Result<String> {
        let url = format!(
            "data:text/html;charset=utf-8;base64,{}",
            STANDARD.encode(bytes)
        );
        let result = self
            .cdp
            .call(None, "Target.createTarget", json!({"url":"about:blank"}))
            .await?;
        let target = result["targetId"]
            .as_str()
            .context("Не удалось создать вкладку")?;
        let open = async {
            let session = self.tab(Some(target)).await?;
            let result = self
                .cdp
                .call(Some(&session), "Page.navigate", json!({"url":url}))
                .await?;
            ensure!(result["errorText"].is_null(), "Chromium не открыл HTML");
            self.viewer_activate(target).await?;
            Ok::<_, anyhow::Error>(target.to_owned())
        }
        .await;
        if open.is_err() {
            let _ = self
                .cdp
                .call(None, "Target.closeTarget", json!({"targetId":target}))
                .await;
        }
        open
    }

    pub(crate) async fn viewer_frame(
        &self,
        target: Option<String>,
        input: Vec<Input>,
    ) -> Result<Snapshot> {
        ensure!(
            input.is_empty() || target.is_some(),
            "Сначала выберите вкладку"
        );
        let target = target
            .or_else(|| self.default_target())
            .context("Нет вкладок")?;
        let session = self
            .tabs
            .lock()
            .unwrap()
            .get(&target)
            .cloned()
            .context("Вкладка закрыта")?;
        for event in input {
            let (method, params) = match event {
                Input::Text(text) => ("Input.insertText", json!({"text":text})),
                Input::Key(key, code, shift) => {
                    let mut data = json!({"type":"rawKeyDown","key":key,"code":key,"windowsVirtualKeyCode":code,"modifiers":if shift {8} else {0}});
                    if key == "Enter" {
                        data["type"] = json!("keyDown");
                        data["text"] = json!("\r");
                    }
                    self.cdp
                        .call(Some(&session), "Input.dispatchKeyEvent", data)
                        .await?;
                    (
                        "Input.dispatchKeyEvent",
                        json!({"type":"keyUp","key":key,"code":key,"windowsVirtualKeyCode":code}),
                    )
                }
                Input::Button(x, y, down) => (
                    "Input.dispatchMouseEvent",
                    json!({"type":if down {"mousePressed"} else {"mouseReleased"},"x":x,"y":y,"button":"left","buttons":u8::from(down),"clickCount":1}),
                ),
                Input::Move(x, y, down) => (
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseMoved","x":x,"y":y,"buttons":u8::from(down)}),
                ),
                Input::Wheel(x, y, dx, dy) => (
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":x,"y":y,"deltaX":dx,"deltaY":dy}),
                ),
            };
            self.cdp.call(Some(&session), method, params).await?;
        }
        let metrics = self
            .cdp
            .call(Some(&session), "Page.getLayoutMetrics", json!({}))
            .await?;
        let area = &metrics["cssVisualViewport"];
        let w = area["clientWidth"].as_f64().context("Нет ширины")?;
        let h = area["clientHeight"].as_f64().context("Нет высоты")?;
        ensure!(w > 0. && h > 0., "Окно свёрнуто");
        let scale = (1918. / w).min(1198. / h).min(1.);
        let frame = self
            .cdp
            .call(
                Some(&session),
                "Page.captureScreenshot",
                json!({
                    "format":"jpeg","quality":85,"captureBeyondViewport":false,
                    "clip":{"x":area["pageX"],"y":area["pageY"],"width":w,"height":h,"scale":scale}
                }),
            )
            .await?;
        self.viewer_title(&session).await;
        Ok(Snapshot {
            tabs: self.viewer_pages(),
            target,
            viewport: [w as f32, h as f32],
            jpeg: Arc::from(frame["data"].as_str().context("Нет кадра")?),
        })
    }
}
