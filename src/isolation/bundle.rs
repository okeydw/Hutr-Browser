use crate::model::{Config, ProfileSettings, UserScript};
use crate::storage::desk::Bookmark;
use anyhow::{Context, Result, ensure};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::Path;
use uuid::Uuid;

const LIMIT: u64 = 128 * 1024 * 1024;

struct Bundle {
    file: File,
    entries: usize,
}

impl Bundle {
    fn add(&mut self, path: &Path, name: &str) -> Result<()> {
        self.entries += 1;
        ensure!(self.entries <= 8192 && name.len() <= 1024 && name.split('/').count() <= 32,
            "В расширении слишком много файлов или слишком длинные пути");
        let meta = fs::symlink_metadata(path)?;
        ensure!(!meta.is_symlink(), "Ссылки внутри расширения недоступны в контейнере");
        #[cfg(windows)]
        ensure!(std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 == 0,
            "Переадресация путей расширения недоступна");
        if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let part = entry.file_name().into_string().map_err(|_| anyhow::anyhow!("Путь расширения должен быть в UTF-8"))?;
                if part.starts_with('.') || matches!(part.as_str(), "_metadata" | "node_modules" | "keeper.json") {
                    continue;
                }
                ensure!(!part.contains([':', '\\']) && !part.chars().any(char::is_control),
                    "Недопустимое имя файла в расширении");
                self.add(&entry.path(), &format!("{name}/{part}"))?;
            }
            return Ok(());
        }
        ensure!(meta.is_file(), "В расширении разрешены только обычные файлы");
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
        let input = options.open(path)?;
        let info = input.metadata()?;
        ensure!(info.is_file() && info.len() <= LIMIT && self.file.stream_position()? + 8 + name.len() as u64 + info.len() <= LIMIT,
            "Комплект расширений превышает 128 МиБ или содержит ссылку");
        self.file.write_all(&(name.len() as u32).to_be_bytes())?;
        self.file.write_all(&(info.len() as u32).to_be_bytes())?;
        self.file.write_all(name.as_bytes())?;
        ensure!(std::io::copy(&mut input.take(info.len()), &mut self.file)? == info.len(), "Файл изменился при передаче");
        Ok(())
    }
}

pub(crate) fn prepare(directory: &Path, base: &Path, id: Uuid, config: &Config, settings: &ProfileSettings,
    scripts: &[UserScript], bookmarks: &[Bookmark], home: Option<&Path>) -> Result<File> {
    let root = base.join("hutr-extensions");
    let mut bundle = Bundle { file: tempfile::tempfile_in(directory)?, entries: 0 };
    crate::chromium_prefs::session_requests(base, config, id)?;
    let search = crate::chromium_prefs::search_extension(base, settings, bookmarks)?;
    bundle.add(&search, "SearchProvider")?;
    let keeper = search.join("keeper.json");
    if keeper.try_exists()? {
        bundle.add(&keeper, "SearchProvider/keeper.json")?;
    }
    let mut rules = crate::privacy::create_extensions(&root, &settings.privacy.clone().unwrap_or_default(), settings.emulation.as_ref(), scripts)?;
    rules.extend(crate::privacy::content_rules(&root, settings)?);
    for path in &rules {
        bundle.add(path, path.file_name().and_then(|v| v.to_str()).context("Неверное имя расширения")?)?;
    }
    let data = directory.parent().and_then(Path::parent).context("Нет каталога Hutr")?;
    let mut count = 1 + rules.len();
    for extension in crate::extensions::Library::load(data)?.0.iter().filter(|e| e.profiles.contains(&id)) {
        count += 1;
        ensure!(count <= 128, "Слишком много расширений в профиле");
        extension.check()?;
        bundle.add(&extension.path, &format!("user-{}", extension.id()))?;
    }
    if let Some(path) = home {
        bundle.add(path, "home/index.html")?;
    }
    bundle.file.rewind()?;
    Ok(bundle.file)
}
