use super::Palette;
use eframe::egui::*;

pub(super) fn transition(ui: &mut Ui, key: &str, page: usize) {
    let id = ui.make_persistent_id(key);
    let now = ui.input(|input| input.time);
    let start = ui.ctx().data_mut(|data| {
        let change = data.get_temp_mut_or_insert_with(id, || (page, now - 1.));
        if change.0 != page {
            *change = (page, now);
        }
        change.1
    });
    let t = ((now - start) / 0.22).clamp(0., 1.) as f32;
    if t < 1. {
        ui.multiply_opacity(1. - 0.78 * (1. - t).powi(2));
        ui.ctx().request_repaint();
    }
}

fn palette(ui: &Ui) -> Palette {
    ui.ctx()
        .data(|d| d.get_temp::<Palette>(Id::new("hutr.palette")))
        .unwrap_or_else(|| Palette::new(!ui.visuals().dark_mode))
}

fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    from.lerp_to_gamma(to, t)
}

pub(super) fn glow(ui: &Ui, rect: Rect, radius: u8, color: Color32, amount: f32) {
    if amount <= 0.01 || !ui.is_rect_visible(rect) {
        return;
    }
    let strength = if ui.visuals().dark_mode {
        amount
    } else {
        amount * 0.65
    };
    for (width, alpha) in [(9_f32, 0.016), (6., 0.029), (3., 0.045), (1.5, 0.07)] {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(width, color.gamma_multiply(alpha * strength)),
            StrokeKind::Outside,
        );
    }
}

pub(super) fn hover(response: &Response) -> f32 {
    let t = response.ctx.animate_bool_with_time(
        response.id.with("hutr.hover"),
        response.enabled() && (response.hovered() || response.has_focus()),
        0.16,
    );
    t * t * (3. - 2. * t)
}

pub(super) fn list_row<R>(
    ui: &mut Ui,
    frame: Frame,
    p: Palette,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut prepared = frame.begin(ui);
    let inner = contents(&mut prepared.content_ui);
    let rect = prepared.content_ui.min_rect() + frame.inner_margin;
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(
            prepared.content_ui.id().with("row-highlight"),
            ui.is_enabled() && ui.rect_contains_pointer(rect),
            0.18,
        );
        prepared.frame.fill = mix(frame.fill, p.neon, t * 0.045);
        prepared.frame.stroke.color = mix(frame.stroke.color, p.neon, t * 0.42);
    }
    prepared.end(ui);
    inner
}

pub(super) trait InteractiveUi {
    fn neon_button(&mut self, label: impl Into<WidgetText>) -> Response;
    fn neon_link(&mut self, label: impl Into<WidgetText>) -> Response;
}

impl InteractiveUi for Ui {
    fn neon_button(&mut self, label: impl Into<WidgetText>) -> Response {
        self.add(GlowButton::new(label))
    }

    fn neon_link(&mut self, label: impl Into<WidgetText>) -> Response {
        self.add(GlowLink::new(label))
    }
}

pub(super) struct GlowLink(WidgetText, Option<Vec2>);

impl GlowLink {
    pub fn new(label: impl Into<WidgetText>) -> Self {
        Self(label.into(), None)
    }

    pub fn title(ui: &Ui, label: &str, width: f32) -> Self {
        Self(
            RichText::new(label)
                .font(super::theme::medium(ui, 16.))
                .into(),
            Some(vec2(width, 34.)),
        )
    }
}

impl Widget for GlowLink {
    fn ui(self, ui: &mut Ui) -> Response {
        let p = palette(ui);
        let width = self.1.map_or(ui.available_width(), |size| size.x);
        let text = self.0.into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            width.max(1.),
            TextStyle::Button,
        );
        let (rect, response) = ui.allocate_exact_size(
            self.1
                .unwrap_or_else(|| vec2(text.size().x, text.size().y.max(22.))),
            Sense::click(),
        );
        let response = if text.elided && self.1.is_some() {
            response.on_hover_text(text.text())
        } else {
            response
        };
        response
            .widget_info(|| WidgetInfo::labeled(WidgetType::Link, ui.is_enabled(), text.text()));
        link_text(
            ui,
            p,
            &response,
            rect,
            text,
            if self.1.is_some() { p.text } else { p.accent },
        );
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

fn link_text(
    ui: &Ui,
    p: Palette,
    response: &Response,
    bounds: Rect,
    text: std::sync::Arc<Galley>,
    base: Color32,
) {
    let t = hover(response);
    let origin = bounds.left_center() - vec2(0., text.size().y * 0.5);
    if t > 0.01 {
        let area = Rect::from_min_size(origin, text.size()).expand2(vec2(3., 1.));
        ui.painter()
            .rect_filled(area, 5, p.neon.gamma_multiply(0.11 * t));
        glow(ui, area, 5, p.neon, 0.55 * t);
        if response.has_focus() {
            ui.painter()
                .rect_stroke(area, 5, Stroke::new(1_f32, p.neon), StrokeKind::Inside);
        }
    }
    let bright = mix(
        p.neon,
        if p.light {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
        0.24,
    );
    ui.painter()
        .galley_with_override_text_color(origin, text, mix(base, bright, t));
}

pub(super) struct GlowButton<'a>(Button<'a>);

impl<'a> GlowButton<'a> {
    pub fn new(label: impl Into<WidgetText>) -> Self {
        Self(Button::new(label))
    }

