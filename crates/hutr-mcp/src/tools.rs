use serde_json::{Value, json};

pub fn catalog(include_browser_actions: bool) -> Vec<Value> {
    let tool_full = |name: &str, description: &str, props: Value, required: Value, read: bool, destructive: bool| {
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
                "readOnlyHint": read,
                "destructiveHint": destructive
            }
        })
    };
    let tool = |name: &str, description: &str, props: Value, required: Value, read: bool| {
        tool_full(name, description, props, required, read, false)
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
            "Create a new browser profile with optional browser persona, OS, preset ID, folder, proxy ID, and disposable flag. Rule: reuse one profile per chat session (check list_profiles first); only create extra profiles if the user explicitly asks to work with multiple profiles.",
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
            "Quickly create a profile with a randomized antidetect fingerprint persona. Rule: reuse one profile per chat session (check list_profiles first); only create extra profiles if the user explicitly asks to work with multiple profiles.",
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
            "get_profile_details",
            "Read settings, emulation/privacy summary, workspace options, and resolved directories of an MCP-enabled profile.",
            json!({
                "profile_id": {"type": "string"}
            }),
            json!(["profile_id"]),
            true,
        ),
        tool(
            "update_profile",
            "Update an MCP-enabled profile: name, proxy, start URLs, icon, preset, folder, disposable flag, emulation/privacy settings, or workspace engine options (shared_folders, system_chrome, managed_engine_id).",
            json!({
                "profile_id": {"type": "string"},
                "name": {"type": "string", "minLength": 1, "maxLength": 120},
                "proxy_id": {"type": "string"},
                "start_urls": {"type": "array", "items": {"type": "string"}},
                "icon": {"type": "string", "maxLength": 33000},
                "icon_color": {"type": "integer", "minimum": 0, "maximum": 9},
                "preset_id": {"type": "string"},
                "folder": {"type": "string", "maxLength": 80},
                "disposable": {"type": "boolean"},
                "timezone": {"type": "string"},
                "locale": {"type": "string"},
                "webrtc_mode": {"type": "string", "enum": ["disabled", "proxy_only", "real"]},
                "canvas_noise": {"type": "boolean"},
                "audio_noise": {"type": "boolean"},
                "disable_webgpu": {"type": "boolean"},
                "window_size": {"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2},
                "block_trackers": {"type": "boolean"},
                "clean_utm": {"type": "boolean"},
                "clean_click_ids": {"type": "boolean"},
                "block_third_party_cookies": {"type": "boolean"},
                "do_not_track": {"type": "boolean"},
                "shared_folders": {"type": "boolean"},
                "system_chrome": {"type": "boolean"},
                "managed_engine_id": {"type": "string"}
            }),
            json!(["profile_id"]),
            false,
        ),
        tool(
            "list_presets",
            "List configured antidetect and privacy presets.",
            json!({}),
            json!([]),
            true,
        ),
        tool(
            "update_preset",
            "Update an existing antidetect & privacy preset.",
            json!({
                "preset_id": {"type": "string"},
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
            json!(["preset_id"]),
            false,
        ),
        tool_full(
            "delete_preset",
            "GLOBAL ACTION: Delete a preset. Always call first without confirm: true to preview affected profiles, show to the user, and call with confirm: true only after explicit user approval.",
            json!({
                "preset_id": {"type": "string"},
                "confirm": {"type": "boolean"}
            }),
            json!(["preset_id"]),
            false,
            true,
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
        tool(
            "get_storage_config",
            "Get active data directory, source, StorageConfig overrides, resolved paths and disk free space for all 7 storage categories, and log file paths.",
            json!({}),
            json!([]),
            true,
        ),
        tool_full(
            "configure_storage",
            "GLOBAL ACTION: Change or migrate Hutr data directory or any storage category (profiles, workspaces, engines, media, screenshots, extensions, vault). Always call first with confirm=false (default) to get a dry-run preview, show it to the user, and call with confirm=true only after explicit user approval.",
            json!({
                "scope": {"type": "string", "enum": ["root", "profiles", "workspaces", "engines", "media", "screenshots", "extensions", "vault"]},
                "target_path": {"type": "string"},
                "copy_data": {"type": "boolean"},
                "remove_old": {"type": "boolean"},
                "confirm": {"type": "boolean"}
            }),
            json!(["scope"]),
            false,
            true,
        ),
        tool(
            "list_engines",
            "List installed managed Chromium builds, target package metadata, default Chromium path, system Google Chrome path, and enginesDir.",
            json!({}),
            json!([]),
            true,
        ),
        tool_full(
            "install_engine",
            "GLOBAL ACTION: Download or install a Chromium engine module (~220 MB). Always call first with confirm=false (default) for a preview, ask user confirmation, and call with confirm=true only after explicit approval.",
            json!({
                "source_path": {"type": "string"},
                "confirm": {"type": "boolean"}
            }),
            json!([]),
            false,
            true,
        ),
        tool(
            "list_extensions",
            "List installed browser extensions and optionally filter/mark status for a specific profile_id.",
            json!({
                "profile_id": {"type": "string"}
            }),
            json!([]),
            true,
        ),
        tool_full(
            "manage_extension",
            "Manage browser extension modules. assign toggles an already installed extension for an MCP-enabled profile. install and remove are GLOBAL ACTIONS requiring confirm=false preview, showing it to the user, and confirm=true only after explicit approval.",
            json!({
                "action": {"type": "string", "enum": ["install", "assign", "remove"]},
                "source_path": {"type": "string"},
                "extension_id": {"type": "string"},
                "profile_id": {"type": "string"},
                "enabled": {"type": "boolean"},
                "confirm": {"type": "boolean"}
            }),
            json!(["action"]),
            false,
            true,
        ),
        tool(
            "system_diagnostics",
            "Return Hutr version, OS/architecture, CPU threads, target/detected Chromium, system Google Chrome, data directory and source, disk free space, and log file paths (never secrets).",
            json!({}),
            json!([]),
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
