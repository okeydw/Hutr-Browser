use super::*;

const GROUPS: [&str; 6] = [
    "Все",
    "Европа",
    "СНГ",
    "Америка",
    "Азия",
    "Океания / Африка",
];

#[derive(Clone)]
pub(super) struct Picker {
    draft: Clock,
    filter: usize,
    query: String,
    focus: bool,
}

impl Picker {
    pub(super) fn new(clock: &Clock) -> Self {
        Self {
            draft: clock.clone(),
            filter: 0,
            query: String::new(),
            focus: true,
        }
    }

    fn matches(&self) -> Vec<&'static City> {
        let q = normalize(&self.query);
        let mut rows: Vec<_> = cities()
            .iter()
            .filter(|city| {
                let group = city.id.split('/').next().unwrap_or_default();
                let region = match self.filter {
                    1 => group == "Europe",
                    2 => matches!(
                        city.code,
                        "RU" | "BY" | "KZ" | "AM" | "AZ" | "KG" | "MD" | "TJ" | "TM" | "UZ"
                    ),
                    3 => group == "America",
                    4 => group == "Asia",
                    5 => matches!(
                        group,
                        "Australia" | "Africa" | "Pacific" | "Indian" | "Antarctica"
                    ),
                    _ => true,
                };
                region && q.split_whitespace().all(|word| city.search.contains(word))
            })
            .collect();
        if !q.is_empty() {
            rows.sort_by_key(|c| !normalize(c.name).starts_with(&q));
        }
        rows
    }

    pub(super) fn show(
        &mut self,
        ctx: &Context,
        p: Palette,
        saved: &mut Clock,
        now: DateTime<Utc>,
    ) -> bool {
        let mut close = false;
        let width = (ctx.screen_rect().width() - 86.).clamp(490., 1040.);
        let height = (ctx.screen_rect().height() - 88.).clamp(460., 870.);
        let modal = Modal::new(Id::new("cities-and-zones"))
            .frame(p.dialog_frame().inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(6., 7.);
                ui.horizontal(|ui| {
                    globe(ui, p);
                    heading(ui, "Выбор города и часового пояса", 20.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= icons::button(ui, p, icons::Icon::Close).clicked();
                    });
                });
                ui.separator();
                let previous = (self.filter, self.query.clone());
                let wide = width >= 950.;
                ui.horizontal_wrapped(|ui| {
                    let search = ui.add(controls::Field::search(
                        TextEdit::singleline(&mut self.query)
                            .desired_width(if wide { width - 630. } else { width - 53. })
                            .hint_text(theme::hint(p, "Город, страна или IANA-зона…")),
                    ));
                    if self.focus {
                        search.request_focus();
                        self.focus = false;
                    }
                    if !wide {
                        ui.end_row();
                    }
                    for (i, label) in GROUPS.iter().enumerate() {
                        controls::segment(ui, &mut self.filter, i, *label);
                    }
                });
                let rows = self.matches();
                let changed = previous != (self.filter, self.query.clone());
                let remaining = (height - ui.min_rect().height() - 66.).max(200.);
                let mut scroll_to = None;
                if remaining < 388. {
                    let body_height = remaining - 49.;
                    let map_width = (width * 0.56).min(body_height * 2.35);
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(map_width, body_height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(map_width);
                                if let Some(city) = map(ui, p, &rows, &self.draft.zone, body_height)
                                {
                                    self.draft.zone = city.id.into();
                                    scroll_to = rows.iter().position(|row| row.id == city.id);
                                }
                            },
                        );
                        ui.vertical(|ui| {
                            self.results(ui, p, now, &rows, body_height, changed, scroll_to)
                        });
                    });
                    self.summary(ui, p, now);
                } else {
                    let map_height = (remaining - 172.).min(width * 0.44);
                    if let Some(city) = map(ui, p, &rows, &self.draft.zone, map_height) {
                        self.draft.zone = city.id.into();
                        scroll_to = rows.iter().position(|row| row.id == city.id);
                    }
                    self.summary(ui, p, now);
                    self.results(
                        ui,
                        p,
                        now,
                        &rows,
                        remaining - map_height - 56.,
                        changed,
                        scroll_to,
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
                    controls::check(ui, &mut self.draft.regional, "Формат времени региона");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled_ui(!self.draft.zone.is_empty(), |ui| {
                                action(ui, "Применить", p)
                            })
                            .inner
                            .clicked()
                        {
                            *saved = self.draft.clone();
                            close = true;
                        }
                        close |= ui.neon_button("Отмена").clicked();
                    });
                });
            });
        close || modal.should_close()
    }
    fn summary(&self, ui: &mut Ui, p: Palette, now: DateTime<Utc>) {
        let width = ui.available_width();
        let twelve = self.draft.format().twelve;
        if let Some(city) = cities().iter().find(|c| c.id == self.draft.zone) {
            let (utc, time) = at(city, now, twelve);
            let banner = format!(
                "{}, {}    ·    {}    ·    {utc}",
                city.name, city.country, city.id
            );
            let (rect, _) = ui.allocate_exact_size(vec2(width, 42.), Sense::hover());
            ui.painter().rect(
                rect,
                8,
                p.soft,
                Stroke::new(1_f32, p.accent.gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
            ui.painter()
                .circle_filled(rect.left_center() + vec2(15., 0.), 4., p.accent);
            label(ui, rect.shrink2(vec2(26., 0.)), banner, 15., p.text, 160.);
            ui.painter().text(
                rect.right_center() - vec2(14., 0.),
                Align2::RIGHT_CENTER,
                format!("Сейчас  {time}"),
                theme::medium(ui, 15.),
                p.text,
            );
        } else {
            ui.allocate_ui_with_layout(
                vec2(width, 42.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.colored_label(
                        p.muted,
                        "Системное время · выберите точку на карте или город в списке",
                    );
                },
            );
        }
    }

    fn results(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        now: DateTime<Utc>,
        rows: &[&City],
        height: f32,
        changed: bool,
        scroll_to: Option<usize>,
    ) {
        let width = ui.available_width();
        let twelve = self.draft.format().twelve;
        let cols = if width >= 690. { 2 } else { 1 };
        let gap = ui.spacing().item_spacing;
        let row_h = 53.;
        let list_h = height.max(56.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("region-results")
            .max_height(list_h)
            .auto_shrink([false, false]);
        if let Some(n) = scroll_to {
            scroll = scroll.vertical_scroll_offset((n / cols) as f32 * (row_h + gap.y));
        } else if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, row_h, rows.len().div_ceil(cols), |ui, range| {
            if rows.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.muted, "Города не найдены");
                    if ui.neon_link("Сбросить поиск и фильтр").clicked() {
                        self.query.clear();
                        self.filter = 0;
                        self.focus = true;
                    }
                });
            }
            let card_w = (width - 12. - (cols - 1) as f32 * gap.x) / cols as f32;
            for i in range {
                ui.horizontal(|ui| {
                    for city in rows.iter().skip(i * cols).take(cols) {
                        let (utc, time) = at(city, now, twelve);
                        let (rect, r) = ui.allocate_exact_size(vec2(card_w, row_h), Sense::click());
                        let active = self.draft.zone == city.id;
                        let hover = ui.ctx().animate_bool_with_time(
                            r.id,
                            r.hovered() || r.has_focus(),
                            0.13,
                        );
                        let fill = if active {
                            p.soft
                        } else {
                            p.panel.lerp_to_gamma(p.hover, hover)
                        };
                        let line = if active {
                            p.accent
                        } else {
                            p.line.lerp_to_gamma(p.accent, hover * 0.8)
                        };
                        ui.painter().rect(
                            rect,
                            8,
                            fill,
                            Stroke::new(1_f32, line),
                            StrokeKind::Inside,
                        );
                        let left = rect.shrink2(vec2(12., 0.));
                        label(
                            ui,
                            left.translate(vec2(0., -10.)),
                            city.name.into(),
                            15.,
                            p.text,
                            93.,
                        );
                        label(
                            ui,
                            left.translate(vec2(0., 11.)),
                            format!("{}  ·  {}", city.country, city.id),
                            12.,
                            p.muted,
                            93.,
                        );
                        let right = left.right_center();
                        ui.painter().text(
                            right - vec2(0., 10.),
                            Align2::RIGHT_CENTER,
                            time,
                            theme::medium(ui, 14.),
                            p.text,
                        );
                        ui.painter().text(
                            right + vec2(0., 11.),
                            Align2::RIGHT_CENTER,
                            utc,
                            FontId::proportional(12.),
                            if active { p.accent } else { p.muted },
                        );
                        if r.clicked() {
                            self.draft.zone = city.id.into();
                        }
                        r.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "{}, {} · {}",
                                city.name, city.country, city.id
                            ));
                    }
                });
            }
        });
    }
}

