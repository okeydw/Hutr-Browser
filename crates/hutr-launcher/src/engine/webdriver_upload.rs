use super::{Browser, DriverError};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Cursor, Read};
use uuid::Uuid;
use zip::ZipArchive;

const FILE_LIMIT: usize = 4 * 1024 * 1024;
const BATCH_LIMIT: usize = 8 * 1024 * 1024;
const CACHE_LIMIT: usize = 16 * 1024 * 1024;
const PREFIX: &str = "hutr-upload:";

struct Upload {
    name: String,
    bytes: Vec<u8>,
}

fn invalid(message: &str) -> DriverError {
    DriverError::new("invalid argument", message)
}

fn decode(mut encoded: String) -> Result<Upload> {
    let bad = || invalid("Ожидается ZIP с одним обычным файлом в кодировке Base64");
    encoded.retain(|c| !matches!(c, '\r' | '\n'));
    let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad())?;
    if archive.len() != 1 {
        return Err(bad().into());
    }
    let file = archive.by_index(0).map_err(|_| bad())?;
    let name = file.name().to_owned();
    if !file.is_file()
        || file
            .unix_mode()
            .is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000))
        || name.is_empty()
        || name.len() > 255
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || matches!(name.trim(), "" | "." | "..")
    {
        return Err(bad().into());
    }
    let size = file.size();
    if size > FILE_LIMIT as u64 {
        return Err(invalid("Размер файла превышает 4 МиБ").into());
    }
    let mut bytes = Vec::new();
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| bad())?;
    if bytes.len() as u64 != size {
        return Err(bad().into());
    }
    Ok(Upload { name, bytes })
}

#[derive(Default)]
pub(super) struct Uploads {
    files: VecDeque<(String, Upload)>,
    pub(super) strict: bool,
}

impl Uploads {
    fn insert(&mut self, file: Upload) -> String {
        let handle = format!("{PREFIX}{}", Uuid::new_v4());
        let mut size =
            file.bytes.len() + self.files.iter().map(|(_, f)| f.bytes.len()).sum::<usize>();
        while self.files.len() >= 128 || size > CACHE_LIMIT {
            size -= self.files.pop_front().unwrap().1.bytes.len();
        }
        self.files.push_back((handle.clone(), file));
        handle
    }

    pub(super) fn attach(&self, args: &mut Value) -> Result<()> {
        let Some(text) = args["text"].as_str().filter(|s| {
            s.strip_prefix(PREFIX)
                .and_then(|tail| tail.lines().next())
                .is_some_and(|id| Uuid::parse_str(id).is_ok())
        }) else {
            return Ok(());
        };
        let mut total = 0;
        let mut files = Vec::new();
        for token in text.split('\n') {
            let (_, file) = self
                .files
                .iter()
                .find(|(key, _)| key == token.trim_end_matches('\r'))
                .ok_or_else(|| invalid("Загрузите файл заново в текущей сессии Selenium"))?;
            total += file.bytes.len();
            if total > BATCH_LIMIT || files.len() == 32 {
                return Err(invalid(
                    "За один вызов можно выбрать до 32 файлов общим размером до 8 МиБ",
                )
                .into());
            }
            files.push(json!({
                "name": file.name,
                "type": mime_guess::from_path(&file.name).first_raw().unwrap_or(""),
                "data": STANDARD.encode(&file.bytes)
            }));
        }
        args["files"] = Value::Array(files);
        args["strict"] = json!(self.strict);
        args["text"] = json!("");
        Ok(())
    }
}

impl Browser {
    pub(super) async fn upload_file(&self, encoded: String) -> Result<Value> {
        let file = tokio::task::spawn_blocking(move || decode(encoded)).await??;
        Ok(Value::String(
            self.driver_uploads.lock().unwrap().insert(file),
        ))
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/webdriver_upload.rs"]
mod tests;
