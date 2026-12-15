use super::*;
use hutr_browser::sdk::{ProfileCopy, ProfileRuntime};

pub(super) struct Draft {
    id: Uuid,
    options: ProfileCopy,
    focus: bool,
}

fn suggested_name(id: Uuid, config: &Value) -> String {
    let source = &config["profiles"][id.to_string()];
    let base = format!("{} · копия", views::name(source).trim());
    let taken = ["profiles", "archivedProfiles"]
        .into_iter()
        .filter_map(|field| config[field].as_object())
        .flat_map(|map| map.values())
        .map(|entry| views::name(entry).trim().to_lowercase())
        .collect::<std::collections::HashSet<_>>();
    if !taken.contains(&base.to_lowercase()) {
        return base;
    }
    let mut index = 2;
    loop {
        let name = format!("{base} {index}");
        if !taken.contains(&name.to_lowercase()) {
            return name;
        }
        index += 1;
    }
}

impl Draft {
    pub fn new(id: Uuid, config: &Value, isolated: bool) -> Self {
        let runtime = if isolated {
            ProfileRuntime::Isolated
        } else {
            ProfileRuntime::Local
        };
        let mut options = ProfileCopy::new(suggested_name(id, config), runtime);
        options.window_size = true;
        options.search_engine = true;
        Self {
            id,
            options,
            focus: true,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        config: &Value,
        intent: &mut Option<Rpc>,
        error: &mut Option<String>,
    ) -> bool {
        let item = &config["profiles"][self.id.to_string()];
        let mut back = false;
        ui.horizontal(|ui| {
            heading(ui, "Копия профиля", 22.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                back = icons::button(ui, p, icons::Icon::Close).clicked();
            });
        });
        if item.is_null() {
            ui.colored_label(p.red, "Исходный профиль удалён или в архиве");
            return back || ui.neon_button("Назад").clicked();
        }
        let preset = item["presetId"]
            .as_str()
            .map(|key| &config["presets"][key])
            .unwrap_or(&Value::Null);
        let setting = |key: &str| {
            let field = &item["settings"][key];
            if field.is_null() && !(key == "windowSize" && item["settings"]["systemWindowSize"] == true) {
                &preset[key]
            } else {
                field
            }
        };
        let dimensions = setting("windowSize")
            .as_array()
            .map(|a| format!("{} × {}", a[0], a[1]))
            .unwrap_or_else(|| "Системный".into());
        let provider = editor::provider_name(setting("searchEngine"));
        let pages = setting("startUrls").as_array().map_or(0, Vec::len);
        let organization = &item["organization"];
        let labels = organization["folder"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            || organization["tags"]
                .as_array()
                .is_some_and(|a| !a.is_empty());
        ui.add(
            Label::new(
                RichText::new(format!("Исходный профиль · {}", views::name(item))).color(p.muted),
            )
            .truncate(),
        );
        ui.separator();
        let options = &mut self.options;
        let height = (ui.ctx().screen_rect().height() - if error.is_some() { 265. } else { 222. })
            .clamp(210., 375.);
        ScrollArea::vertical().id_salt("copy-settings").max_height(height).auto_shrink([false,true]).show(ui,|ui|{
            ui.add_space(3.);
            ui.columns(2, |cols| {
                controls::caption(&mut cols[0],"Название копии");
                let field = cols[0].add(controls::Field::new(TextEdit::singleline(&mut options.name)
                    .desired_width(f32::INFINITY).hint_text(theme::hint(p,"Новое название"))));
                if self.focus {field.request_focus(); self.focus=false;}
                controls::caption(&mut cols[1],"Среда запуска");
                cols[1].horizontal(|ui|{
                    controls::segment(ui,&mut options.runtime,ProfileRuntime::Local,"Локально");
                    controls::segment(ui,&mut options.runtime,ProfileRuntime::Isolated,"Изолированно");
                });
            });
            let local = options.runtime == ProfileRuntime::Local;
            if !local {
                options.start_urls = false;
                options.site_rules = false;
            }
            ui.add_space(2.);
            controls::caption(ui,"Перенести настройки");
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y=4.;
                ui.columns(2, |cols| {
                    controls::check(&mut cols[0],&mut options.window_size,format!("Размер окна · {dimensions}"));
                    controls::check(&mut cols[0],&mut options.search_engine,format!("Поисковик · {provider}"));
                    cols[0].add_enabled_ui(labels,|ui| { controls::check(ui,&mut options.folder_and_tags,"Папка и метки"); });
                    cols[1].add_enabled_ui(local && pages > 0,|ui| {
                        controls::check(ui,&mut options.start_urls,format!("Стартовые страницы · {pages}"));
                    });
                    cols[1].add_enabled_ui(local,|ui| {
                        controls::check(ui,&mut options.site_rules,"Приватность и блокировка ресурсов");
                    });
                });
            });
            let message = if local {
                "Прямое подключение. После создания можно выбрать подключение в настройках копии."
            } else {
                "В изолированной среде нет окна и внешней сети. Стартовые страницы и правила сайтов недоступны."
            };
            p.card().fill(p.soft).inner_margin(12).show(ui,|ui|{
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 5.;
                ui.colored_label(p.accent,message);
                ui.label("У копии свой ID и чистый каталог Chromium. Переносятся только отмеченные настройки без привязки к пресету. Куки, пароли, заметки и скрипты остаются в оригинале.");
            });
            ui.add_space(4.);
        });
        if let Some(message) = error {
            ui.colored_label(p.red, message.as_str());
        }
        ui.separator();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action(ui, "Создать копию", p).clicked() || save_shortcut(ui) {
                *intent = Some(Rpc::CopyProfile {
                    id: self.id,
                    options: options.clone(),
                });
            }
            if ui.neon_button("Назад").clicked() {
                back = true;
            }
        });
        back
    }
}
