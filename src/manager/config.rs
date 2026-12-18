use super::*;

impl Manager {
    pub fn save(&self, entity: &str, id: Option<Uuid>, value: Value) -> Result<Uuid> {
        if entity == "proxy" { return self.save_proxy(id, value); }
        if entity == "tunnel" { return self.save_tunnel(id, value); }
        let id = id.unwrap_or_else(Uuid::new_v4);
        self.store.update_with_details(|config,db| {
            match entity {
                "profile" => {
                    ensure!(!config.archived_at.contains_key(&id), "Сначала восстановите профиль из архива");
                    if let Some(details) = value.get("organization") {
                        let info:crate::organization::Details = serde_json::from_value(details.clone())?;
                        info.normalized()?.write(db,id)?;
                    }
                    let runtime_specified = value.pointer("/settings/runtime").is_some();
                    let route_specified = value.pointer("/settings/proxy").is_some();
                    let mut profile: Profile = serde_json::from_value(value)?;
                    if let Some(existing) = config.profiles.get(&id) {
                        ensure!(!runtime_specified || profile.settings.runtime == existing.settings.runtime,
                            "Для смены среды создайте копию профиля с новым UUID");
                        profile.settings.runtime = existing.settings.runtime;
                        if !route_specified && matches!(existing.settings.proxy, Some(Binding::Tunnel(_))) {
                            profile.settings.proxy = existing.settings.proxy.clone();
                        }
                    }
                    ensure!(!profile.name.trim().is_empty(), "Укажите имя профиля");
                    profile.settings.validate()?;
                    validate_references(config, &profile.settings)?;
                    if let Some(preset) = profile.preset_id { ensure!(config.presets.contains_key(&preset), "Пресет не найден"); }
                    let event=if config.profiles.insert(id,profile).is_some(){"Профиль изменён"}else{"Профиль создан"};
                    crate::storage::desk::log(db,id,event,None)?;
                }
                "preset" => {
                    let preset: ProfileSettings = serde_json::from_value(value)?;
                    put_preset(config, id, preset)?;
                }
                "group" => {
                    let group: ProxyGroup = serde_json::from_value(value)?;
                    ensure!(!group.name.trim().is_empty() && !group.proxy_ids.is_empty(), "Укажите название и прокси группы");
                    ensure!(group.proxy_ids.iter().all(|id| config.proxies.contains_key(id)), "Прокси группы не найден");
                    ensure!(group.proxy_ids.iter().collect::<HashSet<_>>().len() == group.proxy_ids.len(), "Прокси повторяется в группе");
                    config.groups.insert(id, group);
                }
                "script" => {
                    let script: UserScript = serde_json::from_value(value)?;
                    script.validate()?;
                    config.scripts.insert(id, script);
                }
                "scenario" => {
                    let scenario: Scenario = serde_json::from_value(value)?;
                    ensure!(!scenario.name.trim().is_empty() && (1..=100).contains(&scenario.steps.len()), "Нужны имя и от 1 до 100 шагов");
                    for (i, step) in scenario.steps.iter().enumerate() {
                        step.validate().map_err(|e| anyhow::anyhow!("Шаг {}. {e}", i + 1))?;
                        if let StepAction::Script { id, .. } = &step.action {
                            ensure!(config.scripts.contains_key(id), "Шаг {}. Скрипт не найден", i + 1);
                        }
                    }
                    scenario.input_names()?;
                    config.scenarios.insert(id, scenario);
                }
                "request_collection" => {
                    let collection: RequestCollection = serde_json::from_value(value)?;
                    collection.validate()?;
                    ensure!(collection.shared_profiles.iter().all(|key| config.profiles.contains_key(key)), "Профиль для доступа к коллекции не найден");
                    for request in config.saved_requests.values().filter(|request| request.collection_id == id) {
                        request.validate(&collection).with_context(|| format!("Проверьте переменные запроса «{}»", request.name))?;
                    }
                    config.request_collections.insert(id, collection);
                }
                "saved_request" => {
                    let request: SavedRequest = serde_json::from_value(value)?;
                    let collection = config.request_collections.get(&request.collection_id).context("Коллекция не найдена")?;
                    request.validate(collection)?;
                    config.saved_requests.insert(id, request);
                }
                _ => bail!("Неизвестный тип записи"),
            }
            Ok(id)
        })
    }

    pub fn tunnel_key(&self, id: Uuid) -> Result<Value> {
        let config = self.store.snapshot()?;
        let entry = config.tunnels.get(&id).context("Туннель не найден")?;
        let secret = self.secrets.get(entry.credential).context("Введите ключ заново: он недоступен в этом сеансе")?;
        Ok(json!({"secret":secret, "persist":entry.persisted}))
    }

