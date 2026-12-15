use super::*;
use winit::platform::windows::EventLoopBuilderExtWindows;

const BATCH_PREVIEW: usize = 35;
const PROFILE_PREVIEW: usize = BATCH_PREVIEW + 2;
const CSS_PREVIEW: usize = PROFILE_PREVIEW + 3;
const TOOLS_PREVIEW: usize = CSS_PREVIEW + 2;
const PREVIEW_COUNT: usize = TOOLS_PREVIEW + 14;

struct Preview {
    launcher: Launcher,
    stage: usize,
    frames: usize,
    output: PathBuf,
    captures: Arc<std::sync::atomic::AtomicUsize>,
}

impl Preview {
    fn save_png(&self, image: &ColorImage) {
        let path = self.output.join(format!("controls-{}.png", self.stage));
        let mut encoder = png::Encoder::new(
            std::fs::File::create(path).unwrap(),
            image.width() as u32,
            image.height() as u32,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut out = encoder.write_header().unwrap();
        let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
        out.write_image_data(&pixels).unwrap();
    }
}

impl eframe::App for Preview {
    fn raw_input_hook(&mut self, _: &Context, input: &mut RawInput) {
        input.focused = true;
        if self.stage >= PROFILE_PREVIEW {
            input.events.push(Event::PointerMoved(match self.stage - PROFILE_PREVIEW {
                0 => pos2(390., 370.),
                1 => pos2(1045., 360.),
                _ => Pos2::ZERO,
            }));
            return;
        }
        let pos = match self.stage {
            0 | 1 => pos2(548., 203.),
            4 => pos2(501., 355.),
            5 => pos2(354., 450.),
            _ => return,
        };
        match self.frames {
            4 => input.events.push(Event::PointerMoved(pos)),
            5 | 6 => input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: self.frames == 5,
                modifiers: Modifiers::default(),
            }),
            _ => (),
        }
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.stage >= PREVIEW_COUNT || self.frames > 90 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let capture = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = capture {
            self.save_png(&image);
            self.stage += 1;
            self.captures
                .store(self.stage, std::sync::atomic::Ordering::Relaxed);
            self.frames = 0;
            if self.stage >= PREVIEW_COUNT {
                self.launcher.editor = None;
                self.launcher.record = None;
                self.launcher.confirmed = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }
        if self.frames == 0 {
            self.launcher.editor = None;
            self.launcher.record = None;
            self.launcher.prefs.light = matches!(self.stage, 1 | 2 | 8 | 12 | 14 | 15 | 18 | 20);
            if self.stage==33 {
                let root=self.launcher.path.parent().unwrap();
                std::fs::write(root.join("launcher-logo.img"),include_bytes!(concat!(env!("OUT_DIR"),"/hutr-128.png"))).unwrap();
                self.launcher.logo=background::Background::new(&self.launcher.path,true);
                image::RgbImage::from_fn(800,450,|x,y|image::Rgb([(x/6) as u8,(y/3) as u8,185])).save_with_format(root.join("launcher-background.img"),image::ImageFormat::Png).unwrap();
                self.launcher.background=background::Background::new(&self.launcher.path,false);
                self.launcher.prefs.dim=52;
            }
            if self.stage >= TOOLS_PREVIEW {
                self.launcher.selected.clear();
                self.launcher.batch_start=None;
                self.launcher.batch_scenario=None;
                self.launcher.state["sessions"]=json!({});
                match self.stage-TOOLS_PREVIEW {
                    0 => {
                        self.launcher.page=Page::Extensions;
                        let root=self.launcher.path.parent().unwrap();
                        let mut library=crate::extensions::Library::default();
                        let id=views::entries(&self.launcher.state["config"]["profiles"])[0].0;
                        for (title,permissions) in [("Палитра",json!(["activeTab"])),("Заметки",json!(["storage"]))] {
                            let folder=root.join(title);
                            std::fs::create_dir_all(&folder).unwrap();
                            let data=json!({"name":title,"manifest_version":3,"version":"1.0","permissions":permissions});
                            std::fs::write(folder.join("manifest.json"),serde_json::to_vec(&data).unwrap()).unwrap();
                            library.add(crate::extensions::Extension::inspect(&folder).unwrap()).unwrap();
                        }
                        library.0[0].profiles.insert(id);
                        library.save(root).unwrap();
                        self.launcher.extensions.reload();
                    }
                    1 => {
                        self.launcher.page=Page::Requests;
                        let mut record=records::Record::new(records::Kind::Request,Some(Uuid::new_v4()),
                            &json!({"name":"Создать заметку","request":{"method":"POST","url":"https://example.test/notes",
                            "headers":[["Content-Type","application/json"]],"body":"{\n  \"title\": \"Планы\"\n}"}}));
                        record.response=Some(json!({"status":201,"durationMs":26,"headers":[["content-type","application/json"]],"body":"{\"id\": 101}"}));
                        self.launcher.form=FormState::new(record.revision());
                        self.launcher.record=Some(record);
                    }
                    2 => {
                        self.launcher.page=Page::Connections;
                        let record=records::Record::connection_import();
                        self.launcher.form=FormState::new(record.revision());
                        self.launcher.record=Some(record);
                    }
                    3 => {
                        self.launcher.page=Page::Profiles;
                        self.launcher.selected=views::entries(&self.launcher.state["config"]["profiles"])
                            .into_iter().map(|(id,_)|id).collect();
                        self.launcher.extensions.select_profiles(self.launcher.path.parent().unwrap(), &self.launcher.selected);
                    }
                    tab @ 4..=7 => {
                        self.launcher.extensions=Default::default();
                        self.launcher.page=Page::Settings;
                        self.launcher.designer.tab=tab;
                    }
                    tab => {
                        self.launcher.page=Page::Profiles;
                        self.launcher.desk.open(tab-8,None);
                    }
                }
            } else if self.stage >= CSS_PREVIEW {
                self.launcher.page = Page::Settings;
                self.launcher.designer.tab = 1;
                self.launcher.designer.expanded = self.stage > CSS_PREVIEW;
            } else if self.stage >= PROFILE_PREVIEW {
                self.launcher.page = Page::Profiles;
                self.launcher.batch_start = None;
                self.launcher.batch_scenario = None;
                self.launcher.prefs.light = self.stage == PROFILE_PREVIEW + 1;
                self.launcher.prefs.tiles = self.stage == PROFILE_PREVIEW + 2;
                self.launcher.prefs.dim = 100;
                self.launcher.selected.clear();
                self.launcher.state["sessions"] = json!({});
                self.launcher.state["runs"] = json!([]);
                let profiles = &mut self.launcher.state["config"]["profiles"];
                let ids = views::entries(profiles).into_iter().map(|(id,_)| id.to_string()).collect::<Vec<_>>();
                profiles[&ids[0]]["organization"] = json!({"pinned":true,"folder":"Личное","tags":["Новости","Музыка"],"note":"Чтение и закладки"});
                profiles[&ids[1]]["organization"] = json!({"folder":"Студия","tags":["Макеты","Ревью","Редактура","Графика","Типографика","Команда"],"note":"Подготовить макеты к встрече"});
                self.launcher.state["sessions"][&ids[0]] = json!({"tabs":[{}, {}, {}],"runtime":"local","canDiagnose":true,"canShowWindow":true});
            } else if self.stage >= BATCH_PREVIEW {
                self.launcher.page = Page::Profiles;
                self.launcher.batch_start = None;
                self.launcher.batch_scenario = None;
                self.launcher.state["sessions"] = json!({});
                let ids = views::entries(&self.launcher.state["config"]["profiles"])
                    .into_iter().map(|(id,_)| id).take(3).collect::<Vec<_>>();
                self.launcher.selected = ids.iter().copied().collect();
                let scenario = Uuid::new_v4();
                let source = json!({"name":"Проверка формы","steps":[
                    {"action":"fill","selector":"#city","template":true,"value":"{{city}}"},
                    {"action":"check","selector":"p","condition":"text_equals","template":true,"expected":"{{city}}"}
                ]});
                self.launcher.state["config"]["scenarios"][scenario.to_string()] = source.clone();
                if self.stage == BATCH_PREVIEW {
                    let mut setup = batch_scenario::Setup::new(ids, self.launcher.selected.len());
                    setup.choose(scenario, &source);
                    self.launcher.batch_scenario = Some(setup);
                } else {
                    self.launcher.prefs.light = true;
                    let (mut review, _) = batch_start::Review::start(&self.launcher.state, ids.clone(), ctx, Some((scenario, Default::default())));
                    let mut results = Vec::new();
                    let mut runs = Vec::new();
                    for (&id, status) in ids.iter().zip(["completed", "running", "failed"]) {
                        let run = Uuid::new_v4();
                        results.push(json!({"id":id,"state":"running","run":run}));
                        self.launcher.state["sessions"][id.to_string()] = json!({"tabs":[],"runtime":"local"});
                        runs.push(json!({"id":run,"profileId":id,"state":status,"total":2,"step":1}));
                    }
                    self.launcher.state["runs"] = json!(runs);
                    self.launcher.selected.clear();
                    review.finish(&json!({"profiles":results})).unwrap();
                    self.launcher.batch_start = Some(review);
                }
            } else if self.stage >= 31 {
                self.launcher.page=Page::Settings;
                self.launcher.designer.tab=if self.stage==34 {3}else if self.stage==33 {2}else{1};
                self.launcher.prefs.light=self.stage==32;
            } else if self.stage >= 29 {
                self.launcher.page=Page::Profiles;
                self.launcher.prefs.light=self.stage==30;
                let mut editor=Editor::new(false,None,&json!({"name":"Рабочая почта"}),None);
                editor.preview_categories();
                self.launcher.editor=Some(editor);
            } else if self.stage >= 27 {
                self.launcher.page=Page::Settings;
                self.launcher.prefs.light=self.stage==28;
            } else if self.stage >= 25 {
                self.launcher.page = Page::Scenarios;
                self.launcher.prefs.light = self.stage == 26;
                let record = records::Record::new(
                    records::Kind::Scenario,
                    Some(Uuid::new_v4()),
                    &json!({"name":"Проверка формы", "steps":[{
                        "action":"check","condition":"text_contains","selector":"testid=status",
                        "expected":"Изменения сохранены", "timeout_ms":5000
                    }]}),
                );
                self.launcher.form = FormState::new(record.revision());
                self.launcher.record = Some(record);
            } else if self.stage >= 23 {
                self.launcher.page = Page::Profiles;
                self.launcher.prefs.light = self.stage == 24;
                let ids = self.launcher.state["config"]["profiles"].as_object().unwrap()
                    .keys().take(3).map(|key| key.parse().unwrap()).collect::<Vec<Uuid>>();
                self.launcher.selected = ids.iter().copied().collect();
                let record = records::Record::new(records::Kind::Startup, None, &json!(ids));
                self.launcher.form = FormState::new(record.revision());
                self.launcher.record = Some(record);
            } else if self.stage >= 21 {
                self.launcher.page = Page::Profiles;
                self.launcher.prefs.light = self.stage == 22;
                let key = Uuid::new_v4();
                self.launcher.state["config"]["presets"][key.to_string()] = json!({
                    "name":"Рабочий стол","windowSize":[1160,740],"startUrls":["http://localhost/"],
                    "searchEngine":{"provider":"brave"}
                });
                let settings = if self.stage == 22 {
                    json!({"systemWindowSize":true,"startUrls":[]})
                } else {
                    json!({})
                };
                self.launcher.editor = Some(Editor::new(
                    false,
                    None,
                    &json!({"name":"Рабочая почта", "settings":settings}),
                    Some(key),
                ));
            } else if self.stage < 2 || self.stage == 4 {
                self.launcher.editor = Some(Editor::new(
                    false,
                    None,
                    &json!({"name":"Рабочая почта"}),
                    None,
                ));
            } else if self.stage == 2 || self.stage == 5 {
                self.launcher.record = Some(records::Record::new(
                    records::Kind::Proxy,
                    None,
                    &Value::Null,
                ));
            } else if self.stage == 6 {
                self.launcher.record = Some(records::Record::new(
                    records::Kind::Scenario,
                    Some(Uuid::new_v4()),
                    &json!({"name":"Открытие страницы","steps":[{"action":"open","url":"about:blank"},{"action":"screenshot"}]}),
                ));
            } else if self.stage == 9 {
                self.launcher.page = Page::Scenarios;
                let id = Uuid::new_v4();
                self.launcher.state["config"]["scripts"][id.to_string()] = json!({"name":"Проверить заголовок","enabled":true,"phase":"manual","allowedOrigins":["http://localhost:8000"]});
                self.launcher.record = Some(records::Record::new(
                    records::Kind::Scenario,
                    Some(Uuid::new_v4()),
                    &json!({"name":"Проверка документа","steps":[{"action":"script","id":id,"args":{"title":"Отчёт"},"timeout_ms":5000}]}),
                ));
            } else if self.stage == 10 {
                self.launcher.page = Page::Profiles;
                let ids = self.launcher.state["config"]["profiles"]
                    .as_object().unwrap().keys().map(|key| key.parse().unwrap()).collect::<Vec<Uuid>>();
                self.launcher.manager.set_archived(ids.clone(), true).unwrap();
                self.launcher.sync();
                self.launcher.switch_archive(true);
                self.launcher.selected.insert(ids[0]);
            } else if self.stage >= 19 {
                self.launcher.page = Page::Journal;
                let id = Uuid::new_v4();
                let profile = self.launcher.state["config"]["profiles"].as_object().unwrap().keys().next().unwrap().clone();
                self.launcher.state["runs"] = json!([{"id":id,"profileId":profile,"name":"Проверка формы","state":"failed","total":3,"step":1}]);
                self.launcher.state["journal"] = json!([
                    {"time":36000,"type":"profile.started","details":{"id":profile,"runtime":"local"}},
                    {"time":36003,"type":"run.state.changed","details":{"id":id,"profileId":profile,"state":"running","total":3,"step":0}},
                    {"time":36004,"type":"run.step.finished","details":{"id":id,"profileId":profile,"total":3,"step":0}},
                    {"time":36005,"type":"run.state.changed","details":{"id":id,"profileId":profile,"state":"failed","total":3,"step":1}},
                    {"time":36006,"type":"profile.stopped","details":{"id":profile}},
                    {"time":36008,"type":"profile.start.failed","details":{"id":profile,"stage":"capacity"}}
                ]);
                for (i,event) in self.launcher.state["journal"].as_array_mut().unwrap().iter_mut().enumerate() {
                    event["dateUtc"] = json!(if i<5 { "14.12.2026" } else { "15.12.2026" });
                    event["currentInstance"] = json!(i>=5);
                }
                self.launcher.state["runs"] = json!([]);
                self.launcher.state["config"]["scenarios"]["sample"] = json!({"name":"Проверка формы"});
                for event in self.launcher.state["journal"].as_array_mut().unwrap() {
                    if event["details"]["id"] == json!(id) {
                        event["details"]["scenarioId"] = json!("sample");
                    }
                }
            } else if self.stage >= 17 {
                self.launcher.batch_start = None;
                self.launcher.prefs.tiles = self.stage == 18;
                self.launcher.selected.clear();
                let ids = self.launcher.state["config"]["profiles"].as_object().unwrap()
                    .keys().cloned().collect::<Vec<_>>();
                for (i, count) in [1, 24, 5].into_iter().enumerate() {
                    self.launcher.state["sessions"][&ids[i]] = json!({
                        "tabs":(0..count).collect::<Vec<_>>(), "canShowWindow":i==0,
                        "canDiagnose":i==0, "webdriver":i==2,
                        "route":if i==1 {"offline"} else {"direct"}
                    });
                }
            } else if self.stage >= 15 {
                self.launcher.batch_stop = None;
                self.launcher.state["sessions"] = json!({});
                let ids = self.launcher.state["config"]["profiles"].as_object().unwrap()
                    .keys().map(|key| key.parse().unwrap()).collect::<Vec<Uuid>>();
                self.launcher.state["config"]["profiles"][ids[1].to_string()]["settings"]["runtime"] = json!("isolated");
                let (mut review, mut task) = batch_start::Review::start(&self.launcher.state, ids.clone(), ctx, None);
                let items = [
                    json!({"id":ids[0],"state":"running"}),
                    json!({"id":ids[1],"state":"running"}),
                    json!({"id":ids[2],"state":"waiting_proxy"}),
                    json!({"id":ids[3],"error":"Достигнут лимит открытых профилей"}),
                    json!({"id":ids[4],"state":"cancelled"}),
                ];
                if self.stage == 15 {
                    if let Rpc::StartBatch { observe: Some(ref mut observe), .. } = task {
                        observe(&items[..1]);
                        observe(&items[..2]);
                    }
                } else {
                    review.finish(&json!({"profiles":items})).unwrap();
                }
                self.launcher.batch_start = Some(review);
            } else if self.stage >= 13 {
                if self.stage == 13 {
                    let ids = self.launcher.state["config"]["archivedProfiles"].as_object().unwrap()
                        .keys().map(|key| key.parse().unwrap()).collect::<Vec<Uuid>>();
                    self.launcher.manager.set_archived(ids, false).unwrap();
                    self.launcher.sync();
                }
                let ids = self.launcher.state["config"]["profiles"].as_object().unwrap()
                    .keys().map(|key| key.parse().unwrap()).collect::<Vec<Uuid>>();
                self.launcher.selected.extend(ids.iter().copied());
                for (i,id) in ids.iter().take(4).enumerate() {
                    self.launcher.state["sessions"][id.to_string()] = json!({
                        "runtime":if i == 1 {"isolated"} else {"local"},
                        "instanceId":Uuid::new_v4(),"webdriver":i==3
                    });
                }
                let mut review = batch_stop::Review::new(&self.launcher.state, ids.iter().copied());
                if self.stage == 14 {
                    self.launcher.selected.clear();
                    self.launcher.state["sessions"].as_object_mut().unwrap().remove(&ids[0].to_string());
                    review.finish(&json!({"profiles":[
                        {"id":ids[0],"state":"stopped"},
                        {"id":ids[1],"state":"busy"},
                        {"id":ids[2],"state":"replaced"}
                    ]})).unwrap();
                }
                self.launcher.batch_stop = Some(review);
            } else if self.stage >= 11 {
                self.launcher.switch_archive(false);
                let id = self.launcher.manager.save("profile",None,json!({
                    "name":"Проверка сайта","settings":{"startUrls":["https://example.org"],"windowSize":[1440,900],
                    "searchEngine":{"provider":"brave"}},"organization":{"folder":"Работа","tags":["Web"]}
                })).unwrap();
                self.launcher.sync();
                let config = &self.launcher.state["config"];
                let mut editor = Editor::new(false,Some(id),&config["profiles"][id.to_string()],None);
                self.launcher.form = FormState::new(editor.revision());
                editor.open_copy(config, self.stage == 12);
                self.launcher.editor = Some(editor);
            } else if self.stage >= 7 {
                self.launcher.page = Page::Connections;
            } else {
                self.launcher.selected.insert(
                    self.launcher.state["config"]["profiles"]
                        .as_object()
                        .unwrap()
                        .keys()
                        .next()
                        .unwrap()
                        .parse()
                        .unwrap(),
                );
            }
        }
        self.launcher.draw(ctx);
        self.frames += 1;
        if self.frames == 21 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint();
    }
}

