use super::{CATEGORY, Event, Journal, Record, State, Store};
use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use rusqlite::{TransactionBehavior, params};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::path::Path;
use uuid::Uuid;

pub(crate) fn update_progress(tx: &rusqlite::Connection, row: &Value) -> Result<()> {
    let details = &row["details"];
    match row["type"].as_str() {
        Some("run.step.finished") => {
            tx.execute(
                "UPDATE active_runs SET step = min(total - 1, ?2 + 1) WHERE run_id = ?1",
                params![details["id"].as_str(), details["step"].as_u64()],
            )?;
        }
        Some("run.state.changed")
            if matches!(
                details["state"].as_str(),
                Some("completed" | "failed" | "cancelled" | "interrupted")
            ) =>
        {
            tx.execute(
                "DELETE FROM active_runs WHERE run_id = ?1",
                [details["id"].as_str()],
            )?;
        }
        _ => {}
    }
    Ok(())
}

fn lock(data: &Path, profile: Uuid) -> std::io::Result<Option<File>> {
    let directory = hutr_core::paths::AppDirs::load(data).profile_dir(profile);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join(".hutr-run.lock"))?;
    match FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn interrupted(tx: &rusqlite::Connection, profile: Uuid, now: u64) -> Result<()> {
    use rusqlite::OptionalExtension;
    let row = tx
        .query_row(
            "SELECT run_id, scenario_id, writer, started_at, step, total FROM active_runs WHERE profile_id = ?1",
            [profile.to_string()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u64>(3)?,
                    r.get::<_, usize>(4)?,
                    r.get::<_, usize>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((run, scenario, writer, started_at, step, total)) = row else {
        return Ok(());
    };
    ensure!(step < total && total <= 100, "Повреждён номер шага сценария");
    let record = Record {
        id: Uuid::new_v4(),
        writer: writer.parse()?,
        time: now,
        event: Event::Run {
            id: run.parse()?,
            profile_id: profile,
            scenario_id: scenario.parse()?,
            started_at: Some(started_at),
            state: State::Interrupted,
            step,
            total,
        },
    };
    Store::insert_activities(
        tx,
        CATEGORY,
        std::iter::once(&serde_json::to_value(record)?),
    )
}

impl Journal {
    pub fn recover(&self, store: &Store, data: &Path, now: u64) -> Result<()> {
        let mut skipped = false;
        let mut conn = store
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let mut tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut query =
            tx.prepare("SELECT profile_id FROM active_runs ORDER BY started_at, rowid")?;
        let profiles = query
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Vec<_>>();
        drop(query);
        for key in profiles {
            let Some(profile) = key.ok().and_then(|s| s.parse::<Uuid>().ok()) else {
                skipped = true;
                continue;
            };
            let _guard = match lock(data, profile) {
                Ok(Some(file)) => Some(file),
                Ok(None) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => {
                    skipped = true;
                    continue;
                }
            };
            let mut savepoint = tx.savepoint()?;
            if interrupted(&savepoint, profile, now).is_err() {
                savepoint.rollback()?;
                skipped = true;
            }
            savepoint.commit()?;
        }
        tx.commit()?;
        drop(conn);
        if skipped {
            self.buffer.lock().unwrap().skipped = true;
        }
        Ok(())
    }

    pub fn begin_run(
        &self,
        store: &Store,
        data: &Path,
        profile: Uuid,
        id: Uuid,
        scenario: Uuid,
        started_at: u64,
        total: usize,
    ) -> Result<File> {
        let guard = lock(data, profile)?.context("Профиль занят сценарием")?;
        let mut conn = store
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище недоступно"))?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        interrupted(&tx, profile, started_at)?;
        tx.execute(
            "INSERT INTO active_runs (profile_id, run_id, scenario_id, writer, started_at, step, total)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![
                profile.to_string(),
                id.to_string(),
                scenario.to_string(),
                self.writer.to_string(),
                started_at,
                total
            ],
        )?;
        tx.commit()?;
        Ok(guard)
    }
}
