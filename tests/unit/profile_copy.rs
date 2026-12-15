use super::*;

#[tokio::test]
async fn copies_selected_effective_settings_and_keeps_source_independent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 2)?;
    let preset = manager.save(
        "preset",
        None,
        json!({
            "name":"Test","windowSize":[1200,820],"searchEngine":{"provider":"brave"},
            "startUrls":["https://example.org"],"privacy":{"cleanUtm":true},
            "blockedResources":["image"]
        }),
    )?;
    let original = manager.save(
        "profile",
        None,
        json!({
            "name":"Source","presetId":preset,"settings":{
                "windowSize":[1100,700],"proxy":{"mode":"direct"},"scriptIds":[]
            },
            "organization":{"folder":"Inbox","tags":["A"],"note":"Local only","pinned":true}
        }),
    )?;
    let root = dir.path().join("profiles");
    let source_dir = root.join(original.to_string());
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("fixture"), "source")?;
    let before = manager.state()?["config"]["profiles"][original.to_string()].clone();
    let mut options = ProfileCopy::new(" Local ", ProfileRuntime::Local);
    options.window_size = true;
    options.site_rules = true;
    options.search_engine = true;
    options.folder_and_tags = true;
    options.start_urls = true;
    let local = manager.copy_profile(original, options.clone())?;
    assert_ne!(original, local);
    assert!(!root.join(local.to_string()).exists());
    options.runtime = ProfileRuntime::Isolated;
    options.name = "Offline".into();
    assert!(manager.copy_profile(original, options.clone()).is_err());
    options.start_urls = false;
    assert!(manager.copy_profile(original, options.clone()).is_err());
    options.site_rules = false;
    options.search_engine = false;
    options.folder_and_tags = false;
    let offline = manager.copy_profile(original, options)?;
    assert!(!root.join(offline.to_string()).exists());
    assert_eq!(
        manager.state()?["config"]["profiles"][original.to_string()],
        before
    );
    assert_eq!(
        std::fs::read_to_string(source_dir.join("fixture"))?,
        "source"
    );
    manager.save("preset", Some(preset), json!({"name":"Changed"}))?;
    drop(manager);
    let reopened = Manager::open(dir.path().into(), None, true, 1)?;
    let state = reopened.state()?;
    let profiles = &state["config"]["profiles"];
    assert_eq!(profiles.as_object().unwrap().len(), 3);
    let item = &profiles[local.to_string()];
    assert_eq!(item["name"], "Local");
    assert!(item["presetId"].is_null());
    assert_eq!(
        item["organization"],
        json!({"folder":"Inbox","tags":["A"],"pinned":false,"note":""})
    );
    let settings = &item["settings"];
    assert_eq!(settings["windowSize"], json!([1100, 700]));
    assert_eq!(settings["searchEngine"]["provider"], "brave");
    assert_eq!(settings["startUrls"], json!(["https://example.org"]));
    assert_eq!(settings["blockedResources"], json!(["image"]));
    assert_eq!(settings["privacy"]["cleanUtm"], true);
    for field in ["scriptIds", "proxy", "emulation"] {
        assert!(settings[field].is_null());
    }
    let isolated = &profiles[offline.to_string()];
    assert!(isolated["organization"].is_null());
    let expected = ProfileSettings {
        runtime: ProfileRuntime::Isolated,
        window_size: Some([1100, 700]),
        ..Default::default()
    };
    assert_eq!(isolated["settings"], json!(expected));
    Ok(())
}

#[tokio::test]
async fn invalid_copies_never_change_the_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let original = manager.save("profile", None, json!({"name":"First"}))?;
    let before = manager.state()?["config"].clone();
    for name in [" ", " first ", "a\nb"] {
        assert!(manager
            .copy_profile(original, ProfileCopy::new(name, ProfileRuntime::Local))
            .is_err());
    }
    assert!(manager
        .copy_profile(
            Uuid::new_v4(),
            ProfileCopy::new("New", ProfileRuntime::Local)
        )
        .is_err());
    assert_eq!(manager.state()?["config"], before);
    assert!(serde_json::from_value::<crate::commands::Rpc>(json!({
        "method":"copy_profile","id":original,"options":{"name":"New","runtime":"local","dataDir":"override"}
    })).is_err());
    manager.set_archived(vec![original], true)?;
    assert!(manager
        .copy_profile(original, ProfileCopy::new("Other", ProfileRuntime::Local))
        .is_err());
    manager.set_archived(vec![original], false)?;
    assert_eq!(manager.state()?["config"], before);
    Ok(())
}

#[tokio::test]
async fn startup_override_copy_and_invalid_settings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let preset = manager.save("preset", None, json!({
        "name":"Workspace","windowSize":[1160,740],"startUrls":["http://localhost/"]
    }))?;
    let id = manager.save("profile", None, json!({
        "name":"Alpha","presetId":preset,"settings":{"systemWindowSize":true,"startUrls":[]}
    }))?;
    let mut options = ProfileCopy::new("Beta", ProfileRuntime::Local);
    options.window_size = true;
    options.start_urls = true;
    let copy = manager.copy_profile(id, options)?;
    let state = manager.state()?;
    let settings = &state["config"]["profiles"][copy.to_string()]["settings"];
    assert_eq!(settings["systemWindowSize"], true);
    assert!(settings["windowSize"].is_null());
    assert_eq!(settings["startUrls"], json!([]));
    assert!(manager.save("preset", None, json!({"name":"Bad","systemWindowSize":true})).is_err());
    assert!(manager.save("profile", None, json!({
        "name":"Bad","settings":{"systemWindowSize":true,"windowSize":[900,600]}
    })).is_err());
    let error = manager.save("profile", None, json!({
        "name":"Bad","settings":{"startUrls":["https://example.org/","file:///private.txt"]}
    })).unwrap_err().to_string();
    assert!(error.contains('2') && !error.contains("private"), "{error}");
    Ok(())
}
