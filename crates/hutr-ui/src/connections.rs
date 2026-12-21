use super::records::Kind;
use super::*;

#[derive(Default, Debug, PartialEq)]
struct Summary {
    healthy: usize,
    failed: usize,
    unknown: usize,
    disabled: usize,
}

fn summarize<'a>(state: &Value, ids: impl Iterator<Item = &'a str>) -> Summary {
    let mut result = Summary::default();
    for id in ids {
        let proxy = &state["config"]["proxies"][id];
        if proxy.is_null() && state["config"]["tunnels"][id].is_null() {
            result.unknown += 1;
        } else if proxy["enabled"] == false {
            result.disabled += 1;
        } else {
            match state["health"][id]["status"].as_str() {
                Some("healthy") => result.healthy += 1,
                Some("degraded" | "offline") => result.failed += 1,
                _ => result.unknown += 1,
            }
        }
    }
    result
}

fn summary(ui: &mut Ui, p: Palette, data: Summary) {
    ui.horizontal_wrapped(|ui| {
        let amber = if p.light {
            Color32::from_rgb(146, 88, 0)
        } else {
            Color32::from_rgb(249, 194, 105)
        };
        let mut row = text::LayoutJob::default();
        for (caption, value, color) in [
            ("Доступно", data.healthy, p.green),
            ("Сбой", data.failed, p.red),
            ("Нет результата", data.unknown, amber),
            ("Отключено", data.disabled, p.accent),
        ] {
            if caption == "Отключено" && value == 0 {
                continue;
            }
            if !row.text.is_empty() {
                row.append(
                    "   ·   ",
                    0.,
                    TextFormat::simple(theme::medium(ui, 16.), p.muted),
                );
            }
            row.append(
                caption,
                0.,
                TextFormat::simple(FontId::proportional(14.), p.muted),
            );
            row.append(
                &format!("\u{a0}{value}"),
                0.,
                TextFormat::simple(theme::medium(ui, 15.), color),
            );
        }
        ui.label(row);
    });
}

#[derive(Default)]
pub(super) struct Filter {
    pub query: String,
    pub kind: Option<Kind>,
    pub sort: usize,
}

impl Filter {
    pub fn show(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.add(controls::Field::search(
                TextEdit::singleline(&mut self.query)
                    .desired_width(252.)
                    .hint_text(theme::hint(p, "Название, сервер или протокол")),
            ));
            if !self.query.is_empty()
                && icons::button(ui, p, icons::Icon::Close)
                    .on_hover_text("Очистить поиск")
                    .clicked()
            {
                self.query.clear();
            }
            controls::segment(ui, &mut self.kind, None, "Все");
            for (kind, label) in [
                (Kind::Proxy, "Прокси"),
                (Kind::Tunnel, "VPN"),
                (Kind::Group, "Группы"),
            ] {
                controls::segment(ui, &mut self.kind, Some(kind), label);
            }
            let labels=["Имя · А–Я","Имя · Я–А","По серверу","По задержке"];
            controls::select("connection-sort").selected_text(labels[self.sort]).width(158.).show_ui(ui, |ui| {
                for (i,label) in labels.iter().enumerate(){controls::option(ui,&mut self.sort,i,*label);}
            });
        });
    }

    pub fn matches(&self, kind: Kind, item: &Value) -> bool {
        if self.kind.is_some_and(|k| k != kind) {
            return false;
        }
        let query = self.query.trim().to_lowercase();
        query.is_empty()
            || views::name(item).to_lowercase().contains(&query)
            || endpoint(item).to_lowercase().contains(&query)
    }
}

fn endpoint(item: &Value) -> String {
    let Some(host) = item["host"].as_str() else {
        return String::new();
    };
    let protocol = item["scheme"]
        .as_str()
        .or_else(|| item["protocol"].as_str())
        .unwrap_or_default()
        .to_uppercase();
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    format!("{protocol} · {host}:{}", item["port"])
}

