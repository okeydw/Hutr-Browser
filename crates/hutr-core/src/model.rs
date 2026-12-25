use crate::{
    constants::CATEGORIES,
    proxy_parser::parse_proxy_into_model,
    tunnel_types::TunnelRecord,
    types::{ProfileLock, TargetBrowser},
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use url::Url;
use uuid::Uuid;

pub use hutr_sdk::ProfileRuntime;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub profiles: BTreeMap<Uuid, Profile>,
    pub archived_at: BTreeMap<Uuid, u64>,
    pub presets: BTreeMap<Uuid, ProfileSettings>,
    pub proxies: BTreeMap<Uuid, Proxy>,
    pub tunnels: BTreeMap<Uuid, TunnelRecord>,
    pub groups: BTreeMap<Uuid, ProxyGroup>,
    pub scenarios: BTreeMap<Uuid, Scenario>,
    pub probes: Vec<Probe>,
}

impl Config {
    pub fn effective_probes(&self) -> Vec<Probe> {
        if !self.probes.is_empty() {
            return self.probes.clone();
        }
        [
            ("https://www.gstatic.com/generate_204", 204),
            ("https://www.cloudflare.com/cdn-cgi/trace", 200),
        ]
        .into_iter()
        .map(|(url, status)| Probe {
            url: url.into(),
            status,
        })
        .collect()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub preset_id: Option<Uuid>,
    #[serde(default)]
    pub settings: ProfileSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_lock: Option<ProfileLock>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<u8>,
}

pub const STANDARD: &str = "Стандартный";

pub fn visible_presets(config: &Value) -> Vec<(Uuid, &Value)> {
    let mut list: Vec<(Uuid, &Value)> = config["presets"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, item)| Some((id.parse().ok()?, item)))
        .collect();
    list.retain(|(id, item)| {
        if item["name"] != "Презентация" {
            return true;
        }
        let legacy = ProfileSettings {
            name: "Презентация".into(),
            search_engine: Some(SearchEngine::Bing),
            window_size: Some([1280, 720]),
            emulation: Some(Emulation {
                reduced_motion: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        **item != serde_json::json!(legacy)
            || ["profiles", "archivedProfiles"]
                .into_iter()
                .filter_map(|field| config[field].as_object())
                .flat_map(|profiles| profiles.values())
                .any(|pr| pr["presetId"] == serde_json::json!(id))
    });
    list.sort_by_cached_key(|(id, item)| {
        let name = item["name"].as_str().unwrap_or_default();
        let rank = match name {
            "Повседневная работа" => 0,
            "Исследования" => 1,
            "Анонимный" => 2,
            "iOS" => 3,
            "Android" => 4,
            _ => 5,
        };
        (rank, name.to_lowercase(), *id)
    });
    list
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfileSettings {
    pub name: String,
    pub runtime: ProfileRuntime,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub isolated_window: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub isolated_chromium: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub isolated_internet: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub isolated_gpu: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub isolated_nested: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub virtual_media: bool,
    pub start_urls: Option<Vec<String>>,
    pub proxy: Option<Binding>,
    pub privacy: Option<Privacy>,
    pub emulation: Option<Emulation>,
    pub window_size: Option<[u32; 2]>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system_window_size: bool,
    pub blocked_resources: Option<std::collections::BTreeSet<ResourceKind>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_resource_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_resource_exceptions: Vec<String>,
    pub search_engine: Option<SearchEngine>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceKind {
    Image,
    Media,
    Font,
    Script,
}

impl ProfileSettings {
    pub fn session_label(&self) -> &str {
        if self.privacy.as_ref().is_some_and(|p| p.hide_profile_name) {
            "Hutr"
        } else if self.name.trim().is_empty() {
            "Профиль Hutr"
        } else {
            self.name.trim()
        }
    }

    pub fn starter_presets() -> Vec<Self> {
        let mut anonymous_emulation =
            crate::presets::get_persona_preset(TargetBrowser::Chrome, BrowserOs::Windows, None);
        anonymous_emulation.canvas_noise = true;
        anonymous_emulation.audio_noise = true;
        anonymous_emulation.noise_seed = Some(123456789);
        anonymous_emulation.webrtc_mode = Some("proxy_only".into());
        let mut ios_emulation =
            crate::presets::get_persona_preset(TargetBrowser::Safari, BrowserOs::Ios, None);
        ios_emulation.canvas_noise = true;
        ios_emulation.audio_noise = true;
        ios_emulation.noise_seed = Some(246813579);
        ios_emulation.webrtc_mode = Some("proxy_only".into());
        let mut android_emulation =
            crate::presets::get_persona_preset(TargetBrowser::Chrome, BrowserOs::Android, None);
        android_emulation.canvas_noise = true;
        android_emulation.audio_noise = true;
        android_emulation.noise_seed = Some(135792468);
        android_emulation.webrtc_mode = Some("proxy_only".into());
        vec![
            Self {
                name: "Повседневная работа".into(),
                search_engine: Some(SearchEngine::Duckduckgo),
                ..Self::default()
            },
            Self {
                name: "Исследования".into(),
                search_engine: Some(SearchEngine::Brave),
                window_size: Some([1440, 900]),
                privacy: Some(Privacy {
                    clean_utm: true,
                    clean_click_ids: true,
                    ..Privacy::default()
                }),
                ..Self::default()
            },
            Self {
                name: "Анонимный".into(),
                search_engine: Some(SearchEngine::Duckduckgo),
                window_size: Some([1920, 1080]),
                emulation: Some(anonymous_emulation),
                privacy: Some(Privacy {
                    block_trackers: true,
                    clean_utm: true,
                    clean_click_ids: true,
                    ..Privacy::default()
                }),
                ..Self::default()
            },
            Self {
                name: "iOS".into(),
                search_engine: Some(SearchEngine::Duckduckgo),
                window_size: Some([430, 932]),
                emulation: Some(ios_emulation),
                privacy: Some(Privacy {
                    block_trackers: true,
                    clean_utm: true,
                    clean_click_ids: true,
                    ..Privacy::default()
                }),
                ..Self::default()
            },
            Self {
                name: "Android".into(),
                search_engine: Some(SearchEngine::Duckduckgo),
                window_size: Some([412, 915]),
                emulation: Some(android_emulation),
                privacy: Some(Privacy {
                    block_trackers: true,
                    clean_utm: true,
                    clean_click_ids: true,
                    ..Privacy::default()
                }),
                ..Self::default()
            },
        ]
    }

    pub fn resolve(profile: &Profile, preset: Option<&Self>) -> Self {
        let fallback = preset.cloned().unwrap_or_default();
        let input = &profile.settings;
        Self {
            name: profile.name.clone(),
            runtime: input.runtime,
            isolated_window: input.isolated_window,
            isolated_chromium: input.isolated_chromium,
            isolated_internet: input.isolated_internet,
            isolated_gpu: input.isolated_gpu,
            isolated_nested: input.isolated_nested,
            virtual_media: input.virtual_media,
            start_urls: input.start_urls.clone().or(fallback.start_urls),
            proxy: input.proxy.clone().or(fallback.proxy),
            privacy: input.privacy.clone().or(fallback.privacy),
            emulation: input.emulation.clone().or(fallback.emulation),
            window_size: if input.system_window_size {
                None
            } else {
                input.window_size.or(fallback.window_size)
            },
            system_window_size: input.system_window_size,
            blocked_resources: input
                .blocked_resources
                .clone()
                .or(fallback.blocked_resources),
            blocked_resource_domains: if !input.blocked_resource_domains.is_empty() {
                input.blocked_resource_domains.clone()
            } else {
                fallback.blocked_resource_domains
            },
            blocked_resource_exceptions: if !input.blocked_resource_exceptions.is_empty() {
                input.blocked_resource_exceptions.clone()
            } else {
                fallback.blocked_resource_exceptions
            },
            search_engine: input.search_engine.clone().or(fallback.search_engine),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(urls) = &self.start_urls {
            for (index, value) in urls.iter().enumerate() {
                ensure!(
                    web_url(value).is_ok(),
                    "Стартовая страница {}. Нужен HTTP(S) адрес без логина и пароля",
                    index + 1
                );
            }
        }
        if let Some([width, height]) = self.window_size {
            ensure!(
                !self.system_window_size,
                "Выберите системный размер окна или укажите ширину и высоту"
            );
            ensure!(
                (200..=8192).contains(&width) && (200..=8192).contains(&height),
                "Размер окна вне допустимого диапазона"
            );
        }
        ensure!(
            !self.isolated_window || self.runtime == ProfileRuntime::Isolated,
            "Оконный режим изоляции требует изолированный профиль"
        );
        ensure!(
            !self.isolated_chromium || self.isolated_window,
            "Для интерфейса Chromium включите оконный режим контейнера"
        );
        ensure!(
            !self.isolated_internet || self.runtime == ProfileRuntime::Isolated,
            "Сеть контейнера доступна только в изолированном профиле"
        );
        ensure!(
            !(self.isolated_gpu || self.isolated_nested) || self.isolated_chromium,
            "Для GPU и Weston выберите окно Chromium"
        );
        ensure!(
            self.blocked_resource_domains.len() <= 1000
                && self.blocked_resource_exceptions.len() <= 1000,
            "Слишком много правил доменов для ресурсов"
        );
        for domain in self
            .blocked_resource_domains
            .iter()
            .chain(&self.blocked_resource_exceptions)
        {
            ensure!(
                is_valid_domain_rule(domain),
                "Ожидается домен или правило (geosite:, ext:, regexp:, domain:, full:, keyword:)"
            );
        }
        if let Some(policy) = &self.privacy {
            policy.validate()?;
        }
        if let Some(emulation) = &self.emulation {
            emulation.validate()?;
        }
        if let Some(search) = &self.search_engine {
            search.template()?;
        }
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub enum SearchEngine {
    #[default]
    Duckduckgo,
    Google,
    Bing,
    Yandex,
    Brave,
    Chromium,
    Custom {
        name: String,
        url: String,
    },
}

impl SearchEngine {
    pub fn template(&self) -> Result<Option<(&str, String)>> {
        let (name, url) = match self {
            Self::Duckduckgo => ("DuckDuckGo", "https://duckduckgo.com/?q={!query}"),
            Self::Google => ("Google", "https://www.google.com/search?q={!query}"),
            Self::Bing => ("Bing", "https://www.bing.com/search?q={!query}"),
            Self::Yandex => ("Яндекс", "https://yandex.com/search/?text={!query}"),
            Self::Brave => ("Brave Search", "https://search.brave.com/search?q={!query}"),
            Self::Chromium => return Ok(None),
            Self::Custom { name, url } => (name.trim(), url.trim()),
        };
        ensure!(
            !name.is_empty() && name.len() <= 120,
            "Укажите название поисковика"
        );
        ensure!(
            url.len() <= 4096 && !url.chars().any(|c| c.is_whitespace() || c.is_control()),
            "Некорректный URL поисковика"
        );
        let (prefix, suffix) = url
            .split_once("{!query}")
            .ok_or_else(|| anyhow::anyhow!("Добавьте {{!query}} в адрес поиска"))?;
        let authority_start = prefix
            .split_once("://")
            .map(|(_, rest)| rest)
            .unwrap_or("");
        ensure!(
            !prefix.contains('#')
                && authority_start.contains(['/', '?'])
                && !prefix.contains(['{', '}'])
                && !suffix.contains(['{', '}']),
            "Шаблон должен содержать один {{!query}} в пути или параметрах URL"
        );
        web_url(&url.replace("{!query}", "hutr-query"))?;
        Ok(Some((name, url.replace("{!query}", "{searchTerms}"))))
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "id", rename_all = "snake_case")]
pub enum Binding {
    #[default]
    Direct,
    Single(Uuid),
    Group(Uuid),
    Tunnel(Uuid),
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Emulation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operating_system: Option<BrowserOs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_browser: Option<TargetBrowser>,
    pub user_agent: Option<String>,
    pub user_agent_metadata: Option<Value>,
    pub language: Option<String>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_format: Option<ClockFormat>,
    pub viewport: Option<[u32; 2]>,
    pub screen: Option<[u32; 2]>,
    pub scale: Option<f64>,
    pub mobile: bool,
    pub touch: bool,
    pub coordinates: Option<[f64; 2]>,
    pub geolocation_options: GeolocationOptions,
    pub geolocation_origins: Vec<String>,
    pub geolocation_denied_origins: Vec<String>,
    pub color_scheme: Option<String>,
    pub reduced_motion: bool,
    pub forced_colors: bool,
    pub hardware_concurrency: Option<u32>,
    pub device_memory: Option<f64>,
    pub cpu_architecture: Option<String>,
    pub cpu_cores: Option<u32>,
    pub gpu_vendor: Option<String>,
    pub gpu_renderer: Option<String>,
    pub gpu_driver: Option<String>,
    pub ram_gb: Option<u32>,
    pub device_name: Option<String>,
    pub disable_webgl: bool,
    pub disable_webgpu: bool,
    pub canvas_noise: bool,
    pub audio_noise: bool,
    pub noise_seed: Option<u64>,
    pub camera_file: Option<String>,
    pub microphone_file: Option<String>,
    pub bluetooth_devices: Option<Vec<BluetoothDevice>>,
    pub fonts: Option<Vec<String>>,
    pub mac_address: Option<String>,
    pub blocked_ports: Option<Vec<u16>>,
    pub launch_flags: Option<Vec<String>>,
    #[serde(rename = "webrtcMode")]
    pub webrtc_mode: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserOs {
    Windows,
    Macos,
    Linux,
    Android,
    Ios,
}

impl BrowserOs {
    pub const ALL: [Self; 5] = [
        Self::Windows,
        Self::Macos,
        Self::Linux,
        Self::Android,
        Self::Ios,
    ];

    pub fn is_mobile(self) -> bool {
        matches!(self, Self::Android | Self::Ios)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Macos => "macOS",
            Self::Linux => "Linux",
            Self::Android => "Android",
            Self::Ios => "iOS",
        }
    }

    pub fn platform(self) -> &'static str {
        match self {
            Self::Windows => "Win32",
            Self::Macos => "MacIntel",
            Self::Linux => "Linux x86_64",
            Self::Android => "Linux armv8l",
            Self::Ios => "iPhone",
        }
    }

    pub fn user_agent(self, major: &str) -> String {
        crate::presets::build_user_agent(TargetBrowser::Chrome, self, Some(major))
    }

    pub fn client_hints(
        self,
        version: &str,
        major: &str,
        architecture: Option<&str>,
        mobile: bool,
    ) -> Value {
        self.client_hints_for(TargetBrowser::Chrome, version, major, architecture, mobile)
    }

    pub fn client_hints_for(
        self,
        browser: TargetBrowser,
        version: &str,
        major: &str,
        architecture: Option<&str>,
        mobile: bool,
    ) -> Value {
        let (platform, platform_version) = match self {
            Self::Windows => ("Windows", "15.0.0"),
            Self::Macos => ("macOS", "14.7.0"),
            Self::Linux => ("Linux", "6.8.0"),
            Self::Android => ("Android", "14.0.0"),
            Self::Ios => ("iOS", "18.3.0"),
        };
        let (architecture, bitness) = match architecture {
            Some("arm64" | "aarch64") => ("arm", "64"),
            Some("arm" | "armv7l") => ("arm", "32"),
            Some("x86" | "i386" | "i686") => ("x86", "32"),
            _ => match self {
                Self::Macos | Self::Android | Self::Ios => ("arm", "64"),
                _ => ("x86", "64"),
            },
        };
        let brand = match browser {
            TargetBrowser::Edge => "Microsoft Edge",
            _ => "Google Chrome",
        };
        let full_version = if version.contains('.') {
            version.to_owned()
        } else {
            format!("{major}.0.0.0")
        };
        serde_json::json!({
            "brands": [
                {"brand": "Chromium", "version": major},
                {"brand": "Not:A-Brand", "version": "24"},
                {"brand": brand, "version": major}
            ],
            "fullVersionList": [
                {"brand": "Chromium", "version": &full_version},
                {"brand": "Not:A-Brand", "version": "24.0.0.0"},
                {"brand": brand, "version": &full_version}
            ],
            "fullVersion": &full_version,
            "platform": platform,
            "platformVersion": platform_version,
            "architecture": architecture,
            "bitness": bitness,
            "model": "",
            "mobile": mobile || self.is_mobile(),
            "wow64": false,
        })
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct GeolocationOptions {
    pub accuracy: Option<f64>,
    pub altitude: Option<f64>,
    pub altitude_accuracy: Option<f64>,
    pub speed: Option<f64>,
    pub heading: Option<f64>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    #[serde(default)]
    pub services: BTreeMap<Uuid, BTreeMap<Uuid, Vec<u8>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClockFormat {
    #[serde(rename = "12h")]
    Twelve,
    #[serde(rename = "24h")]
    TwentyFour,
    #[serde(rename = "regional")]
    Regional,
}

impl Emulation {
    pub fn logical_cores(&self) -> Option<u32> {
        self.hardware_concurrency.or(self.cpu_cores)
    }

    pub fn browser_memory(&self) -> Option<f64> {
        let raw = self.device_memory.or_else(|| {
            let ram = self.ram_gb?;
            [8, 4, 2, 1]
                .into_iter()
                .find(|&bucket| ram >= bucket)
                .map(f64::from)
        })?;
        let clamped = raw.min(8.0);
        [8.0, 4.0, 2.0, 1.0, 0.5, 0.25]
            .into_iter()
            .find(|&bucket| clamped >= bucket)
            .or(Some(0.25))
    }

    pub fn effective_browser(&self) -> TargetBrowser {
        self.target_browser.unwrap_or(TargetBrowser::Chrome)
    }

    pub fn needs_js_override(&self) -> bool {
        self.operating_system.is_some()
            || self.target_browser.is_some()
            || self.user_agent.is_some()
            || self.gpu_vendor.is_some()
            || self.gpu_renderer.is_some()
            || self.logical_cores().is_some()
            || self.browser_memory().is_some()
            || self.disable_webgpu
            || self.canvas_noise
            || self.audio_noise
            || self
                .webrtc_mode
                .as_deref()
                .is_some_and(|m| m != "real" && !m.is_empty())
            || self.timezone.is_some()
            || self.locale.is_some()
            || self.language.is_some()
            || self.screen.is_some()
            || self.viewport.is_some()
            || self.mobile
            || self.touch
    }

    pub fn media_files(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        [
            (
                self.camera_file.as_deref(),
                "y4m",
                "--use-file-for-fake-video-capture",
            ),
            (
                self.microphone_file.as_deref(),
                "wav",
                "--use-file-for-fake-audio-capture",
            ),
        ]
        .into_iter()
        .filter_map(|(file, extension, flag)| Some((file?, extension, flag)))
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(devices) = &self.bluetooth_devices {
            ensure!(devices.len() <= 16, "Допустимо до 16 устройств Bluetooth");
            let mut addresses = std::collections::HashSet::new();
            for device in devices {
                ensure!(
                    device.address.len() == 17
                        && device.address.split(':').all(|part| {
                            part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit())
                        }),
                    "Некорректный адрес устройства Bluetooth"
                );
                ensure!(
                    addresses.insert(device.address.to_ascii_uppercase()),
                    "Повтор адреса устройства Bluetooth"
                );
                ensure!(
                    !device.name.trim().is_empty() && device.name.len() <= 248,
                    "Некорректное имя устройства Bluetooth"
                );
                ensure!(
                    device.services.len() <= 16
                        && device
                            .services
                            .values()
                            .all(|chars| chars.len() <= 16 && chars.values().all(|data| data.len() <= 512)),
                    "Превышен размер GATT-сервисов"
                );
            }
        }
        for (file, extension, _) in self.media_files() {
            let path = std::path::Path::new(file);
            ensure!(
                path.file_name().and_then(|name| name.to_str()) == Some(file)
                    && !file.contains(['/', '\\', ':', '%'])
                    && !file.chars().any(char::is_control)
                    && path.extension().and_then(|ext| ext.to_str()) == Some(extension),
                "Укажите имя файла .{extension} из каталога media"
            );
        }
        for [width, height] in [self.viewport, self.screen].into_iter().flatten() {
            ensure!(
                (100..=8192).contains(&width) && (100..=8192).contains(&height),
                "Некорректные размеры эмуляции"
            );
        }
        if let Some(scale) = self.scale {
            ensure!((0.25..=8.0).contains(&scale), "Некорректный масштаб");
        }
        if let Some([latitude, longitude]) = self.coordinates {
            ensure!(
                (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude),
                "Некорректные координаты"
            );
        } else {
            ensure!(
                self.geolocation_options == GeolocationOptions::default(),
                "Для параметров геолокации укажите широту и долготу"
            );
        }
        let geo = &self.geolocation_options;
        for value in [geo.accuracy, geo.altitude_accuracy, geo.speed]
            .into_iter()
            .flatten()
        {
            ensure!(
                value.is_finite() && value >= 0.0,
                "Точность и скорость должны быть неотрицательными числами"
            );
        }
        ensure!(geo.altitude.is_none_or(f64::is_finite), "Некорректная высота");
        ensure!(
            geo.heading.is_none_or(|value| (0.0..360.0).contains(&value)),
            "Курс должен быть от 0 до 360 градусов, не включая 360"
        );
        let allowed: std::collections::HashSet<_> = self.geolocation_origins.iter().collect();
        for origin in &allowed {
            validate_origin(origin)?;
        }
        for origin in &self.geolocation_denied_origins {
            validate_origin(origin)?;
            ensure!(
                !allowed.contains(origin),
                "Origin геолокации указан и в разрешениях, и в запретах: {origin}"
            );
        }
        if let Some(value) = &self.color_scheme {
            ensure!(
                matches!(value.as_str(), "light" | "dark"),
                "Допустимы темы light и dark"
            );
        }
        if let Some(count) = self.logical_cores() {
            ensure!((1..=256).contains(&count), "Некорректное число процессоров");
        }
        if let Some(mode) = self.webrtc_mode.as_deref() {
            ensure!(
                matches!(mode, "real" | "disabled" | "proxy_only"),
                "Недопустимый режим WebRTC"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Privacy {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preferred_language: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub do_not_track: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub block_third_party_cookies: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub block_location: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub block_camera: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub block_microphone: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide_profile_name: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disable_hardware_acceleration: bool,
    pub referer: Referer,
    pub clean_utm: bool,
    pub clean_click_ids: bool,
    pub block_trackers: bool,
    pub tracking_keys: Vec<String>,
    pub tracker_domains: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rule_categories: BTreeMap<String, Vec<String>>,
    pub referer_exceptions: Vec<String>,
    pub utm_exceptions: Vec<String>,
    pub tracker_exceptions: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub geo_rules: BTreeMap<String, Vec<String>>,
}

pub fn is_valid_plain_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

pub fn is_valid_domain_rule(entry: &str) -> bool {
    if let Some(rest) = entry.strip_prefix("geosite:") {
        return !rest.is_empty()
            && rest.len() <= 100
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.@!".contains(&b));
    }
    if let Some(rest) = entry.strip_prefix("ext:") {
        let Some((file, cat)) = rest.split_once(':') else {
            return false;
        };
        return !file.is_empty()
            && file.len() <= 128
            && file.to_ascii_lowercase().ends_with(".dat")
            && !file.contains(['/', '\\'])
            && !file.contains("..")
            && file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !cat.is_empty()
            && cat.len() <= 100
            && cat
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.@!".contains(&b));
    }
    if let Some(pattern) = entry.strip_prefix("regexp:") {
        return !pattern.is_empty()
            && pattern.len() <= 512
            && !pattern.chars().any(char::is_control);
    }
    if let Some(rest) = entry
        .strip_prefix("domain:")
        .or_else(|| entry.strip_prefix("full:"))
    {
        return is_valid_plain_domain(rest);
    }
    if let Some(rest) = entry.strip_prefix("keyword:") {
        return !rest.is_empty()
            && rest.len() <= 253
            && !rest.chars().any(|c| c.is_control() || c.is_whitespace());
    }
    is_valid_plain_domain(entry)
}

pub fn normalize_domain_rule(entry: &str) -> String {
    let trimmed = entry.trim();
    if let Some((prefix, rest)) = trimmed.split_once(':') {
        let kind = prefix.to_ascii_lowercase();
        match kind.as_str() {
            "ext" => {
                if let Some((file, cat)) = rest.split_once(':') {
                    return format!("ext:{}:{}", file, cat.to_ascii_lowercase());
                }
            }
            "regexp" => return format!("regexp:{rest}"),
            "geosite" | "domain" | "full" | "keyword" => {
                return format!("{kind}:{}", rest.to_ascii_lowercase());
            }
            _ => {}
        }
    }
    trimmed.to_ascii_lowercase()
}

impl Privacy {
    pub fn has_browser_preferences(&self) -> bool {
        self.do_not_track
            || self.block_third_party_cookies
            || self.block_location
            || self.block_camera
            || self.block_microphone
            || self.hide_profile_name
            || self.disable_hardware_acceleration
            || !self.preferred_language.is_empty()
    }

    pub fn strict_referrer(&self) -> bool {
        self.referer == Referer::All && self.referer_exceptions.is_empty()
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            matches!(
                self.preferred_language.as_str(),
                "" | "ru" | "en" | "de" | "fr" | "es" | "uk" | "zh-CN" | "pl" | "tr" | "pt-BR" | "ja" | "ko"
            ),
            "Неизвестный язык сайтов"
        );
        let mut extra = 0;
        for (category, values) in &self.rule_categories {
            ensure!(
                category.len() <= 100
                    && !values.is_empty()
                    && category
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.:@!".contains(&b)),
                "Некорректная категория"
            );
            if category.starts_with("geosite:") {
                extra += values.len();
            } else {
                ensure!(
                    CATEGORIES.iter().any(|(id, _, rules)| category == id
                        && values.iter().map(String::as_str).eq(rules.iter().copied())),
                    "Неизвестный набор правил"
                );
            }
        }
        ensure!(extra <= 20000, "Выберите до 20 000 доменов GeoSite");
        let mut geo_extra = 0;
        for (rule, values) in &self.geo_rules {
            ensure!(
                (rule.starts_with("geosite:") || rule.starts_with("ext:"))
                    && is_valid_domain_rule(rule),
                "Некорректный ключ правила GeoSite"
            );
            geo_extra += values.len();
            for domain in values {
                ensure!(
                    is_valid_plain_domain(domain),
                    "Ожидается домен без схемы и пути"
                );
            }
        }
        ensure!(geo_extra <= 40000, "Выберите до 40 000 доменов в правилах GeoSite");
        for domain in self
            .rule_categories
            .iter()
            .filter(|(k, _)| k.starts_with("geosite:"))
            .flat_map(|(_, v)| v)
        {
            ensure!(
                is_valid_plain_domain(domain),
                "Ожидается домен без схемы и пути"
            );
        }
        for domain in self
            .tracker_domains
            .iter()
            .chain(&self.referer_exceptions)
            .chain(&self.utm_exceptions)
            .chain(&self.tracker_exceptions)
        {
            ensure!(
                is_valid_domain_rule(domain),
                "Ожидается домен или правило (geosite:, ext:, regexp:, domain:, full:, keyword:)"
            );
        }
        for key in &self.tracking_keys {
            ensure!(
                !key.is_empty()
                    && key.len() <= 64
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
                "Недопустимое имя параметра URL"
            );
        }
        ensure!(
            self.tracking_keys.len() <= 40 && self.tracker_domains.len() <= 1000,
            "Слишком много правил приватности"
        );
        Ok(())
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Referer {
    #[default]
    Default,
    ThirdParty,
    All,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proxy {
    pub label: String,
    pub scheme: Scheme,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persisted: Option<bool>,
    #[serde(default = "enabled")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Http,
    Https,
    Socks5,
}

impl Proxy {
    pub fn parse(value: &str, label: Option<String>) -> Result<(Self, Option<String>)> {
        Ok(parse_proxy_into_model(value, label, Scheme::Socks5)?)
    }

    pub fn parse_with_default(
        value: &str,
        label: Option<String>,
        default_scheme: Scheme,
    ) -> Result<(Self, Option<String>)> {
        Ok(parse_proxy_into_model(value, label, default_scheme)?)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyGroup {
    pub name: String,
    pub proxy_ids: Vec<Uuid>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub url: String,
    #[serde(default = "default_status")]
    pub status: u16,
}

fn default_status() -> u16 {
    204
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Scenario {
    pub name: String,
    pub steps: Vec<Step>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Step {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template: bool,
    #[serde(default, alias = "timeoutMs", skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(flatten)]
    pub action: StepAction,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StepAction {
    Open {
        url: String,
    },
    Wait {
        selector: String,
    },
    Check {
        selector: String,
        condition: CheckCondition,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
    },
    Click {
        selector: String,
    },
    Fill {
        selector: String,
        value: String,
    },
    Read {
        selector: String,
    },
    Screenshot,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckCondition {
    Visible,
    Hidden,
    Missing,
    TextEquals,
    TextContains,
    Enabled,
    Disabled,
    Checked,
    Unchecked,
}

impl CheckCondition {
    pub const ALL: [Self; 9] = [
        Self::Visible,
        Self::TextEquals,
        Self::TextContains,
        Self::Hidden,
        Self::Missing,
        Self::Enabled,
        Self::Disabled,
        Self::Checked,
        Self::Unchecked,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Visible => "Элемент виден",
            Self::Hidden => "Элемент скрыт",
            Self::Missing => "Элемента нет на странице",
            Self::TextEquals => "Текст совпадает",
            Self::TextContains => "Текст содержит фразу",
            Self::Enabled => "Элемент доступен",
            Self::Disabled => "Элемент отключён",
            Self::Checked => "Флажок установлен",
            Self::Unchecked => "Флажок снят",
        }
    }

    pub fn needs_text(self) -> bool {
        matches!(self, Self::TextEquals | Self::TextContains)
    }
}

pub fn role_selector(selector: &str) -> Result<Option<(&str, &str)>> {
    let Some(value) = selector.strip_prefix("role=") else {
        return Ok(None);
    };
    let (role, name) = value.split_once(':').unwrap_or_default();
    let name = name.trim();
    ensure!(
        !role.is_empty()
            && role.bytes().all(|c| c.is_ascii_alphabetic() || c == b'-')
            && !name.is_empty(),
        "Укажите роль и доступное имя, например role=button:Сохранить"
    );
    Ok(Some((role, name)))
}

impl Step {
    pub fn read_only(&self) -> bool {
        matches!(
            self.action,
            StepAction::Wait { .. }
                | StepAction::Check { .. }
                | StepAction::Read { .. }
                | StepAction::Screenshot
        )
    }

    pub fn validate(&self) -> Result<()> {
        if self.template {
            self.input_names()?;
        }
        if let Some(ms) = self.timeout_ms {
            ensure!(
                (100..=60000).contains(&ms),
                "Тайм-аут должен быть от 100 до 60 000 мс"
            );
        }
        match &self.action {
            StepAction::Open { url } => {
                web_url(url)?;
            }
            StepAction::Wait { selector }
            | StepAction::Check { selector, .. }
            | StepAction::Click { selector }
            | StepAction::Fill { selector, .. }
            | StepAction::Read { selector } => {
                ensure!(
                    !selector.trim().is_empty() && selector.len() <= 1024 && selector != "testid=",
                    "Введите CSS, testid=значение или role=button:Сохранить"
                );
                role_selector(selector)?;
            }
            StepAction::Screenshot => {}
        }
        if let StepAction::Check {
            condition,
            expected,
            ..
        } = &self.action
        {
            if condition.needs_text() {
                let text = expected.as_deref().unwrap_or_default();
                ensure!(!text.trim().is_empty(), "Введите ожидаемый текст");
                ensure!(
                    text.chars().count() <= 4000,
                    "Ожидаемый текст длиннее 4000 символов"
                );
            } else {
                ensure!(expected.is_none(), "Для этого условия текст не требуется");
            }
        }
        Ok(())
    }
}

pub fn web_url(value: &str) -> Result<Url> {
    let url = Url::parse(value)?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "Ожидается HTTP(S) URL без учётных данных"
    );
    Ok(url)
}

pub fn validate_origin(value: &str) -> Result<()> {
    let url = web_url(value)?;
    ensure!(
        url.origin().ascii_serialization() == value,
        "Укажите origin без пути, например https://example.org"
    );
    Ok(())
}
