#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

use anyhow::{Context, Result, ensure};
use hutr_core::paths::data_directory;
use hutr_launcher::{Chromium, Manager, api, isolation, wait_for_parent};
use std::path::PathBuf;

#[cfg(test)]
#[path = "../../../tests/unit/modes.rs"]
mod mode_tests;

#[derive(PartialEq, Debug, Clone, Copy)]
enum Mode {
    Full,
    Window,
    Service,
    Stdio,
    DesktopStdio,
}

fn is_macos_launch_arg(arg: &std::ffi::OsStr) -> bool {
    arg.to_str().is_some_and(|s| s.starts_with("-psn_"))
}

fn filtered_args_os() -> Vec<std::ffi::OsString> {
    std::env::args_os()
        .skip(1)
        .filter(|arg| !is_macos_launch_arg(arg))
        .collect()
}

fn log_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|h| h.join("Library/Logs/Hutr Browser/hutr.log"))
    }
    #[cfg(windows)]
    {
        dirs::data_local_dir().map(|d| d.join("hutr-browser").join("hutr.log"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        dirs::state_dir()
            .or_else(dirs::data_local_dir)
            .map(|d| d.join("hutr-browser").join("hutr.log"))
    }
}

fn append_log(message: &str) {
    use std::io::Write;
    let Some(path) = log_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let truncate = std::fs::metadata(&path)
        .map(|m| m.len() > 2 * 1024 * 1024)
        .unwrap_or(false);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    if let Ok(mut file) = opts.open(&path) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[{ts}] {message}");
    }
}

#[cfg(target_os = "macos")]
fn show_macos_error(message: &str) {
    let escaped = message.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display dialog \"{escaped}\" with title \"Hutr Browser\" buttons {{\"OK\"}} default button \"OK\" with icon stop"
    );
    let _ = std::process::Command::new("osascript")
        .args(["-e", &script])
        .status();
}

impl Mode {
    fn parse(headless: bool, args: impl Iterator<Item = String>) -> Result<Self> {
        let mut window_only = false;
        let mut service_only = headless;
        let mut stdio = false;
        let mut launcher = false;
        for arg in args {
            if arg.starts_with("-psn_") {
                continue;
            }
            match arg.as_str() {
                "--no-api" => window_only = true,
                "--serve-only" => service_only = true,
                "--serve-stdio" => stdio = true,
                "--with-launcher" => launcher = true,
                "--with-api" => (),
                _ => anyhow::bail!("Неизвестный параметр запуска: {arg}"),
            }
        }
        ensure!(
            !(window_only && (service_only || stdio)),
            "Для работы Hutr нужно окно или API"
        );
        ensure!(
            !launcher || (stdio && !service_only),
            "Для --with-launcher нужен --serve-stdio без фонового режима"
        );
        Ok(if launcher {
            Self::DesktopStdio
        } else if window_only {
            Self::Window
        } else if stdio {
            Self::Stdio
        } else if service_only {
            Self::Service
        } else {
            Self::Full
        })
    }
}

fn export_python_sdk(path: &std::path::Path) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .context("Не удалось создать файл Python SDK. Укажите новый путь")?;
    file.write_all(include_bytes!("../../../sdk/python/hutr.py"))?;
    file.flush()?;
    Ok(())
}