#[tokio::test]
#[ignore = "renders native launcher previews with synthetic data"]
async fn render_controls() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 1)?;
    for name in ["Личный", "Рабочая почта", "Проект Дизайн"] {
        manager.save("profile", None, json!({"name":name}))?;
    }
    for i in 1..=3 {
        let id = manager.save("proxy",None,json!({"label":format!("Тест {i}"), "host":"localhost", "scheme":"http", "port":8050+i}))?;
        manager.set_proxy_enabled(id, false)?;
    }
    let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Profiles)?;
    panel.app.catalog=settings::Database::new(&panel.app.path);
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("launcher-preview");
    std::fs::create_dir_all(&output)?;
    let captures = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let preview = Preview {
        captures: captures.clone(),
        launcher: panel.app,
        stage: if std::env::var_os("HUTR_PREVIEW_CATALOG").is_some() { 27 }
            else if std::env::var_os("HUTR_PREVIEW_TOOLS_ONLY").is_some() { TOOLS_PREVIEW }
            else if std::env::var_os("HUTR_PREVIEW_PROFILES_ONLY").is_some() { PROFILE_PREVIEW }
            else if std::env::var_os("HUTR_PREVIEW_BATCH_ONLY").is_some() { BATCH_PREVIEW } else { 0 },
        frames: 0,
        output,
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_decorations(false)
            .with_inner_size([1200., 700.]),
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "Hutr UI Test",
        options,
        Box::new(move |creation| {
            theme::system_fonts(&creation.egui_ctx);
            Ok(Box::new(preview))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    anyhow::ensure!(captures.load(std::sync::atomic::Ordering::Relaxed) == PREVIEW_COUNT);
    Ok(())
}
