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
