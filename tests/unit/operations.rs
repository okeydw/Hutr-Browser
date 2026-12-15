use super::*;

#[tokio::test]
async fn expired_results_leave_active_requests_intact() -> Result<()> {
    let registry = Registry::default();
    let id = Uuid::new_v4();
    let (writer, _) = watch::channel(Snapshot {
        finished: None,
        response: json!({"id":id,"state":"running"}),
    });
    registry.entries.lock().unwrap().insert(
        Uuid::new_v4(),
        Entry {
            id,
            digest: digest(&SHA256, b"example"),
            updates: writer.clone(),
        },
    );
    assert_eq!(registry.get(id, 1).await?["state"], "running");
    let wait = registry.get(id, 5000);
    let (_, ready) = tokio::join!(
        async {
            tokio::task::yield_now().await;
            writer.send_modify(|current| {
                current.finished = Some(Instant::now());
                current.response["state"] = json!("completed");
            });
        },
        wait
    );
    assert_eq!(ready?["state"], "completed");
    writer.send_modify(|current| current.finished = Some(Instant::now() - RETENTION));
    assert!(registry.get(id, 0).await.is_err());
    assert!(registry.entries.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_drains_accepted_requests_and_rejects_new_ones() -> Result<()> {
    let registry = Registry::default();
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let permit = registry.slots.clone().acquire_owned().await?;
    let mut shutdown = Box::pin(registry.shutdown());
    assert!(
        tokio::time::timeout(Duration::from_millis(5), &mut shutdown)
            .await
            .is_err()
    );
    assert!(registry
        .submit(
            manager,
            Uuid::new_v4(),
            json!({"method":"start","id":Uuid::new_v4()})
        )
        .is_err());
    drop(permit);
    tokio::time::timeout(Duration::from_secs(1), shutdown).await?;
    assert!(registry.slots.is_closed());
    Ok(())
}
