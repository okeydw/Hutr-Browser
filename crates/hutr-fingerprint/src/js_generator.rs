use hutr_core::{
    model::{BrowserOs, Emulation},
    presets::major_version,
    types::TargetBrowser,
};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsConfig<'a> {
    user_agent: Option<&'a str>,
    app_version: Option<String>,
    platform: Option<&'a str>,
    vendor: &'static str,
    product_sub: &'static str,
    locale: Option<&'a str>,
    languages: Vec<String>,
    timezone: Option<&'a str>,
    hardware_concurrency: Option<u32>,
    device_memory: Option<f64>,
    remove_device_memory: bool,
    max_touch_points: u8,
    oscpu: Option<&'static str>,
    has_window_chrome: bool,
    ua_data: Option<JsUaData>,
    screen: Option<JsScreen>,
    gpu_vendor: Option<&'a str>,
    gpu_renderer: Option<&'a str>,
    disable_webgpu: bool,
    canvas_noise: bool,
    audio_noise: bool,
    seed_hi: u32,
    seed_lo: u32,
    webrtc_mode: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsUaData {
    brands: Vec<JsBrand>,
    full_version_list: Vec<JsBrand>,
    platform: &'static str,
    platform_version: &'static str,
    architecture: &'static str,
    bitness: &'static str,
    ua_full_version: String,
    mobile: bool,
}

#[derive(Serialize)]
struct JsBrand {
    brand: String,
    version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsScreen {
    width: u32,
    height: u32,
    avail_width: u32,
    avail_height: u32,
    color_depth: u8,
    pixel_ratio: f64,
}

fn build_languages(emulation: &Emulation) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(locale) = emulation.locale.as_deref().filter(|s| !s.is_empty()) {
        out.push(locale.to_owned());
    }
    if let Some(lang) = emulation.language.as_deref().filter(|s| !s.is_empty()) {
        for part in lang.split(',') {
            let tag = part.split(';').next().unwrap_or("").trim();
            if !tag.is_empty() && tag != "*" && !out.iter().any(|x| x == tag) {
                out.push(tag.to_owned());
            }
        }
    }
    out
}

pub fn generate_fingerprint_script(emulation: &Emulation) -> String {
    generate_fingerprint_script_with_version(emulation, None)
}

