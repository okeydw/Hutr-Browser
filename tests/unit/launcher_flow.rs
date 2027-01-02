use super::*;
use serde_json::json;

struct Panel {
    app: Launcher,
    ctx: Context,
    screen: Vec2,
}

impl Panel {
    fn new(
        manager: &Arc<Manager>,
        dir: &Path,
        width: f32,
        height: f32,
        light: bool,
        page: Page,
    ) -> Result<Self> {
        Ok(Panel {
            ctx: Context::default(),
            screen: vec2(width, height),
            app: Launcher {
                checks: Default::default(),
                cookies: Default::default(),
                password_prompt: None,
                passwords: Default::default(),
                about: Default::default(),
                storage: Default::default(),
                system: Default::default(),
                extensions: Default::default(),
                viewers: Default::default(),
                path: dir.join("launcher.json"),
                home: settings::StartPage::new(&dir.join("launcher.json")),
                catalog: Default::default(),
                designer: Default::default(),
                background: background::Background::new(&dir.join("launcher.json"),false),
                logo:background::Background::new(&dir.join("launcher.json"),true),
                prefs: Preferences {
                    light,
                    tiles: false,
                    dim:65,
                    ..Default::default()
                },
                state: manager.state()?,
                manager: manager.clone(),
                runtime: tokio::runtime::Handle::current(),
                updates: mpsc::channel().1,
                job: None,
                batch_scenario: None,
                batch_start: None,
                batch_stop: None,
                page,
                journal: Default::default(),
                screenshot: Default::default(),
                query: String::new(),
                library: Default::default(),
                synchronizer: Default::default(),
                desk: Default::default(),
                filter: 0,
                connections_filter: Default::default(),
                connection_history: false,
                history_filter: None,
                editor: None,
                record: None,
                error: None,
                form: Default::default(),
                confirm_close: false,
                confirmed: false,
                selected: Default::default(),
            },
        })
    }

    async fn wait_saved(&mut self) {
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            self.draw(vec![]);
            if self.app.job.is_none() {
                break;
            }
        }
        assert!(self.app.job.is_none());
        assert!(self.app.error.is_none(), "{:?}", self.app.error);
        assert!(self.app.record.is_none() && self.app.editor.is_none());
    }

    fn draw(&mut self, events: Vec<Event>) -> FullOutput {
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)),
                events,
                ..Default::default()
            },
            |ctx| self.app.draw(ctx),
        )
    }

    fn click(&mut self, caption: &str) {
        self.draw(vec![]);
        self.draw(vec![]);
        let output = self.draw(vec![]);
        let point = output
            .shapes
            .iter()
            .rev()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with(caption) => {
                    let point = t.pos + t.galley.rect.min.to_vec2() + vec2(8., 6.);
                    assert!(
                        s.clip_rect.contains(point)
                            && Rect::from_min_size(Pos2::ZERO, self.screen).contains(point),
                        "{caption} outside visible area at {point:?}"
                    );
                    Some(point)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing: {caption}"));
        self.click_point(point);
    }

    fn scroll_into_view(&mut self, caption: &str) {
        let pointer = pos2(self.screen.x * 0.5, self.screen.y * 0.6);
        let bounds = Rect::from_min_size(Pos2::ZERO, self.screen);
        for _ in 0..40 {
            self.draw(vec![]);
            let output = self.draw(vec![]);
            let visible = output.shapes.iter().rev().any(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with(caption) => {
                    let point = t.pos + t.galley.rect.min.to_vec2() + vec2(8., 6.);
                    s.clip_rect.contains(point) && bounds.contains(point)
                }
                _ => false,
            });
            if visible {
                return;
            }
            self.draw(vec![
                Event::PointerMoved(pointer),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., -120.),
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        panic!("Missing after scrolling: {caption}");
    }

    fn click_point(&mut self, point: Pos2) {
        let press = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.draw(vec![Event::PointerMoved(point)]);
        self.draw(vec![press(true)]);
        self.draw(vec![press(false)]);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.draw(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.draw(vec![Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        }]);
    }
}

#[tokio::test]
async fn extension_selection_is_saved_per_profile() -> Result<()> {
    use hutr_fingerprint::extensions::Library;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(),None,true,1)?;
    let id = manager.save("profile",None,json!({"name":"Local"}))?;
    let extension=dir.path().join("addon");
    std::fs::create_dir(&extension)?;
    std::fs::write(extension.join("manifest.json"),r#"{"manifest_version":3,"name":"Local Demo","version":"1.0"}"#)?;
    let mut panel=Panel::new(&manager,dir.path(),850.,560.,true,Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Расширения");
    let _=panel.ctx.run(RawInput {
        screen_rect:Some(Rect::from_min_size(Pos2::ZERO,panel.screen)),
        dropped_files:vec![DroppedFile{path:Some(dir.path().to_owned()),..Default::default()}],
        ..Default::default()
    },|ctx|panel.app.draw(ctx));
    panel.click("Добавить");
    let entries=manager.profile_extensions(id)?;
    assert_eq!(entries.len(),1);
    assert!(!entries[0].enabled);
    panel.click("Local Demo");
    assert_eq!(Library::load(dir.path())?.enabled(id)?.len(),1);
    manager.set_profile_extensions(&[id],&[])?;
    panel.app.extensions.sync(dir.path());
    panel.click("Local Demo");
    assert!(manager.profile_extensions(id)?[0].enabled);
    panel.click("Local Demo");
    assert!(Library::load(dir.path())?.enabled(id)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn system_controls_work_for_local_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(),None,true,1)?;
    let id = manager.save("profile",None,json!({"name":"Local"}))?;
    for (width,height,light) in [(850.,560.,true),(1200.,700.,false)] {
        let mut panel=Panel::new(&manager,dir.path(),width,height,light,Page::Settings)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Хранилище");
        panel.scroll_into_view("Отдельные папки");
        panel.click("Отдельные папки");
        assert!(manager.store.workspace(id)?.shared_folders);
        panel.click("Отдельные папки");
        assert!(!manager.store.workspace(id)?.shared_folders);
        panel.click("Движки");
        assert_eq!(panel.app.designer.tab,5);
        panel.click("MCP");
        if width >= 1200. {
            panel.click("Скопировать конфигурацию");
        }
        panel.click("Показывать этот профиль");
        assert!(manager.store.workspace(id)?.mcp);
        panel.click("Показывать этот профиль");
        assert!(!manager.store.workspace(id)?.mcp);
        panel.click("Пароли");
        assert!(panel.app.page == Page::Passwords);
        panel.click("Импорт KDBX");
        panel.click("Новая база");
        panel.click("Сгенерировать");
        panel.click("Показать");
        panel.click("Скрыть");
        panel.click("Скопировать");
        panel.click("Очистить");
        panel.click("Сгенерировать");
        panel.click("Настройки");
        assert!(panel.app.page == Page::Settings);
        panel.click("Пароли");
        assert!(panel.app.page == Page::Passwords);
        assert!(!hutr_vault::path(dir.path()).exists());
    }
    Ok(())
}

#[tokio::test]
async fn profile_pages_only_select_visible_rows() -> Result<()> {
    let dir=tempfile::tempdir()?;
    let manager=Manager::open(dir.path().into(),None,true,1)?;
    let mut panel=Panel::new(&manager,dir.path(),1200.,700.,false,Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    for index in 0..53 {
        panel.app.state["config"]["profiles"][Uuid::new_v4().to_string()]=json!({"name":format!("Row {index:02}"),"settings":{}});
    }
    panel.click("На странице");
    assert_eq!(panel.app.selected.len(),50);
    panel.click("Далее");
    assert!(panel.app.selected.is_empty());
    panel.click("На странице");
    assert_eq!(panel.app.selected.len(),3);
    panel.click("Назад");
    assert!(panel.app.selected.is_empty());
    Ok(())
}

#[tokio::test]
async fn extension_batch_keeps_individual_choices() -> Result<()> {
    use hutr_fingerprint::extensions::Library;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(),None,true,1)?;
    let a = manager.save("profile",None,json!({"name":"Local A"}))?;
    let b = manager.save("profile",None,json!({"name":"Local B"}))?;
    for name in ["Addon A", "Addon B"] {
        let folder=dir.path().join(name);
        std::fs::create_dir(&folder)?;
        let manifest=json!({"name":name,"manifest_version":3,"version":"1"});
        std::fs::write(folder.join("manifest.json"),serde_json::to_vec(&manifest)?)?;
    }
    let list=Library::default().with_import(dir.path())?;
    list.save(dir.path())?;
    let first=list.0[0].id();
    let second=list.0[1].id();
    for (width,height,light) in [(850.,560.,true),(1200.,700.,false)] {
        manager.set_profile_extensions(&[a],&[first])?;
        manager.set_profile_extensions(&[b],&[second])?;
        let mut panel=Panel::new(&manager,dir.path(),width,height,light,Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Выбрать все");
        panel.click("Расширения");
        panel.click("Addon A");
        panel.click("Сбросить");
        panel.click("Addon B");
        panel.click("Отмена");
        assert_eq!(Library::load(dir.path())?.0[0].profiles,[a].into());
        assert_eq!(Library::load(dir.path())?.0[1].profiles,[b].into());
        panel.click("Расширения");
        panel.click("Addon A");
        panel.click("Применить");
        let saved=Library::load(dir.path())?;
        assert_eq!(saved.0[0].profiles,[a,b].into());
        assert_eq!(saved.0[1].profiles,[b].into());
        panel.click("Расширения");
        panel.click("Addon B");
        panel.click("Addon B");
        panel.click("Применить");
        let saved=Library::load(dir.path())?;
        assert_eq!(saved.0[0].profiles,[a,b].into());
        assert!(saved.0[1].profiles.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn cookies_view_fits_compact_and_desktop() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    for (width, height) in [(850., 560.), (1320., 810.)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, false, Page::Cookies)?;
        theme::system_fonts(&panel.ctx);
        for _ in 0..3 {
            panel.draw(vec![]);
        }
    }
    Ok(())
}

#[tokio::test]
async fn copy_dialog_changes_runtime_without_modifying_source() -> Result<()> {
    for (width, height, light) in [(1200.,650.,false),(850.,560.,true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(),None,true,1)?;
        let id = manager.save("profile",None,json!({"name":"Source",
            "settings":{"startUrls":["https://example.org"],"windowSize":[1010,680]},
            "organization":{"tags":["Office"]}}))?;
        let before = manager.state()?["config"]["profiles"][id.to_string()].clone();
        let mut panel=Panel::new(&manager,dir.path(),width,height,light,Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Source");
        panel.click("Создать копию");
        panel.click("Стартовые страницы");
        panel.click("Назад");
        assert_eq!(manager.state()?["config"]["profiles"].as_object().unwrap().len(),1);
        panel.click("Локально");
        panel.click("Изолированно");
        panel.click("Папка и метки");
        panel.click("Создать копию");
        panel.wait_saved().await;
        assert_eq!(panel.app.selected.len(),1);
        let new_id = *panel.app.selected.first().unwrap();
        assert_ne!(id,new_id);
        let profiles=&panel.app.state["config"]["profiles"];
        assert_eq!(profiles[id.to_string()],before);
        let item=&profiles[new_id.to_string()];
        assert_eq!(item["name"],"Source · копия");
        assert_eq!(item["organization"]["tags"],json!(["Office"]));
        assert_eq!(item["settings"]["runtime"],"isolated");
        assert_eq!(item["settings"]["windowSize"],json!([1010,680]));
        assert!(item["settings"]["startUrls"].is_null());
    }
    Ok(())
}

#[tokio::test]
async fn archive_alternative_in_delete_dialog_preserves_pending_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Example"}))?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 650., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Example");
    panel.click("Организация");
    panel.click("Закрепить в начале");
    for dirty in [true, false] {
        panel.draw(vec![]);
        panel.draw(vec![]);
        panel.draw(vec![]);
        let delete = panel.draw(vec![]).shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r)
                if (r.rect.width() - 35.).abs() < 0.5
                    && (r.rect.height() - 35.).abs() < 0.5
                    && r.rect.center().y > 500. =>
            {
                Some(r.rect.center())
            }
            _ => None,
        }).expect("delete control");
        panel.click_point(delete);
        panel.click("В архив");
        if dirty {
            assert!(panel.app.error.as_deref().is_some_and(|e| e.contains("несохранённые")));
            assert!(panel.app.job.is_none());
            assert!(manager.state()?["config"]["archivedProfiles"][id.to_string()].is_null());
            panel.click("Отмена");
            panel.click("Сохранить");
            panel.wait_saved().await;
            panel.click("Example");
        } else {
            panel.wait_saved().await;
            assert_eq!(manager.state()?["config"]["archivedProfiles"][id.to_string()]["organization"]["pinned"], true);
        }
    }
    Ok(())
}

