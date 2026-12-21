use super::*;
use hutr_core::organization::{Changes, Details};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const SELENIUM: usize = 4;

#[derive(Default, Hash, PartialEq, Eq)]
pub(super) struct Draft {
    folder: String,
    tags: String,
    note: String,
    pinned: bool,
}

fn tag_names(value: &Value) -> impl Iterator<Item = &str> {
    value["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(super) fn split_tags(line: &str) -> Vec<String> {
    line.split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Default)]
pub(super) struct Catalog {
    pub(super) folders: BTreeMap<String, String>,
    tags: BTreeMap<String, String>,
}

impl Catalog {
    pub fn from_profiles(config: &Value) -> Self {
        let mut catalog = Self::default();
        for profile in config["profiles"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            let item = &profile["organization"];
            if let Some(folder) = item["folder"].as_str().filter(|s| !s.is_empty()) {
                catalog
                    .folders
                    .entry(folder.to_lowercase())
                    .or_insert_with(|| folder.to_owned());
            }
            for tag in tag_names(item) {
                catalog
                    .tags
                    .entry(tag.to_lowercase())
                    .or_insert_with(|| tag.to_owned());
            }
        }
        catalog
    }

    pub fn folder_field(&self, ui: &mut Ui, p: Palette, folder: &mut String) {
        ui.horizontal(|ui| {
            let width = if self.folders.is_empty() {
                ui.available_width()
            } else {
                ui.available_width() - 152.
            };
            ui.add(controls::Field::new(
                TextEdit::singleline(folder)
                    .desired_width(width.max(120.))
                    .hint_text(theme::hint(p, "Без папки")),
            ));
            if !self.folders.is_empty() {
                controls::select("known-folders")
                    .selected_text("Выбрать")
                    .width(110.)
                    .show_ui(ui, |ui| {
                        controls::option(ui, folder, String::new(), "Без папки");
                        for name in self.folders.values() {
                            controls::option(ui, folder, name.clone(), name);
                        }
                    });
            }
        });
    }
}

impl Draft {
    pub fn from_profile(profile: &Value) -> Self {
        let item = &profile["organization"];
        Self {
            folder: item["folder"].as_str().unwrap_or_default().into(),
            tags: tag_names(item).collect::<Vec<_>>().join(", "),
            note: item["note"].as_str().unwrap_or_default().into(),
            pinned: item["pinned"] == true,
        }
    }

    pub fn details(&self) -> Result<Details> {
        Details {
            folder: self.folder.clone(),
            tags: split_tags(&self.tags),
            note: self.note.clone(),
            pinned: self.pinned,
        }
        .normalized()
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, config: &Value) {
        let catalog = Catalog::from_profiles(config);
        controls::check(ui, &mut self.pinned, "Закрепить в начале списка");
        controls::caption(ui, "Папка");
        catalog.folder_field(ui, p, &mut self.folder);
        controls::caption(ui, "Метки через запятую");
        ui.add(controls::Field::new(
            TextEdit::singleline(&mut self.tags)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(p, "Работа, дизайн, документация")),
        ));
        let selected = split_tags(&self.tags);
        let suggestions: Vec<_> = catalog
            .tags
            .values()
            .filter(|tag| {
                !selected
                    .iter()
                    .any(|s| s.to_lowercase() == tag.to_lowercase())
            })
            .take(6)
            .collect();
        if !suggestions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for tag in suggestions {
                    if controls::add_button(ui, tag, p.accent, 0.).clicked() {
                        let mut names = split_tags(&self.tags);
                        names.push(tag.clone());
                        self.tags = names.join(", ");
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label("Заметка");
            ui.colored_label(p.muted, format!("{} / 4000", self.note.chars().count()));
        });
        ui.add(controls::Field::new(
            TextEdit::multiline(&mut self.note)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text(theme::hint(
                    p,
                    "Для чего нужен профиль и что осталось сделать",
                )),
        ));
        ui.colored_label(
            p.muted,
            "Заметка доступна в Hutr и его локальном API. Не записывайте сюда ключи и пароли.",
        );
    }
}

