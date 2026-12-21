use super::*;
use hutr_core::model::Profile;
use std::path::Path;

const FIRST: Uuid = Uuid::from_u128(1);
const SECOND: Uuid = Uuid::from_u128(2);
const THIRD: Uuid = Uuid::from_u128(3);

fn seeded_store(path: &Path) -> Result<Store> {
    let store = Store::open(path)?;
    store.update(|config| {
        for id in [FIRST, SECOND, THIRD] {
            config.profiles.insert(
                id,
                Profile {
                    name: id.to_string(),
                    preset_id: None,
                    settings: Default::default(),
                    password_lock: None,
                    disposable: false,
                    icon: None,
                    icon_color: None,
                },
            );
        }
        Ok(())
    })?;
    Ok(store)
}

fn bookmark(title: &str, targets: &[Uuid]) -> Bookmark {
    Bookmark {
        id: Uuid::new_v4(),
        title: title.into(),
        url: " https://example.test ".into(),
        targets: targets.iter().copied().collect(),
        revision: 0,
    }
}

#[test]
fn bulk_status_validates_trims_and_clears_only_selected_profiles() -> Result<()> {
    let store = seeded_store(Path::new(":memory:"))?;
    let ids = BTreeSet::from([FIRST, SECOND]);
    let mut changes = store.changes();
    assert!(store.set_label(&BTreeSet::new(), "Статус", 0).is_err());
    for (label, color) in [("А".repeat(41), 0), ("А\nБ".into(), 1), ("А".into(), 7)] {
        assert!(store.set_label(&ids, &label, color).is_err());
    }
    assert!(!changes.has_changed()?);
    let label = "Я".repeat(40);
    store.set_label(&ids, &format!("  {label}  "), 6)?;
    assert!(changes.has_changed()?);
    changes.borrow_and_update();
    store.set_label(&[FIRST].into(), "  ", 0)?;
    assert!(changes.has_changed()?);
    let profiles = &store.panel_snapshot()?.1["profiles"];
    assert!(profiles[FIRST.to_string()].get("workStatus").is_none());
    assert_eq!(
        profiles[SECOND.to_string()]["workStatus"],
        json!({"label": label, "color": 6})
    );
    assert!(profiles[THIRD.to_string()].get("workStatus").is_none());
    let events = store.profile_log(FIRST)?;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].1, "Статус снят");
    assert_eq!(events[1].1, "Статус изменён");
    assert_eq!(store.profile_log(SECOND)?.len(), 1);
    assert!(store.profile_log(THIRD)?.is_empty());
    Ok(())
}

#[test]
fn failed_batch_rolls_back_status_history_and_notification() -> Result<()> {
    let store = seeded_store(Path::new(":memory:"))?;
    store.set_label(&[FIRST].into(), "Исходный", 3)?;
    store.update(|config| {
        config.archived_at.insert(SECOND, 100);
        Ok(())
    })?;
    let original = store.panel_snapshot()?.1;
    let events = store.profile_log(FIRST)?;
    let changes = store.changes();
    for invalid in [SECOND, Uuid::from_u128(4)] {
        assert!(store.set_label(&[FIRST, invalid].into(), "Новый", 4).is_err());
        assert_eq!(store.panel_snapshot()?.1, original);
        assert_eq!(store.profile_log(FIRST)?, events);
        assert!(store.profile_log(invalid)?.is_empty());
        assert!(!changes.has_changed()?);
    }
    Ok(())
}

#[test]
fn removing_profile_keeps_shared_bookmarks_scoped_and_invalidates_old_revision() -> Result<()> {
    let store = seeded_store(Path::new(":memory:"))?;
    let global = bookmark("Все", &[]);
    let single = bookmark("Один", &[FIRST]);
    let shared = bookmark("Два", &[FIRST, SECOND]);
    for item in [&global, &single, &shared] {
        store.save_bookmark(item, false)?;
    }
    let visible = |id| -> Result<Vec<Uuid>> {
        Ok(store
            .bookmarks(Some(id))?
            .into_iter()
            .map(|b| b.id)
            .collect())
    };
    assert_eq!(visible(FIRST)?, [global.id, single.id, shared.id]);
    assert_eq!(visible(SECOND)?, [global.id, shared.id]);
    assert_eq!(visible(THIRD)?, [global.id]);
    let stale = store.bookmarks(None)?[2].clone();
    store.set_label(&[FIRST, SECOND].into(), "Активен", 0)?;
    store.record_launch(FIRST, 10)?;
    store.record_stop(FIRST, 5)?;
    store.update_with_details(|config, db| {
        config.profiles.remove(&FIRST);
        remove_profile(db, FIRST)
    })?;
    let remaining = store.bookmarks(None)?;
    assert_eq!(remaining.len(), 2);
    assert_eq!(remaining[0].revision, 1);
    assert_eq!(remaining[1].targets, [SECOND].into());
    assert_eq!(remaining[1].revision, stale.revision + 1);
    assert!(store.save_bookmark(&stale, true).is_err());
    assert!(store.save_bookmark(&bookmark("Удалён", &[FIRST]), false).is_err());
    assert_eq!(visible(SECOND)?, [global.id, shared.id]);
    assert_eq!(visible(THIRD)?, [global.id]);
    assert!(store.profile_log(FIRST)?.is_empty());
    assert_eq!(store.profile_log(SECOND)?.len(), 1);
    let rows: usize = store.0.lock().unwrap().query_row(
        "SELECT (SELECT count(*) FROM profile_work WHERE id=?1)
              + (SELECT count(*) FROM profile_totals WHERE id=?1)",
        [FIRST.to_string()],
        |r| r.get(0),
    )?;
    assert_eq!(rows, 0);
    Ok(())
}

