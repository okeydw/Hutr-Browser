use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Default)]
enum Group {
    #[default]
    All,
    Profiles,
    Scenarios,
    Connections,
}

#[derive(Default)]
pub(super) struct Filter {
    group: Group,
    issues: bool,
    current_only: bool,
    timeline: Option<String>,
    query: String,
    pub(super) focus: Option<Uuid>,
}

#[cfg(windows)]
pub(super) fn local(seconds:u64)->Option<(String,String)> {
    use windows_sys::Win32::{Foundation::{FILETIME,SYSTEMTIME},System::Time::{FileTimeToSystemTime,SystemTimeToTzSpecificLocalTimeEx}};
    let ticks=seconds.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let file=FILETIME{dwLowDateTime:ticks as u32,dwHighDateTime:(ticks>>32) as u32};
    let mut utc=SYSTEMTIME::default();
    let mut value=SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&file,&mut utc)==0 || SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(),&utc,&mut value)==0{return None;}
    }
    Some((format!("{:02}.{:02}.{:04}",value.wDay,value.wMonth,value.wYear),format!("{:02}:{:02}:{:02}",value.wHour,value.wMinute,value.wSecond)))
}

#[cfg(unix)]
pub(super) fn local(seconds:u64)->Option<(String,String)> {
    let time:libc::time_t=seconds.try_into().ok()?;
    let mut out=std::mem::MaybeUninit::uninit();
    let value=unsafe{
        if libc::localtime_r(&time,out.as_mut_ptr()).is_null(){return None;}
        out.assume_init()
    };
    Some((format!("{:02}.{:02}.{:04}",value.tm_mday,value.tm_mon+1,value.tm_year+1900),format!("{:02}:{:02}:{:02}",value.tm_hour,value.tm_min,value.tm_sec)))
}

pub(super) fn clock(seconds: u64) -> String {
    local(seconds).map_or_else(||"—".into(),|(_,clock)|clock)
}

pub(super) fn profile_name<'a>(config: &'a Value, id: &str) -> &'a str {
    config["profiles"][id]["name"]
        .as_str()
        .or_else(|| config["archivedProfiles"][id]["name"].as_str())
        .unwrap_or("Удалённый профиль")
}

pub(super) fn run_status(state: &str) -> &'static str {
    match state {
        "running" => "Выполняется",
        "paused" => "На паузе",
        "failed" => "Ошибка",
        "interrupted" => "Прерван",
        "completed" => "Завершён",
        "cancelled" => "Остановлен",
        "queued" => "В очереди",
        "waiting_proxy" => "Ожидание соединения",
        "ambiguous" => "Требуется решение",
        _ => "Неизвестный статус",
    }
}

pub(super) fn progress(run: &Value) -> (u64, u64) {
    let total = run["total"].as_u64().unwrap_or_default();
    let step = if run["state"] == "queued" {
        0
    } else {
        run["step"]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(1)
            .min(total)
    };
    (step, total)
}

enum Action {
    Open(Uuid),
    History(String),
}

struct Entry<'a> {
    event_id: Option<&'a str>,
    current: bool,
    date: Option<String>,
    group: Group,
    issue: bool,
    time: u64,
    subject: String,
    title: String,
    target: &'a str,
    run_id: Option<&'a str>,
    focus: Option<Uuid>,
}

