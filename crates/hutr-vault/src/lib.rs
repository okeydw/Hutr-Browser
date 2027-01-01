pub mod bridge;
pub mod error;
pub mod generator;

pub use error::VaultError;
pub use generator::generate_password;
pub use keepass::db::EntryId;

use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use keepass::{Database, DatabaseKey};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;
use zeroize::Zeroizing;

const LIMIT: u64 = 32 * 1024 * 1024;
pub const SCOPE: &str = "HutrProfile";

pub struct Vault {
    pub db: Database,
    key: DatabaseKey,
    revision: Vec<u8>,
}

#[derive(Default)]
pub struct Edit {
    pub id: Option<EntryId>,
    pub title: String,
    pub user: String,
    pub url: String,
    pub password: Zeroizing<String>,
    pub profile: Option<Uuid>,
}

pub struct EntrySummary {
    pub id: EntryId,
    pub title: String,
    pub username: String,
    pub url: String,
    pub profile: Option<Uuid>,
}

pub fn generate() -> Result<Zeroizing<String>> {
    let alphabet = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%_-";
    let mut bytes = Zeroizing::new([0u8; 24]);
    SystemRandom::new()
        .fill(bytes.as_mut())
        .map_err(|_| anyhow::anyhow!("Генератор недоступен"))?;
    Ok(Zeroizing::new(
        bytes
            .iter()
            .map(|b| alphabet[(*b & 63) as usize] as char)
            .collect(),
    ))
}

pub fn path(data: &Path) -> PathBuf {
    hutr_core::paths::AppDirs::load(data).vault_file()
}

fn read(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        path.is_absolute()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("kdbx"))
            && path.symlink_metadata()?.is_file(),
        "Выберите локальный файл .kdbx"
    );
    let mut input = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut input)?;
    ensure!(input.len() as u64 <= LIMIT, "Файл больше 32 МиБ");
    Ok(input)
}

fn revision(data: &[u8]) -> Vec<u8> {
    digest(&SHA256, data).as_ref().to_vec()
}

impl Vault {
    pub fn unlock(data: &Path, master: &str, create: bool, source: Option<&Path>) -> Result<Self> {
        ensure!(!master.is_empty(), "Введите мастер-пароль");
        let key = DatabaseKey::new().with_password(master);
        let mut vault = if create {
            ensure!(
                master.chars().count() >= 12,
                "Используйте минимум 12 символов"
            );
            Self {
                db: Database::new(),
                key,
                revision: Vec::new(),
            }
        } else {
            let bytes =
                read(source.unwrap_or(&path(data))).context("Не удалось прочитать файл KeePass")?;
            let db = Database::parse(&bytes, key.clone())
                .map_err(|_| anyhow::anyhow!("Неверный мастер-пароль или неподдерживаемая база"))?;
            Self {
                db,
                key,
                revision: if source.is_some() {
                    Vec::new()
                } else {
                    revision(&bytes)
                },
            }
        };
        if create || source.is_some() {
            vault
                .db
                .upgrade()
                .map_err(|_| anyhow::anyhow!("Не удалось обновить формат копии базы"))?;
            vault.commit(data)?;
        }
        Ok(vault)
    }

    pub fn list_entries(&self, query: Option<&str>, profile: Option<Uuid>) -> Vec<EntrySummary> {
        let q = query.map(|s| s.trim().to_lowercase()).unwrap_or_default();
        self.db
            .iter_all_entries()
            .filter_map(|row| {
                let title = row.get_title().unwrap_or_default().to_owned();
                let username = row.get_username().unwrap_or_default().to_owned();
                let url = row.get_url().unwrap_or_default().to_owned();
                let entry_profile = row.get(SCOPE).and_then(|s| Uuid::parse_str(s).ok());
                if let Some(pid) = profile {
                    if entry_profile.is_some() && entry_profile != Some(pid) {
                        return None;
                    }
                }
                if !q.is_empty()
                    && !title.to_lowercase().contains(&q)
                    && !username.to_lowercase().contains(&q)
                    && !url.to_lowercase().contains(&q)
                {
                    return None;
                }
                Some(EntrySummary {
                    id: row.id(),
                    title,
                    username,
                    url,
                    profile: entry_profile,
                })
            })
            .collect()
    }

