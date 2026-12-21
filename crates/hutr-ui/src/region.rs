use super::*;
use hutr_core::model::{ClockFormat, Emulation};
use chrono::{DateTime, Local, Offset, Utc};
use chrono_tz::Tz;
use std::cell::Cell;
use std::sync::OnceLock;

mod picker;

#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Clock {
    zone: String,
    twelve: bool,
    regional: bool,
}

#[derive(Default, Clone, Copy)]
struct Format {
    zone: Option<Tz>,
    twelve: bool,
}

thread_local! {
    static DISPLAY: Cell<Format> = const { Cell::new(Format { zone: None, twelve: false }) };
}

impl Clock {
    fn new(zone: &str, format: Option<ClockFormat>) -> Self {
        Self {
            zone: zone.to_owned(),
            twelve: matches!(format, Some(ClockFormat::Twelve)),
            regional: matches!(format, Some(ClockFormat::Regional)),
        }
    }

    fn read(data: &Value) -> Self {
        Self::new(
            data["timezone"].as_str().unwrap_or_default(),
            serde_json::from_value(data["clockFormat"].clone()).ok(),
        )
    }

    fn write(&self, data: &mut Value) {
        data["timezone"] = if self.zone.is_empty() {
            Value::Null
        } else {
            Value::String(self.zone.clone())
        };
        data["clockFormat"] = serde_json::json!(if self.regional {
            ClockFormat::Regional
        } else if self.twelve {
            ClockFormat::Twelve
        } else {
            ClockFormat::TwentyFour
        });
    }

    fn format(&self) -> Format {
        let city = cities().iter().find(|city| city.id == self.zone);
        let twelve = if self.regional {
            city.is_some_and(|c| {
                matches!(
                    c.code,
                    "US" | "CA" | "AU" | "NZ" | "PH" | "IN" | "PK" | "EG" | "SA" | "BD"
                )
            })
        } else {
            self.twelve
        };
        Format {
            zone: city.map(|c| c.zone).or_else(|| self.zone.parse().ok()),
            twelve,
        }
    }

    pub(super) fn during<R>(&self, render: impl FnOnce() -> R) -> R {
        struct Reset(Format);
        impl Drop for Reset {
            fn drop(&mut self) {
                DISPLAY.set(self.0);
            }
        }
        let _restore = Reset(DISPLAY.replace(self.format()));
        render()
    }
}

fn pattern(twelve: bool, seconds: bool) -> &'static str {
    match (twelve, seconds) {
        (true, true) => "%I:%M:%S %p",
        (true, false) => "%I:%M %p",
        (false, true) => "%H:%M:%S",
        (false, false) => "%H:%M",
    }
}

pub(super) fn timestamp(seconds: u64) -> Option<(String, String)> {
    let now = DateTime::from_timestamp(seconds.try_into().ok()?, 0)?;
    let fmt = DISPLAY.get();
    let local = if let Some(zone) = fmt.zone {
        now.with_timezone(&zone).fixed_offset()
    } else {
        now.with_timezone(&Local).fixed_offset()
    };
    Some((
        local.format("%d.%m.%Y").to_string(),
        local.format(pattern(fmt.twelve, true)).to_string(),
    ))
}

struct City {
    id: &'static str,
    name: &'static str,
    code: &'static str,
    country: &'static str,
    lat: f32,
    lon: f32,
    zone: Tz,
    search: String,
}

fn normalize(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .replace('ё', "е")
        .replace(['-', '_', '/'], " ")
}

fn cities() -> &'static [City] {
    static CITIES: OnceLock<Vec<City>> = OnceLock::new();
    CITIES.get_or_init(|| {
        let mut cities: Vec<_> = include_str!("assets/cities.tsv")
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let id = fields.next()?;
                let name = fields.next()?;
                let code = fields.next()?;
                let country = fields.next()?;
                let english = fields.next()?;
                let lat = fields.next()?.parse().ok()?;
                let lon = fields.next()?.parse().ok()?;
                let zone = id.parse().ok()?;
                let aliases = match code {
                    "US" => "США USA",
                    "GB" => "Англия UK",
                    "AE" => "ОАЭ",
                    "CN" => "КНР",
                    "ZA" => "ЮАР",
                    _ => "",
                };
                let search =
                    normalize(&format!("{name} {country} {english} {id} {code} {aliases}"));
                Some(City {
                    id,
                    name,
                    code,
                    country,
                    lat,
                    lon,
                    zone,
                    search,
                })
            })
            .collect();
        let popular = [
            "Europe/Moscow",
            "Europe/Samara",
            "Asia/Yekaterinburg",
            "Asia/Omsk",
            "Asia/Novosibirsk",
            "Asia/Krasnoyarsk",
            "Asia/Irkutsk",
            "Asia/Vladivostok",
            "Europe/Minsk",
            "Asia/Almaty",
            "Europe/Berlin",
            "Europe/London",
            "America/New_York",
            "Asia/Tokyo",
        ];
        cities.sort_by_key(|city| {
            (
                popular
                    .iter()
                    .position(|&id| id == city.id)
                    .unwrap_or(usize::MAX),
                city.name,
            )
        });
        cities
    })
}

