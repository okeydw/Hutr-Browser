use crate::model::ProfileSettings;
use anyhow::{Context, Result, ensure};
use hutr_sdk::ProfileRuntime;
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
};
use url::Url;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Home {
    #[default]
    Hutr,
    Website(String),
    File,
}

pub fn read_html(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        path.is_absolute()
            && path.is_file()
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("html") || s.eq_ignore_ascii_case("htm")),
        "Выберите HTML-файл"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= 4 * 1024 * 1024 && !bytes.contains(&0),
        "Выберите непустой HTML в UTF-8 размером до 4 МБ"
    );
    std::str::from_utf8(&bytes).context("Сохраните HTML в кодировке UTF-8")?;
    Ok(bytes)
}

impl Home {
    pub fn for_launch(data: &Path, settings: &ProfileSettings, webdriver: bool) -> Option<Url> {
        if webdriver
            || (settings.runtime == ProfileRuntime::Isolated && !settings.isolated_chromium)
            || settings
                .start_urls
                .as_ref()
                .is_some_and(|urls| !urls.is_empty())
        {
            return None;
        }
        Self::read(data).url(data).filter(|url| {
            settings.runtime == ProfileRuntime::Local
                || settings.isolated_internet
                || url.scheme() == "file"
        })
    }

    pub fn read(data: &Path) -> Self {
        std::fs::read(data.join("home.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn url(&self, data: &Path) -> Option<Url> {
        match self {
            Self::Hutr => None,
            Self::Website(value) => crate::model::web_url(value).ok(),
            Self::File => {
                let file = data.join("home").join("index.html");
                if !file.is_file() {
                    return None;
                }
                Url::from_file_path(file).ok()
            }
        }
    }

    pub fn save(&self, data: &Path, source: Option<&Path>) -> Result<()> {
        match self {
            Self::Website(value) => {
                ensure!(
                    value.len() <= 4096 && !value.contains(char::is_whitespace),
                    "Проверьте длину и пробелы в адресе"
                );
                crate::model::web_url(value)?;
            }
            Self::File => {
                if let Some(path) = source {
                    let bytes = read_html(path)?;
                    let home = data.join("home");
                    std::fs::create_dir_all(&home)?;
                    let mut tmp = tempfile::NamedTempFile::new_in(&home)?;
                    tmp.write_all(&bytes)?;
                    tmp.flush()?;
                    tmp.persist(home.join("index.html"))?;
                }
                ensure!(self.url(data).is_some(), "Выберите HTML-файл");
            }
            Self::Hutr => {}
        }
        let mut tmp = tempfile::NamedTempFile::new_in(data)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.flush()?;
        tmp.persist(data.join("home.json"))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/homepage.rs"]
mod tests;
