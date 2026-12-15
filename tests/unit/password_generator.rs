use super::*;

#[test]
fn standalone_password_expires_without_unlocking_a_database() -> Result<()> {
    let mut passwords = Passwords::default();
    let now = Instant::now();
    passwords.generate(now)?;
    let item = passwords.generated.as_mut().unwrap();
    assert_eq!(item.password.len(), 24);
    assert!(!item.visible && !item.copied);
    item.visible = true;
    item.copied = true;
    passwords.expire_generated(now + Duration::from_secs(59));
    assert!(passwords.generated.is_some());
    passwords.expire_generated(now + Duration::from_secs(60));
    assert!(passwords.generated.is_none());
    assert!(passwords.opened.is_none());
    Ok(())
}

#[test]
fn standalone_password_is_hidden_on_regeneration_and_cleared_on_lock() -> Result<()> {
    let mut passwords = Passwords::default();
    passwords.generate(Instant::now())?;
    let item = passwords.generated.as_mut().unwrap();
    item.visible = true;
    item.copied = true;
    passwords.generate(Instant::now())?;
    let next = passwords.generated.as_ref().unwrap();
    assert!(!next.visible && !next.copied);
    passwords.lock();
    assert!(passwords.generated.is_none());
    Ok(())
}
