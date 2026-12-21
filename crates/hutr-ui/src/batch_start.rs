use super::*;
use hutr_core::scenario_inputs::Variables;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(PartialEq)]
enum Outcome {
    Opened,
    Waiting,
    Existing,
    Cancelled,
    Failed(String),
}

enum FollowUp {
    Run(Uuid),
    StartupPage(Uuid, usize),
}

struct Row {
    id: Uuid,
    name: String,
    isolated: bool,
    outcome: Option<Outcome>,
    run: Option<Uuid>,
    scenario_error: Option<String>,
    failed_page: Option<usize>,
}

impl Row {
    fn update(&mut self, value: &Value) -> Result<()> {
        anyhow::ensure!(
            value["id"].as_str().and_then(|v| v.parse::<Uuid>().ok()) == Some(self.id),
            "Неверный порядок результатов запуска"
        );
        if let Some(runtime) = value["runtime"].as_str() {
            self.isolated = runtime == "isolated";
        }
        let outcome = if let Some(message) = value["error"].as_str() {
            Outcome::Failed(message.to_owned())
        } else if value["alreadyRunning"] == true {
            Outcome::Existing
        } else {
            match value["state"].as_str() {
                Some("running") => Outcome::Opened,
                Some("waiting_proxy") => Outcome::Waiting,
                Some("cancelled") => Outcome::Cancelled,
                _ => anyhow::bail!("Неизвестный результат запуска"),
            }
        };
        self.run = value
            .get("run")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        self.scenario_error = value["scenarioError"].as_str().map(str::to_owned);
        self.failed_page = value["startPageNumber"].as_u64()
            .filter(|&n| n > 0 && value["stage"] == "start_urls")
            .and_then(|n| n.try_into().ok());
        self.outcome = Some(outcome);
        Ok(())
    }

    fn snapshot<'a>(&self, state: &'a Value) -> Option<&'a Value> {
        let id = self.run?.to_string();
        state["runs"].as_array()?.iter().find(|run| run["id"] == id)
    }

    fn failed(&self, state: &Value) -> bool {
        matches!(self.outcome, Some(Outcome::Failed(_)))
            || self.scenario_error.is_some()
            || self
                .snapshot(state)
                .is_some_and(|run| run["state"] == "failed")
    }

    fn cancelled_and_closed(&self, state: &Value) -> bool {
        let id = self.id.to_string();
        self.outcome == Some(Outcome::Cancelled)
            && state["config"]["profiles"][&id].is_object()
            && state["sessions"][&id].is_null()
    }

    fn show(
        &self,
        ui: &mut Ui,
        p: Palette,
        current: bool,
        state: &Value,
        done: bool,
    ) -> Option<FollowUp> {
        let (status, ink) = match &self.outcome {
            None if current => ("Открывается", p.accent),
            None => ("В очереди", p.muted),
            Some(Outcome::Opened) => ("Открыт", p.green),
            Some(Outcome::Existing) => ("Уже открыт", p.muted),
            Some(Outcome::Waiting) => ("Ожидает подключения", p.accent),
            Some(Outcome::Cancelled) => ("Отменён", p.muted),
            Some(Outcome::Failed(_)) => ("Не открыт", p.red),
        };
        ui.horizontal(|ui| {
            ui.set_height(42.);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 195.);
                ui.spacing_mut().item_spacing.y = 2.;
                ui.spacing_mut().interact_size.y = 18.;
                ui.add(Label::new(&self.name).truncate())
                    .on_hover_text(&self.name);
                ui.horizontal(|ui| {
                    let id = self.id.to_string();
                    if ui
                        .neon_link(RichText::new(&id[..8]).monospace().size(12.))
                        .on_hover_text(format!("Скопировать ID · {id}"))
                        .clicked()
                    {
                        ui.ctx().copy_text(id);
                    }
                    let runtime = if self.isolated {
                        "Изолированно"
                    } else {
                        "Локально"
                    };
                    ui.label(RichText::new(runtime).size(12.5).color(p.muted));
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(ink, status);
                if current {
                    ui.add(Spinner::new().size(16.).color(ink));
                }
            });
        });
        if let Some(Outcome::Failed(reason)) = &self.outcome {
            ui.add(Label::new(RichText::new(reason).size(14.).color(p.red)).wrap());
            if let Some(page) = self.failed_page {
                if done && state["config"]["profiles"][self.id.to_string()].is_object()
                    && ui.neon_link("Проверить стартовые страницы").clicked()
                {
                    return Some(FollowUp::StartupPage(self.id, page));
                }
            }
        }
        if let Some(reason) = &self.scenario_error {
            ui.colored_label(p.red, format!("Сценарий не запущен. {reason}"));
        }
        let id = self.run?;
        let Some(run) = self.snapshot(state) else {
            ui.colored_label(
                p.muted,
                if done {
                    "Результат недоступен"
                } else {
                    "Сценарий запускается…"
                },
            );
            return None;
        };
        let status = run["state"].as_str().unwrap_or_default();
        let color = match status {
            "completed" => p.green,
            "ambiguous" | "failed" => p.red,
            "cancelled" => p.muted,
            _ => p.accent,
        };
        let (step, total) = journal::progress(run);
        ui.horizontal(|ui| {
            ui.colored_label(color, journal::run_status(status));
            ui.colored_label(p.muted, format!("·  Шаг {step} из {total}"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                (done
                    && ui
                        .neon_link(RichText::new("Подробнее").color(p.accent))
                        .on_hover_text("Перейти к этому запуску")
                        .clicked())
                .then_some(FollowUp::Run(id))
            })
            .inner
        })
        .inner
    }
}

