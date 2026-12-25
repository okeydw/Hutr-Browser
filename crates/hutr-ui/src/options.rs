use super::views::{entries, name};
use super::*;
use hutr_core::{
    model::BrowserOs,
    presets::{get_preset, randomize_persona},
    TargetBrowser,
};
use rand;
use serde_json::json;

pub(super) fn choices(
    ui: &mut Ui,
    current: &mut Value,
    inherited: &Value,
    config: &Value,
    preset: bool,
) {
    let mut list = vec![(
        Value::Null,
        if preset {
            "Напрямую".into()
        } else {
            "Из пресета".into()
        },
    )];
    if !preset || *current == json!({"mode":"direct"}) {
        list.push((json!({"mode":"direct"}), "Напрямую".into()));
    }
    for (field, mode, kind) in [
        ("proxies", "single", "Прокси"),
        ("groups", "group", "Группа"),
        ("tunnels", "tunnel", "VPN"),
    ] {
        for (id, item) in entries(&config[field]) {
            list.push((
                json!({"mode":mode,"id":id}),
                format!("{kind} · {}", name(item)),
            ));
        }
    }
    if !preset {
        let from = list
            .iter()
            .skip(1)
            .find(|(value, _)| value == inherited)
            .map(|(_, label)| label.as_str())
            .unwrap_or("Напрямую");
        list[0].1 = if inherited.is_null() {
            "По умолчанию · напрямую".into()
        } else {
            format!("Из пресета · {from}")
        };
    }
    let label = list
        .iter()
        .find(|(value, _)| value == current)
        .map(|(_, label)| label.as_str())
        .unwrap_or("Подключение недоступно");
    controls::select("connection")
        .width(ui.available_width())
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (value, label) in list {
                controls::option(ui, current, value, label);
            }
        });
}

fn toggle(ui: &mut Ui, data: &mut Value, key: &str, label: &str) {
    let mut checked = data[key] == true;
    if controls::check(ui, &mut checked, label).changed() {
        data[key] = json!(checked);
    }
}

