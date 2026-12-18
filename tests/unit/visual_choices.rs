use super::*;

#[test]
fn size_cards_switch_from_system_and_preserve_custom_values_until_clicked() {
    let ctx = Context::default();
    let mut dimensions = String::from("1190 × 735");
    let mut system = true;
    let frame = |dimensions: &mut String, system: &mut bool, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(850., 560.))),
                events,
                ..Default::default()
            },
            |ctx| {
                let p = Palette::new(false);
                p.apply(ctx);
                CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(455.);
                        window_sizes(ui, p, dimensions, system);
                    });
                });
            },
        )
    };
    for title in ["Пропорции", "1440 × 900"] {
        frame(&mut dimensions, &mut system, vec![]);
        let output = frame(&mut dimensions, &mut system, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.galley.text() == title && s.clip_rect.contains(t.pos + vec2(5., 6.)) =>
                {
                    Some(t.pos + vec2(5., 6.))
                }
                _ => None,
            })
            .expect("visible size choice");
        assert!(system);
        assert_eq!(dimensions, "1190 × 735");
        for pressed in [true, false] {
            frame(
                &mut dimensions,
                &mut system,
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
    }
    assert!(!system);
    assert_eq!(dimensions, "1440 × 900");
}
