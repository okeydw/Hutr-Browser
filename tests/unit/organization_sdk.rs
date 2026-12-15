use super::*;
use hutr_browser::sdk::{
    Client, JournalFilter, ProfileChanges, ProfileCopy, ProfileOptions, ProfileRuntime,
    SearchProvider, StartPages, StartupChanges, StopResult, StopState, StopTarget, WindowSize,
};

async fn test_client(
    manager: Arc<Manager>,
    dir: &tempfile::TempDir,
) -> Result<(Client, tokio::task::JoinHandle<std::io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let host = listener.local_addr()?.to_string();
    let origin = format!("http://{host}");
    let token = Uuid::new_v4().to_string();
    let client = Client::new(&origin, &token)?;
    let state = App {
        operations: Default::default(),
        manager,
        host,
        origin,
        authorization: format!("Bearer {token}"),
        media_dir: dir.path().join("media"),
        media_slots: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let router = Router::new().route("/api/v1", post(rpc)).with_state(state);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    Ok((client, server))
}

#[tokio::test]
async fn extension_selection_via_rust_sdk() -> Result<()> {
    use crate::extensions::Library;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let folder = dir.path().join("addon");
    std::fs::create_dir(&folder)?;
    std::fs::write(folder.join("manifest.json"),
        r#"{"name":"Sample","manifest_version":3,"version":"1","permissions":["storage"]}"#)?;
    let collection=Library::default().with_import(dir.path())?;
    collection.save(dir.path())?;
    let (client, server) = test_client(manager, &dir).await?;
    let first=client.create_profile("First",ProfileRuntime::Local).await?;
    let second=client.create_profile("Second",ProfileRuntime::Local).await?;
    let extensions=client.profile_extensions(first).await?;
    assert_eq!(extensions.len(),1);
    assert!(!extensions[0].enabled);
    assert_eq!(extensions[0].permissions,["storage"]);
    assert_eq!(client.set_profile_extensions(&[first,second],&[extensions[0].id]).await?,2);
    assert!(client.profile_extensions(first).await?[0].enabled);
    assert_eq!(client.set_profile_extensions(&[first],&[]).await?,1);
    assert_eq!(client.profile_extensions(first).await?,extensions);
    assert!(client.profile_extensions(second).await?[0].enabled);
    let key=extensions[0].id;
    assert!(client.patch_profile_extensions(&[first],&[key],&[key]).await.is_err());
    assert_eq!(client.patch_profile_extensions(&[first,second],&[key],&[]).await?,2);
    assert!(client.profile_extensions(first).await?[0].enabled);
    assert_eq!(client.patch_profile_extensions(&[second],&[],&[key]).await?,1);
    assert_eq!(client.profile_extensions(second).await?,extensions);
    assert!(client.profile_extensions(first).await?[0].enabled);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn sdk_operation_retries_and_conflicts() -> Result<()> {
    use hutr_browser::sdk::OperationState;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager.clone(), &dir).await?;
    let key = Uuid::new_v4();
    let profile = Uuid::new_v4();
    let command = json!({"method":"start","id":profile});
    let (one, two) = tokio::join!(
        client.submit_operation(key, command.clone()),
        client.submit_operation(key, json!({"id":profile,"method":"start"})),
    );
    let id = one?;
    assert_eq!(two?, id);
    let failed = client.get_operation(id, 5000).await?;
    assert_eq!(failed.state, OperationState::Failed);
    assert!(failed.error.is_some() && failed.result.is_none());
    assert_eq!(client.submit_operation(key, command.clone()).await?, id);
    assert_eq!(client.get_operation(id, 0).await?, failed);
    assert!(client.cancel_start_batch(id).await.is_err());
    let group = client.submit_operation(Uuid::new_v4(),
        json!({"method":"start_batch","ids":[key,key,id]})).await?;
    let snapshot = client.get_operation(group, 5000).await?;
    assert_eq!(snapshot.state, OperationState::Completed);
    assert_eq!((snapshot.processed, snapshot.total), (Some(2), Some(2)));
    assert!(!snapshot.cancel_requested && snapshot.current_profile_id.is_none());
    assert_eq!(client.cancel_start_batch(group).await?, snapshot);
    assert_eq!(client.journal(&JournalFilter {profile_id: Some(profile), ..Default::default()})
        .await?.events.len(), 1);
    assert!(client.submit_operation(key, json!({"method":"start","id":profile,"headless":true})).await.is_err());
    assert!(client.submit_operation(Uuid::nil(), command.clone()).await.is_err());
    assert!(client.submit_operation(Uuid::new_v4(), json!({"method":"state"})).await.is_err());
    assert!(client.submit_operation(Uuid::new_v4(), json!({"method":"start_batch","ids":[]})).await.is_err());
    assert!(client.get_operation(Uuid::new_v4(), 0).await.is_err());
    assert!(client.call(json!({"method":"get_operation","id":id,"waitMs":30001})).await.is_err());
    assert_ne!(client.submit_operation(Uuid::new_v4(), command).await?, id);
    server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "uses a temporary headless Chromium"]
async fn sdk_owned_launch_does_not_close_or_run_on_replacement() -> Result<()> {
    use anyhow::Context;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager.clone(), &dir).await?;
    let result = async {
        let id = client.create_profile("Owned", ProfileRuntime::Local).await?;
        assert!(client.call(json!({"method":"start","id":id,"headless":null})).await.is_err());
        let first = client.start(id).await?;
        let old = StopTarget::from_start(&first).context("Missing new instance ID")?;
        assert_eq!(Some(old), StopTarget::from_state(&client.state().await?, id));
        assert!(StopTarget::from_start(&client.start(id).await?).is_none());
        assert_eq!(client.stop_instance(old).await?, StopState::Stopped);
        assert_eq!(client.stop_instance(old).await?, StopState::AlreadyClosed);
        let current = StopTarget::from_start(&client.start_headless(id).await?).unwrap();
        assert_ne!(old, current);
        assert_eq!(client.stop_instance(old).await?, StopState::Replaced);
        let scenario = client.save_scenario(None, "Only original", &[
            json!({"action":"wait","selector":"body"})
        ]).await?;
        let steps = manager.prepare_scenario(scenario, &Default::default(), None)?;
        assert!(manager.run_for_start(old, scenario, steps).is_err());
        assert_eq!(Some(current), StopTarget::from_state(&client.state().await?, id));
        assert_eq!(client.stop_instance(current).await?, StopState::Stopped);
        Ok::<_, anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    server.abort();
    result
}

#[tokio::test]
async fn sdk_scenario_catalog_omits_step_values() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager.clone(), &dir).await?;
    let step = json!({"action":"fill","selector":"#city","value":"Омск"});
    let scenario = client.save_scenario(None, "Форма", &[step]).await?;
    let raw = client.call(json!({"method":"list_scenarios"})).await?;
    assert_eq!(raw, json!({"scenarios":[{"id":scenario,"name":"Форма","stepCount":1}]}));
    let updated = client.save_scenario(Some(scenario), "Чтение", &[
        json!({"action":"wait","selector":"#city"}),
        json!({"action":"read","selector":"#city"}),
    ]).await?;
    assert_eq!(updated, scenario);
    let rows = client.list_scenarios().await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Чтение");
    assert_eq!(rows[0].step_count, 2);
    assert!(client.get_run(scenario, 0).await.is_err());
    assert!(client.call(json!({"method":"get_run","id":scenario,"waitMs":30001}))
        .await.unwrap_err().to_string().contains("30 000"));
    let profile = client.create_profile("Форма", ProfileRuntime::Local).await?;
    client.save_scenario(Some(scenario), "Город", &[
        json!({"action":"fill","selector":"#city","value":"{{city}}","template":true}),
    ]).await?;
    assert_eq!(client.list_scenarios().await?[0].inputs, ["city"]);
    for (inputs, message) in [
        (hutr_browser::sdk::ScenarioInputs::default(), "Заполните переменную city"),
        ([("city".into(), "x".repeat(8193))].into(), "длиннее 8 КиБ"),
    ] {
        let error = client.start_batch_with_inputs(&[profile], scenario, &inputs).await.unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(manager.state()?["sessions"], json!({}));
    }
    server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "uses two temporary Chromium profiles and a local HTML form"]
