use super::*;
use crate::engine::{DriverCommand, DriverRequest};

#[path = "isolated_services.rs"]
mod services;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires bundled Chromium and graphical Hutr-Runtime"]
async fn local_and_container_window_parity() -> Result<()> {
    use hutr_fingerprint::extensions::{Extension, Library};
    use hutr_core::Bookmark;
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let manager = Manager::open(data.into(), Some(crate::engine::find_chromium()?), false, 1)?;
    let addon = data.join("extension");
    std::fs::create_dir(&addon)?;
    std::fs::write(addon.join("manifest.json"), serde_json::to_vec(&json!({
        "manifest_version":3,"name":"Fixture","version":"1.0","background":{"service_worker":"worker.js"}
    }))?)?;
    std::fs::write(addon.join("worker.js"), "chrome.runtime.onInstalled.addListener(() => chrome.tabs.create({url:chrome.runtime.getURL('fixture.html'),active:false}));")?;
    std::fs::write(addon.join("fixture.html"), "<title>Hutr Fixture MV3</title>")?;
    let mut library = Library::default();
    let extension = Extension::inspect(&addon)?;
    let key = extension.id();
    library.add(extension)?;
    library.replace(data, &Library::default())?;
    let outcome: Result<()> = async {
        for mode in ["local", "isolated"] {
            let guest = mode == "isolated";
            let id = manager.save("profile", None, json!({"name":mode,"settings":{
                "runtime":mode,"isolatedWindow":guest,"isolatedChromium":guest,
                "blockedResources":["font"],"privacy":{"cleanUtm":true,"blockTrackers":true}
            }}))?;
            if guest { eprintln!("Disposable profile {id}"); }
            manager.store.save_bookmark(&Bookmark {id:Uuid::new_v4(), title:"QA".into(),url:"https://example.com/".into(),
                targets:[id].into(),..Default::default()},false)?;
            manager.set_profile_extensions(&[id], &[key])?;
            manager.start_default(id).await?;
            ensure!(manager.state()?["sessions"][id.to_string()]["canDiagnose"] == true);
            manager.open_session_page(id, crate::engine::SessionPage::Diagnostics).await?;
            manager.session(id)?.browser.check_session_ui(mode).await?;
            manager.stop(id).await?;
            if guest {
                let home = data.join("start.html");
                std::fs::write(&home, "<title>Hutr Custom</title>")?;
                hutr_core::homepage::Home::File.save(data, Some(&home))?;
                manager.set_profile_extensions(&[id], &[])?;
                manager.start_default(id).await?;
                let tabs = manager.session(id)?.browser.scenario_tabs().await?;
                ensure!(tabs.iter().any(|t| t["title"] == "Hutr Custom"), "Custom page missing: {tabs:?}");
                ensure!(!tabs.iter().any(|t| t["title"] == "Hutr Fixture MV3"));
                manager.stop(id).await?;
                eprintln!("Custom HTML on offline restart OK");
            }
        }
        Ok(())
    }.await;
    manager.shutdown().await;
    outcome
}

#[tokio::test]
#[ignore = "requires a graphical Hutr-Runtime with Waypipe"]
async fn isolated_chromium_window_and_background() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 1)?;
    let id = manager.save("profile", None, json!({"name":"Window QA","settings":{
        "runtime":"isolated","isolatedWindow":true,"isolatedChromium":true
    }}))?;
    eprintln!("Disposable profile {id}");
    let outcome: Result<()> = async {
        for background in [false, true] {
            let result = if background {
                manager.start(id, true).await?
            } else {
                manager.start_default(id).await?
            };
            ensure!(result["headless"] == background);
            let session = manager.session(id)?;
            let state = manager.state()?;
            let entry = &state["sessions"][id.to_string()];
            ensure!(entry["isolatedChromium"] == !background);
            ensure!(entry["isolatedWindow"] == !background);
            ensure!(entry["route"] == "offline" && entry["isolatedInternet"] == false);
            ensure!(manager.viewer_session(id, session.instance_id).is_err());
            ensure!(session.browser.has_tabs());
            manager.stop(id).await?;
        }
        Ok(())
    }.await;
    manager.shutdown().await;
    outcome
}

#[tokio::test]
#[ignore = "requires a graphical Hutr-Runtime with GPU and public HTTPS"]
async fn isolated_chromium_gpu_and_internet() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 1)?;
    let id = manager.save("profile", None, json!({"name":"Window GPU QA","settings":{
        "runtime":"isolated","isolatedWindow":true,"isolatedChromium":true,
        "isolatedGpu":true,"isolatedInternet":true,"startUrls":["https://example.com/"],
        "privacy":{"preferredLanguage":"de","doNotTrack":true,"blockCamera":true,"blockMicrophone":true,"blockLocation":true}
    }}))?;
    eprintln!("Disposable profile {id}");
    let result: Result<()> = async {
        manager.start_default(id).await?;
        let state = manager.state()?;
        let entry = &state["sessions"][id.to_string()];
        ensure!(entry["isolatedChromium"] == true && entry["isolatedGpu"] == true);
        ensure!(entry["route"] == "direct" && entry["isolatedInternet"] == true);
        manager.session(id)?.browser.check_site_controls().await?;
        eprintln!("Language, Do Not Track, camera, microphone and location restrictions OK");
        ensure!(manager.session(id)?.browser.has_tabs());
        use crate::copilot::actions::Action as Shared;
        use hutr_core::workspace::Options;
        let off = Options::default();
        let on = Options { mcp:true, ..off.clone() };
        ensure!(manager.shared_tabs(id).await.is_err());
        manager.store.set_workspace(id, &off, &on)?;
        let tab = manager.shared_tabs(id).await?.into_iter().find(|t| t.origin == "https://example.com")
            .context("MCP did not list the HTTPS tab")?;
        let state = manager.shared_action(id, &tab, Shared::BrowserSnapshot{}).await?;
        ensure!(state["title"]=="Example Domain");
        let image = manager.shared_action(id, &tab, Shared::BrowserTakeScreenshot{}).await?;
        ensure!(image["image"].as_str().is_some_and(|s|s.len()>100));
        manager.store.set_workspace(id, &on, &off)?;
        ensure!(manager.shared_action(id, &tab, Shared::BrowserSnapshot{}).await.is_err());
        eprintln!("MCP tab, snapshot, screenshot and revocation OK");
        manager.stop(id).await?;
        Ok(())
    }.await;
    manager.shutdown().await;
    result
}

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
    eprintln!("Disposable profile {id}");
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
