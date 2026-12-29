//! A game started while the capture is disabled: a small card in the corner of
//! its screen says so once, and can turn the capture on. It goes by itself and
//! never takes the keyboard.

use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use rewarp::canvas::{Canvas, Font, Rgb};
use rewarp::game_detector::DetectedGame;
use rewarp::log;
use rewarp::audio::{play, Chime};
use rewarp::ui_kit::icons;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowRect, PostQuitMessage, SetTimer, MA_NOACTIVATE, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_TIMER,
};

use super::core::{hold, Core, DaemonCore};
use super::lifecycle::{catching, Claim};
use super::sheet::{self, Motion, Sheet};
use super::snip::{forget_quit, has_screen_to_itself, scale_at};

/// The game opens its window and begins to load meanwhile.
const WAITS: Duration = Duration::from_secs(3);
const STAYS: Duration = Duration::from_secs(8);
/// After a click, or while the pointer is on it.
const STAYS_AFTER: Duration = Duration::from_secs(2);
const TICK_MS: u32 = 100;

const BACK: Rgb = [30, 30, 33];
const HOVER: Rgb = [60, 60, 66];
const TEXT: Rgb = [236, 236, 239];
const MUTED: Rgb = [160, 160, 168];
const LIME: Rgb = [182, 240, 60];
const LIME_LIT: Rgb = [199, 250, 94];
const ON_LIME: Rgb = [12, 12, 13];

/// In points: left, top, right, bottom.
const SIZE: (f32, f32) = (324.0, 62.0);
const SIGN: [f32; 4] = [14.0, 0.0, 38.0, 62.0];
const TITLE: [f32; 4] = [50.0, 11.0, 192.0, 32.0];
const NAME: [f32; 4] = [50.0, 31.0, 192.0, 50.0];
const TURN_ON: [f32; 4] = [198.0, 15.0, 276.0, 47.0];
const CLOSE: [f32; 4] = [284.0, 15.0, 316.0, 47.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    TurnOn,
    Close,
}

/// Says it a moment after the start, if it still is so then.
pub(super) fn game_started(core: &Core, game: &DetectedGame) {
    // One is enough, whatever else starts meanwhile.
    static RUNS: AtomicBool = AtomicBool::new(false);
    if !is_wanted(&hold(core), &game.display_name) {
        return;
    }
    let Some(claim) = Claim::take(&RUNS) else { return };
    let (core, game) = (core.clone(), game.clone());
    let spawned = thread::Builder::new().name("reminder".into()).spawn(move || {
        let _claim = claim;
        thread::sleep(WAITS);
        // A window on top would throw a game out of exclusive full screen.
        if !is_wanted(&hold(&core), &game.display_name) || has_screen_to_itself() {
            return;
        }
        if let Err(e) = catching(|| show(core, game)) {
            log::warn("reminder", &e);
        }
    });
    if let Err(e) = spawned {
        log::warn("reminder", &e.to_string());
    }
}

/// Nothing is made of this game, and the user wants to know.
fn is_wanted(core: &DaemonCore, game: &str) -> bool {
    let replay = &core.config.replay;
    replay.remind && !replay.on && !core.recording_wanted() && core.active_game.as_deref() == Some(game)
}

struct Reminder {
    core: Core,
    game: String,
    canvas: Canvas,
    sheet: Sheet,
    font: Font,
    thin: Font,
    signs: Font,
    small_signs: Font,
    scale: f32,
    hwnd: HWND,
    corner: POINT,
    motion: Motion,
    ends: Instant,
    under: Option<Part>,
    /// By a click here.
    turned_on: bool,
}

impl Reminder {
    fn new(core: Core, game: String, scale: f32) -> Result<Self, String> {
        let px = |points: f32| (points * scale).round() as i32;
        let (width, height) = (px(SIZE.0), px(SIZE.1));
        Ok(Self {
            core,
            game,
            canvas: Canvas::new(width, height)?,
            sheet: Sheet::new(width, height, 12.0 * scale, scale)?,
            font: Font::new(px(14.0)),
            thin: Font::thin(px(12.5)),
            signs: Font::icons(px(22.0)),
            small_signs: Font::bold_icons(px(14.0)),
            scale,
            hwnd: HWND::default(),
            corner: POINT::default(),
            motion: Motion::new(),
            ends: Instant::now() + STAYS,
            under: None,
            turned_on: false,
        })
    }

    fn area(&self, points: [f32; 4]) -> RECT {
        let [left, top, right, bottom] = points.map(|p| (p * self.scale).round() as i32);
        RECT { left, top, right, bottom }
    }

    fn at(&self, p: POINT) -> Option<Part> {
        let on = |points| {
            let a = self.area(points);
            (a.left..a.right).contains(&p.x) && (a.top..a.bottom).contains(&p.y)
        };
        if on(CLOSE) {
            Some(Part::Close)
        } else {
            (!self.turned_on && on(TURN_ON)).then_some(Part::TurnOn)
        }
    }

