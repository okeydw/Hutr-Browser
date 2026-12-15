use super::{Browser, DriverError};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::{sleep, timeout};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PageLoadStrategy {
    #[default]
    Normal,
    Eager,
    None,
}

impl PageLoadStrategy {
    fn ready(self, state: &Value) -> bool {
        match self {
            Self::Normal => state == "complete",
            Self::Eager => state == "interactive" || state == "complete",
            Self::None => true,
        }
    }
}

pub enum Navigation {
    Get(String),
    Back,
    Forward,
    Refresh,
}

fn entry(history: &Value, offset: isize) -> Result<Option<i64>> {
    let index = history["currentIndex"]
        .as_i64()
        .context("Нет текущей позиции в истории")?;
    let entries = history["entries"]
        .as_array()
        .context("Не получена история вкладки")?;
    let Some(target) = usize::try_from(index)
        .ok()
        .and_then(|i| i.checked_add_signed(offset))
        .and_then(|i| entries.get(i))
    else {
        return Ok(None);
    };
    Ok(Some(
        target["id"]
            .as_i64()
            .context("Нет идентификатора записи истории")?,
    ))
}

impl Browser {
    async fn loader(&self, session: &str) -> Result<String> {
        let reply = self
            .cdp
            .call(Some(session), "Page.getFrameTree", json!({}))
            .await?;
        Ok(reply["frameTree"]["frame"]["loaderId"]
            .as_str()
            .context("Не удалось определить загрузку документа")?
            .to_owned())
    }

    async fn history_entry(&self, session: &str, offset: isize) -> Result<Option<i64>> {
        let history = self
            .cdp
            .call(Some(session), "Page.getNavigationHistory", json!({}))
            .await?;
        entry(&history, offset)
    }

    async fn wait_for_document(
        &self,
        session: &str,
        strategy: PageLoadStrategy,
        previous: &str,
        history_target: Option<i64>,
    ) -> Result<()> {
        loop {
            let committed = self.loader(session).await? != previous
                || match history_target {
                    Some(id) => self.history_entry(session, 0).await? == Some(id),
                    None => false,
                };
            if committed {
                if let Ok(state) = self.eval(session, "document.readyState", None).await {
                    if strategy.ready(&state) {
                        return Ok(());
                    }
                }
            }
            sleep(Duration::from_millis(35)).await;
        }
    }

    pub(super) async fn perform_navigation(
        &self,
        session: &str,
        navigation: Navigation,
        strategy: PageLoadStrategy,
        limit: Duration,
    ) -> Result<()> {
        let direct = matches!(navigation, Navigation::Get(_));
        let (method, params, history_target) = match navigation {
            Navigation::Get(url) => ("Page.navigate", json!({"url":url}), None),
            Navigation::Refresh => ("Page.reload", json!({}), None),
            Navigation::Back | Navigation::Forward => {
                let offset = if matches!(navigation, Navigation::Back) {
                    -1
                } else {
                    1
                };
                let Some(id) = self.history_entry(session, offset).await? else {
                    return Ok(());
                };
                (
                    "Page.navigateToHistoryEntry",
                    json!({"entryId":id}),
                    Some(id),
                )
            }
        };
        if strategy == PageLoadStrategy::None {
            return self.cdp.send_without_reply(session, method, params).await;
        }
        let previous = self.loader(session).await?;
        let result = self
            .cdp
            .call_with_timeout(
                Some(session),
                method,
                params,
                limit.saturating_add(Duration::from_secs(1)),
            )
            .await?;
        ensure!(
            result["errorText"].is_null(),
            "Навигация завершилась ошибкой: {}",
            result["errorText"]
        );
        if (!direct || result["loaderId"].is_string()) && result["isDownload"] != true {
            self.wait_for_document(session, strategy, &previous, history_target)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn driver_navigate(
        &self,
        session: &str,
        navigation: Navigation,
    ) -> Result<Value> {
        let strategy = self.driver_strategy().unwrap_or_default();
        let limit = Duration::from_millis(self.driver_timeouts.lock().unwrap().page_load);
        *self.driver_frame.lock().unwrap() = None;
        if strategy == PageLoadStrategy::None {
            self.perform_navigation(session, navigation, strategy, limit)
                .await?;
        } else if let Ok(result) = timeout(
            limit,
            self.perform_navigation(session, navigation, strategy, limit),
        )
        .await
        {
            result?;
        } else {
            return Err(self.navigation_timeout(session).await);
        }
        Ok(Value::Null)
    }

    pub(super) async fn navigation_timeout(&self, session: &str) -> anyhow::Error {
        let _ = self.cdp.call_with_timeout(
            Some(session), "Page.stopLoading", json!({}), Duration::from_secs(1),
        ).await;
        DriverError::new("timeout", "Истекло время ожидания загрузки страницы").into()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/webdriver_navigation.rs"]
mod tests;