    fn save_tunnel(&self, id: Option<Uuid>, mut value: Value) -> Result<Uuid> {
        let editing = id.is_some();
        let id = id.unwrap_or_else(Uuid::new_v4);
        let object = value.as_object_mut().context("Требуются параметры туннеля")?;
        let secret = object.remove("secret").map(serde_json::from_value::<String>).transpose()?;
        let persist = object.remove("persist").map(serde_json::from_value::<bool>).transpose()?.unwrap_or(false);
        let endpoint: crate::tunnel::Endpoint = serde_json::from_value(value)?;
        endpoint.validate()?;
        let new_key = if let Some(secret) = secret {
            endpoint.validate_secret(&secret)?;
            let key = Uuid::new_v4();
            self.secrets.set(key, secret, persist)?;
            Some(key)
        } else { None };
        let change = self.store.update(|config| {
            let previous = config.tunnels.get(&id);
            ensure!(!editing || previous.is_some(), "VPN уже удалён");
            let (credential, persisted) = match new_key {
                Some(key) => (key, persist),
                None => {
                    let old = previous.context("Введите секрет туннеля")?;
                    ensure!(endpoint.same_server(&old.endpoint), "При смене сервера или протокола введите секрет заново");
                    (old.credential, old.persisted)
                }
            };
            Ok(config.tunnels.insert(id, crate::tunnel::TunnelRecord { endpoint, credential, persisted }))
        });
        match change {
            Ok(previous) => {
                self.health.lock().unwrap().remove(&id);
                if let Some(old) = previous.filter(|_| new_key.is_some()) { self.secrets.forget(old.credential, old.persisted)?; }
                Ok(id)
            }
            Err(error) => {
                if let Some(key) = new_key { self.secrets.forget(key, persist)?; }
                Err(error)
            }
        }
    }

    pub fn set_archived(&self, ids: Vec<Uuid>, archive: bool) -> Result<usize> {
        let ids = ids.into_iter().collect::<std::collections::BTreeSet<_>>();
        ensure!(!ids.is_empty(), "Не выбраны профили");
        let _guards = ids.iter().map(|&id| {
            self.lifecycle(id).try_lock_owned().context("Дождитесь запуска или остановки профиля")
        }).collect::<Result<Vec<_>>>()?;
        {
            let sessions = self.sessions.lock().unwrap();
            ensure!(!ids.iter().any(|id| sessions.contains_key(id)), "Сначала закройте выбранные профили");
        }
        let mut locks = Vec::new();
        self.store.update_with_details(|config,db| {
            for id in &ids {
                ensure!(config.profiles.contains_key(id), "Профиль не найден. Обновите список");
                ensure!(config.archived_at.contains_key(id) != archive, "Статус профиля изменился. Обновите список");
            }
            let stamp = now();
            for &id in &ids {
                if archive {
                    locks.push(Browser::lock_profile(&self.data.join("profiles").join(id.to_string()))?);
                    config.archived_at.insert(id, stamp);
                } else {
                    config.archived_at.remove(&id);
                }
                crate::storage::desk::log(db,id,if archive{"Перенос в архив"}else{"Восстановление из архива"},None)?;
            }
            Ok(ids.len())
        })
    }

    pub fn remove(&self, entity: &str, id: Uuid) -> Result<()> {
        if entity == "proxy" { return self.remove_proxy(id); }
        if entity == "tunnel" {
            let old = self.store.update(|config| {
                ensure!(!binding_in_use(config, &Binding::Tunnel(id)), "Туннель используется профилем или пресетом");
                config.tunnels.remove(&id).context("Туннель не найден")
            })?;
            self.health.lock().unwrap().remove(&id);
            return self.secrets.forget(old.credential, old.persisted);
        }
        let _lifecycle = if entity == "profile" {
            Some(self.lifecycle(id).try_lock_owned().context("Дождитесь запуска или остановки профиля")?)
        } else { None };
        self.store.update_with_details(|config,db| {
            match entity {
                "profile" => {
                    ensure!(!self.sessions.lock().unwrap().contains_key(&id), "Остановите профиль перед удалением");
                    ensure!(!config.archived_at.contains_key(&id), "Сначала восстановите профиль из архива");
                    ensure!(config.profiles.remove(&id).is_some(), "Профиль не найден");
                    for collection in config.request_collections.values_mut() {
                        collection.shared_profiles.remove(&id);
                    }
                    db.execute("DELETE FROM workspace_options WHERE id=?1",[id.to_string()])?;
                    db.execute("DELETE FROM profile_usage WHERE id=?1",[id.to_string()])?;
                    crate::storage::desk::remove_profile(db,id)?;
                    crate::organization::Details::default().write(db,id)?;
                }
                "preset" => {
                    ensure!(!config.profiles.values().any(|value| value.preset_id == Some(id)), "Пресет используется профилем");
                    ensure!(config.presets.remove(&id).is_some(), "Пресет не найден");
                }
                "script" => {
                    let used = config.profiles.values().any(|value| value.settings.script_ids.as_ref().is_some_and(|ids| ids.contains(&id)))
                        || config.presets.values().any(|value| value.script_ids.as_ref().is_some_and(|ids| ids.contains(&id)))
                        || config.scenarios.values().any(|value| value.steps.iter().any(|step| matches!(&step.action, StepAction::Script { id: script, .. } if *script == id)));
                    ensure!(!used, "Скрипт используется профилем, пресетом или сценарием");
                    ensure!(config.scripts.remove(&id).is_some(), "Скрипт не найден");
                }
                "scenario" => ensure!(config.scenarios.remove(&id).is_some(), "Сценарий не найден"),
                "request_collection" => {
                    ensure!(config.request_collections.remove(&id).is_some(), "Коллекция не найдена");
                    config.saved_requests.retain(|_, request| request.collection_id != id);
                }
                "saved_request" => ensure!(config.saved_requests.remove(&id).is_some(), "Запрос не найден"),
                "group" => {
                    ensure!(!binding_in_use(config, &Binding::Group(id)), "Группа используется профилем или пресетом");
                    ensure!(config.groups.remove(&id).is_some(), "Группа не найдена");
                }
                _ => bail!("Неизвестный тип записи"),
            }
            Ok(())
        })?;
        self.refresh();
        Ok(())
    }

