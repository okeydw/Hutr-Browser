use super::*;
use anyhow::{ensure, Context as _};

const TAGS: &[(&str, &str, &str)] = &[
    ("body", "Фон и текст", "background-color, color"),
    (".sidebar", "Боковая и верхняя панели", "background-color"),
    (
        ".card",
        "Карточки и разделители",
        "background-color, border-color, border-radius",
    ),
    (
        "dialog",
        "Диалоговые окна",
        "background-color, border-radius",
    ),
    ("button", "Кнопки", "background-color, border-radius"),
    (".primary", "Главные действия", "background-color, color"),
    (
        "input",
        "Поля и списки",
        "background-color, border-color, border-radius",
    ),
    (":focus", "Акцент и фокус", "color"),
    (":hover", "Наведение", "border-color"),
    (".selected", "Выбранные элементы", "background-color"),
    (".muted", "Подсказки", "color"),
    (".success", "Успех", "color"),
    (".error", "Ошибка", "color"),
];

fn color(value: &str) -> Result<Color32> {
    let raw = value.trim();
    if let Some(hex) = raw.strip_prefix('#') {
        ensure!(
            matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "Укажите цвет в виде #RGB, #RGBA, #RRGGBB или #RRGGBBAA"
        );
        let num = u32::from_str_radix(hex, 16)?;
        return Ok(match hex.len() {
            3 => Color32::from_rgb(
                ((num >> 8) * 17) as u8,
                (((num >> 4) & 15) * 17) as u8,
                ((num & 15) * 17) as u8,
            ),
            4 => Color32::from_rgba_unmultiplied(
                ((num >> 12) * 17) as u8,
                (((num >> 8) & 15) * 17) as u8,
                (((num >> 4) & 15) * 17) as u8,
                ((num & 15) * 17) as u8,
            ),
            6 => Color32::from_rgb((num >> 16) as u8, (num >> 8) as u8, num as u8),
            _ => Color32::from_rgba_unmultiplied(
                (num >> 24) as u8,
                (num >> 16) as u8,
                (num >> 8) as u8,
                num as u8,
            ),
        });
    }
    if let Some(inner) = raw
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<_> = inner.split(',').map(str::trim).collect();
        ensure!(parts.len() == 4, "Укажите цвет в виде rgba(r, g, b, a)");
        let r: u8 = parts[0].parse().context("Неверный канал R")?;
        let g: u8 = parts[1].parse().context("Неверный канал G")?;
        let b: u8 = parts[2].parse().context("Неверный канал B")?;
        let a: f32 = parts[3].parse().context("Неверный канал A")?;
        ensure!((0.0..=1.0).contains(&a), "Альфа должна быть от 0 до 1");
        return Ok(Color32::from_rgba_unmultiplied(
            r,
            g,
            b,
            (a * 255.0).round() as u8,
        ));
    }
    if let Some(inner) = raw.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<_> = inner.split(',').map(str::trim).collect();
        ensure!(parts.len() == 3, "Укажите цвет в виде rgb(r, g, b)");
        let r: u8 = parts[0].parse().context("Неверный канал R")?;
        let g: u8 = parts[1].parse().context("Неверный канал G")?;
        let b: u8 = parts[2].parse().context("Неверный канал B")?;
        return Ok(Color32::from_rgb(r, g, b));
    }
    anyhow::bail!("Укажите цвет в виде #RGB, #RGBA, #RRGGBB, #RRGGBBAA, rgb() или rgba()")
}

pub(super) const ARCTIC_GLASS_CSS: &str = ":root { --bg: #070b11; --side: #080d14b8; --panel: #0c141eb8; --line: #3cc7d033; --text: #dae3ef; --muted: #8ea3b8; --acc: #3cc7d0; --soft: #3cc7d029; --field: #080e16cc; --btn: #101b28c4; --primary: #1a8f98; }\nbody { background-color: var(--bg); color: var(--text); }\n.sidebar { background-color: var(--side); }\n.card { background-color: var(--panel); border-color: var(--line); border-radius: 12px; }\ndialog { background-color: #0b121cf0; border-radius: 10px; }\nbutton { background-color: var(--btn); border-radius: 8px; }\n.primary { background-color: var(--primary); color: #f2fbff; }\ninput { background-color: var(--field); border-color: #3cc7d044; border-radius: 8px; }\n:focus { color: var(--acc); }\n:hover { border-color: #3cc7d088; }\n.selected { background-color: var(--soft); }\n.muted { color: var(--muted); }\n.success { color: #5ee3b3; }\n.error { color: #ff7c93; }";

