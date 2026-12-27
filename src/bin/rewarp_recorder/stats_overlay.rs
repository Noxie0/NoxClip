//! The small panel over a game with its frame rate and how busy the PC is. A
//! window of our own that clicks go through; nothing is put into the game, and
//! it is not in recordings. Measures only while it is seen.

use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use rewarp::borderless;
use rewarp::config::{AppLanguage, OverlayLook, OverlayMode, OverlaySettings};
use rewarp::game_detector::{is_listed, resolve_pid_exe_name, shown_pid};
use rewarp::stats::link::{Board, Sensors, Wanted};
use rewarp::stats::panel::{lines_of, place_of, room_for, time_now, Line, Picture, Values};
use rewarp::stats::{helper, memory_of, Meter};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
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

struct Window {
    hwnd: HWND,
    picture: Option<Picture>,
    look: OverlayLook,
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
            Ok(Self { hwnd, picture: None, look: OverlayLook::default(), at: None })
        }
    }

    /// `changed`: there are new values.
    fn show(&mut self, game: isize, settings: &OverlaySettings, lines: &[Line], changed: bool) {
        self.answer_messages();
        let game = HWND(game as *mut _);
        let Some((area, scale)) = area_of(game) else { return };
        let room = room_for(settings.mode, lines);
        let large = scale * settings.look.size as f32 / 100.0;
        let changed = changed || self.look != settings.look;
        let fits = self.picture.as_ref().is_some_and(|p| p.fits(room, large));
        if !fits {
            self.picture = Picture::new(room, large).ok();
        }
        let Some(picture) = &mut self.picture else { return };
        let at = place_of(area, settings, picture.size(), scale);
        let first = self.at.is_none();
        if fits && !changed && self.at == Some(at) {
            return;
        }
        if changed || !fits {
            picture.draw(lines, &settings.look);
            self.look.clone_from(&settings.look);
        }
        self.at = Some(at);
        let (cx, cy) = picture.size();
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        // SAFETY: the picture and all numbers outlive the calls.
        unsafe {
            let (size, from) = (SIZE { cx, cy }, POINT::default());
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), picture.dc(), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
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
                for place in rewarp::config::OverlayPlace::ALL {
                    (settings.mode, settings.place) = (mode, place);
                    shown.look(game.0 as isize, &settings, AppLanguage::English);
                    let mut at = RECT::default();
                    GetWindowRect(shown.window.hwnd, &mut at).unwrap();
                    assert!(IsWindowVisible(shown.window.hwnd).as_bool());
                    let (area, scale) = area_of(game).unwrap();
                    let size = shown.window.picture.as_ref().unwrap().size();
                    let corner = place_of(area, &settings, size, scale);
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