impl<'a> Entry<'a> {
    fn new(event: &'a Value, config: &Value, runs: &HashMap<&str, &Value>) -> Option<Self> {
        let d = &event["details"];
        let event_type = event["type"].as_str()?;
        let mut entry = Self {
            event_id: event["id"].as_str(),
            current: event["currentInstance"] != false,
            date: local(event["time"].as_u64()?).map(|(date,_)| date),
            group: Group::Profiles,
            issue: false,
            time: event["time"].as_u64()?,
            subject: String::new(),
            title: String::new(),
            target: d["profileId"].as_str().or_else(|| d["id"].as_str())?,
            run_id: None,
            focus: None,
        };
        let profile = profile_name(config, entry.target);
        entry.subject = profile.to_owned();
        entry.title = match event_type {
            "profile.started" => {
                let mode = if d["runtime"] == "isolated" {
                    "Изолированно"
                } else {
                    "Локально"
                };
                let owner = if d["webdriver"] == true {
                    " · Selenium"
                } else {
                    ""
                };
                entry.issue = d["waitingProxy"] == true;
                let state = if entry.issue {
                    "Ожидание соединения"
                } else {
                    "Профиль открыт"
                };
                format!("{state} · {mode}{owner}")
            }
            "profile.start.failed" => {
                entry.issue = true;
                let reason = match d["stage"].as_str() {
                    Some("busy") => "Профиль уже открыт",
                    Some("capacity") => "Достигнут лимит профилей. Закройте ненужное окно",
                    Some("isolated_settings") => "Проверьте настройки изолированного профиля",
                    Some("runtime") => "Проверьте среду Hutr-Runtime",
                    Some("connection") => "Проверьте подключение профиля",
                    Some("chromium") => "Не удалось запустить Chromium",
                    Some("first_tab") => "Chromium не открыл первую вкладку",
                    Some("start_urls") => "Не удалось открыть стартовую страницу",
                    Some("webdriver") => "Проверьте параметры Selenium и стартовые страницы",
                    Some("start_page") => "Не удалось открыть стартовую страницу",
                    _ => "Проверьте доступность профиля",
                };
                let source = if d["webdriver"] == true {
                    "Selenium"
                } else {
                    "Ошибка запуска"
                };
                match d["startPageNumber"].as_u64() {
                    Some(page) => format!("{source} · {reason} №{page}"),
                    None => format!("{source} · {reason}"),
                }
            }
            "profile.stopped" => "Профиль закрыт".into(),
            "run.state.changed" | "run.step.finished" => {
                entry.group = Group::Scenarios;
                entry.target = d["profileId"].as_str()?;
                let id = d["id"].as_str()?;
                entry.run_id = Some(id);
                let name = match runs.get(id) {
                    Some(run) if (entry.current || (d["state"] == "interrupted" && run["state"] == "interrupted"))
                        && run["profileId"] == entry.target => {
                        entry.focus = id.parse().ok();
                        views::name(run)
                    }
                    _ => d["scenarioId"]
                        .as_str()
                        .and_then(|id| config["scenarios"][id]["name"].as_str())
                        .unwrap_or("Сценарий"),
                };
                entry.subject = format!("{profile}  /  {name}");
                let (step, total) = progress(d);
                if event_type == "run.step.finished" {
                    entry.issue = d["skipped"] == true;
                    let result = if entry.issue {
                        "пропущен"
                    } else {
                        "завершён"
                    };
                    format!("Шаг {step} из {total} {result}")
                } else {
                    let state = d["state"].as_str()?;
                    entry.issue = matches!(state, "failed" | "ambiguous" | "waiting_proxy" | "interrupted");
                    format!("{} · Шаг {step} из {total}", run_status(state))
                }
            }
            "proxy.health.changed" => {
                entry.group = Group::Connections;
                entry.subject = config["proxies"][entry.target]["label"]
                    .as_str()
                    .unwrap_or("Удалённое подключение")
                    .into();
                let status = d["status"].as_str()?;
                entry.issue = !matches!(status, "healthy" | "disabled");
                match status {
                    "healthy" => d["latencyMs"]
                        .as_u64()
                        .map(|ms| format!("Доступно · {ms} мс"))
                        .unwrap_or_else(|| "Доступно".into()),
                    "offline" => "Недоступно".into(),
                    "degraded" => "Сбой соединения".into(),
                    "disabled" => "Отключено".into(),
                    _ => "Нет результата".into(),
                }
            }
            "proxy.switched" | "proxy.waiting" => {
                entry.group = Group::Connections;
                entry.issue = event_type == "proxy.waiting" || d["reason"] == "offline";
                entry.subject = d["profileName"].as_str().unwrap_or(profile).into();
                let reason = connections::reason(d);
                let label = |field: &str| {
                    d[field].as_str().map(|id| {
                        config["proxies"][id]["label"]
                            .as_str()
                            .unwrap_or("Удалённое подключение")
                    })
                };
                let from = label("from").unwrap_or("Нет подключения");
                let to = label("to").unwrap_or("Ожидание соединения");
                format!("{reason} · {from} → {to}")
            }
            _ => return None,
        };
        Some(entry)
    }

