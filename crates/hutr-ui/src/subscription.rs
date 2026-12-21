use super::*;
use base64::{engine::general_purpose, Engine};
use std::{net::IpAddr, time::Duration};

const LIMIT: usize = 1024 * 1024;
const MAX_ROWS: usize = 100;

pub(super) fn is_link(text: &str) -> bool {
    let s = text.trim();
    s.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        && s.lines().count() == 1
        && url::Url::parse(s).is_ok_and(|url|url.path()!="/" || url.query().is_some())
}

fn address(text: &str) -> Result<url::Url> {
    let text = text.trim();
    ensure!(
        is_link(text)
            && text.len() <= 8192
            && !text
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\\'),
        "Нужна одна HTTPS-ссылка на подписку"
    );
    let url = url::Url::parse(text).map_err(|_| anyhow::anyhow!("Проверьте адрес подписки"))?;
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Укажите адрес подписки без логина и пароля"
    );
    let allowed = match url.host() {
        Some(url::Host::Domain(domain)) => {
            let name = domain.trim_end_matches('.');
            name.contains('.') && !name.ends_with(".local") && !name.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(ip)) => public(ip.into()),
        Some(url::Host::Ipv6(ip)) => public(ip.into()),
        None => false,
    };
    ensure!(allowed, "Укажите публичный домен или IP-адрес подписки");
    Ok(url)
}

fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            !v.is_private()
                && !v.is_loopback()
                && !v.is_link_local()
                && !v.is_documentation()
                && v.octets()[0] != 0
                && v.octets()[0] < 224
                && !matches!(
                    v.octets(),
                    [100, 64..=127, _, _] | [198, 18..=19, _, _] | [192, 0, 0, _]
                )
        }
        IpAddr::V6(v) => {
            matches!(v.segments()[0], 0x2000..=0x3fff)
                && !matches!(
                    v.segments(),
                    [0x2001, 0x0db8, ..] | [0x2002, ..] | [0x2001, 0, ..]
                )
        }
    }
}

async fn subscription_request(text: &str) -> Result<reqwest::RequestBuilder> {
    let url = address(text)?;
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Hutr/", env!("CARGO_PKG_VERSION")));
    if let Some(host) = url.domain() {
        let addresses: Vec<_> = tokio::net::lookup_host((host, url.port().unwrap_or(443)))
            .await
            .map_err(|_| anyhow::anyhow!("Не удалось найти сервер подписки"))?
            .collect();
        ensure!(
            !addresses.is_empty() && addresses.iter().all(|a| public(a.ip())),
            "Для подписки нужен общедоступный HTTPS-сервер"
        );
        builder = builder.resolve_to_addrs(host, &addresses);
    }
    let client = builder
        .build()
        .map_err(|_| anyhow::anyhow!("Не удалось открыть HTTPS-клиент"))?;
    Ok(client
        .get(url)
        .header("Accept", "text/plain,application/json"))
}

async fn download(text: &str) -> Result<Preview> {
    let mut response = subscription_request(text)
        .await?
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Не удалось подключиться по HTTPS. Проверьте доступность сервера и сертификат для указанного домена или IP-адреса"))?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Подписка вернула HTTP {}. Проверьте прямой адрес",
        response.status().as_u16()
    );
    ensure!(
        response.content_length().is_none_or(|n| n <= LIMIT as u64),
        "Подписка превышает 1 МиБ"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("Не удалось прочитать подписку"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= LIMIT,
            "Подписка превышает 1 МиБ"
        );
        bytes.extend_from_slice(&chunk);
    }
    parse(&bytes)
}

struct Row {
    value: Value,
    checked: bool,
}

#[derive(Default)]
struct Preview {
    rows: Vec<Row>,
    skipped: Vec<usize>,
    duplicates: usize,
}

impl Preview {
    fn summary(&self) -> String {
        let vless = self
            .rows
            .iter()
            .filter(|r| r.value["protocol"] == "vless")
            .count();
        format!(
            "VLESS · {vless}     Hysteria 2 · {}     Пропущено · {}",
            self.rows.len() - vless,
            self.skipped.len()
        )
    }
}

