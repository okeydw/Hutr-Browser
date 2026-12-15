use super::*;
use crate::{
    engines,
    workspace::{self, Options},
};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct SystemPanel {
    selection: Option<(Uuid, Options)>,
    packages: Option<Vec<(Uuid, String)>>,
    source: String,
    progress: Arc<AtomicU64>,
    installing: Option<mpsc::Receiver<Result<Uuid>>>,
    message: Option<(bool, String)>,
}

impl SystemPanel {
    fn install(&mut self, rt: &tokio::runtime::Handle, data: &Path, source: Option<PathBuf>) {
        let data = data.to_owned();
        self.message = None;
        let (tx, rx) = mpsc::channel();
        self.installing = Some(rx);
        self.progress.store(0, Ordering::Relaxed);
        let progress = self.progress.clone();
        rt.spawn(async move {
            let result = engines::install(data, source, progress).await;
            let _ = tx.send(result);
        });
    }

    fn packages(&mut self, ui: &mut Ui, p: Palette, data: &Path, rt: &tokio::runtime::Handle) {
        let package = match engines::package() {
            Ok(value) => value,
            Err(e) => {
                ui.colored_label(p.red, e.to_string());
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            heading(ui, "Установка Chromium", 18.);
            ui.colored_label(
                p.accent,
                format!(
                    "{}   ·   {:.0} МБ",
                    package.version,
                    package.size as f64 / 1e6
                ),
            );
        });
        ui.colored_label(p.muted,"Hutr проверит размер и SHA-256 архива. Новая копия появится в списке движков. Уже открытые окна продолжат работу.");
        if self.installing.is_some() {
            let bytes = self.progress.load(Ordering::Relaxed);
            let label = if bytes > package.size {
                "Распаковка".to_owned()
            } else if bytes == package.size {
                "Проверка SHA-256".to_owned()
            } else {
                format!(
                    "{:.1} из {:.1} МБ",
                    bytes as f64 / 1e6,
                    package.size as f64 / 1e6
                )
            };
            ui.add(ProgressBar::new((bytes as f32 / package.size as f32).min(1.)).text(label));
            return;
        }
        let hint = if cfg!(windows) {
            "Локальный ZIP Chromium"
        } else {
            "Локальный архив Chromium .tar.xz"
        };
        ui.horizontal(|ui| {
            #[cfg(windows)]
            if ui.neon_button("Обзор").clicked() {
                if let Some(path) = background::choose("Chromium ZIP\0*.zip") {
                    self.source = path.to_string_lossy().into_owned();
                }
            }
            ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.source)
                    .desired_width(f32::INFINITY)
                    .hint_text(theme::hint(p, hint)),
            ));
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.source.trim().is_empty(),
                    GlowButton::new("Установить из файла"),
                )
                .clicked()
            {
                self.install(
                    rt,
                    data,
                    Some(PathBuf::from(self.source.trim().trim_matches('"'))),
                );
            }
            if action(ui, "Скачать с GitHub", p).clicked() {
                self.install(rt, data, None);
            }
            if ui.neon_button("Обновить список").clicked() {
                self.packages = None;
            }
        });
    }

    fn changed(&mut self, manager: &Manager, id: Uuid, old: Options, next: Options) {
        match manager.store.set_workspace(id, &old, &next) {
            Ok(()) => {
                self.selection = Some((id, next));
                self.message = Some((true, "Настройки профиля сохранены".into()));
            }
            Err(e) => {
                self.selection = None;
                self.message = Some((false, e.to_string()));
            }
        }
    }

    fn profile(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        app: &Manager,
        config: &Value,
        data: &Path,
        tab: usize,
    ) {
        let profiles = views::entries(&config["profiles"])
            .into_iter()
            .filter(|(_, r)| r["settings"]["runtime"] != "isolated")
            .collect::<Vec<_>>();
        let mut selected = self
            .selection
            .as_ref()
            .map(|(key, _)| *key)
            .filter(|key| profiles.iter().any(|(id, _)| id == key))
            .or_else(|| profiles.first().map(|(id, _)| *id));
        let label = |id: Uuid| {
            format!(
                "{}   ·   {}",
                views::name(&config["profiles"][id.to_string()]),
                &id.to_string()[..8]
            )
        };
        controls::caption(ui, "Локальный профиль");
        controls::select("tools-profile")
            .width(ui.available_width())
            .selected_text(
                selected
                    .map(label)
                    .unwrap_or_else(|| "Создайте локальный профиль".into()),
            )
            .show_ui(ui, |ui| {
                for (id, _) in &profiles {
                    controls::option(ui, &mut selected, Some(*id), label(*id));
                }
            });
        let Some(id) = selected else { return };
        if self.selection.as_ref().map(|(key, _)| *key) != Some(id) {
            self.selection = match app.store.workspace(id) {
                Ok(options) => Some((id, options)),
                Err(e) => {
                    ui.colored_label(p.red, e.to_string());
                    return;
                }
            };
            self.message = None;
        }
        let old = self.selection.as_ref().unwrap().1.clone();
        let mut next = old.clone();
        match tab {
            4 => {
                let root = workspace::root(data, id);
                let mut own = !next.shared_folders;
                controls::check(
                    ui,
                    &mut own,
                    "Отдельные папки загрузок, настроек и временных файлов",
                );
                next.shared_folders = !own;
                ui.colored_label(p.muted,"Действует со следующего запуска. Скачанные файлы остаются на месте. Для ограничения доступа к файловой системе используйте изолированный режим.");
                ui.separator();
                ui.label("Папка загрузок Hutr");
                ui.add(
                    Label::new(
                        RichText::new(root.join("Downloads").display().to_string())
                            .monospace()
                            .color(p.muted),
                    )
                    .wrap(),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.neon_button("Открыть папку").clicked() {
                        if let Err(e) = workspace::open_downloads(&root) {
                            self.message = Some((false, e.to_string()));
                        }
                    }
                    if ui.neon_button("Скопировать путь").clicked() {
                        ui.ctx()
                            .copy_text(root.join("Downloads").display().to_string());
                    }
                });
            }
            5 => {
                if self.packages.is_none() {
                    match engines::installed(data) {
                        Ok(rows) => self.packages = Some(rows),
                        Err(e) => {
                            ui.colored_label(p.red, e.to_string());
                            return;
                        }
                    }
                }
                let list = self.packages.as_ref().unwrap();
                let name = |(id, version): &(Uuid, String)| {
                    format!("Chromium {version}   ·   {}", &id.to_string()[..8])
                };
                let default = "Стандартный движок Hutr";
                let title = next
                    .managed
                    .map(|key| {
                        list.iter()
                            .find(|(k, _)| *k == key)
                            .map(name)
                            .unwrap_or_else(|| "Копия недоступна".into())
                    })
                    .unwrap_or_else(|| default.into());
                controls::caption(ui, "Движок при следующем запуске");
                controls::select("tools-engine")
                    .width(ui.available_width())
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        controls::option(ui, &mut next.managed, None, default);
                        for pair in list {
                            controls::option(ui, &mut next.managed, Some(pair.0), name(pair));
                        }
                    });
                if let Some(key) = next.managed {
                    match engines::binary(data, key) {
                        Ok(path) => {
                            ui.add(
                                Label::new(
                                    RichText::new(path.display().to_string()).color(p.muted),
                                )
                                .wrap(),
                            );
                        }
                        Err(e) => {
                            ui.colored_label(p.red, e.to_string());
                            return;
                        }
                    }
                } else {
                    ui.colored_label(
                        p.muted,
                        "Используется комплект приложения или путь HUTR_CHROMIUM.",
                    );
                }
            }
            _ => {
                controls::check(ui, &mut next.mcp, "Показывать этот профиль клиентам MCP");
                ui.colored_label(p.muted,"Клиент увидит имя, ID и время последнего запуска. Архив скрыт. Изменения действуют сразу.");
            }
        }
        if next != old {
            self.changed(app, id, old, next);
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.installing {
            match rx.try_recv() {
                Ok(Ok(key)) => {
                    self.packages = None;
                    self.message = Some((
                        true,
                        format!(
                            "Установлено · {}. Выберите копию в списке движков.",
                            &key.to_string()[..8]
                        ),
                    ));
                }
                Ok(Err(e)) => self.message = Some((false, format!("Ошибка установки. {e}"))),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = Some((false, "Установка прервана".into()))
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
            }
            self.installing = None;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        app: &Manager,
        config: &Value,
        data: &Path,
        tab: usize,
        rt: &tokio::runtime::Handle,
    ) {
        ScrollArea::vertical().id_salt(("tools",tab)).show(ui,|ui|{
            ui.set_max_width((ui.available_width()-12.).min(940.));
            ui.spacing_mut().item_spacing.y=10.;
            p.card().inner_margin(18).show(ui,|ui|{
                ui.set_width(ui.available_width());
                heading(ui,match tab{4=>"Файлы профиля",5=>"Выбор Chromium",_=>"Разрешения MCP"},19.);
                self.profile(ui,p,app,config,data,tab);
            });
            if tab==5{
                p.card().inner_margin(18).show(ui,|ui|{ui.set_width(ui.available_width());self.packages(ui,p,data,rt);});
            }
            if tab==6{
                p.card().inner_margin(18).show(ui,|ui|{
                    ui.set_width(ui.available_width());
                    let config = crate::mcp::config(data);
                    ui.horizontal_wrapped(|ui| {
                        heading(ui, "Подключение к ИИ через MCP", 18.);
                        if let Ok(value) = &config {
                            if action(ui, "Скопировать конфигурацию", p).clicked() {
                                ui.ctx().copy_text(value.clone());
                                self.message = Some((true, "JSON скопирован".into()));
                            }
                        }
                    });
                    ui.label("1. В клиенте с поддержкой MCP выберите модель и укажите ключ провайдера, если он нужен.");
                    ui.label("2. Скопируйте конфигурацию и добавьте сервер hutr в настройки MCP клиента (stdio).");
                    ui.label("3. Проверьте подключение в клиенте. Попросите показать версию Hutr или список разрешённых профилей.");
                    ui.colored_label(p.muted, "Доступны только runtime_status и list_profiles. Клиент запускает Hutr в фоне, без открытия браузера.");
                    match config {
                        Ok(config) => {
                            ui.collapsing("Посмотреть JSON", |ui| {
                                ui.add(Label::new(RichText::new(&config).monospace()).wrap());
                            });
                        }
                        Err(error) => {
                            ui.colored_label(p.red, format!("Не удалось создать конфигурацию MCP. {error}"));
                        }
                    }
                });
            }
            if let Some((ok,msg))=&self.message{ui.colored_label(if *ok{p.green}else{p.red},msg);}
        });
    }
}
