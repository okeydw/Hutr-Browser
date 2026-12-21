use super::*;
use hutr_core::{Bookmark, profile_import as import};
use hutr_store::import as store_import;
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Clone, Copy)]
pub(super) enum Column {
    Runtime,
    Preset,
    Folder,
    Status,
    Count,
    Time,
    Last,
    Fingerprint,
    Cookies,
}
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Clone, Copy)]
pub(super) struct Columns(pub [Column; 2]);
impl Default for Columns {
    fn default() -> Self {
        Self([Column::Runtime, Column::Preset])
    }
}

fn duration(s: u64) -> String {
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

pub(super) fn color(n: u8, p: Palette) -> Color32 {
    let rgb = match n {
        1 => return p.green,
        2 => return p.red,
        3 => {
            if p.light {
                [164, 94, 12]
            } else {
                [243, 184, 80]
            }
        }
        4 => {
            if p.light {
                [22, 94, 172]
            } else {
                [123, 182, 255]
            }
        }
        5 => {
            if p.light {
                [163, 43, 122]
            } else {
                [246, 140, 196]
            }
        }
        6 => return p.muted,
        _ => return p.accent,
    };
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}
impl Column {
    pub fn title(self) -> &'static str {
        match self {
            Self::Runtime => "Среда",
            Self::Preset => "Пресет",
            Self::Folder => "Папка",
            Self::Status => "Статус",
            Self::Count => "Запуски",
            Self::Time => "Время",
            Self::Last => "Посл. запуск",
            Self::Fingerprint => "Отпечаток",
            Self::Cookies => "Куки",
        }
    }
    pub fn value(self, item: &Value, runtime: &str, preset: &str, p: Palette) -> (String, Color32) {
        let s = match self {
            Self::Runtime => return (runtime.into(), p.muted),
            Self::Preset => preset.into(),
            Self::Folder => item["organization"]["folder"]
                .as_str()
                .filter(|v| !v.is_empty())
                .unwrap_or("—")
                .into(),
            Self::Status => {
                return (
                    item["workStatus"]["label"].as_str().unwrap_or("—").into(),
                    color(
                        item["workStatus"]["color"].as_u64().unwrap_or_default() as u8,
                        p,
                    ),
                );
            }
            Self::Count => item["launches"].as_u64().unwrap_or_default().to_string(),
            Self::Time => duration(item["workSeconds"].as_u64().unwrap_or_default()),
            Self::Last => item["lastLaunch"]
                .as_u64()
                .and_then(journal::local)
                .map(|(d, t)| format!("{d} {t}"))
                .unwrap_or_else(|| "—".into()),
            Self::Fingerprint => {
                let em = &item["settings"]["emulation"];
                let br = em["targetBrowser"].as_str().unwrap_or("chrome");
                let os = em["operatingSystem"].as_str().unwrap_or("auto");
                return (format!("{br} · {os}"), p.muted);
            }
            Self::Cookies => {
                let n = item["cookieCount"].as_u64().unwrap_or_default();
                return (if n == 0 { "—".into() } else { n.to_string() }, if n > 0 { p.accent } else { p.muted });
            }
        };
        (s, p.text)
    }
}

#[derive(Default)]
pub(super) struct Panel {
    visible: bool,
    tab: usize,
    focus: Option<Uuid>,
    folder_query: String,
    label: String,
    tint: u8,
    path: String,
    input: String,
    plain: bool,
    rows: Vec<import::Row>,
    links: Option<Vec<Bookmark>>,
    link: Bookmark,
    scope: usize,
    history: Option<(Uuid, Vec<(u64, String, Option<u64>)>)>,
    error: String,
    notice: String,
}

impl Panel {
    pub fn open(&mut self, tab: usize, focus: Option<Uuid>) {
        self.visible = true;
        self.tab = tab;
        self.focus = focus;
        self.links = None;
        self.history = None;
        self.error.clear();
        self.notice.clear();
    }
}