fn change(p: &mut Palette, tag: &str, key: &str, value: &str) -> Result<()> {
    let radius = || -> Result<u8> {
        let raw = if value == "0" {
            "0"
        } else {
            value.strip_suffix("px").unwrap_or("")
        };
        raw.parse::<u8>()
            .ok()
            .filter(|v| *v <= 24)
            .context("Радиус от 0px до 24px")
    };
    let key = if key == "background" {
        "background-color"
    } else {
        key
    };
    match (tag, key) {
        ("body", "background-color") => p.base = color(value)?,
        ("body", "color") => p.text = color(value)?,
        (".sidebar", "background-color") => p.side = color(value)?,
        (".card", "background-color") => p.panel = color(value)?,
        (".card", "border-color") => p.line = color(value)?,
        (".card", "border-radius") => p.card_radius = radius()?,
        ("dialog", "background-color") => p.dialog = Some(color(value)?),
        ("dialog", "border-radius") => p.dialog_radius = radius()?,
        ("button", "background-color") => p.secondary = color(value)?,
        ("button", "border-radius") => p.button_radius = radius()?,
        (".primary", "background-color") => p.primary = color(value)?,
        (".primary", "color") => p.primary_text = color(value)?,
        ("input", "background-color") => p.field = color(value)?,
        ("input", "border-color") => p.border = color(value)?,
        ("input", "border-radius") => p.input_radius = radius()?,
        (":focus", "color") => {
            p.accent = color(value)?;
            p.neon = p.accent;
        }
        (":hover", "border-color") => p.hover = color(value)?,
        (".selected", "background-color") => p.soft = color(value)?,
        (".muted", "color") => p.muted = color(value)?,
        (".success", "color") => p.green = color(value)?,
        (".error", "color") => p.red = color(value)?,
        _ => anyhow::bail!("Свойство «{key}» не поддерживается для {tag}"),
    }
    Ok(())
}

pub(super) fn parse(text: &str, light: bool) -> Result<Palette> {
    read_style(text, light, None)
}

fn formatted(text: &str, light: bool) -> Result<String> {
    let mut output = String::new();
    read_style(text, light, Some(&mut output))?;
    let output = output.trim_end();
    ensure!(
        output.len() <= 16384,
        "После форматирования стиль превысит 16 КБ"
    );
    Ok(output.to_owned())
}

fn resolve_vars(text: &str) -> (String, std::collections::HashMap<String, String>) {
    let mut vars = std::collections::HashMap::new();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(":root") {
        let before = &rest[..pos];
        let after = &rest[pos + 5..];
        let after_trim = after.trim_start();
        if let Some(body_start) = after_trim.strip_prefix('{') {
            if let Some((body, tail)) = body_start.split_once('}') {
                out.push_str(before);
                for decl in body.split(';') {
                    if let Some((k, v)) = decl.split_once(':') {
                        let key = k.trim();
                        if key.starts_with("--") {
                            vars.insert(key.to_owned(), v.trim().to_owned());
                        }
                    }
                }
                rest = tail;
                continue;
            }
        }
        out.push_str(&rest[..pos + 5]);
        rest = after;
    }
    out.push_str(rest);
    if vars.is_empty() {
        return (out, vars);
    }
    let mut resolved = String::with_capacity(out.len());
    let mut cur = out.as_str();
    while let Some(idx) = cur.find("var(") {
        resolved.push_str(&cur[..idx]);
        let after = &cur[idx + 4..];
        if let Some(end) = after.find(')') {
            let inner = after[..end].trim();
            let (name, fallback) = match inner.split_once(',') {
                Some((n, f)) => (n.trim(), Some(f.trim())),
                None => (inner, None),
            };
            if let Some(val) = vars.get(name) {
                resolved.push_str(val);
            } else if let Some(fb) = fallback {
                resolved.push_str(fb);
            } else {
                resolved.push_str(&cur[idx..idx + 4 + end + 1]);
            }
            cur = &after[end + 1..];
        } else {
            resolved.push_str(&cur[idx..]);
            cur = "";
        }
    }
    resolved.push_str(cur);
    (resolved, vars)
}