fn field(ui: &mut Ui, p: Palette, data: &mut Value, key: &str, label: &str, example: &str) {
    controls::caption(ui, label);
    let mut text = if let Some(s) = data[key].as_str() {
        s.into()
    } else {
        data[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    };
    if ui
        .add(controls::Field::new(
            TextEdit::singleline(&mut text)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(p, example)),
        ))
        .changed()
    {
        data[key] = json!(text);
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum DomainTarget {
    Privacy(&'static str),
    BlockedDomains,
    BlockedExceptions,
    GeoOrigins(&'static str),
    StartPages,
}

pub(super) type PickerRequest = (DomainTarget, String, String, categories::DomainInsertMode);

fn raw_text(data: &Value, key: &str, sep: &str) -> String {
    if let Some(s) = data[key].as_str() {
        s.into()
    } else {
        data[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(sep)
    }
}

fn domain_field(
    ui: &mut Ui,
    p: Palette,
    data: &mut Value,
    key: &str,
    label: &str,
    example: &str,
    target: DomainTarget,
    open_picker: &mut Option<PickerRequest>,
) {
    controls::caption(ui, label);
    let mut text = raw_text(data, key, ",");
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 44.).max(120.);
        if ui
            .add(controls::Field::new(
                TextEdit::singleline(&mut text)
                    .desired_width(width)
                    .hint_text(theme::hint(p, example)),
            ))
            .changed()
        {
            data[key] = json!(text);
        }
        if icons::button(ui, p, icons::Icon::Database)
            .on_hover_text("Открыть список доменов и GeoSite (geosite:, ext:, regexp:)")
            .clicked()
        {
            *open_picker = Some((
                target,
                label.to_owned(),
                text,
                categories::DomainInsertMode::RulesComma,
            ));
        }
    });
}

pub(super) fn normalize_domain_list(value: &mut Value) {
    if let Some(text) = value.as_str() {
        let mut list = Vec::new();
        for entry in text
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|v| !v.is_empty())
        {
            let norm = hutr_core::model::normalize_domain_rule(entry);
            if !list.contains(&norm) {
                list.push(norm);
            }
        }
        *value = json!(list);
    }
}

pub(super) fn normalize(privacy: &mut Value) {
    for key in [
        "trackerDomains",
        "trackerExceptions",
        "trackingKeys",
        "utmExceptions",
        "refererExceptions",
    ] {
        if let Some(text) = privacy[key].as_str() {
            let mut list = Vec::new();
            for entry in text
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .filter(|v| !v.is_empty())
            {
                let value = if key == "trackingKeys" {
                    entry.to_owned()
                } else {
                    hutr_core::model::normalize_domain_rule(entry)
                };
                if !list.contains(&value) {
                    list.push(value);
                }
            }
            privacy[key] = json!(list);
        }
    }
}

fn site_preferences(ui: &mut Ui, p: Palette, data: &mut Value) {
    let languages = [
        ("", "Как в Chromium"),
        ("ru", "Русский"),
        ("en", "Английский"),
        ("de", "Немецкий"),
        ("fr", "Французский"),
        ("es", "Испанский"),
        ("uk", "Украинский"),
        ("zh-CN", "Китайский (упрощённый)"),
    ];
    let current = data["preferredLanguage"].as_str().unwrap_or_default();
    let mut language = current;
    let selected = languages
        .iter()
        .find(|(code, _)| *code == current)
        .map_or(current, |(_, label)| *label);
    ui.horizontal_wrapped(|ui| {
        ui.strong("Язык сайтов");
        controls::select("privacy-language")
            .width(246.)
            .selected_text(selected)
            .show_ui(ui, |ui| visual_choices::languages(ui, p, &mut language, &languages));
    });
    if language != current {
        data["preferredLanguage"] = json!(language);
    }
    ui.horizontal_wrapped(|ui| {
        toggle(ui, data, "doNotTrack", "Отправлять Do Not Track");
        toggle(ui, data, "blockThirdPartyCookies", "Блокировать сторонние cookie");
    });
    ui.strong("Запретить сайтам доступ по умолчанию");
    ui.horizontal_wrapped(|ui| {
        toggle(ui, data, "blockLocation", "Геолокация");
        toggle(ui, data, "blockCamera", "Камера");
        toggle(ui, data, "blockMicrophone", "Микрофон");
    });
    ui.colored_label(p.muted, "Сохранённые разрешения отдельных сайтов могут действовать.");
    ui.separator();
    ui.strong("Окно профиля");
    toggle(ui, data, "hideProfileName", "Скрывать имя профиля в окне и на панели задач");
    toggle(ui, data, "disableHardwareAcceleration", "Отключить аппаратное ускорение");
    if data["disableHardwareAcceleration"] == true {
        ui.colored_label(p.muted, "Помогает при сбоях графики. Может увеличить нагрузку на процессор.");
    }
    ui.separator();
}

fn privacy(ui: &mut Ui, p: Palette, data: &mut Value, open_picker: &mut Option<PickerRequest>) {
    site_preferences(ui, p, data);
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(p.muted, "Готовые настройки");
        if ui.neon_button("Защита от трекеров").clicked() {
            for field in ["blockTrackers", "cleanUtm", "cleanClickIds"] {
                data[field] = json!(true);
            }
            if data["referer"] != "all" {
                data["referer"] = json!("third_party");
            }
        }
        if ui
            .neon_button("Совместимость")
            .on_hover_text("Отключить фильтры и снять категории URL, сохранив списки доменов")
            .clicked()
        {
            for field in ["blockTrackers", "cleanUtm", "cleanClickIds"] {
                data[field] = json!(false);
            }
            data["referer"] = json!("default");
            if let Some(rules) = data["ruleCategories"].as_object_mut() {
                rules.retain(|key, _| !key.starts_with("url:"));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.strong("Блокировка трекеров");
        ui.colored_label(
            p.muted,
            format!("Встроенных доменов · {}", hutr_core::constants::TRACKERS.len()),
        )
        .on_hover_text(hutr_core::constants::TRACKERS.join("\n"));
    });
    toggle(ui, data, "blockTrackers", "Блокировать сторонние трекеры");
    if data["blockTrackers"] == true {
        ui.colored_label(p.muted, "Домены или правила geosite:, ext:, regexp:, domain:, full:, keyword: через запятую");
        domain_field(
            ui,
            p,
            data,
            "trackerDomains",
            "Дополнительно блокировать",
            "ext:geosite_RU.dat:steam,regexp:.*\\.ru$,geosite:yandex,analytics.example.org",
            DomainTarget::Privacy("trackerDomains"),
            open_picker,
        );
        domain_field(
            ui,
            p,
            data,
            "trackerExceptions",
            "Исключения для сайтов",
            "geosite:yandex, example.org",
            DomainTarget::Privacy("trackerExceptions"),
            open_picker,
        );
    }
    ui.separator();
    ui.strong("Очистка ссылок");
    ui.horizontal_wrapped(|ui| {
        toggle(ui, data, "cleanUtm", "Удалять UTM-метки");
        toggle(ui, data, "cleanClickIds", "Удалять рекламные ID");
    });
    if data["cleanUtm"] == true || data["cleanClickIds"] == true || data["ruleCategories"].as_object().is_some_and(|v| v.keys().any(|k| k.starts_with("url:"))) {
        field(
            ui,
            p,
            data,
            "trackingKeys",
            "Дополнительные параметры URL",
            "campaign_id, ref_id",
        );
        domain_field(
            ui,
            p,
            data,
            "utmExceptions",
            "Не менять ссылки для доменов",
            "geosite:yandex, example.org",
            DomainTarget::Privacy("utmExceptions"),
            open_picker,
        );
    }
    ui.separator();
    ui.strong("Адрес предыдущей страницы · Referer");
    let current = data["referer"].as_str().unwrap_or("default");
    let mut referer = current;
    ui.horizontal_wrapped(|ui| {
        for (value, label) in [
            ("default", "Как в Chromium"),
            ("third_party", "Убирать между сайтами"),
            ("all", "Убирать всегда"),
        ] {
            controls::segment(ui, &mut referer, value, label);
        }
    });
    let exceptions = referer != "default";
    if referer != current {
        data["referer"] = json!(referer);
    }
    if exceptions {
        domain_field(
            ui,
            p,
            data,
            "refererExceptions",
            "Исключения для Referer",
            "geosite:yandex, example.org",
            DomainTarget::Privacy("refererExceptions"),
            open_picker,
        );
    }
}

pub(super) fn content(
    ui: &mut Ui,
    p: Palette,
    custom: &mut Value,
    base: &Value,
    open_picker: &mut Option<PickerRequest>,
) {
    let key = "blockedResources";
    let inherited = custom[key].is_null();
    let mut list = if inherited { &base[key] } else { &custom[key] }
        .as_array()
        .cloned()
        .unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Не загружать на сайтах");
        if inherited && !base[key].is_null() {
            ui.colored_label(p.muted, "Из пресета");
        } else if !inherited
            && ui
                .neon_link(if base[key].is_null() {
                    "По умолчанию"
                } else {
                    "Вернуть из пресета"
                })
                .clicked()
        {
            custom[key] = Value::Null;
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (resource, label) in [
            ("image", "Изображения"),
            ("media", "Аудио и видео"),
            ("font", "Шрифты"),
            ("script", "Внешние скрипты"),
        ] {
            let value = json!(resource);
            let mut active = list.contains(&value);
            if ui
                .add(Checkbox::new(&mut active, label))
                .changed()
            {
                if active {
                    list.push(value);
                } else {
                    list.retain(|v| v != &value);
                }
                custom[key] = json!(list);
            }
        }
    });
    domain_field(
        ui,
        p,
        custom,
        "blockedResourceDomains",
        "Блокировать ресурсы только на доменах (пусто — везде)",
        "geosite:yandex,ext:geosite_RU.dat:steam,regexp:.*\\.ru$",
        DomainTarget::BlockedDomains,
        open_picker,
    );
    domain_field(
        ui,
        p,
        custom,
        "blockedResourceExceptions",
        "Не блокировать ресурсы на доменах",
        "example.org, geosite:yandex",
        DomainTarget::BlockedExceptions,
        open_picker,
    );
    ui.colored_label(p.muted,"Фильтры HTTP и HTTPS применятся при следующем запуске. Некоторые сайты могут работать некорректно.");
    ui.separator();
}