    pub fn min_size(self, size: Vec2) -> Self {
        Self(self.0.min_size(size))
    }

    pub fn fill(self, color: Color32) -> Self {
        Self(self.0.fill(color))
    }

    pub fn stroke(self, stroke: Stroke) -> Self {
        Self(self.0.stroke(stroke))
    }
}

fn highlight(ui: &Ui, response: &Response, p: Palette) {
    let t = hover(response);
    if t > 0.01 {
        glow(ui, response.rect, p.button_radius, p.neon, t);
        ui.painter().rect_stroke(
            response.rect,
            p.button_radius,
            Stroke::new(1_f32, p.neon.gamma_multiply(0.82 * t)),
            StrokeKind::Inside,
        );
    }
}

impl Widget for GlowButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let button = if ui.layout().main_wrap {
            self.0.wrap_mode(TextWrapMode::Extend)
        } else {
            self.0
        };
        let response = button.ui(ui);
        highlight(ui, &response, palette(ui));
        response
    }
}

fn ring(ui: &Ui, rect: Rect, radius: u8, color: Color32, amount: f32) {
    if amount > 0. {
        ui.painter().rect_stroke(
            rect.expand(1.5),
            radius + 2,
            Stroke::new(3_f32, color.gamma_multiply(0.18 * amount)),
            StrokeKind::Middle,
        );
    }
}

fn tick(ui: &Ui, center: Pos2, color: Color32) {
    ui.painter().add(Shape::line(
        vec![
            center + vec2(-4.5, 0.),
            center + vec2(-1.3, 3.2),
            center + vec2(5., -3.4),
        ],
        Stroke::new(2_f32, color),
    ));
}

pub(super) fn caption(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    ui.label(
        RichText::new(text)
            .font(super::theme::medium(ui, 13.))
            .color(mix(p.muted, p.text, 0.42)),
    );
    ui.add_space(6. - ui.spacing().item_spacing.y);
}

pub(super) fn add_button(ui: &mut Ui, title: &str, ink: Color32, width: f32) -> Response {
    let response = draw_add(ui, title, ink, width);
    highlight(ui, &response, palette(ui));
    response
}

fn draw_add(ui: &mut Ui, title: &str, ink: Color32, width: f32) -> Response {
    let font = super::theme::medium(ui, 14.5);
    let available = if ui.layout().main_wrap {
        ui.max_rect().width()
    } else {
        ui.available_width()
    };
    let limit = if width > 0. {
        width.min(available)
    } else {
        available
    };
    let text = ui
        .painter()
        .layout(title.to_owned(), font, ink, (limit - 54.).max(1.));
    let size = vec2(
        width.max(text.size().x + 54.).min(available),
        (text.size().y + 14.).max(38.),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    let style = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        palette(ui).button_radius,
        style.weak_bg_fill,
        style.bg_stroke,
        StrokeKind::Inside,
    );
    let center = rect.center() - vec2(text.size().x * 0.5 + 3., 0.);
    super::icons::glyph(ui, center, 0xe140, 23., ink);
    ui.painter()
        .galley(center + vec2(18., -text.size().y * 0.5), text, ink);
    response
}

