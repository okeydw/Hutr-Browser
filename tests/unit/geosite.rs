use super::*;

#[test]
fn offline_snapshot_contains_full_catalog() {
    let data = bundled().unwrap();
    let db = &data.catalog;
    assert_eq!(db.rules.len(), 1561);
    assert_eq!(db.rules.values().filter(|v| v.is_empty()).count(), 16);
    assert!(db.rules.contains_key("geosite:category-ai-!cn"));
    assert!(db.tags.values().any(|tags| tags.contains("@ads")));
    for category in ["yandex", "pinterest", "deepseek", "steam"] {
        assert!(!db.rules[&format!("geosite:{category}")].is_empty());
    }
}

#[test]
fn failed_geo_update_preserves_previous_database() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("geosite.dat");
    let bytes = b"\x0a\x17\x0a\x03ADS\x12\x10\x08\x02\x12\x0cexample.test";
    replace(&path, bytes, Some(&checksum(bytes)))?;
    assert!(replace(&path, b"broken", Some(HASH)).is_err());
    assert!(replace(&path, b"broken", Some(&checksum(b"broken"))).is_err());
    assert_eq!(std::fs::read(&path)?, bytes);
    let (current, warning) = initial(&path, None)?;
    assert!(warning.is_none());
    assert_eq!(current.catalog.rules["geosite:ads"], ["example.test"]);
    std::fs::write(&path, b"bad")?;
    let (recovered, warning) = initial(&path, None)?;
    assert!(warning.is_some() && recovered.catalog.rules.len() == 1561);
    assert_eq!(std::fs::read(&path)?, b"bad");
    Ok(())
}

#[test]
fn geo_checksum_binds_the_named_asset() {
    assert_eq!(
        parse_checksum(format!("{HASH}  dlc.dat\n").as_bytes()).unwrap(),
        HASH
    );
    for value in [
        "00 dlc.dat".to_owned(),
        format!("{HASH} unexpected.dat"),
        format!("{HASH} dlc.dat more"),
    ] {
        assert!(parse_checksum(value.as_bytes()).is_err());
    }
}

#[tokio::test]
#[ignore = "Fetches the public GeoSite release and its checksum"]
async fn geosite_live_update() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("geosite.dat");
    let db = update(path.clone()).await?;
    assert!(db.catalog.rules.len() > 1000);
    assert_eq!(initial(&path, None)?.0.catalog.rules, db.catalog.rules);
    Ok(())
}
