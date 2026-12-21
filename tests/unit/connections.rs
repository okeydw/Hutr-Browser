use super::*;
use serde_json::json;

#[test]
fn vpn_latency_counts_in_summary() {
    let state = json!({"config":{"tunnels":{"vpn":{}}},"health":{"vpn":{"status":"healthy","latencyMs":16}}});
    assert_eq!(summarize(&state, ["vpn"].into_iter()).healthy, 1);
}

#[test]
fn summary_counts_measurements_only_for_enabled_members() {
    let state = json!({"config":{"proxies":{
        "a":{"enabled":true},"b":{"enabled":true},"c":{"enabled":false},"d":{"enabled":true}
    }},"health":{"a":{"status":"healthy"},"b":{"status":"offline"},"c":{"status":"healthy"},"d":{"status":"check_unavailable"}}});
    assert_eq!(
        summarize(&state, ["a", "b", "c", "d", "missing"].into_iter()),
        Summary {
            healthy: 1,
            failed: 1,
            disabled: 1,
            unknown: 2
        }
    );
}

#[tokio::test]
async fn check_saved_proxy_uses_real_response_and_detects_loss() -> Result<()> {
    use hutr_core::model::Probe;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().to_owned(), None, true, 1)?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let saved = manager.import_proxies(vec![format!("http://{addr}")], false)?;
    let id: Uuid = serde_json::from_value(saved["ids"][0].clone())?;
    manager.set_probes(vec![Probe {
        url: "http://example.invalid/health".into(),
        status: 204,
    }])?;
    let service = tokio::spawn(async move {
        for status in ["204 No Content", "503 Service Unavailable"] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 512];
            let read = socket.read(&mut buffer).await.unwrap();
            assert!(buffer[..read].starts_with(b"GET http://example.invalid/health "));
            socket
                .write_all(
                    format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let check = || dispatch(manager.clone(), Rpc::CheckProxy { id });
    let ok = check().await?;
    assert_eq!(ok["status"], "healthy");
    assert!(ok["latencyMs"].is_number());
    assert_eq!(check().await?["status"], "check_unavailable");
    service.await?;
    assert_eq!(check().await?["status"], "degraded");
    assert_eq!(check().await?["status"], "offline");
    assert_eq!(
        manager.state()?["health"][id.to_string()]["status"],
        "offline"
    );
    manager.set_proxy_enabled(id, false)?;
    assert!(check().await.is_err());
    Ok(())
}

#[test]
fn search_and_links_use_display_fields_only() {
    let proxy = json!({"label":"Стенд","host":"::1","port":8080,"scheme":"http","username":"private-login"});
    assert_eq!(endpoint(&proxy), "HTTP · [::1]:8080");
    let mut filter = Filter::default();
    for q in ["СТЕНД", " [::1]:8080 ", "Http"] {
        filter.query = q.into();
        assert!(filter.matches(Kind::Proxy, &proxy));
    }
    filter.kind = Some(Kind::Tunnel);
    assert!(!filter.matches(Kind::Proxy, &proxy));
    filter.kind = None;
    filter.query = "private-login".into();
    assert!(!filter.matches(Kind::Proxy, &proxy));
    let links = references(&json!({
        "profiles":{"a":{"name":"A","settings":{"proxy":{"id":"x"}}}},
        "presets":{"b":{"name":"B","proxy":{"id":"x"}}},
        "groups":{"c":{"name":"C","proxyIds":["x","y"]}}
    }));
    assert_eq!(links["x"].len(), 3);
    assert_eq!(links["y"], vec!["Группа · C"]);
}
