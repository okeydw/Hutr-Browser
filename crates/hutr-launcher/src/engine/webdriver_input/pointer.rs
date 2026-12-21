use super::{Browser, InputState, Kind, Position, Press, Properties, Result, Value, BUTTONS};
use serde_json::json;
use tokio::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Pointer {
    pub point: Position,
    pub properties: Properties,
    click: Option<(Instant, Position, usize, u8)>,
}

impl Properties {
    fn apply(self, event: &mut Value, active: bool) {
        event["force"] = json!(if active {
            self.pressure.unwrap_or(0.5)
        } else {
            0.
        });
        event["tangentialPressure"] = json!(self.tangential);
        event["tiltX"] = json!(self.tilt_x);
        event["tiltY"] = json!(self.tilt_y);
        event["twist"] = json!(self.twist);
    }
}

impl InputState {
    pub(super) fn position(&self, kind: Kind) -> Position {
        self.pointers
            .get(&kind)
            .map(|p| p.point)
            .unwrap_or_default()
    }

    pub(super) async fn touch(&self, browser: &Browser, session: &str, action: &str) -> Result<()> {
        let points: Vec<_> = self
            .held
            .iter()
            .filter_map(|press| {
                let Press::Button(kind @ Kind::Touch(id), _) = *press else {
                    return None;
                };
                let pointer = &self.pointers[&kind];
                let props = pointer.properties;
                let mut point = json!({
                    "id":id, "x":pointer.point.0, "y":pointer.point.1,
                    "radiusX":props.width.unwrap_or(2.) / 2.,
                    "radiusY":props.height.unwrap_or(2.) / 2.
                });
                props.apply(&mut point, true);
                Some(point)
            })
            .collect();
        self.dispatch_touch(browser, session, action, points).await
    }

    async fn dispatch_touch(
        &self,
        browser: &Browser,
        session: &str,
        action: &str,
        points: Vec<Value>,
    ) -> Result<()> {
        browser
            .cdp
            .call(
                Some(session),
                "Input.dispatchTouchEvent",
                json!({
                    "type":action, "touchPoints":points, "modifiers":self.modifiers()
                }),
            )
            .await?;
        Ok(())
    }

    pub(super) async fn cancel_touches(&mut self, browser: &Browser, session: &str) -> Result<()> {
        let before = self.held.len();
        self.held
            .retain(|p| !matches!(p, Press::Button(Kind::Touch(_), _)));
        if self.held.len() != before {
            self.touch(browser, session, "touchCancel").await?;
        }
        Ok(())
    }

    pub(super) async fn pointer_event(
        &self,
        browser: &Browser,
        session: &str,
        kind: Kind,
        mut event: Value,
        point: Position,
    ) -> Result<()> {
        event["x"] = json!(point.0);
        event["y"] = json!(point.1);
        event["buttons"] = json!(self.buttons(kind));
        event["modifiers"] = json!(self.modifiers());
        if kind == Kind::Pen {
            event["pointerType"] = json!("pen");
            self.pointers[&kind]
                .properties
                .apply(&mut event, self.buttons(kind) != 0);
        }
        browser
            .cdp
            .call(Some(session), "Input.dispatchMouseEvent", event)
            .await?;
        Ok(())
    }

    pub(super) async fn button(
        &mut self,
        browser: &Browser,
        session: &str,
        kind: Kind,
        n: usize,
        down: bool,
        props: Properties,
    ) -> Result<()> {
        let pointer = self.pointers.entry(kind).or_default();
        pointer.properties = props;
        if let Kind::Touch(id) = kind {
            if down {
                return self.touch(browser, session, "touchStart").await;
            }
            let point = pointer.point;
            let released = if self
                .held
                .iter()
                .any(|p| matches!(p, Press::Button(Kind::Touch(_), _)))
            {
                vec![json!({"id":id, "x":point.0, "y":point.1})]
            } else {
                Vec::new()
            };
            return self
                .dispatch_touch(browser, session, "touchEnd", released)
                .await;
        }
        if down {
            let count = match pointer.click {
                Some((at, pos, button, 1))
                    if button == n
                        && at.elapsed() < Duration::from_millis(500)
                        && (pos.0 - pointer.point.0).abs() <= 2.
                        && (pos.1 - pointer.point.1).abs() <= 2. =>
                {
                    2
                }
                _ => 1,
            };
            pointer.click = Some((Instant::now(), pointer.point, n, count));
        }
        let point = pointer.point;
        let count = pointer.click.filter(|c| c.2 == n).map_or(1, |c| c.3);
        let event = json!({"type":if down {"mousePressed"}else{"mouseReleased"},
            "button":BUTTONS[n].0,"clickCount":count});
        self.pointer_event(browser, session, kind, event, point)
            .await
    }

    pub(super) async fn move_to(
        &mut self,
        browser: &Browser,
        session: &str,
        kind: Kind,
        point: Position,
        props: Properties,
    ) -> Result<bool> {
        let pointer = self.pointers.entry(kind).or_default();
        pointer.point = point;
        pointer.properties = props;
        if matches!(kind, Kind::Touch(_)) {
            return Ok(self.held.contains(&Press::Button(kind, 0)));
        }
        let button = self
            .held
            .iter()
            .rev()
            .find_map(|p| match p {
                Press::Button(source, n) if *source == kind => Some(BUTTONS[*n].0),
                _ => None,
            })
            .unwrap_or("none");
        self.pointer_event(
            browser,
            session,
            kind,
            json!({"type":"mouseMoved","button":button}),
            point,
        )
        .await?;
        Ok(false)
    }
}