#[tokio::test]
async fn archive_and_restore_from_an_empty_workspace() -> Result<()> {
    for (width, height, light) in [(1200., 650., false), (850., 560., true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let first = manager.save("profile", None, json!({"name":"Работа","organization":{"tags":["Office"]}}))?;
        let second = manager.save("profile", None, json!({"name":"Личный"}))?;
        let mut panel = Panel::new(&manager, dir.path(),width,height,light,Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Выбрать все");
        panel.click("В архив");
        panel.wait_saved().await;
        assert_eq!(panel.app.state["config"]["profiles"], json!({}));
        panel.click("Архив   2");
        assert_eq!(panel.app.filter, archive::FILTER);
        panel.app.query = "office".into();
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected, [first].into_iter().collect());
        panel.click("Восстановить выбранные");
        panel.wait_saved().await;
        assert_eq!(panel.app.state["config"]["profiles"][first.to_string()]["name"], "Работа");
        panel.app.query.clear();
        panel.click("Восстановить");
        panel.wait_saved().await;
        assert_eq!(panel.app.filter, 0);
        assert_eq!(panel.app.state["config"]["profiles"][second.to_string()]["name"], "Личный");
        assert!(panel.app.selected.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn click_to_edit_and_save_secret_in_native_panel() -> Result<()> {
    for proxy in [true, false] {
        for (width, height, light) in [(1200., 650., false), (850., 560., true)] {
            let dir = tempfile::tempdir()?;
            let manager = Manager::open(dir.path().into(), None, true, 1)?;
            let id = if proxy {
                manager.save("proxy",None,json!({"label":"Local fixture","host":"localhost","port":8080,"scheme":"http","username":"fixture","password":"first-local"}))?
            } else {
                manager.save("tunnel",None,json!({"name":"Local fixture","host":"localhost","port":443,"protocol":"hysteria2","secret":"first-local"}))?
            };
            let before = manager.store.snapshot()?;
            let mut panel = Panel::new(
                &manager,
                dir.path(),
                width,
                height,
                light,
                Page::Connections,
            )?;
            panel.click("Local fixture");
            assert!(panel.app.record.is_some());
            panel.click("Оставьте пустым");
            panel.draw(vec![Event::Text("new-local".into())]);
            panel.press(Key::Escape, Modifiers::NONE);
            assert!(panel.app.form.discard);
            panel.click("Продолжить правку");
            assert!(!panel.app.form.discard);
            if light {
                panel.press(Key::S, Modifiers::COMMAND);
            } else {
                panel.click("Сохранить");
            }
            panel.wait_saved().await;
            if proxy {
                let after = manager.store.snapshot()?;
                assert_ne!(
                    before.proxies[&id].credential,
                    after.proxies[&id].credential
                );
            } else {
                assert_eq!(manager.tunnel_key(id)?["secret"], "new-local");
            }
            assert!(!panel.app.state.to_string().contains("new-local"));
            panel.click("Local fixture");
            panel.click("Отмена");
            assert!(panel.app.record.is_none());
        }
    }
    Ok(())
}

#[tokio::test]
async fn run_previews_only_recorded_screenshots_and_handles_missing_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let folder = dir.path().join("screenshots");
    std::fs::create_dir(&folder)?;
    let path = folder.join(format!("{}.png", Uuid::new_v4()));
    let mut run = json!({
        "id":Uuid::new_v4(), "profileId":"local", "state":"completed", "name":"Снимок формы",
        "step":1, "total":2, "results":[{"path":path},{"path":path}], "screenshotSteps":[1]
    });
    let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Runs)?;
    panel.ctx.style_mut(|style| style.animation_time = 0.);
    assert!(screenshot::artifact(&panel.app.path, &run, 0).is_none());
    assert_eq!(screenshot::artifact(&panel.app.path, &run, 1), Some(path.clone()));
    panel.app.state["runs"] = json!([run]);
    run["results"][1]["path"] = json!(dir.path().join(path.file_name().unwrap()));
    assert!(screenshot::artifact(&panel.app.path, &run, 1).is_none());
    panel.click("Результаты шагов");
    panel.click("Показать снимок");
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if panel.draw(vec![]).shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Повторить")) {
            break;
        }
    }
    image::RgbImage::new(410, 270).save(&path)?;
    panel.click("Повторить");
    let mut shown = false;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let output = panel.draw(vec![]);
        if output.textures_delta.set.iter().any(|(_, delta)| delta.image.size() == [410, 270]) {
            shown = true;
            break;
        }
    }
    assert!(shown);
    panel.click("Скрыть снимок");
    panel.click("Показать снимок");
    Ok(())
}

