use super::*;
use hutr_core::paths::{
    AppDirs, DataDirSource, StorageCategory, app_log_path, bootstrap_storage_file,
    detect_data_dir_source, dir_size, disk_space, open_in_file_manager, setup_log_path,
};
use std::io::{Read, Seek, SeekFrom};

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

fn sanitize_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if lower.contains("bearer ") || lower.contains("hutr_token=") || lower.contains("password=") {
        return "[скрыто: чувствительные данные]".into();
    }
    line.to_owned()
}

fn read_log_tail(path: &Path, max_lines: usize) -> (Option<u64>, Vec<String>) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (None, Vec::new());
    };
    let size = meta.len();
    let Ok(mut file) = std::fs::File::open(path) else {
        return (Some(size), Vec::new());
    };
    let window = size.min(32 * 1024);
    if file.seek(SeekFrom::End(-(window as i64))).is_err() {
        return (Some(size), Vec::new());
    }
    let mut buf = Vec::with_capacity(window as usize);
    let _ = file.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(sanitize_line).collect();
    if lines.len() > max_lines {
        let start = lines.len() - max_lines;
        lines = lines.split_off(start);
    }
    (Some(size), lines)
}

#[cfg(windows)]
fn read_reg_string(root: windows_sys::Win32::System::Registry::HKEY, subkey: &str, name: &str) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, REG_SZ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let sub_w: Vec<u16> = std::ffi::OsStr::new(subkey).encode_wide().chain([0]).collect();
    let name_w: Vec<u16> = std::ffi::OsStr::new(name).encode_wide().chain([0]).collect();
    let mut hkey: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) };
    if status != 0 {
        return None;
    }
    let mut kind = 0u32;
    let mut len = 0u32;
    let st = unsafe {
        RegQueryValueExW(
            hkey,
            name_w.as_ptr(),
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    let result = if st == 0 && kind == REG_SZ && len > 0 {
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let st2 = unsafe {
            RegQueryValueExW(
                hkey,
                name_w.as_ptr(),
                std::ptr::null(),
                &mut kind,
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if st2 == 0 {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        } else {
            None
        }
    } else {
        None
    };
    unsafe {
        RegCloseKey(hkey);
    }
    result
}

#[cfg(windows)]
fn read_reg_dword(root: windows_sys::Win32::System::Registry::HKEY, subkey: &str, name: &str) -> Option<u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let sub_w: Vec<u16> = std::ffi::OsStr::new(subkey).encode_wide().chain([0]).collect();
    let name_w: Vec<u16> = std::ffi::OsStr::new(name).encode_wide().chain([0]).collect();
    let mut hkey: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) };
    if status != 0 {
        return None;
    }
    let mut kind = 0u32;
    let mut value = 0u32;
    let mut len = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegQueryValueExW(
            hkey,
            name_w.as_ptr(),
            std::ptr::null(),
            &mut kind,
            (&mut value as *mut u32).cast(),
            &mut len,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    (st == 0 && kind == REG_DWORD).then_some(value)
}

fn detect_os_detail() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let mut product = read_reg_string(HKEY_LOCAL_MACHINE, key, "ProductName")
            .unwrap_or_else(|| "Windows".into());
        let build = read_reg_string(HKEY_LOCAL_MACHINE, key, "CurrentBuildNumber")
            .or_else(|| read_reg_string(HKEY_LOCAL_MACHINE, key, "CurrentBuild"))
            .unwrap_or_default();
        if build.parse::<u32>().is_ok_and(|n| n >= 22000) && product.contains("Windows 10") {
            product = product.replace("Windows 10", "Windows 11");
        }
        let display = read_reg_string(HKEY_LOCAL_MACHINE, key, "DisplayVersion");
        let ubr = read_reg_dword(HKEY_LOCAL_MACHINE, key, "UBR");
        let mut out = product;
        if let Some(dv) = display {
            out.push_str(&format!(" {dv}"));
        }
        if !build.is_empty() {
            out.push_str(&format!(" (сборка {build}"));
            if let Some(u) = ubr {
                out.push_str(&format!(".{u}"));
            }
            out.push(')');
        }
        out
    }
    #[cfg(target_os = "macos")]
    {
        let read = |flag: &str| {
            std::process::Command::new("sw_vers")
                .arg(flag)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let name = read("-productName").unwrap_or_else(|| "macOS".into());
        let ver = read("-productVersion").unwrap_or_default();
        let build = read("-buildVersion");
        match build {
            Some(b) => format!("{name} {ver} ({b})"),
            None if !ver.is_empty() => format!("{name} {ver}"),
            None => name,
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(text) = std::fs::read_to_string("/etc/os-release") {
            for line in text.lines() {
                if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                    return val.trim_matches('"').to_owned();
                }
            }
        }
        format!("Linux ({})", std::env::consts::ARCH)
    }
    #[cfg(not(any(windows, unix)))]
    {
        format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
    }
}