fn offset(minutes: i32) -> String {
    let sign = if minutes < 0 { "−" } else { "+" };
    let n = minutes.abs();
    match (n / 60, n % 60) {
        (0, 0) => "UTC".into(),
        (h, 0) => format!("UTC{sign}{h}"),
        (h, m) => format!("UTC{sign}{h}:{m:02}"),
    }
}

fn at(city: &City, now: DateTime<Utc>, twelve: bool) -> (String, String) {
    let local = now.with_timezone(&city.zone);
    (
        offset(local.offset().fix().local_minus_utc() / 60),
        local.format(pattern(twelve, false)).to_string(),
    )
}

#[allow(dead_code)]
pub(crate) fn session_clock(emulation: Option<&Emulation>) -> Value {
    let clock = Clock::new(
        emulation.and_then(|e| e.timezone.as_deref()).unwrap_or_default(),
        emulation.and_then(|e| e.clock_format),
    );
    let fmt = clock.format();
    let city = cities().iter().find(|c| c.id == clock.zone);
    serde_json::json!({
        "zone": fmt.zone.map(|z| z.name()),
        "city": city.map(|c| c.name),
        "twelve": fmt.twelve
    })
}

pub(super) fn profile_settings(ui: &mut Ui, p: Palette, draft: &mut Value) {
    let before = Clock::read(draft);
    let mut clock = before.clone();
    settings(ui, p, &mut clock);
    if clock != before {
        clock.write(draft);
        ui.ctx().request_repaint();
    }
}

pub(super) fn profile_hint(item: &Value, presets: &Value) -> String {
    let own = &item["settings"]["emulation"];
    let id = item["presetId"].as_str().unwrap_or_default();
    let clock = Clock::read(if own.is_null() { &presets[id]["emulation"] } else { own });
    clock.during(|| {
        let zone = if clock.zone.is_empty() { "Системное время" } else { &clock.zone };
        let mut hint = zone.to_string();
        if let Some((_, time)) = timestamp(Utc::now().timestamp() as u64) {
            hint.push_str(&format!("  ·  {time}"));
        }
        if let Some((date, time)) = item["lastLaunch"].as_u64().and_then(timestamp) {
            hint.push_str(&format!("\nПоследний запуск · {date}  {time}"));
        }
        hint
    })
}

fn settings(ui: &mut Ui, p: Palette, clock: &mut Clock) {
    let now = Utc::now();
    let key = ui.make_persistent_id("region-picker");
    let mut popup = ui.ctx().data(|d| d.get_temp::<picker::Picker>(key));
    heading(ui, "Город и время профиля", 18.);
    let fmt = clock.format();
    let (title, details) = match cities().iter().find(|c| c.id == clock.zone) {
        Some(city) => {
            let (utc, time) = at(city, now, fmt.twelve);
            (
                format!("{}, {}", city.name, city.country),
                format!("{}  ·  {utc}  ·  {time}", city.id),
            )
        }
        None if fmt.zone.is_some() => (
            clock.zone.clone(),
            now.with_timezone(&fmt.zone.unwrap()).format(pattern(fmt.twelve, false)).to_string(),
        ),
        None => (
            "Системный часовой пояс".into(),
            now.with_timezone(&Local)
                .format(pattern(fmt.twelve, false))
                .to_string(),
        ),
    };
    ui.horizontal_wrapped(|ui| {
        if action(ui, "Выбрать город", p).clicked() {
            popup = Some(picker::Picker::new(clock));
        }
        ui.strong(title);
        ui.colored_label(p.muted, details);
        if !clock.zone.is_empty() && ui.neon_link("По системе").clicked() {
            clock.zone.clear();
            clock.regional = false;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Формат времени");
        for (twelve, label) in [(false, "24 ч   19:45"), (true, "12 ч   07:45 PM")] {
            let mut selected = !clock.regional && clock.twelve == twelve;
            if controls::segment(ui, &mut selected, true, label).clicked() {
                clock.twelve = twelve;
                clock.regional = false;
            }
        }
        if !clock.zone.is_empty() {
            controls::check(ui, &mut clock.regional, "По региону");
        }
    });
    ui.colored_label(
        p.muted,
        "Часы на стартовой странице и в расширении Hutr обновятся при следующем запуске профиля.",
    );
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(
            60 - now.timestamp() as u64 % 60,
        ));
    if let Some(mut picker) = popup {
        if !picker.show(ui.ctx(), p, clock, now) {
            ui.ctx().data_mut(|d| d.insert_temp(key, picker));
        } else {
            ui.ctx().data_mut(|d| d.remove::<picker::Picker>(key));
            ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/region.rs"]
mod tests;