    pub fn import_proxies(&self, lines: Vec<String>, persist: bool) -> Result<Value> {
        ensure!(lines.len() <= 250, "Импорт ограничен 250 строками");
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        for (line, value) in lines.iter().enumerate() {
            if value.trim().is_empty() { continue; }
            match Proxy::parse(value.trim(), None) {
                Ok((mut proxy, password)) => {
                    let id = Uuid::new_v4();
                    if let Some(password) = password {
                        proxy.persisted = Some(persist);
                        if self.secrets.set(id, password, persist).is_err() {
                            errors.push(json!({"line":line+1,"error":"Не удалось сохранить секрет. Проверьте системное хранилище"}));
                            continue;
                        }
                    }
                    entries.push((id, proxy));
                }
                Err(error) => errors.push(json!({"line":line+1,"error":error.to_string()})),
            }
        }
        let ids = entries.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        if let Err(error) = self.store.update(|config| { config.proxies.extend(entries.iter().cloned()); Ok(()) }) {
            for (id, proxy) in entries {
                if proxy.username.is_some() { self.secrets.forget(id, persist)?; }
            }
            return Err(error);
        }
        Ok(json!({"ids":ids,"errors":errors}))
    }

    pub fn set_proxy_enabled(&self, id: Uuid, enabled: bool) -> Result<()> {
        self.store.update(|config| {
            config.proxies.get_mut(&id).context("Прокси не найден")?.enabled = enabled;
            Ok(())
        })?;
        if !enabled { self.health.lock().unwrap().remove(&id); }
        self.refresh();
        Ok(())
    }

    pub fn set_probes(&self, probes: Vec<Probe>) -> Result<()> {
        ensure!(probes.len() <= 4, "Укажите до четырёх контрольных адресов");
        for value in &probes {
            crate::model::web_url(&value.url)?;
            ensure!((200..300).contains(&value.status), "Контрольный ответ должен иметь код 2xx");
        }
        self.store.update(|config| { config.probes = probes; Ok(()) })?;
        self.health.lock().unwrap().clear();
        Ok(())
    }
}

pub(super) fn put_preset(config: &mut Config, id: Uuid, preset: ProfileSettings) -> Result<()> {
    ensure!(preset.runtime == ProfileRuntime::Local, "Среда запуска задаётся в профиле");
    ensure!(!preset.system_window_size, "Для системного размера в пресете оставьте поле размера пустым");
    ensure!(!preset.name.trim().is_empty(), "Укажите имя пресета");
    preset.validate()?;
    validate_references(config, &preset)?;
    if preset.start_urls.as_ref().is_some_and(|urls| !urls.is_empty())
        && config.presets.get(&id).is_some_and(|old| old.start_urls != preset.start_urls)
    {
        ensure!(!config.profiles.values().any(|profile| profile.preset_id == Some(id)
            && profile.settings.runtime == ProfileRuntime::Isolated && !profile.settings.isolated_internet && profile.settings.start_urls.is_none()),
            "Профили без сети наследуют адреса этого пресета. Сначала выберите для них «Без стартовых адресов»");
    }
    config.presets.insert(id, preset);
    Ok(())
}

fn validate_references(config: &Config, settings: &ProfileSettings) -> Result<()> {
    match &settings.proxy {
        Some(Binding::Single(id)) => ensure!(config.proxies.contains_key(id), "Прокси не найден"),
        Some(Binding::Group(id)) => ensure!(config.groups.contains_key(id), "Группа не найдена"),
        Some(Binding::Tunnel(id)) => ensure!(config.tunnels.contains_key(id), "Туннель не найден"),
        _ => {}
    }
    if let Some(ids) = &settings.script_ids {
        ensure!(ids.iter().all(|id| config.scripts.contains_key(id)), "Скрипт не найден");
    }
    Ok(())
}

pub(super) fn binding_in_use(config: &Config, binding: &Binding) -> bool {
    config.profiles.values().any(|value| value.settings.proxy.as_ref() == Some(binding))
        || config.presets.values().any(|value| value.proxy.as_ref() == Some(binding))
}
