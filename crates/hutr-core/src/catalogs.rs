use crate::model::{ClockFormat, Emulation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenPreset {
    pub width: u32,
    pub height: u32,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountryGeo {
    pub code: &'static str,
    pub timezone: &'static str,
    pub locale: &'static str,
    pub accept_language: &'static str,
}

pub const SCREEN_PRESETS: &[ScreenPreset] = &[
    ScreenPreset { width: 1920, height: 1080, label: "1920 × 1080 (Full HD)" },
    ScreenPreset { width: 1440, height: 900, label: "1440 × 900 (MacBook)" },
    ScreenPreset { width: 1536, height: 864, label: "1536 × 864 (Laptop)" },
    ScreenPreset { width: 1366, height: 768, label: "1366 × 768 (Compact)" },
    ScreenPreset { width: 2560, height: 1440, label: "2560 × 1440 (QHD)" },
    ScreenPreset { width: 1280, height: 800, label: "1280 × 800 (WXGA)" },
    ScreenPreset { width: 393, height: 852, label: "393 × 852 (iPhone 15/16 Pro)" },
    ScreenPreset { width: 430, height: 932, label: "430 × 932 (iPhone Pro Max)" },
    ScreenPreset { width: 412, height: 915, label: "412 × 915 (Android Flagship)" },
    ScreenPreset { width: 360, height: 800, label: "360 × 800 (Android Compact)" },
];

pub const COUNTRY_GEO: &[CountryGeo] = &[
    CountryGeo { code: "US", timezone: "America/New_York", locale: "en-US", accept_language: "en-US,en;q=0.9" },
    CountryGeo { code: "GB", timezone: "Europe/London", locale: "en-GB", accept_language: "en-GB,en;q=0.9" },
    CountryGeo { code: "DE", timezone: "Europe/Berlin", locale: "de-DE", accept_language: "de-DE,de;q=0.9,en;q=0.8" },
    CountryGeo { code: "FR", timezone: "Europe/Paris", locale: "fr-FR", accept_language: "fr-FR,fr;q=0.9,en;q=0.8" },
    CountryGeo { code: "NL", timezone: "Europe/Amsterdam", locale: "nl-NL", accept_language: "nl-NL,nl;q=0.9,en;q=0.8" },
    CountryGeo { code: "PL", timezone: "Europe/Warsaw", locale: "pl-PL", accept_language: "pl-PL,pl;q=0.9,en;q=0.8" },
    CountryGeo { code: "ES", timezone: "Europe/Madrid", locale: "es-ES", accept_language: "es-ES,es;q=0.9,en;q=0.8" },
    CountryGeo { code: "IT", timezone: "Europe/Rome", locale: "it-IT", accept_language: "it-IT,it;q=0.9,en;q=0.8" },
    CountryGeo { code: "CZ", timezone: "Europe/Prague", locale: "cs-CZ", accept_language: "cs-CZ,cs;q=0.9,en;q=0.8" },
    CountryGeo { code: "AT", timezone: "Europe/Vienna", locale: "de-AT", accept_language: "de-AT,de;q=0.9,en;q=0.8" },
    CountryGeo { code: "CH", timezone: "Europe/Zurich", locale: "de-CH", accept_language: "de-CH,de;q=0.9,en;q=0.8" },
    CountryGeo { code: "SE", timezone: "Europe/Stockholm", locale: "sv-SE", accept_language: "sv-SE,sv;q=0.9,en;q=0.8" },
    CountryGeo { code: "FI", timezone: "Europe/Helsinki", locale: "fi-FI", accept_language: "fi-FI,fi;q=0.9,en;q=0.8" },
    CountryGeo { code: "UA", timezone: "Europe/Kyiv", locale: "uk-UA", accept_language: "uk-UA,uk;q=0.9,en;q=0.8" },
    CountryGeo { code: "RU", timezone: "Europe/Moscow", locale: "ru-RU", accept_language: "ru-RU,ru;q=0.9,en;q=0.8" },
    CountryGeo { code: "KZ", timezone: "Asia/Almaty", locale: "ru-KZ", accept_language: "ru-KZ,ru;q=0.9,kk;q=0.8,en;q=0.7" },
    CountryGeo { code: "TR", timezone: "Europe/Istanbul", locale: "tr-TR", accept_language: "tr-TR,tr;q=0.9,en;q=0.8" },
    CountryGeo { code: "CA", timezone: "America/Toronto", locale: "en-CA", accept_language: "en-CA,en;q=0.9,fr;q=0.8" },
    CountryGeo { code: "BR", timezone: "America/Sao_Paulo", locale: "pt-BR", accept_language: "pt-BR,pt;q=0.9,en;q=0.8" },
    CountryGeo { code: "SG", timezone: "Asia/Singapore", locale: "en-SG", accept_language: "en-SG,en;q=0.9" },
    CountryGeo { code: "JP", timezone: "Asia/Tokyo", locale: "ja-JP", accept_language: "ja-JP,ja;q=0.9,en;q=0.8" },
    CountryGeo { code: "KR", timezone: "Asia/Seoul", locale: "ko-KR", accept_language: "ko-KR,ko;q=0.9,en;q=0.8" },
    CountryGeo { code: "AU", timezone: "Australia/Sydney", locale: "en-AU", accept_language: "en-AU,en;q=0.9" },
    CountryGeo { code: "CN", timezone: "Asia/Shanghai", locale: "zh-CN", accept_language: "zh-CN,zh;q=0.9,en;q=0.8" },
    CountryGeo { code: "IN", timezone: "Asia/Kolkata", locale: "en-IN", accept_language: "en-IN,en;q=0.9,hi;q=0.8" },
    CountryGeo { code: "AE", timezone: "Asia/Dubai", locale: "en-AE", accept_language: "en-AE,en;q=0.9,ar;q=0.8" },
];

pub fn country_geo_preset(code: &str) -> Option<CountryGeo> {
    let upper = code.trim().to_ascii_uppercase();
    COUNTRY_GEO.iter().copied().find(|item| item.code == upper)
}

pub fn session_clock(emulation: Option<&Emulation>) -> Value {
    let zone = emulation
        .and_then(|e| e.timezone.as_deref())
        .filter(|s| !s.is_empty());
    let twelve = match emulation.and_then(|e| e.clock_format) {
        Some(ClockFormat::Twelve) => true,
        Some(ClockFormat::TwentyFour) => false,
        _ => false,
    };
    json!({
        "zone": zone,
        "city": zone.and_then(|z| z.rsplit('/').next()).map(|c| c.replace('_', " ")),
        "twelve": twelve,
    })
}
