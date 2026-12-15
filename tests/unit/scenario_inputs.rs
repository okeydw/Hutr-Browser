use super::*;
use serde_json::{json, Value};

fn scenario(steps: Value) -> Scenario {
    serde_json::from_value(json!({"name":"Форма","steps":steps})).unwrap()
}

#[test]
fn template_binds_once_and_preserves_saved_steps_and_literal_braces() -> Result<()> {
    let source = json!([
        {"action":"fill","selector":"#city","template":true,"value":"{{city}} — {{city}}"},
        {"action":"check","selector":"#text","condition":"text_contains","template":true,"expected":"{{prefix}} {{city}}"},
        {"action":"fill","selector":"#literal","value":"{{city}}"}
    ]);
    let case = scenario(source.clone());
    assert_eq!(case.input_names()?, ["city", "prefix"]);
    let inputs = Variables::from([
        ("city".into(), "Омск {{prefix}}".into()),
        ("prefix".into(), "Город".into()),
    ]);
    let resolved = serde_json::to_value(case.clone().bind(&inputs)?)?;
    assert_eq!(
        resolved["steps"][0]["value"],
        "Омск {{prefix}} — Омск {{prefix}}"
    );
    assert_eq!(resolved["steps"][1]["expected"], "Город Омск {{prefix}}");
    assert_eq!(resolved["steps"][2]["value"], "{{city}}");
    assert!(resolved["steps"][0].get("template").is_none());
    assert_eq!(serde_json::to_value(case)?["steps"], source);
    Ok(())
}

#[test]
fn invalid_inputs_fail_before_running_without_echoing_values() {
    for s in [
        "{{}}",
        "{{2city}}",
        "{{ city }}",
        "missing",
        "{{city",
        "{{city}}}}",
        "}}x{{city}}",
    ] {
        let case = scenario(json!([{"action":"fill","selector":"#a","template":true,"value":s}]));
        assert!(case.steps[0].validate().is_err());
    }
    for value in [
        json!({"action":"open","url":"https://example.test/","template":true}),
        json!({"action":"click","selector":"#{{city}}","template":true}),
        json!({"action":"check","selector":"#city","condition":"visible","template":true}),
    ] {
        assert!(scenario(json!([value])).steps[0].validate().is_err());
    }
    let case = scenario(
        json!([{"action":"fill","template":true,"selector":"#a","value":"{{city}}{{city}}{{city}}"}]),
    );
    for inputs in [
        Variables::new(),
        Variables::from([("city".into(), " ".into())]),
        Variables::from([("city".into(), "DATA".repeat(1500))]),
        Variables::from([
            ("city".into(), "DATA".into()),
            ("extra".into(), "DATA".into()),
        ]),
    ] {
        let error = case.clone().bind(&inputs).err().unwrap();
        assert!(!error.to_string().contains("DATA"));
    }
    let too_many = (0..33).map(|i|json!({
        "action":"fill","selector":"#city","template":true,"value":format!("{{{{item{i}}}}}")
    })).collect::<Vec<_>>();
    assert!(scenario(json!(too_many)).input_names().is_err());
}
