mod about;
mod archive;
mod background;
mod batch_scenario;
mod batch_start;
mod batch_stop;
mod categories;
mod connection_checks;
mod connections;
mod controls;
mod cookies_view;
mod desk;
mod editor;
pub mod error;
mod extensions;
pub mod file_dialog;
mod geosite;
pub mod i18n;
mod icons;
mod journal;
mod library;
mod options;
mod passwords;
mod profile_copy;
mod records;
mod region;
mod scenario_values;
mod screenshot;
mod settings;
mod startup;
mod storage_view;
mod style;
mod synchronizer;
mod system;
mod theme;
mod views;
mod viewer;
mod vm;
mod visual_choices;
mod window;

pub use error::UiError;

use hutr_launcher::{
    commands::{dispatch, Rpc},
    manager::Manager,
};
use anyhow::Result;
use controls::{GlowButton, GlowLink, InteractiveUi};
use editor::Editor;
use eframe::egui::*;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};
use theme::{action, heading, Palette};
use uuid::Uuid;

pub fn run(manager: Arc<Manager>, data: &Path, follow_parent: bool) -> Result<()> {
    let path = data.join("launcher.json");
    let prefs: Preferences = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| Preferences { dim: default_dim(), ui_scale: default_scale(), ..Default::default() });
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size([1376.0, 824.0])
            .with_min_inner_size([850.0, 560.0])
            .with_icon(theme::icon()),
        ..Default::default()
    };
    let runtime = tokio::runtime::Handle::current();
    eframe::run_native("Hutr", options, Box::new(move |creation| {
        let ctx = creation.egui_ctx.clone();
        let wake_ctx = ctx.clone();
        manager.vault_requests.listen(Arc::new(move || wake_ctx.request_repaint()));
        theme::system_fonts(&ctx);
        let mut changes = manager.store.changes();
        let mut events = manager.events.subscribe();
        let state = manager.state()?;
        let (notify, updates) = mpsc::sync_channel(1);
        runtime.spawn(async move {
            let quit = async {
                if follow_parent {
                    hutr_launcher::wait_for_parent().await
                } else {
                    tokio::signal::ctrl_c().await.map_err(anyhow::Error::from)
                }
            };
            tokio::pin!(quit);
            let mut quit_requested = false;
            loop {
                tokio::select! {
                    _ = &mut quit, if !quit_requested => {
                        quit_requested = true;
                        if follow_parent { let _ = notify.try_send(()); }
                        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                    }
                    change = changes.changed() => {
                        if change.is_err() { break; }
                    }
                    event = events.recv() => {
                        if matches!(event, Err(tokio::sync::broadcast::error::RecvError::Closed)) { break; }
                    }
                }
                if notify.try_send(()).is_ok() { ctx.request_repaint(); }
            }
        });
        Ok(Box::new(Launcher {
            checks: Default::default(),
            cookies: Default::default(),
            password_prompt: None,
            passwords: Default::default(),
            about: Default::default(),
            storage: Default::default(),
            system: Default::default(),
            extensions: Default::default(),
            viewers: Default::default(),
            background: background::Background::new_with_blur(&path, false, prefs.blur),
            logo: background::Background::new(&path, true),
            home: settings::StartPage::new(&path),
            designer: Default::default(),
            catalog: settings::Database::new(&path),
            path,
            prefs,
            manager,
            runtime,
            state,
            updates,
            job: None,
            batch_scenario: None,
            batch_start: None,
            batch_stop: None,
            page: Page::Profiles,
            synchronizer: Default::default(),
            desk: Default::default(),
            journal: Default::default(),
            screenshot: Default::default(),
            query: String::new(),
            library: Default::default(),
            filter: 0,
            connection_history: false,
            connections_filter: Default::default(),
            history_filter: None,
            editor: None,
            record: None,
            error: None,
            form: Default::default(),
            confirm_close: false,
            confirmed: false,
            selected: Default::default(),
        }))
    })).map_err(|error| anyhow::anyhow!("Не удалось открыть окно Hutr: {error}"))
}

