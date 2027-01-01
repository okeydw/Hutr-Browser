pub mod desk;
pub mod error;
pub mod import;
pub mod journal;
pub mod organization;
pub mod secrets;

pub use desk::schema as desk_schema;
pub use error::StoreError;
pub use hutr_core::Bookmark;
pub use journal::Journal;
pub use secrets::Secrets;

use anyhow::{Context, Result};
use hutr_core::{
    model::{Config, ProfileSettings},
    organization::{Changes, Details},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, sync::Mutex};
use uuid::Uuid;

const ACTIVITY_LIMIT: usize = 150;

pub struct Store(pub(crate) Mutex<Connection>, tokio::sync::watch::Sender<()>);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK(id=1), json TEXT NOT NULL);
             INSERT OR IGNORE INTO settings VALUES (1, '{}');
             CREATE TABLE IF NOT EXISTS profile_details (id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS profile_usage (id TEXT PRIMARY KEY, last_launch INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS workspace_options (id TEXT PRIMARY KEY, json TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS recent_profile_usage ON profile_usage(last_launch DESC, id);
             CREATE TABLE IF NOT EXISTS activity (id INTEGER PRIMARY KEY, category TEXT NOT NULL, json TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS activity_category_id ON activity (category, id);
             CREATE TABLE IF NOT EXISTS active_runs (
                 profile_id TEXT PRIMARY KEY, run_id TEXT NOT NULL UNIQUE,
                 scenario_id TEXT NOT NULL, writer TEXT NOT NULL,
                 started_at INTEGER NOT NULL, step INTEGER NOT NULL, total INTEGER NOT NULL
             );",
        )?;
        desk::schema(&connection)?;
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 2 {
            let raw: String =
                tx.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
            let mut document: Value = serde_json::from_str(&raw)?;
            let config: Config = serde_json::from_value(document.clone())?;
            let fields = document
                .as_object_mut()
                .context("Ожидается объект конфигурации")?;
            if version == 0 {
                if let Some(search) = fields.remove("defaultSearchEngine") {
                    for (id, profile) in &config.profiles {
                        let preset = profile.preset_id.and_then(|key| config.presets.get(&key));
                        if profile.settings.search_engine.is_none()
                            && preset.and_then(|p| p.search_engine.as_ref()).is_none()
                        {
                            fields["profiles"][id.to_string()]["settings"]["searchEngine"] =
                                search.clone();
                        }
                    }
                }
            }
            let presets = fields
                .entry("presets")
                .or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .context("Ожидается список пресетов")?;
            for preset in ProfileSettings::starter_presets() {
                if version == 1 && !matches!(preset.name.as_str(), "iOS" | "Android") {
                    continue;
                }
                if !config
                    .presets
                    .values()
                    .any(|existing| existing.name == preset.name)
                {
                    presets.insert(Uuid::new_v4().to_string(), serde_json::to_value(preset)?);
                }
            }
            tx.execute(
                "UPDATE settings SET json=?1 WHERE id=1",
                [serde_json::to_string(&document)?],
            )?;
            tx.pragma_update(None, "user_version", 2)?;
        }
        tx.commit()?;
        Ok(Self(
            Mutex::new(connection),
            tokio::sync::watch::channel(()).0,
        ))
    }

    pub fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.1.subscribe()
    }

    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dest.exists() {
            let _ = std::fs::remove_file(dest);
        }
        let target = dest
            .to_str()
            .context("Путь к резервной копии базы должен быть в UTF-8")?;
        let conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        conn.execute("VACUUM INTO ?1", [target])?;
        Ok(())
    }

    pub fn snapshot(&self) -> Result<Config> {
        let conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let data: String =
            conn.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
        Ok(serde_json::from_str(&data)?)
    }

    pub fn update<T>(&self, apply: impl FnOnce(&mut Config) -> Result<T>) -> Result<T> {
        self.update_with_details(|config, _| apply(config))
    }

    pub fn snapshot_for_start<T>(
        &self,
        id: Uuid,
        acquire: impl FnOnce() -> Result<T>,
    ) -> Result<(Config, T)> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let data: String =
            tx.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
        let config: Config = serde_json::from_str(&data)?;
        anyhow::ensure!(config.profiles.contains_key(&id), "Профиль не найден");
        anyhow::ensure!(
            !config.archived_at.contains_key(&id),
            "Сначала восстановите профиль из архива"
        );
        let lock = acquire()?;
        tx.commit()?;
        Ok((config, lock))
    }

    pub fn update_with_details<T>(
        &self,
        apply: impl FnOnce(&mut Config, &Connection) -> Result<T>,
    ) -> Result<T> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction()?;
        let data: String =
            tx.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
        let mut config = serde_json::from_str(&data)?;
        let result = apply(&mut config, &tx)?;
        tx.execute(
            "UPDATE settings SET json=?1 WHERE id=1",
            params![serde_json::to_string(&config)?],
        )?;
        tx.commit()?;
        self.1.send_replace(());
        Ok(result)
    }

    pub fn profile_snapshot(&self) -> Result<(Config, BTreeMap<Uuid, Details>)> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction()?;
        let data: String =
            tx.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
        let config: Config = serde_json::from_str(&data)?;
        let mut details = BTreeMap::new();
        {
            let mut query = tx.prepare("SELECT id,json FROM profile_details")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                if let Ok(id) = Uuid::parse_str(&key) {
                    if config.profiles.contains_key(&id) {
                        details.insert(id, serde_json::from_str(&row.get::<_, String>(1)?)?);
                    }
                }
            }
        }
        tx.commit()?;
        Ok((config, details))
    }

    pub fn workspace(&self, id: Uuid) -> Result<hutr_core::workspace::Options> {
        let conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM workspace_options WHERE id=?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or_default())
    }

    pub fn set_workspace(
        &self,
        id: Uuid,
        expected: &hutr_core::workspace::Options,
        value: &hutr_core::workspace::Options,
    ) -> Result<()> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT json FROM workspace_options WHERE id=?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        let old = raw
            .map(|s| serde_json::from_str::<hutr_core::workspace::Options>(&s))
            .transpose()?
            .unwrap_or_default();
        anyhow::ensure!(
            &old == expected,
            "Настройки уже изменились. Выберите профиль заново"
        );
        let key = id.to_string();
        let runtime: Option<String> = tx
            .query_row(
                "SELECT COALESCE(json_extract(p.value,'$.settings.runtime'),'local') FROM settings,json_each(settings.json,'$.profiles') p WHERE p.key=?1",
                [&key],
                |r| r.get(0),
            )
            .optional()?;
        anyhow::ensure!(runtime.is_some(), "Профиль не найден");
        anyhow::ensure!(
            runtime.as_deref() == Some("local")
                || (!value.shared_folders && value.managed.is_none() && !value.system_chrome),
            "Контейнер использует собственные папки и Chromium"
        );
        tx.execute(
            "INSERT INTO workspace_options(id,json) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET json=excluded.json",
            params![key, serde_json::to_string(value)?],
        )?;
        tx.commit()?;
        self.1.send_replace(());
        Ok(())
    }

    pub fn record_launch(&self, id: Uuid, at: u64) -> Result<()> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO profile_usage(id,last_launch) VALUES (?1,?2)
             ON CONFLICT(id) DO UPDATE SET last_launch=MAX(last_launch,excluded.last_launch)",
            params![id.to_string(), at],
        )?;
        tx.execute(
            "INSERT INTO profile_totals(id,launches) VALUES(?1,1) ON CONFLICT(id) DO UPDATE SET launches=launches+1",
            [id.to_string()],
        )?;
        desk::log(&tx, id, "Сеанс запущен", None)?;
        tx.commit()?;
        Ok(())
    }

    pub fn panel_snapshot(&self) -> Result<(Config, Value)> {
        let (config, details) = self.profile_snapshot()?;
        let mut public = serde_json::to_value(&config)?;
        {
            let conn = self
                .0
                .lock()
                .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
            desk::decorate(&conn, &mut public["profiles"])?;
            let mut query = conn.prepare_cached(
                "SELECT id,last_launch FROM profile_usage ORDER BY last_launch DESC, id",
            )?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(item) = public["profiles"].get_mut(row.get::<_, String>(0)?) {
                    item["lastLaunch"] = Value::from(row.get::<_, u64>(1)?);
                }
            }
        }
        for (id, info) in details {
            public["profiles"][id.to_string()]["organization"] = serde_json::to_value(info)?;
        }
        for item in public["profiles"]
            .as_object_mut()
            .into_iter()
            .flat_map(|m| m.values_mut())
        {
            let locked = !item["passwordLock"].is_null();
            if let Some(obj) = item.as_object_mut() {
                obj.remove("passwordLock");
                if locked {
                    obj.insert("hasPassword".into(), Value::Bool(true));
                }
            }
        }
        public
            .as_object_mut()
            .context("Ожидается объект конфигурации")?
            .remove("archivedAt");
        let mut archive = serde_json::Map::new();
        if let Some(profiles) = public["profiles"].as_object_mut() {
            for (id, timestamp) in &config.archived_at {
                let key = id.to_string();
                if let Some(mut item) = profiles.remove(&key) {
                    item["archivedAt"] = Value::from(*timestamp);
                    archive.insert(key, item);
                }
            }
        }
        public["archivedProfiles"] = Value::Object(archive);
        public["statusCatalog"] = serde_json::to_value(self.status_catalog()?)?;
        public["folderCatalog"] = serde_json::to_value(self.folder_catalog()?)?;
        Ok((config, public))
    }

    pub fn organize(&self, ids: Vec<Uuid>, changes: Changes) -> Result<usize> {
        let ids = ids.into_iter().collect::<std::collections::BTreeSet<_>>();
        anyhow::ensure!(!ids.is_empty(), "Не выбраны профили");
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let data: String =
            tx.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
        let config: Config = serde_json::from_str(&data)?;
        for &id in &ids {
            anyhow::ensure!(
                !config.archived_at.contains_key(&id),
                "Сначала восстановите профиль из архива"
            );
            anyhow::ensure!(
                config.profiles.contains_key(&id),
                "Один из выбранных профилей удалён. Обновите список"
            );
            let next = organization::read_details(&tx, id)?.changed(&changes)?;
            organization::write_details(&tx, id, &next)?;
            if !next.folder.is_empty() {
                tx.execute(
                    "INSERT OR IGNORE INTO folder_catalog(name,position,pinned) VALUES(?1,0,0)",
                    [&next.folder],
                )?;
            }
            desk::log(&tx, id, "Организация профиля", None)?;
        }
        tx.commit()?;
        self.1.send_replace(());
        Ok(ids.len())
    }

    pub fn append_activity(&self, category: &str, value: &Value) -> Result<()> {
        self.append_activities(category, std::iter::once(value))
    }

    fn append_activities<'a>(
        &self,
        category: &str,
        values: impl Iterator<Item = &'a Value>,
    ) -> Result<()> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction()?;
        Self::insert_activities(&tx, category, values)?;
        tx.commit()?;
        self.1.send_replace(());
        Ok(())
    }

    pub(crate) fn insert_activities<'a>(
        tx: &Connection,
        category: &str,
        values: impl Iterator<Item = &'a Value>,
    ) -> Result<()> {
        {
            let mut insert =
                tx.prepare_cached("INSERT INTO activity (category, json) VALUES (?1, ?2)")?;
            for value in values {
                insert.execute(params![category, value.to_string()])?;
                if category == journal::CATEGORY {
                    journal::update_progress(tx, value)?;
                }
            }
        }
        tx.execute(
            "DELETE FROM activity WHERE category = ?1 AND id < (
                SELECT id FROM activity WHERE category = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2
            )",
            (category, ACTIVITY_LIMIT - 1),
        )?;
        Ok(())
    }

    pub fn activity(&self, category: &str) -> Result<Vec<Value>> {
        let conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let mut query =
            conn.prepare("SELECT json FROM activity WHERE category = ?1 ORDER BY id DESC")?;
        let records = query.query_map([category], |row| row.get::<_, String>(0))?;
        records
            .map(|record| Ok(serde_json::from_str(&record?)?))
            .collect()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/storage.rs"]
mod tests;