impl Launcher {
    pub(super) fn show_desk(&mut self, ctx: &Context, p: Palette) {
        if !self.desk.visible || self.confirm_close {
            return;
        }
        let mut close = false;
        let mut sync = false;
        let modal = Modal::new(Id::new("desk"))
            .frame(p.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 90.).clamp(360., 810.));
                let height = (ctx.screen_rect().height() - 212.).clamp(225., 395.);
                ui.set_height(height + 148.);
                ui.spacing_mut().item_spacing.y = 8.;
                ui.horizontal(|ui| {
                    heading(ui, "Управление профилями", 22.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = ui.neon_button("Закрыть").clicked();
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for (i, title) in [
                        "Колонки",
                        "Папки",
                        "Статусы",
                        "Импорт",
                        "Закладки",
                        "История",
                    ]
                    .iter()
                    .enumerate()
                    {
                        if controls::segment(ui, &mut self.desk.tab, i, title).clicked() {
                            self.desk.error.clear();
                            self.desk.notice.clear();
                        }
                    }
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(("desk-body", self.desk.tab))
                    .min_scrolled_height(height)
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 10.);
                        let items = views::entries(&self.state["config"]["profiles"]);
                        let d = &mut self.desk;
                        let result = match d.tab {
                            0 => {
                                columns(ui, p, &mut self.prefs);
                                Ok(())
                            }
                            1 => {
                                close |=
                                    d.folders(ui, p, &items, &mut self.prefs, &mut self.library);
                                Ok(())
                            }
                            2 => d.status(
                                ui,
                                p,
                                &items,
                                &self.manager,
                                &self.selected,
                                &mut self.library,
                                &mut close,
                                &mut sync,
                            ),
                            3 => d.import(ui, p, &self.manager, &mut sync),
                            4 => d.bookmarks(ui, p, &self.manager, &self.selected),
                            _ => d.history(ui, p, &items, &self.manager),
                        };
                        if let Err(e) = result {
                            d.error = e.to_string();
                            d.notice.clear();
                        }
                    });
                if !self.desk.error.is_empty() {
                    ui.colored_label(p.red, &self.desk.error);
                } else if !self.desk.notice.is_empty() {
                    ui.colored_label(p.green, &self.desk.notice);
                }
            });
        if sync {
            self.desk.history = None;
            self.sync();
        }
        if close || modal.should_close() {
            self.desk.visible = false;
        }
    }
}

fn field(ui: &mut Ui, p: Palette, value: &mut String, hint: &str) -> Response {
    ui.add(controls::Field::new(
        TextEdit::singleline(value)
            .desired_width(ui.available_width())
            .hint_text(theme::hint(p, hint)),
    ))
}