fn parse(bytes: &[u8]) -> Result<Preview> {
    ensure!(bytes.len() <= LIMIT, "Подписка превышает 1 МиБ");
    let text = std::str::from_utf8(bytes)
        .context("Нужен список ссылок UTF-8 или Base64")?
        .trim_start_matches('\u{feff}')
        .trim();
    let decoded;
    let content = if text.contains("://") {
        text
    } else {
        let compact: Vec<_> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        decoded = [
            general_purpose::STANDARD,
            general_purpose::STANDARD_NO_PAD,
            general_purpose::URL_SAFE,
            general_purpose::URL_SAFE_NO_PAD,
        ]
        .iter()
        .find_map(|engine| engine.decode(&compact).ok())
        .context("Нужен список ссылок UTF-8 или Base64")?;
        std::str::from_utf8(&decoded).context("В подписке нет текста UTF-8")?
    };
    let mut out = Preview::default();
    for (i, line) in content.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        ensure!(
            out.rows.len() + out.skipped.len() + out.duplicates < MAX_ROWS,
            "В подписке больше 100 записей"
        );
        match connection_form::parse_link(line, false) {
            Ok(value) if out.rows.iter().any(|row| row.value == value) => out.duplicates += 1,
            Ok(value) => out.rows.push(Row {
                value,
                checked: true,
            }),
            Err(_) => out.skipped.push(i + 1),
        }
    }
    ensure!(
        !out.rows.is_empty() || !out.skipped.is_empty(),
        "Подписка пуста"
    );
    Ok(out)
}

#[derive(Default)]
pub(super) struct Panel {
    link: String,
    pending: Option<mpsc::Receiver<Result<Preview>>>,
    result: Option<Result<Preview>>,
}

impl Panel {
    pub fn ready(&self, text: &str) -> bool {
        self.link == text.trim()
            && matches!(&self.result,Some(Ok(data)) if data.rows.iter().any(|row|row.checked))
    }

    pub fn import(&self, text: &str, persist: bool) -> Result<Rpc> {
        ensure!(
            self.ready(text),
            "Загрузите подписку и выберите подключения"
        );
        let Some(Ok(data)) = &self.result else {
            anyhow::bail!("Подписка не загружена")
        };
        let values = data
            .rows
            .iter()
            .filter(|row| row.checked)
            .map(|row| {
                let mut value = row.value.clone();
                value["persist"] = json!(persist);
                value
            })
            .collect();
        Ok(Rpc::ImportTunnels { values })
    }

    pub fn keep_failed(&mut self, errors: &[Value]) {
        if let Some(Ok(data)) = &mut self.result {
            let mut index = 0;
            data.rows.retain(|row| {
                if !row.checked {
                    return true;
                }
                index += 1;
                errors.iter().any(|e| e["line"] == index)
            });
        }
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, text: &str) {
        if self.link != text.trim() && !self.link.is_empty() {
            *self = Self::default();
        }
        if !is_link(text) {
            return;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                value => {
                    self.pending = None;
                    self.result =
                        Some(value.unwrap_or_else(|_| Err(anyhow::anyhow!("Загрузка прервана"))));
                }
            }
        }
        if ui.neon_button("Загрузить подписку").clicked() {
            let (tx, rx) = mpsc::channel();
            self.link = text.trim().to_owned();
            self.pending = Some(rx);
            self.result = None;
            let link = self.link.clone();
            let ctx = ui.ctx().clone();
            tokio::spawn(async move {
                let result = tokio::time::timeout(Duration::from_secs(15), download(&link))
                    .await
                    .unwrap_or_else(|_| {
                        Err(anyhow::anyhow!("Сервер подписки не ответил за 15 секунд"))
                    });
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }
        ui.colored_label(p.muted,"Однократная загрузка по HTTPS. Адрес подписки не сохраняется. Проверяется формат, без подключения к узлам.");
        match &mut self.result {
            Some(Ok(data)) => {
                ui.colored_label(p.muted, data.summary());
                let count = data.rows.iter().filter(|r| r.checked).count();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Выбрано {count} из {}", data.rows.len()));
                    if !data.rows.is_empty()
                        && ui
                            .neon_button(if count == data.rows.len() {
                                "Снять все"
                            } else {
                                "Выбрать все"
                            })
                            .clicked()
                    {
                        let select = count != data.rows.len();
                        for row in &mut data.rows {
                            row.checked = select;
                        }
                    }
                });
                if data.duplicates > 0 {
                    ui.label(format!("Повторов пропущено · {}", data.duplicates));
                }
                if !data.skipped.is_empty() {
                    ui.collapsing("Какие строки пропущены", |ui| {
                        ui.colored_label(
                            p.accent,
                            data.skipped
                                .iter()
                                .map(usize::to_string)
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                        ui.label(
                            "Текущая версия не распознала формат ссылки или параметры подключения.",
                        );
                    });
                }
                for row in &mut data.rows {
                    let name = row.value["name"].as_str().unwrap_or_default();
                    let protocol = row.value["protocol"].as_str().unwrap_or_default();
                    controls::check(
                        ui,
                        &mut row.checked,
                        format!(
                            "{}  ·  {}",
                            name.chars().take(64).collect::<String>(),
                            protocol.to_uppercase()
                        ),
                    );
                }
            }
            Some(Err(e)) => {
                ui.colored_label(p.red, e.to_string());
            }
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/subscription.rs"]
mod tests;
