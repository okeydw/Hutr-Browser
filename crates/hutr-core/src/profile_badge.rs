use anyhow::{bail, ensure, Result};
use uuid::Uuid;

pub const PALETTE: [([u8; 3], &str); 10] = [
    ([104, 80, 207], "Индиго"),
    ([11, 130, 100], "Изумруд"),
    ([182, 91, 24], "Янтарь"),
    ([186, 55, 85], "Рубин"),
    ([48, 101, 193], "Сапфир"),
    ([142, 65, 182], "Аметист"),
    ([15, 122, 147], "Океан"),
    ([84, 121, 34], "Олива"),
    ([32, 32, 40], "Обсидиан"),
    ([72, 74, 86], "Графит"),
];

pub const ICONS: [(&str, &str); 12] = [
    ("globe", "Глобус"),
    ("shield", "Щит"),
    ("shopping", "Маркет"),
    ("wallet", "Кошелёк"),
    ("chat", "Соцсети"),
    ("briefcase", "Работа"),
    ("code", "Код"),
    ("megaphone", "Реклама"),
    ("game", "Игры"),
    ("key", "Ключ"),
    ("bot", "Бот"),
    ("star", "Звезда"),
];

pub const CUSTOM_PNG_PREFIX: &str = "data:image/png;base64,";

pub fn color(id: Uuid) -> [u8; 3] {
    PALETTE[id.as_bytes()[0] as usize % 8].0
}

pub fn color_with(id: Uuid, custom: Option<u8>) -> [u8; 3] {
    match custom {
        Some(idx) if (idx as usize) < PALETTE.len() => PALETTE[idx as usize].0,
        _ => color(id),
    }
}

pub fn validate_color(custom: Option<u8>) -> Result<()> {
    ensure!(
        custom.is_none_or(|idx| (idx as usize) < PALETTE.len()),
        "Неизвестный цвет иконки профиля"
    );
    Ok(())
}

pub fn normalize_icon(icon: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = icon.map(str::trim) else {
        return Ok(None);
    };
    if raw.is_empty() || raw == "initials" {
        return Ok(None);
    }
    if ICONS.iter().any(|(key, _)| *key == raw) {
        return Ok(Some(raw.to_owned()));
    }
    if let Some(payload) = raw.strip_prefix(CUSTOM_PNG_PREFIX) {
        ensure!(
            !payload.is_empty()
                && payload.len() <= 32768
                && payload
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')),
            "Некорректное изображение иконки профиля"
        );
        return Ok(Some(raw.to_owned()));
    }
    bail!("Неизвестная иконка профиля")
}

pub fn initials(name: &str) -> String {
    let mut parts = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty());
    let Some(first) = parts.next() else {
        return "H".into();
    };
    let mut letters = first.chars();
    let start = letters.next();
    let end = parts
        .next_back()
        .and_then(|s| s.chars().next())
        .or_else(|| letters.next());
    start
        .into_iter()
        .chain(end)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/profile_badge.rs"]
mod tests;
