use super::*;
use editor::{provider_name, STANDARD};

const PAGES: [(Page, &str, &str); 12] = [
    (Page::Profiles, "Профили", "Окна и настройки браузера"),
    (Page::Presets, "Пресеты", "Готовые настройки для новых профилей"),
    (Page::Connections, "Прокси и VPN", "Прокси и туннели профилей"),
    (Page::Cookies, "Куки", "Импорт, экспорт и Cookie Robot"),
    (Page::Passwords, "Пароли", "Локальное хранилище KDBX"),
    (Page::Extensions, "Расширения", "Папки и архивы .zip / .crx"),
    (Page::Scenarios, "Сценарии", "Сохранённые последовательности действий"),
    (Page::Runs, "Запуски", "Выполнение сценариев"),
    (Page::Synchronizer, "Синхронизатор", "Синхронное управление открытыми профилями"),
    (Page::Virtualization, "Виртуализация", "QEMU VM и изоляция"),
    (Page::Journal, "Журнал", "События браузера"),
    (Page::Settings, "Настройки", "Общие параметры Hutr"),
];

pub(super) fn entries(data: &Value) -> Vec<(Uuid, &Value)> {
    let mut list: Vec<_> = data
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, item)| Some((id.parse().ok()?, item)))
        .collect();
    list.sort_by_cached_key(|(_, value)| name(value).to_lowercase());
    list
}

pub(super) fn name(item: &Value) -> &str {
    item["name"]
        .as_str()
        .or_else(|| item["label"].as_str())
        .unwrap_or("—")
}

struct ProfileColumns {
    name: f32,
    preset: f32,
}

impl ProfileColumns {
    const LEAD: f32 = 24. + 22. + 34. + 3. * 9.;
    const RUNTIME: f32 = 120.;
    const STATUS: f32 = 88.;
    const ACTIONS: f32 = 90. + 9. + 35.;

    fn new(width: f32) -> Self {
        let flexible = width - Self::LEAD - Self::RUNTIME - Self::STATUS - Self::ACTIONS - 4. * 9. - 10.;
        let name = (flexible * 0.54).floor();
        Self { name, preset: flexible - name }
    }

    fn cell(ui: &mut Ui, value: &str, color: Color32, width: f32) {
        let (r, response) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
        let text = WidgetText::from(value).into_galley(
            ui, Some(TextWrapMode::Truncate), width, TextStyle::Body,
        );
        if text.elided {
            response.on_hover_text(value);
        }
        ui.painter().galley_with_override_text_color(
            r.left_center() - vec2(0., text.size().y * 0.5), text, color,
        );
    }

    fn header(ui: &mut Ui, p: Palette, columns:desk::Columns) {
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width() - 12., 20.), Sense::hover());
        let inner = bar.shrink2(vec2(15., 0.));
        let cols = Self::new(inner.width());
        let mut x = inner.left() + Self::LEAD;
        for (caption, width) in [
            ("Профиль", cols.name),
            (columns.0[0].title(), Self::RUNTIME),
            (columns.0[1].title(), cols.preset),
            ("Состояние", Self::STATUS + 10.),
            ("Действия", Self::ACTIONS),
        ] {
            ui.painter().text(pos2(x, bar.center().y), Align2::LEFT_CENTER,
                caption, theme::medium(ui, 13.), p.muted);
            x += width + 9.;
        }
    }
}

pub(super) fn nav_icon(ui: &Ui, at: Pos2, page: Page, color: Color32) {
    icons::draw_page(ui, at + vec2(9., 9.), page, color);
}

fn illustration(ui: &Ui, center: Pos2, p: Palette) {
    let painter = ui.painter();
    for x in -9..=9 {
        for y in -5..=5 {
            painter.circle_filled(center + vec2(x as f32 * 17., y as f32 * 17.), 1., p.line);
        }
    }
    for i in [2, 1, 0] {
        let start = center + vec2(-103. + i as f32 * 26., -39. - i as f32 * 13.);
        let fill = [
            p.side,
            Color32::from_rgb(18, 18, 23),
            Color32::from_rgb(28, 28, 35),
        ][i];
        let r = Rect::from_min_size(start, vec2(156., 99.));
        painter.rect_filled(r, 10, fill);
        painter.rect_stroke(r, 10, Stroke::new(1_f32, p.accent), StrokeKind::Inside);
        if i > 0 {
            continue;
        }
        for x in [12., 20., 28.] {
            painter.circle_filled(start + vec2(x, 11.), 2., p.accent);
        }
        painter.line_segment(
            [start + vec2(0., 22.), start + vec2(156., 22.)],
            Stroke::new(1_f32, p.line),
        );
        painter.circle_filled(start + vec2(41., 60.), 23., p.soft);
        painter.circle_filled(start + vec2(41., 54.), 7., p.accent);
        painter.rect_filled(
            Rect::from_center_size(start + vec2(41., 69.), vec2(24., 10.)),
            5,
            p.accent,
        );
        for (y, width) in [(52., 55.), (64., 40.), (74., 25.)] {
            painter.rect_filled(
                Rect::from_min_size(start + vec2(77., y), vec2(width, 4.)),
                2,
                if y == 52. { p.accent } else { p.line },
            );
        }
        let add = start + vec2(152., 88.);
        painter.circle_filled(add, 18., p.green);
        for d in [vec2(8., 0.), vec2(0., 8.)] {
            painter.line_segment([add - d, add + d], Stroke::new(2_f32, p.base));
        }
    }
}

