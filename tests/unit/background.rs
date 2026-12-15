use super::*;
#[test]
fn copies_only_successfully_decoded_images() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("source.png");
    let prefs = dir.path().join("launcher.json");
    let dest = Background::new(&prefs, false).path;
    let logo = Background::new(&prefs, true).path;
    let png = include_bytes!(concat!(env!("OUT_DIR"), "/hutr-128.png"));
    std::fs::write(&src, png)?;
    assert_eq!(decode(&src, Some(&dest))?.size, [128, 128]);
    assert_eq!(decode(&src, Some(&logo))?.size, [128, 128]);
    std::fs::write(&src, b"not an image")?;
    assert!(decode(&src, Some(&dest)).is_err());
    assert_eq!(std::fs::read(&dest)?, png);
    assert_ne!(dest, logo);
    let jpg = dir.path().join("test.jpg");
    image::RgbImage::new(14, 12).save(&jpg)?;
    assert_eq!(decode(&jpg, Some(&logo))?.size, [14, 12]);
    assert_eq!(decode(&dest, None)?.size, [128, 128]);
    Ok(())
}

#[test]
fn preview_requires_apply_and_cancel_preserves_original() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let ctx = eframe::egui::Context::default();
    let mut bg = Background::new(&dir.path().join("launcher.json"), false);
    let src = dir.path().join("new.png");
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/hutr-128.png"));
    std::fs::write(&src, bytes)?;
    let mut dim = 65;
    for commit in [false, true] {
        bg.load(src.clone(), true);
        for _ in 0..150 {
            bg.poll(&ctx);
            if bg.pending.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(bg.candidate.is_some(), "{:?}", bg.error);
        assert!(bg.texture.is_none() && !bg.path.exists());
        bg.pending_dim = Some(42);
        if commit {
            bg.apply(&mut dim);
        } else {
            bg.cancel();
        }
        assert_eq!(bg.texture.is_some(), commit);
        assert_eq!(bg.path.is_file(), commit);
        assert_eq!(dim, if commit { 42 } else { 65 });
    }
    assert_eq!(std::fs::read(bg.path)?, bytes);
    Ok(())
}