#[tokio::test]
async fn journal_filters_and_opens_only_the_chosen_run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    for (light, width, height) in [(false, 850., 560.), (true, 1200., 700.)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Journal)?;
        let run = Uuid::new_v4();
        let other = Uuid::new_v4();
        panel.app.state["config"]["profiles"] = json!({"a":{"name":"Сайт A"},"b":{"name":"Сайт B"}});
        panel.app.state["runs"] = json!([
            {"id":other,"profileId":"b","state":"completed","name":"Проверка B","step":0,"total":1},
            {"id":run,"profileId":"a","state":"failed","name":"Проверка A","step":0,"total":1}
        ]);
        panel.app.state["journal"] = json!([
            {"time":1,"type":"run.state.changed","details":{"id":run,"profileId":"a","state":"failed","step":0,"total":1}},
            {"time":2,"type":"run.state.changed","details":{"id":other,"profileId":"b","state":"completed","step":0,"total":1}}
        ]);
        panel.click("Имя, событие или ID");
        panel.draw(vec![Event::Text("сАйТ b".into())]);
        panel.click("К запуску");
        assert_eq!(panel.app.journal.focus, Some(other));
        panel.click("К журналу");
        panel.click("Сбросить");
        panel.click("Только проблемы");
        panel.click("К запуску");
        assert!(panel.app.page == Page::Runs);
        assert_eq!(panel.app.journal.focus, Some(run));
        let rendered = panel.draw(vec![]);
        let has = |s: &str| rendered.shapes.iter().any(|item| matches!(&item.shape, Shape::Text(t) if t.galley.text() == s));
        assert!(has("Проверка A") && !has("Проверка B"));
        panel.click("К журналу");
        assert!(panel.app.page == Page::Journal);
        panel.click("Сбросить");
        panel.click("К запуску");
        panel.click("Все запуски");
        assert!(panel.app.page == Page::Runs && panel.app.journal.focus.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn journal_interrupted_run_opens_read_only_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let run = Uuid::new_v4();
    for (light, width, height) in [(false, 850., 560.), (true, 1200., 700.)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Journal)?;
        theme::system_fonts(&panel.ctx);
        panel.app.state["config"]["profiles"] = json!({"a":{"name":"Сайт A"}});
        panel.app.state["runs"] = json!([{
            "id":run,"profileId":"a","name":"Форма","state":"interrupted","step":1,"total":2,
            "error":"Проверьте результат последнего действия."
        }]);
        panel.app.state["journal"] = json!([
            {"time":1,"currentInstance":false,"type":"run.step.finished",
             "details":{"id":run,"profileId":"a","skipped":false,"step":0,"total":2}},
            {"time":2,"currentInstance":false,"type":"run.state.changed",
             "details":{"id":run,"profileId":"a","state":"interrupted","step":1,"total":2}}
        ]);
        let labels = |panel: &mut Panel| panel.draw(vec![]).shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()), _ => None
        }).collect::<Vec<_>>().join("|");
        panel.click("Только проблемы");
        assert!(labels(&mut panel).contains("Прерван · Шаг 2 из 2"));
        panel.click("К запуску");
        assert_eq!(panel.app.journal.focus, Some(run));
        let text = labels(&mut panel);
        assert!(text.contains("Прерван") && text.contains("Ход запуска"));
        for action in ["Остановить","Повторить","Продолжить","Пауза"] {
            assert!(!text.contains(action));
        }
        panel.click("Ход запуска");
        assert!(panel.app.page == Page::Journal && panel.app.journal.focus.is_none());
        let text = labels(&mut panel);
        assert!(text.find("Шаг 1 из 2 завершён").unwrap() < text.find("Прерван · Шаг 2").unwrap());
        assert!(panel.app.job.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn journal_reads_previous_steps_in_order_without_replaying_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let run = Uuid::new_v4();
    for (light, width, height) in [(false, 850., 560.), (true, 1200., 700.)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Journal)?;
        theme::system_fonts(&panel.ctx);
        panel.app.state["config"]["profiles"] = json!({"a":{"name":"Сайт A"}});
        panel.app.state["config"]["scenarios"] = json!({"s":{"name":"Загрузка"}});
        panel.app.state["journal"] = json!([
            {"time":1,"dateUtc":"31.12.2025","currentInstance":false,"type":"run.step.finished",
             "details":{"id":run,"profileId":"a","scenarioId":"s","skipped":false,"step":0,"total":2}},
            {"time":2,"dateUtc":"01.01.2026","currentInstance":false,"type":"run.state.changed",
             "details":{"id":run,"profileId":"a","scenarioId":"s","state":"failed","step":1,"total":2}},
            {"time":3,"dateUtc":"01.01.2026","currentInstance":true,"type":"profile.started",
             "details":{"id":"a","runtime":"local"}}
        ]);
        let labels = |panel: &mut Panel| panel.draw(vec![]).shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()), _ => None
        }).collect::<Vec<_>>().join("|");
        panel.click("Этот сеанс");
        let text = labels(&mut panel);
        assert!(text.contains("Профиль открыт") && !text.contains("Загрузка"));
        panel.click("Сбросить");
        panel.click("Только проблемы");
        assert!(!labels(&mut panel).contains("Шаг 1 из 2 завершён"));
        panel.click("Ход запуска");
        let text = labels(&mut panel);
        assert!(text.contains("Загрузка") && text.contains(&journal::local(1).unwrap().0) && !text.contains("31.12.2025"));
        assert!(!text.contains("Профиль открыт"));
        assert!(text.find("Шаг 1 из 2 завершён").unwrap() < text.find("Ошибка · Шаг 2").unwrap());
        assert!(!text.contains("Остановить") && !text.contains("К запуску"));
        panel.click("Ко всем событиям");
        assert!(!labels(&mut panel).contains("Шаг 1 из 2 завершён"));
        assert!(panel.app.job.is_none() && panel.app.page == Page::Journal);
    }
    Ok(())
}

