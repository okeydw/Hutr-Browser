use crate::manager::{Control, Manager};
use hutr_core::{
    model::{Probe, Step},
    scenario_inputs::Variables,
};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub type BatchObserver = Box<dyn FnMut(&[Value]) -> bool + Send>;

fn requested_mode<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Rpc {
    TunnelKey {
        id: Uuid,
    },
    State,
    ListProfiles,
    ProfileExtensions { id: Uuid },
    SetProfileExtensions { ids: Vec<Uuid>, extensions: Vec<Uuid> },
    PatchProfileExtensions { ids: Vec<Uuid>, enable: Vec<Uuid>, disable: Vec<Uuid> },
    ProfileCatalog {
        #[serde(default)]
        filter: hutr_sdk::CatalogFilter,
    },
    ListPresets,
    PresetStartup { id: Uuid },
    CreatePreset {
        name: String,
        #[serde(default)]
        changes: hutr_sdk::StartupChanges,
    },
    UpdatePreset {
        id: Uuid,
        name: Option<String>,
        #[serde(default)]
        changes: hutr_sdk::StartupChanges,
    },
    ListScenarios,
    GetRun {
        id: Uuid,
        #[serde(default, rename = "waitMs", alias = "wait_ms")]
        wait_ms: u64,
    },
    ProfileStartup { id: Uuid },
    ExportStartup {
        source: crate::manager::startup_template::Source,
        #[serde(default, rename = "includeUrls")]
        include_urls: bool,
    },
    ImportStartup {
        target: crate::manager::startup_template::Target,
        template: String,
    },
    UpdateStartup {
        ids: Vec<Uuid>,
        changes: hutr_sdk::StartupChanges,
    },
    Journal {
        #[serde(default)]
        filter: hutr_sdk::JournalFilter,
    },
    CopyProfile {
        id: Uuid,
        options: hutr_sdk::ProfileCopy,
    },
    ArchiveProfiles {
        ids: Vec<Uuid>,
    },
    RestoreProfiles {
        ids: Vec<Uuid>,
    },
    OrganizeProfiles {
        ids: Vec<Uuid>,
        changes: hutr_core::organization::Changes,
    },
    Save {
        entity: String,
        id: Option<Uuid>,
        value: Value,
    },
    Delete {
        entity: String,
        id: Uuid,
    },
    #[serde(skip)]
    ImportTunnels { values: Vec<Value> },
    #[serde(skip)]
    ImportConnections {
        proxies: Vec<(usize, String)>,
        tunnels: Vec<(usize, Value)>,
        persist: bool,
    },
    ImportProxies {
        lines: Vec<String>,
        #[serde(default)]
        persist: bool,
    },
    EnableProxy {
        id: Uuid,
        enabled: bool,
    },
    CheckProxy {
        id: Uuid,
    },
    SetProbes {
        probes: Vec<Probe>,
    },
    QuickCreateProfile {
        #[serde(default)]
        spec: hutr_sdk::QuickProfileSpec,
    },
    DuplicateProfile {
        id: Uuid,
    },
    DeleteProfile {
        id: Uuid,
        #[serde(default, rename = "wipeDisk", alias = "wipe_disk")]
        wipe_disk: bool,
    },
    GetCookies {
        id: Uuid,
    },
    ImportCookiesText {
        id: Uuid,
        text: String,
    },
    ExportCookies {
        id: Uuid,
        #[serde(default)]
        format: hutr_sdk::CookieFormat,
    },
    ClearCookies {
        id: Uuid,
    },
    CookieRobot {
        id: Uuid,
        spec: hutr_sdk::CookieRobotSpec,
    },
    ProbeProxyIp {
        id: Uuid,
    },
    SaveStatus {
        label: String,
        color: u8,
        #[serde(default)]
        position: u32,
    },
    DeleteStatus {
        label: String,
    },
    SaveFolder {
        name: String,
        #[serde(default)]
        pinned: bool,
        #[serde(default)]
        position: u32,
    },
    DeleteFolder {
        name: String,
    },
    SetProfilePassword {
        id: Uuid,
        password: Option<String>,
    },
    VerifyProfilePassword {
        id: Uuid,
        password: String,
    },
    Start {
        id: Uuid,
        #[serde(default, deserialize_with = "requested_mode")]
        headless: Option<bool>,
    },
    StartCleanAuth {
        id: Uuid,
        #[serde(default)]
        url: Option<String>,
    },
    StartBatch {
        ids: Vec<Uuid>,
        scenario: Option<Uuid>,
        #[serde(default)]
        inputs: Variables,
        #[serde(skip)]
        expected_scenario: Option<Value>,
        #[serde(skip)]
        observe: Option<BatchObserver>,
    },
    #[serde(skip)]
    ShowWindow {
        id: Uuid,
    },
    #[serde(skip)]
    ScenarioTabs {
        id: Uuid,
    },
    #[serde(skip)]
    SessionPage {
        id: Uuid,
        page: crate::engine::SessionPage,
    },
    StopBatch {
        targets: Vec<hutr_sdk::StopTarget>,
    },
    #[serde(skip)]
    StopManual {
        target: hutr_sdk::StopTarget,
    },
    Stop {
        id: Uuid,
    },
    Cookies {
        id: Uuid,
        cookies: Vec<Value>,
    },
    Run {
        id: Uuid,
        scenario: Uuid,
        tab: Option<String>,
        #[serde(default)]
        inputs: Variables,
    },
    Control {
        id: Uuid,
        action: Control,
    },
    Execute {
        id: Uuid,
        tab: Option<String>,
        step: Step,
    },
    MoveCursor {
        id: Uuid,
        spec: hutr_sdk::CursorMoveSpec,
    },
    ListTabs {
        id: Uuid,
    },
    OpenTab {
        id: Uuid,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        background: bool,
    },
    ActivateTab {
        id: Uuid,
        tab: String,
    },
    CloseTab {
        id: Uuid,
        tab: String,
    },
    StartSynchronizer {
        master: Uuid,
        followers: Vec<Uuid>,
        #[serde(default)]
        options: hutr_sdk::SyncOptions,
    },
    UpdateSynchronizer {
        #[serde(default)]
        paused: Option<bool>,
        #[serde(default)]
        options: Option<hutr_sdk::SyncOptions>,
    },
    StopSynchronizer,
    SynchronizerStatus,
    SyncNavigateAll {
        #[serde(default)]
        url: Option<String>,
    },
    TileProfiles {
        ids: Vec<Uuid>,
    },
    CdpCall {
        id: Uuid,
        #[serde(default)]
        tab: Option<String>,
        #[serde(rename = "cdpMethod", alias = "cdp_method")]
        cdp_method: String,
        #[serde(default)]
        params: Value,
    },
    BrowserAction {
        id: Uuid,
        #[serde(default)]
        tab: Option<String>,
        action: Value,
    },
}

