use super::*;

#[path = "run_recovery.rs"]
mod run_recovery;

#[tokio::test]
async fn shutdown_drains_started_profiles_and_prevents_later_starts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let current = manager.active_starts.read().await;
    assert!(manager.has_pending_start());
    let mut shutdown = Box::pin(manager.shutdown());
    assert!(tokio::time::timeout(Duration::from_millis(10), &mut shutdown).await.is_err());
    assert!(manager.closing());
    drop(current);
    tokio::time::timeout(Duration::from_secs(2), shutdown).await?;
    assert!(!manager.has_pending_start());
    let first = Uuid::new_v4();
    let next = Uuid::new_v4();
    assert!(manager.start_default(first).await.unwrap_err().cancelled());
    let command = serde_json::from_value(json!({"method":"start_batch","ids":[first,next]}))?;
    let result = crate::commands::dispatch(manager.clone(), command).await?;
    assert_eq!(result["profiles"], json!([
        {"id":first,"state":"cancelled"},{"id":next,"state":"cancelled"}
    ]));
    assert_eq!(manager.available_slots(), 1);
    assert!(manager.state()?["journal"].as_array().unwrap().is_empty());
    Ok(())
}

#[test]
fn tunnel_credentials_and_bindings() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let manager = Manager::open(directory.path().to_owned(), None, true, 1)?;
    let endpoint = json!({"name":"Test","protocol":"hysteria2","host":"localhost","port":443});
    let mut create = endpoint.clone();
    create["secret"] = json!("private-test-value");
    let id = manager.save("tunnel", None, create)?;
    let record = manager.store.snapshot()?.tunnels[&id].clone();
    assert_eq!(manager.secrets.get(record.credential)?, "private-test-value");
    let state = manager.state()?;
    assert!(!state.to_string().contains("private-test-value"));
    assert!(state["config"]["tunnels"][id.to_string()].get("credential").is_none());
    let mut edit = endpoint;
    edit["name"] = json!("Renamed");
    manager.save("tunnel", Some(id), edit.clone())?;
    edit["host"] = json!("new.example");
    assert!(manager.save("tunnel", Some(id), edit).is_err());
    let profile = manager.save("profile", None, json!({"name":"A","settings":{"proxy":{"mode":"tunnel","id":id}}}))?;
    manager.save("profile", Some(profile), json!({"name":"B"}))?;
    assert!(manager.remove("tunnel", id).is_err());
    manager.save("profile", Some(profile), json!({"name":"B","settings":{"proxy":null}}))?;
    manager.remove("tunnel", id)?;
    assert!(!manager.store.snapshot()?.tunnels.contains_key(&id));
    Ok(())
}

#[test]
#[cfg(windows)]
#[ignore = "writes and removes a temporary Hutr credential in Windows Credential Manager"]
fn tunnel_key_after_panel_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let open = || Manager::open(directory.path().to_owned(), None, true, 1);
    for persist in [false, true] {
        let manager = open()?;
        let secret = Uuid::new_v4().to_string();
        let tunnel = manager.save("tunnel", None, json!({"name":"Credential test", "protocol":"vless",
            "host":"localhost", "port":443, "secret":secret, "persist":persist}))?;
        let record = manager.store.snapshot()?.tunnels[&tunnel].clone();
        drop(manager);
        let manager = open()?;
        let checked = (|| -> Result<()> {
            let key = manager.secrets.get(record.credential);
            if persist {
                ensure!(key? == secret, "Сохранённый ключ не прочитан после открытия базы");
            } else {
                ensure!(key.is_err(), "Временный ключ пережил перезапуск");
            }
            ensure!(!manager.state()?.to_string().contains(&secret), "Ключ попал в API");
            for entry in std::fs::read_dir(directory.path())? {
                let path = entry?.path();
                if path.is_file() {
                    ensure!(!std::fs::read(path)?.windows(secret.len()).any(|bytes| bytes == secret.as_bytes()),
                        "Ключ попал в файлы данных");
                }
            }
            Ok(())
        })();
        manager.remove("tunnel", tunnel)?;
        let entry = keyring::Entry::new("Hutr Browser", &record.credential.to_string())?;
        ensure!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)), "Тестовый ключ остался в хранилище");
        checked?;
    }
    Ok(())
}

