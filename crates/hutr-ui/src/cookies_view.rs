use super::{
    categories,
    controls::{self, InteractiveUi},
    file_dialog,
    icons,
    theme::{self, heading, Palette},
    views,
};
use eframe::egui::*;
use hutr_launcher::Manager;
use hutr_sdk::{CookieFormat, CookieRecord, CookieRobotSpec};
use serde_json::Value;
use std::sync::{Arc, mpsc};
use uuid::Uuid;

pub(super) struct CookiesView {
    pub selected_profile: Option<Uuid>,
    loaded_for: Option<Uuid>,
    cookies: Vec<CookieRecord>,
    domain_filter: String,
    import_open: bool,
    import_text: String,
    robot_urls: String,
    robot_dwell: u64,
    robot_headless: bool,
    robot_close_after: bool,
    status: Option<(bool, String)>,
    busy: bool,
    pending: Option<mpsc::Receiver<Result<Outcome, String>>>,
    domain_picker: Option<categories::DomainPicker>,
}

enum Outcome {
    Loaded(Uuid, Vec<CookieRecord>),
    Imported(Uuid, usize),
    Exported(String, CookieFormat),
    Cleared(Uuid),
    Robot(String),
}

impl Default for CookiesView {
    fn default() -> Self {
        Self {
            selected_profile: None,
            loaded_for: None,
            cookies: Vec::new(),
            domain_filter: String::new(),
            import_open: false,
            import_text: String::new(),
            robot_urls: "https://example.org\nhttps://www.wikipedia.org\nhttps://news.ycombinator.com".into(),
            robot_dwell: 4,
            robot_headless: false,
            robot_close_after: true,
            status: None,
            busy: false,
            pending: None,
            domain_picker: None,
        }
    }
}

