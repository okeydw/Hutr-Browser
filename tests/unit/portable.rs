use super::*;
use std::io::Write;

fn bundle(name: &str) -> Vec<u8> {
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
    zlib.write_all(&(name.len() as u16).to_le_bytes()).unwrap();
    zlib.write_all(name.as_bytes()).unwrap();
    zlib.write_all(&[0; 10]).unwrap();
    let data = zlib.finish().unwrap();
    [digest(&SHA256, &data).as_ref(), &data].concat()
}

#[test]
fn rejects_invalid_bundled_client() {
    let dir = tempfile::tempdir().unwrap();
    assert!(verify_client(dir.path().into()).is_err());
    std::fs::write(dir.path().join("sing-box.exe"), b"broken").unwrap();
    assert!(verify_client(dir.path().into()).is_err());
}

#[test]
fn rejects_broken_or_unsafe_resources() {
    for name in ["../bad", "C:/bad", "/bad", r"..\bad", "chrome.exe:bad"] {
        assert!(extract(&bundle(name)).is_err());
    }
    let mut data = bundle("chrome.exe");
    let dir = extract(&data).unwrap();
    let path = dir.path().to_owned();
    assert!(path.join("chrome.exe").is_file());
    drop(dir);
    assert!(!path.exists());
    data[33] ^= 1;
    assert!(extract(&data).is_err());
}

#[tokio::test]
async fn cleanup_waits_for_windows_to_release_engine_files() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = extract(&bundle("chrome.exe")).unwrap();
    let path = temp.path().to_owned();
    let locked = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path.join("chrome.exe"))
        .unwrap();
    let (result, ()) = tokio::join!(cleanup(temp), async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(path.exists());
        drop(locked);
    });
    result.unwrap();
    assert!(!path.exists());
}