impl Launcher {
    pub fn sidebar(&mut self, ctx: &Context, p: Palette) {
        let wide = ctx.screen_rect().width() > 1020.;
        let compact = ctx.screen_rect().height() < 680.;
        let width = if wide { 214. } else { 184. };
        SidePanel::left("sidebar")
            .exact_width(width)
            .resizable(false)
            .frame(Frame::new().fill(p.side).inner_margin(Margin {
                left: 12,
                right: 12,
                top: 2,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = if compact { 1. } else { 3. };
                let row_h = if compact { 26. } else { 33. };
                for (i, (page, title, _)) in PAGES.iter().copied().enumerate() {
                    if page == Page::Settings && !compact {
                        ui.add_space(6.);
                    }
                    if let Some(group_title) = match i {
                        0 => Some("БРАУЗЕР"),
                        3 => Some("ИНСТРУМЕНТЫ"),
                        9 => Some("СИСТЕМА"),
                        _ => None,
                    } {
                        if !compact {
                            ui.add_space(10.);
                            ui.horizontal(|ui| {
                                ui.add_space(10.);
                                ui.label(RichText::new(group_title).color(p.muted).size(10.5));
                            });
                            ui.add_space(2.);
                        } else if i > 0 {
                            ui.add_space(3.);
                        }
                    }
                    let (r, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    let active = self.page == page;
                    let ink = icons::nav_background(ui, p, &response, r, active, "sidebar");
                    nav_icon(ui, r.left_center() + vec2(11., -9.), page, ink);
                    ui.painter().text(
                        r.left_center() + vec2(40., 0.),
                        Align2::LEFT_CENTER,
                        title,
                        FontId::proportional(if compact { 13.5 } else { 14.5 }),
                        ink,
                    );
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.journal.focus = None;
                        self.page = page;
                        if page == Page::Extensions {
                            self.extensions.reload();
                        }
                        self.error = None;
                    }
                }
                if ui.available_height() > 74. {
                    let catalog = library::Catalog::from_profiles(&self.state["config"]);
                    if !catalog.folders.is_empty() {
                        ui.add_space(8.);
                        ui.separator();
                        ui.label(RichText::new("ПАПКИ").color(p.muted).size(10.5));
                        ScrollArea::vertical()
                            .id_salt("sidebar-folders")
                            .max_height((ui.available_height() - 10.).max(40.))
                            .show(ui, |ui| {
                                for folder in catalog.folders.values().take(12) {
                                    let active = self.library.folder.as_deref() == Some(folder.as_str());
                                    if ui.selectable_label(active, folder).clicked() {
                                        self.library.folder = if active { None } else { Some(folder.clone()) };
                                        self.page = Page::Profiles;
                                    }
                                }
                            });
                    }
                }
            });
    }

    pub fn workspace(&mut self, ui: &mut Ui, p: Palette) {
        let archive_count = self.state["config"]["archivedProfiles"].as_object().map_or(0, |m| m.len());
        let in_archive = self.page == Page::Profiles && self.filter == archive::FILTER;
        let (_, title, subtitle) = if in_archive {
            (Page::Profiles, "Архив профилей", "Настройки и данные сохранены")
        } else {
            PAGES[self.page as usize]
        };
        let empty = self.state["config"]["profiles"]
            .as_object()
            .is_none_or(|m| m.is_empty());
        let narrow = ui.available_width() < 740.;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(if narrow && self.page == Page::Profiles { 150. } else { 270. });
                ui.spacing_mut().item_spacing.y = 4.;
                heading(ui, title, 26.);
                if !narrow || self.page!=Page::Profiles {ui.colored_label(p.muted, subtitle);}
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let preset = self.page == Page::Presets;
                if preset || self.page == Page::Profiles && !empty && !in_archive {
                    let label = if preset {
                        "+   Новый пресет"
                    } else {
                        "+   Новый профиль"
                    };
                    if action(ui, label, p).clicked() {
                        self.edit(Editor::new(preset, None, &Value::Null, None));
                    }
                }
                if self.page == Page::Profiles && !in_archive {
                    let quick = ui.add_enabled(self.job.is_none(), GlowButton::new("Быстрый профиль"));
                    if quick.clicked() {
                        self.send(ui.ctx(), Rpc::QuickCreateProfile { spec: Default::default() });
                    }
                    quick.context_menu(|ui| {
                        for (label, br, os, disp) in [
                            ("Chrome · Windows", "chrome", "windows", false),
                            ("Safari · macOS", "safari", "macos", false),
                            ("Firefox · Linux", "firefox", "linux", false),
                            ("Safari · iOS", "safari", "ios", false),
                            ("Chrome · Android", "chrome", "android", false),
                            ("Одноразовый профиль", "chrome", "windows", true),
                        ] {
                            if ui.button(label).clicked() {
                                self.send(ui.ctx(), Rpc::QuickCreateProfile {
                                    spec: hutr_sdk::QuickProfileSpec {
                                        browser: Some(br.into()),
                                        os: Some(os.into()),
                                        disposable: disp,
                                        ..Default::default()
                                    },
                                });
                                ui.close_menu();
                            }
                        }
                    });
                }
                if self.page==Page::Profiles && !in_archive && ui.add_enabled(self.job.is_none(), GlowButton::new("Управление")).clicked(){
                    self.desk.open(if empty{3}else{0},None);
                }
                if self.page==Page::Profiles && !in_archive && !narrow && ui.neon_button("Виртуализация").clicked(){
                    self.page=Page::Virtualization;
                }
                if icons::button(ui, p, icons::Icon::Refresh).clicked() {
                    self.sync();
                    if self.page == Page::Extensions { self.extensions.reload(); }
                }
                if self.page == Page::Profiles && archive_count > 0 {
                    let caption = if in_archive { "К профилям".to_owned() } else { format!("Архив   {archive_count}") };
                    if ui.add_enabled(self.job.is_none(), GlowButton::new(caption)).clicked() {
                        self.switch_archive(!in_archive);
                    }
                }
            });
        });
        ui.add_space(13.);
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Выполняется…");
            });
        }
        if self.editor.is_none() && self.record.is_none() {
            if let Some(text) = &self.error {
                let mut hide = false;
                ui.horizontal_wrapped(|ui| {
                    hide = icons::button(ui, p, icons::Icon::Close).clicked();
                    ui.colored_label(p.red, text);
                });
                if hide {
                    self.error = None;
                }
            }
        }
        ui.add_enabled_ui(self.job.is_none(), |ui| match self.page {
            Page::Settings => self.settings(ui, p),
            Page::Cookies => self.cookies.show(ui, p, &self.state, &self.manager, &self.runtime),
            Page::Passwords => self.passwords.show(ui, p, self.path.parent().unwrap(), &self.state["config"]["profiles"]),
            Page::Virtualization => self.system.vm.show(ui, p, &self.runtime, self.path.parent().unwrap(), &mut self.prefs.vm_directory),
            Page::Synchronizer => {
                if let Some(task) = self.synchronizer.show(ui, p, &self.state) {
                    self.send(ui.ctx(), task);
                }
            }
            Page::Extensions => self.extensions.show(ui,p,&self.state,self.path.parent().unwrap()),
            Page::Profiles if self.filter == archive::FILTER => self.archive_list(ui, p),
            Page::Profiles if !empty => self.list(ui, p),
            Page::Profiles | Page::Presets => self.presets(ui, p),
            _ => self.activity(ui, p),
        });
    }

    pub(super) fn edit(&mut self, editor: Editor) {
        self.error = None;
        self.form = FormState::new(editor.revision());
        self.editor = Some(editor);
    }

    fn presets(&mut self, ui: &mut Ui, p: Palette) {
        let first = self.page == Page::Profiles;
        ScrollArea::vertical().id_salt("presets").show(ui, |ui| {
            let width = ui.available_width();
            if first {
                p.card().inner_margin(Margin::symmetric(30, 18)).show(ui, |ui| {
                    ui.set_width(width-62.);
                    if width > 710. { illustration(ui, ui.min_rect().min + vec2(width-240.,85.),p); }
                    ui.vertical(|ui| {
                    ui.set_width(365.);
                    ui.add_space(6.);
                    heading(ui,"Создайте первый профиль",25.);
                    ui.colored_label(p.muted,"У каждого профиля свои вкладки, история и настройки. Начните с чистого окна или выберите пресет ниже.");
                    ui.add_space(9.);
                    if action(ui,"+   Новый профиль",p).clicked() { self.edit(Editor::new(false,None,&Value::Null,None)); }
                    ui.add_space(6.);
                    });
                });
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    heading(ui,"Начать с пресета",20.);
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui| {
                        if ui.neon_link("Все пресеты").clicked() { self.page = Page::Presets; }
                    });
                });
            }
            let standard = serde_json::json!({"name": STANDARD});
            let mut list = vec![(None, &standard)];
            list.extend(editor::visible_presets(&self.state["config"]).into_iter().map(|(id,value)| (Some(id),value)));
            if first { list.truncate(3); }
            let cols = if width >= 842. {3} else {2};
            let mut edit = None;
            for row in list.chunks(cols) {
                ui.columns(cols, |columns| {
                    for (i,(id,item)) in row.iter().enumerate() {
                        let ui = &mut columns[i];
                        controls::list_row(ui, p.card(), p, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().interact_size.y = 25.;
                            ui.spacing_mut().item_spacing.y = 7.;
                            ui.horizontal(|ui| {
                                let color = match name(item) { "Исследования" | "Android"=>p.green, _=>p.accent };
                                let (r,_) = ui.allocate_exact_size(vec2(37.,37.),Sense::hover());
                                ui.painter().rect_filled(r,10,color.gamma_multiply(0.17));
                                nav_icon(ui,r.min+vec2(9.,9.),Page::Presets,color);
                                let title = Label::new(RichText::new(name(item)).strong().size(16.)).truncate();
                                if id.is_some() {
                                    if ui.add(GlowLink::title(ui, name(item), ui.available_width()))
                                        .on_hover_text(format!("Настройки «{}»",name(item))).clicked() {
                                        edit = Some(Editor::new(true,*id,item,None));
                                    }
                                } else {
                                    ui.add(title).on_hover_text("Встроенный пресет. Для своих настроек создайте новый пресет.");
                                }
                            });
                            ui.add_space(5.);
                            let dimensions = item["windowSize"].as_array().map(|size| format!("{} × {}",size[0],size[1])).unwrap_or("По умолчанию".into());
                            let detail = if id.is_none() { ("Данные", "Без подмены") } else { ("Окно", dimensions.as_str()) };
                            let start = match item["startUrls"].as_array().map_or(0, Vec::len) {
                                0 => "Вкладка Hutr".to_owned(),
                                count => format!("Адресов · {count}"),
                            };
                            for (label,text) in [("Поиск",provider_name(&item["searchEngine"])),detail,("При запуске",start.as_str())] {
                                ui.horizontal(|ui| {
                                    ui.colored_label(p.muted,label);
                                    ui.with_layout(Layout::right_to_left(Align::Center),|ui| { ui.add(Label::new(text).truncate()); });
                                });
                            }
                            ui.add_space(5.);
                            ui.horizontal(|ui| {
                                let w = ui.available_width()-if first || id.is_none() {0.} else {50.};
                                if controls::add_button(ui,"Создать профиль",p.accent,w).clicked() {
                                    edit = Some(Editor::new(false,None,&Value::Null,*id));
                                }
                                if !first && id.is_some() && icons::button(ui,p,icons::Icon::Edit).clicked() {
                                    edit = Some(Editor::new(true,*id,item,None));
                                }
                            });
                        });
                    }
                });
            }
            if let Some(editor) = edit { self.edit(editor); }
        });
    }

    fn list(&mut self, ui: &mut Ui, p: Palette) {
        let sessions = &self.state["sessions"];
        let config = &self.state["config"];
        let mut items = entries(&config["profiles"]);

        let opened = sessions.as_object().map_or(0, |s| s.len());
        let automated = sessions.as_object().map_or(0, |s| {
            s.values().filter(|row| row["webdriver"] == true).count()
        });
        let total = items.len();
        let mut command = None;
        let mut edit = None;
        let compact = ui.available_width() < 810.;
        ui.horizontal_wrapped(|ui| {
            for (key, text) in [
                format!("Все   {total}"),
                format!("Открытые   {opened}"),
                format!("Закрытые   {}", total.saturating_sub(opened)),
            ]
            .into_iter()
            .enumerate()
            {
                controls::segment(ui, &mut self.filter, key, text);
            }
            if automated > 0 || self.filter == library::SELENIUM {
                controls::segment(ui, &mut self.filter, library::SELENIUM, format!("Selenium   {automated}"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !compact
                    && icons::button(
                        ui,
                        p,
                        if self.prefs.tiles {
                            icons::Icon::List
                        } else {
                            icons::Icon::Grid
                        },
                    )
                    .clicked()
                {
                    self.prefs.tiles = !self.prefs.tiles;
                }
                let response = ui.add(controls::Field::search(
                    TextEdit::singleline(&mut self.query)
                        .desired_width((ui.available_width() - 49.).clamp(105., 224.))
                        .hint_text(theme::hint(p, "Поиск по профилям")),
                ));
                if self.editor.is_none()
                    && ui.input(|i| i.modifiers.command && i.key_pressed(Key::F))
                {
                    response.request_focus();
                }
            });
        });
        self.library.controls(ui, config);
        match self.library.sort {
            1 => items.reverse(),
            2 => items.sort_by_key(|(id, _)| sessions[id.to_string()].is_null()),
            3 => items.sort_by_cached_key(|(_, item)| item["organization"]["folder"].as_str().unwrap_or("").to_lowercase()),
            4 => items.sort_by_key(|(_, item)| item["settings"]["runtime"] == "isolated"),
            5 => items.sort_by_key(|(_,item)|std::cmp::Reverse(item["lastLaunch"].as_u64().unwrap_or_default())),
            _ => {}
        }
        items.sort_by_key(|(_, item)| item["organization"]["pinned"] != true);
        let query = self.query.trim().to_lowercase();
        let matching = |item: &Value| {
            item["presetId"]
                .as_str()
                .map(|id| name(&config["presets"][id]))
                .unwrap_or_else(|| {
                    if editor::overrides(&item["settings"]) {
                        "Свой профиль"
                    } else {
                        STANDARD
                    }
                })
        };
        items.retain(|(id, item)| {
            let session = &sessions[id.to_string()];
            let visible = match self.filter {
                1 => !session.is_null(),
                2 => session.is_null(),
                library::SELENIUM => session["webdriver"] == true,
                _ => true,
            };
            visible && self.library.includes_route(item,config) && self.library.matches(*id, item, matching(item), &query)
        });
        let range = self.library.paginate(ui,&items,self.filter,&query,self.selected.len());
        let paged = items.len() > range.len();
        let items = &items[range];
        library::restrict_selection(&mut self.selected, &items);
        let mut batch = None;
        ui.horizontal_wrapped(|ui| {
            if !items.is_empty() {
                let mut all = self.selected.len() == items.len();
                if controls::check_state(
                    ui,
                    &mut all,
                    format!("{}   {}", if paged {"На странице"} else {"Выбрать все"},items.len()),
                    !self.selected.is_empty() && self.selected.len() < items.len(),
                )
                .changed()
                {
                    if all {
                        self.selected.extend(items.iter().map(|(id, _)| *id));
                    } else {
                        self.selected.clear();
                    }
                }
            }
            if self.library.active() || self.filter != 0 || !query.is_empty() {
                if ui.neon_button("Сбросить фильтры").clicked() {
                    self.query.clear();
                    self.filter = 0;
                    self.library = Default::default();
                }
            }
            if !self.selected.is_empty() {
                ui.colored_label(p.accent, format!("Выбрано   {}", self.selected.len()));
                if ui.neon_button("Организовать").clicked() {
                    batch = Some(records::Record::new(
                        records::Kind::Organize,
                        None,
                        &serde_json::json!(self.selected),
                    ));
                }
                if ui.neon_button("При запуске")
                    .on_hover_text("Изменить поисковик, размер окна и стартовые страницы выбранных профилей")
                    .clicked()
                {
                    batch = Some(records::Record::new(
                        records::Kind::Startup,
                        None,
                        &serde_json::json!(self.selected),
                    ));
                }
                if ui.available_width()<408. {ui.end_row();}
                if ui.add_enabled(!self.selected.is_empty(), GlowButton::new("Расширения"))
                    .on_hover_text("Включить или отключить отдельные расширения в выбранных профилях")
                    .clicked()
                {
                    self.extensions.select_profiles(self.path.parent().unwrap(), &self.selected);
                }
                if ui.neon_button("Снять выделение").clicked() {
                    self.selected.clear();
                }
                let closed = self.selected.iter().all(|id| sessions[id.to_string()].is_null());
                if !self.selected.is_empty() && ui.add_enabled(closed, GlowButton::new("В архив"))
                    .on_disabled_hover_text("Сначала закройте выбранные профили")
                    .on_hover_text("Скрыть из рабочего списка с возможностью восстановления")
                    .clicked()
                {
                    command = Some(Rpc::ArchiveProfiles { ids: self.selected.iter().copied().collect() });
                }
            }
        });
        if !self.selected.is_empty() {
            let closed = self.selected.iter().all(|id| sessions[id.to_string()].is_null());
            ui.horizontal_wrapped(|ui| {
                let mut closable = 0;
                let mut unopened = Vec::new();
                for (id, _) in items {
                    if !self.selected.contains(id) {
                        continue;
                    }
                    let session = &sessions[id.to_string()];
                    if session.is_null() {
                        unopened.push(*id);
                    } else if session["webdriver"] != true {
                        closable += 1;
                    }
                }
                if !unopened.is_empty() && ui.add_enabled(unopened.len() <= 50,
                    GlowButton::new(format!("Открыть   ·   {}", unopened.len())))
                    .on_disabled_hover_text("За один раз можно открыть до 50 профилей")
                    .on_hover_text("Открыть выбранные закрытые профили в сохранённом режиме")
                    .clicked()
                {
                    let (review, task) = batch_start::Review::start(&self.state, unopened.clone(), ui.ctx(), None);
                    self.batch_start = Some(review);
                    command = Some(task);
                }
                if !unopened.is_empty() && config["scenarios"].as_object().is_some_and(|s| !s.is_empty())
                    && ui.add_enabled(unopened.len() <= 50, GlowButton::new("Со сценарием"))
                        .on_disabled_hover_text("За один раз можно открыть до 50 профилей")
                        .on_hover_text("Выбрать сценарий для первой вкладки каждого нового окна")
                        .clicked()
                {
                    self.batch_scenario = Some(batch_scenario::Setup::new(unopened, self.selected.len()));
                }
                if !closed && ui.add_enabled((1..=50).contains(&closable),
                    GlowButton::new(RichText::new(format!("Закрыть   ·   {closable}")).color(p.red)))
                    .on_disabled_hover_text(if closable == 0 { "Эти профили управляются Selenium" } else { "За один раз можно закрыть до 50 профилей" })
                    .clicked()
                {
                    let ids = items.iter().map(|(id, _)| *id).filter(|id| self.selected.contains(id));
                    self.batch_stop = Some(batch_stop::Review::new(&self.state, ids));
                }
                if self.selected.len() >= 2 && ui.neon_button("Синхронизировать").clicked() {
                    self.synchronizer.prefill(&self.selected);
                    self.page = Page::Synchronizer;
                }
            });
        }
        ui.add_space(5.);
        let tiles = compact || self.prefs.tiles;
        let cols = if tiles {
            ((ui.available_width() / 304.) as usize).clamp(1, 4)
        } else {
            1
        };
        if items.is_empty() {
            ui.label("Подходящих профилей нет");
        } else if !tiles {
            ProfileColumns::header(ui, p,self.prefs.columns);
        }
        let mut row = |ui: &mut Ui, id: Uuid, item: &Value| {
            if ui.ctx().data(|d| d.get_temp::<Uuid>(Id::new("reveal-copy"))) == Some(id) {
                ui.scroll_to_cursor(Some(Align::Center));
                ui.ctx().data_mut(|d| d.remove::<Uuid>(Id::new("reveal-copy")));
            }
            let session = &sessions[id.to_string()];
            let open = !session.is_null();
            let isolated = item["settings"]["runtime"] == "isolated";
            let background = isolated && item["settings"]["isolatedWindow"] != true;
            let mut selected = self.selected.contains(&id);
            let status = |ui: &mut Ui| {
                let color = if open { p.green } else { p.muted };
                let (badge, _) = ui.allocate_exact_size(vec2(ProfileColumns::STATUS, 25.), Sense::hover());
                ui.painter().rect_filled(badge, 7, color.gamma_multiply(if open { 0.13 } else { 0.09 }));
                ui.painter().circle_filled(badge.left_center() + vec2(13., 0.), 3., color);
                ui.painter().text(badge.left_center() + vec2(23., 0.), Align2::LEFT_CENTER,
                    if open { "Открыт" } else { "Закрыт" }, theme::medium(ui, 13.), color);
            };
            let runtime = if isolated {
                "Изолированно"
            } else {
                "Локально"
            };
            let launch = if open {
                "Стоп"
            } else if background {
                "В фоне"
            } else {
                "Открыть"
            };
            let mut row_action = None;
            let mut title_clicked = false;
            let mut open_icon_picker = false;
            let mut buttons = |ui: &mut Ui| {
                if icons::button(ui, p, icons::Icon::Edit).clicked() {
                    edit = Some(Editor::new(false, Some(id), item, None));
                }
                if session["webdriver"] == true {
                    ui.add_sized([90., 36.], Label::new(RichText::new("Selenium").color(p.accent)))
                        .on_hover_text("Профилем управляет Selenium. Завершите сессию через driver.quit()");
                    return;
                }
                if ui
                    .add(
                        GlowButton::new(RichText::new(launch).color(if open {
                            p.red
                        } else {
                            p.accent
                        }))
                        .fill(if open {
                            p.red.gamma_multiply(0.13)
                        } else {
                            p.soft
                        })
                        .stroke(Stroke::NONE)
                        .min_size(vec2(90., 36.)),
                    )
                    .clicked()
                {
                    if open {
                        command = hutr_sdk::StopTarget::from_state(&self.state, id)
                            .map(|target| Rpc::StopManual { target });
                    } else if item["hasPassword"] == true {
                        self.password_prompt = Some((id, String::new(), None));
                    } else {
                        command = Some(Rpc::Start {
                            id,
                            headless: None,
                        });
                    }
                }
            };
            let frame = p
                .card()
                .inner_margin(Margin::symmetric(14, if tiles { 15 } else { 9 }))
                .corner_radius(if tiles { p.card_radius } else { p.card_radius.min(8) })
                .fill(if selected {
                    p.soft.gamma_multiply(0.65)
                } else {
                    p.panel
                })
                .stroke(Stroke::new(1_f32, if selected { p.accent } else { p.line }));
            controls::list_row(ui, frame, p, |ui| {
                ui.set_width(ui.available_width());
                let width = ui.available_width();
                ui.spacing_mut().item_spacing = vec2(9., 7.);
                ui.horizontal(|ui| {
                    if controls::check(ui, &mut selected, "").changed() {
                        if selected {
                            self.selected.insert(id);
                        } else {
                            self.selected.remove(&id);
                        }
                    }
                    row_action = library::pin(ui, p, id, item);
                    let (r, badge_res) = ui.allocate_exact_size(vec2(34., 34.), Sense::click());
                    icons::paint_profile_badge(
                        ui,
                        r,
                        Some(id),
                        name(item),
                        item["icon"].as_str(),
                        item["iconColor"].as_u64().and_then(|v| u8::try_from(v).ok()),
                        13.5,
                    );
                    if badge_res.hovered() {
                        ui.painter().rect_stroke(r, 10, Stroke::new(1_f32, p.accent), StrokeKind::Inside);
                    }
                    let mut badge_clicked = badge_res
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Изменить иконку профиля")
                        .clicked();
                    let cols = ProfileColumns::new(width);
                    let label_width = if tiles { ui.available_width() } else { cols.name };
                    let label = ui.add(GlowLink::title(ui, name(item), label_width));
                    title_clicked = label.clicked();
                    label.context_menu(|ui|{
                        if ui.neon_button("Иконка профиля").clicked() {
                            badge_clicked = true;
                            ui.close_menu();
                        }
                        if !open
                            && !isolated
                            && item["hasPassword"] != true
                            && ui.neon_button("Чистый вход без CDP (Google)").clicked()
                        {
                            row_action = Some(Rpc::StartCleanAuth {
                                id,
                                url: Some("https://accounts.google.com/".into()),
                            });
                            ui.close_menu();
                        }
                        if ui.neon_button("Куки профиля").clicked() {
                            self.cookies.focus_profile(id);
                            self.page = Page::Cookies;
                            ui.close_menu();
                        }
                        if ui.neon_button("Дублировать").clicked() {
                            row_action = Some(Rpc::DuplicateProfile { id });
                            ui.close_menu();
                        }
                        for (tab,text) in [(2,"Статус"),(5,"История")]{
                            if ui.neon_button(text).clicked(){self.desk.open(tab,Some(id));ui.close_menu();}
                        }
                    });
                    if badge_clicked {
                        open_icon_picker = true;
                    }
                    if item["hasPassword"] == true {
                        ui.colored_label(p.accent, "🔒").on_hover_text("Защищён паролем");
                    }
                    if item["disposable"] == true {
                        ui.colored_label(p.red, "1-раз.").on_hover_text("Одноразовый профиль");
                    }
                    if label.hovered() {
                        label.on_hover_text(region::profile_hint(item, &config["presets"]));
                    }
                    if !tiles {
                        for (column,width) in self.prefs.columns.0.into_iter().zip([ProfileColumns::RUNTIME,cols.preset]){
                            let (value,ink)=column.value(item,runtime,matching(item),p);
                            ProfileColumns::cell(ui,&value,ink,width);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            buttons(ui);
                            ui.add_space(10.);
                            status(ui);
                        });
                    }
                });
                if tiles {
                    ui.spacing_mut().interact_size.y = 34.;
                    ui.horizontal(|ui| {
                        ui.colored_label(p.muted, "Пресет");
                        let width = (ui.available_width() - ProfileColumns::STATUS - 9.).max(32.);
                        ProfileColumns::cell(ui, matching(item), p.text, width);
                        ui.with_layout(Layout::right_to_left(Align::Center), status);
                    });
                    ui.spacing_mut().interact_size.y = 36.;
                    ui.horizontal(|ui| {
                        ui.colored_label(p.muted, runtime);
                        ui.with_layout(Layout::right_to_left(Align::Center), &mut buttons);
                    });
                }
                ui.spacing_mut().interact_size.y = 21.;
                library::details(ui, p, item, if tiles { 0. } else { ProfileColumns::LEAD }, if tiles { &[] } else { &self.prefs.columns.0 });
                if session["isolatedChromium"] == true {
                    let route = match session["route"].as_str() {
                        Some("direct") => "напрямую",
                        Some("ready") => "прокси",
                        Some("waiting_proxy") => "ожидание прокси",
                        Some("tunnel") => "VPN",
                        Some("tunnel_down") => "VPN отключён",
                        _ => "офлайн",
                    };
                    ui.colored_label(p.muted, format!("Окно Chromium · {route}"));
                } else if session["isolatedWindow"] == true && ui.neon_link("К окну профиля").clicked() {
                    self.viewers.focus(ui.ctx(), id);
                }
                if let Some(action) = library::activity(ui, p, id, &self.state) {
                    row_action = Some(action);
                }
            });
            if let Some(action) = row_action {
                command = Some(action);
            }
            if open_icon_picker {
                edit = Some(Editor::new_with_icon_picker(id, item));
            } else if title_clicked {
                edit = Some(Editor::new(false, Some(id), item, None));
            }
        };
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("profiles",self.library.page))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 12.);
                for group in items.chunks(cols) {
                    ui.columns(cols, |columns| {
                        for (i, (id, value)) in group.iter().enumerate() {
                            columns[i].push_id(*id, |ui| row(ui, *id, value));
                        }
                    });
                }
            });
        if let Some(editor) = edit {
            self.edit(editor);
        }
        if let Some(record) = batch {
            self.form = FormState::new(record.revision());
            self.record = Some(record);
            self.error = None;
        }
        if let Some(task) = command {
            self.send(ui.ctx(), task);
        }
    }

    fn activity(&mut self, ui: &mut Ui, p: Palette) {
        use super::records::{Kind, Record};
        if self.page == Page::Journal {
            if self.journal.show(ui, p, &self.state) {
                self.page = Page::Runs;
            }
            return;
        }
        if self.page == Page::Runs && self.journal.focus.is_some() {
            ui.horizontal(|ui| {
                if ui.neon_button("К журналу").clicked() {
                    self.journal.focus = None;
                    self.page = Page::Journal;
                }
                if ui.neon_button("Все запуски").clicked() {
                    self.journal.focus = None;
                }
            });
            if self.page != Page::Runs { return; }
        }
        if self.page == Page::Connections {
            ui.horizontal_wrapped(|ui| {
                controls::segment(ui, &mut self.connection_history, false, "Подключения");
                controls::segment(
                    ui,
                    &mut self.connection_history,
                    true,
                    "История переключений",
                );
                if ui.neon_link("Настройки проверки").clicked() { self.designer.tab=0; self.page = Page::Settings; }
            });
            if self.connection_history {
                connections::history(ui, p, &self.state, &mut self.history_filter);
                return;
            }
        }
        let kinds: &[Kind] = match self.page {
            Page::Connections => &[Kind::Proxy, Kind::Group, Kind::Tunnel],
            Page::Scenarios => &[Kind::Scenario],
            _ => &[],
        };
        let mut edit = None;
        let mut command = None;
        let config = &self.state["config"];
        if self.page == Page::Connections {
            p.card().inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let line_id = Id::new("quick-proxy-line");
                    let mut line = ui.ctx().data(|d| d.get_temp::<String>(line_id)).unwrap_or_default();
                    let w = (ui.available_width() - 165.).max(140.);
                    ui.add(controls::Field::new(
                        TextEdit::singleline(&mut line)
                            .desired_width(w)
                            .hint_text(theme::hint(p, "Быстрый ввод: host:port:user:pass или socks5://...")),
                    ));
                    if ui.add_enabled(!line.trim().is_empty(), GlowButton::new("Добавить прокси")).clicked() {
                        command = Some(Rpc::ImportProxies {
                            lines: vec![line.trim().to_owned()],
                            persist: true,
                        });
                        line.clear();
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(line_id, line));
                });
            });
        }
        if !kinds.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for &kind in kinds {
                    let title = match kind {
                        Kind::Proxy => "+  Подключение",
                        Kind::Tunnel => continue,
                        Kind::Group => "+  Группа",
                        Kind::Scenario => "+  Сценарий",
                        _ => continue,
                    };
                    if action(ui, title, p).clicked() {
                        edit = Some(if kind==Kind::Proxy {Record::connection_import()} else {Record::new(kind, None, &Value::Null)});
                    }
                }
                if self.page == Page::Connections {
                    self.checks.controls(ui, p, &self.state);
                }
            });
        }
        if self.page == Page::Connections {
            self.connections_filter.show(ui, p);
            connections::toolbar(ui, p, &self.state);
        }
        let links = if self.page == Page::Connections {
            connections::references(config)
        } else {
            Default::default()
        };
        ScrollArea::vertical()
            .id_salt(("activity", self.page as usize, self.journal.focus))
            .show(ui, |ui| {
                let mut count = 0;
                for &kind in kinds {
                    let (key, _, title) = kind.fields();
                    let mut rows = entries(&config[key]);
                    if self.page == Page::Connections {
                        match self.connections_filter.sort {
                            1 => rows.reverse(),
                            2 => rows.sort_by_cached_key(|(_,item)| item["host"].as_str().unwrap_or("").to_lowercase()),
                            3 => rows.sort_by_key(|(id,_)| self.state["health"][id.to_string()]["latencyMs"].as_u64().unwrap_or(u64::MAX)),
                            _ => {}
                        }
                    }
                    for (id, item) in rows {
                        if self.page == Page::Connections
                            && !self.connections_filter.matches(kind, item)
                        {
                            continue;
                        }
                        count += 1;
                        controls::list_row(ui, p.card(), p, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.colored_label(p.muted, title);
                                let title_width = (ui.available_width() - 320.).max(95.);
                                if ui
                                    .add(GlowLink::title(ui, name(item), title_width))
                                    .on_hover_text(format!("Изменить «{}»", name(item)))
                                    .clicked()
                                {
                                    edit = Some(Record::from_saved(kind, id, item, &self.state));
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icons::button(ui, p, icons::Icon::Edit).clicked() {
                                        edit =
                                            Some(Record::from_saved(kind, id, item, &self.state));
                                    }
                                    match kind {
                                        Kind::Tunnel if self.state["missingCredentials"]["tunnels"][id.to_string()] == true => {
                                            if ui.neon_button("Ввести ключ").clicked() {
                                                edit = Some(Record::from_saved(kind, id, item, &self.state));
                                            }
                                        }
                                        Kind::Scenario => {
                                            let active = self.state["sessions"]
                                                .as_object()
                                                .is_some_and(|s| !s.is_empty());
                                            if ui
                                                .add_enabled(active, GlowButton::new("Запустить"))
                                                .on_disabled_hover_text("Сначала откройте профиль")
                                                .clicked()
                                            {
                                                edit = Some(Record::new(Kind::Run, Some(id), item));
                                            }
                                            ui.colored_label(
                                                p.muted,
                                                format!(
                                                    "Шагов  {}",
                                                    item["steps"].as_array().map_or(0, Vec::len)
                                                ),
                                            );
                                        }
                                        Kind::Proxy => {
                                            let enabled = item["enabled"] == true;
                                            if ui.neon_button("IP / Гео").clicked() {
                                                let m = self.manager.clone();
                                                let ctx = ui.ctx().clone();
                                                let probe_key = Id::new(("ip-probe", id));
                                                ctx.data_mut(|d| d.insert_temp(probe_key, "Проверка…".to_owned()));
                                                self.runtime.spawn(async move {
                                                    let summary = match m.probe_proxy_ip(id).await {
                                                        Ok(r) => {
                                                            let ip = r.ip.unwrap_or_else(|| "—".into());
                                                            let cc = r.country.unwrap_or_else(|| "??".into());
                                                            let tz = r.suggested_timezone.unwrap_or_default();
                                                            if tz.is_empty() { format!("{ip} · {cc}") } else { format!("{ip} · {cc} · {tz}") }
                                                        }
                                                        Err(e) => format!("Ошибка: {e}"),
                                                    };
                                                    ctx.data_mut(|d| d.insert_temp(probe_key, summary));
                                                    ctx.request_repaint();
                                                });
                                            }
                                            if ui
                                                .neon_button(if enabled {
                                                    "Выключить"
                                                } else {
                                                    "Включить"
                                                })
                                                .clicked()
                                            {
                                                command = Some(Rpc::EnableProxy {
                                                    id,
                                                    enabled: !enabled,
                                                });
                                            }
                                        }
                                        _ => (),
                                    }
                                });
                            });
                            if self.page == Page::Connections {
                                connections::row(
                                    ui,
                                    p,
                                    &self.state,
                                    kind,
                                    id,
                                    &mut self.checks,
                                    links.get(&id.to_string()).map_or(&[], Vec::as_slice),
                                );
                            }
                        });
                    }
                }
                if self.page == Page::Runs {
                    for run in self.state["runs"].as_array().into_iter().flatten() {
                        let Some(id) = run["id"].as_str() else { continue };
                        if self.journal.focus.is_some_and(|target| target.to_string() != id) {
                            continue;
                        }
                        count += 1;
                        match ui.push_id(id, |ui| run_row(ui, p, run, config, &mut self.screenshot, &self.path)).inner {
                            Some(RunAction::Control(id, action)) => command = Some(Rpc::Control { id, action }),
                            Some(RunAction::History(id)) => {
                                self.journal.open_history(id);
                                self.page = Page::Journal;
                                break;
                            }
                            None => {}
                        }
                    }
                }
                if count == 0 {
                    ui.add_space(10.);
                    p.card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.add_space(20.);
                            if self.page == Page::Connections
                                && (self.connections_filter.kind.is_some()
                                    || !self.connections_filter.query.is_empty())
                            {
                                ui.colored_label(p.muted, "По этим условиям ничего не найдено");
                                if ui.neon_button("Сбросить фильтры").clicked() {
                                    self.connections_filter = Default::default();
                                }
                            } else if self.page == Page::Runs && self.journal.focus.is_some() {
                                ui.colored_label(p.muted, "Результаты этого запуска больше недоступны");
                            } else {
                                ui.colored_label(p.muted, "Пока нет записей");
                            }
                            ui.add_space(20.);
                        });
                    });
                }
            });
        if let Some(record) = edit {
            self.form = FormState::new(record.revision());
            self.record = Some(record);
            self.error = None;
        }
        if let Some(task) = command {
            self.send(ui.ctx(), task);
        }
    }
}

