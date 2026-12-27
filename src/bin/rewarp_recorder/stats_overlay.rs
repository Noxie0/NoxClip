//! The small panel over a game with its frame rate and how busy the PC is. A
//! window of our own that clicks go through; nothing is put into the game, and
//! it is not in recordings. Measures only while it is seen.

use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use rewarp::borderless;
use rewarp::canvas::{Canvas, Font, Rgb};
use rewarp::config::{AppLanguage, OverlayMode, OverlayPlace, OverlaySettings};
use rewarp::game_detector::{is_listed, resolve_pid_exe_name, shown_pid};
use rewarp::stats::link::{Board, Frames, Sensors, Wanted};
use rewarp::stats::{helper, memory_of, Fan, Memory, Meter, Reading};
use rewarp::ui_kit::theme::{color, rgb};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, DRAW_TEXT_FORMAT, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetForegroundWindow, IsIconic, PeekMessageW, RegisterClassW,
    SetWindowDisplayAffinity, SetWindowPos, ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::core::{hold, Core};
use super::lifecycle::stopped;

const LOOK_EVERY: Duration = Duration::from_millis(100);
const READ_EVERY: Duration = Duration::from_millis(500);
/// Between two tries to start the helper.
const HELPER_EVERY: Duration = Duration::from_secs(15);
/// Full screen has to last this long before a game is made borderless.
const FULL_SCREEN_FOR: Duration = Duration::from_secs(2);

/// In points.
const LINE: f32 = 20.0;
const PAD: f32 = 10.0;
const LETTERS: f32 = 13.0;
/// How wide the second of two values can be, with the room before it.
const SECOND: f32 = 48.0;
const GRAPH: f32 = 34.0;
/// The longest frame time the graph shows is at least this.
const GRAPH_MS: f32 = 33.3;
const FROM_EDGE: f32 = 14.0;
const ROUND: f32 = 8.0;
/// How dark the panel is behind the words.
const DARK: f32 = 0.62;

const TEXT: Rgb = rgb(color::TEXT);
const NAMES: Rgb = rgb(color::TEXT_MUTED);
const CURVE: Rgb = rgb(color::ACCENT_DEFAULT);

fn width_of(mode: OverlayMode) -> f32 {
    match mode {
        OverlayMode::Simple => 78.0,
        OverlayMode::Advanced => 158.0,
        OverlayMode::Expanded => 204.0,
    }
}

/// Finds the moment to make a game borderless: once for each window, and not
/// while it is still going into full screen.
#[derive(Default)]
struct Switch {
    /// In full screen since then.
    since: Option<(isize, Instant)>,
    tried: Option<isize>,
}

impl Switch {
    fn is_due(&mut self, game: isize, full_screen: bool, now: Instant) -> bool {
        if !full_screen || self.tried == Some(game) {
            self.since = None;
            return false;
        }
        let since = self.since.filter(|(window, _)| *window == game).map_or(now, |(_, at)| at);
        self.since = Some((game, since));
        now.duration_since(since) >= FULL_SCREEN_FOR
    }

    fn look(&mut self, core: &Core, game: isize) {
        if !self.is_due(game, borderless::has_screen_to_itself(), Instant::now()) || borderless::is_busy_with_keys() {
            return;
        }
        self.tried = Some(game);
        match borderless::make_borderless(game) {
            Ok(()) => rewarp::log::info("overlay", "made the game borderless"),
            Err(why) => {
                rewarp::log::warn("overlay", &format!("not borderless: {why}"));
                hold(core).push_event("Choose borderless in the game to see the overlay");
            }
        }
    }
}

/// The program of the window looked at last. Asking Windows ten times a second
/// would be a waste.
#[derive(Default)]
struct Program(Option<(isize, Option<String>)>);

impl Program {
    fn is_excluded(&mut self, game: isize, name: Option<&str>, excluded: &[String]) -> bool {
        if excluded.is_empty() {
            return false;
        }
        if self.0.as_ref().is_none_or(|(window, _)| *window != game) {
            self.0 = Some((game, shown_pid(game).and_then(resolve_pid_exe_name)));
        }
        is_listed(excluded, self.0.as_ref().and_then(|(_, exe)| exe.as_deref()), name)
    }
}

