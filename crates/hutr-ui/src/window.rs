use super::{background::Background, Palette};
use eframe::egui::*;

const HEIGHT: f32 = 48.;
const BUTTON: f32 = 44.;

fn resize_edge(rect: Rect, pos: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    use ResizeDirection::*;
    if !rect.contains(pos) {
        return None;
    }
    let left = pos.x < rect.left() + 5.;
    let right = pos.x > rect.right() - 5.;
    let top = pos.y < rect.top() + 5.;
    let bottom = pos.y > rect.bottom() - 5.;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some((NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((South, CursorIcon::ResizeVertical)),
        _ => None,
    }
}

pub(super) fn title_bar(ctx: &Context, p: Palette,logo:&Background,hidden:bool) {
    let (maximized, fullscreen) = ctx.input(|i| {
        (
            i.viewport().maximized.unwrap_or(false),
            i.viewport().fullscreen.unwrap_or(false),
        )
    });
    let edge = if maximized || fullscreen {
        None
    } else {
        ctx.pointer_hover_pos()
            .and_then(|pos| resize_edge(ctx.screen_rect(), pos))
    };
    if let Some((direction, cursor)) = edge {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
    TopBottomPanel::top("window-controls")
        .exact_height(HEIGHT)
        .frame(Frame::new().fill(p.side))
        .show(ctx, |ui| {
            let bar = ui.max_rect();
            let painter = ui.painter();
            painter.hline(
                bar.x_range(),
                bar.bottom() - 0.5,
                Stroke::new(1_f32, p.line),
            );
            let mac_controls = cfg!(target_os = "macos");
            if mac_controls {
                let lights = [
                    ("Закрыть", Color32::from_rgb(255, 95, 87), ViewportCommand::Close),
                    ("Свернуть", Color32::from_rgb(254, 188, 46), ViewportCommand::Minimized(true)),
                    (
                        if maximized { "Восстановить" } else { "Развернуть" },
                        Color32::from_rgb(40, 200, 64),
                        ViewportCommand::Maximized(!maximized),
                    ),
                ];
                for (index, (label, color, command)) in lights.into_iter().enumerate() {
                    let center = pos2(bar.left() + 20. + index as f32 * 20., bar.center().y);
                    let rect = Rect::from_center_size(center, Vec2::splat(16.));
                    let response = ui.interact(rect, ui.id().with(("mac", index)), Sense::click());
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
                    painter.circle_filled(center, 6., color);
                    if response.on_hover_text(label).clicked() {
                        ctx.send_viewport_cmd(command);
                    }
                }
                if !hidden { logo.paint_logo(ui, bar.left_center() + vec2(84., 0.), p); }
                let mut handle = bar;
                handle.set_left(bar.left() + 76.);
                let drag = ui.interact(
                    handle.shrink(5.),
                    ui.id().with("drag"),
                    Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started_by(PointerButton::Primary) && edge.is_none() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                return;
            }
            if !hidden {logo.paint_logo(ui,bar.left_center()+vec2(22.,0.),p);}
            let start = bar.right() - 3. * BUTTON - 9.;
            let mut handle = bar;
            handle.set_right(start);
            let drag = ui.interact(
                handle.shrink(5.),
                ui.id().with("drag"),
                Sense::click_and_drag(),
            );
            if drag.double_clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started_by(PointerButton::Primary) && edge.is_none() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            let controls = [
                ("Свернуть", ViewportCommand::Minimized(true)),
                (
                    if maximized {
                        "Восстановить"
                    } else {
                        "Развернуть"
                    },
                    ViewportCommand::Maximized(!maximized),
                ),
                ("Закрыть", ViewportCommand::Close),
            ];
            for (index, (label, command)) in controls.into_iter().enumerate() {
                let center = pos2(start + BUTTON * (index as f32 + 0.5), bar.center().y);
                let rect = Rect::from_center_size(center, vec2(BUTTON - 4., 34.));
                let response = ui.interact(rect, ui.id().with(index), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
                let hover = super::controls::hover(&response);
                let close = index == 2;
                if hover > 0.01 {
                    painter.rect_filled(
                        rect,
                        8,
                        if close {
                            Color32::from_rgb(192, 47, 75).gamma_multiply(hover)
                        } else {
                            p.soft.gamma_multiply(hover)
                        },
                    );
                }
                let stroke = Stroke::new(
                    1.4_f32,
                    if close {
                        p.text.lerp_to_gamma(Color32::WHITE, hover)
                    } else {
                        p.text
                    },
                );
                let line = |a, b| {
                    painter.line_segment([center + a, center + b], stroke);
                };
                let square = |shift, side, fill| {
                    painter.rect(
                        Rect::from_center_size(center + shift, Vec2::splat(side)),
                        1,
                        fill,
                        stroke,
                        StrokeKind::Inside,
                    );
                };
                match index {
                    0 => line(vec2(-6., 2.), vec2(6., 2.)),
                    1 if maximized => {
                        square(vec2(1.5, -1.5), 10., Color32::TRANSPARENT);
                        square(vec2(-1.5, 1.5), 10., if hover > 0.01 { p.soft } else { p.side });
                    }
                    1 => square(Vec2::ZERO, 12., Color32::TRANSPARENT),
                    _ => {
                        line(vec2(-5., -5.), vec2(5., 5.));
                        line(vec2(-5., 5.), vec2(5., -5.));
                    }
                }
                if response.on_hover_text(label).clicked() {
                    ctx.send_viewport_cmd(command);
                }
            }
        });
}

#[cfg(test)]
#[path = "../../../tests/unit/window.rs"]
mod tests;