    fn compose(&mut self) {
        let (left, middle) = (DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let [sign, title, name, turn_on, close] = [SIGN, TITLE, NAME, TURN_ON, CLOSE].map(|points| self.area(points));
        let whole = self.canvas.whole();
        self.canvas.fill(whole, 0.0, BACK, 1.0);
        let (icon, ink, words) = if self.turned_on { (icons::VIDEO, LIME, "Capture is on") } else { (icons::VIDEO_OFF, MUTED, "Capture is disabled") };
        self.canvas.write(icon, &self.signs, sign, middle, ink);
        self.canvas.write(words, &self.font, title, left, TEXT);
        self.canvas.write(&self.game, &self.thin, name, left, MUTED);
        if !self.turned_on {
            let back = if self.under == Some(Part::TurnOn) { LIME_LIT } else { LIME };
            self.canvas.fill(turn_on, 9.0 * self.scale, back, 1.0);
            self.canvas.write("Turn on", &self.font, turn_on, middle, ON_LIME);
        }
        let lit = self.under == Some(Part::Close);
        if lit {
            self.canvas.fill(close, 8.0 * self.scale, HOVER, 1.0);
        }
        self.canvas.write(icons::CLOSE, &self.small_signs, close, middle, if lit { TEXT } else { MUTED });
    }

    fn redraw(&mut self) {
        self.compose();
        self.sheet.take(&mut self.canvas);
        self.show();
    }

    fn show(&self) {
        let (there, _) = self.motion.now();
        let aside = ((1.0 - there) * 36.0 * self.scale) as i32;
        self.sheet.show(self.hwnd, POINT { x: self.corner.x + aside, y: self.corner.y }, there);
    }

    /// Before each picture of the screen. False when nothing moves.
    fn step(&mut self) -> bool {
        if self.motion.is_gone() {
            // SAFETY: takes a number only.
            unsafe { PostQuitMessage(0) };
            return false;
        }
        let moves = self.motion.now().1;
        if moves {
            self.show();
        }
        moves
    }

    fn tick(&mut self) {
        let mut p = POINT::default();
        // SAFETY: the out parameter outlives the call.
        let _ = unsafe { GetCursorPos(&mut p) };
        self.look(POINT { x: p.x - self.corner.x, y: p.y - self.corner.y });
    }

    /// The pointer is there, from its own corner. Goes when its time is over, or when the capture
    /// was turned on elsewhere or the game was closed.
    fn look(&mut self, pointer: POINT) {
        let size = self.canvas.whole();
        let over = (0..size.right).contains(&pointer.x) && (0..size.bottom).contains(&pointer.y);
        if over {
            self.ends = self.ends.max(Instant::now() + STAYS_AFTER);
        }
        let settled = !self.turned_on && !is_wanted(&hold(&self.core), &self.game);
        if settled || Instant::now() >= self.ends {
            self.motion.leave();
        }
        let under = self.at(pointer);
        if under != self.under {
            self.under = under;
            self.redraw();
        }
    }

    fn click(&mut self, at: POINT) {
        match self.at(at) {
            _ if self.motion.is_leaving() => {}
            Some(Part::TurnOn) => {
                hold(&self.core).set_replay(true);
                play(Chime::Clip);
                self.turned_on = true;
                self.ends = Instant::now() + STAYS_AFTER;
                self.redraw();
            }
            Some(Part::Close) => self.motion.leave(),
            None => {}
        }
    }
}

thread_local! {
    static OPEN: RefCell<Option<Reminder>> = const { RefCell::new(None) };
}

/// Taken out meanwhile: what it does may send us messages.
fn with_reminder<T>(job: impl FnOnce(&mut Reminder) -> T) -> Option<T> {
    let mut reminder = OPEN.take()?;
    let result = job(&mut reminder);
    OPEN.set(Some(reminder));
    Some(result)
}

/// Until it is done, on the screen of the game.
fn show(core: Core, game: DetectedGame) -> Result<(), String> {
    let mut place = RECT::default();
    // SAFETY: the out parameter outlives the call. Without the window it is the main screen.
    let _ = unsafe { GetWindowRect(HWND(game.hwnd as *mut _), &mut place) };
    let (scale, room) = scale_at(POINT { x: (place.left + place.right) / 2, y: (place.top + place.bottom) / 2 });
    show_in(room, Reminder::new(core, game.display_name, scale)?)
}

fn show_in(room: RECT, mut reminder: Reminder) -> Result<(), String> {
    forget_quit();
    // Nothing is captured now, so it need not be kept out of recordings.
    let hwnd = sheet::open_plain(w!("RewarpReminder"), Some(on_message)).map_err(|e| e.to_string())?;
    let (gap, size) = ((16.0 * reminder.scale) as i32, reminder.canvas.whole());
    reminder.hwnd = hwnd;
    reminder.corner = POINT { x: room.right - size.right - gap, y: room.bottom - size.bottom - gap };
    reminder.motion = Motion::new();
    reminder.redraw();
    OPEN.set(Some(reminder));
    // SAFETY: the window belongs to this thread.
    unsafe { SetTimer(hwnd, 1, TICK_MS, None) };
    sheet::run(|| with_reminder(Reminder::step).unwrap_or(false));
    OPEN.set(None);
    // SAFETY: as above.
    let _ = unsafe { DestroyWindow(hwnd) };
    Ok(())
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            with_reminder(Reminder::tick);
        }
        WM_LBUTTONUP => {
            with_reminder(|reminder| {
                // The shadow around it belongs to the window as well.
                let [x, y] = [lparam.0 as i16, (lparam.0 >> 16) as i16].map(|n| i32::from(n) - reminder.sheet.margin);
                reminder.click(POINT { x, y });
            });
        }
        // SAFETY: passes on what we got.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{game, TestCore};
    use super::*;

