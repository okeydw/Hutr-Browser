use super::*;
use anyhow::{Context as _, ensure};
use std::io::{Read, Write};
use std::time::{Duration, UNIX_EPOCH};

const LIMIT: usize = 32 * 1024 * 1024;
const RELEASE: &str = "20261215054404";
const HASH: &str = "11305741ab042094e28b8dfd663f0c129953e36ff79458123af61e83582a0fd8";
const ASSETS: &str = "https://github.com/v2fly/domain-list-community/releases/latest/download";
const SNAPSHOT: &[u8] = include_bytes!("assets/geosite.dat.gz");

pub(super) struct Loaded {
    pub catalog: categories::Catalog,
    pub externals: std::collections::BTreeMap<String, categories::Catalog>,
    pub summary: String,
    pub counts: String,
}

fn load_externals(
    destination: &Path,
) -> std::collections::BTreeMap<String, categories::Catalog> {
    let mut externals = std::collections::BTreeMap::new();
    let Some(base) = destination.parent() else {
        return externals;
    };
    for dir in [base.join("geosite"), base.to_path_buf()] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.eq_ignore_ascii_case("geosite.dat")
                || !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("dat"))
                || !path.is_file()
                || externals.contains_key(name)
            {
                continue;
            }
            if let Ok(bytes) = read_local(&path) {
                if let Ok(catalog) = categories::decode(&bytes) {
                    externals.insert(name.to_owned(), catalog);
                }
            }
        }
    }
    externals
}

fn checksum(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn parse_checksum(value: &[u8]) -> Result<&str> {
    let mut fields = std::str::from_utf8(value)?.split_whitespace();
    let hash = fields.next().unwrap_or_default();
    ensure!(
        hash.len() == 64
            && hash.bytes().all(|c| c.is_ascii_hexdigit())
            && matches!(fields.next(), Some("dlc.dat" | "*dlc.dat"))
            && fields.next().is_none(),
        "Неверный формат SHA-256 базы"
    );
    Ok(hash)
}

fn parse(
    data: &[u8],
    source: &str,
    hash: Option<&str>,
    externals: std::collections::BTreeMap<String, categories::Catalog>,
) -> Result<Loaded> {
    ensure!(data.len() <= LIMIT, "Максимальный размер GeoSite 32 МБ");
    if let Some(expected) = hash {
        ensure!(
            checksum(data).eq_ignore_ascii_case(expected),
            "Контрольная сумма GeoSite не совпадает"
        );
    }
    let catalog = categories::decode(data)?;
    let domains = catalog.rules.values().map(Vec::len).sum::<usize>();
    let extra = catalog.extra.values().map(Vec::len).sum::<usize>();
    let size = data.len() as f64 / 1048576.;
    let ext_suffix = if externals.is_empty() {
        String::new()
    } else {
        format!(" · доп. баз: {}", externals.len())
    };
    let summary = format!(
        "GeoSite · {} категорий · {size:.2} МБ · {source}{ext_suffix}",
        catalog.rules.len()
    );
    let counts =
        format!("Для блокировки · {domains} доменных правил     Только просмотр · {extra}");
    Ok(Loaded {
        catalog,
        externals,
        summary,
        counts,
    })
}

fn bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT, "Максимальный размер GeoSite 32 МБ");
    Ok(bytes)
}

#[cfg(test)]
fn bundled() -> Result<Loaded> {
    bundled_with_externals(std::collections::BTreeMap::new())
}

fn bundled_with_externals(
    externals: std::collections::BTreeMap<String, categories::Catalog>,
) -> Result<Loaded> {
    let bytes = bounded(flate2::read::GzDecoder::new(SNAPSHOT))?;
    let date = format!("{}.{}.{}", &RELEASE[6..8], &RELEASE[4..6], &RELEASE[..4]);
    parse(&bytes, &format!("встроенная от {date}"), Some(HASH), externals)
}

fn read_local(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        path.is_absolute()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dat"))
            && path.is_file(),
        "Укажите полный путь к файлу geosite.dat"
    );
    bounded(std::fs::File::open(path)?)
}

