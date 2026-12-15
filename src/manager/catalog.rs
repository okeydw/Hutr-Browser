use super::Manager;
use crate::{model::Config, organization::Details};
use anyhow::{ensure, Result};
use hutr_browser::sdk::{CatalogEntry, CatalogFilter, ProfileInfo};
use std::cmp::Reverse;

impl Manager {
    fn summaries(&self, config: &Config, archived: bool) -> Vec<ProfileInfo> {
        let sessions = self.sessions.lock().unwrap();
        config
            .profiles
            .iter()
            .filter(|(id, _)| config.archived_at.contains_key(id) == archived)
            .map(|(&id, profile)| {
                let session = sessions.get(&id);
                ProfileInfo {
                    id,
                    name: profile.name.clone(),
                    runtime: profile.settings.runtime,
                    isolated_window: profile.settings.isolated_window,
                    open: session.is_some(),
                    webdriver: session.is_some_and(|s| s.webdriver_id.is_some()),
                    tab_count: session.map_or(0, |s| s.browser.tab_count()),
                }
            })
            .collect()
    }

    pub(crate) fn list_profiles(&self) -> Result<Vec<ProfileInfo>> {
        Ok(self.summaries(&self.store.snapshot()?, false))
    }

    pub(crate) fn profile_catalog(&self, filter: CatalogFilter) -> Result<Vec<CatalogEntry>> {
        ensure!(
            filter.query.chars().count() <= 256,
            "Запрос длиннее 256 символов"
        );
        ensure!(
            filter.tags.iter().all(|tag| !tag.trim().is_empty()),
            "Укажите непустые метки"
        );
        let criteria = Details {
            folder: filter.folder.clone().unwrap_or_default(),
            tags: filter.tags,
            ..Default::default()
        }
        .normalized()?;
        let folder = filter.folder.map(|_| criteria.folder.to_lowercase());
        let tags: Vec<_> = criteria.tags.iter().map(|tag| tag.to_lowercase()).collect();
        let query = filter.query.to_lowercase();
        let (config, mut details) = self.store.profile_snapshot()?;
        let mut rows = Vec::new();
        for profile in self.summaries(&config, filter.archived) {
            if filter.runtime.is_some_and(|v| v != profile.runtime)
                || filter.open.is_some_and(|v| v != profile.open)
                || filter.webdriver.is_some_and(|v| v != profile.webdriver)
            {
                continue;
            }
            let item = details.remove(&profile.id).unwrap_or_default();
            if filter.pinned.is_some_and(|v| v != item.pinned)
                || folder
                    .as_ref()
                    .is_some_and(|value| *value != item.folder.to_lowercase())
            {
                continue;
            }
            if !tags.is_empty() {
                let labels: Vec<_> = item.tags.iter().map(|tag| tag.to_lowercase()).collect();
                if !tags.iter().all(|tag| labels.contains(tag)) {
                    continue;
                }
            }
            if !query.is_empty() {
                let text = format!(
                    "{} {} {} {}",
                    profile.id,
                    profile.name,
                    item.folder,
                    item.tags.join(" ")
                )
                .to_lowercase();
                if !query.split_whitespace().all(|word| text.contains(word)) {
                    continue;
                }
            }
            rows.push(CatalogEntry {
                archived_at: config.archived_at.get(&profile.id).copied(),
                profile,
                folder: item.folder,
                tags: item.tags,
                pinned: item.pinned,
            });
        }
        rows.sort_by_cached_key(|row| {
            (
                Reverse(row.archived_at),
                !row.pinned,
                row.profile.name.to_lowercase(),
                row.profile.id,
            )
        });
        Ok(rows)
    }
}
