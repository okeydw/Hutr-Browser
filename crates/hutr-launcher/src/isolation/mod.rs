use anyhow::{bail, Context, Result};

pub mod vm;
pub mod vm_packages;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use std::{process::{Output, Stdio}, time::Duration};
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use tokio::{process::Command, time::timeout};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
const PROBE: &str = include_str!("probe.sh");

pub(crate) mod bundle;
pub(crate) mod relay;
const LAUNCHER: &str = "/usr/lib/hutr/isolated-session.py";
const IMPORTER: &str = "/usr/lib/hutr/import-isolated-image.py";

#[cfg(windows)]
fn wsl_executable() -> Result<std::path::PathBuf> {
    let system = std::env::var_os("SystemRoot").context("Не задан системный каталог Windows")?;
    Ok(std::path::PathBuf::from(system).join("System32").join("wsl.exe"))
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
async fn run(command: &mut Command) -> Result<Output> {
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    command.kill_on_drop(true).stdin(Stdio::null()).stderr(Stdio::null());
    timeout(Duration::from_secs(30), command.output()).await
        .context("Истекло время проверки изолированной среды")?
        .context("Не удалось запустить проверку изолированной среды")
}

#[cfg(any(windows, test))]
fn distro_version(data: &[u8]) -> Option<u32> {
    let listing = if data.starts_with(&[0xff, 0xfe]) || data.contains(&0) {
        let pairs = data.chunks_exact(2);
        if !pairs.remainder().is_empty() { return None; }
        String::from_utf16(&pairs.map(|v| u16::from_le_bytes([v[0], v[1]])).collect::<Vec<_>>()).ok()?
    } else {
        std::str::from_utf8(data).ok()?.to_owned()
    };
    listing.trim_start_matches('\u{feff}').lines().find_map(|line| {
        let line = line.trim().trim_start_matches('*').trim();
        let mut fields = line.split_whitespace();
        if !fields.next()?.eq_ignore_ascii_case("Hutr-Runtime") { return None; }
        fields.last()?.parse().ok()
    })
}

#[cfg(windows)]
async fn host_probe() -> Result<Output> {
    let wsl = wsl_executable()?;
    let listing = run(Command::new(&wsl).args(["--list", "--verbose"])).await
        .context("Не удалось получить список дистрибутивов WSL. Проверьте установку WSL 2")?;
    if !listing.status.success() { bail!("WSL не предоставил список дистрибутивов. Проверьте установку WSL 2"); }
    match distro_version(&listing.stdout) {
        Some(2) => {}
        Some(_) => bail!("Для дистрибутива Hutr-Runtime требуется WSL 2"),
        None => bail!("Изолированная среда Hutr-Runtime не зарегистрирована в WSL 2"),
    }
    let probe = PROBE.replace('\r', "");
    run(Command::new(wsl).env_remove("WSLENV").args([
        "--distribution","Hutr-Runtime","--user","hutr","--cd","/","--exec",
        "/usr/bin/env","-i","HOME=/home/hutr","/bin/sh","-c", &probe, "hutr-probe", "wsl"
    ])).await
}

#[cfg(windows)]
async fn runtime_command(script: &str) -> Result<std::process::Command> {
    check_environment().await?;
    let wsl = wsl_executable()?;
    let activate = r#"/usr/bin/systemctl start hutr-containerd.service || { echo 'Hutr isolated session: не удалось запустить hutr-containerd' >&2; exit 1; }
exec /usr/bin/setpriv --reuid=hutr --regid=hutr --init-groups -- "$@""#;
    let ready = r#"n=0
until /usr/bin/ctr --address /home/hutr/.local/run/hutr/containerd.sock --connect-timeout 1s --timeout 2s version >/dev/null 2>&1; do
    n=$((n + 1))
    if [ "$n" -ge 20 ]; then echo 'Hutr isolated session: containerd не отвечает' >&2; exit 1; fi
    sleep 0.2
done
exec /usr/bin/python3 -ESB "$@""#;
    let mut command = std::process::Command::new(wsl);
    use std::os::windows::process::CommandExt;
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    command.env_remove("WSLENV").args([
        "--distribution", "Hutr-Runtime", "--user", "root", "--cd", "/", "--exec",
        "/usr/bin/env", "-i", "PATH=/usr/sbin:/usr/bin:/sbin:/bin", "/bin/sh", "-ec", activate, "hutr-start",
        "/usr/bin/env", "-i", "HOME=/home/hutr", "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
        "WAYLAND_DISPLAY=/mnt/wslg/runtime-dir/wayland-0",
        "/bin/sh", "-ec", ready, "hutr-ready", script,
    ]);
    Ok(command)
}

#[cfg(target_os = "linux")]
async fn runtime_command(script: &str) -> Result<std::process::Command> {
    check_environment().await?;
    let mut command = std::process::Command::new("/usr/bin/python3");
    command.env_clear().env("HOME", dirs::home_dir().context("Не удалось определить домашний каталог")?)
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").current_dir("/")
        .args(["-ESB", script]);
    if script == LAUNCHER {
        for key in ["WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DISPLAY", "XAUTHORITY"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
    }
    Ok(command)
}

#[cfg(any(target_os = "macos", test))]
const LIMA_INSTANCE: &str = "hutr-runtime";

#[cfg(any(target_os = "macos", test))]
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(any(target_os = "macos", test))]
fn lima_instance_status(data: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(data).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    let find_status = |entry: &serde_json::Value| -> Option<String> {
        if entry.get("name")?.as_str()?.eq_ignore_ascii_case(LIMA_INSTANCE) {
            return entry.get("status")?.as_str().map(str::to_owned);
        }
        None
    };
    if text.starts_with('[') {
        let items: Vec<serde_json::Value> = serde_json::from_str(text).ok()?;
        return items.iter().find_map(find_status);
    }
    text.lines().find_map(|line| {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let entry: serde_json::Value = serde_json::from_str(line).ok()?;
        find_status(&entry)
    })
}

#[cfg(target_os = "macos")]
fn limactl_executable() -> Result<std::path::PathBuf> {
    if let Some(binary) = std::env::var_os("HUTR_LIMACTL")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Ok(binary);
    }
    for candidate in [
        "/opt/homebrew/bin/limactl",
        "/usr/local/bin/limactl",
        "/opt/local/bin/limactl",
        "/usr/bin/limactl",
    ] {
        let path = std::path::PathBuf::from(candidate);
        if path.is_file() {
            return Ok(path);
        }
    }
    bail!("Не найден Lima (limactl). Установите Lima (brew install lima) и настройте среду scripts/install-macos-runtime.sh")
}

