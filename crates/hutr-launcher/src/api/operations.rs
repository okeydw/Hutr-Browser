use super::{dispatch, Manager, Rpc};
use anyhow::{bail, ensure, Context, Result};
use futures_util::FutureExt;
use ring::digest::{digest, Digest, SHA256};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    panic::AssertUnwindSafe,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::{watch, Semaphore};
use uuid::Uuid;

const RETENTION: Duration = Duration::from_secs(15 * 60);
const MAX_ACTIVE: usize = 8;
const MAX_RECORDS: usize = 256;
const MAX_RESULT_BYTES: usize = 128 * 1024;

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    SubmitOperation {
        key: Uuid,
        command: Value,
    },
    GetOperation {
        id: Uuid,
        #[serde(default, rename = "waitMs")]
        wait_ms: u64,
    },
    CancelStartBatch {
        id: Uuid,
    },
}

struct Snapshot {
    finished: Option<Instant>,
    response: Value,
}

struct Entry {
    id: Uuid,
    digest: Digest,
    updates: watch::Sender<Snapshot>,
}

pub(super) struct Registry {
    entries: Mutex<HashMap<Uuid, Entry>>,
    slots: Arc<Semaphore>,
    closing: Arc<AtomicBool>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            slots: Arc::new(Semaphore::new(MAX_ACTIVE)),
            closing: Arc::default(),
        }
    }
}

