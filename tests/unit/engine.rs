use super::*;

impl Browser {
    pub(crate) async fn check_relay_blocked(&self, url: &str) -> Result<()> {
        let tab = self.tab(None).await?;
        let script = format!("fetch({}, {{cache:'no-store'}}).then(async r=>r.status===503 && (await r.text()).includes('waiting for proxy'))", json!(url));
        ensure!(self.eval(&tab, &script, None).await? == true, "Gateway did not block the request");
        Ok(())
    }

    pub(crate) async fn check_relay_page(&self, url: &str, title: &str) -> Result<()> {
        let tab = self.tab(None).await?;
        self.perform_navigation(&tab, Navigation::Get(url.into()), PageLoadStrategy::Normal, Duration::from_secs(10)).await?;
        let actual = self.eval(&tab, "document.title", None).await?;
        ensure!(actual == title, "Expected {title}, got {actual}");
        Ok(())
    }

    pub(crate) async fn keeper_exchange(&self, id: uuid::Uuid, finish: bool) -> Result<()> {
        let url = format!("chrome-extension://{}/start.html", hutr_core::constants::SESSION_EXTENSION_ID);
        let start = self.matching_windows(Some(&url)).await?.into_iter().next().context("Start page missing")?;
        let page = self.tab(Some(&start)).await?;
        let worker = include_str!("../../web/session/keeper-worker.js");
        let helpers = &worker[worker.find("async function keeperPost").unwrap()..worker.find("async function keeperFinish").unwrap()];
        let script = format!(r#"(async()=>{{
            {helpers}
            const config = await keeperConnect(), id = '{id}', origin = 'https://example.test';
            if (!{finish}) {{
                await keeperPost(config, 'prompt', {{id, origin, fields:'login', action:'fill'}});
                return (await (await keeperPost(config, 'result', id)).json()).waiting;
            }}
            const reply = await (await keeperPost(config, 'result', id)).json();
            const additionalData = new TextEncoder().encode(id + '|' + origin);
            const bytes = await crypto.subtle.decrypt({{name:'AES-GCM', iv:keeperDecode(reply.iv), additionalData}},
                config.key, keeperDecode(reply.data));
            const [user, pass] = JSON.parse(new TextDecoder().decode(bytes));
            try {{ await keeperPost(config, 'result', id); return false; }}
            catch (e) {{ return e.message === '410' && user === 'sample-user' && pass === 'sample-pass'; }}
        }})()"#);
        ensure!(self.eval(&page, &script, None).await? == true, "KeePass exchange failed");
        Ok(())
    }

    pub(crate) async fn check_site_controls(&self) -> Result<()> {
        let session = self.tab(None).await?;
        let prefs = self.eval(&session, "Promise.all([navigator.language,navigator.doNotTrack,...['camera','microphone','geolocation'].map(async name=>(await navigator.permissions.query({name})).state)])", None).await?;
        ensure!(prefs == json!(["de","1","denied","denied","denied"]), "Настройки Chromium {prefs}");
        Ok(())
    }

    pub(crate) async fn check_session_ui(&self, label: &str) -> Result<()> {
        let url = format!("chrome-extension://{}/start.html", hutr_core::constants::SESSION_EXTENSION_ID);
        let start = self.matching_windows(Some(&url)).await?.into_iter().next().context("Start page missing")?;
        let page = self.tab(Some(&start)).await?;
        timeout(Duration::from_secs(10), async {
            loop {
                let ready = self.eval(&page, "document.querySelector('#query') && document.querySelector('#bookmarks a')?.textContent === 'QA' && document.querySelector('#profile').textContent", None).await?;
                if ready == label { break; }
                sleep(Duration::from_millis(100)).await;
            }
            Ok::<_, anyhow::Error>(())
        }).await.context("Start page or bookmark missing")??;
        let diagnostics = self.open_session_page(SessionPage::Diagnostics).await?;
        ensure!(self.open_session_page(SessionPage::Diagnostics).await? == diagnostics);
        let tab = self.tab(Some(&diagnostics)).await?;
        let report = timeout(Duration::from_secs(15), async {
            loop {
                let summary = self.eval(&tab, "document.querySelector('#run:enabled') && [document.querySelector('#profile').textContent, document.querySelector('#summary').textContent, document.querySelectorAll('.fail').length]", None).await?;
                if summary.is_array() { return Ok::<_, anyhow::Error>(summary); }
                sleep(Duration::from_millis(100)).await;
            }
        }).await.context("Diagnostics did not finish")??;
        ensure!(report == json!([label,"Пройдено 7 из 7",0]), "{report}");
        ensure!(self.matching_windows(Some(&url)).await?.contains(&start));
        eprintln!("{label}: start, bookmarks, diagnostics 7/7 and reuse OK");
        timeout(Duration::from_secs(10), async {
            loop {
                if self.page_targets().await?.iter().any(|t| t["title"] == "Hutr Fixture MV3") {
                    return Ok::<_, anyhow::Error>(());
                }
                sleep(Duration::from_millis(100)).await;
            }
        }).await.context("User extension failed to start")??;
        eprintln!("{label}: assigned MV3 extension OK");
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires bundled Chromium"]
async fn local_site_preferences_apply_in_chromium() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/", server.local_addr()?);
    let service = tokio::spawn(async move {
        let app = axum::Router::new().route("/", axum::routing::get(|| async { "Hutr local fixture" }));
        let _ = axum::serve(server,app).await;
    });
    let settings = ProfileSettings {
        privacy: Some(serde_json::from_value(json!({"preferredLanguage":"de","doNotTrack":true,
            "blockCamera":true,"blockMicrophone":true,"blockLocation":true}))?),
        ..Default::default()
    };
    let browser = Browser::start(&find_chromium()?, &temp.path().join("profile"), temp.path(), &settings, None, true).await?;
    let result = async {
        let tab = browser.tab(None).await?;
        browser.perform_navigation(&tab,Navigation::Get(url),PageLoadStrategy::Normal,Duration::from_secs(8)).await?;
        let prefs = browser.eval(&tab, "Promise.all([navigator.language,navigator.doNotTrack,...['camera','microphone','geolocation'].map(async name=>(await navigator.permissions.query({name})).state)])", None).await?;
        ensure!(prefs == json!(["de","1","denied","denied","denied"]), "Настройки Chromium {prefs}");
        Ok::<_,anyhow::Error>(())
    }.await;
    browser.stop().await;
    service.abort();
    result
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn graphics_emulation_in_blank_frames_and_blob_workers() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/", listener.local_addr()?);
    let server = tokio::spawn(async move {
        let page = axum::Router::new().route("/", axum::routing::get(|| async {
            axum::response::Html("<!doctype html><body>Hutr graphics fixture</body>")
        }));
        let _ = axum::serve(listener, page).await;
    });
    let settings = ProfileSettings {
        emulation: Some(Emulation {
            gpu_renderer: Some("Hutr fixture renderer".into()),
            color_scheme: Some("dark".into()),
            disable_webgpu: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let browser = Browser::start(&find_chromium()?, &temp.path().join("profile"), temp.path(), &settings, None, true).await?;
    let result = async {
        let tab = browser.tab(None).await?;
        browser.perform_navigation(&tab, Navigation::Get(url), PageLoadStrategy::Normal, Duration::from_secs(8)).await?;
        let actual = browser.eval(&tab, r#"(async () => {
            function renderer(canvas) {
                const gl = canvas.getContext('webgl2');
                return gl?.getParameter(gl.getExtension('WEBGL_debug_renderer_info').UNMASKED_RENDERER_WEBGL);
            }
            const frame = document.body.appendChild(document.createElement('iframe'));
            const child = frame.contentWindow;
            const documentRenderer = renderer(document.createElement('canvas'));
            const frameRenderer = renderer(child.document.createElement('canvas'));
            const source = `${renderer.toString()};
                function adapterCanBeConstructed() {
                    if (typeof GPUAdapter !== 'function') return false;
                    try { new GPUAdapter(); return true; }
                    catch (error) { if (error instanceof TypeError) return false; throw error; }
                }
                postMessage([renderer(new OffscreenCanvas(8, 8)), 'gpu' in navigator, adapterCanBeConstructed()]);`;
            const url = URL.createObjectURL(new Blob([source], {type:'text/javascript'}));
            const worker = new child.Worker(url);
            const workerResult = await new Promise((resolve, reject) => {
                const deadline = setTimeout(() => reject(Error('Worker did not respond')), 5000);
                worker.onmessage = event => { clearTimeout(deadline); resolve(event.data); };
                worker.onerror = event => { clearTimeout(deadline); reject(Error(event.message)); };
            }).finally(() => { worker.terminate(); URL.revokeObjectURL(url); });
            return [hutr_emulation_config.disableWebgpu, hutr_emulation_config.colorScheme,
                matchMedia('(prefers-color-scheme: dark)').matches, 'gpu' in navigator,
                'gpu' in child.navigator, typeof GPUAdapter, typeof child.GPUAdapter,
                documentRenderer, frameRenderer, workerResult];
        })()"#, None).await?;
        assert_eq!(actual, json!([true, "dark", true, false, false, "undefined", "undefined", "Hutr fixture renderer",
            "Hutr fixture renderer", ["Hutr fixture renderer", false, false]]));
        Ok::<_, anyhow::Error>(())
    }.await;
    browser.stop().await;
    server.abort();
    result
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn extension_enabled_then_disabled() -> Result<()> {
    let temp=tempfile::tempdir()?;
    let plugin=temp.path().join("Test extension");
    std::fs::create_dir(&plugin)?;
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url=format!("http://{}/",listener.local_addr()?);
    let server=tokio::spawn(async move {
        let app=axum::Router::new().route("/", axum::routing::get(|| async {axum::response::Html("<body>Hutr local fixture</body>")}));
        let _=axum::serve(listener,app).await;
    });
    std::fs::write(plugin.join("manifest.json"),serde_json::to_vec(&json!({
        "name":"Hutr CSS fixture","version":"1.0","manifest_version":3,
        "content_scripts":[{"matches":["http://127.0.0.1/*"],"css":["local.css"]}]
    }))?)?;
    std::fs::write(plugin.join("local.css"),"body { color: rgb(40, 75, 110) !important; }")?;
    let mut library=hutr_fingerprint::extensions::Library::default();
    let id=uuid::Uuid::new_v4();
    library.add(hutr_fingerprint::extensions::Extension::inspect(&plugin)?)?;
    let profile=temp.path().join("profile");
    for enabled in [true,false] {
        if enabled {library.0[0].profiles.insert(id);} else {library.0[0].profiles.clear();}
        let selected=library.enabled(id)?;
        let lock=Browser::lock_profile(&profile)?;
        let browser=Browser::start_locked(&find_chromium()?,&profile,lock,temp.path(),&ProfileSettings::default(),&selected,None,true).await?;
        let result=async {
            let session=browser.tab(None).await?;
            let limit=Duration::from_secs(8);
            browser.perform_navigation(&session,Navigation::Get(url.clone()),PageLoadStrategy::Normal,limit).await?;
            let color=browser.eval(&session,"getComputedStyle(document.body).color",None).await?;
            ensure!((color=="rgb(40, 75, 110)")==enabled,"enabled={enabled}, got {color}");
            Ok::<_,anyhow::Error>(())
        }.await;
        browser.stop().await;
        result?;
    }
    server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn diagnostics_reuses_tab_and_preserves_start_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let settings = ProfileSettings {
        name: "Локальный тест".into(),
        privacy: Some(serde_json::from_value(json!({"cleanUtm":true,"cleanClickIds":true,"doNotTrack":true}))?),
        ..Default::default()
    };
    let browser = Browser::start(&find_chromium()?, &dir.path().join("profile"), dir.path(), &settings, None, true).await?;
    let result = async {
        let start = browser.current_window().await?;
        let initial = browser.tab(Some(&start)).await?;
        let before = browser.window_handles().await?.len();
        let target = browser.open_session_page(SessionPage::Diagnostics).await?;
        ensure!(target != start && browser.open_session_page(SessionPage::Diagnostics).await? == target);
        ensure!(browser.window_handles().await?.len() == before + 1);
        ensure!(browser.tab(None).await? == initial);
        ensure!(browser.eval(&initial, "location.href", None).await? == "about:blank");
        let tab = browser.tab(Some(&target)).await?;
        for repeat in [false, true] {
            if repeat {
                let busy = browser.eval(&tab, "(() => {const button = document.querySelector('#run'); button.click(); return button.disabled && document.querySelector('#save').disabled})()", None).await?;
                ensure!(busy == true, "Кнопки активны во время повторной проверки");
            }
            let summary = timeout(Duration::from_secs(10), async {
                loop {
                    if let Ok(value) = browser.eval(&tab, "document.querySelector('#run:enabled') && [document.querySelector('#profile').textContent, document.querySelector('#summary').textContent, [...document.querySelectorAll('.fail')].map(e=>e.parentNode.textContent)]", None).await {
                        if value.is_array() { return value; }
                    }
                    sleep(Duration::from_millis(100)).await;
                }
            }).await.context("Не дождались локальной диагностики")?;
            ensure!(summary == json!([settings.name,"Пройдено 7 из 7",[]]), "{summary}");
        }
        browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
            "width":1152, "height":920, "deviceScaleFactor":1, "mobile":false
        })).await?;
        let signals = browser.cdp.call(Some(&tab), "Runtime.evaluate", json!({
            "expression": include_str!("diagnostic_signals.js"), "awaitPromise":true, "returnByValue":true, "userGesture":true
        })).await?;
        ensure!(signals["result"]["value"] == true, "Ошибка проверки сигналов. {signals}");
        if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
            use base64::{engine::general_purpose::STANDARD, Engine};
            std::fs::write("target/diagnostics-preview.png", STANDARD.decode(browser.screenshot(&tab).await?)?)?;
        }
        for width in [390, 320] {
            browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
                "width":width, "height":850, "deviceScaleFactor":1, "mobile":false
            })).await?;
            ensure!(browser.eval(&tab, "document.documentElement.scrollWidth <= innerWidth", None).await? == true,
                "Панель диагностики выходит за границы окна на ширине {width}");
            let errors = browser.eval(&tab, include_str!("button_layout.js"), None).await?;
            ensure!(errors == json!([]), "Кнопки диагностики при ширине {width}: {errors}");
        }
        let cleanup = browser.eval(&tab, "window.finishSignalTest()", None).await?;
        ensure!(cleanup == true, "Проверка устройств продолжилась после остановки. {cleanup}");
        let page=dir.path().join("custom page.html");
        std::fs::write(&page,"<!doctype html><meta charset=utf-8><title>Старт</title>")?;
        hutr_core::homepage::Home::File.save(dir.path(),Some(&page))?;
        let url=hutr_core::homepage::Home::read(dir.path()).url(dir.path()).unwrap();
        browser.open_start_page(Some(&url)).await?;
        timeout(Duration::from_secs(8), async {
            while browser.eval(&initial, "document.title === 'Старт' && location.protocol === 'file:' && !window.chrome?.runtime?.id", None).await.ok() != Some(json!(true)) {
                sleep(Duration::from_millis(75)).await;
            }
        }).await.context("Не открылась пользовательская страница")?;
        Ok::<_, anyhow::Error>(())
    }.await;
    browser.stop().await;
    result
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn session_toolbar_respects_unpin() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let profile = directory.path().join("profile");
    let settings = ProfileSettings { name:"Проверка панели".into(), ..Default::default() };
    let engine = find_chromium()?;
    for expected in [true, false] {
        let browser = Browser::start(&engine, &profile, directory.path(), &settings, None, true).await?;
        let checked = async {
            browser.open_start_page(None).await?;
            let tab = browser.tab(None).await?;
            let result = timeout(Duration::from_secs(8), async {
                loop {
                    if let Ok(value) = browser.eval(&tab, "chrome.action.getUserSettings().then(s=>s.isOnToolbar)", None).await {
                        if let Some(pinned) = value.as_bool() { return pinned; }
                    }
                    sleep(Duration::from_millis(100)).await;
                }
            }).await.context("Не удалось прочитать состояние кнопки расширения")?;
            ensure!(result == expected, "Состояние кнопки профиля {result}, ожидалось {expected}");
            browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
                "width":1152,"height":720,"deviceScaleFactor":1,"mobile":false
            })).await?;
            let full = browser.eval(&tab, r#"document.fonts.ready.then(() =>
                location.pathname === '/start.html' &&
                Math.abs(document.querySelector('.landscape').getBoundingClientRect().bottom - innerHeight) < 1 &&
                !document.querySelector('footer, a[href="media.html"]'))"#, None).await?;
            ensure!(full == true, "Проверьте нижнюю границу стартовой страницы");
            if expected && std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
                use base64::{engine::general_purpose::STANDARD, Engine};
                std::fs::write("target/hutr-start-current.png", STANDARD.decode(browser.screenshot(&tab).await?)?)?;
                let new_tab = browser.cdp.call(None,"Target.createTarget",json!({"url":"chrome://newtab/"})).await?;
                let id = new_tab["targetId"].as_str().context("Нет новой вкладки")?;
                let session = browser.tab(Some(id)).await?;
                sleep(Duration::from_millis(1200)).await;
                std::fs::write("target/hutr-chromium-newtab.png", STANDARD.decode(browser.screenshot(&session).await?)?)?;
                browser.cdp.call(None,"Target.closeTarget",json!({"targetId":id})).await?;
            }
            let popup = browser.eval(&tab, "chrome.runtime.getURL('popup.html')", None).await?;
            browser.cdp.call(Some(&tab), "Page.navigate", json!({"url":popup})).await?;
            timeout(Duration::from_secs(8), async {
                while browser.eval(&tab, "document.querySelector('#profile')?.textContent", None).await.ok() != Some(json!(settings.name)) {
                    sleep(Duration::from_millis(100)).await;
                }
            }).await.context("Popup не показал имя профиля")?;
            browser.eval(&tab, "document.querySelector('[data-page=\"chrome://settings/content/camera\"]').click(); true", None).await?;
            timeout(Duration::from_secs(8), async {
                loop {
                    let reply = browser.cdp.call(None, "Target.getTargets", json!({})).await?;
                    if reply["targetInfos"].as_array().is_some_and(|items| items.iter().any(|item| item["url"] == "chrome://settings/content/camera")) {
                        return Ok::<_, anyhow::Error>(());
                    }
                    sleep(Duration::from_millis(100)).await;
                }
            }).await.context("Не открылась вкладка разрешений камеры")??;
            Ok::<_, anyhow::Error>(())
        }.await;
        browser.stop().await;
        checked?;
        if expected {
            let file = profile.join("Default").join("Preferences");
            let mut prefs: Value = serde_json::from_slice(&std::fs::read(&file)?)?;
            prefs["extensions"]["pinned_extensions"] = json!([]);
            std::fs::write(file, serde_json::to_vec(&prefs)?)?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn isolated_start_reports_launcher_diagnostic() -> Result<()> {
    #[cfg(windows)]
    let command = {
        let mut child = std::process::Command::new("cmd.exe");
        child.args(["/d", "/c", "echo Hutr isolated session: Profile already running 1>&2"]);
        child
    };
    #[cfg(unix)]
    let command = {
        let mut child = std::process::Command::new("/bin/sh");
        child.args(["-c", "exec 1>&-; echo 'Hutr isolated session: Profile already running' >&2"]);
        child
    };
    let directory = tempfile::tempdir()?;
    let result = Browser::start_isolated(command, directory.path(), directory.path(), &ProfileSettings::default()).await;
    let message = result.err().context("Тестовый процесс неожиданно открыл браузер")?.to_string();
    assert_eq!(message, "Hutr isolated session: Profile already running");
    Ok(())
}

#[tokio::test]
async fn launcher_diagnostics_keeps_only_last_bounded_message() {
    let mut bytes = b"Hutr isolated session: first\r\n".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', 1024 * 1024));
    bytes.extend_from_slice(b"Hutr isolated session: ignored\nHutr isolated session: second\x1b");
    bytes.extend(std::iter::repeat_n(b'z', 1024));
    bytes.extend_from_slice(b"\nChromium log");
    let (sender, latest) = watch::channel(None);
    launcher_diagnostics(bytes.as_slice(), sender).await;
    let value = latest.borrow();
    let message = value.as_ref().unwrap();
    assert!(message.starts_with("Hutr isolated session: secondz"));
    assert!(message.len() <= 512);
}

#[tokio::test]
async fn pipe_preserves_frames_and_discards_partial_responses() -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (input, mut peer_output) = tokio::io::duplex(128);
    let (output, peer_input) = tokio::io::duplex(128);
    let cdp = pipe_channel(input, output);
    let mut events = cdp.events.subscribe();
    let mut peer_input = BufReader::new(peer_input);
    let peer = async {
        let mut buffer = Vec::new();
        peer_input.read_until(0, &mut buffer).await?;
        peer_output.write_all(b"{\"id\":1,").await?;
        peer_output.write_all(b"\"result\":{\"ok\":true}}\0{\"method\":\"Page.loadEventFired\"}\0").await?;
        buffer.clear();
        peer_input.read_until(0, &mut buffer).await?;
        peer_output.write_all(b"{\"id\":2,\"result\":{}}").await?;
        peer_output.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    let client = async {
        assert_eq!(cdp.call(None, "Browser.getVersion", json!({})).await?, json!({"ok":true}));
        assert_eq!(events.recv().await?["method"], "Page.loadEventFired");
        assert!(cdp.call(None, "Target.getTargets", json!({})).await.is_err());
        assert!(cdp.pending.lock().unwrap().is_empty());
        assert!(*cdp.closed.borrow());
        Ok::<_, anyhow::Error>(())
    };
    timeout(Duration::from_secs(2), async { tokio::try_join!(peer, client) }).await??;
    Ok(())
}

#[tokio::test]
async fn cancelled_cdp_call_releases_pending_entry() -> Result<()> {
    let (cdp, mut outgoing) = Cdp::channel();
    {
        let request = cdp.call(None, "Browser.getVersion", json!({}));
        tokio::pin!(request);
        tokio::select! {
            _ = &mut request => panic!("Запрос завершился без ответа"),
            frame = outgoing.recv() => assert_eq!(frame.unwrap().last(), Some(&0)),
        }
        assert_eq!(cdp.pending.lock().unwrap().len(), 1);
    }
    assert!(cdp.pending.lock().unwrap().is_empty());
    Ok(())
}

#[test]
fn geolocation_limits() -> Result<()> {
    for options in [json!({"accuracy":-1}), json!({"altitudeAccuracy":-0.1}),
                    json!({"speed":-1}), json!({"heading":360}), json!({"heading":-1})] {
        let settings: ProfileSettings = serde_json::from_value(json!({"emulation":{
            "coordinates":[0,0],"geolocationOptions":options
        }}))?;
        assert!(settings.validate().is_err(), "{options}");
    }
    let incomplete: ProfileSettings = serde_json::from_value(json!({"emulation":{"geolocationOptions":{"accuracy":0}}}))?;
    assert!(incomplete.validate().is_err());
    for denied in ["https://example.test", "https://example.test/path"] {
        let settings: ProfileSettings = serde_json::from_value(json!({"emulation":{
            "geolocationOrigins":["https://example.test"],"geolocationDeniedOrigins":[denied]
        }}))?;
        assert!(settings.validate().is_err());
    }
    let denied_only: ProfileSettings = serde_json::from_value(json!({"emulation":{
        "geolocationDeniedOrigins":["https://example.test"]
    }}))?;
    denied_only.validate()?;
    Ok(())
}

#[tokio::test]
async fn pending_tab_does_not_block_another_tab() -> Result<()> {
    let (cdp, mut outgoing) = Cdp::channel();
    let browser = Browser { cdp: cdp.clone(), child: AsyncMutex::new(None), tabs: Default::default(), driver_input: Default::default(),
        viewer_tabs: None,
        errors: Default::default(), driver_tab: Default::default(), driver_uploads: Default::default(), driver_frame: Default::default(), driver_timeouts: Default::default(),
        driver_context: None, tab_changes: watch::Sender::new(()), profile_lock: Mutex::new(None) };
    browser.watch_tabs(Emulation { reduced_motion: true, ..Default::default() }, true);
    timeout(Duration::from_secs(3), async {
        for name in ["slow", "ready"] {
            cdp.receive(json!({"method":"Target.attachedToTarget","params":{"sessionId":name,"targetInfo":{"targetId":name}}}));
        }
        let mut delayed = None;
        for _ in 0..3 {
            let frame = outgoing.recv().await.context("CDP closed")?;
            let request: Value = serde_json::from_slice(&frame[..frame.len() - 1])?;
            if request["sessionId"] == "slow" {
                delayed = Some(request["id"].clone());
            } else {
                cdp.receive(json!({"id":request["id"],"result":{}}));
            }
        }
        assert_eq!(browser.tab(Some("ready")).await?, "ready");
        cdp.receive(json!({"method":"Target.detachedFromTarget","params":{"sessionId":"slow"}}));
        while !cdp.pending.lock().unwrap().is_empty() { tokio::task::yield_now().await; }
        cdp.receive(json!({"id":delayed.unwrap(),"result":{}}));
        assert_eq!(browser.tabs(), ["ready"]);
        Ok::<_, anyhow::Error>(())
    }).await??;
    Ok(())
}

#[tokio::test]
#[ignore = "requires HUTR_CHROMIUM"]
async fn geolocation_from_preset() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let binary = find_chromium()?;
    let mut origins = Vec::new();
    for _ in 0..2 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        origins.push(format!("http://{}", listener.local_addr()?));
        tokio::spawn(async move {
            let app = axum::Router::new().route("/", axum::routing::get(|| async { "Hutr position test" }));
            let _ = axum::serve(listener, app).await;
        });
    }
    let profile: hutr_core::model::Profile = serde_json::from_value(json!({"name":"Geolocation"}))?;
    let position = "new Promise((resolve,reject) => navigator.geolocation.getCurrentPosition(p => resolve(p.coords.toJSON()), e => reject(e.message), {timeout:5000}))";
    let permission = "navigator.permissions.query({name:'geolocation'}).then(p => p.state)";
    for legacy in [false, true] {
        let mut preset = json!({"emulation":{"coordinates":[51.25,-0.5],"geolocationOrigins":[origins[0]]}});
        if !legacy {
            preset["emulation"]["geolocationOptions"] = json!({"accuracy":2.5,"altitude":-3.5,"altitudeAccuracy":1.5,"speed":4.5,"heading":0});
        }
        let settings = ProfileSettings::resolve(&profile, Some(&serde_json::from_value(preset)?));
        settings.validate()?;
        let browser = Browser::start(&binary, &temp.path().join("profile"), temp.path(), &settings, None, true).await?;
        browser.driver_command(DriverCommand::Navigate(Navigation::Get(origins[1].clone()))).await?;
        let session = browser.tab(Some(&browser.current_window().await?)).await?;
        assert_ne!(browser.eval(&session, permission, None).await?, "granted");
        browser.driver_command(DriverCommand::Navigate(Navigation::Get(origins[0].clone()))).await?;
        let sample = browser.eval(&session, position, None).await?;
        assert_eq!(sample["latitude"], 51.25);
        assert_eq!(sample["longitude"], -0.5);
        assert_eq!(sample["accuracy"].as_f64(), Some(if legacy { 100.0 } else { 2.5 }));
        if !legacy {
            assert_eq!(sample["altitude"], -3.5);
            assert_eq!(sample["altitudeAccuracy"], 1.5);
            assert_eq!(sample["speed"], 4.5);
            assert_eq!(sample["heading"].as_f64(), Some(0.0));
            browser.cdp.call(None, "Browser.setPermission", json!({
                "permission":{"name":"geolocation"},"setting":"denied","origin":origins[0]
            })).await?;
            let target = browser.cdp.call(None, "Target.createTarget", json!({"url":"about:blank"})).await?;
            let id = target["targetId"].as_str().unwrap();
            let new_session = browser.tab(Some(id)).await?;
            browser.navigate(Some(id), &origins[0]).await?;
            timeout(Duration::from_secs(8), async {
                while browser.eval(&new_session, "location.origin", None).await.ok() != Some(json!(origins[0])) {
                    sleep(Duration::from_millis(40)).await;
                }
            }).await?;
            assert_eq!(browser.eval(&new_session, permission, None).await?, "denied");
        }
        browser.stop().await;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires HUTR_CHROMIUM"]
async fn bluetooth_from_preset() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let preset: ProfileSettings = serde_json::from_value(json!({"emulation":{"bluetoothDevices":[{
        "address":"02:00:00:00:00:01","name":"Hutr battery",
        "services":{"0000180f-0000-1000-8000-00805f9b34fb":{"00002a19-0000-1000-8000-00805f9b34fb":[87]}}
    }]}}))?;
    let profile: hutr_core::model::Profile = serde_json::from_value(json!({"name":"Bluetooth"}))?;
    let settings = ProfileSettings::resolve(&profile, Some(&preset));
    settings.validate()?;
    let browser = Browser::start(&find_chromium()?, &temp.path().join("profile"), temp.path(), &settings, None, true).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move {
        let app = axum::Router::new().route("/", axum::routing::get(|| async { "Hutr Bluetooth test" }));
        let _ = axum::serve(listener, app).await;
    });
    browser.navigate(None, &origin).await?;
    let session = browser.tab(None).await?;
    timeout(Duration::from_secs(8), async {
        while browser.eval(&session, "location.origin", None).await.ok() != Some(json!(origin)) {
            sleep(Duration::from_millis(50)).await;
        }
    }).await?;
    browser.cdp.call(Some(&session), "DeviceAccess.enable", json!({})).await?;
    let mut events = browser.cdp.events.subscribe();
    let read = browser.cdp.call(Some(&session), "Runtime.evaluate", json!({
        "userGesture":true,"awaitPromise":true,"returnByValue":true,
        "expression":r#"(async () => {
                const device = await navigator.bluetooth.requestDevice({filters:[{services:['battery_service']}]});
                const server = await device.gatt.connect();
                const service = await server.getPrimaryService('battery_service');
                const charge = await service.getCharacteristic('battery_level');
                return [device.name, (await charge.readValue()).getUint8(0)];
            })()"#
    }));
    let choose = async {
        loop {
            let event = events.recv().await?;
            if event["method"] != "DeviceAccess.deviceRequestPrompted" { continue; }
            let params = &event["params"];
            if let Some(device) = params["devices"].as_array().and_then(|list| list.iter().find(|d| d["id"] == "02:00:00:00:00:01")) {
                browser.cdp.call(Some(&session), "DeviceAccess.selectPrompt", json!({"id":params["id"], "deviceId":device["id"]})).await?;
                return Ok::<(), anyhow::Error>(());
            }
        }
    };
    let read = async {
        let result = read.await?;
        ensure!(result["result"]["value"] == json!(["Hutr battery",87]), "Неверные данные Bluetooth: {result}");
        Ok::<(), anyhow::Error>(())
    };
    timeout(Duration::from_secs(15), async { tokio::try_join!(choose, read) }).await??;
    browser.stop().await;
    Ok(())
}

