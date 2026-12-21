use super::*;

#[test]
fn badge_uses_readable_initials() {
    for (name, expected) in [
        ("Рабочая почта", "РП"),
        ("Сайт 2", "С2"),
        ("дом", "ДО"),
        (" QA-dev-7", "Q7"),
        ("А", "А"),
        ("  —  ", "H"),
    ] {
        assert_eq!(initials(name), expected);
    }
}

#[test]
fn custom_icon_and_color_validation() {
    let id = Uuid::new_v4();
    assert_eq!(color_with(id, None), color(id));
    assert_eq!(color_with(id, Some(8)), PALETTE[8].0);
    assert_eq!(color_with(id, Some(99)), color(id));
    assert!(validate_color(None).is_ok());
    assert!(validate_color(Some(9)).is_ok());
    assert!(validate_color(Some(10)).is_err());

    assert_eq!(normalize_icon(None).unwrap(), None);
    assert_eq!(normalize_icon(Some("")).unwrap(), None);
    assert_eq!(normalize_icon(Some("initials")).unwrap(), None);
    assert_eq!(normalize_icon(Some("shield")).unwrap().as_deref(), Some("shield"));
    let data = format!("{CUSTOM_PNG_PREFIX}iVBORw0KGgo=");
    assert_eq!(normalize_icon(Some(&data)).unwrap().as_deref(), Some(data.as_str()));
    assert!(normalize_icon(Some("unknown_icon")).is_err());
    assert!(normalize_icon(Some("data:image/png;base64,!!!")).is_err());
}