fn local_time(time: std::time::SystemTime) -> String {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| journal::local(d.as_secs()))
        .map(|(date, clock)| format!("{date} {clock}"))
        .unwrap_or_default()
}

fn initial(destination: &Path, sidecar: Option<&Path>) -> Result<(Loaded, Option<String>)> {
    let externals = load_externals(destination);
    let mut warning = None;
    for file in [Some(destination), sidecar]
        .into_iter()
        .flatten()
        .filter(|p| p.is_file())
    {
        let result = read_local(file).and_then(|bytes| {
            let date = local_time(file.metadata()?.modified()?);
            parse(&bytes, &format!("файл от {date}"), None, externals.clone())
        });
        match result {
            Ok(data) => return Ok((data, warning)),
            Err(e) => warning = Some(format!("Не удалось открыть {}. {e}", file.display())),
        }
    }
    Ok((bundled_with_externals(externals)?, warning))
}

fn replace(destination: &Path, bytes: &[u8], expected: Option<&str>) -> Result<Loaded> {
    let externals = load_externals(destination);
    let source = if expected.is_some() {
        "V2Fly"
    } else {
        "Импорт"
    };
    let data = parse(
        bytes,
        &format!("{source} · {}", local_time(std::time::SystemTime::now())),
        expected,
        externals,
    )?;
    let mut tmp =
        tempfile::NamedTempFile::new_in(destination.parent().context("Нет каталога данных")?)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(destination)?;
    Ok(data)
}

