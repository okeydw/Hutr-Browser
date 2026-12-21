use super::*;
use hutr_sdk::SyncOptions;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Panel {
    pub master: Option<Uuid>,
    pub followers: BTreeSet<Uuid>,
    pub options: SyncOptions,
    pub url_input: String,
    initialized: bool,
}

impl Panel {
    pub fn prefill(&mut self, selected: &BTreeSet<Uuid>) {
        let mut iter = selected.iter().copied();
        if let Some(first) = iter.next() {
            self.master = Some(first);
            self.followers = iter.collect();
            self.initialized = true;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, state: &Value) -> Option<Rpc> {
        let sync_state = &state["synchronizer"];
        let active = sync_state["active"] == true;
        let paused = sync_state["paused"] == true;
        let synced_events = sync_state["syncedEvents"].as_u64().unwrap_or(0);
        let last_action = sync_state["lastAction"].as_str();
        let sessions = &state["sessions"];
        let profiles = &state["config"]["profiles"];

        let mut open_profiles: Vec<(Uuid, &Value)> = views::entries(profiles)
            .into_iter()
            .filter(|(id, _)| {
                let s = &sessions[id.to_string()];
                !s.is_null() && s["webdriver"] != true
            })
            .collect();
        let closed_profiles: Vec<(Uuid, &Value)> = views::entries(profiles)
            .into_iter()
            .filter(|(id, _)| sessions[id.to_string()].is_null())
            .collect();

        let open_ids: BTreeSet<Uuid> = open_profiles.iter().map(|(id, _)| *id).collect();
        if active {
            if let Some(m) = sync_state["master"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
            {
                self.master = Some(m);
            }
            if let Some(arr) = sync_state["followers"].as_array() {
                self.followers = arr
                    .iter()
                    .filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok()))
                    .collect();
            }
            if let Ok(opts) = serde_json::from_value::<SyncOptions>(sync_state["options"].clone()) {
                self.options = opts;
            }
        } else {
            if self.master.is_some_and(|id| !open_ids.contains(&id)) {
                self.master = None;
            }
            self.followers.retain(|id| open_ids.contains(id));
            if !self.initialized && self.master.is_none() && !open_profiles.is_empty() {
                self.master = Some(open_profiles[0].0);
                for (id, _) in open_profiles.iter().skip(1) {
                    self.followers.insert(*id);
                }
                self.initialized = true;
            }
            if let Some(m) = self.master {
                self.followers.remove(&m);
            }
        }

        let mut task = None;
        let mut opts_changed = false;

        ScrollArea::vertical()
            .id_salt("synchronizer-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 8.);
                p.card().inner_margin(16).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let (label, color) = if active && paused {
                            ("На паузе".to_owned(), p.muted)
                        } else if active {
                            (format!("Активна · событий: {synced_events}"), p.green)
                        } else {
                            ("Остановлен".to_owned(), p.muted)
                        };
                        let (badge, _) = ui.allocate_exact_size(vec2(190., 28.), Sense::hover());
                        ui.painter().rect_filled(badge, 7, color.gamma_multiply(0.14));
                        ui.painter().circle_filled(badge.left_center() + vec2(12., 0.), 3.5, color);
                        ui.painter().text(
                            badge.left_center() + vec2(23., 0.),
                            Align2::LEFT_CENTER,
                            label,
                            theme::medium(ui, 13.),
                            color,
                        );
                        if let Some(action_text) = last_action {
                            ui.colored_label(p.muted, action_text);
                        }
                    });
                    ui.add_space(6.);
                    ui.horizontal_wrapped(|ui| {
                        if !active {
                            let can_start = self.master.is_some() && !self.followers.is_empty();
                            if ui
                                .add_enabled_ui(can_start, |ui| action(ui, "Запустить синхронизацию", p))
                                .inner
                                .on_disabled_hover_text("Откройте минимум 2 профиля и выберите главный и ведомые")
                                .clicked()
                            {
                                if let Some(master) = self.master {
                                    task = Some(Rpc::StartSynchronizer {
                                        master,
                                        followers: self.followers.iter().copied().collect(),
                                        options: self.options,
                                    });
                                }
                            }
                        } else {
                            if action(
                                ui,
                                if paused { "Продолжить" } else { "Пауза" },
                                p,
                            )
                            .clicked()
                            {
                                task = Some(Rpc::UpdateSynchronizer {
                                    paused: Some(!paused),
                                    options: None,
                                });
                            }
                            if ui.neon_button("Остановить").clicked() {
                                task = Some(Rpc::StopSynchronizer);
                            }
                        }
                        let mut tile_ids = Vec::new();
                        if let Some(m) = self.master {
                            tile_ids.push(m);
                        }
                        for fid in &self.followers {
                            if !tile_ids.contains(fid) {
                                tile_ids.push(*fid);
                            }
                        }
                        if ui
                            .add_enabled(tile_ids.len() >= 2, GlowButton::new("Плитка окон"))
                            .on_disabled_hover_text("Выберите минимум 2 открытых профиля")
                            .clicked()
                        {
                            task = Some(Rpc::TileProfiles { ids: tile_ids });
                        }
                    });
                });

                ui.add_space(10.);
                p.card().inner_margin(16).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong("Что синхронизировать");
                    ui.horizontal_wrapped(|ui| {
                        opts_changed |= controls::check(ui, &mut self.options.clicks, "Клики мыши").changed();
                        opts_changed |= controls::check(ui, &mut self.options.scroll, "Прокрутка колеса").changed();
                        opts_changed |= controls::check(ui, &mut self.options.keyboard, "Клавиатура и ввод текста").changed();
                        opts_changed |= controls::check(ui, &mut self.options.navigation, "Вкладки и адресная строка").changed();
                        opts_changed |= controls::check(ui, &mut self.options.jitter, "Антифрод-разброс задержки").changed();
                    });
                    if active {
                        ui.add_space(4.);
                        ui.horizontal(|ui| {
                            ui.add(controls::Field::new(
                                TextEdit::singleline(&mut self.url_input)
                                    .desired_width((ui.available_width() - 210.).max(140.))
                                    .hint_text(theme::hint(p, "https://example.com (пусто — текущий URL главного)")),
                            ));
                            if ui.neon_button("Синхронизировать URL").clicked() {
                                let url = (!self.url_input.trim().is_empty())
                                    .then(|| self.url_input.trim().to_owned());
                                task = Some(Rpc::SyncNavigateAll { url });
                            }
                        });
                    }
                });

                ui.add_space(10.);
                p.card().inner_margin(16).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(format!("Открытые профили · {}", open_profiles.len()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !active && open_profiles.len() >= 2 && self.master.is_some() {
                                if ui.neon_button("Выбрать все ведомые").clicked() {
                                    self.followers = open_profiles
                                        .iter()
                                        .map(|(id, _)| *id)
                                        .filter(|id| Some(*id) != self.master)
                                        .collect();
                                }
                            }
                        });
                    });
                    if open_profiles.is_empty() {
                        ui.colored_label(
                            p.muted,
                            "Нет открытых профилей. Запустите минимум два профиля ниже или на странице «Профили».",
                        );
                    } else {
                        open_profiles.sort_by_key(|(id, _)| Some(*id) != self.master);
                        for (id, item) in open_profiles {
                            let is_master = self.master == Some(id);
                            let mut is_follower = self.followers.contains(&id);
                            let tabs_len = sessions[id.to_string()]["tabs"]
                                .as_array()
                                .map_or(0, Vec::len);
                            ui.separator();
                            ui.horizontal(|ui| {
                                let (badge, _) = ui.allocate_exact_size(vec2(30., 30.), Sense::hover());
                                icons::paint_profile_badge(
                                    ui,
                                    badge,
                                    Some(id),
                                    views::name(item),
                                    item["icon"].as_str(),
                                    item["iconColor"].as_u64().and_then(|v| u8::try_from(v).ok()),
                                    12.,
                                );
                                ui.vertical(|ui| {
                                    ui.strong(views::name(item));
                                    ui.colored_label(p.muted, library::tab_label(tabs_len));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add_enabled_ui(!active, |ui| {
                                        if controls::check(ui, &mut is_follower, "Ведомый").changed() {
                                            if is_follower {
                                                self.followers.insert(id);
                                                if is_master {
                                                    self.master = None;
                                                }
                                            } else {
                                                self.followers.remove(&id);
                                            }
                                        }
                                        let mut chosen = self.master;
                                        if controls::segment(ui, &mut chosen, Some(id), "Главный").clicked() {
                                            self.master = Some(id);
                                            self.followers.remove(&id);
                                        }
                                    });
                                });
                            });
                        }
                    }
                });

                if !closed_profiles.is_empty() {
                    ui.add_space(10.);
                    p.card().inner_margin(16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(format!("Закрытые профили · {}", closed_profiles.len()));
                        for (id, item) in closed_profiles.into_iter().take(12) {
                            ui.horizontal(|ui| {
                                let (badge, _) = ui.allocate_exact_size(vec2(26., 26.), Sense::hover());
                                icons::paint_profile_badge(
                                    ui,
                                    badge,
                                    Some(id),
                                    views::name(item),
                                    item["icon"].as_str(),
                                    item["iconColor"].as_u64().and_then(|v| u8::try_from(v).ok()),
                                    10.5,
                                );
                                ui.label(views::name(item));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.neon_button("Открыть").clicked() {
                                        task = Some(Rpc::Start {
                                            id,
                                            headless: Some(false),
                                        });
                                    }
                                });
                            });
                        }
                    });
                }
            });

        if active && opts_changed && task.is_none() {
            task = Some(Rpc::UpdateSynchronizer {
                paused: None,
                options: Some(self.options),
            });
        }
        task
    }
}
