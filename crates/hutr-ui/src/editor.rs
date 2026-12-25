use super::*;
use anyhow::ensure;
use serde_json::json;
mod transfer;

#[cfg(test)]
#[path = "../../../tests/unit/launcher.rs"]
mod tests;

pub(super) use hutr_core::model::{visible_presets, STANDARD};

pub(super) fn overrides(settings: &Value) -> bool {
    !settings["emulation"].is_null()
        || !settings["blockedResources"].is_null()
        || !settings["privacy"].is_null()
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

const WIZARD_STEPS: [(usize, icons::SectionIcon, &str, &str); 5] = [
    (0, icons::SectionIcon::Basic, "Основное", "Имя профиля, базовый пресет, среда запуска и подключение"),
    (6, icons::SectionIcon::Fingerprint, "Отпечаток и гео", "Браузер, ОС, железо, WebRTC, шум Canvas/Audio и геопозиция"),
    (1, icons::SectionIcon::Privacy, "Приватность", "Размер окна, защита от трекеров, очистка ссылок и разрешения"),
    (2, icons::SectionIcon::Media, "Медиа и ресурсы", "Виртуальная камера, микрофон и фильтрация ресурсов"),
    (4, icons::SectionIcon::Organization, "Организация", "Папка, теги, одноразовый режим, пароль и сводка"),
];

pub(super) struct Editor {
    pub id: Option<Uuid>,
    preset: bool,
    wizard: bool,
    original: Value,
    name: String,
    icon: Option<String>,
    icon_color: Option<u8>,
    icon_picker: bool,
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
    wipe_disk: bool,
    disposable: bool,
    new_password: String,
    clear_password: bool,
    reset_overrides: bool,
    focus: bool,
    tab: usize,
    custom: Value,
    catalog: Option<categories::Picker>,
    domain_picker: Option<(options::DomainTarget, categories::DomainPicker)>,
    geo_db: Option<Arc<geosite::Loaded>>,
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
            wizard: !preset && id.is_none(),
            original: value.clone(),
            name: value["name"].as_str().unwrap_or_default().into(),
            icon: value["icon"].as_str().map(str::to_owned),
            icon_color: value["iconColor"].as_u64().and_then(|v| u8::try_from(v).ok()),
            icon_picker: false,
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
            wipe_disk: false,
            disposable: !preset && value["disposable"] == true,
            new_password: String::new(),
            clear_password: false,
            reset_overrides: false,
            focus: true,
            tab: 0,
            custom: json!({
                "blockedResources": options["blockedResources"],
                "blockedResourceDomains": options["blockedResourceDomains"],
                "blockedResourceExceptions": options["blockedResourceExceptions"],
                "privacy": options["privacy"],
                "emulation": options["emulation"],
                "proxy": options["proxy"]
            }),
            catalog: None,
            domain_picker: None,
            geo_db: None,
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

    pub(super) fn new_with_icon_picker(id: Uuid, profile: &Value) -> Self {
        let mut editor = Self::new(false, Some(id), profile, None);
        editor.icon_picker = true;
        editor
    }

    pub fn revision(&self) -> u64 {
        super::revision(&(
            &self.name,
            (&self.icon, self.icon_color),
            self.parent,
            (self.isolated, self.display, self.internet, self.gpu, self.nested, self.virtual_media),
            &self.search,
            &self.custom_name,
            &self.template,
            &self.pages,
            (&self.dimensions, self.system_window, self.no_pages),
            (self.reset_overrides, self.disposable, &self.new_password, self.clear_password),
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
            if let Some(icon) = &self.icon {
                value["icon"] = json!(icon);
            } else if let Some(fields) = value.as_object_mut() {
                fields.remove("icon");
            }
            if let Some(color) = self.icon_color {
                value["iconColor"] = json!(color);
            } else if let Some(fields) = value.as_object_mut() {
                fields.remove("iconColor");
            }
            if self.details != library::Draft::from_profile(&self.original) {
                value["organization"] = json!(self.details.details()?);
            } else if let Some(fields) = value.as_object_mut() {
                fields.remove("organization");
            }
        }
        if !self.preset {
            value["disposable"] = json!(self.disposable);
            if self.clear_password {
                value["clearPassword"] = json!(true);
            } else if !self.new_password.is_empty() {
                value["newPassword"] = json!(self.new_password);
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
            "proxy",
            "blockedResources",
        ] {
            if options[key] != self.custom[key] {
                options[key] = self.custom[key].clone();
            }
        }
        for key in ["blockedResourceDomains", "blockedResourceExceptions"] {
            let val = &self.custom[key];
            if val.is_null() {
                if let Some(fields) = options.as_object_mut() {
                    fields.remove(key);
                }
            } else if options[key] != *val {
                options[key] = val.clone();
            }
        }
        if !options["privacy"].is_null() {
            options::normalize(&mut options["privacy"]);
        }
        for key in ["blockedResourceDomains", "blockedResourceExceptions"] {
            if !options[key].is_null() {
                options::normalize_domain_list(&mut options[key]);
            }
        }
        if let Some(db) = &self.geo_db {
            let mut all_tokens = Vec::new();
            for key in [
                "trackerDomains",
                "trackerExceptions",
                "utmExceptions",
                "refererExceptions",
            ] {
                if let Some(arr) = options["privacy"][key].as_array() {
                    all_tokens.extend(arr.iter().filter_map(Value::as_str).map(str::to_owned));
                }
            }
            for key in ["blockedResourceDomains", "blockedResourceExceptions"] {
                if let Some(arr) = options[key].as_array() {
                    all_tokens.extend(arr.iter().filter_map(Value::as_str).map(str::to_owned));
                }
            }
            let resolved = categories::resolve_geo_tokens(&all_tokens, db);
            if !resolved.is_empty() {
                if !options["privacy"].is_object() {
                    options["privacy"] = json!(hutr_core::model::Privacy::default());
                }
                let mut map = options["privacy"]["geoRules"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                for (k, v) in resolved {
                    map.insert(k, json!(v));
                }
                options["privacy"]["geoRules"] = Value::Object(map);
            }
        }
        if self.reset_overrides && self.parent.is_none() && !self.preset {
            for key in ["emulation", "privacy", "blockedResources"] {
                options[key] = Value::Null;
            }
            for key in ["blockedResourceDomains", "blockedResourceExceptions"] {
                if let Some(fields) = options.as_object_mut() {
                    fields.remove(key);
                }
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
        serde_json::from_value::<hutr_core::model::ProfileSettings>(options.clone())?.validate()?;
        Ok(Rpc::Save {
            entity: self.entity(),
            id: self.id,
            value,
        })
    }

    pub fn back_from_copy(&mut self) -> bool {
        self.domain_picker.take().is_some()
            || self.catalog.take().is_some()
            || self.copy.take().is_some()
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
            ui.separator();
            let mut icon_err = None;
            self.icon_picker_card(ui, p, &mut icon_err, false);
            if let Some(err) = icon_err {
                ui.colored_label(p.red, err);
            }
            ui.separator();
            ui.strong("Безопасность и режим");
            controls::check(ui, &mut self.disposable, "Одноразовый профиль (очищать данные после закрытия)");
            let has_pw = self.original["hasPassword"] == true;
            if has_pw && !self.clear_password {
                ui.horizontal(|ui| {
                    ui.colored_label(p.accent, "Установлен пароль на запуск профиля");
                    if ui.neon_button("Снять пароль").clicked() {
                        self.clear_password = true;
                        self.new_password.clear();
                    }
                });
            }
            controls::caption(ui, if has_pw && !self.clear_password { "Новый пароль (необязательно)" } else { "Пароль на запуск профиля (необязательно)" });
            ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.new_password)
                    .password(true)
                    .desired_width(280.)
                    .hint_text(theme::hint(p, "Оставьте пустым, чтобы не менять")),
            ));
            if !self.new_password.is_empty() {
                self.clear_password = false;
            }
            return;
        }
        if self.tab == 5 {
            self.transfer_panel(ui, p, config, saved);
            return;
        }
        let mut open_picker: Option<options::PickerRequest> = None;
        let mut open_start_picker = false;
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
                options::content(ui, p, &mut self.custom, preset(self.parent), &mut open_picker);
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
                &mut open_picker,
            );
            if let Some((target, label, current, mode)) = open_picker {
                self.domain_picker = Some((target, categories::DomainPicker::new(label, &current, mode)));
            }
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
                            self.display = if target {
                                if cfg!(target_os = "macos") {
                                    ContainerDisplay::Viewer
                                } else {
                                    ContainerDisplay::Chromium
                                }
                            } else {
                                ContainerDisplay::Background
                            };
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
                        .on_hover_text(if cfg!(target_os = "macos") {
                            "Отдельное окно X11/Wayland (на macOS нужен XQuartz; без него выберите «Просмотр Hutr»)"
                        } else {
                            "Отдельное окно Wayland. При фокусе возможен обмен через системный буфер."
                        });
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
        if startup::pages(ui, p, &mut self.pages, self.no_pages, base, self.isolated) {
            open_start_picker = true;
        }
        if open_start_picker {
            self.domain_picker = Some((
                options::DomainTarget::StartPages,
                categories::DomainPicker::new(
                    "Стартовые страницы из GeoSite",
                    &self.pages,
                    categories::DomainInsertMode::UrlsLines,
                ),
            ));
        }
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

    fn icon_picker_card(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        error: &mut Option<String>,
        collapsible: bool,
    ) {
        p.card().inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong("Иконка и цвет профиля");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if collapsible && ui.neon_button("Скрыть").clicked() {
                        self.icon_picker = false;
                    }
                    if ui.neon_button("Своя картинка…").clicked() {
                        if let Some(path) = super::background::choose("Изображения\0*.png;*.jpg;*.jpeg;*.webp;*.bmp\0") {
                            match icons::encode_custom_icon(&path) {
                                Ok(encoded) => {
                                    self.icon = Some(encoded);
                                    *error = None;
                                }
                                Err(e) => {
                                    *error = Some(e.to_string());
                                }
                            }
                        }
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6., 6.);
                let auto_selected = self.icon.is_none();
                let (auto_rect, auto_res) = ui.allocate_exact_size(vec2(52., 32.), Sense::click());
                ui.painter().rect(
                    auto_rect,
                    8,
                    if auto_selected { p.soft } else { p.secondary },
                    Stroke::new(1_f32, if auto_selected { p.accent } else { p.line }),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    auto_rect.center(),
                    Align2::CENTER_CENTER,
                    "Авто",
                    FontId::proportional(12.5),
                    if auto_selected { p.text } else { p.muted },
                );
                if auto_res
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Инициалы названия")
                    .clicked()
                {
                    self.icon = None;
                }
                for (key, label) in hutr_core::profile_badge::ICONS {
                    let selected = self.icon.as_deref() == Some(key);
                    let (rect, res) = ui.allocate_exact_size(Vec2::splat(32.), Sense::click());
                    let bg = if selected { p.soft } else { p.secondary };
                    let border = if selected || res.hovered() { p.accent } else { p.line };
                    ui.painter()
                        .rect(rect, 8, bg, Stroke::new(1_f32, border), StrokeKind::Inside);
                    icons::draw_profile_glyph(
                        ui,
                        rect.center(),
                        key,
                        0.88,
                        if selected { p.text } else { p.muted },
                    );
                    if res
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(label)
                        .clicked()
                    {
                        self.icon = Some(key.to_owned());
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6., 6.);
                let auto_color = self.icon_color.is_none();
                let (auto_rect, auto_res) = ui.allocate_exact_size(vec2(52., 24.), Sense::click());
                ui.painter().rect(
                    auto_rect,
                    6,
                    if auto_color { p.soft } else { p.secondary },
                    Stroke::new(1_f32, if auto_color { p.accent } else { p.line }),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    auto_rect.center(),
                    Align2::CENTER_CENTER,
                    "Авто",
                    FontId::proportional(11.5),
                    if auto_color { p.text } else { p.muted },
                );
                if auto_res
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Автоматический цвет по ID")
                    .clicked()
                {
                    self.icon_color = None;
                }
                for (idx, ([r, g, b], label)) in
                    hutr_core::profile_badge::PALETTE.iter().copied().enumerate()
                {
                    let selected = self.icon_color == Some(idx as u8);
                    let (rect, res) = ui.allocate_exact_size(Vec2::splat(24.), Sense::click());
                    ui.painter()
                        .rect_filled(rect, 6, Color32::from_rgb(r, g, b));
                    if selected || res.hovered() {
                        ui.painter().rect_stroke(
                            rect.expand(1.),
                            7,
                            Stroke::new(if selected { 2_f32 } else { 1_f32 }, p.text),
                            StrokeKind::Outside,
                        );
                    }
                    if selected {
                        let c = rect.center();
                        ui.painter().add(Shape::line(
                            vec![c + vec2(-4., 0.), c + vec2(-1., 3.), c + vec2(4.5, -3.)],
                            Stroke::new(1.8_f32, Color32::WHITE),
                        ));
                    }
                    if res
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(label)
                        .clicked()
                    {
                        self.icon_color = Some(idx as u8);
                    }
                }
            });
        });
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
        self.geo_db = ui
            .ctx()
            .data(|d| d.get_temp::<Arc<geosite::Loaded>>(Id::new("geosite")));
        if let Some(copy) = &mut self.copy {
            let back = ui.push_id("profile-copy", |ui| copy.show(ui, p, &state["config"], intent, error)).inner;
            if back {
                self.back_from_copy();
                *error = None;
            }
            return;
        }
        if let Some((target, picker)) = &mut self.domain_picker {
            if let Some(outcome) = picker.show(ui, p) {
                if let Some((text, resolved)) = outcome {
                    match target {
                        options::DomainTarget::Privacy(field_key) => {
                            if self.custom["privacy"].is_null() {
                                let inherited = self
                                    .parent
                                    .map(|id| &state["config"]["presets"][id.to_string()]["privacy"])
                                    .unwrap_or(&Value::Null);
                                self.custom["privacy"] = if inherited.is_null() {
                                    json!(hutr_core::model::Privacy::default())
                                } else {
                                    inherited.clone()
                                };
                            }
                            self.custom["privacy"][*field_key] = json!(text);
                        }
                        options::DomainTarget::BlockedDomains => {
                            self.custom["blockedResourceDomains"] = json!(text);
                        }
                        options::DomainTarget::BlockedExceptions => {
                            self.custom["blockedResourceExceptions"] = json!(text);
                        }
                        options::DomainTarget::StartPages => {
                            self.pages = text;
                        }
                        options::DomainTarget::GeoOrigins(field_key) => {
                            if self.custom["emulation"].is_null() {
                                let inherited = self
                                    .parent
                                    .map(|id| &state["config"]["presets"][id.to_string()]["emulation"])
                                    .unwrap_or(&Value::Null);
                                self.custom["emulation"] = if inherited.is_null() {
                                    json!(hutr_core::model::Emulation::default())
                                } else {
                                    inherited.clone()
                                };
                            }
                            self.custom["emulation"][*field_key] = json!(text);
                        }
                    }
                    if !resolved.is_empty() {
                        if self.custom["privacy"].is_null() {
                            let inherited = self
                                .parent
                                .map(|id| &state["config"]["presets"][id.to_string()]["privacy"])
                                .unwrap_or(&Value::Null);
                            self.custom["privacy"] = if inherited.is_null() {
                                json!(hutr_core::model::Privacy::default())
                            } else {
                                inherited.clone()
                            };
                        }
                        let mut map = self.custom["privacy"]["geoRules"]
                            .as_object()
                            .cloned()
                            .unwrap_or_default();
                        for (k, v) in resolved {
                            map.insert(k, json!(v));
                        }
                        self.custom["privacy"]["geoRules"] = Value::Object(map);
                    }
                }
                self.domain_picker = None;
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
            let (badge, badge_res) = ui.allocate_exact_size(
                Vec2::splat(38.),
                if self.preset || self.deleting {
                    Sense::hover()
                } else {
                    Sense::click()
                },
            );
            if self.preset {
                ui.painter().rect_filled(badge, 10, p.soft);
                super::views::nav_icon(ui, badge.center() - Vec2::splat(9.), Page::Presets, p.accent);
            } else if self.id.is_none()
                && self.icon.is_none()
                && self.icon_color.is_none()
                && self.name.trim().is_empty()
            {
                ui.painter().rect_filled(badge, 10, p.soft);
                super::views::nav_icon(ui, badge.center() - Vec2::splat(9.), Page::Profiles, p.accent);
            } else {
                icons::paint_profile_badge(
                    ui,
                    badge,
                    self.id,
                    &self.name,
                    self.icon.as_deref(),
                    self.icon_color,
                    15.,
                );
            }
            if !self.preset && !self.deleting {
                if badge_res.hovered() || self.icon_picker {
                    ui.painter().rect_stroke(badge, 10, Stroke::new(1.2_f32, p.accent), StrokeKind::Inside);
                }
                if badge_res
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Изменить иконку и цвет профиля")
                    .clicked()
                {
                    self.icon_picker = !self.icon_picker;
                }
            }
            heading(ui, title, 22.);
            if !self.preset && self.id.is_none() && !self.deleting {
                ui.add_space(10.);
                if controls::segment(ui, &mut self.wizard, true, "Мануальный").clicked()
                    && self.tab == 5
                {
                    self.tab = 0;
                }
                controls::segment(ui, &mut self.wizard, false, "Продвинутый");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, p, icons::Icon::Close).clicked() {
                    *close = true;
                }
            });
        });
        ui.separator();
        let show_picker = self.icon_picker && !self.preset && !self.deleting;
        if show_picker {
            self.icon_picker_card(ui, p, error, true);
        }
        let picker_extra = if show_picker { 126. } else { 0. };
        let wizard_active = self.wizard && !self.preset && self.id.is_none() && !self.deleting && self.tab != 5;
        let step_idx = WIZARD_STEPS
            .iter()
            .position(|(tab, _, _, _)| *tab == self.tab)
            .unwrap_or(0);
        if self.deleting {
            ui.label(format!("Удалить «{}» из менеджера?", self.name));
            if !self.preset {
                controls::check(ui, &mut self.wipe_disk, "Удалить также данные Chromium и кэш профиля с диска");
                if !self.wipe_disk {
                    ui.colored_label(p.muted, "Данные Chromium останутся на диске.");
                }
                ui.label("Чтобы вернуть профиль позже, отправьте его в архив.");
            }
        } else if wizard_active {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                for (idx, (tab_id, _, label, _)) in WIZARD_STEPS.iter().copied().enumerate() {
                    if icons::wizard_step(ui, p, idx, step_idx, label).clicked() {
                        self.tab = tab_id;
                    }
                }
            });
            ui.colored_label(
                p.muted,
                format!("Шаг {} из {} · {}", step_idx + 1, WIZARD_STEPS.len(), WIZARD_STEPS[step_idx].3),
            );
            let height = (ui.ctx().screen_rect().height()
                - if error.is_some() { 348. } else { 304. }
                - picker_extra)
            .clamp(170., 780.);
            controls::transition(ui, "editor-wizard", self.tab);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), height),
                Layout::top_down(Align::Min),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt(("editor-wizard", self.tab))
                        .auto_shrink([false, false])
                        .max_height(height)
                        .show(ui, |ui| {
                            ui.add_space(4.);
                            if self.tab == 0 {
                                ui.horizontal_wrapped(|ui| {
                                    ui.colored_label(p.muted, "Быстрый шаблон отпечатка:");
                                    for (label, br, os) in [
                                        ("Chrome · Windows", hutr_core::TargetBrowser::Chrome, hutr_core::model::BrowserOs::Windows),
                                        ("Safari · macOS", hutr_core::TargetBrowser::Safari, hutr_core::model::BrowserOs::Macos),
                                        ("Firefox · Linux", hutr_core::TargetBrowser::Firefox, hutr_core::model::BrowserOs::Linux),
                                        ("Edge · Windows", hutr_core::TargetBrowser::Edge, hutr_core::model::BrowserOs::Windows),
                                        ("Safari · iOS", hutr_core::TargetBrowser::Safari, hutr_core::model::BrowserOs::Ios),
                                        ("Chrome · Android", hutr_core::TargetBrowser::Chrome, hutr_core::model::BrowserOs::Android),
                                    ] {
                                        if ui.neon_button(label).clicked() {
                                            let mut emu = hutr_core::presets::randomize_persona(br, os, None);
                                            emu.canvas_noise = true;
                                            emu.audio_noise = true;
                                            emu.webrtc_mode = Some("proxy_only".into());
                                            if let Ok(val) = serde_json::to_value(emu) {
                                                self.custom["emulation"] = val;
                                            }
                                        }
                                    }
                                });
                                ui.add_space(6.);
                            }
                            if self.tab == 4 {
                                let preset_label = self
                                    .parent
                                    .and_then(|id| state["config"]["presets"][id.to_string()]["name"].as_str())
                                    .unwrap_or(STANDARD);
                                let emu = &self.custom["emulation"];
                                let persona = if emu.is_object() {
                                    format!(
                                        "{} · {}",
                                        emu["targetBrowser"].as_str().unwrap_or("chrome"),
                                        emu["operatingSystem"].as_str().unwrap_or("по умолчанию")
                                    )
                                } else {
                                    "Из пресета / стандарт".into()
                                };
                                let runtime_label = if self.isolated { "Изолированно" } else { "Локально" };
                                let proxy_label = match self.custom["proxy"]["mode"].as_str() {
                                    Some("single") => "Выбран прокси",
                                    Some("group") => "Группа прокси",
                                    Some("tunnel") => "VPN-туннель",
                                    Some("direct") => "Напрямую",
                                    _ => "По умолчанию / из пресета",
                                };
                                p.card().inner_margin(12).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.strong("Сводка профиля");
                                    ui.colored_label(
                                        p.muted,
                                        format!(
                                            "Имя: {}   ·   Среда: {runtime_label}   ·   Пресет: {preset_label}",
                                            if self.name.trim().is_empty() { "—" } else { self.name.trim() }
                                        ),
                                    );
                                    ui.colored_label(
                                        p.muted,
                                        format!(
                                            "Подключение: {proxy_label}   ·   Отпечаток: {persona}   ·   Одноразовый: {}",
                                            if self.disposable { "Да" } else { "Нет" }
                                        ),
                                    );
                                });
                                ui.add_space(8.);
                            }
                            self.inputs(ui, p, state, self.revision() == initial);
                            ui.add_space(4.);
                        });
                },
            );
        } else {
            let height = (ui.ctx().screen_rect().height()
                - if error.is_some() { 260. } else { 216. }
                - picker_extra)
            .clamp(235., 880.);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(166., height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 5.;
                        for (i, label, icon) in [
                            (0, "Основное", icons::SectionIcon::Basic),
                            (1, "Приватность", icons::SectionIcon::Privacy),
                            (2, "Медиа и ресурсы", icons::SectionIcon::Media),
                            (6, "Отпечаток и гео", icons::SectionIcon::Fingerprint),
                            (4, "Организация", icons::SectionIcon::Organization),
                            (5, "Перенос", icons::SectionIcon::Transfer),
                        ]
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
            if wizard_active {
                if ui
                    .add_enabled(step_idx > 0, GlowButton::new("Назад"))
                    .clicked()
                {
                    self.tab = WIZARD_STEPS[step_idx - 1].0;
                }
                if step_idx + 1 < WIZARD_STEPS.len() && ui.neon_button("Далее").clicked() {
                    self.tab = WIZARD_STEPS[step_idx + 1].0;
                }
            }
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
                            *intent = Some(if self.preset {
                                Rpc::Delete {
                                    entity: self.entity(),
                                    id,
                                }
                            } else {
                                Rpc::DeleteProfile {
                                    id,
                                    wipe_disk: self.wipe_disk,
                                }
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
