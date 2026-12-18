use super::*;

#[path = "batch_scenario.rs"]
mod scenario;

fn visible(panel: &mut Panel, title: &str) -> bool {
    panel.draw(vec![]).shapes.iter().any(|item| {
        matches!(
            &item.shape, Shape::Text(text) if text.galley.text() == title
        )
    })
}

fn check_action_bounds(panel: &mut Panel, labels: &[&str]) {
    let output = panel.draw(vec![]);
    let mut previous: Vec<Rect> = Vec::new();
    for label in labels {
        let text = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == *label => {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                assert!(!t.galley.elided && s.clip_rect.contains_rect(rect), "{label}");
                Some(rect)
            }
            _ => None,
        }).unwrap_or_else(|| panic!("Missing {label}"));
        let button = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.rect.height() <= 62. && r.rect.contains_rect(text.expand(3.))
                && (r.rect.center().y - text.center().y).abs() < 1.5 => Some(r.rect),
            _ => None,
        }).unwrap_or_else(|| panic!("Outside button: {label}"));
        assert!(previous.iter().all(|other| !other.intersects(button)), "{label}");
        previous.push(button);
    }
}

#[tokio::test]
async fn batch_start_partial_failure_keeps_the_right_profile_selected() -> Result<()> {
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        let mut ids = Vec::new();
        for n in 0..5 {
            ids.push(manager.save(
                "profile",
                None,
                json!({"name":format!("Рабочий профиль {n}")}),
            )?);
        }
        panel.app.sync();
        let (mut review, _task) =
            batch_start::Review::start(&panel.app.state, ids.clone(), &panel.ctx, None);
        review.finish(&json!({"profiles":[
            {"id":ids[0],"state":"running","runtime":"local"},
            {"id":ids[1],"state":"running","alreadyRunning":true},
            {"id":ids[2],"state":"waiting_proxy"},
            {"id":ids[3],"error":"Достигнут лимит открытых профилей"},
            {"id":ids[4],"state":"cancelled"}
        ]}))?;
        panel.app.batch_start = Some(review);
        panel.draw(vec![]);
        panel.draw(vec![]);
        assert!(visible(&mut panel, "Результат запуска"));
        check_action_bounds(&mut panel, &["Готово", "Выделить с ошибками", "Выделить отменённые"]);
        panel.click("Выделить с ошибками");
        assert!(panel.app.batch_start.is_none());
        assert_eq!(panel.app.selected, [ids[3]].into_iter().collect());
    }
    Ok(())
}

#[tokio::test]
async fn select_cancelled_skips_reopened_and_archived_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 850., 560., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    let mut ids = Vec::new();
    for name in ["Запущен", "Отменён", "Снова открыт", "В архиве"] {
        ids.push(manager.save("profile", None, json!({"name":name}))?);
    }
    panel.app.sync();
    let (mut review, _task) = batch_start::Review::start(&panel.app.state, ids.clone(), &panel.ctx, None);
    review.finish(&json!({"profiles":[
        {"id":ids[0],"state":"running"},
        {"id":ids[1],"state":"cancelled"},
        {"id":ids[2],"state":"cancelled"},
        {"id":ids[3],"state":"cancelled"}
    ]}))?;
    panel.app.state["sessions"][ids[2].to_string()] = json!({"instanceId":Uuid::new_v4()});
    panel.app.state["config"]["profiles"].as_object_mut().unwrap().remove(&ids[3].to_string());
    panel.app.batch_start = Some(review);
    panel.click("Выделить отменённые");
    assert!(panel.app.batch_start.is_none());
    assert_eq!(panel.app.selected, [ids[1]].into_iter().collect());
    assert!(panel.app.job.is_none());
    Ok(())
}

