use hutr_core::{
    model::{BrowserOs, Emulation},
    presets::{build_user_agent, major_version},
    types::TargetBrowser,
};
use serde_json::{json, Value};

const ALL_RESOURCE_TYPES: &[&str] = &[
    "main_frame",
    "sub_frame",
    "xmlhttprequest",
    "script",
    "image",
    "stylesheet",
    "font",
    "media",
    "other",
    "ping",
    "csp_report",
    "websocket",
    "webtransport",
    "webbundle",
    "object",
];

const STRIPPED_CLIENT_HINTS: &[&str] = &[
    "Sec-CH-UA",
    "Sec-CH-UA-Mobile",
    "Sec-CH-UA-Platform",
    "Sec-CH-UA-Platform-Version",
    "Sec-CH-UA-Full-Version",
    "Sec-CH-UA-Full-Version-List",
    "Sec-CH-UA-Arch",
    "Sec-CH-UA-Bitness",
    "Sec-CH-UA-Model",
    "Sec-CH-UA-WoW64",
];

pub fn generate_header_rules(emulation: &Emulation, engine_version: Option<&str>) -> Vec<Value> {
    let browser = emulation.effective_browser();
    let os = emulation.operating_system.unwrap_or(BrowserOs::Windows);
    let major = major_version(engine_version);
    let full_version = engine_version
        .filter(|s| s.contains('.'))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{major}.0.0.0"));
    let mut ops = Vec::new();
    let ua = emulation
        .user_agent
        .clone()
        .unwrap_or_else(|| build_user_agent(browser, os, engine_version));
    ops.push(json!({"header": "User-Agent", "operation": "set", "value": ua}));
    if let Some(lang) = emulation.language.as_deref().filter(|s| !s.is_empty()) {
        ops.push(json!({"header": "Accept-Language", "operation": "set", "value": lang}));
    }
    if os == BrowserOs::Ios || browser != TargetBrowser::Chrome {
        ops.push(json!({"header": "X-Client-Data", "operation": "remove"}));
    }
    if os == BrowserOs::Ios {
        for header in STRIPPED_CLIENT_HINTS {
            ops.push(json!({"header": header, "operation": "remove"}));
        }
    } else {
        match browser {
            TargetBrowser::Chrome | TargetBrowser::Edge => {
                let brand = match browser {
                    TargetBrowser::Edge => "Microsoft Edge",
                    _ => "Google Chrome",
                };
                let sec_ch_ua = format!(
                    "\"Chromium\";v=\"{major}\", \"Not:A-Brand\";v=\"24\", \"{brand}\";v=\"{major}\""
                );
                let sec_ch_ua_full = format!(
                    "\"Chromium\";v=\"{full_version}\", \"Not:A-Brand\";v=\"24.0.0.0\", \"{brand}\";v=\"{full_version}\""
                );
                let platform = match os {
                    BrowserOs::Windows => "\"Windows\"",
                    BrowserOs::Macos => "\"macOS\"",
                    BrowserOs::Linux => "\"Linux\"",
                    BrowserOs::Android => "\"Android\"",
                    BrowserOs::Ios => "\"iOS\"",
                };
                let is_mobile = emulation.mobile || os.is_mobile();
                ops.push(json!({"header": "Sec-CH-UA", "operation": "set", "value": sec_ch_ua}));
                ops.push(json!({"header": "Sec-CH-UA-Mobile", "operation": "set", "value": if is_mobile { "?1" } else { "?0" }}));
                ops.push(json!({"header": "Sec-CH-UA-Platform", "operation": "set", "value": platform}));
                ops.push(json!({"header": "Sec-CH-UA-Full-Version-List", "operation": "set", "value": sec_ch_ua_full}));
            }
            TargetBrowser::Safari | TargetBrowser::Firefox => {
                for header in STRIPPED_CLIENT_HINTS {
                    ops.push(json!({"header": header, "operation": "remove"}));
                }
            }
        }
    }
    vec![json!({
        "id": 1,
        "priority": 1,
        "action": {
            "type": "modifyHeaders",
            "requestHeaders": ops
        },
        "condition": {
            "resourceTypes": ALL_RESOURCE_TYPES
        }
    })]
}
