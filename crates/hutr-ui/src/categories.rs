use super::*;
use anyhow::{Context as _, ensure};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Rules = BTreeMap<String, Vec<String>>;

#[derive(Clone, Default)]
pub(super) struct Catalog {
    pub rules: Rules,
    pub extra: Rules,
    pub tags: BTreeMap<String, BTreeSet<String>>,
}

pub(super) struct Picker {
    rules: Rules,
    selected: BTreeSet<String>,
    source: usize,
    query: String,
    focus: String,
    database: Option<Arc<geosite::Loaded>>,
    search_key: Option<(usize, String)>,
    matches: Vec<String>,
}

fn varint(bytes: &mut &[u8]) -> Result<u32> {
    let mut n = 0;
    for shift in (0..=28).step_by(7) {
        let (&b, rest) = bytes.split_first().context("Обрыв файла GeoSite")?;
        *bytes = rest;
        ensure!(shift < 28 || b < 16, "Некорректная длина GeoSite");
        n |= u32::from(b & 127) << shift;
        if b < 128 {
            return Ok(n);
        }
    }
    anyhow::bail!("Некорректное поле GeoSite")
}

fn field<'a>(bytes: &mut &'a [u8]) -> Result<(u32, &'a [u8], u32)> {
    let tag = varint(bytes)?;
    let len = match tag & 7 {
        0 => return Ok((tag, &[], varint(bytes)?)),
        1 => 8,
        2 => varint(bytes)? as usize,
        5 => 4,
        _ => anyhow::bail!("Формат файла не поддерживается"),
    };
    ensure!(len <= bytes.len(), "Обрыв файла GeoSite");
    let (value, rest) = bytes.split_at(len);
    *bytes = rest;
    Ok((tag, value, 0))
}

