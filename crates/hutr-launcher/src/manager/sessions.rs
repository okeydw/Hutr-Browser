use super::*;
use crate::engine::{DriverPlan, DriverRequest};
use hutr_sdk::{StopResult, StopState, StopTarget};

#[derive(Clone, Copy)]
enum WindowMode {
    Manual(bool),
    ProfileDefault,
}

#[derive(Debug)]
pub(crate) struct StartFailure {
    error: anyhow::Error,
    stage: &'static str,
    page: Option<usize>,
}

impl StartFailure {
    pub(crate) fn cancelled(&self) -> bool {
        self.stage == "shutdown"
    }

    fn new(stage: &'static str, error: anyhow::Error) -> Self {
        let (stage, page) = match error.downcast_ref::<crate::engine::StartupTabError>() {
            Some(tab) if tab.page.is_some() => ("start_urls", tab.page),
            Some(_) => ("first_tab", None),
            None => (stage, None),
        };
        Self { error, stage, page }
    }

    fn details(&self, id: Uuid) -> Value {
        let mut details = json!({"id":id, "stage":self.stage});
        if let Some(page) = self.page {
            details["startPageNumber"] = json!(page);
        }
        details
    }

    pub(crate) fn batch_result(&self, id: Uuid) -> Value {
        let mut row = self.details(id);
        row["error"] = json!(self.error.to_string());
        row
    }
}

impl From<StartFailure> for anyhow::Error {
    fn from(failure: StartFailure) -> Self {
        failure.error
    }
}

