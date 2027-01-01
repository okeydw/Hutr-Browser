use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

pub fn app_log_path() -> Option<PathBuf> {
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

pub fn setup_log_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(std::env::temp_dir().join("hutr-setup.log"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn default_data_directory() -> Result<PathBuf> {
    dirs::data_local_dir()
        .map(|path| path.join("hutr-browser"))
        .context("Не удалось определить каталог данных")
}

pub fn bootstrap_storage_file() -> Result<PathBuf> {
    Ok(default_data_directory()?.join("storage.json"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataDirSource {
    EnvOverride,
    Portable,
    CustomConfig,
    Default,
}

impl DataDirSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::EnvOverride => "Переменная HUTR_DATA_DIR",
            Self::Portable => "Portable-режим",
            Self::CustomConfig => "Свой путь (storage.json)",
            Self::Default => "По умолчанию",
        }
    }
}

pub fn detect_data_dir_source(executable: &Path, is_portable_runtime: bool) -> DataDirSource {
    if std::env::var_os("HUTR_DATA_DIR").is_some_and(|v| !v.is_empty()) {
        return DataDirSource::EnvOverride;
    }
    let portable_marker = executable
        .parent()
        .map(|folder| folder.join("hutr.portable"))
        .is_some_and(|marker| marker.is_file());
    if is_portable_runtime || portable_marker {
        return DataDirSource::Portable;
    }
    if let Ok(file) = bootstrap_storage_file() {
        let cfg = StorageConfig::read(&file);
        if cfg.data_dir.is_some() {
            return DataDirSource::CustomConfig;
        }
    }
    DataDirSource::Default
}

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
    if let Ok(file) = bootstrap_storage_file() {
        let cfg = StorageConfig::read(&file);
        if let Some(custom) = cfg.data_dir {
            return Ok(custom);
        }
    }
    default_data_directory()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StorageCategory {
    Profiles,
    Workspaces,
    Engines,
    Media,
    Screenshots,
    Extensions,
    Vault,
}

impl StorageCategory {
    pub const ALL: &'static [StorageCategory] = &[
        Self::Profiles,
        Self::Workspaces,
        Self::Engines,
        Self::Media,
        Self::Screenshots,
        Self::Extensions,
        Self::Vault,
    ];

    pub fn subdir(self) -> &'static str {
        match self {
            Self::Profiles => "profiles",
            Self::Workspaces => "workspaces",
            Self::Engines => "engines",
            Self::Media => "media",
            Self::Screenshots => "screenshots",
            Self::Extensions => "extensions",
            Self::Vault => "vault",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Profiles => "Профили браузера",
            Self::Workspaces => "Папки профилей и загрузки",
            Self::Engines => "Движки Chromium",
            Self::Media => "Виртуальная камера и микрофон",
            Self::Screenshots => "Скриншоты",
            Self::Extensions => "Расширения",
            Self::Vault => "Хранилище паролей (KeePass)",
        }
    }

    pub fn requires_stopped_profiles(self) -> bool {
        matches!(self, Self::Profiles | Self::Workspaces | Self::Engines)
    }
}

fn clean_opt_path(path: Option<PathBuf>) -> Option<PathBuf> {
    let raw = path?;
    if raw.as_os_str().is_empty() {
        return None;
    }
    if raw.is_absolute() {
        Some(raw)
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StorageConfig {
    pub data_dir: Option<PathBuf>,
    pub profiles_dir: Option<PathBuf>,
    pub workspaces_dir: Option<PathBuf>,
    pub engines_dir: Option<PathBuf>,
    pub media_dir: Option<PathBuf>,
    pub screenshots_dir: Option<PathBuf>,
    pub extensions_dir: Option<PathBuf>,
    pub vault_dir: Option<PathBuf>,
}

impl StorageConfig {
    pub fn read(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        let Ok(mut cfg) = serde_json::from_slice::<Self>(&bytes) else {
            return Self::default();
        };
        cfg.sanitize();
        cfg
    }

    pub fn sanitize(&mut self) {
        self.data_dir = clean_opt_path(self.data_dir.take());
        self.profiles_dir = clean_opt_path(self.profiles_dir.take());
        self.workspaces_dir = clean_opt_path(self.workspaces_dir.take());
        self.engines_dir = clean_opt_path(self.engines_dir.take());
        self.media_dir = clean_opt_path(self.media_dir.take());
        self.screenshots_dir = clean_opt_path(self.screenshots_dir.take());
        self.extensions_dir = clean_opt_path(self.extensions_dir.take());
        self.vault_dir = clean_opt_path(self.vault_dir.take());
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        let mut clean = self.clone();
        clean.sanitize();
        let parent = path
            .parent()
            .context("Не удалось определить родительскую папку конфигурации хранилища")?;
        fs::create_dir_all(parent)?;
        let bytes = serde_json::to_vec_pretty(&clean)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn get(&self, category: StorageCategory) -> Option<&PathBuf> {
        match category {
            StorageCategory::Profiles => self.profiles_dir.as_ref(),
            StorageCategory::Workspaces => self.workspaces_dir.as_ref(),
            StorageCategory::Engines => self.engines_dir.as_ref(),
            StorageCategory::Media => self.media_dir.as_ref(),
            StorageCategory::Screenshots => self.screenshots_dir.as_ref(),
            StorageCategory::Extensions => self.extensions_dir.as_ref(),
            StorageCategory::Vault => self.vault_dir.as_ref(),
        }
    }

    pub fn set(&mut self, category: StorageCategory, value: Option<PathBuf>) {
        let value = clean_opt_path(value);
        match category {
            StorageCategory::Profiles => self.profiles_dir = value,
            StorageCategory::Workspaces => self.workspaces_dir = value,
            StorageCategory::Engines => self.engines_dir = value,
            StorageCategory::Media => self.media_dir = value,
            StorageCategory::Screenshots => self.screenshots_dir = value,
            StorageCategory::Extensions => self.extensions_dir = value,
            StorageCategory::Vault => self.vault_dir = value,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppDirs {
    pub root: PathBuf,
    pub config: StorageConfig,
}

impl AppDirs {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            config: StorageConfig::default(),
        }
    }

    pub fn load(root: &Path) -> Self {
        let config = StorageConfig::read(&root.join("storage.json"));
        Self {
            root: root.to_path_buf(),
            config,
        }
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("hutr.db")
    }

    pub fn category_dir(&self, category: StorageCategory) -> PathBuf {
        self.config
            .get(category)
            .cloned()
            .unwrap_or_else(|| self.root.join(category.subdir()))
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.category_dir(StorageCategory::Profiles)
    }

    pub fn profile_dir(&self, id: Uuid) -> PathBuf {
        self.profiles_dir().join(id.to_string())
    }

    pub fn workspaces_dir(&self) -> PathBuf {
        self.category_dir(StorageCategory::Workspaces)
    }

    pub fn workspace_dir(&self, id: Uuid) -> PathBuf {
        self.workspaces_dir().join(id.to_string())
    }

    pub fn engines_dir(&self) -> PathBuf {
        self.category_dir(StorageCategory::Engines)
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
        self.category_dir(StorageCategory::Media)
    }

    pub fn screenshots_dir(&self) -> PathBuf {
        self.category_dir(StorageCategory::Screenshots)
    }

    pub fn vault_dir(&self) -> PathBuf {
        self.category_dir(StorageCategory::Vault)
    }

    pub fn vault_file(&self) -> PathBuf {
        self.vault_dir().join("hutr.kdbx")
    }

    pub fn extensions_dir(&self) -> PathBuf {
        self.category_dir(StorageCategory::Extensions)
    }
}

pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = probe.as_os_str().encode_wide().chain([0]).collect();
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                &mut total,
                &mut total_free,
            )
        };
        if ok != 0 && total > 0 {
            Some((free_avail, total))
        } else {
            None
        }
    }
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(probe.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc == 0 {
            let frag = if stat.f_frsize > 0 {
                stat.f_frsize as u64
            } else {
                stat.f_bsize as u64
            };
            let free = (stat.f_bavail as u64).saturating_mul(frag);
            let total = (stat.f_blocks as u64).saturating_mul(frag);
            if total > 0 {
                Some((free, total))
            } else {
                None
            }
        } else {
            None
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = probe;
        None
    }
}

pub fn dir_size(path: &Path) -> (u64, u64) {
    if !path.exists() {
        return (0, 0);
    }
    let Ok(meta) = path.symlink_metadata() else {
        return (0, 0);
    };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    if meta.is_file() {
        return (meta.len(), 1);
    }
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(m) = entry.file_type() else {
                continue;
            };
            if m.is_symlink() {
                continue;
            }
            if m.is_dir() {
                stack.push(entry.path());
            } else if m.is_file() {
                if let Ok(md) = entry.metadata() {
                    bytes = bytes.saturating_add(md.len());
                    files = files.saturating_add(1);
                }
            }
        }
    }
    (bytes, files)
}

