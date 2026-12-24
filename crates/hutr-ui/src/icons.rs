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
        .lerp_to_gamma(p.soft, active);
    ui.painter()
        .rect_filled(rect, 8, color.gamma_multiply(active.max(hover * 0.72)));
    if selected {
        let top = ui.min_rect().top();
        let y = top
            + ui.ctx().animate_value_with_time(
                ui.make_persistent_id(group),
                rect.center().y - top,
                0.21,
            );
        let marker = Rect::from_center_size(pos2(rect.left() + 2., y), vec2(2.5, 18.));
        ui.painter().rect_filled(marker, 2, p.text);
    }
    p.muted
        .lerp_to_gamma(p.text, (hover * 0.85).max(active))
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
    Database,
}

#[derive(Clone, Copy)]
pub(super) enum SectionIcon {
    Basic,
    Privacy,
    Media,
    Fingerprint,
    Organization,
    Transfer,
}

pub(super) fn draw_plus(ui: &Ui, center: Pos2, r: f32, ink: Color32) {
    let s = Stroke::new(1.7_f32, ink);
    let painter = ui.painter();
    painter.line_segment([center + vec2(-r, 0.), center + vec2(r, 0.)], s);
    painter.line_segment([center + vec2(0., -r), center + vec2(0., r)], s);
}

fn draw_arc(painter: &Painter, center: Pos2, radius: f32, start: f32, end: f32, steps: usize, s: Stroke) {
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + (end - start) * (i as f32 / steps as f32);
            center + Vec2::angled(a) * radius
        })
        .collect();
    painter.add(Shape::line(pts, s));
}

