use super::*;
use crate::organization::Details;
use hutr_browser::sdk::ProfileCopy;

impl Manager {
    pub fn copy_profile(&self, source: Uuid, options: ProfileCopy) -> Result<Uuid> {
        let name = options.name.trim();
        let key = name.to_lowercase();
        ensure!(
            !name.is_empty() && !name.chars().any(char::is_control),
            "Укажите название копии в одну строку"
        );
        ensure!(
            options.runtime != ProfileRuntime::Isolated
                || !(options.start_urls || options.site_rules),
            "Стартовые страницы и правила сайтов доступны только для локальной копии"
        );
        self.store.update_with_details(|config, db| {
            ensure!(
                !config.archived_at.contains_key(&source),
                "Сначала восстановите профиль из архива"
            );
            let profile = config
                .profiles
                .get(&source)
                .context("Исходный профиль не найден")?;
            ensure!(
                !config
                    .profiles
                    .values()
                    .any(|entry| entry.name.trim().to_lowercase() == key),
                "Такое название уже занято. Укажите другое название копии"
            );
            let preset = profile
                .preset_id
                .map(|key| config.presets.get(&key).context("Пресет не найден"))
                .transpose()?;
            let resolved = ProfileSettings::resolve(profile, preset);
            let mut settings = ProfileSettings {
                runtime: options.runtime,
                ..Default::default()
            };
            if options.window_size {
                settings.window_size = resolved.window_size;
                settings.system_window_size = resolved.system_window_size;
            }
            if options.search_engine {
                settings.search_engine = resolved.search_engine;
            }
            if options.start_urls {
                settings.start_urls = resolved.start_urls;
            }
            if options.site_rules {
                settings.privacy = resolved.privacy;
                settings.blocked_resources = resolved.blocked_resources;
            }
            settings.validate()?;
            let id = Uuid::new_v4();
            if options.folder_and_tags {
                let info = Details::read(db, source)?;
                Details {
                    folder: info.folder,
                    tags: info.tags,
                    ..Default::default()
                }
                .normalized()?
                .write(db, id)?;
            }
            config.profiles.insert(
                id,
                Profile {
                    name: name.to_owned(),
                    preset_id: None,
                    settings,
                },
            );
            Ok(id)
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/profile_copy.rs"]
mod tests;