pub async fn dispatch(manager: Arc<Manager>, request: Rpc) -> Result<Value> {
    match request {
        Rpc::State => manager.state(),
        Rpc::Journal { filter } => manager.journal_events(filter),
        Rpc::ListPresets => Ok(json!({"presets":manager.list_presets()?})),
        Rpc::PresetStartup { id } => Ok(json!(manager.preset_startup(id)?)),
        Rpc::CreatePreset { name, changes } => {
            Ok(json!(manager.save_preset_startup(None, Some(name), &changes)?))
        }
        Rpc::UpdatePreset { id, name, changes } => {
            Ok(json!(manager.save_preset_startup(Some(id), name, &changes)?))
        }
        Rpc::ListScenarios => Ok(json!({"scenarios":manager.list_scenarios()?})),
        Rpc::GetRun { id, wait_ms } => manager.get_run(id, wait_ms).await,
        Rpc::ProfileStartup { id } => Ok(json!(manager.profile_startup(id)?)),
        Rpc::ExportStartup { source, include_urls } => Ok(json!({"template":manager.export_startup(source, include_urls)?})),
        Rpc::ImportStartup { target, template } => manager.import_startup(target, &template),
        Rpc::UpdateStartup { ids, changes } => {
            Ok(json!({"updated":manager.update_startup(&ids, &changes)?}))
        }
        Rpc::ListProfiles => Ok(json!({"profiles":manager.list_profiles()?})),
        Rpc::ProfileExtensions { id } => Ok(json!({"extensions":manager.profile_extensions(id)?})),
        Rpc::SetProfileExtensions { ids, extensions } => {
            Ok(json!({"updated":manager.set_profile_extensions(&ids, &extensions)?}))
        }
        Rpc::PatchProfileExtensions { ids, enable, disable } => {
            Ok(json!({"updated":manager.patch_profile_extensions(&ids, &enable, &disable, None)?}))
        }
        Rpc::ProfileCatalog { filter } => Ok(json!({"profiles":manager.profile_catalog(filter)?})),
        Rpc::CopyProfile { id, options } => {
            let created = manager.copy_profile(id, options)?;
            Ok(json!({"id":created}))
        }
        Rpc::ArchiveProfiles { ids } => Ok(json!({"updated":manager.set_archived(ids, true)?})),
        Rpc::RestoreProfiles { ids } => Ok(json!({"updated":manager.set_archived(ids, false)?})),
        Rpc::OrganizeProfiles { ids, changes } => {
            let updated = manager.store.organize(ids, changes)?;
            Ok(json!({"updated":updated}))
        }
        Rpc::TunnelKey { id } => manager.tunnel_key(id),
        Rpc::Save { entity, id, value } => {
            let id = manager.save(&entity, id, value)?;
            manager.refresh();
            Ok(json!({"id":id}))
        }
        Rpc::Delete { entity, id } => {
            manager.remove(&entity, id)?;
            Ok(json!({"id":id}))
        }
        Rpc::ImportConnections { proxies,tunnels,persist } => {
            let (rows,lines):(Vec<_>,Vec<_>)=proxies.into_iter().unzip();
            let mut out=manager.import_proxies(lines,persist)?;
            for error in out["errors"].as_array_mut().unwrap() {
                let i=error["line"].as_u64().unwrap() as usize;
                error["line"]=json!(rows[i-1]);
            }
            for (line,value) in tunnels {
                match manager.save("tunnel",None,value) {
                    Ok(id)=>out["ids"].as_array_mut().unwrap().push(json!(id)),
                    Err(_)=>out["errors"].as_array_mut().unwrap().push(json!({"line":line})),
                }
            }
            Ok(out)
        }
        Rpc::ImportTunnels {values} => {
            let mut ids = Vec::new();
            let mut errors = Vec::new();
            for (index,value) in values.into_iter().enumerate(){
                match manager.save("tunnel",None,value) {
                    Ok(id)=>ids.push(id),
                    Err(_)=>errors.push(json!({"line":index+1})),
                }
            }
            Ok(json!({"ids":ids,"errors":errors}))
        }
        Rpc::ImportProxies { lines, persist } => manager.import_proxies(lines, persist),
        Rpc::EnableProxy { id, enabled } => {
            manager.set_proxy_enabled(id, enabled)?;
            Ok(json!({"id":id}))
        }
        Rpc::CheckProxy { id } => manager.check(id).await,
        Rpc::SetProbes { probes } => {
            manager.set_probes(probes)?;
            Ok(json!({"saved":true}))
        }
        Rpc::QuickCreateProfile { spec } => {
            let id = manager.quick_create_profile(spec)?;
            Ok(json!({"id": id}))
        }
        Rpc::DuplicateProfile { id } => {
            let id = manager.duplicate_profile(id)?;
            Ok(json!({"id": id}))
        }
        Rpc::DeleteProfile { id, wipe_disk } => {
            manager.delete_profile_with_data(id, wipe_disk)?;
            Ok(json!({"id": id}))
        }
        Rpc::GetCookies { id } => Ok(json!({"cookies": manager.get_cookies(id).await?})),
        Rpc::ImportCookiesText { id, text } => {
            Ok(json!({"imported": manager.import_cookies_text(id, &text).await?}))
        }
        Rpc::ExportCookies { id, format } => {
            Ok(json!({"data": manager.export_cookies(id, format).await?}))
        }
        Rpc::ClearCookies { id } => {
            manager.clear_cookies(id).await?;
            Ok(json!({"cleared": true}))
        }
        Rpc::CookieRobot { id, spec } => manager.cookie_robot(id, spec).await,
        Rpc::ProbeProxyIp { id } => Ok(serde_json::to_value(manager.probe_proxy_ip(id).await?)?),
        Rpc::SaveStatus { label, color, position } => {
            manager.store.save_status(&label, color, position)?;
            Ok(json!({"saved": true}))
        }
        Rpc::DeleteStatus { label } => {
            manager.store.delete_status(&label)?;
            Ok(json!({"deleted": true}))
        }
        Rpc::SaveFolder { name, pinned, position } => {
            manager.store.save_folder(&name, pinned, position)?;
            Ok(json!({"saved": true}))
        }
        Rpc::DeleteFolder { name } => {
            manager.store.delete_folder(&name)?;
            Ok(json!({"deleted": true}))
        }
        Rpc::SetProfilePassword { id, password } => {
            manager.set_profile_password(id, password.as_deref())?;
            Ok(json!({"saved": true}))
        }
        Rpc::VerifyProfilePassword { id, password } => {
            Ok(json!({"valid": manager.verify_profile_password(id, &password)?}))
        }
        Rpc::Start { id, headless: Some(headless) } => manager.start(id, headless).await,
        Rpc::Start { id, headless: None } => Ok(manager.start_default(id).await?),
        Rpc::StartCleanAuth { id, url } => manager.start_clean_auth(id, url.as_deref()).await,
        Rpc::Stop { id } => manager.stop(id).await,
        Rpc::StopManual { target } => {
            use hutr_sdk::StopState;
            match manager.stop_instance(target).await {
                StopState::Stopped | StopState::AlreadyClosed => Ok(json!({"id":target.id,"state":"stopped"})),
                StopState::Webdriver => anyhow::bail!("Профилем управляет Selenium. Завершите сессию через driver.quit()"),
                StopState::Replaced => anyhow::bail!("Профиль открыт заново. Новое окно оставлено открытым"),
                StopState::Busy => anyhow::bail!("Профиль занят. Завершите текущую операцию и повторите закрытие"),
                StopState::Failed => anyhow::bail!("Не удалось закрыть профиль"),
            }
        }
        Rpc::StopBatch { targets } => Ok(json!({"profiles":manager.stop_batch(targets).await?})),
        Rpc::SessionPage { id, page } => manager.open_session_page(id, page).await,
        Rpc::ScenarioTabs { id } => manager.scenario_tabs(id).await,
        Rpc::ShowWindow { id } => manager.show_window(id).await,
        Rpc::StartBatch { ids, scenario, inputs, expected_scenario, mut observe } => {
            ensure!(ids.len() <= 50, "Групповой запуск ограничен 50 профилями");
            ensure!(scenario.is_some() || inputs.is_empty(), "Выберите сценарий для передачи переменных");
            let prepared = scenario.map(|key| manager.prepare_scenario(key, &inputs, expected_scenario.as_ref())).transpose()?;
            let mut results = Vec::new();
            let mut cancelled = false;
            let mut visited = std::collections::HashSet::new();
            for id in ids {
                if !visited.insert(id) {
                    continue;
                }
                cancelled = cancelled || manager.closing() || observe.as_mut().is_some_and(|notify| !notify(&results));
                if cancelled {
                    results.push(json!({"id":id,"state":"cancelled"}));
                    continue;
                }
                let result = match manager.start_default(id).await {
                    Ok(mut value) => {
                        if value["alreadyRunning"] == true && scenario.is_some() {
                            value["scenarioError"] = json!("Профиль уже открыт. Выберите вкладку для запуска сценария");
                        } else if let (Some(scenario), Some(steps)) = (scenario, &prepared) {
                            let expected = hutr_sdk::StopTarget::from_start(&value)
                                .ok_or_else(||anyhow::anyhow!("Нет идентификатора запуска профиля"));
                            match expected.and_then(|instance| manager.run_for_start(instance, scenario, steps.clone())) {
                                Ok(run) => value["run"] = json!(run),
                                Err(error) => value["scenarioError"] = json!(error.to_string()),
                            }
                        }
                        value
                    }
                    Err(error) if error.cancelled() => {
                        cancelled = true;
                        json!({"id":id,"state":"cancelled"})
                    }
                    Err(error) => error.batch_result(id),
                };
                results.push(result);
            }
            Ok(json!({"profiles":results}))
        }
        Rpc::Cookies { id, cookies } => manager.cookies(id, cookies).await,
        Rpc::Run { id, scenario, tab, inputs } => {
            let prepared = manager.prepare_scenario(scenario, &inputs, None)?;
            Ok(json!({"id":manager.run_prepared(id, scenario, prepared, tab)?}))
        }
        Rpc::Control { id, action } => {
            manager.control(id, action)?;
            Ok(json!({"id":id}))
        }
        Rpc::Execute { id, tab, step } => manager.execute(id, tab.as_deref(), step).await,
        Rpc::MoveCursor { id, spec } => manager.move_cursor(id, spec).await,
        Rpc::ListTabs { id } => manager.list_tabs(id).await,
        Rpc::OpenTab { id, url, background } => manager.open_tab(id, url.as_deref(), background).await,
        Rpc::ActivateTab { id, tab } => manager.activate_tab(id, &tab).await,
        Rpc::CloseTab { id, tab } => manager.close_tab(id, &tab).await,
        Rpc::StartSynchronizer { master, followers, options } => {
            Ok(serde_json::to_value(manager.start_synchronizer(master, followers, options)?)?)
        }
        Rpc::UpdateSynchronizer { paused, options } => {
            Ok(serde_json::to_value(manager.update_synchronizer(paused, options)?)?)
        }
        Rpc::StopSynchronizer => Ok(serde_json::to_value(manager.stop_synchronizer())?),
        Rpc::SynchronizerStatus => Ok(serde_json::to_value(manager.synchronizer_status())?),
        Rpc::SyncNavigateAll { url } => manager.sync_navigate_all(url.as_deref()).await,
        Rpc::TileProfiles { ids } => manager.tile_profiles(ids).await,
        Rpc::CdpCall { id, tab, cdp_method, params } => {
            let params = if params.is_null() { json!({}) } else { params };
            manager.cdp_call(id, tab.as_deref(), &cdp_method, params).await
        }
        Rpc::BrowserAction { id, tab, action } => {
            let parsed = crate::copilot::actions::parse(&action)?;
            manager.agent_browser_action(id, tab.as_deref(), parsed).await
        }
    }
}
