//! The logo, drawn at any size.

use std::io::Cursor;

use image::{ImageFormat, RgbaImage};

const TILE: [f32; 3] = [17.0, 17.0, 27.0];
const MAUVE: [f32; 3] = [203.0, 166.0, 247.0];
const BLUE: [f32; 3] = [137.0, 180.0, 250.0];

/// How far a point is outside a box with round corners; negative inside.
fn from_box(p: [f32; 2], middle: [f32; 2], half: [f32; 2], round: f32) -> f32 {
    let x = (p[0] - middle[0]).abs() - half[0] + round;
    let y = (p[1] - middle[1]).abs() - half[1] + round;
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - round
}

/// How far a point is outside the play sign, which points to the right.
fn from_play(p: [f32; 2]) -> f32 {
    let (x, y) = (p[0] - 27.0, (p[1] - 42.0).abs());
    // Its slanted edges run from 7 above and below the middle to the tip.
    let slant = (x * 7.0 + y * 11.5 - 7.0 * 11.5) / 7.0_f32.hypot(11.5);
    slant.max(-x)
}

/// How far a point is outside the stripes of the open clapper.
fn from_clapper(p: [f32; 2]) -> f32 {
    const OPEN: f32 = 0.24;
    let (x, y) = (p[0] - 12.0, p[1] - 26.5);
    let (along, up) = (x * OPEN.cos() - y * OPEN.sin(), -x * OPEN.sin() - y * OPEN.cos());
    let bar = from_box([along, up], [20.0, 4.5], [20.0, 4.5], 2.0);
    // Slanted gaps, one every 16.
    let place = (along - up * 0.7 - 1.0).rem_euclid(16.0);
    let gap = (2.2 - (place - 8.0).abs()) * 0.82;
    bar.max(gap)
}

/// The logo on its dark tile, `size` pixels wide, as RGBA: a clapperboard with
/// a play sign. Drawn in a square of 64 by 64.
pub fn render_icon_rgba(size: u32) -> Vec<u8> {
    let size = size.max(1);
    let scale = size as f32 / 64.0;
    let covers = |outside: f32| (0.5 - outside * scale).clamp(0.0, 1.0);
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = [(x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale];
            let tile = covers(from_box(p, [32.0, 32.0], [32.0, 32.0], 14.0));
            let board = from_box(p, [32.0, 42.0], [20.0, 12.5], 4.0).max(-from_play(p));
            let mark = covers(board.min(from_clapper(p)));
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
            assert!(at(18, 42)[2] > 200 && at(46, 42)[2] > 200, "the board at {size}");
            assert!(at(30, 42)[2] < 120, "the play sign at {size}");
            assert_eq!(at(32, 60), [17, 17, 27, 255], "the tile at {size}");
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
        let lit = render_icon_with_light(32, Some([203, 166, 247]));
        RgbaImage::from_raw(32, 32, lit).unwrap().save("target/logo-preview-light.png").unwrap();
        for (size, path) in [
            (256, "target/logo-preview.png"),
            (32, "target/logo-preview-32.png"),
            (16, "target/logo-preview-16.png"),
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
