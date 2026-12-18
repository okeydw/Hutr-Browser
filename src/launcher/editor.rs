use super::*;
use anyhow::ensure;
use serde_json::json;
mod transfer;

#[cfg(test)]
#[path = "../../tests/unit/launcher.rs"]
mod tests;

pub(super) use crate::model::{visible_presets, STANDARD};

pub(super) fn overrides(settings: &Value) -> bool {
    !settings["emulation"].is_null()
        || !settings["blockedResources"].is_null()
        || !settings["privacy"].is_null()
        || settings["scriptIds"]
            .as_array()
            .is_some_and(|ids| !ids.is_empty())
}

pub(super) const PROVIDERS: [(&str, &str); 8] = [
    ("", "Из пресета / по умолчанию"),
    ("duckduckgo", "DuckDuckGo"),
    ("yandex", "Яндекс"),
    ("google", "Google"),
    ("brave", "Brave Search"),
    ("bing", "Bing"),
    ("chromium", "Chromium"),
    ("custom", "Свой поисковик"),
];

pub(super) fn provider_name(engine: &Value) -> &str {
    engine["name"]
        .as_str()
        .or_else(|| {
            PROVIDERS
                .iter()
                .find(|p| engine["provider"] == p.0)
                .map(|p| p.1)
        })
        .unwrap_or("DuckDuckGo")
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum ContainerDisplay {
    Chromium,
    Viewer,
    Background,
}

impl ContainerDisplay {
    fn read(value: &Value) -> Self {
        if value["isolatedChromium"] == true {
            Self::Chromium
        } else if value["isolatedWindow"] == true {
            Self::Viewer
        } else {
            Self::Background
        }
    }
}

pub(super) struct Editor {
    pub id: Option<Uuid>,
    preset: bool,
    original: Value,
    name: String,
    parent: Option<Uuid>,
    isolated: bool,
    display: ContainerDisplay,
    internet: bool,
    gpu: bool,
    nested: bool,
    virtual_media: bool,
    search: String,
    custom_name: String,
    template: String,
    pages: String,
    dimensions: String,
    system_window: bool,
    no_pages: bool,
    failed_page: Option<usize>,
    deleting: bool,
    reset_overrides: bool,
    focus: bool,
    tab: usize,
    custom: Value,
    catalog: Option<categories::Picker>,
    details: library::Draft,
    copied: Option<f64>,
    copy: Option<profile_copy::Draft>,
    transfer: transfer::Panel,
}

impl Editor {
    pub fn new(preset: bool, id: Option<Uuid>, value: &Value, parent: Option<Uuid>) -> Self {
        let options = if preset { value } else { &value["settings"] };
        let search = &options["searchEngine"];
        Self {
            id,
            preset,
            original: value.clone(),
            name: value["name"].as_str().unwrap_or_default().into(),
            parent: parent.or_else(|| value["presetId"].as_str()?.parse().ok()),
            isolated: options["runtime"] == "isolated",
            display: ContainerDisplay::read(options),
            internet: options["isolatedInternet"] == true,
            gpu: options["isolatedGpu"] == true,
            nested: options["isolatedNested"] == true,
            virtual_media: options["virtualMedia"] == true,
            search: search["provider"]
                .as_str()
                .unwrap_or(if preset { "duckduckgo" } else { "" })
                .into(),
            custom_name: search["name"].as_str().unwrap_or_default().into(),
            template: search["url"].as_str().unwrap_or_default().into(),
            system_window: !preset && options["systemWindowSize"] == true,
            no_pages: !preset && options["startUrls"].as_array().is_some_and(Vec::is_empty),
            failed_page: None,
            pages: options["startUrls"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
            dimensions: options["windowSize"]
                .as_array()
                .map(|size| {
                    size.iter()
                        .map(Value::to_string)
                        .collect::<Vec<_>>()
                        .join(" × ")
                })
                .unwrap_or_default(),
            deleting: false,
            reset_overrides: false,
            focus: true,
            tab: 0,
            custom: json!({"blockedResources":options["blockedResources"],"privacy":options["privacy"],"emulation":options["emulation"],"scriptIds":options["scriptIds"],"proxy":options["proxy"]}),
            catalog: None,
            copied: None,
            copy: None,
            transfer: transfer::Panel::default(),
            details: library::Draft::from_profile(value),
        }
    }

    pub(super) fn for_failed_page(id: Uuid, profile: &Value, page: usize) -> Self {
        let mut editor = Self::new(false, Some(id), profile, None);
        editor.failed_page = Some(page);
        editor
    }

    pub fn revision(&self) -> u64 {
        super::revision(&(
            &self.name,
            self.parent,
            (self.isolated, self.display, self.internet, self.gpu, self.nested, self.virtual_media),
            &self.search,
            &self.custom_name,
            &self.template,
            &self.pages,
            (&self.dimensions, self.system_window, self.no_pages),
            self.reset_overrides,
            &self.custom,
            &self.details,
        ))
    }

    fn entity(&self) -> String {
        if self.preset { "preset" } else { "profile" }.into()
    }

    fn save(&self) -> Result<Rpc> {
        ensure!(!self.name.trim().is_empty(), "Укажите название");
        let mut value = self.original.clone();
        value["name"] = json!(self.name.trim());
        if !self.preset {
            value["presetId"] = json!(self.parent);
            if self.details != library::Draft::from_profile(&self.original) {
                value["organization"] = json!(self.details.details()?);
            } else if let Some(fields) = value.as_object_mut() {
                fields.remove("organization");
            }
        }
        let options = if self.preset {
            &mut value
        } else {
            &mut value["settings"]
        };
        options["runtime"] = json!(if self.isolated { "isolated" } else { "local" });
        if !self.preset && self.virtual_media {
            options["virtualMedia"] = json!(true);
        } else if let Some(fields) = options.as_object_mut() {
            fields.remove("virtualMedia");
        }
        let native = self.display == ContainerDisplay::Chromium;
        for (field, enabled) in [
            ("isolatedWindow", self.display != ContainerDisplay::Background),
            ("isolatedChromium", native),
            ("isolatedInternet", self.internet),
            ("isolatedGpu", native && self.gpu),
            ("isolatedNested", native && self.nested),
        ] {
            if self.isolated && enabled {
                options[field] = json!(true);
            } else if let Some(fields) = options.as_object_mut() {
                fields.remove(field);
            }
        }
        for key in [
            "privacy",
            "emulation",
            "scriptIds",
            "proxy",
            "blockedResources",
        ] {
            if options[key] != self.custom[key] {
                options[key] = self.custom[key].clone();
            }
        }
        if !options["privacy"].is_null() {
            options::normalize(&mut options["privacy"]);
        }
        if self.reset_overrides && self.parent.is_none() && !self.preset {
            for key in ["emulation", "privacy", "scriptIds", "blockedResources"] {
                options[key] = Value::Null;
            }
        }
        options["searchEngine"] = match self.search.as_str() {
            "" => Value::Null,
            "custom" => {
                json!({"provider":"custom","name":self.custom_name.trim(),"url":self.template.trim()})
            }
            key => json!({"provider":key}),
        };
        let pages: Vec<_> = self
            .pages
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        options["startUrls"] = if self.no_pages || (self.preset && pages.is_empty() && options["startUrls"].as_array().is_some_and(Vec::is_empty)) {
            json!([])
        } else if pages.is_empty() {
            Value::Null
        } else {
            json!(pages)
        };
        if self.system_window {
            options["systemWindowSize"] = json!(true);
        } else if let Some(fields) = options.as_object_mut() {
            fields.remove("systemWindowSize");
        }
        options["windowSize"] = if self.system_window || self.dimensions.trim().is_empty() {
            Value::Null
        } else {
            json!(startup::parse_window(&self.dimensions)?)
        };
        if let Some(emulation) = options.get_mut("emulation").filter(|value| value.is_object()) {
            options::normalize_emulation(emulation)?;
        }
        serde_json::from_value::<crate::model::ProfileSettings>(options.clone())?.validate()?;
        Ok(Rpc::Save {
            entity: self.entity(),
            id: self.id,
            value,
        })
    }

    pub fn back_from_copy(&mut self) -> bool {
        self.catalog.take().is_some() || self.copy.take().is_some()
    }

    pub fn open_copy(&mut self, config: &Value, isolated: bool) {
        if let Some(id) = self.id.filter(|_| !self.preset) {
            self.copy = Some(profile_copy::Draft::new(id, config, isolated));
        }
    }

    fn inputs(&mut self, ui: &mut Ui, p: Palette, state: &Value, saved: bool) {
        let config = &state["config"];
        let preset = |id: Option<Uuid>| {
            id.map(|id| &config["presets"][id.to_string()])
                .unwrap_or(&Value::Null)
        };
        if self.tab == 4 && !self.preset {
            self.details.show(ui, p, config);
            return;
        }
        if self.tab == 5 {
            self.transfer_panel(ui, p, config, saved);
            return;
        }
        if self.tab != 0 {
            if self.reset_overrides {
                ui.colored_label(
                    p.muted,
                    "На вкладке «Основное» выбран сброс настроек при сохранении.",
                );
                if ui.neon_link("Отменить сброс").clicked() {
                    self.reset_overrides = false;
                }
                return;
            }
            if self.tab == 1 {
                let base = preset(self.parent);
                ui.horizontal_top(|ui| {
                    let width = (ui.available_width() - if self.preset { 168. } else { 360. }).max(175.);
                    ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
                        startup::window(ui, p, &mut self.dimensions, self.system_window, base);
                    });
                    ui.vertical(|ui| {
                        ui.add_space(24.);
                        visual_choices::window_sizes(ui, p, &mut self.dimensions, &mut self.system_window);
                    });
                    if !self.preset {
                        ui.vertical(|ui| {
                            ui.add_space(24.);
                            controls::check(ui, &mut self.system_window, "Системный размер")
                                .on_hover_text("При сохранении ручной размер окна будет сброшен.");
                        });
                    }
                });
                ui.separator();
            }
            if self.tab == 2 {
                if !self.preset {
                    controls::check(ui, &mut self.virtual_media, "Виртуальная камера и микрофон");
                    ui.colored_label(p.muted, "Для смены файлов на лету выберите изолированный режим без стартовых файлов. После перезапуска откройте Hutr → Источники. В локальном Chromium доступны тестовые устройства. Сайт запросит разрешение.");
                    ui.separator();
                }
                options::content(ui, p, &mut self.custom, preset(self.parent));
            }
            if self.tab == 1 {
                let base = &preset(self.parent)["privacy"];
                let local = &self.custom["privacy"];
                let source = if local.is_null() { base } else { local };
                ui.horizontal_wrapped(|ui| {
                    if action(ui, "Категории трекеров и ссылок", p).clicked() {
                        self.catalog = Some(categories::Picker::new(source));
                    }
                    ui.colored_label(p.muted, format!("Выбрано · {}", source["ruleCategories"].as_object().map_or(0, |v| v.len())));
                });
            }
            options::section(
                ui,
                p,
                self.tab,
                &mut self.custom,
                preset(self.parent),
                config,
            );
            return;
        }
        ui.columns(2, |cols| {
            controls::caption(&mut cols[0], "Название");
            let name = cols[0].add(controls::Field::new(
                TextEdit::singleline(&mut self.name)
                    .hint_text(theme::hint(p, "Например, Рабочая почта"))
                    .desired_width(f32::INFINITY),
            ));
            if self.focus && self.failed_page.is_none() {
                name.request_focus();
                self.focus = false;
            }
            if self.preset {
                controls::caption(&mut cols[1], "Подключение");
                options::choices(
                    &mut cols[1],
                    &mut self.custom["proxy"],
                    &Value::Null,
                    config,
                    true,
                );
            } else {
                controls::caption(&mut cols[1], "Пресет");
                let label = preset(self.parent)["name"].as_str().unwrap_or(STANDARD);
                controls::select("preset")
                    .width(cols[1].available_width())
                    .selected_text(label)
                    .show_ui(&mut cols[1], |ui| {
                        controls::option(ui, &mut self.parent, None, STANDARD);
                        for (id, value) in visible_presets(config) {
                            controls::option(
                                ui,
                                &mut self.parent,
                                Some(id),
                                super::views::name(value),
                            );
                        }
                    });
            }
        });
        let base = preset(self.parent);
        if !self.preset {
            if self.parent.is_some() {
                self.reset_overrides = false;
            }
            ui.columns(2, |cols| {
                controls::caption(&mut cols[0], "Среда запуска");
                cols[0].add_enabled_ui(self.id.is_none() || saved, |ui| {
                    let mut target = self.isolated;
                    controls::select("runtime")
                        .width(ui.available_width())
                        .selected_text(if self.isolated {
                            "Изолированно"
                        } else {
                            "Локально"
                        })
                        .show_ui(ui, |ui| {
                            controls::option(ui, &mut target, false, "Локально");
                            controls::option(ui, &mut target, true, "Изолированно");
                        });
                    if self.id.is_some() {
                        if self.isolated != target {
                            self.open_copy(config, target);
                        }
                    } else {
                        if self.isolated != target {
                            self.display = if target { ContainerDisplay::Chromium } else { ContainerDisplay::Background };
                            self.internet = false;
                            self.gpu = false;
                            self.nested = false;
                            self.isolated = target;
                        }
                    }
                }).response.on_disabled_hover_text("Сохраните изменения перед созданием копии");
                controls::caption(&mut cols[1], "Подключение");
                if self.isolated {
                    cols[1].horizontal_wrapped(|ui| {
                        controls::segment(ui, &mut self.internet, false, "Без сети");
                        controls::segment(ui, &mut self.internet, true, "Интернет")
                            .on_hover_text("Выберите прямой доступ, прокси, группу или VPN для этого профиля");
                    });
                    if !self.internet { return; }
                }
                options::choices(
                    &mut cols[1],
                    &mut self.custom["proxy"],
                    &base["proxy"],
                    config,
                    false,
                );
            });
            if self.isolated {
                let proxy = if self.custom["proxy"].is_null() { &base["proxy"] } else { &self.custom["proxy"] };
                if self.internet && !proxy.is_null() && proxy["mode"] != "direct" {
                    ui.colored_label(p.muted, "При обрыве соединения прямой выход в интернет заблокирован.");
                } else if self.internet {
                    ui.colored_label(p.muted, "Прямой доступ к сайтам · IPv4 · порты 80 и 443 · без прокси и VPN");
                }
                ui.horizontal_wrapped(|ui| {
                    controls::segment(ui, &mut self.display, ContainerDisplay::Chromium, "Окно Chromium")
                        .on_hover_text("Отдельное окно Wayland. При фокусе возможен обмен через системный буфер.");
                    controls::segment(ui, &mut self.display, ContainerDisplay::Viewer, "Просмотр Hutr")
                        .on_hover_text("Окно Hutr с изображением вкладки и управлением мышью и клавиатурой");
                    controls::segment(ui, &mut self.display, ContainerDisplay::Background, "В фоне");
                });
                let privacy = if self.custom["privacy"].is_null() { &base["privacy"] } else { &self.custom["privacy"] };
                let gpu_allowed = privacy["disableHardwareAcceleration"] != true;
                if self.display == ContainerDisplay::Chromium {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled_ui(gpu_allowed, |ui| {
                            controls::check(ui, &mut self.gpu, "Ускорение GPU")
                                .on_hover_text("Даёт контейнеру доступ к графическому устройству. Требуются драйверы Mesa.");
                        });
                        controls::check(ui, &mut self.nested, "Вложенное окно Weston")
                            .on_hover_text("Отдельный графический сеанс внутри окна. На X11 используется автоматически.");
                    });
                    if !gpu_allowed {
                        ui.colored_label(p.muted, "Аппаратное ускорение отключено в настройках приватности.");
                    }
                }
                if self.id.is_some_and(|id| {
                    let active = &state["sessions"][id.to_string()];
                    !active.is_null() && (ContainerDisplay::read(active) != self.display
                        || self.custom["proxy"] != self.original["settings"]["proxy"]
                        || self.parent != self.original["presetId"].as_str().and_then(|v| v.parse().ok())
                        || (active["isolatedInternet"] == true) != self.internet
                        || (self.display == ContainerDisplay::Chromium
                            && ((active["isolatedGpu"] == true) != (self.gpu && gpu_allowed) || (active["isolatedNested"] == true) != self.nested)))
                }) {
                    ui.colored_label(p.accent, "После сохранения перезапустите профиль для смены режима.");
                }
            }
        }
        ui.columns(2, |cols| {
            controls::caption(&mut cols[0], "Поисковик");
            let source = if self.parent.is_some() { "Из пресета" } else { "По умолчанию" };
            let inherit = format!("{source} · {}", provider_name(&base["searchEngine"]));
            let label = |key: &str| PROVIDERS.iter()
                .find(|(k,_)| !key.is_empty() && key == *k)
                .map(|p| p.1)
                .unwrap_or(&inherit);
            controls::select("search")
                .width(cols[0].available_width())
                .selected_text(label(&self.search))
                .show_ui(&mut cols[0], |ui| {
                    for (key,_) in PROVIDERS {
                        if !self.preset || !key.is_empty() {
                            controls::option(ui, &mut self.search, key.into(), label(key));
                        }
                    }
                });
            if !self.preset {
                cols[1].add_space(24.);
                controls::check(&mut cols[1], &mut self.no_pages, "Без стартовых адресов")
                    .on_hover_text("При сохранении список адресов профиля будет очищен.");
            }
        });
        if self.search == "custom" {
            controls::caption(ui, "Название поисковика");
            ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.custom_name)
                    .hint_text(theme::hint(p, "Название поисковика"))
                    .desired_width(f32::INFINITY),
            ));
            controls::caption(ui, "Адрес поиска с параметром {!query}");
            ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.template)
                    .hint_text(theme::hint(p, "https://example.org/search?q={!query}"))
                    .desired_width(f32::INFINITY),
            ));
        }
        if let Some(page) = self.failed_page {
            let note = ui.colored_label(p.red, format!("При запуске не открылась страница №{page}"));
            if self.focus {
                note.scroll_to_me(Some(Align::Center));
                self.focus = false;
            }
        }
        if self.isolated && !self.internet && !self.no_pages {
            ui.colored_label(p.muted, "Для стартовых страниц включите интернет или выберите «Без стартовых адресов».");
        }
        startup::pages(ui, p, &mut self.pages, self.no_pages, base, self.isolated);
        if self.parent.is_none() && !self.preset && overrides(&self.original["settings"]) {
            controls::check(
                ui,
                &mut self.reset_overrides,
                "Сбросить параметры Chromium, приватность и скрипты при сохранении",
            );
        }
        if let Some(id) = self.id {
            let time = ui.input(|i| i.time);
            let copied = self.copied.is_some_and(|start| time - start < 1.6);
            ui.horizontal(|ui| {
                let text = format!("ID    {id}");
                let (r, response) = ui.allocate_exact_size(vec2(362., 30.), Sense::click());
                let hover = response.hovered() || response.has_focus();
                if hover {
                    ui.painter().rect_filled(r, 6, p.soft);
                }
                ui.painter().text(
                    r.left_center() + vec2(6., 0.),
                    Align2::LEFT_CENTER,
                    text,
                    FontId::monospace(14.),
                    if hover { p.accent } else { p.muted },
                );
                response.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, true, "Скопировать ID")
                });
                if response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Скопировать ID")
                    .clicked()
                {
                    ui.ctx().copy_text(id.to_string());
                    self.copied = Some(time);
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(1700));
                }
                if copied {
                    ui.colored_label(p.green, "Скопировано");
                }
            });
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        state: &Value,
        initial: u64,
        intent: &mut Option<Rpc>,
        close: &mut bool,
        error: &mut Option<String>,
    ) {
        if let Some(copy) = &mut self.copy {
            let back = ui.push_id("profile-copy", |ui| copy.show(ui, p, &state["config"], intent, error)).inner;
            if back {
                self.back_from_copy();
                *error = None;
            }
            return;
        }
        if let Some(picker) = &mut self.catalog {
            if let Some(apply) = picker.show(ui, p) {
                if apply {
                    let inherited = self.parent.map(|id| &state["config"]["presets"][id.to_string()]["privacy"]).unwrap_or(&Value::Null);
                    picker.apply(&mut self.custom["privacy"], inherited);
                }
                self.catalog = None;
            }
            return;
        }
        let title = match (self.preset, self.id.is_some()) {
            (false, false) => "Новый профиль",
            (false, true) => "Настройки профиля",
            (true, false) => "Новый пресет",
            (true, true) => "Настройки пресета",
        };
        ui.horizontal(|ui| {
            let (badge, _) = ui.allocate_exact_size(Vec2::splat(38.), Sense::hover());
            ui.painter().rect_filled(badge, 10, p.soft);
            if self.preset || self.name.trim().is_empty() {
                super::views::nav_icon(
                    ui,
                    badge.center() - Vec2::splat(9.),
                    if self.preset {
                        Page::Presets
                    } else {
                        Page::Profiles
                    },
                    p.accent,
                );
            } else {
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    crate::profile_badge::initials(&self.name),
                    FontId::proportional(15.),
                    p.accent,
                );
            }
            heading(ui, title, 22.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, p, icons::Icon::Close).clicked() {
                    *close = true;
                }
            });
        });
        ui.separator();
        if self.deleting {
            ui.label(format!("Удалить «{}» из менеджера?", self.name));
            if !self.preset {
                ui.colored_label(p.muted, "Удаление уберёт запись и метки из менеджера. Данные Chromium останутся на диске.");
                ui.label("Чтобы вернуть профиль позже, отправьте его в архив.");
            }
        } else {
            let height = (ui.ctx().screen_rect().height()
                - if error.is_some() { 260. } else { 216. })
            .clamp(235., 648.);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(166., height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 5.;
                        for (i, (label, icon)) in [
                            ("Основное", Some(0xe299)),
                            ("Приватность", Some(0xe15b)),
                            ("Chromium", Some(0xe120)),
                            ("JS-скрипты", Some(0xe205)),
                            ("Организация", Some(0xe246)),
                            ("Перенос", None),
                            ("Эмуляция", Some(0xe0ad)),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if i != 4 || !self.preset {
                                if icons::section(ui, p, icon, label, self.tab == i).clicked() {
                                    self.tab = i;
                                }
                            }
                        }
                    },
                );
                let (rule, _) = ui.allocate_exact_size(vec2(1., height), Sense::hover());
                ui.painter().rect_filled(rule, 0, p.line);
                ui.vertical(|ui| {
                    controls::transition(ui, "editor-content", self.tab);
                    ScrollArea::vertical()
                        .id_salt(("editor", self.tab))
                        .auto_shrink([false, false])
                        .max_height(height)
                        .show(ui, |ui| {
                            ui.add_space(4.);
                            self.inputs(ui, p, state, self.revision() == initial);
                            ui.add_space(4.);
                        });
                });
            });
        }
        if let Some(text) = error {
            ui.colored_label(p.red, text.as_str());
        }
        ui.separator();
        ui.horizontal(|ui| {
            if self.deleting && !self.preset {
                if let Some(id) = self.id {
                    if ui.add_enabled(state["sessions"][id.to_string()].is_null(), GlowButton::new("В архив"))
                        .on_disabled_hover_text("Сначала закройте профиль").clicked() {
                        *intent = Some(Rpc::ArchiveProfiles { ids: vec![id] });
                    }
                }
            }
            if let Some(id) = self.id.filter(|_| !self.deleting) {
                let usage = self.preset.then(|| {
                    let key = id.to_string();
                    let count = |section: &str| state["config"][section].as_object().map_or(0, |profiles| {
                        profiles.values().filter(|item| item["presetId"].as_str() == Some(key.as_str())).count()
                    });
                    (count("profiles"), count("archivedProfiles"))
                });
                let used = usage.is_some_and(|(active, archived)| active + archived > 0);
                if ui.add_enabled_ui(!used, |ui| icons::button(ui, p, icons::Icon::Remove))
                    .inner.on_disabled_hover_text("Чтобы удалить пресет, отвяжите его от профилей, в том числе архивных")
                    .clicked()
                {
                    self.deleting = true;
                }
                if let Some((active, archived)) = usage {
                    ui.colored_label(p.muted, format!("Профили · {active}     В архиве · {archived}"));
                }
            }
            if self.id.is_some() && !self.preset && !self.deleting {
                if ui.add_enabled(self.revision() == initial, GlowButton::new("Создать копию"))
                    .on_disabled_hover_text("Сохраните изменения перед созданием копии")
                    .on_hover_text("Новый профиль с отдельным хранилищем Chromium")
                    .clicked()
                {
                    self.open_copy(&state["config"], self.isolated);
                    *error = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled_ui(self.tab != 5 || self.deleting, |ui| action(
                    ui,
                    if self.deleting {
                        "Да, удалить"
                    } else {
                        "Сохранить"
                    },
                    p,
                )).inner
                .on_hover_text(if self.deleting {
                    "Подтвердить удаление"
                } else {
                    "Ctrl+S"
                })
                .clicked()
                    || (self.tab != 5 && !self.deleting && save_shortcut(ui))
                {
                    if self.deleting {
                        if let Some(id) = self.id {
                            *intent = Some(Rpc::Delete {
                                entity: self.entity(),
                                id,
                            });
                        }
                    } else {
                        match self.save() {
                            Ok(task) => *intent = Some(task),
                            Err(e) => *error = Some(e.to_string()),
                        }
                    }
                }
                if ui.neon_button("Отмена").clicked() {
                    if self.deleting {
                        self.deleting = false;
                    } else {
                        *close = true;
                    }
                }
            });
        });
    }
}
