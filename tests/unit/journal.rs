use super::*;
use serde_json::json;

#[test]
fn failed_start_identifies_the_tab_in_the_journal() {
    let profile = Uuid::new_v4().to_string();
    let config = json!({"profiles":{&profile:{"name":"Тест"}}});
    for (stage, page, expected) in [
        ("first_tab", None, "Chromium не открыл первую вкладку"),
        ("start_urls", Some(2), "Не удалось открыть стартовую страницу №2"),
        ("start_page", None, "Не удалось открыть стартовую страницу"),
    ] {
        let event = json!({"type":"profile.start.failed", "time":1, "details":{
            "id":profile, "stage":stage, "startPageNumber":page, "webdriver":true
        }});
        let entry = Entry::new(&event, &config, &HashMap::new()).unwrap();
        assert!(entry.issue);
        assert_eq!(entry.title, format!("Selenium · {expected}"));
    }
}

#[test]
fn journal_distinguishes_run_profile_and_connection_ids() {
    let run_id = Uuid::new_v4().to_string();
    let profile = Uuid::new_v4().to_string();
    let config = json!({
        "profiles":{&run_id:{"name":"Другой профиль"}},
        "archivedProfiles":{&profile:{"name":"Маркетинг"}},
        "proxies":{&profile:{"label":"Офис"}}
    });
    let run = json!({"id":run_id,"profileId":profile,"name":"Сравнение","state":"completed"});
    let runs = HashMap::from([(run_id.as_str(), &run)]);
    let event = json!({"type":"run.step.finished", "time":3601, "details":{
        "profileId":profile,"id":run_id,"step":0,"total":3,"skipped":true
    }});
    let entry = Entry::new(&event, &config, &runs).unwrap();
    assert_eq!(entry.subject, "Маркетинг  /  Сравнение");
    assert_eq!(entry.title, "Шаг 1 из 3 пропущен");
    assert_eq!(entry.focus.unwrap().to_string(), run_id);
    assert_eq!(clock(entry.time).len(), 8);
    assert!(clock(entry.time).ends_with(":01"));
    assert_eq!(entry.date.as_deref().unwrap().len(),10);
    let mut filter = Filter {
        group: Group::Scenarios,
        issues: true,
        ..Default::default()
    };
    for q in ["маркетинг", "сравнение", "пропущен", &run_id, &profile] {
        assert!(entry.matches(&filter, q));
    }
    assert!(!entry.matches(&filter, "другой профиль"));
    let evicted = Entry::new(&event, &config, &HashMap::new()).unwrap();
    assert_eq!(evicted.focus, None);
    assert!(evicted.matches(&filter, &run_id));
    let health = json!({"type":"proxy.health.changed","time":4000,"details":{"id":profile,"status":"healthy","latencyMs":7}});
    let connection = Entry::new(&health, &config, &runs).unwrap();
    assert_eq!(connection.subject, "Офис");
    assert!(!connection.matches(&filter, ""));
    filter.group = Group::Connections;
    assert!(!connection.matches(&filter, ""));
    filter.issues = false;
    assert!(connection.matches(&filter, "7 мс"));
    assert!(!entry.matches(&filter, ""));
}

#[test]
fn historical_events_keep_original_state_while_run_changes() {
    let run = json!({"profileId":"p", "name":"Тест","state":"completed","step":3,"total":4});
    let runs = HashMap::from([("r", &run)]);
    let event = json!({"time":1,"type":"run.state.changed","details":{
        "id":"r","profileId":"p","state":"ambiguous","step":1,"total":4
    }});
    let entry = Entry::new(&event, &Value::Null, &runs).unwrap();
    assert_eq!(entry.title, "Требуется решение · Шаг 2 из 4");
    assert!(entry.issue);
    assert_eq!(progress(&run), (4, 4));
    assert_eq!(
        progress(&json!({"state":"queued","step":0,"total":4})),
        (0, 4)
    );
    let started = json!({"time":1,"type":"profile.started","details":{"id":"p","webdriver":true,"runtime":"isolated"}});
    let entry = Entry::new(&started, &Value::Null, &runs).unwrap();
    assert!(entry.title.contains("Selenium") && entry.title.contains("Изолированно"));
    assert_eq!(entry.subject, "Удалённый профиль");
}