pub(super) fn run(core: &Core, stop: &AtomicBool) {
    rewarp::win_ffi::lower_thread_priority();
    let mut shown: Option<Shown> = None;
    let mut switch = Switch::default();
    let mut program = Program::default();
    while !stopped(stop) {
        let (settings, language, game, name) = {
            let c = hold(core);
            (c.config.overlay.clone(), c.config.app.language, c.active_hwnd, c.active_game.clone())
        };
        let game = game.filter(|game| settings.on && is_in_front(*game));
        let game = game.filter(|game| !program.is_excluded(*game, name.as_deref(), &settings.excluded));
        if let Some(game) = game.filter(|_| settings.borderless) {
            switch.look(core, game);
        }
        match (game, &mut shown) {
            (Some(game), Some(panel)) => panel.look(game, &settings, language),
            (Some(_), None) => match Shown::open() {
                Ok(panel) => shown = Some(panel),
                Err(e) => {
                    rewarp::log::warn("overlay", &format!("no window: {e}"));
                    thread::sleep(HELPER_EVERY.min(Duration::from_secs(3)));
                }
            },
            // Out of the game for a moment, or switched off. Loading all of it
            // again takes a second, so what measures stays a while.
            (None, Some(panel)) => {
                if !settings.on || panel.is_long_hidden() {
                    shown = None;
                }
            }
            (None, None) => {}
        }
        thread::sleep(LOOK_EVERY);
    }
}

fn is_in_front(hwnd: isize) -> bool {
    let game = HWND(hwnd as *mut _);
    // SAFETY: only asks; a stale handle is harmless.
    unsafe { GetForegroundWindow() == game && !IsIconic(game).as_bool() }
}

/// The window and all that measures for it.
struct Shown {
    window: Window,
    /// Measures for this mode. The simple one needs nothing of it.
    meter: Option<Meter>,
    mode: Option<OverlayMode>,
    board: Option<Board>,
    /// The helper goes on as long as this is there.
    _wanted: Option<Wanted>,
    asked_helper: Option<Instant>,
    read_at: Option<Instant>,
    lines: Vec<Line>,
    hidden_since: Option<Instant>,
}

impl Shown {
    fn open() -> windows::core::Result<Self> {
        Ok(Self {
            window: Window::open()?,
            meter: None,
            mode: None,
            board: None,
            _wanted: Wanted::new(),
            asked_helper: None,
            read_at: None,
            lines: Vec::new(),
            hidden_since: None,
        })
    }

    fn look(&mut self, game: isize, settings: &OverlaySettings, language: AppLanguage) {
        self.hidden_since = None;
        if self.mode != Some(settings.mode) {
            (self.mode, self.read_at) = (Some(settings.mode), None);
            self.meter = (settings.mode != OverlayMode::Simple).then(|| Meter::new(settings.mode == OverlayMode::Expanded));
        }
        let due = self.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY);
        if due {
            self.read_at = Some(Instant::now());
            let pid = shown_pid(game);
            let sensors = self.sensors().unwrap_or_default();
            let values = Values {
                pc: self.meter.as_mut().map(Meter::read).unwrap_or_default(),
                frames: pid.and_then(|pid| sensors.frames_of(pid)).cloned(),
                cpu_temperature: sensors.cpu_temperature,
                cpu_watts: sensors.cpu_watts,
                game_memory: pid.filter(|_| settings.mode == OverlayMode::Expanded).and_then(memory_of),
                size: area_of(HWND(game as *mut _)).map(|(area, _)| (area.right - area.left, area.bottom - area.top)),
                time: time_now(),
            };
            self.lines = lines_of(settings.mode, &values, language);
        }
        self.window.show(game, settings, &self.lines, due);
    }

    fn sensors(&mut self) -> Option<Sensors> {
        if self.board.is_none() {
            self.board = Board::open();
        }
        if let Some(sensors) = self.board.as_ref().and_then(Board::read) {
            return Some(sensors);
        }
        self.board = None;
        if self.asked_helper.is_none_or(|at| at.elapsed() >= HELPER_EVERY) {
            self.asked_helper = Some(Instant::now());
            if helper::stand() == helper::Stand::Ready && !helper::start() {
                rewarp::log::warn("overlay", "the helper for the frame rate does not start");
            }
        }
        None
    }

    fn is_long_hidden(&mut self) -> bool {
        if self.hidden_since.is_none() {
            self.window.hide();
        }
        self.hidden_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20)
    }
}