enum RunAction {
    Control(Uuid, hutr_launcher::manager::Control),
    History(Uuid),
}

fn run_row(ui: &mut Ui, p: Palette, run: &Value, config: &Value, screenshot: &mut screenshot::Preview, path: &Path) -> Option<RunAction> {
    use hutr_launcher::manager::Control;
    let id = run["id"].as_str()?.parse::<Uuid>().ok()?;
    let state = run["state"].as_str()?;
    let profile = run["profileId"]
        .as_str()
        .map(|id| journal::profile_name(config, id))
        .unwrap_or("");
    let mut command = None;
    controls::list_row(ui, p.card(), p, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            heading(ui, name(run), 17.);
            ui.colored_label(p.muted, profile);
            let key = id.to_string();
            if ui.neon_link(RichText::new(&key[..8]).monospace().size(13.))
                .on_hover_text(format!("Скопировать ID запуска · {key}")).clicked()
            {
                ui.ctx().copy_text(key);
            }
            if let Some(started) = run["startedAt"].as_u64() {
                ui.colored_label(p.muted, journal::clock(started));
            }
            let title = journal::run_status(state);
            let (step, total) = journal::progress(run);
            ui.label(format!("{title}   {step} / {total}"));
            let mut control = |label, action| {
                if ui.neon_button(label).clicked() {
                    command = Some(RunAction::Control(id, action));
                }
            };
            match state {
                "running" | "waiting_proxy" => control("Пауза", Control::Pause),
                "paused" => control("Продолжить", Control::Continue),
                "ambiguous" => {
                    control("Повторить", Control::Retry);
                    control("Пропустить", Control::Skip);
                }
                _ => (),
            }
            if matches!(state, "queued" | "running" | "waiting_proxy" | "paused" | "ambiguous") {
                control("Остановить", Control::Cancel);
            } else if state == "interrupted" && ui.neon_button("Ход запуска").clicked() {
                command = Some(RunAction::History(id));
            }
        });
        if let Some(error) = run["error"].as_str() {
            ui.colored_label(p.red, error);
        }
        if let Some(items) = run["results"].as_array().filter(|v| !v.is_empty()) {
            CollapsingHeader::new(format!("Результаты шагов · {}", items.len()))
                .id_salt(("step-results", id))
                .show(ui, |ui| {
                    for (i, item) in items.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            if let Some(file) = screenshot::artifact(path, run, i) {
                                screenshot.show(ui, p, i, file);
                                return;
                            }
                            let raw = match item {
                                Value::String(text) => text.clone(),
                                Value::Null => "Нет значения".into(),
                                _ => item.to_string(),
                            };
                            let condition = (item["matched"] == true)
                                .then(|| serde_json::from_value::<hutr_core::model::CheckCondition>(item["condition"].clone()).ok())
                                .flatten();
                            let mut preview: String = raw.chars().take(360).collect();
                            if let Some(condition) = condition {
                                preview = format!("Выполнено · {}", condition.label());
                            } else if preview.len() < raw.len() {
                                preview.push('…');
                            }
                            ui.horizontal_top(|ui| {
                                ui.colored_label(p.muted, format!("Шаг {}", i + 1));
                                let width = (ui.available_width() - 100.).max(60.);
                                ui.add_sized(
                                    [width, 20.],
                                    Label::new(preview).wrap().selectable(true),
                                );
                                if ui.neon_button("Копировать").clicked() {
                                    ui.ctx().copy_text(raw);
                                }
                            });
                        });
                    }
                });
        }
    });
    command
}
