use super::*;
use hutr_core::scenario_inputs::Variables;
use hutr_sdk::ScenarioInfo;

impl Manager {
    pub fn list_scenarios(&self) -> Result<Vec<ScenarioInfo>> {
        let config = self.store.snapshot()?;
        let mut rows = Vec::new();
        for (&id, scenario) in &config.scenarios {
            rows.push(ScenarioInfo {
                id, name: scenario.name.clone(), step_count: scenario.steps.len(), inputs: scenario.input_names()?,
            });
        }
        rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.id));
        Ok(rows)
    }

    pub(super) fn interrupted_runs<'a>(journal: &'a [Value], config: &'a Config) -> impl Iterator<Item = RunData> + 'a {
        journal.iter().rev().filter_map(|row| {
            let item = &row["details"];
            if row["type"] != "run.state.changed" || item["state"] != "interrupted" {
                return None;
            }
            let scenario_id = item["scenarioId"].as_str()?.parse().ok()?;
            Some(RunData {
                created: Instant::now(),
                started_at: item["startedAt"].as_u64()?,
                id: item["id"].as_str()?.parse().ok()?,
                profile_id: item["profileId"].as_str()?.parse().ok()?,
                scenario_id,
                name: config.scenarios.get(&scenario_id).map(|s| s.name.clone()).unwrap_or_else(|| "Удалённый сценарий".into()),
                state: "interrupted",
                step: item["step"].as_u64()? as usize,
                total: item["total"].as_u64()? as usize,
                results: Vec::new(),
                screenshot_steps: Vec::new(),
                error: Some("Hutr завершился без итогового статуса. Проверьте результат последнего действия перед новым запуском.".into()),
            })
        })
    }

    pub async fn get_run(&self, id: Uuid, wait_ms: u64) -> Result<Value> {
        ensure!(wait_ms <= 30_000, "Ожидание запуска ограничено 30 000 мс");
        let found = self.runs.lock().unwrap().get(&id).cloned();
        let Some(run) = found else {
            let (journal, _) = self.journal.snapshot(&self.store)?;
            let config = self.store.snapshot()?;
            let saved = Self::interrupted_runs(&journal, &config).find(|run| run.id == id)
                .context("Запуск не найден в текущем экземпляре Hutr")?;
            return Ok(serde_json::to_value(saved)?);
        };
        if wait_ms > 0 {
            let mut ready = run.ready.subscribe();
            let _ = tokio::time::timeout(Duration::from_millis(wait_ms), ready.wait_for(|done| *done)).await;
        }
        let snapshot = run.data.lock().unwrap().clone();
        Ok(serde_json::to_value(snapshot)?)
    }

    pub async fn execute(&self, id: Uuid, tab: Option<&str>, step: Step) -> Result<Value> {
        let session = self.session(id)?;
        let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
        ensure!(session.gateway.as_ref().is_none_or(|value| value.active().is_some()), "Профиль ожидает прокси");
        self.do_step(&session, tab, &step).await
    }

    pub async fn move_cursor(&self, id: Uuid, spec: hutr_sdk::CursorMoveSpec) -> Result<Value> {
        let session = self.session(id)?;
        let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
        session.browser.move_cursor(&spec).await
    }

    pub async fn cdp_call(&self, id: Uuid, tab: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let session = self.session(id)?;
        let _operation = session.operation.try_lock().context("Профиль занят сценарием")?;
        session.browser.cdp_call(tab, method, params).await
    }

    async fn do_step(&self, session: &Session, tab: Option<&str>, step: &Step) -> Result<Value> {
        ensure!(!step.template, "Передайте переменные при запуске сохранённого сценария");
        step.validate()?;
        let dir = hutr_core::paths::AppDirs::load(&self.data).screenshots_dir();
        let action = session.browser.execute(tab, &step.action, &dir);
        let limit = step.timeout_ms.or_else(|| matches!(step.action, StepAction::Wait { .. } | StepAction::Check { .. }).then_some(10000));
        match limit {
            Some(ms) => tokio::time::timeout(Duration::from_millis(ms), action).await
                .with_context(|| match &step.action {
                    StepAction::Check { condition, .. } => format!("Условие «{}» не выполнено за {ms} мс", condition.label()),
                    _ => format!("Истекло время выполнения шага ({ms} мс)"),
                })?,
            None => action.await,
        }
    }

    pub async fn scenario_tabs(&self, id: Uuid) -> Result<Value> {
        let session = self.session(id)?;
        let tabs = tokio::time::timeout(Duration::from_secs(4), session.browser.scenario_tabs())
            .await.context("Не удалось получить вкладки за 4 секунды")??;
        Ok(json!({"tabChoices":tabs, "profile":id}))
    }

    pub async fn list_tabs(&self, id: Uuid) -> Result<Value> {
        let session = self.session(id)?;
        let tabs = tokio::time::timeout(Duration::from_secs(5), session.browser.list_tabs())
            .await.context("Не удалось получить список вкладок")??;
        Ok(json!({"tabs": tabs, "profile": id}))
    }

    pub async fn open_tab(&self, id: Uuid, url: Option<&str>, background: bool) -> Result<Value> {
        let session = self.session(id)?;
        session.browser.open_tab(url, background).await
    }

    pub async fn activate_tab(&self, id: Uuid, tab: &str) -> Result<Value> {
        let session = self.session(id)?;
        session.browser.activate_tab(tab).await
    }

    pub async fn close_tab(&self, id: Uuid, tab: &str) -> Result<Value> {
        let session = self.session(id)?;
        session.browser.close_tab(tab).await
    }

    pub(super) fn remember_run(&self, id: Uuid, run: Arc<Run>) {
        let mut runs = self.runs.lock().unwrap();
        if runs.len() >= 256 {
            let oldest = runs.values().filter_map(|run| {
                let data = run.data.lock().unwrap();
                matches!(data.state, "completed" | "failed" | "cancelled").then_some((data.created, data.id))
            }).min();
            if let Some((_, id)) = oldest { runs.remove(&id); }
        }
        runs.insert(id, run);
    }

    pub fn prepare_scenario(&self, id: Uuid, inputs: &Variables, expected: Option<&Value>) -> Result<Scenario> {
        let scenario = self.store.snapshot()?.scenarios.remove(&id)
            .context("Сценарий не найден")?;
        if let Some(expected) = expected {
            ensure!(serde_json::to_value(&scenario)? == *expected, "Сценарий изменён. Выберите его заново.");
        }
        scenario.bind(inputs)
    }

    pub fn run(self: &Arc<Self>, profile: Uuid, scenario: Uuid, tab: Option<String>) -> Result<Uuid> {
        let prepared = self.prepare_scenario(scenario, &Variables::new(), None)?;
        self.run_prepared(profile, scenario, prepared, tab)
    }

    pub fn run_prepared(self: &Arc<Self>, profile: Uuid, scenario_id: Uuid, scenario: Scenario, tab: Option<String>) -> Result<Uuid> {
        let session = self.session(profile)?;
        self.run_in_session(profile, session, scenario_id, scenario, tab)
    }

    pub(crate) fn run_for_start(self: &Arc<Self>, target: hutr_sdk::StopTarget, scenario_id: Uuid, scenario: Scenario) -> Result<Uuid> {
        let session = self.session(target.id)?;
        ensure!(session.instance_id == target.instance_id && session.webdriver_id.is_none(), "Профиль перезапущен. Сценарий пропущен");
        self.run_in_session(target.id, session, scenario_id, scenario, None)
    }

    fn run_in_session(self: &Arc<Self>, profile: Uuid, session: Arc<Session>, scenario_id: Uuid, scenario: Scenario, tab: Option<String>) -> Result<Uuid> {
        let target = match tab {
            Some(tab) => {
                ensure!(session.browser.has_target(&tab), "Выбранная вкладка уже закрыта. Обновите список вкладок");
                tab
            }
            None => session.browser.default_target().context("У профиля нет открытых вкладок")?,
        };
        for (i, step) in scenario.steps.iter().enumerate() {
            step.validate().map_err(|e| anyhow::anyhow!("Шаг {}. {e}", i + 1))?;
        }
        let guard = session.operation.clone().try_lock_owned().context("Профиль занят сценарием")?;
        let id = Uuid::new_v4();
        let started_at = now();
        let lease = self.journal.begin_run(&self.store, &self.data, profile, id, scenario_id, started_at, scenario.steps.len())?;
        let (control, receiver) = watch::channel(Control::Continue);
        let run = Arc::new(Run { control, ready: watch::channel(false).0, data: Mutex::new(RunData {
            created: Instant::now(), started_at, id, profile_id: profile, scenario_id, name: scenario.name, state: "queued", step: 0, total: scenario.steps.len(),
            results: Vec::new(), screenshot_steps: Vec::new(), error: None,
        }) });
        self.remember_run(id, run.clone());
        let manager = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = session.browser.wait_for_tab_close(&target) => {
                    if *run.control.borrow() == Control::Cancel {
                        manager.run_state(&run, "cancelled", None);
                    } else {
                        manager.run_state(&run, "failed", Some("Вкладка сценария закрыта".into()));
                    }
                }
                _ = manager.run_steps(run.clone(), receiver, session.clone(), scenario.steps, &target) => {}
            }
            drop(lease);
            drop(guard);
            run.ready.send_replace(true);
        });
        Ok(id)
    }

    pub fn control(&self, id: Uuid, control: Control) -> Result<()> {
        let runs = self.runs.lock().unwrap();
        let run = runs.get(&id).context("Сценарий не найден")?;
        let data = run.data.lock().unwrap();
        let status = data.state;
        ensure!(!matches!(status, "completed" | "failed" | "cancelled"), "Сценарий уже завершён");
        ensure!(!matches!(control, Control::Retry | Control::Skip) || status == "ambiguous", "Выберите действие только для прерванного шага");
        ensure!(status != "ambiguous" || matches!(control, Control::Retry | Control::Skip | Control::Cancel), "Выберите повтор, пропуск или остановку");
        if control != Control::Pause {
            run.ready.send_replace(false);
        }
        run.control.send_replace(control);
        Ok(())
    }

    async fn run_steps(&self, run: Arc<Run>, mut control: watch::Receiver<Control>, session: Arc<Session>, steps: Vec<Step>, tab: &str) {
        for (index, step) in steps.iter().enumerate() {
            run.data.lock().unwrap().step = index;
            let mut retried_read = false;
            let mut skipped = false;
            loop {
                let command = *control.borrow();
                if command == Control::Cancel {
                    self.run_state(&run, "cancelled", None);
                    return;
                }
                if command == Control::Pause {
                    self.run_state(&run, "paused", None);
                    let _ = control.changed().await;
                    continue;
                }
                if session.gateway.as_ref().is_some_and(|value| value.active().is_none()) {
                    self.run_state(&run, "waiting_proxy", None);
                    tokio::select! {
                        _ = control.changed() => {}
                        _ = tokio::time::sleep(Duration::from_millis(300)) => {}
                    }
                    continue;
                }
                self.run_state(&run, "running", None);
                if !session.browser.has_target(tab) {
                    self.run_state(&run, "failed", Some("Вкладка сценария закрыта".into()));
                    return;
                }
                let generation = session.gateway.as_deref().map(Gateway::generation);
                let result = tokio::select! {
                    biased;
                    _ = control.wait_for(|action| *action == Control::Cancel) => {
                        self.run_state(&run, "cancelled", None);
                        return;
                    }
                    result = self.do_step(&session, Some(tab), step) => result,
                };
                if *control.borrow() == Control::Cancel {
                    self.run_state(&run, "cancelled", None);
                    return;
                }
                let changed = generation != session.gateway.as_deref().map(Gateway::generation);
                match result {
                    Ok(output) if !changed || step.read_only() => {
                        let mut data = run.data.lock().unwrap();
                        if matches!(step.action, StepAction::Screenshot) {
                            data.screenshot_steps.push(index);
                        }
                        data.results.push(output);
                        break;
                    }
                    Err(_) if changed && step.read_only() && !retried_read => {
                        retried_read = true;
                    }
                    Err(error) if step.read_only() => {
                        self.run_state(&run, "failed", Some(error.to_string()));
                        return;
                    }
                    outcome => {
                        let reason = outcome.err().map_or_else(|| "Маршрут сменился во время выполнения".into(), |error| error.to_string());
                        self.run_state(&run, "ambiguous", Some(reason));
                        loop {
                            let command = *control.borrow_and_update();
                            match command {
                                Control::Cancel => {
                                    self.run_state(&run, "cancelled", None);
                                    return;
                                }
                                Control::Retry | Control::Skip => {
                                    if !run.control.send_if_modified(|current| {
                                        if *current != command { return false; }
                                        *current = Control::Continue;
                                        true
                                    }) { continue; }
                                    if command == Control::Skip {
                                        skipped = true;
                                        run.data.lock().unwrap().results.push(json!({"skipped":true}));
                                    }
                                    break;
                                }
                                _ => { let _ = control.changed().await; }
                            }
                        }
                        if skipped { break; }
                    }
                }
            }
            let data = run.data.lock().unwrap();
            self.event("run.step.finished", json!({
                "id":data.id, "profileId":data.profile_id, "scenarioId":data.scenario_id, "step":index, "total":data.total, "skipped":skipped
            }));
        }
        self.run_state(&run, "completed", None);
    }

    fn run_state(&self, run: &Run, state: &'static str, error: Option<String>) {
        let mut data = run.data.lock().unwrap();
        if data.state == state && data.error == error { return; }
        data.state = state;
        data.error = error;
        if matches!(state, "paused" | "ambiguous") {
            run.ready.send_replace(true);
        }
        self.event("run.state.changed", json!({
            "id":data.id, "profileId":data.profile_id, "scenarioId":data.scenario_id, "state":state, "step":data.step, "total":data.total
        }));
    }
}
