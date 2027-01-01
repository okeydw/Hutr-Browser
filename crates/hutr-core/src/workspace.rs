use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub shared_folders: bool,
    pub managed: Option<Uuid>,
    pub system_chrome: bool,
    pub mcp: bool,
}

pub fn root(data: &Path, id: Uuid) -> PathBuf {
    crate::paths::AppDirs::load(data).workspace_dir(id)
}

pub fn prepare(root: &Path) -> Result<()> {
    for sub in [
        "",
        "Downloads",
        "Temp",
        "Home",
        "Config",
        "Cache",
        "State",
        "Data",
    ] {
        let path = root.join(sub);
        fs::create_dir_all(&path).context("Не удалось создать папки профиля")?;
        let info = path.symlink_metadata()?;
        ensure!(
            info.is_dir() && !info.is_symlink(),
            "Недопустимая папка профиля"
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                info.file_attributes() & 0x400 == 0,
                "Папка профиля перенаправлена"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

pub fn environment(command: &mut Command, root: &Path) {
    for (key, sub) in [
        ("TEMP", "Temp"),
        ("TMP", "Temp"),
        ("TMPDIR", "Temp"),
        ("HOME", "Home"),
        ("XDG_CONFIG_HOME", "Config"),
        ("XDG_CACHE_HOME", "Cache"),
        ("XDG_DATA_HOME", "Data"),
        ("XDG_STATE_HOME", "State"),
        ("XDG_DOWNLOAD_DIR", "Downloads"),
    ] {
        command.env(key, root.join(sub));
    }
    #[cfg(windows)]
    command
        .env("USERPROFILE", root.join("Home"))
        .env("APPDATA", root.join("Config"))
        .env("LOCALAPPDATA", root.join("Data"));
}

pub fn open_downloads(root: &Path) -> Result<()> {
    prepare(root)?;
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(
            Path::new(&std::env::var_os("SystemRoot").context("Нет системной папки")?)
                .join("explorer.exe"),
        );
        cmd.creation_flags(0x08000000);
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");
    let mut app = command
        .arg(root.join("Downloads"))
        .spawn()
        .context("Не удалось открыть папку загрузок")?;
    std::thread::spawn(move || {
        let _ = app.wait();
    });
    Ok(())
}
