use crate::model::{Scenario, Step, StepAction};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

pub type Variables = BTreeMap<String, String>;

const MAX_BYTES: usize = 16 * 1024;

pub fn valid_variable(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().enumerate().all(|(index, value)| {
            value.is_ascii_alphabetic() || value == b'_' || (index > 0 && value.is_ascii_digit())
        })
}

fn parts(mut text: &str) -> Result<(Vec<(&str, &str)>, &str)> {
    ensure!(text.len() <= MAX_BYTES, "Шаблон длиннее 16 КиБ");
    let mut items = Vec::new();
    while let Some((prefix, remaining)) = text.split_once("{{") {
        ensure!(
            !prefix.contains("}}"),
            "Лишние закрывающие скобки в шаблоне"
        );
        let (key, tail) = remaining
            .split_once("}}")
            .context("Закройте переменную двумя фигурными скобками")?;
        ensure!(
            valid_variable(key),
            "Начните имя с латинской буквы или подчёркивания. Допустимы цифры, максимальная длина 64 символа"
        );
        items.push((prefix, key));
        text = tail;
    }
    ensure!(!text.contains("}}"), "Лишние закрывающие скобки в шаблоне");
    ensure!(
        !items.is_empty(),
        "Добавьте переменную, например {{{{city}}}}, или отключите шаблон"
    );
    Ok((items, text))
}

impl Step {
    pub fn input_names(&self) -> Result<Vec<&str>> {
        if !self.template {
            return Ok(Vec::new());
        }
        let text = match &self.action {
            StepAction::Fill { value, .. } => value,
            StepAction::Check {
                condition,
                expected: Some(text),
                ..
            } if condition.needs_text() => text,
            _ => bail!("Шаблон доступен только для заполнения поля и проверки текста"),
        };
        Ok(parts(text)?.0.into_iter().map(|(_, key)| key).collect())
    }

    fn bind(&mut self, inputs: &Variables) -> Result<()> {
        if !self.template {
            return Ok(());
        }
        let text = match &mut self.action {
            StepAction::Fill { value, .. } => value,
            StepAction::Check {
                expected: Some(text),
                ..
            } => text,
            _ => bail!("В шаге нет текстового шаблона"),
        };
        let (chunks, tail) = parts(text)?;
        let mut result = String::new();
        for (prefix, key) in chunks {
            let value = inputs
                .get(key)
                .with_context(|| format!("Заполните переменную {key}"))?;
            ensure!(
                result.len() + prefix.len() + value.len() <= MAX_BYTES,
                "Текст после подстановки длиннее 16 КиБ"
            );
            result.push_str(prefix);
            result.push_str(value);
        }
        result.push_str(tail);
        ensure!(
            result.len() <= MAX_BYTES,
            "Текст после подстановки длиннее 16 КиБ"
        );
        *text = result;
        self.template = false;
        self.validate()
    }
}

impl Scenario {
    pub fn input_names(&self) -> Result<Vec<String>> {
        let mut keys = BTreeSet::new();
        for step in &self.steps {
            keys.extend(step.input_names()?);
            ensure!(keys.len() <= 32, "В сценарии доступно до 32 переменных");
        }
        Ok(keys.into_iter().map(str::to_owned).collect())
    }

    pub fn bind(mut self, inputs: &Variables) -> Result<Self> {
        let keys = self.input_names()?;
        for key in &keys {
            let value = inputs
                .get(key)
                .with_context(|| format!("Заполните переменную {key}"))?;
            ensure!(!value.trim().is_empty(), "Заполните переменную {key}");
            ensure!(value.len() <= 8192, "Значение {key} длиннее 8 КиБ");
        }
        ensure!(
            inputs.len() == keys.len(),
            "Переданы лишние переменные сценария"
        );
        for (index, step) in self.steps.iter_mut().enumerate() {
            step.bind(inputs)
                .map_err(|e| anyhow::anyhow!("Шаг {}. {e}", index + 1))?;
        }
        Ok(self)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/scenario_inputs.rs"]
mod tests;
