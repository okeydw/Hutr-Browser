use anyhow::{Context, Result, bail, ensure};
use hutr_core::constants::SESSION_EXTENSION_KEY;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const FILE_LIMIT: usize = 1024 * 1024;
const ARCHIVE_LIMIT: u64 = 64 * 1024 * 1024;
const EXTRACTED_LIMIT: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_FILES: usize = 4096;
pub const MAX_ASSIGNMENTS: usize = FILE_LIMIT / 39;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extension {
    pub path: PathBuf,
    pub name: String,
    pub version: String,
    pub access: BTreeSet<String>,
    pub profiles: BTreeSet<Uuid>,
    digest: Vec<u8>,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    ensure!(path.is_file(), "Файл не найден");
    std::fs::File::open(path)?
        .take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= FILE_LIMIT, "Файл превышает 1 МиБ");
    Ok(bytes)
}

fn strip_crx_header(bytes: &[u8]) -> Result<&[u8]> {
    if bytes.starts_with(b"PK\x03\x04") {
        return Ok(bytes);
    }
    if bytes.len() >= 16 && &bytes[0..4] == b"Cr24" {
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let offset = match version {
            2 => {
                let pub_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                let sig_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
                16usize.checked_add(pub_len).and_then(|v| v.checked_add(sig_len))
            }
            3 => {
                let header_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                12usize.checked_add(header_len)
            }
            _ => bail!("Неподдерживаемая версия CRX: {version}"),
        }
        .context("Повреждённый заголовок CRX")?;
        ensure!(offset < bytes.len(), "Повреждённое смещение архива CRX");
        let zip_slice = &bytes[offset..];
        ensure!(zip_slice.starts_with(b"PK\x03\x04"), "Внутри CRX отсутствует ZIP-архив");
        return Ok(zip_slice);
    }
    bail!("Поддерживаются папки Manifest V3, .zip и .crx")
}

pub fn unpack_extension_archive(data_dir: &Path, archive_path: &Path) -> Result<PathBuf> {
    let meta = std::fs::metadata(archive_path)?;
    ensure!(
        meta.is_file() && meta.len() <= ARCHIVE_LIMIT,
        "Размер архива расширения превышает 64 МиБ"
    );
    let mut raw = Vec::new();
    std::fs::File::open(archive_path)?
        .take(ARCHIVE_LIMIT + 1)
        .read_to_end(&mut raw)?;
    let zip_bytes = strip_crx_header(&raw)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .context("Не удалось открыть архив расширения")?;
    ensure!(
        archive.len() <= MAX_ARCHIVE_FILES,
        "Слишком много файлов в архиве расширения"
    );
    let dest_root = hutr_core::paths::AppDirs::load(data_dir).extensions_dir();
    std::fs::create_dir_all(&dest_root)?;
    let target = dest_root.join(Uuid::new_v4().to_string());
    std::fs::create_dir_all(&target)?;
    let mut total_size = 0u64;
    let unpack_result = (|| -> Result<PathBuf> {
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let Some(enclosed) = file.enclosed_name().map(PathBuf::from) else {
                bail!("Небезопасный путь в архиве расширения");
            };
            let out_path = target.join(enclosed);
            if file.is_dir() {
                std::fs::create_dir_all(&out_path)?;
                continue;
            }
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut buf = Vec::new();
            (&mut file)
                .take(EXTRACTED_LIMIT.saturating_sub(total_size) + 1)
                .read_to_end(&mut buf)?;
            total_size = total_size.saturating_add(buf.len() as u64);
            ensure!(total_size <= EXTRACTED_LIMIT, "Распакованное расширение превышает 128 МиБ");
            std::fs::write(&out_path, &buf)?;
        }
        if target.join("manifest.json").is_file() {
            return Ok(target.clone());
        }
        let mut found = None;
        for entry in std::fs::read_dir(&target)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() && entry.path().join("manifest.json").is_file() {
                ensure!(found.is_none(), "В архиве найдено несколько расширений");
                found = Some(entry.path());
            }
        }
        found.context("В архиве не найден manifest.json")
    })();
    match unpack_result {
        Ok(ext_dir) => {
            if let Err(err) = Extension::inspect(&ext_dir) {
                let _ = std::fs::remove_dir_all(&target);
                return Err(err);
            }
            Ok(ext_dir)
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&target);
            Err(err)
        }
    }
}

