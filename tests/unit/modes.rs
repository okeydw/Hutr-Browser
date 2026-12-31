use super::Mode;

#[test]
fn full_by_default_and_independent_entry_points() {
    let parse =
        |headless, flags: &[&str]| Mode::parse(headless, flags.iter().map(|s| s.to_string()));
    assert_eq!(parse(false, &[]).unwrap(), Mode::Full);
    assert_eq!(parse(false, &["--with-api"]).unwrap(), Mode::Full);
    assert_eq!(parse(false, &["--no-api"]).unwrap(), Mode::Window);
    assert_eq!(parse(false, &["--serve-only"]).unwrap(), Mode::Service);
    assert_eq!(parse(false, &["--serve-stdio"]).unwrap(), Mode::Stdio);
    assert_eq!(parse(false, &["--serve-stdio", "--with-launcher"]).unwrap(), Mode::DesktopStdio);
    assert!(parse(true, &["--serve-stdio", "--with-launcher"]).is_err());
    assert!(parse(false, &["--with-launcher"]).is_err());
    assert!(parse(false, &["--with-launcher","--serve-stdio","--serve-only"]).is_err());
    assert_eq!(parse(true, &["--serve-stdio"]).unwrap(), Mode::Stdio);
    assert!(parse(false, &["--no-api", "--serve-stdio"]).is_err());
    assert_eq!(parse(true, &[]).unwrap(), Mode::Service);
    assert!(parse(false, &["--no-api", "--serve-only"]).is_err());
    assert!(parse(true, &["--no-api"]).is_err());
    assert_eq!(parse(false, &["-psn_0_123456"]).unwrap(), Mode::Full);
    assert_eq!(parse(false, &["-psn_0_99999", "--no-api"]).unwrap(), Mode::Window);
}

#[test]
fn export_python_sdk_preserves_existing_files() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hutr.py");
    super::export_python_sdk(&path)?;
    assert_eq!(
        std::fs::read(&path)?,
        include_bytes!("../../sdk/python/hutr.py")
    );
    std::fs::write(&path, "custom")?;
    assert!(super::export_python_sdk(&path).is_err());
    assert_eq!(std::fs::read_to_string(path)?, "custom");
    Ok(())
}

#[test]
fn portable_data_follows_the_executable_unless_overridden() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("hutr-browser.exe");
    std::fs::write(dir.path().join("hutr.portable"), b"").unwrap();
    assert_eq!(
        super::data_directory(&exe, None).unwrap(),
        dir.path().join("Data")
    );
    let custom = dir.path().join("test-store");
    assert_eq!(
        super::data_directory(&exe, Some(custom.clone())).unwrap(),
        custom
    );
}