async fn sdk_binds_inputs_for_each_batch_profile() -> Result<()> {
    use anyhow::Context;
    use hutr_browser::sdk::{RunState, ScenarioInputs};
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 2)?;
    let file = dir.path().join("form.html");
    std::fs::write(&file, r#"<!doctype html><meta charset="utf-8"><input id="city"
        oninput="document.querySelector('p').textContent=this.value"><p></p>"#)?;
    crate::homepage::Home::File.save(dir.path(), Some(&file))?;
    let (client, server) = test_client(manager.clone(), &dir).await?;
    let result = async {
        let one = client.create_profile("Первая форма", ProfileRuntime::Local).await?;
        let two = client.create_profile("Вторая форма", ProfileRuntime::Local).await?;
        let scenario = client.save_scenario(None, "Город", &[
            json!({"action":"wait","selector":"#city"}),
            json!({"action":"fill","selector":"#city","value":"{{city}}","template":true}),
            json!({"action":"check","selector":"p","condition":"text_equals","expected":"{{city}}","template":true}),
        ]).await?;
        let inputs = ScenarioInputs::from([("city".into(), "Тюмень".into())]);
        let batch = client.start_batch_with_inputs(&[one, two], scenario, &inputs).await?;
        for (i, profile) in [one, two].into_iter().enumerate() {
            let item = &batch["profiles"][i];
            assert_eq!(item["id"], json!(profile), "{item}");
            let run = serde_json::from_value(item["run"].clone()).with_context(|| item.to_string())?;
            let result = client.get_run(run, 6000).await?;
            assert_eq!(result.state, RunState::Completed, "{:?}", result.error);
            assert_eq!(result.profile_id, profile);
        }
        let other = ScenarioInputs::from([("city".into(), "Омск".into())]);
        let run = client.run_scenario_with_inputs(one, scenario, None, &other).await?;
        assert_eq!(client.get_run(run, 6000).await?.state, RunState::Completed);
        for (profile, value) in [(one, "Омск"), (two, "Тюмень")] {
            let result = client.execute(profile, None, json!({"action":"read","selector":"p"})).await?;
            assert_eq!(result, value);
        }
        Ok::<_, anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    server.abort();
    result
}

#[tokio::test]
#[ignore = "uses a temporary headless Chromium"]
async fn sdk_waits_for_one_scenario_without_replaying() -> Result<()> {
    use hutr_browser::sdk::RunState;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager.clone(), &dir).await?;
    let result = async {
        let profile = client.create_profile("Форма", ProfileRuntime::Local).await?;
        client.start(profile).await?;
        let steps = [
            json!({"action":"screenshot"}),
            json!({"action":"wait","selector":"#no-such-field","timeout_ms":250}),
        ];
        let scenario = client.save_scenario(None, "Проверка", &steps).await?;
        let run = client.run_scenario(profile, scenario, None).await?;
        let (one, two) = tokio::join!(client.get_run(run, 6000), client.get_run(run, 6000));
        for reply in [one?, two?] {
            assert_eq!(reply.state, RunState::Failed);
            assert_eq!((reply.id, reply.scenario_id, reply.profile_id), (run, scenario, profile));
            assert_eq!(reply.screenshot_steps, [0], "{:?}", reply.error);
            assert_eq!(reply.results.len(), 1);
            assert_eq!(reply.step, 1);
            assert!(reply.error.unwrap().contains("250 мс"));
        }
        assert_eq!(std::fs::read_dir(dir.path().join("screenshots"))?.count(), 1);
        assert!(client.control(run, "retry").await.is_err());
        Ok::<_, anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    server.abort();
    result
}

#[tokio::test]
async fn sdk_organizes_only_requested_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let first = manager.save("profile", None, json!({"name":"One"}))?;
    let second = manager.save("profile", None, json!({"name":"Two"}))?;
    let (client, server) = test_client(manager, &dir).await?;
    let patch = ProfileChanges {
        folder: Some("Работа".into()),
        add_tags: vec!["SDK".into()],
        ..Default::default()
    };
    assert_eq!(client.organize_profiles(&[first, first], &patch).await?, 1);
    let state = client.state().await?;
    let profiles = &state["config"]["profiles"];
    assert_eq!(
        profiles[first.to_string()]["organization"]["tags"],
        json!(["SDK"])
    );
    assert_eq!(
        profiles[first.to_string()]["organization"]["folder"],
        "Работа"
    );
    assert!(profiles[second.to_string()]["organization"].is_null());
    assert!(client
        .organize_profiles(&[first], &Default::default())
        .await
        .is_err());
    assert_eq!(client.archive_profiles(&[first, first]).await?, 1);
    let active = client.list_profiles().await?;
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, second);
    assert!(!active[0].open && !active[0].webdriver && active[0].tab_count == 0);
    let archived = client.state().await?;
    assert!(archived["config"]["profiles"][first.to_string()].is_null());
    assert_eq!(
        archived["config"]["archivedProfiles"][first.to_string()]["organization"]["folder"],
        "Работа"
    );
    assert!(client
        .organize_profiles(&[second, first], &patch)
        .await
        .is_err());
    assert!(client.archive_profiles(&[second, first]).await.is_err());
    assert!(client.restore_profiles(&[first, second]).await.is_err());
    assert_eq!(client.state().await?["config"], archived["config"]);
    assert_eq!(client.restore_profiles(&[first]).await?, 1);
    assert_eq!(client.state().await?["config"], state["config"]);
    let mut options = ProfileCopy::new("Offline copy", ProfileRuntime::Isolated);
    options.folder_and_tags = true;
    let id = client.copy_profile(first, &options).await?;
    assert_ne!(id, first);
    let copied = &client.state().await?["config"]["profiles"][id.to_string()];
    assert_eq!(copied["settings"]["runtime"], "isolated");
    assert_eq!(copied["organization"]["tags"], json!(["SDK"]));
    assert!(client.copy_profile(first, &options).await.is_err());
    let target = StopTarget {
        id: first,
        instance_id: Uuid::new_v4(),
    };
    assert!(client.stop_batch(&[target, target]).await.is_err());
    assert_eq!(
        client.stop_batch(&[target]).await?,
        vec![StopResult {
            id: first,
            state: StopState::AlreadyClosed
        }]
    );
    let extra = client
        .create_profile("Новый профиль", ProfileRuntime::Isolated)
        .await?;
    let summaries = client.list_profiles().await?;
    let summary = summaries.iter().find(|p| p.id == extra).unwrap();
    assert_eq!(summary.runtime, ProfileRuntime::Isolated);
    assert_eq!(summary.name, "Новый профиль");
    let response = client.call(json!({"method":"list_profiles"})).await?;
    for row in response["profiles"].as_array().unwrap() {
        assert_eq!(row.as_object().unwrap().len(), 6);
        for key in ["id", "name", "runtime", "open", "webdriver", "tabCount"] {
            assert!(row.get(key).is_some());
        }
    }
    let missing = Uuid::new_v4();
    assert!(client.start(missing).await.is_err());
    let filter = JournalFilter {
        profile_id: Some(missing),
        current_only: true,
        ..Default::default()
    };
    let journal = client.journal(&filter).await?;
    assert!(!journal.incomplete);
    assert_eq!(journal.events.len(), 1);
    let entry = &journal.events[0];
    assert!(entry.current_instance && !entry.pending && entry.date_utc.is_some());
    assert_eq!(entry.kind, "profile.start.failed");
    assert_eq!(entry.details["id"], json!(missing));
    let wrong = JournalFilter {
        run_id: Some(missing),
        ..Default::default()
    };
    assert!(client.journal(&wrong).await?.events.is_empty());
    let response = client.call(json!({"method":"journal"})).await?;
    assert_eq!(response.as_object().unwrap().len(), 2);
    assert_eq!(response["incomplete"], false);
    assert!(response["events"].as_array().is_some());
    assert!(client
        .call(json!({"method":"journal","filter":{"unknown":true}}))
        .await
        .is_err());
    server.abort();
    Ok(())
}

