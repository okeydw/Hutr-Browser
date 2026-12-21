use super::*;

#[test]
fn identifies_only_the_dedicated_wsl_distribution() {
    let list = "  NAME STATE VERSION\r\n* Ubuntu Running 2\r\n  Hutr-Runtime-test Running 2\r\n";
    assert_eq!(distro_version(list.as_bytes()), None);
    let list = format!("{list}  Hutr-Runtime Остановлен 1\r\n");
    assert_eq!(distro_version(list.as_bytes()), Some(1));
    let wide: Vec<u8> = "\u{feff}* Hutr-Runtime Running 2\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(distro_version(&wide), Some(2));
}

#[test]
fn parses_lima_instance_status_formats() {
    let ndjson = concat!(
        r#"{"name":"default","status":"Running"}"#,
        "\n",
        r#"{"name":"hutr-runtime-other","status":"Running"}"#,
        "\n",
        r#"{"name":"hutr-runtime","status":"Stopped"}"#,
        "\n",
    );
    assert_eq!(lima_instance_status(ndjson.as_bytes()).as_deref(), Some("Stopped"));

    let array = r#"[{"name":"other","status":"Stopped"},{"name":"Hutr-Runtime","status":"Running"}]"#;
    assert_eq!(lima_instance_status(array.as_bytes()).as_deref(), Some("Running"));

    let missing = r#"{"name":"default","status":"Running"}"#;
    assert_eq!(lima_instance_status(missing.as_bytes()), None);
    assert_eq!(lima_instance_status(b""), None);
    assert_eq!(lima_instance_status(b"not-json"), None);
}

#[test]
fn sh_quote_preserves_multiline_shell_arguments() {
    let script = "n=0\necho 'hello world' \"$@\" $n";
    assert_eq!(
        sh_quote(script),
        "'n=0\necho '\\''hello world'\\'' \"$@\" $n'"
    );
}
