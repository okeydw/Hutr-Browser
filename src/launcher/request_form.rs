use super::*;

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    method: String,
    url: String,
    #[serde(default)]
    headers: Vec<[String; 2]>,
    body: Option<String>,
}

fn header_lines(headers: &[[String; 2]]) -> String {
    headers
        .iter()
        .map(|[k, v]| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Record {
    pub(crate) fn is_request(&self) -> bool {
        self.kind == Kind::Request && !self.deleting
    }

    fn document(&self) -> Result<Document> {
        let mut doc = if let Some(text) = &self.request_json {
            serde_json::from_str::<Document>(text).map_err(|e| {
                anyhow::anyhow!(
                    "Проверьте структуру JSON. Строка {}, столбец {}",
                    e.line(),
                    e.column()
                )
            })?
        } else {
            let r = &self.data["request"];
            Document {
                method: r["method"].as_str().unwrap_or_default().into(),
                url: r["url"].as_str().unwrap_or_default().into(),
                headers: pairs(&self.text, ':')?,
                body: Some(self.secondary.clone()),
            }
        };
        ensure!(
            matches!(
                doc.method.as_str(),
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
            ),
            "Проверьте метод запроса"
        );
        ensure!(
            !doc.url.chars().any(char::is_control),
            "Укажите URL одной строкой"
        );
        ensure!(doc.headers.len() <= 64, "До 64 заголовков");
        for [key, value] in &mut doc.headers {
            ensure!(
                !key.trim().is_empty()
                    && !key.contains([':', '\r', '\n'])
                    && !value.contains(['\r', '\n']),
                "Один заголовок на строку"
            );
            *key = key.trim().into();
            *value = value.trim().into();
        }
        doc.body = doc.body.filter(|v| !v.is_empty());
        Ok(doc)
    }

    pub(super) fn request_value(&self) -> Result<Value> {
        let mut value = serde_json::to_value(self.document()?)?;
        value["profileId"] = self.data["request"]["profileId"].clone();
        Ok(value)
    }

    fn toggle_mode(&mut self) -> Result<()> {
        let doc = self.document()?;
        if self.request_json.is_some() {
            self.data["request"]["method"] = json!(doc.method);
            self.data["request"]["url"] = json!(doc.url);
            self.text = header_lines(&doc.headers);
            self.secondary = doc.body.unwrap_or_default();
            self.request_json = None;
        } else {
            self.request_json = Some(serde_json::to_string_pretty(&doc)?);
        }
        Ok(())
    }

    pub(super) fn request_fields(&mut self, ui: &mut Ui, p: Palette) {
        if ui.available_width() >= 840. {
            ui.columns(2, |cols| {
                self.compose(&mut cols[0], p);
                self.answer(&mut cols[1], p);
            });
        } else {
            self.compose(ui, p);
            ui.separator();
            self.answer(ui, p);
        }
    }

    fn compose(&mut self, ui: &mut Ui, p: Palette) {
        let mut json_mode = self.request_json.is_some();
        ui.horizontal(|ui| {
            controls::segment(ui, &mut json_mode, false, "Поля");
            controls::segment(ui, &mut json_mode, true, "JSON");
        });
        if json_mode != self.request_json.is_some() {
            self.request_error = self.toggle_mode().err().map(|e| e.to_string());
        }
        if let Some(message) = &self.request_error {
            ui.colored_label(p.red, message);
        }
        let rows = ((ui.ctx().screen_rect().height() - 610.) / 19.).clamp(4., 18.) as usize;
        if let Some(text) = &mut self.request_json {
            lines(ui, "Описание запроса", text, rows + 10);
        } else {
            let request = &mut self.data["request"];
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(132., 60.), Layout::top_down(Align::Min), |ui| {
                    choice(
                        ui,
                        "Метод",
                        &mut request["method"],
                        &[
                            ("GET", "GET"),
                            ("POST", "POST"),
                            ("PUT", "PUT"),
                            ("PATCH", "PATCH"),
                            ("DELETE", "DELETE"),
                            ("HEAD", "HEAD"),
                            ("OPTIONS", "OPTIONS"),
                        ],
                    );
                });
                ui.vertical(|ui| entry(ui, "URL и параметры", &mut request["url"]));
            });
            lines(ui, "Заголовки, по одному на строку", &mut self.text, 3);
            lines(ui, "Тело запроса", &mut self.secondary, rows);
        }
    }

    fn answer(&self, ui: &mut Ui, p: Palette) {
        let Some(result) = &self.response else {
            controls::caption(ui, "Ответ");
            ui.colored_label(
                p.muted,
                "После отправки здесь появятся статус, заголовки и тело ответа.",
            );
            return;
        };
        let status = result["status"].as_u64().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.colored_label(
                if status >= 400 { p.red } else { p.green },
                format!("HTTP {status}"),
            );
            ui.colored_label(p.muted, format!("{} мс", result["durationMs"]));
        });
        if result["truncated"] == true {
            ui.colored_label(p.red, "Показан первый 1 МиБ ответа.");
        }
        if result["validUtf8"] == false {
            ui.colored_label(p.muted, "Некоторые байты не читаются как UTF-8.");
        }
        let headers = result["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                format!(
                    "{}: {}",
                    v[0].as_str().unwrap_or(""),
                    v[1].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        for (label, mut value, rows) in [
            ("Заголовки ответа", headers.as_str(), 4),
            (
                "Тело ответа",
                result["body"].as_str().unwrap_or_default(),
                8,
            ),
        ] {
            controls::caption(ui, label);
            ScrollArea::vertical()
                .id_salt(label)
                .max_height(rows as f32 * 25.)
                .show(ui, |ui| {
                    ui.add(controls::Field::new(
                        TextEdit::multiline(&mut value)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(rows),
                    ));
                });
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/request_form.rs"]
mod tests;