#[derive(Default)]
pub(super) struct Filter {
    pub folder: Option<String>,
    pub status: Option<String>,
    tag: Option<String>,
    isolated: Option<bool>,
    pinned: bool,
    pub sort: usize,
    connection: usize,
    pub page: usize,
    page_key: u64,
    size: usize,
}

impl Filter {
    fn protocol(item: &Value, config: &Value) -> &'static str {
        let preset = item["presetId"].as_str().unwrap_or_default();
        let mut binding = &item["settings"]["proxy"];
        if binding.is_null() { binding = &config["presets"][preset]["proxy"]; }
        let id = binding["id"].as_str().unwrap_or_default();
        match binding["mode"].as_str() {
            Some("single") => match config["proxies"][id]["scheme"].as_str() {
                Some("http") => "HTTP", Some("https") => "HTTPS", Some("socks5") => "SOCKS5", _ => "—",
            },
            Some("group") => "Группа",
            Some("tunnel") => "VPN",
            _ => "Напрямую",
        }
    }

    const ROUTES: [&'static str; 7] = ["Подключение", "Напрямую", "HTTP", "HTTPS", "SOCKS5", "Группа", "VPN"];

    pub fn includes_route(&self, item: &Value, config: &Value) -> bool {
        self.connection == 0 || Self::ROUTES[self.connection] == Self::protocol(item, config)
    }

    pub fn paginate(&mut self, ui: &mut Ui, items: &[(Uuid,&Value)], status: usize, query:&str, preselected:usize) -> std::ops::Range<usize> {
        if self.page_key==0 && preselected>50 {self.size=2;}
        let key = Id::new((&self.folder, &self.status, &self.tag, self.isolated, self.pinned, self.connection, self.sort, status, query)).value();
        if key != self.page_key {
            self.page = 0;
            self.page_key = key;
        }
        let sizes = [50, 25, 100];
        let mut size = sizes[self.size];
        if let Some(id) = ui.ctx().data(|d| d.get_temp::<Uuid>(Id::new("reveal-copy"))) {
            if let Some(index) = items.iter().position(|(key,_)|*key==id) { self.page=index/size; }
        }
        let total=items.len();
        let pages=total.div_ceil(size).max(1);
        self.page=self.page.min(pages-1);
        if total > 25 {
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.page>0,GlowButton::new("Назад")).clicked(){self.page-=1;}
                ui.label(format!("{} / {}",self.page+1,pages));
                if ui.add_enabled(self.page+1<pages,GlowButton::new("Далее")).clicked(){self.page+=1;}
                let prev=self.size;
                controls::select("profile-page-size").width(110.).selected_text(format!("По {size}")).show_ui(ui, |ui|{
                    for (i,n) in sizes.iter().enumerate(){controls::option(ui,&mut self.size,i,format!("По {n}"));}
                });
                if prev!=self.size {
                    self.page=self.page*size/sizes[self.size];
                    size=sizes[self.size];
                }
                ui.label(format!("{}–{} из {total}",self.page*size+1,((self.page+1)*size).min(total)));
            });
        }
        self.page*size..((self.page+1)*size).min(total)
    }

    pub fn active(&self) -> bool {
        self.status.is_some() || self.folder.is_some() || self.tag.is_some() || self.isolated.is_some() || self.pinned || self.connection != 0
    }

    pub fn controls(&mut self, ui: &mut Ui, config: &Value) {
        let catalog = Catalog::from_profiles(config);
        if let Some(label)=&self.status {
            if ui.neon_button(format!("Статус · {label}   ×")).clicked(){self.status=None;}
        }
        let compact = ui.available_width() < 645.;
        let wrap=ui.available_width()<990.;
        ui.horizontal_wrapped(|ui| {
            let label = match &self.folder {
                None => "Все папки",
                Some(s) if s.is_empty() => "Без папки",
                Some(key) => catalog
                    .folders
                    .get(key)
                    .map_or(key.as_str(), String::as_str),
            };
            controls::select("folders")
                .selected_text(label)
                .width(if compact { 125. } else { 160. })
                .show_ui(ui, |ui| {
                    controls::option(ui, &mut self.folder, None, "Все папки");
                    controls::option(ui, &mut self.folder, Some(String::new()), "Без папки");
                    for (key, name) in &catalog.folders {
                        controls::option(ui, &mut self.folder, Some(key.clone()), name);
                    }
                });
            let label = self
                .tag
                .as_ref()
                .map(|key| catalog.tags.get(key).unwrap_or(key).as_str())
                .unwrap_or("Все метки");
            controls::select("tags")
                .selected_text(label)
                .width(if compact { 116. } else { 145. })
                .show_ui(ui, |ui| {
                    controls::option(ui, &mut self.tag, None, "Все метки");
                    for (key, name) in &catalog.tags {
                        controls::option(ui, &mut self.tag, Some(key.clone()), name);
                    }
                });
            let environment = match self.isolated {
                None => "Все среды",
                Some(false) => "Локальные",
                Some(true) => "Изолированные",
            };
            controls::select("profile-runtime")
                .selected_text(environment)
                .width(154.)
                .show_ui(ui, |ui| {
                    controls::option(ui, &mut self.isolated, None, "Все среды");
                    controls::option(ui, &mut self.isolated, Some(false), "Локальные");
                    controls::option(ui, &mut self.isolated, Some(true), "Изолированные");
                });
            if wrap {ui.end_row();}
            controls::select("profile-connection").selected_text(Self::ROUTES[self.connection]).width(148.).show_ui(ui,|ui|{
                for (i,name) in Self::ROUTES.iter().enumerate(){controls::option(ui,&mut self.connection,i,*name);}
            });
            let sorts = ["Имя · А–Я", "Имя · Я–А", "Открытые сверху", "По папке", "По среде", "Сначала недавние"];
            controls::select("profile-sort").selected_text(sorts[self.sort]).width(165.).show_ui(ui, |ui| {
                for (i, label) in sorts.iter().enumerate() {
                    controls::option(ui, &mut self.sort, i, *label);
                }
            });
            controls::check(ui, &mut self.pinned, "Закреплённые");
        });
    }

    pub fn matches(&self, id: Uuid, profile: &Value, preset: &str, query: &str) -> bool {
        let status=profile["workStatus"]["label"].as_str().unwrap_or_default();
        if self.status.as_ref().is_some_and(|s|s!=status){return false;}
        if self.isolated.is_some_and(|expected| expected != (profile["settings"]["runtime"] == "isolated")) {
            return false;
        }
        let item = &profile["organization"];
        let folder = item["folder"].as_str().unwrap_or_default();
        if self.pinned && item["pinned"] != true {
            return false;
        }
        if self
            .folder
            .as_ref()
            .is_some_and(|s| *s != folder.to_lowercase())
        {
            return false;
        }
        if self
            .tag
            .as_ref()
            .is_some_and(|s| !tag_names(item).any(|tag| tag.to_lowercase() == *s))
        {
            return false;
        }
        if query.is_empty() {
            return true;
        }
        let text = format!(
            "{} {} {} {} {} {} {status}",
            id,
            views::name(profile),
            preset,
            folder,
            tag_names(item).collect::<Vec<_>>().join(" "),
            item["note"].as_str().unwrap_or_default()
        )
        .to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    }
}

