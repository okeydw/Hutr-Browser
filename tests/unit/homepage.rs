use super::*;

#[test]
fn default_home_only_affects_local_manual_launches_without_start_urls() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let home = Home::Website("https://example.test/".into());
    home.save(data, None)?;
    let mut settings = ProfileSettings::default();
    assert_eq!(Home::for_launch(data, &settings, false), home.url(data));
    assert!(Home::for_launch(data, &settings, true).is_none());
    settings.start_urls = Some(vec!["https://profile.test/".into()]);
    assert!(Home::for_launch(data, &settings, false).is_none());
    settings.start_urls = Some(vec![]);
    assert_eq!(Home::for_launch(data, &settings, false), home.url(data));
    settings.runtime = ProfileRuntime::Isolated;
    assert!(Home::for_launch(data, &settings, false).is_none());
    Ok(())
}

#[test]
fn imported_start_page_survives_original_and_rejects_bad_inputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let src = data.join("my page.html");
    assert!(Home::read(data).url(data).is_none());
    std::fs::write(&src, "<!doctype html><title>Старт</title>")?;
    Home::File.save(data, Some(&src))?;
    std::fs::write(&src, [0, 0])?;
    assert!(Home::File.save(data, Some(&src)).is_err());
    let url = Home::read(data).url(data).unwrap();
    assert_eq!(url.scheme(), "file");
    assert!(std::fs::read_to_string(url.to_file_path().unwrap())?.contains("Старт"));
    for input in [
        "chrome://settings",
        "javascript:alert(0)",
        "file:///files",
        "https://a:b@example.test/",
    ] {
        assert!(Home::Website(input.into()).save(data, None).is_err());
    }
    Home::Website("https://example.test/".into()).save(data, None)?;
    assert_eq!(
        Home::read(data).url(data).unwrap().as_str(),
        "https://example.test/"
    );
    Home::Hutr.save(data, None)?;
    assert!(Home::read(data).url(data).is_none());
    Ok(())
}
