use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const FILTER: usize = 3;

fn archived_age(seconds: u64) -> String {
    match seconds {
        0..60 => "Только что".into(),
        60..3600 => format!("{} мин назад", seconds / 60),
        3600..86400 => format!("{} ч назад", seconds / 3600),
        _ => format!("{} дн. назад", seconds / 86400),
    }
}

impl Launcher {
    pub(super) fn switch_archive(&mut self, archive: bool) {
        self.filter = if archive { FILTER } else { 0 };
        self.library = Default::default();
        self.query.clear();
        self.selected.clear();
        self.error = None;
    }

    pub(super) fn archive_list(&mut self, ui: &mut Ui, p: Palette) {
        let config = &self.state["config"];
        let mut items = views::entries(&config["archivedProfiles"]);
        items.sort_by_key(|(_, profile)| std::cmp::Reverse(profile["archivedAt"].as_u64()));
        let mut restore = Vec::new();
        ui.horizontal(|ui| {
            let response = ui.add(controls::Field::search(
                TextEdit::singleline(&mut self.query)
                    .desired_width((ui.available_width() - 230.).clamp(170., 350.))
                    .hint_text(theme::hint(p, "Поиск в архиве")),
            ));
            if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) {
                response.request_focus();
            }
            if !self.query.is_empty() && icons::button(ui, p, icons::Icon::Close).clicked() {
                self.query.clear();
            }
        });
        let query = self.query.trim().to_lowercase();
        items.retain(|(id, item)| {
            let preset = item["presetId"]
                .as_str()
                .map(|key| views::name(&config["presets"][key]))
                .unwrap_or("");
            self.library.matches(*id, item, preset, &query)
        });
        library::restrict_selection(&mut self.selected, &items);
        if items.is_empty() {
            ui.label("По вашему запросу в архиве ничего нет");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let mut all = self.selected.len() == items.len();
            if controls::check_state(
                ui,
                &mut all,
                format!("Выбрать все   {}", items.len()),
                !self.selected.is_empty() && self.selected.len() < items.len(),
            )
            .changed()
            {
                if all {
                    self.selected.extend(items.iter().map(|(id, _)| *id));
                } else {
                    self.selected.clear();
                }
            }
            if !self.selected.is_empty() {
                ui.colored_label(p.accent, format!("Выбрано   {}", self.selected.len()));
                if action(ui, "Восстановить выбранные", p).clicked() {
                    restore.extend(self.selected.iter().copied());
                }
            }
        });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        ScrollArea::vertical()
            .id_salt("archive")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (id, item) in items {
                    ui.push_id(id, |ui| {
                        let mut selected = self.selected.contains(&id);
                        let frame = p
                            .card()
                            .inner_margin(Margin::symmetric(14, 10))
                            .stroke(Stroke::new(1_f32, if selected { p.accent } else { p.line }));
                        controls::list_row(ui, frame, p, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if controls::check(ui, &mut selected, "").changed() {
                                    if selected {
                                        self.selected.insert(id);
                                    } else {
                                        self.selected.remove(&id);
                                    }
                                }
                                let [r, g, b] = crate::profile_badge::color(id);
                                let (badge, _) =
                                    ui.allocate_exact_size(Vec2::splat(34.), Sense::hover());
                                ui.painter()
                                    .rect_filled(badge, 10, Color32::from_rgb(r, g, b));
                                ui.painter().text(
                                    badge.center(),
                                    Align2::CENTER_CENTER,
                                    crate::profile_badge::initials(views::name(item)),
                                    theme::medium(ui, 13.5),
                                    Color32::WHITE,
                                );
                                let width = (ui.available_width() - 283.).max(60.);
                                let title = ui.add(GlowLink::title(ui, views::name(item), width));
                                if title
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "{}\nСкопировать ID · {id}",
                                        views::name(item)
                                    ))
                                    .clicked()
                                {
                                    ui.ctx().copy_text(id.to_string());
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.neon_button("Восстановить").clicked() {
                                        restore.push(id);
                                    }
                                    if let Some(time) = item["archivedAt"].as_u64() {
                                        let age = now.saturating_sub(time);
                                        let unit = if age < 3600 {
                                            60
                                        } else if age < 86400 {
                                            3600
                                        } else {
                                            86400
                                        };
                                        ui.ctx().request_repaint_after(
                                            std::time::Duration::from_secs(unit - age % unit),
                                        );
                                        ui.colored_label(p.muted, archived_age(age));
                                    }
                                });
                            });
                            library::details(ui, p, item, 0., &[]);
                        });
                    });
                }
            });
        if !restore.is_empty() {
            self.send(ui.ctx(), Rpc::RestoreProfiles { ids: restore });
        }
    }
}