fn detect_ram() -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{
            GlobalMemoryStatusEx, MEMORYSTATUSEX,
        };
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 && status.ullTotalPhys > 0 {
            return Some((status.ullAvailPhys, status.ullTotalPhys));
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        let total = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .ok()?;
        Some((0, total))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let mut total = 0u64;
        let mut avail = 0u64;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    * 1024;
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0)
                    * 1024;
            }
        }
        (total > 0).then_some((avail, total))
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

fn detect_installer(exe: &Path, is_portable: bool) -> (String, Option<String>) {
    let portable_marker = exe
        .parent()
        .map(|d| d.join("hutr.portable"))
        .is_some_and(|p| p.is_file());
    if is_portable || portable_marker {
        return ("Portable-сборка".into(), None);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
        if let Some(dir) = read_reg_string(HKEY_CURRENT_USER, r"Software\Hutr\Full", "InstallDir") {
            let shortcut = read_reg_string(
                HKEY_CURRENT_USER,
                r"Software\Hutr\Full",
                "DesktopShortcut",
            );
            let extra = if shortcut.as_deref() == Some("1") {
                format!("{dir} (ярлык на рабочем столе)")
            } else {
                dir
            };
            return ("Windows Setup / MSI".into(), Some(extra));
        }
        if let Some(local) = dirs::data_local_dir() {
            let installed = local.join("Programs").join("Hutr Browser Full");
            if exe.starts_with(&installed) {
                return (
                    "Windows Setup / MSI".into(),
                    Some(installed.display().to_string()),
                );
            }
        }
        ("Локальная / Dev-сборка".into(), None)
    }
    #[cfg(target_os = "macos")]
    {
        let text = exe.to_string_lossy();
        if let Some(pos) = text.find(".app/Contents/MacOS/") {
            return (
                "macOS App Bundle (.app)".into(),
                Some(text[..pos + 4].to_owned()),
            );
        }
        ("Локальная / Dev-сборка".into(), None)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            return ("Linux AppImage".into(), Some(appimage));
        }
        if let Ok(flatpak) = std::env::var("FLATPAK_ID") {
            return ("Linux Flatpak".into(), Some(flatpak));
        }
        let text = exe.to_string_lossy();
        if text.starts_with("/usr/") || text.starts_with("/opt/") {
            return (
                "Системный пакет (.deb / .rpm / .run)".into(),
                Some(text.into_owned()),
            );
        }
        ("Локальная / Dev-сборка".into(), None)
    }
    #[cfg(not(any(windows, unix)))]
    {
        ("Неизвестно".into(), None)
    }
}