#[derive(Default, PartialEq, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Preferences {
    vm_directory: Option<PathBuf>,
    columns: desk::Columns,
    folder_pins: std::collections::BTreeSet<String>,
    light: bool,
    tiles: bool,
    styles: [String; 2],
    #[serde(default = "default_dim")]
    dim: u8,
    #[serde(default)]
    blur: u8,
    hide_logo: bool,
    #[serde(default = "default_scale")]
    ui_scale: u8,
    #[serde(default)]
    lang: i18n::UiLang,
}

impl Preferences {
    fn effective_scale(&self) -> f32 {
        match self.ui_scale {
            85 | 100 | 115 | 125 => self.ui_scale as f32 / 100.0,
            _ => 1.0,
        }
    }
}

fn default_dim() -> u8 { 65 }
fn default_scale() -> u8 { 100 }

#[derive(PartialEq, Eq, Clone, Copy)]
enum Page {
    Profiles,
    Presets,
    Connections,
    Cookies,
    Passwords,
    Extensions,
    Scenarios,
    Runs,
    Synchronizer,
    Virtualization,
    Journal,
    Settings,
}

#[derive(Default)]
struct FormState {
    id: Uuid,
    initial: u64,
    discard: bool,
    feedback: Option<&'static str>,
}

impl FormState {
    fn new(initial: u64) -> Self {
        Self {
            id: Uuid::new_v4(),
            initial,
            discard: false,
            feedback: None,
        }
    }
}

fn revision(data: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

fn save_shortcut(ui: &Ui) -> bool {
    ui.is_enabled() && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::S))
}

struct PendingJob {
    opens_runs: bool,
    creates_copy: bool,
    receiver: mpsc::Receiver<Result<Value>>,
    keep_selection: bool,
}

struct Launcher {
    cookies: cookies_view::CookiesView,
    password_prompt: Option<(Uuid, String, Option<bool>)>,
    passwords: passwords::Passwords,
    about: about::AboutPanel,
    storage: storage_view::StoragePanel,
    system: system::SystemPanel,
    extensions: extensions::Panel,
    viewers: viewer::Windows,
    manager: Arc<Manager>,
    runtime: tokio::runtime::Handle,
    state: Value,
    updates: mpsc::Receiver<()>,
    job: Option<PendingJob>,
    batch_scenario: Option<batch_scenario::Setup>,
    batch_start: Option<batch_start::Review>,
    batch_stop: Option<batch_stop::Review>,
    page: Page,
    journal: journal::Filter,
    screenshot: screenshot::Preview,
    path: PathBuf,
    prefs: Preferences,
    catalog: settings::Database,
    home: settings::StartPage,
    designer: style::Designer,
    background: background::Background,
    logo: background::Background,
    query: String,
    filter: usize,
    library: library::Filter,
    synchronizer: synchronizer::Panel,
    desk: desk::Panel,
    connection_history: bool,
    connections_filter: connections::Filter,
    checks: connection_checks::Checks,
    history_filter: Option<String>,
    editor: Option<Editor>,
    record: Option<records::Record>,
    error: Option<String>,
    form: FormState,
    selected: std::collections::BTreeSet<Uuid>,
    confirm_close: bool,
    confirmed: bool,
}

