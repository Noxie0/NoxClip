//! What the overlay over a game looks like: its lines, the picture of them and
//! where that goes. The recorder shows it over the game, the settings page
//! shows it as an example.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{DRAW_TEXT_FORMAT, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC};
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::link::Frames;
use super::{Card, Details, Fan, Memory, Reading};
use crate::canvas::{Canvas, Font, Rgb};
use crate::config::{AppLanguage, OverlayItem, OverlayLook, OverlayMode, OverlayPlace, OverlaySettings, OverlaySpots};

/// In points.
const LINE: f32 = 20.0;
const PAD: f32 = 10.0;
const LETTERS: f32 = 13.0;
/// How wide the second of two values can be, with the room before it.
const SECOND: f32 = 48.0;
const GRAPH: f32 = 34.0;
/// How wide the graph is at least, in the custom mode.
const GRAPH_WIDE: f32 = 120.0;
/// Between a name and the longest value.
const BETWEEN: f32 = 12.0;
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
        // The other one goes by what is ticked, see `room_for`.
        OverlayMode::Advanced | OverlayMode::Custom => 158.0,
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
            frames: Some(Frames { pid: 1, fps: 143.6, average: 139.2, low_1: 97.8, low_01: 61.3, graph, times: Vec::new() }),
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

/// A line, and how it differs from the others.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub line: Line,
    /// 1 = as large as the others.
    pub size: f32,
    /// In place of the common one.
    pub ink: Option<Rgb>,
    /// How much room its longest value needs, in points. It does not go by the
    /// value of the moment, or the panel would change its width all the time.
    wide: f32,
}

impl Row {
    fn height(&self) -> f32 {
        self.line.height() * self.size
    }
}

/// What has to be measured. Each costs a little.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    pub pc: bool,
    pub details: bool,
    pub game_memory: bool,
}

pub fn needs_of(settings: &OverlaySettings) -> Needs {
    use OverlayItem as I;
    let any = |test: fn(I) -> bool| settings.rows.iter().any(|row| row.on && test(row.item));
    match settings.mode {
        OverlayMode::Simple => Needs::default(),
        OverlayMode::Advanced => Needs { pc: true, ..Default::default() },
        OverlayMode::Expanded => Needs { pc: true, details: true, game_memory: true },
        OverlayMode::Custom => Needs {
            pc: any(|item| {
                !matches!(
                    item,
                    I::Fps | I::Average | I::Low1 | I::Low01 | I::FrameTime | I::Graph | I::CpuTemperature | I::CpuPower | I::GameRam | I::Resolution | I::Time
                )
            }),
            details: any(|item| matches!(item, I::CpuClock | I::TopCore | I::Network)),
            game_memory: any(|item| item == I::GameRam),
        },
    }
}

/// Everything the panel shows, from top to bottom.
pub fn rows_of(settings: &OverlaySettings, now: &Values, language: AppLanguage) -> Vec<Row> {
    if settings.mode != OverlayMode::Custom {
        return lines_of(settings.mode, now, language).into_iter().map(|line| Row { line, size: 1.0, ink: None, wide: 0.0 }).collect();
    }
    let ticked = settings.rows.iter().filter(|row| row.on);
    ticked
        .map(|row| {
            let name = if row.name { crate::i18n::tr_dyn(language, row.item.label()) } else { "" };
            let size = row.size as f32 / 100.0;
            let (line, wide) = match value_of(row.item, now) {
                Some((value, longest)) => {
                    let between = if name.is_empty() { 0.0 } else { BETWEEN };
                    (Line::Words { name: name.to_owned(), first: value, second: None }, width_of_words(name) + between + width_of_words(longest))
                }
                None => (Line::Graph(now.frames.as_ref().map(|f| f.graph.clone()).unwrap_or_default()), GRAPH_WIDE),
            };
            Row { line, size, ink: row.color, wide: wide * size }
        })
        .collect()
}

