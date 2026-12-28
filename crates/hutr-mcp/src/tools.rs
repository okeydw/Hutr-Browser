use serde_json::{Value, json};

pub fn catalog(include_browser_actions: bool) -> Vec<Value> {
    let tool = |name: &str, description: &str, props: Value, required: Value, read: bool| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": props,
                "required": required,
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": read
            }
        })
    };
    let mut list = vec![
        tool(
            "list_profiles",
            "List local profiles explicitly shared in Hutr, 50 per page. Includes name, ID, last launch.",
            json!({"offset": {"type": "integer", "minimum": 0}}),
            json!([]),
            true,
        ),
        tool(
            "runtime_status",
            "Hutr build version, host platform, and target bundled Chromium version.",
            json!({}),
            json!([]),
            true,
        ),
        tool(
            "create_preset",
            "Create an antidetect & privacy preset that profiles can inherit from.",
            json!({
                "name": {"type": "string", "minLength": 1, "maxLength": 120},
                "browser": {"type": "string", "enum": ["chrome", "edge", "safari", "firefox"]},
                "os": {"type": "string", "enum": ["windows", "macos", "linux", "android", "ios"]},
                "search_engine": {"type": "string", "enum": ["duckduckgo", "brave", "google", "bing", "yandex", "chromium"]},
                "timezone": {"type": "string"},
                "locale": {"type": "string"},
                "webrtc_mode": {"type": "string", "enum": ["disabled", "proxy_only", "real"]},
                "canvas_noise": {"type": "boolean"},
                "audio_noise": {"type": "boolean"},
                "disable_webgpu": {"type": "boolean"},
                "block_trackers": {"type": "boolean"},
                "clean_utm": {"type": "boolean"},
                "clean_click_ids": {"type": "boolean"},
                "block_third_party_cookies": {"type": "boolean"},
                "do_not_track": {"type": "boolean"},
                "block_location": {"type": "boolean"},
                "block_camera": {"type": "boolean"},
                "block_microphone": {"type": "boolean"},
                "hide_profile_name": {"type": "boolean"},
                "referer": {"type": "string", "enum": ["default", "third_party", "all"]},
                "window_size": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2}
            }),
            json!(["name"]),
            false,
        ),
        tool(
            "create_profile",
            "Create a new browser profile with optional browser persona, OS, preset ID, folder, proxy ID, and disposable flag.",
            json!({
                "name": {"type": "string", "minLength": 1, "maxLength": 120},
                "browser": {"type": "string", "enum": ["chrome", "edge", "safari", "firefox"]},
                "os": {"type": "string", "enum": ["windows", "macos", "linux", "android", "ios"]},
                "preset_id": {"type": "string"},
                "folder": {"type": "string", "maxLength": 80},
                "proxy_id": {"type": "string"},
                "disposable": {"type": "boolean"},
                "icon": {"type": "string", "maxLength": 33000},
                "icon_color": {"type": "integer", "minimum": 0, "maximum": 9}
            }),
            json!(["name"]),
            false,
        ),
        tool(
            "quick_create_profile",
            "Quickly create a profile with a randomized antidetect fingerprint persona.",
            json!({
                "name": {"type": "string", "maxLength": 120},
                "browser": {"type": "string", "enum": ["chrome", "edge", "safari", "firefox"]},
                "os": {"type": "string", "enum": ["windows", "macos", "linux", "android", "ios"]},
                "folder": {"type": "string", "maxLength": 80},
                "disposable": {"type": "boolean"}
            }),
            json!([]),
            false,
        ),
        tool(
            "update_profile",
            "Update an existing profile name, proxy binding, or start URLs.",
            json!({
                "profile_id": {"type": "string"},
                "name": {"type": "string", "minLength": 1, "maxLength": 120},
                "proxy_id": {"type": "string"},
                "start_urls": {"type": "array", "items": {"type": "string"}},
                "icon": {"type": "string", "maxLength": 33000},
                "icon_color": {"type": "integer", "minimum": 0, "maximum": 9}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "delete_profile",
            "Delete a stopped profile and optionally remove its Chromium data directory from disk.",
            json!({
                "profile_id": {"type": "string"},
                "wipe_disk": {"type": "boolean"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "launch_profile",
            "Launch a profile by UUID, optionally in headless mode.",
            json!({
                "profile_id": {"type": "string"},
                "headless": {"type": "boolean"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "launch_clean_auth",
            "Launch a stopped local profile cleanly without CDP, extensions, or JS injection (preferring system Google Chrome) for Google Account login; cookies persist in the profile directory.",
            json!({
                "profile_id": {"type": "string"},
                "url": {"type": "string"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "stop_profile",
            "Stop a running profile by UUID.",
            json!({
                "profile_id": {"type": "string"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "list_tabs",
            "List all open tabs of a running profile with their target ID, title, URL, and active flag.",
            json!({
                "profile_id": {"type": "string"}
            }),
            json!(["profile_id"]),
            true,
        ),
        tool(
            "open_tab",
            "Open a new tab in a running profile (optionally in the background) and return its target ID.",
            json!({
                "profile_id": {"type": "string"},
                "url": {"type": "string"},
                "background": {"type": "boolean"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "activate_tab",
            "Bring a specific tab to the foreground and make it the default target tab for a running profile.",
            json!({
                "profile_id": {"type": "string"},
                "tab": {"type": "string"}
            }),
            json!(["profile_id", "tab"]),
            false,
        ),
        tool(
            "close_tab",
            "Close a specific tab in a running profile (cannot close the last remaining tab).",
            json!({
                "profile_id": {"type": "string"},
                "tab": {"type": "string"}
            }),
            json!(["profile_id", "tab"]),
            false,
        ),
        tool(
            "start_synchronizer",
            "Start mirroring clicks, scroll, keyboard input, and tab/URL navigation from a master profile window to one or more follower profile windows.",
            json!({
                "master_id": {"type": "string"},
                "follower_ids": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 16},
                "clicks": {"type": "boolean"},
                "scroll": {"type": "boolean"},
                "keyboard": {"type": "boolean"},
                "navigation": {"type": "boolean"},
                "jitter": {"type": "boolean"}
            }),
            json!(["master_id", "follower_ids"]),
            false,
        ),
        tool(
            "stop_synchronizer",
            "Stop active window synchronization across profiles.",
            json!({}),
            json!([]),
            false,
        ),
        tool(
            "synchronizer_status",
            "Get current synchronizer state, master, followers, options, and synced event counter.",
            json!({}),
            json!([]),
            true,
        ),
        tool(
            "tile_windows",
            "Arrange 2 to 16 open profile browser windows in a balanced grid across the screen.",
            json!({
                "profile_ids": {"type": "array", "items": {"type": "string"}, "minItems": 2, "maxItems": 16}
            }),
            json!(["profile_ids"]),
            false,
        ),
        tool(
            "move_cursor",
            "Move the browser cursor smoothly along a human-like Bezier curve to a CSS/role selector or (x, y) coordinates, with optional click, smooth wheel scroll, and visible AI cursor overlay.",
            json!({
                "profile_id": {"type": "string"},
                "selector": {"type": "string"},
                "x": {"type": "number", "minimum": 0, "maximum": 16384},
                "y": {"type": "number", "minimum": 0, "maximum": 16384},
                "from_x": {"type": "number", "minimum": 0, "maximum": 16384},
                "from_y": {"type": "number", "minimum": 0, "maximum": 16384},
                "duration_ms": {"type": "integer", "minimum": 60, "maximum": 5000},
                "click": {"type": "boolean"},
                "scroll_y": {"type": "integer", "minimum": -5000, "maximum": 5000},
                "show_cursor": {"type": "boolean"},
                "tab": {"type": "string"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "execute_browser_step",
            "Execute an interaction step (open, wait, check, click, fill, read, screenshot) on a running profile tab.",
            json!({
                "profile_id": {"type": "string"},
                "action": {"type": "string", "enum": ["open", "wait", "check", "click", "fill", "read", "screenshot"]},
                "url": {"type": "string"},
                "selector": {"type": "string"},
                "value": {"type": "string"},
                "condition": {"type": "string", "enum": ["visible", "hidden", "missing", "text_equals", "text_contains", "enabled", "disabled", "checked", "unchecked"]},
                "expected": {"type": "string"},
                "timeout_ms": {"type": "integer", "minimum": 100, "maximum": 60000},
                "tab": {"type": "string"}
            }),
            json!(["profile_id", "action"]),
            false,
        ),
        tool(
            "get_cookies",
            "Get cookies for a profile (live from Chromium when running, otherwise staged from SQLite).",
            json!({"profile_id": {"type": "string"}}),
            json!(["profile_id"]),
            true,
        ),
        tool(
            "import_cookies",
            "Import cookies in JSON, Netscape, or Base64 format into a profile.",
            json!({
                "profile_id": {"type": "string"},
                "text": {"type": "string", "minLength": 1}
            }),
            json!(["profile_id", "text"]),
            false,
        ),
        tool(
            "export_cookies",
            "Export profile cookies in json or netscape format.",
            json!({
                "profile_id": {"type": "string"},
                "format": {"type": "string", "enum": ["json", "netscape"]}
            }),
            json!(["profile_id"]),
            true,
        ),
        tool(
            "clear_cookies",
            "Clear all staged and live cookies for a profile.",
            json!({"profile_id": {"type": "string"}}),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "cookie_robot",
            "Warm up a profile by visiting URLs sequentially with brief scrolling to collect cookies.",
            json!({
                "profile_id": {"type": "string"},
                "urls": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 50},
                "dwell_secs": {"type": "integer", "minimum": 1, "maxItems": 30},
                "headless": {"type": "boolean"},
                "close_after": {"type": "boolean"}
            }),
            json!(["profile_id", "urls"]),
            false,
        ),
        tool(
            "list_proxies",
            "List configured proxies and tunnels (secrets excluded).",
            json!({}),
            json!([]),
            true,
        ),
        tool(
            "import_proxies",
            "Import one or more proxy lines (URL or host:port:user:pass).",
            json!({
                "lines": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 250},
                "persist": {"type": "boolean"}
            }),
            json!(["lines"]),
            false,
        ),
        tool(
            "probe_proxy_ip",
            "Check exit IP, country code, latency, and suggested timezone/locale for a proxy or tunnel.",
            json!({"proxy_id": {"type": "string"}}),
            json!(["proxy_id"]),
            true,
        ),
        tool(
            "vault_status",
            "Check whether the local KeePass password vault file exists.",
            json!({}),
            json!([]),
            true,
        ),
        tool(
            "vault_list_entries",
            "List password vault entries (titles, usernames, URLs only, never secrets) using master password.",
            json!({
                "master_password": {"type": "string", "minLength": 1},
                "query": {"type": "string"},
                "profile_id": {"type": "string"}
            }),
            json!(["master_password"]),
            true,
        ),
    ];
    if include_browser_actions {
        list.extend(hutr_launcher::copilot::actions::tools());
    } else {
        for mut tool in hutr_launcher::copilot::actions::tools() {
            if tool["name"].as_str() != Some("browser_release")
                && let Some(props) = tool["inputSchema"]["properties"].as_object_mut()
            {
                props.insert("profile_id".into(), json!({"type": "string"}));
                props.insert("tab".into(), json!({"type": "string"}));
            }
            list.push(tool);
        }
    }
    list
}
