use anyhow::{Context, Result};
use hutr_core::{
    Bookmark,
    catalogs::session_clock,
    constants::{PROTECTED_KEYS, SESSION_EXTENSION_ID, SESSION_EXTENSION_KEY},
    model::{ProfileSettings, SearchEngine},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

#[derive(Default, Serialize, Deserialize)]
struct ManagedPreferences {
    #[serde(default)]
    site: std::collections::BTreeMap<String, Original>,
    downloads: Option<Original>,
    search: Option<SearchBackup>,
    referrers: Option<Original>,
}

#[derive(Serialize, Deserialize)]
struct SearchBackup {
    template: Option<Value>,
    mirrored: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct Original {
    value: Option<Value>,
}

pub fn apply(directory: &Path, settings: &ProfileSettings) -> Result<()> {
    apply_with_folders(directory, settings, None, &[])
}

pub fn apply_with_folders(
    directory: &Path,
    settings: &ProfileSettings,
    folders: Option<&Path>,
    bookmarks: &[Bookmark],
) -> Result<()> {
    let prefs_path = directory.join("Default").join("Preferences");
    if !directory.join("Local State").try_exists()? && !prefs_path.try_exists()? {
        write_json(
            &prefs_path,
            &json!({"profile": {"name": settings.name}, "extensions": {"pinned_extensions": [SESSION_EXTENSION_ID]}}),
        )?;
    }
    if !bookmarks.is_empty() {
        write_chromium_bookmarks(&directory.join("Default").join("Bookmarks"), bookmarks)?;
    }
    let state_path = directory.join("hutr-preferences.json");
    let mut state: ManagedPreferences =
        serde_json::from_value(read_json(&state_path)?.unwrap_or_else(|| json!({})))?;
    let default_search = SearchEngine::default();
    let template = if cfg!(windows) {
        None
    } else {
        settings
            .search_engine
            .as_ref()
            .unwrap_or(&default_search)
            .template()?
    };
    let strict = settings
        .privacy
        .as_ref()
        .is_some_and(|policy| policy.strict_referrer());
    let defaults = hutr_core::model::Privacy::default();
    let policy = settings.privacy.as_ref().unwrap_or(&defaults);
    if !policy.has_browser_preferences()
        && state.site.is_empty()
        && template.is_none()
        && !strict
        && state.search.is_none()
        && state.referrers.is_none()
        && folders.is_none()
        && state.downloads.is_none()
        && bookmarks.is_empty()
    {
        return Ok(());
    }

    let mut prefs = read_json(&prefs_path)?.unwrap_or_else(|| json!({}));
    let prefs = prefs
        .as_object_mut()
        .context("Некорректные настройки Chromium")?;
    let mut save_backup = false;
    let mut update_state = false;
    let language = (!policy.preferred_language.is_empty()).then(|| json!(policy.preferred_language));
    let mut released = Vec::new();
    for (path, next) in [
        ("profile.name", policy.hide_profile_name.then(|| json!("Hutr"))),
        ("enable_do_not_track", policy.do_not_track.then(|| json!(true))),
        (
            "profile.cookie_controls_mode",
            policy.block_third_party_cookies.then(|| json!(1)),
        ),
        (
            "profile.default_content_setting_values.geolocation",
            policy.block_location.then(|| json!(2)),
        ),
        (
            "profile.default_content_setting_values.media_stream_camera",
            policy.block_camera.then(|| json!(2)),
        ),
        (
            "profile.default_content_setting_values.media_stream_mic",
            policy.block_microphone.then(|| json!(2)),
        ),
        ("intl.selected_languages", language.clone()),
        ("intl.accept_languages", language),
        (
            "bookmark_bar.show_on_all_tabs",
            (!bookmarks.is_empty()).then(|| json!(true)),
        ),
    ] {
        if next.is_none() && !state.site.contains_key(path) {
            continue;
        }
        let mut object = &mut *prefs;
        let mut parts = path.split('.');
        let key = parts.next_back().unwrap();
        for part in parts {
            object = object
                .entry(part)
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .with_context(|| format!("Некорректная настройка Chromium · {part}"))?;
        }
        if let Some(value) = next {
            if !state.site.contains_key(path) {
                state.site.insert(
                    path.into(),
                    Original {
                        value: object.get(key).cloned(),
                    },
                );
                save_backup = true;
            }
            object.insert(key.into(), value);
        } else if let Some(original) = state.site.get(path) {
            restore(object, key, &original.value);
            released.push(path);
            update_state = true;
        }
    }
    if folders.is_some() || state.downloads.is_some() {
        let download = prefs
            .entry("download")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .context("Некорректные настройки загрузок")?;
        if let Some(root) = folders {
            if state.downloads.is_none() {
                state.downloads = Some(Original {
                    value: download.get("default_directory").cloned(),
                });
                save_backup = true;
            }
            download.insert("default_directory".into(), json!(root.join("Downloads")));
        } else if let Some(prior) = &state.downloads {
            restore(download, "default_directory", &prior.value);
            update_state = true;
        }
    }

    if let Some((name, url)) = template {
        let provider = prefs
            .entry("default_search_provider_data")
            .or_insert_with(|| json!({}));
        let provider = provider
            .as_object_mut()
            .context("Некорректная настройка поисковика Chromium")?;
        if state.search.is_none() {
            state.search = Some(SearchBackup {
                template: provider.get("template_url_data").cloned(),
                mirrored: provider.get("mirrored_template_url_data").cloned(),
            });
            save_backup = true;
        }
        let current = provider.get("template_url_data");
        if !current.is_some_and(|current| {
            current["url"].as_str() == Some(url.as_str())
                && current["short_name"].as_str() == Some(name)
        }) {
            let defaults = json!({
                "short_name": name,
                "keyword": "hutr-search",
                "url": url,
                "prepopulate_id": 0,
                "synced_guid": uuid::Uuid::new_v4().to_string(),
                "safe_for_autoreplace": false,
                "is_active": 1,
            });
            provider.insert("template_url_data".into(), defaults.clone());
            provider.insert("mirrored_template_url_data".into(), defaults);
        }
    } else if let Some(prior) = &state.search {
        if let Some(provider) = prefs
            .get_mut("default_search_provider_data")
            .and_then(Value::as_object_mut)
        {
            if provider
                .get("template_url_data")
                .is_some_and(|value| value["keyword"].as_str() == Some("hutr-search"))
            {
                restore(provider, "template_url_data", &prior.template);
                restore(provider, "mirrored_template_url_data", &prior.mirrored);
            }
        }
        update_state = true;
    }

    if strict {
        if state.referrers.is_none() {
            state.referrers = Some(Original {
                value: prefs.get("enable_referrers").cloned(),
            });
            save_backup = true;
        }
        prefs.insert("enable_referrers".into(), json!(false));
    } else if let Some(prior) = &state.referrers {
        restore(prefs, "enable_referrers", &prior.value);
        update_state = true;
    }

    if save_backup {
        write_json(&state_path, &state)?;
    }
    write_json(&prefs_path, prefs)?;
    if update_state {
        for path in released {
            state.site.remove(path);
        }
        if folders.is_none() {
            state.downloads = None;
        }
        if settings
            .search_engine
            .as_ref()
            .is_some_and(|search| matches!(search, SearchEngine::Chromium))
        {
            state.search = None;
        }
        if !strict {
            state.referrers = None;
        }
        write_json(&state_path, &state)?;
    }

    Ok(())
}

fn write_chromium_bookmarks(path: &Path, bookmarks: &[Bookmark]) -> Result<()> {
    let children: Vec<Value> = bookmarks
        .iter()
        .enumerate()
        .map(|(idx, b)| {
            json!({
                "id": (idx + 2).to_string(),
                "name": b.title,
                "type": "url",
                "url": b.url
            })
        })
        .collect();
    let doc = json!({
        "version": 1,
        "roots": {
            "bookmark_bar": {
                "children": children,
                "id": "1",
                "name": "Bookmarks bar",
                "type": "folder"
            },
            "other": {"children": [], "id": "2000", "name": "Other bookmarks", "type": "folder"},
            "synced": {"children": [], "id": "3000", "name": "Mobile bookmarks", "type": "folder"}
        }
    });
    write_json(path, &doc)
}

fn restore(prefs: &mut Map<String, Value>, key: &str, prior: &Option<Value>) {
    if let Some(value) = prior {
        prefs.insert(key.into(), value.clone());
    } else {
        prefs.remove(key);
    }
}

fn read_json(path: &Path) -> Result<Option<Value>> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map(Some)
            .with_context(|| format!("Не удалось прочитать {}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Не удалось открыть {}", path.display())),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path.parent().context("Отсутствует каталог настроек")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(temp.as_file_mut(), value)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .with_context(|| format!("Не удалось записать {}", path.display()))?;
    Ok(())
}

pub fn search_extension(
    directory: &Path,
    settings: &ProfileSettings,
    bookmarks: &[Bookmark],
) -> Result<std::path::PathBuf> {
    let default_search = SearchEngine::default();
    let path = directory.join("hutr-extensions").join("SearchProvider");
    let profile = settings.session_label();
    let provider = settings
        .search_engine
        .as_ref()
        .unwrap_or(&default_search)
        .template()?;
    let mut manifest = json!({
        "manifest_version": 3,
        "name": "Hutr",
        "version": "2.6",
        "key": SESSION_EXTENSION_KEY,
        "icons": {"16": "hutr-16.png", "32": "hutr-32.png", "48": "hutr-48.png", "128": "hutr-128.png"},
        "permissions": ["search"],
        "optional_permissions": ["tabGroups"],
        "action": {"default_title": profile, "default_icon": {"16": "hutr-16.png", "32": "hutr-32.png"}, "default_popup": "popup.html"},
        "background": {"service_worker": "badge.js"}
    });
    if path.join("keeper.json").is_file() {
        manifest["permissions"] = json!(["search", "activeTab", "scripting"]);
        manifest["host_permissions"] = json!(["http://127.0.0.1/*"]);
    }
    if let Some((name, template)) = &provider {
        let mut icon = url::Url::parse(&template.replace("{searchTerms}", "hutr-query"))?;
        icon.set_path("/favicon.ico");
        icon.set_query(None);
        icon.set_fragment(None);
        manifest["chrome_settings_overrides"] = json!({
            "search_provider": {
                "name": name,
                "keyword": "hutr-search",
                "search_url": template,
                "favicon_url": icon.as_str(),
                "encoding": "UTF-8",
                "is_default": true
            }
        });
    }
    let policy = settings.privacy.clone().unwrap_or_default();
    let mut config = json!({
        "profile": profile,
        "emulation": settings.emulation,
        "links": {
            "keys": crate::privacy::link_keys(&policy),
            "protected": PROTECTED_KEYS,
            "exceptions": policy.utm_exceptions.iter().map(|s| s.to_ascii_lowercase()).collect::<Vec<_>>()
        },
        "provider": provider.as_ref().map(|(name, _)| *name).unwrap_or("Chromium"),
        "bookmarks": bookmarks,
        "template": provider.as_ref().map(|(_, template)| template)
    });
    config["clock"] = session_clock(settings.emulation.as_ref());
    config["virtualMedia"] = json!(settings.virtual_media);
    config["privacySummary"] = json!({
        "blockTrackers": policy.block_trackers,
        "cleanUtm": policy.clean_utm,
        "cleanClickIds": policy.clean_click_ids,
        "blockThirdPartyCookies": policy.block_third_party_cookies,
        "doNotTrack": policy.do_not_track,
        "blockLocation": policy.block_location,
        "blockCamera": policy.block_camera,
        "blockMicrophone": policy.block_microphone,
        "referer": policy.referer,
    });
    write_json(&path.join("profile.json"), &config)?;
    for (name, bytes) in [
        ("hutr-16.png", include_bytes!(concat!(env!("OUT_DIR"), "/hutr-16.png")).as_slice()),
        ("hutr-32.png", include_bytes!(concat!(env!("OUT_DIR"), "/hutr-32.png")).as_slice()),
        ("hutr-48.png", include_bytes!(concat!(env!("OUT_DIR"), "/hutr-48.png")).as_slice()),
        ("hutr-128.png", include_bytes!(concat!(env!("OUT_DIR"), "/hutr-128.png")).as_slice()),
        ("hutr.svg", include_bytes!("../assets/session/hutr.svg").as_slice()),
        ("start.html", include_bytes!("../assets/session/start.html").as_slice()),
        ("media.html", include_bytes!("../assets/session/media.html").as_slice()),
        ("sources.js", include_bytes!("../assets/session/sources.js").as_slice()),
        ("video-source.js", include_bytes!("../assets/session/video-source.js").as_slice()),
        ("device-output.js", include_bytes!("../assets/session/device-output.js").as_slice()),
        ("microphone-worklet.js", include_bytes!("../assets/session/microphone-worklet.js").as_slice()),
        ("output.html", include_bytes!("../assets/session/output.html").as_slice()),
        ("media.js", include_bytes!("../assets/session/media.js").as_slice()),
        ("media-timeline.js", include_bytes!("../assets/session/media-timeline.js").as_slice()),
        ("playback-monitor.js", include_bytes!("../assets/session/playback-monitor.js").as_slice()),
        ("waveform.js", include_bytes!("../assets/session/waveform.js").as_slice()),
        ("popup.html", include_bytes!("../assets/session/popup.html").as_slice()),
        ("keeper.js", include_bytes!("../assets/session/keeper.js").as_slice()),
        ("keeper-worker.js", include_bytes!("../assets/session/keeper-worker.js").as_slice()),
        ("diagnostics.html", include_bytes!("../assets/session/diagnostics.html").as_slice()),
        ("diagnostics.css", include_bytes!("../assets/session/diagnostics.css").as_slice()),
        ("clean-links.js", include_bytes!("../assets/clean-links.js").as_slice()),
        ("diagnostics.js", include_bytes!("../assets/session/diagnostics.js").as_slice()),
        ("session.css", include_bytes!("../assets/session/session.css").as_slice()),
        ("manrope-latin.woff2", include_bytes!("../assets/session/manrope-latin.woff2").as_slice()),
        ("manrope-cyrillic.woff2", include_bytes!("../assets/session/manrope-cyrillic.woff2").as_slice()),
        ("player.js", include_bytes!("../assets/session/player.js").as_slice()),
        ("library.js", include_bytes!("../assets/session/library.js").as_slice()),
        ("library.css", include_bytes!("../assets/session/library.css").as_slice()),
        ("session.js", include_bytes!("../assets/session/session.js").as_slice()),
        ("badge.js", include_bytes!("../assets/session/badge.js").as_slice()),
    ] {
        fs::write(path.join(name), bytes)?;
    }
    write_json(&path.join("manifest.json"), &manifest)?;
    Ok(path)
}

#[cfg(test)]
#[path = "../../../tests/unit/chromium_prefs.rs"]
mod tests;