/// What an item says now, and the longest it can say. `None` for the graph.
fn value_of(item: OverlayItem, now: &Values) -> Option<(String, &'static str)> {
    use OverlayItem as I;
    let unit = |value: Option<f32>, unit: &str| value.map_or_else(|| UNKNOWN.to_owned(), |value| format!("{value:.0}{unit}"));
    let frames = now.frames.as_ref();
    let (pc, card) = (&now.pc, &now.pc.card);
    Some(match item {
        I::Fps => (rate(frames.map(|f| f.fps)), "1999"),
        I::Average => (rate(frames.map(|f| f.average)), "1999"),
        I::Low1 => (rate(frames.map(|f| f.low_1)), "1999"),
        I::Low01 => (rate(frames.map(|f| f.low_01)), "1999"),
        I::FrameTime => (frame_time(frames), "999.9 ms"),
        I::Graph => return None,
        I::Gpu => (percent(card.load), "100%"),
        I::GpuTemperature => (unit(card.temperature, "°C"), "105°C"),
        I::GpuClock => (unit(card.mhz, " MHz"), "3500 MHz"),
        I::GpuPower => (unit(card.watts, " W"), "600 W"),
        I::GpuFan => (card.fan.map_or_else(|| UNKNOWN.to_owned(), fan), "4000 RPM"),
        I::Vram => (memory(card.memory), "23.5 / 24 GB"),
        I::Cpu => (percent(pc.cpu_load), "100%"),
        I::CpuTemperature => (unit(now.cpu_temperature, "°C"), "105°C"),
        I::CpuClock => (unit(pc.details.cpu_mhz, " MHz"), "5850 MHz"),
        I::CpuPower => (unit(now.cpu_watts, " W"), "300 W"),
        I::TopCore => (percent(pc.details.busiest_core), "100%"),
        I::Ram => (memory(pc.ram), "121.5 / 128 GB"),
        I::GameRam => (now.game_memory.map_or_else(|| UNKNOWN.to_owned(), |bytes| format!("{:.1} GB", gigabytes(bytes))), "99.9 GB"),
        I::Network => (pc.details.download.zip(pc.details.upload).map_or_else(|| UNKNOWN.to_owned(), network), "↓ 125.4  ↑ 125.4 MB/s"),
        I::Resolution => (now.size.map_or_else(|| UNKNOWN.to_owned(), |(width, height)| format!("{width} × {height}")), "3840 × 2160"),
        I::Time => (format!("{}:{:02}", now.time.0, now.time.1), "23:59"),
    })
}

/// In points, at the common size. Only names and the longest values get here,
/// which are few, so they are remembered.
fn width_of_words(words: &str) -> f32 {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static KNOWN: RefCell<HashMap<String, f32>> = RefCell::default();
    }
    if words.is_empty() {
        return 0.0;
    }
    KNOWN.with_borrow_mut(|known| {
        if let Some(wide) = known.get(words) {
            return *wide;
        }
        // Measured large, as small letters are rounded to pixels.
        const TIMES: f32 = 8.0;
        let Ok(canvas) = Canvas::new(1, 1) else { return words.chars().count() as f32 * LETTERS };
        let wide = canvas.measure(words, &Font::new((LETTERS * TIMES) as i32)).0 as f32 / TIMES + 2.0;
        known.insert(words.to_owned(), wide);
        wide
    })
}

fn fan(fan: Fan) -> String {
    match fan {
        Fan::Percent(percent) => format!("{percent}%"),
        Fan::Rpm(rpm) => format!("{rpm} RPM"),
    }
}

fn network((down, up): (f64, f64)) -> String {
    format!("↓ {:.1}  ↑ {:.1} MB/s", down / 1e6, up / 1e6)
}

fn frame_time(frames: Option<&Frames>) -> String {
    frames.filter(|f| f.fps > 0.0).map_or_else(|| UNKNOWN.to_owned(), |f| format!("{:.1} ms", 1_000.0 / f.fps))
}