pub(super) fn draw_page(ui: &Ui, c: Pos2, page: Page, ink: Color32) {
    let painter = ui.painter();
    let s = Stroke::new(1.55_f32, ink);
    match page {
        Page::Profiles => {
            painter.circle_stroke(c + vec2(0., -3.2), 3.1, s);
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.;
                    let x = -6.2 + 12.4 * t;
                    let y = 6.2 - 3.9 * (PI * t).sin();
                    c + vec2(x, y)
                })
                .collect();
            painter.add(Shape::line(pts, s));
        }
        Page::Presets => {
            for (y, kx) in [(-4.8, -2.5), (0., 2.8), (4.8, -1.0)] {
                painter.line_segment([c + vec2(-6.6, y), c + vec2(kx - 1.9, y)], s);
                painter.line_segment([c + vec2(kx + 1.9, y), c + vec2(6.6, y)], s);
                painter.circle_stroke(c + vec2(kx, y), 1.9, s);
            }
        }
        Page::Connections => {
            painter.circle_stroke(c, 6.7, s);
            painter.line_segment([c + vec2(-6.6, 0.), c + vec2(6.6, 0.)], s);
            let meridian: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = TAU * i as f32 / 20.;
                    c + vec2(a.cos() * 2.9, a.sin() * 6.7)
                })
                .collect();
            painter.add(Shape::closed_line(meridian, s));
        }
        Page::Cookies => {
            let pts: Vec<Pos2> = (0..=18)
                .map(|i| {
                    let a = 0.5 + (TAU - 1.15) * (i as f32 / 18.);
                    c + Vec2::angled(a) * 6.5
                })
                .chain([c + vec2(3.6, -0.8), c + vec2(5.4, -3.2)])
                .collect();
            painter.add(Shape::closed_line(pts, s));
            for d in [vec2(-2.2, -2.3), vec2(-2.6, 2.2), vec2(1.4, 2.8)] {
                painter.circle_filled(c + d, 1.1, ink);
            }
        }
        Page::Passwords => {
            let body = Rect::from_center_size(c + vec2(0., 2.6), vec2(11.6, 8.2));
            painter.rect_stroke(body, 2.0, s, StrokeKind::Middle);
            draw_arc(painter, c + vec2(0., -1.5), 3.3, PI, TAU, 12, s);
            painter.line_segment([c + vec2(0., 1.8), c + vec2(0., 3.9)], s);
        }
        Page::Extensions => {
            for (x, y) in [(-3.4, 3.4), (3.4, 3.4), (-3.4, -3.4)] {
                let r = Rect::from_center_size(c + vec2(x, y), vec2(5.0, 5.0));
                painter.rect_stroke(r, 1.2, s, StrokeKind::Middle);
            }
            let r = Rect::from_center_size(c + vec2(4.2, -4.2), vec2(4.8, 4.8));
            painter.rect_stroke(r, 1.2, s, StrokeKind::Middle);
        }
        Page::Scenarios => {
            painter.add(Shape::closed_line(
                vec![c + vec2(-4.4, -5.8), c + vec2(6.0, 0.), c + vec2(-4.4, 5.8)],
                s,
            ));
        }
        Page::Runs => {
            painter.add(Shape::line(
                vec![
                    c + vec2(-7.0, 0.),
                    c + vec2(-3.4, 0.),
                    c + vec2(-1.4, -5.6),
                    c + vec2(1.4, 5.6),
                    c + vec2(3.4, 0.),
                    c + vec2(7.0, 0.),
                ],
                s,
            ));
        }
        Page::Synchronizer => {
            painter.rect_stroke(
                Rect::from_min_max(c + vec2(-7.0, -6.5), c + vec2(1.5, 1.5)),
                2.0,
                s,
                StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_min_max(c + vec2(-1.5, -1.5), c + vec2(7.0, 6.5)),
                2.0,
                s,
                StrokeKind::Middle,
            );
            painter.line_segment([c + vec2(-4.2, -3.0), c + vec2(-0.8, -3.0)], s);
            painter.line_segment([c + vec2(0.8, 3.0), c + vec2(4.2, 3.0)], s);
        }
        Page::Virtualization => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(10.0, 10.0)),
                1.8,
                s,
                StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(4.2, 4.2)),
                0.8,
                s,
                StrokeKind::Middle,
            );
            for off in [-2.4, 2.4] {
                painter.line_segment([c + vec2(off, -5.0), c + vec2(off, -7.2)], s);
                painter.line_segment([c + vec2(off, 5.0), c + vec2(off, 7.2)], s);
                painter.line_segment([c + vec2(-5.0, off), c + vec2(-7.2, off)], s);
                painter.line_segment([c + vec2(5.0, off), c + vec2(7.2, off)], s);
            }
        }
        Page::Journal => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(10.8, 13.4)),
                1.8,
                s,
                StrokeKind::Middle,
            );
            for (y, w) in [(-2.8, 3.0), (0.4, 3.0), (3.4, 1.4)] {
                painter.line_segment([c + vec2(-3.0, y), c + vec2(w, y)], s);
            }
        }
        Page::Settings => {
            painter.circle_stroke(c, 2.5, s);
            let pts: Vec<Pos2> = (0..16)
                .map(|i| {
                    let a = TAU * i as f32 / 16.;
                    let rad = if i % 2 == 0 { 6.8 } else { 5.2 };
                    c + Vec2::angled(a) * rad
                })
                .collect();
            painter.add(Shape::closed_line(pts, s));
        }
    }
}

