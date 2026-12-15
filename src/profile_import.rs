use crate::{
    model::{Config, Profile, ProfileSettings},
    organization::Details,
    storage::{Store, desk},
};
use anyhow::{Context, Result, bail, ensure};
use calamine::{Reader, Xlsx};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
    path::Path,
};
use uuid::Uuid;

const MAX: u64 = 4 * 1024 * 1024;
pub(crate) struct Row {
    pub profile: Profile,
    pub details: Details,
    pub label: String,
    line: usize,
}

fn spreadsheet(data: &[u8]) -> Result<Vec<Vec<String>>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    ensure!(archive.len() <= 256, "В книге слишком много файлов");
    let mut size = 0u64;
    for i in 0..archive.len() {
        size = size.saturating_add(archive.by_index_raw(i)?.size());
        ensure!(size <= 16 * 1024 * 1024, "Распакованная книга больше 16 МБ");
    }
    let mut book = Xlsx::new(Cursor::new(data))?;
    let name = book.sheet_names().first().context("Нет листов")?.clone();
    let mut reader = book.worksheet_cells_reader(&name)?;
    let mut rows: Vec<Vec<String>> = vec![];
    let mut bytes = 0;
    while let Some(cell) = reader.next_cell()? {
        let (r, c) = cell.get_position();
        ensure!(
            r <= 500 && c < 6,
            "Используйте первые 6 колонок и не более 500 профилей"
        );
        let text = calamine::Data::from(cell.get_value().clone()).to_string();
        bytes += text.len();
        ensure!(bytes <= MAX as usize, "Слишком много текста в книге");
        rows.resize_with(rows.len().max(r as usize + 1), Vec::new);
        let row = &mut rows[r as usize];
        row.resize(row.len().max(c as usize + 1), String::new());
        row[c as usize] = text;
    }
    Ok(rows)
}

pub(crate) fn file(path: &Path) -> Result<Vec<Row>> {
    let mut bytes = Vec::new();
    let f = std::fs::File::open(path)?;
    ensure!(f.metadata()?.is_file(), "Выберите файл");
    f.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX as usize, "Файл больше 4 МБ");
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == "xlsx" {
        return parse(spreadsheet(&bytes)?, true);
    }
    ensure!(
        matches!(ext.as_str(), "csv" | "txt" | "tsv"),
        "Поддерживаются TXT, CSV, TSV и XLSX"
    );
    text(
        std::str::from_utf8(&bytes).context("Сохраните файл в UTF-8")?,
        ext == "txt",
    )
}

pub(crate) fn text(input: &str, plain: bool) -> Result<Vec<Row>> {
    ensure!(input.len() <= MAX as usize, "Текст больше 4 МБ");
    let input = input.trim_start_matches('\u{feff}');
    if plain {
        return parse(
            input
                .lines()
                .take(502)
                .map(|name| vec![name.to_owned()])
                .collect(),
            false,
        );
    }
    let head = input
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let mut quoted = false;
    let mut sep = b',';
    for byte in head.bytes() {
        if byte == b'"' {
            quoted = !quoted;
        }
        if !quoted && matches!(byte, b'\t' | b';' | b',') {
            sep = byte;
            break;
        }
    }
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(sep)
        .has_headers(false)
        .flexible(true)
        .from_reader(input.as_bytes());
    let mut rows = vec![];
    for record in reader.records().take(502) {
        let record = record?;
        ensure!(record.len() <= 6, "В таблице больше 6 полей");
        rows.push(record.iter().map(str::to_owned).collect());
    }
    parse(rows, true)
}

fn parse(rows: Vec<Vec<String>>, mut first: bool) -> Result<Vec<Row>> {
    ensure!(rows.len() <= 501, "Не более 500 профилей");
    let mut output = vec![];
    let mut mapping = vec![0, 1, 2, 3, 4, 5];
    let mut names = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        if row.iter().all(|v| v.trim().is_empty()) {
            continue;
        }
        let line = i + 1;
        if first {
            first = false;
            let fields: Vec<_> = row
                .iter()
                .map(|s| match s.trim().to_lowercase().as_str() {
                    "name" | "имя" | "название" => 0,
                    "folder" | "папка" => 1,
                    "tags" | "метки" | "теги" => 2,
                    "note" | "заметка" => 3,
                    "url" | "стартовая страница" => 4,
                    "status" | "статус" => 5,
                    _ => 6,
                })
                .collect();
            if fields.contains(&0) && (fields[0] == 0 || fields.iter().all(|&field| field < 6)) {
                ensure!(
                    !fields.contains(&6)
                        && fields.iter().collect::<BTreeSet<_>>().len() == fields.len(),
                    "Проверьте заголовки таблицы. Есть неизвестные или повторяющиеся поля"
                );
                mapping = fields;
                continue;
            }
        }
        ensure!(
            row.len() <= mapping.len(),
            "Строка {line} длиннее заголовка"
        );
        let mut values = [""; 6];
        for (v, &index) in row.iter().zip(&mapping) {
            values[index] = v.trim();
        }
        let [name, folder, tags, note, url, status] = values;
        ensure!(
            !name.is_empty() && name.chars().count() <= 120 && !name.chars().any(char::is_control),
            "Строка {line} — укажите имя до 120 символов"
        );
        ensure!(
            names.insert(name.to_lowercase()),
            "Строка {line} — повтор имени"
        );
        ensure!(
            status.chars().count() <= 40 && !status.chars().any(char::is_control),
            "Строка {line} — неверный статус"
        );
        let details = Details {
            folder: folder.into(),
            tags: tags.split([',', '|']).map(str::to_owned).collect(),
            note: note.into(),
            pinned: false,
        }
        .normalized()
        .map_err(|e| anyhow::anyhow!("Строка {line} — {e}"))?;
        let settings = ProfileSettings {
            start_urls: (!url.is_empty()).then(|| vec![url.into()]),
            ..Default::default()
        };
        settings
            .validate()
            .map_err(|e| anyhow::anyhow!("Строка {line} — {e}"))?;
        output.push(Row {
            profile: Profile {
                name: name.into(),
                preset_id: None,
                settings,
            },
            details,
            label: status.into(),
            line,
        });
    }
    ensure!(
        !output.is_empty() && output.len() <= 500,
        "Ожидается от 1 до 500 профилей"
    );
    Ok(output)
}

pub(crate) fn check(rows: &[Row], config: &Config) -> Result<()> {
    let names: BTreeSet<_> = config
        .profiles
        .values()
        .map(|p| p.name.trim().to_lowercase())
        .collect();
    for row in rows {
        if names.contains(&row.profile.name.to_lowercase()) {
            bail!(
                "Строка {} — такое имя уже есть в профилях или архиве",
                row.line
            );
        }
    }
    Ok(())
}

pub(crate) fn save(store: &Store, rows: &[Row]) -> Result<()> {
    store.update_with_details(|config, db| {
        check(rows, config)?;
        for row in rows {
            let id = Uuid::new_v4();
            config.profiles.insert(id, row.profile.clone());
            row.details.write(db, id)?;
            if !row.label.is_empty() {
                db.execute(
                    "INSERT INTO profile_work(id,label,color) VALUES(?1,?2,0)",
                    rusqlite::params![id.to_string(), row.label],
                )?;
            }
            desk::log(db, id, "Импорт профиля", None)?;
        }
        Ok(())
    })
}

#[cfg(test)]
#[path = "../tests/unit/profile_import.rs"]
mod profile_import_tests;
