use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn virtual_source_controls() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let browser = Browser::start(
        &find_chromium()?,
        &dir.path().join("profile"),
        dir.path(),
        &ProfileSettings { virtual_media:true, ..Default::default() },
        &[],
        None,
        true,
    )
    .await?;
    let result = browser.check_source_controls(false).await;
    browser.stop().await;
    result
}

impl Browser {
    pub(crate) async fn check_source_controls(&self, live: bool) -> Result<()> {
        let site = self.tab(None).await?;
        self.check_virtual_devices(&site, live).await?;
        let target = self.cdp.call(None,"Target.createTarget",json!({"url":"about:blank"})).await?;
        let menu = self.tab(target["targetId"].as_str()).await?;
        let url = format!(
            "chrome-extension://{}/popup.html",
            crate::chromium_prefs::SESSION_EXTENSION_ID
        );
        let data = json!([
            STANDARD.encode(include_bytes!("../fixtures/preview-sound.webm")),
            STANDARD.encode(include_bytes!("../fixtures/preview-silent.webm"))
        ]);
        let phases = if live {vec!["start", "change", "audio", "switch"]} else {vec!["start", "switch"]};
        for phase in phases {
            self.cdp.call(Some(&menu), "Page.bringToFront", json!({})).await?;
            self.perform_navigation(
                &menu,
                Navigation::Get(url.clone()),
                PageLoadStrategy::Normal,
                Duration::from_secs(8),
            )
            .await?;
            if phase == "switch" {
                self.cdp.call(Some(&menu), "Page.reload", json!({})).await?;
                sleep(Duration::from_millis(450)).await;
            }
            let run = self.cdp.call(Some(&menu), "Runtime.evaluate", json!({
                "expression":format!("{}('{phase}',{data},{live})",include_str!("source_stream.js")),
                "userGesture":true,"awaitPromise":true,"returnByValue":true
            })).await?;
            ensure!(
                run["result"]["value"] == true,
                "Source controls {phase}: {run}"
            );
            if live {
                self.cdp.call(Some(&site), "Page.bringToFront", json!({})).await?;
                sleep(Duration::from_millis(1300)).await;
                let result = self.eval(&site, "window.measure()", None).await?;
                eprintln!("Received {phase} {result}");
                ensure!(result["live"] == true && result["frames"].as_u64().unwrap_or_default() > 0);
                ensure!((result["peak"].as_f64().unwrap_or_default() > 0.001) == matches!(phase,"start"|"audio"));
                ensure!((result["rgb"][1].as_u64().unwrap_or_default() > 170) == matches!(phase,"change"|"audio"));
                ensure!((result["light"].as_u64().unwrap_or_default() > 8) == (phase != "switch"));
            }
            for width in [320, 360] {
                self.cdp
                    .call(
                        Some(&menu),
                        "Emulation.setDeviceMetricsOverride",
                        json!({
                            "width":width,"height":600,"deviceScaleFactor":1,"mobile":false
                        }),
                    )
                    .await?;
                let errors = self
                    .eval(&menu, include_str!("button_layout.js"), None)
                    .await?;
                ensure!(errors == json!([]), "Source controls {width}: {errors}");
                ensure!(
                    self.eval(
                        &menu,
                        "document.documentElement.scrollWidth <= innerWidth",
                        None
                    )
                    .await?
                        == true
                );
                if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() && phase == "start" {
                    std::fs::create_dir_all("target")?;
                    std::fs::write(
                        format!("target/sources-{width}.png"),
                        STANDARD.decode(self.screenshot(&menu).await?)?,
                    )?;
                }
            }
        }
        Ok(())
    }

