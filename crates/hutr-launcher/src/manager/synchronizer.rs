use super::*;
use crate::engine::synchronizer::SyncEvent;
use hutr_sdk::{SyncOptions, SyncStatus};
use std::collections::HashSet;
use tokio::sync::oneshot;

struct Inner {
    status: SyncStatus,
    stop_tx: Option<oneshot::Sender<()>>,
    generation: u64,
}

#[derive(Default)]
pub(super) struct Coordinator {
    inner: Mutex<Option<Inner>>,
}

fn action_label(event: &SyncEvent) -> String {
    match event {
        SyncEvent::Click { button, count, .. } => {
            if *count >= 2 {
                "Двойной клик".into()
            } else if button == "right" {
                "Правый клик".into()
            } else if button == "middle" {
                "Средний клик".into()
            } else {
                "Клик мыши".into()
            }
        }
        SyncEvent::Wheel { dy, .. } => {
            if *dy > 0. {
                "Прокрутка вниз".into()
            } else {
                "Прокрутка вверх".into()
            }
        }
        SyncEvent::Text { text } => {
            let preview: String = text.chars().take(16).collect();
            format!("Ввод: «{preview}»")
        }
        SyncEvent::Key { key, modifiers, .. } => {
            if (*modifiers & 2) != 0 && key.eq_ignore_ascii_case("a") {
                "Клавиши: Ctrl+A".into()
            } else {
                format!("Клавиша: {key}")
            }
        }
    }
}

fn event_enabled(event: &SyncEvent, options: SyncOptions) -> bool {
    match event {
        SyncEvent::Click { .. } => options.clicks,
        SyncEvent::Wheel { .. } => options.scroll,
        SyncEvent::Text { .. } | SyncEvent::Key { .. } => options.keyboard,
    }
}

impl Manager {
    pub fn synchronizer_status(&self) -> SyncStatus {
        self.synchronizer
            .inner
            .lock()
            .unwrap()
            .as_ref()
            .map(|i| i.status.clone())
            .unwrap_or_default()
    }

    pub fn stop_synchronizer(&self) -> SyncStatus {
        let prev = self.synchronizer.inner.lock().unwrap().take();
        if let Some(mut inner) = prev {
            if let Some(tx) = inner.stop_tx.take() {
                let _ = tx.send(());
            }
        }
        let _ = self.events.send(json!({"type": "synchronizer"}));
        SyncStatus::default()
    }

    pub(super) fn on_profile_stopped(&self, id: Uuid) {
        let mut changed = false;
        let mut stop_tx = None;
        {
            let mut guard = self.synchronizer.inner.lock().unwrap();
            if let Some(inner) = guard.as_mut() {
                if inner.status.master == Some(id) {
                    stop_tx = inner.stop_tx.take();
                    *guard = None;
                    changed = true;
                } else {
                    let before = inner.status.followers.len();
                    inner.status.followers.retain(|fid| *fid != id);
                    if inner.status.followers.len() != before {
                        changed = true;
                        if inner.status.followers.is_empty() {
                            stop_tx = inner.stop_tx.take();
                            *guard = None;
                        }
                    }
                }
            }
        }
        if let Some(tx) = stop_tx {
            let _ = tx.send(());
        }
        if changed {
            let _ = self.events.send(json!({"type": "synchronizer"}));
        }
    }

    pub fn update_synchronizer(
        &self,
        paused: Option<bool>,
        options: Option<SyncOptions>,
    ) -> Result<SyncStatus> {
        let status = {
            let mut guard = self.synchronizer.inner.lock().unwrap();
            let inner = guard.as_mut().context("Синхронизатор не запущен")?;
            if let Some(p) = paused {
                inner.status.paused = p;
            }
            if let Some(o) = options {
                inner.status.options = o;
            }
            inner.status.clone()
        };
        let _ = self.events.send(json!({"type": "synchronizer"}));
        Ok(status)
    }