struct SystemDiagnostics {
    version: &'static str,
    build_profile: &'static str,
    target_chromium: String,
    exe_path: String,
    installer_kind: String,
    installer_detail: Option<String>,
    os_detail: String,
    arch: &'static str,
    cpu_threads: usize,
    ram: Option<(u64, u64)>,
    chromium_path: Option<String>,
    system_chrome_path: Option<String>,
    api_origin: Option<String>,
    running_sessions: usize,
    available_slots: usize,
    data_dir: PathBuf,
    data_source: DataDirSource,
    bootstrap_path: Option<PathBuf>,
    data_disk: Option<(u64, u64)>,
    system_disk: Option<(String, (u64, u64))>,
    db_bytes: u64,
    categories: Vec<(StorageCategory, PathBuf, bool, (u64, u64))>,
    app_log: Option<(PathBuf, Option<u64>, Vec<String>)>,
    setup_log: Option<(PathBuf, Option<u64>)>,
}

impl SystemDiagnostics {
    fn collect(manager: &Arc<Manager>, data: &Path) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let meta: Value =
            serde_json::from_str(include_str!("../../../packaging/chromium.json"))
                .unwrap_or_default();
        let target_chromium = meta["version"].as_str().unwrap_or("—").to_owned();
        let is_portable = manager.is_portable();
        let (installer_kind, installer_detail) = detect_installer(&exe, is_portable);
        let data_source = detect_data_dir_source(&exe, is_portable);
        let bootstrap_path = bootstrap_storage_file().ok();
        let dirs = AppDirs::load(data);
        let db_bytes = std::fs::metadata(dirs.database())
            .map(|m| m.len())
            .unwrap_or(0);
        let mut categories = Vec::new();
        for &cat in StorageCategory::ALL {
            let p = dirs.category_dir(cat);
            let is_custom = dirs.config.get(cat).is_some();
            categories.push((cat, p.clone(), is_custom, dir_size(&p)));
        }
        let data_disk = disk_space(data);
        let system_disk = {
            #[cfg(windows)]
            let sys_root = "C:\\".to_owned();
            #[cfg(not(windows))]
            let sys_root = "/".to_owned();
            disk_space(Path::new(&sys_root)).map(|sp| (sys_root, sp))
        };
        let app_log = app_log_path().map(|p| {
            let (sz, tail) = read_log_tail(&p, 30);
            (p, sz, tail)
        });
        let setup_log = setup_log_path().map(|p| {
            let sz = std::fs::metadata(&p).ok().map(|m| m.len());
            (p, sz)
        });
        let api_origin = manager
            .registry
            .read_live_api_endpoint()
            .map(|ep| ep.origin);
        let cpu_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(0);
        Self {
            version: env!("CARGO_PKG_VERSION"),
            build_profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            target_chromium,
            exe_path: exe.display().to_string(),
            installer_kind,
            installer_detail,
            os_detail: detect_os_detail(),
            arch: std::env::consts::ARCH,
            cpu_threads,
            ram: detect_ram(),
            chromium_path: manager.chromium_hint().map(|p| p.display().to_string()),
            system_chrome_path: hutr_launcher::engine::find_system_chrome()
                .map(|p| p.display().to_string()),
            api_origin,
            running_sessions: manager.active_session_count(),
            available_slots: manager.available_slots(),
            data_dir: data.to_path_buf(),
            data_source,
            bootstrap_path,
            data_disk,
            system_disk,
            db_bytes,
            categories,
            app_log,
            setup_log,
        }
    }

    fn render_report(&self, config: &Value) -> String {
        let mut lines = Vec::new();
        lines.push(format!(
            "Hutr Browser {} ({})",
            self.version, self.build_profile
        ));
        lines.push(format!("Целевой Chromium: {}", self.target_chromium));
        lines.push(format!("Установщик / сборка: {}", self.installer_kind));
        if let Some(detail) = &self.installer_detail {
            lines.push(format!("Путь установки: {detail}"));
        }
        lines.push(format!("Исполняемый файл: {}", self.exe_path));
        lines.push(format!("ОС: {}", self.os_detail));
        lines.push(format!("Архитектура: {}", self.arch));
        lines.push(format!("Потоки CPU: {}", self.cpu_threads));
        if let Some((avail, total)) = self.ram {
            if avail > 0 {
                lines.push(format!(
                    "ОЗУ: {} свободно из {}",
                    format_bytes(avail),
                    format_bytes(total)
                ));
            } else {
                lines.push(format!("ОЗУ: {}", format_bytes(total)));
            }
        }
        lines.push(format!(
            "Встроенный Chromium: {}",
            self.chromium_path.as_deref().unwrap_or("portable / не найден")
        ));
        lines.push(format!(
            "Системный Google Chrome: {}",
            self.system_chrome_path.as_deref().unwrap_or("не найден")
        ));
        lines.push(format!(
            "HTTP API: {}",
            self.api_origin.as_deref().unwrap_or("не запущен")
        ));
        lines.push(format!(
            "Сессии: {} активных / {} свободных слотов",
            self.running_sessions, self.available_slots
        ));
        let count = |key: &str| {
            config[key]
                .as_object()
                .map(|m| m.len())
                .unwrap_or(0)
        };
        lines.push(format!(
            "Объекты: профилей={}, пресетов={}, прокси={}, VPN={}, расширений={}",
            count("profiles"),
            count("presets"),
            count("proxies"),
            count("tunnels"),
            count("extensions")
        ));
        lines.push(format!(
            "Каталог данных: {} [{}]",
            self.data_dir.display(),
            self.data_source.label()
        ));
        if let Some((free, total)) = self.data_disk {
            lines.push(format!(
                "Диск данных: {} свободно из {}",
                format_bytes(free),
                format_bytes(total)
            ));
        }
        if let Some((sys, (free, total))) = &self.system_disk {
            lines.push(format!(
                "Системный диск ({sys}): {} свободно из {}",
                format_bytes(*free),
                format_bytes(*total)
            ));
        }
        lines.push(format!("База hutr.db: {}", format_bytes(self.db_bytes)));
        lines.push("Категории хранилища:".into());
        for (cat, path, is_custom, (b, f)) in &self.categories {
            let tag = if *is_custom { "custom" } else { "default" };
            lines.push(format!(
                "  - {} [{}]: {} ({}, {} файлов)",
                cat.label(),
                tag,
                path.display(),
                format_bytes(*b),
                f
            ));
        }
        if let Some((p, sz, tail)) = &self.app_log {
            let size_label = sz.map(format_bytes).unwrap_or_else(|| "отсутствует".into());
            lines.push(format!("Лог приложения: {} ({size_label})", p.display()));
            if !tail.is_empty() {
                lines.push("Последние строки hutr.log:".into());
                for line in tail {
                    lines.push(format!("  {line}"));
                }
            }
        }
        if let Some((p, sz)) = &self.setup_log {
            let size_label = sz.map(format_bytes).unwrap_or_else(|| "отсутствует".into());
            lines.push(format!("Лог установщика: {} ({size_label})", p.display()));
        }
        lines.join("\n")
    }
}