pub(super) fn references(config: &Value) -> std::collections::HashMap<String, Vec<String>> {
    let mut links = std::collections::HashMap::<String, Vec<String>>::new();
    for (field, label) in [
        ("profiles", "Профиль"),
        ("archivedProfiles", "В архиве"),
        ("presets", "Пресет"),
        ("groups", "Группа"),
    ] {
        for entry in config[field]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            let mut add = |key: &Value| {
                if let Some(id) = key.as_str() {
                    links
                        .entry(id.to_owned())
                        .or_default()
                        .push(format!("{label} · {}", views::name(entry)));
                }
            };
            match field {
                "groups" => {
                    for id in entry["proxyIds"].as_array().into_iter().flatten() {
                        add(id);
                    }
                }
                "profiles" | "archivedProfiles" => add(&entry["settings"]["proxy"]["id"]),
                _ => add(&entry["proxy"]["id"]),
            }
        }
    }
    links
}

pub(super) fn toolbar(ui: &mut Ui, p: Palette, state: &Value) {
    let mut ids = ["proxies", "tunnels"].into_iter()
        .filter_map(|field| state["config"][field].as_object())
        .flat_map(|map| map.keys().map(String::as_str)).peekable();
    if ids.peek().is_none() { return; }
    summary(ui, p, summarize(state, ids));
    ui.collapsing("Как проверяется доступность", |ui|{
        ui.colored_label(p.muted,"Прокси проверяются автоматически, VPN — по кнопке. Ручные проверки идут по очереди в фоне. Выключенные подключения и записи без нужного ключа или пароля пропускаются. Задержка измеряется до ответа контрольной страницы с ожидаемым кодом через выбранное подключение.");
        for probe in state["effectiveProbes"].as_array().into_iter().flatten(){
            if let Some(host)=probe["url"].as_str().and_then(|v|url::Url::parse(v).ok()).and_then(|u|u.host_str().map(str::to_owned)){
                ui.label(format!("{host} · HTTP {}",probe["status"]));
            }
        }
    });
}

pub(super) fn row(
    ui: &mut Ui,
    p: Palette,
    state: &Value,
    kind: Kind,
    id: Uuid,
    checks: &mut connection_checks::Checks,
    links: &[String],
) {
    let key = id.to_string();
    let item = &state["config"][kind.fields().0][&key];
    let missing = state["missingCredentials"][kind.fields().0][&key] == true;
    ui.horizontal_wrapped(|ui| {
        if kind != Kind::Group {
            ui.add(Label::new(RichText::new(endpoint(item)).color(p.muted)).truncate())
                .on_hover_text(endpoint(item));
            if missing {
                ui.colored_label(
                    p.red,
                    if kind == Kind::Proxy {
                        "Введите пароль"
                    } else {
                        "Введите ключ"
                    },
                );
            } else if let Some(persisted) =
                state["connectionStorage"][kind.fields().0][&key].as_bool()
            {
                ui.colored_label(
                    p.muted,
                    if persisted {
                        "Системное хранилище"
                    } else {
                        "До выхода из Hutr"
                    },
                );
            } else if kind == Kind::Proxy && item["username"].is_null() {
                ui.colored_label(p.muted, "Без авторизации");
            }
        }
        if !links.is_empty() {
            ui.colored_label(p.accent, format!("Привязки  {}", links.len()))
                .on_hover_text(links.join("\n"));
        }
    });
    match kind {
        Kind::Proxy | Kind::Tunnel => {
            let health = &state["health"][&key];
            let enabled = kind == Kind::Tunnel || item["enabled"] == true;
            let checking = checks.active(id) || state["checking"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|v| v == &key));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        checks.can_enqueue(state, id),
                        GlowButton::new("Проверить доступность"),
                    )
                    .on_disabled_hover_text(if missing {
                        "Введите ключ или пароль в редакторе"
                    } else if checking {
                        "Проверка уже идёт"
                    } else if checks.scheduled(id) {
                        "Уже включено в текущую проверку"
                    } else {
                        "Прокси выключен"
                    })
                    .on_hover_text("Время ответа контрольной страницы через выбранное подключение")
                    .clicked()
                {
                    checks.enqueue(ui.ctx(), state, std::iter::once(id));
                }
                let probe_key = Id::new(("ip-probe", id));
                if let Some(info) = ui.ctx().data(|d| d.get_temp::<String>(probe_key)) {
                    ui.colored_label(p.accent, info);
                }
                if !enabled {
                    ui.colored_label(p.muted, "Выключен");
                    return;
                }
                if checking {
                    ui.spinner();
                    ui.colored_label(p.accent, "Ожидание ответа…");
                    return;
                }
                if checks.waiting(id) {
                    ui.colored_label(p.accent, "В очереди");
                    return;
                }
                if let Some(message) = checks.error(id) {
                    ui.colored_label(p.red, message);
                    return;
                }
                let (color, status) = match health["status"].as_str() {
                    Some("healthy") => (p.green, format!("Доступен · {} мс", health["latencyMs"])),
                    Some("degraded") => (p.red, "Сбой соединения".into()),
                    Some("offline") => (p.red, "Недоступен".into()),
                    Some("check_unavailable") => (
                        p.muted,
                        "Контрольная страница не подтвердила доступность".into(),
                    ),
                    _ => (p.muted, "Ещё не проверялся".into()),
                };
                ui.colored_label(color, status);
                if let Some(t) = health["checkedAt"].as_u64() {
                    ui.colored_label(
                        p.muted,
                        journal::clock(t),
                    );
                }
            });
        }
        Kind::Group => {
            let members = item["proxyIds"].as_array().into_iter().flatten().filter_map(Value::as_str);
            summary(ui, p, summarize(state, members.clone()));
            let ids = members.filter_map(|id| id.parse::<Uuid>().ok());
            let enabled = ids.clone().any(|id| checks.can_enqueue(state, id));
            if ui.add_enabled(enabled, GlowButton::new("Проверить группу"))
                .on_disabled_hover_text("Нет доступных для проверки участников")
                .clicked() {
                checks.enqueue(ui.ctx(), state, ids);
            }
        }
        _ => {}
    }
}