pub(super) fn decode(mut bytes: &[u8]) -> Result<Catalog> {
    let mut catalog = Catalog::default();
    let mut total = 0;
    let mut attributes = 0;
    while !bytes.is_empty() {
        let (tag, mut group, _) = field(&mut bytes)?;
        if tag != 10 {
            continue;
        }
        let mut name = String::new();
        let mut items = Vec::new();
        let mut extra = Vec::new();
        let mut tags = BTreeSet::new();
        while !group.is_empty() {
            let (tag, mut value, _) = field(&mut group)?;
            if tag == 10 {
                ensure!(value.len() <= 90, "Слишком длинное имя категории");
                name = std::str::from_utf8(value)?.to_ascii_lowercase();
            } else if tag == 18 {
                total += 1;
                ensure!(total <= 1_000_000, "Слишком много правил");
                let (mut kind, mut host) = (0, "");
                while !value.is_empty() {
                    let (key, s, n) = field(&mut value)?;
                    match key {
                        8 => kind = n,
                        18 => host = std::str::from_utf8(s)?,
                        26 => {
                            let mut attr = s;
                            while !attr.is_empty() {
                                let (code, text, _) = field(&mut attr)?;
                                if code == 10 && !text.is_empty() && text.len() <= 90 {
                                    attributes += 1;
                                    ensure!(attributes <= 1_000_000, "Слишком много атрибутов");
                                    let tag = std::str::from_utf8(text)?;
                                    if tag
                                        .bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b"-_.!".contains(&b))
                                    {
                                        tags.insert(format!("@{}", tag.to_ascii_lowercase()));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if kind == 2
                    && host.len() <= 253
                    && host.contains('.')
                    && host.split('.').all(|part| {
                        !part.is_empty()
                            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
                {
                    items.push(host.to_ascii_lowercase());
                } else if !host.is_empty()
                    && host.len() <= 4096
                    && !host.chars().any(char::is_control)
                {
                    let prefix = match kind {
                        0 => "keyword",
                        1 => "regexp",
                        2 => "domain",
                        3 => "full",
                        _ => "other",
                    };
                    extra.push(format!("{prefix}:{host}"));
                }
            }
        }
        if (!items.is_empty() || !extra.is_empty())
            && !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.@!".contains(&b))
        {
            let key = format!("geosite:{name}");
            catalog.rules.entry(key.clone()).or_default().extend(items);
            if !extra.is_empty() {
                catalog.extra.entry(key.clone()).or_default().extend(extra);
            }
            if !tags.is_empty() {
                catalog.tags.entry(key).or_default().extend(tags);
            }
            ensure!(catalog.rules.len() <= 10000, "Слишком много категорий");
        }
    }
    ensure!(
        catalog.rules.values().any(|items| !items.is_empty()),
        "В файле нет поддерживаемых доменных категорий"
    );
    for list in catalog.rules.values_mut().chain(catalog.extra.values_mut()) {
        list.sort_unstable();
        list.dedup();
    }
    Ok(catalog)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DomainInsertMode {
    RulesComma,
    UrlsLines,
    BrowseCopy,
}

pub(super) struct DomainPicker {
    title: String,
    mode: DomainInsertMode,
    items: Vec<String>,
    source: usize,
    query: String,
    focus: String,
    custom_rule: String,
    custom_kind: usize,
    database: Option<Arc<geosite::Loaded>>,
    search_key: Option<(usize, String)>,
    matches: Vec<String>,
    copied: Option<f64>,
    error: Option<String>,
}

pub(super) fn resolve_geo_tokens(
    entries: &[String],
    db: &geosite::Loaded,
) -> BTreeMap<String, Vec<String>> {
    let mut resolved = BTreeMap::new();
    for entry in entries {
        if let Some(cat) = entry.strip_prefix("geosite:") {
            let key = format!("geosite:{}", cat.to_ascii_lowercase());
            if let Some(domains) = db.catalog.rules.get(&key).filter(|v| !v.is_empty()) {
                resolved.insert(entry.clone(), domains.clone());
            }
        } else if let Some(rest) = entry.strip_prefix("ext:") {
            if let Some((file, cat)) = rest.split_once(':') {
                let key = format!("geosite:{}", cat.to_ascii_lowercase());
                if let Some(ext) = db.externals.get(file) {
                    if let Some(domains) = ext.rules.get(&key).filter(|v| !v.is_empty()) {
                        resolved.insert(entry.clone(), domains.clone());
                    }
                }
            }
        }
    }
    resolved
}

fn token_title(key: &str) -> &str {
    if let Some(row) = hutr_core::constants::CATEGORIES
        .iter()
        .find(|row| row.0 == key)
    {
        return row.1;
    }
    if let Some(rest) = key.strip_prefix("ext:") {
        if let Some((_, cat)) = rest.split_once(':') {
            return cat;
        }
    }
    key.trim_start_matches("geosite:")
}

impl DomainPicker {
    pub fn new(title: impl Into<String>, current_text: &str, mode: DomainInsertMode) -> Self {
        let mut items = Vec::new();
        for raw in current_text.split(|c: char| match mode {
            DomainInsertMode::UrlsLines => c == '\n' || c == '\r',
            DomainInsertMode::RulesComma | DomainInsertMode::BrowseCopy => {
                c == ',' || c == ';' || c == '\n' || c == '\r' || c.is_whitespace()
            }
        }) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm = if mode == DomainInsertMode::UrlsLines {
                trimmed.to_owned()
            } else {
                hutr_core::model::normalize_domain_rule(trimmed)
            };
            if !items.contains(&norm) {
                items.push(norm);
            }
        }
        Self {
            title: title.into(),
            mode,
            items,
            source: 0,
            query: String::new(),
            focus: String::new(),
            custom_rule: String::new(),
            custom_kind: 0,
            database: None,
            search_key: None,
            matches: Vec::new(),
            copied: None,
            error: None,
        }
    }

    pub fn browser() -> Self {
        Self::new("Просмотр доменов GeoSite", "", DomainInsertMode::BrowseCopy)
    }

    fn toggle_item(&mut self, value: String) {
        if let Some(pos) = self.items.iter().position(|x| x == &value) {
            self.items.remove(pos);
        } else {
            self.items.push(value);
        }
    }

    fn add_item(&mut self, value: String) {
        if !value.is_empty() && !self.items.contains(&value) {
            self.items.push(value);
        }
    }

    pub fn format_output(&self) -> String {
        match self.mode {
            DomainInsertMode::UrlsLines => self.items.join("\n"),
            DomainInsertMode::RulesComma | DomainInsertMode::BrowseCopy => self.items.join(","),
        }
    }

    pub fn resolved_map(&self) -> BTreeMap<String, Vec<String>> {
        if let Some(db) = &self.database {
            resolve_geo_tokens(&self.items, db)
        } else {
            BTreeMap::new()
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
    ) -> Option<Option<(String, BTreeMap<String, Vec<String>>)>> {
        let mut result = None;
        ui.spacing_mut().item_spacing = vec2(10., 8.);
        ui.horizontal(|ui| {
            heading(ui, &self.title, 20.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, p, icons::Icon::Close).clicked() {
                    result = Some(None);
                }
            });
        });
        let current = ui
            .ctx()
            .data(|d| d.get_temp::<Arc<geosite::Loaded>>(Id::new("geosite")));
        if let Some(db) = current.filter(|db| {
            self.database
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, db))
        }) {
            self.database = Some(db);
            self.search_key = None;
        }
        let mut all_rules: BTreeMap<String, (Vec<String>, Vec<String>, String)> = BTreeMap::new();
        for &(id, _, values) in hutr_core::constants::CATEGORIES {
            if !id.starts_with("url:") {
                all_rules.insert(
                    id.to_owned(),
                    (
                        values.iter().map(|s| (*s).to_owned()).collect(),
                        Vec::new(),
                        String::new(),
                    ),
                );
            }
        }
        let mut sources = vec!["Все базы".to_owned(), "geosite.dat".to_owned()];
        let mut prefixes = vec![String::new(), "geosite:".to_owned()];
        if let Some(db) = &self.database {
            for (k, v) in &db.catalog.rules {
                let extra = db.catalog.extra.get(k).cloned().unwrap_or_default();
                let tags = db
                    .catalog
                    .tags
                    .get(k)
                    .map(|t| t.iter().cloned().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default();
                all_rules.insert(k.clone(), (v.clone(), extra, tags));
            }
            for (file, ext) in &db.externals {
                let pref = format!("ext:{file}:");
                sources.push(file.clone());
                prefixes.push(pref.clone());
                for (k, v) in &ext.rules {
                    let cat = k.trim_start_matches("geosite:");
                    let full_key = format!("{pref}{cat}");
                    let extra = ext.extra.get(k).cloned().unwrap_or_default();
                    let tags = ext
                        .tags
                        .get(k)
                        .map(|t| t.iter().cloned().collect::<Vec<_>>().join(" "))
                        .unwrap_or_default();
                    all_rules.insert(full_key, (v.clone(), extra, tags));
                }
            }
        }
        sources.push("Трекеры".to_owned());
        prefixes.push("tracker:".to_owned());
        if self.source >= sources.len() {
            self.source = 0;
            self.search_key = None;
        }
        ui.horizontal(|ui| {
            controls::select("domain-picker-source")
                .selected_text(&sources[self.source])
                .width(178.)
                .show_ui(ui, |ui| {
                    for (i, label) in sources.iter().enumerate() {
                        controls::option(ui, &mut self.source, i, label.as_str());
                    }
                });
            ui.add(controls::Field::search(
                TextEdit::singleline(&mut self.query)
                    .desired_width((ui.available_width() - 16.).max(140.))
                    .hint_text(theme::hint(p, "Категория, домен, regexp или @тег")),
            ));
        });
        let q = self.query.trim().to_lowercase();
        let prefix = prefixes[self.source].as_str();
        if self
            .search_key
            .as_ref()
            .is_none_or(|(src, query)| *src != self.source || *query != q)
        {
            self.matches = all_rules
                .iter()
                .filter(|(id, (items, extra, tags))| {
                    id.starts_with(prefix)
                        && (q.is_empty()
                            || id.to_lowercase().contains(&q)
                            || token_title(id).to_lowercase().contains(&q)
                            || tags.contains(&q)
                            || items.iter().any(|s| s.contains(&q))
                            || extra.iter().any(|s| s.to_lowercase().contains(&q)))
                })
                .map(|(id, _)| id.clone())
                .collect();
            self.search_key = Some((self.source, q));
        }
        if !self.matches.contains(&self.focus) {
            self.focus = self.matches.first().cloned().unwrap_or_default();
        }
        let kind_labels = [
            "Авто / домен",
            "regexp:",
            "domain:",
            "full:",
            "keyword:",
            "geosite:",
            "ext:",
        ];
        if self.mode != DomainInsertMode::UrlsLines {
            ui.horizontal(|ui| {
                controls::select("domain-rule-kind")
                    .selected_text(kind_labels[self.custom_kind])
                    .width(126.)
                    .show_ui(ui, |ui| {
                        for (i, label) in kind_labels.iter().enumerate() {
                            controls::option(ui, &mut self.custom_kind, i, *label);
                        }
                    });
                let hint = match self.custom_kind {
                    1 => r".*\.ru$",
                    2 | 3 => "score.cloud.ctfcup.io",
                    4 => "analytics",
                    5 => "yandex",
                    6 => "geosite_RU.dat:steam",
                    _ => "example.org или ext:geosite_RU.dat:steam",
                };
                let enter = ui
                    .add(controls::Field::new(
                        TextEdit::singleline(&mut self.custom_rule)
                            .desired_width((ui.available_width() - 122.).max(140.))
                            .hint_text(theme::hint(p, hint)),
                    ))
                    .lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter));
                if (ui.neon_button("Добавить").clicked() || enter)
                    && !self.custom_rule.trim().is_empty()
                {
                    let raw = self.custom_rule.trim();
                    let pref = ["", "regexp:", "domain:", "full:", "keyword:", "geosite:", "ext:"]
                        [self.custom_kind];
                    let token = if self.custom_kind == 0 {
                        hutr_core::model::normalize_domain_rule(raw)
                    } else if raw.to_ascii_lowercase().starts_with(pref) {
                        hutr_core::model::normalize_domain_rule(raw)
                    } else {
                        hutr_core::model::normalize_domain_rule(&format!("{pref}{raw}"))
                    };
                    if hutr_core::model::is_valid_domain_rule(&token) {
                        self.add_item(token);
                        self.custom_rule.clear();
                        self.error = None;
                    } else {
                        self.error = Some(
                            "Некорректное правило. Пример: yandex.ru, geosite:yandex, ext:geosite_RU.dat:steam, regexp:.*\\.ru$"
                                .into(),
                        );
                    }
                }
            });
            if let Some(err) = &self.error {
                ui.colored_label(p.red, err);
            }
        }
        let height = (ui.ctx().screen_rect().height() - 375.).clamp(160., 430.);
        ui.columns(2, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                Frame::new()
                    .fill(p.field)
                    .corner_radius(9)
                    .stroke(Stroke::new(1_f32, p.line))
                    .inner_margin(9)
                    .show(col, |ui| {
                        ui.set_min_height(height);
                        ui.set_width(ui.available_width());
                        if i == 0 {
                            ui.colored_label(p.muted, format!("Категории · {}", self.matches.len()));
                            let matches_snapshot = self.matches.clone();
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .id_salt(("dp-cats", self.source, &self.query))
                                .max_height(height - 32.)
                                .show_rows(ui, 34., matches_snapshot.len(), |ui, range| {
                                    for id in &matches_snapshot[range] {
                                        let (items, extra, _) = &all_rules[id];
                                        let is_token = self.items.contains(id);
                                        ui.push_id(id, |ui| {
                                            ui.horizontal(|ui| {
                                                if self.mode != DomainInsertMode::UrlsLines {
                                                    let mut checked = is_token;
                                                    if controls::check(ui, &mut checked, "")
                                                        .changed()
                                                    {
                                                        self.toggle_item(id.clone());
                                                    }
                                                }
                                                let (r, response) = ui.allocate_exact_size(
                                                    vec2(ui.available_width() - 8., 32.),
                                                    Sense::click(),
                                                );
                                                let active = self.focus == *id;
                                                if active || response.hovered() {
                                                    ui.painter().rect_filled(
                                                        r,
                                                        6,
                                                        if active { p.soft } else { p.secondary },
                                                    );
                                                }
                                                ui.painter()
                                                    .with_clip_rect(ui.clip_rect().intersect(
                                                        Rect::from_min_max(
                                                            r.min,
                                                            r.max - vec2(58., 0.),
                                                        ),
                                                    ))
                                                    .text(
                                                        r.left_center() + vec2(8., 0.),
                                                        Align2::LEFT_CENTER,
                                                        token_title(id),
                                                        FontId::proportional(14.),
                                                        if active { p.accent } else { p.text },
                                                    );
                                                ui.painter().text(
                                                    r.right_center() - vec2(8., 0.),
                                                    Align2::RIGHT_CENTER,
                                                    (items.len() + extra.len()).to_string(),
                                                    FontId::proportional(12.5),
                                                    p.muted,
                                                );
                                                if response
                                                    .on_hover_cursor(CursorIcon::PointingHand)
                                                    .on_hover_text(id.as_str())
                                                    .clicked()
                                                {
                                                    self.focus = id.clone();
                                                }
                                            });
                                        });
                                    }
                                });
                        } else if let Some((items, extra, tags)) = all_rules.get(&self.focus) {
                            let focus_id = self.focus.clone();
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(format!("{focus_id} · {}", items.len()))
                                            .color(p.accent),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&focus_id);
                                if self.mode == DomainInsertMode::UrlsLines {
                                    if !items.is_empty()
                                        && ui.neon_link("+ Топ 10").clicked()
                                    {
                                        for d in items.iter().take(10) {
                                            self.add_item(format!("https://{d}"));
                                        }
                                    }
                                } else {
                                    let chosen = self.items.contains(&focus_id);
                                    if ui
                                        .neon_link(if chosen {
                                            "Убрать категорию"
                                        } else {
                                            "+ Как правило"
                                        })
                                        .clicked()
                                    {
                                        self.toggle_item(focus_id.clone());
                                    }
                                    if !items.is_empty()
                                        && ui
                                            .neon_link("+ Все домены")
                                            .on_hover_text("Добавить до 500 отдельных доменов")
                                            .clicked()
                                    {
                                        for d in items.iter().take(500) {
                                            self.add_item(d.clone());
                                        }
                                    }
                                }
                            });
                            if !tags.is_empty() {
                                ui.add(Label::new(RichText::new(tags).color(p.muted)).truncate());
                            }
                            let top_pad = if tags.is_empty() { 34. } else { 54. };
                            ScrollArea::vertical()
                                .id_salt(("dp-items", &focus_id))
                                .max_height(height - top_pad)
                                .show_rows(ui, 24., items.len() + extra.len(), |ui, range| {
                                    for idx in range {
                                        let (raw, is_extra) = if idx < items.len() {
                                            (items[idx].as_str(), false)
                                        } else {
                                            (extra[idx - items.len()].as_str(), true)
                                        };
                                        let candidate = if self.mode == DomainInsertMode::UrlsLines
                                        {
                                            if is_extra {
                                                continue;
                                            }
                                            format!("https://{raw}")
                                        } else {
                                            hutr_core::model::normalize_domain_rule(raw)
                                        };
                                        let selected = self.items.contains(&candidate);
                                        ui.horizontal(|ui| {
                                            let label = if selected { "✓" } else { "+" };
                                            if ui
                                                .add(
                                                    Button::new(
                                                        RichText::new(label)
                                                            .monospace()
                                                            .color(if selected {
                                                                p.accent
                                                            } else {
                                                                p.muted
                                                            }),
                                                    )
                                                    .min_size(vec2(24., 20.)),
                                                )
                                                .clicked()
                                            {
                                                self.toggle_item(candidate);
                                            }
                                            ui.add(
                                                Label::new(
                                                    RichText::new(raw)
                                                        .color(if selected {
                                                            p.accent
                                                        } else if is_extra {
                                                            p.muted
                                                        } else {
                                                            p.text
                                                        })
                                                        .monospace(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(raw);
                                        });
                                    }
                                });
                        } else {
                            ui.colored_label(p.muted, "Ничего не найдено");
                        }
                    });
            }
        });
        let mut remove_idx = None;
        ScrollArea::horizontal()
            .id_salt("dp-selected")
            .max_height(46.)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.items.is_empty() {
                        ui.colored_label(p.muted, "Правила не выбраны");
                    }
                    for (idx, item) in self.items.iter().enumerate() {
                        if ui.neon_button(format!("{item}  ×")).clicked() {
                            remove_idx = Some(idx);
                        }
                    }
                });
            });
        if let Some(idx) = remove_idx {
            self.items.remove(idx);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("Выбрано · {}", self.items.len()));
            if !self.items.is_empty() && ui.neon_link("Очистить").clicked() {
                self.items.clear();
            }
            if let Some(when) = self.copied {
                if ui.input(|i| i.time) - when < 2.0 {
                    ui.colored_label(p.green, "Скопировано");
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.mode == DomainInsertMode::BrowseCopy {
                    if ui
                        .add_enabled_ui(!self.items.is_empty(), |ui| {
                            action(ui, "Копировать список", p)
                        })
                        .inner
                        .clicked()
                    {
                        ui.ctx().copy_text(self.format_output());
                        self.copied = Some(ui.input(|i| i.time));
                    }
                    if ui.neon_button("Закрыть").clicked() {
                        result = Some(None);
                    }
                } else {
                    if action(ui, "Применить", p).clicked() {
                        result = Some(Some((self.format_output(), self.resolved_map())));
                    }
                    if ui.neon_button("Отмена").clicked() {
                        result = Some(None);
                    }
                }
            });
        });
        result
    }
}

