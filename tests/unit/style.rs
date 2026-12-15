use super::*;

#[test]
fn formatting_preserves_rules_and_comments() -> Result<()> {
    let input = "/* Hutr */ input,button{border-radius:8px} body{color:#abc; background:#123}";
    let pretty = formatted(input, false)?;
    assert!(pretty.starts_with("/* Hutr */\ninput, button {\n    border-radius: 8px;\n}"));
    assert!(parse(input, false)? == parse(&pretty, false)?);
    assert_eq!(formatted(&pretty, false)?, pretty);
    assert!(formatted("body{color:broken}", false).is_err());
    Ok(())
}
#[test]
fn selectors_cover_all_advertised_properties() {
    for (selector, _, keys) in TAGS {
        for key in keys.split(", ") {
            let test = if key == "border-radius" {
                "9px"
            } else {
                "#fd1"
            };
            assert!(
                parse(&format!("{selector} {{ {key}: {test}; }}"), false).is_ok(),
                "{selector} {key}"
            );
        }
    }
    let p=parse("dialog { border-radius: 2px; } body { background: #012; } button,input { border-radius: 12px }", false).unwrap();
    assert_eq!(p.base, Color32::from_rgb(0, 17, 34));
    assert_eq!(
        (p.dialog_radius, p.input_radius, p.button_radius),
        (2, 12, 12)
    );
    assert!(parse("body {\ncolor: url(https://example.org);\n}", false)
        .err()
        .unwrap()
        .to_string()
        .contains("Строка 2"));
    assert!(parse("body { color: #😀 }", false).is_err());
    assert!(parse("input {border-radius: 99px}", false).is_err());
    assert!(parse("@import 'file:///';", false).is_err());
}

#[test]
fn old_preferences_and_theme_switch_preserve_css() {
    let mut prefs: Preferences = serde_json::from_str(r#"{"light":false,"tiles":true}"#).unwrap();
    let mut editor = Designer::default();
    prefs.styles[0] = "body {color:#bce;}".into();
    assert_eq!(
        editor.palette(&prefs).text,
        Color32::from_rgb(187, 204, 238)
    );
    prefs.light = true;
    assert_eq!(editor.palette(&prefs).text, Palette::new(true).text);
    let restored: Preferences =
        serde_json::from_value(serde_json::to_value(&prefs).unwrap()).unwrap();
    assert_eq!(restored.styles, prefs.styles);
}

#[test]
fn generated_css_matches_the_base_colors() -> Result<()> {
    for light in [false, true] {
        let css = builtin(light);
        let parsed = parse(&css, light)?;
        let base = Palette::new(light);
        assert_eq!(parsed.base, base.base);
        assert_eq!(parsed.accent, base.accent);
        assert_eq!(parsed.input_radius, base.input_radius);
        assert_eq!(parsed.dialog_radius, base.dialog_radius);
    }
    Ok(())
}
