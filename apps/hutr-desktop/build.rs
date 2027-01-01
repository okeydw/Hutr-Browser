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
    let sizes = [16u32, 32, 48, 128, 256];
    let count = sizes.len() as u16;
    let mut group = vec![0, 0, 1, 0, count as u8, (count >> 8) as u8];
    let mut ico = vec![0, 0, 1, 0, count as u8, (count >> 8) as u8];
    let mut ico_images = Vec::new();
    let mut ico_offset = 6u32 + sizes.len() as u32 * 16;
    for (id, size) in sizes.into_iter().enumerate() {
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
        let gr = 222i32;
        let gg = 169i32;
        let gb = 255i32;
        for y in 0..size {
            let hr = (gr - (y as i32 * 92 / size as i32)) as f32;
            let hg = (gg - (y as i32 * 88 / size as i32)) as f32;
            let hb = (gb - (y as i32 * 10 / size as i32)) as f32;
            for x in 0..size {
                let mut sr = 0f32;
                let mut sg = 0f32;
                let mut sb = 0f32;
                let mut sa = 0u32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let py = ((y * 4 + sy) as f32 + 0.5) * 8.0 / size as f32;
                        let px = ((x * 4 + sx) as f32 + 0.5) * 8.0 / size as f32;
                        let qx = (px - 16.0).abs() - 8.5;
                        let qy = (py - 16.0).abs() - 8.5;
                        let ox = qx.max(0.0);
                        let oy = qy.max(0.0);
                        let dist = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - 6.5;
                        if dist <= 0.0 {
                            let v = (py - 16.0) / 0.72 + 16.0;
                            let u = (px - 16.0) / 0.72 + 13.5 - (16.0 - v) * 0.2;
                            let in_h = (3.0..29.0).contains(&v)
                                && ((1.5..8.5).contains(&u)
                                    || (18.5..25.5).contains(&u)
                                    || ((8.5..18.5).contains(&u) && (13.0..19.0).contains(&v)));
                            if in_h {
                                sr += hr;
                                sg += hg;
                                sb += hb;
                            } else if dist > -1.0 {
                                sr += 76.0;
                                sg += 59.0;
                                sb += 120.0;
                            } else {
                                let t = ((py - 1.0) / 30.0).clamp(0.0, 1.0);
                                sr += 15.0 + 11.0 * t;
                                sg += 20.0 + 14.0 * t;
                                sb += 32.0 + 22.0 * t;
                            }
                            sa += 1;
                        }
                    }
                }
                if sa > 0 {
                    let denom = sa as f32;
                    pixels.extend([
                        (sr / denom).round().clamp(0.0, 255.0) as u8,
                        (sg / denom).round().clamp(0.0, 255.0) as u8,
                        (sb / denom).round().clamp(0.0, 255.0) as u8,
                        ((sa * 255 + 8) / 16).min(255) as u8,
                    ]);
                } else {
                    pixels.extend([0, 0, 0, 0]);
                }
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
        let dim = if size >= 256 { 0u8 } else { size as u8 };
        group.extend([dim, dim, 0, 0, 1, 0, 32, 0]);
        group.extend((data.len() as u32).to_le_bytes());
        words(&mut group, &[id as u16 + 1]);
        ico.extend([dim, dim, 0, 0, 1, 0, 32, 0]);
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
        println!("cargo:rustc-link-arg-examples={}", setup_path.display());
    }
}
