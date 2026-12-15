use super::*;

#[test]
fn json_and_fields_keep_the_same_request() -> Result<()> {
    let profile = Uuid::new_v4();
    let mut record = Record::new(Kind::Request, None, &Value::Null);
    record.data["name"] = json!("Test");
    record.data["collectionId"] = json!(Uuid::new_v4());
    record.data["request"]["profileId"] = json!(profile);
    record.data["request"]["url"] = json!("https://example.test/items?q=42");
    record.text = "Accept: application/json\nAccept: text/plain".into();
    let initial = record.revision();
    record.toggle_mode()?;
    assert_eq!(record.revision(), initial);
    let mut doc = record.document()?;
    doc.method = "POST".into();
    doc.body = Some("строка\nвторая".into());
    record.request_json = Some(serde_json::to_string(&doc)?);
    let Rpc::WebRequest {
        request: Some(value),
        ..
    } = record.task(true)?
    else {
        panic!()
    };
    assert_eq!(value.profile_id, Some(profile));
    assert_eq!(value.headers, doc.headers);
    assert_eq!(value.body, doc.body);
    let changed = record.revision();
    assert_ne!(changed, initial);
    record.toggle_mode()?;
    assert_eq!(record.revision(), changed);
    let Rpc::Save { value, .. } = record.task(false)? else {
        panic!()
    };
    assert_eq!(value["request"], record.request_value()?);
    Ok(())
}

#[test]
fn invalid_document_stays_editable() {
    let mut record = Record::new(Kind::Request, None, &Value::Null);
    for bad in [
        "{",
        r#"{"method":"GET","url":"","profileId":null}"#,
        r#"{"method":"GET","url":"","headers":[["a","b\nc"]]}"#,
    ] {
        record.request_json = Some(bad.into());
        assert!(record.toggle_mode().is_err());
        assert!(record.task(true).is_err());
        assert_eq!(record.request_json.as_deref(), Some(bad));
    }
}