fn chromium(ui: &mut Ui, p: Palette, data: &mut Value) {
    let themes = [
        (None, "Как в системе"),
        (Some("light"), "Светлая"),
        (Some("dark"), "Тёмная"),
    ];
    let current = data["colorScheme"].as_str();
    let mut selected = current;
    let label = themes
        .iter()
        .find(|(value, _)| *value == current)
        .map_or(themes[0].1, |item| item.1);
    controls::caption(ui, "Тема сайтов");
    controls::select("chromium-site-theme")
        .width(ui.available_width())
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (value, title) in themes {
                controls::option(ui, &mut selected, value, title);
            }
        });
    if selected != current {
        data["colorScheme"] = json!(selected);
    }
    ui.colored_label(
        p.muted,
        "Тема применяется к сайтам, которые поддерживают её выбор.",
    );
    ui.separator();
    toggle(ui, data, "reducedMotion", "Сократить анимацию");
    toggle(ui, data, "forcedColors", "Использовать принудительные цвета");
}

fn numeric_field(ui: &mut Ui, p: Palette, data: &mut Value, key: &str, label: &str, example: &str) -> bool {
    controls::caption(ui, label);
    let mut text = data[key].as_u64().map(|v| v.to_string()).unwrap_or_default();
    let response = ui
        .add(controls::Field::new(
            TextEdit::singleline(&mut text)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(p, example)),
        ));
    if response.changed() {
        if let Ok(value) = text.parse::<u64>() {
            data[key] = json!(value);
            return true;
        } else if text.is_empty() {
            data[key] = Value::Null;
            return true;
        }
    }
    false
}