fn write_media_fixture(media: &Path) -> Result<()> {
    std::fs::create_dir(media)?;
    let mut frame = b"YUV4MPEG2 W320 H240 F30:1 Ip A1:1 C420\nFRAME\n".to_vec();
    frame.extend(std::iter::repeat_n(81, 320 * 240));
    frame.extend(std::iter::repeat_n(90, 160 * 120));
    frame.extend(std::iter::repeat_n(240, 160 * 120));
    std::fs::write(media.join("red.y4m"), frame)?;
    let tone: Vec<u8> = (0..48000).flat_map(|i| {
        let phase = i as f64 * 750.0 * std::f64::consts::TAU / 48000.0;
        ((phase.sin() * 12000.0) as i16).to_le_bytes()
    }).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + tone.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(48000u32.to_le_bytes());
    wav.extend(96000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend((tone.len() as u32).to_le_bytes());
    wav.extend(tone);
    std::fs::write(media.join("tone.wav"), wav)?;
    Ok(())
}

fn media_fixture_settings() -> ProfileSettings {
    ProfileSettings {
        emulation: Some(Emulation { camera_file: Some("red.y4m".into()), microphone_file: Some("tone.wav".into()), ..Default::default() }),
        ..Default::default()
    }
}

#[tokio::test]
#[ignore = "requires HUTR_CHROMIUM"]
async fn diagnostics_camera_permission_retry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let media = temp.path().join("media");
    write_media_fixture(&media)?;
    let browser = Browser::start(&find_chromium()?, &temp.path().join("profile"), &media, &media_fixture_settings(), None, true).await?;
    let result = async {
        let target = browser.open_session_page(SessionPage::Diagnostics).await?;
        let tab = browser.tab(Some(&target)).await?;
        let origin = timeout(Duration::from_secs(8), async {
            loop {
                if let Ok(Value::String(origin)) = browser.eval(&tab, "document.querySelector('#check-video')?.onclick && location.origin", None).await {
                    if origin.starts_with("chrome-extension://") { return origin; }
                }
                sleep(Duration::from_millis(60)).await;
            }
        }).await?;
        for state in ["denied", "granted"] {
            browser.cdp.call(None, "Browser.setPermission", json!({
                "permission":{"name":"camera"}, "origin":origin, "setting":state
            })).await?;
            timeout(Duration::from_secs(5), async {
                while browser.eval(&tab, "document.querySelector('#video-permission').dataset.state", None).await.ok() != Some(json!(state)) {
                    sleep(Duration::from_millis(60)).await;
                }
            }).await.context("Не обновился статус разрешения камеры")?;
            let reply = browser.cdp.call(Some(&tab), "Runtime.evaluate", json!({
                "userGesture":true, "awaitPromise":true, "returnByValue":true,
                "expression":r#"(async () => {
                    const button = document.querySelector('#check-video');
                    const preview = document.querySelector('#camera');
                    const settings = document.querySelector('#video-settings');
                    button.click();
                    const deadline = performance.now() + 7000;
                    while (performance.now() < deadline) {
                        if (!settings.hidden && !preview.srcObject) return 'denied';
                        if (preview.videoWidth === 320 && !document.querySelector('#video-signal').hidden) {
                            const source = preview.srcObject;
                            button.click();
                            if (!source.active && !preview.srcObject) return 'granted';
                        }
                        await new Promise(resolve => setTimeout(resolve, 50));
                    }
                    return document.querySelector('#video-state').textContent;
                })()"#
            })).await?;
            ensure!(reply["result"]["value"] == state, "Камера в диагностике, {state}: {reply}");
        }
        Ok::<_, anyhow::Error>(())
    }.await;
    browser.stop().await;
    result
}