fn read_style(text: &str, light: bool, mut output: Option<&mut String>) -> Result<Palette> {
    ensure!(text.len() <= 16384, "Предел стиля — 16 КБ");
    let (expanded, _vars) = if output.is_some() {
        (text.to_owned(), std::collections::HashMap::new())
    } else {
        resolve_vars(text)
    };
    let text = expanded.as_str();
    let mut p = Palette::new(light);
    let mut rest = text.trim_start();
    let line = |s: &str| {
        text[..text.len() - s.len()]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1
    };
    while !rest.is_empty() {
        let start = line(rest);
        if let Some(comment) = rest.strip_prefix("/*") {
            let (body, next) = comment
                .split_once("*/")
                .with_context(|| format!("Строка {start} · комментарий не закрыт"))?;
            if let Some(out) = output.as_deref_mut() {
                out.push_str(&format!("/*{body}*/\n"));
            }
            rest = next.trim_start();
            continue;
        }
        let (selectors, tail) = rest
            .split_once('{')
            .with_context(|| format!("Строка {start} · ожидается открывающая скобка"))?;
        let (body, next) = tail
            .split_once('}')
            .with_context(|| format!("Строка {start} · блок не закрыт"))?;
        let tags = selectors.split(',').map(str::trim).collect::<Vec<_>>();
        ensure!(
            tags.len() <= TAGS.len(),
            "Строка {start} · слишком много селекторов"
        );
        for t in &tags {
            ensure!(
                TAGS.iter().any(|row| row.0 == *t),
                "Строка {start} · неизвестный селектор «{t}»"
            );
        }
        if let Some(out) = output.as_deref_mut() {
            out.push_str(&tags.join(", "));
            out.push_str(" {\n");
        }
        let mut row = start + selectors.matches('\n').count();
        for part in body.split(';') {
            let at = row
                + part[..part.len() - part.trim_start().len()]
                    .matches('\n')
                    .count();
            row += part.matches('\n').count();
            if part.trim().is_empty() {
                continue;
            }
            let (key, value) = part
                .split_once(':')
                .with_context(|| format!("Строка {at} · ожидается свойство и значение"))?;
            for t in &tags {
                change(&mut p, t, key.trim(), value.trim())
                    .map_err(|e| anyhow::anyhow!("Строка {at} · {e}"))?;
            }
            if let Some(out) = output.as_deref_mut() {
                out.push_str(&format!("    {}: {};\n", key.trim(), value.trim()));
            }
        }
        if let Some(out) = output.as_deref_mut() {
            out.push_str("}\n\n");
        }
        rest = next.trim_start();
    }
    Ok(p)
}

#[derive(Default)]
pub(super) struct Designer {
    pub tab: usize,
    pub live: bool,
    pub expanded: bool,
    draft: [Option<String>; 2],
    cache: Option<(String, Palette)>,
}

fn builtin(light: bool) -> String {
    let p = Palette::new(light);
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let rules = [
        format!(
            "body {{ background-color: {}; color: {}; }}",
            hex(p.base),
            hex(p.text)
        ),
        format!(".sidebar {{ background-color: {}; }}", hex(p.side)),
        format!(
            ".card {{ background-color: {}; border-color: {}; border-radius: {}px; }}",
            hex(p.panel),
            hex(p.line),
            p.card_radius
        ),
        format!("dialog {{ border-radius: {}px; }}", p.dialog_radius),
        format!(
            "button {{ background-color: {}; border-radius: {}px; }}",
            hex(p.secondary),
            p.button_radius
        ),
        format!(
            ".primary {{ background-color: {}; color: {}; }}",
            hex(p.primary),
            hex(p.primary_text)
        ),
        format!(
            "input {{ background-color: {}; border-color: {}; border-radius: {}px; }}",
            hex(p.field),
            hex(p.border),
            p.input_radius
        ),
        format!(":focus {{ color: {}; }}", hex(p.accent)),
        format!(":hover {{ border-color: {}; }}", hex(p.hover)),
        format!(".selected {{ background-color: {}; }}", hex(p.soft)),
        format!(".muted {{ color: {}; }}", hex(p.muted)),
        format!(".success {{ color: {}; }}", hex(p.green)),
        format!(".error {{ color: {}; }}", hex(p.red)),
    ]
    .join("\n");
    formatted(&rules, light).unwrap_or(rules)
}

