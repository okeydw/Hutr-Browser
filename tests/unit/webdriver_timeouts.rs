use super::*;

#[test]
fn partial_updates_are_atomic_and_validate_all_fields() {
    let defaults = DriverTimeouts::default();
    let active = defaults
        .updated(&json!({"implicit":400,"script":1200}))
        .unwrap();
    assert_eq!(
        active.as_json(),
        json!({"script":1200,"implicit":400,"pageLoad":60000})
    );
    for invalid in [
        json!(-1),
        json!(false),
        json!("5"),
        json!(1.5),
        json!(9007199254740992_u64),
    ] {
        let error = active
            .updated(&json!({"implicit":0,"script":invalid}))
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<DriverError>().unwrap().code,
            "invalid argument"
        );
        assert_eq!(active.implicit, 400);
    }
    assert!(active.updated(&Value::Null).is_err());
    assert_eq!(active.updated(&json!({"script":0})).unwrap().script, 0);
    assert_eq!(defaults.implicit, 0);
}
