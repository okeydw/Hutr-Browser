use super::*;
use crate::model::CheckCondition;

const ACTIONS: &[(&str, &str)] = &[
    ("open", "Открыть страницу"),
    ("wait", "Дождаться элемента"),
    ("check", "Проверить условие"),
    ("click", "Нажать"),
    ("fill", "Заполнить"),
    ("read", "Прочитать текст"),
    ("screenshot", "Снимок страницы"),
    ("script", "Выполнить JS-скрипт"),
];

#[derive(Clone, Hash)]
pub(super) struct Draft {
    key: Uuid,
    fields: Value,
    timeout: String,
    args: String,
}

impl Draft {
    pub(super) fn from_step(step: &Value) -> Self {
        let mut fields = step.clone();
        let timeout = step
            .get("timeout_ms")
            .or_else(|| step.get("timeoutMs"))
            .and_then(Value::as_u64)
            .map(|ms| ms.to_string())
            .unwrap_or_default();
        let args = if step["args"].is_null() {
            String::new()
        } else {
            step["args"].to_string()
        };
        if let Some(data) = fields.as_object_mut() {
            for key in ["timeout_ms", "timeoutMs", "args"] {
                data.remove(key);
            }
        }
        Self {
            key: Uuid::new_v4(),
            fields,
            timeout,
            args,
        }
    }

    fn value(&self) -> Result<Value> {
        let mut step = self.fields.clone();
        if !self.timeout.trim().is_empty() {
            let ms: u64 = self
                .timeout
                .trim()
                .parse()
                .context("Введите целое число миллисекунд")?;
            step["timeout_ms"] = json!(ms);
        }
        if step["action"] == "script" {
            ensure!(step["id"].is_string(), "Выберите скрипт");
            if !self.args.trim().is_empty() {
                step["args"] = serde_json::from_str(&self.args).map_err(|e| {
                    anyhow::anyhow!(
                        "Проверьте JSON аргументов в строке {}, столбце {}",
                        e.line(),
                        e.column()
                    )
                })?;
            }
        }
        let parsed: crate::model::Step =
            serde_json::from_value(step).context("Заполните поля действия")?;
        parsed.validate()?;
        Ok(serde_json::to_value(parsed)?)
    }