pub fn open_in_file_manager(path: &Path) -> Result<()> {
    let target = if path.is_file() {
        path.to_path_buf()
    } else if path.is_dir() {
        path.to_path_buf()
    } else {
        fs::create_dir_all(path).context("Не удалось создать папку")?;
        path.to_path_buf()
    };
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(
            Path::new(&std::env::var_os("SystemRoot").context("Нет системной папки")?)
                .join("explorer.exe"),
        );
        cmd.creation_flags(0x08000000);
        if target.is_file() {
            cmd.arg(format!("/select,{}", target.display()));
        } else {
            cmd.arg(&target);
        }
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut cmd = std::process::Command::new("open");
        if target.is_file() {
            cmd.args(["-R"]).arg(&target);
        } else {
            cmd.arg(&target);
        }
        cmd
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut cmd = std::process::Command::new("xdg-open");
        if target.is_file() {
            if let Some(parent) = target.parent() {
                cmd.arg(parent);
            } else {
                cmd.arg(&target);
            }
        } else {
            cmd.arg(&target);
        }
        cmd
    };
    let mut child = command
        .spawn()
        .context("Не удалось открыть проводник файлов")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Clone, Default)]
pub struct MigrationProgress {
    pub copied_bytes: Arc<AtomicU64>,
    pub total_bytes: Arc<AtomicU64>,
    pub copied_files: Arc<AtomicU64>,
    pub total_files: Arc<AtomicU64>,
}

