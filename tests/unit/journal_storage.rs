use super::*;
use serde_json::json;

fn sample() -> Value {
    json!({
        "id":Uuid::new_v4(), "time":1704067199, "type":"run.state.changed",
        "details":{"profileId":Uuid::new_v4(),"scenarioId":Uuid::new_v4(),"id":Uuid::new_v4(),
                   "state":"failed","step":0,"total":2}
    })
}

#[test]
fn restart_and_multiple_writers_keep_only_typed_metadata() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hutr.db");
    let store = Store::open(&path)?;
    let writer = Journal::new();
    let mut event = sample();
    event["details"]["error"] = json!("sensitive-text");
    event["details"]["results"] = json!(["sensitive-text"]);
    event["details"]["profileName"] = json!("sensitive-text");
    event["url"] = json!("sensitive-text");
    writer.record(&store, &event);
    let (active, incomplete) = writer.snapshot(&store)?;
    assert!(!incomplete);
    assert_eq!(active[0]["currentInstance"], true);
    assert_eq!(active[0]["dateUtc"], "31.12.2023");
    assert!(active[0].get("writer").is_none());
    let other = Store::open(&path)?;
    let other_writer = Journal::new();
    let mut second = sample();
    second["time"] = json!(1704067200);
    other_writer.record(&other, &second);
    let (shared, incomplete) = writer.snapshot(&store)?;
    assert!(!incomplete);
    assert_eq!(shared.len(), 2);
    assert_eq!(shared[1]["dateUtc"], "01.01.2024");
    assert_eq!(shared[1]["currentInstance"], false);
    assert_eq!(other_writer.snapshot(&other)?.0[1]["currentInstance"], true);
    drop(store);
    drop(other);
    let reopened = Store::open(&path)?;
    let saved = reopened.activity(CATEGORY)?;
    assert!(!json!(saved).to_string().contains("sensitive-text"));
    let (rows, incomplete) = Journal::new().snapshot(&reopened)?;
    assert!(!incomplete);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], event["id"]);
    assert_eq!(
        rows[0]["details"]["scenarioId"],
        event["details"]["scenarioId"]
    );
    assert_eq!(rows[1]["id"], second["id"]);
    assert!(rows.iter().all(|row| row["currentInstance"] == false));
    Ok(())
}

#[test]
fn malformed_rows_and_untrusted_fields_do_not_reach_the_launcher() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("hutr.db"))?;
    let writer = Journal::new();
    let mut event = sample();
    event["details"]["state"] = json!("sensitive-value");
    writer.record(&store, &event);
    assert!(store.activity(CATEGORY)?.is_empty());
    writer.record(&store, &sample());
    store.0.lock().unwrap().execute(
        "INSERT INTO activity(category,json) VALUES ('journal', 'bad json')",
        [],
    )?;
    let (rows, incomplete) = Journal::new().snapshot(&store)?;
    assert!(incomplete);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["details"]["state"], "failed");
    Ok(())
}

#[test]
fn transient_write_error_keeps_pending_events_in_order() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("hutr.db"))?;
    let writer = Journal::new();
    let first = sample();
    let pending = sample();
    let last = sample();
    writer.record(&store, &first);
    store
        .0
        .lock()
        .unwrap()
        .execute_batch("PRAGMA query_only=ON")?;
    writer.record(&store, &pending);
    let (rows, incomplete) = writer.snapshot(&store)?;
    assert!(incomplete);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["pending"], true);
    store
        .0
        .lock()
        .unwrap()
        .execute_batch("PRAGMA query_only=OFF")?;
    writer.record(&store, &last);
    let (rows, incomplete) = writer.snapshot(&store)?;
    assert!(!incomplete);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["id"], first["id"]);
    assert_eq!(rows[1]["id"], pending["id"]);
    assert_eq!(rows[2]["id"], last["id"]);
    assert!(rows[1].get("pending").is_none());
    Ok(())
}

#[test]
fn closing_flushes_recovered_storage_without_a_new_event() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("hutr.db"))?;
    let writer = Journal::new();
    assert!(writer.snapshot(&store)?.0.is_empty());
    store
        .0
        .lock()
        .unwrap()
        .execute_batch("PRAGMA query_only=ON")?;
    let pending = sample();
    writer.record(&store, &pending);
    assert!(writer.snapshot(&store)?.1);
    assert!(writer.flush(&store).is_err());
    store
        .0
        .lock()
        .unwrap()
        .execute_batch("PRAGMA query_only=OFF")?;
    writer.flush(&store)?;
    writer.flush(&store)?;
    let (rows, incomplete) = writer.snapshot(&store)?;
    assert!(!incomplete);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], pending["id"]);
    assert_eq!(writer.snapshot(&store)?.0, rows);
    Ok(())
}

#[test]
fn corrupt_checkpoint_does_not_block_recovery_of_other_runs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("hutr.db"))?;
    let journal = Journal::new();
    let profile = Uuid::new_v4();
    let run = Uuid::new_v4();
    std::fs::create_dir_all(dir.path().join("profiles").join(profile.to_string()))?;
    drop(journal.begin_run(&store, dir.path(), profile, run, Uuid::new_v4(), 1704067199, 2)?);
    store.0.lock().unwrap().execute(
        "INSERT INTO active_runs VALUES (?1, 'bad-id', 'untrusted', 'bad-writer', 1, 0, 3)",
        [Uuid::new_v4().to_string()],
    )?;
    let next = Journal::new();
    next.recover(&store, dir.path(), 1704067300)?;
    let (events, incomplete) = next.snapshot(&store)?;
    assert!(incomplete);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["details"]["id"], json!(run));
    assert_eq!(events[0]["details"]["state"], "interrupted");
    assert!(!events[0].to_string().contains("untrusted"));
    Ok(())
}