#[test]
fn profile_runtime_survives_legacy_edits_and_reopen() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let open = || Manager::open(directory.path().to_owned(), None, true, 1);
    let manager = open()?;
    let local = manager.save("profile", None, json!({"name":"Local","settings":{"startUrls":["https://example.org/"]}}))?;
    let isolated = manager.save("profile", None, json!({"name":"Copy","settings":{"runtime":"isolated"}}))?;
    assert_ne!(isolated, local);
    manager.save("profile", Some(isolated), json!({"name":"Legacy edit"}))?;
    for (id, runtime) in [(isolated, "local"), (local, "isolated"), (local, "unknown")] {
        let change = json!({"name":"Failed edit","settings":{"runtime":runtime}});
        assert!(manager.save("profile", Some(id), change).is_err());
    }
    assert!(manager.save("preset", None, json!({"name":"Preset","runtime":"isolated"})).is_err());
    drop(manager);
    let config = open()?.store.snapshot()?;
    assert_eq!(config.profiles[&local].name, "Local");
    assert_eq!(config.profiles[&local].settings.runtime, ProfileRuntime::Local);
    assert_eq!(config.profiles[&local].settings.start_urls.as_ref().unwrap(), &["https://example.org/"]);
    assert_eq!(config.profiles[&isolated].name, "Legacy edit");
    assert_eq!(config.profiles[&isolated].settings.runtime, ProfileRuntime::Isolated);
    let preset = ProfileSettings::default();
    assert_eq!(ProfileSettings::resolve(&config.profiles[&isolated], Some(&preset)).runtime, ProfileRuntime::Isolated);
    Ok(())
}

#[tokio::test]
#[ignore = "opens a temporary Chromium on the desktop"]
async fn manual_last_tab() -> Result<()> {
    use crate::engine::DriverCommand;
    let directory = tempfile::tempdir()?;
    let manager = Manager::open(directory.path().to_owned(), None, false, 1)?;
    let id = manager.save("profile", None, json!({"name":"Hutr · Закрытие вкладок"}))?;
    let monitor = tokio::spawn(manager.clone().monitor());
    manager.start(id, false).await?;
    let result = async {
        let session = manager.session(id)?;
        let browser = &session.browser;
        let mut events = manager.events.subscribe();
        async fn expect_count(manager: &Manager, events: &mut broadcast::Receiver<Value>, id: Uuid, instance: Uuid, count: usize) -> Result<()> {
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let event = events.recv().await?;
                    if event["type"] == "profile.tabs.changed" && event["details"]["id"] == json!(id)
                        && event["details"]["instanceId"] == json!(instance)
                        && manager.state()?["sessions"][id.to_string()]["tabs"].as_array().unwrap().len() == count {
                        return Ok(());
                    }
                }
            }).await?
        }
        let new = browser.driver_command(DriverCommand::NewWindow { separate:false }).await?;
        expect_count(&manager, &mut events, id, session.instance_id, 2).await?;
        let handles = browser.close_driver_window().await?;
        ensure!(handles.len() == 1 && new["handle"] == handles[0]);
        expect_count(&manager, &mut events, id, session.instance_id, 1).await?;
        ensure!(manager.state()?["sessions"][id.to_string()].is_object());
        browser.driver_command(DriverCommand::Switch(handles[0].clone())).await?;
        ensure!(browser.close_driver_window().await?.is_empty());
        tokio::time::timeout(Duration::from_secs(2), async {
            while manager.state().unwrap()["sessions"][id.to_string()].is_object() {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        }).await.context("После закрытия последней вкладки профиль числится открытым")?;
        ensure!(manager.start(id, false).await?["alreadyRunning"] == false);
        ensure!(session.instance_id != manager.session(id)?.instance_id);
        ensure!(manager.available_slots() == 0);
        drop(session);
        ensure!(manager.available_slots() == 0);
        Ok::<_, anyhow::Error>(())
    }.await;
    monitor.abort();
    manager.shutdown().await;
    result
}