    async fn check_virtual_devices(&self, tab: &str, live: bool) -> Result<()> {
        let origin = "https://hutr-media.test";
        let url = format!("{origin}/devices");
        let mut events = self.cdp.events.subscribe();
        self.cdp.call(Some(tab), "Fetch.enable", json!({"patterns":[{
            "urlPattern":url,"resourceType":"Document"
        }]})).await?;
        let respond = async {
            loop {
                let event = events.recv().await?;
                if event["method"] == "Fetch.requestPaused" && event["params"]["request"]["url"] == url {
                    self.cdp.call(Some(tab),"Fetch.fulfillRequest", json!({
                        "requestId":event["params"]["requestId"],"responseCode":200,
                        "responseHeaders":[{"name":"Content-Type","value":"text/html"}],
                        "body":STANDARD.encode("<title>Virtual devices</title>")
                    })).await?;
                    return Ok::<(),anyhow::Error>(());
                }
            }
        };
        timeout(Duration::from_secs(10),async { tokio::try_join!(self.navigate(None,&url),respond) }).await??;
        self.cdp.call(Some(tab),"Fetch.disable",json!({})).await?;
        for name in ["camera", "microphone"] {
            self.cdp.call(None, "Browser.setPermission", json!({
                "permission":{"name":name}, "origin":origin, "setting":"denied"
            })).await?;
        }
        let denied = self.eval(tab,"navigator.mediaDevices.getUserMedia({video:true,audio:true}).then(s=>{s.getTracks().forEach(t=>t.stop());return 'unexpected'}, e=>e.name)",None).await?;
        ensure!(denied == "NotAllowedError");
        self.cdp.call(None, "Browser.grantPermissions", json!({
            "origin":origin, "permissions":["videoCapture","audioCapture"]
        })).await?;
        let report = self.eval(tab, r#"(async()=>{
            const stream = await navigator.mediaDevices.getUserMedia({video:true,audio:true});
            try {
                const devices = await navigator.mediaDevices.enumerateDevices();
                return ['audio','video'].map(kind=>{
                    const track=stream.getTracks().find(t=>t.kind===kind);
                    return track?.readyState==='live' && devices.some(d=>d.kind===kind+'input' &&
                        d.deviceId===track.getSettings().deviceId && /fake|Hutr_Virtual|Default/i.test(d.label));
                });
            } finally {stream.getTracks().forEach(t=>t.stop());}
        })()"#,None).await?;
        ensure!(report == json!([true,true]), "Virtual devices {report}");
        if live {
            let run = self.cdp.call(Some(tab),"Runtime.evaluate",json!({
                "expression":include_str!("device_receive.js"),"userGesture":true,"awaitPromise":true,"returnByValue":true
            })).await?;
            ensure!(run["result"]["value"] == true, "Receive setup {run}");
            return Ok(());
        }
        self.cdp.call(None, "Browser.resetPermissions", json!({})).await?;
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires bundled Chromium with unpacked extension support"]
async fn persistent_media_library() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let engine = find_chromium()?;
    let sample = STANDARD.encode(include_bytes!("../fixtures/preview-sound.webm"));
    for (profile, phases) in [
        ("one", &["import"][..]),
        ("two", &["empty"][..]),
        ("one", &["popup", "verify"][..]),
        ("one", &["empty"][..]),
    ] {
        let browser = Browser::start(
            &engine,
            &dir.path().join(profile),
            dir.path(),
            &ProfileSettings::default(),
            &[],
            None,
            true,
        )
        .await?;
        let result = async {
            let tab = browser.tab(None).await?;
            for &phase in phases {
                let page = if phase == "popup" { "popup" } else { "diagnostics" };
                let url = format!("chrome-extension://{}/{page}.html", crate::chromium_prefs::SESSION_EXTENSION_ID);
                browser.perform_navigation(&tab, Navigation::Get(url), PageLoadStrategy::Normal, Duration::from_secs(8)).await?;
                let run = browser.cdp.call(Some(&tab), "Runtime.evaluate", json!({
                    "expression":format!("{}('{}','{}')", include_str!("media_library.js"), phase, sample),
                    "userGesture":true, "awaitPromise":true, "returnByValue":true
                })).await?;
                ensure!(run["result"]["value"] == true, "Ошибка медиатеки {phase}. {run}");
                if phase != "empty" {
                    for width in [320, 360, 1070] {
                        browser.cdp.call(Some(&tab), "Emulation.setDeviceMetricsOverride", json!({
                            "width":width, "height":880, "deviceScaleFactor":1, "mobile":false
                        })).await?;
                        let errors = browser.eval(&tab, include_str!("button_layout.js"), None).await?;
                        ensure!(errors == json!([]), "Кнопки медиатеки при ширине {width}. {errors}");
                        ensure!(browser.eval(&tab, "document.documentElement.scrollWidth <= innerWidth", None).await? == true);
                    }
                    if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
                        std::fs::write(format!("target/library-{phase}.png"), STANDARD.decode(browser.screenshot(&tab).await?)?)?;
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        }.await;
        browser.stop().await;
        result?;
    }
    Ok(())
}
