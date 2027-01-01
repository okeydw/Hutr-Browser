use super::*;
pub(super) use super::geosite::Database;

impl Launcher {
    pub(super) fn settings(&mut self, ui: &mut Ui, p: Palette) {
        let narrow=ui.available_width()<800.;
        ui.horizontal_wrapped(|ui| {
            controls::segment(ui, &mut self.designer.tab, 0, "Общие");
            controls::segment(ui, &mut self.designer.tab, 1, "CSS-стиль");
            controls::segment(ui, &mut self.designer.tab, 2, "Фон и логотип");
            controls::segment(ui, &mut self.designer.tab, 3, "Стартовая страница");
            if narrow {ui.end_row();}
            controls::segment(ui, &mut self.designer.tab, 4, "Хранилище");
            controls::segment(ui, &mut self.designer.tab, 5, "Движки");
            controls::segment(ui, &mut self.designer.tab, 6, "MCP");
            controls::segment(ui, &mut self.designer.tab, 7, "О программе");
        });
        if self.designer.tab == 4 {
            let data = self.path.parent().unwrap();
            ScrollArea::vertical().id_salt("storage-tab").show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 12.).min(960.));
                ui.spacing_mut().item_spacing.y = 10.;
                self.storage.show(ui, p, &self.manager, data);
                self.system.show_profile_files(ui, p, &self.manager, &self.state["config"], data, &self.runtime);
            });
            return;
        }
        if self.designer.tab == 7 {
            self.about.show(ui, p, &self.manager, &self.state, self.path.parent().unwrap());
            return;
        }
        if (5..=6).contains(&self.designer.tab) {
            self.system.show(ui,p,&self.manager,&self.state["config"],self.path.parent().unwrap(),self.designer.tab,&self.runtime);
            return;
        }
        if self.designer.tab == 3 {
            ScrollArea::vertical().id_salt("start-page").show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 12.).min(960.));
                p.card().show(ui, |ui| self.home.show(ui, p));
            });
            return;
        }
        if self.designer.tab == 2 {
            ScrollArea::vertical().id_salt("images").show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 12.).min(960.));
                p.card().inner_margin(14).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.background.show_with_blur(ui, p, &mut self.prefs.dim, &mut self.prefs.blur);
                });
                p.card().inner_margin(14).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        heading(ui, "Логотип лаунчера", 18.);
                        controls::check(ui, &mut self.prefs.hide_logo, "Скрыть логотип");
                    });
                    self.logo.show(ui, p, &mut self.prefs.dim);
                });
            });
            return;
        }
        if self.designer.tab == 1 {
            ScrollArea::vertical()
                .id_salt("style-settings")
                .show(ui, |ui| {
                    ui.set_width(ui.available_width() - 12.);
                    self.designer.show(ui, p, &mut self.prefs, &self.background);
                });
            return;
        }
        ScrollArea::vertical().id_salt("settings").show(ui,|ui|{
            ui.set_max_width((ui.available_width()-12.).min(960.));
            ui.spacing_mut().item_spacing.y=7.;
            p.card().inner_margin(15).show(ui,|ui|{
                ui.set_width(ui.available_width());
                heading(ui,"Оформление",18.);
                ui.horizontal_wrapped(|ui|{
                    if icons::button(ui,p,icons::Icon::Theme).clicked(){self.prefs.light=!self.prefs.light;}
                    controls::segment(ui,&mut self.prefs.light,false,"Тёмная");
                    controls::segment(ui,&mut self.prefs.light,true,"Светлая");
                    ui.separator();
                    controls::segment(ui,&mut self.prefs.tiles,false,"Список профилей");
                    controls::segment(ui,&mut self.prefs.tiles,true,"Карточки");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(p.muted, "Масштаб UI:");
                    for scale in [85u8, 100, 115, 125] {
                        controls::segment(ui, &mut self.prefs.ui_scale, scale, format!("{scale}%"));
                    }
                    ui.separator();
                    ui.colored_label(p.muted, "Язык:");
                    controls::segment(ui, &mut self.prefs.lang, i18n::UiLang::Ru, "Русский");
                    controls::segment(ui, &mut self.prefs.lang, i18n::UiLang::En, "English");
                });
            });
            p.card().inner_margin(15).show(ui,|ui|{
                ui.set_width(ui.available_width());
                self.catalog.show(ui,p,&self.runtime);
            });
            p.card().inner_margin(15).show(ui,|ui|{
                ui.set_width(ui.available_width());
                heading(ui,"Проверка прокси",18.);
                ui.colored_label(p.muted,"По порядку до первого ответа с нужным кодом. В проверке участвуют только включённые прокси.");
                ui.spacing_mut().interact_size.y = 23.;
                for probe in self.state["effectiveProbes"].as_array().into_iter().flatten(){
                    ui.horizontal_wrapped(|ui|{
                        ui.colored_label(p.accent,format!("HTTP {}",probe["status"]));
                        ui.label(probe["url"].as_str().unwrap_or(""));
                    });
                }
                if ui.neon_button("Изменить адреса").clicked(){
                    let record=records::Record::new(records::Kind::Probes,None,&self.state["effectiveProbes"]);
                    self.form=FormState::new(record.revision());
                    self.record=Some(record);
                }
            });
        });
    }
}

