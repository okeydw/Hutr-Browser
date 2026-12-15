use super::*;
use crate::model::SearchEngine;
use hutr_browser::sdk::{SearchProvider, StartPages, StartupChanges, WindowSize};

pub(crate) const MAX_BYTES: usize = 128 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Source {
    Profile(Uuid),
    Preset(Uuid),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Target {
    Profiles(Vec<Uuid>),
    Preset(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    version: u8,
    changes: StartupChanges,
}

fn validate(changes: &StartupChanges) -> Result<ProfileSettings> {
    ensure!(
        changes.isolated_window.is_none(),
        "Режим среды не входит в шаблон"
    );
    ensure!(
        changes != &StartupChanges::default(),
        "Шаблон не содержит настроек"
    );
    ensure!(
        changes.window_size != Some(WindowSize::Inherit)
            && changes.search_provider != Some(SearchProvider::Inherit)
            && changes.start_urls != Some(StartPages::Inherit),
        "Укажите конкретные значения без наследования"
    );
    if let Some(StartPages::Urls(urls)) = &changes.start_urls {
        ensure!(urls.len() <= 100, "В шаблоне допустимо до 100 адресов");
        for (i, url) in urls.iter().enumerate() {
            ensure!(
                !url.chars().any(|c| c.is_control() || c.is_whitespace()),
                "Адрес {} содержит пробельные или управляющие символы",
                i + 1
            );
        }
    }
    if let Some(SearchProvider::Custom { name, .. }) = &changes.search_provider {
        ensure!(
            !name.chars().any(char::is_control),
            "Проверьте название поисковика"
        );
    }
    let mut settings = ProfileSettings::default();
    super::startup::apply_changes(&mut settings, changes);
    settings.validate()?;
    Ok(settings)
}

fn decode(text: &str) -> Result<(StartupChanges, ProfileSettings)> {
    ensure!(text.len() <= MAX_BYTES, "Размер шаблона превышает 128 КиБ");
    let template: Template =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
            anyhow::anyhow!(
                "Проверьте формат шаблона Hutr. Строка {}, столбец {}",
                e.line(),
                e.column()
            )
        })?;
    ensure!(template.version == 1, "Неизвестная версия шаблона Hutr");
    let settings = validate(&template.changes)?;
    Ok((template.changes, settings))
}

pub(crate) fn preview(text: &str) -> Result<ProfileSettings> {
    Ok(decode(text)?.1)
}

pub(crate) fn encode(settings: &ProfileSettings, urls: bool) -> Result<String> {
    let search_provider = match settings
        .search_engine
        .as_ref()
        .unwrap_or(&SearchEngine::default())
    {
        SearchEngine::Duckduckgo => Some(SearchProvider::DuckDuckGo),
        SearchEngine::Google => Some(SearchProvider::Google),
        SearchEngine::Bing => Some(SearchProvider::Bing),
        SearchEngine::Brave => Some(SearchProvider::Brave),
        SearchEngine::Yandex => Some(SearchProvider::Yandex),
        SearchEngine::Chromium => Some(SearchProvider::Chromium),
        SearchEngine::Custom { name, url } if urls => Some(SearchProvider::Custom {
            name: name.clone(),
            url: url.clone(),
        }),
        SearchEngine::Custom { .. } => None,
    };
    let changes = StartupChanges {
        window_size: Some(
            settings
                .window_size
                .map_or(WindowSize::System, |[w, h]| WindowSize::Fixed(w, h)),
        ),
        search_provider,
        start_urls: urls.then(|| StartPages::Urls(settings.start_urls.clone().unwrap_or_default())),
        isolated_window: None,
    };
    validate(&changes)?;
    let text = serde_json::to_string_pretty(&Template {
        version: 1,
        changes,
    })?;
    ensure!(text.len() <= MAX_BYTES, "Размер шаблона превышает 128 КиБ");
    Ok(text)
}

impl Manager {
    pub(crate) fn export_startup(&self, source: Source, urls: bool) -> Result<String> {
        let config = self.store.snapshot()?;
        match source {
            Source::Preset(id) => {
                encode(config.presets.get(&id).context("Пресет не найден")?, urls)
            }
            Source::Profile(id) => {
                ensure!(
                    !config.archived_at.contains_key(&id),
                    "Сначала восстановите профиль из архива"
                );
                let profile = config.profiles.get(&id).context("Профиль не найден")?;
                let base = profile
                    .preset_id
                    .map(|key| config.presets.get(&key).context("Пресет не найден"))
                    .transpose()?;
                encode(&ProfileSettings::resolve(profile, base), urls)
            }
        }
    }

    pub(crate) fn import_startup(&self, target: Target, text: &str) -> Result<Value> {
        let (changes, _) = decode(text)?;
        match target {
            Target::Profiles(ids) => Ok(json!({"updated":self.update_startup(&ids, &changes)?})),
            Target::Preset(name) => {
                ensure!(
                    !name.chars().any(char::is_control),
                    "Укажите имя пресета в одну строку"
                );
                Ok(json!(self.save_preset_startup(
                    None,
                    Some(name),
                    &changes
                )?))
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/startup_template.rs"]
mod tests;