#[cfg(target_os = "macos")]
async fn host_probe() -> Result<Output> {
    let limactl = limactl_executable()?;
    let listing = run(Command::new(&limactl).args(["--tty=false", "list", "--json"]))
        .await
        .context("Не удалось получить список сред Lima")?;
    if !listing.status.success() {
        bail!("Lima не предоставила список виртуальных машин");
    }
    match lima_instance_status(&listing.stdout) {
        None => bail!("Изолированная среда hutr-runtime не зарегистрирована в Lima. Запустите scripts/install-macos-runtime.sh"),
        Some(status) if !status.eq_ignore_ascii_case("Running") => {
            let started = timeout(
                Duration::from_secs(180),
                Command::new(&limactl)
                    .kill_on_drop(true)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .args(["--tty=false", "start", LIMA_INSTANCE])
                    .output(),
            )
            .await
            .context("Истекло время запуска виртуальной машины Lima hutr-runtime")?
            .context("Не удалось запустить виртуальную машину Lima hutr-runtime")?;
            if !started.status.success() {
                bail!("Не удалось запустить среду hutr-runtime в Lima");
            }
        }
        Some(_) => {}
    }
    let quoted_probe = sh_quote(PROBE);
    run(Command::new(limactl).args([
        "--tty=false",
        "shell",
        "--workdir",
        "/",
        LIMA_INSTANCE,
        "--",
        "sudo",
        "-n",
        "-u",
        "hutr",
        "/usr/bin/env",
        "-i",
        "HOME=/home/hutr",
        "/bin/sh",
        "-c",
        &quoted_probe,
        "hutr-probe",
        "lima",
    ]))
    .await
}

