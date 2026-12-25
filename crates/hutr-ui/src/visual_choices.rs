use super::*;

#[cfg(test)]
#[path = "../../../tests/unit/visual_choices.rs"]
mod tests;

fn tile(ui: &mut Ui, p: Palette, size: Vec2, title: &str, active: bool) -> (Rect, Response) {
    let (r, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, title)
    });
    let t = controls::hover(&response);
    let fill = if active {
        p.soft
    } else {
        p.panel.lerp_to_gamma(p.hover, t)
    };
    let border = if active {
        p.accent
    } else {
        p.border.lerp_to_gamma(p.accent, t)
    };
    ui.painter()
        .rect(r, 8, fill, Stroke::new(1_f32, border), StrokeKind::Inside);
    (r, response.on_hover_cursor(CursorIcon::PointingHand))
}

pub(super) fn languages<'a>(
    ui: &mut Ui,
    p: Palette,
    current: &mut &'a str,
    languages: &[(&'a str, &str)],
) {
    ui.set_width(362.);
    ui.spacing_mut().item_spacing = Vec2::splat(6.);
    for pair in languages.chunks(2) {
        ui.horizontal(|ui| {
            for &(code, label) in pair {
                let active = *current == code;
                let (r, response) = tile(ui, p, vec2(178., 48.), label, active);
                let badge =
                    Rect::from_center_size(r.left_center() + vec2(23., 0.), Vec2::splat(30.));
                ui.painter()
                    .rect_filled(badge, 7, if active { p.accent } else { p.soft });
                let tag = code.split('-').next().unwrap_or("").to_ascii_uppercase();
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    if tag.is_empty() { "Aa" } else { &tag },
                    theme::medium(ui, 13.),
                    if active { p.primary_text } else { p.accent },
                );
                let text = if code == "zh-CN" {
                    "Китайский"
                } else {
                    label
                };
                ui.painter().text(
                    r.left_center() + vec2(46., 0.),
                    Align2::LEFT_CENTER,
                    text,
                    theme::medium(ui, 14.),
                    p.text,
                );
                if response.clicked() {
                    *current = code;
                    ui.close_menu();
                }
                response.on_hover_text(label);
            }
        });
    }
}

fn screen(ui: &Ui, p: Palette, c: Pos2, w: u32, h: u32, active: bool) {
    let scale = (39. / w as f32).min(28. / h as f32);
    let r = Rect::from_center_size(c, vec2(w as f32, h as f32) * scale);
    let ink = if active { p.accent } else { p.muted };
    ui.painter().rect(
        r,
        3,
        ink.gamma_multiply(0.10),
        Stroke::new(1.3_f32, ink),
        StrokeKind::Inside,
    );
    ui.painter()
        .hline(r.x_range(), r.top() + 5., Stroke::new(1_f32, ink));
}

pub(super) fn window_sizes(ui: &mut Ui, p: Palette, dimensions: &mut String, system: &mut bool) {
    let options = [
        (1024, 768, "4:3"),
        (1280, 720, "16:9"),
        (1366, 768, "16:9"),
        (1440, 900, "16:10"),
        (1920, 1080, "16:9"),
        (2560, 1440, "16:9"),
        (900, 1440, "10:16"),
        (1080, 1920, "9:16"),
        (393, 852, "iOS"),
        (412, 915, "Android"),
    ];
    let current = startup::parse_window(dimensions).ok();
    controls::select("profile-window-templates")
        .width(151.)
        .height(280.)
        .selected_text("Пропорции")
        .show_ui(ui, |ui| {
            ui.set_width(366.);
            ui.spacing_mut().item_spacing = Vec2::splat(6.);
            for pair in options.chunks(2) {
                ui.horizontal(|ui| {
                    for &(w, h, ratio) in pair {
                        let active = !*system && current == Some([w, h]);
                        let title = format!("{w} × {h}");
                        let (r, response) = tile(ui, p, vec2(180., 54.), &title, active);
                        screen(ui, p, r.left_center() + vec2(29., 0.), w, h, active);
                        ui.painter().text(
                            r.left_center() + vec2(58., -9.),
                            Align2::LEFT_CENTER,
                            &title,
                            theme::medium(ui, 14.),
                            p.text,
                        );
                        ui.painter().text(
                            r.left_center() + vec2(58., 10.),
                            Align2::LEFT_CENTER,
                            ratio,
                            FontId::proportional(12.),
                            p.muted,
                        );
                        if response.clicked() {
                            *system = false;
                            *dimensions = title;
                            ui.close_menu();
                        }
                    }
                });
            }
        });
}