fn css_galley(ui: &Ui, p: Palette, source: &str, width: f32) -> Arc<Galley> {
    let mut layout = text::LayoutJob::default();
    let mut ink = p.neon;
    let mut in_rule = false;
    let mut in_comment = false;
    for token in source.split_inclusive(['{', '}', ':', ';', '\n', '/']) {
        let suffix = token.chars().last().unwrap_or_default();
        if !in_rule && token.trim() == "/" {
            in_comment = true;
        }
        layout.append(
            token,
            0.,
            TextFormat {
                font_id: FontId::monospace(15.),
                color: if in_comment { p.muted } else { ink },
                ..Default::default()
            },
        );
        if in_comment {
            in_comment = !token.ends_with("*/");
            continue;
        }
        match suffix {
            '{' => {
                in_rule = true;
                ink = p.text;
            }
            '}' => {
                in_rule = false;
                ink = p.neon;
            }
            ':' if in_rule => ink = p.green,
            ';' if in_rule => ink = p.text,
            _ => {}
        }
    }
    layout.wrap.max_width = width;
    ui.fonts(|fonts| fonts.layout_job(layout))
}

impl Designer {
    pub fn sample(&self, prefs: &Preferences) -> Option<Palette> {
        let style = self.draft[prefs.light as usize].as_ref()?;
        parse(style, prefs.light).ok()
    }

    pub fn reset(&mut self, prefs: &mut Preferences) {
        self.live = false;
        let i = prefs.light as usize;
        prefs.styles[i].clear();
        self.draft[i] = None;
    }