pub(super) fn primary(ui: &mut Ui, label: &str, p: Palette) -> Response {
    let fill = if label == "Да, удалить" {
        Color32::from_rgb(186, 47, 76)
    } else {
        p.primary
    };
    ui.scope(|ui| {
        let style = ui.style_mut();
        style.spacing.button_padding.x = 17.;
        let widgets = &mut style.visuals.widgets;
        for (state, color) in [
            (&mut widgets.inactive, fill),
            (&mut widgets.hovered, mix(fill, Color32::WHITE, 0.1)),
            (&mut widgets.active, mix(fill, Color32::BLACK, 0.12)),
        ] {
            state.weak_bg_fill = color;
            state.bg_stroke = Stroke::new(1_f32, mix(color, Color32::WHITE, 0.14));
            state.corner_radius = p.button_radius.into();
        }
        let response = if let Some(title) = label.strip_prefix('+') {
            draw_add(ui, title.trim_start(), p.primary_text, 0.)
        } else {
            ui.add(
                Button::new(
                    RichText::new(label)
                        .font(super::theme::medium(ui, 14.5))
                        .color(p.primary_text),
                )
                .min_size(vec2(102., 38.)),
            )
        };
        let hover = hover(&response);
        let edge = if label == "Да, удалить" {
            p.red
        } else {
            p.neon
        };
        glow(ui, response.rect, p.button_radius, edge, hover);
        if !p.light {
            ui.painter().rect_stroke(
                response.rect,
                p.button_radius,
                Stroke::new(1_f32, edge.gamma_multiply(0.65 + 0.35 * hover)),
                StrokeKind::Inside,
            );
        }
        if response.has_focus() {
            ring(ui, response.rect, p.button_radius, p.accent, 1.);
        }
        response
    })
    .inner
}

pub(super) struct Field<'a> {
    edit: TextEdit<'a>,
    search: bool,
}

impl<'a> Field<'a> {
    pub fn new(edit: TextEdit<'a>) -> Self {
        Self {
            edit,
            search: false,
        }
    }

    pub fn search(edit: TextEdit<'a>) -> Self {
        Self { edit, search: true }
    }
}

impl Widget for Field<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let p = palette(ui);
        let mut margin = Margin::symmetric(12, 9);
        if self.search {
            margin.left = 36;
        }
        let field = ui.scope(|ui| {
            let v = ui.visuals_mut();
            v.extreme_bg_color = p.field;
            for state in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.noninteractive,
            ] {
                state.corner_radius = p.input_radius.into();
            }
            v.widgets.inactive.bg_stroke = Stroke::new(1_f32, p.border);
            v.widgets.hovered.bg_stroke = Stroke::new(1_f32, p.hover);
            v.selection.stroke = Stroke::new(1_f32, p.hover);
            ui.add(self.edit.margin(margin))
        });
        let rect = field.response.rect;
        let response = field.inner;
        let focus =
            ui.ctx()
                .animate_bool_with_time(response.id.with("focus"), response.has_focus(), 0.13);
        glow(
            ui,
            rect,
            p.input_radius,
            p.neon,
            focus.max(hover(&response) * 0.45),
        );
        if focus > 0. {
            ui.painter().rect_stroke(
                rect,
                p.input_radius,
                Stroke::new(1_f32, p.accent.gamma_multiply(focus)),
                StrokeKind::Inside,
            );
        }
        if self.search {
            let center = rect.left_center() + vec2(17., -1.);
            let stroke = Stroke::new(1.65_f32, mix(p.muted, p.accent, focus));
            ui.painter().circle_stroke(center, 5.3, stroke);
            ui.painter()
                .line_segment([center + vec2(3.8, 3.8), center + vec2(7.5, 7.5)], stroke);
        }
        response
    }
}

pub(super) fn check(ui: &mut Ui, value: &mut bool, label: impl AsRef<str>) -> Response {
    check_state(ui, value, label, false)
}

pub(super) fn check_state(
    ui: &mut Ui,
    value: &mut bool,
    label: impl AsRef<str>,
    mixed: bool,
) -> Response {
    let p = palette(ui);
    let label = label.as_ref();
    let text = ui.painter().layout(
        label.to_owned(),
        FontId::proportional(14.5),
        p.text,
        (ui.available_width() - 30.).max(60.),
    );
    let width = if label.is_empty() {
        24.
    } else {
        30. + text.size().x
    };
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(width, (text.size().y + 8.).max(30.)), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    let selected = *value || mixed;
    let active = hover(&response);
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("checked"), selected, 0.12);
    let center = rect.left_center() + vec2(11., 0.);
    let box_rect = Rect::from_center_size(
        center,
        Vec2::splat(if response.is_pointer_button_down_on() {
            17.
        } else {
            19.
        }),
    );
    let border = mix(mix(p.border, p.muted, 0.3), p.neon, active);
    glow(ui, box_rect, 5, p.neon, active);
    let on = if p.light { p.primary } else { p.accent };
    let mark = if p.light { Color32::WHITE } else { p.side };

    ui.painter().rect(
        box_rect,
        5,
        mix(p.field, on, t),
        Stroke::new(1.4_f32, mix(border, on, t)),
        StrokeKind::Inside,
    );
    if selected {
        if mixed && !*value {
            ui.painter().line_segment(
                [center - vec2(4., 0.), center + vec2(4., 0.)],
                Stroke::new(2_f32, mark),
            );
        } else {
            tick(ui, center, mark);
        }
    }
    ui.painter().galley(
        rect.left_center() + vec2(30., -text.size().y * 0.5),
        text,
        p.text,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn segment<T: PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    choice: T,
    label: impl AsRef<str>,
) -> Response {
    let p = palette(ui);
    let selected = *current == choice;
    let label = label.as_ref();
    let mut response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(11., 6.);
            let w = &mut ui.visuals_mut().widgets;
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.hovered.weak_bg_fill = p.secondary;
            w.active.weak_bg_fill = p.soft;
            let mut button =
                Button::new(RichText::new(label).color(if selected { p.accent } else { p.muted }))
                    .stroke(Stroke::NONE)
                    .min_size(vec2(0., 34.));
            if selected {
                button = button.fill(p.soft);
            }
            ui.add(button)
        })
        .inner;
    highlight(ui, &response, p);
    if response.clicked() && !selected {
        *current = choice;
        response.mark_changed();
    }
    response
}