fn main() -> Result<()> {
    let args = filtered_args_os();
    let desktop = std::env::var("HUTR_HEADLESS").as_deref() != Ok("1")
        && args.iter().all(|arg| arg == "--no-api" || arg == "--with-api");
    let panic_desktop = desktop;
    std::panic::set_hook(Box::new(move |info| {
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_owned()
        };
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_owned());
        let msg = format!("PANIC at {loc}: {payload}");
        append_log(&msg);
        eprintln!("{msg}");
        #[cfg(target_os = "macos")]
        if panic_desktop {
            let log_hint = log_path()
                .map(|p| format!("\n\nЛог: {}", p.display()))
                .unwrap_or_default();
            show_macos_error(&format!("{msg}{log_hint}"));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = panic_desktop;
    }));
    #[cfg(all(windows, not(debug_assertions), not(test)))]
    {
        use windows_sys::Win32::System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
        };
        if !desktop && unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.is_null() {
            unsafe {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
    if desktop {
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let arg_text = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        append_log(&format!(
            "start version={} os={} arch={} exe={} args={}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            exe,
            arg_text
        ));
    }
    let result = run(args);
    if let Err(error) = &result {
        let text = format!("{error:#}");
        append_log(&format!("ERROR: {text}"));
        #[cfg(all(windows, not(debug_assertions), not(test)))]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
            if desktop {
                let log_hint = log_path()
                    .map(|p| format!("\n\nЛог: {}", p.display()))
                    .unwrap_or_default();
                let message: Vec<u16> = format!("{text}{log_hint}")
                    .encode_utf16()
                    .chain([0])
                    .collect();
                unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        message.as_ptr(),
                        windows_sys::w!("Hutr"),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
        }
        #[cfg(target_os = "macos")]
        if desktop {
            let log_hint = log_path()
                .map(|p| format!("\n\nЛог: {}", p.display()))
                .unwrap_or_default();
            show_macos_error(&format!("{text}{log_hint}"));
        }
        #[cfg(not(all(windows, not(debug_assertions), not(test))))]
        eprintln!("{text}");
    }
    result
}

fn run(raw_args: Vec<std::ffi::OsString>) -> Result<()> {
    let mut args = raw_args.clone().into_iter();
    let command = args.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("--export-python-sdk")) {
        let path = args.next().context("Укажите путь к новому файлу hutr.py")?;
        ensure!(
            args.next().is_none(),
            "Ожидается один путь к файлу Python SDK"
        );
        return export_python_sdk(std::path::Path::new(&path));
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("--mcp")) {
        ensure!(
            args.next().is_none(),
            "Для --mcp дополнительные аргументы не нужны"
        );
        let chromium = Chromium::detect()?;
        let executable = std::env::current_exe()?;
        let override_dir = std::env::var_os("HUTR_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| match &chromium {
                #[cfg(windows)]
                Chromium::Portable(_) => Some(executable.with_file_name("Data")),
                _ => None,
            });
        let data = std::path::absolute(data_directory(&executable, override_dir)?)?;
        return hutr_mcp::serve(&data);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run_async(raw_args))
}

async fn run_async(raw_args: Vec<std::ffi::OsString>) -> Result<()> {
    let mut args = raw_args.iter().cloned();
    let command = args.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("--import-isolated-image")) {
        let archive = args.next().context("Укажите путь к OCI-архиву Chromium")?;
        ensure!(args.next().is_none(), "Ожидается один путь к OCI-архиву");
        return isolation::import_image(std::path::Path::new(&archive)).await;
    }
    if raw_args.iter().any(|arg| arg == "--check-isolation") {
        isolation::check_environment().await?;
        println!("Предварительная проверка компонентов изолированной среды пройдена.");
        return Ok(());
    }
    let chromium = Chromium::detect()?;
    if raw_args.iter().any(|arg| arg == "--engine-path") {
        println!("{}", chromium.binary().await?.display());
        return chromium.close().await;
    }
    let executable = std::env::current_exe()?;
    let override_dir = std::env::var_os("HUTR_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| match &chromium {
            #[cfg(windows)]
            Chromium::Portable(_) => Some(executable.with_file_name("Data")),
            _ => None,
        });
    let data = data_directory(&executable, override_dir)?;
    let data = std::path::absolute(data)?;
    let headless = std::env::var("HUTR_HEADLESS").as_deref() == Ok("1");
    let string_args: Vec<String> = raw_args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mode = Mode::parse(headless, string_args.into_iter())?;
    let capacity = std::env::var("HUTR_MAX_PROFILES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(5);
    ensure!(
        (1..=50).contains(&capacity),
        "HUTR_MAX_PROFILES должен быть между 1 и 50"
    );
    let desktop = matches!(mode, Mode::Full | Mode::Window | Mode::DesktopStdio);
    let manager =
        Manager::open_with_launcher(data.clone(), chromium.clone(), headless, capacity, desktop)?;
    let server = if mode == Mode::Window {
        None
    } else {
        Some(api::start(manager.clone(), &data).await?)
    };
    let monitor = tokio::spawn(manager.clone().monitor());
    let result = match mode {
        Mode::Service => tokio::signal::ctrl_c().await.map_err(anyhow::Error::from),
        Mode::Stdio => wait_for_parent().await,
        Mode::Full | Mode::Window | Mode::DesktopStdio => {
            hutr_ui::run(manager.clone(), &data, mode == Mode::DesktopStdio)
        }
    };
    manager.begin_shutdown();
    let stopped = match server {
        Some(server) => server.shutdown().await,
        None => Ok(()),
    };
    monitor.abort();
    let _ = monitor.await;
    manager.shutdown().await;
    drop(manager);
    result.and(stopped).and(chromium.close().await)
}
