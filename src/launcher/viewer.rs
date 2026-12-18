use super::*;
#[path = "viewer_input.rs"]
mod input;
#[path = "viewer_tabs.rs"]
mod tabs;
use crate::engine::viewer::{Input, Snapshot, Tab};
use crate::manager::viewer::Action;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Windows(HashMap<Uuid, WindowState>);

struct WindowState {
    instance: Uuid,
    view: Option<View>,
}

#[derive(Default)]
struct View {
    target: Option<String>,
    texture: Option<TextureHandle>,
    viewport: Vec2,
    pending: Option<mpsc::Receiver<Result<Option<Rendered>>>>,
    previous: Option<Arc<str>>,
    repeats: u8,
    discard_frame: bool,
    input: Vec<Input>,
    action: Option<Action>,
    before_action: Option<(String, Vec<Input>)>,
    changing: bool,
    stopped: bool,
    reveal: bool,
    tabs: Vec<Tab>,
    next: Option<Instant>,
    error: Option<String>,
    down: Option<Pos2>,
    typing: bool,
}

struct Rendered {
    frame: Snapshot,
    image: Option<ColorImage>,
}

impl Rendered {
    async fn prepare(frame: Snapshot, previous: Option<Arc<str>>) -> Result<Self> {
        if previous.as_deref() == Some(&*frame.jpeg) {
            return Ok(Self { frame, image: None });
        }
        tokio::task::spawn_blocking(move || {
            let pixels = frame.pixels()?;
            let image = ColorImage::from_rgb(
                [pixels.width() as usize, pixels.height() as usize],
                pixels.as_raw(),
            );
            Ok(Self {
                frame,
                image: Some(image),
            })
        })
        .await?
    }
}