#[derive(Default)]
pub(super) struct AboutPanel {
    initialized: bool,
    snapshot: Option<SystemDiagnostics>,
    loading: Option<mpsc::Receiver<SystemDiagnostics>>,
    message: Option<(bool, String)>,
}

impl AboutPanel {
    fn refresh(&mut self, manager: &Arc<Manager>, data: &Path, ctx: &Context) {
        let manager = manager.clone();
        let data = data.to_path_buf();
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let diag = SystemDiagnostics::collect(&manager, &data);
            let _ = tx.send(diag);
            wake.request_repaint();
        });
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(diag) => {
                    self.snapshot = Some(diag);
                    self.loading = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.loading = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
    }

    fn kv(ui: &mut Ui, p: Palette, key: &str, value: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(p.muted, format!("{key}:"));
            ui.add(Label::new(RichText::new(value).monospace()).wrap());
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        manager: &Arc<Manager>,
        state: &Value,
        data: &Path,
    ) {
        if !self.initialized {
            self.initialized = true;
            self.refresh(manager, data, ui.ctx());
        }
        let config = &state["config"];
        ScrollArea::vertical().id_salt("about-settings").show(ui, |ui| {
            ui.set_max_width((ui.available_width() - 12.).min(960.));
            ui.spacing_mut().item_spacing.y = 10.;
            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    heading(ui, "Hutr Browser", 22.);
                    ui.colored_label(
                        p.accent,
                        format!(
                            "v{}  ·  {}",
                            env!("CARGO_PKG_VERSION"),
                            if cfg!(debug_assertions) {
                                "debug"
                            } else {
                                "release"
                            }
                        ),
                    );
                    if self.loading.is_some() {
                        ui.spinner();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.loading.is_none(), GlowButton::new("Обновить"))
                        .clicked()
                    {
                        self.refresh(manager, data, ui.ctx());
                    }
                    if let Some(diag) = &self.snapshot {
                        if action(ui, "Скопировать диагностику", p).clicked() {
                            let report = diag.render_report(config);
                            ui.ctx().copy_text(report);
                            self.message = Some((true, "Диагностика скопирована в буфер обмена".into()));
                        }
                        if ui.neon_button("Сохранить отчёт…").clicked() {
                            if let Some(target) = file_dialog::save_file(
                                "Сохранить диагностику",
                                "hutr-diagnostics.txt",
                                "Text",
                                &["txt"],
                            ) {
                                let report = diag.render_report(config);
                                match std::fs::write(&target, report) {
                                    Ok(()) => {
                                        self.message = Some((
                                            true,
                                            format!("Отчёт сохранён: {}", target.display()),
                                        ));
                                    }
                                    Err(err) => {
                                        self.message = Some((false, err.to_string()));
                                    }
                                }
                            }
                        }
                    }
                });
                if let Some((ok, msg)) = &self.message {
                    ui.colored_label(if *ok { p.green } else { p.red }, msg);
                }
            });

            let Some(diag) = &self.snapshot else {
                p.card().inner_margin(18).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Сбор сведений о системе и хранилище…");
                    });
                });
                return;
            };

            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui, "Программа и установщик", 18.);
                Self::kv(ui, p, "Версия", &format!("{} ({})", diag.version, diag.build_profile));
                Self::kv(ui, p, "Целевой Chromium", &diag.target_chromium);
                Self::kv(ui, p, "Тип сборки / установщика", &diag.installer_kind);
                if let Some(detail) = &diag.installer_detail {
                    Self::kv(ui, p, "Расположение установки", detail);
                }
                Self::kv(ui, p, "Исполняемый файл", &diag.exe_path);
                Self::kv(
                    ui,
                    p,
                    "Встроенный Chromium",
                    diag.chromium_path
                        .as_deref()
                        .unwrap_or("Portable / не найден"),
                );
                Self::kv(
                    ui,
                    p,
                    "Системный Google Chrome",
                    diag.system_chrome_path.as_deref().unwrap_or("не найден"),
                );
                Self::kv(
                    ui,
                    p,
                    "HTTP API",
                    diag.api_origin.as_deref().unwrap_or("не запущен"),
                );
                Self::kv(
                    ui,
                    p,
                    "Сессии",
                    &format!(
                        "{} активных · {} свободных слотов",
                        diag.running_sessions, diag.available_slots
                    ),
                );
                let count = |k: &str| config[k].as_object().map(|m| m.len()).unwrap_or(0);
                Self::kv(
                    ui,
                    p,
                    "Данные в базе",
                    &format!(
                        "профилей: {}, пресетов: {}, прокси: {}, VPN: {}, расширений: {}",
                        count("profiles"),
                        count("presets"),
                        count("proxies"),
                        count("tunnels"),
                        count("extensions")
                    ),
                );
            });

            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui, "Операционная система и ресурсы", 18.);
                Self::kv(ui, p, "ОС", &diag.os_detail);
                Self::kv(ui, p, "Архитектура", diag.arch);
                Self::kv(ui, p, "Потоки CPU", &diag.cpu_threads.to_string());
                if let Some((avail, total)) = diag.ram {
                    let text = if avail > 0 {
                        format!(
                            "{} свободно из {}",
                            format_bytes(avail),
                            format_bytes(total)
                        )
                    } else {
                        format_bytes(total)
                    };
                    Self::kv(ui, p, "Оперативная память", &text);
                }
                if let Some((free, total)) = diag.data_disk {
                    Self::kv(
                        ui,
                        p,
                        "Диск каталога данных",
                        &format!(
                            "{} свободно из {}",
                            format_bytes(free),
                            format_bytes(total)
                        ),
                    );
                }
                if let Some((sys, (free, total))) = &diag.system_disk {
                    Self::kv(
                        ui,
                        p,
                        &format!("Системный диск ({sys})"),
                        &format!(
                            "{} свободно из {}",
                            format_bytes(*free),
                            format_bytes(*total)
                        ),
                    );
                }
            });

            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui, "Хранилище и размеры", 18.);
                Self::kv(
                    ui,
                    p,
                    "Основной каталог",
                    &format!("{} [{}]", diag.data_dir.display(), diag.data_source.label()),
                );
                if let Some(bp) = &diag.bootstrap_path {
                    Self::kv(ui, p, "Конфиг путей", &bp.display().to_string());
                }
                Self::kv(ui, p, "База hutr.db", &format_bytes(diag.db_bytes));
                ui.separator();
                for (cat, path, is_custom, (bytes, files)) in &diag.categories {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(cat.label());
                        ui.colored_label(
                            if *is_custom { p.accent } else { p.muted },
                            if *is_custom { "свой путь" } else { "по умолчанию" },
                        );
                        ui.colored_label(
                            p.muted,
                            format!("{} · {} файлов", format_bytes(*bytes), files),
                        );
                    });
                    ui.add(
                        Label::new(
                            RichText::new(path.display().to_string())
                                .monospace()
                                .size(11.5)
                                .color(p.muted),
                        )
                        .wrap(),
                    );
                }
            });

            p.card().inner_margin(18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui, "Журналы и диагностика", 18.);
                if let Some((log_file, size, tail)) = &diag.app_log {
                    let sz_text = size
                        .map(format_bytes)
                        .unwrap_or_else(|| "файл ещё не создан".into());
                    Self::kv(ui, p, "Лог приложения", &format!("{} ({sz_text})", log_file.display()));
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(log_file.is_file(), GlowButton::new("Открыть лог"))
                            .clicked()
                        {
                            if let Err(err) = open_in_file_manager(log_file) {
                                self.message = Some((false, err.to_string()));
                            }
                        }
                        if let Some(parent) = log_file.parent() {
                            if ui.neon_button("Открыть папку логов").clicked() {
                                if let Err(err) = open_in_file_manager(parent) {
                                    self.message = Some((false, err.to_string()));
                                }
                            }
                        }
                    });
                    if !tail.is_empty() {
                        ui.collapsing("Последние строки hutr.log", |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(tail.join("\n"))
                                        .monospace()
                                        .size(11.0)
                                        .color(p.muted),
                                )
                                .wrap(),
                            );
                        });
                    }
                }
                if let Some((setup_file, size)) = &diag.setup_log {
                    ui.separator();
                    let sz_text = size
                        .map(format_bytes)
                        .unwrap_or_else(|| "файл отсутствует".into());
                    Self::kv(
                        ui,
                        p,
                        "Лог установщика",
                        &format!("{} ({sz_text})", setup_file.display()),
                    );
                    if setup_file.is_file() && ui.neon_button("Открыть лог установщика").clicked() {
                        if let Err(err) = open_in_file_manager(setup_file) {
                            self.message = Some((false, err.to_string()));
                        }
                    }
                }
            });
        });
    }
}
