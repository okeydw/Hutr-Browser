use super::*;
use crate::model::{Profile, ProfileSettings};

#[test]
fn standard_default_uses_browser_values_and_no_scripts() -> Result<()> {
    let mut editor = Editor::new(false, None, &Value::Null, None);
    editor.name = "Стандартный тест".into();
    let Rpc::Save { value, .. } = editor.save()? else {
        panic!()
    };
    let profile: Profile = serde_json::from_value(value)?;
    assert!(profile.preset_id.is_none());
    let settings = ProfileSettings::resolve(&profile, None);
    assert!(settings.emulation.is_none());
    assert!(settings.privacy.is_none());
    assert!(settings.script_ids.is_none());
    assert!(settings.window_size.is_none());
    Ok(())
}

#[test]
fn choosing_standard_preserves_personal_settings_unless_reset_requested() -> Result<()> {
    let profile = json!({"name":"Личный","presetId":Uuid::new_v4(),"settings":{
        "privacy":{"cleanUtm":true},"scriptIds":[Uuid::new_v4()],"emulation":{"reducedMotion":true},
        "startUrls":["https://example.org/"], "windowSize":[1440,900],
        "searchEngine":{"provider":"yandex"}
    }});
    let mut editor = Editor::new(false, Some(Uuid::new_v4()), &profile, None);
    editor.parent = None;
    let Rpc::Save { value, .. } = editor.save()? else {
        panic!()
    };
    assert!(overrides(&value["settings"]));
    editor.reset_overrides = true;
    let Rpc::Save { value, .. } = editor.save()? else {
        panic!()
    };
    assert!(value["presetId"].is_null());
    assert!(!overrides(&value["settings"]));
    for key in ["startUrls", "windowSize", "searchEngine"] {
        assert_eq!(profile["settings"][key], value["settings"][key]);
    }
    Ok(())
}

#[test]
fn new_profile_preserves_inheritance() -> Result<()> {
    let preset = Uuid::new_v4();
    let mut editor = Editor::new(false, None, &Value::Null, Some(preset));
    assert!(editor.save().is_err());
    editor.name = "  Документация ".into();
    editor.dimensions = "1280 × 800".into();
    let Rpc::Save { entity, id, value } = editor.save()? else {
        panic!()
    };
    assert_eq!(entity, "profile");
    assert_eq!(id, None);
    let profile: Profile = serde_json::from_value(value)?;
    assert_eq!(profile.name, "Документация");
    assert_eq!(profile.preset_id, Some(preset));
    assert_eq!(profile.settings.window_size, Some([1280, 800]));
    assert!(profile.settings.search_engine.is_none());
    assert!(profile.settings.start_urls.is_none());
    Ok(())
}

#[test]
fn change_name_preserves_existing_options() -> Result<()> {
    let id = Uuid::new_v4();
    let original = json!({
        "name":"Мой профиль",
        "settings":{
            "runtime":"local",
            "startUrls":[],
            "windowSize":[1440,900],
            "searchEngine":{"provider":"custom","name":"Поиск","url":"https://example.org/?q={!query}"},
            "privacy":{"cleanUtm":true}
        }
    });
    let mut editor = Editor::new(false, Some(id), &original, None);
    editor.name = "Новое имя".into();
    let Rpc::Save { value, .. } = editor.save()? else {
        panic!()
    };
    assert_eq!(value["settings"], original["settings"]);
    Ok(())
}

#[test]
fn preset_can_be_reopened() -> Result<()> {
    for settings in ProfileSettings::starter_presets() {
        let value = serde_json::to_value(settings)?;
        let editor = Editor::new(true, Some(Uuid::new_v4()), &value, None);
        let Rpc::Save { value: saved, .. } = editor.save()? else {
            panic!()
        };
        assert_eq!(saved, value);
    }
    Ok(())
}

#[test]
fn privacy_section_saves_rules_and_id_lists() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let script = Uuid::new_v4();
    let mut editor = Editor::new(false, None, &Value::Null, None);
    editor.name = "Проверка".into();
    editor.custom["privacy"] = json!({"blockTrackers":true, "cleanUtm":true, "cleanClickIds":true,
        "referer":"third_party","trackerDomains":"Analytics.Example, analytics.example; stats.example",
        "trackerExceptions":"allow.example","utmExceptions":"links.example","trackingKeys":"campaign_id, ref","refererExceptions":"ref.example"});
    editor.custom["scriptIds"] = json!([script]);
    let Rpc::Save { value, .. } = editor.save()? else {
        panic!()
    };
    let profile: Profile = serde_json::from_value(value)?;
    let policy = profile.settings.privacy.unwrap();
    assert_eq!(profile.settings.script_ids, Some(vec![script]));
    assert_eq!(
        policy.tracker_domains,
        ["analytics.example", "stats.example"]
    );
    let extensions = crate::privacy::create_extensions(dir.path(), &policy, None, &[])?;
    assert_eq!(extensions.len(), 3);
    let read = |id: &str| -> Result<Value> {
        Ok(serde_json::from_slice(&std::fs::read(
            dir.path().join(id).join("rules.json"),
        )?)?)
    };
    let trackers = read("Trackers")?;
    let rule = &trackers[0];
    assert_eq!(rule["action"]["type"], "block");
    assert_eq!(rule["condition"]["domainType"], "thirdParty");
    assert_eq!(
        rule["condition"]["excludedInitiatorDomains"],
        json!(["allow.example"])
    );
    assert!(rule["condition"]["requestDomains"]
        .as_array()
        .unwrap()
        .contains(&json!("analytics.example")));
    assert_eq!(
        read("Referer")?[0]["condition"]["excludedRequestDomains"],
        json!(["ref.example"])
    );
    assert!(read("UTM")?.to_string().contains("campaign_id"));
    editor.custom["privacy"]["trackerDomains"] = json!("https://example.com");
    assert!(editor.save().is_err());
    Ok(())
}

