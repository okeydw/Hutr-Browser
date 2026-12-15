use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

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
