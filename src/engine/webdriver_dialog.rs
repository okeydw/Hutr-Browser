use super::{Browser, Cdp, DriverCommand, DriverError};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PromptBehavior {
    Accept,
    Dismiss,
    Ignore,
    #[serde(rename = "accept and notify")]
    AcceptNotify,
    #[default]
    #[serde(rename = "dismiss and notify")]
    DismissNotify,
}

pub enum AlertCommand {
    Read,
    Type(String),
    Accept,
    Dismiss,
}

#[derive(Clone)]
struct Dialog {
    kind: String,
    message: String,
    text: String,
    identity: Arc<()>,
}

pub(super) struct Dialogs {
    behavior: PromptBehavior,
    open: watch::Sender<HashMap<String, Dialog>>,
}

fn missing() -> DriverError {
    DriverError::new("no such alert", "В текущей вкладке нет открытого диалога")
}

fn unexpected(dialog: &Dialog) -> DriverError {
    let mut error = DriverError::new("unexpected alert open", "Страница открыла диалог");
    error.alert_text = Some(dialog.message.clone());
    error
}

impl Dialogs {
    fn new(behavior: PromptBehavior) -> Self {
        Self {
            behavior,
            open: watch::channel(HashMap::new()).0,
        }
    }

    pub(super) fn observe(&self, event: &Value) {
        let params = &event["params"];
        match event["method"].as_str() {
            Some("Page.javascriptDialogOpening") => {
                let Some(session) = event["sessionId"].as_str() else {
                    return;
                };
                let dialog = Dialog {
                    kind: params["type"].as_str().unwrap_or_default().into(),
                    message: params["message"].as_str().unwrap_or_default().into(),
                    text: params["defaultPrompt"].as_str().unwrap_or_default().into(),
                    identity: Arc::new(()),
                };
                self.open.send_modify(|map| {
                    map.insert(session.into(), dialog);
                });
            }
            Some("Page.javascriptDialogClosed") => self.forget(event["sessionId"].as_str()),
            Some("Target.detachedFromTarget") => self.forget(params["sessionId"].as_str()),
            _ => {}
        }
    }

    fn forget(&self, session: Option<&str>) {
        if let Some(session) = session {
            self.open
                .send_if_modified(|map| map.remove(session).is_some());
        }
    }

    fn current(&self, session: &str) -> Option<Dialog> {
        self.open.borrow().get(session).cloned()
    }

    fn set_text(&self, session: &str, text: String) -> Result<Value> {
        let mut result = Err(missing().into());
        self.open.send_if_modified(|map| {
            if let Some(dialog) = map.get_mut(session) {
                if dialog.kind != "prompt" {
                    result = Err(DriverError::new(
                        "element not interactable",
                        "Ввод текста доступен только в prompt",
                    )
                    .into());
                } else {
                    dialog.text = text;
                    result = Ok(Value::Null);
                }
            }
            false
        });
        result
    }

    async fn respond(&self, cdp: &Cdp, session: &str, dialog: &Dialog, accept: bool) -> Result<()> {
        let mut params = json!({"accept":accept});
        if accept && dialog.kind == "prompt" {
            params["promptText"] = json!(dialog.text);
        }
        let reply = cdp
            .call(Some(session), "Page.handleJavaScriptDialog", params)
            .await;
        if let Err(err) = reply {
            if !self
                .current(session)
                .is_some_and(|item| Arc::ptr_eq(&item.identity, &dialog.identity))
            {
                return Err(missing().into());
            }
            return Err(err);
        }
        self.open.send_if_modified(|map| {
            if map
                .get(session)
                .is_some_and(|item| Arc::ptr_eq(&item.identity, &dialog.identity))
            {
                map.remove(session);
                return true;
            }
            false
        });
        Ok(())
    }

    async fn handle(&self, cdp: &Cdp, session: &str, command: AlertCommand) -> Result<Value> {
        let dialog = self.current(session).ok_or_else(missing)?;
        match command {
            AlertCommand::Read => Ok(Value::String(dialog.message)),
            AlertCommand::Type(text) => self.set_text(session, text),
            AlertCommand::Accept | AlertCommand::Dismiss => {
                self.respond(
                    cdp,
                    session,
                    &dialog,
                    matches!(command, AlertCommand::Accept),
                )
                .await?;
                Ok(Value::Null)
            }
        }
    }

    async fn handle_unexpected(&self, cdp: &Cdp, session: &str) -> Result<()> {
        let Some(dialog) = self.current(session) else {
            return Ok(());
        };
        if self.behavior != PromptBehavior::Ignore {
            let accept = matches!(
                self.behavior,
                PromptBehavior::Accept | PromptBehavior::AcceptNotify
            );
            self.respond(cdp, session, &dialog, accept).await?;
        }
        if matches!(
            self.behavior,
            PromptBehavior::Ignore | PromptBehavior::AcceptNotify | PromptBehavior::DismissNotify
        ) {
            return Err(unexpected(&dialog).into());
        }
        if let Some(next) = self.current(session) {
            return Err(unexpected(&next).into());
        }
        Ok(())
    }
}

impl Browser {
    pub(crate) async fn enable_dialogs(&self, behavior: PromptBehavior) -> Result<()> {
        self.cdp.dialogs.get_or_init(|| Dialogs::new(behavior));
        let session = self.tab(Some(&self.current_window().await?)).await?;
        self.cdp.enable_driver_page(&session).await?;
        Ok(())
    }

    pub(super) async fn check_dialog_before_close(&self, target: &str) -> Result<()> {
        if let Some(dialogs) = self.cdp.dialogs.get() {
            let session = self.tab(Some(target)).await?;
            dialogs.handle_unexpected(&self.cdp, &session).await?;
        }
        Ok(())
    }

    pub async fn driver_command(&self, command: DriverCommand) -> Result<Value> {
        if matches!(
            command,
            DriverCommand::Upload(_)
                | DriverCommand::Handles
                | DriverCommand::Handle
                | DriverCommand::Switch(_)
                | DriverCommand::GetTimeouts
                | DriverCommand::SetTimeouts(_)
        ) {
            return self.execute_driver_command(command).await;
        }
        let session = {
            let current = self.driver_tab.lock().unwrap();
            self.tabs.lock().unwrap().get(&*current).cloned()
        };
        let session = match session {
            Some(session) => session,
            None => self.tab(Some(&self.current_window().await?)).await?,
        };
        if let DriverCommand::Alert(action) = command {
            return self
                .cdp
                .dialogs
                .get()
                .ok_or_else(missing)?
                .handle(&self.cdp, &session, action)
                .await;
        }
        let Some(dialogs) = self.cdp.dialogs.get() else {
            return self.execute_driver_command(command).await;
        };
        let mut opening = dialogs.open.subscribe();
        dialogs.handle_unexpected(&self.cdp, &session).await?;
        let activates = matches!(
            command,
            DriverCommand::Dom("actions", _)
                | DriverCommand::Actions(_)
                | DriverCommand::Execute { .. }
                | DriverCommand::Navigate(_)
        );
        tokio::select! {
            biased;
            dialog = opening.wait_for(|map| map.contains_key(&session)) => {
                if activates { return Ok(Value::Null); }
                let current = dialog.context("Закрыт канал диалогов")?;
                Err(unexpected(&current[&session]).into())
            }
            result = self.execute_with_navigation(&session, command) => result
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/webdriver_dialog.rs"]
mod tests;
