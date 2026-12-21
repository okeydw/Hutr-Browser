use super::*;
use serde_json::json;

#[test]
fn queue_skips_missing_disabled_duplicate_and_busy_connections() {
    let ctx = Context::default();
    let ids = [(); 8].map(|_| Uuid::new_v4());
    let [proxy, vpn, disabled, missing, busy, blocked, deleted, group] = ids;
    let state = json!({
        "config":{
            "proxies":{proxy:{"enabled":true},disabled:{"enabled":false},missing:{"enabled":true}},
            "tunnels":{vpn:{},busy:{},blocked:{}},
            "groups":{group:{"proxyIds":[proxy]}}
        },
        "missingCredentials":{"proxies":{missing:true},"tunnels":{blocked:true}},
        "checking":[busy]
    });
    let mut checks = Checks::default();
    checks.enqueue(&ctx, &state, ids.into_iter().chain([vpn, proxy, deleted]));
    checks.enqueue(&ctx, &state, [proxy, vpn].into_iter());
    assert_eq!(checks.pending, [proxy, vpn]);
    assert!(checks.waiting(vpn));
    checks.stop();
    assert!(!checks.running());
    assert!(!checks.waiting(vpn));
    checks.enqueue(&ctx, &state, [vpn].into_iter());
    assert_eq!(checks.pending, [vpn]);
    assert!(!checks.cancelled);
}

#[tokio::test]
async fn queue_runs_one_saved_connection_at_a_time_and_can_stop() -> Result<()> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::{Duration, timeout},
    };
    let dir = tempfile::tempdir()?;
    let manager = Manager::open(dir.path().into(), None, true, 1)?;
    let first = TcpListener::bind("127.0.0.1:0").await?;
    let second = TcpListener::bind("127.0.0.1:0").await?;
    let saved = manager.import_proxies(
        vec![
            format!("http://{}", first.local_addr()?),
            format!("http://{}", second.local_addr()?),
        ],
        false,
    )?;
    manager.set_probes(vec![hutr_core::model::Probe {
        url: "http://example.invalid/local".into(),
        status: 204,
    }])?;
    let [a, b]: [Uuid; 2] = serde_json::from_value(saved["ids"].clone())?;
    let mut checks = Checks::default();
    let ctx = Context::default();
    let rt = tokio::runtime::Handle::current();
    let state = manager.state()?;
    checks.enqueue(&ctx, &state, [a, b].into_iter());
    checks.advance(&ctx, &state, &manager, &rt);
    let (mut socket, _) = timeout(Duration::from_secs(3), first.accept()).await??;
    let mut buffer = [0; 512];
    timeout(Duration::from_secs(3), socket.read(&mut buffer)).await??;
    assert!(checks.active(a) && checks.waiting(b));
    checks.advance(&ctx, &state, &manager, &rt);
    assert!(
        timeout(Duration::from_millis(40), second.accept())
            .await
            .is_err()
    );
    socket
        .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
        .await?;
    timeout(Duration::from_secs(3), async {
        while !checks.collect() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(checks.finished, 1);
    assert_eq!(
        manager.state()?["health"][a.to_string()]["status"],
        "healthy"
    );
    checks.advance(&ctx, &manager.state()?, &manager, &rt);
    let (_socket, _) = timeout(Duration::from_secs(3), second.accept()).await??;
    checks.stop();
    timeout(Duration::from_secs(3), async {
        while !checks.collect() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(!checks.running());
    assert_eq!(manager.state()?["checking"], json!([]));
    checks.enqueue(&ctx, &state, [b].into_iter());
    manager.set_proxy_enabled(b, false)?;
    checks.advance(&ctx, &manager.state()?, &manager, &rt);
    assert!(!checks.running());
    assert_eq!(checks.skipped, 1);
    Ok(())
}
