use std::{env, fs, path::PathBuf};

fn words(out: &mut Vec<u8>, values: &[u16]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

fn align(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn block(name: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    words(
        &mut out,
        &[
            0,
            (value.len() / if text { 2 } else { 1 }) as u16,
            text as u16,
        ],
    );
    words(&mut out, &name.encode_utf16().collect::<Vec<_>>());
    words(&mut out, &[0]);
    align(&mut out);
    out.extend(value);
    for child in children {
        align(&mut out);
        out.extend(child);
    }
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn version(description: &str, original_filename: &str) -> Vec<u8> {
    let ver = env!("CARGO_PKG_VERSION");
    let parts: Vec<u32> = ver
        .split('.')
        .take(3)
        .map(|s| s.parse().unwrap_or(0))
        .collect();
    let (a, b) = (parts[0] << 16 | parts[1], parts[2] << 16);
    let fixed: Vec<u8> = [0xfeef04bd, 0x10000, a, b, a, b, 63, 0, 0x40004, 1, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut fields = Vec::new();
    for (name, value) in [
        ("FileDescription", description),
        ("ProductName", "Hutr Browser"),
        ("OriginalFilename", original_filename),
        ("InternalName", "Hutr"),
        ("FileVersion", ver),
        ("ProductVersion", ver),
    ] {
        let text: Vec<u8> = value
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        fields.push(block(name, true, &text, &[]));
    }
    block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[
            block(
                "StringFileInfo",
                true,
                &[],
                &[block("040904B0", true, &[], &fields)],
            ),
            block(
                "VarFileInfo",
                true,
                &[],
                &[block("Translation", false, &[9, 4, 176, 4], &[])],
            ),
        ],
    )
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    words(
        out,
        &[
            32,
            0,
            65535,
            kind,
            65535,
            id,
            0,
            0,
            if kind == 0 { 0 } else { 48 },
            if kind == 0 { 0 } else { 0x409 },
            0,
            0,
            0,
            0,
        ],
    );
    out.extend(bytes);
    align(out);
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/components.txt");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut setup_res = Vec::new();
    resource(&mut setup_res, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0, 4, 0];
    let mut ico = vec![0, 0, 1, 0, 4, 0];
    let mut ico_images = Vec::new();
    let mut ico_offset = 6u32 + 4 * 16;
    for (id, size) in [16u32, 32, 48, 128].into_iter().enumerate() {
        let mut pixels = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let mut coverage = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let v = (y * 4 + sy) as f32 * 8. / size as f32;
                        let u = (x * 4 + sx) as f32 * 8. / size as f32 - (29. - v) * 0.2;
                        if (3.0..29.).contains(&v)
                            && ((1.5..8.5).contains(&u)
                                || (18.5..25.5).contains(&u)
                                || ((8.5..18.5).contains(&u) && (13.0..19.).contains(&v)))
                        {
                            coverage += 1;
                        }
                    }
                }
                pixels.extend([
                    222 - (y * 92 / size) as u8,
                    169 - (y * 88 / size) as u8,
                    255 - (y * 10 / size) as u8,
                    (coverage * 255 / 16) as u8,
                ]);
            }
        }
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        fs::write(dir.join(format!("hutr-{size}.png")), &data).unwrap();
        if size == 32 {
            fs::write(dir.join("icon.rgba"), &pixels).unwrap();
        }
        resource(&mut res, 3, id as u16 + 1, &data);
        resource(&mut setup_res, 3, id as u16 + 1, &data);
        group.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((data.len() as u32).to_le_bytes());
        words(&mut group, &[id as u16 + 1]);
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((data.len() as u32).to_le_bytes());
        ico.extend(ico_offset.to_le_bytes());
        ico_offset += data.len() as u32;
        ico_images.push(data);
    }
    for data in ico_images {
        ico.extend(data);
    }
    fs::write(dir.join("hutr.ico"), &ico).unwrap();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        resource(&mut res, 14, 1, &group);
        resource(&mut res, 10, 2, include_bytes!("../../packaging/components.txt"));
        resource(&mut res, 16, 1, &version("Hutr Browser", "hutr-browser.exe"));
        let path = dir.join("hutr.res");
        fs::write(&path, res).unwrap();
        println!("cargo:rustc-link-arg-bin=hutr-browser={}", path.display());

        resource(&mut setup_res, 14, 1, &group);
        resource(&mut setup_res, 16, 1, &version("Hutr Browser Setup", "Hutr-Full-Setup.exe"));
        let setup_path = dir.join("hutr-setup.res");
        fs::write(&setup_path, setup_res).unwrap();
        println!("cargo:rustc-link-arg-example=hutr-setup={}", setup_path.display());
    }
}
