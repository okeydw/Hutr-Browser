use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for size in [16u32, 32, 48, 128] {
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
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
    }
}
