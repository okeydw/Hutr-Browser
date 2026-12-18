use super::*;
use hutr_browser::sdk::{SearchProvider, StartPages, StartupChanges, WindowSize};

impl Record {
    pub(super) fn startup_changed(&self) -> bool {
        ["window", "pages", "search", "viewer"]
            .iter()
            .any(|key| self.data[*key] != "keep")
    }

    pub(super) fn startup_task(&self) -> Result<Rpc> {
        ensure!(
            self.startup_changed(),
            "Выберите хотя бы одну настройку запуска"
        );
        let window_size = match self.data["window"].as_str() {
            Some("keep") => None,
            Some("inherit") => Some(WindowSize::Inherit),
            Some("system") => Some(WindowSize::System),
            Some("fixed") => {
                let [width, height] = startup::parse_window(&self.secondary)?;
                Some(WindowSize::Fixed(width, height))
            }
            _ => anyhow::bail!("Выберите размер окна"),
        };
        let start_urls = match self.data["pages"].as_str() {
            Some("keep") => None,
            Some("inherit") => Some(StartPages::Inherit),
            Some("off") => Some(StartPages::Urls(Vec::new())),
            Some("list") => {
                let urls: Vec<_> = self
                    .text
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                ensure!(
                    !urls.is_empty(),
                    "Введите адрес или выберите «Без стартовых адресов»"
                );
                Some(StartPages::Urls(urls))
            }
            _ => anyhow::bail!("Выберите режим открытия страниц"),
        };
        let search_provider = match self.data["search"].as_str() {
            Some("keep") => None,
            Some("") => Some(SearchProvider::Inherit),
            Some("custom") => Some(SearchProvider::Custom {
                name: self.data["engineName"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .into(),
                url: self.data["engineUrl"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .into(),
            }),
            _ => Some(serde_json::from_value(self.data["search"].clone())?),
        };
        Ok(Rpc::UpdateStartup {
            ids: serde_json::from_value(self.data["ids"].clone())?,
            changes: StartupChanges {
                isolated_window: match self.data["viewer"].as_str() {
                    Some("window") => Some(true),
                    Some("background") => Some(false),
                    _ => None,
                },
                window_size,
                start_urls,
                search_provider,
            },
        })
    }

    pub(super) fn startup_fields(&mut self, ui: &mut Ui, p: Palette, state: &Value) {
        let profiles = &state["config"]["profiles"];
        let ids = self.data["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        let isolated = ids
            .iter()
            .filter(|&&id| profiles[id]["settings"]["runtime"] == "isolated")
            .count();
        let offline = ids.iter().any(|&id| {
            let settings = &profiles[id]["settings"];
            settings["runtime"] == "isolated" && settings["isolatedInternet"] != true
        });
        let open = ids
            .iter()
            .filter(|&&id| state["sessions"][id].is_object())
            .count();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.;
            for (index, (label, count)) in [
                ("Выбрано", ids.len()),
                ("Открыто", open),
                ("Изолировано", isolated),
            ]
            .into_iter()
            .enumerate()
            {
                if index > 0 {
                    ui.colored_label(p.muted, "·");
                }
                ui.colored_label(p.muted, label);
                ui.label(
                    RichText::new(count.to_string())
                        .font(theme::medium(ui, 14.5))
                        .color(p.accent),
                );
            }
        });
        let names = ids
            .iter()
            .map(|&id| name(&profiles[id]))
            .collect::<Vec<_>>()
            .join(", ");
        ui.add(Label::new(names).truncate()).on_hover_ui(|ui| {
            for id in ids.iter().take(12) {
                ui.label(format!(
                    "{}   ·   {}",
                    name(&profiles[*id]),
                    id.get(..8).unwrap_or(id)
                ));
            }
            if ids.len() > 12 {
                ui.colored_label(p.muted, format!("Ещё {}", ids.len() - 12));
            }
        });
        let all_isolated = isolated > 0 && isolated == ids.len();
        ui.separator();
        ui.columns(2, |cols| {
            let search = [("keep", "Текущий поисковик")];
            let providers = [search.as_slice(), editor::PROVIDERS.as_slice()].concat();
            choice(
                &mut cols[0],
                "Поисковик",
                &mut self.data["search"],
                &providers,
            );
            choice(
                &mut cols[1],
                "Размер окна",
                &mut self.data["window"],
                &[
                    ("keep", "Текущий размер"),
                    ("inherit", "Из пресета"),
                    ("system", "Системный размер"),
                    ("fixed", "Указать размер"),
                ],
            );
        });
        if self.data["search"] == "custom" {
            entry(ui, "Название поисковика", &mut self.data["engineName"]);
            entry(ui, "Адрес поиска с {!query}", &mut self.data["engineUrl"]);
        }
        if self.data["window"] == "fixed" {
            controls::caption(ui, "Ширина × высота");
            ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.secondary)
                    .desired_width(f32::INFINITY)
                    .hint_text(theme::hint(p, "Например, 1440 × 900")),
            ));
        }
        if all_isolated {
            choice(ui, "Изолированные профили", &mut self.data["viewer"], &[
                ("keep", "Текущий режим запуска"),
                ("window", "С окном"),
                ("background", "В фоне"),
            ]);
        }
        let pages = [
            ("keep", "Текущие адреса"),
            ("inherit", "Из пресета"),
            ("off", "Без стартовых адресов"),
            ("list", "Задать список адресов"),
        ];
        choice(
            ui,
            "Стартовые страницы",
            &mut self.data["pages"],
            if offline { &pages[..3] } else { &pages },
        );
        if self.data["pages"] == "list" {
            ui.add(controls::Field::new(
                TextEdit::multiline(&mut self.text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .hint_text(theme::hint(p, "По одному адресу в строке")),
            ));
        }
        if offline {
            ui.colored_label(
                p.muted,
                "Среди выбранных есть профили без сети. Им недоступны стартовые адреса.",
            );
        }
        ui.colored_label(p.muted, "Настройки применятся при следующем запуске.");
    }
}