    fn commit(&mut self, data: &Path) -> Result<()> {
        let target = path(data);
        let folder = target.parent().unwrap();
        fs::create_dir_all(folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(folder.join("vault.lock"))?;
        FileExt::try_lock_exclusive(&lock).context("Дождитесь сохранения базы в другом окне")?;
        if self.revision.is_empty() {
            ensure!(!target.try_exists()?, "База Hutr уже существует");
        } else {
            ensure!(
                revision(&read(&target)?) == self.revision,
                "Файл изменился. Откройте хранилище заново"
            );
        }
        let mut bytes = Vec::new();
        self.db
            .save(&mut bytes, self.key.clone())
            .map_err(|_| anyhow::anyhow!("Не удалось записать KDBX"))?;
        ensure!(bytes.len() as u64 <= LIMIT, "База больше 32 МиБ");
        let check = Database::parse(&bytes, self.key.clone())
            .map_err(|_| anyhow::anyhow!("Не удалось проверить сохранённую базу"))?;
        ensure!(
            check.num_entries() == self.db.num_entries(),
            "Ошибка проверки базы"
        );
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        if self.revision.is_empty() {
            file.persist_noclobber(&target)?;
        } else {
            file.persist(&target)?;
        }
        self.revision = revision(&bytes);
        Ok(())
    }

    pub fn edit(&self, id: EntryId) -> Result<Edit> {
        let row = self.db.entry(id).context("Запись не найдена")?;
        Ok(Edit {
            id: Some(id),
            title: row.get_title().unwrap_or_default().into(),
            user: row.get_username().unwrap_or_default().into(),
            url: row.get_url().unwrap_or_default().into(),
            password: Zeroizing::new(row.get_password().unwrap_or_default().into()),
            profile: row.get(SCOPE).and_then(|s| Uuid::parse_str(s).ok()),
        })
    }

    pub fn change(&self, data: &Path, edit: Edit, delete: bool) -> Result<Self> {
        let mut updated = Self {
            db: self.db.clone(),
            key: self.key.clone(),
            revision: self.revision.clone(),
        };
        if delete {
            updated
                .db
                .entry_mut(edit.id.context("Не выбрана запись")?)
                .context("Запись не найдена")?
                .remove();
        } else {
            ensure!(
                !edit.title.trim().is_empty() && !edit.password.is_empty(),
                "Заполните название и пароль"
            );
            let mut root;
            let mut row = if let Some(id) = edit.id {
                updated.db.entry_mut(id).context("Запись не найдена")?
            } else {
                root = updated.db.root_mut();
                root.add_entry()
            };
            row.set_unprotected("Title", edit.title.trim());
            row.set_unprotected("URL", edit.url.trim());
            row.set_protected("UserName", edit.user);
            row.set_protected("Password", edit.password.as_str());
            row.set_unprotected(
                SCOPE,
                edit.profile.map(|v| v.to_string()).unwrap_or_default(),
            );
        }
        updated.commit(data)?;
        Ok(updated)
    }

    pub fn export(&self, data: &Path, to: &Path) -> Result<()> {
        ensure!(
            to.is_absolute()
                && to
                    .extension()
                    .is_some_and(|v| v.eq_ignore_ascii_case("kdbx")),
            "Укажите новый файл .kdbx"
        );
        let bytes = read(&path(data))?;
        ensure!(
            revision(&bytes) == self.revision,
            "База изменилась, откройте её заново"
        );
        let mut file = tempfile::NamedTempFile::new_in(to.parent().context("Укажите папку")?)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(to)
            .context("Не удалось сохранить копию. Выберите новое имя")?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/vault.rs"]
mod tests;
