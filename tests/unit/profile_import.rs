use super::*;
use serde_json::json;
use std::{fs, io::Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn write_workbook(path: &Path, rows: &str) -> Result<()> {
    let mut zip = ZipWriter::new(fs::File::create(path)?);
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
            <sheetData>{rows}</sheetData>
        </worksheet>"#
    );
    for (name, xml) in [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
            <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
            <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
            <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
        </Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
        </Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
            xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
            <sheets><sheet name="Профили" sheetId="1" r:id="rId1"/></sheets>
        </workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
        </Relationships>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet.as_str()),
    ] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(xml.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

#[test]
fn xlsx_preserves_empty_cells_and_skipped_rows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profiles.xlsx");
    write_workbook(
        &path,
        r#"<row r="1">
            <c r="A1" t="inlineStr"><is><t>name</t></is></c>
            <c r="B1" t="inlineStr"><is><t>note</t></is></c>
            <c r="C1" t="inlineStr"><is><t>url</t></is></c>
        </row>
        <row r="3">
            <c r="A3" t="inlineStr"><is><t>Тест &amp; Демо</t></is></c>
            <c r="C3" t="inlineStr"><is><t>https://example.test/</t></is></c>
        </row>"#,
    )?;
    let rows = file(&path)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].line, 3);
    assert_eq!(rows[0].profile.name, "Тест & Демо");
    assert_eq!(rows[0].details, Details::default());
    assert_eq!(
        rows[0].profile.settings.start_urls.as_ref().unwrap(),
        &["https://example.test/"]
    );
    Ok(())
}

#[test]
fn xlsx_rejects_out_of_range_cells_and_broken_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profiles.xlsx");
    for (row, column) in [(502, "A"), (2, "G")] {
        write_workbook(
            &path,
            &format!(
                r#"<row r="1"><c r="A1"><v>1</v></c></row>
                <row r="{row}"><c r="{column}{row}"><v>2</v></c></row>"#
            ),
        )?;
        let err = file(&path).err().context("Принята ячейка вне таблицы")?;
        assert!(err.to_string().contains("500"), "{err}");
    }
    fs::write(&path, "name\nDemo")?;
    assert!(file(&path).is_err());
    Ok(())
}

#[test]
fn csv_persists_reordered_fields_status_and_history_after_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profiles.CSV");
    fs::write(
        &path,
        concat!(
            "\u{feff}Статус;Название;Папка;Метки;Заметка;Стартовая страница\r\n",
            " Готов ; Альфа ; Работа ;Сайт|сайт, API;\"Раз; два\r\nТри\";https://example.test/\r\n",
            ";Бета;;;;\r\n"
        ),
    )?;
    let rows = file(&path)?;
    let db = dir.path().join("profiles.db");
    let store = Store::open(&db)?;
    let changes = store.changes();
    save(&store, &rows)?;
    assert!(changes.has_changed()?);
    drop(store);
    let reopened = Store::open(&db)?;
    let (config, panel) = reopened.panel_snapshot()?;
    assert_eq!(config.profiles.len(), 2);
    for (id, profile) in &config.profiles {
        let item = &panel["profiles"][id.to_string()];
        let events = reopened.profile_log(*id)?;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].1, "Импорт профиля");
        match profile.name.as_str() {
            "Альфа" => {
                assert_eq!(
                    item["organization"],
                    json!({
                        "folder": "Работа", "tags": ["Сайт", "API"],
                        "note": "Раз; два\nТри", "pinned": false
                    })
                );
                assert_eq!(item["workStatus"], json!({"label": "Готов", "color": 0}));
                assert_eq!(
                    item["settings"]["startUrls"],
                    json!(["https://example.test/"])
                );
            }
            "Бета" => {
                assert!(item.get("workStatus").is_none());
                assert!(profile.settings.start_urls.is_none());
            }
            name => panic!("Неожиданное имя {name}"),
        }
    }
    Ok(())
}

#[test]
fn txt_preserves_delimiters_and_tsv_maps_columns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profiles.txt");
    fs::write(&path, "\u{feff}Имя\r\n  Один, два; три  \r\n\r\nЧетыре")?;
    let rows = file(&path)?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].profile.name, "Имя");
    assert_eq!(rows[1].profile.name, "Один, два; три");
    assert_eq!(rows[2].profile.name, "Четыре");
    let path = dir.path().join("profiles.tsv");
    fs::write(&path, "folder\tname\tnote\nАрхив\tДемо\tРаз, два; три")?;
    let rows = file(&path)?;
    assert_eq!(rows[0].profile.name, "Демо");
    assert_eq!(rows[0].details.folder, "Архив");
    assert_eq!(rows[0].details.note, "Раз, два; три");
    Ok(())
}

