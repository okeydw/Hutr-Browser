use super::*;
use std::f32::consts::{PI, TAU};

pub(super) fn nav_background(
    ui: &Ui,
    p: Palette,
    response: &Response,
    rect: Rect,
    selected: bool,
    group: &str,
) -> Color32 {
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("over"),
        response.hovered() || response.has_focus(),
        0.18,
    );
    let active = ui
        .ctx()
        .animate_bool_with_time(response.id.with("active"), selected, 0.22);
    let color = p
        .secondary
        .lerp_to_gamma(p.neon.gamma_multiply(0.11), active);
    ui.painter()
        .rect_filled(rect, 8, color.gamma_multiply(active.max(hover * 0.7)));
    if selected {
        let top = ui.min_rect().top();
        let y = top
            + ui.ctx().animate_value_with_time(
                ui.make_persistent_id(group),
                rect.center().y - top,
                0.21,
            );
        let marker = Rect::from_center_size(pos2(rect.left() + 2., y), vec2(3., 20.));
        controls::glow(ui, marker, 2, p.neon, 1.3);
        ui.painter().rect_filled(marker, 2, p.neon);
    }
    p.muted
        .lerp_to_gamma(p.text, hover)
        .lerp_to_gamma(p.neon, active)
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Theme,
    Refresh,
    List,
    Grid,
    Edit,
    Remove,
    Close,
}

pub(super) fn glyph(ui: &Ui, center: Pos2, code: u32, size: f32, ink: Color32) {
    if ui
        .ctx()
        .data(|d| d.get_temp::<bool>(Id::new("hutr.icons")))
        .unwrap_or_default()
    {
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            char::from_u32(code).unwrap(),
            FontId::new(size, FontFamily::Name("Lucide".into())),
            ink,
        );
    }
}

pub(super) fn button(ui: &mut Ui, p: Palette, icon: Icon) -> Response {
    let label = match icon {
        Icon::Theme if p.light => "Тёмная тема",
        Icon::Theme => "Светлая тема",
        Icon::Refresh => "Обновить",
        Icon::List => "Таблица",
        Icon::Grid => "Карточки",
        Icon::Edit => "Настройки",
        Icon::Remove => "Удалить",
        Icon::Close => "Закрыть",
    };
    let theme = matches!(icon, Icon::Theme);
    let (r, response) =
        ui.allocate_exact_size(Vec2::splat(if theme { 28. } else { 35. }), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let t = controls::hover(&response);
    let ink = if matches!(icon, Icon::Remove) {
        p.red
    } else {
        p.muted.lerp_to_gamma(p.neon, t)
    };
    let painter = ui.painter();
    let c = r.center();
    if !theme {
        controls::glow(ui, r, p.button_radius, ink, t);
        painter.rect(
            r,
            p.button_radius,
            p.secondary.lerp_to_gamma(p.soft, t),
            Stroke::new(1_f32, p.line.lerp_to_gamma(ink, t)),
            StrokeKind::Inside,
        );
    } else if response.has_focus() && !response.hovered() {
        painter.rect_stroke(
            r,
            p.button_radius,
            Stroke::new(1_f32, p.accent),
            StrokeKind::Inside,
        );
    }
    match icon {
        Icon::Theme => {
            let ink = p.muted.lerp_to_gamma(p.accent, t);
            let t = ui
                .ctx()
                .animate_bool_with_time(response.id.with("moon"), p.light, 0.28);
            let radius = 2.5 + 3.25 * t;
            let stroke = 1.4_f32;
            let outline = (0..40).map(|i| {
                let angle = TAU * i as f32 / 40.;
                let arc = Vec2::angled(angle);
                let point = if i > 30 {
                    let inner = vec2(1., -1.) + Vec2::angled(2.5 * PI - angle);
                    arc + (inner - arc) * t
                } else {
                    arc
                };
                c + point * radius
            });
            painter.add(Shape::closed_line(
                outline.collect(),
                Stroke::new(stroke, ink),
            ));
            if t < 1. {
                for i in 0..8 {
                    let v = Vec2::angled(i as f32 * TAU / 8. + t * PI / 2.);
                    painter.line_segment(
                        [c + v * (4.75 + 1.5 * t), c + v * 6.25],
                        Stroke::new(stroke, ink.gamma_multiply(1. - t)),
                    );
                }
            }
        }
        Icon::Refresh => glyph(ui, c, 0xe148, 20., ink),
        Icon::List => glyph(ui, c, 0xe10b, 21., ink),
        Icon::Grid => glyph(ui, c, 0xe104, 20., ink),
        Icon::Edit => glyph(ui, c, 0xe1f8, 19., ink),
        Icon::Remove => glyph(ui, c, 0xe18d, 20., ink),
        Icon::Close => glyph(ui, c, 0xe1b1, 21., ink),
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub(super) fn section(
    ui: &mut Ui,
    p: Palette,
    index: usize,
    label: &str,
    selected: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(166., 40.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let ink = nav_background(ui, p, &response, rect, selected, "editor");
    let painter = ui.painter();
    if response.has_focus() {
        painter.rect_stroke(rect, 8, Stroke::new(1_f32, p.accent), StrokeKind::Inside);
    }
    let c = rect.left_center() + vec2(21., 0.);
    if index == 5 {
        for side in [-1., 1.] {
            painter.arrow(c + vec2(-7., -4.) * side, vec2(14., 0.) * side, Stroke::new(1.7_f32, ink));
        }
    } else {
        glyph(ui, c, [0xe299, 0xe15b, 0xe120, 0xe205, 0xe246][index], 20., ink);
    }
    painter.text(
        rect.left_center() + vec2(40., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.5),
        ink,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}