impl Launcher {
    fn sync(&mut self) {
        match self.manager.state() {
            Ok(state) => {
                let source = if self.filter == archive::FILTER { "archivedProfiles" } else { "profiles" };
                self.selected
                    .retain(|id| !state["config"][source][id.to_string()].is_null());
                if self.filter == archive::FILTER && state["config"]["archivedProfiles"].as_object().is_none_or(|m| m.is_empty()) {
                    self.switch_archive(false);
                }
                self.state = state;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn send(&mut self, ctx: &Context, task: Rpc) {
        if self.job.is_some() {
            return;
        }
        let manager = self.manager.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.error = None;
        self.form.feedback = match &task {
            Rpc::Save { entity, id, .. } if id.is_some() => Some(match entity.as_str() {
                "proxy" => "Изменения прокси сохранены",
                "tunnel" => "Изменения VPN сохранены",
                _ => "Изменения сохранены",
            }),
            Rpc::Save { .. } => Some("Запись добавлена"),
            Rpc::QuickCreateProfile { .. } => Some("Быстрый профиль создан"),
            Rpc::DuplicateProfile { .. } | Rpc::CopyProfile { .. } => Some("Копия создана и выделена в списке"),
            Rpc::Delete { .. } | Rpc::DeleteProfile { .. } => Some("Запись удалена"),
            Rpc::ArchiveProfiles { ids } => Some(if ids.len() == 1 { "Профиль в архиве" } else { "Профили в архиве" }),
            Rpc::RestoreProfiles { ids } => Some(if ids.len() == 1 { "Профиль восстановлен" } else { "Профили восстановлены" }),
            Rpc::UpdateStartup { .. } => Some("Настройки применятся при следующем запуске"),
            Rpc::OrganizeProfiles { ids, .. } => Some(if ids.len() == 1 {
                "Профиль обновлён"
            } else {
                "Профили обновлены"
            }),
            Rpc::SetProbes { .. } => Some("Адреса проверки обновлены"),
            Rpc::ImportProxies { .. } | Rpc::ImportTunnels { .. } | Rpc::ImportConnections { .. } => Some("Импорт завершён"),
            Rpc::StartSynchronizer { .. } => Some("Синхронизация запущена"),
            Rpc::StartCleanAuth { .. } => Some("Открыт чистый браузер без CDP (после входа закройте окно)"),
            Rpc::StopSynchronizer => Some("Синхронизация остановлена"),
            Rpc::TileProfiles { .. } => Some("Окна выровнены плиткой"),
            Rpc::SyncNavigateAll { .. } => Some("Адрес синхронизирован"),
            _ => None,
        };
        self.job = Some(PendingJob {
            opens_runs: matches!(&task, Rpc::Run { .. }),
            creates_copy: matches!(&task, Rpc::CopyProfile { .. } | Rpc::DuplicateProfile { .. }),
            receiver: rx,
            keep_selection: matches!(
                &task,
                Rpc::ShowWindow { .. }
                    | Rpc::SessionPage { .. }
                    | Rpc::ScenarioTabs { .. }
                    | Rpc::UpdateStartup { .. }
                    | Rpc::StartSynchronizer { .. }
                    | Rpc::UpdateSynchronizer { .. }
                    | Rpc::StopSynchronizer
                    | Rpc::TileProfiles { .. }
                    | Rpc::SyncNavigateAll { .. }
            ),
        });
        self.runtime.spawn(async move {
            let result = dispatch(manager, task).await;
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &Context) {
        let mut changed = self.updates.try_recv().is_ok();
        changed |= self.checks.collect();
        if let Some(job) = &self.job {
            let keep_selection = job.keep_selection;
            let opens_runs = job.opens_runs;
            let creates_copy = job.creates_copy;
            match job.receiver.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                result => {
                    self.job = None;
                    changed = true;
                    match result {
                        Ok(Ok(output)) if self.batch_start.is_some() => {
                            let review = self.batch_start.as_mut().unwrap();
                            if let Err(error) = review.finish(&output) {
                                self.error = Some(error.to_string());
                                self.batch_start = None;
                            } else {
                                self.selected.clear();
                            }
                        }
                        Ok(Ok(output)) if self.batch_stop.is_some() => {
                            let review = self.batch_stop.as_mut().unwrap();
                            if let Err(error) = review.finish(&output) {
                                self.error = Some(error.to_string());
                                self.batch_stop = None;
                            } else {
                                self.selected.clear();
                            }
                        }
                        Ok(Ok(output)) => {
                            let copied_id = if creates_copy {
                                output["id"].as_str().and_then(|s| s.parse::<Uuid>().ok())
                            } else { None };
                            if opens_runs {
                                self.journal.focus = None;
                                self.page = Page::Runs;
                            }
                            if let Some(error) =
                                self.record.as_mut().and_then(|r| r.import_error(&output))
                            {
                                self.error = Some(error);
                            } else if output.get("tabChoices").is_some() {
                                if let Some(record) = &mut self.record {
                                    record.tabs_loaded(output);
                                }
                            } else if output.get("body").is_some() {
                                if let Some(record) = &mut self.record {
                                    record.response = Some(output);
                                }
                            } else {
                                self.record = None;
                                if let Some(message) = self.form.feedback.take() {
                                    let now = ctx.input(|i| i.time);
                                    ctx.data_mut(|d| {
                                        d.insert_temp(Id::new("notice"), (message, now + 2.5))
                                    });
                                    ctx.request_repaint_after(std::time::Duration::from_millis(2500));
                                }
                            }
                            self.editor = None;
                            if !keep_selection {
                                self.selected.clear();
                            }
                            if let Some(id) = copied_id {
                                self.page = Page::Profiles;
                                self.switch_archive(false);
                                self.selected.insert(id);
                                ctx.data_mut(|d| d.insert_temp(Id::new("reveal-copy"), id));
                            }
                        }
                        Ok(Err(error)) => {
                            self.batch_start = None;
                            self.batch_stop = None;
                            self.error = Some(error.to_string());
                        }
                        Err(_) => {
                            self.batch_start = None;
                            self.batch_stop = None;
                            self.error = Some("Операция прервана".into());
                        }
                    }
                }
            }
        }
        if changed {
            self.sync();
            if self.page == Page::Extensions {
                self.extensions.sync(self.path.parent().unwrap());
            }
        }
        self.checks.advance(ctx, &self.state, &self.manager, &self.runtime);
    }

    fn show_password_prompt(&mut self, ctx: &Context, palette: Palette) {
        let Some((id, mut pw, headless)) = self.password_prompt.take() else {
            return;
        };
        let mut keep = true;
        let mut unlock_ok = false;
        let response = Modal::new(Id::new("profile-password-prompt"))
            .frame(palette.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width(360.);
                heading(ui, "Пароль профиля", 20.);
                ui.colored_label(palette.muted, "Введите пароль для запуска этого профиля.");
                ui.add(controls::Field::new(
                    TextEdit::singleline(&mut pw)
                        .password(true)
                        .desired_width(f32::INFINITY),
                ));
                if let Some(err) = &self.error {
                    ui.colored_label(palette.red, err);
                }
                ui.horizontal(|ui| {
                    if ui.neon_button("Отмена").clicked() {
                        keep = false;
                        self.error = None;
                    }
                    if action(ui, "Запустить", palette).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        match self.manager.verify_profile_password(id, &pw) {
                            Ok(true) => {
                                unlock_ok = true;
                                keep = false;
                                self.error = None;
                            }
                            Ok(false) => {
                                self.error = Some("Неверный пароль профиля".into());
                            }
                            Err(e) => {
                                self.error = Some(e.to_string());
                            }
                        }
                    }
                });
            });
        if response.should_close() {
            keep = false;
        }
        if unlock_ok {
            self.send(ctx, Rpc::Start { id, headless });
        } else if keep {
            self.password_prompt = Some((id, pw, headless));
        }
    }

    fn exit_prompt(&mut self, ctx: &Context, palette: Palette) {
        if ctx.input(|i| i.viewport().close_requested())
            && (!self.confirmed || self.job.is_some())
            && (self.job.is_some()
                || self.storage.is_migrating()
                || self.manager.has_pending_start()
                || self.state["sessions"]
                    .as_object()
                    .is_some_and(|s| !s.is_empty())
                || self.editor.as_ref().is_some_and(|e| e.revision() != self.form.initial)
                || self.record.as_ref().is_some_and(|r| r.revision() != self.form.initial))
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        if !self.confirm_close {
            return;
        }
        if self.confirmed && self.job.is_none() {
            self.passwords.lock();
            self.confirm_close = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let response = Modal::new(Id::new("quit"))
            .frame(palette.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width(384.0);
                if self.confirmed {
                    heading(ui, "Завершение работы", 21.);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Завершаем текущий запуск и закрываем профили…");
                    });
                    return;
                }
                heading(ui, "Выйти из Hutr?", 21.);
                ui.label("Открытые профили закроются. Несохранённые изменения будут потеряны.");
                let batch = self.batch_start.as_ref().filter(|_| self.job.is_some());
                if batch.is_some() || self.manager.has_pending_start() {
                    ui.label("Текущий запуск завершится. Остальные профили в очереди не откроются.");
                } else if self.storage.is_migrating() {
                    ui.label("Дождитесь завершения переноса данных.");
                } else if self.job.is_some() {
                    ui.label("Дождитесь завершения операции.");
                }
                ui.horizontal(|ui| {
                    if ui.neon_button("Отмена").clicked() {
                        self.confirm_close = false;
                    }
                    ui.add_enabled_ui(!self.storage.is_migrating() && (self.job.is_none() || batch.is_some()), |ui| {
                        let label = if batch.is_some() { "Отменить очередь и выйти" } else { "Выйти" };
                        if action(ui, label, palette).clicked() {
                            if let Some(review) = batch {
                                review.cancel_queue();
                            }
                            self.manager.begin_shutdown();
                            self.confirmed = true;
                            ctx.request_repaint();
                        }
                    });
                });
            });
        if !self.confirmed && response.should_close() {
            self.confirm_close = false;
        }
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.draw(ctx);
    }
}