    fn matches(&self, filter: &Filter, query: &str) -> bool {
        if let Some(id) = &filter.timeline {
            return self.run_id == Some(id.as_str());
        }
        (!filter.current_only || self.current)
            && (filter.group == Group::All || filter.group == self.group)
            && (!filter.issues || self.issue)
            && (query.is_empty()
                || self.date.as_ref().is_some_and(|date| date.contains(query))
                || self.target.contains(query)
                || self.run_id.is_some_and(|id| id.contains(query))
                || self.title.to_lowercase().contains(query)
                || self.subject.to_lowercase().contains(query))
    }

    fn show(&self, ui: &mut Ui, p: Palette, first: bool, timeline: bool) -> Option<Action> {
        let mut open = None;
        let ink = if self.issue {
            p.red
        } else {
            match self.group {
                Group::Profiles => p.accent,
                Group::Connections => p.green,
                _ => p.neon,
            }
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.), Sense::hover());
        let center = r.left_center();
        let painter = ui.painter();
        let hover = ui.ctx().animate_bool_with_time(
            ui.make_persistent_id("event-hover"), ui.rect_contains_pointer(r), 0.16,
        );
        if hover > 0.01 {
            painter.rect_filled(r.shrink2(vec2(0., 2.)), 7, p.neon.gamma_multiply(hover * 0.06));
        }
        if !first {
            painter.hline(r.x_range(), r.top(), Stroke::new(1_f32, p.line));
        }
        painter.circle_filled(center + vec2(8., 0.), 3.5, ink);
        if let Some(date) = &self.date {
            painter.text(
                center + vec2(23., 10.),
                Align2::LEFT_CENTER,
                date,
                FontId::monospace(11.5),
                p.muted,
            );
        }
        painter.text(
            center + vec2(23., if self.date.is_some() { -9. } else { 0. }),
            Align2::LEFT_CENTER,
            clock(self.time),
            FontId::monospace(12.),
            p.muted,
        );
        let text_rect = Rect::from_min_max(r.min + vec2(134., 0.), r.max - vec2(112., 0.));
        for (text, y, font, color) in [
            (
                &self.title,
                19.,
                theme::medium(ui, 14.5),
                if self.issue { ink } else { p.text },
            ),
            (&self.subject, 40., FontId::proportional(13.5), p.muted),
        ] {
            let at = text_rect.min + vec2(0., y);
            let line = text.replace(['\n', '\r'], " ");
            let galley = WidgetText::from(RichText::new(line).font(font).color(color)).into_galley(
                ui,
                Some(TextWrapMode::Truncate),
                text_rect.width(),
                TextStyle::Body,
            );
            ui.painter()
                .with_clip_rect(text_rect.intersect(ui.clip_rect()))
                .galley(at - vec2(0., galley.size().y * 0.5), galley, color);
        }
        let source = if self.current {
            "Текущий сеанс Hutr"
        } else {
            "Другой сеанс Hutr"
        };
        let info = format!(
            "{}\n{}\nID  {}\n{source}",
            self.title, self.subject, self.target
        );
        ui.interact(text_rect, ui.auto_id_with("event"), Sense::hover())
            .on_hover_text(info);
        let right = Rect::from_center_size(r.right_center() - vec2(53., 0.), vec2(100., 34.));
        if let Some(id) = self.focus {
            if ui
                .put(right, GlowLink::new(RichText::new("К запуску").color(p.accent)))
                .on_hover_text(id.to_string())
                .clicked()
            {
                open = Some(Action::Open(id));
            }
        } else if let Some(run) = self.run_id.filter(|_| !timeline) {
            if ui
                .put(
                    right,
                    GlowLink::new(RichText::new("Ход запуска").color(p.accent)),
                )
                .on_hover_text("Сохранённые события этого запуска по порядку")
                .clicked()
            {
                open = Some(Action::History(run.into()));
            }
        } else {
            let id = self.run_id.unwrap_or(self.target);
            if let Some(short) = id.get(..8) {
                if ui
                    .put(right, GlowLink::new(RichText::new(short).monospace().size(13.)))
                    .on_hover_text(format!("Скопировать ID · {id}"))
                    .clicked()
                {
                    ui.ctx().copy_text(id.to_owned());
                }
            }
        }
        open
    }
}

