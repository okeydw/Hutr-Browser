use super::*;
use anyhow::{ensure, Context as _};
use std::io::{Cursor, Read, Write};

pub(super) fn choose(filter: &str) -> Option<PathBuf> {
    file_dialog(filter, None)
}

pub(super) fn file_dialog(filter: &str, save_extension: Option<&str>) -> Option<PathBuf> {
    let mut parts = filter.split('\0');
    let label = parts.next().unwrap_or("Files");
    let exts: Vec<String> = parts
        .next()
        .unwrap_or("*.*")
        .split(';')
        .filter_map(|p| {
            let trimmed = p.trim();
            if trimmed == "*.*" || trimmed == "*" {
                None
            } else {
                Some(trimmed.trim_start_matches("*.").to_owned())
            }
        })
        .collect();
    let ext_refs: Vec<&str> = exts.iter().map(String::as_str).collect();
    if let Some(ext) = save_extension {
        let name = format!("file.{ext}");
        super::file_dialog::save_file(label, &name, label, &ext_refs)
    } else {
        super::file_dialog::pick_file(label, label, &ext_refs)
    }
}

pub(super) const BUILTIN_WALLPAPER: &[u8] = include_bytes!("assets/arctic-glass.jpg");

pub(super) fn decode(path: &Path, destination: Option<&Path>) -> Result<ColorImage> {
    decode_with_blur(path, destination, 0)
}