#[tokio::test]
async fn settings_theme_button_is_visible_and_remembers_both_choices() -> Result<()> {
    for (width, height) in [(850., 560.), (1200., 650.), (1200., 700.)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, false, Page::Profiles)?;
        panel.app.prefs.tiles = true;
        panel.click("Настройки");
        assert!(panel.app.page == Page::Settings);
        for light in [true, false] {
            panel.click(if light {"Светлая"} else {"Тёмная"});
            assert_eq!(panel.app.prefs.light, light);
            let saved: Preferences = serde_json::from_slice(&std::fs::read(&panel.app.path)?)?;
            assert_eq!(saved.light, light);
            assert!(saved.tiles);
        }
    }
    Ok(())
}

#[test]
fn theme_icon_has_no_backplate_in_either_theme() {
    for light in [false, true] {
        let ctx = Context::default();
        let p = Palette::new(light);
        let mut button = Rect::NOTHING;
        for step in 0..4 {
            let point = button.left_center() + vec2(3., 0.);
            let events = match step {
                0 => vec![],
                1 => vec![Event::PointerMoved(point)],
                _ => vec![Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed: step == 2,
                    modifiers: Modifiers::NONE,
                }],
            };
            let output = ctx.run(RawInput { events, ..Default::default() }, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let response = icons::button(ui, p, icons::Icon::Theme);
                    button = response.rect;
                    assert_eq!(button.size(), Vec2::splat(28.));
                    assert_eq!(response.clicked(), step == 3);
                });
            });
            let mut outline = false;
            let icon_bounds = Rect::from_center_size(button.center(), Vec2::splat(14.));
            for item in output.shapes {
                let painted = item.shape.visual_bounding_rect();
                if !painted.intersects(button.shrink(4.)) {
                    continue;
                }
                match item.shape {
                    Shape::Path(path) => {
                        assert_eq!(path.fill, Color32::TRANSPARENT);
                        assert!(icon_bounds.contains_rect(painted), "{painted:?}");
                        outline = true;
                    }
                    Shape::LineSegment { .. } => {
                        assert!(icon_bounds.contains_rect(painted), "{painted:?}");
                    }
                    Shape::Rect(rect) => assert_eq!(rect.fill, Color32::TRANSPARENT),
                    Shape::Noop => {}
                    other => panic!("unexpected theme decoration: {other:?}"),
                }
            }
            assert!(outline);
        }
    }
}

#[test]
fn button_labels_fit_native_controls() {
    for (width, light, density) in [(154., false, 1.), (210., true, 1.25), (412., false, 1.5)] {
        let ctx = Context::default();
        theme::system_fonts(&ctx);
        let p = Palette::new(light);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1200.))),
            ..Default::default()
        };
        input.viewports.get_mut(&ViewportId::ROOT).unwrap().native_pixels_per_point = Some(density);
        let mut buttons = Vec::new();
        let output = ctx.run(input, |ctx| {
            p.apply(ctx);
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                buttons.clear();
                for title in ["Создать профиль", "Добавить шаг", "Длинная метка для отдельной группы профилей"] {
                    ui.horizontal_wrapped(|ui| {
                        let r = controls::add_button(ui, title, p.accent, 0.);
                        buttons.push((title, r.rect));
                    });
                }
                for title in ["Сохранить", "Импортировать", "Да, удалить"] {
                    buttons.push((title, action(ui, title, p).rect));
                }
                for title in ["Дублировать", "Убрать", "Отмена", "Создать копию"] {
                    buttons.push((title, ui.neon_button(title).rect));
                }
            });
        });
        for (title, rect) in buttons {
            let text = output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == title => {
                    assert!(!t.galley.elided, "{title} при {width}");
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            }).unwrap_or_else(|| panic!("Не видна кнопка {title} при {width}"));
            assert!(rect.contains_rect(text.expand(3.)) && rect.right() <= width + 1.
                && (rect.center().y - text.center().y).abs() < 1.5,
                "{title} при {width}, текст {text:?}, кнопка {rect:?}");
        }
    }
}

#[test]
fn links_light_up_without_moving_or_underlining_text() {
    for light in [false, true] {
        let ctx = Context::default();
        theme::system_fonts(&ctx);
        let palette = Palette::new(light);
        let frame = |step: usize, pos: Pos2| {
            let mut bounds = Rect::NOTHING;
            let output = ctx.run(RawInput {
                time: Some(step as f64 / 60.),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 160.))),
                events: vec![Event::PointerMoved(pos)],
                ..Default::default()
            }, |ctx| {
                palette.apply(ctx);
                CentralPanel::default().show(ctx, |ui| {
                    bounds = ui.neon_link("Диагностика").rect;
                });
            });
            let ink = output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Диагностика" => {
                    assert!(t.galley.job.sections.iter().all(|s| s.format.underline == Stroke::NONE));
                    t.override_text_color
                }
                _ => None,
            }).unwrap();
            (bounds, ink)
        };
        let away = pos2(300., 90.);
        let (rect, idle) = frame(0, away);
        let mut colors = Vec::new();
        for step in 1..=15 {
            let (next, color) = frame(step, rect.center());
            assert_eq!(rect, next);
            colors.push(color);
        }
        let lit = colors[14];
        assert_ne!(idle, lit);
        assert!(colors.iter().any(|&color| color != idle && color != lit));
        for step in 16..=30 {
            frame(step, away);
        }
        assert_eq!(frame(31, away), (rect, idle));
    }
}

#[test]
fn active_section_marker_animates_between_rows() {
    let ctx = Context::default();
    let p = Palette::new(false);
    let frame = |time: f64, selected: usize| {
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 200.))),
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                p.apply(ctx);
                CentralPanel::default().show(ctx, |ui| {
                    icons::section(ui, p, icons::SectionIcon::Basic, "Основное", selected == 0);
                    icons::section(ui, p, icons::SectionIcon::Privacy, "Приватность", selected == 1);
                });
            },
        );
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r) if r.fill == p.text && r.rect.width() == 2.5 => {
                    Some(r.rect.center().y)
                }
                _ => None,
            })
            .expect("active section marker")
    };
    let top = frame(0., 0);
    frame(0.1, 1);
    let middle = frame(0.19, 1);
    let bottom = frame(0.4, 1);
    assert!(top < middle && middle < bottom, "{top} {middle} {bottom}");
    assert_eq!(frame(0.7, 1), bottom);
}

