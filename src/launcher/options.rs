use super::views::{entries, name};
use super::*;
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
                    entry.to_ascii_lowercase()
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
            .show_ui(ui, |ui| {
                for (code, label) in languages {
                    controls::option(ui, &mut language, code, label);
                }
            });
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

fn privacy(ui: &mut Ui, p: Palette, data: &mut Value) {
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
            format!("Встроенных доменов · {}", crate::privacy::TRACKERS.len()),
        )
        .on_hover_text(crate::privacy::TRACKERS.join("\n"));
    });
    toggle(ui, data, "blockTrackers", "Блокировать сторонние трекеры");
    if data["blockTrackers"] == true {
        ui.colored_label(p.muted, "Домены без https:// и пути, через запятую");
        field(
            ui,
            p,
            data,
            "trackerDomains",
            "Дополнительно блокировать",
            "analytics.example.org, metrics.example.org",
        );
        field(
            ui,
            p,
            data,
            "trackerExceptions",
            "Исключения для сайтов",
            "example.org",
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
        field(
            ui,
            p,
            data,
            "utmExceptions",
            "Не менять ссылки для доменов",
            "example.org",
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
        field(
            ui,
            p,
            data,
            "refererExceptions",
            "Исключения для Referer",
            "example.org",
        );
    }
}

pub(super) fn content(ui: &mut Ui, p: Palette, custom: &mut Value, base: &Value, isolated: bool) {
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
    if isolated {
        ui.colored_label(p.muted, "В изолированной среде сеть отключена.");
    }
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
                .add_enabled(!isolated || active, Checkbox::new(&mut active, label))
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
    ui.colored_label(p.muted,"Фильтры HTTP и HTTPS применятся при следующем запуске. Некоторые сайты могут работать некорректно.");
    ui.separator();
}

fn chromium(ui: &mut Ui, p: Palette, data: &mut Value) {
    ui.strong("Оформление сайтов");
    ui.horizontal_wrapped(|ui| {
        for (value, label) in [
            (Value::Null, "Системная тема"),
            (json!("light"), "Светлая"),
            (json!("dark"), "Тёмная"),
        ] {
            controls::segment(ui, &mut data["colorScheme"], value, label);
        }
    });
    toggle(ui, data, "reducedMotion", "Уменьшить движение и анимацию");
    toggle(
        ui,
        data,
        "forcedColors",
        "Использовать принудительные цвета",
    );
    ui.separator();
    ui.colored_label(
        p.muted,
        "Разрешения для отдельных сайтов доступны в меню Hutr внутри профиля.",
    );
}

fn scripts(ui: &mut Ui, p: Palette, ids: &mut Value, config: &Value) {
    let list = entries(&config["scripts"]);
    if list.is_empty() {
        ui.colored_label(p.muted, "Сначала добавьте скрипт в разделе «JS-скрипты».");
        return;
    }
    let Some(selected) = ids.as_array_mut() else {
        return;
    };
    for (id, script) in list {
        let value = json!(id);
        let mut on = selected.contains(&value);
        ui.push_id(id, |ui| {
            if controls::check(ui, &mut on, name(script)).changed() {
                if on {
                    selected.push(value);
                } else {
                    selected.retain(|v| v != &value);
                }
            }
            let origins = script["allowedOrigins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let status = if script["enabled"] != true {
                "Выключен"
            } else {
                match script["phase"].as_str() {
                    Some("document_start") => "До загрузки страницы",
                    Some("dom_ready") => "После загрузки страницы",
                    _ => "Вручную",
                }
            };
            ui.colored_label(p.muted, format!("{status} · {origins}"));
        });
    }
}

pub(super) fn section(
    ui: &mut Ui,
    p: Palette,
    index: usize,
    custom: &mut Value,
    base: &Value,
    config: &Value,
) {
    let key = match index {
        1 => "privacy",
        2 => "emulation",
        _ => "scriptIds",
    };
    let default = match index {
        1 => json!(crate::model::Privacy::default()),
        2 => json!(crate::model::Emulation::default()),
        _ => json!([]),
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
    match index {
        1 => privacy(ui, p, &mut draft),
        2 => chromium(ui, p, &mut draft),
        _ => scripts(ui, p, &mut draft, config),
    }
    if reset {
        custom[key] = Value::Null;
    } else if draft != before {
        custom[key] = draft;
    }
}
