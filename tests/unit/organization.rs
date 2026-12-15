use super::*;
use crate::{
    commands::{dispatch, Rpc},
    manager::Manager,
};
use serde_json::{json, Value};

#[test]
fn normalizes_labels_and_validates_bounds() -> Result<()> {
    let details = Details {
        folder: " Работа ".into(),
        tags: vec!["Сайт".into(), " сайт ".into(), "API".into(), "".into()],
        note: " Дела\r\nДомен ".into(),
        pinned: true,
    }
    .normalized()?;
    assert_eq!(details.tags, ["Сайт", "API"]);
    assert_eq!(details.folder, "Работа");
    assert_eq!(details.note, "Дела\nДомен");
    for invalid in [
        Details {
            folder: "a\nb".into(),
            ..Default::default()
        },
        Details {
            tags: vec!["a,b".into()],
            ..Default::default()
        },
        Details {
            note: "я".repeat(4001),
            ..Default::default()
        },
    ] {
        assert!(invalid.normalized().is_err());
    }
    assert!(details
        .changed(&Changes {
            add_tags: vec!["Web".into()],
            remove_tags: vec!["WEB".into()],
            ..Default::default()
        })
        .is_err());
    Ok(())
}

#[tokio::test]
async fn archived_profiles_survive_reopening_and_reject_stale_writes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let open = || Manager::open(dir.path().into(), None, true, 1);
    let manager = open()?;
    let preset = manager.save("preset", None, json!({"name":"Fixture"}))?;
    let id = manager.save(
        "profile",
        None,
        json!({
            "name":"Test","presetId":preset,
            "organization":{"folder":"Inbox","note":"Internal","tags":["A"],"pinned":true}
        }),
    )?;
    let path = dir.path().join("profiles").join(id.to_string());
    std::fs::create_dir_all(&path)?;
    let marker = path.join("marker");
    std::fs::write(&marker, "kept")?;
    let second = manager.save("profile", None, json!({"name":"Spare"}))?;
    let original = manager.state()?["config"].clone();
    assert!(manager.set_archived(vec![], true).is_err());
    assert!(manager.set_archived(vec![id, Uuid::max()], true).is_err());
    let busy = id.max(second);
    let lock =
        crate::engine::Browser::lock_profile(&dir.path().join("profiles").join(busy.to_string()))?;
    assert!(manager.set_archived(vec![id, second], true).is_err());
    assert_eq!(manager.state()?["config"], original);
    drop(lock);
    assert_eq!(manager.set_archived(vec![id, second, id], true)?, 2);
    drop(manager);
    let manager = open()?;
    let state = manager.state()?;
    assert_eq!(state["config"]["profiles"], json!({}));
    let archived = &state["config"]["archivedProfiles"][id.to_string()];
    assert!(archived["archivedAt"].as_u64().unwrap() > 0);
    assert_eq!(archived["organization"]["note"], "Internal");
    assert!(manager.remove("preset", preset).is_err());
    assert!(manager.remove("profile", id).is_err());
    assert!(manager
        .save("profile", Some(id), json!({"name":"Changed"}))
        .is_err());
    assert!(manager
        .start(id, true)
        .await
        .unwrap_err()
        .to_string()
        .contains("архива"));
    assert_eq!(manager.set_archived(vec![id, second], false)?, 2);
    assert_eq!(manager.state()?["config"], original);
    assert_eq!(std::fs::read_to_string(marker)?, "kept");
    Ok(())
}

#[tokio::test]
async fn metadata_survives_legacy_edits_and_batch_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let open = || Manager::open(dir.path().into(), None, true, 1);
    let manager = open()?;
    let profile = manager.save(
        "profile",
        None,
        json!({"name":"A","organization":{"folder":"Inbox","note":"Internal","tags":["A","Old"]}}),
    )?;
    let second = manager.save(
        "profile",
        None,
        json!({"name":"B","settings":{"startUrls":["https://example.org"]}}),
    )?;
    manager.save("profile", Some(profile), json!({"name":"Renamed"}))?;
    let snapshot = manager.state()?;
    assert_eq!(
        snapshot["config"]["profiles"][profile.to_string()]["organization"]["folder"],
        "Inbox"
    );
    assert!(!serde_json::to_string(&manager.store.snapshot()?)?.contains("Internal"));
    let bad = json!({"name":"","organization":{"note":"Overwritten"}});
    assert!(manager.save("profile", Some(profile), bad).is_err());
    let request = |ids: Vec<Uuid>| -> Result<Rpc> {
        Ok(serde_json::from_value(
            json!({"method":"organize_profiles","ids":ids,
        "changes":{"folder":"Work","pinned":true,"addTags":["New","new"],"removeTags":["old"]}}),
        )?)
    };
    assert!(
        dispatch(manager.clone(), request(vec![profile, Uuid::max()])?)
            .await
            .is_err()
    );
    assert_eq!(snapshot["config"], manager.state()?["config"]);
    let result = dispatch(manager.clone(), request(vec![profile, second, second])?).await?;
    assert_eq!(result["updated"], 2);
    drop(manager);
    let reopened = open()?;
    let state = reopened.state()?;
    let profiles = &state["config"]["profiles"];
    assert_eq!(
        profiles[profile.to_string()]["organization"],
        json!({"folder":"Work","pinned":true,"note":"Internal","tags":["A","New"]})
    );
    assert_eq!(
        profiles[second.to_string()]["organization"]["tags"],
        json!(["New"])
    );
    assert_eq!(
        profiles[second.to_string()]["settings"],
        snapshot["config"]["profiles"][second.to_string()]["settings"]
    );
    reopened.remove("profile", profile)?;
    assert_eq!(
        reopened.state()?["config"]["profiles"][profile.to_string()],
        Value::Null
    );
    let db = Connection::open(dir.path().join("hutr.db"))?;
    assert_eq!(Details::read(&db, profile)?, Details::default());
    Ok(())
}