#[tokio::test]
async fn sdk_preset_updates_preserve_other_fields_and_count_archived_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager, &dir).await?;
    let blank = StartupChanges::default();
    let unused = client.create_preset("Unused", &blank).await?;
    client.delete_preset(unused).await?;
    assert!(client.update_preset(unused, Some("Stale"), &blank).await.is_err());
    assert!(client.preset_startup(unused).await.is_err());
    let key = client.create_preset("Desk", &blank).await?;
    client.call(json!({"method":"save","entity":"preset","id":key,"value":{
        "name":"Desk","privacy":{"cleanUtm":true},"startUrls":["https://example.org/private"]
    }})).await?;
    let options = ProfileOptions { preset_id: Some(key), ..Default::default() };
    let profile = client.create_profile_with("Inherited", &options).await?;
    let resize = StartupChanges { window_size: Some(WindowSize::Fixed(1100, 750)), ..Default::default() };
    let search = StartupChanges { search_provider: Some(SearchProvider::Brave), ..Default::default() };
    let (a, b) = tokio::join!(
        client.update_preset(key, Some("  Edited  "), &resize),
        client.update_preset(key, None, &search)
    );
    a?;
    b?;
    let info = client.preset_startup(key).await?;
    assert_eq!(info.name, "Edited");
    assert_eq!(info.window_size, Some([1100, 750]));
    assert_eq!(info.search_provider, "brave");
    assert_eq!((info.start_page_count, info.profile_count, info.archived_count), (1, 1, 0));
    let raw = client.call(json!({"method":"preset_startup","id":key})).await?;
    assert!(!raw.to_string().contains("private"));
    assert_eq!(client.state().await?["config"]["presets"][key.to_string()]["privacy"]["cleanUtm"], true);
    for changes in [
        json!({"startUrls":["file:///private.txt"]}), json!({"windowSize":[1,2]}),
        json!({"searchProvider":null}), json!({"unexpected":true}), json!({"isolatedWindow":false}),
    ] {
        assert!(client.call(json!({"method":"update_preset","id":key,"name":"Bad","changes":changes})).await.is_err());
    }
    assert!(client.update_preset(key, Some("  "), &blank).await.is_err());
    assert_eq!(client.preset_startup(key).await?, info);
    assert_eq!(client.profile_startup(profile).await?.window_size, info.window_size);
    client.archive_profiles(&[profile]).await?;
    let counts = client.preset_startup(key).await?;
    assert_eq!((counts.profile_count, counts.archived_count), (0, 1));
    assert!(client.delete_preset(key).await.is_err());
    server.abort();
    Ok(())
}