impl Launcher {
    fn draw(&mut self, ctx: &Context) {
        self.draw_frame(ctx);
    }

    fn draw_frame(&mut self, ctx: &Context) {
        let zoom = self.prefs.effective_scale();
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }
        self.poll(ctx);
        if self.page != Page::Runs {
            self.screenshot = Default::default();
        }
        self.catalog.poll(ctx);
        self.about.poll(ctx);
        self.storage.poll(ctx);
        self.system.poll(ctx);
        if self.editor.is_none() && self.record.is_none() && !self.confirm_close
            && self.passwords.receive(&self.manager.vault_requests)
        {
            self.page = Page::Passwords;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        self.background.poll(ctx);
        self.logo.poll(ctx);
        let before = self.prefs.clone();
        if ctx.input_mut(|input| input.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Num0)) {
            self.designer.reset(&mut self.prefs);
        }
        if self.page != Page::Settings || self.designer.tab != 1 || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.designer.live = false;
        }
        let palette = if self.designer.live { self.designer.sample(&self.prefs) } else { None }
            .unwrap_or_else(|| self.designer.palette(&self.prefs));
        palette.apply(ctx);
        if self.background.has_image() {
            let screen = ctx.screen_rect();
            let bg_painter = ctx.layer_painter(LayerId::background());
            bg_painter.rect_filled(screen, 0, palette.base);
            self.background
                .paint_layer(&bg_painter, screen, self.prefs.dim, palette.base);
        }
        window::title_bar(ctx, palette, &self.logo, self.prefs.hide_logo);
        self.system.sharing_bar(ctx, palette);
        if self.designer.expanded && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.designer.expanded = false;
        }
        let editing_css = self.page == Page::Settings && self.designer.tab == 1 && self.designer.expanded;
        if !editing_css {
            self.sidebar(ctx, palette);
        }
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(if self.background.has_image() {
                        Color32::TRANSPARENT
                    } else {
                        palette.base
                    })
                    .inner_margin(28),
            )
            .show(ctx, |ui| {
                if editing_css {
                    self.designer.show(ui, palette, &mut self.prefs, &self.background);
                } else {
                    controls::transition(ui, "workspace", self.page as usize);
                    self.workspace(ui, palette);
                }
            });
        if self.editor.is_some() || self.record.is_some() {
            let mut intent = None;
            let mut close = false;
            Modal::new(Id::new(("edit", self.form.id)))
                .frame(palette.dialog_frame().inner_margin(22))
                .show(ctx, |ui| {
                    let width = if self.editor.is_some() { 990. } else { 668. };
                    ui.set_width((ctx.screen_rect().width() - 88.).min(width));
                    ui.spacing_mut().item_spacing = vec2(16., 14.);
                    ui.add_enabled_ui(
                        self.job.is_none() && !self.form.discard && !self.confirm_close,
                        |ui| {
                            if let Some(editor) = &mut self.editor {
                                editor.show(
                                    ui,
                                    palette,
                                    &self.state,
                                    self.form.initial,
                                    &mut intent,
                                    &mut close,
                                    &mut self.error,
                                );
                            } else if let Some(record) = &mut self.record {
                                record.show(
                                    ui,
                                    palette,
                                    &self.state,
                                    &mut intent,
                                    &mut close,
                                    &mut self.error,
                                );
                            }
                        },
                    );
                });
            let escape = !self.confirm_close && ctx.input(|i| i.key_pressed(Key::Escape));
            let mut dismiss = false;
            if self.form.discard {
                Modal::new(Id::new("discard"))
                    .frame(palette.dialog_frame().inner_margin(22))
                    .show(ctx, |ui| {
                        heading(ui, "Закрыть без сохранения?", 20.);
                        ui.label("Внесённые изменения будут потеряны.");
                        ui.horizontal(|ui| {
                            if ui.neon_button("Не сохранять").clicked() {
                                dismiss = true;
                            }
                            if action(ui, "Продолжить правку", palette).clicked() || escape {
                                self.form.discard = false;
                            }
                        });
                    });
            } else if self.job.is_none() && (close || escape) {
                if self.editor.as_mut().is_some_and(Editor::back_from_copy) {
                    self.error = None;
                    return;
                }
                let current = self
                    .editor
                    .as_ref()
                    .map(Editor::revision)
                    .or_else(|| self.record.as_ref().map(records::Record::revision));
                self.form.discard = current.is_some_and(|v| v != self.form.initial);
                dismiss = !self.form.discard;
            } else if let Some(task) = intent {
                if matches!(task, Rpc::ArchiveProfiles { .. })
                    && self.editor.as_ref().is_some_and(|editor| editor.revision() != self.form.initial)
                {
                    self.error = Some("Есть несохранённые изменения. Нажмите «Отмена» и сохраните профиль перед архивацией.".into());
                } else {
                    self.send(ctx, task);
                }
            }
            if dismiss {
                self.editor = None;
                self.record = None;
                self.form = Default::default();
                self.error = None;
            }
        }
        if self.editor.is_none()
            && self.record.is_none()
            && !self.confirm_close
            && self.error.is_none()
        {
            if let Some((message, until)) =
                ctx.data(|d| d.get_temp::<(&'static str, f64)>(Id::new("notice")))
            {
                if ctx.input(|i| i.time) < until {
                    Area::new(Id::new("save_notice"))
                        .interactable(false)
                        .anchor(Align2::RIGHT_BOTTOM, vec2(-24., -24.))
                        .show(ctx, |ui| {
                            palette.card().inner_margin(12).show(ui, |ui| {
                                ui.colored_label(palette.green, message);
                            });
                        });
                }
            }
        }
        self.extensions.show_batch(ctx, palette, &self.state, &self.manager, self.confirm_close || self.job.is_some());
        self.show_desk(ctx, palette);
        self.show_batch_scenario(ctx, palette);
        self.show_batch_start(ctx, palette);
        self.show_batch_stop(ctx, palette);
        self.show_password_prompt(ctx, palette);
        self.exit_prompt(ctx, palette);
        self.viewers.show(ctx, palette, &self.state, &self.runtime, &self.manager);
        if self.prefs != before {
            if let Err(error) = std::fs::write(&self.path, serde_json::to_vec(&self.prefs).unwrap()) {
                self.prefs = before;
                self.error = Some(format!("Не удалось сохранить вид панели: {error}"));
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/launcher_flow.rs"]
mod launcher_flow;
