use super::*;
use anyhow::Context as _;

pub(super) fn parse_window(dimensions: &str) -> Result<[u32; 2]> {
    let (w, h) = dimensions
        .split_once(['x', 'X', '×', 'х', 'Х'])
        .context("Введите ширину и высоту через знак ×")?;
    Ok([
        w.trim().parse().context("Проверьте ширину")?,
        h.trim().parse().context("Проверьте высоту")?,
    ])
}

pub(super) fn window(ui: &mut Ui, p: Palette, dimensions: &mut String, system: bool, base: &Value) {
    controls::caption(ui, "Размер окна");
    if system {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 37.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(12.);
                ui.colored_label(p.muted, "Выбирает Chromium");
            },
        );
        return;
    }
    let hint = base["windowSize"]
        .as_array()
        .map(|size| format!("Из пресета · {} × {}", size[0], size[1]))
        .unwrap_or_else(|| "Системный".into());
    ui.horizontal(|ui| {
        let show_clear = !dimensions.is_empty();
        let button = if show_clear {
            35. + ui.spacing().item_spacing.x
        } else {
            0.
        };
        let width = ui.available_width() - button - 24.;
        let field = TextEdit::singleline(dimensions)
            .desired_width(width)
            .hint_text(theme::hint(p, hint));
        ui.add(controls::Field::new(field)).on_hover_text(
            "Ширина × высота. Если поле пустое, используется размер из пресета или системный.",
        );
        if show_clear && icons::button(ui, p, icons::Icon::Close).clicked() {
            dimensions.clear();
        }
    });
}

pub(super) fn pages(
    ui: &mut Ui,
    p: Palette,
    pages: &mut String,
    no_pages: bool,
    base: &Value,
    isolated: bool,
) -> bool {
    let mut open_picker = false;
    if no_pages {
        ui.colored_label(
            p.muted,
            if isolated {
                "В контейнере откроется пустая вкладка."
            } else {
                "При ручном запуске откроется страница из общих настроек."
            },
        );
        return false;
    }
    let list = base["startUrls"].as_array().filter(|urls| !urls.is_empty());
    let inherited = list.filter(|_| pages.trim().is_empty());
    let hint = match inherited {
        Some(urls) => format!(
            "Из пресета · {}\nВведите адреса по одному в строке",
            urls.len()
        ),
        None => "По одному адресу в строке".into(),
    };
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 18.),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().interact_size.y = 18.;
            ui.label(
                RichText::new("Стартовые страницы")
                    .font(theme::medium(ui, 13.))
                    .color(p.muted.lerp_to_gamma(p.text, 0.42)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, p, icons::Icon::Database)
                    .on_hover_text("Выбрать домены из GeoSite")
                    .clicked()
                {
                    open_picker = true;
                }
                if let Some(urls) = inherited {
                    if ui
                        .neon_link(
                            RichText::new("Изменить список из пресета")
                                .size(13.)
                                .color(p.accent),
                        )
                        .on_hover_text("Скопировать адреса в профиль. Пресет останется прежним.")
                        .clicked()
                    {
                        *pages = urls
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                }
            });
        },
    );
    ui.add_space(6. - ui.spacing().item_spacing.y);
    ui.add(controls::Field::new(
        TextEdit::multiline(pages)
            .id_salt("startup-pages")
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text(theme::hint(p, hint)),
    ));
    open_picker
}