fn label(ui: &Ui, rect: Rect, text: String, size: f32, color: Color32, reserved: f32) {
    let mut job = epaint::text::LayoutJob::simple_singleline(text, theme::medium(ui, size), color);
    job.wrap = epaint::text::TextWrapping::truncate_at_width((rect.width() - reserved).max(10.));
    let g = ui.fonts(|f| f.layout_job(job));
    ui.painter()
        .galley(rect.left_center() - vec2(0., g.size().y * 0.5), g, color);
}

fn globe(ui: &mut Ui, p: Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(27.), Sense::hover());
    let c = r.center();
    let line = Stroke::new(1.5_f32, p.accent);
    ui.painter().circle_stroke(c, 9., line);
    ui.painter()
        .line_segment([c - vec2(9., 0.), c + vec2(9., 0.)], line);
    ui.painter()
        .add(epaint::EllipseShape::stroke(c, vec2(4., 9.), line));
}

fn map(
    ui: &mut Ui,
    p: Palette,
    cities: &[&'static City],
    selected: &str,
    h: f32,
) -> Option<&'static City> {
    let tex = ui
        .ctx()
        .data(|d| d.get_temp::<TextureHandle>(Id::new("land-map")));
    let texture = tex.unwrap_or_else(|| {
        let image = image::load_from_memory(include_bytes!("../assets/land.png"))
            .expect("embedded land mask");
        let limit = ui.input(|input| input.max_texture_side) as u32;
        let image = if image.width().max(image.height()) > limit {
            image.thumbnail(limit, limit)
        } else {
            image
        }.into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let texture = ui.ctx().load_texture(
            "land",
            ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            TextureOptions::LINEAR,
        );
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("land-map"), texture.clone()));
        texture
    });
    let (frame, response) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let paint = ui.painter_at(frame);
    paint.rect(
        frame,
        10,
        p.base,
        Stroke::new(1_f32, p.line),
        StrokeKind::Inside,
    );
    let bounds = frame.shrink2(vec2(14., 5.));
    let r = Rect::from_min_max(bounds.min, bounds.max - vec2(0., 18.));
    let position = |city: &City| {
        pos2(
            r.left() + r.width() * (city.lon + 180.) / 360.,
            r.top() + r.height() * (90. - city.lat) / 180.,
        )
    };
    let pointer = response.hover_pos();
    let nearest = pointer
        .and_then(|mouse| {
            cities
                .iter()
                .copied()
                .map(|city| (city, mouse.distance_sq(position(city))))
                .filter(|(_, d)| *d <= 100.)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        })
        .map(|(c, _)| c);
    let active = cities.iter().copied().find(|city| city.id == selected);
    for stripe in 0..24 {
        let x = r.left() + stripe as f32 * r.width() / 24.;
        if stripe % 2 == 0 {
            paint.rect_filled(
                Rect::from_min_size(pos2(x, r.top()), vec2(r.width() / 24., r.height())),
                0,
                p.text.gamma_multiply(0.025),
            );
        }
        paint.vline(
            x,
            r.y_range(),
            Stroke::new(1_f32, p.line.gamma_multiply(0.35)),
        );
        if stripe % (if r.width() < 470. { 4 } else { 2 }) == 0 && h >= 145. {
            let hour = stripe - 12;
            let label = if hour == 0 {
                "UTC".into()
            } else {
                format!("{hour:+}")
            };
            paint.text(
                pos2(x, bounds.bottom() - 6.),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(10.),
                p.muted,
            );
        }
    }
    for i in 1..6 {
        paint.hline(
            r.x_range(),
            r.top() + r.height() * i as f32 / 6.,
            Stroke::new(1_f32, p.line.gamma_multiply(0.36)),
        );
    }
    if let Some(city) = active {
        let x = position(city).x;
        paint.rect_filled(
            Rect::from_center_size(pos2(x, r.center().y), vec2(r.width() / 24., r.height())),
            0,
            p.accent.gamma_multiply(0.18),
        );
    }
    paint.image(
        texture.id(),
        r,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        p.base
            .lerp_to_gamma(p.muted, if p.light { 0.35 } else { 0.28 }),
    );
    let mut points = Vec::<Pos2>::new();
    let spacing = (r.width() / 48.).clamp(12., 22.);
    for &city in cities {
        let point = position(city);
        if points
            .iter()
            .any(|other| other.distance_sq(point) < spacing * spacing)
        {
            continue;
        }
        points.push(point);
        paint.circle(point, 2.4, p.muted, Stroke::new(1_f32, p.base));
    }
    for city in [active, nearest].into_iter().flatten() {
        let c = position(city);
        paint.circle_filled(c, 10., p.accent.gamma_multiply(0.25));
        paint.circle(c, 5., p.accent, Stroke::new(1.8_f32, Color32::WHITE));
    }
    if let Some(city) = nearest {
        let clicked = response.clicked();
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{}, {} · {}", city.name, city.country, city.id));
        if clicked {
            return Some(city);
        }
    }
    None
}