pub(super) fn reason(d: &Value) -> &'static str {
    match d["reason"].as_str() {
        Some("startup") => "Запуск",
        Some("disabled") => "Прокси выключен",
        Some("offline") => "Нет связи",
        Some("recovered") => "Связь восстановлена",
        Some("removed") => "Прокси удалён",
        _ => "Смена подключения",
    }
}

pub(super) fn history(ui: &mut Ui, p: Palette, state: &Value, filter: &mut Option<String>) {
    let events = state["proxyEvents"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if events.is_empty() {
        ui.colored_label(p.muted, "Переключений пока нет");
        return;
    }
    let mut profiles = std::collections::BTreeMap::new();
    for event in events {
        let d = &event["details"];
        if let Some(key) = d["profileId"].as_str() {
            profiles
                .entry(key)
                .or_insert_with(|| d["profileName"].as_str().unwrap_or(key));
        }
    }
    if filter
        .as_deref()
        .is_some_and(|id| !profiles.contains_key(id))
    {
        *filter = None;
    }
    let title = filter
        .as_deref()
        .and_then(|id| profiles.get(id).copied())
        .unwrap_or("Все профили");
    controls::select("history_profile")
        .selected_text(title)
        .show_ui(ui, |ui| {
            controls::option(ui, filter, None, "Все профили");
            for (id, name) in profiles {
                controls::option(ui, filter, Some(id.to_owned()), name);
            }
        });
    ScrollArea::vertical()
        .id_salt("history_table")
        .show(ui, |ui| {
            for event in events {
                let d = &event["details"];
                if filter.as_deref().is_some_and(|id| d["profileId"] != id) {
                    continue;
                }
                let reason = reason(d);
                let t = event["time"].as_u64().unwrap_or(0);
                controls::list_row(ui, p.card(), p, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(d["profileName"].as_str().unwrap_or("Без названия"));
                        ui.colored_label(
                            p.muted,
                            format!(
                                "{} · {reason} · {} мс",
                                journal::clock(t),
                                d["durationMs"].as_u64().unwrap_or(0)
                            ),
                        );
                    });
                    ui.label(format!(
                        "{}  →  {}",
                        d["fromLabel"].as_str().unwrap_or("Без подключения"),
                        d["toLabel"].as_str().unwrap_or("Ожидание сети")
                    ));
                });
            }
        });
}

#[cfg(test)]
#[path = "../../../tests/unit/connections.rs"]
mod tests;
