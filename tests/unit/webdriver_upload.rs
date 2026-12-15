use super::*;
use std::io::Write;
use zip::{write::SimpleFileOptions, ZipWriter};

fn packed(entries: &[(&str, &[u8])]) -> String {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    STANDARD.encode(zip.finish().unwrap().into_inner())
}

#[test]
fn uploads_are_scoped_ordered_and_bounded() -> Result<()> {
    let mut cache = Uploads::default();
    let first = cache.insert(decode(packed(&[("текст.txt", b"alpha")]))?);
    let next = cache.insert(decode(packed(&[("empty.png", b"")]))?);
    let mut args = json!({"text":format!("{first}\r\n{next}")});
    assert!(Uploads::default().attach(&mut args).is_err());
    cache.attach(&mut args)?;
    assert_eq!(
        args["files"],
        json!([
            {"name":"текст.txt","type":"text/plain","data":"YWxwaGE="},
            {"name":"empty.png","type":"image/png","data":""}
        ])
    );
    let mut regular = json!({"text":"hutr-upload: test"});
    cache.attach(&mut regular)?;
    assert_eq!(regular, json!({"text":"hutr-upload: test"}));
    let mut too_many = json!({"text":vec![&*first; 33].join("\n")});
    assert!(cache.attach(&mut too_many).is_err());
    assert!(too_many.get("files").is_none());
    for _ in 0..127 {
        cache.insert(Upload {
            name: "test".into(),
            bytes: vec![],
        });
    }
    assert!(cache.attach(&mut json!({"text":first})).is_err());
    cache.attach(&mut json!({"text":next}))?;
    Ok(())
}

#[test]
fn rejects_broken_archives_extra_entries_and_non_leaf_names() {
    for name in [
        "..",
        "../name",
        "C:\\name",
        "sub/file",
        "file:stream",
        "a\nb",
    ] {
        assert!(decode(packed(&[(name, b"ignored")])).is_err());
    }
    assert!(decode("invalid base64".into()).is_err());
    assert!(decode(STANDARD.encode(b"not an archive")).is_err());
    assert!(decode(packed(&[])).is_err());
    assert!(decode(packed(&[("one", b"1"), ("two", b"2")])).is_err());
    assert!(decode(packed(&[("big", &vec![0; FILE_LIMIT + 1])])).is_err());
}

#[test]
fn uploads_bound_repeated_content_and_cache_bytes() {
    let mut cache = Uploads::default();
    let large = || Upload {
        name: "sample".into(),
        bytes: vec![0; FILE_LIMIT],
    };
    let token = cache.insert(large());
    let mut oversized = json!({"text":vec![&*token; 3].join("\n")});
    assert!(cache.attach(&mut oversized).is_err());
    assert!(oversized.get("files").is_none());
    for _ in 0..4 {
        cache.insert(large());
    }
    assert!(cache.attach(&mut json!({"text":token})).is_err());
}
