use super::*;

#[test]
fn region_dialog_apply_cancel_and_reset() {
    for (width, height) in [(850., 560.), (1200., 850.)] {
        let ctx = Context::default();
        let mut clock = Clock::default();
        let frame = |clock: &mut Clock, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let p = Palette::new(width < 900.);
                    p.apply(ctx);
                    CentralPanel::default().show(ctx, |ui| {
                        ScrollArea::vertical().show(ui, |ui| settings(ui, p, clock));
                    });
                },
            )
        };
        let click = |clock: &mut Clock, label: &str| {
            frame(clock, vec![]);
            let output = frame(clock, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t)
                        if t.galley.text() == label
                            && s.clip_rect.contains(t.pos + vec2(4., 6.)) =>
                    {
                        Some(t.pos + vec2(4., 6.))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label} at {width}"));
            for pressed in [true, false] {
                frame(
                    clock,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
        };
        click(&mut clock, "Выбрать город");
        click(&mut clock, "Самара");
        click(&mut clock, "Отмена");
        assert!(clock.zone.is_empty());
        click(&mut clock, "Выбрать город");
        frame(&mut clock, vec![Event::Text("Asia/Omsk".into())]);
        click(&mut clock, "Омск");
        click(&mut clock, "Применить");
        assert_eq!(clock.zone, "Asia/Omsk");
        click(&mut clock, "12 ч   07:45 PM");
        assert!(clock.format().twelve);
        click(&mut clock, "По системе");
        assert!(clock.zone.is_empty());
    }
}

#[test]
fn catalog_and_offsets() {
    assert_eq!(
        cities().len(),
        include_str!("../../crates/hutr-ui/src/assets/cities.tsv")
            .lines()
            .count()
    );
    assert!(
        cities()
            .iter()
            .all(|c| c.lat.abs() <= 90. && c.lon.abs() <= 180.)
    );
    let city = |id: &str| cities().iter().find(|c| c.id == id).unwrap();
    let winter = "2026-01-15T12:30:00Z".parse().unwrap();
    let summer = "2026-07-15T12:30:00Z".parse().unwrap();
    assert_eq!(at(city("Europe/Berlin"), winter, false).0, "UTC+1");
    assert_eq!(at(city("Europe/Berlin"), summer, false).0, "UTC+2");
    assert_eq!(at(city("Asia/Kathmandu"), winter, false).0, "UTC+5:45");
    assert_eq!(at(city("America/St_Johns"), winter, false).0, "UTC−3:30");
}

#[test]
fn profile_clocks_survive_reload_and_do_not_change_the_preset() {
    use hutr_core::model::{Profile, ProfileSettings};
    use serde_json::json;
    let preset: ProfileSettings = serde_json::from_value(json!({
        "emulation": {"timezone":"Asia/Omsk", "clockFormat":"24h", "colorScheme":"dark"}
    })).unwrap();
    let mut profile: Profile = serde_json::from_value(json!({"name":"A"})).unwrap();
    let second = profile.clone();
    let saved = |p: &Profile| ProfileSettings::resolve(p, Some(&preset));
    let mut draft = json!(saved(&profile).emulation);
    Clock::new("America/New_York", Some(ClockFormat::Regional)).write(&mut draft);
    assert_eq!(draft["colorScheme"], "dark");
    profile.settings.emulation = serde_json::from_value(draft).unwrap();
    let restored = serde_json::from_value(json!(profile)).unwrap();
    let first = session_clock(saved(&restored).emulation.as_ref());
    assert_eq!(first["zone"], "America/New_York");
    assert_eq!(first["twelve"], true);
    let other = session_clock(saved(&second).emulation.as_ref());
    assert_eq!(other["zone"], "Asia/Omsk");
    assert_eq!(other["twelve"], false);
    assert_eq!(other, session_clock(preset.emulation.as_ref()));
    let mut reset = json!(profile.settings.emulation);
    Clock::default().write(&mut reset);
    profile.settings.emulation = serde_json::from_value(reset).unwrap();
    assert!(session_clock(saved(&profile).emulation.as_ref())["zone"].is_null());
    profile.settings.emulation = None;
    assert_eq!(session_clock(saved(&profile).emulation.as_ref()), other);
}

#[test]
fn clock_rollover_and_restore() {
    let before = timestamp(75600);
    let clock = Clock {
        zone: "Asia/Omsk".into(),
        twelve: true,
        regional: false,
    };
    let encoded = serde_json::to_string(&clock).unwrap();
    let restored: Clock = serde_json::from_str(&encoded).unwrap();
    restored.during(|| {
        assert_eq!(
            timestamp(75600),
            Some(("02.01.1970".into(), "03:00:00 AM".into()))
        )
    });
    assert_eq!(timestamp(75600), before);
}
