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