use hutr_core::homepage::Home;

pub(super) struct StartPage {
    data: PathBuf,
    tab: usize,
    url: String,
    file: String,
    saved: Home,
    message: Option<String>,
}

impl StartPage {
    pub fn new(path: &Path) -> Self {
        let data = path.parent().unwrap().to_path_buf();
        let saved = Home::read(&data);
        let (tab, url) = match &saved {
            Home::Hutr => (0, String::new()),
            Home::Website(url) => (1, url.clone()),
            Home::File => (2, String::new()),
        };
        Self {
            data,
            tab,
            url,
            file: String::new(),
            saved,
            message: None,
        }
    }

    fn show(&mut self, ui: &mut Ui, p: Palette) {
        ui.set_width(ui.available_width());
        heading(ui, "Страница по умолчанию", 19.);
        ui.colored_label(p.muted,"Открывается в окне Chromium без стартовых адресов. В контейнере без сети вместо сайта откроется Hutr. Ctrl+T и Selenium сохраняют обычное поведение.");
        ui.horizontal_wrapped(|ui| {
            for (i, title) in ["Поиск Hutr", "Веб-адрес", "Свой HTML"]
                .into_iter()
                .enumerate()
            {
                if controls::segment(ui, &mut self.tab, i, title).changed() {
                    self.message = None;
                }
            }
        });
        let choice = match self.tab {
            1 => {
                controls::caption(ui, "Адрес сайта");
                ui.add(controls::Field::new(
                    TextEdit::singleline(&mut self.url)
                        .desired_width(f32::INFINITY)
                        .hint_text(theme::hint(p, "https://example.org/")),
                ));
                Home::Website(self.url.trim().to_owned())
            }
            2 => {
                ui.colored_label(p.muted,"Выберите доверенный HTML-файл до 4 МБ в UTF-8. Скопируется только он. Встройте стили и картинки в сам документ. Его скрипты будут выполняться как на обычной локальной странице.");
                ui.horizontal(|ui| {
                    if ui.neon_button("Выбрать HTML").clicked() {
                        if let Some(path) = background::choose("HTML\0*.html;*.htm") {
                            self.file = path.to_string_lossy().into_owned();
                            self.message = None;
                        }
                    }
                    ui.add(controls::Field::new(
                        TextEdit::singleline(&mut self.file)
                            .desired_width(f32::INFINITY)
                            .hint_text(theme::hint(p, "Путь к HTML-файлу")),
                    ));
                });
                if self.data.join("home/index.html").is_file() && self.file.is_empty() {
                    ui.label("Будет использована сохранённая копия HTML.");
                }
                Home::File
            }
            _ => {
                ui.label("Встроенная страница с поисковиком из профиля.");
                Home::Hutr
            }
        };
        let source = (choice == Home::File && !self.file.trim().is_empty())
            .then(|| PathBuf::from(self.file.trim().trim_matches('"')));
        let changed = choice != self.saved
            || source.is_some()
            || choice == Home::File && choice.url(&self.data).is_none();
        if ui
            .add_enabled_ui(changed, |ui| action(ui, "Применить", p))
            .inner
            .clicked()
        {
            match choice.save(&self.data, source.as_deref()) {
                Ok(()) => {
                    self.saved = choice;
                    self.file.clear();
                    self.message = None;
                }
                Err(e) => self.message = Some(e.to_string()),
            }
        }
        if let Some(msg) = &self.message {
            ui.colored_label(p.red, msg);
        } else if !changed {
            ui.colored_label(p.green, "Используется по умолчанию");
        }
    }
}
