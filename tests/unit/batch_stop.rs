use super::*;
use hutr_browser::sdk::{StopState, StopTarget};

#[tokio::test]
async fn selenium_rows_show_owner_and_tab_count_without_stop_action() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Автотест"}))?;
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.app.state["sessions"][id.to_string()] =
            json!({"instanceId":Uuid::new_v4(),"webdriver":true,"tabs":["one","two"]});
        panel.click("Selenium");
        let output = panel.draw(vec![]);
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(labels.iter().any(|label| label.starts_with("2 вкладки")));
        assert!(!labels.contains(&"Стоп"));
        assert!(panel.app.job.is_none());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium"]
async fn single_stop_rejects_stale_launcher_row() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save("profile", None, json!({"name":"Окно"}))?;
    manager.start(id, true).await?;
    let result = async {
        let mut panel = Panel::new(&manager, dir.path(), 1200., 700., false, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        let old = StopTarget::from_state(&panel.app.state, id).unwrap();
        manager.stop(id).await?;
        manager.start(id, true).await?;
        let new = StopTarget::from_state(&manager.state()?, id).unwrap();
        assert_ne!(old, new);
        panel.click("Стоп");
        for _ in 0..100 {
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
            .is_some_and(|s| s.contains("заново")));
        assert_eq!(StopTarget::from_state(&panel.app.state, id), Some(new));
        assert_eq!(StopTarget::from_state(&manager.state()?, id), Some(new));
        panel.click("Стоп");
        panel.wait_saved().await;
        assert!(StopTarget::from_state(&manager.state()?, id).is_none());
        Ok::<_, anyhow::Error>(())
    }
    .await;
    manager.shutdown().await;
    result
}

#[tokio::test]
async fn batch_close_reviews_only_manual_profiles_and_handles_cancellation() -> Result<()> {
    for (width, height, light) in [(850., 560., false), (1200., 700., true)] {
        let dir = tempfile::tempdir()?;
        let manager = Manager::open(dir.path().into(), None, true, 3)?;
        let a = manager.save("profile", None, json!({"name":"Почта"}))?;
        let b = manager.save("profile", None, json!({"name":"Автотест"}))?;
        let c = manager.save("profile", None, json!({"name":"Не запущен"}))?;
        let mut panel = Panel::new(&manager, dir.path(), width, height, light, Page::Profiles)?;
        theme::system_fonts(&panel.ctx);
        panel.app.selected.extend([a, b, c]);
        panel.app.state["sessions"][a.to_string()] =
            json!({"instanceId":Uuid::new_v4(),"webdriver":false});
        panel.app.state["sessions"][b.to_string()] =
            json!({"instanceId":Uuid::new_v4(),"webdriver":true});
        panel.click("Закрыть   ·   1");
        assert!(panel.app.batch_stop.is_some());
        panel.click("Отмена");
        assert!(panel.app.batch_stop.is_none());
        assert_eq!(panel.app.selected.len(), 3);
        assert!(panel.app.job.is_none());
        panel.click("Закрыть   ·   1");
        panel.click("Закрыть профили   ·   1");
        panel.wait_saved().await;
        assert!(panel.app.batch_stop.is_some());
        let output = panel.draw(vec![]);
        assert!(output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Уже закрыт")));
        panel.click("Готово");
        assert!(panel.app.batch_stop.is_none());
        assert!(panel.app.selected.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn batch_close_validates_entire_request_and_preserves_input_order() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let target = StopTarget {
        id: Uuid::new_v4(),
        instance_id: Uuid::new_v4(),
    };
    assert!(StopTarget::from_state(&manager.state()?, target.id).is_none());
    assert!(manager.stop_batch(vec![]).await.is_err());
    let other = StopTarget {
        id: target.id,
        instance_id: Uuid::new_v4(),
    };
    assert!(manager.stop_batch(vec![target, other]).await.is_err());
    let mut group = (0..51)
        .map(|_| StopTarget {
            id: Uuid::new_v4(),
            instance_id: Uuid::new_v4(),
        })
        .collect::<Vec<_>>();
    assert!(manager.stop_batch(group.clone()).await.is_err());
    group.pop();
    let results = manager.stop_batch(group.clone()).await?;
    assert_eq!(results.len(), group.len());
    for (row, item) in results.iter().zip(&group) {
        assert_eq!(row.id, item.id);
        assert_eq!(row.state, StopState::AlreadyClosed);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn batch_close_does_not_close_a_reopened_profile() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 2)?;
    let first = manager.save("profile", None, json!({"name":"Один"}))?;
    let other = manager.save("profile", None, json!({"name":"Два"}))?;
    manager.start(first, true).await?;
    manager.start(other, true).await?;
    let mut panel = Panel::new(&manager, dir.path(), 850., 560., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    panel.app.selected.extend([first, other]);
    panel.click("Закрыть   ·   2");
    let before = StopTarget::from_state(&panel.app.state, first).unwrap();
    manager.stop(first).await?;
    manager.start(first, true).await?;
    panel.app.sync();
    let after = StopTarget::from_state(&panel.app.state, first).unwrap();
    assert_ne!(before, after);
    panel.click("Закрыть профили   ·   2");
    panel.wait_saved().await;
    assert_eq!(
        StopTarget::from_state(&manager.state()?, first),
        Some(after)
    );
    assert!(StopTarget::from_state(&manager.state()?, other).is_none());
    let output = panel.draw(vec![]);
    assert!(output
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Открыт заново")));
    panel.click("Готово");
    manager.stop(first).await?;
    Ok(())
}

#[tokio::test]
async fn batch_close_long_list_keeps_confirmation_visible() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let mut panel = Panel::new(&manager, dir.path(), 850., 560., false, Page::Profiles)?;
    theme::system_fonts(&panel.ctx);
    for n in 0..52 {
        let id = Uuid::new_v4();
        panel.app.selected.insert(id);
        panel.app.state["config"]["profiles"][id.to_string()] =
            json!({"name": "Профиль ".repeat(20)});
        if n < 51 {
            panel.app.state["sessions"][id.to_string()] =
                json!({"instanceId":Uuid::new_v4(),"webdriver":n==50});
        }
    }
    panel.click("Закрыть   ·   50");
    panel.click("Закрыть профили   ·   50");
    panel.wait_saved().await;
    panel.click("Готово");
    assert!(panel.app.batch_stop.is_none());
    Ok(())
}
