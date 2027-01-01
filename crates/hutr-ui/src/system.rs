use super::*;
use hutr_core::workspace::{self, Options};
use hutr_launcher::engines;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct SystemPanel {
    pub(super) vm: vm::Panel,
    sharing: Vec<hutr_mcp::Share>,
    choices: Vec<hutr_mcp::Tab>,
    loading: Option<(Uuid, mpsc::Receiver<Result<Vec<hutr_mcp::Tab>>>)>,
    selection: Option<(Uuid, Options)>,
    packages: Option<Vec<(Uuid, String)>>,
    source: String,
    progress: Arc<AtomicU64>,
    installing: Option<mpsc::Receiver<Result<Uuid>>>,
    clean_auth: Option<mpsc::Receiver<Result<String>>>,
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
            if ui.neon_button("Обзор").clicked() {
                if let Some(path) = super::file_dialog::pick_file("Chromium archive", "Archive", &["zip", "xz"]) {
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
                if !next.mcp {
                    self.sharing.retain(|s| s.profile != id);
                    self.loading = None;
                    self.choices.clear();
                }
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
        app: &Arc<Manager>,
        config: &Value,
        data: &Path,
        tab: usize,
        rt: &tokio::runtime::Handle,
    ) {
        let profiles = views::entries(&config["profiles"])
            .into_iter()
            .filter(|(_, r)| tab == 6 || r["settings"]["runtime"] != "isolated")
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
        controls::caption(ui, if tab == 6 { "Профиль для MCP" } else { "Локальный профиль" });
        controls::select("tools-profile")
            .width(ui.available_width())
            .selected_text(
                selected
                    .map(label)
                    .unwrap_or_else(|| if tab == 6 { "Создайте профиль".into() } else { "Создайте локальный профиль".into() }),
            )
            .show_ui(ui, |ui| {
                for (id, _) in &profiles {
                    controls::option(ui, &mut selected, Some(*id), label(*id));
                }
            });
        let Some(id) = selected else { return };
        if self.selection.as_ref().map(|(key, _)| *key) != Some(id) {
            self.choices.clear();
            self.loading = None;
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
                let system_chrome = hutr_launcher::engine::find_system_chrome();
                let name = |(id, version): &(Uuid, String)| {
                    format!("Chromium {version}   ·   {}", &id.to_string()[..8])
                };
                let default = "Стандартный движок Hutr";
                let system_label = "Системный Google Chrome";
                let title = if let Some(key) = next.managed {
                    list.iter()
                        .find(|(k, _)| *k == key)
                        .map(name)
                        .unwrap_or_else(|| "Копия недоступна".into())
                } else if next.system_chrome {
                    system_label.into()
                } else {
                    default.into()
                };
                controls::caption(ui, "Движок при следующем запуске");
                controls::select("tools-engine")
                    .width(ui.available_width())
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        let mut choice = (next.managed, next.system_chrome);
                        controls::option(ui, &mut choice, (None, false), default);
                        controls::option(ui, &mut choice, (None, true), system_label);
                        for pair in list {
                            controls::option(ui, &mut choice, (Some(pair.0), false), name(pair));
                        }
                        next.managed = choice.0;
                        next.system_chrome = choice.1;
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
                } else if next.system_chrome {
                    match &system_chrome {
                        Some(path) => {
                            ui.add(
                                Label::new(
                                    RichText::new(path.display().to_string()).color(p.muted),
                                )
                                .wrap(),
                            );
                        }
                        None => {
                            ui.colored_label(
                                p.red,
                                "Google Chrome не найден. Установите Google Chrome или выберите стандартный движок Hutr.",
                            );
                        }
                    }
                } else {
                    ui.colored_label(
                        p.muted,
                        "Используется комплект приложения или путь HUTR_CHROMIUM.",
                    );
                }
                ui.separator();
                let launching_clean = self.clean_auth.is_some();
                if ui
                    .add_enabled(
                        !launching_clean,
                        controls::GlowButton::new("Чистый запуск без CDP (вход в Google)"),
                    )
                    .clicked()
                {
                    let manager = app.clone();
                    let (tx, rx) = mpsc::channel();
                    self.clean_auth = Some(rx);
                    self.message = None;
                    rt.spawn(async move {
                        let result = manager
                            .start_clean_auth(id, None)
                            .await
                            .map(|val| {
                                val["binary"]
                                    .as_str()
                                    .unwrap_or("браузер")
                                    .to_owned()
                            });
                        let _ = tx.send(result);
                    });
                }
                ui.colored_label(
                    p.muted,
                    "Открывает профиль без отладки CDP, расширений и скриптов (через системный Google Chrome, если он установлен). Войдите в аккаунт, закройте окно и затем запускайте профиль как обычно.",
                );
            }
            _ => {
                controls::check(ui, &mut next.mcp, "Показывать этот профиль клиентам MCP");
                ui.colored_label(p.muted,"Клиент увидит имя, ID и время запуска. Управление вкладкой включается отдельно.");
            }
        }
        if next != old {
            self.changed(app, id, old, next);
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        let active = self.sharing.len();
        self.sharing.retain(|s| !s.finished());
        if self.sharing.len() != active {
            self.message = Some((true, "Совместный доступ завершён".into()));
        }
        if let Some((id,rx))=&self.loading {
            let result=rx.try_recv();
            if matches!(result,Err(mpsc::TryRecvError::Empty)) {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                if self.selection.as_ref().is_some_and(|(key,opt)|key==id && opt.mcp) {
                    match result {
                        Ok(Ok(tabs)) if !tabs.is_empty()=>self.choices=tabs,
                        Ok(Err(err))=>self.message=Some((false,err.to_string())),
                        _=>self.message=Some((false,"Откройте веб-страницу в выбранном профиле.".into())),
                    }
                }
                self.loading=None;
            }
        }
        if let Some(rx) = &self.clean_auth {
            let mut done = true;
            match rx.try_recv() {
                Ok(Ok(binary)) => {
                    self.message = Some((
                        true,
                        format!("Открыт чистый браузер без CDP ({binary}). После входа закройте окно."),
                    ));
                }
                Ok(Err(e)) => self.message = Some((false, e.to_string())),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = Some((false, "Чистый запуск прерван".into()))
                }
                Err(mpsc::TryRecvError::Empty) => {
                    done = false;
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
            if done {
                self.clean_auth = None;
            }
        }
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

    pub fn sharing_bar(&mut self, ctx:&Context,p:Palette) {
        let Some(share)=self.sharing.first() else {return};
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let left=1800u64.saturating_sub(share.started.elapsed().as_secs());
        let mut stop=false;
        TopBottomPanel::top("shared-tab-bar").show(ctx,|ui|{
            ui.horizontal(|ui|{
                stop=ui.neon_button("Остановить всех").clicked();
                ui.colored_label(p.accent,format!("MCP · вкладок {} · до первого отключения {:02}:{:02}",self.sharing.len(),left/60,left%60));
                let origins = self.sharing.iter().map(|s| s.tab.origin.as_str()).collect::<Vec<_>>().join("   ·   ");
                ui.add(Label::new(origins).truncate());
            });
        });
        if stop {self.sharing.clear(); self.message=Some((true,"Управление возвращено вам".into()));}
    }

    fn sharing_controls(&mut self,ui:&mut Ui,p:Palette,app:&Arc<Manager>,rt:&tokio::runtime::Handle,data:&Path,config:&Value){
        if !self.sharing.is_empty() {
            heading(ui,"Рабочие вкладки MCP",17.);
            ui.label("Главному агенту доступны все разрешённые вкладки. Для отдельного агента скопируйте доступ из строки нужной вкладки. Ключи временные, передавайте их только доверенным клиентам.");
            let mut stop=None;
            for share in &self.sharing {
                ui.separator();
                ui.push_id(share.id, |ui| {
                    let left=1800u64.saturating_sub(share.started.elapsed().as_secs());
                    ui.horizontal_wrapped(|ui|{
                        ui.strong(views::name(&config["profiles"][share.profile.to_string()]));
                        ui.colored_label(p.accent,share.server_name());
                        ui.label(format!("{:02}:{:02}",left/60,left%60));
                        if ui.neon_button("Скопировать доступ").clicked() {
                            match share.config(data) {
                                Ok(value)=>{ui.ctx().copy_text(value); self.message=Some((true,format!("Скопировано · {}",share.server_name())));}
                                Err(e)=>self.message=Some((false,e.to_string())),
                            }
                        }
                        if ui.neon_button("Отключить").clicked(){stop=Some(share.id);}
                    });
                    ui.colored_label(p.muted,format!("{}  ·  {}",share.tab.origin,share.tab.title));
                });
            }
            if let Some(id)=stop {self.sharing.retain(|s|s.id!=id);}
            if !self.sharing.is_empty() && action(ui,"Скопировать для главного агента",p).clicked(){
                match hutr_mcp::Share::coordinator(data,&self.sharing){
                    Ok(value)=>{ui.ctx().copy_text(value);self.message=Some((true,"Скопированы все активные разрешения".into()));}
                    Err(e)=>self.message=Some((false,e.to_string())),
                }
            }
        }
        let Some((profile,options))=&self.selection else{return};
        if !options.mcp {return}
        let id=*profile;
        ui.separator();
        heading(ui,"Добавить рабочую вкладку",17.);
        ui.label("Агенты могут переключаться на разрешённые вкладки, видеть содержимое и снимки, вводить текст и нажимать кнопки без подтверждения каждого действия. Доступ действует до 30 минут.");
        if self.loading.is_some() {
            ui.spinner();
        } else if ui.neon_button("Показать открытые вкладки").clicked(){
            self.choices.clear();
            self.message=None;
            let (tx,rx)=mpsc::channel();
            self.loading=Some((id,rx));
            let manager=app.clone();
            let ctx=ui.ctx().clone();
            rt.spawn(async move{let _=tx.send(manager.shared_tabs(id).await);ctx.request_repaint();});
        }
        let mut choice=None;
        for tab in &self.choices {
            ui.separator();
            ui.push_id(&tab.target, |ui| ui.horizontal_wrapped(|ui|{
                if self.sharing.iter().any(|s|s.matches(tab)){
                    ui.colored_label(p.green,"Уже подключена");
                }else if action(ui,"Разрешить доступ",p).clicked(){choice=Some(tab.clone());}
                ui.strong(&tab.origin);
                ui.label(&tab.title);
            }));
        }
        if let Some(tab)=choice {
            match hutr_mcp::Share::start(app.clone(),id,tab,rt){
                Ok(share)=>{self.sharing.push(share);self.message=Some((true,"Скопируйте доступ и переподключите MCP-клиент.".into()));}
                Err(e)=>self.message=Some((false,e.to_string())),
            }
        }
    }

    pub fn show_profile_files(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        app: &Arc<Manager>,
        config: &Value,
        data: &Path,
        rt: &tokio::runtime::Handle,
    ) {
        p.card().inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            heading(ui, "Файлы профиля", 19.);
            self.profile(ui, p, app, config, data, 4, rt);
        });
        if let Some((ok, msg)) = &self.message {
            ui.colored_label(if *ok { p.green } else { p.red }, msg);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        app: &Arc<Manager>,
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
                self.profile(ui,p,app,config,data,tab,rt);
            });
            if tab==5{
                p.card().inner_margin(18).show(ui,|ui|{ui.set_width(ui.available_width());self.packages(ui,p,data,rt);});
            }
            if tab==6{
                p.card().inner_margin(18).show(ui,|ui|{
                    ui.set_width(ui.available_width());
                    self.sharing_controls(ui,p,app,rt,data,config);
                    ui.separator();
                    if !self.sharing.is_empty() {
                        ui.colored_label(p.muted,"Главный агент распределяет задачи между вкладками. В одной вкладке команды идут по очереди. Закрытие вкладки или смена сайта завершает доступ.");
                        return;
                    }
                    let config = hutr_mcp::config(data);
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
                    ui.colored_label(p.muted, "Для разрешённых и созданных агентом профилей доступны запуск, вкладки, куки, прокси, курсор и действия browser_* напрямую. Для строгой выдачи одной пользовательской вкладки используйте «Показать открытые вкладки».");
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
