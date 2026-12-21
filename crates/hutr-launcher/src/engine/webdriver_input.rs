use super::{webdriver_keys, Browser, DriverError};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::{sleep_until, Instant};

mod plan;
mod pointer;
use plan::{Action, Kind, Origin, Press, Properties, Target, Tick};

const BUTTONS: [(&str, u8); 5] = [
    ("left", 1),
    ("middle", 4),
    ("right", 2),
    ("back", 8),
    ("forward", 16),
];
type Position = (f64, f64);

#[derive(Default)]
pub(super) struct InputState {
    sources: HashMap<String, Kind>,
    held: Vec<Press>,
    element_modifiers: u8,
    pointers: HashMap<Kind, pointer::Pointer>,
}

impl InputState {
    fn modifiers(&self) -> u8 {
        self.held.iter().fold(0, |mask, press| match press {
            Press::Key(_, bit) => mask | bit,
            _ => mask,
        })
    }

    fn buttons(&self, kind: Kind) -> u8 {
        self.held.iter().fold(0, |mask, press| match press {
            Press::Button(source, n) if *source == kind => mask | BUTTONS[*n].1,
            _ => mask,
        })
    }

    async fn press(
        &mut self,
        browser: &Browser,
        session: &str,
        press: Press,
        down: bool,
        props: Properties,
    ) -> Result<()> {
        let index = self.held.iter().position(|p| *p == press);
        match (index, down) {
            (None, false) => return Ok(()),
            (Some(i), false) => {
                self.held.remove(i);
            }
            (Some(_), true) if matches!(press, Press::Button(..)) => return Ok(()),
            (None, true) => {
                self.held.push(press);
            }
            _ => (),
        }
        match press {
            Press::Key(ch, bit) => {
                let mask = self.modifiers();
                if down {
                    self.element_modifiers |= bit;
                } else {
                    self.element_modifiers &= mask;
                }
                webdriver_keys::action_key(
                    browser,
                    session,
                    ch,
                    down,
                    mask,
                    down && index.is_some(),
                )
                .await
            }
            Press::Button(kind, n) => self.button(browser, session, kind, n, down, props).await,
        }
    }

    async fn release(&mut self, browser: &Browser, session: &str) -> Result<()> {
        let mut failure = None;
        while let Some(press) = self.held.last().copied() {
            if let Err(err) = self
                .press(browser, session, press, false, Properties::default())
                .await
            {
                failure.get_or_insert(err);
            }
        }
        *self = Self::default();
        match failure {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    async fn destination(
        &self,
        browser: &Browser,
        session: &str,
        kind: Kind,
        target: Target,
    ) -> Result<Position> {
        let (mut x, mut y) = (target.x as f64, target.y as f64);
        let relative = matches!(target.origin, Origin::Pointer);
        if relative {
            let point = self.position(kind);
            x += point.0;
            y += point.1;
        }
        let element = match target.origin {
            Origin::Element(id) => Some(id),
            _ => None,
        };
        let point = browser
            .dom_command(
                session,
                "actionPoint",
                json!({"x":x,"y":y,"relative":relative,"element":element}),
            )
            .await?;
        Ok((
            point["x"].as_f64().context("Нет координаты X")?,
            point["y"].as_f64().context("Нет координаты Y")?,
        ))
    }

    async fn tick(&mut self, browser: &Browser, session: &str, tick: Tick) -> Result<()> {
        let start = Instant::now();
        let mut motions = Vec::new();
        let mut touch_changed = false;
        let mut wheel = None;
        for action in tick.actions {
            match action {
                Action::Press(press, down, props) => {
                    self.press(browser, session, press, down, props).await?
                }
                Action::CancelTouch(kind) => {
                    if self.held.contains(&Press::Button(kind, 0)) {
                        self.cancel_touches(browser, session).await?;
                        touch_changed = false;
                    }
                }
                Action::Move(kind, target, duration, props) => {
                    let end = self.destination(browser, session, kind, target).await?;
                    if duration == 0 {
                        touch_changed |= self.move_to(browser, session, kind, end, props).await?;
                    } else {
                        motions.push((kind, self.position(kind), end, duration, props));
                    }
                }
                Action::Scroll(target, dx, dy, duration) => {
                    let point = self
                        .destination(browser, session, Kind::Mouse, target)
                        .await?;
                    if duration == 0 {
                        self.pointer_event(
                            browser,
                            session,
                            Kind::Mouse,
                            json!({"type":"mouseWheel","deltaX":dx,"deltaY":dy}),
                            point,
                        )
                        .await?;
                    } else {
                        wheel = Some((point, dx, dy, duration, 0_i64, 0_i64));
                    }
                }
            }
        }
        if touch_changed {
            self.touch(browser, session, "touchMove").await?;
        }
        while !motions.is_empty() || wheel.is_some() {
            let elapsed = start.elapsed().as_millis() as u64;
            let next = motions
                .iter()
                .map(|m| m.3)
                .min()
                .unwrap_or(u64::MAX)
                .min(wheel.map(|w| w.3).unwrap_or(u64::MAX));
            sleep_until(start + Duration::from_millis((elapsed + 16).min(next))).await;
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            let mut moved = false;
            for &(kind, from, end, duration, props) in &motions {
                let t = (elapsed / duration as f64).min(1.);
                let point = if t >= 1. {
                    end
                } else {
                    (from.0 + (end.0 - from.0) * t, from.1 + (end.1 - from.1) * t)
                };
                moved |= self.move_to(browser, session, kind, point, props).await?;
            }
            motions.retain(|m| (m.3 as f64) > elapsed);
            if moved {
                self.touch(browser, session, "touchMove").await?;
            }
            if let Some((point, dx, dy, duration, sent_x, sent_y)) = wheel {
                let t = (elapsed / duration as f64).min(1.);
                let x = (dx as f64 * t).round() as i64;
                let y = (dy as f64 * t).round() as i64;
                if x != sent_x || y != sent_y {
                    self.pointer_event(
                        browser,
                        session,
                        Kind::Mouse,
                        json!({"type":"mouseWheel","deltaX":x-sent_x,"deltaY":y-sent_y}),
                        point,
                    )
                    .await?;
                }
                wheel = (t < 1.).then_some((point, dx, dy, duration, x, y));
            }
        }
        if tick.duration > 0 {
            sleep_until(start + Duration::from_millis(tick.duration)).await;
        }
        Ok(())
    }
}

impl Browser {
    pub(super) async fn element_modifiers(&self, session: &str, consume: bool) -> u8 {
        let mut inputs = self.driver_input.lock().await;
        let Some(state) = inputs.get_mut(session) else {
            return 0;
        };
        if consume {
            std::mem::take(&mut state.element_modifiers)
        } else {
            state.element_modifiers
        }
    }

    pub(super) async fn driver_actions(&self, session: &str, body: Option<Value>) -> Result<Value> {
        let mut inputs = self.driver_input.lock().await;
        {
            let tabs = self.tabs.lock().unwrap();
            inputs.retain(|key, _| tabs.values().any(|id| id == key));
        }
        let state = inputs.entry(session.to_owned()).or_default();
        if let Some(body) = body {
            let plan = plan::parse(&body, &state.sources)?;
            state.sources = plan.sources;
            for tick in plan.ticks {
                if let Err(err) = state.tick(self, session, tick).await {
                    let _ = state.cancel_touches(self, session).await;
                    let _ = state.release(self, session).await;
                    return Err(err);
                }
            }
        } else {
            state.release(self, session).await?;
        }
        Ok(Value::Null)
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/webdriver_input.rs"]
mod tests;
