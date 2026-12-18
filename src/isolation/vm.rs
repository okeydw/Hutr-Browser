use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::{io::AsyncReadExt, process::Command, sync::oneshot};

fn arguments(online: bool, memory: u32, cores: u32) -> Result<Vec<String>> {
    ensure!(
        cfg!(target_arch = "x86_64"),
        "Для гостевого образа требуется x86-64"
    );
    ensure!(
        matches!(memory, 4096 | 6144 | 8192) && matches!(cores, 2 | 4),
        "Неверные ресурсы VM"
    );
    let accelerator = if cfg!(windows) { "whpx" } else { "kvm" };
    let mut args: Vec<String> = [
        "-name",
        "Hutr - Chromium",
        "-nodefaults",
        "-no-user-config",
        "-no-reboot",
        "-machine",
        "q35",
        "-accel",
        accelerator,
        "-monitor",
        "none",
        "-serial",
        "stdio",
        "-display",
        "sdl,gl=off",
        "-vga",
        "std",
        "-kernel",
        "vmlinuz",
        "-initrd",
        "guest.cpio.gz",
        "-append",
        "console=ttyS0 quiet loglevel=3 panic=1 rdinit=/init",
        "-nic",
        if online {
            "user,model=virtio-net-pci"
        } else {
            "none"
        },
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend([
        "-m".into(),
        memory.to_string(),
        "-smp".into(),
        cores.to_string(),
    ]);
    #[cfg(windows)]
    args.extend(["-L".into(), "share".into()]);
    #[cfg(target_os = "linux")]
    args.extend([
        "-sandbox".into(),
        "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny".into(),
    ]);
    Ok(args)
}

fn command(root: &Path) -> Result<Command> {
    ensure!(
        root.join("vmlinuz").is_file() && root.join("guest.cpio.gz").is_file(),
        "Установите пакеты VM в настройках изоляции."
    );
    let binary = if cfg!(windows) {
        root.join("qemu-system-x86_64.exe")
    } else {
        PathBuf::from("/usr/bin/qemu-system-x86_64")
    };
    ensure!(binary.is_file(), "Нет QEMU с графическим интерфейсом");
    #[cfg(target_os = "linux")]
    ensure!(
        Path::new("/dev/kvm").exists(),
        "Нет доступа к KVM. Проверьте /dev/kvm"
    );
    let mut cmd = Command::new(binary);
    cmd.current_dir(root)
        .kill_on_drop(true)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for name in [
        "SystemRoot",
        "SystemDrive",
        "ProgramData",
        "WINDIR",
        "TEMP",
        "TMP",
        "DISPLAY",
        "XAUTHORITY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "HOME",
        "LANG",
        "USER",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    #[cfg(windows)]
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    Ok(cmd)
}

pub(crate) async fn run(
    base: PathBuf,
    online: bool,
    memory: u32,
    cores: u32,
    mut stop: oneshot::Receiver<()>,
    ready: impl FnOnce(),
) -> Result<()> {
    let args = arguments(online, memory, cores)?;
    let root = tokio::task::spawn_blocking(move || super::vm_packages::ready(&base)).await??;
    if !matches!(stop.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
        return Ok(());
    }
    let mut child = command(&root)?
        .args(args)
        .spawn()
        .context("Не удалось запустить QEMU")?;
    let mut serial = child.stdout.take().context("Недоступен статус VM")?;
    let mut block = [0; 4096];
    let mut tail = Vec::new();
    let mut notify = Some(ready);
    let startup = tokio::time::sleep(std::time::Duration::from_secs(120));
    tokio::pin!(startup);
    let mut eof = false;
    let marker = b"HUTR_CHROMIUM_READY";
    loop {
        tokio::select! {
            _ = &mut startup, if notify.is_some() => {
                child.kill().await?;
                anyhow::bail!("Гостевой Chromium не запустился за две минуты")
            }
            _ = &mut stop => {
                child.kill().await?;
                return Ok(());
            }
            status = child.wait() => {
                ensure!(status?.success() && notify.is_none(),
                    "Гость остановился. Проверьте образ и доступность аппаратного ускорения {}", if cfg!(windows) {"WHPX"} else {"KVM"});
                return Ok(());
            }
            result = serial.read(&mut block), if !eof => {
                let n = result?;
                eof = n == 0;
                if notify.is_some() {
                    tail.extend_from_slice(&block[..n]);
                    if tail.windows(marker.len()).any(|part| part == marker) {
                        if let Some(f) = notify.take() { f(); }
                    }
                    tail.drain(..tail.len().saturating_sub(marker.len()));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/virtual_machine.rs"]
mod tests;
