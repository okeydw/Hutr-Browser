use super::*;
use crate::vault::{self, Edit, Vault};
use crate::vault::bridge::{Action as SiteAction, Fields, Hub, Prompt};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

struct Generated {
    password: Zeroizing<String>,
    expires: Instant,
    visible: bool,
    copied: bool,
}

#[derive(Default)]
pub(super) struct Passwords {
    prompt: Option<Prompt>,
    generated: Option<Generated>,
    opened: Option<Arc<Vault>>,
    busy: Option<mpsc::Receiver<Result<Vault>>>,
    master: Zeroizing<String>,
    repeat: Zeroizing<String>,
    source: String,
    dest: String,
    import: bool,
    query: String,
    reveal: bool,
    deleting: bool,
    edit: Option<Edit>,
    last: Option<Instant>,
    message: Option<(bool, String)>,
}

fn field(ui: &mut Ui, p: Palette, label: &str, value: &mut String, password: bool) {
    controls::caption(ui, label);
    let hint = match label {
        "Название" => "Например, рабочая почта",
        "Адрес сайта" => "https://example.org",
        "Имя пользователя" => "Логин или электронная почта",
        "Повторите пароль" => "Введите тот же пароль",
        "Пароль" => "Введите или сгенерируйте пароль",
        _ => "Введите мастер-пароль",
    };
    let r = ui.add(controls::Field::new(
        TextEdit::singleline(value)
            .id_salt(("vault-field", label))
            .password(password)
            .desired_width(f32::INFINITY)
            .hint_text(theme::hint(p, hint)),
    ));
    if let Some(mut state) = TextEdit::load_state(ui.ctx(), r.id) {
        state.clear_undoer();
        TextEdit::store_state(ui.ctx(), r.id, state);
    }
}

fn pick(ui: &mut Ui, p: Palette, value: &mut String, export: bool) {
    ui.horizontal(|ui| {
        #[cfg(windows)]
        if ui.neon_button("Обзор").clicked() {
            if let Some(path) = background::file_dialog("KeePass\0*.kdbx", export.then_some("kdbx"))
            {
                *value = path.to_string_lossy().into_owned();
            }
        }
        let hint = if export {
            "Новый файл .kdbx"
        } else {
            "Путь к исходной базе .kdbx"
        };
        ui.add(controls::Field::new(
            TextEdit::singleline(value)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(p, hint)),
        ));
    });
}

impl Passwords {
    pub fn receive(&mut self, hub: &Hub) -> bool {
        if self.prompt.as_ref().is_some_and(|request| !request.active()) {
            self.prompt = None;
            self.message = Some((false, "Запрос отменён или истёк. Повторите действие на сайте.".into()));
        }
        if self.prompt.is_some() || self.edit.is_some() || self.busy.is_some() {
            return false;
        }
        let Some(request) = hub.take() else { return false };
        self.message = None;
        self.generated = None;
        self.prompt = Some(request);
        true
    }