pub(super) fn decode_with_blur(
    path: &Path,
    destination: Option<&Path>,
    blur: u8,
) -> Result<ColorImage> {
    let mut bytes = Vec::new();
    let max = 24 * 1024 * 1024;
    ensure!(
        path.is_absolute() && path.is_file(),
        "Выберите локальный файл PNG или JPEG"
    );
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= max as usize, "Выберите файл до 24 МБ");
    let mut reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
        ),
        "Поддерживаются только файлы PNG и JPEG"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader
        .decode()
        .context("Не удалось прочитать изображение. Проверьте формат и размеры до 8192 × 8192")?;
    if img.width() > 4096 || img.height() > 4096 {
        img = img.thumbnail(4096, 4096);
    }
    if blur > 0 && (img.width() > 1920 || img.height() > 1920) {
        img = img.thumbnail(1920, 1920);
    }
    let mut pixels = img.to_rgba8();
    if blur > 0 {
        pixels = image::imageops::blur(&pixels, f32::from(blur.min(20)));
    }
    if let Some(target) = destination {
        let mut file =
            tempfile::NamedTempFile::new_in(target.parent().context("Нет папки настроек")?)?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.persist(target)?;
    }
    Ok(ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

#[derive(Default)]
pub(super) struct Background {
    path: PathBuf,
    logo: bool,
    input: String,
    texture: Option<TextureHandle>,
    error: Option<String>,
    pending: Option<mpsc::Receiver<Result<(ColorImage, Option<tempfile::TempPath>)>>>,
    candidate: Option<(TextureHandle, tempfile::TempPath)>,
    pending_dim: Option<u8>,
    blur: u8,
    pending_blur: Option<u8>,
}

impl Background {
    pub fn new(path: &Path, logo: bool) -> Self {
        Self::new_with_blur(path, logo, 0)
    }

    pub fn new_with_blur(path: &Path, logo: bool, blur: u8) -> Self {
        let mut bg = Self {
            logo,
            blur: if logo { 0 } else { blur.min(12) },
            path: path.with_file_name(if logo {
                "launcher-logo.img"
            } else {
                "launcher-background.img"
            }),
            ..Default::default()
        };
        if bg.path.is_file() {
            bg.load_with_blur(bg.path.clone(), false, bg.blur);
        }
        bg
    }

    pub fn has_image(&self) -> bool {
        self.texture.is_some()
    }

    fn load(&mut self, path: PathBuf, save: bool) {
        let blur = if self.logo {
            0
        } else {
            self.pending_blur.unwrap_or(self.blur)
        };
        self.load_with_blur(path, save, blur);
    }

    fn load_with_blur(&mut self, path: PathBuf, save: bool, blur: u8) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.error = None;
        let destination = self.path.clone();
        let logo = self.logo;
        std::thread::spawn(move || {
            let result = (|| {
                let staged = if save && !logo {
                    Some(
                        tempfile::NamedTempFile::new_in(
                            destination.parent().context("Нет папки данных")?,
                        )?
                        .into_temp_path(),
                    )
                } else {
                    None
                };
                let out = if save && logo {
                    Some(destination.as_path())
                } else {
                    staged.as_deref()
                };
                Ok((decode_with_blur(&path, out, if logo { 0 } else { blur })?, staged))
            })();
            let _ = tx.send(result);
        });
    }

    pub fn install_builtin(&mut self) {
        if self.logo || self.pending.is_some() {
            return;
        }
        let Some(parent) = self.path.parent() else {
            return;
        };
        let blur = self.pending_blur.unwrap_or(self.blur);
        let result = (|| -> Result<PathBuf> {
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            tmp.write_all(BUILTIN_WALLPAPER)?;
            tmp.flush()?;
            let (_, path) = tmp.keep()?;
            Ok(path)
        })();
        match result {
            Ok(temp_path) => {
                let (tx, rx) = mpsc::channel();
                self.pending = Some(rx);
                self.error = None;
                let destination = self.path.clone();
                std::thread::spawn(move || {
                    let out = (|| {
                        let staged = tempfile::NamedTempFile::new_in(
                            destination.parent().context("Нет папки данных")?,
                        )?
                        .into_temp_path();
                        let image = decode_with_blur(&temp_path, Some(&staged), blur);
                        let _ = std::fs::remove_file(&temp_path);
                        Ok((image?, Some(staged)))
                    })();
                    let _ = tx.send(out);
                });
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.pending else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(70));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("Обработка фона прервана")),
        };
        self.pending = None;
        match result {
            Ok((image, staged)) => {
                let texture = ctx.load_texture("launcher-image", image, TextureOptions::LINEAR);
                if let Some(file) = staged {
                    self.candidate = Some((texture, file));
                } else {
                    self.texture = Some(texture);
                }
                self.input.clear();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub fn paint_layer(&self, painter: &Painter, rect: Rect, dim: u8, base: Color32) {
        let Some(tex) = self.texture.as_ref() else {
            return;
        };
        if !rect.is_positive() {
            return;
        }
        let aspect = tex.aspect_ratio() / rect.aspect_ratio();
        let uv =
            Rect::from_center_size(pos2(0.5, 0.5), vec2((1. / aspect).min(1.), aspect.min(1.)));
        painter.image(tex.id(), rect, uv, Color32::WHITE);
        painter.rect_filled(rect, 0, base.gamma_multiply(f32::from(dim.min(100)) / 100.));
    }

    pub fn paint_image(&self, ui: &Ui, rect: Rect, dim: u8, base: Color32, draft: bool) {
        let Some(tex) = self
            .candidate
            .as_ref()
            .filter(|_| draft)
            .map(|v| &v.0)
            .or(self.texture.as_ref())
        else {
            return;
        };
        if !rect.is_positive() {
            return;
        }
        let aspect = tex.aspect_ratio() / rect.aspect_ratio();
        let uv =
            Rect::from_center_size(pos2(0.5, 0.5), vec2((1. / aspect).min(1.), aspect.min(1.)));
        ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
        ui.painter()
            .rect_filled(rect, 0, base.gamma_multiply(f32::from(dim.min(100)) / 100.));
    }

    pub fn paint_logo(&self, ui: &Ui, at: Pos2, p: Palette) {
        if let Some(texture) = &self.texture {
            let ratio = texture.aspect_ratio();
            let size = vec2((32. * ratio).min(146.), (146. / ratio).min(32.));
            ui.painter().image(
                texture.id(),
                Rect::from_min_size(at - vec2(0., size.y * 0.5), size),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            theme::wordmark(ui, at - vec2(0., 14.), p);
        }
    }

    fn cancel(&mut self) {
        self.candidate = None;
        self.pending_dim = None;
        self.pending_blur = None;
        self.error = None;
    }

    #[cfg(test)]
    fn apply(&mut self, dim: &mut u8) {
        let mut blur = self.blur;
        self.apply_with_blur(dim, &mut blur);
    }

    fn apply_with_blur(&mut self, dim: &mut u8, blur: &mut u8) {
        if let Some((texture, path)) = self.candidate.take() {
            if let Err(error) = path.persist(&self.path) {
                self.error = Some(error.error.to_string());
                self.candidate = Some((texture, error.path));
                return;
            }
            self.texture = Some(texture);
        }
        if let Some(value) = self.pending_dim.take() {
            *dim = value;
        }
        let blur_changed = if let Some(value) = self.pending_blur.take() {
            let changed = value != *blur;
            *blur = value;
            self.blur = value;
            changed
        } else {
            false
        };
        if blur_changed && !self.logo && self.path.is_file() {
            self.load_with_blur(self.path.clone(), false, self.blur);
        }
        self.error = None;
    }

    fn remove(&mut self) {
        self.cancel();
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => self.error = Some(e.to_string()),
            _ => {
                self.texture = None;
                self.error = None;
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, dim: &mut u8) {
        let mut blur = self.blur;
        self.show_with_blur(ui, p, dim, &mut blur);
    }

    pub fn show_with_blur(&mut self, ui: &mut Ui, p: Palette, dim: &mut u8, blur: &mut u8) {
        if !self.logo {
            if let Some(path) = ui
                .ctx()
                .input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                self.load(path, true);
            }
            if self.texture.is_some() || self.candidate.is_some() {
                let mut value = self.pending_dim.unwrap_or(*dim);
                let mut blur_val = self.pending_blur.unwrap_or(*blur);
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Предпросмотр");
                    if ui
                        .add(
                            Slider::new(&mut value, 0..=100)
                                .suffix("%")
                                .text("Затенение"),
                        )
                        .changed()
                    {
                        self.pending_dim = Some(value);
                    }
                    if ui
                        .add(
                            Slider::new(&mut blur_val, 0..=12)
                                .suffix(" px")
                                .text("Размытие"),
                        )
                        .changed()
                    {
                        self.pending_blur = Some(blur_val);
                    }
                });
                style::preview(ui, p, self, value, true);
            }
            heading(ui, "Фоновое изображение", 18.);
            ui.colored_label(p.muted,"Перетащите PNG или JPEG в это окно. Фон виден под всем окном лаунчера. До 24 МБ.");
        } else {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
            ui.painter().rect_filled(r, 8, p.side);
            self.paint_logo(ui, r.left_center() + vec2(16., 0.), p);
        }
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                #[cfg(windows)]
                if ui
                    .neon_button(if self.logo {
                        "Выбрать логотип"
                    } else {
                        "Выбрать фон"
                    })
                    .clicked()
                {
                    if let Some(path) = choose("Изображения PNG и JPEG\0*.png;*.jpg;*.jpeg")
                    {
                        self.load(path, true);
                    }
                }
                if !self.logo && ui.neon_button("Встроенные обои (Ледяное стекло)").clicked() {
                    self.install_builtin();
                }
                let width = (ui.available_width() - 152.).max(95.);
                ui.add(controls::Field::new(
                    TextEdit::singleline(&mut self.input)
                        .desired_width(width)
                        .hint_text(theme::hint(p, "Путь к изображению")),
                ));
                if ui
                    .add_enabled(!self.input.trim().is_empty(), GlowButton::new("Загрузить"))
                    .clicked()
                {
                    self.load(self.input.trim().trim_matches('"').into(), true);
                }
            });
            if self.logo {
                if (self.texture.is_some() || self.error.is_some())
                    && ui.neon_button("Вернуть логотип Hutr").clicked()
                {
                    self.remove();
                }
            } else if self.texture.is_some() || self.candidate.is_some() {
                let value = self.pending_dim.unwrap_or(*dim);
                let blur_val = self.pending_blur.unwrap_or(*blur);
                ui.horizontal_wrapped(|ui| {
                    let changed = self.candidate.is_some() || value != *dim || blur_val != *blur;
                    if ui
                        .add_enabled_ui(changed, |ui| action(ui, "Применить фон", p))
                        .inner
                        .clicked()
                    {
                        self.apply_with_blur(dim, blur);
                    }
                    if ui.add_enabled(changed, GlowButton::new("Отмена")).clicked() {
                        self.cancel();
                    }
                    if self.texture.is_some() && ui.neon_button("Удалить фон").clicked() {
                        self.remove();
                    }
                });
            }
        });
        if self.error.is_some()
            && !self.logo
            && self.texture.is_none()
            && ui.neon_button("Сбросить фон").clicked()
        {
            self.remove();
        }
        if self.pending.is_some() {
            ui.spinner();
        }
        if let Some(error) = &self.error {
            ui.colored_label(p.red, error);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/background.rs"]
mod tests;
