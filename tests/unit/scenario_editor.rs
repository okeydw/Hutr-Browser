use super::*;
use tokio::time::{sleep, timeout, Duration};

#[tokio::test]
async fn template_option_preserves_existing_braces_until_enabled() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("scenario", None, json!({
        "name":"Тест формы", "steps":[{"action":"fill","selector":"#city","value":"{{city}}"}]
    }))?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Scenarios)?;
    for enabled in [true, false] {
        panel.click("Тест формы");
        panel.click("Подставлять переменные");
        panel.click("Сохранить");
        panel.wait_saved().await;
        let value = manager.state()?["config"]["scenarios"][id.to_string()].clone();
        assert_eq!(value["steps"][0]["template"] == true, enabled);
        assert_eq!(value["steps"][0]["value"], "{{city}}");
        assert_eq!(manager.list_scenarios()?[0].inputs.len(), usize::from(enabled));
    }
    Ok(())
}

#[tokio::test]
#[ignore = "uses a temporary headless Chromium and a local HTML form"]
async fn launcher_binds_one_input_to_multiple_steps() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let file = dir.path().join("test.html");
    std::fs::write(&file, r#"<!doctype html><meta charset="utf-8"><input id="city"
        oninput="document.querySelector('p').textContent=this.value"><p></p>"#)?;
    crate::homepage::Home::File.save(dir.path(), Some(&file))?;
    let id = manager.save("profile", None, json!({"name":"Окно теста"}))?;
    let scenario = manager.save("scenario", None, json!({"name":"Тест формы","steps":[
        {"action":"fill","selector":"#city","value":"{{city}}","template":true},
        {"action":"check","condition":"text_equals","selector":"p","expected":"{{city}}","template":true}
    ]}))?;
    manager.start(id,true).await?;
    let result = async {
        let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Scenarios)?;
        panel.click("Запустить");
        panel.click("Выберите профиль");
        panel.click("Окно теста");
        for _ in 0..100 {
            panel.draw(vec![]);
            if panel.app.job.is_none() {
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
        for _ in 0..3 { panel.draw(vec![]); }
        let output = panel.draw(vec![]);
        let count = output.shapes.iter().filter(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == "Значение для city")).count();
        assert_eq!(count,1);
        panel.click("Значение для city");
        panel.draw(vec![Event::Text("Омск".into())]);
        panel.click("Запустить");
        panel.wait_saved().await;
        let run = wait_run(&manager,None,"completed").await?;
        assert_eq!(run["scenarioId"],json!(scenario));
        assert_eq!(run["results"].as_array().unwrap().len(),2);
        assert!(!manager.state()?.to_string().contains("Омск"));
        Ok::<_,anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    result
}

#[tokio::test]
async fn scenario_edit_script_and_timeout() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let script = manager.save(
        "script",
        None,
        json!({"name":"Чтение заголовка","phase":"manual","enabled":true,
        "source":"return document.title","allowedOrigins":["http://localhost:8000"]}),
    )?;
    let id = manager.save(
        "scenario",
        None,
        json!({"name":"Мой тест","steps":[{"action":"open","url":"http://localhost:8000/"}]}),
    )?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 860., false, Page::Scenarios)?;
    panel.click("Мой тест");
    panel.click("Открыть страницу");
    panel.click("Выполнить JS-скрипт");
    panel.click("Выберите скрипт");
    panel.click("Чтение заголовка");
    panel.click("По умолчанию");
    panel.draw(vec![Event::Text("3000".into())]);
    panel.click("{\"title\"");
    panel.draw(vec![Event::Text(r#"{"x":5}"#.into())]);
    panel.click("Сохранить");
    panel.wait_saved().await;
    let step = json!({"action":"script","id":script,"args":{"x":5},"timeout_ms":3000});
    assert_eq!(
        manager.state()?["config"]["scenarios"][id.to_string()]["steps"][0],
        step
    );
    panel.click("Мой тест");
    panel.click("Сохранить");
    panel.wait_saved().await;
    assert_eq!(
        manager.state()?["config"]["scenarios"][id.to_string()]["steps"][0],
        step
    );
    Ok(())
}

#[test]
fn scenario_legacy_data_and_invalid_timeout() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let steps = json!([
        {"action":"open","url":"http://localhost/"},
        {"action":"wait","selector":"#status","timeout_ms":1200},
        {"action":"click","selector":"testid=go","timeoutMs":3000},
        {"action":"fill","selector":"#text","value":""},
        {"action":"read","selector":"#text"},
        {"action":"screenshot"}
    ]);
    let id = manager.save(
        "scenario",
        None,
        json!({"name":"Старый формат","steps":steps}),
    )?;
    for bad in [
        json!({"action":"wait","selector":"#status","timeout_ms":0}),
        json!({"action":"read","selector":"#status","timeoutMs":60001}),
        json!({"action":"click","selector":"testid="}),
        json!({"action":"wait","selector":"role=button"}),
        json!({"action":"read","selector":"role=button:   "}),
        json!({"action":"fill","selector":"role=:Город","value":"Омск"}),
        json!({"action":"check","selector":"#status","condition":"invalid"}),
        json!({"action":"check","selector":"#status","condition":"text_equals"}),
        json!({"action":"check","selector":"#status","condition":"text_contains","expected":" "}),
        json!({"action":"check","selector":"#status","condition":"visible","expected":"ignored"}),
        json!({"action":"check","selector":"#status","condition":"text_equals","expected":"a".repeat(4001)}),
    ] {
        assert!(manager
            .save("scenario", Some(id), json!({"name":"bad","steps":[bad]}))
            .is_err());
    }
    drop(manager);
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let saved = manager.state()?["config"]["scenarios"][id.to_string()].clone();
    assert_eq!(saved["steps"][1]["timeout_ms"], 1200);
    assert_eq!(saved["steps"][2]["timeout_ms"], 3000);
    let form = records::Record::new(records::Kind::Scenario, Some(id), &saved);
    let Rpc::Save { value, .. } = form.task(false)? else {
        anyhow::bail!("Expected scenario save");
    };
    assert_eq!(value, saved);
    Ok(())
}

#[tokio::test]
async fn scenario_check_can_be_edited_and_duplicated() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("scenario", None, json!({
        "name":"Статус формы","steps":[{"action":"wait","selector":"testid=status","timeout_ms":3000}]
    }))?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 860., false, Page::Scenarios)?;
    panel.click("Статус формы");
    panel.click("Дождаться элемента");
    panel.click("Проверить условие");
    panel.click("Элемент виден");
    panel.click("Текст содержит фразу");
    panel.click("Например, Готово");
    panel.draw(vec![Event::Text("Сохранено".into())]);
    panel.click("Дублировать");
    let Rpc::Save { value, .. } = panel.app.record.as_ref().unwrap().task(false)? else {
        anyhow::bail!("Expected scenario save");
    };
    assert_eq!(value["steps"].as_array().unwrap().len(), 2);
    panel.click("Сохранить");
    assert!(panel.app.job.is_some(), "First save: {:?}", panel.app.error);
    panel.wait_saved().await;
    let step = json!({"action":"check","selector":"testid=status","condition":"text_contains",
        "expected":"Сохранено","timeout_ms":3000});
    assert_eq!(
        manager.state()?["config"]["scenarios"][id.to_string()]["steps"],
        json!([step, step])
    );
    panel.click("Статус формы");
    for _ in 0..8 {
        panel.draw(vec![]);
    }
    panel.click("Сохранить");
    assert!(
        panel.app.job.is_some(),
        "Second save: {:?}",
        panel.app.error
    );
    panel.wait_saved().await;
    assert_eq!(
        manager.state()?["config"]["scenarios"][id.to_string()]["steps"],
        json!([step, step])
    );
    Ok(())
}