#[test]
fn padded_search_field_accepts_clicks_across_its_surface() {
    for x in [6., 18., 64., 230.] {
        let ctx = Context::default();
        let mut query = String::new();
        let mut frame = |events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 160.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    Palette::new(false).apply(ctx);
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        ui.add(controls::Field::search(
                            TextEdit::singleline(&mut query).desired_width(200.),
                        ));
                    });
                },
            );
        };
        let pos = pos2(x, 19.);
        frame(vec![]);
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        frame(vec![Event::Text("пример".into())]);
        assert_eq!(query, "пример", "click at x={x}");
    }
}

#[tokio::test]
async fn choose_search_engine_in_native_panel() -> Result<()> {
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let id = manager.save("profile", None, json!({"name":"Alpha"}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        panel.click("Alpha");
        assert!(
            panel.app.editor.is_some(),
            "editor missing at width {width}"
        );
        panel.click("По умолчанию · DuckDuckGo");
        panel.click("Яндекс");
        panel.click("Сохранить");
        panel.wait_saved().await;
        let settings = &panel.app.state["config"]["profiles"][id.to_string()]["settings"];
        assert_eq!(settings["searchEngine"]["provider"], "yandex");
    }
    Ok(())
}

#[tokio::test]
async fn organize_profiles_in_native_panel() -> Result<()> {
    for (width, height, light) in [(850., 560., true), (1200., 650., false)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let a = manager.save("profile", None, json!({"name":"Alpha"}))?;
        let b = manager.save("profile", None, json!({"name":"Beta"}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        panel.click("Alpha");
        panel.click("Организация");
        panel.click("Закрепить в начале");
        panel.click("Без папки");
        panel.draw(vec![Event::Text("Работа".into())]);
        panel.click("Работа, дизайн");
        panel.draw(vec![Event::Text("Тест, тест, Web".into())]);
        panel.click("Сохранить");
        panel.wait_saved().await;
        let info = &panel.app.state["config"]["profiles"][a.to_string()]["organization"];
        assert_eq!(info["pinned"], true);
        assert_eq!(info["folder"], "Работа");
        assert_eq!(info["tags"], json!(["Тест", "Web"]));
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected.len(), 2);
        panel.click("Закреплённые");
        assert_eq!(panel.app.selected.len(), 1);
        panel.click("Организовать");
        panel.click("Переместить в папку");
        panel.click("Без папки");
        panel.draw(vec![Event::Text("Архив".into())]);
        panel.click("Сохранить");
        panel.wait_saved().await;
        let profiles = &panel.app.state["config"]["profiles"];
        assert_eq!(profiles[a.to_string()]["organization"]["folder"], "Архив");
        assert!(profiles[b.to_string()]["organization"].is_null());
        assert!(panel.app.selected.is_empty());
        assert!(panel.app.library.active());
        panel.click("Сбросить фильтры");
        assert!(!panel.app.library.active());
        assert!(panel.app.selected.is_empty());
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected.len(), 2);
    }
    Ok(())
}

#[tokio::test]
async fn window_controls_use_native_dispatch_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Local fixture"}))?;
    assert!(serde_json::from_value::<Rpc>(json!({"method":"session_page","id":id})).is_err());
    for (method, label) in [("diagnostics", "Диагностика"), ("show_window", "К окну")]
    {
        assert!(serde_json::from_value::<Rpc>(json!({"method":method,"id":id})).is_err());
        for (width, height, tiles) in [(850., 560., true), (1200., 650., false)] {
            let mut panel = Panel::new(&manager, dir.path(), width, height, tiles, Page::Profiles)?;
            panel.app.prefs.tiles = tiles;
            panel.app.state["sessions"][id.to_string()] =
                json!({"canDiagnose":true,"canShowWindow":true,"route":"direct"});
            panel.click(label);
            assert!(
                panel.app.job.is_some() || panel.app.error.is_some(),
                "{label} at {width} x {height}, tiles {tiles}"
            );
            for _ in 0..50 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                panel.draw(vec![]);
                if panel.app.job.is_none() {
                    break;
                }
            }
            assert!(panel
                .app
                .error
                .as_deref()
                .is_some_and(|text| text.contains("Сначала откройте профиль")));
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "opens a temporary Chromium profile for native launcher clicks"]
async fn window_controls_preserve_selection_and_tabs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(
        dir.path().into(),
        Some(hutr_launcher::engine::find_chromium()?),
        false,
        1,
    )?;
    let id = manager.save("profile", None, json!({"name":"Hutr · тест лаунчера"}))?;
    manager.start(id, false).await?;
    let result = async {
        let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Profiles)?;
        let key = id.to_string();
        let initial = panel.app.state["sessions"][&key]["tabs"]
            .as_array()
            .unwrap()
            .len();
        anyhow::ensure!(initial > 0);
        panel.click("Выбрать все");
        for (label, added) in [
            ("К окну", 0),
            ("Диагностика", 1),
            ("К окну", 1),
            ("Диагностика", 1),
        ] {
            panel.click(label);
            anyhow::ensure!(panel.app.job.is_some(), "Не обработано нажатие {label}");
            for _ in 0..400 {
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                panel.draw(vec![]);
                if panel.app.job.is_none() {
                    break;
                }
            }
            anyhow::ensure!(
                panel.app.job.is_none() && panel.app.error.is_none(),
                "{label} {:?}",
                panel.app.error
            );
            anyhow::ensure!(panel.app.selected.contains(&id), "Сброшено выделение");
            let tabs = panel.app.state["sessions"][&key]["tabs"]
                .as_array()
                .unwrap();
            anyhow::ensure!(
                tabs.len() == initial + added,
                "{label} изменил число вкладок"
            );
        }
        Ok(())
    }
    .await;
    manager.stop(id).await?;
    result
}

#[cfg(windows)]
#[path = "launcher_preview.rs"]
mod preview;

#[tokio::test]
async fn launcher_toolbar_labels_stay_inside_buttons() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let profile = manager.save("profile", None, json!({"name":"Форма"}))?;
    manager.save("preset", None, json!({"name":"Макет"}))?;
    let pages: &[(Page, &[&str])] = &[
        (Page::Profiles, &["Новый профиль", "Организовать", "При запуске", "Снять выделение", "В архив"]),
        (Page::Presets, &["Новый пресет", "Создать профиль"]),
        (Page::Connections, &["Подключение", "Группа"]),
        (Page::Scenarios, &["Сценарий"]),
    ];
    for (width, light) in [(1024., true), (1280., false), (1500., false)] {
        let mut panel = Panel::new(&manager, dir.path(), width, 1024., light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.app.selected.insert(profile);
        for &(page, labels) in pages {
            panel.app.page = page;
            for _ in 0..3 {
                panel.draw(vec![]);
            }
            let output = panel.draw(vec![]);
            for &label in labels {
                let mut found = false;
                for shape in &output.shapes {
                    let Shape::Text(t) = &shape.shape else { continue };
                    if t.galley.text() != label { continue; }
                    let text = Rect::from_min_size(t.pos, t.galley.size());
                    if page == Page::Presets
                        && label == "Создать профиль"
                        && (text.bottom() <= shape.clip_rect.top()
                            || text.top() >= shape.clip_rect.bottom())
                    {
                        continue;
                    }
                    assert!(!t.galley.elided && shape.clip_rect.contains_rect(text) &&
                        Rect::from_min_size(Pos2::ZERO, panel.screen).contains_rect(text),
                        "Обрезано «{label}» при {width}: {text:?}, область {:?}", shape.clip_rect);
                    assert!(output.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
                        if r.rect.height() <= 62. && r.rect.contains_rect(text.expand(3.))
                        && (r.rect.center().y - text.center().y).abs() < 1.5)),
                        "Подпись «{label}» вышла за кнопку при {width}: {text:?}");
                    found = true;
                }
                assert!(found, "Нет «{label}» при {width}");
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn vm_path_is_saved_without_installing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 1376., 824., true, Page::Settings)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Виртуализация");
    let folder = dir.path().join("modules");
    panel.click(folder.to_str().unwrap());
    panel.press(Key::A, Modifiers::COMMAND);
    let chosen = dir.path().join("Мои модули");
    panel.draw(vec![Event::Text(chosen.to_string_lossy().into_owned())]);
    panel.click("Сохранить путь");
    let saved:Preferences=serde_json::from_slice(&std::fs::read(&panel.app.path)?)?;
    assert_eq!(saved.vm_directory.as_ref(),Some(&chosen));
    assert!(!chosen.exists());
    panel.click("По умолчанию");
    assert!(panel.app.prefs.vm_directory.is_none());
    Ok(())
}

