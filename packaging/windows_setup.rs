#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod setup {
    use anyhow::{Context, Result, bail, ensure};
    use eframe::egui::{
        self, Align, Color32, Context as EguiContext, CornerRadius, FontData, FontDefinitions,
        FontFamily, FontId, Frame, IconData, Layout, Margin, RichText, Stroke, TextureHandle, Vec2,
        ViewportBuilder, ViewportCommand,
    };
    use ring::digest::{Context as Hash, SHA256};
    use std::{
        env,
        ffi::c_void,
        fs::{File, OpenOptions},
        io::{Read, Seek, SeekFrom, Write},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
        path::{Path, PathBuf},
        process::Command,
        ptr::null_mut,
        sync::mpsc,
        thread,
        time::Duration,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_YESNO, MessageBoxW,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const HKEY_CURRENT_USER: *mut c_void = -2_147_483_647isize as *mut c_void;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
    const INSTALLLOGMODE_STANDARD: u32 = 0x0000_1FBF;

    const BG: Color32 = Color32::from_rgb(11, 15, 23);
    const PANEL: Color32 = Color32::from_rgb(19, 25, 38);
    const PANEL_ALT: Color32 = Color32::from_rgb(24, 32, 49);
    const LINE: Color32 = Color32::from_rgb(40, 52, 76);
    const TEXT: Color32 = Color32::from_rgb(236, 241, 249);
    const MUTED: Color32 = Color32::from_rgb(148, 163, 189);
    const ACCENT: Color32 = Color32::from_rgb(168, 128, 255);
    const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 214, 245);
    const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
    const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
    const RED: Color32 = Color32::from_rgb(248, 113, 113);

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "msi")]
    unsafe extern "system" {
        fn MsiSetInternalUI(level: u32, window: *mut *mut c_void) -> u32;
        fn MsiInstallProductW(package: *const u16, options: *const u16) -> u32;
        fn MsiEnableLogW(log_mode: u32, log_file: *const u16, log_attributes: u32) -> u32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: *mut c_void,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Process32FirstW(snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn wide_path(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn message(body: &str, style: u32) -> i32 {
        let title = wide("Hutr Browser");
        let text = wide(body);
        unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), style) }
    }

    fn default_install_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join("Programs")
            .join("Hutr Browser Full")
    }

    fn read_installed_dir() -> Option<PathBuf> {
        let sub_key = wide(r"Software\Hutr\Full");
        let value = wide("InstallDir");
        let mut size: u32 = 0;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                sub_key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                &mut size,
            )
        };
        if status == 0 && size >= 2 {
            let mut buf = vec![0u16; (size as usize).div_ceil(2)];
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    sub_key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    buf.as_mut_ptr() as *mut c_void,
                    &mut size,
                )
            };
            if status == 0 {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let raw = String::from_utf16_lossy(&buf[..len]);
                let trimmed = raw.trim().trim_end_matches('\\');
                if !trimmed.is_empty() {
                    let candidate = PathBuf::from(trimmed);
                    if candidate.join("hutr-browser.exe").is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        let fallback = default_install_dir();
        fallback.join("hutr-browser.exe").is_file().then_some(fallback)
    }

    fn is_hutr_running() -> bool {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return false;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut found = false;
        let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) };
        while ok != 0 {
            let len = entry
                .sz_exe_file
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.sz_exe_file.len());
            let name = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
            if name.eq_ignore_ascii_case("hutr-browser.exe") {
                found = true;
                break;
            }
            ok = unsafe { Process32NextW(snapshot, &mut entry) };
        }
        unsafe {
            CloseHandle(snapshot);
        }
        found
    }

    fn close_running_hutr() {
        let _ = Command::new("taskkill")
            .args(["/IM", "hutr-browser.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        for _ in 0..10 {
            if !is_hutr_running() {
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "hutr-browser.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }

    fn setup_log_path() -> PathBuf {
        env::temp_dir().join("hutr-setup.log")
    }

    fn unpack_with_progress<F>(path: &Path, mut on_progress: F) -> Result<File>
    where
        F: FnMut(u64, u64, &str),
    {
        let size: u64 = option_env!("HUTR_PACKAGE_SIZE")
            .context("Отсутствует размер пакета")?
            .parse()?;
        let expected = option_env!("HUTR_PACKAGE_SHA256").context("Отсутствует хеш пакета")?;
        let mut source = File::open(env::current_exe()?)?;
        let position = source
            .metadata()?
            .len()
            .checked_sub(size)
            .context("Установщик повреждён")?;
        source.seek(SeekFrom::Start(position))?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(1)
            .open(path)?;
        let result = (|| -> Result<File> {
            let mut buf = vec![0u8; 1024 * 1024];
            let mut written = 0u64;
            while written < size {
                let to_read = ((size - written) as usize).min(buf.len());
                let read = source.read(&mut buf[..to_read])?;
                ensure!(read > 0, "Установщик обрезан");
                file.write_all(&buf[..read])?;
                written += read as u64;
                on_progress(written, size, "Распаковка пакета...");
            }
            file.sync_all()?;
            drop(file);
            let mut guard = OpenOptions::new().read(true).share_mode(1).open(path)?;
            let mut digest = Hash::new(&SHA256);
            let mut hashed = 0u64;
            loop {
                let read = guard.read(&mut buf)?;
                if read == 0 {
                    break;
                }
                digest.update(&buf[..read]);
                hashed += read as u64;
                on_progress(hashed, size, "Проверка контрольной суммы SHA-256...");
            }
            let actual: String = digest
                .finish()
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            ensure!(
                actual == expected,
                "Контрольная сумма пакета не совпала. Установка отменена."
            );
            Ok(guard)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(path);
        }
        result
    }

    fn normalize_install_dir(raw: &str) -> String {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.len() > 3 {
            trimmed.trim_end_matches('\\').to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    fn install_msi(
        package: &Path,
        install_dir: &str,
        desktop_shortcut: bool,
        silent_ui: bool,
    ) -> Result<u32> {
        let log_path = setup_log_path();
        let log_wide = wide_path(&log_path);
        unsafe {
            MsiEnableLogW(INSTALLLOGMODE_STANDARD, log_wide.as_ptr(), 0);
        }
        let dir_clean = normalize_install_dir(install_dir);
        let props = format!(
            "INSTALLDIR=\"{dir_clean}\" DESKTOP_SHORTCUT={} REBOOT=ReallySuppress MSIRESTARTMANAGERCONTROL=Disable",
            if desktop_shortcut { 1 } else { 0 }
        );
        let path_wide = wide_path(package);
        let opts_wide = wide(&props);
        let code = unsafe {
            let ui_level = if silent_ui { 2 } else { 3 };
            let previous = MsiSetInternalUI(ui_level, null_mut());
            let result = MsiInstallProductW(path_wide.as_ptr(), opts_wide.as_ptr());
            MsiSetInternalUI(previous, null_mut());
            result
        };
        Ok(code)
    }

    fn launch_hutr(install_dir: &Path) -> Result<()> {
        Command::new(install_dir.join("hutr-browser.exe"))
            .current_dir(install_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("Не удалось запустить Hutr Browser")?;
        Ok(())
    }

    fn open_log_file() {
        let path = setup_log_path();
        if path.exists() {
            let _ = Command::new("notepad.exe").arg(path).spawn();
        }
    }

    fn load_fonts(ctx: &EguiContext) {
        let mut fonts = FontDefinitions::default();
        let mut loaded = false;
        for (path, key) in [
            (r"C:\Windows\Fonts\segoeui.ttf", "segoe-ui"),
            (r"C:\Windows\Fonts\arial.ttf", "arial"),
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(key.to_owned(), FontData::from_owned(bytes).into());
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, key.to_owned());
                loaded = true;
                break;
            }
        }
        if loaded {
            ctx.set_fonts(fonts);
        }
    }

    fn window_icon() -> IconData {
        let rgba = include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec();
        IconData {
            rgba,
            width: 32,
            height: 32,
        }
    }

    enum Screen {
        Configure,
        Installing,
        Done { reboot_required: bool },
        Failed { error: String },
    }

    enum ProgressMsg {
        Status { fraction: f32, label: String, detail: String },
        Finished { code: u32 },
        Error(String),
    }

    struct InstallerApp {
        screen: Screen,
        install_dir: String,
        default_dir: String,
        is_upgrade: bool,
        desktop_shortcut: bool,
        launch_after: bool,
        hutr_running: bool,
        icon_texture: Option<TextureHandle>,
        progress: f32,
        status_label: String,
        status_detail: String,
        rx: Option<mpsc::Receiver<ProgressMsg>>,
        auto_launched: bool,
    }

    impl InstallerApp {
        fn new(cc: &eframe::CreationContext<'_>) -> Self {
            load_fonts(&cc.egui_ctx);
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = BG;
            visuals.window_fill = BG;
            visuals.extreme_bg_color = Color32::from_rgb(13, 18, 28);
            visuals.widgets.inactive.bg_fill = PANEL_ALT;
            visuals.widgets.inactive.weak_bg_fill = PANEL_ALT;
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
            visuals.widgets.hovered.bg_fill = Color32::from_rgb(31, 41, 63);
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
            visuals.widgets.active.bg_fill = Color32::from_rgb(39, 51, 78);
            visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
            cc.egui_ctx.set_visuals(visuals);

            let rgba = include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec();
            let image = egui::ColorImage::from_rgba_unmultiplied([32, 32], &rgba);
            let texture = cc
                .egui_ctx
                .load_texture("hutr-icon", image, egui::TextureOptions::LINEAR);

            let default_dir = default_install_dir();
            let existing = read_installed_dir();
            let is_upgrade = existing.is_some();
            let install_dir = existing
                .unwrap_or_else(|| default_dir.clone())
                .display()
                .to_string();

            Self {
                screen: Screen::Configure,
                install_dir,
                default_dir: default_dir.display().to_string(),
                is_upgrade,
                desktop_shortcut: true,
                launch_after: true,
                hutr_running: is_hutr_running(),
                icon_texture: Some(texture),
                progress: 0.0,
                status_label: "Подготовка...".to_owned(),
                status_detail: String::new(),
                rx: None,
                auto_launched: false,
            }
        }

        fn start_install(&mut self, ctx: EguiContext) {
            let dir = normalize_install_dir(&self.install_dir);
            if dir.is_empty() {
                self.screen = Screen::Failed {
                    error: "Укажите папку для установки.".to_owned(),
                };
                return;
            }
            self.install_dir = dir.clone();
            let desktop_shortcut = self.desktop_shortcut;
            let (tx, rx) = mpsc::channel();
            self.rx = Some(rx);
            self.progress = 0.02;
            self.status_label = "Подготовка файлов установки...".to_owned();
            self.status_detail.clear();
            self.screen = Screen::Installing;

            thread::spawn(move || {
                let run = || -> Result<u32> {
                    if is_hutr_running() {
                        let _ = tx.send(ProgressMsg::Status {
                            fraction: 0.03,
                            label: "Закрытие запущенного Hutr Browser...".to_owned(),
                            detail: String::new(),
                        });
                        ctx.request_repaint();
                        close_running_hutr();
                    }
                    let temp = tempfile::Builder::new().prefix("Hutr-").tempdir()?;
                    let package = temp.path().join("Hutr.msi");
                    let guard = unpack_with_progress(&package, |done, total, stage| {
                        let ratio = if total == 0 {
                            0.0
                        } else {
                            done as f32 / total as f32
                        };
                        let fraction = if stage.starts_with("Распаковка") {
                            0.05 + ratio * 0.25
                        } else {
                            0.30 + ratio * 0.15
                        };
                        let mb_done = done as f64 / (1024.0 * 1024.0);
                        let mb_total = total as f64 / (1024.0 * 1024.0);
                        let _ = tx.send(ProgressMsg::Status {
                            fraction,
                            label: stage.to_owned(),
                            detail: format!("{mb_done:.1} / {mb_total:.1} МБ"),
                        });
                        ctx.request_repaint();
                    })?;
                    let _ = tx.send(ProgressMsg::Status {
                        fraction: 0.50,
                        label: "Установка Hutr Browser и Chromium...".to_owned(),
                        detail: "Это может занять около минуты.".to_owned(),
                    });
                    ctx.request_repaint();
                    let code = install_msi(&package, &dir, desktop_shortcut, true)?;
                    drop(guard);
                    Ok(code)
                };
                match run() {
                    Ok(code) => {
                        let _ = tx.send(ProgressMsg::Finished { code });
                    }
                    Err(error) => {
                        let _ = tx.send(ProgressMsg::Error(format!("{error:#}")));
                    }
                }
                ctx.request_repaint();
            });
        }

        fn poll_progress(&mut self, ctx: &EguiContext) {
            let Some(rx) = &self.rx else {
                return;
            };
            let mut finished = None;
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    ProgressMsg::Status {
                        fraction,
                        label,
                        detail,
                    } => {
                        self.progress = fraction.clamp(0.0, 0.99);
                        self.status_label = label;
                        self.status_detail = detail;
                    }
                    ProgressMsg::Finished { code } => finished = Some(Ok(code)),
                    ProgressMsg::Error(err) => finished = Some(Err(err)),
                }
            }
            if matches!(self.screen, Screen::Installing) && self.progress >= 0.49 && self.progress < 0.92 {
                self.progress = (self.progress + 0.0025).min(0.92);
                ctx.request_repaint_after(Duration::from_millis(120));
            }
            if let Some(outcome) = finished {
                self.rx = None;
                match outcome {
                    Ok(0) => {
                        self.progress = 1.0;
                        self.screen = Screen::Done {
                            reboot_required: false,
                        };
                        if self.launch_after && !self.auto_launched {
                            self.auto_launched = true;
                            let _ = launch_hutr(Path::new(&self.install_dir));
                        }
                    }
                    Ok(3010) => {
                        self.progress = 1.0;
                        self.screen = Screen::Done {
                            reboot_required: true,
                        };
                    }
                    Ok(1602) => {
                        self.screen = Screen::Configure;
                    }
                    Ok(code) => {
                        let log_path = setup_log_path();
                        self.screen = Screen::Failed {
                            error: format!(
                                "Windows Installer завершился с ошибкой ({code}): {}.\nЛог: {}",
                                std::io::Error::from_raw_os_error(code as i32),
                                log_path.display()
                            ),
                        };
                    }
                    Err(error) => {
                        self.screen = Screen::Failed { error };
                    }
                }
            }
        }
    }

    fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
        Frame::new()
            .fill(color.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(99))
            .inner_margin(Margin::symmetric(9, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(text).color(color).size(11.5).strong());
            });
    }

    fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(label).color(Color32::WHITE).size(13.5).strong())
                .fill(ACCENT)
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(198, 170, 255)))
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(132.0, 34.0)),
        )
    }

    fn secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(label).color(TEXT).size(13.0))
                .fill(PANEL_ALT)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(CornerRadius::same(8))
                .min_size(Vec2::new(92.0, 34.0)),
        )
    }

    fn pick_install_folder() -> Option<PathBuf> {
        hutr_ui::file_dialog::pick_folder("Выберите папку установки Hutr Browser")
    }

    impl eframe::App for InstallerApp {
        fn update(&mut self, ctx: &EguiContext, _frame: &mut eframe::Frame) {
            self.poll_progress(ctx);
            egui::CentralPanel::default()
                .frame(Frame::new().fill(BG).inner_margin(Margin::same(24)))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(tex) = &self.icon_texture {
                            ui.image((tex.id(), Vec2::splat(36.0)));
                            ui.add_space(6.0);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Hutr Browser Full")
                                        .font(FontId::proportional(20.0))
                                        .color(TEXT)
                                        .strong(),
                                );
                                badge(ui, &format!("v{}", env!("CARGO_PKG_VERSION")), ACCENT_CYAN);
                                badge(
                                    ui,
                                    if self.is_upgrade {
                                        "Обновление"
                                    } else {
                                        "Новая установка"
                                    },
                                    if self.is_upgrade { GREEN } else { ACCENT },
                                );
                            });
                            ui.label(
                                RichText::new("Установщик браузера и комплекта Chromium для текущего пользователя")
                                    .color(MUTED)
                                    .size(12.0),
                            );
                        });
                    });

                    ui.add_space(16.0);

                    match &self.screen {
                        Screen::Configure => {
                            Frame::new()
                                .fill(PANEL)
                                .stroke(Stroke::new(1.0_f32, LINE))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(14))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new("Существующие профили, куки и прокси в %LOCALAPPDATA%\\hutr-browser сохраняются при обновлении.")
                                            .color(MUTED)
                                            .size(12.0),
                                    );
                                    ui.add_space(12.0);
                                    ui.label(
                                        RichText::new("Папка установки")
                                            .color(TEXT)
                                            .size(12.5)
                                            .strong(),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        let width = (ui.available_width() - 188.0).max(160.0);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.install_dir)
                                                .desired_width(width)
                                                .margin(Margin::symmetric(10, 7)),
                                        );
                                        if secondary_button(ui, "Обзор...").clicked() {
                                            if let Some(folder) = pick_install_folder() {
                                                self.install_dir = folder.display().to_string();
                                            }
                                        }
                                        if secondary_button(ui, "Сбросить").clicked() {
                                            self.install_dir = self.default_dir.clone();
                                        }
                                    });
                                    ui.add_space(12.0);
                                    ui.checkbox(
                                        &mut self.desktop_shortcut,
                                        RichText::new("Создать ярлык на рабочем столе")
                                            .color(TEXT)
                                            .size(13.0),
                                    );
                                    ui.checkbox(
                                        &mut self.launch_after,
                                        RichText::new("Запустить Hutr Browser после установки")
                                            .color(TEXT)
                                            .size(13.0),
                                    );
                                });

                            if self.hutr_running {
                                ui.add_space(12.0);
                                Frame::new()
                                    .fill(AMBER.gamma_multiply(0.10))
                                    .stroke(Stroke::new(1.0_f32, AMBER.gamma_multiply(0.45)))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(12, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Hutr Browser сейчас запущен. Закройте его перед установкой.")
                                                    .color(AMBER)
                                                    .size(12.0),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui.button("Закрыть Hutr").clicked() {
                                                        close_running_hutr();
                                                        self.hutr_running = is_hutr_running();
                                                    }
                                                },
                                            );
                                        });
                                    });
                            }

                            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                                ui.horizontal(|ui| {
                                    if secondary_button(ui, "Отмена").clicked() {
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let label = if self.is_upgrade {
                                            "Обновить"
                                        } else {
                                            "Установить"
                                        };
                                        if primary_button(ui, label).clicked() {
                                            self.start_install(ctx.clone());
                                        }
                                    });
                                });
                            });
                        }
                        Screen::Installing => {
                            ui.add_space(12.0);
                            Frame::new()
                                .fill(PANEL)
                                .stroke(Stroke::new(1.0_f32, LINE))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(18))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(&self.status_label)
                                            .color(TEXT)
                                            .size(14.5)
                                            .strong(),
                                    );
                                    ui.add_space(10.0);
                                    ui.add(
                                        egui::ProgressBar::new(self.progress)
                                            .desired_height(14.0)
                                            .corner_radius(CornerRadius::same(7))
                                            .fill(ACCENT)
                                            .show_percentage(),
                                    );
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(&self.status_detail)
                                            .color(MUTED)
                                            .size(12.0),
                                    );
                                });
                        }
                        Screen::Done { reboot_required } => {
                            let reboot = *reboot_required;
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(PANEL)
                                .stroke(Stroke::new(1.0_f32, GREEN.gamma_multiply(0.5)))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(18))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(if self.is_upgrade {
                                            "Hutr Browser успешно обновлён"
                                        } else {
                                            "Hutr Browser успешно установлен"
                                        })
                                        .color(GREEN)
                                        .size(15.5)
                                        .strong(),
                                    );
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(format!("Путь: {}", self.install_dir))
                                            .color(TEXT)
                                            .size(12.5),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(if reboot {
                                            "Для завершения замены системных файлов требуется перезагрузка Windows."
                                        } else {
                                            "Приложение доступно в меню «Пуск» и в «Приложениях Windows»."
                                        })
                                        .color(MUTED)
                                        .size(12.0),
                                    );
                                });
                            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                                ui.horizontal(|ui| {
                                    if secondary_button(ui, "Готово").clicked() {
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if primary_button(ui, "Открыть Hutr Browser").clicked() {
                                            let _ = launch_hutr(Path::new(&self.install_dir));
                                            ctx.send_viewport_cmd(ViewportCommand::Close);
                                        }
                                    });
                                });
                            });
                        }
                        Screen::Failed { error } => {
                            let err_text = error.clone();
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(PANEL)
                                .stroke(Stroke::new(1.0_f32, RED.gamma_multiply(0.5)))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(16))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new("Ошибка установки")
                                            .color(RED)
                                            .size(15.0)
                                            .strong(),
                                    );
                                    ui.add_space(8.0);
                                    ui.label(RichText::new(&err_text).color(TEXT).size(12.0));
                                });
                            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                                ui.horizontal(|ui| {
                                    if secondary_button(ui, "Закрыть").clicked() {
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                    if secondary_button(ui, "Открыть лог").clicked() {
                                        open_log_file();
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if primary_button(ui, "Назад").clicked() {
                                            self.hutr_running = is_hutr_running();
                                            self.screen = Screen::Configure;
                                        }
                                    });
                                });
                            });
                        }
                    }
                });
        }
    }

    fn run_fallback() -> Result<u32> {
        let prompt = "Установить Hutr Browser Full и Chromium для текущего пользователя?\n\nПрофили в %LOCALAPPDATA%\\hutr-browser сохранятся.";
        if message(prompt, MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2) != IDYES {
            return Ok(1602);
        }
        let temp = tempfile::Builder::new().prefix("Hutr-").tempdir()?;
        let package = temp.path().join("Hutr.msi");
        let guard = unpack_with_progress(&package, |_, _, _| {})?;
        let dir = default_install_dir();
        let code = install_msi(&package, &dir.display().to_string(), true, false)?;
        drop(guard);
        match code {
            1602 => return Ok(1602),
            3010 => {
                message(
                    "Установка завершена. Для применения изменений требуется перезагрузка Windows.",
                    MB_ICONINFORMATION,
                );
                return Ok(code);
            }
            0 => (),
            code => bail!(
                "Windows Installer · {} ({code})\nЛог: {}",
                std::io::Error::from_raw_os_error(code as i32),
                setup_log_path().display()
            ),
        }
        if message(
            "Hutr Browser Full установлен. Открыть лаунчер?",
            MB_YESNO | MB_ICONINFORMATION,
        ) == IDYES
        {
            launch_hutr(&dir)?;
        }
        Ok(0)
    }

    pub fn run() -> Result<u32> {
        let args: Vec<_> = env::args_os().skip(1).collect();
        if args.len() == 2 && args[0] == "--extract-msi" {
            unpack_with_progress(Path::new(&args[1]), |_, _, _| {})?;
            return Ok(0);
        }
        if args.len() == 1 && (args[0] == "--silent" || args[0] == "/S") {
            let temp = tempfile::Builder::new().prefix("Hutr-").tempdir()?;
            let package = temp.path().join("Hutr.msi");
            let guard = unpack_with_progress(&package, |_, _, _| {})?;
            let dir = read_installed_dir().unwrap_or_else(default_install_dir);
            let code = install_msi(&package, &dir.display().to_string(), true, true)?;
            drop(guard);
            return Ok(code);
        }
        ensure!(
            args.is_empty(),
            "Поддерживаются параметры: --extract-msi <файл> или --silent"
        );
        let options = eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size([560.0, 420.0])
                .with_resizable(false)
                .with_maximize_button(false)
                .with_title("Hutr Browser Setup")
                .with_icon(window_icon()),
            ..Default::default()
        };
        let gui_result = eframe::run_native(
            "Hutr Browser Setup",
            options,
            Box::new(|cc| Ok(Box::new(InstallerApp::new(cc)))),
        );
        if gui_result.is_err() {
            return run_fallback();
        }
        Ok(0)
    }

    pub fn report(error: anyhow::Error) {
        if env::args_os().len() == 1 {
            message(&error.to_string(), MB_ICONERROR);
        } else {
            eprintln!("{error}");
        }
    }
}

#[cfg(windows)]
fn main() {
    match setup::run() {
        Ok(code) => std::process::exit(code as i32),
        Err(error) => {
            setup::report(error);
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {}
