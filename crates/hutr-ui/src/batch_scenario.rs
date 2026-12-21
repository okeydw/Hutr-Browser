use super::*;
use hutr_core::{model::Scenario, scenario_inputs::Variables};
use anyhow::{ensure, Context as _};

pub(super) struct Setup {
    ids: Vec<Uuid>,
    skipped: usize,
    selected: Option<Uuid>,
    source: Value,
    values: Variables,
    error: Option<String>,
    key: Uuid,
}

impl Setup {
    pub(super) fn new(ids: Vec<Uuid>, selected_count: usize) -> Self {
        Self {
            skipped: selected_count.saturating_sub(ids.len()),
            ids,
            selected: None,
            source: Value::Null,
            values: Variables::new(),
            error: None,
            key: Uuid::new_v4(),
        }
    }

    pub(super) fn choose(&mut self, id: Uuid, source: &Value) {
        self.selected = Some(id);
        self.source = source.clone();
        self.key = Uuid::new_v4();
        self.values.clear();
        self.error = None;
        match scenario_values::empty(source) {
            Ok(values) => self.values = values,
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn check(&self, state: &Value) -> Result<Uuid> {
        let id = self.selected.context("Выберите сценарий")?;
        ensure!(
            state["config"]["scenarios"][id.to_string()] == self.source,
            "Сценарий изменён. Выберите его заново."
        );
        for profile in &self.ids {
            let key = profile.to_string();
            ensure!(
                state["config"]["profiles"][&key].is_object() && state["sessions"][&key].is_null(),
                "Список закрытых профилей изменился. Вернитесь к выбору профилей."
            );
        }
        let scenario: Scenario = serde_json::from_value(self.source.clone())?;
        scenario.bind(&self.values)?;
        Ok(id)
    }

    fn fields(&mut self, ui: &mut Ui, p: Palette, state: &Value) {
        let config = &state["config"];
        let profiles = &config["profiles"];
        let scenarios = &config["scenarios"];
        ui.spacing_mut().item_spacing.y = 6.;
        ui.spacing_mut().interact_size.y = 24.;
        ui.horizontal_wrapped(|ui| {
            ui.label("К запуску");
            ui.colored_label(p.accent, self.ids.len().to_string());
            if self.skipped != 0 {
                ui.colored_label(
                    p.muted,
                    format!("·  Уже открыты и будут пропущены  {}", self.skipped),
                );
            }
        });
        let names = self
            .ids
            .iter()
            .map(|id| views::name(&profiles[id.to_string()]))
            .collect::<Vec<_>>();
        ui.add(Label::new(RichText::new(names.join(", ")).color(p.muted)).truncate())
            .on_hover_text(names.join("\n"));
        controls::caption(ui, "Сохранённый сценарий");
        let mut choice = self.selected;
        let current = choice
            .map(|id| views::name(&scenarios[id.to_string()]))
            .unwrap_or("Выберите сценарий");
        controls::select("batch-scenario")
            .width(ui.available_width())
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (id, item) in views::entries(scenarios) {
                    let steps = item["steps"].as_array().map_or(0, Vec::len);
                    let label = format!(
                        "{}   ·   Шагов {}   ·   {}",
                        views::name(item),
                        steps,
                        &id.to_string()[..8]
                    );
                    controls::option(ui, &mut choice, Some(id), label);
                }
            });
        if let Some(id) = choice {
            let source = &scenarios[id.to_string()];
            if choice != self.selected {
                self.choose(id, source);
            } else if source != &self.source {
                self.selected = None;
                self.values.clear();
                self.error = Some("Сценарий изменён или удалён. Выберите его заново.".into());
            }
        }
        ui.colored_label(
            p.muted,
            "Сценарий запустится в первой вкладке каждого профиля.",
        );
        let edited = ui
            .push_id(self.key, |ui| {
                scenario_values::show(ui, p, &mut self.values)
            })
            .inner;
        if edited {
            self.error = None;
        }
    }
}

impl Launcher {
    pub(super) fn show_batch_scenario(&mut self, ctx: &Context, p: Palette) {
        let Some(setup) = &mut self.batch_scenario else {
            return;
        };
        let mut cancel = false;
        let mut submit = false;
        let dialog = Modal::new(Id::new("batch-scenario-setup"))
            .frame(p.dialog_frame().inner_margin(22))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 88.).min(540.));
                ui.spacing_mut().item_spacing.y = 10.;
                heading(ui, "Открыть со сценарием", 21.);
                ScrollArea::vertical()
                    .id_salt("batch-scenario-fields")
                    .max_height((ctx.screen_rect().height() - 244.).clamp(170., 448.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 12.);
                        setup.fields(ui, p, &self.state);
                    });
                if let Some(error) = &setup.error {
                    ui.colored_label(p.red, error);
                }
                ui.separator();
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 38.),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        let ready = setup.selected.is_some() && self.job.is_none();
                        submit = ui
                            .add_enabled_ui(ready, |ui| {
                                action(ui, &format!("Запустить   ·   {}", setup.ids.len()), p)
                            })
                            .inner
                            .clicked();
                        cancel = ui.neon_button("Отмена").clicked();
                    },
                );
            });
        if self.confirm_close {
            return;
        }
        if cancel || dialog.should_close() {
            self.batch_scenario = None;
        } else if submit {
            match setup.check(&self.state) {
                Err(error) => setup.error = Some(error.to_string()),
                Ok(id) => {
                    let setup = self.batch_scenario.take().unwrap();
                    let (review, task) = batch_start::Review::start(
                        &self.state,
                        setup.ids,
                        ctx,
                        Some((id, setup.values)),
                    );
                    self.batch_start = Some(review);
                    self.send(ctx, task);
                }
            }
        }
    }
}
