use super::*;

#[test]
fn changes_are_published_after_commit_only() -> Result<()> {
    let data = tempfile::tempdir()?;
    let store = Store::open(&data.path().join("settings.db"))?;
    let mut updates = store.changes();
    assert!(!updates.has_changed()?);
    let failed = store.update::<()>(|_| anyhow::bail!("cancelled"));
    assert!(failed.is_err());
    assert!(!updates.has_changed()?);
    store.update(|_| Ok(()))?;
    assert!(updates.has_changed()?);
    updates.borrow_and_update();
    store.append_activity("ui", &serde_json::json!({"event": "sample"}))?;
    assert!(updates.has_changed()?);
    Ok(())
}
use serde_json::json;

#[test]
fn profile_search_and_starter_presets_survive_upgrade() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("settings.db");
    let personal = Uuid::new_v4();
    let inherited = Uuid::new_v4();
    let explicit = Uuid::new_v4();
    let preset = Uuid::new_v4();
    let original = json!({
        "defaultSearchEngine":{"provider":"yandex"},
        "presets":{preset.to_string():{"name":"Мой пресет","searchEngine":{"provider":"brave"}}},
        "profiles":{
            personal.to_string():{"name":"Личный","presetId":null},
            inherited.to_string():{"name":"С пресетом","presetId":preset},
            explicit.to_string():{"name":"Свой поиск","presetId":null,"settings":{"searchEngine":{"provider":"bing"}}}
        }
    });
    let db = Connection::open(&path)?;
    db.execute_batch("CREATE TABLE settings (id INTEGER PRIMARY KEY, json TEXT NOT NULL)")?;
    db.execute("INSERT INTO settings VALUES (1,?1)", [original.to_string()])?;
    drop(db);
    let store = Store::open(&path)?;
    let config = store.snapshot()?;
    assert_eq!(config.presets.len(), 6);
    assert!(config.presets.values().any(|p| p.name == "iOS"));
    assert!(config.presets.values().any(|p| p.name == "Android"));
    for (id, expected) in [
        (personal, "yandex"),
        (inherited, "brave"),
        (explicit, "bing"),
    ] {
        let profile = &config.profiles[&id];
        let settings = ProfileSettings::resolve(
            profile,
            profile.preset_id.and_then(|k| config.presets.get(&k)),
        );
        assert_eq!(
            serde_json::to_value(settings.search_engine)?["provider"],
            expected
        );
    }
    assert!(config.profiles[&inherited].settings.search_engine.is_none());
    assert!(serde_json::to_value(config)?
        .get("defaultSearchEngine")
        .is_none());
    store.update(|cfg| {
        cfg.presets.retain(|id, _| *id == preset);
        Ok(())
    })?;
    drop(store);
    assert_eq!(Store::open(&path)?.snapshot()?.presets.len(), 1);
    Ok(())
}

#[test]
fn v1_store_upgrades_with_ios_and_android_presets_once() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("settings.db");
    let custom = Uuid::new_v4();
    let original = json!({
        "presets": {
            custom.to_string(): {"name": "Повседневная работа", "searchEngine": {"provider": "duckduckgo"}}
        },
        "profiles": {}
    });
    let db = Connection::open(&path)?;
    db.execute_batch("CREATE TABLE settings (id INTEGER PRIMARY KEY, json TEXT NOT NULL)")?;
    db.execute("INSERT INTO settings VALUES (1,?1)", [original.to_string()])?;
    db.pragma_update(None, "user_version", 1)?;
    drop(db);
    let store = Store::open(&path)?;
    let config = store.snapshot()?;
    let names: std::collections::BTreeSet<_> = config.presets.values().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Android", "iOS", "Повседневная работа"].into_iter().collect());
    store.update(|cfg| {
        cfg.presets.retain(|id, _| *id == custom);
        Ok(())
    })?;
    drop(store);
    let reopened = Store::open(&path)?.snapshot()?;
    assert_eq!(reopened.presets.len(), 1);
    Ok(())
}

#[test]
fn backup_to_creates_readable_wal_copy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("hutr.db"))?;
    store.append_activity("ui", &json!({"event": "before-backup"}))?;
    let copy_path = dir.path().join("nested").join("backup.db");
    store.backup_to(&copy_path)?;
    let backup = Store::open(&copy_path)?;
    let rows = backup.activity("ui")?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["event"], "before-backup");
    Ok(())
}