async fn wait_run(manager: &Manager, run: Option<Uuid>, state: &str) -> Result<Value> {
    Ok(timeout(Duration::from_secs(8), async {
        loop {
            let value = manager.state().unwrap();
            let runs = value["runs"].as_array().unwrap();
            if let Some(record) = runs
                .iter()
                .find(|r| run.is_none_or(|id| r["id"] == json!(id)) && r["state"] == state)
            {
                return record.clone();
            }
            sleep(Duration::from_millis(40)).await;
        }
    })
    .await?)
}

#[tokio::test]
#[ignore = "uses bundled Chromium and a loopback-only fixture"]
async fn scenario_two_tabs_and_results() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let app=axum::Router::new()
        .route("/one", axum::routing::get(||async{axum::response::Html("<title>First</title><p id='text'>First</p>")}))
        .route("/two", axum::routing::get(||async{axum::response::Html("<title>Second</title><p id='text'>Second</p><button onclick='document.querySelector(\"p\").textContent+=1'>add</button>")}));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let source = json!({"name":"Скрипт","phase":"manual","enabled":true,"allowedOrigins":[origin],
        "source":"if(args.delay) await new Promise(resolve=>setTimeout(resolve,args.delay));return document.title+args.suffix"});
    let script = manager.save("script", None, source.clone())?;
    let id=manager.save("profile",None,json!({"name":"Выбор вкладки","settings":{"scriptIds":[script],"startUrls":[format!("{origin}/one"),format!("{origin}/two")]}}))?;
    let scenario = manager.save(
        "scenario",
        None,
        json!({"name":"Проверка","steps":[
            {"action":"wait","selector":"button","timeout_ms":2500},
            {"action":"click","selector":"button","timeout_ms":2000},
            {"action":"script","id":script,"args":{"suffix":"!"},"timeout_ms":3000},
            {"action":"read","selector":"#text"}
        ]}),
    )?;
    manager.start(id, true).await?;
    let result = async {
        let tabs = timeout(Duration::from_secs(6), async {
            loop {
                let v = manager.scenario_tabs(id).await.unwrap();
                let tabs = v["tabChoices"].as_array().unwrap();
                if ["First", "Second"]
                    .iter()
                    .all(|title| tabs.iter().any(|t| t["title"] == *title))
                {
                    return tabs.clone();
                }
                sleep(Duration::from_millis(60)).await;
            }
        })
        .await?;
        let key = |title: &str| {
            tabs.iter().find(|v| v["title"] == title).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let second = key("Second");
        let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Scenarios)?;
        panel.click("Запустить");
        panel.click("Выберите профиль");
        panel.click("Выбор вкладки");
        for _ in 0..100 {
            panel.draw(vec![]);
            if panel.app.job.is_none() {
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
        panel.click("Выберите вкладку");
        panel.click(&second[..6]);
        panel.click("Запустить");
        panel.wait_saved().await;
        assert!(panel.app.page == Page::Runs);
        let done = wait_run(&manager, None, "completed").await?;
        assert_eq!(done["results"], json!([true, true, "Second!", "Second1"]));
        let read = serde_json::from_value(json!({"action":"read","selector":"#text"}))?;
        assert_eq!(
            manager.execute(id, Some(&key("First")), read).await?,
            "First"
        );
        assert!(manager.run(id, scenario, Some("missing".into())).is_err());
        let slow = manager.save(
            "scenario",
            None,
            json!({"name":"Timeout","steps":[
                {"action":"script","id":script,"args":{"delay":1500},"timeout_ms":200},
                {"action":"wait","selector":"#missing","timeout_ms":200}
            ]}),
        )?;
        let run = manager.run(id, slow, Some(second.clone()))?;
        let ambiguous = wait_run(&manager, Some(run), "ambiguous").await?;
        assert!(ambiguous["error"].as_str().unwrap().contains("200 мс"));
        manager.control(run, crate::manager::Control::Skip)?;
        let failed = wait_run(&manager, Some(run), "failed").await?;
        assert!(failed["error"].as_str().unwrap().contains("200 мс"));
        assert_eq!(failed["results"], json!([{"skipped":true}]));
        let snapshot = manager.state()?;
        assert_eq!(snapshot["runs"][0]["id"], json!(run));
        let journal = snapshot["journal"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["details"]["id"] == json!(run))
            .map(|event| &event["details"])
            .collect::<Vec<_>>();
        assert!(journal
            .iter()
            .all(|d| d["profileId"] == json!(id) && d["total"] == 2));
        assert!(journal
            .iter()
            .any(|d| d["state"] == "ambiguous" && d["step"] == 0));
        assert!(journal
            .iter()
            .any(|d| d["skipped"] == true && d["step"] == 0));
        assert!(journal
            .iter()
            .any(|d| d["state"] == "failed" && d["step"] == 1));
        assert!(!snapshot["journal"].to_string().contains("Second"));
        assert!(!snapshot["journal"].to_string().contains("200 мс"));
        let mut changed = source;
        changed["enabled"] = json!(false);
        manager.save("script", Some(script), changed)?;
        assert!(manager.run(id, scenario, Some(second)).is_err());
        Ok::<_, anyhow::Error>(())
    }
    .await;
    manager.shutdown().await;
    server.abort();
    result
}

#[tokio::test]
#[ignore = "uses bundled Chromium and a loopback-only fixture"]
async fn scenario_conditions_in_chromium() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/", listener.local_addr()?);
    let html = r#"<!doctype html><meta charset="utf-8">
        <p data-testid="status">Начало</p>
        <p id="hidden" style="opacity:0">Скрытая надпись</p>
        <input id="off" disabled>
        <input id="on" type="checkbox" checked>
        <input id="empty" type="radio">
        <label for="city">Город</label><input id="city" oninput="document.querySelector('output').textContent=this.value">
        <output></output>
        <button aria-label="Очистить">×</button><button>Очистить</button>
        <button hidden>Сохранить</button>
        <button id="submit">Сохранить</button>
        <p id="sent">Нет</p>
        <script>
        document.getElementById("submit").onclick = () => {
          document.getElementById("sent").textContent = "Да";
          setTimeout(() => {
            const node = document.createElement("p");
            node.dataset.testid = "status";
            node.innerHTML = "Форма<br>   сохранена <span>«А»</span>";
            document.querySelector("[data-testid]").replaceWith(node);
          }, 350);
        };
        </script>"#;
    let app = axum::Router::new().route(
        "/",
        axum::routing::get(move || async move { axum::response::Html(html) }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let profile = manager.save(
        "profile",
        None,
        json!({"name":"Условия","settings":{"startUrls":[url]}}),
    )?;
    manager.start(profile, true).await?;
    let result = async {
        let run_step = |step: Value| {
            let parsed = serde_json::from_value(step).unwrap();
            manager.execute(profile, None, parsed)
        };
        run_step(json!({"action":"wait","selector":"#submit","timeout_ms":4000})).await?;
        run_step(json!({"action":"wait","selector":"role=button:Сохранить","timeout_ms":2500})).await?;
        assert_eq!(run_step(json!({"action":"read","selector":"role=button:Сохранить"})).await?, "Сохранить");
        let ambiguous = run_step(json!({"action":"click","selector":"role=button:Очистить"})).await.unwrap_err();
        assert!(ambiguous.to_string().contains("несколько элементов"), "{ambiguous}");
        run_step(json!({"action":"fill","selector":"role=textbox:Город","value":"Омск"})).await?;
        assert_eq!(run_step(json!({"action":"read","selector":"output"})).await?, "Омск");
        for (selector, condition) in [
            ("role=button:Сохранить", "visible"), ("role=button:Не существует", "missing"),
            ("#submit", "visible"), ("#hidden", "hidden"), ("#absent", "missing"),
            ("#off", "disabled"), ("#submit", "enabled"), ("#on", "checked"), ("#empty", "unchecked")
        ] {
            let check = json!({"action":"check","selector":selector,"condition":condition,"timeout_ms":1000});
            assert_eq!(run_step(check).await?, json!({"matched":true, "condition":condition}));
        }
        let failure = manager.save("scenario", None, json!({
            "name":"Несовпадение","steps":[
                {"action":"check","condition":"text_contains","selector":"testid=status",
                 "expected":"Нет такого текста","timeoutMs":300},
                {"action":"click","selector":"#submit"}
            ]
        }))?;
        let run = manager.run(profile, failure, None)?;
        let failed = wait_run(&manager, Some(run), "failed").await?;
        assert_eq!(failed["results"], json!([]));
        assert!(failed["error"].as_str().unwrap().contains("300 мс"));
        assert!(!failed.to_string().contains("Нет такого текста"));
        assert_eq!(run_step(json!({"action":"read","selector":"#sent"})).await?, "Нет");
        for (selector, condition) in [("#absent","hidden"),("#hidden","visible"),("#submit","unchecked")] {
            let invalid = json!({"action":"check","selector":selector,"condition":condition,"timeout_ms":200});
            assert!(run_step(invalid).await.unwrap_err().to_string().contains("200 мс"));
        }
        let bad_css = json!({"action":"check","selector":"[","condition":"missing"});
        assert!(run_step(bad_css).await.unwrap_err().to_string().contains("CSS"));
        let success = manager.save("scenario", None, json!({
            "name":"Успех","steps":[
                {"action":"click","selector":"role=button:Сохранить"},
                {"action":"check","condition":"text_equals","selector":"testid=status",
                 "expected":"  Форма    сохранена «А» "},
                {"action":"check","condition":"text_contains","selector":"[data-testid]",
                 "expected":"сохранена «А»"}
            ]
        }))?;
        let run = manager.run(profile, success, None)?;
        let complete = wait_run(&manager, Some(run), "completed").await?;
        assert_eq!(complete["results"], json!([true,
            {"matched":true,"condition":"text_equals"},
            {"matched":true,"condition":"text_contains"}
        ]));
        let journal = manager.state()?["journal"].to_string();
        assert!(!journal.contains("Нет такого текста") && !journal.contains("сохранена"));
        let hanging = manager.save("scenario", None, json!({
            "name":"Отмена","steps":[{"action":"check","condition":"visible","selector":"#absent"}]
        }))?;
        let run = manager.run(profile, hanging, None)?;
        wait_run(&manager, Some(run), "running").await?;
        manager.control(run, crate::manager::Control::Cancel)?;
        wait_run(&manager, Some(run), "cancelled").await?;
        Ok::<_, anyhow::Error>(())
    }.await;
    manager.shutdown().await;
    server.abort();
    result
}