pub(super) struct Review {
    rows: Vec<Row>,
    scenario_name: Option<String>,
    updates: mpsc::Receiver<(usize, Value)>,
    cancel: Arc<AtomicBool>,
    done: bool,
}

impl Review {
    pub(super) fn cancel_queue(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub(super) fn start(
        state: &Value,
        ids: Vec<Uuid>,
        ctx: &Context,
        plan: Option<(Uuid, Variables)>,
    ) -> (Self, Rpc) {
        let (scenario, inputs) = plan.unzip();
        let scenario_name = scenario
            .map(|id| views::name(&state["config"]["scenarios"][id.to_string()]).to_owned());
        let rows = ids
            .iter()
            .map(|&id| {
                let item = &state["config"]["profiles"][id.to_string()];
                Row {
                    id,
                    name: views::name(item).to_owned(),
                    isolated: item["settings"]["runtime"] == "isolated",
                    outcome: None,
                    run: None,
                    scenario_error: None,
                    failed_page: None,
                }
            })
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, updates) = mpsc::channel();
        let ctx = ctx.clone();
        let observe: hutr_launcher::commands::BatchObserver = Box::new(move |results| {
            if let Some(row) = results.last() {
                if tx.send((results.len() - 1, row.clone())).is_err() {
                    return false;
                }
                ctx.request_repaint();
            }
            !flag.load(Ordering::Acquire)
        });
        (
            Self {
                rows,
                scenario_name,
                updates,
                cancel,
                done: false,
            },
            Rpc::StartBatch {
                ids,
                scenario,
                inputs: inputs.unwrap_or_default(),
                expected_scenario: scenario
                    .map(|id| state["config"]["scenarios"][id.to_string()].clone()),
                observe: Some(observe),
            },
        )
    }

    pub(super) fn finish(&mut self, output: &Value) -> Result<()> {
        let results = output["profiles"]
            .as_array()
            .filter(|items| items.len() == self.rows.len())
            .ok_or_else(|| anyhow::anyhow!("Неполный результат группового запуска"))?;
        for (row, value) in self.rows.iter_mut().zip(results) {
            row.update(value)?;
        }
        self.done = true;
        Ok(())
    }

    fn update(&mut self) {
        if self.done {
            return;
        }
        for (index, value) in self.updates.try_iter() {
            if let Some(row) = self.rows.get_mut(index) {
                if let Err(error) = row.update(&value) {
                    row.outcome = Some(Outcome::Failed(error.to_string()));
                }
            }
        }
    }

