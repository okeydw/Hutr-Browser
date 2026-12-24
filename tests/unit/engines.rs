use super::*;
#[test]
fn verify_digest_and_reject_corruption() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("archive");
    let meta = Package {
        version: "1.0".into(),
        size: 3,
        url: String::new(),
        sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
    };
    fs::write(&path, b"abc")?;
    verify(&path, &meta)?;
    fs::write(&path, b"abd")?;
    assert!(verify(&path, &meta).is_err());
    fs::write(&path, b"a")?;
    assert!(verify(&path, &meta).is_err());
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let bundled = package()?;
        assert!(bundled.size > 0 && !bundled.sha.is_empty());
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn extract_synthetic_chromium() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("archive.zip");
    let id = Uuid::new_v4();
    let dest = dir.path().join("engines").join(id.to_string());
    let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
    for name in [BINARY, "resources.pak", "icudtl.dat"] {
        zip.start_file(
            format!("chromium/{name}"),
            zip::write::SimpleFileOptions::default(),
        )?;
        zip.write_all(b"demo")?;
    }
    drop(zip.finish()?);
    extract(&path, &dest)?;
    fs::write(dest.join("version.txt"), "1.0")?;
    assert_eq!(installed(dir.path())?, vec![(id, "1.0".into())]);
    assert!(binary(dir.path(), id)?.is_file());
    Ok(())
}
