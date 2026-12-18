use super::*;
use crate::model::SearchEngine;
use hutr_browser::sdk::{
    PresetInfo, PresetStartup, SearchProvider, StartPages, StartupChanges, StartupInfo, WindowSize,
};

pub(super) fn apply_changes(settings: &mut ProfileSettings, changes: &StartupChanges) {
    if let Some(size) = changes.window_size {
        settings.system_window_size = size == WindowSize::System;
        settings.window_size = match size {
            WindowSize::Fixed(width, height) => Some([width, height]),
            WindowSize::Inherit | WindowSize::System => None,
        };
    }
    if let Some(pages) = &changes.start_urls {
        settings.start_urls = match pages {
            StartPages::Inherit => None,
            StartPages::Urls(urls) => Some(urls.clone()),
        };
    }
    if let Some(search) = &changes.search_provider {
        settings.search_engine = match search {
            SearchProvider::Inherit => None,
            SearchProvider::DuckDuckGo => Some(SearchEngine::Duckduckgo),
            SearchProvider::Google => Some(SearchEngine::Google),
            SearchProvider::Bing => Some(SearchEngine::Bing),
            SearchProvider::Brave => Some(SearchEngine::Brave),
            SearchProvider::Yandex => Some(SearchEngine::Yandex),
            SearchProvider::Chromium => Some(SearchEngine::Chromium),
            SearchProvider::Custom { name, url } => Some(SearchEngine::Custom {
                name: name.clone(),
                url: url.clone(),
            }),
        };
    }
}

fn provider_name(settings: &ProfileSettings) -> Result<String> {
    let provider = serde_json::to_value(settings.search_engine.as_ref().unwrap_or(&SearchEngine::default()))?;
    Ok(provider["provider"].as_str().context("Неизвестный поисковик")?.to_owned())
}

fn describe_preset(config: &Config, id: Uuid) -> Result<PresetStartup> {
    let preset = config.presets.get(&id).context("Пресет не найден")?;
    let mut profile_count = 0;
    let mut archived_count = 0;
    for (profile_id, profile) in &config.profiles {
        if profile.preset_id != Some(id) {
            continue;
        }
        if config.archived_at.contains_key(profile_id) {
            archived_count += 1;
        } else {
            profile_count += 1;
        }
    }
    Ok(PresetStartup {
        id,
        name: preset.name.clone(),
        search_provider: provider_name(preset)?,
        window_size: preset.window_size,
        start_page_count: preset.start_urls.as_ref().map_or(0, Vec::len),
        profile_count,
        archived_count,
    })
}

impl Manager {
    pub(crate) fn preset_startup(&self, id: Uuid) -> Result<PresetStartup> {
        describe_preset(&self.store.snapshot()?, id)
    }

    pub(crate) fn save_preset_startup(
        &self,
        id: Option<Uuid>,
        name: Option<String>,
        changes: &StartupChanges,
    ) -> Result<PresetStartup> {
        ensure!(changes.isolated_window.is_none(), "Режим окна задаётся в профиле");
        ensure!(name.is_some() || *changes != StartupChanges::default(), "Выберите изменение пресета");
        self.store.update(|config| {
            let mut preset = match id {
                Some(key) => config.presets.get(&key).context("Пресет не найден")?.clone(),
                None => ProfileSettings::default(),
            };
            if let Some(name) = name {
                preset.name = name.trim().to_owned();
            }
            apply_changes(&mut preset, changes);
            preset.system_window_size = false;
            let key = id.unwrap_or_else(Uuid::new_v4);
            super::config::put_preset(config, key, preset)?;
            describe_preset(config, key)
        })
    }

    pub(crate) fn list_presets(&self) -> Result<Vec<PresetInfo>> {
        let (_, config) = self.store.panel_snapshot()?;
        let mut presets = vec![PresetInfo {
            id: None,
            name: crate::model::STANDARD.into(),
        }];
        for (id, preset) in crate::model::visible_presets(&config) {
            presets.push(PresetInfo {
                id: Some(id),
                name: preset["name"]
                    .as_str()
                    .context("Нет имени пресета")?
                    .to_owned(),
            });
        }
        Ok(presets)
    }

    pub(crate) fn update_startup(&self, ids: &[Uuid], changes: &StartupChanges) -> Result<usize> {
        ensure!(!ids.is_empty(), "Выберите хотя бы один профиль");
        ensure!(
            ids.iter().collect::<HashSet<_>>().len() == ids.len(),
            "Профили повторяются"
        );
        ensure!(
            *changes != StartupChanges::default(),
            "Выберите хотя бы одну настройку запуска"
        );
        ensure!(
            serde_json::to_vec(changes)?.len().saturating_mul(ids.len()) <= 2 * 1024 * 1024,
            "Слишком много данных для одной операции. Разделите профили на группы"
        );
        let mut patch = ProfileSettings::default();
        apply_changes(&mut patch, changes);
        patch.validate()?;
        self.store.update(|config| {
            for id in ids {
                ensure!(
                    !config.archived_at.contains_key(id),
                    "Сначала восстановите профиль из архива"
                );
                let profile = config.profiles.get_mut(id).context("Профиль не найден")?;
                if let Some(window) = changes.isolated_window {
                    ensure!(profile.settings.runtime == ProfileRuntime::Isolated, "Для смены режима окна выберите только изолированные профили");
                    profile.settings.isolated_window = window;
                    profile.settings.isolated_chromium &= window;
                    profile.settings.isolated_gpu &= window;
                    profile.settings.isolated_nested &= window;
                }
                apply_changes(&mut profile.settings, changes);
                if changes.start_urls.is_some()
                    && profile.settings.runtime == ProfileRuntime::Isolated
                    && !profile.settings.isolated_internet
                {
                    let preset = profile.preset_id.and_then(|key| config.presets.get(&key));
                    let pages = profile
                        .settings
                        .start_urls
                        .as_ref()
                        .or_else(|| preset?.start_urls.as_ref());
                    ensure!(
                        pages.is_none_or(Vec::is_empty),
                        "Для профилей без сети выберите запуск без стартовых адресов"
                    );
                }
            }
            Ok(ids.len())
        })
    }

    pub(crate) fn profile_startup(&self, id: Uuid) -> Result<StartupInfo> {
        let config = self.store.snapshot()?;
        ensure!(
            !config.archived_at.contains_key(&id),
            "Сначала восстановите профиль из архива"
        );
        let profile = config.profiles.get(&id).context("Профиль не найден")?;
        let preset = profile
            .preset_id
            .map(|key| config.presets.get(&key).context("Пресет не найден"))
            .transpose()?;
        let settings = ProfileSettings::resolve(profile, preset);
        Ok(StartupInfo {
            isolated_window: settings.isolated_window,
            preset_id: profile.preset_id,
            search_provider: provider_name(&settings)?,
            window_size: settings.window_size,
            start_page_count: settings.start_urls.as_ref().map_or(0, Vec::len),
        })
    }
}
