use super::*;
use crate::copilot::{Tab, actions::Action};

impl Manager {
    fn shared_session(&self, profile: Uuid) -> Result<Arc<Session>> {
        let session = self.session(profile)?;
        ensure!(
            self.launcher_enabled
                && session.interactive_window()
                && session.webdriver_id.is_none()
                && !self.closing(),
            "Для совместного управления откройте окно Chromium вручную"
        );
        ensure!(
            self.store.workspace(profile)?.mcp
                && !self.store.snapshot()?.archived_at.contains_key(&profile),
            "Доступ MCP к профилю отключён"
        );
        Ok(session)
    }

    pub async fn shared_tabs(&self, profile: Uuid) -> Result<Vec<Tab>> {
        let session = self.shared_session(profile)?;
        tokio::time::timeout(
            Duration::from_secs(3),
            session.browser.shareable_tabs(session.instance_id),
        )
        .await
        .context("Chromium не ответил за три секунды")?
    }

    pub async fn shared_tab_active(&self, profile: Uuid, tab: &Tab) -> bool {
        let Ok(session) = self.shared_session(profile) else {
            return false;
        };
        session.instance_id == tab.instance
            && matches!(
                tokio::time::timeout(Duration::from_secs(3), session.browser.shared_frame(tab))
                    .await,
                Ok(Ok(_))
            )
    }

    pub async fn shared_action(
        &self,
        profile: Uuid,
        tab: &Tab,
        action: Action,
    ) -> Result<Value> {
        let session = self.shared_session(profile)?;
        ensure!(
            session.instance_id == tab.instance && session.browser.has_target(&tab.target),
            "Вкладка закрыта"
        );
        let _operation = tokio::time::timeout(Duration::from_secs(3), session.operation.lock())
            .await
            .context("Профиль занят другим действием. Повторите запрос")?;
        ensure!(
            Arc::ptr_eq(&session, &self.shared_session(profile)?),
            "Сессия профиля изменилась"
        );
        session.browser.shared_action(tab, action).await
    }

    fn agent_mcp_session(&self, profile: Uuid) -> Result<Arc<Session>> {
        let session = self.session(profile)?;
        ensure!(
            session.webdriver_id.is_none() && !self.closing(),
            "Профилем управляет Selenium или приложение завершает работу"
        );
        ensure!(
            self.store.workspace(profile)?.mcp
                && !self.store.snapshot()?.archived_at.contains_key(&profile),
            "Доступ MCP к профилю отключён"
        );
        Ok(session)
    }

    pub async fn agent_browser_action(
        &self,
        profile: Uuid,
        tab: Option<&str>,
        action: Action,
    ) -> Result<Value> {
        let session = self.agent_mcp_session(profile)?;
        let _operation = tokio::time::timeout(Duration::from_secs(3), session.operation.lock())
            .await
            .context("Профиль занят другим действием. Повторите запрос")?;
        ensure!(
            Arc::ptr_eq(&session, &self.agent_mcp_session(profile)?),
            "Сессия профиля изменилась"
        );
        session.browser.agent_action(tab, action).await
    }
}