#[test]
fn hide_only_unused_unchanged_legacy_template() {
    let id = Uuid::new_v4();
    let original:ProfileSettings=serde_json::from_value(json!({"name":"Презентация","searchEngine":{"provider":"bing"},"windowSize":[1280,720],"emulation":{"reducedMotion":true}})).unwrap();
    let mut data = json!({"presets":{id.to_string():original},"profiles":{}});
    assert!(visible_presets(&data).is_empty());
    data["profiles"]["profile"] = json!({"presetId":id});
    assert_eq!(visible_presets(&data).len(), 1);
    data["profiles"] = json!({});
    data["presets"][id.to_string()]["windowSize"] = json!([1234, 756]);
    assert_eq!(visible_presets(&data).len(), 1);
}

#[test]
fn editor_id_click_emits_copy_without_touching_system_clipboard() {
    let id = Uuid::new_v4();
    let mut editor = Editor::new(false, Some(id), &json!({"name":"Test","settings":{}}), None);
    let ctx = eframe::egui::Context::default();
    let mut frame = |events: Vec<Event>| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(690., 750.))),
                events,
                ..Default::default()
            },
            |ctx| {
                let p = Palette::new(false);
                p.apply(ctx);
                CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(632.);
                    editor.inputs(ui, p, &json!({"config":{}}), true);
                });
            },
        )
    };
    let first = frame(vec![]);
    let point = first
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().contains(&id.to_string()) => {
                Some(t.pos + vec2(42., 6.))
            }
            _ => None,
        })
        .expect("ID label");
    let press = |pressed| Event::PointerButton {
        pos: point,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(vec![Event::PointerMoved(point), press(true)]);
    let clicked = frame(vec![press(false)]);
    assert!(clicked
        .platform_output
        .commands
        .iter()
        .any(|cmd| matches!(cmd,OutputCommand::CopyText(text) if text==&id.to_string())));
}

#[test]
fn profile_can_opt_out_of_preset_content_rules() -> Result<()> {
    let preset: ProfileSettings =
        serde_json::from_value(json!({"blockedResources":["image","media"]}))?;
    let mut editor = Editor::new(false, None, &Value::Null, Some(Uuid::new_v4()));
    editor.name = "Рабочее окно".into();
    for (custom, expected) in [(Value::Null, 2), (json!([]), 0), (json!(["font"]), 1)] {
        editor.custom["blockedResources"] = custom;
        let Rpc::Save { value, .. } = editor.save()? else {
            panic!()
        };
        let settings = ProfileSettings::resolve(&serde_json::from_value(value)?, Some(&preset));
        assert_eq!(settings.blocked_resources.unwrap().len(), expected);
        assert!(settings.window_size.is_none());
    }
    Ok(())
}

#[test]
fn startup_choices_keep_the_preset_and_clear_only_on_save() -> Result<()> {
    let key = Uuid::new_v4();
    let value = json!({"name":"Проект","presetId":key,"settings":{
        "windowSize":[1120,710],"startUrls":["https://example.org/"]
    }});
    let id = Some(Uuid::new_v4());
    let mut editor = Editor::new(false, id, &value, None);
    let initial = editor.revision();
    editor.system_window = true;
    assert_ne!(initial, editor.revision());
    let changed = editor.revision();
    editor.no_pages = true;
    assert_ne!(changed, editor.revision());
    let Rpc::Save { value: saved, .. } = editor.save()? else { panic!() };
    editor.system_window = false;
    editor.no_pages = false;
    let Rpc::Save { value: original, .. } = editor.save()? else { panic!() };
    for key in ["windowSize", "startUrls"] {
        assert_eq!(original["settings"][key], value["settings"][key]);
    }
    let base: ProfileSettings = serde_json::from_value(json!({
        "searchEngine":{"provider":"brave"},"windowSize":[1400,800],
        "startUrls":["https://example.org/docs"]
    }))?;
    let profile: Profile = serde_json::from_value(saved.clone())?;
    assert_eq!(profile.preset_id, Some(key));
    let settings = ProfileSettings::resolve(&profile, Some(&base));
    assert!(settings.window_size.is_none());
    assert_eq!(settings.start_urls, Some(Vec::new()));
    assert_eq!(json!(settings.search_engine)["provider"], "brave");
    let mut reopened = Editor::new(false, id, &saved, None);
    assert!(reopened.system_window && reopened.no_pages);
    reopened.system_window = false;
    reopened.no_pages = false;
    let Rpc::Save { value, .. } = reopened.save()? else { panic!() };
    let profile: Profile = serde_json::from_value(value)?;
    let settings = ProfileSettings::resolve(&profile, Some(&base));
    assert_eq!(settings.window_size, base.window_size);
    assert_eq!(settings.start_urls, base.start_urls);
    Ok(())
}

impl Editor {
    #[cfg(all(test,windows))]
    pub fn preview_categories(&mut self) {
        self.catalog=Some(categories::Picker::new(&json!({"ruleCategories":{"url:mail":[],"tracker:ads":[]}})));
    }

}
