use super::*;
use hutr_fingerprint::extensions::Library;
#[cfg(test)]
use hutr_fingerprint::extensions::Extension;
use hutr_sdk::ExtensionInfo;
#[cfg(test)]
use std::collections::BTreeSet;

fn active_profile(config: &Config, id: Uuid) -> Result<()> {
    ensure!(
        !config.archived_at.contains_key(&id),
        "Сначала восстановите профиль из архива"
    );
    ensure!(config.profiles.contains_key(&id), "Профиль не найден");
    Ok(())
}

impl Manager {
    pub fn profile_extensions(&self, id: Uuid) -> Result<Vec<ExtensionInfo>> {
        active_profile(&self.store.snapshot()?, id)?;
        Ok(Library::load(&self.data)?
            .0
            .into_iter()
            .map(|item| ExtensionInfo {
                id: item.id(),
                enabled: item.profiles.contains(&id),
                name: item.name,
                version: item.version,
                permissions: item.access.into_iter().collect(),
            })
            .collect())
    }

    pub fn set_profile_extensions(
        &self,
        ids: &[Uuid],
        extensions: &[Uuid],
    ) -> Result<usize> {
        self.edit_extensions(ids, extensions, None, None)
    }

    pub fn patch_profile_extensions(
        &self,
        ids: &[Uuid],
        enable: &[Uuid],
        disable: &[Uuid],
        expected: Option<&Library>,
    ) -> Result<usize> {
        ensure!(
            !enable.is_empty() || !disable.is_empty(),
            "Выберите расширения для изменения"
        );
        self.edit_extensions(ids, enable, Some(disable), expected)
    }

    fn edit_extensions(
        &self,
        ids: &[Uuid],
        extensions: &[Uuid],
        disable: Option<&[Uuid]>,
        expected: Option<&Library>,
    ) -> Result<usize> {
        let profiles = ids.iter().copied().collect::<HashSet<_>>();
        let selected = extensions.iter().copied().collect::<HashSet<_>>();
        let removed = disable
            .unwrap_or_default()
            .iter()
            .copied()
            .collect::<HashSet<_>>();
        ensure!(!profiles.is_empty(), "Выберите хотя бы один профиль");
        ensure!(profiles.len() == ids.len(), "Профили повторяются");
        ensure!(selected.len() == extensions.len(), "Расширения повторяются");
        ensure!(
            removed.len() == disable.unwrap_or_default().len(),
            "Расширения повторяются"
        );
        ensure!(
            selected.is_disjoint(&removed),
            "Нельзя включить и отключить одно расширение"
        );
        ensure!(
            profiles.len().saturating_mul(selected.len()) <= hutr_fingerprint::extensions::MAX_ASSIGNMENTS,
            "Слишком много назначений для библиотеки"
        );
        Library::update(&self.data, |library| {
            let config = self.store.snapshot()?;
            for id in ids {
                active_profile(&config, *id)?;
            }
            let available = library
                .0
                .iter()
                .map(|item| item.id())
                .collect::<HashSet<_>>();
            ensure!(
                available.len() == library.0.len(),
                "Библиотека содержит повторяющиеся расширения"
            );
            ensure!(
                selected.is_subset(&available) && removed.is_subset(&available),
                "Расширение не найдено. Обновите список библиотеки"
            );
            let previous = expected.map(|snapshot| {
                snapshot
                    .0
                    .iter()
                    .map(|item| (item.id(), &item.profiles))
                    .collect::<std::collections::HashMap<_, _>>()
            });
            for item in &mut library.0 {
                let key = item.id();
                let enable = selected.contains(&key);
                if !enable && disable.is_some() && !removed.contains(&key) {
                    continue;
                }
                if let Some(previous) = &previous {
                    ensure!(
                        previous.get(&key).is_some_and(|before| {
                            before
                                .symmetric_difference(&item.profiles)
                                .all(|id| !profiles.contains(id))
                        }),
                        "Назначения изменились. Откройте окно заново"
                    );
                }
                if enable {
                    item.check()?;
                    item.profiles.extend(profiles.iter().copied());
                } else {
                    item.profiles.retain(|id| !profiles.contains(id));
                }
            }
            Ok(())
        })?;
        let _ = self.events.send(json!({"type":"extensions.changed"}));
        Ok(ids.len())
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/extensions.rs"]
mod tests;
