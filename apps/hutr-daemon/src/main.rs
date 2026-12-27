use anyhow::{Context, Result, ensure};
use hutr_core::paths::data_directory;
use hutr_launcher::{Chromium, Manager, api, isolation, wait_for_parent};
use std::path::{Path, PathBuf};

#[derive(PartialEq, Debug, Clone, Copy)]
enum Mode {
    Service,
    Stdio,
}

impl Mode {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self> {
        let mut stdio = false;
        for arg in args {
            match arg.as_str() {
                "--serve-only" => (),
                "--serve-stdio" => stdio = true,
                _ => anyhow::bail!("Неизвестный параметр запуска: {arg}"),
            }
        }
        Ok(if stdio { Self::Stdio } else { Self::Service })
    }
}

fn export_python_sdk(path: &Path) -> Result<()> {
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

fn print_help() {
    println!(
        "hutr-daemon {}\n\
Использование:\n  \
  hutr-daemon [--serve-only | --serve-stdio]\n  \
  hutr-daemon --mcp\n  \
  hutr-daemon --engine-path\n  \
  hutr-daemon --check-isolation\n  \
  hutr-daemon --import-isolated-image <oci-archive>\n  \
  hutr-daemon --export-python-sdk <new-hutr.py>\n  \
  hutr-daemon --version\n  \
  hutr-daemon --help",
        env!("CARGO_PKG_VERSION")
    );
}

async fn shutdown_signal() -> Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {
            res = tokio::signal::ctrl_c() => res.map_err(anyhow::Error::from),
            _ = term.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await.map_err(anyhow::Error::from)
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    match command.as_deref().and_then(|s| s.to_str()) {
        Some("--help" | "-h") => {
            print_help();
            return Ok(());
        }
        Some("--version" | "-V") => {
            println!("hutr-daemon {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--export-python-sdk") => {
            let path = args.next().context("Укажите путь к новому файлу hutr.py")?;
            ensure!(
                args.next().is_none(),
                "Ожидается один путь к файлу Python SDK"
            );
            return export_python_sdk(Path::new(&path));
        }
        Some("--mcp") => {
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
        _ => (),
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run_async(command, args))
}

async fn run_async(command: Option<std::ffi::OsString>, mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    match command.as_deref().and_then(|s| s.to_str()) {
        Some("--import-isolated-image") => {
            let archive = args.next().context("Укажите путь к OCI-архиву Chromium")?;
            ensure!(args.next().is_none(), "Ожидается один путь к OCI-архиву");
            return isolation::import_image(Path::new(&archive)).await;
        }
        Some("--check-isolation") => {
            isolation::check_environment().await?;
            println!("Предварительная проверка компонентов изолированной среды пройдена.");
            return Ok(());
        }
        _ => (),
    }
    let chromium = Chromium::detect()?;
    if command.as_deref().and_then(|s| s.to_str()) == Some("--engine-path") {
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
    let data = std::path::absolute(data_directory(&executable, override_dir)?)?;
    let mode = Mode::parse(std::env::args().skip(1))?;
    let headless = std::env::var("HUTR_HEADLESS").as_deref() != Ok("0");
    let capacity = std::env::var("HUTR_MAX_PROFILES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(5);
    ensure!(
        (1..=50).contains(&capacity),
        "HUTR_MAX_PROFILES должен быть между 1 и 50"
    );
    let manager =
        Manager::open_with_launcher(data.clone(), chromium.clone(), headless, capacity, false)?;
    let server = api::start(manager.clone(), &data).await?;
    let monitor = tokio::spawn(manager.clone().monitor());
    let result = match mode {
        Mode::Service => shutdown_signal().await,
        Mode::Stdio => wait_for_parent().await,
    };
    manager.begin_shutdown();
    let stopped = server.shutdown().await;
    monitor.abort();
    let _ = monitor.await;
    manager.shutdown().await;
    drop(manager);
    result.and(stopped).and(chromium.close().await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parsing_supports_service_and_stdio() {
        assert_eq!(Mode::parse(std::iter::empty()).unwrap(), Mode::Service);
        assert_eq!(
            Mode::parse(["--serve-only".into()].into_iter()).unwrap(),
            Mode::Service
        );
        assert_eq!(
            Mode::parse(["--serve-stdio".into()].into_iter()).unwrap(),
            Mode::Stdio
        );
        assert!(Mode::parse(["--no-api".into()].into_iter()).is_err());
        assert!(Mode::parse(["--with-launcher".into()].into_iter()).is_err());
    }

    #[test]
    fn export_python_sdk_creates_new_file_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("hutr.py");
        export_python_sdk(&target)?;
        assert_eq!(
            std::fs::read(&target)?,
            include_bytes!("../../../sdk/python/hutr.py")
        );
        assert!(export_python_sdk(&target).is_err());
        Ok(())
    }
}