    fn summary(&self, ui: &mut Ui, p: Palette, state: &Value) {
        let mut totals = [0usize; 10];
        for row in &self.rows {
            match &row.outcome {
                Some(Outcome::Opened) => totals[0] += 1,
                Some(Outcome::Waiting) => totals[1] += 1,
                Some(Outcome::Existing) => totals[2] += 1,
                Some(Outcome::Failed(_)) => totals[3] += 1,
                Some(Outcome::Cancelled) => totals[4] += 1,
                None => (),
            }
            if row.scenario_error.is_some() {
                totals[8] += 1;
            } else if let Some(run) = row.snapshot(state) {
                match run["state"].as_str() {
                    Some("completed") => totals[5] += 1,
                    Some("running" | "queued" | "waiting_proxy") => totals[6] += 1,
                    Some("paused" | "ambiguous") => totals[7] += 1,
                    Some("failed") => totals[8] += 1,
                    Some("cancelled") => totals[9] += 1,
                    _ => (),
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 20.;
            ui.spacing_mut().item_spacing = vec2(7., 4.);
            let mut first = true;
            for (count, (label, color)) in totals.into_iter().zip([
                ("Открыто", p.green),
                ("Ожидают", p.accent),
                ("Уже открыты", p.muted),
                ("Не открыто", p.red),
                ("Отменено", p.muted),
                ("Завершено", p.green),
                ("В работе", p.accent),
                ("Приостановлено", p.accent),
                ("Ошибок сценария", p.red),
                ("Остановлено", p.muted),
            ]) {
                if count == 0 {
                    continue;
                }
                ui.horizontal(|ui| {
                    if !first {
                        ui.colored_label(p.muted, "·");
                    }
                    ui.label(label);
                    ui.colored_label(color, count.to_string());
                });
                first = false;
            }
        });
    }
}

impl Launcher {
    pub(super) fn show_batch_start(&mut self, ctx: &Context, p: Palette) {
        let Some(review) = self.batch_start.as_mut() else {
            return;
        };
        review.update();
        let completed = review
            .rows
            .iter()
            .filter(|row| row.outcome.is_some())
            .count();
        let total = review.rows.len();
        let cancelling = review.cancel.load(Ordering::Acquire);
        let mut close = false;
        let mut select_failed = false;
        let mut select_cancelled = false;
        let mut detail = None;
        let modal = Modal::new(Id::new("batch-start"))
            .frame(p.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width(506.);
                ui.spacing_mut().item_spacing.y = 10.;
                if review.done {
                    heading(ui, "Результат запуска", 21.);
                    review.summary(ui, p, &self.state);
                } else {
                    ui.horizontal(|ui| {
                        heading(ui, "Открытие профилей", 21.);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.colored_label(p.muted, format!("{completed} из {total}"));
                        });
                    });
                    ui.add(
                        ProgressBar::new(completed as f32 / total.max(1) as f32)
                            .desired_height(5.)
                            .fill(p.primary),
                    );
                }
                if let Some(name) = &review.scenario_name {
                    ui.add(
                        Label::new(RichText::new(format!("Сценарий  ·  {name}")).color(p.accent))
                            .truncate(),
                    )
                    .on_hover_text(name);
                }
                ScrollArea::vertical()
                    .id_salt("batch-start-list")
                    .max_height((ctx.screen_rect().height() - 267.).clamp(128., 350.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width() - 16.);
                        ui.spacing_mut().item_spacing.y = 5.;
                        for (index, row) in review.rows.iter().enumerate() {
                            ui.separator();
                            if let Some(id) = row.show(
                                ui,
                                p,
                                !review.done && index == completed,
                                &self.state,
                                review.done,
                            ) {
                                detail = Some(id);
                            }
                        }
                    });
                if !review.done {
                    if total == 1 {
                        return;
                    }
                    ui.colored_label(
                        p.muted,
                        "Отмена затронет только профили в очереди. Текущий запуск продолжится.",
                    );
                }
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 38.),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        if review.done {
                            close = action(ui, "Готово", p).clicked();
                            if review.rows.iter().any(|row| row.failed(&self.state)) {
                                select_failed = ui.neon_button("Выделить с ошибками").clicked();
                            }
                            if review.rows.iter().any(|row| row.cancelled_and_closed(&self.state)) {
                                select_cancelled = ui.neon_button("Выделить отменённые")
                                    .on_hover_text("Выделить пропущенные профили, которые ещё не открыты")
                                    .clicked();
                            }
                        } else if cancelling {
                            ui.label("Завершаем текущий запуск…");
                        } else if ui
                            .add_enabled(completed + 1 < total, GlowButton::new("Отменить очередь"))
                            .clicked()
                        {
                            review.cancel_queue();
                        }
                    },
                );
            });
        if !review.done || self.confirm_close {
            return;
        }
        if select_failed || select_cancelled {
            self.selected = review
                .rows
                .iter()
                .filter(|row| if select_cancelled {
                    row.cancelled_and_closed(&self.state)
                } else {
                    row.failed(&self.state)
                })
                .map(|row| row.id)
                .collect();
            close = true;
        }
        if let Some(follow_up) = detail {
            match follow_up {
                FollowUp::Run(id) => {
                    self.journal.focus = Some(id);
                    self.page = Page::Runs;
                }
                FollowUp::StartupPage(id, page) => {
                    let profile = &self.state["config"]["profiles"][id.to_string()];
                    self.edit(Editor::for_failed_page(id, profile, page));
                }
            }
            close = true;
        }
        if close || modal.should_close() {
            self.batch_start = None;
        }
    }
}
