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
