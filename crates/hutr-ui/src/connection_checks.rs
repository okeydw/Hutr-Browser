use super::*;
use futures_util::FutureExt;
use std::collections::{HashMap, VecDeque, hash_map::Entry};
use tokio::task::JoinHandle;

#[derive(Default)]
pub(super) struct Checks {
    pending: VecDeque<Uuid>,
    active: Option<(Uuid, JoinHandle<Result<Value>>)>,
    scheduled: HashMap<Uuid, bool>,
    finished: usize,
    skipped: usize,
    cancelled: bool,
    errors: HashMap<Uuid, String>,
}

fn available(state: &Value, id: Uuid) -> bool {
    let key = id.to_string();
    let proxy = &state["config"]["proxies"][&key];
    let tunnel = &state["config"]["tunnels"][&key];
    let field = if proxy["enabled"] == true && tunnel.is_null() {
        "proxies"
    } else if proxy.is_null() && tunnel.is_object() {
        "tunnels"
    } else {
        return false;
    };
    state["missingCredentials"][field][&key] != true
        && !state["checking"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|v| v == &key))
}

impl Checks {
    pub fn running(&self) -> bool {
        self.active.is_some() || !self.pending.is_empty()
    }

    pub fn active(&self, id: Uuid) -> bool {
        self.active.as_ref().is_some_and(|(key, _)| *key == id)
    }

    pub fn scheduled(&self, id: Uuid) -> bool {
        self.running() && self.scheduled.contains_key(&id)
    }

    pub fn can_enqueue(&self, state: &Value, id: Uuid) -> bool {
        !(self.cancelled && self.running()) && !self.scheduled(id) && available(state, id)
    }

    pub fn waiting(&self, id: Uuid) -> bool {
        !self.cancelled && self.scheduled.get(&id) == Some(&false)
    }

    pub fn error(&self, id: Uuid) -> Option<&str> {
        self.errors.get(&id).map(String::as_str)
    }

    pub fn enqueue(&mut self, ctx: &Context, state: &Value, ids: impl Iterator<Item = Uuid>) {
        if !self.running() {
            *self = Self::default();
        }
        if self.cancelled {
            return;
        }
        for id in ids {
            if !available(state, id) {
                continue;
            }
            if let Entry::Vacant(slot) = self.scheduled.entry(id) {
                slot.insert(false);
                self.pending.push_back(id);
            }
        }
        ctx.request_repaint();
    }

    fn stop(&mut self) {
        self.pending.clear();
        self.cancelled = true;
        if let Some((_, task)) = &self.active {
            task.abort();
        }
    }

    pub fn collect(&mut self) -> bool {
        let Some((id, task)) = &mut self.active else {
            return false;
        };
        let Some(result) = task.now_or_never() else {
            return false;
        };
        match result {
            Err(error) if error.is_cancelled() => (),
            Err(_) => {
                self.errors.insert(*id, "Проверка прервана".into());
            }
            Ok(Err(error)) => {
                self.errors.insert(*id, error.to_string());
            }
            Ok(Ok(response)) => match response["status"].as_str() {
                Some("checking" | "changed") => self.skipped += 1,
                _ => self.finished += 1,
            },
        }
        self.active = None;
        true
    }

    pub fn advance(
        &mut self,
        ctx: &Context,
        state: &Value,
        manager: &Arc<Manager>,
        runtime: &tokio::runtime::Handle,
    ) {
        if self.active.is_none() {
            while let Some(id) = self.pending.pop_front() {
                self.scheduled.insert(id, true);
                if !available(state, id) {
                    self.skipped += 1;
                    continue;
                }
                let manager = manager.clone();
                self.active = Some((id, runtime.spawn(async move { manager.check(id).await })));
                break;
            }
        }
        if self.active.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, p: Palette, state: &Value) {
        if self.running() {
            ui.spinner();
            if ui
                .add_enabled(!self.cancelled, GlowButton::new("Остановить очередь"))
                .clicked()
            {
                self.stop();
            }
        } else {
            let ids = ["proxies", "tunnels"]
                .into_iter()
                .filter_map(|field| state["config"][field].as_object())
                .flat_map(|map| map.keys().filter_map(|key| key.parse::<Uuid>().ok()));
            let enabled = ids.clone().any(|id| self.can_enqueue(state, id));
            if ui
                .add_enabled(enabled, GlowButton::new("Проверить все"))
                .on_hover_text("Все сохранённые прокси и VPN по очереди, независимо от фильтра")
                .on_disabled_hover_text("Нет доступных для проверки подключений")
                .clicked()
            {
                self.enqueue(ui.ctx(), state, ids);
            }
        }
        if !self.scheduled.is_empty() {
            let title = if self.cancelled {
                "Остановлено"
            } else if self.running() {
                "Проверка"
            } else {
                "Завершено"
            };
            let total = self.scheduled.len();
            let count = self.finished + self.errors.len() + self.skipped;
            ui.colored_label(p.muted, format!("{title} · {count} из {total}"));
            if self.skipped > 0 {
                ui.colored_label(p.muted, format!("Пропущено · {}", self.skipped));
            }
            if !self.errors.is_empty() {
                ui.colored_label(p.red, format!("Ошибок проверки · {}", self.errors.len()));
            }
            if !self.running()
                && icons::button(ui, p, icons::Icon::Close)
                    .on_hover_text("Скрыть итог")
                    .clicked()
            {
                *self = Self::default();
            }
        }
    }
}

impl Drop for Checks {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/connection_checks.rs"]
mod tests;
