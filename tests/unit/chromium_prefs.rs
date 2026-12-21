use super::*;
#[cfg(not(windows))]
use hutr_core::model::{Privacy, Referer};

#[test]
fn site_preferences_are_reversible_and_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Default/Preferences");
    let before = json!({"profile":{"name":"Personal","cookie_controls_mode":2,"default_content_setting_values":{"notifications":2,"media_stream_camera":3}},"intl":{"accept_languages":"fr"},"enable_do_not_track":false});
    write_json(&file, &before)?;
    let mut settings = ProfileSettings {
        name: "Personal".into(),
        search_engine: Some(SearchEngine::Chromium),
        privacy: Some(serde_json::from_value(json!({"hideProfileName":true,"blockLocation":true,
            "blockCamera":true,"blockMicrophone":true,"blockThirdPartyCookies":true,
            "doNotTrack":true,"preferredLanguage":"de"}))?),
        ..Default::default()
    };
    apply(dir.path(), &settings)?;
    apply(dir.path(), &settings)?;
    let prefs = read_json(&file)?.unwrap();
    assert_eq!(prefs["profile"]["name"], "Hutr");
    assert_eq!(prefs["profile"]["cookie_controls_mode"], 1);
    assert_eq!(prefs["enable_do_not_track"], true);
    assert_eq!(prefs["intl"]["selected_languages"], "de");
    let ext = search_extension(dir.path(), &settings, &[])?;
    for path in ["profile.json", "manifest.json"] {
        assert!(!fs::read_to_string(ext.join(path))?.contains("Personal"));
    }
    settings.privacy = None;
    apply(dir.path(), &settings)?;
    assert_eq!(read_json(&file)?.unwrap(), before);
    Ok(())
}

#[test]
fn session_extension_bundles_local_diagnostics() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = search_extension(directory.path(), &ProfileSettings::default(), &[])?;
    let manifest = read_json(&path.join("manifest.json"))?.unwrap();
    assert!(manifest.get("chrome_url_overrides").is_none());
    for name in manifest["icons"].as_object().unwrap().values(){
        assert!(fs::read(path.join(name.as_str().unwrap()))?.starts_with(b"\x89PNG"));
    }
    assert_eq!(manifest["permissions"], json!(["search"]));
    assert!(manifest.get("host_permissions").is_none());
    for entry in ["start.html", "popup.html"] {
        let page = fs::read_to_string(path.join(entry))?;
        assert!(page.contains(r#"href="diagnostics.html""#));
    }
    let page = fs::read_to_string(path.join("diagnostics.html"))?;
    for asset in ["hutr.svg", "session.css", "diagnostics.css", "diagnostics.js"] {
        assert!(page.contains(asset));
        assert!(fs::metadata(path.join(asset))?.len() > 0);
    }
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn search_and_referrer_round_trip_retain_existing_preferences() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let prefs = directory.path().join("Default/Preferences");
    let original = json!({
        "browser":{"show_home_button":true},
        "enable_referrers":true,
        "default_search_provider_data":{"template_url_data":{"keyword":"previous"}}
    });
    write_json(&prefs, &original)?;

    let settings = ProfileSettings {
        search_engine: Some(SearchEngine::Custom { name: "Index".into(), url: "https://example.org/search?q={!query}&source=web".into() }),
        privacy: Some(Privacy { referer: Referer::All, ..Privacy::default() }),
        ..ProfileSettings::default()
    };
    apply(directory.path(), &settings)?;
    let applied = read_json(&prefs)?.unwrap();
    assert_eq!(applied["enable_referrers"], false);
    assert_eq!(applied["default_search_provider_data"]["template_url_data"]["url"], "https://example.org/search?q={searchTerms}&source=web");
    assert_eq!(applied["browser"], original["browser"]);
    apply(directory.path(), &settings)?;
    assert_eq!(read_json(&prefs)?, Some(applied));

    apply(directory.path(), &ProfileSettings {
        search_engine: Some(SearchEngine::Chromium),
        ..ProfileSettings::default()
    })?;
    assert_eq!(read_json(&prefs)?, Some(original));
    Ok(())
}

#[test]
fn custom_search_rejects_search_terms_in_host_or_fragment() {
    for url in ["https://{!query}.example.org/", "https://example.org/#q={!query}", "javascript:{!query}", "https://example.org/?q={!query}&q={!query}"] {
        assert!(SearchEngine::Custom { name: "Index".into(), url: url.into() }.template().is_err());
    }
}