pub(super) fn restrict_selection(selection: &mut BTreeSet<Uuid>, items: &[(Uuid, &Value)]) {
    if !selection.is_empty() {
        let visible = items.iter().map(|(id, _)| *id).collect::<BTreeSet<_>>();
        selection.retain(|id| visible.contains(id));
    }
}

pub(super) fn pin(ui: &mut Ui, p: Palette, id: Uuid, item: &Value) -> Option<Rpc> {
    let pinned = item["organization"]["pinned"] == true;
    let (r, response) = ui.allocate_exact_size(Vec2::splat(22.), Sense::click());
    let label = if pinned {
        "Открепить"
    } else {
        "Закрепить"
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let t = controls::hover(&response);
    let color = if pinned { p.accent } else { p.muted.lerp_to_gamma(p.neon, t) };
    controls::glow(ui, r, 8, p.neon, t * 0.6);
    let points: Vec<_> = (0..10)
        .map(|i| {
            let angle = std::f32::consts::PI * (i as f32 / 5. - 0.5);
            r.center() + Vec2::angled(angle) * if i % 2 == 0 { 9.5 } else { 4.7 }
        })
        .collect();
    if pinned {
        let mut mesh = Mesh::default();
        mesh.colored_vertex(r.center(), color);
        for &point in &points {
            mesh.colored_vertex(point, color);
        }
        for i in 0..10 {
            mesh.add_triangle(0, i + 1, (i + 1) % 10 + 1);
        }
        ui.painter().add(Shape::mesh(mesh));
    }
    ui.painter()
        .add(Shape::closed_line(points, Stroke::new(1.45_f32, color)));
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
        .clicked()
        .then(|| Rpc::OrganizeProfiles {
            ids: vec![id],
            changes: Changes {
                pinned: Some(!pinned),
                ..Default::default()
            },
        })
}

fn badge(ui: &mut Ui, label: &str, color: Color32, width: f32) -> Response {
    let text = WidgetText::from(RichText::new(label).font(theme::medium(ui, 13.))).into_galley(
        ui, Some(TextWrapMode::Truncate), (width - 16.).max(1.), TextStyle::Body,
    );
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 16., 22.), Sense::hover());
    ui.painter().rect_filled(rect, 6, color.gamma_multiply(0.11));
    ui.painter().galley_with_override_text_color(rect.left_center() + vec2(8., -text.size().y * 0.5), text, color);
    response
}

