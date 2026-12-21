use super::*;
use hutr_core::cookies::{cookie_to_cdp, format_cookies, normalize_cookie_value, parse_cookies_auto};
use hutr_sdk::{CookieFormat, CookieRecord, CookieRobotSpec};

impl Manager {
    pub async fn get_cookies(&self, id: Uuid) -> Result<Vec<CookieRecord>> {
        let active = self.sessions.lock().unwrap().get(&id).cloned();
        if let Some(session) = active {
            if session.browser.running().await {
                let raw = session.browser.get_cookies().await?;
                let parsed: Vec<CookieRecord> = raw
                    .into_iter()
                    .filter_map(|v| normalize_cookie_value(&v).ok())
                    .collect();
                let _ = self.store.save_profile_cookies(id, &parsed);
                return Ok(parsed);
            }
        }
        self.store.profile_cookies(id)
    }

    pub async fn import_cookies_text(&self, id: Uuid, text: &str) -> Result<usize> {
        let config = self.store.snapshot()?;
        ensure!(config.profiles.contains_key(&id), "Профиль не найден");
        let parsed = parse_cookies_auto(text)?;
        let count = parsed.len();
        let active = self.sessions.lock().unwrap().get(&id).cloned();
        if let Some(session) = active {
            if session.browser.running().await {
                let cdp_values: Vec<Value> = parsed.iter().map(cookie_to_cdp).collect();
                let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
                let imported = session.browser.cookies(cdp_values).await?;
                if let Ok(raw) = session.browser.get_cookies().await {
                    let live: Vec<CookieRecord> = raw
                        .into_iter()
                        .filter_map(|v| normalize_cookie_value(&v).ok())
                        .collect();
                    let _ = self.store.save_profile_cookies(id, &live);
                }
                return Ok(imported);
            }
        }
        let mut existing = self.store.profile_cookies(id).unwrap_or_default();
        for c in parsed {
            existing.retain(|old| {
                !(old.name == c.name && old.domain == c.domain && old.path == c.path && old.url == c.url)
            });
            existing.push(c);
        }
        self.store.save_profile_cookies(id, &existing)?;
        Ok(count)
    }

    pub async fn export_cookies(&self, id: Uuid, format: CookieFormat) -> Result<String> {
        let cookies = self.get_cookies(id).await?;
        Ok(format_cookies(&cookies, format)?)
    }

    pub async fn clear_cookies(&self, id: Uuid) -> Result<()> {
        let active = self.sessions.lock().unwrap().get(&id).cloned();
        if let Some(session) = active {
            if session.browser.running().await {
                let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
                let _ = session.browser.clear_cookies().await;
            }
        }
        self.store.clear_profile_cookies(id)?;
        Ok(())
    }

    pub async fn cookie_robot(&self, id: Uuid, spec: CookieRobotSpec) -> Result<Value> {
        ensure!(!spec.urls.is_empty() && spec.urls.len() <= 50, "Укажите от 1 до 50 адресов для прогрева");
        for url in &spec.urls {
            hutr_core::model::web_url(url)?;
        }
        let was_open = self.sessions.lock().unwrap().contains_key(&id);
        if !was_open {
            self.start(id, spec.headless).await?;
        }
        let session = self.session(id)?;
        let dwell = Duration::from_secs(spec.dwell_secs.clamp(1, 30));
        let mut visited = 0usize;
        let mut errors = Vec::new();
        {
            let _op = session.operation.lock().await;
            for url in &spec.urls {
                match session.browser.navigate(None, url).await {
                    Ok(_) => {
                        visited += 1;
                        let step_sleep = dwell / 2;
                        tokio::time::sleep(step_sleep).await;
                        let _ = session
                            .browser
                            .eval_in_tab("window.scrollTo({top: document.body.scrollHeight * 0.45, behavior: 'smooth'});")
                            .await;
                        tokio::time::sleep(dwell.saturating_sub(step_sleep)).await;
                        let _ = session
                            .browser
                            .eval_in_tab("window.scrollTo({top: 0, behavior: 'smooth'});")
                            .await;
                    }
                    Err(e) => errors.push(format!("{url}: {e}")),
                }
            }
        }
        let cookie_count = self.get_cookies(id).await.map(|c| c.len()).unwrap_or(0);
        if !was_open && spec.close_after {
            let _ = self.stop(id).await;
        }
        Ok(json!({
            "id": id,
            "visited": visited,
            "total": spec.urls.len(),
            "cookieCount": cookie_count,
            "errors": errors
        }))
    }
}