    pub fn palette(&mut self, prefs: &Preferences) -> Palette {
        let saved = &prefs.styles[prefs.light as usize];
        if let Some((source, p)) = &self.cache {
            if source == saved && p.light == prefs.light {
                return *p;
            }
        }
        let p = parse(saved, prefs.light).unwrap_or_else(|_| Palette::new(prefs.light));
        self.cache = Some((saved.clone(), p));
        p
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        prefs: &mut Preferences,
        background: &background::Background,
    ) {
        let index = p.light as usize;
        let saved = &mut prefs.styles[index];
        let default = builtin(p.light);
        let current = if saved.is_empty() {
            default.clone()
        } else {
            saved.clone()
        };
        let draft = self.draft[index].get_or_insert_with(|| current.clone());
        let example = if p.light {
            ".primary { background-color: #186657; }\n:focus { color: #116258; }\n.selected { background-color: #cff5ea; }"
        } else {
            ".primary { background-color: #126858; }\n:focus { color: #72dfc4; }\n.selected { background-color: #143832; }"
        };
        let validity = parse(draft, p.light);
        if !self.expanded {
            ui.horizontal_wrapped(|ui| {
                heading(ui, "Предпросмотр", 18.);
                controls::check(ui, &mut self.live, "Показать во всём окне");
            });
            preview(
                ui,
                validity.as_ref().copied().unwrap_or(p),
                background,
                prefs.dim,
                false,
            );
        }
        let mut format_error = None;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(p.muted, "Пресеты:");
            for (preset_name, css) in [
                ("По умолчанию", default.as_str()),
                ("Ледяное стекло", ARCTIC_GLASS_CSS),
                (
                    "Обсидиан Чёрный",
                    ":root { --bg: #050507; --panel: #0f0f13; --line: #22222a; --acc: #e6e6f0; }\nbody { background-color: var(--bg); color: #f2f2f5; }\n.sidebar { background-color: #08080b; }\n.card { background-color: var(--panel); border-color: var(--line); border-radius: 10px; }\ninput { background-color: #0b0b0e; border-color: var(--line); }\n.primary { background-color: #24242e; color: #ffffff; }\n:focus { color: var(--acc); }\n.selected { background-color: #1c1c24; }",
                ),
                (
                    "Минимализм Mimic",
                    ":root { --bg: #0f1115; --panel: #171a21; --line: #272c36; --acc: #4f8cff; }\nbody { background-color: var(--bg); color: #e6ebf5; }\n.sidebar { background-color: #13161c; }\n.card { background-color: var(--panel); border-color: var(--line); border-radius: 10px; }\ninput { background-color: #11141a; border-color: var(--line); }\n.primary { background-color: var(--acc); color: #ffffff; }\n:focus { color: var(--acc); }\n.selected { background-color: #1d273b; }",
                ),
                (
                    "Киберпанк",
                    ":root { --bg: #090611; --panel: #140f24; --line: #342159; --neon: #00f0ff; --pink: #ff2e88; }\nbody { background-color: var(--bg); color: #f2f7ff; }\n.sidebar { background-color: #0d081a; }\n.card { background-color: var(--panel); border-color: var(--line); border-radius: 8px; }\n.primary { background-color: var(--pink); color: #ffffff; }\n:focus { color: var(--neon); }\n.selected { background-color: #20163b; }",
                ),
                (
                    "Океан",
                    ":root { --bg: #07131a; --panel: #0e202b; --line: #1d3c4d; --acc: #2ec4b6; }\nbody { background-color: var(--bg); color: #e3f5f8; }\n.sidebar { background-color: #091720; }\n.card { background-color: var(--panel); border-color: var(--line); border-radius: 12px; }\n.primary { background-color: #148078; color: #ffffff; }\n:focus { color: var(--acc); }\n.selected { background-color: #12363e; }",
                ),
            ] {
                if ui.neon_button(preset_name).clicked() {
                    *draft = css.to_owned();
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            heading(
                ui,
                if p.light {
                    "Светлая тема"
                } else {
                    "Тёмная тема"
                },
                18.,
            );
            if ui
                .neon_button(if self.expanded {
                    "Свернуть редактор"
                } else {
                    "Развернуть редактор"
                })
                .clicked()
            {
                self.expanded = !self.expanded;
            }
            if ui.neon_button("Форматировать").clicked() {
                match formatted(draft, p.light) {
                    Ok(css) => *draft = css,
                    Err(error) => format_error = Some(error.to_string()),
                }
            }
            if ui.neon_button("Вставить пример").clicked() {
                if !draft.is_empty() {
                    draft.push_str("\n\n");
                }
                draft.push_str(&formatted(example, p.light).unwrap_or_else(|_| example.to_owned()));
            }
            if ui.neon_button("Отменить правки").clicked() {
                draft.clone_from(&current);
            }
            if ui.neon_button("Сбросить стиль").clicked() {
                draft.clone_from(&default);
                saved.clear();
                self.live = false;
            }
        });
        let dirty = *draft != current;
        let parsed = parse(draft, p.light);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(dirty && parsed.is_ok(), |ui| {
                    action(ui, "Применить стиль", p)
                })
                .inner
                .clicked()
                || dirty && parsed.is_ok() && super::save_shortcut(ui)
            {
                saved.clone_from(draft);
                self.live = false;
            }
            if let Some(error) = format_error.or_else(|| parsed.err().map(|e| e.to_string())) {
                ui.colored_label(p.red, error);
            } else {
                let status = if *draft == default && saved.is_empty() {
                    "Стиль по умолчанию"
                } else if draft == saved {
                    "Стиль применён"
                } else {
                    "Есть несохранённые изменения"
                };
                ui.colored_label(
                    p.muted,
                    format!(
                        "{status}    ·    Строки: {}    ·    Ctrl+S",
                        draft.lines().count()
                    ),
                );
            }
        });
        let height = if self.expanded {
            (ui.available_height() - 4.).max(180.)
        } else {
            (ui.ctx().screen_rect().height() * 0.55).max(340.)
        };
        Frame::new()
            .fill(p.field)
            .corner_radius(p.input_radius)
            .stroke(Stroke::new(1_f32, p.border))
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical()
                    .id_salt(("css-editor", index))
                    .auto_shrink([false, false])
                    .min_scrolled_height(height - 30.)
                    .max_height(height - 30.)
                    .show(ui, |ui| {
                        let mut layouter =
                            |ui: &Ui, value: &str, width: f32| css_galley(ui, p, value, width);
                        let edit = TextEdit::multiline(draft)
                            .code_editor()
                            .font(FontId::monospace(15.))
                            .id_salt(("style", index))
                            .frame(false)
                            .margin(Margin::ZERO)
                            .desired_rows(((height - 30.) / 17.) as usize)
                            .desired_width(f32::INFINITY)
                            .layouter(&mut layouter)
                            .hint_text(theme::hint(p, example));
                        ui.horizontal_top(|ui| {
                            let left = ui.cursor().left();
                            ui.add_space(44.);
                            let output = edit.show(ui);
                            let mut number = 1;
                            let mut first = true;
                            for row in &output.galley.rows {
                                let y = output.galley_pos.y + row.rect.center().y;
                                if first && ui.clip_rect().expand(12.).y_range().contains(y) {
                                    ui.painter().text(
                                        pos2(left + 30., y),
                                        Align2::RIGHT_CENTER,
                                        number.to_string(),
                                        FontId::monospace(13.),
                                        p.muted,
                                    );
                                }
                                first = row.ends_with_newline;
                                number += usize::from(first);
                            }
                        });
                    });
            });
        if self.expanded {
            return;
        }
        ui.colored_label(
            p.muted,
            "Цвета в HEX, радиусы от 0px до 24px. Ctrl+Shift+0 сбрасывает стиль текущей темы.",
        );
        ui.separator();
        heading(ui, "Селекторы и свойства", 18.);
        ui.colored_label(
            p.muted,
            "Нажмите на селектор, чтобы добавить правило в конец стиля.",
        );
        for &(tag, label, keys) in TAGS {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(
                        GlowButton::new(RichText::new(tag).monospace().color(p.accent))
                            .min_size(vec2(108., 36.)),
                    )
                    .clicked()
                {
                    let key = keys.split(',').next().unwrap();
                    let c = match tag {
                        "body" => p.base,
                        ".sidebar" => p.side,
                        ".card" => p.panel,
                        "dialog" => p.dialog.unwrap_or(p.panel),
                        "button" => p.secondary,
                        ".primary" => p.primary,
                        "input" => p.field,
                        ":hover" => p.hover,
                        ".selected" => p.soft,
                        ".muted" => p.muted,
                        ".success" => p.green,
                        ".error" => p.red,
                        _ => p.accent,
                    };
                    if !draft.is_empty() {
                        draft.push('\n');
                    }
                    if c.a() < 255 {
                        draft.push_str(&format!(
                            "{tag} {{\n    {key}: #{:02x}{:02x}{:02x}{:02x};\n}}",
                            c.r(),
                            c.g(),
                            c.b(),
                            c.a()
                        ));
                    } else {
                        draft.push_str(&format!(
                            "{tag} {{\n    {key}: #{:02x}{:02x}{:02x};\n}}",
                            c.r(),
                            c.g(),
                            c.b()
                        ));
                    }
                }
                ui.label(label);
                ui.colored_label(p.muted, keys);
            });
        }
    }
}

