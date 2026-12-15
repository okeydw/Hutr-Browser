use super::*;
use crate::commands::{dispatch, Rpc};

#[tokio::test]
async fn template_is_portable_and_omits_private_fields() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = Manager::open(root.path().join("source"), None, true, 1)?;
    let preset = source.save("preset", None, json!({
        "name":"Internal", "windowSize":[1340,800],
        "startUrls":["https://example.org/start?local=1"],
        "searchEngine":{"provider":"custom","name":"Local","url":"https://example.org/search?q={!query}"}
    }))?;
    let profile = source.save(
        "profile",
        None,
        json!({
            "name":"Private", "presetId":preset, "settings":{"systemWindowSize":true},
            "organization":{"note":"private note"}
        }),
    )?;
    let request: Rpc =
        serde_json::from_value(json!({"method":"export_startup","source":{"profile":profile}}))?;
    let result = dispatch(source.clone(), request).await?;
    let text = result["template"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text)?,
        json!({"version":1,"changes":{"windowSize":"system"}})
    );
    let full = source.export_startup(Source::Profile(profile), true)?;
    assert!(
        !full.contains("Private") && !full.contains("note") && !full.contains(&preset.to_string())
    );
    let dest = Manager::open(root.path().join("dest"), None, true, 1)?;
    let request = serde_json::from_value(
        json!({"method":"import_startup","target":{"preset":"New"},"template":full}),
    )?;
    let out = dispatch(dest.clone(), request).await?;
    assert_eq!(out["startPageCount"], 1);
    assert_eq!(out["searchProvider"], "custom");
    let key = serde_json::from_value(out["id"].clone())?;
    assert_eq!(dest.export_startup(Source::Preset(key), true)?, full);
    let second = dest.import_startup(Target::Preset("New".into()), text)?;
    assert_ne!(second["id"], out["id"]);
    assert_eq!(dest.export_startup(Source::Preset(key), true)?, full);
    let a = dest.save("profile", None, json!({"name":"A","presetId":key}))?;
    let b = dest.save(
        "profile",
        None,
        json!({"name":"B","settings":{"runtime":"isolated"}}),
    )?;
    let fixed = source.export_startup(Source::Preset(preset), true)?;
    assert!(dest
        .import_startup(Target::Profiles(vec![a, b]), &fixed)
        .is_err());
    assert_eq!(dest.profile_startup(a)?.window_size, None);
    let safe = source.export_startup(Source::Preset(preset), false)?;
    assert_eq!(
        dest.import_startup(Target::Profiles(vec![a, b]), &safe)?["updated"],
        2
    );
    assert_eq!(dest.profile_startup(a)?.window_size, Some([1340, 800]));
    assert_eq!(dest.profile_startup(a)?.start_page_count, 1);
    assert_eq!(dest.profile_startup(b)?.start_page_count, 0);
    Ok(())
}

#[test]
fn invalid_templates_rejected_before_application() {
    for fields in [
        json!({}),
        json!({"scriptIds":[]}),
        json!({"isolatedWindow":false}),
        json!({"windowSize":[0,0]}),
        json!({"windowSize":"inherit"}),
        json!({"startUrls":["file:///local"]}),
        json!({"startUrls":["https://u:p@example.org/"]}),
        json!({"startUrls":["https://example.org/\nhttps://example.net"]}),
        json!({"startUrls":vec!["https://example.org";101]}),
        json!({"searchProvider":{"custom":{"name":"A","url":"https://example.org/"}}}),
    ] {
        assert!(decode(&json!({"version":1,"changes":fields}).to_string()).is_err());
    }
    assert!(decode(r#"{"version":2,"changes":{"startUrls":[]}}"#).is_err());
    assert!(decode(r#"{"version":1,"changes":{"startUrls":[]},"id":"x"}"#).is_err());
    assert!(decode(&" ".repeat(MAX_BYTES + 1)).is_err());
}
