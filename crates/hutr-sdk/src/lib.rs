pub mod error;
pub use error::SdkError;

use anyhow::{ensure, Context, Result};
use reqwest::{Client as Http, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;
use uuid::Uuid;

pub type ScenarioInputs = std::collections::BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CookieFormat {
    #[default]
    Json,
    Netscape,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieRecord {
    pub name: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieRobotSpec {
    pub urls: Vec<String>,
    #[serde(default = "default_dwell_secs")]
    pub dwell_secs: u64,
    #[serde(default)]
    pub headless: bool,
    #[serde(default)]
    pub close_after: bool,
}

fn default_dwell_secs() -> u64 {
    4
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickProfileSpec {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub browser: Option<String>,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub disposable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CursorMoveSpec {
    #[serde(alias = "selector")]
    pub selector: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    #[serde(alias = "from_x")]
    pub from_x: Option<f64>,
    #[serde(alias = "from_y")]
    pub from_y: Option<f64>,
    #[serde(alias = "duration_ms")]
    pub duration_ms: Option<u64>,
    pub click: bool,
    #[serde(alias = "scroll_y")]
    pub scroll_y: i32,
    #[serde(alias = "show_cursor")]
    pub show_cursor: Option<bool>,
    pub tab: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProbeReport {
    pub ip: Option<String>,
    pub country: Option<String>,
    pub latency_ms: Option<u64>,
    pub suggested_timezone: Option<String>,
    pub suggested_locale: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusCatalogItem {
    pub label: String,
    pub color: u8,
    pub position: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderCatalogItem {
    pub name: String,
    pub position: u32,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionInfo {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub permissions: Vec<String>,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileRuntime {
    #[default]
    Local,
    Isolated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    pub id: Uuid,
    pub name: String,
    pub runtime: ProfileRuntime,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolated_window: bool,
    pub open: bool,
    pub webdriver: bool,
    pub tab_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CatalogFilter {
    pub archived: bool,
    pub query: String,
    pub folder: Option<String>,
    pub tags: Vec<String>,
    pub pinned: Option<bool>,
    pub runtime: Option<ProfileRuntime>,
    pub open: Option<bool>,
    pub webdriver: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    #[serde(flatten)]
    pub profile: ProfileInfo,
    pub folder: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub archived_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetInfo {
    pub id: Option<Uuid>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetStartup {
    pub id: Uuid,
    pub name: String,
    pub search_provider: String,
    pub window_size: Option<[u32; 2]>,
    pub start_page_count: usize,
    pub profile_count: usize,
    pub archived_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioInfo {
    pub id: Uuid,
    pub name: String,
    pub step_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Queued,
    Running,
    WaitingProxy,
    Paused,
    Ambiguous,
    Interrupted,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSnapshot {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub scenario_id: Uuid,
    pub started_at: u64,
    pub name: String,
    pub state: RunState,
    pub step: usize,
    pub total: usize,
    pub results: Vec<Value>,
    #[serde(default)]
    pub screenshot_steps: Vec<usize>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupInfo {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolated_window: bool,
    pub preset_id: Option<Uuid>,
    pub search_provider: String,
    pub window_size: Option<[u32; 2]>,
    pub start_page_count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowSize {
    #[default]
    Inherit,
    System,
    #[serde(untagged)]
    Fixed(u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartPages {
    Inherit,
    #[serde(untagged)]
    Urls(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum SearchProvider {
    Inherit,
    DuckDuckGo,
    Google,
    Bing,
    Yandex,
    Brave,
    Chromium,
    Custom { name: String, url: String },
}

fn specified<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct StartupChanges {
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "specified")]
    pub isolated_window: Option<bool>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "specified"
    )]
    pub window_size: Option<WindowSize>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "specified"
    )]
    pub start_urls: Option<StartPages>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "specified"
    )]
    pub search_provider: Option<SearchProvider>,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileOptions {
    pub runtime: ProfileRuntime,
    pub isolated_window: bool,
    pub preset_id: Option<Uuid>,
    pub window_size: WindowSize,
    pub start_urls: Option<Vec<String>>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct JournalFilter {
    pub profile_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
    pub current_only: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEvent {
    pub id: Uuid,
    pub time: u64,
    pub date_utc: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub current_instance: bool,
    #[serde(default)]
    pub pending: bool,
    pub details: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct JournalSnapshot {
    pub events: Vec<JournalEvent>,
    pub incomplete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProfileCopy {
    pub name: String,
    pub runtime: ProfileRuntime,
    #[serde(default)]
    pub window_size: bool,
    #[serde(default)]
    pub search_engine: bool,
    #[serde(default)]
    pub start_urls: bool,
    #[serde(default)]
    pub site_rules: bool,
    #[serde(default)]
    pub folder_and_tags: bool,
}

impl ProfileCopy {
    pub fn new(name: impl Into<String>, runtime: ProfileRuntime) -> Self {
        Self {
            name: name.into(),
            runtime,
            window_size: false,
            search_engine: false,
            start_urls: false,
            site_rules: false,
            folder_and_tags: false,
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct ProfileChanges {
    pub folder: Option<String>,
    pub pinned: Option<bool>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StopTarget {
    pub id: Uuid,
    pub instance_id: Uuid,
}

impl StopTarget {
    pub fn from_start(start: &Value) -> Option<Self> {
        if start["alreadyRunning"] != false || start["webdriver"] == true {
            return None;
        }
        Some(Self {
            id: start["id"].as_str()?.parse().ok()?,
            instance_id: start["instanceId"].as_str()?.parse().ok()?,
        })
    }

    pub fn from_state(state: &Value, id: Uuid) -> Option<Self> {
        let session = &state["sessions"][id.to_string()];
        let instance_id = session["instanceId"].as_str()?.parse().ok()?;
        Some(Self { id, instance_id })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopState {
    Stopped,
    AlreadyClosed,
    Replaced,
    Webdriver,
    Busy,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopResult {
    pub id: Uuid,
    pub state: StopState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncOptions {
    pub clicks: bool,
    pub scroll: bool,
    pub keyboard: bool,
    pub navigation: bool,
    pub jitter: bool,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            clicks: true,
            scroll: true,
            keyboard: true,
            navigation: true,
            jitter: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncStatus {
    pub active: bool,
    pub paused: bool,
    pub master: Option<Uuid>,
    pub followers: Vec<Uuid>,
    pub options: SyncOptions,
    pub synced_events: u64,
    pub last_action: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    Running,
    Completed,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationSnapshot {
    pub id: Uuid,
    pub method: String,
    pub state: OperationState,
    pub processed: Option<usize>,
    pub total: Option<usize>,
    pub current_profile_id: Option<Uuid>,
    #[serde(default)]
    pub cancel_requested: bool,
    pub result: Option<Value>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct Client {
    http: Http,
    endpoint: Url,
    token: String,
}

impl Client {
    pub fn new(endpoint: &str, token: impl Into<String>) -> Result<Self> {
        let endpoint = Url::parse(endpoint)?;
        ensure!(
            endpoint.scheme() == "http"
                && endpoint.host_str() == Some("127.0.0.1")
                && endpoint.username().is_empty()
                && endpoint.password().is_none(),
            "Hutr Browser API is local"
        );
        Ok(Self {
            http: Http::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            endpoint,
            token: token.into(),
        })
    }

    pub fn from_env() -> Result<Self> {
        let origin = std::env::var("HUTR_ORIGIN").context("HUTR_ORIGIN is required")?;
        let token = std::env::var("HUTR_TOKEN").context("HUTR_TOKEN is required")?;
        Self::new(&origin, token)
    }

    pub async fn call(&self, request: Value) -> Result<Value> {
        let response = self
            .http
            .post(self.endpoint.join("/api/v1")?)
            .bearer_auth(&self.token)
            .json(&request)
            .send()
            .await?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .context("Invalid Hutr Browser response")?;
        ensure!(
            status.is_success(),
            "{}",
            body["error"]
                .as_str()
                .unwrap_or("Hutr Browser request failed")
        );
        Ok(body)
    }

    pub async fn state(&self) -> Result<Value> {
        self.call(json!({"method":"state"})).await
    }

    pub async fn submit_operation(&self, key: Uuid, command: Value) -> Result<Uuid> {
        let response = self
            .call(json!({"method":"submit_operation","key":key,"command":command}))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing operation ID")
    }

    pub async fn get_operation(&self, id: Uuid, wait_ms: u64) -> Result<OperationSnapshot> {
        ensure!(wait_ms <= 30_000, "Ожидание ограничено 30 000 мс");
        self.operation(id, json!({"method":"get_operation","id":id,"waitMs":wait_ms})).await
    }

    pub async fn cancel_start_batch(&self, id: Uuid) -> Result<OperationSnapshot> {
        self.operation(id, json!({"method":"cancel_start_batch","id":id})).await
    }

    async fn operation(&self, id: Uuid, request: Value) -> Result<OperationSnapshot> {
        let response = self.call(request).await?;
        let snapshot: OperationSnapshot = serde_json::from_value(response)?;
        ensure!(snapshot.id == id, "В ответе сервиса другая операция");
        Ok(snapshot)
    }

    pub async fn journal(&self, filter: &JournalFilter) -> Result<JournalSnapshot> {
        let response = self
            .call(json!({"method":"journal","filter":filter}))
            .await?;
        serde_json::from_value(response).context("Invalid event journal")
    }

    pub async fn list_profiles(&self) -> Result<Vec<ProfileInfo>> {
        let response = self.call(json!({"method":"list_profiles"})).await?;
        serde_json::from_value(response["profiles"].clone()).context("Invalid profile list")
    }

    pub async fn profile_extensions(&self, id: Uuid) -> Result<Vec<ExtensionInfo>> {
        let response = self.call(json!({"method":"profile_extensions","id":id})).await?;
        serde_json::from_value(response["extensions"].clone()).context("Invalid extension list")
    }

    pub async fn set_profile_extensions(&self, ids: &[Uuid], extensions: &[Uuid]) -> Result<usize> {
        self.update_profiles(json!({
            "method":"set_profile_extensions", "ids":ids, "extensions":extensions
        })).await
    }

    pub async fn patch_profile_extensions(&self, ids: &[Uuid], enable: &[Uuid], disable: &[Uuid]) -> Result<usize> {
        self.update_profiles(json!({
            "method":"patch_profile_extensions", "ids":ids, "enable":enable, "disable":disable
        })).await
    }

    pub async fn profile_catalog(&self, filter: &CatalogFilter) -> Result<Vec<CatalogEntry>> {
        let response = self
            .call(json!({"method":"profile_catalog","filter":filter}))
            .await?;
        serde_json::from_value(response["profiles"].clone()).context("Invalid profile catalog")
    }

    pub async fn list_presets(&self) -> Result<Vec<PresetInfo>> {
        let response = self.call(json!({"method":"list_presets"})).await?;
        serde_json::from_value(response["presets"].clone()).context("Invalid preset list")
    }

    pub async fn create_preset(&self, name: &str, changes: &StartupChanges) -> Result<Uuid> {
        let response = self.call(json!({
            "method":"create_preset", "name":name, "changes":changes
        })).await?;
        serde_json::from_value(response["id"].clone()).context("Missing new preset ID")
    }

    pub async fn preset_startup(&self, id: Uuid) -> Result<PresetStartup> {
        let response = self.call(json!({"method":"preset_startup", "id":id})).await?;
        serde_json::from_value(response).context("Invalid preset settings")
    }

    pub async fn update_preset(
        &self, id: Uuid, name: Option<&str>, changes: &StartupChanges,
    ) -> Result<PresetStartup> {
        let response = self.call(json!({
            "method":"update_preset", "id":id, "name":name, "changes":changes
        })).await?;
        serde_json::from_value(response).context("Invalid preset settings")
    }

    pub async fn delete_preset(&self, id: Uuid) -> Result<()> {
        self.call(json!({"method":"delete", "entity":"preset", "id":id})).await?;
        Ok(())
    }

    pub async fn list_scenarios(&self) -> Result<Vec<ScenarioInfo>> {
        let response = self.call(json!({"method":"list_scenarios"})).await?;
        serde_json::from_value(response["scenarios"].clone()).context("Invalid scenario list")
    }

    pub async fn save_scenario(
        &self,
        id: Option<Uuid>,
        name: &str,
        steps: &[Value],
    ) -> Result<Uuid> {
        let response = self
            .call(json!({
                "method":"save", "entity":"scenario", "id":id, "value":{"name":name, "steps":steps}
            }))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing scenario ID")
    }

    pub async fn profile_startup(&self, id: Uuid) -> Result<StartupInfo> {
        let response = self
            .call(json!({"method":"profile_startup","id":id}))
            .await?;
        serde_json::from_value(response).context("Invalid startup settings")
    }

    async fn export_startup(&self, source: Value, include_urls: bool) -> Result<String> {
        let response = self.call(json!({
            "method":"export_startup", "source":source, "includeUrls":include_urls
        })).await?;
        Ok(response["template"].as_str().context("Missing startup template")?.to_owned())
    }

    pub async fn export_profile_startup(&self, id: Uuid, include_urls: bool) -> Result<String> {
        self.export_startup(json!({"profile":id}), include_urls).await
    }

    pub async fn export_preset_startup(&self, id: Uuid, include_urls: bool) -> Result<String> {
        self.export_startup(json!({"preset":id}), include_urls).await
    }

    pub async fn import_startup_preset(&self, name: &str, template: &str) -> Result<Uuid> {
        let response = self.call(json!({
            "method":"import_startup", "target":{"preset":name}, "template":template
        })).await?;
        serde_json::from_value(response["id"].clone()).context("Missing new preset ID")
    }

    pub async fn import_profile_startup(&self, ids: &[Uuid], template: &str) -> Result<usize> {
        self.update_profiles(json!({
            "method":"import_startup", "target":{"profiles":ids}, "template":template
        })).await
    }

    pub async fn update_startup(&self, ids: &[Uuid], changes: &StartupChanges) -> Result<usize> {
        self.update_profiles(json!({"method":"update_startup","ids":ids,"changes":changes}))
            .await
    }

    pub async fn create_profile(&self, name: &str, runtime: ProfileRuntime) -> Result<Uuid> {
        self.create_profile_with(
            name,
            &ProfileOptions {
                runtime,
                ..Default::default()
            },
        )
        .await
    }

    pub async fn create_profile_with(&self, name: &str, options: &ProfileOptions) -> Result<Uuid> {
        let mut settings = json!({"runtime":options.runtime, "startUrls":options.start_urls});
        if options.isolated_window {
            ensure!(options.runtime == ProfileRuntime::Isolated, "Оконный режим изоляции требует runtime=isolated");
            settings["isolatedWindow"] = json!(true);
        }
        match options.window_size {
            WindowSize::System => settings["systemWindowSize"] = json!(true),
            WindowSize::Fixed(width, height) => settings["windowSize"] = json!([width, height]),
            WindowSize::Inherit => (),
        }
        let response = self
            .call(json!({"method":"save", "entity":"profile", "value":{
                "name":name, "presetId":options.preset_id, "settings":settings
            }}))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing new profile ID")
    }

    pub async fn copy_profile(&self, id: Uuid, options: &ProfileCopy) -> Result<Uuid> {
        let response = self
            .call(json!({"method":"copy_profile","id":id,"options":options}))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing new profile ID")
    }
    pub async fn organize_profiles(&self, ids: &[Uuid], changes: &ProfileChanges) -> Result<usize> {
        self.update_profiles(json!({"method":"organize_profiles","ids":ids,"changes":changes}))
            .await
    }

    pub async fn archive_profiles(&self, ids: &[Uuid]) -> Result<usize> {
        self.update_profiles(json!({"method":"archive_profiles","ids":ids}))
            .await
    }

    pub async fn restore_profiles(&self, ids: &[Uuid]) -> Result<usize> {
        self.update_profiles(json!({"method":"restore_profiles","ids":ids}))
            .await
    }

    async fn update_profiles(&self, request: Value) -> Result<usize> {
        let response = self.call(request).await?;
        response["updated"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .context("Missing updated profile count")
    }

    pub async fn start(&self, id: Uuid) -> Result<Value> {
        self.call(json!({"method":"start","id":id})).await
    }
    pub async fn start_headless(&self, id: Uuid) -> Result<Value> {
        self.call(json!({"method":"start","id":id,"headless":true})).await
    }
    pub async fn stop_instance(&self, target: StopTarget) -> Result<StopState> {
        let result = self.stop_batch(&[target]).await?;
        ensure!(result.len() == 1 && result[0].id == target.id, "Unexpected profile stop response");
        Ok(result[0].state)
    }
    pub async fn stop(&self, id: Uuid) -> Result<Value> {
        self.call(json!({"method":"stop","id":id})).await
    }
    pub async fn stop_batch(&self, targets: &[StopTarget]) -> Result<Vec<StopResult>> {
        let response = self
            .call(json!({"method":"stop_batch","targets":targets}))
            .await?;
        serde_json::from_value(response["profiles"].clone()).context("Invalid batch stop result")
    }
    pub async fn start_batch(&self, ids: &[Uuid], scenario: Option<Uuid>) -> Result<Value> {
        self.call(json!({"method":"start_batch","ids":ids,"scenario":scenario}))
            .await
    }

    pub async fn start_batch_with_inputs(
        &self,
        ids: &[Uuid],
        scenario: Uuid,
        inputs: &ScenarioInputs,
    ) -> Result<Value> {
        self.call(json!({"method":"start_batch","ids":ids,"scenario":scenario,"inputs":inputs}))
            .await
    }
    pub async fn execute(&self, id: Uuid, tab: Option<&str>, step: Value) -> Result<Value> {
        self.call(json!({"method":"execute","id":id,"tab":tab,"step":step}))
            .await
    }
    pub async fn run(&self, id: Uuid, scenario: Uuid, tab: Option<&str>) -> Result<Value> {
        self.call(json!({"method":"run","id":id,"scenario":scenario,"tab":tab}))
            .await
    }

    pub async fn run_scenario(
        &self,
        profile: Uuid,
        scenario: Uuid,
        tab: Option<&str>,
    ) -> Result<Uuid> {
        let response = self.run(profile, scenario, tab).await?;
        serde_json::from_value(response["id"].clone()).context("Missing run ID")
    }

    pub async fn run_scenario_with_inputs(
        &self,
        profile: Uuid,
        scenario: Uuid,
        tab: Option<&str>,
        inputs: &ScenarioInputs,
    ) -> Result<Uuid> {
        let response = self
            .call(json!({
                "method":"run","id":profile,"scenario":scenario,"tab":tab,"inputs":inputs
            }))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing run ID")
    }

    pub async fn get_run(&self, id: Uuid, wait_ms: u64) -> Result<RunSnapshot> {
        ensure!(wait_ms <= 30_000, "Ожидание запуска ограничено 30 000 мс");
        let result = self
            .call(json!({"method":"get_run","id":id,"waitMs":wait_ms}))
            .await?;
        serde_json::from_value(result).context("Invalid run result")
    }
    pub async fn check_proxy(&self, id: Uuid) -> Result<Value> {
        self.call(json!({"method":"check_proxy","id":id})).await
    }
    pub async fn control(&self, id: Uuid, action: &str) -> Result<Value> {
        self.call(json!({"method":"control","id":id,"action":action}))
            .await
    }
    pub async fn events(&self) -> Result<Response> {
        Ok(self
            .http
            .get(self.endpoint.join("/api/v1/events")?)
            .bearer_auth(&self.token)
            .send()
            .await?
            .error_for_status()?)
    }

    pub async fn get_cookies(&self, id: Uuid) -> Result<Vec<CookieRecord>> {
        let response = self.call(json!({"method":"get_cookies","id":id})).await?;
        serde_json::from_value(response["cookies"].clone()).context("Invalid cookies response")
    }

    pub async fn import_cookies_text(&self, id: Uuid, text: &str) -> Result<usize> {
        let response = self
            .call(json!({"method":"import_cookies_text","id":id,"text":text}))
            .await?;
        response["imported"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .context("Missing imported cookie count")
    }

    pub async fn export_cookies(&self, id: Uuid, format: CookieFormat) -> Result<String> {
        let response = self
            .call(json!({"method":"export_cookies","id":id,"format":format}))
            .await?;
        Ok(response["data"].as_str().context("Missing exported cookies")?.to_owned())
    }

    pub async fn clear_cookies(&self, id: Uuid) -> Result<()> {
        self.call(json!({"method":"clear_cookies","id":id})).await?;
        Ok(())
    }

    pub async fn quick_create_profile(&self, spec: &QuickProfileSpec) -> Result<Uuid> {
        let response = self
            .call(json!({"method":"quick_create_profile","spec":spec}))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing new profile ID")
    }

    pub async fn cookie_robot(&self, id: Uuid, spec: &CookieRobotSpec) -> Result<Value> {
        self.call(json!({"method":"cookie_robot","id":id,"spec":spec}))
            .await
    }

    pub async fn move_cursor(&self, id: Uuid, spec: &CursorMoveSpec) -> Result<Value> {
        self.call(json!({"method":"move_cursor","id":id,"spec":spec}))
            .await
    }

    pub async fn cdp_call(
        &self,
        id: Uuid,
        tab: Option<&str>,
        cdp_method: &str,
        params: Value,
    ) -> Result<Value> {
        self.call(json!({
            "method": "cdp_call",
            "id": id,
            "tab": tab,
            "cdpMethod": cdp_method,
            "params": params
        }))
        .await
    }

    pub async fn delete_profile(&self, id: Uuid, wipe_disk: bool) -> Result<()> {
        self.call(json!({"method":"delete_profile","id":id,"wipeDisk":wipe_disk}))
            .await?;
        Ok(())
    }

    pub async fn duplicate_profile(&self, id: Uuid) -> Result<Uuid> {
        let response = self
            .call(json!({"method":"duplicate_profile","id":id}))
            .await?;
        serde_json::from_value(response["id"].clone()).context("Missing duplicated profile ID")
    }

    pub async fn list_tabs(&self, id: Uuid) -> Result<Value> {
        self.call(json!({"method":"list_tabs","id":id})).await
    }

    pub async fn open_tab(&self, id: Uuid, url: Option<&str>, background: bool) -> Result<Value> {
        self.call(json!({"method":"open_tab","id":id,"url":url,"background":background}))
            .await
    }

    pub async fn activate_tab(&self, id: Uuid, tab: &str) -> Result<Value> {
        self.call(json!({"method":"activate_tab","id":id,"tab":tab}))
            .await
    }

    pub async fn close_tab(&self, id: Uuid, tab: &str) -> Result<Value> {
        self.call(json!({"method":"close_tab","id":id,"tab":tab}))
            .await
    }

    pub async fn probe_proxy_ip(&self, id: Uuid) -> Result<ProxyProbeReport> {
        let response = self
            .call(json!({"method":"probe_proxy_ip","id":id}))
            .await?;
        serde_json::from_value(response).context("Invalid proxy probe report")
    }
}
