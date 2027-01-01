use super::*;
use hutr_core::paths::{
    AppDirs, DataDirSource, MigrationProgress, StorageCategory,
    detect_data_dir_source, dir_size, disk_space, migrate_category, migrate_root,
    open_in_file_manager,
};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} ГБ", b / GB)
    } else if b >= MB {
        format!("{:.1} МБ", b / MB)
    } else if b >= KB {
        format!("{:.0} КБ", b / KB)
    } else {
        format!("{bytes} Б")
    }
}

struct SizeSnapshot {
    root_size: (u64, u64),
    root_disk: Option<(u64, u64)>,
    db_bytes: u64,
    categories: BTreeMap<StorageCategory, ((u64, u64), Option<(u64, u64)>)>,
}

struct MigrationOutcome {
    label: String,
    new_path: PathBuf,
    is_root: bool,
    copied: bool,
}

struct ActiveMigration {
    label: String,
    progress: MigrationProgress,
    receiver: mpsc::Receiver<Result<MigrationOutcome>>,
}

#[derive(Default)]
pub(super) struct StoragePanel {
    initialized: bool,
    root_input: String,
    category_inputs: BTreeMap<StorageCategory, String>,
    remove_old: bool,
    sizes: Option<SizeSnapshot>,
    sizes_rx: Option<mpsc::Receiver<SizeSnapshot>>,
    migration: Option<ActiveMigration>,
    restart_needed: Option<PathBuf>,
    message: Option<(bool, String)>,
}

impl StoragePanel {
    pub fn is_migrating(&self) -> bool {
        self.migration.is_some()
    }

    fn sync_inputs(&mut self, data: &Path) {
        let dirs = AppDirs::load(data);
        self.root_input = data.display().to_string();
        for &cat in StorageCategory::ALL {
            self.category_inputs.insert(
                cat,
                dirs.config
                    .get(cat)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            );
        }
    }

    fn request_sizes(&mut self, data: &Path, ctx: &Context) {
        let root = data.to_path_buf();
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        self.sizes_rx = Some(rx);
        std::thread::spawn(move || {
            let dirs = AppDirs::load(&root);
            let root_size = dir_size(&root);
            let root_disk = disk_space(&root);
            let db_bytes = std::fs::metadata(dirs.database())
                .map(|m| m.len())
                .unwrap_or(0);
            let mut categories = BTreeMap::new();
            for &cat in StorageCategory::ALL {
                let path = dirs.category_dir(cat);
                categories.insert(cat, (dir_size(&path), disk_space(&path)));
            }
            let _ = tx.send(SizeSnapshot {
                root_size,
                root_disk,
                db_bytes,
                categories,
            });
            wake.request_repaint();
        });
    }

    fn start_root_migration(
        &mut self,
        manager: &Arc<Manager>,
        data: &Path,
        target: Option<PathBuf>,
        copy_data: bool,
        ctx: &Context,
    ) {
        if self.migration.is_some() {
            return;
        }
        let progress = MigrationProgress::default();
        let prog_clone = progress.clone();
        let active_root = data.to_path_buf();
        let remove_old = self.remove_old;
        let manager = manager.clone();
        let label = match (&target, copy_data) {
            (Some(p), true) => format!("Перенос основного каталога в {}", p.display()),
            (None, true) => "Возврат основного каталога по умолчанию".into(),
            (Some(p), false) => format!("Смена пути данных на {}", p.display()),
            (None, false) => "Сброс пути данных по умолчанию".into(),
        };
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let label_thread = label.clone();
        std::thread::spawn(move || {
            let result = migrate_root(
                &active_root,
                target,
                copy_data,
                remove_old,
                |tmp_db| manager.store.backup_to(tmp_db),
                &prog_clone,
            )
            .map(|new_path| MigrationOutcome {
                label: label_thread,
                new_path,
                is_root: true,
                copied: copy_data,
            });
            let _ = tx.send(result);
            wake.request_repaint();
        });
        self.message = None;
        self.migration = Some(ActiveMigration {
            label,
            progress,
            receiver: rx,
        });
    }

