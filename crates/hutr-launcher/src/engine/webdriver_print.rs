use super::{Browser, Cdp, DriverError};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

const PDF_LIMIT: usize = 48 * 1024 * 1024;
const PRINT_TIMEOUT: Duration = Duration::from_secs(60);
const CM: f64 = 2.54;

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

#[derive(Deserialize)]
#[serde(default)]
struct Page {
    width: f64,
    height: f64,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            width: 21.59,
            height: 27.94,
        }
    }
}

#[derive(Deserialize)]
#[serde(default)]
struct Margin {
    top: f64,
    bottom: f64,
    left: f64,
    right: f64,
}

impl Default for Margin {
    fn default() -> Self {
        Self {
            top: 1.,
            bottom: 1.,
            left: 1.,
            right: 1.,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Options {
    orientation: Orientation,
    scale: f64,
    background: bool,
    shrink_to_fit: bool,
    page: Page,
    margin: Margin,
    page_ranges: Vec<Value>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            orientation: Orientation::Portrait,
            scale: 1.,
            background: false,
            shrink_to_fit: true,
            page: Page::default(),
            margin: Margin::default(),
            page_ranges: Vec::new(),
        }
    }
}

fn invalid(message: &str) -> anyhow::Error {
    DriverError::new("invalid argument", message).into()
}

fn ranges(entries: Vec<Value>) -> Result<String> {
    let bad = || invalid("Некорректный диапазон страниц");
    let mut result = Vec::new();
    for entry in entries {
        let text = match entry {
            Value::String(s) => s,
            Value::Number(n) if n.is_u64() => n.to_string(),
            _ => return Err(bad()),
        };
        for part in text.split(',').map(str::trim) {
            let number = |s: &str| {
                s.trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(bad)
            };
            if let Some((first, last)) = part.split_once('-') {
                let start = if first.is_empty() { 1 } else { number(first)? };
                if last.is_empty() {
                    result.push(format!("{start}-"));
                } else {
                    let end = number(last)?;
                    if start > end {
                        return Err(bad());
                    }
                    result.push(format!("{start}-{end}"));
                }
            } else {
                result.push(number(part)?.to_string());
            }
        }
    }
    Ok(result.join(","))
}

fn parameters(body: Value) -> Result<Value> {
    if !body.is_object()
        || ["page", "margin"]
            .iter()
            .any(|key| body.get(key).is_some_and(|v| !v.is_object()))
    {
        return Err(invalid(
            "Параметры печати, page и margin должны быть объектами",
        ));
    }
    let opts: Options = serde_json::from_value(body)
        .map_err(|_| invalid("Неверный тип параметра печати или ориентация"))?;
    let Page { width, height } = opts.page;
    let Margin {
        top,
        bottom,
        left,
        right,
    } = opts.margin;
    let landscape = matches!(opts.orientation, Orientation::Landscape);
    if !(0.1..=2.).contains(&opts.scale) {
        return Err(invalid("Масштаб печати должен быть от 0,1 до 2"));
    }
    let (w, h) = if landscape {
        (height, width)
    } else {
        (width, height)
    };
    if w < CM / 72.
        || h < CM / 72.
        || [top, bottom, left, right].iter().any(|v| *v < 0.)
        || left + right >= w
        || top + bottom >= h
    {
        return Err(invalid("Проверьте размер листа и поля печати"));
    }
    Ok(json!({
        "landscape":landscape, "printBackground":opts.background, "scale":opts.scale,
        "preferCSSPageSize":!opts.shrink_to_fit, "pageRanges":ranges(opts.page_ranges)?,
        "paperWidth":width / CM, "paperHeight":height / CM,
        "marginTop":top / CM, "marginBottom":bottom / CM,
        "marginLeft":left / CM, "marginRight":right / CM,
        "transferMode":"ReturnAsStream"
    }))
}

struct PdfStream<'a> {
    cdp: &'a Cdp,
    session: &'a str,
    handle: &'a str,
}

impl Drop for PdfStream<'_> {
    fn drop(&mut self) {
        if let Ok((_, frame)) = self.cdp.encode_command(
            Some(self.session),
            "IO.close",
            json!({"handle":self.handle}),
        ) {
            let _ = self.cdp.tx.try_send(frame);
        }
    }
}

impl PdfStream<'_> {
    async fn read(&self) -> Result<Value> {
        let mut bytes = Vec::new();
        loop {
            let chunk = self
                .cdp
                .call(
                    Some(self.session),
                    "IO.read",
                    json!({"handle":self.handle, "size":196608}),
                )
                .await?;
            let data = chunk["data"]
                .as_str()
                .context("Chromium не вернул данные PDF")?;
            if chunk["base64Encoded"] == true {
                STANDARD.decode_vec(data, &mut bytes)?;
            } else {
                bytes.extend_from_slice(data.as_bytes());
            }
            ensure!(bytes.len() <= PDF_LIMIT, "PDF превышает 48 МиБ");
            if chunk["eof"] == true {
                break;
            }
            ensure!(!data.is_empty(), "Чтение PDF прервано");
        }
        ensure!(bytes.starts_with(b"%PDF-"), "Chromium не вернул PDF");
        Ok(Value::String(STANDARD.encode(bytes)))
    }
}

impl Browser {
    pub(super) async fn print_page(&self, session: &str, body: Value) -> Result<Value> {
        let params = parameters(body)?;
        let reply = self
            .cdp
            .call_with_timeout(Some(session), "Page.printToPDF", params, PRINT_TIMEOUT)
            .await
            .map_err(|err| {
                let message = err.to_string();
                if message.contains("Page range") || message.contains("Invalid print parameters") {
                    invalid("Проверьте диапазон страниц, размер листа и поля")
                } else {
                    err
                }
            })?;
        let handle = reply["stream"]
            .as_str()
            .context("Chromium не открыл поток PDF")?;
        let stream = PdfStream {
            cdp: &self.cdp,
            session,
            handle,
        };
        tokio::time::timeout(PRINT_TIMEOUT, stream.read())
            .await
            .context("Истекло время чтения PDF")?
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/webdriver_print.rs"]
mod tests;
