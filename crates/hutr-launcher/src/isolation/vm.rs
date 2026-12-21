use anyhow::{Context, Result, bail, ensure};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::{io::AsyncReadExt, process::Command, sync::oneshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestArch {
    X86_64,
    Aarch64,
}

pub fn detect_guest_arch(root: &Path) -> Result<(GuestArch, &'static str)> {
    if root.join("vmlinuz-arm64").is_file() && root.join("guest.cpio.gz").is_file() {
        return Ok((GuestArch::Aarch64, "vmlinuz-arm64"));
    }
    let kernel = root.join("vmlinuz");
    ensure!(
        kernel.is_file() && root.join("guest.cpio.gz").is_file(),
        "Установите пакеты VM в настройках изоляции."
    );
    let mut header = vec![0u8; 520];
    let mut file = std::fs::File::open(&kernel)?;
    let n = file.read(&mut header)?;
    header.truncate(n);
    if header.len() >= 0x3c && &header[0x38..0x3c] == b"ARM\x64" {
        return Ok((GuestArch::Aarch64, "vmlinuz"));
    }
    Ok((GuestArch::X86_64, "vmlinuz"))
}

fn same_architecture(host_arch: &str, guest_arch: GuestArch) -> bool {
    (host_arch == "x86_64" && guest_arch == GuestArch::X86_64)
        || (host_arch == "aarch64" && guest_arch == GuestArch::Aarch64)
}

fn arguments_for(
    host_os: &str,
    host_arch: &str,
    guest_arch: GuestArch,
    kernel: &str,
    online: bool,
    memory: u32,
    cores: u32,
) -> Result<Vec<String>> {
    ensure!(
        matches!(host_arch, "x86_64" | "aarch64"),
        "Для гостевого образа требуется x86-64 или ARM64"
    );
    ensure!(
        matches!(memory, 4096 | 6144 | 8192) && matches!(cores, 2 | 4),
        "Неверные ресурсы VM"
    );
    let same_arch = same_architecture(host_arch, guest_arch);
    if host_os == "windows" && !same_arch {
        bail!("На Windows x64 поддерживаются только образы x86-64");
    }
    let accelerator = if !same_arch {
        "tcg,thread=multi,tb-size=512"
    } else if host_os == "windows" {
        "whpx"
    } else if host_os == "macos" {
        "hvf"
    } else {
        "kvm"
    };
    let display = if host_os == "macos" {
        "cocoa"
    } else {
        "sdl,gl=off"
    };
    let mut args: Vec<String> = [
        "-name",
        "Hutr - Chromium",
        "-nodefaults",
        "-no-user-config",
        "-no-reboot",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    match guest_arch {
        GuestArch::Aarch64 => {
            args.extend(
                [
                    "-machine",
                    "virt",
                    "-cpu",
                    if same_arch { "host" } else { "max" },
                    "-accel",
                    accelerator,
                    "-monitor",
                    "none",
                    "-serial",
                    "stdio",
                    "-display",
                    display,
                    "-device",
                    "virtio-gpu-pci",
                    "-device",
                    "qemu-xhci",
                    "-device",
                    "usb-kbd",
                    "-device",
                    "usb-tablet",
                    "-kernel",
                    kernel,
                    "-initrd",
                    "guest.cpio.gz",
                    "-append",
                    "console=ttyAMA0 quiet loglevel=3 panic=1 rdinit=/init",
                ]
                .into_iter()
                .map(str::to_owned),
            );
        }
        GuestArch::X86_64 => {
            args.extend(["-machine".into(), "q35".into()]);
            if host_os == "macos" {
                args.extend(["-cpu".into(), if same_arch { "host" } else { "max" }.into()]);
            }
            args.extend(
                [
                    "-accel",
                    accelerator,
                    "-monitor",
                    "none",
                    "-serial",
                    "stdio",
                    "-display",
                    display,
                    "-vga",
                    "std",
                    "-kernel",
                    kernel,
                    "-initrd",
                    "guest.cpio.gz",
                    "-append",
                    "console=ttyS0 quiet loglevel=3 panic=1 rdinit=/init",
                ]
                .into_iter()
                .map(str::to_owned),
            );
        }
    }
    args.extend([
        "-nic".into(),
        if online {
            "user,model=virtio-net-pci"
        } else {
            "none"
        }
        .into(),
        "-m".into(),
        memory.to_string(),
        "-smp".into(),
        cores.to_string(),
    ]);
    if host_os == "windows" {
        args.extend(["-L".into(), "share".into()]);
    }
    if host_os == "linux" {
        args.extend([
            "-sandbox".into(),
            "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny".into(),
        ]);
    }
    Ok(args)
}

fn find_qemu_binary(root: &Path, guest_arch: GuestArch) -> Result<PathBuf> {
    let exe_name = match guest_arch {
        GuestArch::X86_64 => "qemu-system-x86_64",
        GuestArch::Aarch64 => "qemu-system-aarch64",
    };
    if cfg!(windows) {
        let binary = root.join(format!("{exe_name}.exe"));
        ensure!(binary.is_file(), "Нет QEMU с графическим интерфейсом");
        return Ok(binary);
    }
    if cfg!(target_os = "macos") {
        if let Some(binary) = std::env::var_os("HUTR_QEMU_BINARY")
            .map(PathBuf::from)
            .filter(|p| p.is_file())
        {
            return Ok(binary);
        }
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/usr/bin"] {
            let candidate = Path::new(dir).join(exe_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        bail!("Не найден QEMU ({exe_name}). Установите QEMU: brew install qemu");
    }
    for dir in ["/usr/bin", "/usr/local/bin"] {
        let candidate = Path::new(dir).join(exe_name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    bail!("Нет QEMU с графическим интерфейсом");
}

fn command(root: &Path, guest_arch: GuestArch, same_arch: bool) -> Result<Command> {
    let has_kernel = (root.join("vmlinuz").is_file() || root.join("vmlinuz-arm64").is_file())
        && root.join("guest.cpio.gz").is_file();
    ensure!(has_kernel, "Установите пакеты VM в настройках изоляции.");
    let binary = find_qemu_binary(root, guest_arch)?;
    #[cfg(target_os = "linux")]
    if same_arch {
        ensure!(
            Path::new("/dev/kvm").exists(),
            "Нет доступа к KVM. Проверьте /dev/kvm"
        );
    }
    #[cfg(not(target_os = "linux"))]
    let _ = same_arch;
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
        "TMPDIR",
        "PATH",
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

pub async fn run(
    base: PathBuf,
    online: bool,
    memory: u32,
    cores: u32,
    mut stop: oneshot::Receiver<()>,
    ready: impl FnOnce(),
) -> Result<()> {
    let root = tokio::task::spawn_blocking(move || super::vm_packages::ready(&base)).await??;
    let (guest_arch, kernel) = {
        let root_clone = root.clone();
        tokio::task::spawn_blocking(move || detect_guest_arch(&root_clone)).await??
    };
    let same_arch = same_architecture(std::env::consts::ARCH, guest_arch);
    let args = arguments_for(
        std::env::consts::OS,
        std::env::consts::ARCH,
        guest_arch,
        kernel,
        online,
        memory,
        cores,
    )?;
    if !matches!(stop.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
        return Ok(());
    }
    let mut child = command(&root, guest_arch, same_arch)?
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
    let accel_label = if !same_arch {
        "Multi-TCG"
    } else if cfg!(windows) {
        "WHPX"
    } else if cfg!(target_os = "macos") {
        "HVF"
    } else {
        "KVM"
    };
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
                ensure!(
                    status?.success() && notify.is_none(),
                    "Гость остановился. Проверьте образ и доступность ускорения {accel_label}"
                );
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
#[path = "../../../../tests/unit/virtual_machine.rs"]
mod tests;