    fn script(&mut self, ui: &mut Ui, p: Palette, config: &Value) {
        let scripts = &config["scripts"];
        let available: Vec<_> = entries(scripts)
            .into_iter()
            .filter(|(_, s)| s["phase"] == "manual" && s["enabled"] == true)
            .collect();
        let id = &mut self.fields["id"];
        let selected = id.as_str().and_then(|key| scripts.get(key));
        controls::caption(ui, "Скрипт из библиотеки");
        controls::select("script")
            .width(ui.available_width())
            .selected_text(selected.map(name).unwrap_or("Выберите скрипт"))
            .show_ui(ui, |ui| {
                for (key, script) in &available {
                    controls::option(ui, id, json!(key), name(script));
                }
                if available.is_empty() {
                    ui.label("Нет включённых ручных скриптов");
                }
            });
        if available.is_empty() {
            ui.colored_label(p.muted,"В разделе «JS-скрипты» включите скрипт с ручным запуском и добавьте его в профиль.");
        } else if let Some(key) = id.as_str() {
            let item = &scripts[key];
            if item["enabled"] != true || item["phase"] != "manual" {
                ui.colored_label(p.red, "Этот скрипт недоступен для ручного запуска.");
            } else {
                let allowed = item["allowedOrigins"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                ui.add(Label::new(RichText::new(&allowed).color(p.muted)).truncate())
                    .on_hover_text(allowed);
            }
        }
        controls::caption(ui, "Аргументы JSON · необязательно");
        ui.add(controls::Field::new(
            TextEdit::multiline(&mut self.args)
                .code_editor()
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(p, r#"{"title":"Пример"}"#)),
        ));
    }

    fn template_field(&mut self, ui: &mut Ui, p: Palette, key: &str, label: &str, hint: &str) {
        let mut enabled = self.fields["template"] == true;
        ui.horizontal_wrapped(|ui| {
            controls::caption(ui, label);
            if controls::check(ui, &mut enabled, "Подставлять переменные")
                .on_hover_text("Напишите {{city}} в тексте. При запуске Hutr запросит значение один раз для всех шагов.")
                .changed()
            {
                if enabled {
                    self.fields["template"] = json!(true);
                } else if let Some(fields) = self.fields.as_object_mut() {
                    fields.remove("template");
                }
            }
        });
        let mut text = self.fields[key].as_str().unwrap_or_default().to_owned();
        ui.add(controls::Field::new(
            TextEdit::singleline(&mut text)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(
                    p,
                    if enabled {
                        "Например, {{city}}"
                    } else {
                        hint
                    },
                )),
        ));
        self.fields[key] = json!(text);
    }

    fn check(&mut self, ui: &mut Ui, p: Palette) {
        let mut condition = serde_json::from_value(self.fields["condition"].clone())
            .unwrap_or(CheckCondition::Visible);
        ui.columns(2, |cols| {
            entry(
                &mut cols[0],
                "CSS, testid=значение или role=button:Сохранить",
                &mut self.fields["selector"],
            );
            let ui = &mut cols[1];
            controls::caption(ui, "Условие");
            controls::select("check-condition")
                .width(ui.available_width())
                .height(345.)
                .selected_text(condition.label())
                .show_ui(ui, |ui| {
                    for option in CheckCondition::ALL {
                        controls::option(ui, &mut condition, option, option.label());
                    }
                });
        });
        self.fields["condition"] = json!(condition);
        if condition.needs_text() {
            self.template_field(ui, p, "expected", "Ожидаемый текст", "Например, Готово");
        } else if let Some(fields) = self.fields.as_object_mut() {
            fields.remove("expected");
            fields.remove("template");
        }
        let help = match condition {
            CheckCondition::Hidden => "Элемент должен остаться на странице и стать невидимым.",
            CheckCondition::Missing => {
                "На странице не должно остаться элементов с этим селектором."
            }
            CheckCondition::TextContains | CheckCondition::TextEquals => {
                "Регистр важен. Пробелы и переносы строк считаются одним пробелом."
            }
            CheckCondition::Checked | CheckCondition::Unchecked => {
                "Подходит для флажков и переключателей формы."
            }
            _ => "Если условие не выполнится за отведённое время, сценарий остановится.",
        };
        ui.colored_label(p.muted, help);
    }

    fn show(&mut self, ui: &mut Ui, p: Palette, config: &Value) {
        let old = self.fields["action"].clone();
        ui.horizontal_top(|ui| {
            let width = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width(width - 162. - ui.spacing().item_spacing.x);
                choice(ui, "Действие", &mut self.fields["action"], ACTIONS);
            });
            ui.vertical(|ui| {
                ui.set_width(162.);
                controls::caption(ui, "Тайм-аут, мс");
                let hint = if matches!(self.fields["action"].as_str(), Some("wait" | "check")) {
                    "10 000"
                } else {
                    "По умолчанию"
                };
                ui.add(controls::Field::new(
                    TextEdit::singleline(&mut self.timeout)
                        .desired_width(f32::INFINITY)
                        .hint_text(theme::hint(p, hint)),
                ))
                .on_hover_text("От 100 до 60 000 мс. Оставьте пустым для стандартного ожидания.");
            });
        });
        if old != self.fields["action"] {
            let selector = self.fields["selector"].take();
            self.fields = json!({"action":self.fields["action"]});
            if selector.is_string()
                && matches!(
                    self.fields["action"].as_str(),
                    Some("check" | "wait" | "click" | "fill" | "read")
                )
            {
                self.fields["selector"] = selector;
            }
            self.args.clear();
        }
        match self.fields["action"].as_str() {
            Some("open") => {
                if self.fields["url"].is_null() {
                    self.fields["url"] = json!("");
                }
                entry(ui, "URL", &mut self.fields["url"]);
            }
            Some("screenshot") => {}
            Some("script") => self.script(ui, p, config),
            Some("check") => self.check(ui, p),
            _ => {
                if self.fields["selector"].is_null() {
                    self.fields["selector"] = json!("");
                }
                entry(
                    ui,
                    "CSS, testid=значение или role=button:Сохранить",
                    &mut self.fields["selector"],
                );
                if self.fields["action"] == "fill" {
                    self.template_field(ui, p, "value", "Текст", "Введите текст");
                }
            }
        }
    }
}