pub(super) fn select(salt: impl std::hash::Hash) -> Select {
    let id = Id::new(&salt);
    Select(ComboBox::from_id_salt(salt).truncate().height(260.), id)
}

pub(super) struct Select(ComboBox, Id);

impl Select {
    pub fn height(self, height: f32) -> Self {
        Self(self.0.height(height), self.1)
    }

    pub fn width(self, width: f32) -> Self {
        Self(self.0.width(width), self.1)
    }

    pub fn selected_text(self, text: impl Into<WidgetText>) -> Self {
        Self(self.0.selected_text(text), self.1)
    }

    pub fn show_ui(self, ui: &mut Ui, options: impl FnOnce(&mut Ui)) {
        let p = palette(ui);
        ui.scope(|ui| {
            let style = ui.style_mut();
            style.spacing.button_padding = vec2(12., 9.);
            style.spacing.interact_size.y = 37.;
            style.spacing.icon_width = 16.;
            let w = &mut style.visuals.widgets;
            for (state, border) in [
                (&mut w.inactive, p.border),
                (&mut w.hovered, p.hover),
                (&mut w.active, p.accent),
                (&mut w.open, p.accent),
            ] {
                state.corner_radius = p.input_radius.into();
                state.bg_fill = p.field;
                state.weak_bg_fill = p.field;
                state.bg_stroke = Stroke::new(1_f32, border);
            }
            let arrow_id = ui.make_persistent_id(("chevron", self.1));
            let result = self
                .0
                .icon(move |ui, rect, _, open, _| {
                    let c = rect.center();
                    let progress = ui.ctx().animate_bool_with_time(arrow_id, open, 0.2);
                    let d = 2.5 - 5. * progress;
                    ui.painter().add(Shape::line(
                        vec![c + vec2(-5.5, -d), c + vec2(0., d), c + vec2(5.5, -d)],
                        Stroke::new(1.8_f32, if open { p.accent } else { p.muted }),
                    ));
                })
                .show_ui(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    options(ui);
                });
            glow(
                ui,
                result.response.rect,
                p.input_radius,
                p.neon,
                hover(&result.response),
            );
            if result.inner.is_some() || result.response.has_focus() {
                ring(ui, result.response.rect, p.input_radius, p.accent, 1.);
            }
        });
    }
}

pub(super) fn option<T: PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    choice: T,
    label: impl AsRef<str>,
) {
    let p = palette(ui);
    let selected = *current == choice;
    let label = label.as_ref();
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 35.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let active = hover(&response);
    if selected || active > 0.01 {
        ui.painter().rect_filled(
            rect,
            7,
            if selected {
                p.soft
            } else {
                p.neon.gamma_multiply(active * 0.10)
            },
        );
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, 7, Stroke::new(1_f32, p.accent), StrokeKind::Inside);
    }
    let text = WidgetText::from(label).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        (width - 41.).max(20.),
        TextStyle::Button,
    );
    let truncated = text.elided;
    ui.painter().galley(
        rect.left_center() + vec2(10., -text.size().y * 0.5),
        text,
        if selected {
            p.accent
        } else {
            mix(p.text, p.neon, active)
        },
    );
    if selected {
        tick(ui, rect.right_center() - vec2(15., 0.), p.accent);
    }
    if response.clicked() {
        *current = choice;
        ui.close_menu();
    }
    if truncated {
        response.on_hover_text(label);
    }
}
