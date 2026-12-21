use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

fn approve_fixture(prompt: &hutr_vault::bridge::Prompt) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let vault = hutr_vault::Vault::unlock(tmp.path(), "fixture-master-123", true, None)?;
    let vault = vault.change(
        tmp.path(),
        hutr_vault::Edit {
            id: None,
            title: "Fixture".into(),
            user: "sample-user".into(),
            url: "https://example.test".into(),
            password: "sample-pass".to_owned().into(),
            profile: Some(prompt.profile),
        },
        false,
    )?;
    let entry_id = vault.list_entries(None, None)[0].id;
    prompt.approve(&vault, entry_id)
}

#[tokio::test]
#[ignore = "requires Hutr-Runtime"]
async fn isolated_source_controls() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let id = manager.save(
        "profile",
        None,
        json!({"name":"Source QA","settings":{"runtime":"isolated","virtualMedia":true}}),
    )?;
    eprintln!("Disposable profile {id}");
    manager.start(id, true).await?;
    let result = manager.session(id)?.browser.check_source_controls(true).await;
    manager.shutdown().await;
    result
}

async fn proxy_fixture(manager: &Manager, label: &'static str) -> Result<Uuid> {
    let server = TcpListener::bind("127.0.0.1:0").await?;
    let key = manager.save(
        "proxy",
        None,
        json!({
            "label":label,"host":"127.0.0.1","scheme":"http","port":server.local_addr()?.port()
        }),
    )?;
    manager.health.lock().unwrap().insert(
        key,
        Health {
            status: "healthy",
            checked_at: now(),
            last_success_at: Some(now()),
            latency_ms: Some(1),
            failures: 0,
            failure_since: None,
        },
    );
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = server.accept().await {
            tokio::spawn(async move {
                let mut lines = BufReader::new(&mut socket).lines();
                let Ok(Some(line)) = lines.next_line().await else {
                    return;
                };
                if !line.starts_with("GET http://hutr-route.test/") {
                    return;
                }
                while let Ok(Some(header)) = lines.next_line().await {
                    if header.is_empty() {
                        break;
                    }
                }
                let body = format!("<title>{label}</title>");
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await;
            });
        }
    });
    Ok(key)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires graphical Hutr-Runtime"]
async fn isolated_proxy_and_keeper() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, false, 1)?;
    let a = proxy_fixture(&manager, "first").await?;
    let b = proxy_fixture(&manager, "second").await?;
    let group = manager.save("group", None, json!({"name":"Local","proxyIds":[a,b]}))?;
    let result: Result<()> = async {
        for online in [false, true] {
            let id = manager.save(
                "profile",
                None,
                json!({"name":"Service QA","settings":{
                    "runtime":"isolated","isolatedWindow":true,"isolatedChromium":true,
                    "isolatedInternet":online,"proxy":{"mode":"group","id":group}
                }}),
            )?;
            eprintln!("Disposable profile {id}");
            manager.start_default(id).await?;
            let session = manager.session(id)?;
            let ticket = Uuid::new_v4();
            session.browser.keeper_exchange(ticket, false).await?;
            let prompt = manager
                .vault_requests
                .take()
                .context("Missing KeePass prompt")?;
            ensure!(prompt.profile == id && prompt.active());
            ensure!(!prompt.matches("https://example.test", &Uuid::new_v4().to_string()));
            ensure!(!prompt.matches("https://other.test", ""));
            approve_fixture(&prompt)?;
            session.browser.keeper_exchange(ticket, true).await?;
            eprintln!(
                "KeePass, online={online}: approval, profile, origin, encryption and replay OK"
            );
            if online {
                session
                    .browser
                    .check_relay_page("http://hutr-route.test/a", "first")
                    .await?;
                manager.set_proxy_enabled(a, false)?;
                manager.refresh();
                session
                    .browser
                    .check_relay_page("http://hutr-route.test/b", "second")
                    .await?;
                manager.set_proxy_enabled(b, false)?;
                manager.refresh();
                ensure!(manager.state()?["sessions"][id.to_string()]["route"] == "waiting_proxy");
                ensure!(session.gateway.as_ref().unwrap().active().is_none());
                session.browser.check_relay_blocked("/blocked").await?;
                eprintln!("Proxy group: initial route, failover and block OK");
            } else {
                ensure!(session.gateway.is_none());
                session
                    .browser
                    .keeper_exchange(Uuid::new_v4(), false)
                    .await?;
                let pending = manager
                    .vault_requests
                    .take()
                    .context("Missing pending request")?;
                manager.stop(id).await?;
                ensure!(!pending.active() && approve_fixture(&pending).is_err());
                continue;
            }
            drop(session);
            manager.stop(id).await?;
        }
        Ok(())
    }
    .await;
    manager.shutdown().await;
    result
}

#[tokio::test]
#[ignore = "run via smoke-isolated-services.py"]
async fn isolated_tunnel_routes() -> Result<()> {
    let setup: Value =
        serde_json::from_slice(&std::fs::read(std::env::var("HUTR_TEST_FIXTURE")?)?)?;
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let result: Result<()> = async {
        for kind in ["vless","hysteria2"] {
            let key = manager.save("tunnel", None, json!({"name":kind,"protocol":kind,"host":"127.0.0.1",
                "serverName":"localhost","port":setup["ports"][kind],"secret":setup["keys"][kind],"persist":false}))?;
            let id = manager.save("profile", None, json!({"name":kind,"settings":{
                "runtime":"isolated","isolatedInternet":true,"proxy":{"mode":"tunnel","id":key}
            }}))?;
            eprintln!("Disposable profile {id}");
            manager.start(id,true).await?;
            let session = manager.session(id)?;
            ensure!(session.vault_bridge.lock().unwrap().is_none());
            let url = format!("{}/{kind}",setup["url"].as_str().unwrap());
            session.browser.check_relay_page(&url,kind).await?;
            session.tunnel.as_ref().unwrap().stop().await;
            ensure!(manager.state()?["sessions"][id.to_string()]["route"] == "tunnel_down");
            ensure!(session.gateway.as_ref().unwrap().active().is_none());
            session.browser.check_relay_blocked("/blocked").await?;
            eprintln!("{kind}: route and stop OK");
            drop(session);
            manager.stop(id).await?;
        }
        Ok(())
    }.await;
    manager.shutdown().await;
    result
}
