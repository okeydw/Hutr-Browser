use super::*;
use crate::engine::viewer::{Input, Snapshot};

pub(crate) enum Action {
    Open(PathBuf),
    Select(String),
    Close(String),
}

impl Manager {
    fn viewer_session(&self, id: Uuid, instance: Uuid) -> Result<Arc<Session>> {
        let session = self.session(id)?;
        ensure!(
            session.instance_id == instance
                && session.isolated_window
                && !session.settings.isolated_chromium
                && session.settings.runtime == ProfileRuntime::Isolated,
            "Окно этого запуска недоступно"
        );
        Ok(session)
    }

    pub(crate) async fn isolated_tab(
        &self,
        id: Uuid,
        instance: Uuid,
        action: Action,
    ) -> Result<Option<String>> {
        let _start = self.lifecycle(id).lock_owned().await;
        let session = self.viewer_session(id, instance)?;
        ensure!(
            session.webdriver_id.is_none(),
            "Сессия Selenium доступна только для просмотра"
        );
        let _operation = session
            .operation
            .try_lock()
            .context("Профиль занят сценарием")?;
        match action {
            Action::Open(path) => {
                let bytes = tokio::task::spawn_blocking(move || crate::homepage::read_html(&path))
                    .await??;
                Ok(Some(session.browser.viewer_open(bytes).await?))
            }
            Action::Select(target) => {
                session.browser.viewer_activate(&target).await?;
                Ok(Some(target))
            }
            Action::Close(target) => {
                let next = session.browser.viewer_close(&target).await?;
                if next.is_none() {
                    ensure!(
                        !session.browser.running().await || session.browser.confirmed_empty().await,
                        "Ожидание новой вкладки"
                    );
                    self.stop_locked(id).await?;
                }
                Ok(next)
            }
        }
    }

    pub(crate) async fn isolated_frame(
        &self,
        id: Uuid,
        instance: Uuid,
        target: Option<String>,
        input: Vec<Input>,
    ) -> Result<Snapshot> {
        let session = self.viewer_session(id, instance)?;
        let _operation = if !input.is_empty() {
            ensure!(
                session.webdriver_id.is_none(),
                "Сессия Selenium доступна только для просмотра"
            );
            Some(
                session
                    .operation
                    .try_lock()
                    .context("Профиль занят сценарием")?,
            )
        } else {
            None
        };
        let target = if session.webdriver_id.is_some() {
            None
        } else {
            target
        };
        session.browser.viewer_frame(target, input).await
    }
}

#[cfg(test)]
#[path = "../../tests/unit/isolated_viewer.rs"]
mod tests;
