use super::Browser;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::sleep;

const WORLD_NAME: &str = "__hutr_sync__";

const SYNC_CAPTURE_JS: &str = r#"(() => {
  if (!globalThis.__hutrDrain) {
    const queue = [];
    const push = (ev) => {
      if (queue.length >= 128) queue.shift();
      queue.push(ev);
    };
    const norm = (el) => {
      if (!el || el.nodeType !== 1) return '';
      if (el.id) return '#' + CSS.escape(el.id);
      const testid = el.getAttribute && el.getAttribute('data-testid');
      if (testid) return '[data-testid="' + CSS.escape(testid) + '"]';
      const parts = [];
      let cur = el;
      let depth = 0;
      while (cur && cur.nodeType === 1 && depth < 5) {
        const tag = cur.tagName.toLowerCase();
        if (tag === 'html' || tag === 'body') {
          parts.unshift(tag);
          break;
        }
        let seg = tag;
        if (cur.id) {
          parts.unshift('#' + CSS.escape(cur.id));
          break;
        }
        const name = cur.getAttribute && cur.getAttribute('name');
        if (name) {
          seg += '[name="' + CSS.escape(name) + '"]';
        } else {
          const parent = cur.parentElement;
          if (parent) {
            const sibs = Array.from(parent.children).filter((n) => n.tagName === cur.tagName);
            if (sibs.length > 1) {
              seg += ':nth-of-type(' + (sibs.indexOf(cur) + 1) + ')';
            }
          }
        }
        parts.unshift(seg);
        cur = cur.parentElement;
        depth += 1;
      }
      return parts.join(' > ');
    };
    const captureClick = (e, count, forceBtn) => {
      if (!e.isTrusted) return;
      const w = Math.max(window.innerWidth || 1, 1);
      const h = Math.max(window.innerHeight || 1, 1);
      const rx = Math.min(Math.max(e.clientX / w, 0), 1);
      const ry = Math.min(Math.max(e.clientY / h, 0), 1);
      const el = e.target && e.target.nodeType === 1 ? e.target : null;
      let selector = '';
      let ox = 0.5;
      let oy = 0.5;
      if (el && el.getBoundingClientRect) {
        const r = el.getBoundingClientRect();
        if (r.width > 0 && r.height > 0) {
          selector = norm(el);
          ox = Math.min(Math.max((e.clientX - r.left) / r.width, 0), 1);
          oy = Math.min(Math.max((e.clientY - r.top) / r.height, 0), 1);
        }
      }
      const btn = forceBtn !== undefined ? forceBtn : (e.button === 1 ? 'middle' : e.button === 2 ? 'right' : 'left');
      push({ kind: 'click', button: btn, count, rx, ry, selector, ox, oy });
    };
    document.addEventListener('click', (e) => {
      if (e.detail === 2) return;
      captureClick(e, 1);
    }, true);
    document.addEventListener('dblclick', (e) => captureClick(e, 2, 'left'), true);
    document.addEventListener('contextmenu', (e) => captureClick(e, 1, 'right'), true);
    document.addEventListener('wheel', (e) => {
      if (!e.isTrusted) return;
      const w = Math.max(window.innerWidth || 1, 1);
      const h = Math.max(window.innerHeight || 1, 1);
      const rx = Math.min(Math.max(e.clientX / w, 0), 1);
      const ry = Math.min(Math.max(e.clientY / h, 0), 1);
      const prev = queue.length > 0 ? queue[queue.length - 1] : null;
      if (prev && prev.kind === 'wheel' && Math.abs(prev.rx - rx) < 0.05 && Math.abs(prev.ry - ry) < 0.05) {
        prev.dx += e.deltaX || 0;
        prev.dy += e.deltaY || 0;
      } else {
        push({ kind: 'wheel', rx, ry, dx: e.deltaX || 0, dy: e.deltaY || 0 });
      }
    }, { capture: true, passive: true });
    document.addEventListener('keydown', (e) => {
      if (!e.isTrusted) return;
      const mods = (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? 8 : 0);
      if (e.key && e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) {
        const prev = queue.length > 0 ? queue[queue.length - 1] : null;
        if (prev && prev.kind === 'text' && prev.text.length < 256) {
          prev.text += e.key;
        } else {
          push({ kind: 'text', text: e.key });
        }
        return;
      }
      const ctrlA = (e.ctrlKey || e.metaKey) && !e.altKey && (e.key === 'a' || e.key === 'A' || e.code === 'KeyA');
      const allowed = ctrlA || [
        'Enter', 'Tab', 'Backspace', 'Delete', 'Escape',
        'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
        'Home', 'End', 'PageUp', 'PageDown'
      ].includes(e.key);
      if (!allowed) return;
      push({ kind: 'key', key: ctrlA ? 'a' : e.key, code: e.code || '', vk: e.keyCode || 0, modifiers: ctrlA ? 2 : mods });
    }, true);
    document.addEventListener('paste', (e) => {
      if (!e.isTrusted || !e.clipboardData) return;
      const text = e.clipboardData.getData('text/plain');
      if (text) push({ kind: 'text', text: text.slice(0, 2000) });
    }, true);
    globalThis.__hutrDrain = () => {
      const items = queue.splice(0, queue.length);
      return {
        focused: Boolean(document.hasFocus && document.hasFocus()),
        visible: document.visibilityState === 'visible',
        url: String(location.href || ''),
        events: items
      };
    };
  }
  return globalThis.__hutrDrain();
})()"#;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SyncEvent {
    Click {
        button: String,
        count: u32,
        rx: f64,
        ry: f64,
        #[serde(default)]
        selector: String,
        #[serde(default = "half")]
        ox: f64,
        #[serde(default = "half")]
        oy: f64,
    },
    Wheel {
        rx: f64,
        ry: f64,
        dx: f64,
        dy: f64,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
        #[serde(default)]
        code: String,
        #[serde(default)]
        vk: i64,
        #[serde(default)]
        modifiers: i64,
    },
}