fn emulation(ui: &mut Ui, p: Palette, data: &mut Value, open_picker: &mut Option<PickerRequest>) {
    ui.heading("Отпечаток и окружение");
    ui.add_space(6.);

    let summary_browser = data["targetBrowser"].as_str().unwrap_or("chrome");
    let summary_os = data["operatingSystem"].as_str().unwrap_or("по умолчанию");
    let summary_gpu = data["gpuRenderer"].as_str().unwrap_or("как в Chromium");
    let summary_cores = data["hardwareConcurrency"].as_u64().or_else(|| data["cpuCores"].as_u64()).map(|v| v.to_string()).unwrap_or_else(|| "авто".into());
    let summary_ram = data["deviceMemory"].as_f64().map(|v| format!("{v} ГБ")).unwrap_or_else(|| "авто (≤ 8 ГБ)".into());
    let summary_tz = data["timezoneId"].as_str().unwrap_or("авто");
    let summary_locale = data["locale"].as_str().unwrap_or("авто");
    let summary_webrtc = data["webrtcMode"].as_str().unwrap_or("real");
    let summary_seed = data["noiseSeed"].as_u64().map(|v| v.to_string()).unwrap_or_else(|| "выкл".into());
    p.card().inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.strong("Сводка отпечатка:");
            ui.colored_label(p.accent, format!("{summary_browser} · {summary_os}"));
            ui.colored_label(p.muted, format!("CPU: {summary_cores} · RAM: {summary_ram}"));
            ui.colored_label(p.muted, format!("GPU: {summary_gpu}"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(p.muted, format!("TZ: {summary_tz} · Locale: {summary_locale} · WebRTC: {summary_webrtc} · Seed: {summary_seed}"));
        });
    });
    ui.add_space(8.);

    ui.horizontal_wrapped(|ui| {
        let browser_options = [
            ("chrome", "Chrome"),
            ("edge", "Edge"),
            ("safari", "Safari"),
            ("firefox", "Firefox"),
        ];
        let current_browser = data["targetBrowser"].as_str().unwrap_or("chrome");
        let mut selected_browser = current_browser;
        let blabel = browser_options
            .iter()
            .find(|(v, _)| *v == current_browser)
            .map_or("Chrome", |(_, l)| *l);
        controls::select("browser-picker")
            .width(150.)
            .selected_text(blabel)
            .show_ui(ui, |ui| {
                for (value, label) in browser_options {
                    controls::option(ui, &mut selected_browser, value, label);
                }
            });
        if selected_browser != current_browser {
            data["targetBrowser"] = json!(selected_browser);
        }

        let os_options = [
            ("", "Как в Chromium"),
            ("windows", "Windows"),
            ("macos", "macOS"),
            ("linux", "Linux"),
            ("android", "Android"),
            ("ios", "iOS"),
        ];
        let current = data["operatingSystem"].as_str().unwrap_or_default();
        let mut selected = current;
        let label = os_options.iter().find(|(value, _)| *value == current).map_or(os_options[0].1, |(_, label)| *label);
        controls::select("os-picker")
            .width(180.)
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (value, label) in os_options {
                    controls::option(ui, &mut selected, value, label);
                }
            });
        if selected != current {
            let os = match selected {
                "windows" => Some(BrowserOs::Windows),
                "macos" => Some(BrowserOs::Macos),
                "linux" => Some(BrowserOs::Linux),
                "android" => Some(BrowserOs::Android),
                "ios" => Some(BrowserOs::Ios),
                _ => None,
            };
            data["operatingSystem"] = json!((!selected.is_empty()).then_some(selected));
            if let Some(os) = os {
                let preset = get_preset(os);
                data["targetBrowser"] = json!(preset.target_browser);
                data["userAgent"] = json!(preset.user_agent);
                data["gpuVendor"] = json!(preset.gpu_vendor);
                data["gpuRenderer"] = json!(preset.gpu_renderer);
                data["deviceName"] = json!(preset.device_name);
                data["cpuArchitecture"] = json!(preset.cpu_architecture);
                data["cpuCores"] = json!(preset.cpu_cores);
                data["hardwareConcurrency"] = json!(preset.hardware_concurrency);
                data["ramGb"] = json!(preset.ram_gb);
                data["deviceMemory"] = Value::Null;
                data["screen"] = json!(preset.screen);
                data["viewport"] = json!(preset.viewport);
                data["scale"] = json!(preset.scale);
                data["mobile"] = json!(preset.mobile);
                data["touch"] = json!(preset.touch);
            }
        }
        if ui.neon_button("Случайный отпечаток").clicked() {
            let os = match data["operatingSystem"].as_str() {
                Some("macos") => BrowserOs::Macos,
                Some("linux") => BrowserOs::Linux,
                Some("android") => BrowserOs::Android,
                Some("ios") => BrowserOs::Ios,
                _ => BrowserOs::Windows,
            };
            let browser = match data["targetBrowser"].as_str() {
                Some("edge") => TargetBrowser::Edge,
                Some("safari") => TargetBrowser::Safari,
                Some("firefox") => TargetBrowser::Firefox,
                _ => TargetBrowser::Chrome,
            };
            let persona = randomize_persona(browser, os, None);
            if let Ok(obj) = serde_json::to_value(&persona) {
                if let Some(map) = obj.as_object() {
                    for (k, v) in map {
                        data[k] = v.clone();
                    }
                }
            }
            data["canvasNoise"] = json!(true);
            data["audioNoise"] = json!(true);
            data["noiseSeed"] = json!((rand::random::<u32>() & 0x7FFF_FFFE).max(1));
        }
    });

    ui.add_space(12.);
    ui.separator();
    ui.add_space(12.);

    ui.strong("Геолокация");
    coordinates(ui, p, data, open_picker);
    ui.separator();

    ui.strong("Аппаратные параметры");
    field(ui, p, data, "cpuArchitecture", "Архитектура CPU", "x86_64");
    if numeric_field(ui, p, data, "cpuCores", "Количество ядер", "8") {
        data["hardwareConcurrency"] = Value::Null;
    }
    if numeric_field(ui, p, data, "ramGb", "Оперативная память (ГБ)", "16") {
        data["deviceMemory"] = Value::Null;
    }
    ui.colored_label(p.muted, "Сайты получают округлённый объём памяти браузера.");
    field(ui, p, data, "deviceName", "Имя устройства", "DESKTOP-HUTR");

    ui.add_space(12.);
    ui.strong("Графический ускоритель");
    field(ui, p, data, "gpuVendor", "Производитель GPU", "NVIDIA");
    field(ui, p, data, "gpuRenderer", "Модель GPU", "GeForce RTX 3060");
    field(ui, p, data, "gpuDriver", "Версия драйвера", "531.18");

    ui.add_space(12.);
    ui.separator();
    ui.add_space(12.);

    ui.strong("Идентификация");
    field(ui, p, data, "userAgent", "User-Agent", "Mozilla/5.0...");
    ui.colored_label(p.muted, "Свой User-Agent заменяет строку, которую Hutr подбирает для выбранной ОС.");
    field(ui, p, data, "macAddress", "MAC-адрес", "00:1A:2B:3C:4D:5E");
    ui.colored_label(p.muted, "Версия драйвера, имя устройства и MAC-адрес сохраняются как сведения профиля.");

    ui.add_space(12.);
    ui.strong("Виртуальные медиа-потоки");
    field(ui, p, data, "cameraFile", "Видео-файл (.y4m)", "camera.y4m");
    field(ui, p, data, "microphoneFile", "Аудио-файл (.wav)", "mic.wav");

    ui.add_space(12.);
    ui.strong("Дополнительно");
    toggle(ui, data, "mobile", "Мобильный режим");
    toggle(ui, data, "touch", "Сенсорный ввод (Touch)");
    toggle(ui, data, "disableWebgl", "Отключить WebGL");
    toggle(ui, data, "disableWebgpu", "Отключить WebGPU");

    ui.add_space(12.);
    ui.strong("Антидетект: Canvas и Audio");
    toggle(ui, data, "canvasNoise", "Canvas Noise (шум в getImageData / toDataURL)");
    toggle(ui, data, "audioNoise", "Audio Noise (шум в AudioBuffer / AnalyserNode)");
    ui.add_space(8.);
    numeric_field(ui, p, data, "noiseSeed", "Noise Seed (число для детерминированного шума)", "123456789");
    ui.colored_label(p.muted, "Один и тот же seed даёт стабильный отпечаток профиля. Пусто — случайный при каждом запуске.");

    ui.add_space(12.);
    ui.strong("WebRTC Политика");
    let webrtc_options = [("real", "Реальный (как в браузере)"), ("disabled", "Отключить WebRTC"), ("proxy_only", "Только через прокси (убрать host-кандидаты)")];
    let current = data["webrtcMode"].as_str().unwrap_or("real");
    let mut selected = current;
    let label = webrtc_options.iter().find(|(v, _)| *v == current).map_or(webrtc_options[0].1, |(_, l)| *l);
    controls::select("webrtc-picker")
        .width(ui.available_width())
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (value, label) in webrtc_options {
                controls::option(ui, &mut selected, value, label);
            }
        });
    if selected != current {
        data["webrtcMode"] = json!(selected);
    }
}