fn title(key: &str) -> &str {
    token_title(key)
}

impl Picker {
    pub fn new(source: &Value) -> Self {
        let mut rules: Rules =
            serde_json::from_value(source["ruleCategories"].clone()).unwrap_or_default();
        let selected = rules.keys().cloned().collect();
        for &(id, _, values) in hutr_core::constants::CATEGORIES {
            rules.insert(id.into(), values.iter().map(|s| s.to_string()).collect());
        }
        Self {
            rules,
            selected,
            source: 0,
            query: String::new(),
            focus: String::new(),
            database: None,
            matches: Vec::new(),
            search_key: None,
        }
    }

    pub fn apply(&self, local: &mut Value, inherited: &Value) {
        let source = if local.is_null() { inherited } else { &*local };
        let chosen: BTreeMap<_, _> = self
            .selected
            .iter()
            .filter_map(|id| {
                self.rules
                    .get(id)
                    .or_else(|| self.database.as_ref()?.catalog.rules.get(id))
                    .filter(|items| !items.is_empty())
                    .map(|items| (id, items))
            })
            .collect();
        if source["ruleCategories"] == json!(chosen)
            || (chosen.is_empty() && source["ruleCategories"].is_null())
        {
            return;
        }
        let mut data = if source.is_null() {
            json!(hutr_core::model::Privacy::default())
        } else {
            source.clone()
        };
        if self
            .selected
            .iter()
            .any(|id| !id.starts_with("url:") && source["ruleCategories"][id].is_null())
        {
            data["blockTrackers"] = json!(true);
        }
        data["ruleCategories"] = json!(chosen);
        *local = data;
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette) -> Option<bool> {
        let mut result = None;
        ui.spacing_mut().item_spacing = vec2(10., 8.);
        ui.horizontal(|ui| {
            heading(ui, "Категории трекеров и ссылок", 21.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, p, icons::Icon::Close).clicked() {
                    result = Some(false);
                }
            });
        });
        let current = ui
            .ctx()
            .data(|d| d.get_temp::<Arc<geosite::Loaded>>(Id::new("geosite")));
        if let Some(db) = current.filter(|db| {
            self.database
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, db))
        }) {
            if let Some(old) = self.database.take() {
                for id in &self.selected {
                    if let Some(values) = old.catalog.rules.get(id) {
                        self.rules
                            .entry(id.clone())
                            .or_insert_with(|| values.clone());
                    }
                }
            }
            self.database = Some(db);
            self.search_key = None;
        }
        let geo = self.database.as_ref().map(|db| &db.catalog);
        let mut available: BTreeMap<&String, &Vec<String>> =
            geo.into_iter().flat_map(|db| db.rules.iter()).collect();
        available.extend(self.rules.iter());
        let sources = ["Все категории", "Трекеры", "Параметры URL", "geosite.dat"];
        ui.horizontal(|ui| {
            controls::select("category-source")
                .selected_text(sources[self.source])
                .width(172.)
                .show_ui(ui, |ui| {
                    for (i, s) in sources.iter().enumerate() {
                        controls::option(ui, &mut self.source, i, *s);
                    }
                });
            ui.add(controls::Field::search(
                TextEdit::singleline(&mut self.query)
                    .desired_width((ui.available_width() - 282.).max(125.))
                    .hint_text(theme::hint(p, "Категория, домен или параметр")),
            ));
            let q = self.query.trim().to_lowercase();
            let prefix = ["", "tracker:", "url:", "geosite:"][self.source];
            if self
                .search_key
                .as_ref()
                .is_none_or(|(src, query)| *src != self.source || *query != q)
            {
                self.matches = available
                    .iter()
                    .filter(|(id, items)| {
                        id.starts_with(prefix)
                            && (q.is_empty()
                                || id.contains(&q)
                                || title(id).to_lowercase().contains(&q)
                                || items.iter().any(|s| s.contains(&q))
                                || geo.is_some_and(|db| {
                                    db.tags
                                        .get(id.as_str())
                                        .is_some_and(|tags| tags.iter().any(|s| s.contains(&q)))
                                        || db.extra.get(id.as_str()).is_some_and(|items| {
                                            items.iter().any(|s| s.contains(&q))
                                        })
                                }))
                    })
                    .map(|(id, _)| (*id).clone())
                    .collect();
                self.search_key = Some((self.source, q));
            }
            let selectable = self.matches.iter().filter(|id| !available[*id].is_empty());
            let n = selectable.clone().count();
            if ui
                .add_enabled(n > 0, GlowButton::new(format!("Отметить найденные ({n})")))
                .clicked()
            {
                self.selected.extend(selectable.cloned());
            }
        });
        let matches = &self.matches;
        if matches.binary_search(&self.focus).is_err() {
            self.focus = matches.first().cloned().unwrap_or_default();
        }
        let mut refresh = false;
        if self.source == 0 || self.source == 3 {
            ui.horizontal_wrapped(|ui| {
                if let Some(db) = &self.database {
                    ui.colored_label(p.muted, &db.summary)
                        .on_hover_text(&db.counts);
                    if self.selected.iter().any(|id| {
                        self.rules
                            .get(id)
                            .zip(db.catalog.rules.get(id))
                            .is_some_and(|(old, new)| !new.is_empty() && old != new)
                    }) {
                        if ui.neon_link("Обновить выбор из базы").clicked() {
                            refresh = true;
                        }
                    }
                } else {
                    ui.colored_label(p.muted, "Загрузка GeoSite…");
                }
            });
        }
        let height = (ui.ctx().screen_rect().height()
            - if matches!(self.source, 0 | 3) {
                345.
            } else {
                308.
            })
        .clamp(150., 470.);
        ui.columns(2, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                Frame::new()
                    .fill(p.field)
                    .corner_radius(9)
                    .stroke(Stroke::new(1_f32, p.line))
                    .inner_margin(9)
                    .show(col, |ui| {
                        ui.set_min_height(height);
                        ui.set_width(ui.available_width());
                        if i == 0 {
                            ui.colored_label(p.muted, format!("Категории · {}", matches.len()));
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .id_salt(("categories", self.source, &self.query))
                                .max_height(height - 36.)
                                .show_rows(ui, 36., matches.len(), |ui, range| {
                                    for id in &matches[range] {
                                        ui.push_id(id, |ui| {
                                            ui.horizontal(|ui| {
                                                let mut selected = self.selected.contains(id);
                                                if ui
                                                    .add_enabled_ui(
                                                        !available[id].is_empty(),
                                                        |ui| controls::check(ui, &mut selected, ""),
                                                    )
                                                    .inner
                                                    .changed()
                                                {
                                                    if selected {
                                                        self.selected.insert((*id).clone());
                                                    } else {
                                                        self.selected.remove(id);
                                                    }
                                                }
                                                let (r, response) = ui.allocate_exact_size(
                                                    vec2(ui.available_width() - 12., 36.),
                                                    Sense::click(),
                                                );
                                                let active = self.focus == *id;
                                                if active || response.hovered() {
                                                    ui.painter().rect_filled(
                                                        r,
                                                        7,
                                                        if active { p.soft } else { p.secondary },
                                                    );
                                                }
                                                ui.painter()
                                                    .with_clip_rect(ui.clip_rect().intersect(
                                                        Rect::from_min_max(
                                                            r.min,
                                                            r.max - vec2(68., 0.),
                                                        ),
                                                    ))
                                                    .text(
                                                        r.left_center() + vec2(9., 0.),
                                                        Align2::LEFT_CENTER,
                                                        title(id),
                                                        FontId::proportional(14.5),
                                                        if active { p.accent } else { p.text },
                                                    );
                                                ui.painter().text(
                                                    r.right_center() - vec2(10., 0.),
                                                    Align2::RIGHT_CENTER,
                                                    (available[id].len()
                                                        + geo
                                                            .and_then(|db| db.extra.get(id))
                                                            .map_or(0, Vec::len))
                                                    .to_string(),
                                                    FontId::proportional(13.),
                                                    p.muted,
                                                );
                                                if response
                                                    .on_hover_cursor(CursorIcon::PointingHand)
                                                    .on_hover_text(id.as_str())
                                                    .clicked()
                                                {
                                                    self.focus = (*id).clone();
                                                }
                                            })
                                        });
                                    }
                                });
                        } else if let Some(items) = available.get(&self.focus) {
                            let extra = geo
                                .and_then(|db| db.extra.get(&self.focus))
                                .map(Vec::as_slice)
                                .unwrap_or_default();
                            let tags = geo
                                .and_then(|db| db.tags.get(&self.focus))
                                .map(|tags| tags.iter().cloned().collect::<Vec<_>>().join(" "))
                                .unwrap_or_default();
                            let has_info = !extra.is_empty() || !tags.is_empty();
                            ui.add(
                                Label::new(
                                    RichText::new(format!("{}  ·  {}", self.focus, items.len()))
                                        .color(p.accent),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&self.focus);
                            if has_info {
                                let info = format!("Только просмотр · {}    {tags}", extra.len());
                                ui.add(Label::new(RichText::new(&info).color(p.muted)).truncate())
                                    .on_hover_text(info);
                            }
                            ScrollArea::vertical()
                                .id_salt(("contents", &self.focus))
                                .max_height(height - if has_info { 69. } else { 36. })
                                .show_rows(ui, 20., items.len() + extra.len(), |ui, range| {
                                    for i in range {
                                        let (item, color) = if i < items.len() {
                                            (&items[i], p.text)
                                        } else {
                                            (&extra[i - items.len()], p.muted)
                                        };
                                        ui.add(
                                            Label::new(
                                                RichText::new(item).color(color).monospace(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(item);
                                    }
                                });
                        } else {
                            ui.colored_label(p.muted, "Ничего не найдено");
                        }
                    });
            }
        });
        let mut remove = None;
        ScrollArea::horizontal()
            .id_salt("picked")
            .max_height(45.)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.selected.is_empty() {
                        ui.colored_label(p.muted, "Категории не выбраны");
                    }
                    for id in &self.selected {
                        if ui.neon_button(format!("{id}  ×")).clicked() {
                            remove = Some(id.clone());
                        }
                    }
                })
            });
        if let Some(id) = remove {
            self.selected.remove(&id);
        }
        ui.separator();
        let count: usize = self
            .selected
            .iter()
            .filter(|id| id.starts_with("geosite:"))
            .map(|id| available[id].len())
            .sum();
        ui.horizontal(|ui| {
            ui.label(format!("Выбрано · {}", self.selected.len()));
            if ui.neon_link("Снять все").clicked() {
                self.selected.clear();
            }
            if count > 20000 {
                ui.colored_label(p.red, format!("{count} / 20 000 доменов"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(count <= 20000, |ui| action(ui, "Применить", p))
                    .inner
                    .clicked()
                {
                    result = Some(true);
                }
                if ui.neon_button("Отмена").clicked() {
                    result = Some(false);
                }
            });
        });
        if refresh && let Some(db) = geo {
            self.rules
                .retain(|id, _| db.rules.get(id).is_none_or(Vec::is_empty));
            self.search_key = None;
        }
        result
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/categories.rs"]
mod tests;