#[tokio::test]
async fn create_profile_and_preset_in_native_editor() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    for (page, button, collection) in [
        (Page::Profiles, "Новый профиль", "profiles"),
        (Page::Presets, "Новый пресет", "presets"),
    ] {
        let mut panel = Panel::new(&manager, dir.path(), 1200., 700., true, page)?;
        theme::system_fonts(&panel.ctx);
        panel.click(button);
        panel.click("Отпечаток и гео");
        let output = panel.draw(vec![]);
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, Shape::Text(text) if text.galley.text() == "Отпечаток и окружение")
        }));
        panel.click("Основное");
        panel.click("Например, Рабочая почта");
        panel.draw(vec![Event::Text(button.into())]);
        panel.click("Сохранить");
        panel.wait_saved().await;
        assert!(manager.state()?["config"][collection]
            .as_object()
            .is_some_and(|items| items.values().any(|item| item["name"] == button)));
    }
    Ok(())
}

#[tokio::test]
async fn profile_wizard_paginates_and_switches_to_advanced_preserving_draft() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 760., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Новый профиль");
    panel.click("Например, Рабочая почта");
    panel.draw(vec![Event::Text("Wizard Draft".into())]);
    panel.click("Далее");
    let step2 = panel.draw(vec![]);
    assert!(step2.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with("Шаг 2 из 5"))));
    panel.click("Продвинутый");
    let adv = panel.draw(vec![]);
    assert!(adv.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Перенос")));
    panel.click("Мануальный");
    panel.click("Организация");
    let summary = panel.draw(vec![]);
    assert!(summary.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Сводка профиля")));
    panel.click("Сохранить");
    panel.wait_saved().await;
    assert!(manager.state()?["config"]["profiles"]
        .as_object()
        .is_some_and(|items| items.values().any(|item| item["name"] == "Wizard Draft")));
    Ok(())
}

#[tokio::test]
async fn profile_icon_and_color_persist_from_editor() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Badge Test"}))?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Badge Test");
    let head = panel.draw(vec![]);
    let badge_pt = head
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r)
                if (r.rect.width() - 38.).abs() < 0.5
                    && (r.rect.height() - 38.).abs() < 0.5 =>
            {
                Some(r.rect.center())
            }
            _ => None,
        })
        .expect("editor badge missing");
    panel.click_point(badge_pt);
    let output = panel.draw(vec![]);
    let icon_rect = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r)
                if (r.rect.width() - 32.).abs() < 0.5
                    && (r.rect.height() - 32.).abs() < 0.5 =>
            {
                Some(r.rect.center())
            }
            _ => None,
        })
        .expect("icon tile missing");
    panel.click_point(icon_rect);
    let output2 = panel.draw(vec![]);
    let swatch_pt = output2
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r)
                if (r.rect.width() - 24.).abs() < 0.5
                    && (r.rect.height() - 24.).abs() < 0.5 =>
            {
                Some(r.rect.center())
            }
            _ => None,
        })
        .nth(1)
        .expect("emerald swatch missing");
    panel.click_point(swatch_pt);
    panel.click("Сохранить");
    panel.wait_saved().await;
    let stored = &manager.state()?["config"]["profiles"][id.to_string()];
    assert_eq!(stored["icon"], "globe");
    assert_eq!(stored["iconColor"], 1);
    Ok(())
}

#[tokio::test]
async fn synchronizer_page_selects_master_and_followers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 2)?;
    let a = manager.save("profile", None, json!({"name":"Master Sync"}))?;
    let b = manager.save("profile", None, json!({"name":"Follower Sync"}))?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 800., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.app.state["sessions"] = json!({
        a.to_string(): {"instanceId": Uuid::new_v4(), "tabs": ["t1"], "webdriver": false},
        b.to_string(): {"instanceId": Uuid::new_v4(), "tabs": ["t2"], "webdriver": false}
    });
    panel.click("Синхронизатор");
    assert!(panel.app.page == Page::Synchronizer);
    assert!(panel.app.synchronizer.master.is_some());
    assert_eq!(panel.app.synchronizer.followers.len(), 1);
    let out = panel.draw(vec![]);
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Что синхронизировать")));
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Master Sync")));
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Follower Sync")));
    panel.click("Антифрод-разброс задержки");
    assert!(!panel.app.synchronizer.options.jitter);
    assert!(manager.start_synchronizer(a, vec![b], Default::default()).is_err());
    let st = manager.stop_synchronizer();
    assert!(!st.active);
    Ok(())
}

#[tokio::test]
async fn profile_os_and_geolocation_persist_after_editing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let profile = manager.save("profile", None, json!({"name":"Регион"}))?;
    let mut panel = Panel::new(&manager, dir.path(), 1300., 1080., true, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Регион");
    panel.click("Отпечаток и гео");
    panel.click("Как в Chromium");
    panel.click("macOS");
    panel.click("Подменять координаты");
    panel.click("55.7558");
    panel.draw(vec![Event::Text("-".into())]);
    panel.draw(vec![Event::Text("35,6895".into())]);
    panel.click("37.6173");
    panel.draw(vec![Event::Text("139.6917".into())]);
    panel.click("https://browserleaks.com");
    panel.draw(vec![Event::Text("https://browserleaks.com/geo".into())]);
    panel.click("Сохранить");
    panel.wait_saved().await;
    let state = manager.state()?;
    let emulation = &state["config"]["profiles"][profile.to_string()]["settings"]["emulation"];
    assert_eq!(emulation["operatingSystem"], "macos");
    assert_eq!(emulation["coordinates"], json!([-35.6895, 139.6917]));
    assert_eq!(emulation["geolocationOrigins"], json!(["https://browserleaks.com"]));
    panel.click("Регион");
    panel.click("Отпечаток и гео");
    let output = panel.draw(vec![]);
    for label in ["macOS", "-35.6895", "139.6917"] {
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, Shape::Text(text) if text.galley.text() == label)));
    }
    Ok(())
}

