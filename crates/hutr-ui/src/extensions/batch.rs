use super::*;
use std::collections::BTreeMap;

pub(super) struct Selection {
    ids: Vec<Uuid>,
    library: Library,
    counts: Vec<usize>,
    edits: BTreeMap<Uuid, bool>,
    query: String,
    error: Option<String>,
}

impl Selection {
    pub(super) fn new(data: &Path, ids: &BTreeSet<Uuid>) -> Self {
        let (library, error) = match Library::load(data) {
            Ok(library) => (library, None),
            Err(error) => (Library::default(), Some(error.to_string())),
        };
        let counts = library
            .0
            .iter()
            .map(|item| item.profiles.intersection(ids).count())
            .collect();
        Self {
            ids: ids.iter().copied().collect(),
            library,
            counts,
            edits: BTreeMap::new(),
            query: String::new(),
            error,
        }
    }

    fn rows(&mut self, ui: &mut Ui, p: Palette, profiles: &Value) {
        let total = self.ids.len();
        let query = self.query.trim().to_lowercase();
        let mut found = false;
        for (item, &count) in self.library.0.iter().zip(&self.counts) {
            if !query.is_empty() && !item.name.to_lowercase().contains(&query) {
                continue;
            }
            found = true;
            let key = item.id();
            let pending = self.edits.get(&key).copied();
            let partial = count > 0 && count < total;
            let mut checked = pending.unwrap_or(count == total);
            ui.push_id(key, |ui| {
                p.card().inner_margin(12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 150.).max(100.);
                        ui.allocate_ui_with_layout(
                            vec2(width, 30.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                let response = controls::check_state(
                                    ui,
                                    &mut checked,
                                    &item.name,
                                    partial && pending.is_none(),
                                );
                                if partial {
                                    response.clone().on_hover_text("Нажмите, чтобы сменить выбор. По порядку — включить всем, отключить у всех, вернуть исходный выбор.");
                                }
                                if response.changed() {
                                    if (partial && pending == Some(false))
                                        || (!partial && checked == (count == total))
                                    {
                                        self.edits.remove(&key);
                                    } else {
                                        self.edits.insert(key, checked);
                                    }
                                    self.error = None;
                                }
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            match self.edits.get(&key) {
                                Some(true) => ui.colored_label(
                                    p.green,
                                    format!("Включить  +{}", total - count),
                                ),
                                Some(false) => {
                                    ui.colored_label(p.red, format!("Отключить  −{count}"))
                                }
                                None => ui.colored_label(
                                    if count > 0 { p.accent } else { p.muted },
                                    format!("{count} из {total}"),
                                ),
                            }.on_hover_ui(|ui| {
                                for id in &self.ids {
                                    let enabled = item.profiles.contains(id);
                                    let name = views::name(&profiles[id.to_string()]);
                                    ui.colored_label(if enabled {p.accent} else {p.muted},
                                        format!("{}   ·   {name}   ·   {}", if enabled {"Вкл"} else {"Выкл"}, &id.to_string()[..8]));
                                }
                            });
                        });
                    });
                    let permissions = if item.access.is_empty() {
                        "Нет разрешений".to_string()
                    } else {
                        item.access.iter().cloned().collect::<Vec<_>>().join(", ")
                    };
                    let text = format!("v{}   ·   {}", item.version, permissions);
                    ui.horizontal(|ui| {
                        ui.add_space(30.);
                        ui.add(Label::new(RichText::new(&text).color(p.muted).size(13.)).truncate())
                            .on_hover_text(format!("{text}\n{}", item.path.display()));
                    });
                });
            });
        }
        if !found {
            if self.library.0.is_empty() {
                ui.label("Добавьте расширения в библиотеку на вкладке «Расширения».");
            } else {
                ui.label("По этому запросу ничего не найдено");
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &Context,
        p: Palette,
        state: &Value,
        manager: &Manager,
        busy: bool,
    ) -> bool {
        let mut submit = false;
        let mut cancel = false;
        let dialog = Modal::new(Id::new("batch-extensions"))
            .frame(p.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 88.).min(590.));
                ui.spacing_mut().item_spacing.y = 9.;
                heading(ui, "Расширения профилей", 21.);
                let profiles = &state["config"]["profiles"];
                let labels = self
                    .ids
                    .iter()
                    .map(|id| views::name(&profiles[id.to_string()]))
                    .collect::<Vec<_>>();
                let names = format!("Выбрано {}   ·   {}", labels.len(), labels.join(", "));
                ui.add(Label::new(RichText::new(names).color(p.accent)).truncate())
                    .on_hover_text(labels.join("\n"));
                ui.colored_label(
                    p.muted,
                    "Выбор вступит в силу при следующем запуске профилей.",
                );
                if self.library.0.len() > 5 {
                    ui.add(controls::Field::new(
                        TextEdit::singleline(&mut self.query)
                            .desired_width(ui.available_width() - 32.)
                            .hint_text(theme::hint(p, "Поиск расширений")),
                    ));
                }
                let height = (ctx.screen_rect().height() - 330.).clamp(128., 420.);
                ScrollArea::vertical()
                    .id_salt("batch-extension-list")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 12.);
                        self.rows(ui, p, profiles);
                    });
                if let Some(message) = &self.error {
                    ui.add(Label::new(RichText::new(message).color(p.red)).truncate())
                        .on_hover_text(message);
                }
                ui.separator();
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 38.),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        let ready = !self.edits.is_empty();
                        let title = if ready {
                            format!("Применить   ·   {}", self.edits.len())
                        } else {
                            "Применить".into()
                        };
                        submit = ui
                            .add_enabled_ui(ready && !busy, |ui| action(ui, &title, p))
                            .inner
                            .clicked();
                        cancel = ui.neon_button("Отмена").clicked();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if ui.add_enabled(ready, GlowButton::new("Сбросить")).clicked()
                            {
                                self.edits.clear();
                                self.error = None;
                            }
                        });
                    },
                );
            });
        if cancel || dialog.should_close() {
            return true;
        }
        if submit {
            let mut enable = Vec::new();
            let mut disable = Vec::new();
            for (&key, &on) in &self.edits {
                if on {
                    enable.push(key);
                } else {
                    disable.push(key);
                }
            }
            match manager.patch_profile_extensions(
                &self.ids,
                &enable,
                &disable,
                Some(&self.library),
            ) {
                Ok(_) => {
                    let until = ctx.input(|i| i.time) + 2.5;
                    ctx.data_mut(|d| {
                        d.insert_temp(Id::new("notice"), ("Выбор расширений сохранён", until))
                    });
                    return true;
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        false
    }
}
