use super::Store;
use crate::model::{Config, web_url};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

pub(super) fn schema(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS profile_work(id TEXT PRIMARY KEY,label TEXT NOT NULL,color INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS profile_totals(id TEXT PRIMARY KEY, launches INTEGER NOT NULL DEFAULT 0, seconds INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS profile_log(n INTEGER PRIMARY KEY, id TEXT NOT NULL, stamp INTEGER NOT NULL, event TEXT NOT NULL, duration INTEGER);
        CREATE INDEX IF NOT EXISTS profile_log_id ON profile_log(id,n DESC);
        CREATE TABLE IF NOT EXISTS bookmarks(id TEXT PRIMARY KEY,title TEXT NOT NULL,url TEXT NOT NULL,targets TEXT NOT NULL,revision INTEGER NOT NULL);")?;
    Ok(())
}

pub(crate) fn log(db: &Connection, id: Uuid, event: &str, duration: Option<u64>) -> Result<()> {
    let key = id.to_string();
    db.execute(
        "INSERT INTO profile_log(id,stamp,event,duration) VALUES(?1,unixepoch(),?2,?3)",
        params![key, event, duration],
    )?;
    db.execute("DELETE FROM profile_log WHERE id=?1 AND n<=(SELECT n FROM profile_log WHERE id=?1 ORDER BY n DESC LIMIT 1 OFFSET 100)",[key])?;
    Ok(())
}

pub(super) fn decorate(db: &Connection, profiles: &mut Value) -> Result<()> {
    let mut query = db.prepare_cached("SELECT id,label,color FROM profile_work")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(item) = profiles.get_mut(row.get::<_, String>(0)?) {
            item["workStatus"] =
                json!({"label":row.get::<_,String>(1)?,"color":row.get::<_,u8>(2)?});
        }
    }
    let mut query = db.prepare_cached("SELECT id,launches,seconds FROM profile_totals")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(item) = profiles.get_mut(row.get::<_, String>(0)?) {
            item["launches"] = json!(row.get::<_, u64>(1)?);
            item["workSeconds"] = json!(row.get::<_, u64>(2)?);
        }
    }
    Ok(())
}

#[derive(Clone, Default, Debug, Serialize)]
pub(crate) struct Bookmark {
    #[serde(skip)]
    pub id: Uuid,
    pub title: String,
    pub url: String,
    #[serde(skip)]
    pub targets: BTreeSet<Uuid>,
    #[serde(skip)]
    pub revision: u64,
}

pub(crate) fn remove_profile(db: &Connection, id: Uuid) -> Result<()> {
    for sql in [
        "DELETE FROM profile_log WHERE id=?1",
        "DELETE FROM profile_work WHERE id=?1",
        "DELETE FROM profile_totals WHERE id=?1",
    ] {
        db.execute(sql, [id.to_string()])?;
    }
    db.execute("DELETE FROM bookmarks WHERE json_array_length(targets)=1 AND json_extract(targets,'$[0]')=?1",[id.to_string()])?;
    db.execute("UPDATE bookmarks SET targets=(SELECT json_group_array(value) FROM json_each(bookmarks.targets) WHERE value<>?1),revision=revision+1 WHERE EXISTS(SELECT 1 FROM json_each(bookmarks.targets) WHERE value=?1)",[id.to_string()])?;
    Ok(())
}