impl Record {
    pub(super) fn step_values(&self) -> Result<Value> {
        ensure!(
            (1..=100).contains(&self.steps.len()),
            "Добавьте от 1 до 100 шагов"
        );
        let steps = self
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                step.value()
                    .map_err(|e| anyhow::anyhow!("Шаг {}. {e}", i + 1))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Value::Array(steps))
    }

    pub(super) fn steps(&mut self, ui: &mut Ui, p: Palette, config: &Value) {
        let size = self.steps.len();
        let mut change = None;
        let mut duplicate = None;
        for (i, step) in self.steps.iter_mut().enumerate() {
            ui.push_id(step.key, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.muted, format!("Шаг {}", i + 1));
                    if i > 0 && ui.neon_button("Выше").clicked() {
                        change = Some((i, i - 1));
                    }
                    if i + 1 < size && ui.neon_button("Ниже").clicked() {
                        change = Some((i, i + 1));
                    }
                    if size < 100 && ui.neon_button("Дублировать").clicked() {
                        duplicate = Some(i);
                    }
                    if ui.neon_button("Убрать").clicked() {
                        change = Some((i, i));
                    }
                });
                step.show(ui, p, config);
            });
        }
        if let Some(i) = duplicate {
            let mut copy = self.steps[i].clone();
            copy.key = Uuid::new_v4();
            self.steps.insert(i + 1, copy);
        } else if let Some((a, b)) = change {
            if a == b {
                self.steps.remove(a);
            } else {
                self.steps.swap(a, b);
            }
        }
        if self.steps.len() < 100 {
            if controls::add_button(ui, "Добавить шаг", p.accent, 0.).clicked() {
                self.steps
                    .push(Draft::from_step(&json!({"action":"open","url":""})));
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        } else {
            ui.colored_label(p.muted, "В сценарии уже 100 шагов");
        }
    }

    pub(super) fn run_inputs(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        state: &Value,
        intent: &mut Option<Rpc>,
    ) {
        ui.label(name(&self.data));
        if let Some(error) = self.data["inputError"].as_str() {
            ui.colored_label(p.red, error);
            return;
        }
        let profiles = &state["config"]["profiles"];
        let mut active = entries(profiles);
        active.retain(|(id, _)| state["sessions"][id.to_string()].is_object());
        controls::caption(ui, "Открытый профиль");
        if active.is_empty() {
            ui.colored_label(p.muted, "Сначала откройте профиль");
            return;
        }
        let previous = self.data["profile"].clone();
        let current = previous
            .as_str()
            .and_then(|key| profiles.get(key))
            .map(name)
            .unwrap_or("Выберите профиль");
        controls::select("profile")
            .width(ui.available_width())
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (id, item) in &active {
                    controls::option(ui, &mut self.data["profile"], json!(id), name(item));
                }
            });
        let Some((id, _)) = active
            .iter()
            .find(|(id, _)| self.data["profile"] == json!(id))
        else {
            return;
        };
        let mut refresh = previous != self.data["profile"];
        ui.horizontal(|ui| {
            controls::caption(ui, "Вкладка для запуска");
            if icons::button(ui, p, icons::Icon::Refresh).clicked() {
                refresh = true;
            }
        });
        if refresh {
            self.data["tab"] = Value::Null;
            self.response = None;
            *intent = Some(Rpc::ScenarioTabs { id: *id });
        }
        let Some(tabs) = self
            .response
            .as_ref()
            .and_then(|r| r["tabChoices"].as_array())
        else {
            return;
        };
        if tabs.is_empty() {
            ui.colored_label(p.muted, "Нет доступных вкладок. Обновите список.");
            return;
        }
        let label = |item: &Value| {
            let title = item["title"]
                .as_str()
                .filter(|v| !v.is_empty())
                .unwrap_or("Без названия");
            let id = item["id"].as_str().unwrap_or_default();
            format!("{} · {title}", id.chars().take(6).collect::<String>())
        };
        let tab = &mut self.data["tab"];
        let current = tabs
            .iter()
            .find(|t| t["id"] == *tab)
            .map(label)
            .unwrap_or_else(|| "Выберите вкладку".into());
        controls::select("tab")
            .width(ui.available_width())
            .selected_text(current)
            .show_ui(ui, |ui| {
                for item in tabs {
                    controls::option(ui, tab, item["id"].clone(), label(item));
                }
            });
        scenario_values::show(ui, p, &mut self.run_values);
    }

    pub(crate) fn tabs_loaded(&mut self, output: Value) {
        if self.kind == Kind::Run && output["profile"] == self.data["profile"] {
            if let Some([item]) = output["tabChoices"].as_array().map(Vec::as_slice) {
                self.data["tab"] = item["id"].clone();
            }
            self.response = Some(output);
        }
    }
}
