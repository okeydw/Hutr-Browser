use super::*;
use hutr_launcher::manager::startup_template::{encode, preview, MAX_BYTES};
use hutr_core::model::{Profile, ProfileSettings};
use anyhow::Context as _;
use std::io::{Read, Write};

#[derive(Default)]
pub(super) struct Panel {
    export: bool,
    include_urls: bool,
    text: String,
    path: String,
    status: Option<Result<String>>,
}

fn file_path(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
        "Укажите полный путь к файлу .json"
    );
    Ok(())
}

fn read(path: &Path) -> Result<String> {
    file_path(path)?;
    ensure!(path.is_file(), "Выберите файл JSON");
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Размер шаблона превышает 128 КиБ");
    let text = String::from_utf8(bytes).context("Нужен файл UTF-8")?;
    preview(&text)?;
    Ok(text)
}

fn write(path: &Path, text: &str) -> Result<()> {
    file_path(path)?;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("Укажите папку")?)?;
    file.write_all(text.as_bytes())?;
    file.flush()?;
    file.persist_noclobber(path)
        .map_err(|e| e.error)
        .context("Не удалось создать файл. Укажите новое имя в доступной папке")?;
    Ok(())
}

impl Panel {
    fn file(&mut self, ui: &mut Ui, p: Palette, output: Option<&str>) {
        let label = if self.export {
            "В файл…"
        } else {
            "Открыть файл…"
        };
        #[cfg(not(windows))]
        ui.add(controls::Field::new(
            TextEdit::singleline(&mut self.path)
                .desired_width(230.)
                .hint_text(theme::hint(p, "Полный путь к файлу .json")),
        ));
        if !ui.neon_button(label).clicked() {
            return;
        }
        #[cfg(windows)]
        {
            let _ = p;
            let Some(path) =
                background::file_dialog("Шаблон Hutr\0*.json", self.export.then_some("json"))
            else {
                return;
            };
            self.path = path.to_string_lossy().into_owned();
        }
        let path = Path::new(self.path.trim().trim_matches('"'));
        self.status = Some(if let Some(text) = output {
            write(path, text).map(|_| "Файл создан".into())
        } else {
            read(path).map(|text| {
                self.text = text;
                "Проверьте настройки перед переносом".into()
            })
        });
    }
}

impl Editor {
    fn export_settings(&self, config: &Value) -> Result<String> {
        let id = self.id.context("Сначала сохраните запись")?.to_string();
        let settings = if self.preset {
            serde_json::from_value(config["presets"][&id].clone()).context("Пресет не найден")?
        } else {
            let profile: Profile = serde_json::from_value(config["profiles"][&id].clone())
                .context("Профиль не найден")?;
            let preset = profile
                .preset_id
                .map(|key| serde_json::from_value(config["presets"][key.to_string()].clone()))
                .transpose()?;
            ProfileSettings::resolve(&profile, preset.as_ref())
        };
        encode(&settings, self.transfer.include_urls)
    }

    fn apply_template(&mut self, settings: ProfileSettings) -> Result<()> {
        ensure!(
            !self.isolated || self.internet || settings.start_urls.as_ref().is_none_or(Vec::is_empty),
            "Для стартовых адресов включите интернет в профиле"
        );
        if let Some([w, h]) = settings.window_size {
            self.system_window = false;
            self.dimensions = format!("{w} × {h}");
        } else if settings.system_window_size {
            self.system_window = !self.preset;
            self.dimensions.clear();
        }
        if let Some(urls) = settings.start_urls {
            self.no_pages = !self.preset && urls.is_empty();
            self.pages = urls.join("\n");
            self.failed_page = None;
        }
        if let Some(provider) = settings.search_engine {
            let engine = json!(provider);
            self.search = engine["provider"].as_str().unwrap_or_default().into();
            self.custom_name = engine["name"].as_str().unwrap_or_default().into();
            self.template = engine["url"].as_str().unwrap_or_default().into();
        }
        self.tab = 0;
        self.transfer = Panel::default();
        Ok(())
    }

    pub(super) fn transfer_panel(&mut self, ui: &mut Ui, p: Palette, config: &Value, saved: bool) {
        heading(ui, "Настройки запуска", 19.);
        let old = self.transfer.export;
        ui.horizontal_wrapped(|ui| {
            controls::segment(ui, &mut self.transfer.export, false, "Импорт");
            controls::segment(ui, &mut self.transfer.export, true, "Экспорт");
        });
        if self.transfer.export != old {
            self.transfer.status = None;
        }
        ui.colored_label(p.muted,"Шаблон JSON переносит размер окна, поисковик и стартовые страницы. Данные сайтов, подключения, скрипты и ID остаются в исходном профиле.");
        if self.transfer.export {
            if self.id.is_none() || !saved {
                ui.label("Для экспорта сначала сохраните изменения на вкладке «Основное».");
                return;
            }
            if controls::check(
                ui,
                &mut self.transfer.include_urls,
                "Добавить стартовые адреса и свой поисковик",
            )
            .changed()
            {
                self.transfer.status = None;
            }
            if self.transfer.include_urls {
                ui.colored_label(
                    p.accent,
                    "Проверьте адреса перед передачей файла. Они могут содержать личные данные.",
                );
            }
            match self.export_settings(config) {
                Ok(text) => {
                    ui.horizontal_wrapped(|ui| {
                        self.transfer.file(ui, p, Some(&text));
                        if ui.neon_button("Копировать JSON").clicked() {
                            ui.ctx().copy_text(text.clone());
                            self.transfer.status = Some(Ok("Скопировано".into()));
                        }
                    });
                    p.card().inner_margin(12).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(Label::new(RichText::new(text).monospace()).wrap());
                    });
                }
                Err(e) => {
                    ui.colored_label(p.red, e.to_string());
                }
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                self.transfer.file(ui, p, None);
                if ui.neon_button("Очистить").clicked() {
                    self.transfer = Panel::default();
                }
            });
            let edited = ui
                .add(controls::Field::new(
                    TextEdit::multiline(&mut self.transfer.text)
                        .char_limit(MAX_BYTES)
                        .desired_rows(7)
                        .desired_width(f32::INFINITY)
                        .font(TextStyle::Monospace)
                        .hint_text(theme::hint(p, "Вставьте JSON или откройте файл шаблона")),
                ))
                .changed();
            if edited {
                self.transfer.status = None;
            }
            if !self.transfer.text.trim().is_empty() {
                match preview(&self.transfer.text) {
                    Ok(settings) => {
                        ui.label("Изменятся только поля из шаблона. Проверьте адреса и поисковик перед сохранением.");
                        if action(ui, "Перенести в форму", p).clicked() {
                            if let Err(e) = self.apply_template(settings) {
                                self.transfer.status = Some(Err(e));
                            }
                        }
                    }
                    Err(e) => {
                        ui.colored_label(p.red, e.to_string());
                    }
                }
            }
        }
        match &self.transfer.status {
            Some(Ok(s)) => {
                ui.colored_label(p.green, s);
            }
            Some(Err(e)) => {
                ui.colored_label(p.red, e.to_string());
            }
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/launcher_transfer.rs"]
mod tests;
