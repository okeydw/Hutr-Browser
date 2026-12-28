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
