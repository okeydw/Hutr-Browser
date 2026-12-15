use super::*;
use crate::engine::{DriverCommand, DriverRequest};

fn color(frame: &Snapshot) -> [u8; 3] {
    let pixels = frame.pixels().unwrap();
    pixels.get_pixel(pixels.width() / 2, pixels.height() / 2).0
}

#[tokio::test]
#[ignore = "requires Hutr-Runtime"]
async fn isolated_viewer_controls_offline_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 1)?;
    let id = manager.save("profile",None,json!({"name":"Offline QA","settings":{"runtime":"isolated","isolatedWindow":true,"windowSize":[2050,1350]}}))?;
    let file = dir.path().join("page.html");
    std::fs::write(
        &file,
        r#"<!doctype html><meta charset="utf-8"><title>Контроль ввода</title>
<style>body{margin:0;height:400vh;background:#bf0000}input{width:280px;height:60px}</style>
<input oninput="document.body.style.background=this.value==='Привет'?'#00bf00':'#bf0000'">
<script>window.onscroll=()=>document.body.style.background='#0000bf'</script>"#,
    )?;
    let result: Result<()> = async {
        manager.start_default(id).await?;
        let session = manager.session(id)?;
        let instance = session.instance_id;
        let view = |target: Option<String>, input: Vec<Input>| {
            manager.isolated_frame(id, instance, target, input)
        };
        ensure!(manager.state()?["sessions"][id.to_string()]["isolatedWindow"] == true);
        ensure!(manager
            .isolated_frame(id, Uuid::new_v4(), None, vec![])
            .await
            .is_err());
        ensure!(view(Some("missing".into()), vec![]).await.is_err());
        let initial = view(None, vec![]).await?;
        let image = initial.pixels()?;
        ensure!(image.width() <= 1920 && image.height() <= 1200);
        let page = manager
            .isolated_tab(id, instance, Action::Open(file))
            .await?
            .unwrap();
        ensure!(page != initial.target);
        let target = Some(page.clone());
        tokio::time::sleep(Duration::from_millis(220)).await;
        let first = view(target.clone(), vec![]).await?;
        ensure!(
            color(&first)[0] > 160 && color(&first)[1] < 20,
            "page {:?}",
            color(&first)
        );
        {
            let _guard = session.operation.lock().await;
            ensure!(view(target.clone(), vec![Input::Text("busy".into())])
                .await
                .is_err());
        }
        view(
            target.clone(),
            vec![
                Input::Button(35., 25., true),
                Input::Button(35., 25., false),
                Input::Text("Привет!".into()),
                Input::Key("Backspace", 8, false),
            ],
        )
        .await?;
        let typed = view(target.clone(), vec![]).await?;
        ensure!(
            color(&typed)[1] > 160 && color(&typed)[0] < 20,
            "input {:?}",
            color(&typed)
        );
        view(target.clone(), vec![Input::Wheel(100., 120., 0., 250.)]).await?;
        tokio::time::sleep(Duration::from_millis(170)).await;
        let scrolled = view(target.clone(), vec![]).await?;
        ensure!(
            color(&scrolled)[2] > 160 && color(&scrolled)[0] < 20,
            "scroll {:?}",
            color(&scrolled)
        );
        ensure!(
            scrolled
                .tabs
                .iter()
                .any(|tab| tab.id == page && tab.title == "Контроль ввода"),
            "отсутствует заголовок {:?}",
            scrolled
                .tabs
                .iter()
                .map(|tab| &tab.title)
                .collect::<Vec<_>>()
        );
        ensure!(scrolled
            .tabs
            .iter()
            .all(|tab| !tab.title.starts_with("data:")));
        manager
            .isolated_tab(id, instance, Action::Select(initial.target.clone()))
            .await?;
        ensure!(view(None, vec![]).await?.target == initial.target);
        ensure!(manager
            .isolated_tab(id, Uuid::new_v4(), Action::Close(page.clone()))
            .await
            .is_err());
        let next = manager
            .isolated_tab(id, instance, Action::Close(initial.target.clone()))
            .await?;
        ensure!(next == target);
        ensure!(view(Some(initial.target), vec![Input::Text("old".into())])
            .await
            .is_err());
        ensure!(manager
            .isolated_tab(id, instance, Action::Close(page))
            .await?
            .is_none());
        ensure!(manager.state()?["sessions"][id.to_string()].is_null());

        manager
            .start_driver(DriverRequest::parse(
                &json!({"capabilities":{"alwaysMatch":{"hutr:profileId":id}}}),
            )?)
            .await?;
        let driver = manager.session(id)?;
        ensure!(view(target, vec![]).await.is_err());
        let original = manager
            .isolated_frame(id, driver.instance_id, None, vec![])
            .await?;
        let owner = driver.webdriver_id.unwrap();
        let second = manager
            .driver_command(owner, DriverCommand::NewWindow { separate: false })
            .await?
            .unwrap();
        let tab = second["handle"].as_str().unwrap().to_owned();
        manager
            .driver_command(owner, DriverCommand::Switch(tab.clone()))
            .await?;
        let follow = manager
            .isolated_frame(
                id,
                driver.instance_id,
                Some(original.target.clone()),
                vec![],
            )
            .await?;
        ensure!(follow.target == tab && follow.tabs.len() == 2);
        for action in [Action::Select(original.target), Action::Close(tab.clone())] {
            ensure!(manager
                .isolated_tab(id, driver.instance_id, action)
                .await
                .is_err());
        }
        ensure!(
            manager
                .driver_command(owner, DriverCommand::Handle)
                .await?
                .unwrap()
                == tab
        );
        ensure!(manager
            .isolated_frame(
                id,
                driver.instance_id,
                None,
                vec![Input::Move(5., 5., false)]
            )
            .await
            .is_err());
        Ok(())
    }
    .await;
    manager.shutdown().await;
    result
}
