use ab_glyph::{point, Font, FontRef, ScaleFont};
use base64::Engine as _;
use hutr_core::profile_badge;
use image::imageops::FilterType;
use std::{io::Write, path::Path};
use uuid::Uuid;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, DestroyIcon, HICON};

pub(super) struct Icon(pub HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

fn seg_dist(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 1e-6 {
        (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0., 1.)
    } else {
        0.
    };
    (px - (x1 + t * dx)).hypot(py - (y1 + t * dy))
}

fn stroke_seg(mask: &mut [f32], size: usize, x1: f32, y1: f32, x2: f32, y2: f32, half_w: f32) {
    let s = size as f32;
    let ax = (0.5 + x1 * 0.5) * s;
    let ay = (0.5 + y1 * 0.5) * s;
    let bx = (0.5 + x2 * 0.5) * s;
    let by = (0.5 + y2 * 0.5) * s;
    let hw = half_w * s * 0.5;
    for y in 0..size {
        for x in 0..size {
            let d = seg_dist(x as f32 + 0.5, y as f32 + 0.5, ax, ay, bx, by);
            let cov = (hw + 0.7 - d).clamp(0., 1.);
            let i = y * size + x;
            mask[i] = mask[i].max(cov);
        }
    }
}

fn stroke_circle(mask: &mut [f32], size: usize, cx: f32, cy: f32, r: f32, half_w: f32) {
    let s = size as f32;
    let mx = (0.5 + cx * 0.5) * s;
    let my = (0.5 + cy * 0.5) * s;
    let rad = r * s * 0.5;
    let hw = half_w * s * 0.5;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - mx).hypot(y as f32 + 0.5 - my) - rad).abs();
            let cov = (hw + 0.7 - d).clamp(0., 1.);
            let i = y * size + x;
            mask[i] = mask[i].max(cov);
        }
    }
}

fn draw_poly(mask: &mut [f32], size: usize, pts: &[(f32, f32)], closed: bool, hw: f32) {
    for pair in pts.windows(2) {
        stroke_seg(mask, size, pair[0].0, pair[0].1, pair[1].0, pair[1].1, hw);
    }
    if closed && pts.len() >= 2 {
        let a = pts[pts.len() - 1];
        let b = pts[0];
        stroke_seg(mask, size, a.0, a.1, b.0, b.1, hw);
    }
}

