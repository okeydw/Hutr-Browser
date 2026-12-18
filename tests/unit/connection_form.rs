use super::*;

fn apply(manager: &Manager, record: &Record) -> Result<Uuid> {
    let Rpc::Save { entity, id, value } = record.task(false)? else {
        anyhow::bail!("Expected save")
    };
    manager.save(&entity, id, value)
}

#[test]
fn vpn_key_changes_without_exposing_old_key_or_rebinding() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut add = Record::new(Kind::Tunnel, None, &Value::Null);
    add.connection.persist = Some(false);
    add.data["host"] = json!("localhost");
    add.data["name"] = json!("Тест VPN");
    assert!(add.task(false).is_err());
    let first = Uuid::new_v4().to_string();
    add.connection.secret = first.clone();
    let id = apply(&manager, &add)?;
    let profile = manager.save(
        "profile",
        None,
        json!({"name":"Local","settings":{"proxy":{"mode":"tunnel","id":id}}}),
    )?;
    let state = manager.state()?;
    assert!(!state.to_string().contains(&first));
    let mut edit = Record::from_saved(
        Kind::Tunnel,
        id,
        &state["config"]["tunnels"][id.to_string()],
        &state,
    );
    assert!(edit.connection.secret.is_empty());
    edit.data["name"] = json!("После изменения");
    assert_eq!(apply(&manager, &edit)?, id);
    assert_eq!(manager.tunnel_key(id)?["secret"], first);
    edit.connection.port = "8443".into();
    assert!(apply(&manager, &edit).is_err());
    edit.connection.secret = "invalid".into();
    assert!(apply(&manager, &edit).is_err());
    assert_eq!(manager.tunnel_key(id)?["secret"], first);
    let next = Uuid::new_v4().to_string();
    edit.connection.secret = next.clone();
    assert_eq!(apply(&manager, &edit)?, id);
    assert_eq!(manager.tunnel_key(id)?["secret"], next);
    let binding = manager.state()?;
    assert_eq!(
        binding["config"]["profiles"][profile.to_string()]["settings"]["proxy"]["id"],
        json!(id)
    );
    assert_eq!(binding["config"]["tunnels"][id.to_string()]["port"], 8443);
    assert!(!binding.to_string().contains(&next));
    drop(manager);
    let reopened = Manager::open(dir.path().into(), None, true, 1)?;
    let state = reopened.state()?;
    let mut again = Record::from_saved(
        Kind::Tunnel,
        id,
        &state["config"]["tunnels"][id.to_string()],
        &state,
    );
    assert!(again.connection.missing);
    assert!(again.task(false).is_err());
    again.connection.secret = Uuid::new_v4().to_string();
    let Rpc::Save { value, id: restored, .. } = again.task(false)? else { panic!() };
    assert_eq!(restored, Some(id));
    assert_eq!(value["persist"], cfg!(any(windows, target_os = "linux")));
    again.connection.persist = Some(false);
    assert_eq!(apply(&reopened, &again)?, id);
    assert!(reopened.state()?["missingCredentials"]["tunnels"][id.to_string()].is_null());
    reopened.remove("profile", profile)?;
    reopened.remove("tunnel", id)?;
    assert!(apply(&reopened, &again).is_err());
    assert!(reopened.state()?["config"]["tunnels"][id.to_string()].is_null());
    assert_eq!(
        state["config"]["tunnels"][id.to_string()]["name"],
        "После изменения"
    );
    Ok(())
}

#[test]
fn proxy_form_has_separate_edit_and_import_modes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut form = Record::new(Kind::Proxy, None, &Value::Null);
    form.data["host"] = json!("127.0.0.1");
    form.data["label"] = json!("Проверка");
    form.connection.auth = true;
    form.data["username"] = json!("local");
    assert!(form.task(false).is_err());
    form.connection.secret = "initial-test".into();
    let id = apply(&manager, &form)?;
    let state = manager.state()?;
    let proxy = &state["config"]["proxies"][id.to_string()];
    let mut edit = Record::from_saved(Kind::Proxy, id, proxy, &state);
    edit.connection.secret = "replacement-test".into();
    edit.connection.port = "99999".into();
    assert!(edit.task(false).is_err());
    edit.connection.port = "3128".into();
    assert_eq!(apply(&manager, &edit)?, id);
    let state = manager.state()?;
    assert_eq!(state["config"]["proxies"][id.to_string()]["port"], 3128);
    assert!(!state.to_string().contains("replacement-test"));
    form.connection.import = true;
    form.text = "http://localhost:8118".into();
    assert!(matches!(form.task(false)?, Rpc::ImportProxies { .. }));
    Ok(())
}