#[tokio::test]
async fn preset_usage_and_buttons_fit_the_editor_footer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let key = manager.save("preset", None, json!({"name":"Макет"}))?;
    manager.save("profile", None, json!({"name":"Active","presetId":key}))?;
    let archived = manager.save("profile", None, json!({"name":"Archived","presetId":key}))?;
    manager.set_archived(vec![archived], true)?;
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Presets)?;
        theme::system_fonts(&panel.ctx);
        panel.app.editor = Some(Editor::new(true, Some(key), &json!({"name":"Макет"}), None));
        for _ in 0..4 {
            panel.draw(vec![]);
        }
        let output = panel.draw(vec![]);
        let mut right = 0.;
        for label in ["Профили · 1     В архиве · 1", "Отмена", "Сохранить"] {
            let rect = output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(!t.galley.elided && s.clip_rect.contains_rect(rect));
                    Some(rect)
                }
                _ => None,
            }).unwrap_or_else(|| panic!("Нет «{label}» при ширине {width}"));
            assert!(rect.left() > right && rect.right() <= width && rect.bottom() <= height);
            if label == "Отмена" || label == "Сохранить" {
                assert!(output.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
                    if r.rect.height() <= 45. && r.rect.contains_rect(rect.expand(3.))
                    && (r.rect.center().y - rect.center().y).abs() < 1.5)), "{label} при {width}");
            }
            right = rect.right();
        }
    }
    Ok(())
}

#[tokio::test]
async fn scenario_remove_button_fits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    for (width, height) in [(850., 560.), (1200., 700.)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, false, Page::Scenarios)?;
        theme::system_fonts(&panel.ctx);
        panel.app.record = Some(records::Record::new(
            records::Kind::Scenario,
            None,
            &Value::Null,
        ));
        for _ in 0..4 {
            panel.draw(vec![]);
        }
        let output = panel.draw(vec![]);
        let label = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Убрать" => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("Виден текст кнопки");
        assert!(output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(r)
            if r.rect.height() <= 45. && r.rect.contains_rect(label.expand(3.))
            && (r.rect.center().y-label.center().y).abs() < 1.5)));
        panel.click("Убрать");
        assert!(!panel
            .draw(vec![])
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Убрать")));
    }
    Ok(())
}

#[path = "scenario_editor.rs"]
mod scenario_editor;

#[path = "batch_stop.rs"]
mod batch_stop_tests;

#[path = "batch_start.rs"]
mod batch_start_tests;

#[tokio::test]
async fn connection_checks_leave_the_profile_editor_available() -> Result<()> {
    use tokio::time::{Duration, timeout};
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    manager.save("profile", None, json!({"name":"Local"}))?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    manager.import_proxies(vec![format!("http://{}", listener.local_addr()?)], false)?;
    manager.set_probes(vec![hutr_core::model::Probe { url: "http://example.invalid/test".into(), status: 204 }])?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Connections)?;
    theme::system_fonts(&panel.ctx);
    for label in ["Проверить все", "Проверить доступность"] {
        panel.click(label);
        panel.draw(vec![]);
        let (socket, _) = timeout(Duration::from_secs(3), listener.accept()).await??;
        assert!(panel.app.job.is_none() && panel.app.checks.running());
        panel.click("Профили");
        panel.click("Local");
        assert!(panel.app.editor.is_some());
        drop(socket);
        timeout(Duration::from_secs(3), async {
            while panel.app.checks.running() {
                tokio::task::yield_now().await;
                panel.draw(vec![]);
            }
        }).await?;
        assert!(panel.app.editor.is_some() && panel.app.error.is_none());
        panel.press(Key::Escape, Modifiers::NONE);
        panel.click("Прокси и VPN");
    }
    Ok(())
}

