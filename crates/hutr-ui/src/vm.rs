use super::*;
use hutr_launcher::isolation::vm_packages as packages;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::oneshot;

#[cfg(windows)]
fn choose_folder(_hint: &str) -> Option<PathBuf> {
    use windows::Win32::{
        System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
        UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_PICKFOLDERS, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, SIGDN_FILESYSPATH},
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let selected = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR).ok()?;
            dialog.Show(None).ok()?;
            let path=dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let value=path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast()));
            value.map(PathBuf::from)
        })();
        CoUninitialize();
        selected
    }
}

#[cfg(not(windows))]
fn choose_folder(hint: &str) -> Option<PathBuf> {
    super::file_dialog::pick_folder(hint)
}

#[derive(Default)]
pub(super) struct Panel {
    directory: Option<String>,
    local: String,
    progress: Arc<AtomicU64>,
    installing: Option<mpsc::Receiver<Result<PathBuf>>>,
    online: bool,
    memory: Option<u32>,
    cores: Option<u32>,
    stop: Option<oneshot::Sender<()>>,
    status: Option<mpsc::Receiver<Result<bool>>>,
    message: Option<(bool, String)>,
}

impl Panel {
    fn install(&mut self, runtime: &tokio::runtime::Handle, base: PathBuf, local: Option<PathBuf>) {
        let (tx,rx)=mpsc::channel();
        self.installing=Some(rx);
        self.message=None;
        self.progress.store(0,Ordering::Relaxed);
        let progress=self.progress.clone();
        runtime.spawn(async move {
            let _=tx.send(packages::install(base,local,progress).await);
        });
    }