fn draw_section_icon(ui: &Ui, c: Pos2, icon: SectionIcon, ink: Color32) {
    let painter = ui.painter();
    let s = Stroke::new(1.55_f32, ink);
    match icon {
        SectionIcon::Basic => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(11.6, 11.6)),
                2.2,
                s,
                StrokeKind::Middle,
            );
            painter.line_segment([c + vec2(-3.2, -1.8), c + vec2(3.2, -1.8)], s);
            painter.line_segment([c + vec2(-3.2, 2.0), c + vec2(1.4, 2.0)], s);
        }
        SectionIcon::Privacy => {
            painter.add(Shape::closed_line(
                vec![
                    c + vec2(0., -6.6),
                    c + vec2(5.4, -4.4),
                    c + vec2(4.6, 1.8),
                    c + vec2(0., 6.6),
                    c + vec2(-4.6, 1.8),
                    c + vec2(-5.4, -4.4),
                ],
                s,
            ));
        }
        SectionIcon::Media => {
            painter.rect_stroke(
                Rect::from_center_size(c + vec2(-1.6, 0.), vec2(9.2, 7.6)),
                1.8,
                s,
                StrokeKind::Middle,
            );
            painter.add(Shape::closed_line(
                vec![
                    c + vec2(3.2, -1.2),
                    c + vec2(6.6, -3.4),
                    c + vec2(6.6, 3.4),
                    c + vec2(3.2, 1.2),
                ],
                s,
            ));
        }
        SectionIcon::Fingerprint => {
            draw_arc(painter, c + vec2(0., 0.8), 6.2, PI * 1.1, TAU * 0.96, 14, s);
            draw_arc(painter, c + vec2(0., 0.8), 3.9, PI * 0.95, TAU * 1.02, 12, s);
            draw_arc(painter, c + vec2(0., 0.8), 1.8, PI * 0.85, TAU * 1.0, 8, s);
        }
        SectionIcon::Organization => {
            painter.add(Shape::closed_line(
                vec![
                    c + vec2(-6.2, -5.0),
                    c + vec2(-1.6, -5.0),
                    c + vec2(0., -3.0),
                    c + vec2(6.2, -3.0),
                    c + vec2(6.2, 5.2),
                    c + vec2(-6.2, 5.2),
                ],
                s,
            ));
        }
        SectionIcon::Transfer => {
            painter.line_segment([c + vec2(-6.2, -2.6), c + vec2(5.4, -2.6)], s);
            painter.add(Shape::line(
                vec![c + vec2(2.6, -5.4), c + vec2(5.8, -2.6), c + vec2(2.6, 0.2)],
                s,
            ));
            painter.line_segment([c + vec2(6.2, 2.8), c + vec2(-5.4, 2.8)], s);
            painter.add(Shape::line(
                vec![c + vec2(-2.6, 0.0), c + vec2(-5.8, 2.8), c + vec2(-2.6, 5.6)],
                s,
            ));
        }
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
        Icon::Database => "Список доменов и GeoSite",
    };
    let theme = matches!(icon, Icon::Theme);
    let (r, response) =
        ui.allocate_exact_size(Vec2::splat(if theme { 28. } else { 35. }), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let t = controls::hover(&response);
    let ink = p.muted.lerp_to_gamma(p.text, t);
    let s = Stroke::new(1.55_f32, ink);
    let painter = ui.painter();
    let c = r.center();
    if !theme {
        painter.rect(
            r,
            p.button_radius,
            p.secondary.lerp_to_gamma(p.soft, t),
            Stroke::new(1_f32, p.line.lerp_to_gamma(p.hover, t)),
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
            let morph = ui
                .ctx()
                .animate_bool_with_time(response.id.with("moon"), p.light, 0.28);
            let radius = 2.5 + 3.25 * morph;
            let stroke = 1.4_f32;
            let outline = (0..40).map(|i| {
                let angle = TAU * i as f32 / 40.;
                let arc = Vec2::angled(angle);
                let point = if i > 30 {
                    let inner = vec2(1., -1.) + Vec2::angled(2.5 * PI - angle);
                    arc + (inner - arc) * morph
                } else {
                    arc
                };
                c + point * radius
            });
            painter.add(Shape::closed_line(
                outline.collect(),
                Stroke::new(stroke, ink),
            ));
            if morph < 1. {
                for i in 0..8 {
                    let v = Vec2::angled(i as f32 * TAU / 8. + morph * PI / 2.);
                    painter.line_segment(
                        [c + v * (4.75 + 1.5 * morph), c + v * 6.25],
                        Stroke::new(stroke, ink.gamma_multiply(1. - morph)),
                    );
                }
            }
        }
        Icon::Refresh => {
            draw_arc(painter, c, 6.0, -PI * 0.2, PI * 1.45, 16, s);
            let tip = c + Vec2::angled(-PI * 0.2) * 6.0;
            painter.add(Shape::line(
                vec![tip + vec2(-0.6, -4.4), tip, tip + vec2(-4.4, -0.4)],
                s,
            ));
        }
        Icon::List => {
            for y in [-4.6, 0., 4.6] {
                painter.circle_filled(c + vec2(-6.0, y), 1.15, ink);
                painter.line_segment([c + vec2(-2.6, y), c + vec2(6.6, y)], s);
            }
        }
        Icon::Grid => {
            for (x, y) in [(-3.6, -3.6), (3.6, -3.6), (-3.6, 3.6), (3.6, 3.6)] {
                painter.rect_stroke(
                    Rect::from_center_size(c + vec2(x, y), vec2(5.2, 5.2)),
                    1.4,
                    s,
                    StrokeKind::Middle,
                );
            }
        }
        Icon::Edit => {
            for (y, kx) in [(-3.4, -2.0), (3.4, 2.4)] {
                painter.line_segment([c + vec2(-6.6, y), c + vec2(kx - 2.1, y)], s);
                painter.line_segment([c + vec2(kx + 2.1, y), c + vec2(6.6, y)], s);
                painter.circle_stroke(c + vec2(kx, y), 2.1, s);
            }
        }
        Icon::Remove => {
            painter.line_segment([c + vec2(-6.0, -4.2), c + vec2(6.0, -4.2)], s);
            painter.rect_stroke(
                Rect::from_min_max(c + vec2(-2.2, -6.4), c + vec2(2.2, -4.2)),
                0.8,
                s,
                StrokeKind::Middle,
            );
            painter.add(Shape::closed_line(
                vec![
                    c + vec2(-4.6, -4.2),
                    c + vec2(-3.8, 6.2),
                    c + vec2(3.8, 6.2),
                    c + vec2(4.6, -4.2),
                ],
                s,
            ));
            painter.line_segment([c + vec2(-1.4, -1.6), c + vec2(-1.4, 3.8)], s);
            painter.line_segment([c + vec2(1.4, -1.6), c + vec2(1.4, 3.8)], s);
        }
        Icon::Close => {
            painter.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], s);
            painter.line_segment([c + vec2(5.0, -5.0), c + vec2(-5.0, 5.0)], s);
        }
        Icon::Database => {
            let box_rect = Rect::from_center_size(c, vec2(12.8, 13.6));
            painter.rect_stroke(box_rect, 2.0, s, StrokeKind::Middle);
            for y in [-2.2, 2.2] {
                painter.line_segment(
                    [pos2(box_rect.left(), c.y + y), pos2(box_rect.right(), c.y + y)],
                    s,
                );
            }
            for y in [-4.5, 0., 4.5] {
                painter.circle_filled(pos2(box_rect.left() + 3.4, c.y + y), 0.9, ink);
            }
        }
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub(super) fn section(
    ui: &mut Ui,
    p: Palette,
    icon: SectionIcon,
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
    draw_section_icon(ui, c, icon, ink);
    painter.text(
        rect.left_center() + vec2(40., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.5),
        ink,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn wizard_step(
    ui: &mut Ui,
    p: Palette,
    index: usize,
    current: usize,
    label: &str,
) -> Response {
    let active = index == current;
    let done = index < current;
    let font = if active {
        theme::medium(ui, 13.5)
    } else {
        FontId::proportional(13.5)
    };
    let ink = if active || done { p.text } else { p.muted };
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let width = text.size().x + 42.;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, label)
    });
    let hover = controls::hover(&response);
    let bg = if active {
        p.soft
    } else {
        p.secondary.lerp_to_gamma(p.soft, hover * 0.7)
    };
    let border = if active {
        p.text.gamma_multiply(0.55)
    } else {
        p.line.lerp_to_gamma(p.hover, hover)
    };
    let painter = ui.painter();
    painter.rect(rect, 8, bg, Stroke::new(1_f32, border), StrokeKind::Inside);
    let dot = rect.left_center() + vec2(16., 0.);
    if done {
        painter.circle_filled(dot, 7.5, p.text);
        painter.add(Shape::line(
            vec![dot + vec2(-3.2, 0.2), dot + vec2(-0.8, 2.7), dot + vec2(3.6, -2.5)],
            Stroke::new(1.7_f32, p.base),
        ));
    } else if active {
        painter.circle_filled(dot, 7.5, p.text);
        painter.text(
            dot,
            Align2::CENTER_CENTER,
            (index + 1).to_string(),
            FontId::proportional(10.5),
            p.base,
        );
    } else {
        painter.circle_stroke(dot, 7.5, Stroke::new(1.25_f32, p.muted));
        painter.text(
            dot,
            Align2::CENTER_CENTER,
            (index + 1).to_string(),
            FontId::proportional(10.5),
            p.muted,
        );
    }
    painter.galley(
        pos2(rect.left() + 30., rect.center().y - text.size().y * 0.5),
        text,
        ink,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn draw_profile_glyph(
    ui: &Ui,
    c: Pos2,
    key: &str,
    scale: f32,
    color: Color32,
) -> bool {
    let p = ui.painter();
    let s = Stroke::new((1.65 * scale).max(1.1), color);
    let r = |x: f32, y: f32| c + vec2(x * scale, y * scale);
    match key {
        "globe" => {
            p.circle_stroke(c, 8.2 * scale, s);
            p.line_segment([r(-8.2, 0.), r(8.2, 0.)], s);
            p.line_segment([r(0., -8.2), r(0., 8.2)], s);
            p.add(Shape::line(vec![r(0., -8.2), r(-4., -3.), r(-4., 3.), r(0., 8.2)], s));
            p.add(Shape::line(vec![r(0., -8.2), r(4., -3.), r(4., 3.), r(0., 8.2)], s));
        }
        "shield" => {
            p.add(Shape::closed_line(
                vec![r(0., -8.5), r(6.8, -5.4), r(5.8, 2.6), r(0., 8.5), r(-5.8, 2.6), r(-6.8, -5.4)],
                s,
            ));
            p.add(Shape::line(vec![r(-2.6, 0.2), r(-0.6, 2.3), r(3.2, -2.0)], s));
        }
        "shopping" => {
            p.add(Shape::closed_line(
                vec![r(-6.2, -2.4), r(6.2, -2.4), r(7.2, 7.6), r(-7.2, 7.6)],
                s,
            ));
            p.add(Shape::line(vec![r(-3.4, -2.4), r(-3.4, -6.8), r(3.4, -6.8), r(3.4, -2.4)], s));
        }
        "wallet" => {
            p.rect_stroke(Rect::from_min_max(r(-7.8, -5.6), r(7.8, 6.4)), (2. * scale).max(1.) as u8, s, StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(r(2.0, -1.6), r(7.8, 2.8)), (1. * scale).max(1.) as u8, s, StrokeKind::Middle);
        }
        "chat" => {
            p.add(Shape::closed_line(
                vec![r(-7.8, -6.4), r(7.8, -6.4), r(7.8, 3.0), r(-1.2, 3.0), r(-5.4, 7.2), r(-4.8, 3.0), r(-7.8, 3.0)],
                s,
            ));
        }
        "briefcase" => {
            p.rect_stroke(Rect::from_min_max(r(-7.8, -3.4), r(7.8, 6.8)), (1.8 * scale).max(1.) as u8, s, StrokeKind::Middle);
            p.add(Shape::line(vec![r(-3.2, -3.4), r(-3.2, -6.8), r(3.2, -6.8), r(3.2, -3.4)], s));
            p.line_segment([r(-7.8, 1.2), r(7.8, 1.2)], s);
        }
        "code" => {
            p.add(Shape::line(vec![r(-3.6, -4.6), r(-8.2, 0.), r(-3.6, 4.6)], s));
            p.add(Shape::line(vec![r(3.6, -4.6), r(8.2, 0.), r(3.6, 4.6)], s));
            p.line_segment([r(1.5, -6.6), r(-1.5, 6.6)], s);
        }
        "megaphone" => {
            p.add(Shape::closed_line(
                vec![r(-7.4, -2.5), r(-2.8, -2.5), r(5.6, -6.8), r(5.6, 5.2), r(-2.8, 1.8), r(-7.4, 1.8)],
                s,
            ));
            p.line_segment([r(-3.6, 2.0), r(-2.4, 7.0)], s);
        }
        "game" => {
            p.add(Shape::closed_line(
                vec![r(-7.4, -3.6), r(7.4, -3.6), r(8.6, 4.8), r(4.4, 5.8), r(2.2, 2.4), r(-2.2, 2.4), r(-4.4, 5.8), r(-8.6, 4.8)],
                s,
            ));
            p.line_segment([r(-5.0, -0.4), r(-1.8, -0.4)], s);
            p.line_segment([r(-3.4, -2.0), r(-3.4, 1.2)], s);
            p.circle_filled(r(3.8, -0.4), (1.3 * scale).max(0.9), color);
        }
        "key" => {
            p.circle_stroke(r(-4.0, 0.), 3.4 * scale, s);
            p.line_segment([r(-0.6, 0.), r(8.0, 0.)], s);
            p.line_segment([r(4.4, 0.), r(4.4, 3.8)], s);
            p.line_segment([r(7.2, 0.), r(7.2, 3.0)], s);
        }
        "bot" => {
            p.rect_stroke(Rect::from_min_max(r(-7.0, -3.4), r(7.0, 6.8)), (2.2 * scale).max(1.) as u8, s, StrokeKind::Middle);
            p.line_segment([r(0., -3.4), r(0., -7.0)], s);
            p.circle_filled(r(0., -7.8), (1.4 * scale).max(1.), color);
            p.circle_filled(r(-2.8, 1.0), (1.3 * scale).max(0.9), color);
            p.circle_filled(r(2.8, 1.0), (1.3 * scale).max(0.9), color);
        }
        "star" => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = std::f32::consts::PI * (i as f32 / 5. - 0.5);
                let rad = if i % 2 == 0 { 8.4 } else { 3.7 };
                pts.push(r(angle.cos() * rad, angle.sin() * rad));
            }
            p.add(Shape::closed_line(pts, s));
        }
        _ => return false,
    }
    true
}