#[tokio::test]
#[ignore = "uses a temporary headless Chromium"]
async fn restart_after_process_exit_before_monitor_tick() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let manager = Manager::open(directory.path().to_owned(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Restart test"}))?;
    manager.start(id, true).await?;
    let result = async {
        let old = manager.session(id)?;
        old.browser.stop().await;
        let response = manager.start(id, true).await?;
        ensure!(response["alreadyRunning"] == false);
        let new = manager.session(id)?;
        ensure!(new.instance_id != old.instance_id && new.browser.running().await);
        ensure!(manager.available_slots() == 0);
        manager.stop(id).await?;
        ensure!(manager.available_slots() == 1);
        let _lock = Browser::lock_profile(&directory.path().join("profiles").join(id.to_string()))?;
        Ok::<_, anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    result
}

#[tokio::test]
#[ignore = "uses a temporary headless Chromium"]
async fn scenario_rejects_closed_tab_and_cancels_wait() -> Result<()> {
    use crate::engine::DriverCommand;
    use tokio::time::{sleep,timeout};
    let directory = tempfile::tempdir()?;
    let manager = Manager::open(directory.path().to_owned(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Scenario cancellation"}))?;
    let scenario = manager.save("scenario", None, json!({"name":"Read","steps":[{"action":"read","selector":"body"}]}))?;
    let waiting = manager.save("scenario", None, json!({"name":"Wait","steps":[{"action":"wait","selector":"#not-present","timeout_ms":60000}]}))?;
    manager.start(id,true).await?;
    let result=async {
        let session = manager.session(id)?;
        let browser = &session.browser;
        let new = browser.driver_command(DriverCommand::NewWindow { separate:false }).await?;
        let initial=browser.default_target().unwrap();
        let state=|id|manager.runs.lock().unwrap().get(&id).unwrap().data.lock().unwrap().state;
        let paused=manager.run(id,scenario,None)?;
        manager.control(paused,Control::Pause)?;
        assert_eq!(manager.get_run(paused,2000).await?["state"], "paused");
        manager.control(paused,Control::Continue)?;
        assert_eq!(manager.get_run(paused,3000).await?["state"], "completed");
        let run=manager.run(id,scenario,None)?;
        manager.control(run,Control::Pause)?;
        timeout(Duration::from_secs(2),async {
            while state(run)!="paused" { sleep(Duration::from_millis(10)).await; }
        }).await?;
        let remaining=browser.close_driver_window().await?;
        ensure!(remaining.len()==1 && new["handle"]==remaining[0]);
        timeout(Duration::from_secs(2),async {
            while browser.has_target(&initial) { sleep(Duration::from_millis(10)).await; }
        }).await?;
        timeout(Duration::from_secs(2),async {
            while state(run)!="failed" { sleep(Duration::from_millis(10)).await; }
        }).await.context("После закрытия вкладки сценарий остался на паузе")?;
        ensure!(manager.runs.lock().unwrap()[&run].data.lock().unwrap().results.is_empty());
        let next=manager.run(id,waiting,Some(remaining[0].clone()))?;
        timeout(Duration::from_secs(2),async {
            while state(next)!="running" { sleep(Duration::from_millis(10)).await; }
        }).await?;
        manager.control(next,Control::Cancel)?;
        assert_eq!(manager.get_run(next,2000).await?["state"], "cancelled");
        ensure!(browser.has_target(&remaining[0]));
        Ok::<_,anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    result
}

#[test]
fn journal_retains_active_runs_and_evicts_oldest_finished_first() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let start = Instant::now();
    for index in 0..257 {
        let id = Uuid::from_u128(index);
        let (control, _) = watch::channel(Control::Continue);
        let run = RunData {
            created: start + Duration::from_millis(index as u64),
            started_at: 300,
            id,
            profile_id: Uuid::nil(),
            scenario_id: Uuid::nil(),
            name: format!("Run {index}"),
            state: if index == 0 { "paused" } else { "completed" },
            step: 0,
            total: 1,
            results: vec![],
            screenshot_steps: vec![],
            error: None,
        };
        manager.remember_run(id, Arc::new(Run { data: Mutex::new(run), control, ready: watch::channel(true).0 }));
        manager.event("profile.stopped", json!({"id":id}));
    }
    let state = manager.state()?;
    let rows = state["runs"].as_array().unwrap();
    assert_eq!(rows.len(), 256);
    assert_eq!(rows[0]["name"], "Run 256");
    assert_eq!(rows[254]["name"], "Run 2");
    assert_eq!(rows[255]["state"], "paused");
    assert!(!rows.iter().any(|r| r["name"] == "Run 1"));
    let events = state["journal"].as_array().unwrap();
    assert_eq!(events.len(), 150);
    assert_eq!(events[0]["details"]["id"], json!(Uuid::from_u128(107)));
    assert_eq!(manager.store.activity("journal")?.len(), 150);
    drop(manager);
    let reopened = Manager::open(dir.path().into(), None, true, 1)?.state()?;
    assert_eq!(reopened["journal"].as_array().unwrap().len(), 150);
    assert!(reopened["runs"].as_array().unwrap().is_empty());
    assert_eq!(reopened["journal"][149]["details"]["id"], json!(Uuid::from_u128(256)));
    assert_eq!(reopened["journal"][149]["currentInstance"], false);
    Ok(())
}
