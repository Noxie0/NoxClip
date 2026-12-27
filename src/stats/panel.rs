//! What the overlay over a game looks like: its lines, the picture of them and
//! where that goes. The recorder shows it over the game, the settings page
//! shows it as an example.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{DRAW_TEXT_FORMAT, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC};
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::link::Frames;
use super::{Card, Details, Fan, Memory, Reading};
use crate::canvas::{Canvas, Font, Rgb};
use crate::config::{AppLanguage, OverlayLook, OverlayMode, OverlayPlace, OverlaySettings};

/// In points.
const LINE: f32 = 20.0;
const PAD: f32 = 10.0;
const LETTERS: f32 = 13.0;
/// How wide the second of two values can be, with the room before it.
const SECOND: f32 = 48.0;
const GRAPH: f32 = 34.0;
/// The longest frame time the graph shows is at least this.
const GRAPH_MS: f32 = 33.3;
/// How dark the shadow of a letter is.
const SHADE: f32 = 0.8;

/// While it is drawn, each colour of the picture holds one kind of ink. Which
/// colours they really have comes last, so that dark words work as well.
const NAMES: Rgb = [255, 0, 0];
const TEXT: Rgb = [0, 255, 0];
const CURVE: Rgb = [0, 0, 255];

fn width_of(mode: OverlayMode) -> f32 {
    match mode {
        OverlayMode::Simple => 78.0,
        OverlayMode::Advanced => 158.0,
        OverlayMode::Expanded => 204.0,
    }
}

/// Everything there is to show, whatever the mode.
#[derive(Debug, Clone, Default)]
pub struct Values {
    pub pc: Reading,
    pub frames: Option<Frames>,
    pub cpu_temperature: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub game_memory: Option<u64>,
    /// Of the picture of the game, in pixels.
    pub size: Option<(i32, i32)>,
    /// Hours and minutes.
    pub time: (u16, u16),
}

impl Values {
    /// Made up, for showing what it looks like.
    pub fn example() -> Self {
        const GB: u64 = 1 << 30;
        let memory = |used, total| Some(Memory { used, total });
        let graph = (0..100).map(|n| if n == 70 { 31.0 } else { 6.9 + (n % 7) as f32 / 4.0 }).collect();
        Self {
            pc: Reading {
                cpu_load: Some(34.4),
                card: Card {
                    load: Some(97.0),
                    temperature: Some(64.6),
                    memory: memory(8 * GB + GB / 10, 16 * GB - GB / 12),
                    mhz: Some(2805.0),
                    watts: Some(284.7),
                    fan: Some(Fan::Percent(45)),
                },
                ram: memory(22 * GB + GB / 2, 32 * GB - GB / 12),
                details: Details { cpu_mhz: Some(4449.6), busiest_core: Some(91.7), download: Some(1.24e6), upload: Some(8e4) },
            },
            frames: Some(Frames { pid: 1, fps: 143.6, average: 139.2, low_1: 97.8, low_01: 61.3, graph }),
            cpu_temperature: Some(61.2),
            cpu_watts: Some(88.3),
            game_memory: Some(6 * GB + GB / 5),
            size: Some((2560, 1440)),
            time: (9, 5),
        }
    }
}

pub fn time_now() -> (u16, u16) {
    // SAFETY: takes nothing.
    let now = unsafe { GetLocalTime() };
    (now.wHour, now.wMinute)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// A name and one value with all the room, or two in columns.
    Words { name: String, first: String, second: Option<String> },
    /// Milliseconds, the newest last.
    Graph(Vec<f32>),
}

impl Line {
    fn height(&self) -> f32 {
        if matches!(self, Self::Graph(_)) { GRAPH } else { LINE }
    }
}

const UNKNOWN: &str = "–";

fn percent(load: Option<f32>) -> String {
    load.map_or_else(|| UNKNOWN.to_owned(), |load| format!("{load:.0}%"))
}