/// Everything there is to show, whatever the mode.
#[derive(Debug, Clone, Default)]
struct Values {
    pc: Reading,
    frames: Option<Frames>,
    cpu_temperature: Option<f32>,
    cpu_watts: Option<f32>,
    game_memory: Option<u64>,
    /// Of the picture of the game, in pixels.
    size: Option<(i32, i32)>,
    /// Hours and minutes.
    time: (u16, u16),
}

fn time_now() -> (u16, u16) {
    // SAFETY: takes nothing.
    let now = unsafe { GetLocalTime() };
    (now.wHour, now.wMinute)
}

#[derive(Debug, Clone, PartialEq)]
enum Line {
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

fn lines_of(mode: OverlayMode, now: &Values, language: AppLanguage) -> Vec<Line> {
    let one = |name: &str, value: String| {
        Line::Words { name: rewarp::i18n::tr_dyn(language, name).to_owned(), first: value, second: None }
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

/// Light words on a dark see-through panel, ready for Windows: every colour
/// already multiplied by how solid the pixel is.
struct Picture {
    canvas: Canvas,
    font: Font,
    scale: f32,
    /// In points.
    size: (f32, f32),
}

/// How large the panel is for these lines, in points.
fn room_for(mode: OverlayMode, lines: &[Line]) -> (f32, f32) {
    (width_of(mode), lines.iter().map(Line::height).sum::<f32>() + PAD * 1.4)
}

impl Picture {
    fn new(size: (f32, f32), scale: f32) -> Result<Self, String> {
        let px = |points: f32| (points * scale).round() as i32;
        Ok(Self { canvas: Canvas::new(px(size.0), px(size.1))?, font: Font::new(px(LETTERS)), scale, size })
    }

    fn size(&self) -> (i32, i32) {
        let whole = self.canvas.whole();
        (whole.right, whole.bottom)
    }

    fn draw(&mut self, lines: &[Line]) {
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
        self.make_see_through();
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
    /// The canvas is black, so what is on a pixel is also how much ink it has.
    fn make_see_through(&mut self) {
        let (width, height) = self.size();
        let (half, round) = ((width as f32 / 2.0, height as f32 / 2.0), ROUND * self.scale);
        for (i, pixel) in self.canvas.pixels().chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i as i32 % width) as f32 + 0.5, (i as i32 / width) as f32 + 0.5);
            let dx = ((x - half.0).abs() - half.0 + round).max(0.0);
            let dy = ((y - half.1).abs() - half.1 + round).max(0.0);
            let inside = (round + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            let ink = f32::from(pixel[0].max(pixel[1]).max(pixel[2])) / 255.0;
            let solid = ink + (1.0 - ink) * DARK * inside;
            pixel[3] = (solid * 255.0).ceil() as u8;
        }
    }
}

/// The corner of `game` the panel goes to.
fn corner_of(game: RECT, place: OverlayPlace, size: (i32, i32), gap: i32) -> POINT {
    let (left, top) = (game.left + gap, game.top + gap);
    let (right, bottom) = (game.right - gap - size.0, game.bottom - gap - size.1);
    match place {
        OverlayPlace::TopLeft => POINT { x: left, y: top },
        OverlayPlace::TopRight => POINT { x: right, y: top },
        OverlayPlace::BottomLeft => POINT { x: left, y: bottom },
        OverlayPlace::BottomRight => POINT { x: right, y: bottom },
    }
}

struct Window {
    hwnd: HWND,
    picture: Option<Picture>,
    at: Option<POINT>,
}

impl Window {
    fn open() -> windows::core::Result<Self> {
        // SAFETY: constant texts, and a window procedure that lives as long as
        // the program. The window belongs to this thread, like `self`.
        unsafe {
            let instance = HINSTANCE::from(GetModuleHandleW(None)?);
            let class = w!("NoxClipStats");
            let description = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: class, ..Default::default() };
            // Fails if the class is there already, which is fine.
            RegisterClassW(&description);
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let hwnd = CreateWindowExW(style, class, w!("NoxClip"), WS_POPUP, 0, 0, 1, 1, None, None, instance, None)?;
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            Ok(Self { hwnd, picture: None, at: None })
        }
    }

    /// `changed`: there are new values.
    fn show(&mut self, game: isize, settings: &OverlaySettings, lines: &[Line], changed: bool) {
        self.answer_messages();
        let game = HWND(game as *mut _);
        let Some((area, scale)) = area_of(game) else { return };
        let room = room_for(settings.mode, lines);
        let fits = self.picture.as_ref().is_some_and(|p| p.scale == scale && p.size == room);
        if !fits {
            self.picture = Picture::new(room, scale).ok();
        }
        let Some(picture) = &mut self.picture else { return };
        let at = corner_of(area, settings.place, picture.size(), (FROM_EDGE * scale).round() as i32);
        let first = self.at.is_none();
        if fits && !changed && self.at == Some(at) {
            return;
        }
        if changed || !fits {
            picture.draw(lines);
        }
        self.at = Some(at);
        let (cx, cy) = picture.size();
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        // SAFETY: the picture and all numbers outlive the calls.
        unsafe {
            let (size, from) = (SIZE { cx, cy }, POINT::default());
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), picture.canvas.dc(), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            if first {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            // Some games put themselves on top as well.
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    fn hide(&mut self) {
        self.answer_messages();
        self.at = None;
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    /// Or Windows takes the window for one that hangs.
    fn answer_messages(&self) {
        let mut message = MSG::default();
        // SAFETY: the message outlives the calls.
        unsafe {
            while PeekMessageW(&mut message, self.hwnd, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made by this thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Where the picture of a game is among all screens, and how large its screen
/// draws things.
fn area_of(game: HWND) -> Option<(RECT, f32)> {
    let (mut size, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: the out parameters outlive the calls; a stale handle fails.
    let dpi = unsafe {
        GetClientRect(game, &mut size).ok()?;
        ClientToScreen(game, &mut corner).ok().ok()?;
        GetDpiForWindow(game)
    };
    let area = RECT { left: corner.x, top: corner.y, right: corner.x + size.right, bottom: corner.y + size.bottom };
    (size.right > 0 && size.bottom > 0).then_some((area, dpi.max(96) as f32 / 96.0))
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: passes on what we got.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rewarp::stats::{Card, Details};

    const GB: u64 = 1 << 30;
    const LANGUAGES: [AppLanguage; 3] = [AppLanguage::English, AppLanguage::Deutsch, AppLanguage::Greek];

    fn values() -> Values {
        let memory = |used, total| Some(Memory { used, total });
        let graph = (0..100).map(|n| if n == 70 { 31.0 } else { 6.9 + (n % 7) as f32 / 4.0 }).collect();
        Values {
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

    fn words(mode: OverlayMode, values: &Values) -> Vec<String> {
        let words = |line: &Line| match line {
            Line::Words { name, first, second } => format!("{name} {first} {}", second.clone().unwrap_or_default()).trim().to_owned(),
            Line::Graph(_) => "(graph)".to_owned(),
        };
        lines_of(mode, values, AppLanguage::English).iter().map(words).collect()
    }

    #[test]
    fn a_game_is_made_borderless_once() {
        let (mut switch, start) = (Switch::default(), Instant::now());
        let after = |ms| start + Duration::from_millis(ms);
        assert!(!switch.is_due(1, true, after(0)), "just began");
        assert!(!switch.is_due(1, false, after(1_500)), "left by itself");
        assert!(!switch.is_due(1, true, after(3_000)), "counts from the start again");
        assert!(!switch.is_due(2, true, after(5_500)), "another window");
        assert!(switch.is_due(2, true, after(7_500)));
        switch.tried = Some(2);
        assert!(!switch.is_due(2, true, after(20_000)), "the player wants it so");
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
    fn it_goes_to_every_corner_of_the_game() {
        let game = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let at = |place| {
            let p = corner_of(game, place, (150, 100), 10);
            (p.x, p.y)
        };
        assert_eq!(at(OverlayPlace::TopLeft), (-1910, 10));
        assert_eq!(at(OverlayPlace::TopRight), (-160, 10));
        assert_eq!(at(OverlayPlace::BottomLeft), (-1910, 970));
        assert_eq!(at(OverlayPlace::BottomRight), (-160, 970));
    }

    #[test]
    fn the_panel_is_see_through_and_its_words_are_not() {
        for mode in OverlayMode::ALL {
            let lines = lines_of(mode, &values(), AppLanguage::English);
            let mut picture = Picture::new(room_for(mode, &lines), 1.0).unwrap();
            picture.draw(&lines);
            let (width, _) = picture.size();
            let pixels = picture.canvas.pixels();
            assert_eq!(pixels[3], 0, "the corner is cut off");
            let panel = pixels[(3 * width as usize + width as usize / 2) * 4 + 3];
            assert_eq!(panel, (DARK * 255.0).ceil() as u8);
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 230), "words");
            // Colours are never stronger than their opacity.
            assert!(pixels.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])));
        }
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
                picture.draw(&lines);
                let (width, height) = picture.size();
                let mut bgra = picture.canvas.pixels().to_vec();
                for pixel in bgra.chunks_exact_mut(4) {
                    let through = 255 - u32::from(pixel[3]);
                    for c in &mut pixel[..3] {
                        *c = (u32::from(*c) + behind * through / 255).min(255) as u8;
                    }
                    pixel[3] = 255;
                }
                let frame = rewarp::screenshot::RawFrame { width: width as u32, height: height as u32, bgra };
                let to = std::path::Path::new(&std::env::var("REWARP_DUMP_DIR").unwrap()).join(format!("overlay-{mode:?}-{name}.png"));
                rewarp::screenshot::save_png(&to, frame).unwrap();
            }
        }
    }

    /// All of it for real, over a window far away from every screen.
    #[test]
    #[ignore = "needs a graphics card, and the helper for the last part"]
    fn it_follows_a_window() {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible, WS_VISIBLE};
        // SAFETY: windows of this thread, which end with it.
        unsafe {
            let make = |x| CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, x, -9000, 1280, 720, None, None, None, None).unwrap();
            let game = make(-9000);
            let mut settings = OverlaySettings { on: true, ..Default::default() };
            let mut shown = Shown::open().unwrap();
            for mode in OverlayMode::ALL {
                for place in OverlayPlace::ALL {
                    (settings.mode, settings.place) = (mode, place);
                    shown.look(game.0 as isize, &settings, AppLanguage::English);
                    let mut at = RECT::default();
                    GetWindowRect(shown.window.hwnd, &mut at).unwrap();
                    assert!(IsWindowVisible(shown.window.hwnd).as_bool());
                    let (area, scale) = area_of(game).unwrap();
                    let size = shown.window.picture.as_ref().unwrap().size();
                    let corner = corner_of(area, place, size, (FROM_EDGE * scale).round() as i32);
                    assert_eq!((at.left, at.top, at.right - at.left, at.bottom - at.top), (corner.x, corner.y, size.0, size.1), "{mode:?} {place:?}");
                }
            }
            let mut slowest = Duration::ZERO;
            for _ in 0..30 {
                thread::sleep(LOOK_EVERY);
                let began = Instant::now();
                shown.look(game.0 as isize, &settings, AppLanguage::English);
                slowest = slowest.max(began.elapsed());
            }
            println!("slowest look {slowest:?}\n{:#?}", shown.lines.iter().filter(|l| matches!(l, Line::Words { .. })).collect::<Vec<_>>());
            shown.window.hide();
            assert!(!IsWindowVisible(shown.window.hwnd).as_bool());
            let _ = DestroyWindow(game);
        }
    }
}