pub(super) fn details(ui: &mut Ui, p: Palette, item: &Value, indent: f32, columns:&[desk::Column]) {
    let details = &item["organization"];
    let folder = details["folder"].as_str().filter(|_|!columns.contains(&desk::Column::Folder)).unwrap_or_default();
    let note = details["note"].as_str().unwrap_or_default();
    let tags: Vec<_> = tag_names(details).collect();
    let status=item["workStatus"]["label"].as_str().filter(|_|!columns.contains(&desk::Column::Status));
    if folder.is_empty() && tags.is_empty() && note.is_empty() && status.is_none() {
        return;
    }
    let narrow = ui.available_width() - indent < if status.is_some() {540.} else {420.};
    let compact_badges=narrow && status.is_some() && !folder.is_empty() && !tags.is_empty();
    let badge_width=((ui.available_width()-indent-76.)*0.5).clamp(48.,112.);
    if !folder.is_empty() || !tags.is_empty() || status.is_some() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.add_space(indent);
            let reserve = if !narrow && !note.is_empty() { 160. } else { 0. };
            if let Some(label)=status{
                badge(ui,label,desk::color(item["workStatus"]["color"].as_u64().unwrap_or_default() as u8,p),if compact_badges{badge_width}else{120.}).on_hover_text(label);
            }
            if !folder.is_empty() {
                let width = if compact_badges {badge_width} else if narrow { 112. } else { 166. };
                badge(ui, folder, p.accent, width).on_hover_text(folder);
            }
            for (index, tag) in tags.iter().enumerate() {
                let left = ui.available_width() - reserve;
                let remaining = tags.len() - index;
                let limit = left - if remaining > 1 { 56. } else { 0. };
                if limit < 65. || index == 4 {
                    badge(ui, &format!("+{remaining}"), p.muted, 50.)
                        .on_hover_text(tags[index..].join(" · "));
                    break;
                }
                badge(ui, &format!("#{tag}"), p.muted, limit.min(142.)).on_hover_text(*tag);
            }
            if reserve > 0. {
                ui.add_space(6.);
                note_preview(ui, p, note);
            }
        });
    }
    if !note.is_empty() && (narrow || (status.is_none() && folder.is_empty() && tags.is_empty())) {
        ui.horizontal(|ui| {
            ui.add_space(indent);
            note_preview(ui, p, note);
        });
    }
}

