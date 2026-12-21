use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub fn data_directory(executable: &Path, override_dir: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = override_dir {
        return Ok(path);
    }
    let folder = executable
        .parent()
        .context("Не удалось определить папку Hutr")?;
    let marker = folder.join("hutr.portable");
    if marker.try_exists()? {
        anyhow::ensure!(marker.is_file(), "hutr.portable должен быть файлом");
        return Ok(folder.join("Data"));
    }
    dirs::data_local_dir()
        .map(|path| path.join("hutr-browser"))
        .context("Не удалось определить каталог данных")
}

pub struct AppDirs {
    pub root: PathBuf,
}

impl AppDirs {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("hutr.db")
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("profiles")
    }

    pub fn profile_dir(&self, id: Uuid) -> PathBuf {
        self.profiles_dir().join(id.to_string())
    }

    pub fn workspaces_dir(&self) -> PathBuf {
        self.root.join("workspaces")
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.root.join("sessions")
    }

    pub fn session_file(&self, id: Uuid) -> PathBuf {
        self.sessions_dir().join(format!("{id}.json"))
    }

    pub fn api_file(&self) -> PathBuf {
        self.root.join("api.json")
    }

    pub fn media_dir(&self) -> PathBuf {
        self.root.join("media")
    }

    pub fn vault_file(&self) -> PathBuf {
        self.root.join("vault").join("hutr.kdbx")
    }

    pub fn extensions_dir(&self) -> PathBuf {
        self.root.join("extensions")
    }
}