pub(super) fn preview(ui: &mut Ui, p: Palette, bg: &background::Background, dim: u8, draft: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 164.), Sense::hover());
    let painter = ui.painter_at(r);
    let nav = Rect::from_min_size(
        r.min,
        vec2(if r.width() > 560. { 134. } else { 104. }, r.height()),
    );
    let content = Rect::from_min_max(nav.right_top(), r.max);
    painter.rect_filled(r, 6, p.base);
    bg.paint_image(ui, r, dim, p.base, draft);
    painter.rect_filled(nav, 5, p.side);
    painter.rect_filled(
        Rect::from_min_size(nav.min + vec2(8., 12.), vec2(nav.width() - 16., 33.)),
        p.button_radius,
        p.soft,
    );
    let label = |at: Pos2, text: &str, ink: Color32, size: f32| {
        painter.text(
            at,
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(size),
            ink,
        );
    };
    for (i, title) in ["Профили", "Пресеты", "Настройки"].iter().enumerate()
    {
        label(
            nav.min + vec2(16., 28. + i as f32 * 38.),
            title,
            if i == 0 { p.accent } else { p.muted },
            13.,
        );
    }
    let field = Rect::from_min_size(
        content.min + vec2(16., 15.),
        vec2((content.width() - 32.).min(255.), 31.),
    );
    painter.rect(
        field,
        p.input_radius,
        p.field,
        Stroke::new(1_f32, p.border),
        StrokeKind::Inside,
    );
    label(
        field.left_center() + vec2(10., 0.),
        "Поиск по профилям",
        p.muted,
        13.,
    );
    let card = Rect::from_min_size(
        content.min + vec2(16., 61.),
        vec2((content.width() - 32.).min(440.), 77.),
    );
    painter.rect(
        card,
        p.card_radius,
        p.panel,
        Stroke::new(1_f32, p.line),
        StrokeKind::Inside,
    );
    label(card.min + vec2(16., 22.), "Рабочая почта", p.text, 15.);
    label(card.min + vec2(16., 51.), "Доступно", p.green, 13.);
    let button = Rect::from_center_size(card.right_center() - vec2(72., 0.), vec2(112., 35.));
    painter.rect_filled(button, p.button_radius, p.primary);
    painter.text(
        button.center(),
        Align2::CENTER_CENTER,
        "Запустить",
        FontId::proportional(14.),
        p.primary_text,
    );
    painter.rect_stroke(r, 6, Stroke::new(1_f32, p.line), StrokeKind::Inside);
}

#[cfg(test)]
#[path = "../../../tests/unit/style.rs"]
mod tests;