fn note_preview(ui: &mut Ui, p: Palette, note: &str) {
    let line = note.lines().next().unwrap_or_default();
    ui.add(Label::new(RichText::new(line).size(14.).color(p.muted)).truncate())
        .on_hover_text(note);
}

pub(super) fn tab_label(count: usize) -> String {
    let word = match (count % 100, count % 10) {
        (11..=14, _) => "вкладок",
        (_, 1) => "вкладка",
        (_, 2..=4) => "вкладки",
        _ => "вкладок",
    };
    format!("{count} {word}")
}

pub(super) fn activity(ui: &mut Ui, p: Palette, id: Uuid, state: &Value) -> Option<Rpc> {
    let key = id.to_string();
    let session = &state["sessions"][&key];
    if session.is_null() {
        return None;
    }
    let route = match session["route"].as_str() {
        Some("ready") => session["activeProxy"]
            .as_str()
            .map(|v| format!("Прокси · {}", views::name(&state["config"]["proxies"][v])))
            .unwrap_or_else(|| "Прокси".into()),
        Some("tunnel") => "VPN".into(),
        Some("tunnel_down") => "Нет связи с VPN".into(),
        Some("offline") => "Без сети".into(),
        Some("waiting_proxy") => "Ожидание прокси".into(),
        _ => "Напрямую".into(),
    };
    let mut parts = Vec::new();
    if let Some(tabs) = session["tabs"].as_array() {
        parts.push(tab_label(tabs.len()));
    }
    parts.push(route);
    for run in state["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["profileId"] == key)
    {
        let Some(state @ ("queued" | "running" | "paused" | "ambiguous" | "waiting_proxy")) = run["state"].as_str() else { continue };
        let status = journal::run_status(state);
        let (step, total) = journal::progress(run);
        parts.push(format!("{} · {status} {step}/{total}", views::name(run)));
    }
    let text = parts.join("    ·    ");
    let color = if matches!(
        session["route"].as_str(),
        Some("waiting_proxy" | "tunnel_down")
    ) {
        p.red
    } else {
        p.muted
    };
    let separate = ui.available_width() < 480.
        && (session["canShowWindow"] == true || session["canDiagnose"] == true);
    let info = |ui: &mut Ui| {
        ui.add(Label::new(RichText::new(&text).size(13.).color(color)).truncate())
            .on_hover_text(&text);
    };
    ui.separator();
    if separate {
        info(ui);
    }
    ui.horizontal_wrapped(|ui| {
        if !separate {
            ui.spacing_mut().item_spacing.x = 18.;
        }
        let show = session["canShowWindow"] == true
            && ui
                .neon_link("К окну")
                .on_hover_text("Показать открытое окно профиля")
                .clicked();
        let clicked = session["canDiagnose"] == true
            && ui
                .neon_link("Диагностика")
                .on_hover_text("Открыть локальные проверки в окне профиля")
                .clicked();
        if !separate {
            ui.with_layout(Layout::right_to_left(Align::Center), info);
        }
        if show {
            Some(Rpc::ShowWindow { id })
        } else if clicked {
            Some(Rpc::SessionPage { id, page: hutr_launcher::engine::SessionPage::Diagnostics })
        } else {
            None
        }
    })
    .inner
}

#[cfg(test)]
#[path = "../../../tests/unit/library.rs"]
mod tests;
