use super::*;
use crate::{manager::Manager, workspace::Options};
#[test]
fn explicit_mcp_selection_and_revocation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let manager = Manager::open(data.into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Example"}))?;
    manager.save("profile", None, json!({"name":"Private"}))?;
    let off = Options::default();
    let on = Options {
        mcp: true,
        ..off.clone()
    };
    let mut ready = false;
    let call =
        |name: &str| json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":name}});
    assert!(respond(data, &call("list_profiles"), &mut ready).unwrap()["error"].is_object());
    respond(
        data,
        &json!({"jsonrpc":"2.0","id":0,"method":"initialize"}),
        &mut ready,
    );
    assert!(ready);
    assert!(
        profiles(data, 0)?["profiles"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    manager.store.set_workspace(id, &off, &on)?;
    assert!(manager.store.set_workspace(id, &off, &on).is_err());
    manager.store.record_launch(id, 74)?;
    manager.store.record_launch(id, 19)?;
    assert_eq!(
        manager.state()?["config"]["profiles"][id.to_string()]["lastLaunch"],
        74
    );
    let response = respond(data, &call("list_profiles"), &mut ready).unwrap();
    let value: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(
        value["profiles"],
        json!([{"id":id,"name":"Example","lastLaunch":74}])
    );
    assert!(respond(data, &call("unknown"), &mut ready).unwrap()["error"].is_object());
    manager.set_archived(vec![id], true)?;
    assert_eq!(profiles(data, 0)?["profiles"], json!([]));
    manager.set_archived(vec![id], false)?;
    manager.store.set_workspace(id, &on, &off)?;
    assert_eq!(profiles(data, 0)?["profiles"], json!([]));
    let guest = manager.save("profile", None, json!({"name":"Container","settings":{"runtime":"isolated"}}))?;
    assert!(manager.store.set_workspace(guest,&off,&Options{shared_folders:true,..off.clone()}).is_err());
    manager.store.set_workspace(guest,&off,&on)?;
    assert_eq!(profiles(data, 0)?["profiles"][0]["id"],guest.to_string());
    manager.store.set_workspace(guest,&on,&off)?;
    assert_eq!(profiles(data, 0)?["profiles"], json!([]));
    Ok(())
}

#[test]
fn downloads_restore_user_preference() -> Result<()> {
    use crate::{chromium_prefs, model::ProfileSettings, workspace};
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("profile");
    let file = folder.join("Default/Preferences");
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(
        &file,
        br#"{"download":{"default_directory":"original","prompt_for_download":true}}"#,
    )?;
    let root = temp.path().join("personal");
    workspace::prepare(&root)?;
    let mut command = std::process::Command::new("example");
    workspace::environment(&mut command, &root);
    assert!(
        command
            .get_envs()
            .any(|(k, v)| k == "TEMP" && v == Some(root.join("Temp").as_os_str()))
    );
    let settings = ProfileSettings::default();
    for _ in 0..2 {
        chromium_prefs::apply_with_folders(&folder, &settings, Some(&root))?;
    }
    let value: Value = serde_json::from_slice(&std::fs::read(&file)?)?;
    assert_eq!(
        value["download"]["default_directory"],
        json!(root.join("Downloads"))
    );
    chromium_prefs::apply(&folder, &settings)?;
    let value: Value = serde_json::from_slice(&std::fs::read(&file)?)?;
    assert_eq!(
        value["download"],
        json!({"default_directory":"original","prompt_for_download":true})
    );
    Ok(())
}
