use super::*;
#[test]
fn vault_roundtrip_is_encrypted_and_rejects_stale_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let master = generate()?;
    let initial = Vault::unlock(data, &master, true, None)?;
    let id = Uuid::new_v4();
    let value = generate()?;
    assert_eq!(value.len(), 24);
    let add = || Edit {
        title: "Local demo".into(),
        password: value.clone(),
        profile: Some(id),
        ..Default::default()
    };
    let saved = initial.change(data, add(), false)?;
    assert!(initial.change(data, add(), false).is_err());
    assert!(Vault::unlock(data, "wrong", false, None).is_err());
    let bytes = read(&path(data))?;
    assert!(
        !bytes
            .windows(value.len())
            .any(|part| part == value.as_bytes())
    );
    let file = data.join("copy.kdbx");
    saved.export(data, &file)?;
    assert!(saved.export(data, &file).is_err());
    let other = tempfile::tempdir()?;
    let imported = Vault::unlock(other.path(), &master, false, Some(&file))?;
    let entry = imported.db.iter_all_entries().next().unwrap().id();
    let mut edit = imported.edit(entry)?;
    assert_eq!(edit.profile, Some(id));
    assert!(edit.password.as_str() == value.as_str());
    edit.title = "Changed".into();
    let updated = imported.change(other.path(), edit, false)?;
    assert_eq!(updated.edit(entry)?.title, "Changed");
    let empty = updated.change(other.path(), updated.edit(entry)?, true)?;
    assert_eq!(empty.db.num_entries(), 0);
    assert_eq!(
        Vault::unlock(data, &master, false, None)?.db.num_entries(),
        1
    );
    Ok(())
}
