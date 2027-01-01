use serde_json::{json, Value};
use std::collections::HashSet;
use tempfile::tempdir;

fn call(data: &std::path::Path, ready: &mut bool, method: &str, params: Value, id: u64) -> Value {
    let req = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    });
    hutr_mcp::respond_for(data, &req, ready, None).expect("expected json-rpc response")
}

#[test]
fn mcp_end_to_end_unique_tools_profiles_cookies_proxies() {
    let dir = tempdir().unwrap();
    let mut ready = false;

    let init = call(dir.path(), &mut ready, "initialize", json!({}), 1);
    assert_eq!(init["result"]["serverInfo"]["name"], "hutr");
    assert!(ready);

    let list = call(dir.path(), &mut ready, "tools/list", json!({}), 2);
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 15);
    let mut names = HashSet::new();
    for t in tools {
        let name = t["name"].as_str().unwrap();
        assert!(names.insert(name.to_owned()), "Duplicate MCP tool: {name}");
    }
    assert!(names.contains("quick_create_profile"));
    assert!(names.contains("launch_clean_auth"));
    assert!(names.contains("move_cursor"));
    assert!(names.contains("execute_browser_step"));
    assert!(names.contains("import_cookies"));
    assert!(names.contains("get_cookies"));
    assert!(names.contains("probe_proxy_ip"));

    let created = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "create_profile", "arguments": {"name": "MCP Agent", "browser": "chrome", "os": "windows"}}),
        3,
    );
    let created_payload: Value =
        serde_json::from_str(created["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let profile_id = created_payload["id"].as_str().unwrap().to_owned();

    let quick = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "quick_create_profile", "arguments": {"browser": "firefox", "os": "linux"}}),
        4,
    );
    assert!(quick["result"]["isError"].is_null());

    let listed = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "list_profiles", "arguments": {}}),
        5,
    );
    let listed_payload: Value =
        serde_json::from_str(listed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(
        listed_payload["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == profile_id)
    );

    let imp = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "import_cookies", "arguments": {"profile_id": profile_id, "text": "[{\"name\":\"a\",\"value\":\"1\",\"domain\":\".example.com\"}]"}}),
        6,
    );
    assert!(imp["result"]["isError"].is_null());

    let got = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "get_cookies", "arguments": {"profile_id": profile_id}}),
        7,
    );
    let got_payload: Value =
        serde_json::from_str(got["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(got_payload["cookies"].as_array().unwrap().len(), 1);

    let exp = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "export_cookies", "arguments": {"profile_id": profile_id, "format": "netscape"}}),
        8,
    );
    assert!(exp["result"]["content"][0]["text"].as_str().unwrap().contains(".example.com"));

    let cleared = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "clear_cookies", "arguments": {"profile_id": profile_id}}),
        9,
    );
    assert!(cleared["result"]["isError"].is_null());

    let px = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "import_proxies", "arguments": {"lines": ["192.0.2.5:8080:u:p"], "persist": false}}),
        10,
    );
    assert!(px["result"]["isError"].is_null());

    let vault = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "vault_status", "arguments": {}}),
        11,
    );
    assert!(vault["result"]["content"][0]["text"].as_str().unwrap().contains("exists"));

    let rt = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "runtime_status", "arguments": {}}),
        12,
    );
    assert!(rt["result"]["content"][0]["text"].as_str().unwrap().contains("targetChromium"));

    for tool_name in [
        "browser_snapshot",
        "browser_take_screenshot",
        "browser_click",
        "browser_type",
        "browser_navigate",
        "browser_release",
    ] {
        assert!(names.contains(tool_name), "Missing direct MCP tool: {tool_name}");
    }
    let snap_tool = tools
        .iter()
        .find(|t| t["name"] == "browser_snapshot")
        .unwrap();
    assert!(snap_tool["inputSchema"]["properties"]["profile_id"].is_object());
    assert!(snap_tool["inputSchema"]["properties"]["tab"].is_object());

    let no_profile = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "browser_snapshot", "arguments": {}}),
        13,
    );
    assert_eq!(no_profile["result"]["isError"], true);

    let released = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "browser_release", "arguments": {}}),
        14,
    );
    assert!(released["result"]["isError"].is_null());
    assert!(
        released["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("released")
    );

    let bad_arg = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "browser_snapshot", "arguments": {"unexpected": 1}}),
        15,
    );
    assert_eq!(bad_arg["error"]["code"], -32602);

    let mut share_ready = true;
    let share_list = hutr_mcp::respond_for(
        dir.path(),
        &json!({"jsonrpc": "2.0", "id": 16, "method": "tools/list", "params": {}}),
        &mut share_ready,
        Some("127.0.0.1:1234"),
    )
    .unwrap();
    let share_snap = share_list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "browser_snapshot")
        .unwrap();
    assert!(share_snap["inputSchema"]["properties"]["profile_id"].is_null());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_tools_do_not_panic_inside_tokio_runtime() {
    let dir = tempdir().unwrap();
    let mut ready = false;

    call(dir.path(), &mut ready, "initialize", json!({}), 1);
    let created = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "quick_create_profile", "arguments": {"browser": "chrome", "os": "windows"}}),
        2,
    );
    assert!(created["result"]["isError"].is_null());
    let payload: Value =
        serde_json::from_str(created["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let profile_id = payload["id"].as_str().unwrap().to_owned();

    let proxies = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "list_proxies", "arguments": {}}),
        3,
    );
    assert!(proxies["result"]["isError"].is_null());

    let cursor = call(
        dir.path(),
        &mut ready,
        "tools/call",
        json!({"name": "move_cursor", "arguments": {"profile_id": profile_id, "x": 100, "y": 100}}),
        4,
    );
    assert_eq!(cursor["result"]["isError"], true);
}

