use super::*;
#[test]
fn reads_geosite_domain_rules_only() {
    let group =
        b"\x0a\x03ADS\x12\x10\x08\x02\x12\x0cexample.test\x12\x10\x08\x03\x12\x0cexample.test";
    let mut bytes = vec![10, group.len() as u8];
    bytes.extend(group);
    let catalog = decode(&bytes).unwrap();
    assert_eq!(catalog.rules["geosite:ads"], ["example.test"]);
    assert_eq!(catalog.extra["geosite:ads"], ["full:example.test"]);
    assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    assert!(decode(&[10, 255, 255, 255, 255, 255]).is_err());
}
#[test]
fn categories_apply_to_profile_only_and_generate_rules() {
    let base = json!({"cleanUtm":true});
    let mut local = Value::Null;
    let mut picker = Picker::new(&base);
    picker.apply(&mut local, &base);
    assert!(local.is_null());
    picker
        .selected
        .extend(["tracker:ads".into(), "url:mail".into()]);
    picker.apply(&mut local, &base);
    assert_eq!(local["blockTrackers"], true);
    assert_eq!(base, json!({"cleanUtm":true}));
    let privacy = serde_json::from_value(local.clone()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    hutr_fingerprint::privacy::create_extensions(tmp.path(), &privacy, None, None, false).unwrap();
    for (folder, expected) in [("Trackers", "criteo.net"), ("UTM", "mc_cid")] {
        assert!(
            std::fs::read_to_string(tmp.path().join(folder).join("rules.json"))
                .unwrap()
                .contains(expected)
        );
    }
    let mut picker = Picker::new(&local);
    assert_eq!(picker.selected.len(), 2);
    picker.selected.clear();
    picker.apply(&mut local, &base);
    assert_eq!(local["ruleCategories"], json!({}));
}

#[test]
fn domain_picker_handles_ext_regexp_geosite_and_plain_domains() {
    let example = "ext:geosite_RU.dat:ru-available-only-inside,regexp:.*\\.su$,regexp:.*\\.ru$,regexp:.*\\.xn--p1ai$,geosite:yandex,geosite:steam,ext:geosite_RU.dat:steam,ext:geosite_RU.dat:deepseek,geosite:deepseek,geosite:pinterest,ext:geosite_RU.dat:pinterest,score.cloud.ctfcup.io";
    let picker = DomainPicker::new("Тест", example, DomainInsertMode::RulesComma);
    assert_eq!(picker.format_output(), example);
    for token in example.split(',') {
        assert!(
            hutr_core::model::is_valid_domain_rule(token),
            "invalid rule: {token}"
        );
    }
    assert_eq!(
        hutr_core::model::normalize_domain_rule("EXT:geosite_RU.dat:STEAM"),
        "ext:geosite_RU.dat:steam"
    );
    assert_eq!(
        hutr_core::model::normalize_domain_rule(r"REGEXP:.*\.RU$"),
        r"regexp:.*\.RU$"
    );
    assert!(!hutr_core::model::is_valid_domain_rule("ext:../evil.dat:ads"));
    assert!(!hutr_core::model::is_valid_domain_rule("ext:file.txt:ads"));

    let mut geo_rules = BTreeMap::new();
    geo_rules.insert(
        "geosite:yandex".to_owned(),
        vec!["yandex.ru".to_owned(), "ya.ru".to_owned()],
    );
    geo_rules.insert(
        "ext:geosite_RU.dat:steam".to_owned(),
        vec!["steampowered.com".to_owned()],
    );
    let privacy = hutr_core::model::Privacy {
        block_trackers: true,
        tracker_domains: example.split(',').map(str::to_owned).collect(),
        tracker_exceptions: vec![r"regexp:.*\.trusted\.example$".to_owned()],
        geo_rules,
        ..Default::default()
    };
    let settings = hutr_core::model::ProfileSettings {
        privacy: Some(privacy.clone()),
        blocked_resources: Some([hutr_core::model::ResourceKind::Image].into_iter().collect()),
        blocked_resource_domains: vec![
            "geosite:yandex".to_owned(),
            r"regexp:.*\.ru$".to_owned(),
        ],
        blocked_resource_exceptions: vec!["ya.ru".to_owned()],
        ..Default::default()
    };
    settings.validate().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    hutr_fingerprint::privacy::create_extensions(tmp.path(), &privacy, None, None, false).unwrap();
    let tracker_rules =
        std::fs::read_to_string(tmp.path().join("Trackers").join("rules.json")).unwrap();
    assert!(tracker_rules.contains("yandex.ru"));
    assert!(tracker_rules.contains("steampowered.com"));
    assert!(tracker_rules.contains("score.cloud.ctfcup.io"));
    assert!(tracker_rules.contains(r".*\\.su$"));
    assert!(tracker_rules.contains(r".*\\.trusted\\.example$"));
    assert!(tracker_rules.contains("\"allow\""));
    let content_path = hutr_fingerprint::privacy::content_rules(tmp.path(), &settings)
        .unwrap()
        .unwrap();
    let content_json = std::fs::read_to_string(content_path.join("rules.json")).unwrap();
    assert!(content_json.contains("initiatorDomains"));
    assert!(content_json.contains("yandex.ru"));
    assert!(content_json.contains("excludedInitiatorDomains"));
    assert!(content_json.contains("ya.ru"));
}
