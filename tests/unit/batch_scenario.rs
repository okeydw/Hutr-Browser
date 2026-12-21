use super::*;

fn form_scenario(manager: &Manager, name: &str) -> Result<Uuid> {
    manager.save("scenario", None, json!({"name":name, "steps":[
        {"action":"wait","selector":"#city"},
        {"action":"fill","selector":"#city","template":true,"value":"{{city}}"},
        {"action":"check","selector":"p","condition":"text_equals","template":true,"expected":"{{city}}"}
    ]}))
}

#[tokio::test]
async fn batch_start_scenario_validates_before_opening_and_resets_inputs() -> Result<()> {
    for (width, height, light) in [(850., 560., false), (1200., 800., true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let profile = manager.save("profile", None, json!({"name":"Форма"}))?;
        let first = form_scenario(&manager, "Проверка формы")?;
        let second = form_scenario(&manager, "Копия формы")?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.app.selected.insert(profile);
        panel.click("Со сценарием");
        panel.click("Выберите сценарий");
        panel.click("Проверка формы   ·");
        panel.click("Запустить   ·   1");
        assert!(visible(&mut panel, "Заполните переменную city"));
        assert!(panel.app.job.is_none());
        assert_eq!(manager.state()?["sessions"], json!({}));
        panel.click("Значение для city");
        panel.draw(vec![Event::Text("Омск".into())]);
        panel.click("Проверка формы");
        panel.click("Копия формы   ·");
        for _ in 0..4 {
            panel.draw(vec![]);
        }
        assert!(visible(&mut panel, "Значение для city"));
        assert!(!visible(&mut panel, "Омск"));
        manager.save(
            "scenario",
            Some(second),
            json!({"name":"Новая версия","steps":[{"action":"read","selector":"p"}]}),
        )?;
        panel.app.sync();
        panel.draw(vec![]);
        assert!(visible(
            &mut panel,
            "Сценарий изменён или удалён. Выберите его заново."
        ));
        assert!(visible(&mut panel, "Выберите сценарий"));
        panel.click("Отмена");
        assert!(panel.app.batch_scenario.is_none());
        assert!(panel.app.selected.contains(&profile));
        assert_eq!(manager.state()?["sessions"], json!({}));
        assert_eq!(
            manager.state()?["config"]["scenarios"][first.to_string()]["steps"][1]["value"],
            "{{city}}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn batch_start_scenario_rejects_changes_after_confirmation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let profile = manager.save("profile", None, json!({"name":"Форма"}))?;
    let scenario = form_scenario(&manager, "Город")?;
    let values = [("city".to_owned(), "Пермь".to_owned())].into();
    let (_, task) = batch_start::Review::start(
        &manager.state()?,
        vec![profile],
        &Context::default(),
        Some((scenario, values)),
    );
    let mut edited = manager.state()?["config"]["scenarios"][scenario.to_string()].clone();
    edited["steps"][1]["selector"] = json!("#other");
    manager.save("scenario", Some(scenario), edited)?;
    let error = dispatch(manager.clone(), task).await.unwrap_err();
    assert!(error.to_string().contains("Сценарий изменён"), "{error}");
    assert_eq!(manager.state()?["sessions"], json!({}));
    assert_eq!(manager.state()?["journal"], json!([]));
    Ok(())
}

#[tokio::test]
async fn batch_start_scenario_separates_window_errors_and_run_failures() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 3)?;
    let first = manager.save("profile", None, json!({"name":"Первый"}))?;
    let second = manager.save("profile", None, json!({"name":"Второй"}))?;
    let third = manager.save("profile", None, json!({"name":"Третий"}))?;
    let scenario = form_scenario(&manager, "Заполнение")?;
    let run = Uuid::new_v4();
    let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Profiles)?;
    let (mut review, _) = batch_start::Review::start(
        &panel.app.state,
        vec![first, second, third],
        &panel.ctx,
        Some((scenario, Default::default())),
    );
    review.finish(&json!({"profiles":[
        {"id":first,"state":"running","run":run},
        {"id":second,"state":"running","alreadyRunning":true,"scenarioError":"Уже открыт"},
        {"id":third,"state":"cancelled"}
    ]}))?;
    panel.app.state["runs"] =
        json!([{"id":run,"profileId":first,"state":"running","step":0,"total":3}]);
    panel.app.batch_start = Some(review);
    for _ in 0..4 {
        panel.draw(vec![]);
    }
    assert!(visible(&mut panel, "Выполняется"));
    assert!(visible(&mut panel, "В работе"));
    assert!(visible(&mut panel, "Ошибок сценария"));
    assert!(visible(&mut panel, "Сценарий не запущен. Уже открыт"));
    panel.app.state["runs"][0]["state"] = json!("failed");
    assert!(visible(&mut panel, "Ошибка"));
    panel.click("Выделить с ошибками");
    assert_eq!(panel.app.selected, [first, second].into_iter().collect());
    Ok(())
}

#[tokio::test]
#[ignore = "uses temporary headless Chromium profiles and a local form"]
async fn batch_start_scenario_launcher_runs_only_closed_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 3)?;
    let file = dir.path().join("form.html");
    std::fs::write(
        &file,
        r#"<!doctype html><meta charset="utf-8"><input id="city"
        oninput="document.querySelector('p').textContent=this.value"><p>Исходный текст</p>"#,
    )?;
    hutr_core::homepage::Home::File.save(dir.path(), Some(&file))?;
    let existing = manager.save("profile", None, json!({"name":"Открытая форма"}))?;
    let one = manager.save("profile", None, json!({"name":"Альфа"}))?;
    let two = manager.save("profile", None, json!({"name":"Бета"}))?;
    let scenario = form_scenario(&manager, "Проверка формы")?;
    let result = async {
        manager.start(existing, true).await?;
        let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.app.selected.extend([one, existing, two]);
        panel.click("Со сценарием");
        panel.click("Выберите сценарий");
        panel.click("Проверка формы   ·");
        panel.click("Значение для city");
        panel.draw(vec![Event::Text("Томск".into())]);
        panel.click("Запустить   ·   2");
        assert!(panel.app.job.is_some());
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            loop {
                panel.draw(vec![]);
                if panel.app.job.is_none() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            }
        })
        .await?;
        assert!(panel.app.error.is_none(), "{:?}", panel.app.error);
        assert!(panel.app.batch_scenario.is_none() && panel.app.batch_start.is_some());
        let snapshot = manager.state()?;
        let runs = snapshot["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        let mut expected = None;
        for run in runs {
            let id: Uuid = serde_json::from_value(run["id"].clone())?;
            let report = manager.get_run(id, 6000).await?;
            assert_eq!(report["state"], "completed", "{report}");
            assert_eq!(report["scenarioId"], json!(scenario));
            if report["profileId"] == json!(two) {
                expected = Some(id);
            }
        }
        for (profile, text) in [(one, "Томск"), (two, "Томск"), (existing, "Исходный текст")]
        {
            let read = serde_json::from_value(json!({"action":"read","selector":"p"}))?;
            assert_eq!(manager.execute(profile, None, read).await?, text);
        }
        panel.app.sync();
        assert!(!panel.app.state["journal"].to_string().contains("Томск"));
        assert!(visible(&mut panel, "Завершён"));
        panel.click("Подробнее");
        assert!(panel.app.batch_start.is_none());
        assert!(panel.app.page == Page::Runs);
        assert!(expected.is_some());
        assert_eq!(panel.app.journal.focus, expected);
        Ok::<_, anyhow::Error>(())
    }
    .await;
    manager.shutdown().await;
    result
}