fn normalized_components(path: &Path) -> Vec<String> {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            other => {
                let text = other.as_os_str().to_string_lossy().into_owned();
                #[cfg(windows)]
                let text = text.to_ascii_lowercase();
                parts.push(text);
            }
        }
    }
    parts
}

pub fn validate_migration_paths(source: &Path, target: &Path) -> Result<()> {
    ensure!(
        target.is_absolute(),
        "Укажите абсолютный путь к новой папке"
    );
    let src = normalized_components(source);
    let dst = normalized_components(target);
    ensure!(src != dst, "Новый путь совпадает с текущим");
    ensure!(
        !(dst.len() > src.len() && dst.starts_with(&src)),
        "Новая папка не может находиться внутри текущей"
    );
    ensure!(
        !(src.len() > dst.len() && src.starts_with(&dst)),
        "Текущая папка не может находиться внутри новой"
    );
    Ok(())
}

fn copy_dir_recursive(
    src: &Path,
    dst: &Path,
    progress: &MigrationProgress,
) -> Result<(u64, u64)> {
    fs::create_dir_all(dst)?;
    let mut copied_bytes = 0u64;
    let mut copied_files = 0u64;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ftype = entry.file_type()?;
        if ftype.is_symlink() {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ftype.is_dir() {
            let (b, f) = copy_dir_recursive(&from, &to, progress)?;
            copied_bytes = copied_bytes.saturating_add(b);
            copied_files = copied_files.saturating_add(f);
        } else if ftype.is_file() {
            let n = fs::copy(&from, &to).with_context(|| {
                format!("Не удалось скопировать {} -> {}", from.display(), to.display())
            })?;
            copied_bytes = copied_bytes.saturating_add(n);
            copied_files = copied_files.saturating_add(1);
            progress.copied_bytes.fetch_add(n, Ordering::Relaxed);
            progress.copied_files.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok((copied_bytes, copied_files))
}

fn should_copy_root_file(name: &str) -> bool {
    if name.starts_with("hutr.db")
        || name == "api.json"
        || name == "storage.json"
        || name == "hutr.log"
        || name.ends_with(".lock")
    {
        return false;
    }
    matches!(name, "launcher.json" | "home.json" | "extensions.json")
        || name.starts_with("secrets")
        || name.starts_with("background")
        || name.starts_with("logo")
        || name.starts_with("wallpaper")
}

pub fn save_storage_config(
    active_root: &Path,
    config: &StorageConfig,
    sync_bootstrap: bool,
) -> Result<()> {
    config.write(&active_root.join("storage.json"))?;
    if sync_bootstrap {
        if let Ok(bootstrap) = bootstrap_storage_file() {
            if bootstrap != active_root.join("storage.json") {
                config.write(&bootstrap)?;
            } else {
                let _ = config.write(&bootstrap);
            }
        }
    }
    Ok(())
}

pub fn migrate_category(
    active_root: &Path,
    category: StorageCategory,
    target: Option<PathBuf>,
    copy_data: bool,
    remove_old: bool,
    sync_bootstrap: bool,
    progress: &MigrationProgress,
) -> Result<PathBuf> {
    let dirs = AppDirs::load(active_root);
    let old_path = dirs.category_dir(category);
    let new_path = match &target {
        Some(p) => p.clone(),
        None => active_root.join(category.subdir()),
    };
    validate_migration_paths(&old_path, &new_path)?;
    let stored_override = match target {
        Some(p) if p != active_root.join(category.subdir()) => Some(p),
        _ => None,
    };
    if copy_data && old_path.exists() {
        let (bytes, files) = dir_size(&old_path);
        progress.total_bytes.store(bytes, Ordering::Relaxed);
        progress.total_files.store(files, Ordering::Relaxed);
        if let Some((free, _)) = disk_space(&new_path) {
            ensure!(
                free > bytes.saturating_add(16 * 1024 * 1024),
                "Недостаточно свободного места на диске назначения"
            );
        }
        let (copied_b, copied_f) = copy_dir_recursive(&old_path, &new_path, progress)?;
        ensure!(
            copied_f == files && copied_b == bytes,
            "Проверка копирования не пройдена ({copied_f}/{files} файлов, {copied_b}/{bytes} байт)"
        );
    } else {
        fs::create_dir_all(&new_path)?;
    }
    let mut cfg = dirs.config;
    cfg.set(category, stored_override);
    save_storage_config(active_root, &cfg, sync_bootstrap)?;
    if copy_data && remove_old && old_path.exists() {
        let _ = fs::remove_dir_all(&old_path);
    }
    Ok(new_path)
}

pub fn migrate_root<F>(
    active_root: &Path,
    target: Option<PathBuf>,
    copy_data: bool,
    remove_old: bool,
    backup_db: F,
    progress: &MigrationProgress,
) -> Result<PathBuf>
where
    F: FnOnce(&Path) -> Result<()>,
{
    let default_root = default_data_directory()?;
    let new_root = target.unwrap_or_else(|| default_root.clone());
    validate_migration_paths(active_root, &new_root)?;
    let mut cfg = StorageConfig::read(&active_root.join("storage.json"));
    let mut copied_dirs = Vec::new();
    if copy_data {
        let mut total_bytes = 0u64;
        let mut total_files = 0u64;
        let mut root_files = Vec::new();
        if active_root.exists() {
            for entry in fs::read_dir(active_root)? {
                let entry = entry?;
                let Ok(ftype) = entry.file_type() else {
                    continue;
                };
                let name = entry.file_name().to_string_lossy().into_owned();
                if ftype.is_file() && should_copy_root_file(&name) {
                    if let Ok(md) = entry.metadata() {
                        total_bytes = total_bytes.saturating_add(md.len());
                        total_files = total_files.saturating_add(1);
                    }
                    root_files.push((entry.path(), name));
                }
            }
        }
        let db_size = fs::metadata(active_root.join("hutr.db"))
            .map(|m| m.len())
            .unwrap_or(0);
        total_bytes = total_bytes.saturating_add(db_size);
        let mut subdirs_to_copy: Vec<(PathBuf, PathBuf)> = Vec::new();
        for &cat in StorageCategory::ALL {
            if cfg.get(cat).is_some() {
                continue;
            }
            let src = active_root.join(cat.subdir());
            if src.is_dir() {
                let (b, f) = dir_size(&src);
                total_bytes = total_bytes.saturating_add(b);
                total_files = total_files.saturating_add(f);
                subdirs_to_copy.push((src, new_root.join(cat.subdir())));
            }
        }
        for extra in ["home", "modules"] {
            let src = active_root.join(extra);
            if src.is_dir() {
                let (b, f) = dir_size(&src);
                total_bytes = total_bytes.saturating_add(b);
                total_files = total_files.saturating_add(f);
                subdirs_to_copy.push((src, new_root.join(extra)));
            }
        }
        progress.total_bytes.store(total_bytes, Ordering::Relaxed);
        progress.total_files.store(total_files, Ordering::Relaxed);
        fs::create_dir_all(&new_root)?;
        if let Some((free, _)) = disk_space(&new_root) {
            ensure!(
                free > total_bytes.saturating_add(32 * 1024 * 1024),
                "Недостаточно свободного места на диске назначения"
            );
        }
        let db_tmp = new_root.join("hutr.db.migrating");
        let db_dst = new_root.join("hutr.db");
        if db_tmp.exists() {
            let _ = fs::remove_file(&db_tmp);
        }
        backup_db(&db_tmp)?;
        if db_dst.exists() {
            let _ = fs::remove_file(&db_dst);
        }
        fs::rename(&db_tmp, &db_dst)?;
        progress.copied_bytes.fetch_add(db_size, Ordering::Relaxed);
        for (src, name) in root_files {
            let dst = new_root.join(&name);
            let n = fs::copy(&src, &dst)?;
            progress.copied_bytes.fetch_add(n, Ordering::Relaxed);
            progress.copied_files.fetch_add(1, Ordering::Relaxed);
        }
        for (src, dst) in subdirs_to_copy {
            let _ = copy_dir_recursive(&src, &dst, progress)?;
            copied_dirs.push(src);
        }
    } else {
        fs::create_dir_all(&new_root)?;
    }
    cfg.data_dir = if normalized_components(&new_root) == normalized_components(&default_root) {
        None
    } else {
        Some(new_root.clone())
    };
    cfg.write(&new_root.join("storage.json"))?;
    if let Ok(bootstrap) = bootstrap_storage_file() {
        cfg.write(&bootstrap)?;
    }
    if copy_data && remove_old {
        for old_dir in copied_dirs {
            let _ = fs::remove_dir_all(&old_dir);
        }
    }
    Ok(new_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_config_roundtrip_and_sanitize() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("storage.json");
        let custom = dir.path().join("custom-profiles");
        let cfg = StorageConfig {
            profiles_dir: Some(custom.clone()),
            media_dir: Some(PathBuf::from("relative/path")),
            screenshots_dir: Some(PathBuf::new()),
            ..Default::default()
        };
        cfg.write(&file).unwrap();
        let loaded = StorageConfig::read(&file);
        assert_eq!(loaded.profiles_dir, Some(custom));
        assert_eq!(loaded.media_dir, None);
        assert_eq!(loaded.screenshots_dir, None);
    }

    #[test]
    fn app_dirs_load_respects_category_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let alt = dir.path().join("alt-vault");
        let mut cfg = StorageConfig::default();
        cfg.set(StorageCategory::Vault, Some(alt.clone()));
        cfg.write(&dir.path().join("storage.json")).unwrap();
        let dirs = AppDirs::load(dir.path());
        assert_eq!(dirs.vault_dir(), alt);
        assert_eq!(dirs.vault_file(), alt.join("hutr.kdbx"));
        assert_eq!(dirs.profiles_dir(), dir.path().join("profiles"));
    }

    #[test]
    fn validate_migration_paths_rejects_same_and_nested() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        let child = root.join("sub");
        let sibling = dir.path().join("other");
        assert!(validate_migration_paths(&root, &root).is_err());
        assert!(validate_migration_paths(&root, &child).is_err());
        assert!(validate_migration_paths(&child, &root).is_err());
        assert!(validate_migration_paths(&root, Path::new("relative")).is_err());
        assert!(validate_migration_paths(&root, &sibling).is_ok());
    }

    #[test]
    fn migrate_category_copies_verifies_removes_and_resets() {
        let dir = tempfile::tempdir().unwrap();
        let active = dir.path().join("active");
        let src = active.join("media");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("sample.y4m"), b"hello media").unwrap();
        let target = dir.path().join("moved-media");
        let progress = MigrationProgress::default();
        let out = migrate_category(
            &active,
            StorageCategory::Media,
            Some(target.clone()),
            true,
            true,
            false,
            &progress,
        )
        .unwrap();
        assert_eq!(out, target);
        assert_eq!(fs::read(target.join("sample.y4m")).unwrap(), b"hello media");
        assert!(!src.exists());
        assert_eq!(AppDirs::load(&active).media_dir(), target);

        let reset = migrate_category(
            &active,
            StorageCategory::Media,
            None,
            true,
            true,
            false,
            &MigrationProgress::default(),
        )
        .unwrap();
        assert_eq!(reset, src);
        assert_eq!(fs::read(src.join("sample.y4m")).unwrap(), b"hello media");
        assert!(!target.exists());
        assert_eq!(AppDirs::load(&active).media_dir(), src);
    }

    #[test]
    fn migrate_root_copies_db_and_non_overridden_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let active = dir.path().join("active");
        let target = dir.path().join("new-root");
        let custom_media = dir.path().join("external-media");
        fs::create_dir_all(active.join("profiles").join("p1")).unwrap();
        fs::create_dir_all(&custom_media).unwrap();
        fs::write(active.join("profiles").join("p1").join("data.txt"), b"prof").unwrap();
        fs::write(active.join("launcher.json"), b"{}").unwrap();
        fs::write(active.join("hutr.db"), b"orig-db").unwrap();
        fs::write(active.join("api.json"), b"skip").unwrap();
        let mut cfg = StorageConfig::default();
        cfg.set(StorageCategory::Media, Some(custom_media.clone()));
        cfg.write(&active.join("storage.json")).unwrap();
        let progress = MigrationProgress::default();
        let out = migrate_root(
            &active,
            Some(target.clone()),
            true,
            true,
            |db_tmp| {
                fs::write(db_tmp, b"vacuumed-db")?;
                Ok(())
            },
            &progress,
        )
        .unwrap();
        assert_eq!(out, target);
        assert_eq!(fs::read(target.join("hutr.db")).unwrap(), b"vacuumed-db");
        assert_eq!(
            fs::read(target.join("profiles").join("p1").join("data.txt")).unwrap(),
            b"prof"
        );
        assert!(target.join("launcher.json").is_file());
        assert!(!target.join("api.json").exists());
        assert!(!active.join("profiles").exists());
        let saved = StorageConfig::read(&target.join("storage.json"));
        assert_eq!(saved.media_dir, Some(custom_media));
        assert_eq!(saved.data_dir, Some(target));
    }
}
