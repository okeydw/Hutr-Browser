use anyhow::Result;
use hutr_core::organization::Details;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

pub fn read_details(db: &Connection, id: Uuid) -> Result<Details> {
    let data: Option<String> = db
        .query_row(
            "SELECT json FROM profile_details WHERE id=?1",
            [id.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(data
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default())
}

pub fn write_details(db: &Connection, id: Uuid, details: &Details) -> Result<()> {
    if details == &Details::default() {
        db.execute("DELETE FROM profile_details WHERE id=?1", [id.to_string()])?;
    } else {
        db.execute(
            "INSERT INTO profile_details(id,json) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET json=excluded.json",
            params![id.to_string(), serde_json::to_string(details)?],
        )?;
    }
    Ok(())
}
