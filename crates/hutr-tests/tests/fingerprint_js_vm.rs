use hutr_core::{model::BrowserOs, presets::randomize_persona, types::TargetBrowser};
use hutr_fingerprint::{
    headers_rules::generate_header_rules,
    js_generator::generate_fingerprint_script_with_version,
};
use std::process::Command;

fn run_node(script: &str) {
    let out = Command::new("node")
        .arg("-e")
        .arg(script)
        .output()
        .expect("node must be installed");
    assert!(
        out.status.success(),
        "node failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn fingerprint_js_executes_cleanly_in_node_vm() {
    let mut em = randomize_persona(TargetBrowser::Chrome, BrowserOs::Windows, Some("135.0.7049.42"));
    em.canvas_noise = true;
    em.audio_noise = true;
    em.disable_webgpu = true;
    em.noise_seed = Some(424242);
    let injected = generate_fingerprint_script_with_version(&em, Some("135.0.7049.42"));
    let escaped = serde_json::to_string(&injected).unwrap();

    let harness = format!(
        r#"
const vm = require("vm");
const assert = require("assert");
function makeMockWindow() {{
  const pixels = new Uint8ClampedArray([100, 110, 120, 255, 130, 140, 150, 255, 160, 170, 180, 255, 190, 200, 210, 255]);
  function HTMLCanvasElement() {{}}
  HTMLCanvasElement.prototype.width = 2;
  HTMLCanvasElement.prototype.height = 2;
  HTMLCanvasElement.prototype.getContext = function() {{
    return {{
      getImageData: () => ({{ data: new Uint8ClampedArray(pixels), width: 2, height: 2 }}),
      putImageData: function(d) {{ this._last = d; }},
      drawImage: function() {{}}
    }};
  }};
  HTMLCanvasElement.prototype.toDataURL = function() {{ return "data:image/png;base64,MOCK"; }};
  HTMLCanvasElement.prototype.toBlob = function(cb) {{ cb({{ size: 4 }}); }};
  function AudioBuffer() {{
    this._ch = new Float32Array([0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8]);
  }}
  AudioBuffer.prototype.getChannelData = function() {{ return this._ch; }};
  function RTCPeerConnection() {{}}
  const navigator = {{
    userAgent: "orig",
    appVersion: "orig",
    platform: "Win32",
    vendor: "Google Inc.",
    productSub: "20030107",
    language: "en-US",
    languages: ["en-US"],
    hardwareConcurrency: 2,
    deviceMemory: 2,
    maxTouchPoints: 0,
    gpu: {{ requestAdapter: async () => ({{}}) }},
    userAgentData: {{ brands: [] }}
  }};
  const sandbox = {{
    navigator,
    screen: {{ width: 800, height: 600, availWidth: 800, availHeight: 560, colorDepth: 24 }},
    devicePixelRatio: 1,
    HTMLCanvasElement,
    CanvasRenderingContext2D: function() {{}},
    OffscreenCanvas: undefined,
    AudioBuffer,
    RTCPeerConnection,
    Uint8ClampedArray,
    Float32Array,
    chrome: {{}}
  }};
  sandbox.window = sandbox;
  sandbox.self = sandbox;
  sandbox.globalThis = sandbox;
  return sandbox;
}}
const sb = makeMockWindow();
vm.createContext(sb);
vm.runInContext({escaped}, sb);

const fnStr = vm.runInContext("Function.prototype.toString.call(HTMLCanvasElement.prototype.toDataURL)", sb);
assert(fnStr.includes("[native code]"), "toDataURL must mask toString as native code: " + fnStr);

const c = new sb.HTMLCanvasElement();
const d1 = c.toDataURL();
const d2 = c.toDataURL();
assert.strictEqual(d1, d2, "toDataURL must be deterministic and non-recursive");

let blobCalled = false;
c.toBlob(() => {{ blobCalled = true; }});
assert.strictEqual(blobCalled, true, "toBlob must invoke callback without recursion");

const ab = new sb.AudioBuffer();
const ch1 = Array.from(ab.getChannelData(0));
const ch2 = Array.from(ab.getChannelData(0));
assert.deepStrictEqual(ch1, ch2, "AudioBuffer noise must be idempotent per channel");

assert.strictEqual(sb.navigator.gpu, undefined, "disableWebgpu must remove navigator.gpu");
assert.strictEqual(sb.navigator.webdriver, false, "navigator.webdriver must be false");
"#
    );
    run_node(&harness);
}

#[test]
fn safari_and_firefox_strip_client_hints_in_js_and_headers() {
    for (browser, os) in [
        (TargetBrowser::Safari, BrowserOs::Macos),
        (TargetBrowser::Firefox, BrowserOs::Linux),
    ] {
        let em = randomize_persona(browser, os, Some("135.0.7049.42"));
        let rules = generate_header_rules(&em, Some("135.0.7049.42"));
        let headers = rules[0]["action"]["requestHeaders"].as_array().unwrap();
        assert!(
            headers
                .iter()
                .any(|h| h["header"] == "Sec-CH-UA" && h["operation"] == "remove"),
            "{browser:?} must strip Sec-CH-UA"
        );
        let injected = generate_fingerprint_script_with_version(&em, Some("135.0.7049.42"));
        let escaped = serde_json::to_string(&injected).unwrap();
        let harness = format!(
            r#"
const vm = require("vm");
const assert = require("assert");
const navigator = {{
  userAgent: "orig",
  userAgentData: {{ brands: [] }},
  deviceMemory: 8
}};
const sb = {{
  navigator,
  screen: {{}},
  chrome: {{}}
}};
sb.window = sb;
sb.self = sb;
sb.globalThis = sb;
vm.createContext(sb);
vm.runInContext({escaped}, sb);
assert.strictEqual(sb.navigator.userAgentData, undefined, "non-Chromium must remove userAgentData");
assert.strictEqual(sb.navigator.deviceMemory, undefined, "non-Chromium must remove deviceMemory");
"#
        );
        run_node(&harness);
    }
}

#[test]
fn ios_and_android_presets_match_mobile_fingerprint_and_headers() {
    let ios = hutr_core::presets::get_persona_preset(
        TargetBrowser::Safari,
        BrowserOs::Ios,
        Some("135.0.7049.42"),
    );
    let ios_rules = generate_header_rules(&ios, Some("135.0.7049.42"));
    let ios_headers = ios_rules[0]["action"]["requestHeaders"].as_array().unwrap();
    assert!(
        ios_headers
            .iter()
            .any(|h| h["header"] == "Sec-CH-UA" && h["operation"] == "remove"),
        "iOS must strip Sec-CH-UA"
    );
    let ios_js = generate_fingerprint_script_with_version(&ios, Some("135.0.7049.42"));
    let ios_escaped = serde_json::to_string(&ios_js).unwrap();
    run_node(&format!(
        r#"
const vm = require("vm");
const assert = require("assert");
const sb = {{
  navigator: {{ userAgent: "orig", userAgentData: {{ brands: [] }}, deviceMemory: 8 }},
  screen: {{}},
  Screen: function() {{}},
  chrome: {{}}
}};
sb.window = sb;
sb.self = sb;
sb.globalThis = sb;
vm.createContext(sb);
vm.runInContext({ios_escaped}, sb);
assert.strictEqual(sb.navigator.platform, "iPhone");
assert.strictEqual(sb.navigator.vendor, "Apple Computer, Inc.");
assert.strictEqual(sb.navigator.maxTouchPoints, 5);
assert.strictEqual(sb.navigator.userAgentData, undefined);
assert.strictEqual(sb.navigator.deviceMemory, undefined);
assert.strictEqual(sb.Screen.prototype.availHeight, sb.Screen.prototype.height);
"#
    ));

    let ios_chrome = hutr_core::presets::get_persona_preset(
        TargetBrowser::Chrome,
        BrowserOs::Ios,
        Some("135.0.7049.42"),
    );
    let ios_chrome_rules = generate_header_rules(&ios_chrome, Some("135.0.7049.42"));
    let ios_chrome_headers = ios_chrome_rules[0]["action"]["requestHeaders"]
        .as_array()
        .unwrap();
    assert!(
        ios_chrome_headers
            .iter()
            .any(|h| h["header"] == "Sec-CH-UA" && h["operation"] == "remove"),
        "iOS Chrome uses WebKit and must strip Sec-CH-UA"
    );

    let android = hutr_core::presets::get_persona_preset(
        TargetBrowser::Chrome,
        BrowserOs::Android,
        Some("135.0.7049.42"),
    );
    let android_rules = generate_header_rules(&android, Some("135.0.7049.42"));
    let android_headers = android_rules[0]["action"]["requestHeaders"]
        .as_array()
        .unwrap();
    assert!(android_headers
        .iter()
        .any(|h| h["header"] == "Sec-CH-UA-Platform" && h["value"] == "\"Android\""));
    assert!(android_headers
        .iter()
        .any(|h| h["header"] == "Sec-CH-UA-Mobile" && h["value"] == "?1"));
    let android_js = generate_fingerprint_script_with_version(&android, Some("135.0.7049.42"));
    let android_escaped = serde_json::to_string(&android_js).unwrap();
    run_node(&format!(
        r#"
const vm = require("vm");
const assert = require("assert");
const sb = {{
  navigator: {{ userAgent: "orig", userAgentData: {{ brands: [] }}, deviceMemory: 4 }},
  screen: {{}},
  Screen: function() {{}},
  chrome: {{}}
}};
sb.window = sb;
sb.self = sb;
sb.globalThis = sb;
vm.createContext(sb);
vm.runInContext({android_escaped}, sb);
assert.strictEqual(sb.navigator.platform, "Linux armv8l");
assert.strictEqual(sb.navigator.vendor, "Google Inc.");
assert.strictEqual(sb.navigator.maxTouchPoints, 5);
assert.strictEqual(sb.navigator.userAgentData.mobile, true);
assert.strictEqual(sb.navigator.userAgentData.platform, "Android");
assert.strictEqual(sb.Screen.prototype.availHeight, sb.Screen.prototype.height);
"#
    ));
}

#[test]
fn chrome_fingerprint_preserves_navigator_prototype_and_headers() {
    let mut em = randomize_persona(TargetBrowser::Chrome, BrowserOs::Windows, Some("135.0.7049.42"));
    em.canvas_noise = false;
    em.audio_noise = false;
    let rules = generate_header_rules(&em, Some("135.0.7049.42"));
    let headers = rules[0]["action"]["requestHeaders"].as_array().unwrap();
    assert!(
        !headers
            .iter()
            .any(|h| h["header"] == "X-Client-Data" && h["operation"] == "remove"),
        "Chrome profile must not strip X-Client-Data"
    );
    let injected = generate_fingerprint_script_with_version(&em, Some("135.0.7049.42"));
    let escaped = serde_json::to_string(&injected).unwrap();
    run_node(&format!(
        r#"
const vm = require("vm");
const assert = require("assert");
function Navigator() {{}}
function NavigatorUAData() {{}}
Navigator.prototype.webdriver = false;
Navigator.prototype.userAgent = "orig";
Navigator.prototype.appVersion = "orig";
Navigator.prototype.platform = "Win32";
Navigator.prototype.vendor = "Google Inc.";
Navigator.prototype.productSub = "20030107";
Navigator.prototype.language = "en-US";
Navigator.prototype.languages = ["en-US"];
Navigator.prototype.hardwareConcurrency = 4;
Navigator.prototype.deviceMemory = 8;
Navigator.prototype.maxTouchPoints = 0;
Navigator.prototype.userAgentData = new NavigatorUAData();
const navigator = new Navigator();
const sb = {{
  Navigator,
  NavigatorUAData,
  navigator,
  screen: {{}},
  chrome: {{}}
}};
sb.window = sb;
sb.self = sb;
sb.globalThis = sb;
vm.createContext(sb);
vm.runInContext({escaped}, sb);
assert.deepStrictEqual(Object.getOwnPropertyNames(sb.navigator), []);
assert.deepStrictEqual(Object.getOwnPropertySymbols(sb), []);
assert.strictEqual(sb.navigator.userAgentData instanceof sb.NavigatorUAData, true);
assert.strictEqual(sb.navigator.userAgentData.platform, "Windows");
"#
    ));
}