impl Manager {
    pub fn begin_shutdown(&self) {
        self.closing.store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn closing(&self) -> bool {
        self.closing.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn has_pending_start(&self) -> bool {
        self.active_starts.try_write().is_err()
    }

    pub async fn start(&self, id: Uuid, headless: bool) -> Result<Value> {
        self.start_profile(id, None, WindowMode::Manual(headless)).await?.context("Не удалось открыть профиль")
    }

    pub(crate) async fn start_default(&self, id: Uuid) -> Result<Value, StartFailure> {
        self.start_profile(id, None, WindowMode::ProfileDefault).await?
            .context("Не удалось открыть профиль")
            .map_err(|error| StartFailure::new("profile", error))
    }

    pub async fn start_driver(&self, request: DriverRequest) -> Result<Value> {
        let mut plan = request.resolve(&self.store.snapshot()?);
        let id = Uuid::new_v4();
        while let Some(choice) = plan.first() {
            if let Some(session) = self.start_profile(choice.profile, Some((id, &mut plan)), WindowMode::Manual(false)).await? {
                ensure!(self.driver_session(id).is_some(), "Профиль закрыт во время создания сессии");
                return Ok(session);
            }
        }
        bail!("Нужен доступный hutr:profileId и совместимые параметры Chromium и платформы")
    }

    async fn isolated_command(&self, id: Uuid) -> Result<std::process::Command> {
        #[cfg(test)]
        if let Some(launcher) = self.isolated_launcher { return launcher(id); }
        crate::isolation::session_command(id).await
    }

    async fn start_profile(&self, id: Uuid, driver: Option<(Uuid, &mut DriverPlan)>, mode: WindowMode) -> Result<Option<Value>, StartFailure> {
        let _start = self.lifecycle(id).lock_owned().await;
        let _active = self.active_starts.read().await;
        if self.closing() {
            return Err(StartFailure::new("shutdown", anyhow::anyhow!("Hutr завершает работу")));
        }
        let webdriver = driver.is_some();
        let mut stage = "profile";
        self.open_locked(id, driver, mode, &mut stage).await.map_err(|error| {
            let failure = StartFailure::new(stage, error);
            let mut details = failure.details(id);
            details["webdriver"] = json!(webdriver);
            self.event("profile.start.failed", details);
            failure
        })
    }

    async fn open_locked(&self, id: Uuid, driver: Option<(Uuid, &mut DriverPlan)>, mode: WindowMode, stage: &mut &'static str) -> Result<Option<Value>> {
        let webdriver_id = driver.as_ref().map(|(id,_)| *id);
        let active = self.sessions.lock().unwrap().get(&id).cloned();
        if let Some(active) = active {
            if active.browser.running().await {
                *stage = "busy";
                ensure!(webdriver_id.is_none(), "Профиль уже открыт");
                let waiting = active.gateway.as_ref().is_some_and(|gateway| gateway.active().is_none());
                return Ok(Some(json!({"id":id,"state":if waiting {"waiting_proxy"} else {"running"},
                    "runtime":active.settings.runtime,"alreadyRunning":true,"webdriver":active.webdriver_id.is_some()})));
            }
            self.stop_locked(id).await?;
        }
        let directory = hutr_core::paths::AppDirs::load(&self.data).profile_dir(id);
        let (config, lock) = self.store.snapshot_for_start(id, || Browser::lock_profile(&directory))?;
        let profile = config.profiles.get(&id).context("Профиль не найден")?;
        let mut settings = ProfileSettings::resolve(profile, profile.preset_id.and_then(|preset| config.presets.get(&preset)));
        let mut local_home = None;
        let background_guest = settings.runtime == ProfileRuntime::Isolated
            && (self.headless || !self.launcher_enabled || matches!(mode, WindowMode::Manual(true)));
        if let Some(url) = hutr_core::homepage::Home::for_launch(&self.data, &settings, driver.is_some() || background_guest) {
            if url.scheme() == "file" {
                local_home = Some(url);
            } else {
                settings.start_urls = Some(vec![url.to_string()]);
            }
        }
        let headless = match mode {
            WindowMode::Manual(headless) => headless,
            WindowMode::ProfileDefault => settings.runtime == ProfileRuntime::Isolated && !settings.isolated_window,
        };
        if let Some((_, plan)) = &driver {
            ensure!(plan.first().is_some_and(|choice| choice.runtime == settings.runtime),
                "Среда профиля изменилась во время создания сессии");
        }
        let isolated = if settings.runtime == ProfileRuntime::Isolated {
            *stage = "isolated_settings";
            ensure!(self.headless || headless || settings.isolated_window || webdriver_id.is_some(), "Выберите окно Chromium или просмотр Hutr в профиле либо запустите в фоне");
            validate_isolated_settings(&settings)?;
            *stage = "runtime";
            let mut command = self.isolated_command(id).await?;
            if let Some(policy) = &settings.privacy {
                if policy.disable_hardware_acceleration {
                    settings.isolated_gpu = false;
                }
                for (active, key) in [
                    (policy.hide_profile_name, "hide-name"),
                    (policy.do_not_track, "dnt"),
                    (policy.block_third_party_cookies, "third-party"),
                    (policy.block_location, "location"),
                    (policy.block_camera, "camera"),
                    (policy.block_microphone, "microphone"),
                    (policy.strict_referrer(), "referrer"),
                ] {
                    if active {
                        command.arg("--preference").arg(key);
                    }
                }
                if !policy.preferred_language.is_empty() {
                    command.arg("--language").arg(&policy.preferred_language);
                }
            }
            if let Some(options) = &settings.emulation {
                if options.disable_webgl { command.arg("--disable-webgl"); }
                if options.disable_webgpu { command.arg("--disable-webgpu"); }
            }
            if let Some([width, height]) = settings.window_size {
                command.arg("--window-size").arg(width.to_string()).arg(height.to_string());
            }
            Some(command)
        } else { None };
        let extensions = if isolated.is_none() {
            *stage = "extensions";
            hutr_fingerprint::extensions::Library::load(&self.data)?.enabled(id)?
        } else { Vec::new() };
        *stage = "capacity";
        let slot = self.slots.clone().try_acquire_owned().context("Достигнут лимит открытых профилей")?;
        *stage = "connection";
        let binding = if isolated.is_some() && !settings.isolated_internet {
            Binding::Direct
        } else {
            settings.proxy.clone().unwrap_or_default()
        };
        let (gateway, tunnel) = match binding {
            Binding::Direct => (None, None),
            Binding::Tunnel(key) => {
                let record = config.tunnels.get(&key).context("Туннель не найден")?;
                let (tunnel, gateway) = self.start_tunnel(key, record).await?;
                (Some(gateway), Some(tunnel))
            }
            _ => (Some(Arc::new(Gateway::listen(self.candidate(&config, &binding)).await?)), None),
        };
        let waiting = gateway.as_ref().is_some_and(|value| value.active().is_none());
        let mut startup = settings.clone();
        let isolated_window = self.launcher_enabled && settings.runtime == ProfileRuntime::Isolated && settings.isolated_window && !self.headless && !headless;
        let chromium_window = isolated_window && settings.isolated_chromium;
        startup.isolated_window = isolated_window && !chromium_window;
        startup.isolated_chromium = false;
        startup.isolated_gpu = false;
        startup.isolated_nested = false;
        if waiting { startup.start_urls = None; }
        let deferred = if driver.is_some() { startup.start_urls.take() } else { None };
        *stage = "chromium";
        let mut vault_bridge = None;
        let browser = match isolated {
            Some(mut command) => {
                if settings.isolated_internet && gateway.is_none() {
                    command.arg("--internet");
                }
                if chromium_window {
                    command.arg("--chromium-window");
                    if settings.isolated_gpu {
                        command.arg("--gpu");
                    }
                    if settings.isolated_nested {
                        command.arg("--nested");
                    }
                }
                *stage = "extensions";
                let staging = tempfile::tempdir_in(&directory)?;
                if chromium_window && webdriver_id.is_none() {
                    vault_bridge = hutr_vault::bridge::start(staging.path(), id, Some(&self.vault_requests)).await?;
                }
                let services = crate::isolation::relay::Services {
                    gateway: gateway.as_ref().map(|g| g.address().port()),
                    keeper: vault_bridge.as_ref().map(|bridge| bridge.port),
                };
                let bookmarks = self.store.bookmarks(Some(id))?;
                let home = local_home.as_ref().map(|_| self.data.join("home/index.html"));
                let bundle = {
                    let options = settings.clone();
                    tokio::task::spawn_blocking(move || crate::isolation::bundle::prepare(
                        &directory, staging.path(), id, &options, &bookmarks, home.as_deref()
                    )).await??
                };
                if local_home.is_some() {
                    local_home = Some(url::Url::parse("file:///home/hutr/session/home/index.html")?);
                }
                *stage = "chromium";
                let media_dir = hutr_core::paths::AppDirs::load(&self.data).media_dir();
                let _ = std::fs::create_dir_all(&media_dir);
                Browser::start_isolated_locked(command, lock, &media_dir, &startup, Some(bundle), services).await?
            }
            None => {
                let options = self.store.workspace(id)?;
                let binary = match options.managed {
                    Some(key) => crate::engines::binary(&self.data, key)?,
                    None if options.system_chrome => crate::engine::find_system_chrome()
                        .context("Системный Google Chrome не найден. Установите Google Chrome или выберите стандартный движок Hutr")?,
                    None => self.chromium.binary().await?,
                };
                let folders = (!options.shared_folders).then(||hutr_core::workspace::root(&self.data,id));
                let interactive = self.launcher_enabled && webdriver_id.is_none() && !self.headless && !headless;
                let badge_path = directory.join("hutr-badge.json");
                if profile.icon.is_some() || profile.icon_color.is_some() {
                    let _ = std::fs::create_dir_all(&directory);
                    let _ = std::fs::write(
                        &badge_path,
                        serde_json::to_vec(&json!({
                            "icon": profile.icon,
                            "iconColor": profile.icon_color,
                        }))
                        .unwrap_or_default(),
                    );
                } else {
                    let _ = std::fs::remove_file(&badge_path);
                }
                vault_bridge = hutr_vault::bridge::start(&directory, id, interactive.then_some(&self.vault_requests)).await?;
                let media_dir = hutr_core::paths::AppDirs::load(&self.data).media_dir();
                let _ = std::fs::create_dir_all(&media_dir);
                Browser::start_with_folders(&binary, &directory, lock, &media_dir, &startup, &extensions,
                    gateway.as_deref().map(Gateway::address), self.headless || headless,folders.as_deref(),&self.store.bookmarks(Some(id))?).await?
            }
        };
        if let Ok(staged) = self.store.profile_cookies(id) {
            if !staged.is_empty() {
                let cdp_cookies: Vec<Value> = staged
                    .iter()
                    .map(hutr_core::cookies::cookie_to_cdp)
                    .collect();
                let _ = browser.cookies(cdp_cookies).await;
            }
        }
        let response = if let Some((session_id, plan)) = driver {
            *stage = "webdriver";
            let initialized = async {
                let version = browser.product_version().await?;
                let Some(choice) = plan.select(settings.runtime, &version)? else {
                    bail!("Версия Chromium {version} не соответствует browserVersion");
                };
                if choice.profile != id {
                    return Ok(None);
                }
                browser.configure_driver(choice.timeouts, choice.strategy, choice.strict_file);
                browser.enable_dialogs(choice.behavior).await?;
                browser.open_urls(deferred.unwrap_or_default(), None).await?;
                Ok(Some(choice.response(session_id, &version)))
            }.await;
            match initialized {
                Ok(Some(response)) => Some(response),
                other => {
                    browser.stop().await;
                    return other;
                }
            }
        } else {
            if (settings.runtime == ProfileRuntime::Local || chromium_window) && settings.start_urls.as_ref().is_none_or(Vec::is_empty) {
                *stage = "start_page";
                if let Err(error) = browser.open_start_page(local_home.as_ref()).await {
                    browser.stop().await;
                    return Err(error);
                }
            }
            None
        };
        let manual_window = webdriver_id.is_none() && settings.runtime == ProfileRuntime::Local && !self.headless && !headless;
        let tab_updates = Mutex::new(browser.tab_changes());
        let session = Arc::new(Session { opened_at:Instant::now(),instance_id: Uuid::new_v4(), manual_window, isolated_window, browser, settings, gateway, tunnel, webdriver_id,
            vault_bridge: Mutex::new(vault_bridge),
            waiting_since: Mutex::new(waiting.then(Instant::now)), operation: Arc::new(AsyncMutex::new(())), tab_updates, slot: Mutex::new(Some(slot)) });
        if waiting && session.settings.start_urls.as_ref().is_some_and(|urls| !urls.is_empty()) {
            let waiting_session = Arc::downgrade(&session);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let Some(session) = waiting_session.upgrade() else { break };
                    if !session.browser.running().await { break; }
                    if session.gateway.as_deref().and_then(Gateway::active).is_some() {
                        if let Ok(_operation) = session.operation.try_lock() {
                            let _ = session.browser.open_urls(session.settings.start_urls.clone().unwrap_or_default(), None).await;
                        }
                        break;
                    }
                }
            });
        }
        {
            let _update = self.route_updates.lock().unwrap();
            self.sessions.lock().unwrap().insert(id, session.clone());
            self.registry.write(
                id,
                session.instance_id,
                if self.launcher_enabled { "gui" } else { "headless" },
                match session.settings.runtime {
                    ProfileRuntime::Local => "local",
                    ProfileRuntime::Isolated => "isolated",
                },
                session.webdriver_id.is_some(),
            );
            if self.store.record_launch(id, now()).is_err() {
                self.event("profile.history.failed", json!({"id":id}));
            }
            self.event("profile.started", json!({
                "id":id,"waitingProxy":waiting,"runtime":session.settings.runtime,"webdriver":session.webdriver_id.is_some()
            }));
            if waiting {
                self.proxy_event(&config, id, None, None, "startup", None, 0);
            }
        }
        self.refresh();
        let waiting = session.gateway.as_ref().is_some_and(|gateway| gateway.active().is_none());
        Ok(Some(response.unwrap_or_else(|| json!({
            "id":id, "instanceId":session.instance_id, "runtime":session.settings.runtime,
            "alreadyRunning":false, "webdriver":false, "headless":!(manual_window || isolated_window),
            "state":if waiting {"waiting_proxy"} else {"running"}
        }))))
    }

    pub async fn show_window(&self, id: Uuid) -> Result<Value> {
        let _start = self.lifecycle(id).lock_owned().await;
        let session = self.session(id)?;
        ensure!(session.manual_window, "Доступно только для открытого вручную локального окна");
        tokio::time::timeout(Duration::from_secs(4), session.browser.show_window()).await
            .context("Окно профиля не отвечает")??;
        Ok(Value::Null)
    }

    pub(crate) async fn open_session_page(&self, id: Uuid, page: crate::engine::SessionPage) -> Result<Value> {
        let _start = self.lifecycle(id).lock_owned().await;
        let session = self.session(id)?;
        ensure!(session.interactive_window(), "Для диагностики откройте окно Chromium вручную");
        let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
        session.browser.open_session_page(page).await?;
        Ok(Value::Null)
    }

    pub(super) async fn monitor_sessions(&self) {
        let mut timer = tokio::time::interval(Duration::from_millis(350));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            stream::iter(self.snapshot_sessions())
                .for_each_concurrent(16, |(id, session)| async move {
                    if session.browser.running().await {
                        if session.tab_updates.lock().unwrap().borrow_and_update().has_changed() {
                            let _ = self.events.send(json!({"id":Uuid::new_v4(),"time":now(),"type":"profile.tabs.changed",
                                "details":{"id":id,"instanceId":session.instance_id}}));
                        }
                        if !(session.manual_window || (session.isolated_window && session.webdriver_id.is_none())) || session.browser.has_tabs()
                            || !session.browser.confirmed_empty().await { return; }
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                    let Ok(_start) = self.lifecycle(id).try_lock_owned() else { return };
                    if !self.session(id).is_ok_and(|current| Arc::ptr_eq(&current, &session)) { return; }
                    if session.browser.running().await {
                        let Ok(_op) = session.operation.try_lock() else { return };
                        if !session.browser.confirmed_empty().await { return; }
                    }
                    let _ = self.stop_locked(id).await;
                }).await;
        }
    }

    pub async fn start_clean_auth(&self, id: Uuid, url: Option<&str>) -> Result<Value> {
        let _start = self.lifecycle(id).lock_owned().await;
        ensure!(!self.closing(), "Hutr завершает работу");
        ensure!(
            !self.sessions.lock().unwrap().contains_key(&id),
            "Сначала остановите профиль перед чистым запуском"
        );
        let config = self.store.snapshot()?;
        let profile = config.profiles.get(&id).context("Профиль не найден")?;
        let settings = ProfileSettings::resolve(
            profile,
            profile.preset_id.and_then(|preset| config.presets.get(&preset)),
        );
        ensure!(
            settings.runtime == ProfileRuntime::Local,
            "Чистый запуск доступен только для локальных профилей"
        );
        let target_url = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => hutr_core::model::web_url(raw)?.to_string(),
            None => "https://accounts.google.com/".to_owned(),
        };
        let directory = hutr_core::paths::AppDirs::load(&self.data).profile_dir(id);
        std::fs::create_dir_all(&directory)?;
        let lock = Browser::lock_profile(&directory)?;
        drop(lock);
        let options = self.store.workspace(id)?;
        let binary = match options.managed {
            Some(key) => crate::engines::binary(&self.data, key)?,
            None => match crate::engine::find_system_chrome() {
                Some(chrome) => chrome,
                None => self.chromium.binary().await?,
            },
        };
        let folders = (!options.shared_folders).then(|| hutr_core::workspace::root(&self.data, id));
        if let Some(root) = &folders {
            hutr_core::workspace::prepare(root)?;
        }
        let binding = settings.proxy.clone().unwrap_or_default();
        let (gateway, tunnel) = match binding {
            Binding::Direct => (None, None),
            Binding::Tunnel(key) => {
                let record = config.tunnels.get(&key).context("Туннель не найден")?;
                let (tunnel, gateway) = self.start_tunnel(key, record).await?;
                (Some(gateway), Some(tunnel))
            }
            _ => (
                Some(Arc::new(
                    Gateway::listen(self.candidate(&config, &binding)).await?,
                )),
                None,
            ),
        };
        let command = crate::engine::clean_auth_command(
            &binary,
            &directory,
            gateway.as_deref().map(Gateway::address),
            folders.as_deref(),
            &target_url,
        );
        let mut child = tokio::process::Command::from(command)
            .spawn()
            .context("Не удалось запустить браузер для чистого входа")?;
        tokio::spawn(async move {
            let _ = child.wait().await;
            drop(gateway);
            drop(tunnel);
        });
        Ok(json!({
            "id": id,
            "mode": "clean_auth",
            "binary": binary.display().to_string(),
            "url": target_url
        }))
    }

    pub async fn stop(&self, id: Uuid) -> Result<Value> {
        let _start = self.lifecycle(id).lock_owned().await;
        ensure!(!self.session(id).is_ok_and(|s| s.webdriver_id.is_some()),
            "Профилем управляет Selenium. Завершите сессию через driver.quit()");
        self.stop_locked(id).await
    }

    pub async fn stop_batch(&self, targets: Vec<StopTarget>) -> Result<Vec<StopResult>> {
        ensure!((1..=50).contains(&targets.len()), "Выберите от 1 до 50 открытых профилей");
        let mut ids = HashSet::new();
        ensure!(targets.iter().all(|target| ids.insert(target.id)), "Профиль указан дважды");
        Ok(stream::iter(targets)
            .map(|target| async move {
                StopResult { id: target.id, state: self.stop_instance(target).await }
            })
            .buffered(4)
            .collect().await)
    }

    pub(crate) async fn stop_instance(&self, target: StopTarget) -> StopState {
        let Ok(_lifecycle) = self.lifecycle(target.id).try_lock_owned() else {
            return StopState::Busy;
        };
        let Some(session) = self.sessions.lock().unwrap().get(&target.id).cloned() else {
            return StopState::AlreadyClosed;
        };
        if session.instance_id != target.instance_id {
            return StopState::Replaced;
        }
        if session.webdriver_id.is_some() {
            return StopState::Webdriver;
        }
        let Ok(_operation) = session.operation.try_lock() else {
            return StopState::Busy;
        };
        match self.stop_locked(target.id).await {
            Ok(_) => StopState::Stopped,
            Err(_) => StopState::Failed,
        }
    }

    fn driver_session(&self, driver: Uuid) -> Option<(Uuid, Arc<Session>)> {
        self.sessions.lock().unwrap().iter().find(|(_, session)| session.webdriver_id == Some(driver))
            .map(|(profile, session)| (*profile, session.clone()))
    }

    pub async fn stop_driver(&self, driver: Uuid) -> Result<Option<Value>> {
        let Some((profile, _)) = self.driver_session(driver) else { return Ok(None) };
        let _start = self.lifecycle(profile).lock_owned().await;
        if self.driver_session(driver).is_none() { return Ok(None); }
        self.stop_locked(profile).await?;
        Ok(Some(Value::Null))
    }

    pub async fn driver_command(&self, driver: Uuid, command: crate::engine::DriverCommand) -> Result<Option<Value>> {
        let Some((_, session)) = self.driver_session(driver) else { return Ok(None) };
        let _lock = session.operation.lock().await;
        if self.driver_session(driver).is_none() { return Ok(None); }
        ensure!(matches!(command, crate::engine::DriverCommand::Alert(_)) ||
            session.gateway.as_ref().is_none_or(|value| value.active().is_some()), "Профиль ожидает прокси");
        session.browser.driver_command(command).await.map(Some)
    }

    pub async fn close_driver_window(&self, driver: Uuid) -> Result<Option<Value>> {
        let Some((profile, session)) = self.driver_session(driver) else { return Ok(None) };
        let _lock = session.operation.lock().await;
        if self.driver_session(driver).is_none() { return Ok(None); }
        let remaining = session.browser.close_driver_window().await?;
        if remaining.is_empty() {
            let _start = self.lifecycle(profile).lock_owned().await;
            if self.driver_session(driver).is_some() {
                self.stop_locked(profile).await?;
            }
        }
        Ok(Some(json!(remaining)))
    }

    pub(super) async fn stop_locked(&self, id: Uuid) -> Result<Value> {
        let removed = {
            let _update = self.route_updates.lock().unwrap();
            let removed = self.sessions.lock().unwrap().remove(&id);
            if let Some(gateway) = removed.as_ref().and_then(|session| session.gateway.as_ref()) {
                gateway.switch(None);
            }
            removed
        };
        if let Some(session) = removed {
            session.vault_bridge.lock().unwrap().take();
            for run in self.runs.lock().unwrap().values() {
                if run.data.lock().unwrap().profile_id == id {
                    run.control.send_replace(Control::Cancel);
                }
            }
            let disposable = self
                .store
                .snapshot()
                .ok()
                .and_then(|c| c.profiles.get(&id).map(|p| p.disposable))
                .unwrap_or(false);
            if !disposable && session.browser.running().await {
                if let Ok(raw) = session.browser.get_cookies().await {
                    let parsed: Vec<hutr_sdk::CookieRecord> = raw
                        .into_iter()
                        .filter_map(|v| hutr_core::cookies::normalize_cookie_value(&v).ok())
                        .collect();
                    let _ = self.store.save_profile_cookies(id, &parsed);
                }
            }
            session.browser.stop().await;
            if let Some(tunnel) = &session.tunnel { tunnel.stop().await; }
            session.slot.lock().unwrap().take();
            self.registry.remove(id);
            self.on_profile_stopped(id);
            if disposable {
                let dirs = hutr_core::paths::AppDirs::load(&self.data);
                let profile_dir = dirs.profile_dir(id);
                if profile_dir.exists() {
                    let _ = std::fs::remove_dir_all(&profile_dir);
                }
                let workspace_dir = dirs.workspace_dir(id);
                if workspace_dir.exists() {
                    let _ = std::fs::remove_dir_all(&workspace_dir);
                }
                let _ = self.store.clear_profile_cookies(id);
            }
            if self.store.record_stop(id,session.opened_at.elapsed().as_secs()).is_err(){
                self.event("profile.history.failed", json!({"id":id}));
            }
            self.event("profile.stopped", json!({"id":id}));
        }
        Ok(json!({"id":id,"state":"stopped"}))
    }

    pub async fn shutdown(&self) {
        self.begin_shutdown();
        drop(self.active_starts.write().await);
        for (id, _) in self.snapshot_sessions() {
            let _start = self.lifecycle(id).lock_owned().await;
            let _ = self.stop_locked(id).await;
        }
        if self.journal.flush(&self.store).is_err() {
            eprintln!("Не удалось записать оставшиеся события журнала Hutr");
        }
    }

    pub async fn cookies(&self, id: Uuid, cookies: Vec<Value>) -> Result<Value> {
        let session = self.session(id)?;
        let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
        Ok(json!({"imported":session.browser.cookies(cookies).await?}))
    }
}

fn validate_isolated_settings(settings: &ProfileSettings) -> Result<()> {
    settings.validate()?;
    ensure!(settings.isolated_internet || settings.start_urls.as_ref().is_none_or(Vec::is_empty),
        "Изолированная сессия запускается офлайн. Для неё требуется пустой список стартовых URL");
    Ok(())
}