impl Registry {
    pub(super) async fn shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        if let Ok(_drained) = self.slots.acquire_many(MAX_ACTIVE as u32).await {
            self.slots.close();
        }
    }

    fn current(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Entry>> {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, entry| {
            entry
                .updates
                .borrow()
                .finished
                .is_none_or(|at| at.elapsed() < RETENTION)
        });
        entries
    }

    pub(super) async fn handle(&self, manager: Arc<Manager>, request: Request) -> Result<Value> {
        match request {
            Request::SubmitOperation { key, command } => self.submit(manager, key, command),
            Request::GetOperation { id, wait_ms } => self.get(id, wait_ms).await,
            Request::CancelStartBatch { id } => self.cancel_batch(id),
        }
    }

    fn lookup(&self, id: Uuid) -> Result<watch::Sender<Snapshot>> {
        Ok(self
            .current()
            .values()
            .find(|e| e.id == id)
            .context("Операция не найдена или истёк срок хранения")?
            .updates
            .clone())
    }

    fn cancel_batch(&self, id: Uuid) -> Result<Value> {
        let updates = self.lookup(id)?;
        ensure!(
            updates.borrow().response["method"] == "start_batch",
            "Отменить очередь можно только для start_batch"
        );
        updates.send_if_modified(|snapshot| {
            if snapshot.finished.is_some() || snapshot.response["cancelRequested"] == true {
                return false;
            }
            snapshot.response["cancelRequested"] = json!(true);
            true
        });
        let snapshot = updates.borrow();
        Ok(snapshot.response.clone())
    }

    async fn get(&self, id: Uuid, wait_ms: u64) -> Result<Value> {
        ensure!(wait_ms <= 30_000, "Ожидание ограничено 30 000 мс");
        let mut updates = self.lookup(id)?.subscribe();
        if wait_ms > 0 {
            let _ = tokio::time::timeout(
                Duration::from_millis(wait_ms),
                updates.wait_for(|snapshot| snapshot.finished.is_some()),
            )
            .await;
        }
        let snapshot = updates.borrow();
        Ok(snapshot.response.clone())
    }

    fn submit(&self, manager: Arc<Manager>, key: Uuid, mut command: Value) -> Result<Value> {
        ensure!(!key.is_nil(), "Задайте ненулевой UUID операции");
        command.sort_all_objects();
        let hash = digest(&SHA256, &serde_json::to_vec(&command)?);
        let mut command: Rpc =
            serde_json::from_value(command).context("Некорректная команда операции")?;
        let method = match &command {
            Rpc::Start { .. } => "start",
            Rpc::StartBatch { ids, .. } => {
                ensure!(
                    (1..=50).contains(&ids.len()),
                    "Выберите от 1 до 50 профилей"
                );
                "start_batch"
            }
            Rpc::Run { .. } => "run",
            Rpc::Execute { .. } => "execute",
            _ => bail!("Допустимые операции — start, start_batch, run и execute"),
        };
        let mut entries = self.current();
        if let Some(entry) = entries.get(&key) {
            ensure!(
                entry.digest.as_ref() == hash.as_ref(),
                "Этот ключ занят другой командой"
            );
            return Ok(json!({"id":entry.id}));
        }
        ensure!(
            entries.len() < MAX_RECORDS,
            "История операций заполнена. Повторите позже"
        );
        ensure!(
            !self.closing.load(Ordering::Acquire) && !manager.closing(),
            "Hutr завершает работу"
        );
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .context("Нет свободного места для новой операции")?;
        let id = Uuid::new_v4();
        let (sender, _) = watch::channel(Snapshot {
            finished: None,
            response: json!({"id":id, "method":method, "state":"running"}),
        });
        if let Rpc::StartBatch { ids, observe, .. } = &mut command {
            let mut seen = std::collections::HashSet::new();
            ids.retain(|id| seen.insert(*id));
            let order = ids.clone();
            sender.send_modify(|current| {
                current.response["processed"] = json!(0);
                current.response["total"] = json!(order.len());
                current.response["cancelRequested"] = json!(false);
                current.response["result"] = json!({"profiles":[]});
            });
            let progress = sender.clone();
            let closing = self.closing.clone();
            let mut size = 0;
            *observe = Some(Box::new(move |rows| {
                if let Some(row) = rows.last() {
                    size += row.to_string().len() + 1;
                }
                let mut proceed = false;
                progress.send_modify(|current| {
                    let response = &mut current.response;
                    proceed =
                        response["cancelRequested"] != true && !closing.load(Ordering::Acquire);
                    response["processed"] = json!(rows.len());
                    response["currentProfileId"] = json!(order.get(rows.len()).filter(|_| proceed));
                    if size > MAX_RESULT_BYTES {
                        response["result"] = Value::Null;
                    } else if let Some(row) = rows.last() {
                        response["result"]["profiles"]
                            .as_array_mut()
                            .unwrap()
                            .push(row.clone());
                    }
                });
                proceed
            }));
        }
        entries.insert(
            key,
            Entry {
                id,
                digest: hash,
                updates: sender.clone(),
            },
        );
        tokio::spawn(async move {
            let _permit = permit;
            let result = AssertUnwindSafe(dispatch(manager, command))
                .catch_unwind()
                .await;
            let mut response = match result {
                Ok(Ok(value)) => json!({"state":"completed","result":value}),
                Ok(Err(error)) => json!({"state":"failed","error":error.to_string()}),
                Err(_) => {
                    json!({"state":"unknown","error":"Операция прервана. Проверьте результат перед повтором"})
                }
            };
            if response.to_string().len() > MAX_RESULT_BYTES {
                response = json!({"state":"unknown","error":"Ответ превысил 128 КиБ. Проверьте результат перед повтором"});
            }
            response["id"] = json!(id);
            response["method"] = json!(method);
            sender.send_modify(|snapshot| {
                if method == "start_batch" {
                    response["total"] = snapshot.response["total"].clone();
                    response["cancelRequested"] = snapshot.response["cancelRequested"].clone();
                    response["processed"] = match response["result"]["profiles"].as_array() {
                        Some(rows) => json!(rows
                            .iter()
                            .filter(|row| row["state"] != "cancelled")
                            .count()),
                        None => snapshot.response["processed"].clone(),
                    };
                }
                snapshot.finished = Some(Instant::now());
                snapshot.response = response;
            });
        });
        Ok(json!({"id":id}))
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/operations.rs"]
mod tests;