    pub fn start_synchronizer(
        self: &Arc<Self>,
        master: Uuid,
        followers: Vec<Uuid>,
        options: SyncOptions,
    ) -> Result<SyncStatus> {
        {
            let sessions = self.sessions.lock().unwrap();
            let m = sessions.get(&master).context("Главный профиль не открыт")?;
            ensure!(
                m.webdriver_id.is_none(),
                "Главным профилем управляет Selenium"
            );
        }
        let mut seen = HashSet::new();
        let mut clean_followers = Vec::new();
        {
            let sessions = self.sessions.lock().unwrap();
            for fid in followers {
                if fid == master || !seen.insert(fid) {
                    continue;
                }
                let Some(s) = sessions.get(&fid) else {
                    continue;
                };
                if s.webdriver_id.is_some() {
                    continue;
                }
                clean_followers.push(fid);
            }
        }
        ensure!(
            !clean_followers.is_empty(),
            "Выберите хотя бы один открытый ведомый профиль"
        );
        let status = SyncStatus {
            active: true,
            paused: false,
            master: Some(master),
            followers: clean_followers,
            options,
            synced_events: 0,
            last_action: Some("Ожидание действий в главном окне".into()),
        };
        let (stop_tx, mut stop_rx) = oneshot::channel();
        let generation = {
            let mut guard = self.synchronizer.inner.lock().unwrap();
            let next_gen = guard.as_ref().map_or(1, |i| i.generation + 1);
            if let Some(mut old) = guard.replace(Inner {
                status: status.clone(),
                stop_tx: Some(stop_tx),
                generation: next_gen,
            }) {
                if let Some(tx) = old.stop_tx.take() {
                    let _ = tx.send(());
                }
            }
            next_gen
        };
        let _ = self.events.send(json!({"type": "synchronizer"}));
        let manager = self.clone();
        tokio::spawn(async move {
            let mut last_url = String::new();
            let mut last_tab_count = 0usize;
            let mut last_active_idx = 0usize;
            let mut last_input_at = Instant::now() - Duration::from_secs(5);
            let mut seq: u64 = 1;
            let mut ticker = tokio::time::interval(Duration::from_millis(40));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    _ = ticker.tick() => {}
                }
                if manager.closing() {
                    break;
                }
                let (paused, opts, followers) = {
                    let guard = manager.synchronizer.inner.lock().unwrap();
                    let Some(inner) = guard.as_ref() else {
                        break;
                    };
                    if inner.generation != generation {
                        break;
                    }
                    (
                        inner.status.paused,
                        inner.status.options,
                        inner.status.followers.clone(),
                    )
                };
                if paused {
                    continue;
                }
                let Ok(master_session) = manager.session(master) else {
                    manager.stop_synchronizer();
                    break;
                };
                let Ok(snapshot) = master_session.browser.poll_master_sync().await else {
                    continue;
                };
                let live_followers: Vec<(Uuid, Arc<Session>)> = {
                    let sessions = manager.sessions.lock().unwrap();
                    followers
                        .into_iter()
                        .filter_map(|id| sessions.get(&id).cloned().map(|s| (id, s)))
                        .collect()
                };
                if live_followers.is_empty() {
                    manager.stop_synchronizer();
                    break;
                }
                let filtered: Vec<SyncEvent> = snapshot
                    .events
                    .into_iter()
                    .filter(|ev| event_enabled(ev, opts))
                    .collect();
                let mut count_delta: u64 = 0;
                let mut latest_label: Option<String> = None;
                if !filtered.is_empty() {
                    last_input_at = Instant::now();
                    for ev in &filtered {
                        seq = seq.wrapping_add(1);
                        let base_seed = seq.wrapping_mul(10007);
                        let tasks = live_followers.iter().enumerate().map(|(fi, (_, sess))| {
                            let ev = ev.clone();
                            let idx = snapshot.active_idx;
                            let jitter = opts.jitter;
                            let seed = base_seed.wrapping_add(fi as u64 * 7919);
                            async move {
                                let _ = sess.browser.replay_sync_event(idx, &ev, jitter, seed).await;
                            }
                        });
                        futures_util::future::join_all(tasks).await;
                        count_delta += 1;
                        latest_label = Some(action_label(ev));
                    }
                }
                if opts.navigation && snapshot.tab_count > 0 {
                    let tab_changed = last_tab_count != 0
                        && (snapshot.tab_count != last_tab_count
                            || snapshot.active_idx != last_active_idx);
                    let url_changed = !last_url.is_empty()
                        && snapshot.active_url != last_url
                        && (snapshot.active_url.starts_with("http://")
                            || snapshot.active_url.starts_with("https://"))
                        && last_input_at.elapsed() >= Duration::from_millis(700);
                    if tab_changed || url_changed {
                        let nav_url = url_changed.then_some(snapshot.active_url.as_str());
                        let tasks = live_followers.iter().map(|(_, sess)| async {
                            let _ = sess
                                .browser
                                .sync_follower_tabs(snapshot.tab_count, snapshot.active_idx, nav_url)
                                .await;
                        });
                        futures_util::future::join_all(tasks).await;
                        count_delta += 1;
                        latest_label = Some(if url_changed {
                            "Переход по адресу".into()
                        } else {
                            format!("Вкладка #{}", snapshot.active_idx + 1)
                        });
                    }
                    last_tab_count = snapshot.tab_count;
                    last_active_idx = snapshot.active_idx;
                    if !snapshot.active_url.is_empty() {
                        last_url = snapshot.active_url;
                    }
                }
                if count_delta > 0 {
                    let mut guard = manager.synchronizer.inner.lock().unwrap();
                    if let Some(inner) = guard.as_mut() {
                        if inner.generation == generation {
                            inner.status.synced_events =
                                inner.status.synced_events.saturating_add(count_delta);
                            if let Some(label) = latest_label {
                                inner.status.last_action = Some(label);
                            }
                        }
                    }
                    let _ = manager.events.send(json!({"type": "synchronizer"}));
                }
            }
        });
        Ok(status)
    }

    pub async fn sync_navigate_all(&self, url: Option<&str>) -> Result<Value> {
        let (master, followers) = {
            let guard = self.synchronizer.inner.lock().unwrap();
            let inner = guard.as_ref().context("Синхронизатор не запущен")?;
            (inner.status.master, inner.status.followers.clone())
        };
        let target_url = match url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => hutr_core::model::web_url(raw)?.to_string(),
            None => {
                let mid = master.context("Главный профиль не выбран")?;
                let ms = self.session(mid)?;
                let snap = ms.browser.poll_master_sync().await?;
                ensure!(
                    snap.active_url.starts_with("http://")
                        || snap.active_url.starts_with("https://"),
                    "Откройте HTTP(S)-страницу в главном профиле или передайте URL"
                );
                snap.active_url
            }
        };
        let live: Vec<Arc<Session>> = {
            let sessions = self.sessions.lock().unwrap();
            followers
                .into_iter()
                .filter_map(|id| sessions.get(&id).cloned())
                .collect()
        };
        let mut updated = 0usize;
        for sess in live {
            if sess
                .browser
                .sync_follower_tabs(1, 0, Some(&target_url))
                .await
                .is_ok()
            {
                updated += 1;
            }
        }
        Ok(json!({"url": target_url, "updated": updated}))
    }

    pub async fn tile_profiles(&self, ids: Vec<Uuid>) -> Result<Value> {
        let mut seen = HashSet::new();
        let mut targets: Vec<(Uuid, Arc<Session>)> = Vec::new();
        {
            let sessions = self.sessions.lock().unwrap();
            for id in ids {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(sess) = sessions.get(&id) {
                    if sess.webdriver_id.is_none() {
                        targets.push((id, sess.clone()));
                    }
                }
            }
        }
        ensure!(
            (2..=16).contains(&targets.len()),
            "Выберите от 2 до 16 открытых профилей для выравнивания плиткой"
        );
        let (left, top, width, height) = targets[0]
            .1
            .browser
            .work_area()
            .await
            .unwrap_or((0, 0, 1920, 1040));
        let n = targets.len();
        let cols = (n as f64).sqrt().ceil() as usize;
        let rows = n.div_ceil(cols);
        let cell_w = (width / cols as i32).max(320);
        let cell_h = (height / rows as i32).max(240);
        let mut tiled = 0usize;
        for (i, (_, sess)) in targets.iter().enumerate() {
            let col = (i % cols) as i32;
            let row = (i / cols) as i32;
            let x = left + col * cell_w;
            let y = top + row * cell_h;
            if sess
                .browser
                .set_window_tile(x, y, cell_w, cell_h)
                .await
                .is_ok()
            {
                tiled += 1;
            }
        }
        Ok(json!({"tiled": tiled, "cols": cols, "rows": rows}))
    }
}