fn coordinates(ui: &mut Ui, p: Palette, data: &mut Value, open_picker: &mut Option<PickerRequest>) {
    let mut enabled = data["coordinates"].is_array();
    if controls::check(ui, &mut enabled, "Подменять координаты").changed() {
        if enabled {
            data["coordinates"] = json!(["", ""]);
        } else {
            data["coordinates"] = Value::Null;
            data["geolocationOptions"] = json!(hutr_core::model::GeolocationOptions::default());
        }
    }
    if enabled {
        ui.horizontal_wrapped(|ui| {
            for (index, label, hint) in [(0, "Широта", "55.7558"), (1, "Долгота", "37.6173")] {
                controls::caption(ui, label);
                let coordinate = &data["coordinates"][index];
                let mut text = coordinate.as_str().map(str::to_owned)
                    .or_else(|| coordinate.as_f64().map(|value| value.to_string())).unwrap_or_default();
                if ui.add(controls::Field::new(TextEdit::singleline(&mut text).desired_width(110.)
                    .hint_text(theme::hint(p, hint)))).changed() {
                    data["coordinates"][index] = json!(text);
                }
            }
        });
        ui.colored_label(p.muted, "Широта от −90 до 90, долгота от −180 до 180.");
        geo_sites(ui, p, data, "geolocationOrigins", "Разрешить геолокацию для сайтов", "https://browserleaks.com", open_picker);
        ui.colored_label(p.muted, "По одному адресу на строку. Сайты из списка сразу получают заданные координаты после перезапуска профиля.");
    }
    geo_sites(ui, p, data, "geolocationDeniedOrigins", "Запретить геолокацию для сайтов", "https://example.org", open_picker);
}