impl Store {
    pub fn edit_desk<T>(&self, apply: impl FnOnce(&Config, &Connection) -> Result<T>) -> Result<T> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let data: String =
            tx.query_row("SELECT json FROM settings WHERE id=1", [], |row| row.get(0))?;
        let result = apply(&serde_json::from_str(&data)?, &tx)?;
        tx.commit()?;
        self.1.send_replace(());
        Ok(result)
    }

    pub fn set_label(&self, ids: &BTreeSet<Uuid>, label: &str, color: u8) -> Result<()> {
        let label = label.trim();
        ensure!(!ids.is_empty(), "Выберите хотя бы один профиль");
        ensure!(
            color < 7 && label.chars().count() <= 40 && !label.chars().any(char::is_control),
            "Введите статус до 40 символов в одну строку"
        );
        self.edit_desk(|config,db|{
            for &id in ids{
                ensure!(config.profiles.contains_key(&id)&&!config.archived_at.contains_key(&id),"Состав профилей изменился");
                if label.is_empty(){
                    db.execute("DELETE FROM profile_work WHERE id=?1",[id.to_string()])?;
                }else{
                    db.execute("INSERT INTO profile_work(id,label,color) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET label=excluded.label,color=excluded.color",params![id.to_string(),label,color])?;
                }
                log(db,id,if label.is_empty(){"Статус снят"}else{"Статус изменён"},None)?;
            }
            Ok(())
        })
    }

    pub fn record_stop(&self, id: Uuid, duration: u64) -> Result<()> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE profile_totals SET seconds=seconds+?2 WHERE id=?1",
            params![id.to_string(), duration],
        )?;
        log(&tx, id, "Сеанс завершён", Some(duration))?;
        tx.commit()?;
        Ok(())
    }

    pub fn profile_log(&self, id: Uuid) -> Result<Vec<(u64, String, Option<u64>)>> {
        let conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let mut q = conn.prepare_cached(
            "SELECT stamp,event,duration FROM profile_log WHERE id=?1 ORDER BY n DESC LIMIT 100",
        )?;
        Ok(
            q.query_map([id.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?,
        )
    }

    pub fn bookmarks(&self, profile: Option<Uuid>) -> Result<Vec<Bookmark>> {
        let conn = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let mut q = conn
            .prepare_cached("SELECT id,title,url,targets,revision FROM bookmarks ORDER BY rowid")?;
        let mut rows = q.query([])?;
        let mut list = Vec::new();
        while let Some(r) = rows.next()? {
            let targets: BTreeSet<Uuid> = serde_json::from_str(&r.get::<_, String>(3)?)?;
            if profile.is_some_and(|id| !targets.is_empty() && !targets.contains(&id)) {
                continue;
            }
            let url: String = r.get(2)?;
            web_url(&url)?;
            list.push(Bookmark {
                id: r.get::<_, String>(0)?.parse()?,
                title: r.get(1)?,
                url,
                targets,
                revision: r.get(4)?,
            });
        }
        Ok(list)
    }

    pub fn save_bookmark(&self, item: &Bookmark, delete: bool) -> Result<()> {
        self.edit_desk(|config,db|{
            let key=item.id.to_string();
            let current:Option<u64>=db.query_row("SELECT revision FROM bookmarks WHERE id=?1",[&key],|r|r.get(0)).optional()?;
            ensure!(current==Some(item.revision)||item.revision==0&&current.is_none()&&!delete,"Закладка изменилась. Откройте список заново");
            if delete{
                db.execute("DELETE FROM bookmarks WHERE id=?1",[&key])?;
                return Ok(());
            }
            if current.is_none(){ensure!(db.query_row("SELECT count(*) FROM bookmarks",[],|r|r.get::<_,usize>(0))?<256,"В библиотеке уже 256 закладок");}
            let title=item.title.trim();
            ensure!(!title.is_empty()&&title.chars().count()<=80&&!title.chars().any(char::is_control),"Укажите название до 80 символов");
            let url=web_url(item.url.trim())?.to_string();
            ensure!(url.len()<=4096,"Ссылка длиннее 4096 байт");
            for id in &item.targets {
                let profile=config.profiles.get(id).context("Профиль удалён")?;
                ensure!(profile.settings.runtime==crate::model::ProfileRuntime::Local,"Закладки доступны локальным профилям");
            }
            db.execute("INSERT INTO bookmarks(id,title,url,targets,revision) VALUES(?1,?2,?3,?4,1) ON CONFLICT(id) DO UPDATE SET title=excluded.title,url=excluded.url,targets=excluded.targets,revision=revision+1",
                params![key,title,url,serde_json::to_string(&item.targets)?])?;
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/desk_store.rs"]
mod desk_store;
