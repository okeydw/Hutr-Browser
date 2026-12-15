use super::*;
use crate::engine::Cdp;

#[test]
fn history_handles_both_boundaries_and_same_url_entries() -> Result<()> {
    let mut history = json!({"currentIndex":0,"entries":[{"id":11,"url":"http://localhost/"},{"id":42,"url":"http://localhost/"}]});
    assert_eq!(entry(&history, -1)?, None);
    assert_eq!(entry(&history, 1)?, Some(42));
    history["currentIndex"] = json!(1);
    assert_eq!(entry(&history, 1)?, None);
    assert_eq!(entry(&history, -1)?, Some(11));
    assert_eq!(entry(&history, 0)?, Some(42));
    assert!(entry(&Value::Null, 0).is_err());
    Ok(())
}

#[test]
fn load_strategy_matches_document_readiness() {
    for (name, interactive, loading) in [
        ("normal", false, false),
        ("eager", true, false),
        ("none", true, true),
    ] {
        let strategy: PageLoadStrategy = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(json!(strategy), name);
        assert!(strategy.ready(&json!("complete")));
        assert_eq!(strategy.ready(&json!("interactive")), interactive);
        assert_eq!(strategy.ready(&json!("loading")), loading);
    }
    assert!(serde_json::from_value::<PageLoadStrategy>(json!("fast")).is_err());
}

#[tokio::test]
async fn nonblocking_commands_do_not_leave_pending_replies() -> Result<()> {
    let (cdp, mut reader) = Cdp::channel();
    cdp.send_without_reply("tab", "Page.reload", json!({}))
        .await?;
    let bytes = reader.recv().await.unwrap();
    let command: Value = serde_json::from_slice(bytes.strip_suffix(&[0]).unwrap())?;
    assert_eq!(command["sessionId"], "tab");
    assert_eq!(command["method"], "Page.reload");
    assert!(cdp.pending.lock().unwrap().is_empty());
    cdp.receive(json!({"id":command["id"],"result":{}}));
    assert!(cdp.pending.lock().unwrap().is_empty());
    cdp.closed.send_replace(true);
    assert!(cdp
        .send_without_reply("tab", "Page.reload", json!({}))
        .await
        .is_err());
    Ok(())
}