fn geo_sites(
    ui: &mut Ui,
    p: Palette,
    data: &mut Value,
    key: &'static str,
    label: &str,
    hint: &str,
    open_picker: &mut Option<PickerRequest>,
) {
    let mut text = raw_text(data, key, "\n");
    ui.horizontal(|ui| {
        controls::caption(ui, label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icons::button(ui, p, icons::Icon::Database)
                .on_hover_text("Выбрать сайты из GeoSite")
                .clicked()
            {
                *open_picker = Some((
                    DomainTarget::GeoOrigins(key),
                    label.to_owned(),
                    text.clone(),
                    categories::DomainInsertMode::UrlsLines,
                ));
            }
        });
    });
    if ui.add(controls::Field::new(TextEdit::multiline(&mut text).desired_rows(2).desired_width(f32::INFINITY)
        .hint_text(theme::hint(p, hint)))).changed() {
        data[key] = json!(text);
    }
}

pub(super) fn normalize_emulation(data: &mut Value) -> Result<()> {
    if let Some(pair) = data["coordinates"].as_array() {
        let coordinate = |index: usize, label: &str| {
            pair.get(index).and_then(|value| value.as_f64().or_else(|| value.as_str()?.trim().replace(',', ".").parse().ok()))
                .filter(|value| value.is_finite()).ok_or_else(|| anyhow::anyhow!("Введите число в поле «{label}»"))
        };
        let pair = [coordinate(0, "Широта")?, coordinate(1, "Долгота")?];
        data["coordinates"] = json!(pair);
    }
    for key in ["geolocationOrigins", "geolocationDeniedOrigins"] {
        if let Some(text) = data[key].as_str() {
            let mut origins = Vec::new();
            for address in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
                let url = hutr_core::model::web_url(address).map_err(|_| anyhow::anyhow!("Некорректный адрес геолокации «{address}»"))?;
                let origin = url.origin().ascii_serialization();
                if !origins.contains(&origin) { origins.push(origin); }
            }
            data[key] = json!(origins);
        }
    }
    for key in ["userAgent", "cameraFile", "microphoneFile", "cpuArchitecture", "deviceName", "gpuVendor", "gpuRenderer", "gpuDriver", "macAddress"] {
        if data[key].as_str().is_some_and(|text| text.trim().is_empty()) { data[key] = Value::Null; }
    }
    for key in ["canvasNoise", "audioNoise", "disableWebgl", "disableWebgpu", "mobile", "touch"] {
        if data[key].is_null() { data[key] = json!(false); }
    }
    if data["noiseSeed"].is_null() { data["noiseSeed"] = Value::Null; }
    if data["webrtcMode"].is_null() { data["webrtcMode"] = json!("real"); }
    Ok(())
}

