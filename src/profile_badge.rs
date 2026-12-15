use uuid::Uuid;

pub fn color(id: Uuid) -> [u8; 3] {
    let colors = [
        [104, 80, 207],
        [11, 130, 100],
        [182, 91, 24],
        [186, 55, 85],
        [48, 101, 193],
        [142, 65, 182],
        [15, 122, 147],
        [84, 121, 34],
    ];
    colors[id.as_bytes()[0] as usize % colors.len()]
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
#[path = "../tests/unit/profile_badge.rs"]
mod tests;