fn gigabytes(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

fn memory(memory: Option<Memory>) -> String {
    memory.map_or_else(|| UNKNOWN.to_owned(), |m| format!("{:.1} / {:.0} GB", gigabytes(m.used), gigabytes(m.total)))
}

/// Frames per second; 0 is one that cannot be told yet.
fn rate(fps: Option<f32>) -> String {
    fps.filter(|fps| *fps > 0.0).map_or_else(|| UNKNOWN.to_owned(), |fps| format!("{fps:.0}"))
}

/// Left out where the PC does not tell, but its place stays.
fn with_unit(value: Option<f32>, unit: &str) -> String {
    value.map_or_else(String::new, |value| format!("{value:.0}{unit}"))
}

pub fn lines_of(mode: OverlayMode, now: &Values, language: AppLanguage) -> Vec<Line> {
    let one = |name: &str, value: String| {
        Line::Words { name: crate::i18n::tr_dyn(language, name).to_owned(), first: value, second: None }
    };
    let two = |name: &str, first: String, second: String| Line::Words { name: name.to_owned(), first, second: Some(second) };
    let frames = now.frames.as_ref();
    let (pc, card) = (&now.pc, &now.pc.card);

    let mut lines = vec![one("FPS", rate(frames.map(|f| f.fps)))];
    if mode == OverlayMode::Simple {
        return lines;
    }
    let all = mode == OverlayMode::Expanded;
    if all {
        lines.push(one("Average", rate(frames.map(|f| f.average))));
        lines.push(one("1% low", rate(frames.map(|f| f.low_1))));
        lines.push(one("0.1% low", rate(frames.map(|f| f.low_01))));
        let took = frames.filter(|f| f.fps > 0.0).map(|f| format!("{:.1} ms", 1_000.0 / f.fps));
        lines.push(one("Frame time", took.unwrap_or_else(|| UNKNOWN.to_owned())));
        lines.push(Line::Graph(frames.map(|f| f.graph.clone()).unwrap_or_default()));
    }
    lines.push(two("GPU", percent(card.load), with_unit(card.temperature, "°C")));
    if all {
        if card.mhz.is_some() || card.watts.is_some() {
            lines.push(two("", with_unit(card.mhz, " MHz"), with_unit(card.watts, " W")));
        }
        if let Some(fan) = card.fan {
            lines.push(one("Fan", match fan {
                Fan::Percent(percent) => format!("{percent}%"),
                Fan::Rpm(rpm) => format!("{rpm} RPM"),
            }));
        }
        lines.push(one("VRAM", memory(card.memory)));
    }
    lines.push(two("CPU", percent(pc.cpu_load), with_unit(now.cpu_temperature, "°C")));
    if !all {
        lines.push(one("VRAM", memory(card.memory)));
        lines.push(one("RAM", memory(pc.ram)));
        return lines;
    }
    let details = &pc.details;
    lines.push(two("", with_unit(details.cpu_mhz, " MHz"), with_unit(now.cpu_watts, " W")));
    lines.push(one("Top core", percent(details.busiest_core)));
    lines.push(one("RAM", memory(pc.ram)));
    if let Some(bytes) = now.game_memory {
        lines.push(one("Game RAM", format!("{:.1} GB", gigabytes(bytes))));
    }
    if let Some((down, up)) = details.download.zip(details.upload) {
        lines.push(one("Network", format!("↓ {:.1}  ↑ {:.1} MB/s", down / 1e6, up / 1e6)));
    }
    if let Some((width, height)) = now.size {
        lines.push(one("Resolution", format!("{width} × {height}")));
    }
    lines.push(one("Time", format!("{}:{:02}", now.time.0, now.time.1)));
    lines
}

/// Words on a see-through panel, ready for Windows.
pub struct Picture {
    canvas: Canvas,
    font: Font,
    scale: f32,
    /// In points.
    room: (f32, f32),
}

/// How large the panel is for these lines, in points.
pub fn room_for(mode: OverlayMode, lines: &[Line]) -> (f32, f32) {
    (width_of(mode), lines.iter().map(Line::height).sum::<f32>() + PAD * 1.4)
}

impl Picture {
    /// `scale`: pixels for each point.
    pub fn new(room: (f32, f32), scale: f32) -> Result<Self, String> {
        let px = |points: f32| (points * scale).round() as i32;
        Ok(Self { canvas: Canvas::new(px(room.0), px(room.1))?, font: Font::new(px(LETTERS)), scale, room })
    }

    pub fn fits(&self, room: (f32, f32), scale: f32) -> bool {
        self.room == room && self.scale == scale
    }

    /// For copying it with GDI.
    pub fn dc(&self) -> HDC {
        self.canvas.dc()
    }

    /// Blue, green, red and how solid, each colour multiplied by that already.
    pub fn pixels(&mut self) -> &[u8] {
        self.canvas.pixels()
    }

    pub fn size(&self) -> (i32, i32) {
        let whole = self.canvas.whole();
        (whole.right, whole.bottom)
    }

    pub fn draw(&mut self, lines: &[Line], look: &OverlayLook) {
        let scale = self.scale;
        let px = |points: f32| (points * scale).round() as i32;
        let (left, right) = (px(PAD), self.canvas.whole().right - px(PAD));
        self.canvas.pixels().fill(0);
        let mut top = PAD * 0.7;
        for line in lines {
            let row = RECT { left, top: px(top), right, bottom: px(top + line.height()) };
            top += line.height();
            match line {
                Line::Words { name, first, second } => {
                    self.put(name, row, DT_LEFT, NAMES);
                    let first_ends = if second.is_some() { right - px(SECOND) } else { right };
                    self.put(first, RECT { right: first_ends, ..row }, DT_RIGHT, TEXT);
                    self.put(second.as_deref().unwrap_or_default(), row, DT_RIGHT, TEXT);
                }
                Line::Graph(times) => self.curve(times, RECT { top: row.top + px(3.0), bottom: row.bottom - px(5.0), ..row }),
            }
        }
        self.colour(look);
    }

    fn put(&mut self, words: &str, area: RECT, side: DRAW_TEXT_FORMAT, ink: Rgb) {
        if !words.is_empty() {
            self.canvas.write(words, &self.font, area, side | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, ink);
        }
    }

    /// One column for each pixel, as high as the picture took.
    fn curve(&mut self, times: &[f32], area: RECT) {
        let (wide, high) = (area.right - area.left, (area.bottom - area.top) as f32);
        let most = times.iter().copied().fold(GRAPH_MS, f32::max);
        let floor = RECT { top: area.bottom - 1, ..area };
        self.canvas.fill(floor, 0.0, NAMES, 0.5);
        if times.is_empty() {
            return;
        }
        for x in 0..wide {
            let ms = times[x as usize * times.len() / wide as usize];
            let top = area.bottom - (ms / most * high).round() as i32;
            let column = RECT { left: area.left + x, right: area.left + x + 1, top, bottom: area.bottom };
            self.canvas.fill(column, 0.0, CURVE, 0.35);
            self.canvas.fill(RECT { bottom: (top + self.scale.round().max(1.0) as i32).min(area.bottom), ..column }, 0.0, CURVE, 1.0);
        }
    }

    /// Puts the real colours in place of the kinds of ink.
    fn colour(&mut self, look: &OverlayLook) {
        let (width, height) = self.size();
        let half = (width as f32 / 2.0, height as f32 / 2.0);
        let round = (look.round as f32 * self.scale).min(half.0).min(half.1);
        let part = |percent: u32| percent.min(100) as f32 / 100.0;
        let (ink, behind) = (part(look.ink_opacity), part(look.back_opacity));
        // In the order the picture has them: blue, green, red.
        let inks = [look.graph, look.text, look.names];
        let away = self.scale.round().max(1.0) as i32;
        let shades = look.shadow.then(|| self.canvas.pixels().to_vec());
        let shade_at = |x: i32, y: i32| {
            let from = shades.as_ref().filter(|_| x >= away && y >= away)?;
            let at = (((y - away) * width + x - away) * 4) as usize;
            from[at..at + 3].iter().max().map(|most| f32::from(*most) / 255.0 * SHADE * ink)
        };
        for (i, pixel) in self.canvas.pixels().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as i32 % width, i as i32 / width);
            let dx = ((x as f32 + 0.5 - half.0).abs() - half.0 + round).max(0.0);
            let dy = ((y as f32 + 0.5 - half.1).abs() - half.1 + round).max(0.0);
            let inside = if round > 0.0 { (round + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0) } else { 1.0 };
            // Every colour already multiplied by how solid the pixel is.
            let mut solid = behind * inside;
            let mut rgb = look.back.map(|c| f32::from(c) * solid);
            let mut cover = |[r, g, b]: Rgb, much: f32| {
                for (old, new) in rgb.iter_mut().zip([r, g, b]) {
                    *old = *old * (1.0 - much) + f32::from(new) * much;
                }
                solid += (1.0 - solid) * much;
            };
            if let Some(much) = shade_at(x, y) {
                cover([0; 3], much);
            }
            for (much, colour) in [pixel[0], pixel[1], pixel[2]].into_iter().zip(inks) {
                cover(colour, f32::from(much) / 255.0 * ink);
            }
            let solid = (solid * 255.0).ceil().min(255.0) as u8;
            let [r, g, b] = rgb.map(|c| (c.round() as u8).min(solid));
            pixel.copy_from_slice(&[b, g, r, solid]);
        }
    }
}

