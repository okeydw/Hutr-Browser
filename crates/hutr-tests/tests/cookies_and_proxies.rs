use base64::{engine::general_purpose::STANDARD, Engine};
use hutr_core::{
    cookies::{format_cookies, parse_cookies_auto},
    model::{ProfileSettings, Scheme},
    proxy_parser::{parse_proxy_list, parse_proxy_str},
    Bookmark, ProfileLock,
};
use hutr_fingerprint::{chromium_prefs, extensions::unpack_extension_archive};
use hutr_launcher::Manager;
use hutr_sdk::{CookieFormat, CookieRecord, QuickProfileSpec};
use std::io::Write;
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn cookie_parse_and_format_roundtrip() {
    let json_raw = r#"[
        {"name":"sid","value":"abc123","domain":".example.com","path":"/","secure":true,"httpOnly":true,"expires":1893456000}
    ]"#;
    let parsed = parse_cookies_auto(json_raw).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].name, "sid");
    assert!(parsed[0].http_only);
    assert!(parsed[0].secure);

    let netscape = format_cookies(&parsed, CookieFormat::Netscape).unwrap();
    let reparsed = parse_cookies_auto(&netscape).unwrap();
    assert_eq!(reparsed.len(), 1);
    assert_eq!(reparsed[0].name, "sid");
    assert_eq!(reparsed[0].value, "abc123");

    let b64 = STANDARD.encode(json_raw.as_bytes());
    let from_b64 = parse_cookies_auto(&b64).unwrap();
    assert_eq!(from_b64.len(), 1);
    assert_eq!(from_b64[0].domain.as_deref(), Some(".example.com"));
}

#[test]
fn universal_proxy_parser_handles_common_formats() {
    let p1 = parse_proxy_str("192.0.2.10:8080:alice:s3cr3t", Scheme::Http).unwrap();
    assert_eq!(p1.host, "192.0.2.10");
    assert_eq!(p1.port, 8080);
    assert_eq!(p1.username.as_deref(), Some("alice"));
    assert_eq!(p1.password.as_deref(), Some("s3cr3t"));

    let p2 = parse_proxy_str("socks5://user:pass@[2001:db8::1]:1080", Scheme::Http).unwrap();
    assert_eq!(p2.scheme, Scheme::Socks5);
    assert_eq!(p2.host, "2001:db8::1");
    assert_eq!(p2.port, 1080);

    let bulk = parse_proxy_list(
        "203.0.113.5:3128:u:p\nvless://00000000-0000-0000-0000-000000000001@example.com:443?security=tls\nhy2://pass@example.org:443\nbadline",
        Scheme::Http,
    );
    assert_eq!(bulk.proxies.len(), 1);
    assert_eq!(bulk.tunnels.len(), 2);
    assert_eq!(bulk.errors.len(), 1);
}

#[test]
fn profile_lock_and_quick_create_and_staged_cookies() {
    let lock = ProfileLock::from_password("super-secret-pass").unwrap();
    assert!(lock.verify("super-secret-pass"));
    assert!(!lock.verify("wrong-pass"));

    let dir = tempdir().unwrap();
    let manager = Manager::open_with_launcher(dir.path().to_path_buf(), None, false, 4, false).unwrap();
    let id = manager
        .quick_create_profile(QuickProfileSpec {
            name: Some("QuickTest".into()),
            browser: Some("safari".into()),
            os: Some("macos".into()),
            folder: Some("Warmup".into()),
            disposable: true,
        })
        .unwrap();
    let snap = manager.store.snapshot().unwrap();
    let profile = snap.profiles.get(&id).unwrap();
    assert!(profile.disposable);
    assert_eq!(profile.name, "QuickTest");

    manager.set_profile_password(id, Some("lock1234")).unwrap();
    assert!(manager.verify_profile_password(id, "lock1234").unwrap());
    assert!(!manager.verify_profile_password(id, "nope").unwrap());

    let records = vec![CookieRecord {
        name: "token".into(),
        value: "xyz".into(),
        domain: Some(".example.org".into()),
        path: Some("/".into()),
        secure: true,
        http_only: false,
        expires: None,
        same_site: None,
        url: None,
    }];
    manager.store.save_profile_cookies(id, &records).unwrap();
    assert_eq!(manager.store.profile_cookies(id).unwrap().len(), 1);
    manager.store.clear_profile_cookies(id).unwrap();
    assert!(manager.store.profile_cookies(id).unwrap().is_empty());
}

#[test]
fn extension_zip_and_crx3_unpacking() {
    let dir = tempdir().unwrap();
    let zip_path = dir.path().join("ext.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(br#"{"manifest_version":3,"name":"Demo","version":"1.0"}"#)
            .unwrap();
        writer.finish().unwrap();
    }
    let unpacked_zip = unpack_extension_archive(dir.path(), &zip_path).unwrap();
    assert!(unpacked_zip.join("manifest.json").is_file());

    let crx_path = dir.path().join("ext.crx");
    let zip_bytes = std::fs::read(&zip_path).unwrap();
    let mut crx_bytes = Vec::new();
    crx_bytes.extend_from_slice(b"Cr24");
    crx_bytes.extend_from_slice(&3u32.to_le_bytes());
    let header = b"hdr!";
    crx_bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    crx_bytes.extend_from_slice(header);
    crx_bytes.extend_from_slice(&zip_bytes);
    std::fs::write(&crx_path, &crx_bytes).unwrap();
    let unpacked_crx = unpack_extension_archive(dir.path(), &crx_path).unwrap();
    assert!(unpacked_crx.join("manifest.json").is_file());
}

#[test]
fn native_chromium_bookmarks_bar_sync() {
    let dir = tempdir().unwrap();
    let settings = ProfileSettings::default();
    let bookmarks = vec![Bookmark {
        id: Uuid::new_v4(),
        title: "Hutr Docs".into(),
        url: "https://example.com/docs".into(),
        targets: std::collections::BTreeSet::new(),
        revision: 1,
    }];
    chromium_prefs::apply_with_folders(dir.path(), &settings, None, &bookmarks).unwrap();
    let file = dir.path().join("Default/Bookmarks");
    assert!(file.is_file());
    let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let children = doc["roots"]["bookmark_bar"]["children"].as_array().unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0]["name"], "Hutr Docs");
}
