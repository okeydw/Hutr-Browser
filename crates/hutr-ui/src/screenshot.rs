use super::*;
use anyhow::{ensure, Context as _};

pub(super) fn artifact(launcher: &Path, run: &Value, index: usize) -> Option<PathBuf> {
    let steps = run["screenshotSteps"].as_array()?;
    if !steps.iter().any(|step| step.as_u64() == Some(index as u64)) {
        return None;
    }
    let file = Path::new(run["results"][index]["path"].as_str()?);
    let id = Uuid::parse_str(file.file_stem()?.to_str()?).ok()?;
    let expected = hutr_core::paths::AppDirs::load(launcher.parent()?)
        .screenshots_dir()
        .join(format!("{id}.png"));
    (file == expected).then_some(expected)
}

fn load(file: &Path) -> Result<ColorImage> {
    let folder = file.parent().context("Нет папки снимков")?;
    let meta = file
        .symlink_metadata()
        .context("Снимок удалён или недоступен")?;
    ensure!(
        meta.is_file() && folder.symlink_metadata()?.is_dir(),
        "Снимок должен быть обычным файлом в папке снимков"
    );
    let path = file.canonicalize()?;
    ensure!(
        path.parent() == Some(folder.canonicalize()?.as_path()),
        "Снимок находится вне папки снимков"
    );
    background::decode(&path, None)
}

enum State {
    Loading(mpsc::Receiver<Result<ColorImage>>),
    Ready(TextureHandle),
    Failed(String),
}

struct Open {
    file: PathBuf,
    state: State,
    wide: bool,
}

#[derive(Default)]
pub(super) struct Preview(Option<Open>);

impl Preview {
    fn open(&mut self, ctx: &Context, file: PathBuf) {
        let path = file.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("hutr-preview".into())
            .spawn(move || {
                let _ = tx.send(load(&path));
                ctx.request_repaint();
            });
        let state = match worker {
            Ok(_) => State::Loading(rx),
            Err(error) => State::Failed(error.to_string()),
        };
        self.0 = Some(Open {
            file,
            state,
            wide: false,
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui, p: Palette, index: usize, file: PathBuf) {
        let active = self.0.as_ref().is_some_and(|open| open.file == file);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(p.muted, format!("Шаг {}", index + 1));
            let label = if active {
                "Скрыть снимок"
            } else {
                "Показать снимок"
            };
            if ui.neon_button(label).clicked() {
                if active {
                    self.0 = None;
                } else {
                    self.open(ui.ctx(), file.clone());
                }
            }
            if ui
                .neon_button("Копировать путь")
                .on_hover_text(file.display().to_string())
                .clicked()
            {
                ui.ctx().copy_text(file.display().to_string());
            }
        });
        let Some(open) = self.0.as_mut().filter(|open| open.file == file) else {
            return;
        };
        if let State::Loading(rx) = &open.state {
            open.state = match rx.try_recv() {
                Ok(Ok(pixels)) => State::Ready(ui.ctx().load_texture(
                    "run-screenshot",
                    pixels,
                    TextureOptions::LINEAR,
                )),
                Ok(Err(err)) => State::Failed(err.to_string()),
                Err(mpsc::TryRecvError::Disconnected) => {
                    State::Failed("Не удалось загрузить снимок".into())
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
            };
        }
        match &open.state {
            State::Ready(texture) => {
                let size = texture.size_vec2();
                let width = ui.available_width();
                let scale = if open.wide {
                    width / size.x
                } else {
                    (width / size.x).min(320. / size.y).min(1.)
                };
                let response =
                    ui.add(Image::new((texture.id(), size * scale)).sense(Sense::click()));
                if response
                    .on_hover_text(if open.wide {
                        "Уменьшить"
                    } else {
                        "По ширине окна"
                    })
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    open.wide = !open.wide;
                }
            }
            State::Failed(message) => {
                let retry = ui
                    .horizontal_wrapped(|ui| {
                        ui.colored_label(p.red, message);
                        ui.neon_button("Повторить").clicked()
                    })
                    .inner;
                if retry {
                    self.open(ui.ctx(), file);
                }
            }
            State::Loading(_) => {}
        }
    }
}
