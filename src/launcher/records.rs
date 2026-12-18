#[path = "connection_form.rs"]
mod connection_form;
#[path = "request_form.rs"]
mod request_form;
#[path = "subscription.rs"]
mod subscription;
#[path = "scenario_form.rs"]
mod scenario_form;
#[path = "startup_batch.rs"]
mod startup_batch;
use super::views::{entries, name};
use super::*;
use anyhow::{ensure, Context as _};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Collection,
    Request,
    Script,
    Scenario,
    Group,
    Proxy,
    Tunnel,
    Run,
    Organize,
    Startup,
    Probes,
}

impl Kind {
    pub fn fields(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Collection => ("requestCollections", "request_collection", "Коллекция"),
            Self::Request => ("savedRequests", "saved_request", "Запрос"),
            Self::Script => ("scripts", "script", "Скрипт"),
            Self::Scenario => ("scenarios", "scenario", "Сценарий"),
            Self::Group => ("groups", "group", "Группа"),
            Self::Proxy => ("proxies", "proxy", "Прокси"),
            Self::Tunnel => ("tunnels", "tunnel", "Туннель"),
            Self::Probes => ("probes","set_probes","Адреса проверки прокси"),
            Self::Startup => ("profiles", "update_startup", "Настройки запуска"),
            Self::Organize => ("profiles", "organize_profiles", "Организация профилей"),
            Self::Run => ("scenarios", "run", "Запуск сценария"),
        }
    }
}

pub(super) struct Record {
    kind: Kind,
    id: Option<Uuid>,
    data: Value,
    text: String,
    secondary: String,
    deleting: bool,
    connection: connection_form::Draft,
    other_connection: Option<(Value, connection_form::Draft)>,
    subscription: subscription::Panel,
    steps: Vec<scenario_form::Draft>,
    run_values: crate::request_editor::Variables,
    pub response: Option<Value>,
    request_json: Option<String>,
    request_error: Option<String>,
}

fn entry(ui: &mut Ui, label: &str, value: &mut Value) {
    let mut text = value.as_str().unwrap_or_default().to_owned();
    controls::caption(ui, label);
    if ui
        .add(controls::Field::new(
            TextEdit::singleline(&mut text).desired_width(f32::INFINITY),
        ))
        .changed()
    {
        *value = Value::String(text);
    }
}

fn lines(ui: &mut Ui, label: &str, text: &mut String, rows: usize) {
    controls::caption(ui, label);
    ui.add(controls::Field::new(
        TextEdit::multiline(text)
            .code_editor()
            .desired_rows(rows)
            .desired_width(f32::INFINITY),
    ));
}

fn choice(ui: &mut Ui, label: &str, value: &mut Value, options: &[(&str, &str)]) {
    let title = options
        .iter()
        .find(|(k, _)| value == k)
        .map(|p| p.1)
        .unwrap_or("Выбрать");
    controls::caption(ui, label);
    controls::select(label)
        .height((options.len() as f32 * 38.).clamp(260., 350.))
        .width(ui.available_width())
        .selected_text(title)
        .show_ui(ui, |ui| {
            for (key, title) in options {
                controls::option(ui, value, json!(key), *title);
            }
        });
}

fn pairs(text: &str, separator: char) -> Result<Vec<[String; 2]>> {
    text.lines()
        .filter(|s| !s.trim().is_empty())
        .map(|line| {
            let (key, value) = line
                .split_once(separator)
                .context("Проверьте разделители в списке")?;
            ensure!(!key.trim().is_empty(), "Пустое название поля");
            Ok([key.trim().to_owned(), value.trim().to_owned()])
        })
        .collect()
}

