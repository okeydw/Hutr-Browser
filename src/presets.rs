use crate::model::{Emulation, BrowserOs, GeolocationOptions};
use serde_json::json;

pub fn get_preset(os: BrowserOs) -> Emulation {
    match os {
        BrowserOs::Windows => Emulation {
            operating_system: Some(BrowserOs::Windows),
            user_agent: Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36".into()),
            gpu_vendor: Some("Google Inc. (NVIDIA)".into()),
            gpu_renderer: Some("ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11, D3D11)".into()),
            device_name: Some("DESKTOP-WIN-01".into()),
            hardware_concurrency: Some(8),
            ram_gb: Some(16),
            ..Default::default()
        },
        BrowserOs::Macos => Emulation {
            operating_system: Some(BrowserOs::Macos),
            user_agent: Some("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36".into()),
            gpu_vendor: Some("Google Inc. (Apple)".into()),
            gpu_renderer: Some("ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)".into()),
            device_name: Some("MacBook-Pro-M2".into()),
            hardware_concurrency: Some(8),
            ram_gb: Some(16),
            ..Default::default()
        },
        BrowserOs::Linux => Emulation {
            operating_system: Some(BrowserOs::Linux),
            user_agent: Some("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36".into()),
            gpu_vendor: Some("Google Inc. (Mesa)".into()),
            gpu_renderer: Some("ANGLE (Mesa, Mesa Intel(R) UHD Graphics 630, OpenGL 4.6)".into()),
            device_name: Some("LINUX-WORKSTATION".into()),
            hardware_concurrency: Some(4),
            ram_gb: Some(8),
            ..Default::default()
        },
    }
}
