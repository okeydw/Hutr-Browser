use super::*;
use desk::Column;

const SCREENS: [(f32, f32, bool); 2] = [(850., 560., true), (1200., 700., false)];

fn visible(panel: &mut Panel, caption: &str) -> bool {
    panel.draw(vec![]);
    panel.draw(vec![]).shapes.iter().any(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == caption => {
            let point = t.pos + t.galley.rect.center().to_vec2();
            s.clip_rect.contains(point)
                && Rect::from_min_size(Pos2::ZERO, panel.screen).contains(point)
        }
        _ => false,
    })
}

fn check_tab_layout(panel: &mut Panel, first_line: &str) {
    panel.draw(vec![]);
    let output = panel.draw(vec![]);
    let rect = |caption: &str| {
        output
            .shapes
            .iter()
            .rev()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().starts_with(caption) => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing: {caption}"))
    };
    let tabs = rect("История");
    let body = rect(first_line);
    assert!(
        body.top() > tabs.bottom(),
        "{first_line}: {body:?}, tabs: {tabs:?}"
    );
}

#[tokio::test]
async fn empty_workspace_import_and_history() -> Result<()> {
    for (width, height, light) in SCREENS {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Управление");
        check_tab_layout(&mut panel, "До 500 локальных");
        panel.click("Рабочий;Офис");
        panel.draw(vec![Event::Paste(
            "Альфа;Отдел;почта|задачи;Проба;;Готово".into(),
        )]);
        panel.click("Проверить");
        assert_eq!(manager.state()?["config"]["profiles"], json!({}));
        panel.click("Создать · 1");
        let state = manager.state()?;
        let profiles = &state["config"]["profiles"];
        assert_eq!(profiles, &panel.app.state["config"]["profiles"]);
        let entries = views::entries(profiles);
        assert_eq!(entries.len(), 1);
        let item = entries[0].1;
        assert_eq!(item["name"], "Альфа");
        assert_eq!(item["organization"]["folder"], "Отдел");
        assert_eq!(item["organization"]["tags"], json!(["почта", "задачи"]));
        assert_eq!(item["workStatus"]["label"], "Готово");
        panel.click("История");
        assert!(visible(&mut panel, "Импорт профиля"));
        panel.click("Закладки");
        assert!(visible(&mut panel, "Добавить закладку"));
        panel.click("Папки");
        panel.click("Закрепить");
        assert!(panel.app.prefs.folder_pins.contains("отдел"));
        panel.click("Отдел");
        assert!(panel.app.library.active());
    }
    Ok(())
}

#[tokio::test]
async fn bookmark_controls_survive_resize_and_tab_switch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Офис"}))?;
    let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.click("Выбрать все");
    panel.click("Управление");
    panel.click("Закладки");
    panel.click("Название закладки");
    panel.draw(vec![Event::Paste("Рабочий календарь".into())]);
    panel.click("https://example.org");
    panel.draw(vec![Event::Paste("https://example.org/calendar".into())]);
    panel.click("Отмеченные · 1");
    panel.screen = vec2(850., 560.);
    check_tab_layout(&mut panel, "Ссылки на стартовой");
    panel.click("Добавить закладку");
    let links = manager.store.bookmarks(None)?;
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].targets, std::collections::BTreeSet::from([id]));
    assert_eq!(links[0].url, "https://example.org/calendar");
    panel.click("История");
    check_tab_layout(&mut panel, "Запусков ·");
    panel.click("Закладки");
    panel.click("Рабочий календарь");
    panel.click("Удалить закладку");
    assert!(manager.store.bookmarks(None)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn selected_profiles_receive_and_clear_status() -> Result<()> {
    for (width, height, light) in SCREENS {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        let a = manager.save("profile", None, json!({"name":"Alpha"}))?;
        let b = manager.save("profile", None, json!({"name":"Beta"}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Выбрать все");
        assert_eq!(panel.app.selected.len(), 2);
        panel.click("Управление");
        panel.click("Статусы");
        panel.click("Готово");
        panel.click("Назначить статус");
        let state = manager.state()?;
        for id in [a, b] {
            let status = &state["config"]["profiles"][id.to_string()]["workStatus"];
            assert_eq!(status, &json!({"label":"Готово","color":1}));
            assert_eq!(
                status,
                &panel.app.state["config"]["profiles"][id.to_string()]["workStatus"]
            );
        }
        panel.click("Снять статус");
        let state = manager.state()?;
        for id in [a, b] {
            assert!(state["config"]["profiles"][id.to_string()]["workStatus"].is_null());
        }
    }
    Ok(())
}

#[tokio::test]
async fn column_choices_persist_and_reset() -> Result<()> {
    for (width, height, light) in SCREENS {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 1)?;
        manager.save(
            "profile",
            None,
            json!({"name":"Alpha","organization":{"folder":"Отдел"}}),
        )?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.click("Управление");
        check_tab_layout(&mut panel, "Выберите два поля");
        panel.click("Среда");
        panel.click("Папка");
        panel.click("Поменять местами");
        panel.click("Закрыть");
        let saved: Preferences = serde_json::from_slice(&std::fs::read(&panel.app.path)?)?;
        assert!(saved.columns.0 == [Column::Preset, Column::Folder]);
        if width == 1200. {
            assert!(visible(&mut panel, "Папка"));
            assert!(visible(&mut panel, "Отдел"));
        }
        panel.click("Управление");
        panel.click("Импорт");
        assert!(visible(&mut panel, "Список имён"));
        panel.click("Колонки");
        panel.click("По умолчанию");
        let saved: Preferences = serde_json::from_slice(&std::fs::read(&panel.app.path)?)?;
        assert!(saved.columns == desk::Columns::default());
    }
    Ok(())
}
