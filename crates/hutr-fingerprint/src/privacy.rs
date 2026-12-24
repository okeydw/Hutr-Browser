use crate::headers_rules::generate_header_rules;
use crate::js_generator::generate_fingerprint_script;
use anyhow::Result;
use hutr_core::{
    constants::{CLICK_IDS, PROTECTED_KEYS, TRACKERS, UTM_KEYS},
    model::{Emulation, Privacy, ProfileSettings, Referer},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
struct ExpandedRules {
    domains: Vec<String>,
    regexes: Vec<String>,
    keywords: Vec<String>,
}

fn expand_rules(
    entries: &[String],
    geo_rules: &BTreeMap<String, Vec<String>>,
    rule_categories: &BTreeMap<String, Vec<String>>,
) -> ExpandedRules {
    let mut out = ExpandedRules::default();
    for entry in entries {
        if entry.starts_with("geosite:") || entry.starts_with("ext:") {
            if let Some(items) = geo_rules
                .get(entry)
                .or_else(|| rule_categories.get(entry))
            {
                out.domains
                    .extend(items.iter().map(|d| d.to_ascii_lowercase()));
            }
        } else if let Some(d) = entry
            .strip_prefix("domain:")
            .or_else(|| entry.strip_prefix("full:"))
        {
            out.domains.push(d.to_ascii_lowercase());
        } else if let Some(r) = entry.strip_prefix("regexp:") {
            out.regexes.push(r.to_owned());
        } else if let Some(k) = entry.strip_prefix("keyword:") {
            out.keywords.push(k.to_ascii_lowercase());
        } else if !entry.is_empty() {
            out.domains.push(entry.to_ascii_lowercase());
        }
    }
    out.domains.sort_unstable();
    out.domains.dedup();
    out.regexes.sort_unstable();
    out.regexes.dedup();
    out.keywords.sort_unstable();
    out.keywords.dedup();
    out
}

fn push_allow_rules(entries: &mut Vec<Value>, expanded: &ExpandedRules, resource_types: Option<&Value>) {
    for pattern in &expanded.regexes {
        let mut cond = json!({"regexFilter": pattern});
        if let Some(types) = resource_types {
            cond["resourceTypes"] = types.clone();
        }
        entries.push(json!({
            "id": entries.len() + 1,
            "priority": 2,
            "action": {"type": "allow"},
            "condition": cond
        }));
    }
    for kw in &expanded.keywords {
        let mut cond = json!({"urlFilter": kw});
        if let Some(types) = resource_types {
            cond["resourceTypes"] = types.clone();
        }
        entries.push(json!({
            "id": entries.len() + 1,
            "priority": 2,
            "action": {"type": "allow"},
            "condition": cond
        }));
    }
}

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
    let empty_map = BTreeMap::new();
    let geo_rules = settings
        .privacy
        .as_ref()
        .map_or(&empty_map, |p| &p.geo_rules);
    let rule_categories = settings
        .privacy
        .as_ref()
        .map_or(&empty_map, |p| &p.rule_categories);
    let types_json = json!(blocked);
    let inc = expand_rules(&settings.blocked_resource_domains, geo_rules, rule_categories);
    let exc = expand_rules(&settings.blocked_resource_exceptions, geo_rules, rule_categories);
    let mut entries = Vec::new();
    if settings.blocked_resource_domains.is_empty() {
        let mut condition = json!({"regexFilter": "^https?://", "resourceTypes": blocked});
        exceptions(&mut condition, &exc.domains);
        entries.push(json!({
            "id": entries.len() + 1,
            "priority": 1,
            "action": {"type": "block"},
            "condition": condition
        }));
    } else {
        if !inc.domains.is_empty() {
            let mut condition = json!({
                "initiatorDomains": inc.domains,
                "resourceTypes": blocked
            });
            exceptions(&mut condition, &exc.domains);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "action": {"type": "block"},
                "condition": condition
            }));
        }
        for pattern in &inc.regexes {
            let mut condition = json!({
                "regexFilter": pattern,
                "resourceTypes": blocked
            });
            exceptions(&mut condition, &exc.domains);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "action": {"type": "block"},
                "condition": condition
            }));
        }
        for kw in &inc.keywords {
            let mut condition = json!({
                "urlFilter": kw,
                "resourceTypes": blocked
            });
            exceptions(&mut condition, &exc.domains);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "action": {"type": "block"},
                "condition": condition
            }));
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    push_allow_rules(&mut entries, &exc, Some(&types_json));
    Ok(Some(rules(root, "Content", entries)?))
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
        let ref_exc = expand_rules(
            &privacy.referer_exceptions,
            &privacy.geo_rules,
            &privacy.rule_categories,
        );
        let mut condition = json!({"regexFilter": "^https?://"});
        if privacy.referer == Referer::ThirdParty {
            condition["domainType"] = json!("thirdParty");
        }
        exceptions(&mut condition, &ref_exc.domains);
        let mut entries = vec![json!({
            "id": 1,
            "priority": 1,
            "condition": condition,
            "action": {"type": "modifyHeaders", "requestHeaders": [{"header": "referer", "operation": "remove"}]}
        })];
        push_allow_rules(&mut entries, &ref_exc, None);
        if privacy.referer_exceptions.is_empty() {
            entries.push(json!({
                "id": entries.len() + 1,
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
        let utm_exc = expand_rules(&privacy.utm_exceptions, &privacy.geo_rules, categories);
        let keys = link_keys(privacy);
        let mut entries = Vec::new();
        for key in &keys {
            let mut condition = json!({
                "regexFilter": format!("^[^?#]+[?]([^#]*&)?{key}(=|&|#|$)"),
                "isUrlFilterCaseSensitive": true,
                "requestMethods": ["get"],
                "resourceTypes": ["main_frame"]
            });
            exceptions(&mut condition, &utm_exc.domains);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "condition": condition,
                "action": {"type": "redirect", "redirect": {"transform": {"queryTransform": {"removeParams": keys}}}}
            }));
        }
        let main_frame = json!(["main_frame"]);
        push_allow_rules(&mut entries, &utm_exc, Some(&main_frame));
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
            "exceptions": utm_exc.domains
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
        let tracker_inc = expand_rules(&privacy.tracker_domains, &privacy.geo_rules, categories);
        let tracker_exc = expand_rules(&privacy.tracker_exceptions, &privacy.geo_rules, categories);
        let mut domains: Vec<_> = TRACKERS
            .iter()
            .map(|name| (*name).to_string())
            .chain(tracker_inc.domains.iter().cloned())
            .collect();
        domains.extend(
            categories
                .iter()
                .filter(|(id, _)| !id.starts_with("url:"))
                .flat_map(|(_, items)| items.iter().cloned()),
        );
        domains.sort_unstable();
        domains.dedup();
        let resource_types = json!(["script", "image", "xmlhttprequest", "ping", "sub_frame"]);
        let mut entries = Vec::new();
        let mut condition = json!({
            "requestDomains": domains,
            "domainType": "thirdParty",
            "resourceTypes": resource_types
        });
        exceptions(&mut condition, &tracker_exc.domains);
        entries.push(json!({
            "id": entries.len() + 1,
            "priority": 1,
            "condition": condition,
            "action": {"type": "block"}
        }));
        for pattern in &tracker_inc.regexes {
            let mut cond = json!({
                "regexFilter": pattern,
                "domainType": "thirdParty",
                "resourceTypes": resource_types
            });
            exceptions(&mut cond, &tracker_exc.domains);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "condition": cond,
                "action": {"type": "block"}
            }));
        }
        for kw in &tracker_inc.keywords {
            let mut cond = json!({
                "urlFilter": kw,
                "domainType": "thirdParty",
                "resourceTypes": resource_types
            });
            exceptions(&mut cond, &tracker_exc.domains);
            entries.push(json!({
                "id": entries.len() + 1,
                "priority": 1,
                "condition": cond,
                "action": {"type": "block"}
            }));
        }
        push_allow_rules(&mut entries, &tracker_exc, Some(&resource_types));
        extensions.push(rules(root, "Trackers", entries)?);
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