    fn start_category_migration(
        &mut self,
        data: &Path,
        category: StorageCategory,
        target: Option<PathBuf>,
        copy_data: bool,
        sync_bootstrap: bool,
        ctx: &Context,
    ) {
        if self.migration.is_some() {
            return;
        }
        let progress = MigrationProgress::default();
        let prog_clone = progress.clone();
        let active_root = data.to_path_buf();
        let remove_old = self.remove_old;
        let label = if copy_data {
            format!("Перенос «{}»", category.label())
        } else {
            format!("Смена пути «{}»", category.label())
        };
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let label_thread = label.clone();
        std::thread::spawn(move || {
            let result = migrate_category(
                &active_root,
                category,
                target,
                copy_data,
                remove_old,
                sync_bootstrap,
                &prog_clone,
            )
            .map(|new_path| MigrationOutcome {
                label: label_thread,
                new_path,
                is_root: false,
                copied: copy_data,
            });
            let _ = tx.send(result);
            wake.request_repaint();
        });
        self.message = None;
        self.migration = Some(ActiveMigration {
            label,
            progress,
            receiver: rx,
        });
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.sizes_rx {
            match rx.try_recv() {
                Ok(snapshot) => {
                    self.sizes = Some(snapshot);
                    self.sizes_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.sizes_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(120));
                }
            }
        }
        if let Some(job) = &self.migration {
            match job.receiver.try_recv() {
                Ok(Ok(outcome)) => {
                    if outcome.is_root {
                        self.restart_needed = Some(outcome.new_path.clone());
                        self.message = Some((
                            true,
                            format!(
                                "{} завершено: {}. Перезапустите Hutr для применения.",
                                outcome.label,
                                outcome.new_path.display()
                            ),
                        ));
                    } else {
                        let suffix = if outcome.copied {
                            "файлы перенесены"
                        } else {
                            "путь обновлён"
                        };
                        self.message = Some((
                            true,
                            format!(
                                "{}: {} ({suffix}).",
                                outcome.label,
                                outcome.new_path.display()
                            ),
                        ));
                    }
                    self.migration = None;
                    self.initialized = false;
                }
                Ok(Err(err)) => {
                    self.message = Some((false, format!("Ошибка переноса: {err}")));
                    self.migration = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = Some((false, "Операция переноса прервана".into()));
                    self.migration = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        manager: &Arc<Manager>,
        data: &Path,
    ) {
        if !self.initialized {
            self.initialized = true;
            self.sync_inputs(data);
            self.request_sizes(data, ui.ctx());
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let source = detect_data_dir_source(&exe, manager.is_portable());
        let sync_bootstrap = matches!(source, DataDirSource::Default | DataDirSource::CustomConfig);
        let root_locked = matches!(source, DataDirSource::EnvOverride | DataDirSource::Portable);
        let active_sessions = manager.active_session_count();
        let dirs = AppDirs::load(data);

        if let Some(new_root) = self.restart_needed.clone() {
            p.card().inner_margin(16).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        p.green,
                        format!(
                            "Новый основной каталог данных настроен: {}. Перезапустите Hutr.",
                            new_root.display()
                        ),
                    );
                    if action(ui, "Перезапустить Hutr", p).clicked() {
                        if let Ok(current) = std::env::current_exe() {
                            let _ = std::process::Command::new(current).spawn();
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                });
            });
        }

        if let Some(job) = &self.migration {
            let copied = job.progress.copied_bytes.load(Ordering::Relaxed);
            let total = job.progress.total_bytes.load(Ordering::Relaxed);
            let copied_files = job.progress.copied_files.load(Ordering::Relaxed);
            let total_files = job.progress.total_files.load(Ordering::Relaxed);
            let frac = if total > 0 {
                (copied as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            p.card().inner_margin(16).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.strong(&job.label);
                });
                ui.add(
                    ProgressBar::new(frac).text(format!(
                        "{} / {}  ·  {} / {} файлов",
                        format_bytes(copied),
                        format_bytes(total),
                        copied_files,
                        total_files
                    )),
                );
            });
        }

        let busy = self.migration.is_some();

        p.card().inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                heading(ui, "Основной каталог данных", 19.);
                ui.colored_label(p.accent, source.label());
                if let Some(snap) = &self.sizes {
                    ui.colored_label(
                        p.muted,
                        format!(
                            "Занято: {} ({} файлов) · База: {}",
                            format_bytes(snap.root_size.0),
                            snap.root_size.1,
                            format_bytes(snap.db_bytes)
                        ),
                    );
                }
            });
            ui.add(
                Label::new(
                    RichText::new(data.display().to_string())
                        .monospace()
                        .color(p.muted),
                )
                .wrap(),
            );
            if let Some(snap) = &self.sizes {
                if let Some((free, total)) = snap.root_disk {
                    ui.colored_label(
                        p.muted,
                        format!(
                            "Свободно на текущем диске: {} из {}",
                            format_bytes(free),
                            format_bytes(total)
                        ),
                    );
                }
            }

            if root_locked {
                ui.colored_label(
                    p.muted,
                    if source == DataDirSource::EnvOverride {
                        "Основной путь задан переменной окружения HUTR_DATA_DIR и недоступен для изменения из интерфейса. Отдельные категории ниже можно переназначить."
                    } else {
                        "Приложение работает в Portable-режиме (рядом с hutr.portable). Основной путь фиксирован на папку Data, но категории ниже можно переназначить."
                    },
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.neon_button("Открыть папку").clicked() {
                        if let Err(err) = open_in_file_manager(data) {
                            self.message = Some((false, err.to_string()));
                        }
                    }
                    if ui.neon_button("Обновить размеры").clicked() {
                        self.request_sizes(data, ui.ctx());
                    }
                });
            } else {
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!busy, GlowButton::new("Обзор…")).clicked() {
                            if let Some(picked) = file_dialog::pick_folder_in(
                                "Выберите каталог данных Hutr",
                                Some(data),
                            ) {
                                self.root_input = picked.display().to_string();
                            }
                        }
                        ui.add(controls::Field::new(
                            TextEdit::singleline(&mut self.root_input)
                                .desired_width(ui.available_width())
                                .hint_text(theme::hint(p, r"Например: S:\Hutr")),
                        ));
                    });
                });
                let trimmed = self.root_input.trim().trim_matches('"');
                let target_path = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
                if let Some(tp) = &target_path {
                    if tp.is_absolute() {
                        if let Some((free, total)) = disk_space(tp) {
                            ui.colored_label(
                                p.muted,
                                format!(
                                    "На диске назначения свободно: {} из {}",
                                    format_bytes(free),
                                    format_bytes(total)
                                ),
                            );
                        }
                    }
                }
                controls::check(
                    ui,
                    &mut self.remove_old,
                    "Удалить старые файлы после проверки переноса",
                );
                if active_sessions > 0 {
                    ui.colored_label(
                        p.red,
                        format!(
                            "Остановите все запущенные профили ({active_sessions}) перед переносом данных."
                        ),
                    );
                }
                let unchanged = target_path.as_deref() == Some(data);
                let valid_abs = target_path.as_ref().is_some_and(|tp| tp.is_absolute());
                let is_custom = source == DataDirSource::CustomConfig;
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled_ui(!busy && active_sessions == 0 && valid_abs && !unchanged, |ui| {
                            action(ui, "Перенести и применить", p)
                        })
                        .inner
                        .clicked()
                    {
                        if let Some(tp) = target_path.clone() {
                            self.start_root_migration(manager, data, Some(tp), true, ui.ctx());
                        }
                    }
                    if ui
                        .add_enabled(
                            !busy && active_sessions == 0 && valid_abs && !unchanged,
                            GlowButton::new("Только сменить путь"),
                        )
                        .clicked()
                    {
                        if let Some(tp) = target_path {
                            self.start_root_migration(manager, data, Some(tp), false, ui.ctx());
                        }
                    }
                    if is_custom
                        && ui
                            .add_enabled(
                                !busy && active_sessions == 0,
                                GlowButton::new("Сбросить по умолчанию"),
                            )
                            .clicked()
                    {
                        self.start_root_migration(manager, data, None, true, ui.ctx());
                    }
                    if ui.neon_button("Открыть папку").clicked() {
                        if let Err(err) = open_in_file_manager(data) {
                            self.message = Some((false, err.to_string()));
                        }
                    }
                    if ui.neon_button("Обновить размеры").clicked() {
                        self.request_sizes(data, ui.ctx());
                    }
                });
            }
        });

        p.card().inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            heading(ui, "Выборочное хранение данных", 19.);
            ui.colored_label(
                p.muted,
                "Категории без собственного пути хранятся внутри основного каталога данных. Можно перенести только нужные папки на другой диск (например, профили или медиа на S:\\).",
            );
            for &cat in StorageCategory::ALL {
                ui.separator();
                let current_path = dirs.category_dir(cat);
                let is_custom = dirs.config.get(cat).is_some();
                let size_text = self
                    .sizes
                    .as_ref()
                    .and_then(|s| s.categories.get(&cat))
                    .map(|((b, f), _)| format!("{} ({} файлов)", format_bytes(*b), f))
                    .unwrap_or_else(|| "…".into());
                ui.push_id(cat.subdir(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(cat.label());
                        ui.colored_label(
                            if is_custom { p.accent } else { p.muted },
                            if is_custom {
                                "Свой путь"
                            } else {
                                "В каталоге данных"
                            },
                        );
                        ui.colored_label(p.muted, size_text);
                        if ui.neon_button("Открыть").clicked() {
                            if let Err(err) = open_in_file_manager(&current_path) {
                                self.message = Some((false, err.to_string()));
                            }
                        }
                    });
                    ui.add(
                        Label::new(
                            RichText::new(current_path.display().to_string())
                                .monospace()
                                .size(11.5)
                                .color(p.muted),
                        )
                        .wrap(),
                    );
                    let input = self.category_inputs.entry(cat).or_default();
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(!busy, GlowButton::new("Обзор…")).clicked() {
                                if let Some(picked) =
                                    file_dialog::pick_folder_in(cat.label(), Some(&current_path))
                                {
                                    *input = picked.display().to_string();
                                }
                            }
                            ui.add(controls::Field::new(
                                TextEdit::singleline(input)
                                    .desired_width(ui.available_width())
                                    .hint_text(theme::hint(
                                        p,
                                        &data.join(cat.subdir()).display().to_string(),
                                    )),
                            ));
                        });
                    });
                    let trimmed = input.trim().trim_matches('"');
                    let candidate = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
                    let blocked_by_sessions =
                        cat.requires_stopped_profiles() && active_sessions > 0;
                    if blocked_by_sessions {
                        ui.colored_label(
                            p.red,
                            "Остановите запущенные профили для переноса этой категории.",
                        );
                    }
                    let valid_target = candidate
                        .as_ref()
                        .is_some_and(|tp| tp.is_absolute() && tp != &current_path);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                !busy && !blocked_by_sessions && valid_target,
                                GlowButton::new("Перенести"),
                            )
                            .clicked()
                        {
                            if let Some(tp) = candidate.clone() {
                                self.start_category_migration(
                                    data,
                                    cat,
                                    Some(tp),
                                    true,
                                    sync_bootstrap,
                                    ui.ctx(),
                                );
                            }
                        }
                        if ui
                            .add_enabled(
                                !busy && !blocked_by_sessions && valid_target,
                                GlowButton::new("Сменить путь"),
                            )
                            .clicked()
                        {
                            if let Some(tp) = candidate {
                                self.start_category_migration(
                                    data,
                                    cat,
                                    Some(tp),
                                    false,
                                    sync_bootstrap,
                                    ui.ctx(),
                                );
                            }
                        }
                        if is_custom
                            && ui
                                .add_enabled(
                                    !busy && !blocked_by_sessions,
                                    GlowButton::new("Сбросить"),
                                )
                                .clicked()
                        {
                            self.start_category_migration(
                                data,
                                cat,
                                None,
                                true,
                                sync_bootstrap,
                                ui.ctx(),
                            );
                        }
                    });
                });
            }
        });

        if let Some((ok, msg)) = &self.message {
            ui.colored_label(if *ok { p.green } else { p.red }, msg);
        }
    }
}
