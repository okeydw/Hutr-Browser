#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod api;
mod chromium_prefs;
mod commands;
mod engine;
mod engines;
mod extensions;
mod homepage;
mod isolation;
mod launcher;
mod manager;
mod mcp;
mod media_import;
mod model;
mod organization;
#[cfg(windows)]
mod portable;
mod presets;
mod privacy;
mod profile_badge;
mod profile_import;
mod proxy;
mod request_editor;
mod scenario_inputs;
mod storage;
mod tunnel;
mod webdriver;
mod vault;
mod workspace;

use anyhow::{ensure, Context, Result};
use api::{authorized, App};
use manager::Manager;
use std::path::PathBuf;

#[cfg(test)]
#[path = "../tests/unit/modes.rs"]
mod mode_tests;

#[derive(PartialEq, Debug, Clone, Copy)]
enum Mode {
    Full,
    Window,
    Service,
    Stdio,
    DesktopStdio,
}

impl Mode {
    fn parse(headless: bool, args: impl Iterator<Item = String>) -> Result<Self> {
        let mut window_only = false;
        let mut service_only = headless;
        let mut stdio = false;
        let mut launcher = false;
        for arg in args {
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
        ensure!(!launcher || (stdio && !service_only), "Для --with-launcher нужен --serve-stdio без фонового режима");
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
    file.write_all(include_bytes!("../sdk/python/hutr.py"))?;
    file.flush()?;
    Ok(())
}

async fn wait_for_parent() -> Result<()> {
    let (done, ended) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("hutr-stdin".into())
        .spawn(move || {
            let _ = done.send(std::io::copy(
                &mut std::io::stdin().lock(),
                &mut std::io::sink(),
            ));
        })?;
    tokio::select! {
        result = ended => { result??; }
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}

fn data_directory(executable: &std::path::Path, override_dir: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = override_dir {
        return Ok(path);
    }
    let folder = executable
        .parent()
        .context("Не удалось определить папку Hutr")?;
    let marker = folder.join("hutr.portable");
    if marker.try_exists()? {
        ensure!(marker.is_file(), "hutr.portable должен быть файлом");
        return Ok(folder.join("Data"));
    }
    dirs::data_local_dir()
        .map(|path| path.join("hutr-browser"))
        .context("Не удалось определить каталог данных")
}

fn main() -> Result<()> {
    #[cfg(all(windows, not(debug_assertions), not(test)))]
    let desktop = {
        use windows_sys::Win32::System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
        };
        let desktop = std::env::var("HUTR_HEADLESS").as_deref() != Ok("1")
            && std::env::args_os().skip(1).all(|arg| arg == "--no-api" || arg == "--with-api");
        if !desktop && unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.is_null() {
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
        }
        desktop
    };
    let result = run();
    #[cfg(all(windows, not(debug_assertions), not(test)))]
    if let Err(error) = &result {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        if desktop {
            let message: Vec<u16> = format!("{error:#}").encode_utf16().chain([0]).collect();
            unsafe {
                MessageBoxW(std::ptr::null_mut(), message.as_ptr(), windows_sys::w!("Hutr"), MB_OK | MB_ICONERROR);
            }
        }
    }
    result
}

#[tokio::main]
async fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("--export-python-sdk")) {
        let path = args.next().context("Укажите путь к новому файлу hutr.py")?;
        ensure!(
            args.next().is_none(),
            "Ожидается один путь к файлу Python SDK"
        );
        return export_python_sdk(std::path::Path::new(&path));
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("--import-isolated-image")) {
        let archive = args.next().context("Укажите путь к OCI-архиву Chromium")?;
        ensure!(args.next().is_none(), "Ожидается один путь к OCI-архиву");
        return isolation::import_image(std::path::Path::new(&archive)).await;
    }
    if std::env::args().any(|arg| arg == "--check-isolation") {
        isolation::check_environment().await?;
        println!("Предварительная проверка компонентов изолированной среды пройдена.");
        return Ok(());
    }
    let chromium = manager::Chromium::detect()?;
    if std::env::args().any(|arg| arg == "--engine-path") {
        println!("{}", chromium.binary().await?.display());
        return chromium.close().await;
    }
    let executable = std::env::current_exe()?;
    let override_dir = std::env::var_os("HUTR_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| match &chromium {
            #[cfg(windows)]
            manager::Chromium::Portable(_) => Some(executable.with_file_name("Data")),
            _ => None,
        });
    let data = data_directory(&executable, override_dir)?;
    let data = std::path::absolute(data)?;
    if command.as_deref() == Some(std::ffi::OsStr::new("--mcp")) {
        ensure!(args.next().is_none(), "Для --mcp дополнительные аргументы не нужны");
        return mcp::serve(&data);
    }
    let headless = std::env::var("HUTR_HEADLESS").as_deref() == Ok("1");
    let mode = Mode::parse(headless, std::env::args().skip(1))?;
    let capacity = std::env::var("HUTR_MAX_PROFILES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(5);
    ensure!(
        (1..=50).contains(&capacity),
        "HUTR_MAX_PROFILES должен быть между 1 и 50"
    );
    let desktop = matches!(mode, Mode::Full | Mode::Window | Mode::DesktopStdio);
    let manager = Manager::open_with_launcher(data.clone(), chromium.clone(), headless, capacity, desktop)?;
    let server = if mode == Mode::Window {
        None
    } else {
        Some(api::start(manager.clone(), &data).await?)
    };
    let monitor = tokio::spawn(manager.clone().monitor());
    let result = match mode {
        Mode::Service => tokio::signal::ctrl_c().await.map_err(anyhow::Error::from),
        Mode::Stdio => wait_for_parent().await,
        Mode::Full | Mode::Window | Mode::DesktopStdio => launcher::run(manager.clone(), &data, mode == Mode::DesktopStdio),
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
