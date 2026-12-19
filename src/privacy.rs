use crate::model::{Phase, Privacy, Referer, UserScript};
use anyhow::Result;
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}};

const UTM_KEYS: &[&str] = &[
    "utm_source", "utm_medium", "utm_campaign", "utm_content", "utm_term", "utm_id",
    "utm_source_platform", "utm_creative_format", "utm_marketing_tactic",
];
const CLICK_IDS: &[&str] = &["dclid", "fbclid", "gbraid", "gclid", "msclkid", "srsltid", "ttclid", "wbraid", "yclid", "_gl"];
pub(crate) const PROTECTED_KEYS: &[&str] = &["x-amz-signature", "x-goog-signature", "signature", "sig", "oauth_token", "state", "code"];
pub(crate) const TRACKERS: &[&str] = &["doubleclick.net", "google-analytics.com", "hotjar.com", "segment.io", "amplitude.com"];

pub(crate) const CATEGORIES: &[(&str, &str, &[&str])] = &[
    ("tracker:analytics", "Веб-аналитика", &["mc.yandex.ru", "mc.yandex.com", "stats.wp.com", "static.cloudflareinsights.com"]),
    ("tracker:ads", "Рекламные сети", &["googlesyndication.com", "adservice.google.com", "adnxs.com", "criteo.com", "criteo.net"]),
    ("tracker:replay", "Запись посещений", &["clarity.ms", "fullstory.com", "mouseflow.com", "smartlook.com"]),
    ("tracker:events", "События приложений", &["api.mixpanel.com", "api-js.mixpanel.com", "cdn.segment.com", "api.segment.io"]),
    ("tracker:pixels", "Пиксели соцсетей", &["analytics.tiktok.com", "snap.licdn.com", "analytics.twitter.com", "ct.pinterest.com"]),
    ("url:mail", "Почтовые рассылки", &["mc_cid", "mc_eid", "mkt_tok", "vero_id", "vero_conv"]),
    ("url:google", "Кампании Google", &["gad_source", "gad_campaignid", "gclsrc", "gclaw", "gcldc"]),
    ("url:social", "Переходы из соцсетей", &["igshid", "twclid", "li_fat_id", "epik", "s_cid"]),
    ("url:hubspot", "Кампании HubSpot", &["_hsenc", "_hsmi", "__hstc", "__hssc", "__hsfp"]),
    ("url:matomo", "Кампании Matomo", &["pk_campaign", "pk_kwd", "mtm_campaign", "mtm_source", "mtm_medium", "mtm_keyword"]),
];

pub(crate) fn link_keys(privacy:&Privacy) -> Vec<String> {
    let categories=&privacy.rule_categories;
    if !(privacy.clean_utm || privacy.clean_click_ids || categories.keys().any(|id| id.starts_with("url:"))) {
        return Vec::new();
    }
        let mut keys = privacy.tracking_keys.clone();
        keys.extend(categories.iter().filter(|(id,_)| id.starts_with("url:")).flat_map(|(_,items)| items.iter().cloned()));
        if privacy.clean_utm {
            keys.extend(UTM_KEYS.iter().map(|name| name.to_string()));
        }
        if privacy.clean_click_ids {
            keys.extend(CLICK_IDS.iter().map(|name| name.to_string()));
        }
        keys.sort_unstable();
        keys.dedup();
    keys
}

pub fn content_rules(root: &Path, settings: &crate::model::ProfileSettings) -> Result<Option<PathBuf>> {
    let Some(blocked) = settings.blocked_resources.as_ref().filter(|items| !items.is_empty()) else {
        return Ok(None);
    };
    let entry = json!({
        "id":1, "priority":1, "action":{"type":"block"},
        "condition":{"regexFilter":"^https?://", "resourceTypes":blocked}
    });
    Ok(Some(rules(root, "Content", vec![entry])?))
}