pub(super) fn section(
    ui: &mut Ui,
    p: Palette,
    index: usize,
    custom: &mut Value,
    base: &Value,
    _config: &Value,
    open_picker: &mut Option<PickerRequest>,
) {
    let key = match index {
        1 => "privacy",
        2 => "emulation",
        _ => "emulation",
    };
    let default = match index {
        1 => json!(hutr_core::model::Privacy::default()),
        _ => json!(hutr_core::model::Emulation::default()),
    };
    let from_preset = !base[key].is_null();
    let fallback = if from_preset { &base[key] } else { &default };
    let inherited = custom[key].is_null();
    let mut draft = if inherited {
        fallback.clone()
    } else {
        custom[key].clone()
    };
    let before = draft.clone();
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(
            p.muted,
            match (inherited, from_preset) {
                (true, true) => "Из пресета · изменения сохранятся в профиле",
                (true, false) => "По умолчанию",
                _ => "Свои настройки",
            },
        );
        if !inherited {
            reset = ui
                .neon_link(if from_preset {
                    "Вернуть из пресета"
                } else {
                    "Сбросить раздел"
                })
                .clicked();
        }
    });
    ui.separator();
    if index == 6 {
        region::profile_settings(ui, p, &mut draft);
        ui.separator();
    }
    match index {
        1 => privacy(ui, p, &mut draft, open_picker),
        2 => chromium(ui, p, &mut draft),
        _ => emulation(ui, p, &mut draft, open_picker),
    }
    if reset {
        custom[key] = Value::Null;
    } else if draft != before {
        custom[key] = draft;
    }
}
