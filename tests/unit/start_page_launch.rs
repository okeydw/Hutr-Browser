use super::*;
use crate::engine::DriverCommand;
use hutr_core::homepage::Home;
use axum::{response::Html, routing::get, Router};
use tokio::time::{sleep, timeout};

#[tokio::test]
#[ignore = "uses a temporary headless Chromium and a delayed loopback page"]
async fn shutdown_while_batch_loads_start_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 2)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/hold", listener.local_addr()?);
    let arrived = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let gate = release.clone();
    let signal = arrived.clone();
    let pages = Router::new().route("/hold", get(move || async move {
        signal.notify_one();
        gate.notified().await;
        Html("<title>Ready</title>")
    }));
    let server = tokio::spawn(async move { axum::serve(listener, pages).await });
    let first = manager.save("profile", None, json!({"name":"First","settings":{"startUrls":[url]}}))?;
    let next = manager.save("profile", None, json!({"name":"Next"}))?;
    let task = serde_json::from_value(json!({"method":"start_batch","ids":[first,next]}))?;
    let batch = tokio::spawn(crate::commands::dispatch(manager.clone(), task));
    timeout(Duration::from_secs(15), arrived.notified()).await?;
    assert!(manager.has_pending_start());
    let mut shutdown = Box::pin(manager.shutdown());
    assert!(timeout(Duration::from_millis(50), &mut shutdown).await.is_err());
    release.notify_one();
    timeout(Duration::from_secs(15), shutdown).await?;
    let rows = timeout(Duration::from_secs(5), batch).await???;
    server.abort();
    assert_eq!(rows["profiles"][0]["state"], "running");
    assert_eq!(rows["profiles"][1], json!({"id":next,"state":"cancelled"}));
    assert!(manager.snapshot_sessions().is_empty());
    assert_eq!(manager.available_slots(), 2);
    let events = manager.state()?["journal"].clone();
    assert_eq!(events.as_array().unwrap().len(), 2, "{events}");
    assert_eq!(events[0]["type"], "profile.started");
    assert_eq!(events[1]["type"], "profile.stopped");
    Ok(())
}

async fn expect_page(manager: &Arc<Manager>, id: Uuid, title: &str) -> Result<()> {
    manager.start(id, true).await?;
    let session = manager.session(id)?;
    let browser = &session.browser;
    timeout(Duration::from_secs(8), async {
        loop {
            if browser.driver_command(DriverCommand::Title).await.ok() == Some(json!(title)) {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .with_context(|| format!("Не открылась страница «{title}»"))?;
    ensure!(
        browser
            .driver_command(DriverCommand::Handles)
            .await?
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    Ok(())
}

#[tokio::test]
#[ignore = "uses a temporary headless Chromium and loopback pages"]
async fn launch_home_with_preset_and_capture_step() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let manager = Manager::open(data.into(), None, true, 1)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move {
        let pages = Router::new()
            .route("/default", get(|| async { Html("<title>Default</title>") }))
            .route("/preset", get(|| async { Html("<title>Preset</title>") }))
            .route("/profile", get(|| async { Html("<title>Profile</title>") }));
        axum::serve(listener, pages).await
    });
    let outcome = async {
        let src = data.join("Мой старт.html");
        std::fs::write(&src, "<!doctype html><meta charset=utf-8><title>Старт</title><style>body{background:#2155aa}</style><h1>Проверка</h1>")?;
        Home::File.save(data, Some(&src))?;
        let id = manager.save("profile", None, json!({"name":"Local"}))?;
        expect_page(&manager, id, "Старт").await?;
        let scenario = manager.save("scenario", None, json!({"name":"Capture","steps":[
            {"action":"read","selector":"h1"},{"action":"screenshot"}
        ]}))?;
        let run = manager.run(id, scenario, None)?;
        let finished = timeout(Duration::from_secs(8), async {
            loop {
                let snapshot = manager.runs.lock().unwrap()[&run].data.lock().unwrap().clone();
                if matches!(snapshot.state, "completed" | "failed" | "ambiguous") {
                    break snapshot;
                }
                sleep(Duration::from_millis(40)).await;
            }
        }).await?;
        ensure!(finished.state == "completed", "{:?}", finished.error);
        assert_eq!(finished.screenshot_steps, [1]);
        let png = PathBuf::from(finished.results[1]["path"].as_str().unwrap());
        assert_eq!(png.parent(), Some(data.join("screenshots").as_path()));
        let pixels = image::open(&png)?.into_rgb8();
        let center = pixels.get_pixel(pixels.width()/2, pixels.height()/2).0;
        assert_eq!(center, [33, 85, 170]);
        manager.stop(id).await?;
        Home::Website(format!("{base}/default")).save(data, None)?;
        expect_page(&manager, id, "Default").await?;
        manager.stop(id).await?;
        let preset = manager.save("preset", None, json!({"name":"Preset","startUrls":[format!("{base}/preset")]}))?;
        manager.save("profile", Some(id), json!({"name":"Local","presetId":preset}))?;
        expect_page(&manager, id, "Preset").await?;
        manager.stop(id).await?;
        manager.save("profile", Some(id), json!({"name":"Local","presetId":preset,"settings":{"startUrls":[format!("{base}/profile")]}}))?;
        expect_page(&manager, id, "Profile").await?;
        Ok::<_,anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    server.abort();
    outcome
}
