use super::*;

fn templates(id: uuid::Uuid, url: &str) -> Result<crate::model::Config> {
    let group = uuid::Uuid::new_v4();
    let mut config = crate::model::Config::default();
    config.request_collections.insert(
        group,
        serde_json::from_value(json!({
            "name":"Разработка", "variables":{"base":url,"unused":"unrelated-variable"},
            "sharedProfiles":[id], "secretNames":["secret"]
        }))?,
    );
    for (name, profile) in [
        ("Пример", None),
        ("Другой профиль", Some(uuid::Uuid::new_v4())),
    ] {
        config.saved_requests.insert(uuid::Uuid::new_v4(),serde_json::from_value(json!({
            "name":name, "collectionId":group, "request":{"profileId":profile,"method":"POST",
                "url":"{{base}}/echo","headers":[["Content-Type","text/plain"]],"body":"one\n\ntwo"}
        }))?);
    }
    Ok(config)
}

#[test]
fn shared_requests_only_reach_selected_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let id = uuid::Uuid::new_v4();
    let mut config = templates(id, "https://example.org")?;
    for saved in config.saved_requests.values_mut() {
        saved.request.body = Some("{{secret}}".into());
    }
    let file = dir
        .path()
        .join("hutr-extensions/SearchProvider/requests.json");
    crate::chromium_prefs::session_requests(dir.path(), &config, id)?;
    let snapshot: Value = serde_json::from_slice(&std::fs::read(&file)?)?;
    assert_eq!(snapshot.as_array().unwrap().len(), 1);
    assert_eq!(snapshot[0]["body"], "{{secret}}");
    assert_eq!(snapshot[0]["url"], "https://example.org/echo");
    assert!(!snapshot.to_string().contains("unrelated-variable"));
    crate::chromium_prefs::session_requests(dir.path(), &config, uuid::Uuid::new_v4())?;
    assert_eq!(std::fs::read_to_string(file)?, "[]");
    Ok(())
}

#[tokio::test]
#[ignore = "requires bundled Chromium"]
async fn session_http_editor_uses_profile_collection() -> Result<()> {
    use axum::{Router, http::HeaderMap, routing::post};
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("profile");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let id = uuid::Uuid::new_v4();
    crate::chromium_prefs::session_requests(&dir, &templates(id, &base)?, id)?;
    let service = tokio::spawn(async move {
        let app = Router::new().route(
            "/echo",
            post(|headers: HeaderMap, text: String| async move {
                assert!(headers.get("cookie").is_none());
                (
                    [("access-control-allow-origin", "*")],
                    format!("reply: {text}"),
                )
            }),
        );
        let _ = axum::serve(listener, app).await;
    });
    let browser = Browser::start(
        &find_chromium()?,
        &dir,
        temp.path(),
        &ProfileSettings::default(),
        &[],
        None,
        true,
    )
    .await?;
    let result = async {
        let tab = browser.tab(None).await?;
        let url = format!("chrome-extension://{}/requests.html",crate::chromium_prefs::SESSION_EXTENSION_ID);
        browser.perform_navigation(&tab, Navigation::Get(url),PageLoadStrategy::Normal, Duration::from_secs(8)).await?;
        let out = browser.eval(&tab, r#"(async()=>{
            const el = id=>document.getElementById(id);
            async function wait(fn) {
              for (let i=0;i<100;i++) {
                if(fn()) return;
                await new Promise(done=>setTimeout(done,40));
              }
              throw Error(el('result').textContent);
            }
            await wait(()=>document.querySelector('#list button'));
            document.querySelector('#list button').click();
            if (!el('raw').value.endsWith('\n\none\n\ntwo')) return el('raw').value;
            el('raw').value += ' revised';
            el('send').click();
            await wait(()=>!el('raw').readOnly);
            const text = el('result').textContent;
            if(!text.includes('reply: one\n\ntwo revised')) return text;
            el('raw').value='GET https://example.invalid/ HTTP/1.1\nCookie: no';
            el('send').click();
            return el('result').textContent.includes('Chromium');
        })()"#,None).await?;
        ensure!(out==true,"Проверка редактора {out}");
        for width in [320,850,1320] {
            browser.cdp.call(Some(&tab),"Emulation.setDeviceMetricsOverride",json!({
                "width":width,"height":800,"deviceScaleFactor":1,"mobile":false
            })).await?;
            ensure!(browser.eval(&tab,"document.documentElement.scrollWidth <= innerWidth",None).await?==true,"Ширина {width}");
            let errors=browser.eval(&tab,include_str!("button_layout.js"),None).await?;
            ensure!(errors==json!([]),"Ошибки кнопок {errors}");
        }
        if std::env::var_os("HUTR_MEDIA_SCREENSHOTS").is_some() {
            use base64::{engine::general_purpose::STANDARD,Engine};
            browser.eval(&tab,"document.getElementById('raw').value='GET https://example.org/ HTTP/1.1';document.getElementById('send').blur();true",None).await?;
            std::fs::write("target/requests-preview.png",STANDARD.decode(browser.screenshot(&tab).await?)?)?;
        }
        Ok::<_,anyhow::Error>(())
    }.await;
    browser.stop().await;
    service.abort();
    result
}