pub(crate) fn emulation_script(emulation: &crate::model::Emulation) -> String {
    let config = json!({
        "hardwareConcurrency": emulation.logical_cores(),
        "deviceMemory": emulation.browser_memory(),
        "gpuVendor": emulation.gpu_vendor,
        "gpuRenderer": emulation.gpu_renderer,
        "userAgent": emulation.user_agent,
        "platform": emulation.operating_system.map(|os| os.platform()).or(emulation.cpu_architecture.as_deref()),
        "colorScheme": emulation.color_scheme,
        "disableWebgpu": emulation.disable_webgpu,
        "canvasNoise": emulation.canvas_noise,
        "audioNoise": emulation.audio_noise,
        "noiseSeed": emulation.noise_seed,
        "webrtcMode": emulation.webrtc_mode,
    });
    format!("({})({config});", include_str!("../web/fingerprint.js").trim())
}

pub fn create_extensions(root: &Path, privacy: &Privacy, emulation: Option<&crate::model::Emulation>, scripts: &[UserScript]) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(root)?;
    let mut extensions = Vec::new();

    if let Some(emulation) = emulation {
        let path = root.join("Emulation");
        fs::create_dir_all(&path)?;
        fs::write(path.join("fingerprint.js"), emulation_script(emulation))?;
        let manifest = json!({
            "manifest_version": 3,
            "version": "1.0",
            "name": "Hutr Browser Emulation",
            "content_scripts": [{
                "matches": ["http://*/*", "https://*/*"],
                "js": ["fingerprint.js"],
                "run_at": "document_start",
                "all_frames": true,
                "match_origin_as_fallback": true,
                "world": "MAIN"
            }]
        });
        write_json(&path.join("manifest.json"), &manifest)?;
        extensions.push(path);
    }
    if privacy.referer != Referer::Default && !privacy.strict_referrer() {
        let mut condition = json!({"regexFilter":"^https?://"});
        if privacy.referer == Referer::ThirdParty {
            condition["domainType"] = json!("thirdParty");
        }
        exceptions(&mut condition, &privacy.referer_exceptions);
        let mut entries = vec![json!({
            "id":1,"priority":1,"condition":condition,
            "action":{"type":"modifyHeaders","requestHeaders":[{"header":"referer","operation":"remove"}]}
        })];
        if privacy.referer_exceptions.is_empty() {
            entries.push(json!({
                "id":2,"priority":1,"condition":{"regexFilter":"^https?://","resourceTypes":["main_frame","sub_frame"]},
                "action":{"type":"modifyHeaders","responseHeaders":[{"header":"referrer-policy","operation":"set","value":"same-origin"}]}
            }));
        }
        extensions.push(rules(root, "Referer", entries)?);
    }
    let categories = &privacy.rule_categories;
    if privacy.clean_utm || privacy.clean_click_ids || categories.keys().any(|key| key.starts_with("url:")) {
        let keys = link_keys(privacy);
        let mut entries = Vec::new();
        for key in &keys {
            let mut condition = json!({
                "regexFilter": format!("^[^?#]+[?]([^#]*&)?{key}(=|&|#|$)"),
                "isUrlFilterCaseSensitive":true,"requestMethods":["get"],"resourceTypes":["main_frame"]
            });
            exceptions(&mut condition, &privacy.utm_exceptions);
            entries.push(json!({"id":entries.len()+1,"priority":1,"condition":condition,"action":{"type":"redirect",
                "redirect":{"transform":{"queryTransform":{"removeParams":keys}}}}}));
        }
        for key in PROTECTED_KEYS {
            entries.push(json!({"id":entries.len()+1,"priority":2,
                "condition":{"resourceTypes":["main_frame"],"requestMethods":["get"],
                    "regexFilter":format!("^[^?#]+[?]([^#]*&)?{key}(=|&|#|$)")},
                "action":{"type":"allow"}}));
        }
        let path = root.join("UTM");
        fs::create_dir_all(&path)?;
        let options = json!({
            "keys": keys, "protected": PROTECTED_KEYS,
            "exceptions": privacy.utm_exceptions.iter().map(|value| value.to_ascii_lowercase()).collect::<Vec<_>>()
        });
        fs::write(path.join("clean-links.js"), format!(
            "const options = {};\n{}", options, include_str!("../web/clean-links.js")
        ))?;
        let mut manifest = rules_manifest("UTM");
        manifest["content_scripts"] = json!([{
            "matches":["http://*/*","https://*/*"],"js":["clean-links.js"],"run_at":"document_start"
        }]);
        write_json(&path.join("manifest.json"), &manifest)?;
        write_json(&path.join("rules.json"), &json!(entries))?;
        extensions.push(path);
    }
    if privacy.block_trackers {
        let mut domains: Vec<_> = TRACKERS.iter().map(|name| name.to_string()).chain(privacy.tracker_domains.iter().cloned()).collect();
        domains.extend(categories.iter().filter(|(id,_)| !id.starts_with("url:")).flat_map(|(_,items)| items.iter().cloned()));
        domains.sort_unstable();
        domains.dedup();
        let mut condition = json!({"requestDomains":domains,"domainType":"thirdParty",
            "resourceTypes":["script","image","xmlhttprequest","ping","sub_frame"]});
        exceptions(&mut condition, &privacy.tracker_exceptions);
        extensions.push(rules(root, "Trackers", vec![json!({
            "id":1,"priority":1,"condition":condition,"action":{"type":"block"}
        })])?);
    }
    let automatic: Vec<_> = scripts.iter().filter(|script| script.enabled && script.phase != Phase::Manual).collect();
    if !automatic.is_empty() {
        let path = root.join("Scripts");
        fs::create_dir_all(&path)?;
        let mut entries = Vec::new();
        for (index, script) in automatic.into_iter().enumerate() {
            let mut matches = Vec::new();
            for origin in &script.allowed_origins {
                let parsed = url::Url::parse(origin)?;
                if let Some(host) = parsed.host_str() {
                    matches.push(format!("{}://{host}/*", parsed.scheme()));
                }
            }
            let filename = format!("script-{index}.js");
            fs::write(path.join(&filename), guarded_script(script, &Value::Null)?)?;
            entries.push(json!({
                "matches":matches,"js":[filename],"all_frames":script.frames,"world":"ISOLATED",
                "run_at": if script.phase == Phase::DocumentStart {"document_start"} else {"document_end"}
            }));
        }
        write_json(&path.join("manifest.json"), &json!({
            "manifest_version":3,"version":"1.0","name":"Hutr Browser Scripts","content_scripts":entries
        }))?;
        extensions.push(path);
    }
    Ok(extensions)
}

