use crate::headers_rules::generate_header_rules;
use crate::js_generator::generate_fingerprint_script;
use anyhow::Result;
use hutr_core::{
    constants::{CLICK_IDS, PROTECTED_KEYS, TRACKERS, UTM_KEYS},
    model::{Emulation, Privacy, ProfileSettings, Referer},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn link_keys(privacy: &Privacy) -> Vec<String> {
    let categories = &privacy.rule_categories;
    if !(privacy.clean_utm
        || privacy.clean_click_ids
        || categories.keys().any(|id| id.starts_with("url:")))
    {
        return Vec::new();
    }
    let mut keys = privacy.tracking_keys.clone();
    keys.extend(
        categories
            .iter()
            .filter(|(id, _)| id.starts_with("url:"))
            .flat_map(|(_, items)| items.iter().cloned()),
    );
    if privacy.clean_utm {
        keys.extend(UTM_KEYS.iter().map(|name| (*name).to_string()));
    }
    if privacy.clean_click_ids {
        keys.extend(CLICK_IDS.iter().map(|name| (*name).to_string()));
    }
    keys.sort_unstable();
    keys.dedup();
    keys
}

pub fn content_rules(root: &Path, settings: &ProfileSettings) -> Result<Option<PathBuf>> {
    let Some(blocked) = settings
        .blocked_resources
        .as_ref()
        .filter(|items| !items.is_empty())
    else {
        return Ok(None);
    };
    let entry = json!({
        "id": 1,
        "priority": 1,
        "action": {"type": "block"},
        "condition": {"regexFilter": "^https?://", "resourceTypes": blocked}
    });
    Ok(Some(rules(root, "Content", vec![entry])?))
}

pub fn emulation_script(emulation: &Emulation) -> String {
    generate_fingerprint_script(emulation)
}

pub fn create_extensions(
    root: &Path,
    privacy: &Privacy,
    emulation: Option<&Emulation>,
    engine_version: Option<&str>,
    include_js_content_script: bool,
) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(root)?;
    let mut extensions = Vec::new();

    if let Some(emulation) = emulation {
        if emulation.needs_js_override() || emulation.user_agent.is_some() {
            let header_entries = generate_header_rules(emulation, engine_version);
            extensions.push(rules(root, "Headers", header_entries)?);
        }
        if include_js_content_script && emulation.needs_js_override() {
            let path = root.join("Emulation");
            fs::create_dir_all(&path)?;
            fs::write(
                path.join("fingerprint.js"),
                crate::js_generator::generate_fingerprint_script_with_version(
                    emulation,
                    engine_version,
                ),
            )?;
            let manifest = json!({
                "manifest_version": 3,
                "version": "2.0",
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
    }

    if privacy.referer != Referer::Default && !privacy.strict_referrer() {
        let mut condition = json!({"regexFilter": "^https?://"});
        if privacy.referer == Referer::ThirdParty {
            condition["domainType"] = json!("thirdParty");
        }
        exceptions(&mut condition, &privacy.referer_exceptions);
        let mut entries = vec![json!({
            "id": 1,
            "priority": 1,
            "condition": condition,
            "action": {"type": "modifyHeaders", "requestHeaders": [{"header": "referer", "operation": "remove"}]}
        })];
        if privacy.referer_exceptions.is_empty() {
            entries.push(json!({
                "id": 2,
                "priority": 1,
                "condition": {"regexFilter": "^https?://", "resourceTypes": ["main_frame", "sub_frame"]},
                "action": {"type": "modifyHeaders", "responseHeaders": [{"header": "referrer-policy", "operation": "set", "value": "same-origin"}]}
            }));
        }
        extensions.push(rules(root, "Referer", entries)?);
    }
    let categories = &privacy.rule_categories;
    if privacy.clean_utm
        || privacy.clean_click_ids
        || categories.keys().any(|key| key.starts_with("url:"))
    {
        let keys = link_keys(privacy);
        let mut entries = Vec::new();
        for key in &keys {
            let mut condition = json!({
                "regexFilter": format!("^[^?#]+[?]([^#]*&)?{key}(=|&|#|$)"),
                "isUrlFilterCaseSensitive": true,
                "requestMethods": ["get"],
                "resourceTypes": ["main_frame"]
            });
            exceptions(&mut condition, &privacy.utm_exceptions);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "condition": condition,
                "action": {"type": "redirect", "redirect": {"transform": {"queryTransform": {"removeParams": keys}}}}
            }));
        }
        for key in PROTECTED_KEYS {
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 2,
                "condition": {
                    "resourceTypes": ["main_frame"],
                    "requestMethods": ["get"],
                    "regexFilter": format!("^[^?#]+[?]([^#]*&)?{key}(=|&|#|$)")
                },
                "action": {"type": "allow"}
            }));
        }
        let path = root.join("UTM");
        fs::create_dir_all(&path)?;
        let options = json!({
            "keys": keys,
            "protected": PROTECTED_KEYS,
            "exceptions": privacy.utm_exceptions.iter().map(|value| value.to_ascii_lowercase()).collect::<Vec<_>>()
        });
        fs::write(
            path.join("clean-links.js"),
            format!(
                "const options = {};\n{}",
                options,
                include_str!("../assets/clean-links.js")
            ),
        )?;
        let mut manifest = rules_manifest("UTM");
        manifest["content_scripts"] = json!([{
            "matches": ["http://*/*", "https://*/*"],
            "js": ["clean-links.js"],
            "run_at": "document_start"
        }]);
        write_json(&path.join("manifest.json"), &manifest)?;
        write_json(&path.join("rules.json"), &json!(entries))?;
        extensions.push(path);
    }
    if privacy.block_trackers {
        let mut domains: Vec<_> = TRACKERS
            .iter()
            .map(|name| (*name).to_string())
            .chain(privacy.tracker_domains.iter().cloned())
            .collect();
        domains.extend(
            categories
                .iter()
                .filter(|(id, _)| !id.starts_with("url:"))
                .flat_map(|(_, items)| items.iter().cloned()),
        );
        domains.sort_unstable();
        domains.dedup();
        let mut condition = json!({
            "requestDomains": domains,
            "domainType": "thirdParty",
            "resourceTypes": ["script", "image", "xmlhttprequest", "ping", "sub_frame"]
        });
        exceptions(&mut condition, &privacy.tracker_exceptions);
        extensions.push(rules(
            root,
            "Trackers",
            vec![json!({
                "id": 1,
                "priority": 1,
                "condition": condition,
                "action": {"type": "block"}
            })],
        )?);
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
        "manifest_version": 3,
        "version": "1.0",
        "name": format!("Hutr Browser {name}"),
        "permissions": ["declarativeNetRequest"],
        "host_permissions": ["http://*/*", "https://*/*"],
        "declarative_net_request": {"rule_resources": [{"id": "policy", "enabled": true, "path": "rules.json"}]}
    })
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}