impl Windows {
    pub fn focus(&mut self, ctx: &Context, id: Uuid) {
        if let Some(window) = self.0.get_mut(&id) {
            if window.view.is_some() {
                let key = ViewportId::from_hash_of(window.instance);
                ctx.send_viewport_cmd_to(key, ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd_to(key, ViewportCommand::Focus);
            } else {
                window.view = Some(View::default());
            }
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        p: Palette,
        state: &Value,
        runtime: &tokio::runtime::Handle,
        manager: &Arc<Manager>,
    ) {
        let sessions = &state["sessions"];
        self.0.retain(|id, window| {
            sessions[id.to_string()]["instanceId"] == window.instance.to_string()
        });
        for (id, session) in views::entries(sessions) {
            if session["isolatedWindow"] != true || session["isolatedChromium"] == true {
                continue;
            }
            let Some(instance) = session["instanceId"]
                .as_str()
                .and_then(|s| s.parse::<Uuid>().ok())
            else {
                continue;
            };
            let window = self.0.entry(id).or_insert_with(|| WindowState {
                instance,
                view: Some(View::default()),
            });
            let Some(view) = &mut window.view else {
                continue;
            };
            let key = ViewportId::from_hash_of(instance);
            let name = views::name(&state["config"]["profiles"][id.to_string()]);
            let route = if session["isolatedInternet"] == true { "Интернет" } else { "Офлайн" };
            let title = format!("{name} · Hutr · {route}");
            let mut closed = false;
            ctx.show_viewport_immediate(
                key,
                ViewportBuilder::default()
                    .with_title(&title)
                    .with_inner_size([1080., 740.])
                    .with_min_inner_size([500., 340.]),
                |ctx, class| {
                    if class != ViewportClass::Embedded
                        && ctx.input(|i| i.viewport().close_requested())
                    {
                        closed = true;
                        return;
                    }
                    let mut draw = |ui: &mut Ui| {
                        view.poll(ui.ctx());
                        view.panel(ui, p, session);
                        view.request(ui.ctx(), id, instance, runtime, manager);
                    };
                    if class == ViewportClass::Embedded {
                        let mut visible = true;
                        Window::new(&title)
                            .id(Id::new(instance))
                            .open(&mut visible)
                            .default_size([720., 490.])
                            .show(ctx, draw);
                        closed = !visible;
                    } else {
                        CentralPanel::default()
                            .frame(Frame::new().fill(p.base).inner_margin(12))
                            .show(ctx, &mut draw);
                    }
                },
            );
            if closed {
                ctx.request_repaint();
                window.view = None;
            }
        }
    }
}

impl View {
    fn poll(&mut self, ctx: &Context) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Показ окна прерван")),
        };
        self.pending = None;
        if std::mem::take(&mut self.discard_frame) {
            return;
        }
        self.changing = false;
        match result {
            Ok(None) => {
                self.stopped = true;
                return;
            }
            Ok(Some(Rendered { frame, image })) => {
                self.reveal = self.target.as_ref() != Some(&frame.target);
                self.tabs = frame.tabs;
                self.error = None;
                self.previous = Some(frame.jpeg);
                self.viewport = Vec2::from(frame.viewport);
                self.target = Some(frame.target);
                let Some(image) = image else {
                    self.repeats = self.repeats.saturating_add(1);
                    return;
                };
                self.repeats = 0;
                if let Some(texture) = &mut self.texture {
                    texture.set(image, TextureOptions::LINEAR);
                } else {
                    self.texture =
                        Some(ctx.load_texture("isolated", image, TextureOptions::LINEAR));
                }
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.input.clear();
                self.down = None;
                self.typing = false;
                self.next = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn request(
        &mut self,
        ctx: &Context,
        id: Uuid,
        instance: Uuid,
        runtime: &tokio::runtime::Handle,
        manager: &Arc<Manager>,
    ) {
        if self.pending.is_some() || self.stopped {
            return;
        }
        let idle = self.input.is_empty() && self.action.is_none();
        if idle {
            if let Some(wait) = self
                .next
                .and_then(|t| t.checked_duration_since(Instant::now()))
            {
                ctx.request_repaint_after_for(wait, ViewportId::ROOT);
                return;
            }
        }
        if !idle {
            self.repeats = 0;
        }
        let delay = if !ctx.input(|i| i.focused) {
            900
        } else if self.repeats >= 6 {
            500
        } else {
            120
        };
        self.next = Some(Instant::now() + Duration::from_millis(delay));
        let previous = self.previous.clone();
        let target = self.target.clone();
        let input = std::mem::take(&mut self.input);
        let action = self.action.take();
        let before_action = self.before_action.take();
        let manager = manager.clone();
        let wake = ctx.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        self.pending = Some(receiver);
        runtime.spawn(async move {
            let frame = async {
                if let Some((old_target, events)) = before_action {
                    manager
                        .isolated_frame(id, instance, Some(old_target), events)
                        .await?;
                }
                let target = if let Some(action) = action {
                    let Some(page) = manager.isolated_tab(id, instance, action).await? else {
                        return Ok(None);
                    };
                    Some(page)
                } else {
                    target
                };
                let snapshot = manager.isolated_frame(id, instance, target, input).await?;
                Rendered::prepare(snapshot, previous).await.map(Some)
            }
            .await;
            if sender.send(frame).is_ok() {
                wake.request_repaint_of(ViewportId::ROOT);
            }
        });
    }

    fn switch(&mut self, target: Option<String>) {
        self.discard_frame = self.pending.is_some();
        self.target = target;
        self.texture = None;
        self.previous = None;
        self.repeats = 0;
        self.next = None;
        self.typing = false;
        self.down = None;
        self.input.clear();
    }

    fn command(&mut self, action: Action) {
        if let Some(target) = self.target.as_ref() {
            if self.input.iter().any(|e| !matches!(e, Input::Move(..))) {
                self.before_action = Some((target.clone(), std::mem::take(&mut self.input)));
            }
        }
        self.switch(None);
        self.action = Some(action);
        self.changing = true;
    }

    fn panel(&mut self, ui: &mut Ui, p: Palette, session: &Value) {
        let readonly = session["webdriver"] == true;
        if self.stopped {
            ui.label("Профиль закрыт");
            return;
        }
        if self.pending.is_none()
            && self.error.is_some()
            && self.target.as_ref().is_some_and(|s| {
                !session["tabs"]
                    .as_array()
                    .is_some_and(|tabs| tabs.iter().any(|t| t == s))
            })
        {
            self.switch(None);
        }
        self.tab_bar(ui, p, readonly);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                p.accent,
                if readonly {
                    "Selenium · просмотр"
                } else if session["isolatedInternet"] == true {
                    match session["route"].as_str() {
                        Some("ready") => "Прокси",
                        Some("waiting_proxy") => "Ожидание прокси",
                        Some("tunnel") => "VPN",
                        Some("tunnel_down") => "VPN отключён",
                        _ => "Интернет · напрямую",
                    }
                } else {
                    "Офлайн"
                },
            );
            if !readonly && !self.changing {
                #[cfg(windows)]
                if ui
                    .neon_button("Открыть HTML…")
                    .on_hover_text("Один файл в новой вкладке. UTF-8, до 4 МБ")
                    .clicked()
                {
                    if let Some(path) = background::choose("HTML\0*.html;*.htm") {
                        self.command(Action::Open(path));
                    }
                }
                ui.colored_label(p.muted, "Или перетащите файл в окно");
                if let Some(path) =
                    ui.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
                {
                    self.command(Action::Open(path));
                }
            } else if self.changing {
                ui.spinner();
            }
            if ui.available_width() > 290. {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.colored_label(p.muted, "Закрытие окна оставит профиль в фоне");
                });
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(p.red, error);
        }
        ui.add_space(8.);
        let (area, _) =
            ui.allocate_exact_size(ui.available_size().max(vec2(1., 1.)), Sense::hover());
        ui.painter().rect_filled(area, 4., p.panel);
        let Some(texture) = &self.texture else {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "Ожидание страницы…",
                FontId::proportional(16.),
                p.muted,
            );
            return;
        };
        let scale = (area.width() / self.viewport.x).min(area.height() / self.viewport.y);
        let rect = Rect::from_center_size(area.center(), self.viewport * scale);
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        if !readonly
            && self.error.is_none()
            && self.action.is_none()
            && !ui.memory(|m| m.any_popup_open())
        {
            ui.input(|i| self.events(i, rect, scale));
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/isolated_window.rs"]
mod tests;