fn half() -> f64 {
    0.5
}

pub struct MasterSnapshot {
    pub active_idx: usize,
    pub tab_count: usize,
    pub active_url: String,
    pub events: Vec<SyncEvent>,
}

fn jitter_u64(seed: u64) -> u64 {
    let mut x = seed.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

impl Browser {
    async fn isolated_eval(&self, session: &str, expression: &str) -> Result<Value> {
        let tree = self
            .cdp
            .call(Some(session), "Page.getFrameTree", json!({}))
            .await?;
        let frame_id = tree["frameTree"]["frame"]["id"]
            .as_str()
            .context("Нет главного фрейма вкладки")?;
        let world = self
            .cdp
            .call(
                Some(session),
                "Page.createIsolatedWorld",
                json!({
                    "frameId": frame_id,
                    "worldName": WORLD_NAME,
                    "grantUniveralAccess": false
                }),
            )
            .await?;
        let ctx_id = world["executionContextId"]
            .as_i64()
            .context("Не удалось создать изолированный контекст")?;
        let reply = self
            .cdp
            .call(
                Some(session),
                "Runtime.evaluate",
                json!({
                    "contextId": ctx_id,
                    "expression": expression,
                    "returnByValue": true
                }),
            )
            .await?;
        Ok(reply["result"]["value"].clone())
    }

    async fn ordered_ready_tabs(&self) -> Result<Vec<(String, String, String)>> {
        let targets = self.page_targets().await?;
        let map = self.tabs.lock().unwrap().clone();
        let mut out = Vec::new();
        for info in targets {
            if let Some(target_id) = info["targetId"].as_str() {
                if let Some(session_id) = map.get(target_id) {
                    let url = info["url"].as_str().unwrap_or_default().to_owned();
                    out.push((target_id.to_owned(), session_id.clone(), url));
                }
            }
        }
        Ok(out)
    }

    pub async fn poll_master_sync(&self) -> Result<MasterSnapshot> {
        let tabs = self.ordered_ready_tabs().await?;
        if tabs.is_empty() {
            return Ok(MasterSnapshot {
                active_idx: 0,
                tab_count: 0,
                active_url: String::new(),
                events: Vec::new(),
            });
        }
        let default_id = self.default_target();
        let mut focused_idx = None;
        let mut visible_idx = None;
        let mut drained: Vec<(usize, String, Vec<SyncEvent>)> = Vec::with_capacity(tabs.len());
        for (idx, (target_id, session_id, url)) in tabs.iter().enumerate() {
            let Ok(val) = self.isolated_eval(session_id, SYNC_CAPTURE_JS).await else {
                drained.push((idx, url.clone(), Vec::new()));
                continue;
            };
            let focused = val["focused"].as_bool().unwrap_or(false);
            let visible = val["visible"].as_bool().unwrap_or(false);
            let page_url = val["url"].as_str().unwrap_or(url).to_owned();
            let events: Vec<SyncEvent> = val["events"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| serde_json::from_value(item.clone()).ok())
                        .collect()
                })
                .unwrap_or_default();
            if focused && focused_idx.is_none() {
                focused_idx = Some(idx);
            }
            if visible && visible_idx.is_none() {
                visible_idx = Some(idx);
            }
            if !events.is_empty() && focused_idx.is_none() {
                focused_idx = Some(idx);
            }
            if Some(target_id.as_str()) == default_id.as_deref() && visible_idx.is_none() {
                visible_idx = Some(idx);
            }
            drained.push((idx, page_url, events));
        }
        let active_idx = focused_idx.or(visible_idx).unwrap_or(0).min(tabs.len() - 1);
        let mut active_url = String::new();
        let mut all_events = Vec::new();
        for (idx, url, events) in drained {
            if idx == active_idx {
                active_url = url;
            }
            all_events.extend(events);
        }
        Ok(MasterSnapshot {
            active_idx,
            tab_count: tabs.len(),
            active_url,
            events: all_events,
        })
    }

    async fn resolve_sync_point(
        &self,
        session: &str,
        selector: &str,
        ox: f64,
        oy: f64,
        rx: f64,
        ry: f64,
    ) -> (f64, f64) {
        let sel_json = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
        let expr = format!(
            "(() => {{ const s = {sel_json}; if (s) {{ try {{ const el = document.querySelector(s); if (el) {{ const r = el.getBoundingClientRect(); if (r.width > 0 && r.height > 0) return [r.left + {ox} * r.width, r.top + {oy} * r.height]; }} }} catch (_e) {{}} }} return [{rx} * Math.max(window.innerWidth || 1, 1), {ry} * Math.max(window.innerHeight || 1, 1)]; }})()"
        );
        if let Ok(val) = self.isolated_eval(session, &expr).await {
            if let (Some(x), Some(y)) = (val[0].as_f64(), val[1].as_f64()) {
                return (x.max(0.), y.max(0.));
            }
        }
        (rx * 1280., ry * 720.)
    }

    pub async fn sync_follower_tabs(
        &self,
        tab_count: usize,
        active_idx: usize,
        navigate_url: Option<&str>,
    ) -> Result<()> {
        let target_count = tab_count.clamp(1, 12);
        let mut tabs = self.ordered_ready_tabs().await?;
        while tabs.len() < target_count {
            let created = self
                .cdp
                .call(
                    None,
                    "Target.createTarget",
                    json!({"url": "about:blank", "background": true}),
                )
                .await?;
            let Some(new_id) = created["targetId"].as_str() else {
                break;
            };
            let _ = self.tab(Some(new_id)).await;
            tabs = self.ordered_ready_tabs().await?;
        }
        if tabs.is_empty() {
            return Ok(());
        }
        let idx = active_idx.min(tabs.len() - 1);
        let (target_id, session_id, current_url) = &tabs[idx];
        if self.default_target().as_deref() != Some(target_id.as_str()) {
            let _ = self
                .cdp
                .call(None, "Target.activateTarget", json!({"targetId": target_id}))
                .await;
            *self.driver_tab.lock().unwrap() = target_id.clone();
        }
        if let Some(url) = navigate_url {
            if (url.starts_with("http://") || url.starts_with("https://")) && url != current_url {
                let _ = self
                    .cdp
                    .call(Some(session_id), "Page.navigate", json!({"url": url}))
                    .await;
            }
        }
        Ok(())
    }

    pub async fn replay_sync_event(
        &self,
        tab_idx: usize,
        event: &SyncEvent,
        jitter: bool,
        seed: u64,
    ) -> Result<()> {
        let tabs = self.ordered_ready_tabs().await?;
        if tabs.is_empty() {
            return Ok(());
        }
        let idx = tab_idx.min(tabs.len() - 1);
        let session = &tabs[idx].1;
        let rnd = jitter_u64(seed);
        if jitter {
            let delay_ms = 12 + (rnd % 57);
            sleep(Duration::from_millis(delay_ms)).await;
        }
        match event {
            SyncEvent::Click {
                button,
                count,
                rx,
                ry,
                selector,
                ox,
                oy,
            } => {
                let (mut x, mut y) = self
                    .resolve_sync_point(session, selector, *ox, *oy, *rx, *ry)
                    .await;
                if jitter {
                    let jx = ((rnd & 0xff) as f64 / 255.0 - 0.5) * 4.0;
                    let jy = (((rnd >> 8) & 0xff) as f64 / 255.0 - 0.5) * 4.0;
                    x = (x + jx).max(0.);
                    y = (y + jy).max(0.);
                }
                let btn = match button.as_str() {
                    "right" => "right",
                    "middle" => "middle",
                    _ => "left",
                };
                self.cdp
                    .call(
                        Some(session),
                        "Input.dispatchMouseEvent",
                        json!({"type": "mouseMoved", "x": x, "y": y}),
                    )
                    .await?;
                self.cdp
                    .call(
                        Some(session),
                        "Input.dispatchMouseEvent",
                        json!({
                            "type": "mousePressed",
                            "x": x,
                            "y": y,
                            "button": btn,
                            "clickCount": (*count).max(1)
                        }),
                    )
                    .await?;
                self.cdp
                    .call(
                        Some(session),
                        "Input.dispatchMouseEvent",
                        json!({
                            "type": "mouseReleased",
                            "x": x,
                            "y": y,
                            "button": btn,
                            "clickCount": (*count).max(1)
                        }),
                    )
                    .await?;
            }
            SyncEvent::Wheel { rx, ry, dx, dy } => {
                let (x, y) = self.resolve_sync_point(session, "", 0.5, 0.5, *rx, *ry).await;
                self.cdp
                    .call(
                        Some(session),
                        "Input.dispatchMouseEvent",
                        json!({
                            "type": "mouseWheel",
                            "x": x,
                            "y": y,
                            "deltaX": dx,
                            "deltaY": dy
                        }),
                    )
                    .await?;
            }
            SyncEvent::Text { text } => {
                if !text.is_empty() {
                    self.cdp
                        .call(Some(session), "Input.insertText", json!({"text": text}))
                        .await?;
                }
            }
            SyncEvent::Key {
                key,
                code,
                vk,
                modifiers,
            } => {
                if (*modifiers & 2) != 0 && key.eq_ignore_ascii_case("a") {
                    self.cdp
                        .call(
                            Some(session),
                            "Input.dispatchKeyEvent",
                            json!({
                                "type": "rawKeyDown",
                                "modifiers": 2,
                                "key": "a",
                                "code": "KeyA",
                                "windowsVirtualKeyCode": 65,
                                "commands": ["selectAll"]
                            }),
                        )
                        .await?;
                    self.cdp
                        .call(
                            Some(session),
                            "Input.dispatchKeyEvent",
                            json!({
                                "type": "keyUp",
                                "modifiers": 2,
                                "key": "a",
                                "code": "KeyA",
                                "windowsVirtualKeyCode": 65
                            }),
                        )
                        .await?;
                } else {
                    let mut down = json!({
                        "type": "rawKeyDown",
                        "modifiers": modifiers,
                        "key": key,
                        "code": code,
                        "windowsVirtualKeyCode": vk
                    });
                    if key == "Enter" {
                        down["text"] = json!("\r");
                    }
                    self.cdp
                        .call(Some(session), "Input.dispatchKeyEvent", down)
                        .await?;
                    self.cdp
                        .call(
                            Some(session),
                            "Input.dispatchKeyEvent",
                            json!({
                                "type": "keyUp",
                                "modifiers": modifiers,
                                "key": key,
                                "code": code,
                                "windowsVirtualKeyCode": vk
                            }),
                        )
                        .await?;
                }
            }
        }
        Ok(())
    }

    pub async fn work_area(&self) -> Result<(i32, i32, i32, i32)> {
        let session = self.tab(None).await?;
        let val = self
            .isolated_eval(
                &session,
                "[screen.availLeft || 0, screen.availTop || 0, screen.availWidth || 1920, screen.availHeight || 1040]",
            )
            .await?;
        let left = val[0].as_i64().unwrap_or(0) as i32;
        let top = val[1].as_i64().unwrap_or(0) as i32;
        let width = val[2].as_i64().unwrap_or(1920).clamp(640, 16384) as i32;
        let height = val[3].as_i64().unwrap_or(1040).clamp(480, 16384) as i32;
        Ok((left, top, width, height))
    }

    pub async fn set_window_tile(
        &self,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
    ) -> Result<()> {
        let target = self.default_target().context("У профиля нет вкладок")?;
        let info = self
            .cdp
            .call(
                None,
                "Browser.getWindowForTarget",
                json!({"targetId": target}),
            )
            .await?;
        let window_id = info["windowId"]
            .as_i64()
            .context("Chromium не вернул windowId")?;
        let _ = self
            .cdp
            .call(
                None,
                "Browser.setWindowBounds",
                json!({"windowId": window_id, "bounds": {"windowState": "normal"}}),
            )
            .await;
        self.cdp
            .call(
                None,
                "Browser.setWindowBounds",
                json!({
                    "windowId": window_id,
                    "bounds": {
                        "left": left,
                        "top": top,
                        "width": width.max(320),
                        "height": height.max(240)
                    }
                }),
            )
            .await?;
        let _ = self
            .cdp
            .call(None, "Target.activateTarget", json!({"targetId": target}))
            .await;
        Ok(())
    }
}
