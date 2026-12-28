pub mod error;
pub mod share;
pub mod tools;

pub use error::McpError;
pub use hutr_launcher::copilot::{Tab, actions};
pub use share::Share;

use anyhow::{Context, Result, ensure};
use hutr_launcher::{SessionRegistry, commands, manager::Manager};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{BufRead, Read, Write},
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

const LIMIT: u64 = 65536;

pub fn config(data: &Path) -> Result<String> {
    Ok(serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "hutr": {
                "command": std::env::current_exe()?,
                "args": ["--mcp"],
                "env": { "HUTR_DATA_DIR": data }
            }
        }
    }))?)
}

fn profiles(data: &Path, offset: u32) -> Result<Value> {
    let db = Connection::open_with_flags(data.join("hutr.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt = db.prepare(
        "SELECT w.id,json_extract(p.value,'$.name'),u.last_launch
      FROM settings s,json_each(s.json,'$.profiles') p JOIN workspace_options w ON p.key=w.id
      LEFT JOIN profile_usage u ON u.id=w.id
      WHERE s.id=1 AND json_extract(w.json,'$.mcp')=1
      AND COALESCE(json_extract(p.value,'$.settings.runtime'),'local') IN ('local','isolated')
      AND NOT EXISTS(SELECT 1 FROM json_each(s.json,'$.archivedAt') a WHERE a.key=w.id)
      ORDER BY u.last_launch DESC,w.id LIMIT 51 OFFSET ?1",
    )?;
    let mut rows = stmt
        .query_map([offset], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "lastLaunch": r.get::<_, Option<u64>>(2)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next = (rows.len() > 50).then(|| offset.saturating_add(50));
    rows.truncate(50);
    Ok(json!({"profiles": rows, "next": next}))
}

struct Backend {
    runtime: Option<tokio::runtime::Runtime>,
    manager: Option<Arc<Manager>>,
    owned_profiles: HashSet<Uuid>,
    active_profile: Option<Uuid>,
}

impl Backend {
    fn new() -> Self {
        Self {
            runtime: None,
            manager: None,
            owned_profiles: HashSet::new(),
            active_profile: None,
        }
    }

    fn ensure_rt(&mut self) -> Result<&tokio::runtime::Runtime> {
        if self.runtime.is_none() {
            self.runtime = Some(
                tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .context("Failed to start async runtime")?,
            );
        }
        Ok(self.runtime.as_ref().unwrap())
    }

    fn run_async<F, T>(&mut self, fut: F) -> Result<T>
    where
        F: std::future::Future<Output = T> + Send,
        T: Send,
    {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                return Ok(tokio::task::block_in_place(|| handle.block_on(fut)));
            }
            let rt = self.ensure_rt()?;
            let handle = rt.handle().clone();
            return std::thread::scope(|s| s.spawn(move || handle.block_on(fut)).join())
                .map_err(|_| anyhow::anyhow!("Async MCP worker panicked"));
        }
        let rt = self.ensure_rt()?;
        Ok(rt.block_on(fut))
    }

    fn ensure_manager(&mut self, data: &Path) -> Result<Arc<Manager>> {
        if let Some(m) = &self.manager {
            return Ok(m.clone());
        }
        let chromium = hutr_launcher::Chromium::detect()?;
        let m = Manager::open_with_launcher(data.to_path_buf(), chromium, false, 16, false)?;
        self.manager = Some(m.clone());
        Ok(m)
    }

    fn enable_mcp_share(data: &Path, id: Uuid) -> Result<()> {
        let store = hutr_store::Store::open(&data.join("hutr.db"))?;
        let old = store.workspace(id)?;
        let mut opts = old.clone();
        opts.mcp = true;
        store.set_workspace(id, &old, &opts)?;
        Ok(())
    }

    fn forward_http(&mut self, origin: &str, token: &str, body: Value) -> Result<Option<Value>> {
        let url = format!("{}/api/v1", origin.trim_end_matches('/'));
        let tok = token.to_owned();
        self.run_async(async move {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(60))
                .build()?;
            let res = match client
                .post(url)
                .bearer_auth(tok)
                .json(&body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return Ok(None),
            };
            let status = res.status();
            let text = res.text().await?;
            let parsed: Value = serde_json::from_str(&text)
                .map_err(|_| anyhow::anyhow!("Invalid API response ({status})"))?;
            if !status.is_success() {
                let msg = parsed["error"].as_str().unwrap_or(&text);
                anyhow::bail!("{msg}");
            }
            Ok(Some(parsed))
        })?
    }

    fn call_rpc(&mut self, data: &Path, rpc_json: Value, rpc_typed: Option<commands::Rpc>) -> Result<Value> {
        let registry = SessionRegistry::new(data);
        if let Some(ep) = registry.read_live_api_endpoint() {
            if let Some(val) = self.forward_http(&ep.origin, &ep.token, rpc_json)? {
                return Ok(val);
            }
        }
        let rpc = rpc_typed.context("Unsupported local RPC operation")?;
        let manager = self.ensure_manager(data)?;
        self.run_async(commands::dispatch(manager, rpc))?
    }

    fn shutdown_owned(&mut self) {
        let owned: Vec<Uuid> = self.owned_profiles.drain().collect();
        if let Some(manager) = self.manager.take()
            && !owned.is_empty()
        {
            let _ = self.run_async(async move {
                for id in owned {
                    let _ = manager.stop(id).await;
                }
            });
        }
        if let Some(rt) = self.runtime.take() {
            if tokio::runtime::Handle::try_current().is_ok() {
                rt.shutdown_background();
            } else {
                drop(rt);
            }
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shutdown_owned();
    }
}