    fn folder(ui:&mut Ui,p:Palette,path:&mut String,hint:&str) {
        ui.horizontal(|ui|{
            if ui.neon_button("Обзор").clicked() {
                if let Some(selected)=choose_folder(hint){*path=selected.to_string_lossy().into_owned();}
            }
            ui.add(controls::Field::new(TextEdit::singleline(path).desired_width(f32::INFINITY).hint_text(theme::hint(p,hint))));
        });
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, runtime: &tokio::runtime::Handle, data:&Path, saved:&mut Option<PathBuf>) {
        if let Some(rx)=&self.installing {
            match rx.try_recv(){
                Err(mpsc::TryRecvError::Empty)=>(),
                result=>{
                    self.installing=None;
                    self.message=Some(match result {
                        Ok(Ok(path))=>(true,format!("Модуль проверен и установлен в {}",path.display())),
                        Ok(Err(err))=>(false,format!("{err:#}")),
                        _=>(false,"Установка прервана".into()),
                    });
                }
            }
        }
        if let Some(status) = &self.status {
            match status.try_recv() {
                Ok(Ok(true)) => self.message = Some((true, "Гостевой Chromium запущен".into())),
                Err(mpsc::TryRecvError::Empty) => (),
                result => {
                    self.stop = None;
                    self.status = None;
                    self.online = false;
                    self.message = Some(match result {
                        Ok(Ok(false)) => (true, "Виртуальная машина остановлена".into()),
                        Ok(Err(err)) => (false, format!("{err:#}")),
                        _ => (false, "Запуск прерван".into()),
                    });
                }
            }
        }
        let busy = self.status.is_some() || self.installing.is_some();
        let default=data.join("modules");
        let base=saved.clone().unwrap_or_else(||default.clone());
        let installed=packages::location(&base).is_dir();
        if busy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(300));
        }
        ScrollArea::vertical().show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(860.));
            let mut dirty=false;
            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui|{
                    heading(ui,"Модуль виртуальной машины",20.);
                    ui.colored_label(p.accent,format!("{} · {:.0} МиБ",packages::version(),packages::size() as f64/1048576.));
                });
                ui.colored_label(
                    p.muted,
                    if cfg!(windows) {
                        "GitHub Releases · Образ Debian с Chromium и QEMU для Windows x64"
                    } else if cfg!(target_os = "macos") {
                        "GitHub Releases · Образ Debian с Chromium. Для запуска нужен QEMU (brew install qemu) с Cocoa и HVF / TCG."
                    } else {
                        "GitHub Releases · Образ Debian с Chromium. Для запуска нужен системный QEMU с SDL и KVM."
                    },
                );
                ui.add_enabled_ui(!busy,|ui|{
                    controls::caption(ui,"Каталог установки");
                    let draft=self.directory.get_or_insert_with(||base.to_string_lossy().into_owned());
                    Self::folder(ui,p,draft,"Абсолютный путь к папке модулей");
                    let next=PathBuf::from(draft.trim().trim_matches('"'));
                    dirty=next!=base;
                    ui.horizontal_wrapped(|ui|{
                        if ui.add_enabled(dirty,GlowButton::new("Сохранить путь")).clicked() {
                            match packages::validate(&next) {
                                Ok(())=>{*saved=(next!=default).then_some(next); self.message=None;}
                                Err(e)=>self.message=Some((false,e.to_string())),
                            }
                        }
                        if ui.neon_link("По умолчанию").clicked(){*saved=None; *draft=default.to_string_lossy().into_owned();self.message=None;}
                        ui.colored_label(p.muted,if dirty {"Сохраните путь перед установкой"} else if installed {"Модуль найден"} else {"Модуль не установлен"});
                    });
                    if !installed || dirty {
                        ui.colored_label(p.muted,"Новый путь не переносит файлы. Скачайте пакеты или выберите папку с ZIP. Перед запуском проверяется SHA-256.");
                        Self::folder(ui,p,&mut self.local,"Папка с локальными ZIP-пакетами");
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(!dirty, GlowButton::new("Установить VM")).clicked(){
                                self.install(runtime,base.clone(),None);
                            }
                            if ui.add_enabled(!dirty && !self.local.trim().is_empty(),GlowButton::new("Установить из папки")).clicked(){
                                self.install(runtime,base.clone(),Some(PathBuf::from(self.local.trim().trim_matches('"'))));
                            }
                        });
                    }
                });
                if self.installing.is_some(){
                    let bytes=self.progress.load(Ordering::Relaxed);
                    let label=if bytes>=packages::size() {"Проверка файлов…".to_string()} else {format!("Установка · {:.1} из {:.1} МиБ",bytes as f64/1048576.,packages::size() as f64/1048576.)};
                    ui.add(ProgressBar::new(bytes as f32/packages::size() as f32).text(label));
                }
                if let Some((ok,msg))=&self.message {ui.colored_label(if *ok {p.accent} else {p.red},msg);}
            });
            ui.add_space(10.);
            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui,"Одноразовый Chromium",20.);
                ui.label(if cfg!(windows) {
                    "QEMU · WHPX · Debian x86-64"
                } else if cfg!(target_os = "macos") {
                    if cfg!(target_arch = "aarch64") {
                        "QEMU · HVF / Multi-TCG · Cocoa · Apple Silicon"
                    } else {
                        "QEMU · HVF · Cocoa · Intel Mac"
                    }
                } else {
                    "QEMU · KVM · Debian"
                });
                ui.label("Чистая система в отдельном окне. Нет общих дисков, буфера обмена, паролей, MCP и данных профилей. Закрытие машины удалит все её файлы.");
                ui.separator();
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Память");
                        for gb in [4,6,8] {
                            controls::segment(ui,self.memory.get_or_insert(4096),gb*1024,&format!("{gb} ГБ"));
                        }
                        ui.label("Ядра");
                        for n in [2,4] {
                            controls::segment(ui,self.cores.get_or_insert(2),n,&n.to_string());
                        }
                    });
                    controls::check(ui,&mut self.online,"Разрешить сеть на этот запуск");
                    if self.online {
                        ui.colored_label(p.red,"Сеть через NAT может открыть доступ к сервисам компьютера и локальной сети. Прокси профиля не используется.");
                    }
                });
                ui.separator();
                if self.stop.is_some() {
                    if ui.neon_button("Выключить и удалить данные гостя").clicked() {
                        if let Some(stop) = self.stop.take() { let _ = stop.send(()); }
                    }
                } else if ui.add_enabled(!busy && !dirty && installed,GlowButton::new("Запустить в виртуальной машине")).clicked() {
                    let (tx,rx)=mpsc::channel();
                    let (stop,signal)=oneshot::channel();
                    self.stop=Some(stop);
                    self.status=Some(rx);
                    self.message=Some((true,"Подготовка системы и запуск Chromium…".into()));
                    let online=self.online;
                    let cores=self.cores.unwrap_or(2);
                    let memory=self.memory.unwrap_or(4096);
                    runtime.spawn(async move {
                        let done = hutr_launcher::isolation::vm::run(base,online,memory,cores,signal,||{let _=tx.send(Ok(true));}).await;
                        let _=tx.send(done.map(|_|false));
                    });
                }
            });
            ui.colored_label(p.muted,"Изолированный профиль в редакторе использует контейнер с общим ядром среды и сохраняет данные. Здесь запускается отдельное гостевое ядро без постоянного диска.");
        });
    }
}