#[tokio::test]
async fn failed_page_link_opens_the_right_profile_without_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let key = manager.save("preset", None, json!({
        "name":"Workspace","startUrls":["https://example.org/a","https://example.org/b"]
    }))?;
    let bad = manager.save("profile", None, json!({"name":"Copy","presetId":key}))?;
    let other = manager.save("profile", None, json!({"name":"Copy"}))?;
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        let (mut review, _) = batch_start::Review::start(
            &panel.app.state, vec![other, bad], &panel.ctx, None
        );
        review.finish(&json!({"profiles":[
            {"id":other,"state":"running"},
            {"id":bad,"stage":"start_urls","startPageNumber":2,"error":"Стартовая страница №2"}
        ]}))?;
        panel.app.batch_start = Some(review);
        panel.click("Проверить стартовые страницы");
        assert!(panel.app.batch_start.is_none());
        let editor = panel.app.editor.as_ref().unwrap();
        assert_eq!(editor.revision(), panel.app.form.initial);
        assert_eq!(editor.revision(), Editor::new(false, Some(bad),
            &panel.app.state["config"]["profiles"][bad.to_string()], None).revision());
        for _ in 0..15 {
            panel.draw(vec![]);
        }
        assert!(visible(&mut panel, "При запуске не открылась страница №2"));
        assert!(visible(&mut panel, "Изменить список из пресета"));
        panel.click("Отмена");
        assert!(panel.app.editor.is_none());
        assert_eq!(manager.profile_startup(bad)?.start_page_count, 2);
    }
    Ok(())
}

#[tokio::test]
async fn batch_start_cancellation_reaches_the_worker() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 850., 560., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    let ids = (0..50).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
    let (review, mut task) = batch_start::Review::start(&panel.app.state, ids.clone(), &panel.ctx, None);
    panel.app.batch_start = Some(review);
    let Rpc::StartBatch {
        observe: Some(ref mut observe),
        ..
    } = task
    else {
        unreachable!()
    };
    assert!(observe(&[]));
    assert!(observe(&[json!({"id":ids[0],"state":"running"})]));
    panel.draw(vec![]);
    panel.draw(vec![]);
    assert!(visible(&mut panel, "Открывается"));
    panel.click("Отменить очередь");
    assert!(!observe(&[
        json!({"id":ids[0],"state":"running"}),
        json!({"id":ids[1],"state":"running"})
    ]));
    Ok(())
}

#[tokio::test]
async fn batch_exit_confirmation_stops_queue_and_waits_for_current() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 850., 560., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    let ids = vec![Uuid::new_v4(), Uuid::new_v4()];
    let (review, mut task) =
        batch_start::Review::start(&panel.app.state, ids.clone(), &panel.ctx, None);
    panel.app.batch_start = Some(review);
    let (send, receiver) = mpsc::channel();
    panel.app.job = Some(PendingJob {
        opens_runs: false,
        creates_copy: false,
        keep_selection: false,
        receiver,
    });
    let request_close = |panel: &mut Panel| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, panel.screen)),
            ..Default::default()
        };
        input.viewports.get_mut(&ViewportId::ROOT).unwrap().events.push(ViewportEvent::Close);
        let output = panel.ctx.run(input, |ctx| panel.app.draw(ctx));
        assert!(output.viewport_output[&ViewportId::ROOT].commands.iter()
            .any(|c| matches!(c, ViewportCommand::CancelClose)));
    };
    request_close(&mut panel);
    panel.click("Отмена");
    assert!(!panel.app.confirm_close && !manager.closing());
    let Rpc::StartBatch { observe: Some(ref mut observe), .. } = task else {
        unreachable!()
    };
    assert!(observe(&[]));
    request_close(&mut panel);
    panel.draw(vec![]);
    panel.draw(vec![]);
    check_action_bounds(&mut panel, &["Отменить очередь и выйти"]);
    panel.click("Отменить очередь и выйти");
    assert!(panel.app.confirmed && manager.closing());
    assert!(!observe(&[json!({"id":ids[0],"state":"running"})]));
    request_close(&mut panel);
    assert!(visible(&mut panel, "Завершение работы"));
    send.send(Ok(json!({"profiles":[
        {"id":ids[0],"state":"running"}, {"id":ids[1],"state":"cancelled"}
    ]}))).unwrap();
    let output = panel.draw(vec![]);
    assert!(output.viewport_output[&ViewportId::ROOT].commands.iter()
        .any(|c| matches!(c, ViewportCommand::Close)));
    Ok(())
}