#[test]
fn switching_input_mode_preserves_drafts() {
    let mut form=Record::connection_import();
    let initial=form.revision();
    form.manual_connection(Kind::Proxy);
    assert_eq!(form.revision(),initial);
    form.data["host"]=json!("localhost");
    let edited=form.revision();
    assert_ne!(edited,initial);
    form.manual_connection(Kind::Tunnel);
    assert_eq!(form.revision(),edited);
    form.manual_connection(Kind::Proxy);
    assert_eq!(form.data["host"],"localhost");
}

#[test]
fn import_errors_keep_only_unsaved_lines_and_do_not_echo_passwords() {
    assert_eq!(rejected_lines("localhost:8080\n\nwrong\nlocalhost:8080\ninvalid"),vec![3,4,5]);
    let mut form = Record::new(Kind::Proxy, None, &Value::Null);
    form.connection.import = true;
    form.text = "http://localhost:8118\n\nbad-example".into();
    assert!(form.task(false).err().unwrap().to_string().contains('3'));
    form.text = "http://localhost:8118\n\nhttp://test:demo-only@localhost:9000".into();
    let message = form
        .import_error(&json!({"ids":["ok"],"errors":[{"line":2}]}))
        .unwrap();
    assert!(!message.contains("demo-only"));
    assert_eq!(form.text, "http://test:demo-only@localhost:9000");
}

#[tokio::test]
async fn mixed_connections_preserve_source_rows_and_protocols() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut record = Record::connection_import();
    record.text = "example.org:8080\n\nhy2://local-test@example.org:443#Example\nsocks5://example.org:1080\nhttps://example.org:8443".into();
    let (_, summary) = detect(&record.text, false)?;
    for name in ["HTTP · 1","HTTPS · 1","Hysteria 2 · 1","SOCKS5 · 1"] { assert!(summary.contains(name)); }
    let result=dispatch(manager.clone(),record.task(false)?).await?;
    assert_eq!(result["ids"].as_array().unwrap().len(),4);
    let state=manager.state()?;
    assert_eq!(state["config"]["proxies"].as_object().unwrap().len(),3);
    assert_eq!(state["config"]["tunnels"].as_object().unwrap().len(),1);
    assert!(!state.to_string().contains("local-test"));
    record.import_error(&json!({"errors":[{"line":3}]}));
    assert_eq!(record.text,"socks5://example.org:1080");
    assert!(!subscription::is_link("https://example.org:8443"));
    assert!(subscription::is_link("https://example.org/list"));
    assert!(detect("example.org",false).is_err());
    Ok(())
}

#[tokio::test]
async fn import_vpn_links_and_change_one_in_place() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = Uuid::new_v4();
    let mut record = Record::connection_import();
    record.text=format!("vless://{id}@example.test:9443?security=tls&sni=example.test#Office%20VPN\nhy2://local%40test@example.test:444#Other");
    let Rpc::ImportTunnels { values } = record.task(false)? else { panic!() };
    assert!(values.iter().all(|v| v["persist"] == cfg!(any(windows, target_os = "linux"))));
    record.connection.persist = Some(false);
    let result = dispatch(manager.clone(), record.task(false)?).await?;
    let saved = result["ids"].as_array().unwrap();
    assert_eq!(saved.len(), 2);
    let first: Uuid = serde_json::from_value(saved[0].clone())?;
    let state = manager.state()?;
    let item = &state["config"]["tunnels"][first.to_string()];
    assert_eq!(item["name"], "Office VPN");
    assert_eq!(item["port"], 9443);
    assert!(!state.to_string().contains(&id.to_string()));
    assert_eq!(manager.tunnel_key(first)?["secret"], id.to_string());
    let mut record = Record::from_saved(Kind::Tunnel, first, item, &state);
    record.connection.secret = "hy2://new%40key@example.test:8443#Edited".into();
    record.connection.fill(&mut record.data)?;
    assert_eq!(apply(&manager, &record)?, first);
    assert_eq!(manager.tunnel_key(first)?["secret"], "new@key");
    assert!(parse_link("hy2://test@example.test/?insecure=1", false).is_err());
    Ok(())
}

#[test]
fn check_urls_require_code_and_https_and_allow_reset() -> Result<()> {
    let mut form = Record::new(
        Kind::Probes,
        None,
        &json!([{"url":"https://example.test/ok","status":204}]),
    );
    assert_eq!(form.text, "204 https://example.test/ok");
    let Rpc::SetProbes { probes } = form.task(false)? else {
        panic!()
    };
    assert_eq!(probes.len(), 1);
    for line in [
        "200 http://example.test/",
        "500 https://example.test/",
        "200 https://a:b@example.test/",
        "wrong",
    ] {
        form.text = line.into();
        assert!(form.task(false).is_err());
    }
    form.text.clear();
    assert!(matches!(form.task(false)?,Rpc::SetProbes{probes} if probes.is_empty()));
    Ok(())
}