pub fn generate_fingerprint_script_with_version(
    emulation: &Emulation,
    engine_version: Option<&str>,
) -> String {
    let browser = emulation.effective_browser();
    let os = emulation.operating_system;
    let major = major_version(engine_version);
    let full_version = engine_version
        .filter(|s| s.contains('.'))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{major}.0.0.0"));

    let user_agent = emulation.user_agent.as_deref();
    let is_ios = os == Some(BrowserOs::Ios);
    let is_mobile = emulation.mobile || os.is_some_and(BrowserOs::is_mobile);
    let is_chromium_runtime = browser.is_chromium() && !is_ios;
    let app_version = user_agent.map(|ua| match browser {
        TargetBrowser::Firefox => match os.unwrap_or(BrowserOs::Windows) {
            BrowserOs::Windows => "5.0 (Windows)".to_owned(),
            BrowserOs::Macos => "5.0 (Macintosh)".to_owned(),
            BrowserOs::Linux => "5.0 (X11)".to_owned(),
            BrowserOs::Android => "5.0 (Android 14)".to_owned(),
            BrowserOs::Ios => "5.0 (iPhone)".to_owned(),
        },
        _ => ua.strip_prefix("Mozilla/").unwrap_or(ua).to_owned(),
    });
    let platform = os
        .map(BrowserOs::platform)
        .or(emulation.cpu_architecture.as_deref());
    let vendor = if is_ios || browser == TargetBrowser::Safari {
        "Apple Computer, Inc."
    } else if browser == TargetBrowser::Firefox {
        ""
    } else {
        "Google Inc."
    };
    let product_sub = match browser {
        TargetBrowser::Firefox if !is_ios => "20100101",
        _ => "20030107",
    };
    let oscpu = match (browser, os) {
        (TargetBrowser::Firefox, Some(BrowserOs::Windows)) => Some("Windows NT 10.0; Win64; x64"),
        (TargetBrowser::Firefox, Some(BrowserOs::Macos)) => Some("Intel Mac OS X 10.15"),
        (TargetBrowser::Firefox, Some(BrowserOs::Linux)) => Some("Linux x86_64"),
        (TargetBrowser::Firefox, Some(BrowserOs::Android)) => Some("Linux aarch64"),
        _ => None,
    };
    let remove_device_memory = !is_chromium_runtime;
    let device_memory = if remove_device_memory {
        None
    } else {
        emulation.browser_memory()
    };
    let ua_data = if is_chromium_runtime {
        let target_os = os.unwrap_or(BrowserOs::Windows);
        let (plat, plat_ver) = match target_os {
            BrowserOs::Windows => ("Windows", "15.0.0"),
            BrowserOs::Macos => ("macOS", "14.7.0"),
            BrowserOs::Linux => ("Linux", "6.8.0"),
            BrowserOs::Android => ("Android", "14.0.0"),
            BrowserOs::Ios => ("iOS", "18.3.0"),
        };
        let arch = match emulation.cpu_architecture.as_deref() {
            Some("arm64" | "aarch64") => "arm",
            Some("x86" | "i386") => "x86",
            _ if matches!(target_os, BrowserOs::Macos | BrowserOs::Android | BrowserOs::Ios) => "arm",
            _ => "x86",
        };
        let brand_name = match browser {
            TargetBrowser::Edge => "Microsoft Edge",
            _ => "Google Chrome",
        };
        Some(JsUaData {
            brands: vec![
                JsBrand { brand: "Chromium".into(), version: major.clone() },
                JsBrand { brand: "Not:A-Brand".into(), version: "24".into() },
                JsBrand { brand: brand_name.into(), version: major.clone() },
            ],
            full_version_list: vec![
                JsBrand { brand: "Chromium".into(), version: full_version.clone() },
                JsBrand { brand: "Not:A-Brand".into(), version: "24.0.0.0".into() },
                JsBrand { brand: brand_name.into(), version: full_version.clone() },
            ],
            platform: plat,
            platform_version: plat_ver,
            architecture: arch,
            bitness: "64",
            ua_full_version: full_version,
            mobile: is_mobile,
        })
    } else {
        None
    };

    let screen = emulation.screen.map(|[w, h]| JsScreen {
        width: w,
        height: h,
        avail_width: w,
        avail_height: if is_mobile { h } else { h.saturating_sub(40).max(100) },
        color_depth: 24,
        pixel_ratio: emulation.scale.unwrap_or(1.0),
    });

    let seed = emulation.noise_seed.unwrap_or(1);
    let cfg = JsConfig {
        user_agent,
        app_version,
        platform,
        vendor,
        product_sub,
        locale: emulation.locale.as_deref(),
        languages: build_languages(emulation),
        timezone: emulation.timezone.as_deref(),
        hardware_concurrency: emulation.logical_cores(),
        device_memory,
        remove_device_memory,
        max_touch_points: if emulation.touch || is_mobile { 5 } else { 0 },
        oscpu,
        has_window_chrome: is_chromium_runtime,
        ua_data,
        screen,
        gpu_vendor: emulation.gpu_vendor.as_deref(),
        gpu_renderer: emulation.gpu_renderer.as_deref(),
        disable_webgpu: emulation.disable_webgpu,
        canvas_noise: emulation.canvas_noise,
        audio_noise: emulation.audio_noise,
        seed_hi: (seed >> 32) as u32,
        seed_lo: seed as u32,
        webrtc_mode: emulation.webrtc_mode.as_deref(),
    };
    let json = serde_json::to_string(&cfg).expect("serialize fingerprint config");
    format!("{}({json});", include_str!("../assets/fingerprint.js").trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_script_guards_location_in_workers() {
        let script = generate_fingerprint_script(&Emulation::default());
        assert!(script.contains("globalThis.WorkerGlobalScope"));
        assert!(script.contains("const isDiag = !isWorker && Boolean("));
        assert!(script.contains("globalThis.location.pathname === '/diagnostics.html'"));
        assert!(script.contains("typeof globalThis.origin === 'string'"));
    }
}
