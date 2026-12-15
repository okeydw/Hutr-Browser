use super::*;

fn sample() -> Value {
    json!({"label":"Стенд","host":"127.0.0.1","scheme":"http","port":8080,"username":"demo","password":"temporary-test-only"})
}

#[test]
fn edit_keeps_bindings_and_secrets_private() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("proxy", None, sample())?;
    manager.set_proxy_enabled(id, false)?;
    let group = manager.save("group", None, json!({"name":"Local","proxyIds":[id]}))?;
    let profile = manager.save(
        "profile",
        None,
        json!({"name":"Local","settings":{"proxy":{"mode":"single","id":id}}}),
    )?;
    let mut change = sample();
    change.as_object_mut().unwrap().remove("password");
    change["label"] = json!("Новое название");
    manager.save("proxy", Some(id), change.clone())?;
    let original = manager.store.snapshot()?.proxies[&id].credential.unwrap();
    change["host"] = json!("localhost");
    assert!(manager.save("proxy", Some(id), change.clone()).is_err());
    assert_eq!(manager.store.snapshot()?.proxies[&id].host, "127.0.0.1");
    assert_eq!(manager.secrets.get(original)?, "temporary-test-only");
    change["password"] = json!("updated-test-only");
    manager.save("proxy", Some(id), change)?;
    let config = manager.store.snapshot()?;
    let current = &config.proxies[&id];
    assert!(!current.enabled);
    assert_eq!(current.host, "localhost");
    assert_ne!(current.credential, Some(original));
    assert_eq!(
        manager.secrets.get(current.credential.unwrap())?,
        "updated-test-only"
    );
    assert_eq!(config.groups[&group].proxy_ids, vec![id]);
    assert!(config.profiles[&profile].settings.proxy == Some(Binding::Single(id)));
    let state = manager.state()?;
    assert!(state["config"]["proxies"][id.to_string()]
        .get("credential")
        .is_none());
    assert!(!state.to_string().contains("test-only"));
    assert!(!serde_json::to_string(&config)?.contains("test-only"));
    assert!(manager.remove("proxy", id).is_err());
    drop(manager);
    let reopened = Manager::open(dir.path().into(), None, true, 1)?;
    assert_eq!(
        reopened.state()?["missingCredentials"]["proxies"][id.to_string()],
        true
    );
    assert_eq!(
        reopened.store.snapshot()?.proxies[&id].label,
        "Новое название"
    );
    reopened.save("proxy", Some(id), sample())?;
    assert!(reopened.state()?["missingCredentials"]["proxies"][id.to_string()].is_null());

    Ok(())
}

#[test]
fn imported_proxy_can_be_edited_and_auth_removed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let saved = manager.import_proxies(vec!["http://demo:test@127.0.0.1:8080".into()], false)?;
    let id = serde_json::from_value(saved["ids"][0].clone())?;
    let mut change = sample();
    change.as_object_mut().unwrap().remove("password");
    manager.save("proxy", Some(id), change.clone())?;
    assert_eq!(manager.secrets.get(id)?, "test");
    change["username"] = Value::Null;
    manager.save("proxy", Some(id), change.clone())?;
    let item = manager.store.snapshot()?.proxies[&id].clone();
    assert!(item.username.is_none() && item.credential.is_none());
    manager.remove("proxy", id)?;
    assert!(manager.save("proxy", Some(id), change).is_err());
    Ok(())
}

#[test]
fn invalid_edit_never_replaces_record() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("proxy", None, sample())?;
    let before = manager.store.snapshot()?.proxies[&id].clone();
    let incomplete = json!({"label":"Test","scheme":"http","host":"127.0.0.1","port":8080});
    assert!(manager.save("proxy", Some(id), incomplete).is_err());
    assert_eq!(manager.store.snapshot()?.proxies[&id], before);
    for (field, val) in [
        ("port", json!(0)),
        ("host", json!("example.org/other")),
        ("host", json!("other:pass@example.org")),
        ("username", json!("bad:login")),
        ("credential", json!(Uuid::new_v4())),
    ] {
        let mut data = sample();
        data[field] = val;
        assert!(manager.save("proxy", Some(id), data).is_err());
        assert_eq!(manager.store.snapshot()?.proxies[&id], before);
    }
    Ok(())
}

#[test]
#[cfg(windows)]
#[ignore = "creates and deletes temporary Hutr test credentials in Windows Credential Manager"]
fn proxy_password_after_panel_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let open = || Manager::open(dir.path().into(), None, true, 1);
    let manager = open()?;
    let mut input = sample();
    input["persist"] = json!(true);
    input["password"] = json!(Uuid::new_v4());
    let id = manager.save("proxy", None, input.clone())?;
    let first = manager.store.snapshot()?.proxies[&id].credential.unwrap();
    let next = Uuid::new_v4().to_string();
    input["password"] = json!(next);
    let saved = manager.save("proxy", Some(id), input);
    if saved.is_err() {
        manager.remove("proxy", id)?;
    }
    saved?;
    let current = manager.store.snapshot()?.proxies[&id].credential.unwrap();
    drop(manager);
    let manager = open()?;
    let reread = manager.secrets.get(current);
    let public = manager.state();
    manager.remove("proxy", id)?;
    for key in [first, current] {
        let entry = keyring::Entry::new("Hutr Browser", &key.to_string())?;
        ensure!(
            matches!(entry.get_password(), Err(keyring::Error::NoEntry)),
            "Тестовый пароль остался в хранилище"
        );
    }
    ensure!(
        reread? == next,
        "После перезапуска не удалось прочитать обновлённый тестовый пароль"
    );
    assert!(!public?.to_string().contains(&next));
    Ok(())
}
