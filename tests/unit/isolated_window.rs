use super::*;
use serde_json::json;

#[test]
fn isolated_pointer_and_keyboard_stay_inside_view() {
    let mut view = View::default();
    let mut input = InputState::default();
    input.focused = true;
    let rect = Rect::from_min_size(pos2(40., 50.), vec2(400., 300.));
    let button = |pressed| Event::PointerButton {
        pos: pos2(60., 80.),
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    input.events = vec![
        Event::Text("ignored".into()),
        button(true),
        button(false),
        Event::Text("Текст".into()),
    ];
    view.events(&input, rect, 0.5);
    assert!(
        matches!(view.input.as_slice(),[Input::Button(40.,60.,true),Input::Button(40.,60.,false),Input::Text(s)] if s=="Текст")
    );
    input.focused = false;
    view.events(&input, rect, 0.5);
    assert_eq!(view.input.len(), 3);
    view.switch(Some("other".to_string()));
    assert!(!view.typing && view.input.is_empty());
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opens a temporary native window with Hutr-Runtime"]
async fn isolated_native_window() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use winit::platform::windows::EventLoopBuilderExtWindows;
    struct Demo {
        windows: Windows,
        manager: Arc<Manager>,
        runtime: tokio::runtime::Handle,
        id: Uuid,
        progress: Arc<AtomicUsize>,
        start: Instant,
        state: Value,
    }
    impl eframe::App for Demo {
        fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
            let p = style::Designer::default().palette(&Preferences::default());
            p.apply(ctx);
            self.windows
                .show(ctx, p, &self.state, &self.runtime, &self.manager);
            let page = self.windows.0.get(&self.id).unwrap();
            let key = ViewportId::from_hash_of(page.instance);
            let native = ctx.input(|i| i.raw.viewports.contains_key(&key));
            let step = self.progress.load(Ordering::Relaxed);
            if let Some(view) = page.view.as_ref() {
                if let Some(e) = &view.error {
                    eprintln!("{e}");
                }
                if native && view.texture.is_some() && (step == 0 || step == 2) {
                    self.progress.store(step + 1, Ordering::Relaxed);
                    if step == 0 {
                        ctx.send_viewport_cmd_to(key, ViewportCommand::Close);
                    }
                }
            } else if step == 1 {
                self.windows.focus(ctx, self.id);
                self.progress.store(2, Ordering::Relaxed);
            }
            if self.start.elapsed() > Duration::from_secs(12) || step == 3 {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 1)?;
    let id = manager.save(
        "profile",
        None,
        json!({"name":"Hutr QA","settings":{"runtime":"isolated","isolatedWindow":true}}),
    )?;
    eprintln!("Disposable profile {id}");
    manager.start(id, false).await?;
    let progress = Arc::new(AtomicUsize::new(0));
    let app = Demo {
        windows: Windows::default(),
        manager: manager.clone(),
        runtime: tokio::runtime::Handle::current(),
        id,
        progress: progress.clone(),
        start: Instant::now(),
        state: manager.state()?,
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_inner_size([400., 210.]),
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Hutr · QA",
        options,
        Box::new(move |cc| {
            theme::system_fonts(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    );
    let active = manager.state()?["sessions"][id.to_string()]["isolatedWindow"] == true;
    manager.shutdown().await;
    result.map_err(|e| anyhow::anyhow!("{e}"))?;
    assert!(active);
    assert_eq!(progress.load(Ordering::Relaxed), 3);
    Ok(())
}

#[test]
fn isolated_tabs_select_close_and_respect_owner() {
    let run = |readonly: bool, button: PointerButton, close: bool| {
        let ctx = Context::default();
        let mut view = View {
            target: Some("one".into()),
            tabs: vec![
                Tab {
                    id: "one".into(),
                    title: "One".into(),
                },
                Tab {
                    id: "two".into(),
                    title: "Two".into(),
                },
            ],
            ..Default::default()
        };
        let mut draw = |events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 320.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        view.tab_bar(ui, Palette::new(false), readonly);
                    });
                },
            )
        };
        draw(vec![]);
        let output = draw(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if !close && t.galley.text() == "Two" => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                Shape::LineSegment { points, .. } if close => Some(points[0].lerp(points[1], 0.5)),
                _ => None,
            })
            .unwrap();
        draw(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(vec![Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        view.action
    };
    assert!(
        matches!(run(false,PointerButton::Primary,false),Some(Action::Select(id)) if id=="two")
    );
    assert!(matches!(run(false,PointerButton::Middle,false),Some(Action::Close(id)) if id=="two"));
    assert!(matches!(run(false,PointerButton::Primary,true),Some(Action::Close(id)) if id=="one"));
    assert!(run(true, PointerButton::Primary, false).is_none());
    assert!(run(true, PointerButton::Middle, false).is_none());
}

#[test]
fn isolated_tab_shortcuts_wrap_and_skip_selenium() {
    let run = |key, shift, readonly| {
        let ctx = Context::default();
        let mut view = View {
            target: Some("one".into()),
            tabs: ["one", "two", "three"]
                .into_iter()
                .map(|name| Tab {
                    id: name.into(),
                    title: name.into(),
                })
                .collect(),
            ..Default::default()
        };
        let modifiers = Modifiers {
            ctrl: true,
            command: true,
            shift,
            ..Default::default()
        };
        let input = RawInput {
            focused: true,
            modifiers,
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                view.tab_bar(ui, Palette::new(true), readonly);
            });
        });
        view.action
    };
    assert!(matches!(run(Key::Tab,false,false),Some(Action::Select(id)) if id=="two"));
    assert!(matches!(run(Key::Tab,true,false),Some(Action::Select(id)) if id=="three"));
    assert!(matches!(run(Key::W,false,false),Some(Action::Close(id)) if id=="one"));
    assert!(run(Key::W, false, true).is_none());
    assert!(run(Key::Tab, false, true).is_none());
}