fn exceptions(condition: &mut Value, domains: &[String]) {
    if !domains.is_empty() {
        condition["excludedRequestDomains"] = json!(domains);
        condition["excludedInitiatorDomains"] = json!(domains);
    }
}

fn rules(root: &Path, name: &str, entries: Vec<Value>) -> Result<PathBuf> {
    let path = root.join(name);
    fs::create_dir_all(&path)?;
    write_json(&path.join("manifest.json"), &rules_manifest(name))?;
    write_json(&path.join("rules.json"), &json!(entries))?;
    Ok(path)
}

fn rules_manifest(name: &str) -> Value {
    json!({
        "manifest_version":3,"version":"1.0","name":format!("Hutr Browser {name}"),
        "permissions":["declarativeNetRequest"],
        "host_permissions":["http://*/*","https://*/*"],
        "declarative_net_request":{"rule_resources":[{"id":"policy","enabled":true,"path":"rules.json"}]}
    })
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

pub fn guarded_script(script: &UserScript, args: &Value) -> Result<String> {
    let origins = serde_json::to_string(&script.allowed_origins)?;
    let args = serde_json::to_string(args)?;
    Ok(format!("(async () => {{ if (!{origins}.includes(location.origin)) throw new Error('Origin not authorized'); const args = {args}; return await (async () => {{\n{}\n}})(); }})()", script.source))
}