fn columns(ui: &mut Ui, p: Palette, prefs: &mut Preferences) {
    ui.colored_label(
        p.muted,
        "Выберите два поля между именем профиля и состоянием сеанса.",
    );
    ui.columns(2, |parts| {
        for (i, ui) in parts.iter_mut().enumerate() {
            controls::caption(
                ui,
                if i == 0 {
                    "Левая колонка"
                } else {
                    "Правая колонка"
                },
            );
            let mut choice = prefs.columns.0[i];
            controls::select(("column", i))
                .width(ui.available_width())
                .selected_text(choice.title())
                .show_ui(ui, |ui| {
                    for value in [
                        Column::Runtime,
                        Column::Preset,
                        Column::Folder,
                        Column::Status,
                        Column::Count,
                        Column::Time,
                        Column::Last,
                    ] {
                        controls::option(ui, &mut choice, value, value.title());
                    }
                });
            if choice == prefs.columns.0[1 - i] {
                prefs.columns.0.swap(0, 1);
            } else {
                prefs.columns.0[i] = choice;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.neon_button("Поменять местами").clicked() {
            prefs.columns.0.swap(0, 1);
        }
        if ui.neon_button("По умолчанию").clicked() {
            prefs.columns = Default::default();
        }
        controls::check(ui, &mut prefs.tiles, "Карточки вместо таблицы");
    });
    ui.colored_label(
        p.muted,
        "В узком окне Hutr автоматически показывает карточки. Выбор колонок сохраняется.",
    );
}

type Items<'a> = &'a [(Uuid, &'a Value)];

impl Panel {
    fn import(&mut self, ui: &mut Ui, p: Palette, m: &Manager, sync: &mut bool) -> Result<()> {
        ui.colored_label(p.muted,"До 500 локальных профилей за раз. Для XLSX используется первый лист. TXT и CSV — в UTF-8.");
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui.neon_button("Выбрать файл").clicked() {
                if let Some(path) = background::choose("Таблицы и списки\0*.txt;*.csv;*.tsv;*.xlsx")
                {
                    self.path = path.display().to_string();
                    changed = true;
                }
            }
            changed |= field(ui, p, &mut self.path, "Путь к TXT, CSV, TSV или XLSX").changed();
        });
        if self.path.is_empty() {
            ui.horizontal(|ui| {
                changed |= controls::segment(ui, &mut self.plain, false, "Таблица").changed();
                changed |= controls::segment(ui, &mut self.plain, true, "Список имён").changed();
            });
            let hint = if self.plain {
                "Одно имя на строку"
            } else {
                "Имя;Папка;Метки;Заметка;URL;Статус"
            };
            ui.label(hint);
            changed |= ScrollArea::vertical()
                .id_salt("profile-import-input")
                .max_height(105.)
                .show(ui, |ui| {
                    ui.add(controls::Field::new(
                        TextEdit::multiline(&mut self.input)
                            .char_limit(4 * 1024 * 1024)
                            .desired_width(ui.available_width())
                            .desired_rows(3)
                            .hint_text(theme::hint(
                                p,
                                if self.plain {
                                    "Рабочий\nЛичный"
                                } else {
                                    "Рабочий;Офис;почта|задачи;;https://example.org;Готово"
                                },
                            )),
                    ))
                    .changed()
                })
                .inner;
        }
        if changed {
            self.rows.clear();
            self.notice.clear();
            self.error.clear();
        }
        let mut save = false;
        let mut check = false;
        ui.horizontal_wrapped(|ui| {
            check = ui.neon_button("Проверить").clicked();
            if !self.rows.is_empty() {
                save = action(ui, &format!("Создать · {}", self.rows.len()), p).clicked();
            }
            if ui.neon_link("Очистить").clicked() {
                self.input.clear();
                self.path.clear();
                self.rows.clear();
                self.done("");
            }
        });
        if check {
            self.rows.clear();
            let rows = if self.path.is_empty() {
                import::text(&self.input, self.plain)?
            } else {
                import::file(Path::new(self.path.trim()))?
            };
            import::check(&rows, &m.store.snapshot()?)?;
            self.rows = rows;
            self.done("Проверено. При создании будут использованы данные из предпросмотра.");
        }
        if save {
            store_import::save(&m.store, &self.rows)?;
            *sync = true;
            self.done(format!("Создано профилей · {}", self.rows.len()));
            self.rows.clear();
            self.input.clear();
            self.path.clear();
        }
        for row in &self.rows {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&row.profile.name);
                ui.colored_label(p.accent, &row.details.folder);
                ui.label(row.details.tags.join(" · "));
                ui.colored_label(p.green, &row.label);
            });
            if let Some(urls) = &row.profile.settings.start_urls {
                ui.colored_label(p.muted, urls.join(" "));
            }
            if !row.details.note.is_empty() {
                ui.label(&row.details.note);
            }
        }
        Ok(())
    }

    fn bookmarks(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        m: &Manager,
        selected: &BTreeSet<Uuid>,
    ) -> Result<()> {
        if self.links.is_none() {
            self.links = Some(m.store.bookmarks(None)?);
        }
        ui.colored_label(p.muted,"Ссылки на стартовой странице Hutr. Изменения появятся при следующем запуске профиля.");
        field(ui, p, &mut self.link.title, "Название закладки");
        field(ui, p, &mut self.link.url, "https://example.org");
        ui.horizontal_wrapped(|ui| {
            controls::segment(ui, &mut self.scope, 0, "Все профили");
            controls::segment(
                ui,
                &mut self.scope,
                1,
                format!("Отмеченные · {}", selected.len()),
            );
            if !self.link.targets.is_empty() {
                controls::segment(
                    ui,
                    &mut self.scope,
                    2,
                    format!("Текущий набор · {}", self.link.targets.len()),
                );
            }
        });
        let mut save = false;
        let mut delete = false;
        ui.horizontal_wrapped(|ui| {
            let edit = self.link.revision > 0;
            ui.add_enabled_ui(self.scope != 1 || !selected.is_empty(), |ui| {
                save = action(
                    ui,
                    if edit {
                        "Сохранить закладку"
                    } else {
                        "Добавить закладку"
                    },
                    p,
                )
                .clicked();
            });
            if edit {
                if ui.neon_button("Отмена").clicked() {
                    self.link = Default::default();
                    self.scope = 0;
                }
                delete = ui.neon_button("Удалить закладку").clicked();
            }
        });
        if save || delete {
            let mut item = self.link.clone();
            if item.revision == 0 {
                item.id = Uuid::new_v4();
            }
            if !delete {
                match self.scope {
                    0 => item.targets.clear(),
                    1 => {
                        anyhow::ensure!(!selected.is_empty(), "Отметьте профили");
                        item.targets = selected.clone();
                    }
                    _ => anyhow::ensure!(!item.targets.is_empty(), "Выберите назначение"),
                }
            }
            m.store.save_bookmark(&item, delete)?;
            self.link = Default::default();
            self.scope = 0;
            self.links = None;
            self.done(if delete {
                "Закладка удалена"
            } else {
                "Закладка сохранена"
            });
        }
        for link in self.links.iter().flatten() {
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add(GlowLink::title(
                        ui,
                        &link.title,
                        ui.available_width() - 180.,
                    ))
                    .on_hover_text(&link.url)
                    .clicked()
                {
                    self.link = link.clone();
                    self.scope = if link.targets.is_empty() { 0 } else { 2 };
                    self.error.clear();
                    self.notice.clear();
                }
                ui.colored_label(
                    p.muted,
                    if link.targets.is_empty() {
                        "Все профили".into()
                    } else {
                        format!("Профилей · {}", link.targets.len())
                    },
                );
            });
        }
        Ok(())
    }

    fn history(&mut self, ui: &mut Ui, p: Palette, items: Items, m: &Manager) -> Result<()> {
        self.select_profile(ui, items, &BTreeSet::new());
        let Some(id) = self.focus else { return Ok(()) };
        let item = items.iter().find(|(i, _)| *i == id).unwrap().1;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Запусков · {}",
                item["launches"].as_u64().unwrap_or_default()
            ));
            ui.colored_label(
                p.accent,
                format!(
                    "Завершённые сеансы · {}",
                    duration(item["workSeconds"].as_u64().unwrap_or_default())
                ),
            );
            if ui.neon_button("Обновить").clicked() {
                self.history = None;
            }
        });
        if self.history.as_ref().is_none_or(|(key, _)| *key != id) {
            self.history = Some((id, m.store.profile_log(id)?));
        }
        let rows = &self.history.as_ref().unwrap().1;
        ui.colored_label(
            p.muted,
            if rows.is_empty() {
                "Событий пока нет"
            } else {
                "Последние 100 событий по местному времени"
            },
        );
        for (stamp, event, seconds) in rows {
            ui.separator();
            ui.horizontal(|ui| {
                if let Some((date, time)) = journal::local(*stamp) {
                    ui.colored_label(p.muted, format!("{date}  {time}"));
                }
                ui.label(event);
                if let Some(s) = seconds {
                    ui.colored_label(p.accent, duration(*s));
                }
            });
        }
        Ok(())
    }
}

