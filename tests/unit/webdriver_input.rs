use super::*;
use plan::parse;

fn assert_error(body: Value, expected: &str) {
    let err = parse(&body, &HashMap::new())
        .err()
        .expect("invalid plan accepted");
    assert_eq!(err.downcast_ref::<DriverError>().unwrap().code, expected);
}

#[test]
fn action_sources_are_zipped_into_ticks_with_shared_deadlines() {
    let body = json!({"actions":[
        {"id":"mouse","type":"pointer","parameters":{"pointerType":"mouse"},"actions":[
            {"type":"pointerMove","origin":"viewport","duration":22,"x":5,"y":0},
            {"type":"pointerDown","button":0},
            {"type":"pointerMove","origin":"pointer","x":-3,"y":12,"duration":18},
            {"type":"pointerUp","button":0}]},
        {"id":"keys","type":"key","actions":[
            {"type":"keyDown","value":"\u{e008}"},{"type":"pause","duration":8},
            {"type":"keyUp","value":"\u{e008}"}]},
        {"id":"timer","type":"none","actions":[{"type":"pause","duration":30}]}
    ]});
    let plan = parse(&body, &HashMap::new()).unwrap();
    assert_eq!(plan.ticks.len(), 4);
    assert_eq!(
        plan.ticks.iter().map(|t| t.duration).collect::<Vec<_>>(),
        [30, 8, 18, 0]
    );
    assert_eq!(
        plan.ticks
            .iter()
            .map(|t| t.actions.len())
            .collect::<Vec<_>>(),
        [2, 1, 2, 1]
    );
    assert!(matches!(
        plan.ticks[0].actions[1],
        Action::Press(Press::Key(_, 8), true, _)
    ));
    let changed = json!({"actions":[{"id":"keys","type":"pointer","actions":[]}]});
    assert!(parse(&changed, &plan.sources).is_err());
    assert!(parse(&changed, &HashMap::new()).is_ok());
}

#[test]
fn invalid_actions_reject_the_entire_payload() {
    for step in [
        json!({"type":"pointerMove","x":null,"y":0}),
        json!({"type":"pointerMove","x":0.5,"y":0}),
        json!({"type":"pointerMove","x":0,"y":0,"origin":{}}),
        json!({"type":"pointerMove","x":0,"y":0,"duration":-1}),
        json!({"type":"pointerMove","x":0,"y":0,"duration":60001}),
        json!({"type":"keyDown","value":"a"}),
        json!({"type":"pointerUp","button":6}),
        json!({"type":"pointerDown","button":-1}),
    ] {
        assert_error(
            json!({"actions":[{"type":"pointer","id":"mouse","actions":[
                {"type":"pointerDown","button":0},step
            ]}]}),
            "invalid argument",
        );
    }
    assert_error(
        json!({"actions":[{"type":"key","id":"keyboard","actions":[{"type":"keyDown","value":"ab"}]}]}),
        "invalid argument",
    );
    assert_error(
        json!({"actions":[{"type":"wheel","id":"wheel","actions":[
            {"type":"scroll","x":0,"y":0,"origin":"pointer","deltaX":0,"deltaY":10}
        ]}]}),
        "invalid argument",
    );
    assert_error(
        json!({"actions":[{"type":"pointer","id":"touch","parameters":{"pointerType":"touch"},
            "actions":[{"type":"pointerDown","button":1}]}]}),
        "invalid argument",
    );
    assert_error(
        json!({"actions":[{"type":"none","id":"a","actions":[]},{"type":"none","id":"a","actions":[]}]}),
        "invalid argument",
    );
    assert_error(
        json!({"actions":[{"type":"none","id":"a","actions":[
            {"type":"pause","duration":30000},{"type":"pause","duration":30001}
        ]}]}),
        "invalid argument",
    );
    assert_error(
        json!({"actions":[{"type":"none","id":"timer","actions":vec![json!({"type":"pause"});8193]}]}),
        "invalid argument",
    );
}