#[test]
fn rejected_bookmark_edits_preserve_revision_and_targets() -> Result<()> {
    let store = seeded_store(Path::new(":memory:"))?;
    store.save_bookmark(&bookmark("Документы", &[FIRST]), false)?;
    let original = store.bookmarks(None)?[0].clone();
    let changes = store.changes();
    let mut edited = original.clone();
    edited.targets = [SECOND].into();
    for title in [" ".into(), "Две\nстроки".into(), "Д".repeat(81)] {
        edited.title = title;
        assert!(store.save_bookmark(&edited, false).is_err());
    }
    edited.title = "Новый адрес".into();
    for url in [
        "relative/path".into(),
        "ftp://example.test/".into(),
        format!("https://example.test/{}", "a".repeat(4096)),
    ] {
        edited.url = url;
        assert!(store.save_bookmark(&edited, false).is_err());
    }
    assert!(!changes.has_changed()?);
    let items = store.bookmarks(None)?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, original.title);
    assert_eq!(items[0].url, original.url);
    assert_eq!(items[0].targets, original.targets);
    assert_eq!(items[0].revision, original.revision);
    Ok(())
}

#[test]
fn concurrent_bookmark_edits_cannot_overwrite_delete_or_restore_stale_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("desk.db");
    let store = seeded_store(&path)?;
    let other = Store::open(&path)?;
    let new = bookmark("  Первая  ", &[FIRST]);
    store.save_bookmark(&new, false)?;
    assert!(other.save_bookmark(&new, false).is_err());
    let stale = other.bookmarks(None)?[0].clone();
    assert_eq!(stale.title, "Первая");
    assert_eq!(stale.url, "https://example.test/");
    assert_eq!(stale.revision, 1);
    let mut edited = stale.clone();
    edited.title = "Вторая".into();
    edited.targets = [SECOND].into();
    store.save_bookmark(&edited, false)?;
    assert!(other.save_bookmark(&stale, false).is_err());
    assert!(other.save_bookmark(&stale, true).is_err());
    drop(other);
    drop(store);
    let reopened = Store::open(&path)?;
    assert!(reopened.bookmarks(Some(FIRST))?.is_empty());
    let current = &reopened.bookmarks(Some(SECOND))?[0];
    assert_eq!(current.id, new.id);
    assert_eq!(current.title, edited.title);
    assert_eq!(current.revision, 2);
    reopened.save_bookmark(current, true)?;
    assert!(reopened.save_bookmark(current, false).is_err());
    assert!(reopened.save_bookmark(current, true).is_err());
    assert!(reopened.bookmarks(None)?.is_empty());
    Ok(())
}

#[test]
fn session_totals_survive_log_trimming_and_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("desk.db");
    let store = seeded_store(&path)?;
    store.set_label(&[FIRST].into(), "Основной", 2)?;
    store.record_launch(SECOND, 200)?;
    store.record_stop(SECOND, 7)?;
    for duration in 1..=51 {
        store.record_launch(FIRST, 100 - duration)?;
        store.record_stop(FIRST, duration)?;
    }
    drop(store);
    let store = Store::open(&path)?;
    let profiles = &store.panel_snapshot()?.1["profiles"];
    let first = &profiles[FIRST.to_string()];
    assert_eq!(first["workStatus"], json!({"label": "Основной", "color": 2}));
    assert_eq!(first["lastLaunch"], 99);
    assert_eq!(first["launches"], 51);
    assert_eq!(first["workSeconds"], 1326);
    assert_eq!(profiles[SECOND.to_string()]["launches"], 1);
    assert_eq!(profiles[SECOND.to_string()]["workSeconds"], 7);
    assert_eq!(store.profile_log(SECOND)?.len(), 2);
    let events = store.profile_log(FIRST)?;
    assert_eq!(events.len(), 100);
    for (pair, duration) in events.chunks_exact(2).zip((2..=51).rev()) {
        assert_eq!(pair[0].1, "Сеанс завершён");
        assert_eq!(pair[0].2, Some(duration));
        assert_eq!(pair[1].1, "Сеанс запущен");
        assert_eq!(pair[1].2, None);
    }
    let stored: usize = store.0.lock().unwrap().query_row(
        "SELECT count(*) FROM profile_log WHERE id=?1",
        [FIRST.to_string()],
        |r| r.get(0),
    )?;
    assert_eq!(stored, 100);
    Ok(())
}