fn draw_glyph_mask(key: &str, size: usize) -> Option<Vec<f32>> {
    let mut m = vec![0f32; size * size];
    let hw = 0.085;
    match key {
        "globe" => {
            stroke_circle(&mut m, size, 0., 0., 0.52, hw);
            stroke_seg(&mut m, size, -0.52, 0., 0.52, 0., hw * 0.85);
            stroke_seg(&mut m, size, 0., -0.52, 0., 0.52, hw * 0.85);
            draw_poly(&mut m, size, &[(0., -0.52), (-0.26, -0.2), (-0.26, 0.2), (0., 0.52)], false, hw * 0.8);
            draw_poly(&mut m, size, &[(0., -0.52), (0.26, -0.2), (0.26, 0.2), (0., 0.52)], false, hw * 0.8);
        }
        "shield" => {
            draw_poly(&mut m, size, &[(0., -0.56), (0.44, -0.36), (0.38, 0.16), (0., 0.56), (-0.38, 0.16), (-0.44, -0.36)], true, hw);
            draw_poly(&mut m, size, &[(-0.18, 0.02), (-0.04, 0.16), (0.22, -0.14)], false, hw);
        }
        "shopping" => {
            draw_poly(&mut m, size, &[(-0.4, -0.16), (0.4, -0.16), (0.46, 0.5), (-0.46, 0.5)], true, hw);
            draw_poly(&mut m, size, &[(-0.22, -0.16), (-0.22, -0.44), (0.22, -0.44), (0.22, -0.16)], false, hw);
        }
        "wallet" => {
            draw_poly(&mut m, size, &[(-0.5, -0.36), (0.5, -0.36), (0.5, 0.42), (-0.5, 0.42)], true, hw);
            draw_poly(&mut m, size, &[(0.12, -0.1), (0.5, -0.1), (0.5, 0.18), (0.12, 0.18)], true, hw * 0.85);
        }
        "chat" => {
            draw_poly(&mut m, size, &[(-0.5, -0.42), (0.5, -0.42), (0.5, 0.2), (-0.08, 0.2), (-0.36, 0.48), (-0.32, 0.2), (-0.5, 0.2)], true, hw);
        }
        "briefcase" => {
            draw_poly(&mut m, size, &[(-0.5, -0.22), (0.5, -0.22), (0.5, 0.44), (-0.5, 0.44)], true, hw);
            draw_poly(&mut m, size, &[(-0.2, -0.22), (-0.2, -0.44), (0.2, -0.44), (0.2, -0.22)], false, hw);
            stroke_seg(&mut m, size, -0.5, 0.08, 0.5, 0.08, hw * 0.75);
        }
        "code" => {
            draw_poly(&mut m, size, &[(-0.24, -0.3), (-0.54, 0.), (-0.24, 0.3)], false, hw);
            draw_poly(&mut m, size, &[(0.24, -0.3), (0.54, 0.), (0.24, 0.3)], false, hw);
            stroke_seg(&mut m, size, 0.1, -0.42, -0.1, 0.42, hw * 0.85);
        }
        "megaphone" => {
            draw_poly(&mut m, size, &[(-0.48, -0.16), (-0.18, -0.16), (0.36, -0.44), (0.36, 0.34), (-0.18, 0.12), (-0.48, 0.12)], true, hw);
            stroke_seg(&mut m, size, -0.24, 0.14, -0.16, 0.46, hw * 0.9);
        }
        "game" => {
            draw_poly(&mut m, size, &[(-0.48, -0.24), (0.48, -0.24), (0.56, 0.32), (0.28, 0.38), (0.14, 0.16), (-0.14, 0.16), (-0.28, 0.38), (-0.56, 0.32)], true, hw);
            stroke_seg(&mut m, size, -0.32, -0.02, -0.12, -0.02, hw * 0.75);
            stroke_seg(&mut m, size, -0.22, -0.12, -0.22, 0.08, hw * 0.75);
            stroke_circle(&mut m, size, 0.24, -0.02, 0.05, hw * 0.9);
        }
        "key" => {
            stroke_circle(&mut m, size, -0.26, 0., 0.22, hw);
            stroke_seg(&mut m, size, -0.04, 0., 0.52, 0., hw);
            stroke_seg(&mut m, size, 0.28, 0., 0.28, 0.24, hw);
            stroke_seg(&mut m, size, 0.46, 0., 0.46, 0.2, hw);
        }
        "bot" => {
            draw_poly(&mut m, size, &[(-0.46, -0.22), (0.46, -0.22), (0.46, 0.44), (-0.46, 0.44)], true, hw);
            stroke_seg(&mut m, size, 0., -0.22, 0., -0.46, hw * 0.85);
            stroke_circle(&mut m, size, 0., -0.5, 0.06, hw * 0.85);
            stroke_circle(&mut m, size, -0.18, 0.06, 0.06, hw * 0.85);
            stroke_circle(&mut m, size, 0.18, 0.06, 0.06, hw * 0.85);
        }
        "star" => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = std::f32::consts::PI * (i as f32 / 5. - 0.5);
                let r = if i % 2 == 0 { 0.54 } else { 0.24 };
                pts.push((angle.cos() * r, angle.sin() * r));
            }
            draw_poly(&mut m, size, &pts, true, hw * 0.88);
        }
        _ => return None,
    }
    Some(m)
}

fn custom_image_pixels(icon: &str, size: usize) -> Option<Vec<u8>> {
    let payload = icon.strip_prefix(profile_badge::CUSTOM_PNG_PREFIX)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(payload).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let resized = img
        .resize_exact(size as u32, size as u32, FilterType::Lanczos3)
        .to_rgba8();
    let side = size as f32;
    let radius = side * 0.27;
    let mut data = Vec::with_capacity(size * size * 4);
    for y in (0..size).rev() {
        for x in 0..size {
            let delta =
                |n: usize| ((n as f32 + 0.5 - side * 0.5).abs() - side * 0.5 + radius).max(0.);
            let mask_alpha = (radius + 0.5 - delta(x).hypot(delta(y))).clamp(0., 1.);
            let p = resized.get_pixel(x as u32, y as u32).0;
            let a = (p[3] as f32 / 255.) * mask_alpha;
            for ch in [p[2], p[1], p[0]] {
                data.push((ch as f32 * a).round() as u8);
            }
            data.push((a * 255.).round() as u8);
        }
    }
    Some(data)
}