#[tokio::test]
async fn sdk_preset_pages_respect_isolated_profile_overrides() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager, &dir).await?;
    let key = client.create_preset("Shared", &StartupChanges::default()).await?;
    let profile = client.create_profile_with("Offline", &ProfileOptions {
        preset_id: Some(key), runtime: ProfileRuntime::Isolated, ..Default::default()
    }).await?;
    let pages = StartupChanges {
        start_urls: Some(StartPages::Urls(vec!["https://example.org/".into()])), ..Default::default()
    };
    assert!(client.update_preset(key, None, &pages).await.is_err());
    assert_eq!(client.preset_startup(key).await?.start_page_count, 0);
    client.update_startup(&[profile], &StartupChanges {
        start_urls: Some(StartPages::Urls(vec![])), ..Default::default()
    }).await?;
    assert_eq!(client.update_preset(key, None, &pages).await?.start_page_count, 1);
    assert_eq!(client.profile_startup(profile).await?.start_page_count, 0);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn sdk_startup_edits_are_atomic_and_preserve_unrelated_values() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let (client, server) = test_client(manager, &dir).await?;
    let missing = Uuid::new_v4();
    let saved = client
        .call(json!({"method":"save","entity":"preset","value":{
            "name":"Workspace","searchEngine":{"provider":"brave"},
            "windowSize":[1160,740],"startUrls":["https://example.org/private"]
        }}))
        .await?;
    let key: Uuid = serde_json::from_value(saved["id"].clone())?;
    let presets = client.list_presets().await?;
    assert_eq!(presets[0].id, None);
    assert!(presets
        .iter()
        .any(|row| row.id == Some(key) && row.name == "Workspace"));
    let mut options = ProfileOptions {
        preset_id: Some(key),
        ..Default::default()
    };
    let inherited = client.create_profile_with("Inherited", &options).await?;
    let info = client.profile_startup(inherited).await?;
    assert_eq!(info.preset_id, Some(key));
    assert_eq!(info.search_provider, "brave");
    assert_eq!(info.window_size, Some([1160, 740]));
    assert_eq!(info.start_page_count, 1);
    for command in [
        json!({"method":"list_presets"}),
        json!({"method":"profile_startup","id":inherited}),
    ] {
        assert!(!client.call(command).await?.to_string().contains("private"));
    }
    options.window_size = WindowSize::System;
    options.start_urls = Some(Vec::new());
    let system = client.create_profile_with("System", &options).await?;
    options.window_size = WindowSize::Fixed(1100, 700);
    let fixed = client.create_profile_with("Fixed", &options).await?;
    client
        .call(json!({"method":"save","entity":"preset","id":key,"value":{
            "name":"Workspace","searchEngine":{"provider":"yandex"},
            "windowSize":[1300,800],"startUrls":["https://example.org/1","https://example.org/2"]
        }}))
        .await?;
    let info = client.profile_startup(inherited).await?;
    assert_eq!(info.window_size, Some([1300, 800]));
    assert_eq!(info.start_page_count, 2);
    let info = client.profile_startup(system).await?;
    assert_eq!(info.search_provider, "yandex");
    assert_eq!(info.window_size, None);
    assert_eq!(info.start_page_count, 0);
    assert_eq!(
        client.profile_startup(fixed).await?.window_size,
        Some([1100, 700])
    );
    client.archive_profiles(&[fixed]).await?;
    assert!(client.profile_startup(fixed).await.is_err());
    let updates = StartupChanges {
        isolated_window: None,
        window_size: Some(WindowSize::Fixed(1010, 727)),
        start_urls: Some(StartPages::Urls(vec!["http://localhost/private".into()])),
        search_provider: Some(SearchProvider::DuckDuckGo),
    };
    assert_eq!(
        json!(updates),
        json!({"windowSize":[1010,727],"startUrls":["http://localhost/private"],"searchProvider":"duckduckgo"})
    );
    for ids in [
        vec![],
        vec![inherited, inherited],
        vec![inherited, missing],
        vec![inherited, fixed],
    ] {
        assert!(client.update_startup(&ids, &updates).await.is_err());
        assert_eq!(
            client.profile_startup(inherited).await?.window_size,
            Some([1300, 800])
        );
    }
    let offline = client
        .create_profile_with(
            "Offline",
            &ProfileOptions {
                preset_id: Some(key),
                runtime: ProfileRuntime::Isolated,
                isolated_window: true,
                start_urls: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
    assert!(client.profile_startup(offline).await?.isolated_window);
    assert!(client.list_profiles().await?.iter().any(|row| row.id == offline && row.isolated_window));
    assert!(client.create_profile_with("Invalid", &ProfileOptions {
        isolated_window: true, ..Default::default()
    }).await.is_err());
    let hide = StartupChanges { isolated_window: Some(false), ..Default::default() };
    assert!(client.update_startup(&[offline, system], &hide).await.is_err());
    assert!(client.profile_startup(offline).await?.isolated_window);
    assert!(client.call(json!({"method":"update_startup","ids":[offline],
        "changes":{"isolatedWindow":null}})).await.is_err());
    assert_eq!(client.update_startup(&[offline], &hide).await?, 1);
    assert!(!client.profile_startup(offline).await?.isolated_window);
    let reset = StartupChanges {
        isolated_window: None,
        window_size: Some(WindowSize::Inherit),
        search_provider: Some(SearchProvider::Inherit),
        start_urls: Some(StartPages::Inherit),
    };
    assert_eq!(
        json!(reset),
        json!({"windowSize":"inherit","searchProvider":"inherit","startUrls":"inherit"})
    );
    let before = client.state().await?["config"].clone();
    assert!(client
        .update_startup(&[inherited, offline], &updates)
        .await
        .is_err());
    assert!(client
        .update_startup(&[system, offline], &reset)
        .await
        .is_err());
    for changes in [
        json!({}),
        json!({"searchProvider":"unknown"}),
        json!({"windowSize":null,"startUrls":[]}),
        json!({"windowSize":[1,2]}),
        json!({"startUrls":["file:///private.txt"]}),
        json!({"startUrls":"system"}),
        json!({"runtime":"local","startUrls":[]}),
        json!({"searchProvider":{"custom":{"name":"Bad","url":"https://example.org/"}}}),
    ] {
        let err = client
            .call(json!({"method":"update_startup","ids":[system],"changes":changes}))
            .await
            .unwrap_err();
        assert!(!err.to_string().contains("private"));
    }
    assert_eq!(client.state().await?["config"], before);
    assert_eq!(
        client
            .update_startup(&[inherited, system], &updates)
            .await?,
        2
    );
    let custom = StartupChanges {
        search_provider: Some(SearchProvider::Custom {
            name: "Local".into(),
            url: "http://localhost/private?query={!query}".into(),
        }),
        ..Default::default()
    };
    assert_eq!(client.update_startup(&[system], &custom).await?, 1);
    let info = client.profile_startup(system).await?;
    assert_eq!(info.preset_id, Some(key));
    assert_eq!(info.search_provider, "custom");
    assert_eq!(info.window_size, Some([1010, 727]));
    assert_eq!(info.start_page_count, 1);
    assert!(!json!(info).to_string().contains("private"));
    let clear = StartupChanges {
        window_size: Some(WindowSize::System),
        start_urls: Some(StartPages::Urls(vec![])),
        ..Default::default()
    };
    assert_eq!(client.update_startup(&[system, offline], &clear).await?, 2);
    assert_eq!(
        client.profile_startup(system).await?.search_provider,
        "custom"
    );
    assert_eq!(client.profile_startup(offline).await?.window_size, None);
    assert_eq!(
        client.update_startup(&[system, inherited], &reset).await?,
        2
    );
    assert_eq!(
        client.profile_startup(system).await?.search_provider,
        "yandex"
    );
    assert_eq!(
        client.profile_startup(inherited).await?.window_size,
        Some([1300, 800])
    );
    assert_eq!(client.profile_startup(system).await?.start_page_count, 2);
    let oversized = StartupChanges {
        start_urls: Some(StartPages::Urls(vec![format!(
            "http://localhost/{}",
            "a".repeat(1024 * 1024)
        )])),
        ..Default::default()
    };
    let err = client
        .update_startup(&[inherited, system], &oversized)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Слишком много данных"));
    let search_only = StartupChanges {
        search_provider: Some(SearchProvider::Brave),
        ..Default::default()
    };
    let ids = [inherited, system];
    let (first, second) = tokio::try_join!(
        client.update_startup(&ids, &search_only),
        client.update_startup(&ids, &clear)
    )?;
    assert_eq!((first, second), (2, 2));
    for id in ids {
        let info = client.profile_startup(id).await?;
        assert_eq!(info.search_provider, "brave");
        assert_eq!(info.window_size, None);
        assert_eq!(info.start_page_count, 0);
    }
    server.abort();
    Ok(())
}

#[tokio::test]
async fn catalog_filters_profile_metadata_without_exposing_private_fields() -> Result<()> {
    use hutr_browser::sdk::CatalogFilter;

    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let pinned = manager.save("profile", None, json!({
        "name":"Яндекс Почта",
        "settings":{"startUrls":["https://example.org/private"]},
        "organization":{"folder":"Работа","tags":["Web","Почта"],"pinned":true,"note":"Только для меня"}
    }))?;
    let (client, server) = test_client(manager, &dir).await?;
    let isolated = client.create_profile("Alpha", ProfileRuntime::Isolated).await?;
    let rows = client.profile_catalog(&CatalogFilter::default()).await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].profile.id, pinned);
    assert_eq!(rows[1].profile.id, isolated);
    assert!(rows[1].folder.is_empty() && !rows[1].pinned);
    assert!(rows.iter().all(|row| row.archived_at.is_none()));
    let mut filter = CatalogFilter {
        query: "WEB янд".into(),
        folder: Some(" рАбОта ".into()),
        tags: vec!["почта".into(), " web ".into()],
        pinned: Some(true),
        runtime: Some(ProfileRuntime::Local),
        open: Some(false),
        webdriver: Some(false),
        ..Default::default()
    };
    assert_eq!(client.profile_catalog(&filter).await?, rows[..1]);
    filter.tags.push("NEW".into());
    assert!(client.profile_catalog(&filter).await?.is_empty());
    let by_id = CatalogFilter {
        query: isolated.to_string(),
        folder: Some(String::new()),
        ..Default::default()
    };
    assert_eq!(client.profile_catalog(&by_id).await?, rows[1..]);
    let response = client.call(json!({"method":"profile_catalog"})).await?;
    for key in ["Только для меня","private","note","settings","proxies","journal"] {
        assert!(!response.to_string().contains(key));
    }
    for key in ["Только", "example.org"] {
        let filter = CatalogFilter {query:key.into(), ..Default::default()};
        assert!(client.profile_catalog(&filter).await?.is_empty());
    }
    for invalid in [json!({"typo":true}),json!({"tags":[" "]}), json!({"query":"я".repeat(257)})] {
        assert!(client.call(json!({"method":"profile_catalog","filter":invalid})).await.is_err());
    }
    client.archive_profiles(&[pinned]).await?;
    assert_eq!(client.profile_catalog(&Default::default()).await?, rows[1..]);
    let archive = CatalogFilter {archived:true, pinned:Some(true), ..Default::default()};
    let hidden = client.profile_catalog(&archive).await?;
    assert_eq!(hidden.len(), 1);
    assert!(hidden[0].archived_at.is_some_and(|time| time > 0));
    assert_eq!(hidden[0].profile.id, pinned);
    client.restore_profiles(&[pinned]).await?;
    assert_eq!(client.profile_catalog(&Default::default()).await?, rows);
    server.abort();
    Ok(())
}
