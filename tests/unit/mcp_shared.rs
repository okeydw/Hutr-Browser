use super::*;
use hutr_core::workspace::Options;
use axum::{Router, response::Html, routing::get};
use std::path::PathBuf;

#[test]
fn shared_tools_check_arguments_and_return_native_images() {
    let valid =
        |name: &str, args: Value| actions::parse(&json!({"name":name,"arguments":args})).is_ok();
    assert!(valid("browser_snapshot", json!({})));
    assert!(valid("browser_click", json!({"target":{"ref":"item"}})));
    assert!(valid(
        "browser_click",
        json!({"target":{"x":4,"y":1},"double":true})
    ));
    assert!(!valid(
        "browser_click",
        json!({"target":{"x":4,"y":1,"ref":"other"}})
    ));
    assert!(!valid("browser_click", json!({"target":{"x":4,"y":-1}})));
    assert!(!valid("browser_snapshot", json!({"tab":"other"})));
    assert!(!valid("browser_press_key", json!({"key":"Ctrl+V"})));
    assert!(!valid("browser_navigate", json!({"url":"file:///local"})));
    assert!(!valid(
        "browser_navigate",
        json!({"url":"https://user@example.com/"})
    ));
    assert!(!valid("browser_type", json!({"text":"test","script":"x"})));
    assert!(!valid("browser_eval", json!({})));
    let image = content(json!({"image":"AA==","viewport":{"width":120}}));
    assert_eq!(image["content"][1]["mimeType"], "image/jpeg");
    assert_eq!(image["content"][1]["type"], "image");
    assert_eq!(content(json!({"error":"inactive"}))["isError"], true);
    for tool in actions::tools() {
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "runs a clean local Chromium window"]
async fn mcp_shared_chromium() -> Result<()> {
    let binary =
        PathBuf::from(std::env::var_os("HUTR_TEST_CHROMIUM").context("Missing fixture Chromium")?);
    ensure!(binary.is_file(), "Test Chromium missing");
    let temp = tempfile::tempdir()?;
    let manager = Manager::open(temp.path().to_owned(), Some(binary), false, 1)?;
    let server = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", server.local_addr()?);
    let router=Router::new()
        .route("/",get(||async{Html(r#"<!doctype html><title>demo</title><p>Ready</p><iframe style="width:480px;height:210px" src="/frame"></iframe><div style="height:2000px"></div>"#)}))
        .route("/frame",get(||async{Html(r#"<!doctype html><div id="mount"></div><script>
            const root=document.querySelector('#mount').attachShadow({mode:'open'});
            root.innerHTML='<button>Run</button> <input aria-label="Message"><p></p>';
            root.querySelector('button').onclick=()=>parent.document.title='clicked';
            root.querySelector('input').onkeydown=e=>{if(e.key==='Enter')parent.document.title=e.target.value};
        </script>"#)}))
        .route("/second",get(||async{Html("<title>second</title><p>Second page</p>")}))
        .route("/protected",get(||async{Html("<input type=password>")}));
    let server = tokio::spawn(async move {
        let _ = axum::serve(server, router).await;
    });
    let id = manager.save(
        "profile",
        None,
        json!({"name":"Local MCP test","settings":{"startUrls":[format!("{origin}/second"),format!("{origin}/")]}}),
    )?;
    let off = Options::default();
    let on = Options {
        mcp: true,
        ..off.clone()
    };
    manager.store.set_workspace(id, &off, &on)?;
    manager.start(id, false).await?;
    let result = async {
        let tab = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                if let Some(t) = manager
                    .shared_tabs(id)
                    .await?
                    .into_iter()
                    .find(|t| t.title == "demo")
                {
                    return Ok::<_, anyhow::Error>(t);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .context("Нет вкладки с тестовой страницей")??;
        let share = Share::start(
            manager.clone(),
            id,
            tab.clone(),
            &tokio::runtime::Handle::current(),
        )?;
        let second = manager.shared_tabs(id).await?.into_iter().find(|t|t.title=="second").context("Second tab unavailable")?;
        assert!(share.matches(&tab) && !share.matches(&second));
        let grants = [share,Share::start(manager.clone(),id,second,&tokio::runtime::Handle::current())?];
        let coordinator:Value = serde_json::from_str(&Share::coordinator(temp.path(),&grants)?)?;
        assert_eq!(coordinator["mcpServers"].as_object().unwrap().len(),2);
        let [share,other]=grants;
        let second_addr = coordinator["mcpServers"][other.server_name()]["env"][SESSION].as_str().unwrap();
        let config: Value = serde_json::from_str(&share.config(temp.path())?)?;
        assert_eq!(config["mcpServers"].as_object().unwrap().len(),1);
        assert!(!config.to_string().contains(second_addr));
        let addr = config["mcpServers"][share.server_name()]["env"][SESSION]
            .as_str()
            .unwrap();
        let rpc=|method:&str,params:Value,connection:Option<&str>| {
            let mut ready=true;
            crate::mcp::respond_for(temp.path(),&json!({"jsonrpc":"2.0","id":9,"method":method,"params":params}),&mut ready,connection).unwrap()
        };
        assert_eq!(rpc("tools/list",json!({}),None)["result"]["tools"].as_array().unwrap().len(),2);
        assert_eq!(rpc("tools/list",json!({}),Some(addr))["result"]["tools"].as_array().unwrap().len(),13);
        assert!(rpc("tools/call",json!({"name":"browser_snapshot"}),None)["error"].is_object());
        let wrong=format!("{}:{}",addr.split_once(':').unwrap().0,"0".repeat(64));
        assert_eq!(rpc("tools/call",json!({"name":"browser_snapshot"}),Some(&wrong))["result"]["isError"],true);
        let send = |name: &str, args: Value| exchange(addr, &json!({"name":name,"arguments":args}))
            .with_context(||format!("{name}, sharing finished = {}",share.finished()));
        let call = |name: &str, args: Value| -> Result<Value> {
            let v = send(name, args)?;
            ensure!(v.get("error").is_none(), "{name} failed: {}", v["error"]);
            Ok(v)
        };
        call("browser_wait_for", json!({"text":"Run"}))?;
        let request=json!({"name":"browser_snapshot","arguments":{}});
        std::thread::scope(|scope| -> Result<()> {
            let a=scope.spawn(||exchange(addr,&request));
            let b=scope.spawn(||exchange(second_addr,&request));
            let c=scope.spawn(||exchange(addr,&request));
            for (reply, expected) in [(a, "demo"), (b, "second"), (c, "demo")] {
                let value = reply.join().unwrap()?;
                ensure!(value["title"] == expected, "Snapshot {expected} failed: {}", value["error"]);
            }
            Ok(())
        })?;
        exchange(second_addr,&json!({"name":"browser_release","arguments":{}}))?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(other.finished() && !share.finished());
        assert!(exchange(second_addr,&request).is_err());
        let snapshot = call("browser_snapshot", json!({}))?;
        let find = |label: &str| -> Result<Value> {
            let el = snapshot["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["label"] == label)
                .context("No element")?;
            ensure!(
                el["path"].as_str().unwrap().contains("/frame")
                    && el["path"].as_str().unwrap().contains("/shadow"),
                "No nested frame"
            );
            Ok(json!({"ref":el["ref"]}))
        };
        let button = find("Run")?;
        let input = find("Message")?;
        call("browser_hover", json!({"target":button}))?;
        call("browser_click", json!({"target":button}))?;
        call("browser_click", json!({"target":input}))?;
        call("browser_type", json!({"text":"Проверка"}))?;
        call("browser_press_key", json!({"key":"Enter"}))?;
        ensure!(
            call("browser_snapshot", json!({}))?["title"] == "Проверка",
            "Keyboard or click did not work"
        );
        ensure!(
            send("browser_click", json!({"target":button}))?["error"].is_string(),
            "Stale ref accepted"
        );
        let image=rpc("tools/call",json!({"name":"browser_take_screenshot"}),Some(addr));
        ensure!(image["result"]["content"][1]["type"]=="image","MCP screenshot unavailable");
        ensure!(
            image["result"]["content"][1]["data"]
                .as_str()
                .unwrap()
                .starts_with("/9j/"),
            "No JPEG"
        );
        call(
            "browser_drag",
            json!({"from":{"x":50,"y":25},"to":{"x":80,"y":25}}),
        )?;
        call(
            "browser_scroll",
            json!({"target":{"x":15,"y":24},"deltaY":45}),
        )?;
        ensure!(
            send("browser_navigate", json!({"url":"https://example.test/"}))?["error"].is_string(),
            "Other site accepted"
        );
        call(
            "browser_navigate",
            json!({"url":format!("{origin}/protected")}),
        )?;
        tokio::time::sleep(Duration::from_millis(350)).await;
        if share.finished() {
            let tabs=manager.shared_tabs(id).await?;
            ensure!(!share.finished(),"Sharing ended after navigation. Same origin still present: {}, same target still present: {}",tabs.iter().any(|t|t.origin==tab.origin),tabs.iter().any(|t|t.target==tab.target));
        }
        ensure!(
            send("browser_take_screenshot", json!({}))?["error"].is_string(),
            "Protected page visible"
        );
        call("browser_release", json!({}))?;
        tokio::time::sleep(Duration::from_millis(100)).await;
        ensure!(
            share.finished() && send("browser_snapshot", json!({})).is_err(),
            "Access not revoked"
        );
        manager.store.set_workspace(id, &on, &off)?;
        ensure!(
            manager.shared_tabs(id).await.is_err(),
            "Profile access not revoked"
        );
        Ok::<(), anyhow::Error>(())
    }
    .await;
    manager.stop(id).await?;
    server.abort();
    result
}
