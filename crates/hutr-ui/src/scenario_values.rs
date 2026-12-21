use super::*;
use hutr_core::{model::Scenario, scenario_inputs::Variables};

pub(super) fn empty(source: &Value) -> Result<Variables> {
    let scenario = serde_json::from_value::<Scenario>(source.clone())?;
    Ok(scenario
        .input_names()?
        .into_iter()
        .map(|name| (name, String::new()))
        .collect())
}

pub(super) fn show(ui: &mut Ui, p: Palette, values: &mut Variables) -> bool {
    if values.is_empty() {
        return false;
    }
    ui.separator();
    heading(ui, "Данные запуска", 16.);
    ui.colored_label(p.muted, "Для тестовых данных. Не вводите пароли и токены.");
    let mut edited = false;
    for (key, text) in values {
        controls::caption(ui, key);
        edited |= ui
            .add(controls::Field::new(
                TextEdit::singleline(text)
                    .id_salt(("run-input", key))
                    .desired_width(f32::INFINITY)
                    .hint_text(theme::hint(p, format!("Значение для {key}"))),
            ))
            .changed();
    }
    edited
}