#[tokio::test]
#[ignore = "requires HUTR_CHROMIUM"]
async fn media_from_profile_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let media = temp.path().join("media");
    write_media_fixture(&media)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move {
        let app = axum::Router::new().route("/", axum::routing::get(|| async { "Hutr media test" }));
        let _ = axum::serve(listener, app).await;
    });
    let profile = temp.path().join("profile");
    let browser = Browser::start(&find_chromium()?, &profile, &media, &media_fixture_settings(), None, true).await?;
    assert!(!profile.join("DevToolsActivePort").exists());
    let result = async {
        browser.navigate(None, &origin).await?;
        verify_capture(&browser, &origin).await
    }.await;
    browser.stop().await;
    result
}

#[tokio::test]
#[ignore = "requires the installed isolated runtime with media input and the pinned Chromium image"]
async fn isolated_media_from_profile_files() -> Result<()> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let temp = tempfile::tempdir()?;
    let media = temp.path().join("media");
    write_media_fixture(&media)?;
    let profile = temp.path().join("profile");
    let id = uuid::Uuid::new_v4();
    let origin = "https://hutr-media.test";
    eprintln!("Disposable profile {id}");
    let url = format!("{origin}/capture");
    let tone = media.join("tone.wav");
    let valid_tone = std::fs::read(&tone)?;
    std::fs::write(&tone, b"invalid audio")?;
    let command = crate::isolation::session_command(id).await?;
    let error = Browser::start_isolated(command, &profile, &media, &media_fixture_settings()).await.err()
        .context("Повреждённая аудиодорожка открыла сессию")?;
    ensure!(format!("{error:#}").contains("Unexpected format for microphone.wav"), "Неожиданная ошибка: {error:#}");
    std::fs::write(tone, valid_tone)?;
    for _ in 0..2 {
        let command = crate::isolation::session_command(id).await?;
        let browser = Browser::start_isolated(command, &profile, &media, &media_fixture_settings()).await?;
        let result = async {
            let session = browser.tab(None).await?;
            let mut events = browser.cdp.events.subscribe();
            browser.cdp.call(Some(&session), "Fetch.enable", json!({"patterns":[{
                "urlPattern":url,"resourceType":"Document"
            }]})).await?;
            let respond = async {
                loop {
                    let event = events.recv().await?;
                    if event["method"] == "Fetch.requestPaused" && event["sessionId"] == session
                        && event["params"]["request"]["url"] == url {
                        browser.cdp.call(Some(&session), "Fetch.fulfillRequest", json!({
                            "requestId":event["params"]["requestId"],"responseCode":200,
                            "responseHeaders":[{"name":"Content-Type","value":"text/html"}],
                            "body":STANDARD.encode("<title>Hutr media fixture</title>")
                        })).await?;
                        return Ok::<(), anyhow::Error>(());
                    }
                }
            };
            timeout(Duration::from_secs(12), async { tokio::try_join!(browser.navigate(None, &url), respond) }).await??;
            browser.cdp.call(Some(&session), "Fetch.disable", json!({})).await?;
            verify_capture(&browser, origin).await
        }.await;
        browser.stop().await;
        result?;
    }
    Ok(())
}

