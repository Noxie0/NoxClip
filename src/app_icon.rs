//! The logo, drawn at any size.

use std::io::Cursor;

use image::{ImageFormat, RgbaImage};

const TILE: [f32; 3] = [17.0, 17.0, 27.0];
const MAUVE: [f32; 3] = [203.0, 166.0, 247.0];
const BLUE: [f32; 3] = [137.0, 180.0, 250.0];

/// How far a point is from the line between two others.
fn from_line(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (along, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = (to[0] * along[0] + to[1] * along[1]) / (along[0] * along[0] + along[1] * along[1]);
    let t = t.clamp(0.0, 1.0);
    (to[0] - along[0] * t).hypot(to[1] - along[1] * t)
}

/// How far a point is outside a box with round corners; negative inside.
fn from_box(p: [f32; 2], middle: [f32; 2], half: [f32; 2], round: f32) -> f32 {
    let x = (p[0] - middle[0]).abs() - half[0] + round;
    let y = (p[1] - middle[1]).abs() - half[1] + round;
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - round
}

/// The logo on its dark tile, `size` pixels wide, as RGBA: a prompt and its
/// block. Drawn in a square of 64 by 64.
pub fn render_icon_rgba(size: u32) -> Vec<u8> {
    let size = size.max(1);
    let scale = size as f32 / 64.0;
    let covers = |outside: f32| (0.5 - outside * scale).clamp(0.0, 1.0);
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = [(x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale];
            let tile = covers(from_box(p, [32.0, 32.0], [32.0, 32.0], 14.0));
            let chevron = from_line(p, [16.0, 17.0], [34.0, 32.0]).min(from_line(p, [34.0, 32.0], [16.0, 47.0])) - 4.5;
            let block = from_box(p, [47.0, 46.0], [7.0, 5.0], 1.5);
            let mark = covers(chevron.min(block));
            let across = ((p[0] + p[1]) / 128.0).clamp(0.0, 1.0);
            for c in 0..3 {
                let ink = MAUVE[c] + (BLUE[c] - MAUVE[c]) * across;
                rgba.push((TILE[c] + (ink - TILE[c]) * mark).round() as u8);
            }
            rgba.push((255.0 * tile).round() as u8);
        }
    }
    rgba
}
/// The logo with a small light in the upper right corner, for the tray.
pub fn render_icon_with_light(size: u32, light: Option<[u8; 3]>) -> Vec<u8> {
    let mut rgba = render_icon_rgba(size);
    let Some(light) = light else { return rgba };
    let scale = size as f32 / 64.0;
    for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % size) as f32 + 0.5, (i as u32 / size) as f32 + 0.5);
        let away = (x - 49.0 * scale).hypot(y - 15.0 * scale);
        // A gap around it, or it would run into the logo.
        let clear = (19.0 * scale - away + 0.5).clamp(0.0, 1.0);
        let lit = (14.0 * scale - away + 0.5).clamp(0.0, 1.0);
        pixel[3] = (f32::from(pixel[3]) * (1.0 - clear) + 255.0 * lit).min(255.0) as u8;
        for (c, l) in pixel.iter_mut().zip(light) {
            *c = (f32::from(*c) * (1.0 - lit) + f32::from(l) * lit).round() as u8;
        }
    }
    rgba
}

/// The logo as an .ico file, for shortcuts.
pub fn ico_bytes() -> Vec<u8> {
    let png = |size: u32| {
        let mut png = Cursor::new(Vec::new());
        let picture = RgbaImage::from_raw(size, size, render_icon_rgba(size))?;
        picture.write_to(&mut png, ImageFormat::Png).ok()?;
        Some((size, png.into_inner()))
    };
    let pictures: Vec<(u32, Vec<u8>)> = [256, 64, 48, 32, 16].into_iter().filter_map(png).collect();

    let mut ico = vec![0, 0, 1, 0];
    ico.extend((pictures.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pictures.len() as u32;
    for (size, png) in &pictures {
        // 256 is written as 0; then one plane of 32 bits per pixel.
        ico.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    pictures.iter().for_each(|(_, png)| ico.extend(png));
    ico
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_is_there_at_every_size() {
        for size in [16, 32, 64, 256] {
            let icon = RgbaImage::from_raw(size, size, render_icon_rgba(size)).unwrap();
            let at = |x: u32, y: u32| icon[(x * size / 64, y * size / 64)].0;
            assert_eq!(at(0, 0)[3], 0, "round corners at {size}");
            assert!(at(33, 32)[2] > 200, "the tip of the chevron at {size}");
            assert!(at(47, 46)[2] > 200, "the block at {size}");
            assert_eq!(at(50, 24), [17, 17, 27, 255], "the tile at {size}");
        }
    }
    #[test]
    fn the_light_is_seen_in_its_corner() {
        let icon = RgbaImage::from_raw(64, 64, render_icon_with_light(64, Some([255, 77, 77]))).unwrap();
        assert_eq!(icon[(49, 15)].0, [255, 77, 77, 255]);
        assert_eq!(icon[(49, 32)][3], 0, "the gap");
        assert_eq!(render_icon_with_light(64, None), render_icon_rgba(64));
    }

    #[test]
    fn the_ico_file_holds_every_size() {
        let ico = ico_bytes();
        let sizes: Vec<u8> = (0..5).map(|i| ico[6 + 16 * i]).collect();
        assert_eq!(sizes, [0, 64, 48, 32, 16]);
        let last = u32::from_le_bytes(ico[6 + 16 * 4 + 12..][..4].try_into().unwrap()) as usize;
        assert_eq!(&ico[last + 1..last + 4], b"PNG");
    }

    // cargo test --lib app_icon::tests::write_logo_previews -- --ignored
    #[test]
    #[ignore = "writes PNGs to target"]
    fn write_logo_previews() {
        std::fs::create_dir_all("target").unwrap();
        for (size, path) in [
            (256, "target/logo-preview.png"),
            (32, "target/logo-preview-32.png"),
            // The one the programs carry.
            (256, "assets/icon.png"),
        ] {
            let rgba = render_icon_rgba(size);
            RgbaImage::from_raw(size, size, rgba)
                .unwrap()
                .save(path)
                .unwrap();
        }
    }
}