pub(super) fn encode_custom_icon(path: &Path) -> Result<String> {
    use base64::Engine as _;
    use image::imageops::FilterType;
    use std::io::{Cursor, Read};
    let max = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= max as usize, "Выберите изображение до 16 МБ");
    let img = image::load_from_memory(&bytes)?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let resized = cropped.resize_exact(64, 64, FilterType::Lanczos3);
    let mut out = Cursor::new(Vec::new());
    resized.write_to(&mut out, image::ImageFormat::Png)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(out.into_inner());
    let result = format!("{}{encoded}", hutr_core::profile_badge::CUSTOM_PNG_PREFIX);
    hutr_core::profile_badge::normalize_icon(Some(&result))?
        .ok_or_else(|| anyhow::anyhow!("Не удалось закодировать иконку"))
}

fn custom_icon_texture(ui: &Ui, icon: &str) -> Option<TextureHandle> {
    use base64::Engine as _;
    let id = Id::new(("hutr.profile_icon", icon));
    if let Some(handle) = ui.ctx().data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    let payload = icon.strip_prefix(hutr_core::profile_badge::CUSTOM_PNG_PREFIX)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(payload).ok()?;
    let rgba = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let image = ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    );
    let handle = ui.ctx().load_texture("hutr-profile-icon", image, TextureOptions::LINEAR);
    ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
    Some(handle)
}

pub(super) fn paint_profile_badge(
    ui: &Ui,
    rect: Rect,
    id: Option<Uuid>,
    name: &str,
    icon: Option<&str>,
    icon_color: Option<u8>,
    font_size: f32,
) {
    let radius = (rect.width() * 0.28).round() as u8;
    let [red, green, blue] =
        hutr_core::profile_badge::color_with(id.unwrap_or_else(Uuid::nil), icon_color);
    ui.painter()
        .rect_filled(rect, radius, Color32::from_rgb(red, green, blue));
    if let Some(data) = icon.filter(|s| s.starts_with(hutr_core::profile_badge::CUSTOM_PNG_PREFIX)) {
        if let Some(tex) = custom_icon_texture(ui, data) {
            ui.painter().image(
                tex.id(),
                rect.shrink(1.5),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            return;
        }
    }
    if let Some(key) = icon {
        if draw_profile_glyph(ui, rect.center(), key, rect.width() / 34., Color32::WHITE) {
            return;
        }
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        hutr_core::profile_badge::initials(name),
        theme::medium(ui, font_size),
        Color32::WHITE,
    );
}
