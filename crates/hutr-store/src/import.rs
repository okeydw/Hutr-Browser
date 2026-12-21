use crate::{desk, organization::write_details, Store};
use anyhow::Result;
use hutr_core::profile_import::{check, Row};
use uuid::Uuid;

pub fn save(store: &Store, rows: &[Row]) -> Result<()> {
    store.update_with_details(|config, db| {
        check(rows, config)?;
        for row in rows {
            let id = Uuid::new_v4();
            config.profiles.insert(id, row.profile.clone());
            write_details(db, id, &row.details)?;
            if !row.details.folder.is_empty() {
                db.execute(
                    "INSERT OR IGNORE INTO folder_catalog(name,position,pinned) VALUES(?1,0,0)",
                    [&row.details.folder],
                )?;
            }
            if !row.label.is_empty() {
                db.execute(
                    "INSERT INTO profile_work(id,label,color) VALUES(?1,?2,0)",
                    rusqlite::params![id.to_string(), row.label],
                )?;
            }
            if !row.cookies.is_empty() {
                db.execute(
                    "INSERT INTO profile_cookies(id,json,updated_at) VALUES(?1,?2,unixepoch())",
                    rusqlite::params![id.to_string(), serde_json::to_string(&row.cookies)?],
                )?;
            }
            desk::log(db, id, "Импорт профиля", None)?;
        }
        Ok(())
    })
}