#[tokio::test]
async fn privacy_site_controls_preserve_inherited_filters() -> Result<()> {
    for (width, height, light) in [(850., 560., true), (1200., 700., false)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let base = manager.save("preset", None, json!({
            "name": "Local", "privacy": {"cleanUtm":true, "trackingKeys":["custom_id"]}
        }))?;
        let id = manager.save("profile", None, json!({"name":"Alpha", "presetId":base}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Alpha");
        let initial = panel.app.editor.as_ref().unwrap().revision();
        panel.click("Приватность");
        panel.draw(vec![]);
        assert_eq!(initial, panel.app.editor.as_ref().unwrap().revision());
        panel.click("Как в Chromium");
        panel.click("Русский");
        let pointer = pos2(width * 0.63, height * 0.55);
        for caption in [
            "Отправлять Do Not Track", "Блокировать сторонние cookie", "Геолокация",
            "Камера", "Микрофон", "Скрывать имя профиля", "Отключить аппаратное ускорение",
        ] {
            for _ in 0..12 {
                let output = panel.draw(vec![]);
                if output.shapes.iter().any(|s| match &s.shape {
                    Shape::Text(t) => t.galley.text().starts_with(caption)
                        && s.clip_rect.contains(t.pos + vec2(8., 6.)),
                    _ => false,
                }) {
                    break;
                }
                panel.draw(vec![Event::PointerMoved(pointer), Event::MouseWheel {
                    unit: MouseWheelUnit::Point, delta: vec2(0., -50.), modifiers: Modifiers::NONE,
                }]);
                for _ in 0..15 { panel.draw(vec![]); }
            }
            panel.click(caption);
        }
        panel.click("Сохранить");
        panel.wait_saved().await;
        let privacy = &panel.app.state["config"]["profiles"][id.to_string()]["settings"]["privacy"];
        assert_eq!(privacy["preferredLanguage"], "ru");
        assert_eq!(privacy["trackingKeys"], json!(["custom_id"]));
        for key in ["cleanUtm", "doNotTrack", "blockThirdPartyCookies", "blockLocation",
                    "blockCamera", "blockMicrophone", "hideProfileName", "disableHardwareAcceleration"] {
            assert_eq!(privacy[key], true, "{key}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn switch_startup_overrides_in_native_panel() -> Result<()> {
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let key = manager.save("preset", None, json!({
            "name":"Workspace","windowSize":[1160,740],"startUrls":["http://localhost/"],
            "searchEngine":{"provider":"brave"}
        }))?;
        let id = manager.save("profile", None, json!({"name":"Alpha","presetId":key}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        for off in [true, false] {
            panel.click("Alpha");
            panel.click("Без стартовых адресов");
            panel.click("Приватность");
            panel.click("Системный размер");
            panel.click("Сохранить");
            panel.wait_saved().await;
            let info = manager.profile_startup(id)?;
            assert_eq!(info.preset_id, Some(key));
            assert_eq!(info.search_provider, "brave");
            assert_eq!(info.window_size, (!off).then_some([1160, 740]));
            assert_eq!(info.start_page_count, usize::from(!off));
        }
        panel.click("Alpha");
        let initial = panel.app.editor.as_ref().unwrap().revision();
        panel.click("Изменить список из пресета");
        assert_ne!(initial, panel.app.editor.as_ref().unwrap().revision());
        panel.click("Сохранить");
        panel.wait_saved().await;
        let settings = &panel.app.state["config"]["profiles"][id.to_string()]["settings"];
        assert_eq!(settings["startUrls"], json!(["http://localhost/"]));
    }
    Ok(())
}

#[tokio::test]
async fn bulk_startup_only_changes_the_visible_selection() -> Result<()> {
    for (width, height, light) in [(850., 560., true), (1200., 700., false)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let mut ids = Vec::new();
        for name in ["Team Alpha","Team Beta","Personal"] {
            ids.push(manager.save("profile", None, json!({
                "name":name,"settings":{"windowSize":[1170,730],"startUrls":["https://example.org/"],
                    "privacy":{"cleanUtm":true},"blockedResources":["font"]},
                "organization":{"folder":"Inbox","note":"Note","tags":["A"]}
            }))?);
        }
        let mut panel=Panel::new(&manager, dir.path(),width,height,light,Page::Profiles)?;
        let original=manager.state()?["config"]["profiles"].clone();
        panel.app.query = "Team".into();
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected.len(),2);
        panel.click("При запуске");
        panel.click("Текущий поисковик");
        panel.click("Яндекс");
        panel.click("Текущий размер");
        panel.click("Системный размер");
        panel.click("Текущие адреса");
        panel.click("Без стартовых адресов");
        panel.click("Сохранить");
        panel.wait_saved().await;
        let after=manager.state()?["config"]["profiles"].clone();
        for id in &ids[..2] {
            let info=manager.profile_startup(*id)?;
            assert_eq!(info.search_provider,"yandex");
            assert_eq!(info.window_size,None);
            assert_eq!(info.start_page_count,0);
            let mut expected=original[id.to_string()].clone();
            expected["settings"]["searchEngine"]=json!({"provider":"yandex"});
            expected["settings"]["windowSize"]=Value::Null;
            expected["settings"]["systemWindowSize"]=json!(true);
            expected["settings"]["startUrls"]=json!([]);
            assert_eq!(after[id.to_string()], expected);
        }
        assert_eq!(panel.app.selected.len(), 2);
        if height >= 700. {
            panel.click("При запуске");
            panel.click("Текущий размер");
            panel.click("Указать размер");
            panel.click("Например, 1440");
            panel.draw(vec![Event::Text("1240 × 760".into())]);
            panel.click("Текущие адреса");
            panel.click("Задать список адресов");
            panel.click("По одному адресу");
            panel.draw(vec![Event::Text("https://example.org/tasks".into())]);
            panel.click("Сохранить");
            panel.wait_saved().await;
            for id in &ids[..2] {
                let info = manager.profile_startup(*id)?;
                assert_eq!(info.search_provider,"yandex");
                assert_eq!(info.window_size,Some([1240,760]));
                assert_eq!(info.start_page_count,1);
            }
        }
        assert_eq!(manager.state()?["config"]["profiles"][ids[2].to_string()],original[ids[2].to_string()]);
    }
    Ok(())
}

#[tokio::test]
async fn filter_profiles_by_runtime_and_selenium_owner() -> Result<()> {
    for (width, height, light) in [(850., 560., true), (1200., 700., false)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 3)?;
        let manual = manager.save("profile", None, json!({"name":"Обычное окно"}))?;
        let local = manager.save("profile", None, json!({"name":"Локальный тест"}))?;
        let isolated = manager.save("profile", None, json!({"name":"Гостевой тест","settings":{"runtime":"isolated"}}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        for id in [local, isolated, manual] {
            panel.app.state["sessions"][id.to_string()] = json!({
                "instanceId":Uuid::new_v4(),"tabs":[],"webdriver":id!=manual
            });
        }
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected.len(), 3);
        panel.click("Selenium   2");
        assert_eq!(panel.app.selected, [local, isolated].into_iter().collect());
        panel.click("Все среды");
        panel.click("Изолированные");
        assert_eq!(panel.app.selected, [isolated].into_iter().collect());
        panel.app.state["sessions"] = json!({});
        panel.draw(vec![]);
        assert!(panel.app.selected.is_empty());
        panel.click("Сбросить фильтры");
        panel.click("Все среды");
        panel.click("Локальные");
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected, [manual, local].into_iter().collect());
    }
    Ok(())
}

#[tokio::test]
async fn clean_forms_and_categories_close_without_prompt() -> Result<()> {
    use records::{Kind,Record};
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 1376., 824., false, Page::Profiles)?;
    for kind in [Kind::Proxy, Kind::Tunnel, Kind::Scenario, Kind::Group, Kind::Probes] {
        let record = Record::new(kind,None,&Value::Null);
        panel.app.form = FormState::new(record.revision());
        panel.app.record = Some(record);
        for _ in 0..3 {panel.draw(vec![]);}
        panel.press(Key::Escape,Modifiers::NONE);
        assert!(panel.app.record.is_none(),"{}",kind.fields().2);
    }
    for preset in [false,true] {
        let editor=Editor::new(preset,None,&Value::Null,None);
        panel.app.form=FormState::new(editor.revision());
        panel.app.editor=Some(editor);
        panel.click("Приватность");
        panel.click("Категории трекеров");
        panel.click("Отмена");
        panel.click("Медиа и ресурсы");
        panel.press(Key::Escape,Modifiers::NONE);
        assert!(panel.app.editor.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn style_settings_apply_and_reset() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel=Panel::new(&manager, dir.path(), 1376., 824., false, Page::Settings)?;
    panel.click("CSS-стиль");
    panel.click("Развернуть редактор");
    assert!(panel.app.designer.expanded);
    panel.click("Форматировать");
    panel.press(Key::Escape, Modifiers::NONE);
    assert!(!panel.app.designer.expanded);
    panel.click("Вставить пример");
    panel.click("Применить стиль");
    assert!(panel.app.prefs.styles[0].contains(".primary"));
    assert_eq!(panel.app.designer.palette(&panel.app.prefs).primary,Color32::from_rgb(18,104,88));
    panel.click("Сбросить стиль");
    assert_eq!(panel.app.prefs.styles[0],"");
    Ok(())
}

#[tokio::test]
async fn hiding_logo_persists_without_removing_image() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel=Panel::new(&manager, dir.path(), 1376., 824., false, Page::Settings)?;
    let logo=dir.path().join("launcher-logo.img");
    std::fs::write(&logo,include_bytes!(concat!(env!("OUT_DIR"),"/hutr-48.png")))?;
    panel.click("Фон и логотип");
    for hidden in [true,false] {
        panel.click("Скрыть логотип");
        let prefs:Preferences=serde_json::from_slice(&std::fs::read(&panel.app.path)?)?;
        assert_eq!(prefs.hide_logo,hidden);
        assert!(logo.exists());
    }
    Ok(())
}

#[tokio::test]
async fn isolated_batch_window_mode() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 2)?;
    let ids = ["Guest A", "Guest B"].map(|name| manager.save("profile", None,
        json!({"name":name,"settings":{"runtime":"isolated"}})).unwrap());
    let mut panel=Panel::new(&manager,dir.path(),1200.,700.,false,Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Выбрать все");
    for (mode,enabled) in [("С окном",true),("В фоне",false)] {
        panel.click("При запуске");
        panel.click("Текущий режим запуска");
        panel.click(mode);
        panel.click("Сохранить");
        panel.wait_saved().await;
        for id in ids {
            assert_eq!(manager.profile_startup(id)?.isolated_window,enabled);
        }
    }
    Ok(())
}

#[tokio::test]
async fn isolated_window_setting_round_trip() -> Result<()> {
    for (width, height) in [(850., 560.), (1200., 700.)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, false, 1)?;
        let id = manager.save("profile", None, json!({"name":"Guest QA","settings":{"runtime":"isolated"}}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, false, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        for (caption, enabled, native) in [("Окно Chromium",true,true),("Просмотр Hutr",true,false),("В фоне",false,false)] {
            panel.click("Guest QA");
            panel.click(caption);
            panel.click(if enabled { "Интернет" } else { "Без сети" });
            if native {
                panel.click("Ускорение GPU");
                panel.click("Вложенное окно Weston");
            }
            panel.click("Сохранить");
            panel.wait_saved().await;
            let stored = manager.state()?["config"]["profiles"][id.to_string()]["settings"].clone();
            assert_eq!(stored["isolatedWindow"] == true, enabled);
            assert_eq!(stored["isolatedChromium"] == true, native);
            assert_eq!(stored["isolatedInternet"] == true, enabled);
            assert_eq!(stored["isolatedGpu"] == true, native);
            assert_eq!(stored["isolatedNested"] == true, native);
        }
    }
    Ok(())
}

#[path = "desk_ui.rs"]
mod desk_ui;
