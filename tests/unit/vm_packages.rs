use super::*;

#[test]
fn release_archives_and_redirects() {
    for package in [&CATALOG.guest, &CATALOG.windows] {
        let url = reqwest::Url::parse(&release_url(package)).unwrap();
        assert!(release_host(&url));
        assert_eq!(url.host_str(), Some("github.com"));
        assert_eq!(url.path(), format!("/okeydw/Hutr-Browser/releases/download/{}/{}.zip", version(), package.name));
    }
    assert!(release_host(&reqwest::Url::parse("https://release-assets.githubusercontent.com/file").unwrap()));
    for url in [
        "http://github.com/file",
        "https://github.com.invalid/file",
        "https://github.com:8080/file",
        "https://user@github.com/file",
    ] {
        assert!(!release_host(&reqwest::Url::parse(url).unwrap()));
    }
}

#[tokio::test]
#[ignore = "downloads the public VM release"]
async fn install_public_release() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let base = tmp.path().join("Модули Hutr");
    let progress = Arc::new(AtomicU64::default());
    let path = install(base.clone(), None, progress.clone()).await?;
    assert_eq!(progress.load(Ordering::Relaxed), size());
    assert_eq!(ready(&base)?, path);
    Ok(())
}

#[test]
fn approved_files_and_paths() {
    assert!(validate(Path::new("../vm")).is_err());
    let tmp = tempfile::tempdir().unwrap();
    validate(tmp.path()).unwrap();
    assert!(validate(&tmp.path().join("../sibling")).is_err());
    assert!(ready(tmp.path()).is_err());
    for pkg in packages() {
        assert_eq!(pkg.sha256.len(), 64);
        assert!(pkg.size > 0);
        for (name,(bytes,hash)) in &pkg.files {
            assert!(Path::new(name).components().all(|c| matches!(c,Component::Normal(_))));
            assert!(*bytes > 0 && hash.len() == 64);
        }
    }
}

#[tokio::test]
async fn incomplete_input_preserves_existing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let destination=tmp.path().join("modules");
    fs::create_dir(&destination).unwrap();
    let unrelated = destination.join("other.txt");
    fs::write(&unrelated,b"keep").unwrap();
    fs::write(tmp.path().join(format!("{}.zip",CATALOG.guest.name)),b"wrong").unwrap();
    assert!(install(destination.clone(), Some(tmp.path().to_owned()), Default::default()).await.is_err());
    assert!(!location(&destination).exists());
    assert_eq!(fs::read(unrelated).unwrap(),b"keep");
    assert_eq!(fs::read_dir(destination).unwrap().count(),1);
}

#[tokio::test]
#[ignore = "requires HUTR_TEST_VM_PACKAGES"]
async fn verified_local_packages() -> Result<()> {
    let tmp=tempfile::tempdir()?;
    let base=tmp.path().join("Модули Hutr");
    let progress=Arc::new(AtomicU64::default());
    let path=install(base.clone(),Some(std::env::var("HUTR_TEST_VM_PACKAGES")?.into()),progress.clone()).await?;
    assert_eq!(progress.load(Ordering::Relaxed),size());
    assert_eq!(ready(&base)?,path);
    let extra=path.join("unexpected.dll");
    fs::write(&extra,b"x")?;
    assert!(ready(&base).is_err());
    fs::remove_file(extra)?;
    let mut kernel=fs::OpenOptions::new().write(true).open(path.join("vmlinuz"))?;
    kernel.write_all(b"broken")?;
    drop(kernel);
    assert!(ready(&base).is_err());
    Ok(())
}
