use super::{Browser, Cdp, DriverCommand, PageLoadStrategy};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::timeout;

#[derive(Default)]
pub(super) struct Monitor {
    strategy: OnceLock<PageLoadStrategy>,
    active: Mutex<Weak<Interaction>>,
}

struct Interaction {
    session: String,
    state: watch::Sender<Loading>,
}

#[derive(Default)]
struct Loading {
    requested: HashSet<String>,
    frames: HashMap<String, Option<String>>,
    main: Option<String>,
    started: bool,
}

impl Loading {
    fn observe(&mut self, method: &str, params: &Value, eager: bool) -> bool {
        if method == "Page.frameNavigated" {
            let frame = &params["frame"];
            let Some(id) = frame["id"].as_str() else {
                return false;
            };
            if frame["parentId"].is_null() {
                self.main = Some(id.to_owned());
                self.frames.retain(|key, _| key == id);
                self.requested.clear();
            }
            if let Some(loader) = self.frames.get_mut(id) {
                *loader = frame["loaderId"].as_str().map(str::to_owned);
            }
            return true;
        }
        let Some(id) = params["frameId"].as_str() else {
            return false;
        };
        match method {
            "Page.frameRequestedNavigation"
                if params["disposition"] == "currentTab"
                    && !self.frames.contains_key(id)
                    && self.main.is_none() =>
            {
                self.requested.insert(id.to_owned());
                false
            }
            "Page.frameClearedScheduledNavigation" => self.requested.remove(id),
            "Page.frameStartedLoading" => {
                self.requested.remove(id);
                if self.main.as_deref().is_none_or(|main| main == id) {
                    self.started = true;
                    self.frames.insert(id.to_owned(), None);
                }
                true
            }
            "Page.navigatedWithinDocument" if self.frames.get(id).is_some_and(Option::is_some) => {
                false
            }
            "Page.frameStoppedLoading" | "Page.frameDetached" | "Page.navigatedWithinDocument" => {
                let requested = self.requested.remove(id);
                self.frames.remove(id).is_some() || requested
            }
            "Page.lifecycleEvent" if eager && params["name"] == "DOMContentLoaded" => {
                if let Some(Some(loader)) = self.frames.get(id) {
                    if params["loaderId"] == *loader {
                        self.frames.remove(id);
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}

impl Monitor {
    pub fn configure(&self, strategy: PageLoadStrategy) {
        self.strategy.get_or_init(|| strategy);
    }

    fn start(&self, session: &str) -> Arc<Interaction> {
        let current = Arc::new(Interaction {
            session: session.to_owned(),
            state: watch::channel(Loading::default()).0,
        });
        *self.active.lock().unwrap() = Arc::downgrade(&current);
        current
    }

    pub fn observe(&self, event: &Value) {
        let Some(method) = event["method"].as_str() else {
            return;
        };
        let Some(input) = self.active.lock().unwrap().upgrade() else {
            return;
        };
        if method == "Target.detachedFromTarget" && event["params"]["sessionId"] == input.session {
            input.state.send_modify(|s| {
                s.frames.clear();
                s.requested.clear();
            });
        } else if event["sessionId"] == input.session {
            let eager = self.strategy.get() == Some(&PageLoadStrategy::Eager);
            input
                .state
                .send_if_modified(|s| s.observe(method, &event["params"], eager));
        }
    }
}

impl Cdp {
    pub(super) async fn enable_driver_page(&self, session: &str) -> Result<()> {
        self.call(Some(session), "Page.enable", json!({})).await?;
        if self.input_navigation.strategy.get() == Some(&PageLoadStrategy::Eager) {
            self.call(
                Some(session),
                "Page.setLifecycleEventsEnabled",
                json!({"enabled":true}),
            )
            .await?;
        }
        Ok(())
    }
}

impl Browser {
    pub(super) fn driver_strategy(&self) -> Option<PageLoadStrategy> {
        self.cdp.input_navigation.strategy.get().copied()
    }

    pub(super) async fn execute_with_navigation(
        &self,
        session: &str,
        command: DriverCommand,
    ) -> Result<Value> {
        let follows = match &command {
            DriverCommand::Dom("actions", args) => {
                matches!(args["action"].as_str(), Some("click" | "keys"))
            }
            DriverCommand::Actions(Some(_)) => true,
            _ => false,
        };
        if !follows || self.driver_strategy() == Some(PageLoadStrategy::None) {
            return self.execute_driver_command(command).await;
        }
        let input = self.cdp.input_navigation.start(session);
        let result = self.execute_driver_command(command).await?;
        let limit = Duration::from_millis(self.driver_timeouts.lock().unwrap().page_load);
        let mut state = input.state.subscribe();
        let mut closed = self.cdp.closed.subscribe();
        let wait = async {
            let probe = {
                let current = state.borrow();
                !current.started && current.requested.is_empty()
            };
            if probe {
                let _ = self
                    .cdp
                    .call(Some(session), "Page.getFrameTree", json!({}))
                    .await;
            }
            if !state.borrow().requested.is_empty() {
                let _ = timeout(
                    Duration::from_millis(250),
                    state.wait_for(|s| s.requested.is_empty()),
                )
                .await;
            }
            tokio::select! {
                ready = state.wait_for(|s|s.frames.is_empty()) => {
                    ready.context("Наблюдение за переходом остановлено")?;
                    Ok::<_,anyhow::Error>(())
                }
                _ = closed.wait_for(|value|*value) => anyhow::bail!("Chromium закрыл соединение")
            }
        };
        let outcome = timeout(limit, wait).await;
        let (top, pending) = {
            let current = state.borrow();
            (
                current.main.is_some(),
                !current.frames.is_empty() || !current.requested.is_empty(),
            )
        };
        if top {
            *self.driver_frame.lock().unwrap() = None;
        }
        match outcome {
            Ok(done) => done?,
            Err(_) if pending => return Err(self.navigation_timeout(session).await),
            Err(_) => (),
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/webdriver_input_navigation.rs"]
mod tests;