impl Extension {
    pub fn id(&self) -> Uuid {
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
        hash.update(self.path.as_os_str().as_encoded_bytes());
        hash.update(&[0]);
        hash.update(&self.digest);
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash.finish().as_ref()[..16]);
        bytes[6] = (bytes[6] & 15) | 0x80;
        bytes[8] = (bytes[8] & 63) | 0x80;
        Uuid::from_bytes(bytes)
    }

    fn directory(input: &Path) -> Result<PathBuf> {
        ensure!(
            input.is_absolute(),
            "Выберите папку расширения или manifest.json"
        );
        #[cfg(windows)]
        ensure!(
            matches!(input.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_))),
            "Выберите папку на локальном диске"
        );
        let path = if input.file_name().is_some_and(|n| n == "manifest.json") {
            input.parent().context("Укажите папку расширения")?
        } else {
            input
        };
        let canonical = path.canonicalize().context("Папка расширения недоступна")?;
        let raw = canonical
            .to_str()
            .context("Путь к расширению должен быть в Unicode")?;
        #[cfg(windows)]
        let raw = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        ensure!(
            !raw.contains(',')
                && !raw.chars().any(char::is_control)
                && Path::new(raw).is_absolute(),
            "Уберите запятую или управляющие символы из пути"
        );
        Ok(PathBuf::from(raw))
    }

    pub fn inspect(input: &Path) -> Result<Self> {
        let path = Self::directory(input)?;
        ensure!(
            std::fs::symlink_metadata(path.join("manifest.json"))?.is_file(),
            "Выберите обычный файл manifest.json"
        );
        let bytes =
            read(&path.join("manifest.json")).context("Не удалось прочитать manifest.json")?;
        let data: Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                .context("Некорректный manifest.json")?;
        ensure!(
            data["manifest_version"] == 3,
            "Требуется расширение Manifest V3"
        );
        ensure!(
            data["key"].as_str() != Some(SESSION_EXTENSION_KEY),
            "Это системное расширение Hutr"
        );
        let name = data["name"].as_str().unwrap_or_default().trim();
        let version = data["version"].as_str().unwrap_or_default();
        ensure!(
            !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control),
            "Проверьте название расширения"
        );
        ensure!(
            version.split('.').count() <= 4
                && version
                    .split('.')
                    .all(|n| n.parse::<u16>().is_ok_and(|v| v.to_string() == n)),
            "Проверьте версию расширения"
        );
        let mut access = BTreeSet::new();
        for list in [
            "permissions",
            "host_permissions",
            "optional_permissions",
            "optional_host_permissions",
        ]
        .iter()
        .map(|k| &data[*k])
        .chain(
            data["content_scripts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| &s["matches"]),
        ) {
            if list.is_null() {
                continue;
            }
            for entry in list
                .as_array()
                .context("Проверьте разрешения в manifest.json")?
            {
                access.insert(
                    entry
                        .as_str()
                        .context("Некорректное разрешение")?
                        .to_owned(),
                );
            }
        }
        Ok(Self {
            path,
            name: name.to_owned(),
            version: version.to_owned(),
            access,
            profiles: Default::default(),
            digest: ring::digest::digest(&ring::digest::SHA256, &bytes)
                .as_ref()
                .to_vec(),
        })
    }

    pub fn check(&self) -> Result<()> {
        let current = Self::inspect(&self.path).with_context(|| {
            format!(
                "Расширение «{}» недоступно. Проверьте раздел «Расширения»",
                self.name
            )
        })?;
        ensure!(
            current.digest == self.digest && current.path == self.path,
            "Манифест «{}» изменился. Удалите запись из библиотеки и добавьте заново",
            self.name
        );
        Ok(())
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library(pub Vec<Extension>);

impl Library {
    pub fn load(data: &Path) -> Result<Self> {
        let path = data.join("extensions.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        serde_json::from_slice(&read(&path)?).context("Не удалось прочитать библиотеку расширений")
    }

    pub fn add(&mut self, extension: Extension) -> Result<()> {
        ensure!(
            !self.0.iter().any(|e| e.path == extension.path),
            "Расширение уже в библиотеке"
        );
        self.0.push(extension);
        Ok(())
    }

    pub fn with_archive_import(&self, data: &Path, archive_path: &Path) -> Result<Self> {
        let unpacked = unpack_extension_archive(data, archive_path)?;
        let mut next = self.clone();
        next.add(Extension::inspect(&unpacked)?)?;
        Ok(next)
    }

    pub fn with_import(&self, input: &Path) -> Result<Self> {
        if input.is_file() {
            if let Some(ext) = input.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("crx") {
                    let parent = input.parent().context("Укажите путь к архиву")?;
                    let _ = parent;
                    bail!("Для архивов .zip и .crx используйте импорт с указанием каталога данных");
                }
            }
        }
        let root = Extension::directory(input)?;
        let mut next = self.clone();
        if input.file_name().is_some_and(|s| s == "manifest.json")
            || root.join("manifest.json").try_exists()?
        {
            next.add(Extension::inspect(&root)?)?;
            return Ok(next);
        }
        ensure!(root.parent().is_some(), "Выберите папку с расширениями");
        let mut folders = Vec::new();
        for (index, entry) in std::fs::read_dir(&root)?.enumerate() {
            ensure!(
                index < 512,
                "Слишком много файлов. Выберите папку конкретного расширения"
            );
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if entry.metadata()?.file_attributes() & 0x400 != 0 {
                    continue;
                }
            }
            let dir = entry.path();
            if dir.join("manifest.json").try_exists()? {
                ensure!(folders.len() < 64, "Добавьте до 64 расширений за один раз");
                folders.push(dir);
            }
        }
        ensure!(
            !folders.is_empty(),
            "В папке и её подпапках не найден manifest.json"
        );
        folders.sort();
        for folder in folders {
            let extension = Extension::inspect(&folder)
                .with_context(|| format!("Проверьте {}", folder.display()))?;
            ensure!(
                extension.path.parent() == Some(&root),
                "Папка находится за пределами выбранного каталога"
            );
            if let Some(existing) = self.0.iter().find(|item| item.path == extension.path) {
                ensure!(
                    existing.id() == extension.id(),
                    "Манифест «{}» изменился. Добавьте расширение заново",
                    existing.name
                );
                continue;
            }
            next.add(extension)?;
        }
        ensure!(
            next.0.len() > self.0.len(),
            "Все найденные расширения уже в библиотеке"
        );
        Ok(next)
    }

    fn write(&self, data: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        ensure!(
            bytes.len() <= FILE_LIMIT,
            "Библиотека расширений превышает 1 МиБ"
        );
        let mut file = tempfile::NamedTempFile::new_in(data)?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.persist(data.join("extensions.json"))?;
        Ok(())
    }

    pub fn update<T>(data: &Path, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data.join("extensions.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .context("Библиотека расширений занята. Повторите сохранение")?;
        let old = Self::load(data)?;
        let mut current = old.clone();
        let result = edit(&mut current)?;
        if current != old {
            current.write(data)?;
        }
        Ok(result)
    }

    pub fn replace(&self, data: &Path, expected: &Self) -> Result<()> {
        Self::update(data, |library| {
            ensure!(
                library == expected,
                "Библиотека изменилась. Обновите список и повторите выбор"
            );
            library.clone_from(self);
            Ok(())
        })
    }

    pub fn save(&self, data: &Path) -> Result<()> {
        self.write(data)
    }

    pub fn enabled(&self, id: Uuid) -> Result<Vec<PathBuf>> {
        self.0
            .iter()
            .filter(|e| e.profiles.contains(&id))
            .map(|e| {
                e.check()?;
                Ok(e.path.clone())
            })
            .collect()
    }
}
