use super::*;
use hutr_browser::sdk::{StopResult, StopState, StopTarget};

struct Row {
    target: StopTarget,
    name: String,
    isolated: bool,
    outcome: Option<StopState>,
}

pub(super) struct Review {
    rows: Vec<Row>,
    protected: usize,
    closed: usize,
}

impl Review {
    pub(super) fn new(state: &Value, ids: impl IntoIterator<Item = Uuid>) -> Self {
        let mut rows = Vec::new();
        let mut protected = 0;
        let mut closed = 0;
        for id in ids {
            let session = &state["sessions"][id.to_string()];
            if session["webdriver"] == true {
                protected += 1;
            } else if let Some(target) = StopTarget::from_state(state, id) {
                rows.push(Row {
                    target,
                    name: views::name(&state["config"]["profiles"][id.to_string()]).to_owned(),
                    isolated: session["runtime"] == "isolated",
                    outcome: None,
                });
            } else {
                closed += 1;
            }
        }
        Self {
            rows,
            protected,
            closed,
        }
    }

    pub(super) fn finish(&mut self, output: &Value) -> Result<()> {
        let results: Vec<StopResult> = serde_json::from_value(output["profiles"].clone())?;
        anyhow::ensure!(
            results.len() == self.rows.len()
                && self
                    .rows
                    .iter()
                    .zip(&results)
                    .all(|(row, result)| row.target.id == result.id),
            "Не удалось сопоставить результаты с профилями"
        );
        for (row, result) in self.rows.iter_mut().zip(results) {
            row.outcome = Some(result.state);
        }
        Ok(())
    }

    fn details(&self, ui: &mut Ui, p: Palette) {
        ScrollArea::vertical()
            .id_salt("batch-stop-list")
            .max_height((ui.ctx().screen_rect().height() * 0.41).min(325.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 16.);
                ui.spacing_mut().item_spacing.y = 5.;
                for row in &self.rows {
                    let (status, ink) = match row.outcome {
                        None if row.isolated => ("Изолированно", p.muted),
                        None => ("Локально", p.muted),
                        Some(StopState::Stopped) => ("Закрыт", p.green),
                        Some(StopState::AlreadyClosed) => ("Уже закрыт", p.muted),
                        Some(StopState::Replaced) => ("Открыт заново", p.accent),
                        Some(StopState::Webdriver) => ("Под управлением Selenium", p.muted),
                        Some(StopState::Busy) => ("Занят", p.accent),
                        Some(StopState::Failed) => ("Ошибка закрытия", p.red),
                    };
                    ui.horizontal(|ui| {
                        ui.set_height(42.);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width() - 208.);
                            ui.spacing_mut().item_spacing.y = 0.;
                            ui.add(Label::new(&row.name).truncate())
                                .on_hover_text(&row.name);
                            let id = row.target.id.to_string();
                            if ui
                                .neon_link(RichText::new(&id[..8]).monospace().size(12.))
                                .on_hover_text(format!("Скопировать ID · {id}"))
                                .clicked()
                            {
                                ui.ctx().copy_text(id);
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.colored_label(ink, status);
                        });
                    });
                    ui.separator();
                }
            });
    }
}

impl Launcher {
    pub(super) fn show_batch_stop(&mut self, ctx: &Context, p: Palette) {
        let Some(review) = &self.batch_stop else {
            return;
        };
        let pending = self.job.is_some();
        let done = review.rows.iter().all(|row| row.outcome.is_some());
        let mut dismiss = false;
        let mut submit = false;
        let modal = Modal::new(Id::new("batch-stop"))
            .frame(p.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width(490.);
                ui.spacing_mut().item_spacing.y = 12.;
                if done {
                    heading(ui, "Результат закрытия", 21.);
                    let stopped = review.rows.iter().filter(|row| row.outcome == Some(StopState::Stopped)).count();
                    let failed = review.rows.iter().filter(|row| row.outcome == Some(StopState::Failed)).count();
                    ui.horizontal(|ui| {
                        ui.label("Закрыто");
                        ui.colored_label(p.green, stopped.to_string());
                        ui.colored_label(p.muted, "·");
                        ui.label("Пропущено");
                        ui.colored_label(p.accent, (review.rows.len() - stopped - failed).to_string());
                        if failed > 0 {
                            ui.colored_label(p.muted, "·");
                            ui.label("Ошибок");
                            ui.colored_label(p.red, failed.to_string());
                        }
                    });
                } else {
                    heading(ui, "Закрыть выбранные профили?", 21.);
                    ui.label("Все вкладки этих профилей закроются. Несохранённые изменения могут потеряться.");
                }
                review.details(ui, p);
                if review.protected > 0 || review.closed > 0 {
                    ui.horizontal(|ui| {
                        ui.colored_label(p.muted, "Вне списка");
                        for (title, count) in [("Selenium", review.protected), ("Уже закрыты", review.closed)] {
                            if count > 0 {
                                ui.colored_label(p.muted, "·");
                                ui.colored_label(p.muted, title);
                                ui.colored_label(p.accent, count.to_string());
                            }
                        }
                    });
                }
                if !done {
                    ui.colored_label(p.muted, "Занятые и повторно открытые профили останутся открытыми.");
                }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.), Layout::right_to_left(Align::Center), |ui| {
                    if pending {
                        ui.spinner();
                        ui.label("Закрываем профили…");
                    } else if done {
                        dismiss = action(ui, "Готово", p).clicked();
                    } else {
                        let text = format!("Закрыть профили   ·   {}", review.rows.len());
                        submit = action(ui, &text, p).clicked();
                        dismiss = ui.neon_button("Отмена").clicked();
                    }
                });
            });
        if pending || self.confirm_close {
            return;
        }
        if dismiss || modal.should_close() {
            self.batch_stop = None;
        } else if submit {
            let targets = review.rows.iter().map(|row| row.target).collect();
            self.send(ctx, Rpc::StopBatch { targets });
        }
    }
}