async fn verify_capture(browser: &Browser, origin: &str) -> Result<()> {
    let session = browser.tab(None).await?;
    timeout(Duration::from_secs(8), async {
        while browser.eval(&session, "location.origin", None).await.ok() != Some(json!(origin)) {
            sleep(Duration::from_millis(50)).await;
        }
    }).await?;
    let permissions = browser.eval(&session, "Promise.all(['camera','microphone'].map(async name => (await navigator.permissions.query({name})).state))", None).await?;
    ensure!(permissions.as_array().is_some_and(|states| states.len() == 2 && states.iter().all(|s| s == "prompt" || s == "denied")),
        "Разрешения до выдачи доступа: {permissions}");
    for name in ["camera", "microphone"] {
        browser.cdp.call(None, "Browser.setPermission", json!({
            "permission":{"name":name}, "origin":origin, "setting":"denied"
        })).await?;
    }
    let denied = browser.eval(&session, "navigator.mediaDevices.getUserMedia({video:true,audio:true}).then(s=>{s.getTracks().forEach(t=>t.stop());return 'granted'},e=>e.name)", None).await?;
    ensure!(denied == "NotAllowedError", "Сайт с запретом доступа получил {denied}");
    browser.cdp.call(None, "Browser.grantPermissions", json!({
        "origin":origin, "permissions":["videoCapture","audioCapture"]
    })).await?;
    let result = browser.cdp.call(Some(&session), "Runtime.evaluate", json!({
        "userGesture":true, "awaitPromise":true, "returnByValue":true,
        "expression":r#"(async () => {
                const stream = await navigator.mediaDevices.getUserMedia({video:true, audio:{echoCancellation:false,noiseSuppression:false,autoGainControl:false}});
                const video = document.createElement('video');
                video.muted = true;
                video.srcObject = stream;
                await video.play();
                await new Promise(resolve => video.requestVideoFrameCallback(resolve));
                const ctx = document.createElement('canvas').getContext('2d');
                ctx.drawImage(video, 0, 0);
                const rgb = [...ctx.getImageData(0,0,1,1).data];
                const audio = new AudioContext();
                await audio.resume();
                const analyser = audio.createAnalyser();
                audio.createMediaStreamSource(stream).connect(analyser);
                await new Promise(resolve => setTimeout(resolve, 400));
                const bins = new Uint8Array(analyser.frequencyBinCount);
                analyser.getByteFrequencyData(bins);
                const hz = bins.indexOf(Math.max(...bins)) * audio.sampleRate / analyser.fftSize;
                await audio.close();
                stream.getTracks().forEach(track => track.stop());
                return {rgb,hz};
            })()"#
    })).await?;
    let sample = &result["result"]["value"];
    ensure!(sample["rgb"][0].as_u64().unwrap_or(0) > 200 && sample["rgb"][1].as_u64().unwrap_or(255) < 40
        && sample["rgb"][2].as_u64().unwrap_or(255) < 40, "Неверный кадр: {result}");
    ensure!((720.0..780.0).contains(&sample["hz"].as_f64().unwrap_or_default()), "Неверная частота: {result}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn local_content_rules_enable_and_clear() -> Result<()> {
    use hutr_core::model::ResourceKind;
    use axum::{routing::get, Router, response::Html};
    let temp=tempfile::tempdir()?;
    let engine=find_chromium()?;
    let profile=temp.path().join("content-test");
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr=listener.local_addr()?;
    let server=tokio::spawn(async move {
        let app=Router::new()
            .route("/",get(||async {Html("<!doctype html><title>Local resource test</title><body>Hutr</body>")}))
            .route("/sample.svg",get(||async{([("content-type","image/svg+xml"),("cache-control","no-store")],r#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>"#)}));
        let _=axum::serve(listener,app).await;
    });
    for blocked in [false,true,false] {
        let settings=ProfileSettings{
            blocked_resources:blocked.then(||[ResourceKind::Image].into_iter().collect()),
            ..ProfileSettings::default()
        };
        let browser=Browser::start(&engine,&profile,temp.path(),&settings,None,true).await?;
        let result=async {
            let tab=browser.tab(None).await?;
            browser.navigate(None,&format!("http://{addr}/")).await?;
            timeout(Duration::from_secs(8),async {
                while browser.eval(&tab,"document.title",None).await.ok()!=Some(json!("Local resource test")){
                    sleep(Duration::from_millis(75)).await;
                }
            }).await?;
            let value=browser.eval(&tab,r#"new Promise(resolve=>{const img=new Image();img.onload=()=>resolve('loaded');img.onerror=()=>resolve('blocked');img.src='/sample.svg';})"#,None).await?;
            ensure!(value==if blocked {"blocked"}else{"loaded"},"Image result {value}, blocking {blocked}");
            Ok::<_,anyhow::Error>(())
        }.await;
        browser.stop().await;
        result?;
    }
    server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn local_media_preview() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let settings = ProfileSettings { name: "Проверка медиа".into(), ..Default::default() };
    let browser = Browser::start(&find_chromium()?, &dir.path().join("profile"), dir.path(), &settings, None, true).await?;
    let result = async {
        let initial = browser.current_window().await?;
        let menu = browser.tab(Some(&initial)).await?;
        let url = format!("chrome-extension://{}/popup.html", hutr_core::constants::SESSION_EXTENSION_ID);
        browser.cdp.call(Some(&menu), "Page.navigate", json!({"url":url})).await?;
        timeout(Duration::from_secs(8), async {
            while browser.eval(&menu, "document.querySelector('#profile')?.textContent === 'Проверка медиа'", None).await.ok() != Some(json!(true)) {
                sleep(Duration::from_millis(75)).await;
            }
        }).await.context("Не загрузилось меню профиля")?;
        use base64::{engine::general_purpose::STANDARD, Engine};
        let samples = json!({
            "sound": STANDARD.encode(include_bytes!("../fixtures/preview-sound.webm")),
            "silent": STANDARD.encode(include_bytes!("../fixtures/preview-silent.webm"))
        });
        browser.cdp.call(Some(&menu), "Emulation.setDeviceMetricsOverride", json!({
            "width":360, "height":600, "deviceScaleFactor":1, "mobile":false
        })).await?;
        let popup = browser.cdp.call(Some(&menu), "Runtime.evaluate", json!({
            "expression": format!("{}({samples})", include_str!("popup_player.js")), "awaitPromise":true, "returnByValue":true, "userGesture":true
        })).await?;
        ensure!(popup["result"]["value"] == true, "Ошибка плеера в меню расширения. {popup}");
        for width in [320, 340, 360] {
            browser.cdp.call(Some(&menu), "Emulation.setDeviceMetricsOverride", json!({
                "width":width, "height":600, "deviceScaleFactor":1, "mobile":false
            })).await?;
            let errors = browser.eval(&menu, include_str!("button_layout.js"), None).await?;
            ensure!(errors == json!([]), "Кнопки меню при ширине {width}: {errors}");
        }
        if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
            std::fs::write("target/popup-preview.png", STANDARD.decode(browser.screenshot(&menu).await?)?)?;
        }
        let clicked = browser.cdp.call(Some(&menu), "Runtime.evaluate", json!({
            "expression": r#"document.querySelector('#repeat').click(); document.querySelector('#mute').click(); document.querySelector('a[href="media.html"]').click()"#, "userGesture":true
        })).await?;
        ensure!(clicked.get("exceptionDetails").is_none(), "Пункт меню недоступен");
        let tab = timeout(Duration::from_secs(8), async {
            loop {
                if let Ok(handles) = browser.window_handles().await {
                    if let Some(window) = handles.iter().find(|h| **h != initial) {
                        if let Ok(session) = browser.tab(Some(window)).await {
                            break session;
                        }
                    }
                }
                sleep(Duration::from_millis(75)).await;
            }
        }).await.context("Меню не открыло отдельную вкладку")?;
        timeout(Duration::from_secs(8), async {
            while browser.eval(&tab, "document.readyState === 'complete' && !!document.querySelector('#track')", None).await.ok() != Some(json!(true)) {
                sleep(Duration::from_millis(75)).await;
            }
        }).await.context("Не открылась вкладка медиа")?;
        let transferred = browser.eval(&tab, include_str!("media_transfer.js"), None).await?;
        ensure!(transferred == true, "Не восстановлена пауза после перехода. {transferred} / {}",
            browser.eval(&menu, "document.body.innerText", None).await?);
        ensure!(browser.eval(&menu, "document.querySelector('#play').disabled && !document.querySelector('#player-pane').inert", None).await? == true);
        let result = browser.cdp.call(Some(&tab), "Runtime.evaluate", json!({
            "expression": format!("{}({samples})", include_str!("media_preview.js")), "awaitPromise":true, "returnByValue":true, "userGesture":true
        })).await?;
        ensure!(result["result"]["value"] == true, "Не прошёл предпросмотр видео и звука. {result}");
        let count = browser.window_handles().await?.len();
        let resumed = browser.eval(&menu, r#"(async () => {
            const url = chrome.runtime.getURL('media.html');
            const links = document.querySelectorAll('a[href="media.html"]');
            if (links.length !== 1) return 'link';
            const current = await chrome.tabs.getCurrent();
            await chrome.tabs.update(current.id, {active: true});
            links[0].click();
            for (let i=0; i<80; i++) {
                await new Promise(resolve => setTimeout(resolve, 25));
                if (!document.querySelector('#error').hidden) return 'error';
                const tabs = await chrome.runtime.getContexts({contextTypes:['TAB'], documentUrls:[url]});
                if (tabs.length !== 1) return tabs.length;
                if ((await chrome.tabs.get(tabs[0].tabId)).active) return true;
            }
            return 'timeout';
        })()"#, None).await?;
        ensure!(resumed == true, "Повторный переход из меню проигрывателя {resumed}");
        let same = browser.open_session_page(SessionPage::Media).await?;
        ensure!(browser.tab(Some(&same)).await? == tab && browser.window_handles().await?.len() == count,
            "При повторном открытии проигрывателя создана лишняя вкладка");
        ensure!(browser.eval(&tab, "document.querySelector('#track').files.length", None).await? == 1,
            "Выбранный звук потерян при переключении вкладок");
        for width in [1440, 1024, 820, 768, 681, 680, 571, 570, 390, 360, 320] {
            browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
                "width":width, "height":900, "deviceScaleFactor":1, "mobile":false
            })).await?;
            let layout = browser.eval(&tab, "document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('button,label,select,summary')].every(e => !e.getClientRects().length || e.getBoundingClientRect().height >= 44)", None).await?;
            ensure!(layout == true, "Проверьте вёрстку на ширине {width}");
            let errors = browser.eval(&tab, include_str!("button_layout.js"), None).await?;
            ensure!(errors == json!([]), "Кнопки плеера при ширине {width}: {errors}");
            if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
                let png = STANDARD.decode(browser.screenshot(&tab).await?)?;
                std::fs::write(format!("target/media-preview-{width}.png"), png)?;
            }
        }
        let continued = browser.cdp.call(Some(&menu), "Runtime.evaluate", json!({
            "expression": format!("{}({})", include_str!("media_continue.js"), samples["sound"]),
            "awaitPromise":true, "returnByValue":true, "userGesture":true
        })).await?;
        ensure!(continued["result"]["value"] == true, "Переход с отдельной дорожкой. {continued}");
        ensure!(browser.eval(&tab, "document.querySelector('#split').click(); !document.querySelector('#align').hidden", None).await? == true);
        for width in [320, 360, 570, 680, 768] {
            browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
                "width":width, "height":900, "deviceScaleFactor":1, "mobile":false
            })).await?;
            let errors = browser.eval(&tab, include_str!("button_layout.js"), None).await?;
            ensure!(errors == json!([]), "Кнопки отдельных дорожек при ширине {width}: {errors}");
        }
        browser.cdp.call(None, "Target.activateTarget", json!({"targetId":same})).await?;
        browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
            "width":820, "height":1140, "deviceScaleFactor":1, "mobile":false
        })).await?;
        let live = browser.cdp.call(Some(&tab), "Runtime.evaluate", json!({
            "expression": include_str!("media_live.js"), "awaitPromise":true, "returnByValue":true, "userGesture":true
        })).await?;
        ensure!(live["result"]["value"] == true, "Показания во время воспроизведения. {live}");
        let errors = browser.eval(&tab, include_str!("button_layout.js"), None).await?;
        ensure!(errors == json!([]), "Вёрстка во время воспроизведения. {errors}");
        if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
            std::fs::write("target/media-live.png", STANDARD.decode(browser.screenshot(&tab).await?)?)?;
        }
        browser.cdp.call(None, "Target.activateTarget", json!({"targetId":initial})).await?;
        timeout(Duration::from_secs(3), async {
            while browser.eval(&tab, "document.hidden && !monitor.stream && !monitor.frame", None).await? != true {
                sleep(Duration::from_millis(50)).await;
            }
            Ok::<_, anyhow::Error>(())
        }).await.context("Измерения в фоновой вкладке не остановились")??;
        Ok::<_, anyhow::Error>(())
    }.await;
    browser.stop().await;
    result
}

#[test]
fn blink_features_deduplicate_and_clean_auth_omits_cdp() {
    let emulation = Emulation {
        disable_webgpu: true,
        launch_flags: Some(vec![
            "--disable-blink-features=AutomationControlled,CustomFeat".into(),
            "--disable-blink-features=CustomFeat,OtherFeat".into(),
        ]),
        ..Default::default()
    };
    let merged = collect_disabled_blink_features(Some(&emulation));
    assert_eq!(merged, vec!["AutomationControlled", "CustomFeat", "OtherFeat", "WebGPU"]);

    let cmd = clean_auth_command(
        Path::new("chrome.exe"),
        Path::new("profile"),
        Some("127.0.0.1:8899".parse().unwrap()),
        None,
        "https://accounts.google.com/",
    );
    let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert!(!args.iter().any(|a| a.contains("remote-debugging")));
    assert!(!args.iter().any(|a| a.contains("load-extension")));
    assert!(!args.iter().any(|a| a.contains("disable-background-networking")));
    assert!(args.iter().any(|a| a == "--proxy-server=http://127.0.0.1:8899"));
    assert!(args.iter().any(|a| a == "https://accounts.google.com/"));
}
