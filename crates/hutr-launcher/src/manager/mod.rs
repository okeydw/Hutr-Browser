mod catalog;
mod config;
mod connection_edit;
mod cookies;
mod extensions;
mod profile_copy;
mod sessions;
mod scenarios;
mod startup;
pub mod startup_template;
mod synchronizer;
pub mod viewer;

mod copilot;
use crate::engine::Browser;
use hutr_core::model::{Binding, Config, Probe, Profile, ProfileRuntime, ProfileSettings, Proxy, ProxyGroup, Scenario, Step, StepAction};
use hutr_proxy::{self as proxy, Gateway, ProbeResult, Route};
use hutr_store::{Journal, Secrets, Store};
use anyhow::{bail, ensure, Context, Result};
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, watch, Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

#[derive(Clone)]
pub enum Chromium {
    Installed,
    File(PathBuf),
    #[cfg(windows)]
    Portable(crate::portable::Runtime),
}

impl From<Option<PathBuf>> for Chromium {
    fn from(path: Option<PathBuf>) -> Self {
        path.map_or(Self::Installed, Self::File)
    }
}

impl Chromium {
    pub fn detect() -> Result<Self> {
        #[cfg(windows)]
        if let Some(runtime) = crate::portable::detect()? {
            return Ok(Self::Portable(runtime));
        }
        Ok(Self::Installed)
    }

    pub async fn binary(&self) -> Result<PathBuf> {
        match self {
            Self::Installed => crate::engine::find_chromium(),
            Self::File(path) => Ok(path.clone()),
            #[cfg(windows)]
            Self::Portable(runtime) => runtime.binary().await,
        }
    }

    pub async fn close(&self) -> Result<()> {
        #[cfg(windows)]
        if let Self::Portable(runtime) = self {
            runtime.close().await?;
        }
        Ok(())
    }
}

pub struct Manager {
    pub vault_requests: hutr_vault::bridge::Hub,
    pub store: Store,
    pub events: broadcast::Sender<Value>,
    pub registry: crate::SessionRegistry,
    secrets: Secrets,
    chromium: Chromium,
    data: PathBuf,
    headless: bool,
    launcher_enabled: bool,
    #[cfg(test)]
    pub(crate) isolated_launcher: Option<fn(Uuid) -> Result<std::process::Command>>,
    sessions: Mutex<HashMap<Uuid, Arc<Session>>>,
    starts: Mutex<HashMap<Uuid, std::sync::Weak<AsyncMutex<()>>>>,
    closing: std::sync::atomic::AtomicBool,
    active_starts: tokio::sync::RwLock<()>,
    route_updates: Mutex<()>,
    slots: Arc<Semaphore>,
    health: Mutex<HashMap<Uuid, Health>>,
    checking: Mutex<HashSet<Uuid>>,
    runs: Mutex<HashMap<Uuid, Arc<Run>>>,
    journal: Journal,
    synchronizer: synchronizer::Coordinator,
}

struct CheckGuard<'a>(&'a Mutex<HashSet<Uuid>>, Uuid);

impl Drop for CheckGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

struct Session {
    vault_bridge: Mutex<Option<hutr_vault::bridge::Bridge>>,
    opened_at: Instant,
    instance_id: Uuid,
    manual_window: bool,
    isolated_window: bool,
    webdriver_id: Option<Uuid>,
    browser: Browser,
    settings: ProfileSettings,
    gateway: Option<Arc<Gateway>>,
    tunnel: Option<hutr_proxy::tunnel::RunningTunnel>,
    waiting_since: Mutex<Option<Instant>>,
    operation: Arc<AsyncMutex<()>>,
    slot: Mutex<Option<OwnedSemaphorePermit>>,
    tab_updates: Mutex<watch::Receiver<()>>,
}