#[test]
fn mcp_edit_storage_preview_and_global_confirmations() {
    let parent = tempdir().unwrap();
    let data = parent.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let mut ready = false;

    call(&data, &mut ready, "initialize", json!({}), 1);
    let list = call(&data, &mut ready, "tools/list", json!({}), 2);
    let tools = list["result"]["tools"].as_array().unwrap();
    let mut names = HashSet::new();
    for t in tools {
        let name = t["name"].as_str().unwrap();
        assert!(names.insert(name.to_owned()), "Duplicate MCP tool: {name}");
    }
    for required in [
        "get_profile_details",
        "update_profile",
        "list_presets",
        "update_preset",
        "delete_preset",
        "get_storage_config",
        "configure_storage",
        "list_engines",
        "install_engine",
        "list_extensions",
        "manage_extension",
        "system_diagnostics",
    ] {
        assert!(names.contains(required), "Missing MCP tool: {required}");
    }

    let created = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "create_profile", "arguments": {"name": "Editable", "browser": "chrome", "os": "windows"}}),
        3,
    );
    let profile_id = serde_json::from_str::<Value>(
        created["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let updated = call(
        &data,
        &mut ready,
        "tools/call",
        json!({
            "name": "update_profile",
            "arguments": {
                "profile_id": profile_id,
                "timezone": "Europe/Berlin",
                "webrtc_mode": "disabled",
                "system_chrome": true,
                "shared_folders": true
            }
        }),
        4,
    );
    assert!(updated["result"]["isError"].is_null());

    let details_raw = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "get_profile_details", "arguments": {"profile_id": profile_id}}),
        5,
    );
    let details: Value = serde_json::from_str(
        details_raw["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(details["settings"]["emulation"]["timezone"], "Europe/Berlin");
    assert_eq!(details["settings"]["emulation"]["webrtcMode"], "disabled");
    assert_eq!(details["workspace"]["system_chrome"], true);
    assert_eq!(details["workspace"]["shared_folders"], true);

    let preset_created = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "create_preset", "arguments": {"name": "TempPreset", "os": "linux"}}),
        6,
    );
    let preset_id = serde_json::from_str::<Value>(
        preset_created["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let del_preview_raw = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "delete_preset", "arguments": {"preset_id": preset_id}}),
        7,
    );
    let del_preview: Value = serde_json::from_str(
        del_preview_raw["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(del_preview["requiresConfirmation"], true);

    let del_confirm = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "delete_preset", "arguments": {"preset_id": preset_id, "confirm": true}}),
        8,
    );
    assert!(del_confirm["result"]["isError"].is_null());

    let media_src = data.join("media");
    std::fs::create_dir_all(&media_src).unwrap();
    std::fs::write(media_src.join("clip.y4m"), b"media-bytes").unwrap();
    let media_dst = parent.path().join("media-alt");

    let storage_preview_raw = call(
        &data,
        &mut ready,
        "tools/call",
        json!({
            "name": "configure_storage",
            "arguments": {
                "scope": "media",
                "target_path": media_dst,
                "copy_data": true,
                "remove_old": true
            }
        }),
        9,
    );
    let storage_preview: Value = serde_json::from_str(
        storage_preview_raw["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(storage_preview["requiresConfirmation"], true);
    assert!(!data.join("storage.json").exists());
    assert!(media_src.join("clip.y4m").exists());

    let storage_apply_raw = call(
        &data,
        &mut ready,
        "tools/call",
        json!({
            "name": "configure_storage",
            "arguments": {
                "scope": "media",
                "target_path": media_dst,
                "copy_data": true,
                "remove_old": true,
                "confirm": true
            }
        }),
        10,
    );
    let storage_apply: Value = serde_json::from_str(
        storage_apply_raw["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(storage_apply["applied"], true);
    assert_eq!(std::fs::read(media_dst.join("clip.y4m")).unwrap(), b"media-bytes");
    assert_eq!(hutr_core::paths::AppDirs::load(&data).media_dir(), media_dst);

    let eng_preview_raw = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "install_engine", "arguments": {}}),
        11,
    );
    let eng_preview: Value = serde_json::from_str(
        eng_preview_raw["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(eng_preview["requiresConfirmation"], true);

    let diag_raw = call(
        &data,
        &mut ready,
        "tools/call",
        json!({"name": "system_diagnostics", "arguments": {}}),
        12,
    );
    let diag_text = diag_raw["result"]["content"][0]["text"].as_str().unwrap();
    let diag: Value = serde_json::from_str(diag_text).unwrap();
    assert_eq!(diag["version"], env!("CARGO_PKG_VERSION"));
    assert!(!diag_text.to_ascii_lowercase().contains("bearer"));
}
