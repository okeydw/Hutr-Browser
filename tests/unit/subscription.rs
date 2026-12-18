use super::*;

#[tokio::test]
async fn subscription_public_ip_requests() -> Result<()> {
    for raw in [
        "https://1.1.1.1:2096/sub/test?format=plain",
        "https://[2606:4700:4700::1111]:2096/sub/test",
        "https://8.8.8.8/sub/test",
    ] {
        assert!(is_link(raw));
        let request = subscription_request(raw).await?.build()?;
        assert_eq!(request.url().as_str(), raw);
        assert_eq!(request.method(), reqwest::Method::GET);
    }
    let domain = address("https://example.org:2096/sub/test")?;
    assert_eq!(domain.domain(), Some("example.org"));
    assert_eq!(domain.port(), Some(2096));
    Ok(())
}

#[test]
fn subscription_rejects_non_public_hosts_and_credentials() {
    for raw in [
        "http://1.1.1.1:2096/sub/test",
        "https://user:pass@1.1.1.1/sub/test",
        "https://user@example.org/sub/test",
        "https://localhost/sub/test",
        "https://host.local./sub/test",
        "https://host.localhost/sub/test",
        "https://127.0.0.1:2096/sub/test",
        "https://2130706433/sub/test",
        "https://10.1.2.3/sub/test",
        "https://192.168.1.1/sub/test",
        "https://169.254.169.254/sub/test",
        "https://100.64.0.1/sub/test",
        "https://[::1]/sub/test",
        "https://[::ffff:192.168.1.1]/sub/test",
        "https://[fc00::1]/sub/test",
        "https://[fe80::1]/sub/test",
        "https://[2001:db8::1]/sub/test",
    ] {
        assert!(address(raw).is_err(), "{raw}");
    }
}

#[test]
fn subscription_encodings_selection_and_retry() -> Result<()> {
    let rows = "vless://00000000-0000-4000-8000-000000000001@first.example.org:443?security=tls#A\r\nhy2://local-test@second.example.org:443#B\nhy2://local-test@second.example.org:443#B\nother://invalid";
    let url = "https://example.org/subscription";
    for data in [
        rows.to_string(),
        general_purpose::STANDARD.encode(rows),
        general_purpose::URL_SAFE_NO_PAD.encode(rows),
    ] {
        let value = parse(data.as_bytes())?;
        assert_eq!(value.rows.len(), 2);
        assert_eq!(value.duplicates, 1);
        assert_eq!(value.skipped, vec![4]);
        let mut panel = Panel {
            link: url.into(),
            pending: None,
            result: Some(Ok(value)),
        };
        assert!(panel.ready(url));
        assert!(!panel.ready("https://example.org/changed"));
        let Rpc::ImportTunnels { values } = panel.import(url, true)? else {
            panic!()
        };
        assert_eq!(values.len(), 2);
        assert!(values.iter().all(|v| v["persist"] == true));
        panel.keep_failed(&[json!({"line":2})]);
        let Rpc::ImportTunnels { values } = panel.import(url, false)? else {
            panic!()
        };
        assert_eq!(values.len(), 1);
        assert_eq!(values[0]["name"], "B");
        assert_eq!(values[0]["persist"], false);
    }
    Ok(())
}

#[test]
fn subscription_limits_and_invalid_address() {
    for raw in [
        "http://example.org",
        "https://user@example.org",
        "https://localhost/",
        "https://[::1]/",
        "https://127.0.0.1/",
        "https://example.org/\nhttps://second.example.org/",
    ] {
        assert!(address(raw).is_err());
    }
    for raw in [
        "127.0.0.1",
        "169.254.169.254",
        "::1",
        "fc00::1",
        "::ffff:192.168.10.1",
        "fe80::a",
    ] {
        assert!(!public(raw.parse().unwrap()));
    }
    assert!(parse(&vec![0; LIMIT + 1]).is_err());
    assert!(parse("wrong://invalid\n".repeat(101).as_bytes()).is_err());
    assert!(parse(b"").is_err());
}

#[tokio::test]
#[ignore = "one-time HTTPS subscription read from stdin"]
async fn subscription_preview_stdin() -> Result<()> {
    use std::io::IsTerminal;
    ensure!(
        !std::io::stdin().is_terminal(),
        "Передайте адрес через закрытый канал stdin"
    );
    let mut link = String::new();
    std::io::stdin().read_line(&mut link)?;
    let preview = tokio::time::timeout(Duration::from_secs(15), download(&link)).await??;
    println!("{}", preview.summary());
    println!(
        "Valid {} of {}. Skipped {}. Duplicates {}.",
        preview.rows.len(),
        preview.rows.len() + preview.skipped.len() + preview.duplicates,
        preview.skipped.len(),
        preview.duplicates
    );
    Ok(())
}