fn lines_of(mode: OverlayMode, now: &Values, language: AppLanguage) -> Vec<Line> {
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
        lines.push(one("Frame time", frame_time(frames)));
        lines.push(Line::Graph(frames.map(|f| f.graph.clone()).unwrap_or_default()));
    }
    lines.push(two("GPU", percent(card.load), with_unit(card.temperature, "°C")));
    if all {
        if card.mhz.is_some() || card.watts.is_some() {
            lines.push(two("", with_unit(card.mhz, " MHz"), with_unit(card.watts, " W")));
        }
        if let Some(now) = card.fan {
            lines.push(one("Fan", fan(now)));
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
    if let Some(speeds) = details.download.zip(details.upload) {
        lines.push(one("Network", network(speeds)));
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
    /// One for each size there is, by its pixels.
    fonts: Vec<(i32, Font)>,
    scale: f32,
    /// In points.
    room: (f32, f32),
}

/// How large the panel is for these rows, in points.
pub fn room_for(mode: OverlayMode, rows: &[Row]) -> (f32, f32) {
    let width = if mode == OverlayMode::Custom { rows.iter().map(|row| row.wide).fold(0.0, f32::max) + PAD * 2.0 } else { width_of(mode) };
    (width, rows.iter().map(Row::height).sum::<f32>() + PAD * 1.4)
}

/// How large a [`Picture`] with that room is.
pub fn size_in_pixels(room: (f32, f32), scale: f32) -> (i32, i32) {
    let px = |points: f32| (points * scale).round() as i32;
    (px(room.0), px(room.1))
}

impl Picture {
    /// `scale`: pixels for each point.
    pub fn new(room: (f32, f32), scale: f32) -> Result<Self, String> {
        let (width, height) = size_in_pixels(room, scale);
        Ok(Self { canvas: Canvas::new(width, height)?, fonts: Vec::new(), scale, room })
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

    pub fn draw(&mut self, rows: &[Row], look: &OverlayLook) {
        let scale = self.scale;
        let px = |points: f32| (points * scale).round() as i32;
        let (left, right) = (px(PAD), self.canvas.whole().right - px(PAD));
        self.canvas.pixels().fill(0);
        let mut top = PAD * 0.7;
        // Which rows of pixels have a colour of their own.
        let mut own = Vec::new();
        for Row { line, size, ink, .. } in rows {
            let (size, high) = (*size, line.height() * size);
            let row = RECT { left, top: px(top), right, bottom: px(top + high) };
            top += high;
            own.extend(ink.map(|ink| (row.top..row.bottom, ink)));
            match line {
                Line::Words { name, first, second } => {
                    let letters = px(LETTERS * size);
                    self.put(name, letters, row, DT_LEFT, NAMES);
                    let first_ends = if second.is_some() { right - px(SECOND * size) } else { right };
                    self.put(first, letters, RECT { right: first_ends, ..row }, DT_RIGHT, TEXT);
                    self.put(second.as_deref().unwrap_or_default(), letters, row, DT_RIGHT, TEXT);
                }
                Line::Graph(times) => self.curve(times, RECT { top: row.top + px(3.0 * size), bottom: row.bottom - px(5.0 * size), ..row }),
            }
        }
        self.colour(look, &own);
    }

    fn put(&mut self, words: &str, letters: i32, area: RECT, side: DRAW_TEXT_FORMAT, ink: Rgb) {
        if words.is_empty() {
            return;
        }
        let at = self.fonts.iter().position(|(pixels, _)| *pixels == letters).unwrap_or_else(|| {
            self.fonts.push((letters, Font::new(letters)));
            self.fonts.len() - 1
        });
        self.canvas.write(words, &self.fonts[at].1, area, side | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX, ink);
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
    fn colour(&mut self, look: &OverlayLook, own: &[(std::ops::Range<i32>, Rgb)]) {
        let (width, height) = self.size();
        let half = (width as f32 / 2.0, height as f32 / 2.0);
        let round = (look.round as f32 * self.scale).min(half.0).min(half.1);
        let part = |percent: u32| percent.min(100) as f32 / 100.0;
        let (ink, behind) = (part(look.ink_opacity), part(look.back_opacity));
        // In the order the picture has them: blue, green, red.
        let inks_at = |y: i32| match own.iter().find(|(rows, _)| rows.contains(&y)) {
            Some((_, ink)) => [*ink, *ink, look.names],
            None => [look.graph, look.text, look.names],
        };
        let mut inks = inks_at(0);
        let away = self.scale.round().max(1.0) as i32;
        let shades = look.shadow.then(|| self.canvas.pixels().to_vec());
        let shade_at = |x: i32, y: i32| {
            let from = shades.as_ref().filter(|_| x >= away && y >= away)?;
            let at = (((y - away) * width + x - away) * 4) as usize;
            from[at..at + 3].iter().max().map(|most| f32::from(*most) / 255.0 * SHADE * ink)
        };
        for (i, pixel) in self.canvas.pixels().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as i32 % width, i as i32 / width);
            if x == 0 {
                inks = inks_at(y);
            }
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
    let part = |room: i32, share: u32, whole: u32| (room as f32 * share.min(whole) as f32 / whole as f32).round() as i32;
    let (near, far) = ((gap.min(room.0), gap.min(room.1)), ((room.0 - gap).max(0), (room.1 - gap).max(0)));
    let (x, y) = match (settings.spots.of(settings.mode), settings.place) {
        (Some([across, down]), _) => (part(room.0, across, OverlaySpots::WHOLE), part(room.1, down, OverlaySpots::WHOLE)),
        (None, OverlayPlace::TopLeft) => near,
        (None, OverlayPlace::TopRight) => (far.0, near.1),
        (None, OverlayPlace::BottomLeft) => (near.0, far.1),
        (None, OverlayPlace::BottomRight) => far,
        (None, OverlayPlace::Custom) => (part(room.0, settings.across, 1000), part(room.1, settings.down, 1000)),
    };
    POINT { x: game.left + x, y: game.top + y }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::OverlayRow;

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

    /// The custom mode with these items.
    fn custom(items: &[OverlayItem]) -> OverlaySettings {
        let rows = items.iter().map(|item| OverlayRow { on: true, ..OverlayRow::new(*item) }).collect();
        OverlaySettings { mode: OverlayMode::Custom, rows, ..Default::default() }
    }

    #[test]
    fn the_custom_mode_shows_what_is_ticked_in_its_order() {
        let mut settings = custom(&[OverlayItem::Time, OverlayItem::Cpu, OverlayItem::Fps, OverlayItem::Graph, OverlayItem::GpuClock]);
        settings.rows[1].name = false;
        settings.rows[2].size = 200;
        settings.rows[4].on = false;
        let rows = rows_of(&settings, &values(), AppLanguage::English);
        let words = |name: &str, first: &str| Line::Words { name: name.into(), first: first.into(), second: None };
        assert_eq!(rows.iter().map(|row| row.line.clone()).take(3).collect::<Vec<_>>(), [words("Time", "9:05"), words("", "34%"), words("FPS", "144")]);
        assert!(rows.len() == 4 && matches!(rows[3].line, Line::Graph(_)));
        assert_eq!(rows[2].height(), rows[0].height() * 2.0);
        // It keeps its size whatever the values are.
        let empty = rows_of(&settings, &Values::default(), AppLanguage::English);
        assert_eq!(room_for(settings.mode, &rows), room_for(settings.mode, &empty));
        assert_eq!(empty[1].line, words("", UNKNOWN));
        assert!(rows_of(&custom(&[]), &values(), AppLanguage::English).is_empty());
    }

    #[test]
    fn a_line_can_have_its_own_colour() {
        let mut settings = custom(&[OverlayItem::Fps, OverlayItem::Cpu]);
        settings.look.text = [255, 255, 255];
        settings.rows[1].color = Some([255, 0, 0]);
        settings.rows.iter_mut().for_each(|row| row.name = false);
        let (width, pixels) = drawn_with(&settings);
        let (above, below) = pixels.split_at(pixels.len() / width / 2 * width);
        let is_red = |p: &[u8; 4]| p[2] > 200 && p[0] < 60;
        assert!(below.iter().any(is_red) && !above.iter().any(is_red));
        assert!(above.iter().any(|p| p[..3].iter().all(|c| *c > 200)) && !below.iter().any(|p| p[..3].iter().all(|c| *c > 200)));
    }

    #[test]
    fn only_what_is_shown_is_measured() {
        assert_eq!(needs_of(&custom(&[OverlayItem::Fps, OverlayItem::Graph, OverlayItem::CpuTemperature])), Needs::default());
        assert_eq!(needs_of(&custom(&[OverlayItem::Vram])), Needs { pc: true, ..Default::default() });
        assert_eq!(needs_of(&custom(&[OverlayItem::Network, OverlayItem::GameRam])), Needs { pc: true, details: true, game_memory: true });
        let mut off = custom(&[OverlayItem::Network]);
        off.rows[0].on = false;
        assert_eq!(needs_of(&off), Needs::default());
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

    #[test]
    fn each_mode_has_its_own_spot() {
        let game = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let mut settings = OverlaySettings { place: OverlayPlace::TopRight, margin: 10, ..Default::default() };
        settings.spots.set(OverlayMode::Simple, [5_000, 10_000]);
        settings.spots.set(OverlayMode::Expanded, [0, 0]);
        let mut at = |mode| {
            settings.mode = mode;
            let p = place_of(game, &settings, (120, 80), 1.0);
            (p.x, p.y)
        };
        assert_eq!(at(OverlayMode::Simple), (900, 1000));
        assert_eq!(at(OverlayMode::Advanced), (1790, 10), "never moved");
        assert_eq!(at(OverlayMode::Expanded), (0, 0));
    }

    /// Of a panel with these lines: blue, green, red, how solid.
    fn drawn(mode: OverlayMode, look: &OverlayLook) -> (usize, Vec<[u8; 4]>) {
        drawn_with(&OverlaySettings { mode, look: look.clone(), ..Default::default() })
    }

    fn drawn_with(settings: &OverlaySettings) -> (usize, Vec<[u8; 4]>) {
        let rows = rows_of(settings, &values(), AppLanguage::English);
        let mut picture = Picture::new(room_for(settings.mode, &rows), 1.0).unwrap();
        picture.draw(&rows, &settings.look);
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
        let font = Font::new(LETTERS as i32);
        let wide = |words: &str| if words.is_empty() { 0.0 } else { picture.canvas.measure(words, &font).0 as f32 + 5.0 };
        for language in LANGUAGES {
            let mut settings = custom(&OverlayItem::ALL);
            for row in rows_of(&settings, &most, language) {
                let Line::Words { name, first, .. } = &row.line else { continue };
                assert!(wide(name) + wide(first) <= row.wide + 5.0, "{language:?}: {name} {first}");
            }
            settings.rows.iter_mut().for_each(|row| (row.size, row.name) = (200, false));
            assert!(rows_of(&settings, &most, language).iter().all(|row| row.wide > 0.0));
        }
        for (mode, language) in [OverlayMode::Simple, OverlayMode::Advanced, OverlayMode::Expanded].into_iter().flat_map(|mode| LANGUAGES.map(|language| (mode, language))) {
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
                let mut settings = custom(&[OverlayItem::Time, OverlayItem::Fps, OverlayItem::Graph, OverlayItem::Cpu, OverlayItem::GpuTemperature]);
                settings.mode = mode;
                (settings.rows[1].size, settings.rows[1].name) = (220, false);
                (settings.rows[2].color, settings.rows[3].color) = (Some([250, 179, 135]), Some([166, 227, 161]));
                let rows = rows_of(&settings, &values(), AppLanguage::English);
                let mut picture = Picture::new(room_for(mode, &rows), 1.5).unwrap();
                picture.draw(&rows, &settings.look);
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