    fn site_request(&mut self, ui: &mut Ui, p: Palette, profiles: &Value) {
        let request = self.prompt.as_ref().unwrap();
        let profile = request.profile.to_string();
        let filling = request.action == SiteAction::Fill;
        let label = match request.action {
            SiteAction::Save => "Сохранить новый вход",
            SiteAction::Update => "Обновить запись",
            SiteAction::Fill => match request.fields {
                Fields::Username => "Заполнить только логин",
                Fields::Password => "Заполнить только пароль",
                _ => "Заполнить логин и пароль",
            },
        };
        ui.horizontal_wrapped(|ui| {
            heading(ui, label, 19.);
            ui.colored_label(p.muted, format!("{} · {}", views::name(&profiles[&profile]), &profile[..8]));
        });
        ui.add(Label::new(RichText::new(&request.origin).monospace().strong()).wrap());
        if ui.neon_button("Отменить запрос").clicked() {
            self.prompt = None;
            return;
        }
        ui.separator();
        let Some(opened) = &self.opened else { return };
        if filling {
            ui.label("Проверьте адрес. Сайт получит выбранные данные сразу после заполнения.");
        } else {
            ui.label("Введите пароль в редакторе Hutr или сгенерируйте новый. Страница не передаёт введённые данные.");
        }
        let mut count = 0;
        if request.action != SiteAction::Save {
            for row in opened.db.iter_all_entries() {
                if !request.matches(row.get_url().unwrap_or_default(), row.get("HutrProfile").unwrap_or_default()) {
                    continue;
                }
                count += 1;
                let clicked = ui.horizontal_wrapped(|ui| {
                    let clicked = action(ui, if filling { "Заполнить" } else { "Изменить" }, p).clicked();
                    ui.strong(row.get_title().unwrap_or("Без названия"));
                    ui.label(row.get_username().unwrap_or_default());
                    ui.colored_label(p.muted, if row.get("HutrProfile").unwrap_or_default().is_empty() { "Общая" } else { "В профиле" });
                    clicked
                }).inner;
                if clicked {
                    if filling {
                        match request.approve(opened, row.id()) {
                            Ok(()) => self.message = Some((true, "Заполнение разрешено для исходной вкладки. Проверьте форму на сайте.".into())),
                            Err(e) => { self.message = Some((false, e.to_string())); return; }
                        }
                    } else {
                        self.edit = opened.edit(row.id()).ok();
                        self.reveal = false;
                    }
                    self.prompt = None;
                    return;
                }
            }
            if count == 0 {
                ui.colored_label(p.muted, "Для этого сайта и профиля пока нет записей.");
            }
        }
        if ui.neon_button("Создать запись для сайта").clicked() {
            self.edit = Some(Edit {
                title: request.origin.trim_start_matches("https://").to_owned(),
                url: request.origin.clone(),
                profile: Some(request.profile),
                ..Edit::default()
            });
            self.reveal = false;
            self.prompt = None;
        }
    }

    pub fn lock(&mut self) {
        *self = Self::default();
    }

    fn generate(&mut self, now: Instant) -> Result<()> {
        self.generated = None;
        self.generated = Some(Generated {
            password: vault::generate()?,
            expires: now + Duration::from_secs(60),
            visible: false,
            copied: false,
        });
        Ok(())
    }

    fn expire_generated(&mut self, now: Instant) {
        if self.generated.as_ref().is_some_and(|item| now >= item.expires) {
            self.generated = None;
        }
    }