#[test]
fn csv_delimiter_ignores_quoted_semicolons_without_headers() -> Result<()> {
    let rows = text("\"Один; два\",Папка,\"А,Б\",\"Раз, два\"", false)?;
    assert_eq!(rows[0].profile.name, "Один; два");
    assert_eq!(rows[0].details.folder, "Папка");
    assert_eq!(rows[0].details.tags, ["А", "Б"]);
    assert_eq!(rows[0].details.note, "Раз, два");
    Ok(())
}

#[test]
fn import_rejects_bad_encoding_unsupported_extensions_and_oversized_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("profiles.csv");
    fs::write(&path, [0xff, 0xfe, b'A', 0])?;
    let err = file(&path).err().context("Принята неверная кодировка")?;
    assert!(err.to_string().contains("UTF-8"), "{err}");
    let mut input = " ".repeat(4 * 1024 * 1024 - 1);
    input.push('A');
    fs::write(&path, &input)?;
    assert_eq!(file(&path)?[0].profile.name, "A");
    input.push('B');
    fs::write(&path, &input)?;
    assert!(file(&path).is_err());
    assert!(text(&input, true).is_err());
    let path = path.with_extension("xml");
    fs::write(&path, "name\nAlpha")?;
    assert!(file(&path).is_err());
    Ok(())
}

#[test]
fn invalid_urls_reject_the_batch_and_identify_the_row() -> Result<()> {
    for url in [
        "relative/path",
        "file:///demo",
        "https://demo@example.test/",
        "ftp://example.test/",
    ] {
        let input = format!("name,url\nОдин,https://example.test/\nДва,{url}");
        let err = text(&input, false).err().context("Принят неверный URL")?;
        assert!(err.to_string().contains("Строка 3"), "{err}");
    }
    Ok(())
}

#[test]
fn rejects_duplicate_names_invalid_columns_and_excess_rows() -> Result<()> {
    for input in [
        "name\nАльфа\n альФА ",
        "name,Имя\nA,B",
        "name,extra\nA,B",
        "name,note\nA,B,C",
        "a,b,c,d,e,f,g",
        "name,folder\n ,A",
        " \n\n",
    ] {
        assert!(text(input, false).is_err(), "{input}");
    }
    let mut input = String::from("name\n");
    for index in 1..=500 {
        input.push_str(&format!("Профиль {index}\n"));
    }
    assert_eq!(text(&input, false)?.len(), 500);
    input.push_str("Лишний");
    assert!(text(&input, false).is_err());
    Ok(())
}

#[test]
fn save_rechecks_active_and_archived_names_after_preview() -> Result<()> {
    let store = Store::open(Path::new(":memory:"))?;
    let rows = text("Новый\n АЛЬФА ", true)?;
    check(&rows, &store.snapshot()?)?;
    save(&store, &text("Альфа", true)?)?;
    for archived in [false, true] {
        if archived {
            store.update(|config| {
                let id = *config.profiles.keys().next().unwrap();
                config.archived_at.insert(id, 1);
                Ok(())
            })?;
        }
        let (config, panel) = store.panel_snapshot()?;
        let changes = store.changes();
        assert!(check(&rows, &config).is_err());
        assert!(save(&store, &rows).is_err());
        assert_eq!(store.panel_snapshot()?.1, panel);
        assert!(!changes.has_changed()?);
    }
    Ok(())
}

#[test]
fn second_insert_failure_rolls_back_details_labels_history_and_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("profiles.db");
    let store = Store::open(&db)?;
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch(
        "CREATE TRIGGER reject_second BEFORE INSERT ON profile_work
         WHEN NEW.label='Stop' BEGIN SELECT RAISE(ABORT,'second insert'); END;",
    )?;
    let rows = text("name,folder,status\nA,Folder,Start\nB,Folder,Stop", false)?;
    let changes = store.changes();
    let err = save(&store, &rows).unwrap_err();
    assert!(err.to_string().contains("second insert"), "{err}");
    assert!(!changes.has_changed()?);
    assert!(store.snapshot()?.profiles.is_empty());
    for table in ["profile_details", "profile_work", "profile_log"] {
        let count: usize =
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
        assert_eq!(count, 0, "{table}");
    }
    Ok(())
}