impl Filter {
    pub(super) fn open_history(&mut self, id: Uuid) {
        self.focus = None;
        self.timeline = Some(id.to_string());
    }

    pub(super) fn show(&mut self, ui: &mut Ui, p: Palette, state: &Value) -> bool {
        let mut changed = false;
        if state["journalIncomplete"] == true {
            ui.colored_label(
                p.red,
                "Журнал неполный. Часть событий не удалось сохранить или прочитать.",
            );
        }
        if let Some(id) = self.timeline.clone() {
            ui.horizontal_wrapped(|ui| {
                if ui.neon_button("Ко всем событиям").clicked() {
                    self.timeline = None;
                    changed = true;
                }
                ui.label("Ход запуска");
                if ui
                    .neon_link(RichText::new(id.get(..8).unwrap_or(&id)).monospace())
                    .on_hover_text(format!("Скопировать ID запуска · {id}"))
                    .clicked()
                {
                    ui.ctx().copy_text(id);
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (group, title) in [
                    (Group::All, "Все"),
                    (Group::Profiles, "Профили"),
                    (Group::Scenarios, "Сценарии"),
                    (Group::Connections, "Подключения"),
                ] {
                    changed |= controls::segment(ui, &mut self.group, group, title).changed();
                }
                ui.add_space(6.);
                changed |= controls::check(ui, &mut self.issues, "Только проблемы").changed();
            });
            ui.horizontal(|ui| {
                let response = ui.add(controls::Field::search(
                    TextEdit::singleline(&mut self.query)
                        .desired_width((ui.available_width() - 240.).clamp(160., 420.))
                        .hint_text(theme::hint(p, "Имя, событие или ID")),
                ));
                changed |= response.changed();
                if ui.is_enabled()
                    && ui.input(|input| input.modifiers.command && input.key_pressed(Key::F))
                {
                    response.request_focus();
                }
                changed |= controls::check(ui, &mut self.current_only, "Этот сеанс")
                    .on_hover_text("События текущего экземпляра Hutr")
                    .changed();
                if (self.group != Group::All
                    || self.issues
                    || self.current_only
                    || !self.query.is_empty())
                    && ui.neon_button("Сбросить").clicked()
                {
                    *self = Self::default();
                    changed = true;
                }
            });
        }
        let runs: HashMap<_, _> = state["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|run| Some((run["id"].as_str()?, run)))
            .collect();
        let query = self.query.trim().to_lowercase();
        let journal = state["journal"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut entries: Vec<_> = journal
            .iter()
            .rev()
            .filter_map(|event| Entry::new(event, &state["config"], &runs))
            .filter(|entry| entry.matches(self, &query))
            .collect();
        let timeline = self.timeline.is_some();
        let caption = if timeline {
            entries.reverse();
            format!("Сохранено событий   {}   ·   Сначала ранние", entries.len())
        } else {
            format!(
                "События   {} из {}    ·    Сначала новые",
                entries.len(),
                journal.len()
            )
        };
        ui.colored_label(p.muted, caption);
        let mut open = None;
        p.card()
            .inner_margin(Margin::symmetric(14, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if entries.is_empty() {
                    ui.add_space(14.);
                    ui.label(if journal.is_empty() {
                        "Здесь появятся события Hutr"
                    } else {
                        "Нет событий по этим условиям"
                    });
                    ui.add_space(14.);
                    return;
                }
                ui.spacing_mut().item_spacing.y = 0.;
                let mut scroll = ScrollArea::vertical().id_salt(("journal", timeline));
                if changed {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show_rows(ui, 60., entries.len(), |ui, range| {
                    ui.set_max_width(ui.available_width() - 10.);
                    for index in range {
                        let entry = &entries[index];
                        if let Some(id) = ui
                            .push_id((index, entry.event_id), |ui| {
                                entry.show(ui, p, index == 0, timeline)
                            })
                            .inner
                        {
                            open = Some(id);
                        }
                    }
                });
            });
        match open {
            Some(Action::Open(id)) => {
                self.focus = Some(id);
                true
            }
            Some(Action::History(run)) => {
                self.timeline = Some(run);
                ui.ctx().request_repaint();
                false
            }
            None => false,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/journal.rs"]
mod tests;
