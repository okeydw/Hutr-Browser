use super::*;
use serde_json::json;

#[test]
fn tab_counter_uses_russian_plurals() {
    for (count, label) in [
        (0, "0 вкладок"),
        (1, "1 вкладка"),
        (3, "3 вкладки"),
        (11, "11 вкладок"),
        (14, "14 вкладок"),
        (21, "21 вкладка"),
        (24, "24 вкладки"),
        (111, "111 вкладок"),
    ] {
        assert_eq!(tab_label(count), label);
    }
}

#[test]
fn profile_connection_filter_respects_presets_and_direct_override() {
    let config=json!({"presets":{"preset":{"proxy":{"mode":"single","id":"proxy"}}},"proxies":{"proxy":{"scheme":"https"}}});
    let mut item=json!({"presetId":"preset","settings":{}});
    assert_eq!(Filter::protocol(&item,&config),"HTTPS");
    item["settings"]["proxy"]=json!({"mode":"direct"});
    assert_eq!(Filter::protocol(&item,&config),"Напрямую");
    item["settings"]["proxy"]=json!({"mode":"group","id":"group"});
    assert_eq!(Filter::protocol(&item,&config),"Группа");
}

#[test]
fn filters_intersect_and_drop_hidden_selection() {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let item = json!({"name":"Почта","organization":{"folder":"Работа","tags":["Web","Проект"],"note":"Черновик","pinned":true}});
    let mut filter = Filter {
        pinned: true,
        folder: Some("работа".into()),
        tag: Some("web".into()),
        isolated: None,
        sort: 0,
        ..Default::default()
    };
    for term in [
        "почта",
        "web черновик",
        "почта проект",
        "офис",
        &a.to_string(),
    ] {
        assert!(filter.matches(a, &item, "Офис", term));
    }
    assert!(!filter.matches(b, &item, "Офис", &a.to_string()));
    assert!(!filter.matches(b, &json!({}), "Офис", ""));
    filter.folder = Some(String::new());
    assert!(!filter.matches(a, &item, "Офис", ""));
    let mut selected = BTreeSet::from([a, b]);
    restrict_selection(&mut selected, &[(b, &item)]);
    assert_eq!(selected, BTreeSet::from([b]));
    restrict_selection(&mut selected, &[]);
    assert!(selected.is_empty());
}

#[test]
fn available_folders_and_tags_ignore_case() {
    let profiles = json!({"profiles":{
        "a":{"organization":{"folder":"Дом","tags":["work","API"]}},
        "b":{"organization":{"folder":"дом","tags":["api"]}},
        "c":{"name":"Без папки"}
    }});
    let catalog = Catalog::from_profiles(&profiles);
    assert_eq!(catalog.folders.len(), 1);
    assert_eq!(catalog.tags.len(), 2);
    let draft = Draft::from_profile(&profiles["profiles"]["a"]);
    assert_eq!(draft.details().unwrap().tags, ["work", "API"]);
}