#[test]
fn keyboard_accepts_extended_keys_and_rejects_reserved_values_before_input() {
    let codes = (0xe001..=0xe029)
        .chain(0xe031..=0xe03d)
        .chain([0xe040])
        .chain(0xe050..=0xe05d);
    for ch in codes.map(|n| char::from_u32(n).unwrap()) {
        webdriver_keys::validate_keys(&ch.to_string()).unwrap();
        let mask = webdriver_keys::action_modifier(ch).unwrap();
        assert_eq!(
            mask,
            match ch {
                '\u{e008}' | '\u{e050}' => 8,
                '\u{e009}' | '\u{e051}' => 2,
                '\u{e00a}' | '\u{e052}' => 1,
                '\u{e03d}' | '\u{e053}' => 4,
                _ => 0,
            }
        );
    }
    assert!(webdriver_keys::validate_keys("abc\u{e000}").is_ok());
    assert!(webdriver_keys::action_modifier('\u{e000}').is_err());
    for ch in ['\u{e02a}', '\u{e030}', '\u{e03e}', '\u{e04f}'] {
        assert!(webdriver_keys::validate_keys(&format!("abc{ch}")).is_err());
        assert_error(
            json!({"actions":[{"type":"key","id":"keys","actions":[
                {"type":"keyDown","value":"a"},{"type":"keyDown","value":ch}
            ]}]}),
            "unsupported operation",
        );
    }
}

#[test]
fn held_modifiers_and_mouse_buttons_use_chromium_masks() {
    let state = InputState {
        held: vec![
            Press::Button(Kind::Mouse, 1),
            Press::Button(Kind::Mouse, 0),
            Press::Button(Kind::Pen, 2),
            Press::Button(Kind::Touch(0), 0),
            Press::Key('\u{e009}', 2),
            Press::Key('\u{e008}', 8),
        ],
        ..Default::default()
    };
    assert_eq!(state.modifiers(), 10);
    assert_eq!(state.buttons(Kind::Mouse), 5);
    assert_eq!(state.buttons(Kind::Pen), 2);
}

#[test]
fn touch_sources_remain_distinct_when_actions_reorder() {
    let touch = |name: &str| {
        json!({"type":"pointer","id":name,"parameters":{"pointerType":"touch"},
        "actions":[{"type":"pointerMove","x":10,"y":20},{"type":"pointerDown","button":0}]})
    };
    let body = json!({"actions":[touch("left"), touch("right")]});
    let initial = parse(&body, &HashMap::new()).unwrap();
    let second = parse(
        &json!({"actions":[touch("right"), touch("left")]}),
        &initial.sources,
    )
    .unwrap();
    assert_eq!(second.sources["left"], Kind::Touch(0));
    assert_eq!(second.sources["right"], Kind::Touch(1));
    assert!(matches!(
        second.ticks[1].actions[0],
        Action::Press(Press::Button(Kind::Touch(1), 0), true, _)
    ));
    let more = (0..11).map(|id| touch(&id.to_string())).collect::<Vec<_>>();
    assert_error(json!({"actions":more}), "unsupported operation");
}

#[test]
fn reject_bad_pointer_properties_before_dispatch() {
    for (field, value) in [
        ("tiltX", json!(-91)),
        ("tiltY", json!(1.5)),
        ("width", json!(-1)),
        ("height", Value::Null),
        ("twist", json!(360)),
        ("pressure", json!(1.01)),
        ("tangentialPressure", json!(-2)),
        ("pressure", json!("0.5")),
    ] {
        let step = json!({"type":"pointerMove","x":0,"y":0,(field):value});
        assert_error(
            json!({"actions":[{"type":"pointer","id":"stylus","parameters":{"pointerType":"pen"},
            "actions":[{"type":"pointerDown","button":0},step]}]}),
            "invalid argument",
        );
    }
}