async fn download(client: &reqwest::Client, file: &str, limit: usize) -> Result<Vec<u8>> {
    let mut response = client
        .get(format!("{ASSETS}/{file}"))
        .send()
        .await?
        .error_for_status()?;
    ensure!(
        response.content_length().is_none_or(|n| n <= limit as u64),
        "Слишком большой файл GeoSite"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= limit,
            "Слишком большой файл GeoSite"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn update(destination: PathBuf) -> Result<Loaded> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .user_agent("Hutr Browser")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 5
                && attempt.url().scheme() == "https"
                && matches!(
                    attempt.url().host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(70))
        .build()?;
    let sum = download(&client, "dlc.dat.sha256sum", 512)
        .await
        .context("Не удалось скачать SHA-256 с GitHub")?;
    let expected = parse_checksum(&sum)?.to_owned();
    let bytes = download(&client, "dlc.dat", LIMIT)
        .await
        .context("Не удалось скачать GeoSite с GitHub")?;
    tokio::task::spawn_blocking(move || replace(&destination, &bytes, Some(&expected))).await?
}

#[derive(Default)]
pub(super) struct Database {
    input: String,
    pending: Option<mpsc::Receiver<Result<(Loaded, Option<String>)>>>,
    destination: PathBuf,
    error: Option<String>,
    task: &'static str,
    viewer: Option<categories::DomainPicker>,
}

impl Database {
    pub fn new(path: &Path) -> Self {
        let mut db = Self {
            destination: path.with_file_name("geosite.dat"),
            ..Default::default()
        };
        let destination = db.destination.clone();
        let tx = db.begin("Загрузка каталога");
        std::thread::spawn(move || {
            let sidecar = std::env::current_exe()
                .ok()
                .map(|exe| exe.with_file_name("geosite.dat"));
            let _ = tx.send(initial(&destination, sidecar.as_deref()));
        });
        db
    }
    fn begin(&mut self, task: &'static str) -> mpsc::Sender<Result<(Loaded, Option<String>)>> {
        let (tx, rx) = mpsc::channel();
        self.task = task;
        self.pending = Some(rx);
        self.error = None;
        tx
    }
    pub fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.pending else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("Обработка базы прервана")),
        };
        self.pending = None;
        match result {
            Ok((loaded, warning)) => {
                self.error = warning;
                ctx.data_mut(|d| d.insert_temp(Id::new("geosite"), Arc::new(loaded)));
                self.input.clear();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: Palette, runtime: &tokio::runtime::Handle) {
        ui.horizontal_wrapped(|ui| {
            heading(ui, "Каталог правил", 18.);
            if ui.neon_button("Просмотр доменов").clicked() {
                self.viewer = Some(categories::DomainPicker::browser());
            }
            if ui
                .add_enabled(self.pending.is_none(), GlowButton::new("Добавить доп. .dat"))
                .on_hover_text("Импортировать дополнительный файл (например, geosite_RU.dat) для правил ext:<файл>:<категория>")
                .clicked()
            {
                if let Some(source) = background::choose("Дополнительная база GeoSite\0*.dat") {
                    let destination = self.destination.clone();
                    let tx = self.begin("Импорт дополнительной базы");
                    std::thread::spawn(move || {
                        let result = (|| {
                            let bytes = read_local(&source)?;
                            categories::decode(&bytes)?;
                            let name = source
                                .file_name()
                                .and_then(|n| n.to_str())
                                .context("Некорректное имя файла")?;
                            ensure!(
                                !name.eq_ignore_ascii_case("geosite.dat"),
                                "Для основной базы используйте кнопку «Импортировать»"
                            );
                            let dir = destination
                                .parent()
                                .context("Нет каталога данных")?
                                .join("geosite");
                            std::fs::create_dir_all(&dir)?;
                            let target = dir.join(name);
                            let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
                            tmp.write_all(&bytes)?;
                            tmp.as_file().sync_all()?;
                            tmp.persist(&target)?;
                            initial(&destination, None)
                        })();
                        let _ = tx.send(result);
                    });
                }
            }
            if ui
                .add_enabled(self.pending.is_none(), GlowButton::new("Обновить с GitHub"))
                .clicked()
            {
                let tx = self.begin("Проверка и загрузка GeoSite");
                let dest = self.destination.clone();
                runtime.spawn(async move {
                    let _ = tx.send(update(dest).await.map(|db| (db, None)));
                });
            }
            if self.pending.is_some() {
                ui.spinner();
                ui.colored_label(p.muted, self.task);
            }
        });
        if let Some(data) = ui
            .ctx()
            .data(|d| d.get_temp::<Arc<Loaded>>(Id::new("geosite")))
        {
            ui.colored_label(p.accent, &data.summary);
            ui.label(&data.counts);
            if !data.externals.is_empty() {
                let names: Vec<_> = data.externals.keys().cloned().collect();
                ui.colored_label(
                    p.muted,
                    format!("Дополнительные базы (ext:): {}", names.join(", ")),
                );
            }
        }
        if let Some(viewer) = &mut self.viewer {
            let mut close = false;
            let response = Modal::new(Id::new("geosite-viewer"))
                .frame(p.dialog_frame().inner_margin(20))
                .show(ui.ctx(), |ui| {
                    ui.set_width((ui.ctx().screen_rect().width() - 88.).min(980.));
                    if viewer.show(ui, p).is_some() {
                        close = true;
                    }
                });
            if close || response.should_close() {
                self.viewer = None;
            }
        }
        ui.colored_label(p.muted,"База V2Fly уже в комплекте. Обновление заменит локальную копию каталога после проверки SHA-256. Сохранённые профили не изменятся.");
        ui.horizontal(|ui| {
            if ui.neon_button("Обзор").clicked() {
                if let Some(path) = background::choose("База GeoSite\0*.dat") {
                    self.input = path.to_string_lossy().into_owned();
                }
            }
            ui.add(controls::Field::new(
                TextEdit::singleline(&mut self.input)
                    .desired_width((ui.available_width() - 165.).max(105.))
                    .hint_text(theme::hint(p, "Свой geosite.dat или dlc.dat")),
            ));
            if ui
                .add_enabled(
                    self.pending.is_none() && !self.input.trim().is_empty(),
                    GlowButton::new("Импортировать"),
                )
                .clicked()
            {
                let source = PathBuf::from(self.input.trim().trim_matches('"'));
                let destination = self.destination.clone();
                let tx = self.begin("Импорт базы");
                std::thread::spawn(move || {
                    let result =
                        read_local(&source).and_then(|bytes| replace(&destination, &bytes, None));
                    let _ = tx.send(result.map(|db| (db, None)));
                });
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(p.red, error);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/geosite.rs"]
mod tests;