fn pixels(id: Uuid, name: &str, badge_icon: Option<&str>, badge_color: Option<u8>, size: usize) -> Vec<u8> {
    if let Some(data) = badge_icon.and_then(|icon| custom_image_pixels(icon, size)) {
        return data;
    }
    let (mask, bold_shift) = if let Some(m) = badge_icon.and_then(|key| draw_glyph_mask(key, size)) {
        (m, false)
    } else {
        let font = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).unwrap();
        let initials = profile_badge::initials(name);
        let mut mask = vec![0f32; size * size];
        let side = size as f32;
        let letters: Vec<_> = initials
            .chars()
            .map(|ch| {
                let glyph = font.glyph_id(ch);
                if glyph.0 == 0 {
                    font.glyph_id('H')
                } else {
                    glyph
                }
            })
            .collect();
        let unit = font.as_scaled(1.);
        let width: f32 = letters.iter().map(|id| unit.h_advance(*id)).sum();
        let scale = (side * 0.79 / width.max(0.1)).min(side * 0.92);
        let scaled = font.as_scaled(scale);
        let mut x = (side - width * scale) * 0.5;
        let baseline = (side + scaled.ascent() * 0.8) * 0.5;
        for id in letters {
            let glyph = id.with_scale_and_position(scale, point(x, baseline));
            x += scaled.h_advance(id);
            if let Some(outline) = scaled.outline_glyph(glyph) {
                let at = outline.px_bounds().min;
                outline.draw(|col, row, coverage| {
                    let col = at.x as i32 + col as i32;
                    let row = at.y as i32 + row as i32;
                    if (0..size as i32).contains(&col) && (0..size as i32).contains(&row) {
                        let i = row as usize * size + col as usize;
                        mask[i] = mask[i].max(coverage);
                    }
                });
            }
        }
        (mask, true)
    };
    let [red, green, blue] = profile_badge::color_with(id, badge_color);
    let side = size as f32;
    let mut data = Vec::with_capacity(size * size * 4);
    let radius = side * 0.27;
    for y in (0..size).rev() {
        for x in 0..size {
            let delta =
                |n: usize| ((n as f32 + 0.5 - side * 0.5).abs() - side * 0.5 + radius).max(0.);
            let alpha = (radius + 0.5 - delta(x).hypot(delta(y))).clamp(0., 1.);
            let i = y * size + x;
            let bold = if bold_shift {
                (mask[i] + if x > 0 { mask[i - 1] * 0.75 } else { 0. }).min(1.)
            } else {
                mask[i].min(1.)
            };
            for color in [blue, green, red] {
                let base = color as f32;
                data.push(((base + (255. - base) * bold) * alpha).round() as u8);
            }
            data.push((alpha * 255.).round() as u8);
        }
    }
    data
}

fn bitmap(id: Uuid, name: &str, badge_icon: Option<&str>, badge_color: Option<u8>, side: i32) -> Vec<u8> {
    let bgra = pixels(id, name, badge_icon, badge_color, side as usize);
    let mut bytes = vec![0u8; 40];
    bytes[0..4].copy_from_slice(&40u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&side.to_le_bytes());
    bytes[8..12].copy_from_slice(&(side * 2).to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&32u16.to_le_bytes());
    bytes.extend(bgra);
    bytes.resize(bytes.len() + ((side + 31) / 32 * 4 * side) as usize, 0);
    bytes
}

pub(super) fn save(
    directory: &Path,
    id: Uuid,
    name: &str,
    badge_icon: Option<&str>,
    badge_color: Option<u8>,
) -> std::io::Result<String> {
    let path = directory.join("hutr-profile.ico");
    let sizes = [16u8, 24, 32, 48, 64];
    let mut file = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    file.resize(6 + sizes.len() * 16, 0);
    for (i, size) in sizes.into_iter().enumerate() {
        let image = bitmap(id, name, badge_icon, badge_color, size as i32);
        let offset = file.len() as u32;
        let at = 6 + i * 16;
        file[at..at + 8].copy_from_slice(&[size, size, 0, 0, 1, 0, 32, 0]);
        file[at + 8..at + 12].copy_from_slice(&(image.len() as u32).to_le_bytes());
        file[at + 12..at + 16].copy_from_slice(&offset.to_le_bytes());
        file.extend(image);
    }
    let mut pending = tempfile::NamedTempFile::new_in(directory)?;
    pending.write_all(&file)?;
    pending.persist(&path)?;
    Ok(format!("{},0", path.display()))
}

impl Icon {
    pub fn new(
        id: Uuid,
        name: &str,
        badge_icon: Option<&str>,
        badge_color: Option<u8>,
        side: i32,
    ) -> std::io::Result<Self> {
        let bytes = bitmap(id, name, badge_icon, badge_color, side);
        let icon = unsafe {
            CreateIconFromResourceEx(
                bytes.as_ptr(),
                bytes.len() as u32,
                1,
                0x30000,
                side,
                side,
                0,
            )
        };
        if icon.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(icon))
    }
}
