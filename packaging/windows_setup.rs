#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod setup {
    use anyhow::{bail, ensure, Context, Result};
    use ring::digest::{Context as Hash, SHA256};
    use std::{
        env,
        fs::{File, OpenOptions},
        io::{Read, Seek, SeekFrom},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
        path::Path,
        process::Command,
        ptr::null_mut,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_YESNO,
    };

    #[link(name = "msi")]
    unsafe extern "system" {
        fn MsiSetInternalUI(level: u32, window: *mut *mut std::ffi::c_void) -> u32;
        fn MsiInstallProductW(package: *const u16, options: *const u16) -> u32;
    }

    pub fn message(body: &str, style: u32) -> i32 {
        let title: Vec<u16> = "Hutr Full".encode_utf16().chain([0]).collect();
        let text: Vec<u16> = body.encode_utf16().chain([0]).collect();
        unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), style) }
    }

    fn unpack(path: &Path) -> Result<File> {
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
            std::io::copy(&mut source, &mut file)?;
            file.sync_all()?;
            drop(file);
            let mut guard = OpenOptions::new().read(true).share_mode(1).open(path)?;
            let mut digest = Hash::new(&SHA256);
            let mut buf = vec![0u8; 1024 * 1024];
            loop {
                let read = guard.read(&mut buf)?;
                if read == 0 {
                    break;
                }
                digest.update(&buf[..read]);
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
            std::fs::remove_file(path)?;
        }
        result
    }

    pub fn run() -> Result<u32> {
        let args: Vec<_> = env::args_os().skip(1).collect();
        if args.len() == 2 && args[0] == "--extract-msi" {
            unpack(Path::new(&args[1]))?;
            return Ok(0);
        }
        ensure!(
            args.is_empty(),
            "Поддерживается только --extract-msi <путь к новому файлу>"
        );
        if message("Установить Hutr Full и Chromium для текущего пользователя?\n\nПриложение появится в меню «Пуск». Удалить его можно через параметры Windows.",MB_YESNO|MB_ICONINFORMATION|MB_DEFBUTTON2)!=IDYES {
            return Ok(1602)
        }
        let temp = tempfile::Builder::new().prefix("Hutr-").tempdir()?;
        let package = temp.path().join("Hutr.msi");
        let guard = unpack(&package)?;
        let path: Vec<u16> = package.as_os_str().encode_wide().chain([0]).collect();
        let options: Vec<u16> = "REBOOT=ReallySuppress MSIRESTARTMANAGERCONTROL=Disable"
            .encode_utf16()
            .chain([0])
            .collect();
        let result = unsafe {
            let previous = MsiSetInternalUI(3, null_mut());
            let code = MsiInstallProductW(path.as_ptr(), options.as_ptr());
            MsiSetInternalUI(previous, null_mut());
            code
        };
        drop(guard);
        match result {
            1602 => return Ok(1602),
            3010 => {
                message(
                    "Установка завершена. Для применения изменений требуется перезагрузка Windows.",
                    MB_ICONINFORMATION,
                );
                return Ok(result);
            }
            0 => (),
            code => bail!(
                "Windows Installer · {} ({code})",
                std::io::Error::from_raw_os_error(code as i32)
            ),
        }
        if message(
            "Hutr Full установлен. Открыть лаунчер?",
            MB_YESNO | MB_ICONINFORMATION,
        ) == IDYES
        {
            let dir = dirs::data_local_dir()
                .context("Не найден каталог приложений")?
                .join("Programs")
                .join("Hutr Browser Full");
            Command::new(dir.join("hutr-browser.exe"))
                .current_dir(dir)
                .creation_flags(0x08000000)
                .spawn()?;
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
