use crate::{
    constants::BUNDLED_CHROMIUM_VERSION,
    model::{BrowserOs, Emulation},
    types::TargetBrowser,
};
use rand::Rng;

pub fn major_version(engine_version: Option<&str>) -> String {
    let raw = engine_version
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(BUNDLED_CHROMIUM_VERSION);
    raw.split('.')
        .next()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or("156")
        .to_owned()
}

fn gpu_pool(os: BrowserOs) -> &'static [(&'static str, &'static str, &'static str)] {
    match os {
        BrowserOs::Windows => &[
            ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)", "DESKTOP-WIN-RTX"),
            ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)", "DESKTOP-GAMER"),
            ("Google Inc. (Intel)", "ANGLE (Intel, Intel(R) UHD Graphics 630 Direct3D11 vs_5_0 ps_5_0, D3D11)", "DESKTOP-OFFICE"),
            ("Google Inc. (AMD)", "ANGLE (AMD, AMD Radeon RX 6700 XT Direct3D11 vs_5_0 ps_5_0, D3D11)", "WORKSTATION-AMD"),
        ],
        BrowserOs::Macos => &[
            ("Google Inc. (Apple)", "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)", "MacBook-Pro-M2"),
            ("Google Inc. (Apple)", "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)", "MacBook-Air-M3"),
            ("Google Inc. (Apple)", "ANGLE (Apple, ANGLE Metal Renderer: Apple M1 Pro, Unspecified Version)", "MacBook-Pro-M1"),
        ],
        BrowserOs::Linux => &[
            ("Google Inc. (Mesa)", "ANGLE (Mesa, Mesa Intel(R) UHD Graphics 630, OpenGL 4.6)", "LINUX-WORKSTATION"),
            ("Google Inc. (Mesa)", "ANGLE (Mesa, AMD Radeon RX 580 Series (polaris10), OpenGL 4.6)", "DEV-UBUNTU"),
            ("Google Inc. (NVIDIA)", "ANGLE (NVIDIA, NVIDIA GeForce GTX 1660, OpenGL 4.6)", "LINUX-DESKTOP"),
        ],
    }
}

pub fn build_user_agent(browser: TargetBrowser, os: BrowserOs, engine_version: Option<&str>) -> String {
    let major = major_version(engine_version);
    let os_token = match (browser, os) {
        (TargetBrowser::Firefox, BrowserOs::Windows) => "Windows NT 10.0; Win64; x64; rv:136.0",
        (TargetBrowser::Firefox, BrowserOs::Macos) => "Macintosh; Intel Mac OS X 10.15; rv:136.0",
        (TargetBrowser::Firefox, BrowserOs::Linux) => "X11; Linux x86_64; rv:136.0",
        (_, BrowserOs::Windows) => "Windows NT 10.0; Win64; x64",
        (_, BrowserOs::Macos) => "Macintosh; Intel Mac OS X 10_15_7",
        (_, BrowserOs::Linux) => "X11; Linux x86_64",
    };
    match browser {
        TargetBrowser::Chrome => {
            format!("Mozilla/5.0 ({os_token}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36")
        }
        TargetBrowser::Edge => {
            format!("Mozilla/5.0 ({os_token}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0")
        }
        TargetBrowser::Safari => {
            format!("Mozilla/5.0 ({os_token}) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15")
        }
        TargetBrowser::Firefox => {
            format!("Mozilla/5.0 ({os_token}) Gecko/20100101 Firefox/136.0")
        }
    }
}

pub fn get_preset(os: BrowserOs) -> Emulation {
    get_persona_preset(TargetBrowser::Chrome, os, None)
}

pub fn get_persona_preset(
    browser: TargetBrowser,
    os: BrowserOs,
    engine_version: Option<&str>,
) -> Emulation {
    let (gpu_vendor, gpu_renderer, device_name) = gpu_pool(os)[0];
    let (cores, ram) = match os {
        BrowserOs::Windows => (8, 16),
        BrowserOs::Macos => (8, 16),
        BrowserOs::Linux => (4, 8),
    };
    Emulation {
        operating_system: Some(os),
        target_browser: Some(browser),
        user_agent: Some(build_user_agent(browser, os, engine_version)),
        gpu_vendor: Some(gpu_vendor.into()),
        gpu_renderer: Some(gpu_renderer.into()),
        device_name: Some(device_name.into()),
        hardware_concurrency: Some(cores),
        cpu_cores: Some(cores),
        ram_gb: Some(ram),
        device_memory: None,
        cpu_architecture: Some(match os {
            BrowserOs::Macos => "arm64".into(),
            _ => "x86_64".into(),
        }),
        screen: Some(match os {
            BrowserOs::Macos => [1440, 900],
            _ => [1920, 1080],
        }),
        scale: Some(match os {
            BrowserOs::Macos => 2.0,
            _ => 1.0,
        }),
        ..Default::default()
    }
}

pub fn randomize_persona(
    browser: TargetBrowser,
    os: BrowserOs,
    engine_version: Option<&str>,
) -> Emulation {
    let mut rng = rand::thread_rng();
    let pool = gpu_pool(os);
    let (gpu_vendor, gpu_renderer, device_name) = pool[rng.gen_range(0..pool.len())];
    let core_choices: &[u32] = match os {
        BrowserOs::Macos => &[8, 10, 12],
        BrowserOs::Windows => &[4, 6, 8, 12, 16],
        BrowserOs::Linux => &[4, 6, 8],
    };
    let ram_choices: &[u32] = &[8, 16, 32];
    let screen_choices: &[[u32; 2]] = match os {
        BrowserOs::Macos => &[[1440, 900], [1512, 982], [1728, 1117]],
        _ => &[[1920, 1080], [1536, 864], [1366, 768], [2560, 1440]],
    };
    let cores = core_choices[rng.gen_range(0..core_choices.len())];
    let ram = ram_choices[rng.gen_range(0..ram_choices.len())];
    let screen = screen_choices[rng.gen_range(0..screen_choices.len())];
    let safe_seed = rng.gen_range(1u32..u32::MAX) as u64;
    Emulation {
        operating_system: Some(os),
        target_browser: Some(browser),
        user_agent: Some(build_user_agent(browser, os, engine_version)),
        gpu_vendor: Some(gpu_vendor.into()),
        gpu_renderer: Some(gpu_renderer.into()),
        device_name: Some(device_name.into()),
        hardware_concurrency: Some(cores),
        cpu_cores: Some(cores),
        ram_gb: Some(ram),
        device_memory: None,
        cpu_architecture: Some(match os {
            BrowserOs::Macos => "arm64".into(),
            _ => "x86_64".into(),
        }),
        screen: Some(screen),
        scale: Some(match os {
            BrowserOs::Macos => 2.0,
            _ => 1.0,
        }),
        canvas_noise: true,
        audio_noise: true,
        noise_seed: Some(safe_seed),
        webrtc_mode: Some("proxy_only".into()),
        ..Default::default()
    }
}
