use super::*;
use hutr_browser::sdk::{JournalFilter, RunSnapshot, RunState};

fn marker(manager: &Manager, profile: Uuid, scenario: Uuid, run: Uuid) -> Result<std::fs::File> {
    std::fs::create_dir_all(manager.data.join("profiles").join(profile.to_string()))?;
    manager.journal.begin_run(
        &manager.store,
        &manager.data,
        profile,
        run,
        scenario,
        123,
        3,
    )
}

#[tokio::test]
async fn recovery_keeps_live_writer_and_restores_only_crashed_metadata_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let open = || Manager::open(dir.path().into(), None, true, 1);
    let first = open()?;
    let profile = first.save("profile", None, json!({"name":"Форма"}))?;
    let scenario = first.save(
        "scenario",
        None,
        json!({"name":"Проверка","steps":[
            {"action":"read","selector":"h1"},
            {"action":"wait","selector":"#loading"},
            {"action":"read","selector":"p"}
        ]}),
    )?;
    let run = Uuid::new_v4();
    let lease = marker(&first, profile, scenario, run)?;
    first.event(
        "run.step.finished",
        json!({"profileId":profile, "id":run, "scenarioId":scenario,
        "step":0, "total":3, "skipped":false, "results":["private input"]}),
    );
    for _ in 0..155 {
        first.event("profile.stopped", json!({"id":Uuid::new_v4()}));
    }
    let concurrent = open()?;
    assert!(concurrent.get_run(run, 0).await.is_err());
    assert!(concurrent.state()?["runs"].as_array().unwrap().is_empty());
    assert!(marker(&concurrent, profile, scenario, Uuid::new_v4()).is_err());
    drop(lease);
    drop(first);
    let second = open()?;
    let row = tokio::time::timeout(Duration::from_secs(2), second.get_run(run, 30000)).await??;
    let snapshot: RunSnapshot = serde_json::from_value(row.clone())?;
    assert_eq!(snapshot.state, RunState::Interrupted);
    assert_eq!(
        (snapshot.id, snapshot.profile_id, snapshot.scenario_id),
        (run, profile, scenario)
    );
    assert_eq!(
        (snapshot.started_at, snapshot.step, snapshot.total),
        (123, 1, 3)
    );
    assert!(snapshot.results.is_empty() && snapshot.screenshot_steps.is_empty());
    assert!(second.control(run, Control::Retry).is_err());
    assert!(second.control(run, Control::Continue).is_err());
    let state = second.state()?;
    assert_eq!(state["runs"], json!([row]));
    assert_eq!(state["sessions"], json!({}));
    assert!(!state.to_string().contains("private input"));
    assert_eq!(state["journal"].as_array().unwrap().len(), 150);
    let filter = JournalFilter {
        run_id: Some(run),
        ..Default::default()
    };
    let events = second.journal_events(filter.clone())?;
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    assert_eq!(events["events"][0]["currentInstance"], false);
    assert_eq!(events["events"][0]["details"]["state"], "interrupted");
    assert_eq!(concurrent.journal_events(filter.clone())?, events);
    let third = open()?;
    assert_eq!(third.journal_events(filter)?, events);
    assert_eq!(third.get_run(run, 0).await?, row);
    Ok(())
}

#[tokio::test]
async fn recovery_does_not_flag_normal_terminal_states() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let profile = Uuid::new_v4();
    let scenario = Uuid::new_v4();
    for state in ["completed", "cancelled", "failed"] {
        let run = Uuid::new_v4();
        let lease = marker(&manager, profile, scenario, run)?;
        manager.event(
            "run.state.changed",
            json!({"profileId":profile,"scenarioId":scenario,
            "id":run,"state":state,"step":1,"total":3}),
        );
        drop(lease);
    }
    drop(manager);
    let reopened = Manager::open(dir.path().into(), None, true, 1)?;
    let state = reopened.state()?;
    assert_eq!(state["journal"].as_array().unwrap().len(), 3);
    assert!(state["runs"].as_array().unwrap().is_empty());
    Ok(())
}

#[test]
fn recovery_before_reusing_a_profile_keeps_the_new_run_live() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let profile = Uuid::new_v4();
    let scenario = Uuid::new_v4();
    let run = Uuid::new_v4();
    drop(marker(&manager, profile, scenario, run)?);
    let next = Uuid::new_v4();
    let _lease = marker(&manager, profile, scenario, next)?;
    let reopened = Manager::open(dir.path().into(), None, true, 1)?;
    let state = reopened.state()?;
    assert_eq!(state["runs"].as_array().unwrap().len(), 1);
    assert_eq!(state["runs"][0]["id"], json!(run));
    assert_eq!(state["runs"][0]["name"], "Удалённый сценарий");
    assert_eq!(state["journal"][0]["details"]["id"], json!(run));
    Ok(())
}
