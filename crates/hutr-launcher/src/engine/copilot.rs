use super::*;
use crate::copilot::{
    Tab,
    actions::{self, Action, Button, Target},
};

impl Browser {
    pub(crate) async fn shareable_tabs(&self, instance: uuid::Uuid) -> Result<Vec<Tab>> {
        let mut out = vec![];
        for info in self.page_targets().await? {
            let Some(target) = info["targetId"].as_str() else {
                continue;
            };
            let Some(origin) = info["url"].as_str().and_then(actions::origin) else {
                continue;
            };
            if !self.has_target(target) {
                continue;
            }
            let title = info["title"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(90)
                .collect();
            out.push(Tab {
                instance,
                target: target.into(),
                origin,
                title,
            });
        }
        Ok(out)
    }

    pub(crate) async fn shared_frame(&self, tab: &Tab) -> Result<(String, String)> {
        let session = self
            .tabs
            .lock()
            .unwrap()
            .get(&tab.target)
            .cloned()
            .context("Вкладка закрыта")?;
        let tree = self
            .cdp
            .call(Some(&session), "Page.getFrameTree", json!({}))
            .await?;
        let frame = &tree["frameTree"]["frame"];
        ensure!(
            frame["url"].as_str().and_then(actions::origin).as_deref() == Some(tab.origin.as_str()),
            "Сайт изменился. Выберите вкладку повторно"
        );
        Ok((
            session,
            frame["id"].as_str().context("Фрейм недоступен")?.to_owned(),
        ))
    }

    async fn shared_world(&self, tab: &Tab) -> Result<(String, i64)> {
        let (session, frame) = self.shared_frame(tab).await?;
        let world = self
            .cdp
            .call(
                Some(&session),
                "Page.createIsolatedWorld",
                json!({"frameId":frame,"worldName":"hutr-shared-page"}),
            )
            .await?;
        Ok((
            session,
            world["executionContextId"]
                .as_i64()
                .context("Вкладка загружается")?,
        ))
    }

    pub(crate) async fn shared_action(&self, tab: &Tab, action: Action) -> Result<Value> {
        let (session, context) = self.shared_world(tab).await?;
        self.cdp.call(Some(&session), "Page.bringToFront", json!({})).await?;
        timeout(Duration::from_secs(2), async {
            loop {
                let ready = self.eval(&session, "document.visibilityState === 'visible'", Some(context)).await?;
                if ready == true {
                    return Ok::<_, anyhow::Error>(());
                }
                sleep(Duration::from_millis(32)).await;
            }
        }).await.context("Вкладка не стала видимой")??;
        self.run_page_action(&session, context, &tab.origin, action, true).await
    }

    pub(crate) async fn agent_action(&self, tab: Option<&str>, action: Action) -> Result<Value> {
        let session = self.tab(tab).await?;
        if let Action::BrowserNavigate { url } = action {
            ensure!(
                actions::origin(&url).is_some(),
                "Допустимы только адреса HTTP и HTTPS"
            );
            let response = self
                .cdp
                .call(Some(&session), "Page.navigate", json!({"url":url}))
                .await?;
            ensure!(!response["errorText"].is_string(), "Переход не удался");
            return Ok(json!({"ok":true}));
        }
        let tree = self
            .cdp
            .call(Some(&session), "Page.getFrameTree", json!({}))
            .await?;
        let frame = &tree["frameTree"]["frame"];
        let frame_id = frame["id"].as_str().context("Фрейм недоступен")?;
        let origin = frame["url"]
            .as_str()
            .and_then(actions::origin)
            .context("Откройте HTTP или HTTPS страницу перед взаимодействием")?;
        let world = self
            .cdp
            .call(
                Some(&session),
                "Page.createIsolatedWorld",
                json!({"frameId":frame_id,"worldName":"hutr-shared-page"}),
            )
            .await?;
        let context = world["executionContextId"]
            .as_i64()
            .context("Вкладка загружается")?;
        self.cdp.call(Some(&session), "Page.bringToFront", json!({})).await?;
        timeout(Duration::from_secs(2), async {
            loop {
                let ready = self.eval(&session, "document.visibilityState === 'visible'", Some(context)).await?;
                if ready == true {
                    return Ok::<_, anyhow::Error>(());
                }
                sleep(Duration::from_millis(32)).await;
            }
        }).await.context("Вкладка не стала видимой")??;
        self.run_page_action(&session, context, &origin, action, false).await
    }

    async fn run_page_action(
        &self,
        session: &str,
        context: i64,
        origin: &str,
        action: Action,
        strict_origin: bool,
    ) -> Result<Value> {
        let page = SharedPage {
            browser: self,
            session,
            context,
            origin,
        };
        let signal = page.inspect("status", Value::Null).await?;
        match action {
            Action::BrowserSnapshot {} => return page.inspect("snapshot", Value::Null).await,
            Action::BrowserTakeScreenshot {} => {
                let image = self
                    .cdp
                    .call(
                        Some(session),
                        "Page.captureScreenshot",
                        json!({"format":"jpeg","quality":82,"captureBeyondViewport":false}),
                    )
                    .await?;
                page.inspect("status", Value::Null).await?;
                let data = image["data"].as_str().context("Нет изображения")?;
                ensure!(data.len() < 8 * 1024 * 1024, "Уменьшите окно для снимка");
                return Ok(json!({"image":data,"viewport":signal}));
            }
            Action::BrowserClick {
                target,
                button,
                double,
            } => {
                let point = page.point(&target).await?;
                page.mouse("mouseMoved", point, "none", 0, 0).await?;
                let checked = page.point(&target).await?;
                ensure!(point == checked, "Элемент сдвинулся");
                let (name, buttons) = match button {
                    Button::Left => ("left", 1),
                    Button::Middle => ("middle", 4),
                    Button::Right => ("right", 2),
                };
                for count in 1..=if double { 2 } else { 1 } {
                    if count == 2 {
                        ensure!(page.point(&target).await? == point, "Страница изменилась");
                    }
                    let mut held = PendingRelease::mouse(&page, point, name, count);
                    page.mouse("mousePressed", point, name, buttons, count)
                        .await?;
                    page.mouse("mouseReleased", point, name, 0, count).await?;
                    held.event = None;
                }
            }
            Action::BrowserHover { target } => {
                page.mouse("mouseMoved", page.point(&target).await?, "none", 0, 0)
                    .await?;
            }
            Action::BrowserDrag { from, to } => {
                let (x, y) = page.point(&from).await?;
                let end = page.point(&to).await?;
                page.mouse("mouseMoved", (x, y), "none", 0, 0).await?;
                ensure!(page.point(&from).await? == (x, y), "Элемент сместился");
                let mut held = PendingRelease::mouse(&page, (x, y), "left", 1);
                page.mouse("mousePressed", (x, y), "left", 1, 1).await?;
                let mut last = (x, y);
                let result: Result<()> = async {
                    for i in 1..=12 {
                        let t = i as f64 / 12.;
                        last = (x + (end.0 - x) * t, y + (end.1 - y) * t);
                        page.inspect("point", json!({"x":last.0,"y":last.1}))
                            .await?;
                        if let Some(event) = held.event.as_mut() {
                            event["x"] = json!(last.0);
                            event["y"] = json!(last.1);
                        }
                        page.mouse("mouseMoved", last, "left", 1, 0).await?;
                        sleep(Duration::from_millis(12)).await;
                    }
                    Ok(())
                }
                .await;
                page.mouse("mouseReleased", last, "left", 0, 1).await?;
                held.event = None;
                result?;
            }
            Action::BrowserScroll { target, dx, dy } => {
                let (x, y) = page.point(&target).await?;
                self.cdp
                    .call(
                        Some(session),
                        "Input.dispatchMouseEvent",
                        json!({"type":"mouseWheel","x":x,"y":y,"deltaX":dx,"deltaY":dy}),
                    )
                    .await?;
            }
            Action::BrowserType { text } => {
                page.inspect("editable", Value::Null).await?;
                self.cdp
                    .call(Some(session), "Input.insertText", json!({"text":text}))
                    .await?;
            }
            Action::BrowserPressKey { key, shift } => {
                page.inspect("focus", Value::Null).await?;
                let ch = actions::key_code(&key).context("Неизвестная клавиша")?;
                let mut held = PendingRelease {
                    page: &page,
                    method: "Input.dispatchKeyEvent",
                    event: Some(json!({"type":"keyUp","key":key})),
                };
                for down in [true, false] {
                    webdriver_keys::action_key(
                        self,
                        session,
                        ch,
                        down,
                        if shift { 8 } else { 0 },
                        false,
                    )
                    .await?;
                }
                held.event = None;
            }
            Action::BrowserWaitFor { text } => {
                let start = std::time::Instant::now();
                loop {
                    if page.inspect("wait", json!(text)).await?["found"] == true {
                        break;
                    }
                    ensure!(
                        start.elapsed() < Duration::from_secs(5),
                        "Текст не появился за 5 секунд"
                    );
                    sleep(Duration::from_millis(200)).await;
                }
            }
            Action::BrowserNavigate { url } => {
                if strict_origin {
                    ensure!(
                        actions::origin(&url).as_deref() == Some(origin),
                        "Можно переходить только в пределах выбранного сайта"
                    );
                } else {
                    ensure!(
                        actions::origin(&url).is_some(),
                        "Допустимы только адреса HTTP и HTTPS"
                    );
                }
                let response = self
                    .cdp
                    .call(Some(session), "Page.navigate", json!({"url":url}))
                    .await?;
                ensure!(!response["errorText"].is_string(), "Переход не удался");
            }
            Action::BrowserRelease {} => bail!("Остановите доступ через MCP"),
        }
        Ok(json!({"ok":true}))
    }
}

struct SharedPage<'a> {
    browser: &'a Browser,
    session: &'a str,
    origin: &'a str,
    context: i64,
}