/// Where in `game` the panel goes. `scale`: pixels for each point.
pub fn place_of(game: RECT, settings: &OverlaySettings, size: (i32, i32), scale: f32) -> POINT {
    let gap = (settings.margin as f32 * scale).round() as i32;
    // The room that is left; none if the panel is larger than the game.
    let room = ((game.right - game.left - size.0).max(0), (game.bottom - game.top - size.1).max(0));
    let part = |room: i32, thousandths: u32| (room as f32 * thousandths.min(1000) as f32 / 1000.0).round() as i32;
    let (near, far) = ((gap.min(room.0), gap.min(room.1)), ((room.0 - gap).max(0), (room.1 - gap).max(0)));
    let (x, y) = match settings.place {
        OverlayPlace::TopLeft => near,
        OverlayPlace::TopRight => (far.0, near.1),
        OverlayPlace::BottomLeft => (near.0, far.1),
        OverlayPlace::BottomRight => far,
        OverlayPlace::Custom => (part(room.0, settings.across), part(room.1, settings.down)),
    };
    POINT { x: game.left + x, y: game.top + y }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;
    const LANGUAGES: [AppLanguage; 3] = [AppLanguage::English, AppLanguage::Deutsch, AppLanguage::Greek];

    fn values() -> Values {
        Values::example()
    }

    fn words(mode: OverlayMode, values: &Values) -> Vec<String> {
        let words = |line: &Line| match line {
            Line::Words { name, first, second } => format!("{name} {first} {}", second.clone().unwrap_or_default()).trim().to_owned(),
            Line::Graph(_) => "(graph)".to_owned(),
        };
        lines_of(mode, values, AppLanguage::English).iter().map(words).collect()
    }

    #[test]
    fn each_mode_says_more() {
        assert_eq!(words(OverlayMode::Simple, &values()), ["FPS 144"]);
        assert_eq!(words(OverlayMode::Advanced, &values()), ["FPS 144", "GPU 97% 65°C", "CPU 34% 61°C", "VRAM 8.1 / 16 GB", "RAM 22.5 / 32 GB"]);
        assert_eq!(
            words(OverlayMode::Expanded, &values()),
            [
                "FPS 144", "Average 139", "1% low 98", "0.1% low 61", "Frame time 7.0 ms", "(graph)", "GPU 97% 65°C", "2805 MHz 285 W", "Fan 45%",
                "VRAM 8.1 / 16 GB", "CPU 34% 61°C", "4450 MHz 88 W", "Top core 92%", "RAM 22.5 / 32 GB", "Game RAM 6.2 GB",
                "Network ↓ 1.2  ↑ 0.1 MB/s", "Resolution 2560 × 1440", "Time 9:05",
            ]
        );
    }

    #[test]
    fn what_is_not_known_is_not_made_up() {
        assert_eq!(words(OverlayMode::Advanced, &Values::default()), ["FPS –", "GPU –", "CPU –", "VRAM –", "RAM –"]);
        let mut early = values();
        early.frames.as_mut().unwrap().low_01 = 0.0;
        assert!(words(OverlayMode::Expanded, &early).contains(&"0.1% low –".to_owned()));
    }

    #[test]
    fn it_goes_where_it_should() {
        let game = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let mut settings = OverlaySettings { margin: 5, across: 0, down: 1000, ..Default::default() };
        let mut at = |place, size| {
            settings.place = place;
            let p = place_of(game, &settings, size, 2.0);
            (p.x, p.y)
        };
        assert_eq!(at(OverlayPlace::TopLeft, (150, 100)), (-1910, 10));
        assert_eq!(at(OverlayPlace::TopRight, (150, 100)), (-160, 10));
        assert_eq!(at(OverlayPlace::BottomLeft, (150, 100)), (-1910, 970));
        assert_eq!(at(OverlayPlace::BottomRight, (150, 100)), (-160, 970));
        assert_eq!(at(OverlayPlace::Custom, (150, 100)), (-1920, 980), "right to the edges");
        for place in OverlayPlace::ALL {
            assert_eq!(at(place, (3000, 2000)), (-1920, 0), "larger than the game");
        }
        settings.across = 500;
        assert_eq!(place_of(game, &settings, (120, 80), 2.0), POINT { x: -1020, y: 1000 });
    }

    /// Of a panel with these lines: blue, green, red, how solid.
    fn drawn(mode: OverlayMode, look: &OverlayLook) -> (usize, Vec<[u8; 4]>) {
        let lines = lines_of(mode, &values(), AppLanguage::English);
        let mut picture = Picture::new(room_for(mode, &lines), 1.0).unwrap();
        picture.draw(&lines, look);
        (picture.size().0 as usize, picture.pixels().chunks_exact(4).map(|p| p.try_into().unwrap()).collect())
    }

    #[test]
    fn the_panel_is_see_through_and_its_words_are_not() {
        let look = OverlayLook::default();
        for mode in OverlayMode::ALL {
            let (width, pixels) = drawn(mode, &look);
            assert_eq!(pixels[0][3], 0, "the corner is cut off");
            let panel = pixels[3 * width + width / 2];
            assert_eq!(panel, [0, 0, 0, (0.62_f32 * 255.0).ceil() as u8]);
            assert!(pixels.iter().any(|p| p[3] > 230), "words");
            // Colours are never stronger than their opacity.
            assert!(pixels.iter().all(|p| p[..3].iter().all(|c| *c <= p[3])));
        }
    }

    #[test]
    fn it_has_the_colours_that_were_chosen() {
        let mut look = OverlayLook {
            text: [0, 0, 0],
            names: [255, 0, 0],
            back: [255, 255, 255],
            back_opacity: 100,
            round: 0,
            ..Default::default()
        };
        let (_, pixels) = drawn(OverlayMode::Simple, &look);
        assert_eq!(pixels[0], [255; 4], "not round");
        assert!(pixels.iter().any(|p| p[..3].iter().all(|c| *c < 30)), "black words");
        assert!(pixels.iter().any(|p| p[2] > 230 && p[0] < 60), "a red name");
        // Nothing but half solid words.
        (look.back_opacity, look.ink_opacity) = (0, 50);
        let (_, pixels) = drawn(OverlayMode::Simple, &look);
        assert_eq!(pixels[0], [0; 4]);
        let most = pixels.iter().map(|p| p[3]).max().unwrap();
        assert!((110..=128).contains(&most), "{most}");
        // A shadow adds to what is there.
        let count = |look: &OverlayLook| drawn(OverlayMode::Simple, look).1.iter().filter(|p| p[3] > 20).count();
        let without = count(&look);
        look.shadow = true;
        assert!(count(&look) > without);
    }

    /// The words fit beside each other even at their longest.
    #[test]
    fn long_values_do_not_touch() {
        let mut most = values();
        most.pc.cpu_load = Some(100.0);
        most.pc.card.load = Some(100.0);
        most.pc.card.temperature = Some(105.0);
        most.cpu_temperature = Some(100.0);
        most.pc.card.watts = Some(600.0);
        most.pc.details.cpu_mhz = Some(5850.0);
        most.pc.ram = Some(Memory { used: 121 * GB, total: 128 * GB });
        most.pc.card.memory = Some(Memory { used: 23 * GB + GB / 2, total: 24 * GB });
        most.pc.details.download = Some(125.4e6);
        most.pc.details.upload = Some(12.4e6);
        most.size = Some((3840, 2160));
        most.frames.as_mut().unwrap().fps = 1_999.0;
        let picture = Picture::new((10.0, 10.0), 1.0).unwrap();
        let wide = |words: &str| if words.is_empty() { 0.0 } else { picture.canvas.measure(words, &picture.font).0 as f32 + 5.0 };
        for (mode, language) in OverlayMode::ALL.into_iter().flat_map(|mode| LANGUAGES.map(|language| (mode, language))) {
            let room = width_of(mode) - PAD * 2.0;
            for line in lines_of(mode, &most, language) {
                let Line::Words { name, first, second } = line else { continue };
                let taken = second.as_ref().map_or(0.0, |second| {
                    assert!(wide(second) <= SECOND, "{second}");
                    SECOND
                });
                assert!(wide(&name) + wide(&first) + taken <= room + 5.0, "{language:?}: {name} {first} {second:?}");
            }
        }
    }

    /// Dev aid: how it looks over a light and a dark picture.
    #[test]
    #[ignore = "needs REWARP_DUMP_DIR"]
    fn overlay_looks() {
        for (name, behind) in [("dark", 40u32), ("light", 225)] {
            for mode in OverlayMode::ALL {
                let lines = lines_of(mode, &values(), AppLanguage::English);
                let mut picture = Picture::new(room_for(mode, &lines), 1.5).unwrap();
                picture.draw(&lines, &OverlayLook::default());
                let (width, height) = picture.size();
                let mut bgra = picture.pixels().to_vec();
                for pixel in bgra.chunks_exact_mut(4) {
                    let through = 255 - u32::from(pixel[3]);
                    for c in &mut pixel[..3] {
                        *c = (u32::from(*c) + behind * through / 255).min(255) as u8;
                    }
                    pixel[3] = 255;
                }
                let frame = crate::screenshot::RawFrame { width: width as u32, height: height as u32, bgra };
                let to = std::path::Path::new(&std::env::var("REWARP_DUMP_DIR").unwrap()).join(format!("overlay-{mode:?}-{name}.png"));
                crate::screenshot::save_png(&to, frame).unwrap();
            }
        }
    }
}
