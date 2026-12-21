use super::Store;
use anyhow::{Context, Result};
use hutr_core::model::ProfileRuntime;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;
use uuid::Uuid;

mod recovery;
pub(super) use recovery::update_progress;

pub(crate) const CATEGORY: &str = "journal";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Profile,
    Busy,
    Capacity,
    IsolatedSettings,
    Runtime,
    Connection,
    Chromium,
    FirstTab,
    StartUrls,
    Webdriver,
    StartPage,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Queued,
    Running,
    Paused,
    WaitingProxy,
    Ambiguous,
    Completed,
    Cancelled,
    Failed,
    Interrupted,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Healthy,
    Degraded,
    Offline,
    CheckUnavailable,
    Disabled,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    Startup,
    Disabled,
    Offline,
    Recovered,
    Removed,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    profile_id: Uuid,
    from: Option<Uuid>,
    to: Option<Uuid>,
    reason: Reason,
    duration_ms: u64,
    generation: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "details", rename_all_fields = "camelCase")]
enum Event {
    #[serde(rename = "profile.started")]
    Started {
        id: Uuid,
        waiting_proxy: bool,
        runtime: ProfileRuntime,
        webdriver: bool,
    },
    #[serde(rename = "profile.stopped")]
    Stopped { id: Uuid },
    #[serde(rename = "profile.start.failed")]
    Failed {
        id: Uuid,
        stage: Stage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_page_number: Option<usize>,
        webdriver: bool,
    },
    #[serde(rename = "run.state.changed")]
    Run {
        id: Uuid,
        profile_id: Uuid,
        scenario_id: Uuid,
        state: State,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<u64>,
        step: usize,
        total: usize,
    },
    #[serde(rename = "run.step.finished")]
    Step {
        id: Uuid,
        profile_id: Uuid,
        scenario_id: Uuid,
        step: usize,
        total: usize,
        skipped: bool,
    },
    #[serde(rename = "proxy.health.changed")]
    Health {
        id: Uuid,
        status: Status,
        latency_ms: Option<u64>,
    },
    #[serde(rename = "proxy.switched")]
    Switched(Change),
    #[serde(rename = "proxy.waiting")]
    Waiting(Change),
}

#[derive(Serialize, Deserialize)]
struct Record {
    id: Uuid,
    time: u64,
    writer: Uuid,
    #[serde(flatten)]
    event: Event,
}

#[derive(Default)]
struct Buffer {
    pending: VecDeque<Value>,
    skipped: bool,
    cache: Option<Snapshot>,
}

struct Snapshot {
    revision: (i64, u64),
    entries: Vec<Value>,
}

impl Buffer {
    fn flush(&mut self, store: &Store) -> Result<()> {
        if !self.pending.is_empty() {
            store.append_activities(CATEGORY, self.pending.iter())?;
            self.pending.clear();
        }
        Ok(())
    }
}

pub struct Journal {
    writer: Uuid,
    buffer: Mutex<Buffer>,
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

impl Journal {
    pub fn new() -> Self {
        Self {
            writer: Uuid::new_v4(),
            buffer: Mutex::default(),
        }
    }

    pub fn record(&self, store: &Store, event: &Value) {
        let mut buffer = self.buffer.lock().unwrap();
        buffer.cache = None;
        let mut data = event.clone();
        data["writer"] = self.writer.to_string().into();
        let Ok(record) = serde_json::from_value::<Record>(data).and_then(serde_json::to_value)
        else {
            buffer.skipped = true;
            return;
        };
        if buffer.pending.len() == super::ACTIVITY_LIMIT {
            buffer.pending.pop_front();
            buffer.skipped = true;
        }
        buffer.pending.push_back(record);
        let _ = buffer.flush(store);
    }

    pub fn flush(&self, store: &Store) -> Result<()> {
        self.buffer.lock().unwrap().flush(store)
    }

    pub fn snapshot(&self, store: &Store) -> Result<(Vec<Value>, bool)> {
        let mut buffer = self.buffer.lock().unwrap();
        let mut incomplete = buffer.skipped || !buffer.pending.is_empty();
        let conn = store
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let revision = (
            conn.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))?,
            conn.total_changes(),
        );
        if let Some(cache) = &buffer.cache {
            if cache.revision == revision {
                return Ok((cache.entries.clone(), false));
            }
        }
        let mut query = conn.prepare_cached(
            "SELECT json, CASE WHEN json_valid(json) THEN
                strftime('%d.%m.%Y', json_extract(json, '$.time'), 'unixepoch') END
             FROM activity WHERE category = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let mut rows = query.query((CATEGORY, super::ACTIVITY_LIMIT - buffer.pending.len()))?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let Ok(raw) = row.get_ref(0)?.as_str() else {
                incomplete = true;
                continue;
            };
            let Ok(record) = serde_json::from_str::<Record>(raw) else {
                incomplete = true;
                continue;
            };
            let Some(date) = row.get::<_, Option<String>>(1)? else {
                incomplete = true;
                continue;
            };
            let mut item = self.public(&record)?;
            item["dateUtc"] = date.into();
            entries.push(item);
        }
        entries.reverse();
        for pending in &buffer.pending {
            let mut item = self.public(&serde_json::from_value(pending.clone())?)?;
            item["pending"] = true.into();
            entries.push(item);
        }
        if !incomplete {
            buffer.cache = Some(Snapshot {
                revision,
                entries: entries.clone(),
            });
        }
        Ok((entries, incomplete))
    }

    fn public(&self, record: &Record) -> Result<Value> {
        let mut item = serde_json::to_value(record)?;
        let fields = item
            .as_object_mut()
            .context("Некорректное событие журнала")?;
        fields.remove("writer");
        fields.insert(
            "currentInstance".into(),
            Value::Bool(record.writer == self.writer),
        );
        Ok(item)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/journal_storage.rs"]
mod tests;