impl Panel {
    fn done(&mut self, text: impl Into<String>) {
        self.error.clear();
        self.notice = text.into();
    }
    fn folders(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        items: Items,
        prefs: &mut Preferences,
        filter: &mut library::Filter,
    ) -> bool {
        field(ui, p, &mut self.folder_query, "Найти папку");
        let mut groups = BTreeMap::new();
        for (_, item) in items {
            let name = item["organization"]["folder"].as_str().unwrap_or("");
            groups
                .entry(name.to_lowercase())
                .or_insert((
                    if name.is_empty() {
                        "Без папки"
                    } else {
                        name
                    },
                    0,
                ))
                .1 += 1;
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|(key, _)| !prefs.folder_pins.contains(key));
        let query = self.folder_query.trim().to_lowercase();
        let mut close = false;
        if ui
            .neon_link(format!("Все папки   ·   {}", items.len()))
            .clicked()
        {
            filter.folder = None;
            close = true;
        }
        for (key, (name, count)) in groups {
            if !name.to_lowercase().contains(&query) {
                continue;
            }
            ui.push_id(&key, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(GlowLink::title(ui, name, ui.available_width() - 210.))
                        .clicked()
                    {
                        filter.folder = Some(key.clone());
                        close = true;
                    }
                    ui.colored_label(p.muted, count.to_string());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let pinned = prefs.folder_pins.contains(&key);
                        if ui
                            .neon_button(if pinned {
                                "Открепить"
                            } else {
                                "Закрепить"
                            })
                            .clicked()
                        {
                            if pinned {
                                prefs.folder_pins.remove(&key);
                            } else {
                                prefs.folder_pins.insert(key.clone());
                            }
                        }
                    });
                })
            });
        }
        ui.colored_label(p.muted,"Чтобы создать папку или переместить профили, отметьте их в списке и нажмите «Организовать».");
        close
    }
    fn select_profile(&mut self, ui: &mut Ui, items: Items, selected: &BTreeSet<Uuid>) {
        let many = !selected.is_empty();
        if self
            .focus
            .is_some_and(|id| !items.iter().any(|(i, _)| *i == id))
        {
            self.focus = None;
        }
        if self.focus.is_none() && !many {
            self.focus = items.first().map(|(id, _)| *id);
        }
        let group = format!("Отмеченные профили · {}", selected.len());
        let title = items
            .iter()
            .find(|(id, _)| Some(*id) == self.focus)
            .map(|(_, v)| views::name(v))
            .unwrap_or(if many {
                &group
            } else {
                "Нет профилей"
            });
        controls::select("desk-profile")
            .width(ui.available_width())
            .selected_text(title)
            .show_ui(ui, |ui| {
                if many {
                    controls::option(ui, &mut self.focus, None, &group);
                }
                for (id, item) in items {
                    controls::option(ui, &mut self.focus, Some(*id), views::name(item));
                }
            });
    }
    fn status(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        items: Items,
        m: &Manager,
        selected: &BTreeSet<Uuid>,
        filter: &mut library::Filter,
        close: &mut bool,
        sync: &mut bool,
    ) -> Result<()> {
        self.select_profile(ui, items, selected);
        let mut choices = BTreeMap::from([
            ("В работе", 0),
            ("Готово", 1),
            ("Проверить", 3),
            ("Пауза", 6),
        ]);
        for (_, item) in items {
            let status = &item["workStatus"];
            if let Some(label) = status["label"].as_str() {
                choices.insert(label, status["color"].as_u64().unwrap_or_default() as u8);
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (label, tint) in choices {
                if ui
                    .neon_button(RichText::new(label).color(color(tint, p)))
                    .clicked()
                {
                    self.label = label.into();
                    self.tint = tint;
                }
            }
        });
        field(ui, p, &mut self.label, "Свой статус до 40 символов");
        ui.horizontal(|ui| {
            for i in 0..7 {
                let (r, response) = ui.allocate_exact_size(Vec2::splat(28.), Sense::click());
                if response.clicked() {
                    self.tint = i;
                }
                ui.painter().circle_filled(r.center(), 9., color(i, p));
                if i == self.tint || response.hovered() {
                    ui.painter()
                        .circle_stroke(r.center(), 13., Stroke::new(1.5_f32, color(i, p)));
                }
            }
        });
        let (mut apply, mut remove) = (false, false);
        ui.horizontal_wrapped(|ui| {
            let valid = !self.label.trim().is_empty();
            ui.add_enabled_ui(!items.is_empty(), |ui| {
                apply = ui
                    .add_enabled(valid, GlowButton::new("Назначить статус"))
                    .clicked();
                remove = ui.neon_button("Снять статус").clicked();
            });
            if ui
                .add_enabled(valid, GlowButton::new("Показать с этим статусом"))
                .clicked()
            {
                filter.status = Some(self.label.trim().into());
                *close = true;
            }
        });
        if apply || remove {
            let ids = self
                .focus
                .map(|id| BTreeSet::from([id]))
                .unwrap_or_else(|| selected.clone());
            m.store
                .set_label(&ids, if remove { "" } else { &self.label }, self.tint)?;
            *sync = true;
            self.done(format!("Обновлено профилей · {}", ids.len()));
        }
        Ok(())
    }
}