impl Record {
    pub fn new(kind: Kind, id: Option<Uuid>, source: &Value) -> Self {
        let mut data = source.clone();
        let mut text = String::new();
        let mut secondary = String::new();
        let mut run_values = Default::default();
        if id.is_none() {
            data = match kind {
                Kind::Probes => {
                    text = source.as_array().into_iter().flatten().map(|row|format!("{} {}",row["status"],row["url"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n");
                    json!({})
                }
                Kind::Request => json!({"request":{"method":"GET","url":""}}),
                Kind::Script => json!({"phase":"manual","enabled":false}),
                Kind::Scenario => json!({"steps":[{"action":"open","url":""}]}),
                Kind::Startup => json!({"ids":source,"window":"keep","pages":"keep","search":"keep","viewer":"keep"}),
                Kind::Organize => {
                    json!({"ids":source,"move":false,"folder":"","pin":"","add":"","remove":""})
                }
                Kind::Group => json!({"proxyIds":[]}),
                Kind::Tunnel => {
                    json!({"protocol":"vless","transport":"standard","name":"","host":"","port":443,"serverName":null})
                }
                Kind::Proxy => {
                    json!({"scheme":"http","label":"","host":"","port":8080,"username":null})
                }
                _ => json!({}),
            };
        }
        if !matches!(kind, Kind::Startup | Kind::Organize | Kind::Run | Kind::Proxy | Kind::Probes) && data.get("name").is_none() {
            data["name"] = json!("");
        }
        match kind {
            Kind::Script => {
                text = data["source"].as_str().unwrap_or_default().to_owned();
                secondary = data["allowedOrigins"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            Kind::Collection => {
                text = data["variables"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(key, value)| format!("{key}={}", value.as_str().unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            Kind::Request => {
                let request = &data["request"];
                text = request["headers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|h| {
                        format!(
                            "{}: {}",
                            h[0].as_str().unwrap_or(""),
                            h[1].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                secondary = request["body"].as_str().unwrap_or_default().to_owned();
            }
            Kind::Run => {
                data = json!({"name":name(source)});
                match scenario_values::empty(source) {
                    Ok(values) => run_values = values,
                    Err(error) => data["inputError"] = json!(error.to_string()),
                }
            }
            _ => (),
        }
        let steps = if kind == Kind::Scenario {
            data.as_object_mut()
                .and_then(|v| v.remove("steps"))
                .and_then(|v| match v {
                    Value::Array(values) => {
                        Some(values.iter().map(scenario_form::Draft::from_step).collect())
                    }
                    _ => None,
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            steps,
            run_values,
            kind,
            id,
            connection: connection_form::Draft::from_data(&data),
            other_connection: None,
            subscription: subscription::Panel::default(),
            data,
            text,
            secondary,
            deleting: false,
            response: None,
            request_json: None,
            request_error: None,
        }
    }

    pub fn connection_import()->Self {
        let mut record=Self::new(Kind::Tunnel,None,&Value::Null);
        record.connection.import=true;
        record
    }

    fn manual_connection(&mut self, kind: Kind) {
        let persist = self.connection.persist;
        if self.kind != kind {
            let (mut value, mut draft) = self.other_connection.take().unwrap_or_else(|| {
                let record = Self::new(kind, None, &Value::Null);
                (record.data, record.connection)
            });
            std::mem::swap(&mut self.data, &mut value);
            std::mem::swap(&mut self.connection, &mut draft);
            self.other_connection = Some((value, draft));
            self.kind = kind;
        }
        self.connection.persist = persist;
        self.connection.import = false;
    }

    pub fn from_saved(kind: Kind, id: Uuid, item: &Value, state: &Value) -> Self {
        let mut record = Self::new(kind, Some(id), item);
        record.connection.missing =
            state["missingCredentials"][kind.fields().0][id.to_string()] == true;
        if !record.connection.missing {
            record.connection.persist = state["connectionStorage"][kind.fields().0][id.to_string()].as_bool();
        }
        record
    }

    pub fn revision(&self) -> u64 {
        if self.id.is_none() && matches!(self.kind, Kind::Tunnel | Kind::Proxy) {
            let signature = |kind, data:&Value, draft:&connection_form::Draft| {
                let clean=Self::new(kind,None,&Value::Null);
                (clean.data != *data || clean.connection.revision() != draft.revision())
                    .then(||super::revision(&(data,draft.revision())))
            };
            let active = signature(self.kind,&self.data,&self.connection);
            let (proxy,tunnel) = if self.kind==Kind::Proxy {
                (active,self.other_connection.as_ref().and_then(|(v,d)|signature(Kind::Tunnel,v,d)))
            } else {
                (self.other_connection.as_ref().and_then(|(v,d)|signature(Kind::Proxy,v,d)),active)
            };
            return super::revision(&(&self.text,proxy,tunnel));
        }
        if self.kind == Kind::Request {
            if let Ok(request) = self.request_value() {
                return super::revision(&(&self.data["name"], &self.data["collectionId"], request));
            }
        }
        if self.kind == Kind::Run {
            return 0;
        }
        super::revision(&(
            &self.steps,
            &self.data,
            &self.text,
            &self.secondary,
            &self.request_json,
            self.connection.revision(),
        ))
    }

    pub fn import_error(&mut self, output: &Value) -> Option<String> {
        let errors = output["errors"].as_array().filter(|v| !v.is_empty())?;
        if self.connection.import && subscription::is_link(&self.text) {
            self.subscription.keep_failed(errors);
            let saved=output["ids"].as_array().map_or(0,Vec::len);
            return Some(format!("Сохранено {saved}. Не удалось сохранить {}. Проверьте системное хранилище.",errors.len()));
        }
        let rows: Vec<_> = self
            .text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let failed: Vec<_> = errors
            .iter()
            .filter_map(|e| {
                rows.get((e["line"].as_u64()? as usize).checked_sub(1)?)
                    .copied()
            })
            .collect();
        self.text = failed.join("\n");
        let saved = output["ids"].as_array().map_or(0, Vec::len);
        Some(format!("Сохранено {saved}. В форме остались строки с ошибками ({}). Проверьте адреса и доступ к хранилищу.", errors.len()))
    }

    pub(super) fn task(&self, send: bool) -> Result<Rpc> {
        let entity = self.kind.fields().1.to_string();
        if self.deleting {
            return Ok(Rpc::Delete {
                entity,
                id: self.id.context("Не выбрана запись")?,
            });
        }
        let mut data = self.data.clone();
        match self.kind {
            Kind::Probes => {
                let mut probes = Vec::new();
                for (i, line) in self.text.lines().enumerate() {
                    let line = line.trim();
                    if line.is_empty() {continue;}
                    let (code, address) = line.split_once(char::is_whitespace).with_context(||format!("Строка {} · нужен код и адрес", i+1))?;
                    let status = code.parse::<u16>().ok().filter(|n|(200..300).contains(n)).context("Код ответа должен быть от 200 до 299")?;
                    let url = crate::model::web_url(address.trim())?;
                    ensure!(url.scheme()=="https" && url.fragment().is_none() && !address.trim().contains(char::is_whitespace), "Укажите HTTPS-адрес без пробелов и фрагмента");
                    probes.push(crate::model::Probe{url:url.to_string(),status});
                }
                ensure!(probes.len()<=4, "Можно задать до четырёх адресов");
                return Ok(Rpc::SetProbes{probes});
            }
            Kind::Startup => return self.startup_task(),
            Kind::Organize => {
                let changes = crate::organization::Changes {
                    folder: (data["move"] == true)
                        .then(|| data["folder"].as_str().unwrap_or_default().into()),
                    add_tags: library::split_tags(data["add"].as_str().unwrap_or_default()),
                    remove_tags: library::split_tags(data["remove"].as_str().unwrap_or_default()),
                    pinned: match data["pin"].as_str() {
                        Some("on") => Some(true),
                        Some("off") => Some(false),
                        _ => None,
                    },
                };
                crate::organization::Details::default().changed(&changes)?;
                return Ok(Rpc::OrganizeProfiles {
                    ids: serde_json::from_value(data["ids"].clone())?,
                    changes,
                });
            }
            Kind::Collection => {
                let vars: std::collections::BTreeMap<_, _> = pairs(&self.text, '=')?
                    .into_iter()
                    .map(|[k, v]| (k, v))
                    .collect();
                data["variables"] = json!(vars);
            }
            Kind::Request => {
                data["request"] = self.request_value()?;
                if send {
                    return Ok(Rpc::WebRequest {
                        request: Some(serde_json::from_value(data["request"].clone())?),
                        collection_id: serde_json::from_value(data["collectionId"].clone())?,
                        saved_id: self.id,
                        secrets: Default::default(),
                    });
                }
                ensure!(
                    data["collectionId"].is_string(),
                    "Выберите коллекцию для сохранения"
                );
            }
            Kind::Script => {
                data["source"] = json!(self.text);
                data["allowedOrigins"] = json!(self
                    .secondary
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>());
            }
            Kind::Tunnel | Kind::Proxy if self.connection.import && self.id.is_none() => {
                let persist = self.connection.remember(connection_form::Draft::vpn_import(&self.text));
                if subscription::is_link(&self.text) {
                    return self.subscription.import(&self.text, persist);
                }
                return Ok(connection_form::detect(&self.text, persist)?.0);
            }
            Kind::Tunnel | Kind::Proxy => {
                return self.connection.save(self.kind, self.id, &data);
            }
            Kind::Scenario => data["steps"] = self.step_values()?,
            Kind::Run => {
                if let Some(error) = data["inputError"].as_str() {
                    anyhow::bail!("{error}");
                }
                return Ok(Rpc::Run {
                    id: data["profile"]
                        .as_str()
                        .context("Выберите открытый профиль")?
                        .parse()?,
                    scenario: self.id.context("Выберите сценарий")?,
                    tab: Some(data["tab"].as_str().context("Выберите вкладку")?.to_owned()),
                    inputs: self.run_values.clone(),
                })
            }

            _ => (),
        }
        ensure!(
            data["name"].as_str().is_some_and(|s| !s.trim().is_empty()),
            "Укажите название"
        );
        Ok(Rpc::Save {
            entity,
            id: self.id,
            value: data,
        })
    }

    fn inputs(&mut self, ui: &mut Ui, p: Palette, state: &Value) {
        let config = &state["config"];
        if self.kind == Kind::Probes {
            ui.label("До четырёх HTTPS-адресов. Сначала ожидаемый код 2xx, затем адрес с путём.");
            lines(ui, "Например, 204 https://www.gstatic.com/generate_204", &mut self.text, 5);
            if ui.neon_button("Восстановить стандартные адреса").clicked(){self.text.clear();}
            if self.text.trim().is_empty(){ui.colored_label(p.muted,"Будут использоваться Google и резервный адрес Cloudflare.");}
            return;
        }
        if self.kind == Kind::Startup {
            self.startup_fields(ui, p, state);
            return;
        }
        if self.kind == Kind::Organize {
            let ids = self.data["ids"].as_array().cloned().unwrap_or_default();
            let names = ids
                .iter()
                .filter_map(Value::as_str)
                .map(|id| name(&config["profiles"][id]))
                .collect::<Vec<_>>()
                .join(", ");
            ui.label(format!("Выбрано профилей   {}", ids.len()));
            ui.add(Label::new(RichText::new(&names).color(p.muted)).truncate())
                .on_hover_text(names);
            let mut move_folder = self.data["move"] == true;
            if controls::check(ui, &mut move_folder, "Переместить в папку").changed()
            {
                self.data["move"] = json!(move_folder);
            }
            if move_folder {
                let mut folder = self.data["folder"].as_str().unwrap_or_default().to_owned();
                library::Catalog::from_profiles(config).folder_field(ui, p, &mut folder);
                self.data["folder"] = json!(folder);
            }
            choice(
                ui,
                "Закрепление",
                &mut self.data["pin"],
                &[
                    ("", "Оставить как есть"),
                    ("on", "Закрепить"),
                    ("off", "Открепить"),
                ],
            );
            entry(ui, "Добавить метки через запятую", &mut self.data["add"]);
            entry(ui, "Убрать метки через запятую", &mut self.data["remove"]);
            ui.colored_label(p.muted, "Заметки и настройки запуска сохранятся.");
            return;
        }
        if matches!(self.kind, Kind::Proxy | Kind::Tunnel) {
            if self.id.is_none() {
                if !self.connection.import && ui.neon_link("Распознать по ссылке").clicked(){
                    self.connection.import = true;
                    return;
                }
                if self.connection.import {
                    let rows = if subscription::is_link(&self.text) {2} else {5};
                    lines(
                        ui,
                        "Адрес, ключ VPN или HTTPS-ссылка на подписку",
                        &mut self.text,
                        rows,
                    );
                    {
                        if !self.text.trim().is_empty() {
                            self.connection.storage(ui, true, connection_form::Draft::vpn_import(&self.text));
                        }
                        self.subscription.show(ui,p,&self.text);
                        if self.text.trim().is_empty() {
                            ui.colored_label(p.muted,"По одному подключению в строке. HTTP, HTTPS, SOCKS5, VLESS, Hysteria 2. Для адреса без протокола используется HTTP.");
                            ui.collapsing("Заполнить вручную",|ui| {
                                ui.horizontal(|ui|{
                                    if ui.neon_button("Прокси").clicked(){self.manual_connection(Kind::Proxy);}
                                    if ui.neon_button("VPN").clicked(){self.manual_connection(Kind::Tunnel);}
                                });
                            });
                        } else if !subscription::is_link(&self.text) {
                            match connection_form::detect(&self.text,false) {
                                Ok((_,info))=>{
                                    let count=self.text.lines().filter(|s|!s.trim().is_empty()).count();
                                    ui.colored_label(p.green,format!("К импорту   {count}     ·     {info}"));
                                }
                                Err(e)=>{
                                    ui.colored_label(p.red,e.to_string());
                                    if self.text.lines().take(251).count()<=250 {
                                        let issues=connection_form::rejected_lines(&self.text);
                                        if !issues.is_empty(){
                                            let rows=issues.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
                                            ui.colored_label(p.muted,format!("Проверьте строки или повторы   ·   {rows}"));
                                            if ui.neon_button("Скопировать номера строк").clicked(){ui.ctx().copy_text(rows);}
                                        }
                                    }
                                }
                            }
                        }
                    }
                    return;
                }
            }
            self.connection
                .show(ui, p, self.kind, self.id, &mut self.data);
            return;
        }
        entry(ui, "Название", &mut self.data["name"]);
        match self.kind {
            Kind::Group => {
                ui.label("Выберите прокси в порядке приоритета");
                let ids = self.data["proxyIds"].as_array_mut().unwrap();
                for (id, proxy) in entries(&config["proxies"]) {
                    let pos = ids.iter().position(|v| *v == json!(id));
                    let mut included = pos.is_some();
                    let label = if let Some(n) = pos {
                        format!("{}. {}", n + 1, name(proxy))
                    } else {
                        name(proxy).to_string()
                    };
                    if controls::check(ui, &mut included, label).changed() {
                        if let Some(n) = pos {
                            ids.remove(n);
                        } else {
                            ids.push(json!(id));
                        }
                    }
                }
            }
            Kind::Collection => {
                lines(ui, "Переменные, по одной паре ИМЯ=значение на строку", &mut self.text, 5);
                ui.separator();
                ui.strong("Доступ из расширения");
                ui.colored_label(p.muted, "При запуске выбранные профили получат копию запросов с обычными переменными. Секреты останутся шаблонами. Изменения применятся при следующем запуске.");
                let mut selected = self.data["sharedProfiles"].as_array().cloned().unwrap_or_default();
                let profiles = entries(&config["profiles"]);
                if profiles.is_empty() { ui.colored_label(p.muted, "Пока нет профилей"); }
                ScrollArea::vertical().id_salt("request-profiles").max_height(155.).show(ui, |ui| {
                    for (id, item) in profiles {
                        let key = json!(id);
                        let mut checked = selected.contains(&key);
                        let changed = ui.push_id(id, |ui| controls::check(ui, &mut checked, name(item)).changed()).inner;
                        if changed {
                            selected.retain(|v| *v != key);
                            if checked { selected.push(key); }
                            self.data["sharedProfiles"] = json!(selected);
                        }
                    }
                });
            }
            Kind::Request => {
                controls::caption(ui, "Коллекция");
                let title = self.data["collectionId"]
                    .as_str()
                    .map(|id| name(&config["requestCollections"][id]))
                    .unwrap_or("Без коллекции");
                controls::select("collection")
                    .width(ui.available_width())
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for (id, item) in entries(&config["requestCollections"]) {
                            controls::option(
                                ui,
                                &mut self.data["collectionId"],
                                json!(id),
                                name(item),
                            );
                        }
                    });
                self.request_fields(ui, p);
            }
            Kind::Script => {
                lines(ui, "Разрешённые сайты", &mut self.secondary, 2);
                lines(ui, "Исходный код", &mut self.text, 8);
                choice(
                    ui,
                    "Момент запуска",
                    &mut self.data["phase"],
                    &[
                        ("manual", "Вручную"),
                        ("dom_ready", "После загрузки страницы"),
                        ("document_start", "В начале загрузки"),
                    ],
                );
                let mut enabled = self.data["enabled"] == true;
                if controls::check(ui, &mut enabled, "Включён").changed() {
                    self.data["enabled"] = json!(enabled);
                }
            }
            Kind::Scenario => self.steps(ui, p, config),
            _ => (),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        state: &Value,
        intent: &mut Option<Rpc>,
        close: &mut bool,
        error: &mut Option<String>,
    ) {
        let title = match (self.kind, self.id.is_some()) {
            (Kind::Tunnel | Kind::Proxy,false) if self.connection.import => "Добавить подключения",
            (Kind::Proxy, true) => "Изменить прокси",
            (Kind::Proxy, false) => "Добавить прокси",
            (Kind::Tunnel, true) => "Изменить VPN",
            (Kind::Tunnel, false) => "Добавить VPN",
            _ => self.kind.fields().2,
        };
        ui.horizontal(|ui| {
            heading(ui, title, 22.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, p, icons::Icon::Close).clicked() {
                    *close = true;
                }
            });
        });
        ui.separator();
        let mut send = false;
        let mut submit = false;
        if self.deleting {
            ui.label(format!("Удалить «{}»?", name(&self.data)));
            if self.kind == Kind::Collection {
                ui.colored_label(p.red, "Запросы этой коллекции тоже будут удалены.");
            }
        } else {
            let height = (ui.ctx().screen_rect().height() - 230.).max(200.);
            let mut fields = ScrollArea::vertical()
                .id_salt("fields")
                .max_height(height);
            if self.kind == Kind::Scenario {
                fields = fields.min_scrolled_height(height).auto_shrink([true, false]);
            }
            fields.show(ui, |ui| {
                if self.kind == Kind::Run {
                    self.run_inputs(ui, p, state, intent);
                } else {
                    if self.kind == Kind::Scenario {
                        ui.set_width(ui.available_width() - 12.);
                        ui.spacing_mut().item_spacing.y = 10.;
                    }
                    self.inputs(ui, p, state);
                }
            });
        }
        if let Some(message) = error {
            ui.colored_label(p.red, message.as_str());
        }
        ui.separator();
        ui.horizontal(|ui| {
            if self.id.is_some()
                && self.kind != Kind::Run
                && !self.deleting
                && icons::button(ui, p, icons::Icon::Remove).clicked()
            {
                self.deleting = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.is_request() {
                    send = action(ui, "Отправить запрос", p).clicked();
                }
                let title = if self.deleting {
                    "Да, удалить"
                } else if self.connection.import {
                    "Импортировать"
                } else if self.kind == Kind::Run {
                    "Запустить"
                } else {
                    "Сохранить"
                };
                let shortcut = !self.deleting && self.kind != Kind::Run;
                let ready = if self.connection.import && subscription::is_link(&self.text) {
                    self.subscription.ready(&self.text)
                } else if self.connection.import {
                    !self.text.trim().is_empty()
                } else if self.kind == Kind::Startup {
                    self.startup_changed()
                } else {
                    self.kind != Kind::Run
                        || self.data["profile"].as_str().is_some_and(|id| {
                            state["sessions"][id].is_object() && self.data["tab"].is_string()
                        })
                };
                submit = ui
                    .add_enabled_ui(ready, |ui| if self.is_request() { ui.neon_button(title) } else { action(ui, title, p) })
                    .inner
                    .on_hover_text(if shortcut { "Ctrl+S" } else { title })
                    .clicked()
                    || (ready && shortcut && save_shortcut(ui));
                if ui.neon_button("Отмена").clicked() {
                    if self.deleting {
                        self.deleting = false;
                    } else {
                        *close = true;
                    }
                }
            });
        });
        if submit || send {
            match self.task(send) {
                Ok(task) => *intent = Some(task),
                Err(e) => *error = Some(e.to_string()),
            }
        }
    }
}
