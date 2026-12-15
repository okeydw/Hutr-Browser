use hutr_sdk::{Client, ProfileInfo, ProfileRuntime};
use serde_json::json;
use uuid::Uuid;

#[test]
fn local_client_is_constructible_without_a_browser() {
    assert!(Client::new("http://127.0.0.1:8123", "fixture").is_ok());
    assert!(Client::new("http://example.test", "fixture").is_err());
}

#[test]
fn local_profile_wire_format_round_trips() {
    let data = json!({
        "id": "00000000-0000-0000-0000-000000000001",
        "name": "Почта",
        "runtime": "local",
        "open": false,
        "webdriver": false,
        "tabCount": 0
    });
    let profile: ProfileInfo = serde_json::from_value(data.clone()).unwrap();
    assert_eq!(profile.id, Uuid::from_u128(1));
    assert_eq!(profile.runtime, ProfileRuntime::Local);
    assert!(!profile.isolated_window);
    assert_eq!(serde_json::to_value(profile).unwrap(), data);
}