fn parse_uuid(args: &Value, key: &str) -> Result<Uuid> {
    let raw = args
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("Missing string argument '{key}'"))?;
    Uuid::parse_str(raw).with_context(|| format!("Invalid UUID for '{key}'"))
}

fn execute_tool(
    data: &Path,
    backend: &mut Backend,
    name: &str,
    args: &Value,
) -> Result<Value> {
    match name {
        "list_profiles" => {
            if args.as_object().is_some_and(|m| m.keys().any(|k| k != "offset")) {
                anyhow::bail!("Unknown argument");
            }
            let offset = match args.get("offset") {
                None => 0,
                Some(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()).context("Invalid offset")?,
            };
            profiles(data, offset)
        }
        "runtime_status" => {
            ensure!(args.as_object().is_none_or(|m| m.is_empty()), "Unexpected argument");
            let meta: Value = serde_json::from_str(include_str!("../../../packaging/chromium.json"))?;
            Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "platform": std::env::consts::OS,
                "targetChromium": meta["version"]
            }))
        }
        "quick_create_profile" => {
            let spec: hutr_sdk::QuickProfileSpec = serde_json::from_value(args.clone())?;
            let rpc_json = json!({"method": "quick_create_profile", "spec": spec});
            let out = backend.call_rpc(data, rpc_json, Some(commands::Rpc::QuickCreateProfile { spec }))?;
            if let Some(id) = out["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) {
                let _ = Backend::enable_mcp_share(data, id);
                backend.active_profile = Some(id);
            }
            Ok(out)
        }
        "create_preset" => {
            let name = args.get("name").and_then(Value::as_str).context("Missing name")?;
            let search_engine = match args.get("search_engine").and_then(Value::as_str) {
                Some("duckduckgo") => Some(hutr_core::model::SearchEngine::Duckduckgo),
                Some("brave") => Some(hutr_core::model::SearchEngine::Brave),
                Some("google") => Some(hutr_core::model::SearchEngine::Google),
                Some("bing") => Some(hutr_core::model::SearchEngine::Bing),
                Some("yandex") => Some(hutr_core::model::SearchEngine::Yandex),
                Some("chromium") => Some(hutr_core::model::SearchEngine::Chromium),
                _ => None,
            };
            let window_size = args
                .get("window_size")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    if arr.len() != 2 {
                        return None;
                    }
                    let w = u32::try_from(arr[0].as_u64()?).ok()?;
                    let h = u32::try_from(arr[1].as_u64()?).ok()?;
                    Some([w, h])
                });
            let has_emulation = [
                "browser",
                "os",
                "timezone",
                "locale",
                "webrtc_mode",
                "canvas_noise",
                "audio_noise",
                "disable_webgpu",
            ]
            .iter()
            .any(|k| args.get(*k).is_some());
            let emulation = if has_emulation {
                let os = match args.get("os").and_then(Value::as_str).map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("macos") => hutr_core::model::BrowserOs::Macos,
                    Some("linux") => hutr_core::model::BrowserOs::Linux,
                    Some("android") => hutr_core::model::BrowserOs::Android,
                    Some("ios" | "iphone") => hutr_core::model::BrowserOs::Ios,
                    _ => hutr_core::model::BrowserOs::Windows,
                };
                let browser = match args.get("browser").and_then(Value::as_str).map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("edge") => hutr_core::TargetBrowser::Edge,
                    Some("safari") => hutr_core::TargetBrowser::Safari,
                    Some("firefox") => hutr_core::TargetBrowser::Firefox,
                    Some(_) => hutr_core::TargetBrowser::Chrome,
                    None if os == hutr_core::model::BrowserOs::Ios => hutr_core::TargetBrowser::Safari,
                    None => hutr_core::TargetBrowser::Chrome,
                };
                let mut emu = hutr_core::presets::randomize_persona(browser, os, None);
                if let Some(tz) = args.get("timezone").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    emu.timezone = Some(tz.to_owned());
                }
                if let Some(loc) = args.get("locale").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    emu.locale = Some(loc.to_owned());
                }
                if let Some(mode) = args.get("webrtc_mode").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    emu.webrtc_mode = Some(mode.to_owned());
                }
                if let Some(v) = args.get("canvas_noise").and_then(Value::as_bool) {
                    emu.canvas_noise = v;
                }
                if let Some(v) = args.get("audio_noise").and_then(Value::as_bool) {
                    emu.audio_noise = v;
                }
                if let Some(v) = args.get("disable_webgpu").and_then(Value::as_bool) {
                    emu.disable_webgpu = v;
                }
                Some(emu)
            } else {
                None
            };
            let has_privacy = [
                "block_trackers",
                "clean_utm",
                "clean_click_ids",
                "block_third_party_cookies",
                "do_not_track",
                "block_location",
                "block_camera",
                "block_microphone",
                "hide_profile_name",
                "referer",
            ]
            .iter()
            .any(|k| args.get(*k).is_some());
            let privacy = if has_privacy {
                let mut p = hutr_core::model::Privacy::default();
                if let Some(v) = args.get("block_trackers").and_then(Value::as_bool) {
                    p.block_trackers = v;
                }
                if let Some(v) = args.get("clean_utm").and_then(Value::as_bool) {
                    p.clean_utm = v;
                }
                if let Some(v) = args.get("clean_click_ids").and_then(Value::as_bool) {
                    p.clean_click_ids = v;
                }
                if let Some(v) = args.get("block_third_party_cookies").and_then(Value::as_bool) {
                    p.block_third_party_cookies = v;
                }
                if let Some(v) = args.get("do_not_track").and_then(Value::as_bool) {
                    p.do_not_track = v;
                }
                if let Some(v) = args.get("block_location").and_then(Value::as_bool) {
                    p.block_location = v;
                }
                if let Some(v) = args.get("block_camera").and_then(Value::as_bool) {
                    p.block_camera = v;
                }
                if let Some(v) = args.get("block_microphone").and_then(Value::as_bool) {
                    p.block_microphone = v;
                }
                if let Some(v) = args.get("hide_profile_name").and_then(Value::as_bool) {
                    p.hide_profile_name = v;
                }
                p.referer = match args.get("referer").and_then(Value::as_str) {
                    Some("third_party") => hutr_core::model::Referer::ThirdParty,
                    Some("all") => hutr_core::model::Referer::All,
                    _ => hutr_core::model::Referer::Default,
                };
                Some(p)
            } else {
                None
            };
            let window_size = window_size.or_else(|| {
                emulation
                    .as_ref()
                    .filter(|e| e.operating_system.is_some_and(hutr_core::model::BrowserOs::is_mobile))
                    .and_then(|e| e.screen)
            });
            let settings = hutr_core::model::ProfileSettings {
                name: name.to_owned(),
                search_engine,
                window_size,
                emulation,
                privacy,
                ..Default::default()
            };
            let value = serde_json::to_value(settings)?;
            let rpc_json = json!({"method": "save", "entity": "preset", "value": value});
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::Save {
                    entity: "preset".into(),
                    id: None,
                    value,
                }),
            )
        }
        "create_profile" => {
            let name = args.get("name").and_then(Value::as_str).context("Missing name")?;
            let preset_id = args
                .get("preset_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(Uuid::parse_str)
                .transpose()?;
            let proxy = args
                .get("proxy_id")
                .and_then(Value::as_str)
                .map(Uuid::parse_str)
                .transpose()?
                .map(hutr_core::model::Binding::Single);
            let disposable = args.get("disposable").and_then(Value::as_bool).unwrap_or(false);
            let mut settings = serde_json::Map::new();
            settings.insert("proxy".into(), serde_json::to_value(proxy)?);
            if preset_id.is_none() || args.get("browser").is_some() || args.get("os").is_some() {
                let os = match args.get("os").and_then(Value::as_str).map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("macos") => hutr_core::model::BrowserOs::Macos,
                    Some("linux") => hutr_core::model::BrowserOs::Linux,
                    Some("android") => hutr_core::model::BrowserOs::Android,
                    Some("ios" | "iphone") => hutr_core::model::BrowserOs::Ios,
                    _ => hutr_core::model::BrowserOs::Windows,
                };
                let browser = match args.get("browser").and_then(Value::as_str).map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("edge") => hutr_core::TargetBrowser::Edge,
                    Some("safari") => hutr_core::TargetBrowser::Safari,
                    Some("firefox") => hutr_core::TargetBrowser::Firefox,
                    Some(_) => hutr_core::TargetBrowser::Chrome,
                    None if os == hutr_core::model::BrowserOs::Ios => hutr_core::TargetBrowser::Safari,
                    None => hutr_core::TargetBrowser::Chrome,
                };
                let emulation = hutr_core::presets::randomize_persona(browser, os, None);
                if os.is_mobile() {
                    if let Some(screen) = emulation.screen {
                        settings.insert("windowSize".into(), json!(screen));
                    }
                }
                settings.insert("emulation".into(), serde_json::to_value(emulation)?);
            }
            let mut value = json!({
                "name": name,
                "disposable": disposable,
                "settings": Value::Object(settings)
            });
            if let Some(pid) = preset_id {
                value["presetId"] = json!(pid);
            }
            if let Some(folder) = args.get("folder").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                value["organization"] = json!({"folder": folder});
            }
            if let Some(raw) = args.get("icon").and_then(Value::as_str) {
                if let Some(icon) = hutr_core::profile_badge::normalize_icon(Some(raw))? {
                    value["icon"] = json!(icon);
                }
            }
            if let Some(c) = args.get("icon_color").and_then(Value::as_u64) {
                let color = u8::try_from(c).context("Invalid icon_color")?;
                hutr_core::profile_badge::validate_color(Some(color))?;
                value["iconColor"] = json!(color);
            }
            let rpc_json = json!({"method": "save", "entity": "profile", "value": value});
            let out = backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::Save {
                    entity: "profile".into(),
                    id: None,
                    value,
                }),
            )?;
            if let Some(id) = out["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) {
                let _ = Backend::enable_mcp_share(data, id);
                backend.active_profile = Some(id);
            }
            Ok(out)
        }
        "update_profile" => {
            let id = parse_uuid(args, "profile_id")?;
            let store = hutr_store::Store::open(&data.join("hutr.db"))?;
            let snapshot = store.snapshot()?;
            let mut profile = snapshot.profiles.get(&id).context("Profile not found")?.clone();
            if let Some(name) = args.get("name").and_then(Value::as_str) {
                profile.name = name.to_owned();
            }
            if let Some(proxy_raw) = args.get("proxy_id").and_then(Value::as_str) {
                if proxy_raw.is_empty() {
                    profile.settings.proxy = Some(hutr_core::model::Binding::Direct);
                } else {
                    let pid = Uuid::parse_str(proxy_raw).context("Invalid proxy_id UUID")?;
                    profile.settings.proxy = Some(hutr_core::model::Binding::Single(pid));
                }
            }
            if let Some(urls) = args.get("start_urls").and_then(Value::as_array) {
                let list: Vec<String> = urls
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                profile.settings.start_urls = Some(list);
            }
            if let Some(raw) = args.get("icon").and_then(Value::as_str) {
                profile.icon = hutr_core::profile_badge::normalize_icon(Some(raw))?;
            }
            if let Some(val) = args.get("icon_color") {
                if val.is_null() {
                    profile.icon_color = None;
                } else {
                    let color = val
                        .as_u64()
                        .and_then(|v| u8::try_from(v).ok())
                        .context("Invalid icon_color")?;
                    hutr_core::profile_badge::validate_color(Some(color))?;
                    profile.icon_color = Some(color);
                }
            }
            let value = serde_json::to_value(profile)?;
            let rpc_json = json!({"method": "save", "entity": "profile", "id": id, "value": value});
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::Save {
                    entity: "profile".into(),
                    id: Some(id),
                    value,
                }),
            )
        }
        "delete_profile" => {
            let id = parse_uuid(args, "profile_id")?;
            let wipe_disk = args.get("wipe_disk").and_then(Value::as_bool).unwrap_or(false);
            let rpc_json = json!({"method": "delete_profile", "id": id, "wipeDisk": wipe_disk});
            let out = backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::DeleteProfile { id, wipe_disk }),
            )?;
            if backend.active_profile == Some(id) {
                backend.active_profile = None;
            }
            Ok(out)
        }
        "launch_profile" => {
            let id = parse_uuid(args, "profile_id")?;
            let headless = args.get("headless").and_then(Value::as_bool);
            let rpc_json = match headless {
                Some(h) => json!({"method": "start", "id": id, "headless": h}),
                None => json!({"method": "start", "id": id}),
            };
            let used_local = SessionRegistry::new(data).read_live_api_endpoint().is_none();
            let out = backend.call_rpc(data, rpc_json, Some(commands::Rpc::Start { id, headless }))?;
            if used_local {
                backend.owned_profiles.insert(id);
            }
            backend.active_profile = Some(id);
            Ok(out)
        }
        "launch_clean_auth" => {
            let id = parse_uuid(args, "profile_id")?;
            let url = args.get("url").and_then(Value::as_str).map(str::to_owned);
            let rpc_json = json!({"method": "start_clean_auth", "id": id, "url": url});
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::StartCleanAuth { id, url }),
            )
        }
        "stop_profile" => {
            let id = parse_uuid(args, "profile_id")?;
            let rpc_json = json!({"method": "stop", "id": id});
            let out = backend.call_rpc(data, rpc_json, Some(commands::Rpc::Stop { id }))?;
            backend.owned_profiles.remove(&id);
            if backend.active_profile == Some(id) {
                backend.active_profile = None;
            }
            Ok(out)
        }
        "list_tabs" => {
            let id = parse_uuid(args, "profile_id")?;
            let rpc_json = json!({"method": "list_tabs", "id": id});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ListTabs { id }))
        }
        "open_tab" => {
            let id = parse_uuid(args, "profile_id")?;
            let url = args.get("url").and_then(Value::as_str).map(str::to_owned);
            let background = args.get("background").and_then(Value::as_bool).unwrap_or(false);
            let rpc_json = json!({"method": "open_tab", "id": id, "url": url, "background": background});
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::OpenTab { id, url, background }),
            )
        }
        "activate_tab" => {
            let id = parse_uuid(args, "profile_id")?;
            let tab = args.get("tab").and_then(Value::as_str).context("Missing tab")?.to_owned();
            let rpc_json = json!({"method": "activate_tab", "id": id, "tab": tab});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ActivateTab { id, tab }))
        }
        "close_tab" => {
            let id = parse_uuid(args, "profile_id")?;
            let tab = args.get("tab").and_then(Value::as_str).context("Missing tab")?.to_owned();
            let rpc_json = json!({"method": "close_tab", "id": id, "tab": tab});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::CloseTab { id, tab }))
        }
        "start_synchronizer" => {
            let master = parse_uuid(args, "master_id")?;
            let followers: Vec<Uuid> = args
                .get("follower_ids")
                .and_then(Value::as_array)
                .context("Missing follower_ids array")?
                .iter()
                .map(|v| {
                    let s = v.as_str().context("Invalid follower UUID")?;
                    Uuid::parse_str(s).context("Invalid follower UUID")
                })
                .collect::<Result<_>>()?;
            let mut options = hutr_sdk::SyncOptions::default();
            if let Some(v) = args.get("clicks").and_then(Value::as_bool) {
                options.clicks = v;
            }
            if let Some(v) = args.get("scroll").and_then(Value::as_bool) {
                options.scroll = v;
            }
            if let Some(v) = args.get("keyboard").and_then(Value::as_bool) {
                options.keyboard = v;
            }
            if let Some(v) = args.get("navigation").and_then(Value::as_bool) {
                options.navigation = v;
            }
            if let Some(v) = args.get("jitter").and_then(Value::as_bool) {
                options.jitter = v;
            }
            let rpc_json = json!({
                "method": "start_synchronizer",
                "master": master,
                "followers": followers,
                "options": options
            });
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::StartSynchronizer {
                    master,
                    followers,
                    options,
                }),
            )
        }
        "stop_synchronizer" => {
            let rpc_json = json!({"method": "stop_synchronizer"});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::StopSynchronizer))
        }
        "synchronizer_status" => {
            let rpc_json = json!({"method": "synchronizer_status"});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::SynchronizerStatus))
        }
        "tile_windows" => {
            let ids: Vec<Uuid> = args
                .get("profile_ids")
                .and_then(Value::as_array)
                .context("Missing profile_ids array")?
                .iter()
                .map(|v| {
                    let s = v.as_str().context("Invalid profile UUID")?;
                    Uuid::parse_str(s).context("Invalid profile UUID")
                })
                .collect::<Result<_>>()?;
            let rpc_json = json!({"method": "tile_profiles", "ids": ids});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::TileProfiles { ids }))
        }
        "move_cursor" => {
            let id = parse_uuid(args, "profile_id")?;
            let mut spec_map = serde_json::Map::new();
            for key in [
                "selector",
                "x",
                "y",
                "from_x",
                "from_y",
                "duration_ms",
                "click",
                "scroll_y",
                "show_cursor",
                "tab",
            ] {
                if let Some(val) = args.get(key) {
                    spec_map.insert(key.to_owned(), val.clone());
                }
            }
            let spec: hutr_sdk::CursorMoveSpec = serde_json::from_value(Value::Object(spec_map))?;
            let rpc_json = json!({"method": "move_cursor", "id": id, "spec": spec});
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::MoveCursor { id, spec }),
            )
        }
        "execute_browser_step" => {
            let id = parse_uuid(args, "profile_id")?;
            let tab = args.get("tab").and_then(Value::as_str).map(str::to_owned);
            let mut step_map = serde_json::Map::new();
            for key in ["action", "url", "selector", "value", "condition", "expected", "timeout_ms"] {
                if let Some(val) = args.get(key) {
                    step_map.insert(key.to_owned(), val.clone());
                }
            }
            let step: hutr_core::model::Step = serde_json::from_value(Value::Object(step_map))?;
            step.validate()?;
            let rpc_json = json!({"method": "execute", "id": id, "tab": tab, "step": step});
            backend.call_rpc(
                data,
                rpc_json,
                Some(commands::Rpc::Execute { id, tab, step }),
            )
        }
        "get_cookies" => {
            let id = parse_uuid(args, "profile_id")?;
            let rpc_json = json!({"method": "get_cookies", "id": id});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::GetCookies { id }))
        }
        "import_cookies" => {
            let id = parse_uuid(args, "profile_id")?;
            let text = args.get("text").and_then(Value::as_str).context("Missing text")?.to_owned();
            let rpc_json = json!({"method": "import_cookies_text", "id": id, "text": text});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ImportCookiesText { id, text }))
        }
        "export_cookies" => {
            let id = parse_uuid(args, "profile_id")?;
            let format = match args.get("format").and_then(Value::as_str) {
                Some("netscape") => hutr_sdk::CookieFormat::Netscape,
                _ => hutr_sdk::CookieFormat::Json,
            };
            let rpc_json = json!({"method": "export_cookies", "id": id, "format": format});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ExportCookies { id, format }))
        }
        "clear_cookies" => {
            let id = parse_uuid(args, "profile_id")?;
            let rpc_json = json!({"method": "clear_cookies", "id": id});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ClearCookies { id }))
        }
        "cookie_robot" => {
            let id = parse_uuid(args, "profile_id")?;
            let urls: Vec<String> = args
                .get("urls")
                .and_then(Value::as_array)
                .context("Missing urls array")?
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let spec = hutr_sdk::CookieRobotSpec {
                urls,
                dwell_secs: args.get("dwell_secs").and_then(Value::as_u64).unwrap_or(4),
                headless: args.get("headless").and_then(Value::as_bool).unwrap_or(false),
                close_after: args.get("close_after").and_then(Value::as_bool).unwrap_or(true),
            };
            let rpc_json = json!({"method": "cookie_robot", "id": id, "spec": spec});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::CookieRobot { id, spec }))
        }
        "list_proxies" => {
            let rpc_json = json!({"method": "state"});
            let st = backend.call_rpc(data, rpc_json, Some(commands::Rpc::State))?;
            Ok(json!({
                "proxies": st["config"]["proxies"],
                "tunnels": st["config"]["tunnels"],
                "health": st["health"]
            }))
        }
        "import_proxies" => {
            let lines: Vec<String> = args
                .get("lines")
                .and_then(Value::as_array)
                .context("Missing lines array")?
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let persist = args.get("persist").and_then(Value::as_bool).unwrap_or(false);
            let rpc_json = json!({"method": "import_proxies", "lines": lines, "persist": persist});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ImportProxies { lines, persist }))
        }
        "probe_proxy_ip" => {
            let id = parse_uuid(args, "proxy_id")?;
            let rpc_json = json!({"method": "probe_proxy_ip", "id": id});
            backend.call_rpc(data, rpc_json, Some(commands::Rpc::ProbeProxyIp { id }))
        }
        "vault_status" => {
            let vault_file = hutr_vault::path(data);
            Ok(json!({
                "exists": vault_file.exists(),
                "path": vault_file
            }))
        }
        "vault_list_entries" => {
            let master = args
                .get("master_password")
                .and_then(Value::as_str)
                .context("Missing master_password")?;
            let query = args.get("query").and_then(Value::as_str);
            let profile = args
                .get("profile_id")
                .and_then(Value::as_str)
                .map(Uuid::parse_str)
                .transpose()?;
            let vault = hutr_vault::Vault::unlock(data, master, false, None)?;
            let entries: Vec<Value> = vault
                .list_entries(query, profile)
                .into_iter()
                .map(|e| {
                    json!({
                        "id": e.id.to_string(),
                        "title": e.title,
                        "username": e.username,
                        "url": e.url,
                        "profileId": e.profile
                    })
                })
                .collect();
            Ok(json!({"entries": entries}))
        }
        _ => anyhow::bail!("Unknown tool"),
    }
}

