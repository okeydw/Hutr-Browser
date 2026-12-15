use super::*;

#[test]
fn import_is_a_draft_until_reviewed_in_the_editor() -> Result<()> {
    let ctx = eframe::egui::Context::default();
    for (width, preset) in [(850., false), (1376., true)] {
        let mut editor = Editor::new(preset, None, &Value::Null, None);
        editor.name = "Работа".into();
        editor.tab = 5;
        editor.transfer.text =
            r#"{"version":1,"changes":{"windowSize":[1030,705],"searchProvider":"brave"}}"#.into();
        let initial = editor.revision();
        let mut draw = |events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 830.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let p = Palette::new(preset);
                    p.apply(ctx);
                    CentralPanel::default().show(ctx, |ui| {
                        ui.set_width((width - 88.).min(990.));
                        let mut task = None;
                        let mut error = None;
                        editor.show(
                            ui,
                            p,
                            &json!({"config":{}}),
                            initial,
                            &mut task,
                            &mut false,
                            &mut error,
                        );
                        assert!(task.is_none() && error.is_none());
                    });
                },
            )
        };
        draw(vec![]);
        let frame = draw(vec![]);
        let point = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Перенести в форму" => {
                    let center = t.pos + t.galley.rect.center().to_vec2();
                    assert!(s.clip_rect.contains(center));
                    Some(center)
                }
                _ => None,
            })
            .expect("import button");
        let click = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        draw(vec![Event::PointerMoved(point), click(true)]);
        draw(vec![click(false)]);
        assert_eq!(editor.tab, 0);
        assert_eq!(editor.search, "brave");
        assert_eq!(editor.name, "Работа");
        assert_ne!(editor.revision(), initial);
    }
    Ok(())
}

#[test]
fn preview_and_export_do_not_save_or_override_other_fields() -> Result<()> {
    let id = Uuid::new_v4();
    let profile = json!({"name":"Work","settings":{"windowSize":[1000,700],"searchEngine":{"provider":"brave"},"startUrls":["https://example.org"]}});
    let config = json!({"profiles":{id.to_string():profile}});
    let mut editor = Editor::new(false, Some(id), &profile, None);
    let original = editor.revision();
    let text = editor.export_settings(&config)?;
    assert!(!text.contains("example.org"));
    let root = tempfile::tempdir()?;
    let path = root.path().join("Настройки.json");
    write(&path, &text)?;
    assert!(write(&path, "overwrite").is_err());
    assert_eq!(read(&path)?, text);
    assert_eq!(original, editor.revision());
    let patch = r#"{"version":1,"changes":{"windowSize":"system","startUrls":[]}}"#;
    editor.apply_template(preview(patch)?)?;
    assert_ne!(original, editor.revision());
    let Rpc::Save { value, .. } = editor.save()? else {
        panic!()
    };
    assert_eq!(value["name"], "Work");
    assert_eq!(value["settings"]["searchEngine"]["provider"], "brave");
    assert_eq!(value["settings"]["systemWindowSize"], true);
    assert_eq!(value["settings"]["startUrls"], json!([]));
    editor.isolated = true;
    let before = editor.revision();
    let bad = preview(
        r#"{"version":1,"changes":{"windowSize":[800,600],"startUrls":["https://example.org"]}}"#,
    )?;
    assert!(editor.apply_template(bad).is_err());
    assert_eq!(before, editor.revision());
    Ok(())
}
