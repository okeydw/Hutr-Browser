use crate::profile_badge;
use ab_glyph::{point, Font, FontRef, ScaleFont};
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

fn pixels(id: Uuid, name: &str, size: usize) -> Vec<u8> {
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
    let [red, green, blue] = profile_badge::color(id);
    let mut data = Vec::with_capacity(size * size * 4);
    let radius = side * 0.27;
    for y in (0..size).rev() {
        for x in 0..size {
            let delta =
                |n: usize| ((n as f32 + 0.5 - side * 0.5).abs() - side * 0.5 + radius).max(0.);
            let alpha = (radius + 0.5 - delta(x).hypot(delta(y))).clamp(0., 1.);
            let i = y * size + x;
            let bold = (mask[i] + if x > 0 { mask[i - 1] * 0.75 } else { 0. }).min(1.);
            for color in [blue, green, red] {
                let base = color as f32;
                data.push(((base + (255. - base) * bold) * alpha).round() as u8);
            }
            data.push((alpha * 255.).round() as u8);
        }
    }
    data
}

fn bitmap(id: Uuid, name: &str, side: i32) -> Vec<u8> {
    let bgra = pixels(id, name, side as usize);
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

pub(super) fn save(directory: &Path, id: Uuid, name: &str) -> std::io::Result<String> {
    let path = directory.join("hutr-profile.ico");
    let sizes = [16u8, 24, 32, 48, 64];
    let mut file = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    file.resize(6 + sizes.len() * 16, 0);
    for (i, size) in sizes.into_iter().enumerate() {
        let image = bitmap(id, name, size as i32);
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
    pub fn new(id: Uuid, name: &str, side: i32) -> std::io::Result<Self> {
        let bytes = bitmap(id, name, side);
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