pub fn respond_for(data: &Path, req: &Value, ready: &mut bool, address: Option<&str>) -> Option<Value> {
    let mut backend = Backend::new();
    respond_with_backend(data, &mut backend, req, ready, address)
}

fn respond_with_backend(
    data: &Path,
    backend: &mut Backend,
    req: &Value,
    ready: &mut bool,
    address: Option<&str>,
) -> Option<Value> {
    let id = &req["id"];
    let error = |code: i32, message: &str| {
        Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
    };
    if req["jsonrpc"] != "2.0" || !req["method"].is_string() {
        return error(-32600, "Invalid request");
    }
    if req.get("id").is_none() {
        return None;
    }
    if !id.is_string() && !id.is_number() {
        return error(-32600, "Invalid ID");
    }
    let params = &req["params"];
    let out = match req["method"].as_str()? {
        "initialize" => {
            *ready = true;
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "hutr", "version": env!("CARGO_PKG_VERSION")}
            })
        }
        "ping" => json!({}),
        _ if !*ready => return error(-32002, "Initialize first"),
        "tools/list" => json!({"tools": tools::catalog(address.is_some())}),
        "tools/call" => {
            let args = &params["arguments"];
            if !args.is_null() && !args.is_object() {
                return error(-32602, "Invalid arguments");
            }
            let Some(name) = params["name"].as_str() else {
                return error(-32602, "Missing tool name");
            };
            if name.starts_with("browser_") {
                if let Some(addr) = address {
                    let request = json!({
                        "name": name,
                        "arguments": args.as_object().cloned().unwrap_or_default()
                    });
                    if actions::parse(&request).is_err() {
                        return error(-32602, "Invalid browser tool or arguments");
                    }
                    let result = share::call(addr, &request);
                    return Some(json!({"jsonrpc":"2.0","id":id,"result":result}));
                }
                if name == "browser_release" {
                    if args.as_object().is_some_and(|m| !m.is_empty()) {
                        return error(-32602, "Invalid browser tool or arguments");
                    }
                    backend.active_profile = None;
                    return Some(json!({"jsonrpc":"2.0","id":id,"result":share::content(json!({"released":true}))}));
                }
                let mut action_args = args.as_object().cloned().unwrap_or_default();
                let explicit_profile_id = match action_args.remove("profile_id") {
                    Some(val) => match val.as_str().and_then(|s| Uuid::parse_str(s).ok()) {
                        Some(pid) => Some(pid),
                        None => return error(-32602, "Invalid profile_id"),
                    },
                    None => None,
                };
                let tab = match action_args.remove("tab") {
                    Some(val) => match val.as_str() {
                        Some(t) => Some(t.to_owned()),
                        None => return error(-32602, "Invalid tab"),
                    },
                    None => None,
                };
                let action_req = json!({
                    "name": name,
                    "arguments": Value::Object(action_args)
                });
                if actions::parse(&action_req).is_err() {
                    return error(-32602, "Invalid browser tool or arguments");
                }
                let profile_id = match explicit_profile_id.or(backend.active_profile) {
                    Some(pid) => pid,
                    None => {
                        let res = share::content(json!({
                            "error": "Укажите profile_id или сначала создайте/запустите профиль через quick_create_profile / launch_profile"
                        }));
                        return Some(json!({"jsonrpc":"2.0","id":id,"result":res}));
                    }
                };
                backend.active_profile = Some(profile_id);
                let rpc_json = json!({
                    "method": "browser_action",
                    "id": profile_id,
                    "tab": tab,
                    "action": action_req
                });
                let result = match backend.call_rpc(
                    data,
                    rpc_json,
                    Some(commands::Rpc::BrowserAction {
                        id: profile_id,
                        tab,
                        action: action_req,
                    }),
                ) {
                    Ok(val) => share::content(val),
                    Err(err) => share::content(json!({"error": err.to_string()})),
                };
                return Some(json!({"jsonrpc":"2.0","id":id,"result":result}));
            }
            let clean_args = if args.is_null() { json!({}) } else { args.clone() };
            match execute_tool(data, backend, name, &clean_args) {
                Ok(payload) => json!({"content":[{"type":"text","text":payload.to_string()}]}),
                Err(err) => {
                    let msg = err.to_string();
                    if msg == "Unknown tool" || msg == "Unknown argument" || msg == "Invalid offset" || msg == "Unexpected argument" {
                        return error(-32602, &msg);
                    }
                    json!({"isError": true, "content": [{"type": "text", "text": msg}]})
                }
            }
        }
        _ => return error(-32601, "Method not found"),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":out}))
}

pub fn serve(data: &Path) -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut ready = false;
    let mut backend = Backend::new();
    let mut line = Vec::new();
    let address = std::env::var(share::SESSION).ok();
    loop {
        line.clear();
        if (&mut input).take(LIMIT + 1).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        ensure!(line.len() <= LIMIT as usize, "MCP request too large");
        let reply = match serde_json::from_slice::<Value>(&line) {
            Ok(req) => respond_with_backend(data, &mut backend, &req, &mut ready, address.as_deref()),
            Err(_) => Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})),
        };
        if let Some(value) = reply {
            writeln!(output, "{value}")?;
            output.flush()?;
        }
    }
    backend.shutdown_owned();
    Ok(())
}