    fn generator(&mut self, ui: &mut Ui, p: Palette) {
        p.card().inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 9.;
            ui.horizontal_wrapped(|ui| {
                heading(ui, "Генератор паролей", 19.);
                if action(ui, "Сгенерировать", p).clicked() {
                    if let Err(e) = self.generate(Instant::now()) {
                        self.message = Some((false, e.to_string()));
                    }
                }
            });
            let Some(item) = &mut self.generated else {
                ui.colored_label(p.muted, "24 символа · работает без базы KeePass");
                return;
            };
            ui.ctx().request_repaint_after(item.expires.saturating_duration_since(Instant::now()));
            let mut clear = false;
            ui.horizontal_wrapped(|ui| {
                let text = if item.visible { item.password.as_str() } else { "••••••••••••••••••••••••" };
                ui.add(Label::new(RichText::new(text).monospace()).selectable(false));
                if ui.neon_button(if item.visible { "Скрыть" } else { "Показать" }).clicked() {
                    item.visible = !item.visible;
                }
                if ui.neon_button("Скопировать").clicked() {
                    ui.ctx().copy_text(item.password.to_string());
                    item.copied = true;
                }
                clear = ui.neon_button("Очистить").clicked();
            });
            ui.colored_label(p.muted, "Пароль исчезнет из Hutr через минуту или при уходе с вкладки.");
            if item.copied {
                ui.colored_label(p.green, "Скопировано. Буфер обмена очищается вручную.");
            }
            if clear {
                self.generated = None;
            }
        });
    }

    fn task(&mut self, job: impl FnOnce() -> Result<Vault> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        self.message = None;
        self.reveal = false;
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
    }

    fn login(&mut self, ui: &mut Ui, p: Palette, data: &Path) {
        let exists = vault::path(data).is_file();
        heading(ui, "KeePass", 21.);
        if exists {
            ui.colored_label(
                p.muted,
                "Введите мастер-пароль, чтобы открыть локальную базу Hutr.",
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                controls::segment(ui, &mut self.import, false, "Новая база");
                controls::segment(ui, &mut self.import, true, "Импорт KDBX");
            });
            if self.import {
                ui.colored_label(p.muted,"Hutr создаст отдельную копию базы с тем же мастер-паролем. Исходный файл останется на месте. Поддерживаются файлы с одним паролем до 32 МиБ.");
                pick(ui, p, &mut self.source, false);
            } else {
                ui.colored_label(p.muted,"Локальная база KDBX 4. Сохраните мастер-пароль отдельно. Восстановить его через Hutr нельзя.");
            }
        }
        let create = !exists && !self.import;
        field(
            ui,
            p,
            if create {
                "Мастер-пароль · от 12 символов"
            } else {
                "Мастер-пароль"
            },
            &mut self.master,
            true,
        );
        if create {
            field(ui, p, "Повторите пароль", &mut self.repeat, true);
        }
        let ready = !self.master.is_empty() && (exists || create || !self.source.trim().is_empty());
        if ui
            .add_enabled_ui(ready, |ui| {
                action(
                    ui,
                    if exists {
                        "Разблокировать"
                    } else if create {
                        "Создать базу"
                    } else {
                        "Импортировать копию"
                    },
                    p,
                )
            })
            .inner
            .clicked()
        {
            if create && self.master != self.repeat {
                self.message = Some((false, "Пароли не совпадают".into()));
                return;
            }
            let source = (!exists && self.import)
                .then(|| PathBuf::from(self.source.trim().trim_matches('"')));
            let data = data.to_path_buf();
            let master = std::mem::take(&mut self.master);
            self.repeat = Default::default();
            self.task(move || Vault::unlock(&data, &master, create, source.as_deref()));
        }
    }

    fn editor(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        data: &Path,
        profiles: &Value,
        opened: &Arc<Vault>,
    ) {
        let edit = self.edit.as_mut().unwrap();
        field(ui, p, "Название", &mut edit.title, false);
        field(ui, p, "Адрес сайта", &mut edit.url, false);
        field(ui, p, "Имя пользователя", &mut edit.user, false);
        field(ui, p, "Пароль", &mut edit.password, !self.reveal);
        ui.horizontal_wrapped(|ui| {
            if ui
                .neon_button(if self.reveal {
                    "Скрыть"
                } else {
                    "Показать"
                })
                .clicked()
            {
                self.reveal = !self.reveal;
            }
            if ui.neon_button("Сгенерировать").clicked() {
                match vault::generate() {
                    Ok(password) => edit.password = password,
                    Err(e) => self.message = Some((false, e.to_string())),
                }
            }
        });
        controls::caption(ui, "Метка профиля");
        let label = |id: Uuid| {
            format!(
                "{}  ·  {}",
                views::name(&profiles[id.to_string()]),
                &id.to_string()[..8]
            )
        };
        controls::select("vault-profile")
            .width(ui.available_width())
            .selected_text(
                edit.profile
                    .map(label)
                    .unwrap_or_else(|| "Общая запись".into()),
            )
            .show_ui(ui, |ui| {
                controls::option(ui, &mut edit.profile, None, "Общая запись");
                for (id, _) in views::entries(profiles) {
                    controls::option(ui, &mut edit.profile, Some(id), label(id));
                }
            });
        let saved = edit.id.is_some();
        let mut submit = false;
        let mut cancel = false;
        if self.deleting {
            ui.colored_label(p.red, "Удалить эту запись из базы Hutr?");
        }
        ui.horizontal_wrapped(|ui| {
            submit = action(
                ui,
                if self.deleting {
                    "Да, удалить"
                } else {
                    "Сохранить запись"
                },
                p,
            )
            .clicked();
            cancel = ui.neon_button("Отмена").clicked();
            if saved && !self.deleting && ui.neon_button("Удалить").clicked() {
                self.deleting = true;
            }
        });
        if cancel {
            if !self.deleting {
                self.edit = None;
            }
            self.deleting = false;
            self.reveal = false;
            self.message = None;
        } else if submit {
            if !self.deleting && (edit.title.trim().is_empty() || edit.password.is_empty()) {
                self.message = Some((false, "Заполните название и пароль".into()));
                return;
            }
            let edit = self.edit.take().unwrap();
            let delete = std::mem::take(&mut self.deleting);
            let opened = opened.clone();
            let data = data.to_owned();
            self.task(move || opened.change(&data, edit, delete));
        }
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        data: &Path,
        profiles: &Value,
        opened: &Arc<Vault>,
    ) {
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Новая запись", p).clicked() {
                self.edit = Some(Edit::default());
                self.message = None;
            }
            ui.colored_label(p.muted, format!("Записей   {}", opened.db.num_entries()));
        });
        ui.add(controls::Field::search(
            TextEdit::singleline(&mut self.query)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(p, "Поиск по названию, логину, сайту или профилю")),
        ));
        let query = self.query.trim().to_lowercase();
        let mut rows = Vec::new();
        for row in opened.db.iter_all_entries() {
            let title = row.get_title().unwrap_or("Без названия").to_owned();
            let profile = row
                .get("HutrProfile")
                .and_then(|v| Uuid::parse_str(v).ok())
                .map(|id| views::name(&profiles[id.to_string()]).to_owned())
                .unwrap_or_else(|| "Общая запись".into());
            if query.is_empty()
                || title.to_lowercase().contains(&query)
                || row.get_url().is_some_and(|s| s.to_lowercase().contains(&query))
                || row.get_username().is_some_and(|s| s.to_lowercase().contains(&query))
                || profile.to_lowercase().contains(&query)
            {
                rows.push((title, profile, row.id()));
            }
        }
        rows.sort_by_cached_key(|(name, _, _)| name.to_lowercase());
        for (title, scope, id) in rows {
            ui.separator();
            ui.horizontal(|ui| {
                if ui.neon_button("Изменить").clicked() {
                    self.edit = opened.edit(id).ok();
                    self.message = None;
                    self.reveal = false;
                }
                ui.add(Label::new(RichText::new(title).color(p.text)).truncate());
                ui.add(Label::new(RichText::new(scope).color(p.muted)).truncate());
            });
        }
        ui.separator();
        ui.collapsing(
            "Экспорт зашифрованной копии",
            |ui| {
                pick(ui, p, &mut self.dest, true);
                if ui.neon_button("Сохранить копию").clicked() {
                    let path = PathBuf::from(self.dest.trim().trim_matches('"'));
                    self.message = Some(match opened.export(data, &path) {
                        Ok(()) => (true, "Копия сохранена".into()),
                        Err(e) => (false, e.to_string()),
                    });
                }
            },
        );
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, data: &Path, profiles: &Value) {
        self.expire_generated(Instant::now());
        if self
            .last
            .is_some_and(|last| last.elapsed() >= Duration::from_secs(300))
        {
            self.lock();
        }
        if self.last.is_none()
            || ui.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        Event::Key { .. }
                            | Event::PointerButton { .. }
                            | Event::Text(_)
                            | Event::Paste(_)
                            | Event::MouseWheel { .. }
                    )
                })
            })
        {
            self.last = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_secs(5));
        if let Some(rx) = &self.busy {
            match rx.try_recv() {
                Ok(Ok(vault)) => {
                    self.opened = Some(Arc::new(vault));
                    self.busy = None;
                    self.query.clear();
                }
                Ok(Err(e)) => {
                    self.message = Some((false, e.to_string()));
                    self.busy = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.lock();
                    self.message = Some((false, "Операция прервана".into()));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.label("Обработка локальной базы…");
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    return;
                }
            }
        }
        ScrollArea::vertical()
            .id_salt(("vault", self.edit.is_some(), self.opened.is_some(), self.prompt.is_some()))
            .show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 12.).min(730.));
                if self.edit.is_none() && self.prompt.is_none() {
                    self.generator(ui, p);
                    ui.add_space(6.);
                }
                p.card().inner_margin(18).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 9.;
                    let site_request = self.prompt.is_some();
                    if site_request {
                        self.site_request(ui, p, profiles);
                    }
                    if let Some(opened) = self.opened.clone() {
                        let mut lock = false;
                        ui.horizontal_wrapped(|ui| {
                            heading(ui, "Пароли", 19.);
                            ui.colored_label(
                                p.muted,
                                "Блокировка через 5 минут бездействия или при уходе с вкладки",
                            );
                            lock = ui.neon_button("Заблокировать").clicked();
                        });
                        if lock {
                            self.lock();
                            return;
                        }
                        if site_request {
                            if self.prompt.is_none() { ui.ctx().request_repaint(); }
                        } else if self.edit.is_some() {
                            self.editor(ui, p, data, profiles, &opened);
                        } else {
                            self.list(ui, p, data, profiles, &opened);
                        }
                    } else {
                        self.login(ui, p, data);
                    }
                    if let Some((ok, msg)) = &self.message {
                        ui.colored_label(if *ok { p.green } else { p.red }, msg);
                    }
                });
            });
    }
}

#[cfg(test)]
#[path = "../../tests/unit/password_generator.rs"]
mod tests;