struct PendingRelease<'a> {
    page: &'a SharedPage<'a>,
    method: &'static str,
    event: Option<Value>,
}

impl<'a> PendingRelease<'a> {
    fn mouse(page: &'a SharedPage<'a>, (x, y): (f64, f64), button: &str, count: u8) -> Self {
        Self {
            page,
            method: "Input.dispatchMouseEvent",
            event: Some(
                json!({"type":"mouseReleased","x":x,"y":y,"buttons":0,"button":button,"clickCount":count}),
            ),
        }
    }
}

impl Drop for PendingRelease<'_> {
    fn drop(&mut self) {
        let Some(event) = self.event.take() else {
            return;
        };
        let cdp = &self.page.browser.cdp;
        if let Ok((_, frame)) = cdp.encode_command(Some(self.page.session), self.method, event) {
            let _ = cdp.tx.try_send(frame);
        }
    }
}

impl SharedPage<'_> {
    async fn inspect(&self, mode: &str, target: Value) -> Result<Value> {
        let reply=self.browser.cdp.call(Some(self.session),"Runtime.callFunctionOn",json!({
            "executionContextId":self.context,"functionDeclaration":include_str!("copilot.js"),
            "arguments":[{"value":self.origin},{"value":mode},{"value":target}],"returnByValue":true
        })).await?;
        let result = &reply["result"]["value"];
        ensure!(result.is_object(), "Обновите снимок страницы");
        if let Some(reason) = result["error"].as_str() {
            bail!(
                "{}",
                match reason {
                    "inactive" => "Вкладка не видна или изменился сайт",
                    "protected" => "Доступ приостановлен. На странице есть защищённые поля",
                    "frame" => "Фрейм принадлежит другому сайту",
                    "outside" => "Цель вне видимой области. Прокрутите страницу",
                    "focus" => "Сначала выберите обычное текстовое поле",
                    _ => "Элемент изменился или перекрыт. Обновите снимок страницы",
                }
            )
        }
        Ok(result.clone())
    }

    async fn point(&self, target: &Target) -> Result<(f64, f64)> {
        let arg = match target {
            Target::Ref { reference } => json!({"ref":reference}),
            Target::Point { x, y } => json!({"x":x,"y":y}),
        };
        let p = self.inspect("point", arg).await?;
        Ok((
            p["x"].as_f64().context("Нет X")?,
            p["y"].as_f64().context("Нет Y")?,
        ))
    }

    async fn mouse(
        &self,
        kind: &str,
        (x, y): (f64, f64),
        button: &str,
        buttons: u8,
        count: u8,
    ) -> Result<()> {
        self.browser.cdp.call(Some(self.session),"Input.dispatchMouseEvent",json!({"type":kind,"x":x,"y":y,"button":button,"buttons":buttons,"clickCount":count})).await?;
        Ok(())
    }
}
