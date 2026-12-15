use super::*;

#[test]
fn translates_only_complete_window_rect_pairs() {
    let input =
        json!({"width":670,"height":480,"x":-330,"y":44,"windowId":55,"windowState":"minimized"});
    assert_eq!(
        WindowRect::parse(input).unwrap().bounds(),
        json!({"width":670,"height":480,"left":-330,"top":44})
    );
    assert_eq!(
        WindowRect::parse(json!({"x":-1,"width":200}))
            .unwrap()
            .bounds(),
        json!({})
    );
    assert_eq!(
        WindowRect::parse(json!({"x":null,"y":8,"width":8192,"height":400}))
            .unwrap()
            .bounds(),
        json!({"width":8192,"height":400})
    );
    assert_eq!(
        WindowRect::parse(json!({"x":0,"y":0,"width":null,"height":null}))
            .unwrap()
            .bounds(),
        json!({"left":0,"top":0})
    );
}

#[test]
fn rejects_bad_window_rect_before_changing_window_state() {
    for value in [
        json!({"x":-2147483649_i64}),
        json!({"height":8193}),
        json!({"width":-1}),
        json!({"height":0.5}),
        json!({"y":"24"}),
        json!({"height":true}),
        json!([]),
        Value::Null,
    ] {
        assert!(WindowRect::parse(value.clone()).is_err(), "{value}");
    }
}

#[tokio::test]
#[ignore = "opens a temporary Chromium window on the desktop"]
async fn visible_window_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join(uuid::Uuid::new_v4().to_string());
    let settings = crate::model::ProfileSettings {
        name: "Hutr · проверка окна".into(),
        ..Default::default()
    };
    let browser = Browser::start(
        &crate::engine::find_chromium()?,
        &profile,
        dir.path(),
        &settings,
        &[],
        None,
        false,
    )
    .await?;
    let check = async {
        let target = browser.current_window().await?;
        let expected = WindowRect::parse(json!({"x":45,"y":50,"width":810,"height":520})).unwrap();
        let actual = browser.driver_window(WindowCommand::Set(expected)).await?;
        let session = browser.tab(Some(&target)).await?;
        let probe = "({width:outerWidth,height:outerHeight,x:screenX,y:screenY})";
        for (width, height) in [(810, 520), (840, 600), (810, 520)] {
            let input = WindowRect::parse(json!({"width":width,"height":height})).unwrap();
            let state = browser.driver_window(WindowCommand::Set(input)).await?;
            let measured = browser.eval(&session, probe, None).await?;
            anyhow::ensure!(state == measured, "reported {state}, actual {measured}");
            for (field, desired) in [("width", width), ("height", height)] {
                anyhow::ensure!(
                    state[field].as_i64().unwrap().abs_diff(desired) <= 1,
                    "expected {desired} for {field}, got {state}"
                );
            }
        }
        for (command, state) in [
            (WindowCommand::Maximize, "maximized"),
            (WindowCommand::Minimize, "minimized"),
            (WindowCommand::Set(expected), "normal"),
            (WindowCommand::Fullscreen, "fullscreen"),
            (WindowCommand::Set(expected), "normal"),
        ] {
            let rect = browser.driver_window(command).await?;
            let result = browser
                .cdp
                .call(
                    None,
                    "Browser.getWindowForTarget",
                    json!({"targetId":target}),
                )
                .await?;
            anyhow::ensure!(
                result["bounds"]["windowState"] == state,
                "expected {state}, got {result}"
            );
            if state == "normal" {
                anyhow::ensure!(rect == actual, "restored {rect}, expected {actual}");
            }
        }
        for native in [true, false] {
            browser.driver_window(WindowCommand::Minimize).await?;
            if native {
                browser.show_window().await?;
            } else {
                browser.show_chromium_window().await?;
            }
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let info = browser
                        .cdp
                        .call(
                            None,
                            "Browser.getWindowForTarget",
                            json!({"targetId":target}),
                        )
                        .await?;
                    if info["bounds"]["windowState"] == "normal" {
                        return Ok::<(), anyhow::Error>(());
                    }
                    sleep(Duration::from_millis(40)).await;
                }
            })
            .await
            .context("Не удалось восстановить свёрнутое окно профиля")??;
            anyhow::ensure!(browser.window_handles().await? == [target.clone()]);
        }
        Ok(())
    }
    .await;
    browser.stop().await;
    check
}

#[test]
fn corrects_small_rounding_errors_only_once() {
    let desired = WindowRect::parse(json!({"width":810,"height":520})).unwrap();
    let mut bounds = Bounds {
        width: 812,
        height: 522,
        left: 40,
        top: 50,
        window_state: "normal".into(),
    };
    assert_eq!(
        desired.adjusted_size(&bounds),
        Some(json!({"width":808, "height":518}))
    );
    bounds.width = 1200;
    assert_eq!(desired.adjusted_size(&bounds), None);
    bounds.width = 810;
    bounds.height = 520;
    assert_eq!(desired.adjusted_size(&bounds), None);
    bounds.width = 812;
    bounds.window_state = "maximized".into();
    assert_eq!(desired.adjusted_size(&bounds), None);
}