#[tokio::test]
async fn batch_start_cancel_does_not_attempt_remaining_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let c = Uuid::new_v4();
    let task = Rpc::StartBatch {
        ids: vec![a, a, b, c],
        scenario: None,
        expected_scenario: None,
        inputs: Default::default(),
        observe: Some(Box::new(|rows| rows.is_empty())),
    };
    let result = dispatch(manager.clone(), task).await?;
    let items = result["profiles"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["id"], json!(a));
    assert_eq!(items[0]["stage"], "profile");
    assert!(items[0].get("startPageNumber").is_none());
    assert!(items[0]["error"].as_str().unwrap().contains("не найден"));
    assert_eq!(items[1], json!({"id":b, "state":"cancelled"}));
    assert_eq!(items[2], json!({"id":c, "state":"cancelled"}));
    assert_eq!(manager.available_slots(), 1);
    Ok(())
}

#[tokio::test]
async fn batch_start_errors_reach_the_launcher() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(
        dir.path().into(),
        Some(dir.path().join("missing-chromium.exe")),
        true,
        1,
    )?;
    let mut panel = Panel::new(&manager, dir.path(), 850., 560., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    let id = manager.save("profile", None, json!({"name":"Проверка запуска"}))?;
    panel.app.sync();
    panel.app.selected.insert(id);
    panel.click("Открыть   ·   1");
    panel.wait_saved().await;
    assert!(visible(&mut panel, "Не открыт"));
    let event = &panel.app.state["journal"][0];
    assert_eq!(event["type"], "profile.start.failed");
    assert_eq!(event["details"], json!({"id":id,"stage":"chromium","webdriver":false}));
    assert!(!event.to_string().contains("missing-chromium.exe"));
    panel.click("Выделить с ошибками");
    assert!(panel.app.selected.contains(&id));
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium"]
async fn batch_start_cancellation_preserves_open_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 2)?;
    let first = manager.save("profile", None, json!({"name":"First profile"}))?;
    let next = manager.save("profile", None, json!({"name":"Queued profile"}))?;
    let result = dispatch(
        manager.clone(),
        Rpc::StartBatch {
            ids: vec![first, next],
            scenario: None,
            expected_scenario: None,
            inputs: Default::default(),
            observe: Some(Box::new(|rows| rows.is_empty())),
        },
    )
    .await;
    let snapshot = manager.state();
    manager.shutdown().await;
    let rows = &result?["profiles"];
    assert_eq!(rows[0]["state"], "running");
    assert_eq!(rows[1], json!({"id":next,"state":"cancelled"}));
    let sessions = &snapshot?["sessions"];
    assert_eq!(sessions.as_object().unwrap().len(), 1);
    assert_eq!(sessions[first.to_string()]["canShowWindow"], true);
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium and Hutr-Runtime"]
async fn batch_start_native_and_isolated() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 2)?;
    let local = manager.save("profile", None, json!({"name":"Local batch test"}))?;
    let isolated = manager.save(
        "profile",
        None,
        json!({"name":"Guest batch test","settings":{"runtime":"isolated"}}),
    )?;
    eprintln!("Disposable profile {isolated}");
    let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.app.selected.extend([local, isolated]);
    panel.click("Открыть   ·   2");
    for _ in 0..900 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        panel.draw(vec![]);
        if panel.app.job.is_none() {
            break;
        }
    }
    let snapshot = manager.state()?;
    manager.shutdown().await;
    assert!(panel.app.job.is_none() && panel.app.error.is_none());
    assert_eq!(
        snapshot["sessions"][local.to_string()]["canShowWindow"],
        true
    );
    assert_eq!(
        snapshot["sessions"][isolated.to_string()]["runtime"],
        "isolated"
    );
    assert_eq!(
        snapshot["sessions"][isolated.to_string()]["canShowWindow"],
        false
    );
    assert!(visible(&mut panel, "Результат запуска"));
    panel.click("Готово");
    assert!(panel.app.batch_start.is_none());
    Ok(())
}