#[cfg(target_os = "macos")]
async fn runtime_command(script: &str) -> Result<std::process::Command> {
    check_environment().await?;
    let limactl = limactl_executable()?;
    let activate = r#"/usr/bin/systemctl start hutr-containerd.service || { echo 'Hutr isolated session: не удалось запустить hutr-containerd' >&2; exit 1; }
exec /usr/bin/setpriv --reuid=hutr --regid=hutr --init-groups -- "$@""#;
    let ready = r#"n=0
until /usr/bin/ctr --address /home/hutr/.local/run/hutr/containerd.sock --connect-timeout 1s --timeout 2s version >/dev/null 2>&1; do
    n=$((n + 1))
    if [ "$n" -ge 20 ]; then echo 'Hutr isolated session: containerd не отвечает' >&2; exit 1; fi
    sleep 0.2
done
exec /usr/bin/python3 -ESB "$@""#;
    let mut command = std::process::Command::new(limactl);
    command.env_clear();
    for key in ["HOME", "USER", "LOGNAME", "TMPDIR", "LIMA_HOME", "SSH_AUTH_SOCK"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command.env(
        "PATH",
        "/opt/homebrew/bin:/usr/local/bin:/opt/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
    );
    let quoted_activate = sh_quote(activate);
    let quoted_ready = sh_quote(ready);
    let quoted_script = sh_quote(script);
    command.args([
        "--tty=false",
        "shell",
        "--workdir",
        "/",
        LIMA_INSTANCE,
        "--",
        "sudo",
        "-n",
        "/usr/bin/env",
        "-i",
        "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
        "/bin/sh",
        "-ec",
        &quoted_activate,
        "hutr-start",
        "/usr/bin/env",
        "-i",
        "HOME=/home/hutr",
        "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
    ]);
    if script == LAUNCHER {
        if let Ok(display) = std::env::var("DISPLAY") {
            if display.starts_with(':')
                && display
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'-' | b'_'))
            {
                command.arg(format!("DISPLAY={display}"));
            }
        }
    }
    command.args([
        "/bin/sh",
        "-ec",
        &quoted_ready,
        "hutr-ready",
        &quoted_script,
    ]);
    Ok(command)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
async fn runtime_command(_: &str) -> Result<std::process::Command> {
    bail!("Изолированная среда поддерживается на Windows, macOS и Linux")
}

pub async fn session_command(id: uuid::Uuid) -> Result<std::process::Command> {
    let mut command = runtime_command(LAUNCHER).await?;
    command.arg("--profile").arg(id.to_string());
    Ok(command)
}

pub async fn import_image(path: &std::path::Path) -> Result<()> {
    let archive = std::fs::File::open(path).context("Не удалось открыть OCI-архив Chromium")?;
    anyhow::ensure!(archive.metadata()?.is_file(), "Требуется обычный файл OCI-архива");
    let mut command = tokio::process::Command::from(runtime_command(IMPORTER).await?);
    let status = command.stdin(archive).kill_on_drop(true).status().await.context("Не удалось вызвать импорт образа")?;
    anyhow::ensure!(status.success(), "Импорт OCI-образа Chromium завершился ошибкой");
    Ok(())
}

#[cfg(target_os = "linux")]
async fn host_probe() -> Result<Output> {
    run(Command::new("/bin/sh").env_clear().args(["-c", PROBE])).await
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub async fn check_environment() -> Result<()> {
    let result = host_probe().await?;
    match result.status.code() {
        Some(0) if result.stdout == b"hutr-rootless-probe-v1" => Ok(()),
        Some(10) => bail!("Изолированная среда должна работать от обычного пользователя"),
        Some(11) => {
            let tool = std::str::from_utf8(&result.stdout).unwrap_or("");
            let required = ["containerd", "runc", "rootlesskit", "slirp4netns", "newuidmap", "newgidmap", "unshare"];
            if required.contains(&tool) { bail!("В изолированной среде отсутствует {tool}"); }
            bail!("Отсутствуют компоненты изолированной среды")
        }
        Some(12) => bail!("Для изолированной среды требуется cgroup v2"),
        Some(13) => bail!("Для пользователя среды нужны диапазоны из 65536 ID в /etc/subuid и /etc/subgid"),
        Some(14) => bail!("Ядро не разрешило создание пользовательского пространства имён"),
        Some(15) => bail!("В Hutr-Runtime требуется systemd и установленная служба hutr-containerd.service"),
        Some(16) => bail!("Требуется Hutr-Runtime с Python 3 и программами запуска и импорта из /usr/lib/hutr"),
        _ => bail!("Не удалось подтвердить готовность компонентов изолированной среды"),
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub async fn check_environment() -> Result<()> {
    bail!("Изолированная среда поддерживается на Windows, macOS и Linux")
}

#[cfg(test)]
#[path = "../../../../tests/unit/isolation.rs"]
mod tests;