impl Session {
    fn interactive_window(&self) -> bool {
        self.webdriver_id.is_none() && (self.manual_window || self.isolated_window && self.settings.isolated_chromium)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Health {
    status: &'static str,
    checked_at: u64,
    last_success_at: Option<u64>,
    latency_ms: Option<u64>,
    failures: u8,
    #[serde(skip)]
    failure_since: Option<Instant>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunData {
    #[serde(skip)]
    created: Instant,
    started_at: u64,
    id: Uuid,
    profile_id: Uuid,
    scenario_id: Uuid,
    name: String,
    state: &'static str,
    step: usize,
    total: usize,
    results: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    screenshot_steps: Vec<usize>,
    error: Option<String>,
}

struct Run {
    data: Mutex<RunData>,
    control: watch::Sender<Control>,
    ready: watch::Sender<bool>,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    #[default]
    Continue,
    Pause,
    Cancel,
    Retry,
    Skip,
}

impl Manager {
    pub fn open(data: PathBuf, chromium: impl Into<Chromium>, headless: bool, capacity: usize) -> Result<Arc<Self>> {
        Self::open_with_launcher(data, chromium, headless, capacity, !headless)
    }

    pub fn open_with_launcher(data: PathBuf, chromium: impl Into<Chromium>, headless: bool, capacity: usize, launcher_enabled: bool) -> Result<Arc<Self>> {
        let dirs = hutr_core::paths::AppDirs::load(&data);
        std::fs::create_dir_all(dirs.media_dir())?;
        let (events, _) = broadcast::channel(256);
        let store = Store::open(&data.join("hutr.db"))?;
        let journal = Journal::new();
        journal.recover(&store, &data, now())?;
        let secrets = Secrets::with_data_dir(data.clone());
        let registry = crate::SessionRegistry::new(&data);
        Ok(Arc::new(Self {
            store, events, secrets, registry, launcher_enabled,
            vault_requests: Default::default(),
            chromium: chromium.into(), data, headless, sessions: Mutex::new(HashMap::new()), starts: Mutex::new(HashMap::new()),
            closing: Default::default(), active_starts: Default::default(),
            #[cfg(test)]
            isolated_launcher: None,
            route_updates: Mutex::new(()),
            slots: Arc::new(Semaphore::new(capacity)), health: Mutex::new(HashMap::new()),
            checking: Mutex::new(HashSet::new()), runs: Mutex::new(HashMap::new()), journal,
            synchronizer: Default::default(),
        }))
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.data
    }

    pub async fn probe_proxy_ip(&self, id: Uuid) -> Result<hutr_sdk::ProxyProbeReport> {
        let config = self.store.snapshot()?;
        if let Some(proxy) = config.proxies.get(&id) {
            let route = self.route(id, proxy)?;
            Ok(hutr_proxy::probe_exit_ip(Some(&route)).await)
        } else if let Some(record) = config.tunnels.get(&id) {
            let (client, gateway) = self.start_tunnel(id, record).await?;
            let route = Route {
                id,
                proxy: Proxy {
                    label: record.endpoint.name.clone(),
                    scheme: hutr_core::model::Scheme::Http,
                    host: gateway.address().ip().to_string(),
                    port: gateway.address().port(),
                    username: None,
                    credential: None,
                    persisted: None,
                    enabled: true,
                },
                password: None,
            };
            let report = hutr_proxy::probe_exit_ip(Some(&route)).await;
            client.stop().await;
            Ok(report)
        } else {
            bail!("Подключение не найдено")
        }
    }

    pub fn available_slots(&self) -> usize {
        self.slots.available_permits()
    }

    pub fn active_session_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    pub fn is_portable(&self) -> bool {
        #[cfg(windows)]
        {
            return matches!(self.chromium, Chromium::Portable(_));
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn chromium_hint(&self) -> Option<PathBuf> {
        match &self.chromium {
            Chromium::Installed => crate::engine::find_chromium().ok(),
            Chromium::File(path) => Some(path.clone()),
            #[cfg(windows)]
            Chromium::Portable(_) => None,
        }
    }

    pub(crate) fn journal_events(&self, filter: hutr_sdk::JournalFilter) -> Result<Value> {
        let (mut events, incomplete) = self.journal.snapshot(&self.store)?;
        let profile_id = filter.profile_id.map(|id| id.to_string());
        let run_id = filter.run_id.map(|id| id.to_string());
        events.retain(|event| {
            let kind = event["type"].as_str().unwrap_or_default();
            let details = &event["details"];
            let profile = if kind.starts_with("profile.") { &details["id"] } else { &details["profileId"] };
            (!filter.current_only || event["currentInstance"] == true)
                && profile_id.as_deref().is_none_or(|id| profile == id)
                && run_id.as_deref().is_none_or(|id| kind.starts_with("run.") && details["id"] == id)
        });
        Ok(json!({"events":events,"incomplete":incomplete}))
    }

    pub fn state(&self) -> Result<Value> {
        let (config,mut public) = self.store.panel_snapshot()?;
        let sessions: HashMap<_, _> = self.sessions.lock().unwrap().iter().map(|(id, session)| {
            let active = session.gateway.as_deref().and_then(Gateway::active);
            (*id, json!({
                "instanceId":session.instance_id,"webdriver":session.webdriver_id.is_some(),
                "isolatedWindow":session.isolated_window,
                "isolatedChromium":session.isolated_window && session.settings.isolated_chromium,
                "isolatedInternet":session.settings.isolated_internet,
                "isolatedGpu":session.isolated_window && session.settings.isolated_gpu,
                "isolatedNested":session.isolated_window && session.settings.isolated_nested,
                "canDiagnose":session.interactive_window(),"canShowWindow":session.manual_window,"tabs":session.browser.tabs(),"runtime":session.settings.runtime,"activeProxy":active.filter(|_| session.tunnel.is_none()),"generation":session.gateway.as_deref().map(Gateway::generation),
                "route": if session.tunnel.is_some() { if active.is_some() {"tunnel"} else {"tunnel_down"} } else if session.settings.runtime == ProfileRuntime::Isolated && !session.settings.isolated_internet {"offline"} else if session.gateway.is_none() {"direct"} else if active.is_some() {"ready"} else {"waiting_proxy"},
                "emulationErrors":session.browser.errors()
            }))
        }).collect();
        let mut runs: Vec<_> = self.runs.lock().unwrap().values().map(|run| run.data.lock().unwrap().clone()).collect();
        runs.sort_by_key(|run| std::cmp::Reverse(run.created));
        let (journal, journal_incomplete) = self.journal.snapshot(&self.store)?;
        runs.extend(Self::interrupted_runs(&journal, &config).take(256usize.saturating_sub(runs.len())));
        let proxy_events = self.store.activity("proxy_routes")?;
        for item in public["proxies"].as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
            if let Some(fields) = item.as_object_mut() {
                fields.remove("credential");
                fields.remove("persisted");
            }
        }
        public["tunnels"] = json!(config.tunnels.iter().map(|(id, t)| (id, &t.endpoint)).collect::<HashMap<_,_>>());
        let storage = json!({
            "tunnels":config.tunnels.iter().map(|(id,t)| (id,t.persisted)).collect::<HashMap<_,_>>(),
            "proxies":config.proxies.iter().filter_map(|(id,p)|p.persisted.map(|v|(id,v))).collect::<HashMap<_,_>>()
        });
        let checking = self.checking.lock().unwrap().clone();
        let missing = json!({
            "tunnels":config.tunnels.iter().filter(|(_,t)|!t.persisted && !self.secrets.contains_temporary(t.credential)).map(|(id,_)|(id,true)).collect::<HashMap<_,_>>(),
            "proxies":config.proxies.iter().filter(|(id,p)|p.username.is_some() && p.persisted==Some(false) && !self.secrets.contains_temporary(p.credential.unwrap_or(**id))).map(|(id,_)|(id,true)).collect::<HashMap<_,_>>()
        });
        Ok(json!({"missingCredentials":missing,"connectionStorage":storage,"checking":checking,"config":public,"effectiveProbes":config.effective_probes(),"sessions":sessions,"health":*self.health.lock().unwrap(),
            "runs":runs,"journal":journal,"journalIncomplete":journal_incomplete,"proxyEvents":proxy_events,"synchronizer":self.synchronizer_status()}))
    }

    fn route(&self, id: Uuid, proxy: &Proxy) -> Result<Route> {
        let password = proxy.username.as_ref().map(|_| self.secrets.get(proxy.credential.unwrap_or(id))).transpose()?;
        Ok(Route { id, proxy: proxy.clone(), password })
    }

    async fn start_tunnel(&self, id: Uuid, record: &hutr_proxy::tunnel::TunnelRecord) -> Result<(hutr_proxy::tunnel::RunningTunnel, Arc<Gateway>)> {
        let secret = self.secrets.get(record.credential).map_err(|_| anyhow::anyhow!("Секрет туннеля недоступен. Введите его заново"))?;
        #[cfg(windows)]
        let bundled = match &self.chromium {
            Chromium::Portable(runtime) if record.endpoint.transport == hutr_proxy::tunnel::Transport::Standard
                && std::env::var_os("HUTR_SING_BOX").is_none() => Some(runtime.sing_box().await?),
            _ => None,
        };
        #[cfg(not(windows))]
        let bundled = None;
        hutr_proxy::tunnel::RunningTunnel::start(id, &record.endpoint, &secret, bundled).await
    }

    pub async fn check(&self, id: Uuid) -> Result<Value> {
        let config = self.store.snapshot()?;
        let proxy = config.proxies.get(&id);
        let tunnel = config.tunnels.get(&id);
        ensure!(proxy.is_some() ^ tunnel.is_some(), "Подключение не найдено");
        ensure!(proxy.is_none_or(|p| p.enabled), "Прокси выключен");
        {
            let mut checking = self.checking.lock().unwrap();
            if tunnel.is_some() && checking.iter().any(|key| config.tunnels.contains_key(key) && *key != id) {
                bail!("Дождитесь окончания проверки VPN");
            }
            if !checking.insert(id) { return Ok(json!({"status":"checking"})); }
        }
        let checking = CheckGuard(&self.checking, id);
        let _ = self.events.send(json!({"type":"proxy.health.checking","details":{"id":id}}));
        let started = Instant::now();
        let probes = config.effective_probes();
        let result = if let Some(record) = tunnel {
            let (client, gateway) = self.start_tunnel(id, record).await?;
            let result = gateway.probe(&probes).await;
            client.stop().await;
            result
        } else {
            match self.route(id, proxy.context("Прокси не найден")?) {
                Ok(route) => proxy::probe(&route, &probes).await,
                Err(_) => ProbeResult::TransportError,
            }
        };
        let current = self.store.snapshot()?;
        if current.proxies.get(&id) != proxy || current.tunnels.get(&id) != tunnel || current.effective_probes() != probes {
            return Ok(json!({"status":"changed"}));
        }
        let time = now();
        let health = {
            let mut known = self.health.lock().unwrap();
            let previous = known.get(&id).cloned();
            let last = previous.as_ref().and_then(|value| value.last_success_at);
            let failures = previous.as_ref().map_or(0, |value| value.failures);
            let failure_since = previous.as_ref().and_then(|value| value.failure_since);
            let item = match result {
                ProbeResult::Healthy { latency_ms } => Health { status: "healthy", checked_at: time, last_success_at: Some(time), latency_ms: Some(latency_ms), failures: 0, failure_since: None },
                ProbeResult::TransportError => Health { status: if failures == 0 {"degraded"} else {"offline"}, checked_at: time, last_success_at: last, latency_ms: None, failures: failures.saturating_add(1), failure_since: failure_since.or(Some(started)) },
                ProbeResult::CheckUnavailable => Health { status: "check_unavailable", checked_at: time, last_success_at: last, latency_ms: None, failures, failure_since },
            };
            known.insert(id, item.clone());
            item
        };
        drop(checking);
        self.event("proxy.health.changed", json!({"id":id,"status":health.status,"latencyMs":health.latency_ms}));
        self.refresh();
        Ok(json!(health))
    }

    pub async fn monitor(self: Arc<Self>) {
        tokio::join!(self.monitor_sessions(), self.monitor_health());
    }

    async fn monitor_health(&self) {
        let mut timer = tokio::time::interval(Duration::from_secs(5));
        loop {
            timer.tick().await;
            let active = self.snapshot_sessions();
            let Ok(config) = self.store.snapshot() else { continue };
            let now = now();
            let to_check: Vec<_> = {
                let health = self.health.lock().unwrap();
                config.proxies.iter().filter_map(|(id, proxy)| {
                    if !proxy.enabled { return None; }
                    let used = active.iter().any(|(_, value)| value.tunnel.is_none() && value.gateway.as_deref().and_then(Gateway::active) == Some(*id));
                    let due = health.get(id).is_none_or(|value| {
                        let period = match (used, value.status) { (true, "degraded") => 5, (true, _) => 30, (false, _) => 120 };
                        now.saturating_sub(value.checked_at) >= period
                    });
                    due.then_some(*id)
                }).collect()
            };
            drop(active);
            stream::iter(to_check)
                .map(|id| async move {
                    let _ = self.check(id).await;
                })
                .buffer_unordered(8)
                .collect::<Vec<_>>()
                .await;
            self.refresh();
        }
    }

    fn lifecycle(&self, id: Uuid) -> Arc<AsyncMutex<()>> {
        let mut locks = self.starts.lock().unwrap();
        if let Some(lock) = locks.get(&id).and_then(std::sync::Weak::upgrade) { return lock; }
        locks.retain(|_, entry| entry.strong_count() > 0);
        let lock = Arc::new(AsyncMutex::new(()));
        locks.insert(id, Arc::downgrade(&lock));
        lock
    }

    fn snapshot_sessions(&self) -> Vec<(Uuid, Arc<Session>)> {
        self.sessions.lock().unwrap().iter().map(|(id, session)| (*id, session.clone())).collect()
    }

    fn session(&self, id: Uuid) -> Result<Arc<Session>> {
        self.sessions.lock().unwrap().get(&id).cloned().context("Сначала откройте профиль")
    }

    fn candidate(&self, config: &Config, binding: &Binding) -> Option<Route> {
        let current = now();
        let healthy: Vec<_> = {
            let health = self.health.lock().unwrap();
            members(config, binding).into_iter().filter(|id| health.get(id).is_some_and(|item| {
                item.status == "healthy" && item.last_success_at.is_some_and(|time| current.saturating_sub(time) <= 120)
            })).collect()
        };
        healthy.into_iter().find_map(|id| config.proxies.get(&id).filter(|proxy| proxy.enabled).and_then(|proxy| self.route(id, proxy).ok()))
    }

    pub fn refresh(&self) {
        let _update = self.route_updates.lock().unwrap();
        let Ok(config) = self.store.snapshot() else { return };
        for (id, session) in self.snapshot_sessions() {
            if session.tunnel.is_some() { continue; }
            let (Some(gateway), Some(binding)) = (&session.gateway, &session.settings.proxy) else { continue };
            let previous = gateway.active();
            let (reason, failed_at) = match previous {
                Some(proxy) if !members(&config, binding).contains(&proxy) || !config.proxies.contains_key(&proxy) => ("removed", None),
                Some(proxy) if !config.proxies[&proxy].enabled => ("disabled", None),
                Some(proxy) => {
                    let health = self.health.lock().unwrap();
                    let Some(record) = health.get(&proxy).filter(|record| record.status == "offline") else { continue };
                    ("offline", record.failure_since)
                }
                None => ("recovered", *session.waiting_since.lock().unwrap()),
            };
            let next = self.candidate(&config, binding);
            let next_id = next.as_ref().map(|route| route.id);
            if previous == next_id { continue; }
            gateway.switch(next);
            *session.waiting_since.lock().unwrap() = next_id.is_none().then(|| failed_at.unwrap_or_else(Instant::now));
            self.proxy_event(&config, id, previous, next_id, reason, failed_at, gateway.generation());
        }
    }

    fn event(&self, kind: &str, details: Value) {
        let event = json!({"id":Uuid::new_v4(),"time":now(),"type":kind,"details":details});
        self.journal.record(&self.store, &event);
        let _ = self.events.send(event);
    }

    fn proxy_event(&self, config: &Config, id: Uuid, from: Option<Uuid>, to: Option<Uuid>,
        reason: &str, since: Option<Instant>, generation: u64) {
        let label = |key: Option<Uuid>| key.and_then(|key| config.proxies.get(&key)).map(|proxy| &proxy.label);
        let kind = if to.is_some() { "proxy.switched" } else { "proxy.waiting" };
        let details = json!({"profileId":id, "profileName":config.profiles.get(&id).map(|profile| &profile.name),
            "from":from, "fromLabel":label(from), "to":to, "toLabel":label(to), "reason":reason,
            "durationMs":since.map_or(0, |start| start.elapsed().as_millis()), "generation":generation});
        self.record_activity("proxy_routes", &json!({"time":now(),"type":kind,"details":details}));
        self.event(kind, details);
    }

    fn record_activity(&self, category: &str, value: &Value) {
        if let Err(error) = self.store.append_activity(category, value) {
            eprintln!("Не удалось сохранить журнал {category}: {error}");
        }
    }
}

fn members(config: &Config, binding: &Binding) -> Vec<Uuid> {
    match binding {
        Binding::Direct | Binding::Tunnel(_) => Vec::new(),
        Binding::Single(id) => vec![*id],
        Binding::Group(id) => config.groups.get(id).map(|value| value.proxy_ids.clone()).unwrap_or_default(),
    }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }

#[cfg(test)]
#[path = "../../../../tests/unit/manager.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../../tests/unit/start_page_launch.rs"]
mod start_page_launch;
