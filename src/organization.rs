use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Details {
    pub folder: String,
    pub tags: Vec<String>,
    pub note: String,
    pub pinned: bool,
}

pub(crate) use hutr_browser::sdk::ProfileChanges as Changes;

fn tags(values: Vec<String>) -> Result<Vec<String>> {
    let mut keys = BTreeSet::new();
    let mut output = Vec::new();
    for tag in values {
        let tag = tag.trim();
        if tag.is_empty() || !keys.insert(tag.to_lowercase()) {
            continue;
        }
        ensure!(
            tag.chars().count() <= 40 && !tag.contains(',') && !tag.chars().any(char::is_control),
            "Метка должна содержать до 40 символов без запятых и переносов строки"
        );
        output.push(tag.to_owned());
    }
    ensure!(output.len() <= 24, "В профиле может быть до 24 меток");
    Ok(output)
}

impl Details {
    pub fn normalized(mut self) -> Result<Self> {
        self.folder = self.folder.trim().to_owned();
        ensure!(
            self.folder.chars().count() <= 80 && !self.folder.chars().any(char::is_control),
            "Укажите название папки до 80 символов в одну строку"
        );
        self.note = self.note.replace("\r\n", "\n").trim().to_owned();
        ensure!(
            self.note.chars().count() <= 4000
                && !self
                    .note
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t'),
            "Заметка может содержать до 4000 символов"
        );
        self.tags = tags(self.tags)?;
        Ok(self)
    }

    pub fn read(db: &Connection, id: Uuid) -> Result<Self> {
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

    pub fn write(&self, db: &Connection, id: Uuid) -> Result<()> {
        if self == &Self::default() {
            db.execute("DELETE FROM profile_details WHERE id=?1", [id.to_string()])?;
        } else {
            db.execute("INSERT INTO profile_details(id,json) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET json=excluded.json",
                params![id.to_string(),serde_json::to_string(self)?])?;
        }
        Ok(())
    }
}

impl Details {
    pub fn changed(mut self, changes: &Changes) -> Result<Self> {
        let add = tags(changes.add_tags.clone())?;
        let remove: BTreeSet<_> = tags(changes.remove_tags.clone())?
            .into_iter()
            .map(|t| t.to_lowercase())
            .collect();
        ensure!(
            changes.folder.is_some()
                || changes.pinned.is_some()
                || !add.is_empty()
                || !remove.is_empty(),
            "Выберите хотя бы одно изменение"
        );
        ensure!(
            !add.iter().any(|t| remove.contains(&t.to_lowercase())),
            "Одну метку нельзя добавить и удалить одновременно"
        );
        if let Some(folder) = &changes.folder {
            self.folder = folder.clone();
        }
        if let Some(pinned) = changes.pinned {
            self.pinned = pinned;
        }
        self.tags
            .retain(|tag| !remove.contains(&tag.to_lowercase()));
        self.tags.extend(add);
        self.normalized()
    }
}

#[cfg(test)]
#[path = "../tests/unit/organization.rs"]
mod tests;