impl CookiesView {
    pub fn focus_profile(&mut self, id: Uuid) {
        self.selected_profile = Some(id);
        self.loaded_for = None;
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.pending else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.pending = None;
                self.busy = false;
                match result {
                    Ok(Outcome::Loaded(id, list)) => {
                        self.loaded_for = Some(id);
                        self.cookies = list;
                    }
                    Ok(Outcome::Imported(id, count)) => {
                        self.import_open = false;
                        self.import_text.clear();
                        self.loaded_for = None;
                        self.selected_profile = Some(id);
                        self.status = Some((true, format!("Импортировано кук: {count}")));
                    }
                    Ok(Outcome::Exported(data, fmt)) => {
                        let ext = match fmt {
                            CookieFormat::Json => "json",
                            CookieFormat::Netscape => "txt",
                        };
                        let name = format!("cookies.{ext}");
                        if let Some(path) = file_dialog::save_file("Экспорт кук", &name, "Cookies", &[ext]) {
                            match std::fs::write(&path, data.as_bytes()) {
                                Ok(()) => {
                                    self.status = Some((true, format!("Сохранено в {}", path.display())));
                                }
                                Err(e) => {
                                    self.status = Some((false, format!("Ошибка записи: {e}")));
                                }
                            }
                        } else {
                            self.status = Some((true, format!("Экспорт готов ({} байт)", data.len())));
                        }
                    }
                    Ok(Outcome::Cleared(id)) => {
                        if self.selected_profile == Some(id) {
                            self.cookies.clear();
                        }
                        self.status = Some((true, "Куки очищены".into()));
                    }
                    Ok(Outcome::Robot(msg)) => {
                        self.loaded_for = None;
                        self.status = Some((true, msg));
                    }
                    Err(msg) => {
                        self.status = Some((false, msg));
                    }
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                self.busy = false;
            }
        }
    }

    fn spawn(
        &mut self,
        ctx: &Context,
        runtime: &tokio::runtime::Handle,
        manager: &Arc<Manager>,
        fut: impl std::future::Future<Output = Result<Outcome, String>> + Send + 'static,
    ) {
        if self.busy {
            return;
        }
        let _ = manager;
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.busy = true;
        self.pending = Some(rx);
        runtime.spawn(async move {
            let _ = tx.send(fut.await);
            ctx.request_repaint();
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        state: &Value,
        manager: &Arc<Manager>,
        runtime: &tokio::runtime::Handle,
    ) {
        self.poll();
        let profiles = views::entries(&state["config"]["profiles"]);
        if profiles.is_empty() {
            p.card().show(ui, |ui| {
                heading(ui, "Нет профилей", 18.);
                ui.colored_label(p.muted, "Сначала создайте профиль, чтобы управлять куками и запускать прогрев.");
            });
            return;
        }
        if self.selected_profile.is_none_or(|id| !profiles.iter().any(|(pid, _)| *pid == id)) {
            self.selected_profile = profiles.first().map(|(id, _)| *id);
            self.loaded_for = None;
        }
        let current_id = self.selected_profile.unwrap();
        let is_live = !state["sessions"][current_id.to_string()].is_null();

        if self.loaded_for != Some(current_id) && !self.busy {
            let m = manager.clone();
            self.spawn(ui.ctx(), runtime, manager, async move {
                m.get_cookies(current_id)
                    .await
                    .map(|list| Outcome::Loaded(current_id, list))
                    .map_err(|e| e.to_string())
            });
        }

        ui.horizontal_wrapped(|ui| {
            let current_name = profiles
                .iter()
                .find(|(id, _)| *id == current_id)
                .map(|(_, item)| views::name(item))
                .unwrap_or("—");
            controls::select("cookie-profile")
                .width(240.)
                .selected_text(current_name)
                .show_ui(ui, |ui| {
                    for (id, item) in &profiles {
                        if ui.selectable_label(current_id == *id, views::name(item)).clicked() {
                            self.selected_profile = Some(*id);
                            self.loaded_for = None;
                            self.status = None;
                        }
                    }
                });
            let badge_color = if is_live { p.green } else { p.muted };
            ui.colored_label(
                badge_color,
                if is_live { "● Активная сессия" } else { "○ Из базы профиля" },
            );
            if ui.add_enabled(!self.busy, controls::GlowButton::new("Обновить")).clicked() {
                self.loaded_for = None;
            }
            if ui.add_enabled(!self.busy, controls::GlowButton::new("Импорт кук")).clicked() {
                self.import_open = !self.import_open;
            }
            if ui.add_enabled(!self.busy && !self.cookies.is_empty(), controls::GlowButton::new("Экспорт JSON")).clicked() {
                let m = manager.clone();
                self.spawn(ui.ctx(), runtime, manager, async move {
                    m.export_cookies(current_id, CookieFormat::Json)
                        .await
                        .map(|d| Outcome::Exported(d, CookieFormat::Json))
                        .map_err(|e| e.to_string())
                });
            }
            if ui.add_enabled(!self.busy && !self.cookies.is_empty(), controls::GlowButton::new("Экспорт Netscape")).clicked() {
                let m = manager.clone();
                self.spawn(ui.ctx(), runtime, manager, async move {
                    m.export_cookies(current_id, CookieFormat::Netscape)
                        .await
                        .map(|d| Outcome::Exported(d, CookieFormat::Netscape))
                        .map_err(|e| e.to_string())
                });
            }
            if ui.add_enabled(!self.busy && !self.cookies.is_empty(), controls::GlowButton::new("Очистить все")).clicked() {
                let m = manager.clone();
                self.spawn(ui.ctx(), runtime, manager, async move {
                    m.clear_cookies(current_id)
                        .await
                        .map(|()| Outcome::Cleared(current_id))
                        .map_err(|e| e.to_string())
                });
            }
        });

        if let Some((ok, msg)) = &self.status {
            ui.colored_label(if *ok { p.green } else { p.red }, msg);
        }

        if self.import_open {
            p.card().inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    heading(ui, "Импорт кук (JSON / Netscape / Base64)", 17.);
                    if ui.neon_button("Из файла").clicked() {
                        if let Some(path) = file_dialog::pick_file("Выберите файл кук", "Cookies", &["json", "txt"]) {
                            match std::fs::read_to_string(&path) {
                                Ok(content) => self.import_text = content,
                                Err(e) => self.status = Some((false, format!("Ошибка чтения: {e}"))),
                            }
                        }
                    }
                });
                ui.add(
                    TextEdit::multiline(&mut self.import_text)
                        .desired_rows(5)
                        .desired_width(f32::INFINITY)
                        .font(FontId::monospace(13.))
                        .hint_text(theme::hint(p, "[{\"name\":\"session\",\"value\":\"...\",\"domain\":\".example.com\"}]")),
                );
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy && !self.import_text.trim().is_empty(), controls::GlowButton::new("Импортировать")).clicked() {
                        let m = manager.clone();
                        let text = self.import_text.clone();
                        self.spawn(ui.ctx(), runtime, manager, async move {
                            m.import_cookies_text(current_id, &text)
                                .await
                                .map(|n| Outcome::Imported(current_id, n))
                                .map_err(|e| e.to_string())
                        });
                    }
                    if ui.neon_button("Закрыть").clicked() {
                        self.import_open = false;
                    }
                });
            });
        }

        ScrollArea::vertical().id_salt("cookies-page").show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.);
            p.card().inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    heading(ui, &format!("Куки профиля · {}", self.cookies.len()), 17.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(controls::Field::search(
                            TextEdit::singleline(&mut self.domain_filter)
                                .desired_width(220.)
                                .hint_text(theme::hint(p, "Фильтр по домену или имени")),
                        ));
                    });
                });
                let q = self.domain_filter.trim().to_lowercase();
                let filtered: Vec<&CookieRecord> = self
                    .cookies
                    .iter()
                    .filter(|c| {
                        q.is_empty()
                            || c.domain.as_deref().unwrap_or_default().to_lowercase().contains(&q)
                            || c.name.to_lowercase().contains(&q)
                    })
                    .take(200)
                    .collect();
                if filtered.is_empty() {
                    ui.colored_label(p.muted, if self.busy { "Загрузка…" } else { "Куки отсутствуют." });
                } else {
                    Grid::new("cookies-grid")
                        .striped(true)
                        .min_col_width(80.)
                        .show(ui, |ui| {
                            for h in ["Домен", "Имя", "Значение", "Флаги"] {
                                ui.colored_label(p.muted, h);
                            }
                            ui.end_row();
                            for c in filtered {
                                ui.label(c.domain.as_deref().or(c.url.as_deref()).unwrap_or("—"));
                                ui.label(&c.name);
                                let preview: String = c.value.chars().take(28).collect();
                                ui.monospace(preview);
                                let mut flags = Vec::new();
                                if c.secure {
                                    flags.push("Secure");
                                }
                                if c.http_only {
                                    flags.push("HttpOnly");
                                }
                                ui.colored_label(p.muted, if flags.is_empty() { "—".to_owned() } else { flags.join(", ") });
                                ui.end_row();
                            }
                        });
                }
            });

            ui.add_space(10.);
            p.card().inner_margin(14).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    heading(ui, "Cookie Robot (прогрев профиля)", 17.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::button(ui, p, icons::Icon::Database)
                            .on_hover_text("Выбрать сайты из GeoSite")
                            .clicked()
                        {
                            self.domain_picker = Some(categories::DomainPicker::new(
                                "Сайты для Cookie Robot",
                                &self.robot_urls,
                                categories::DomainInsertMode::UrlsLines,
                            ));
                        }
                    });
                });
                ui.colored_label(
                    p.muted,
                    "Открывает указанные сайты по очереди с паузой и плавной прокруткой для накопления естественных кук.",
                );
                ui.add(
                    TextEdit::multiline(&mut self.robot_urls)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text(theme::hint(p, "По одному URL на строку")),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Пауза (сек):");
                    ui.add(Slider::new(&mut self.robot_dwell, 1..=30));
                    controls::check(ui, &mut self.robot_headless, "В фоне (headless)");
                    controls::check(ui, &mut self.robot_close_after, "Закрыть после прогрева");
                    if ui.add_enabled(!self.busy, controls::GlowButton::new("Запустить прогрев")).clicked() {
                        let urls: Vec<String> = self
                            .robot_urls
                            .lines()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                        let spec = CookieRobotSpec {
                            urls,
                            dwell_secs: self.robot_dwell,
                            headless: self.robot_headless,
                            close_after: self.robot_close_after,
                        };
                        let m = manager.clone();
                        self.spawn(ui.ctx(), runtime, manager, async move {
                            m.cookie_robot(current_id, spec)
                                .await
                                .map(|v| {
                                    Outcome::Robot(format!(
                                        "Прогрев завершён: {}/{} сайтов, кук: {}",
                                        v["visited"].as_u64().unwrap_or(0),
                                        v["total"].as_u64().unwrap_or(0),
                                        v["cookieCount"].as_u64().unwrap_or(0)
                                    ))
                                })
                                .map_err(|e| e.to_string())
                        });
                    }
                });
            });
        });
        if let Some(picker) = &mut self.domain_picker {
            let mut close = false;
            let response = Modal::new(Id::new("cookie-robot-domains"))
                .frame(p.dialog_frame().inner_margin(20))
                .show(ui.ctx(), |ui| {
                    ui.set_width((ui.ctx().screen_rect().width() - 88.).min(980.));
                    if let Some(outcome) = picker.show(ui, p) {
                        if let Some((text, _)) = outcome {
                            self.robot_urls = text;
                        }
                        close = true;
                    }
                });
            if close || response.should_close() {
                self.domain_picker = None;
            }
        }
    }
}