    fn off(core: &TestCore) {
        let mut c = core.hold();
        c.config.replay.switch(false);
        c.track_game(&game(1, "Quake"));
    }

    fn middle(reminder: &Reminder, points: [f32; 4]) -> POINT {
        let a = reminder.area(points);
        POINT { x: (a.left + a.right) / 2, y: (a.top + a.bottom) / 2 }
    }

    #[test]
    fn only_while_nothing_is_made_of_the_game() {
        let core = TestCore::new();
        off(&core);
        assert!(is_wanted(&core.hold(), "Quake"));
        assert!(!is_wanted(&core.hold(), "Doom"), "that one is gone");
        core.hold().config.replay.remind = false;
        assert!(!is_wanted(&core.hold(), "Quake"));
        core.hold().config.replay = rewarp::config::ReplaySettings::default();
        assert!(!is_wanted(&core.hold(), "Quake"), "the capture is on");
    }

    #[test]
    fn the_button_turns_the_capture_on() {
        let core = TestCore::new();
        off(&core);
        let mut r = Reminder::new(core.arc(), "Quake".into(), 1.25).unwrap();
        let (button, close) = (middle(&r, TURN_ON), middle(&r, CLOSE));
        assert_eq!((r.at(button), r.at(close), r.at(POINT { x: 4, y: 4 })), (Some(Part::TurnOn), Some(Part::Close), None));
        r.click(POINT { x: 4, y: 4 });
        assert!(!core.hold().config.replay.on);
        r.click(button);
        assert!(core.hold().config.replay.on && r.turned_on && !r.motion.is_leaving());
        // It says so for a moment; there is nothing left to press but the x.
        r.look(button);
        assert!(!r.motion.is_leaving() && r.at(button).is_none());
        r.ends = Instant::now();
        r.look(POINT { x: -50, y: 0 });
        assert!(r.motion.is_leaving());
    }

    #[test]
    fn it_goes_when_there_is_nothing_to_say_any_more() {
        let core = TestCore::new();
        for settle in [
            (|c: &mut DaemonCore| c.config.replay.switch(true)) as fn(&mut DaemonCore),
            |c| c.forget_game(),
            |c| c.config.replay.remind = false,
        ] {
            off(&core);
            core.hold().config.replay.remind = true;
            let mut r = Reminder::new(core.arc(), "Quake".into(), 1.0).unwrap();
            r.look(POINT { x: -50, y: 0 });
            assert!(!r.motion.is_leaving());
            settle(&mut core.hold());
            r.look(POINT { x: -50, y: 0 });
            assert!(r.motion.is_leaving());
        }
    }

    #[test]
    fn the_words_fit() {
        let core = TestCore::new();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let r = Reminder::new(core.arc(), String::new(), scale).unwrap();
            let wide = |words: &str| r.canvas.measure(words, &r.font).0;
            let title = r.area(TITLE);
            assert!(wide("Capture is disabled") <= title.right - title.left, "{scale}");
            let button = r.area(TURN_ON);
            assert!(wide("Turn on") + (16.0 * scale) as i32 <= button.right - button.left, "{scale}");
        }
    }

    /// Far away from every screen.
    #[test]
    fn the_window_opens_and_goes_with_the_game() {
        let core = TestCore::new();
        off(&core);
        let shared = core.arc();
        let shown = thread::spawn(move || {
            let reminder = Reminder::new(shared, "Quake".into(), 1.0).unwrap();
            show_in(RECT { left: -9000, top: -9000, right: -8000, bottom: -8000 }, reminder)
        });
        thread::sleep(Duration::from_millis(400));
        assert!(!shown.is_finished());
        core.hold().forget_game();
        shown.join().unwrap().unwrap();
    }

    /// Dev aid: how it looks, in `REWARP_DUMP_DIR`.
    #[test]
    #[ignore = "needs REWARP_DUMP_DIR"]
    fn reminder_looks() {
        let core = TestCore::new();
        for (name, scale, under, turned_on) in [("off", 1.0, None, false), ("off_15", 1.5, Some(Part::Close), false), ("on_15", 1.5, None, true)] {
            let mut r = Reminder::new(core.arc(), "VALORANT".into(), scale).unwrap();
            (r.under, r.turned_on) = (under, turned_on);
            r.compose();
            r.sheet.take(&mut r.canvas);
            let to = std::path::Path::new(&std::env::var("REWARP_DUMP_DIR").unwrap()).join(format!("reminder_{name}.png"));
            rewarp::screenshot::save_png(&to, super::super::snip::tests::on_grey(r.sheet.pixels())).unwrap();
        }
    }
}
