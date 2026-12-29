//! Moving the overlay by hand while the game is seen. A window over the game
//! that nobody sees takes the mouse, and a bar at the top has the modes. The
//! game keeps running behind it; nothing is put into it.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use rewarp::audio::{play, Chime};
use rewarp::borderless::has_screen_to_itself;
use rewarp::canvas::{Canvas, Font, Rgb};
use rewarp::config::{AppLanguage, OverlayMode, OverlaySettings, OverlaySpots};
use rewarp::game_detector::is_window_alive;
use rewarp::i18n::tr;
use rewarp::stats::panel::{place_of, room_for, rows_of, size_in_pixels, Row, Values};
use rewarp::ui_kit::theme::{color, rgb};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, IsIconic,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_SIZEALL, LWA_ALPHA,
    MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOW, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WM_CLOSE, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::core::{hold, Core};
use super::lifecycle::{catching, Claim};
use super::snip::badge::{self, Badge};
use super::snip::sheet::{self, Sheet};
use super::stats_overlay::{area_of, is_in_front, Window};

const LOOK_EVERY_MS: u32 = 100;
/// So long until the game has let go of the front.
const COMES_WITHIN: Duration = Duration::from_millis(500);
/// Of the other modes, of 255.
const FAINT: u8 = 90;

// In points.
const SNAPS: f32 = 8.0;
const GAP: f32 = 24.0;
const PAD: f32 = 8.0;
const BUTTON_H: f32 = 34.0;
const HINT_H: f32 = 24.0;
const BESIDE_WORDS: f32 = 14.0;
/// Between the modes, the switch and Done.
const BETWEEN: f32 = 12.0;

static OPEN: AtomicBool = AtomicBool::new(false);
/// The window that takes the mouse, while there is one.
static CATCHER: AtomicIsize = AtomicIsize::new(0);

/// Opens it over the game, or closes it. Stays until it is closed.
pub(super) fn key_pressed(core: &Core) {
    let Some(_claim) = Claim::take(&OPEN) else {
        let catcher = HWND(CATCHER.load(Ordering::Acquire) as *mut _);
        if !catcher.is_invalid() {
            // SAFETY: only posts; a window that is gone is harmless.
            let _ = unsafe { PostMessageW(catcher, WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        return;
    };
    let game = hold(core).active_hwnd.filter(|game| is_in_front(*game));
    let Some(game) = game else {
        play(Chime::Problem);
        return badge::show(core, Badge::NoGame);
    };
    if has_screen_to_itself() {
        play(Chime::Problem);
        return hold(core).push_event("Choose borderless in the game to see the overlay");
    }
    if let Err(e) = catching(|| run(core, game)) {
        rewarp::log::warn("overlay", &format!("cannot be moved: {e}"));
        play(Chime::Problem);
    }
}

fn run(core: &Core, game: isize) -> Result<(), String> {
    let (overlay, language) = {
        let c = hold(core);
        (c.config.overlay.clone(), c.config.app.language)
    };
    let (area, scale) = area_of(HWND(game as *mut _)).ok_or("the game has no picture")?;
    let mut mover = Mover::new(area, scale, overlay, language);
    let catcher = Catcher::open(area).map_err(|e| e.to_string())?;
    let mut windows = Windows::open().map_err(|e| e.to_string())?;
    windows.show(game, &mover, true)?;

    let began = Instant::now();
    let mut message = MSG::default();
    // SAFETY: the message outlives the calls, and the windows belong to this thread.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd == catcher.0 {
            let at = pointer(message.lParam, mover.area);
            let before = mover.look();
            match message.message {
                WM_MOUSEMOVE => {
                    mover.point(at);
                    catcher.show_cursor(&mover);
                }
                WM_LBUTTONDOWN => {
                    mover.point(at);
                    if mover.press() {
                        break;
                    }
                    if mover.held.is_some() {
                        // SAFETY: the window belongs to this thread.
                        unsafe { SetCapture(catcher.0) };
                    }
                }
                WM_LBUTTONUP if mover.held.is_some() => {
                    mover.point(at);
                    mover.held = None;
                    // SAFETY: gives up what was taken above.
                    let _ = unsafe { ReleaseCapture() };
                    keep(core, &mover);
                }
                WM_KEYDOWN if [VK_ESCAPE, VK_RETURN].iter().any(|key| message.wParam.0 == usize::from(key.0)) => break,
                WM_TIMER => match still_there(&catcher, game, began) {
                    Some(now) if now != (mover.area, mover.scale) => {
                        (mover.area, mover.scale) = now;
                        mover.fit();
                        catcher.cover(mover.area);
                        windows.show(game, &mover, true)?;
                    }
                    Some(_) => {}
                    None => break,
                },
                _ => {}
            }
            let now = mover.look();
            if now != before {
                windows.show(game, &mover, now.0 != before.0)?;
            }
        }
        // SAFETY: as above.
        unsafe { DispatchMessageW(&message) };
    }
    // Closed with the panel in the hand.
    if mover.held.is_some() {
        keep(core, &mover);
    }
    catcher.give_front_to(game);
    Ok(())
}

/// Only the spot: the rest may have been changed in the window meanwhile.
fn keep(core: &Core, mover: &Mover) {
    let mode = mover.overlay.mode;
    let Some(spot) = mover.overlay.spots.of(mode) else { return };
    let mut c = hold(core);
    if c.config.overlay.spots.of(mode) != Some(spot) {
        c.config.overlay.spots.set(mode, spot);
        c.save_settings();
    }
}

/// Where the game is now. `None` if it or this went away, or something else came
/// to the front: an unseen window must not take the mouse from that.
fn still_there(catcher: &Catcher, game: isize, began: Instant) -> Option<(RECT, f32)> {
    let hwnd = HWND(game as *mut _);
    // SAFETY: only asks; a stale handle is harmless.
    let (front, small) = unsafe { (GetForegroundWindow(), IsIconic(hwnd).as_bool()) };
    let ours = front == catcher.0 || front == hwnd || began.elapsed() < COMES_WITHIN;
    if !ours || small || !is_window_alive(game) {
        return None;
    }
    area_of(hwnd)
}

fn pointer(lparam: LPARAM, area: RECT) -> POINT {
    POINT { x: area.left + i32::from(lparam.0 as i16), y: area.top + i32::from((lparam.0 >> 16) as i16) }
}

fn holds(area: RECT, at: POINT) -> bool {
    (area.left..area.right).contains(&at.x) && (area.top..area.bottom).contains(&at.y)
}

fn touch(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Button {
    Mode(OverlayMode),
    Others,
    Done,
}

/// All that is known, without any window. Places are those among all screens.
struct Mover {
    area: RECT,
    scale: f32,
    /// Its mode is the one that is moved. The one shown over games stays.
    overlay: OverlaySettings,
    language: AppLanguage,
    /// What each mode shows, in the order of [`OverlayMode::ALL`].
    rows: Vec<Vec<Row>>,
    /// The other modes are seen faintly.
    others: bool,
    /// Where the hand has the panel, from its corner.
    held: Option<POINT>,
    at: POINT,
    bar: Bar,
}

impl Mover {
    fn new(area: RECT, scale: f32, overlay: OverlaySettings, language: AppLanguage) -> Self {
        let example = Values::example();
        let rows = OverlayMode::ALL.map(|mode| rows_of(&OverlaySettings { mode, ..overlay.clone() }, &example, language)).into();
        let bar = Bar::new(language, scale, area.right - area.left);
        Self { area, scale, overlay, language, rows, others: false, held: None, at: POINT { x: i32::MIN, y: i32::MIN }, bar }
    }

    /// The game has another size now.
    fn fit(&mut self) {
        self.bar = Bar::new(self.language, self.scale, self.area.right - self.area.left);
    }

    fn rows(&self, mode: OverlayMode) -> &[Row] {
        OverlayMode::ALL.iter().position(|m| *m == mode).map_or(&[], |n| self.rows[n].as_slice())
    }

    fn settings_of(&self, mode: OverlayMode) -> OverlaySettings {
        OverlaySettings { mode, ..self.overlay.clone() }
    }

    /// `None` if that mode shows nothing.
    fn panel(&self, mode: OverlayMode) -> Option<RECT> {
        let rows = self.rows(mode);
        if rows.is_empty() {
            return None;
        }
        let size = size_in_pixels(room_for(mode, rows), self.scale * self.overlay.look.size as f32 / 100.0);
        let at = place_of(self.area, &self.settings_of(mode), size, self.scale);
        Some(RECT { left: at.x, top: at.y, right: at.x + size.0, bottom: at.y + size.1 })
    }

    fn is_faint(&self, mode: OverlayMode) -> bool {
        self.others && mode != self.overlay.mode
    }

    /// The corner of the bar: at the top in the middle, or below the panel when
    /// that is there.
    fn bar_at(&self) -> POINT {
        let (area, gap) = (self.area, (GAP * self.scale) as i32);
        let (width, height) = self.bar.size;
        let left = (area.left + area.right - width) / 2;
        let own = RECT { left, top: area.top + gap, right: left + width, bottom: area.top + gap + height };
        let top = match self.panel(self.overlay.mode).filter(|panel| touch(*panel, own)) {
            Some(panel) => (panel.bottom + gap).min(area.bottom - height - gap),
            None => own.top,
        };
        POINT { x: left, y: top }
    }

    fn button(&self) -> Option<Button> {
        let corner = self.bar_at();
        let at = POINT { x: self.at.x.saturating_sub(corner.x), y: self.at.y.saturating_sub(corner.y) };
        self.bar.buttons.iter().find(|(_, place)| self.held.is_none() && holds(*place, at)).map(|(button, _)| *button)
    }

    fn on_panel(&self) -> bool {
        self.panel(self.overlay.mode).is_some_and(|panel| holds(panel, self.at))
    }

    /// What needs other pictures, and what only a panel in another place.
    #[allow(clippy::type_complexity)]
    fn look(&self) -> ((OverlayMode, bool, bool, Option<Button>), Option<RECT>) {
        ((self.overlay.mode, self.others, self.held.is_some(), self.button()), self.panel(self.overlay.mode))
    }

    fn point(&mut self, at: POINT) {
        self.at = at;
        let Some((grip, panel)) = self.held.zip(self.panel(self.overlay.mode)) else { return };
        let (width, height) = (panel.right - panel.left, panel.bottom - panel.top);
        let (mut left, mut top) = (at.x - grip.x, at.y - grip.y);
        if self.others {
            let others: Vec<RECT> = OverlayMode::ALL.into_iter().filter(|mode| self.is_faint(*mode)).filter_map(|mode| self.panel(mode)).collect();
            let reach = (SNAPS * self.scale) as i32;
            left = snap(left, width, others.iter().flat_map(|other| [other.left, other.right]), reach);
            top = snap(top, height, others.iter().flat_map(|other| [other.top, other.bottom]), reach);
        }
        let room = [self.area.right - self.area.left - width, self.area.bottom - self.area.top - height];
        let spot = OverlaySpots::spot([left - self.area.left, top - self.area.top].map(|n| n as f32), room.map(|n| n as f32));
        self.overlay.spots.set(self.overlay.mode, spot);
    }

    /// True if that was the end of it.
    fn press(&mut self) -> bool {
        match self.button() {
            Some(Button::Done) => return true,
            Some(Button::Others) => self.others = !self.others,
            Some(Button::Mode(mode)) => self.overlay.mode = mode,
            None if self.on_panel() => {
                self.held = self.panel(self.overlay.mode).map(|panel| POINT { x: self.at.x - panel.left, y: self.at.y - panel.top });
            }
            None => {}
        }
        false
    }
}

/// Where something `long` from `near` on goes, so that one of its two edges is
/// on the closest of these lines, if one is within `reach`.
fn snap(near: i32, long: i32, lines: impl Iterator<Item = i32>, reach: i32) -> i32 {
    let ways = lines.flat_map(|line| [line - near, line - near - long]);
    near + ways.filter(|way| way.abs() <= reach).min_by_key(|way| way.abs()).unwrap_or(0)
}

/// The bar, with places from its own corner.
struct Bar {
    size: (i32, i32),
    scale: f32,
    language: AppLanguage,
    buttons: Vec<(Button, RECT)>,
    hint: RECT,
}

impl Bar {
    /// `room`: how wide the game is. In a small one the bar is smaller too.
    fn new(language: AppLanguage, scale: f32, room: i32) -> Self {
        let bar = Self::in_scale(language, scale);
        if bar.size.0 <= room {
            return bar;
        }
        Self::in_scale(language, scale * room as f32 / bar.size.0 as f32 * 0.95)
    }

    fn in_scale(language: AppLanguage, scale: f32) -> Self {
        let px = |points: f32| (points * scale).round() as i32;
        let (font, small) = (Font::new(px(13.0)), Font::new(px(12.0)));
        let measure = |words: &str, font: &Font| Canvas::new(1, 1).map_or(0, |canvas| canvas.measure(words, font).0);
        let (mut left, mut buttons) = (px(PAD), Vec::new());
        for button in OverlayMode::ALL.map(Button::Mode).into_iter().chain([Button::Others, Button::Done]) {
            if !matches!(button, Button::Mode(_)) {
                left += px(BETWEEN);
            }
            let right = left + measure(tr(language, button.name()), &font) + px(BESIDE_WORDS) * 2;
            buttons.push((button, RECT { left, top: px(PAD), right, bottom: px(PAD + BUTTON_H) }));
            left = right;
        }
        let hint = measure(tr(language, HINT), &small) + px(PAD) * 2;
        let width = (left + px(PAD)).max(hint);
        let hint = RECT { left: 0, top: px(PAD + BUTTON_H), right: width, bottom: px(PAD + BUTTON_H + HINT_H) };
        Self { size: (width, px(PAD * 1.5 + BUTTON_H + HINT_H)), scale, language, buttons, hint }
    }

    fn paint(&self, mode: OverlayMode, others: bool, over: Option<Button>) -> Result<Canvas, String> {
        let px = |points: f32| (points * self.scale).round() as i32;
        let (font, small) = (Font::new(px(13.0)), Font::new(px(12.0)));
        let mut canvas = Canvas::new(self.size.0, self.size.1)?;
        let whole = canvas.whole();
        canvas.fill(whole, 0.0, rgb(color::SURFACE), 1.0);
        let how = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        for (button, place) in &self.buttons {
            let lit = over == Some(*button);
            let chosen = *button == Button::Mode(mode) || (*button == Button::Others && others);
            let (back, ink): (Option<Rgb>, Rgb) = match button {
                Button::Done => (Some(rgb(if lit { color::ACCENT_HOVER } else { color::ACCENT_DEFAULT })), rgb(color::ON_PRIMARY)),
                _ if chosen => (Some(rgb(if lit { color::HOVER } else { color::RAISED })), rgb(color::ACCENT_DEFAULT)),
                _ => (lit.then_some(rgb(color::HOVER)), rgb(color::TEXT)),
            };
            if let Some(back) = back {
                canvas.fill(*place, 8.0 * self.scale, back, 1.0);
            }
            canvas.write(tr(self.language, button.name()), &font, *place, how, ink);
        }
        canvas.write(tr(self.language, HINT), &small, self.hint, how, rgb(color::TEXT_MUTED));
        Ok(canvas)
    }
}

const HINT: &str = "Drag the overlay to where you want it.";

impl Button {
    fn name(self) -> &'static str {
        match self {
            Self::Mode(mode) => mode.label(),
            Self::Others => "Show other modes",
            Self::Done => "Done",
        }
    }
}

/// The window over the game that takes mouse and keyboard.
struct Catcher(HWND);

impl Catcher {
    fn open(area: RECT) -> windows::core::Result<Self> {
        let class = w!("NoxClipMover");
        // SAFETY: constant texts, and a window procedure that lives as long as
        // the program. The window belongs to this thread, like `self`.
        unsafe {
            let instance = HINSTANCE::from(GetModuleHandleW(None)?);
            // Without a cursor of its own: which one goes by what is below it.
            let description = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: class, ..Default::default() };
            // Fails if the class is there already, which is fine.
            RegisterClassW(&description);
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let hwnd = CreateWindowExW(style, class, w!("NoxClip"), WS_POPUP, area.left, area.top, width, height, None, None, instance, None)?;
            let catcher = Self(hwnd);
            sheet::leave_taskbar(hwnd);
            // Clicks go through a window that is not there at all, so it is a
            // little.
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)?;
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            CATCHER.store(hwnd.0 as isize, Ordering::Release);
            // Tests keep away from what the user is doing.
            let _ = ShowWindow(hwnd, if cfg!(test) { SW_SHOWNOACTIVATE } else { SW_SHOW });
            if !cfg!(test) {
                // A game may hold the mouse in its window.
                let _ = ClipCursor(None);
                let _ = SetForegroundWindow(hwnd);
                SetCursor(LoadCursorW(None, IDC_ARROW)?);
            }
            SetTimer(hwnd, 1, LOOK_EVERY_MS, None);
            Ok(catcher)
        }
    }

    fn cover(&self, area: RECT) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe {
            SetWindowPos(self.0, HWND_TOPMOST, area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_NOACTIVATE)
        };
    }

    fn show_cursor(&self, mover: &Mover) {
        let cursor = match mover.button() {
            Some(_) => IDC_HAND,
            None if mover.held.is_some() || mover.on_panel() => IDC_SIZEALL,
            None => IDC_ARROW,
        };
        // SAFETY: all of them are part of Windows.
        unsafe { SetCursor(LoadCursorW(None, cursor).unwrap_or_default()) };
    }

    /// Not if the user went somewhere else.
    fn give_front_to(&self, game: isize) {
        // SAFETY: a stale handle is harmless.
        unsafe {
            if GetForegroundWindow() == self.0 {
                let _ = SetForegroundWindow(HWND(game as *mut _));
            }
        }
    }
}

impl Drop for Catcher {
    fn drop(&mut self) {
        CATCHER.store(0, Ordering::Release);
        // SAFETY: made by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// What is seen. Clicks go through all of them.
struct Windows {
    panels: Vec<(OverlayMode, Window)>,
    bar: HWND,
}

impl Windows {
    fn open() -> windows::core::Result<Self> {
        let panels = OverlayMode::ALL.into_iter().map(|mode| Ok((mode, Window::open()?))).collect::<windows::core::Result<_>>()?;
        let bar = sheet::open(w!("NoxClipMoverBar"), Some(on_message))?;
        // SAFETY: the window belongs to this thread; only its style changes.
        unsafe {
            let style = GetWindowLongPtrW(bar, GWL_EXSTYLE);
            SetWindowLongPtrW(bar, GWL_EXSTYLE, style | WS_EX_TRANSPARENT.0 as isize);
        }
        Ok(Self { panels, bar })
    }

    /// `all`: more than the place of the panel is new.
    fn show(&mut self, game: isize, mover: &Mover, all: bool) -> Result<(), String> {
        let moved = mover.overlay.mode;
        // The one that is moved comes last, above the others.
        self.panels.sort_by_key(|(mode, _)| *mode == moved);
        for (mode, window) in &mut self.panels {
            if *mode != moved && !all {
                continue;
            }
            let rows = mover.rows(*mode);
            if rows.is_empty() || (*mode != moved && !mover.others) {
                window.hide();
                continue;
            }
            if all {
                window.set_opacity(if *mode == moved { u8::MAX } else { FAINT });
            }
            window.show(game, &mover.settings_of(*mode), rows, false);
        }
        if all {
            let mut picture = mover.bar.paint(moved, mover.others, mover.button())?;
            let (width, height) = mover.bar.size;
            let mut sheet = Sheet::new(width, height, 12.0 * mover.bar.scale, mover.bar.scale)?;
            sheet.take(&mut picture);
            // Out of the way while the panel is held, so it can go to the top as well.
            sheet.show(self.bar, mover.bar_at(), if mover.held.is_some() { 0.0 } else { 1.0 });
            // SAFETY: the window belongs to this thread.
            let _ = unsafe { SetWindowPos(self.bar, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        Ok(())
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        // SAFETY: made by this thread.
        let _ = unsafe { DestroyWindow(self.bar) };
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_CLOSE {
        // SAFETY: takes a number only. Ends the loop in `run`.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: passes on what we got.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::super::testing::TestCore;
    use super::*;
    use rewarp::config::OverlayPlace;

    const AREA: RECT = RECT { left: 100, top: 50, right: 2020, bottom: 1130 };

    fn mover(mode: OverlayMode) -> Mover {
        Mover::new(AREA, 1.0, OverlaySettings { mode, ..Default::default() }, AppLanguage::English)
    }

    fn inside(place: RECT, dx: i32, dy: i32) -> POINT {
        POINT { x: place.left + dx, y: place.top + dy }
    }

    fn click(mover: &mut Mover, button: Button) -> bool {
        let place = mover.bar.buttons.iter().find(|(b, _)| *b == button).unwrap().1;
        let corner = mover.bar_at();
        mover.point(POINT { x: corner.x + place.left + 3, y: corner.y + place.top + 3 });
        mover.press()
    }

    fn drag(mover: &mut Mover, to: (i32, i32)) {
        let panel = mover.panel(mover.overlay.mode).unwrap();
        mover.point(inside(panel, 5, 5));
        assert!(!mover.press() && mover.held.is_some());
        mover.point(POINT { x: to.0 + 5, y: to.1 + 5 });
        mover.held = None;
    }

    #[test]
    fn a_hand_moves_only_the_chosen_mode() {
        let mut m = mover(OverlayMode::Advanced);
        assert!(!click(&mut m, Button::Mode(OverlayMode::Simple)));
        drag(&mut m, (700, 401));
        let panel = m.panel(OverlayMode::Simple).unwrap();
        assert_eq!((panel.left, panel.top), (700, 401), "to the pixel");
        assert_eq!((m.overlay.spots.advanced, m.overlay.spots.expanded, m.overlay.spots.custom), (None, None, None));
        drag(&mut m, (-500, 9_000));
        let panel = m.panel(OverlayMode::Simple).unwrap();
        assert_eq!((panel.left, panel.bottom), (AREA.left, AREA.bottom), "not out of the game");
        assert!(click(&mut m, Button::Done));
    }

    #[test]
    fn it_snaps_to_the_other_modes_only_while_they_are_seen() {
        let mut m = mover(OverlayMode::Simple);
        m.overlay.spots.advanced = Some([5_000, 5_000]);
        let other = m.panel(OverlayMode::Advanced).unwrap();
        drag(&mut m, (other.left + 6, other.bottom - 5));
        assert_eq!(m.panel(OverlayMode::Simple).unwrap().left, other.left + 6);

        click(&mut m, Button::Others);
        assert!(m.others && m.is_faint(OverlayMode::Advanced) && !m.is_faint(OverlayMode::Simple));
        drag(&mut m, (other.left + 6, other.bottom - 5));
        let panel = m.panel(OverlayMode::Simple).unwrap();
        assert_eq!((panel.left, panel.top), (other.left, other.bottom));
        drag(&mut m, (other.left + 20, other.bottom + 20));
        assert_eq!(m.panel(OverlayMode::Simple).unwrap().left, other.left + 20, "too far away");
    }

    #[test]
    fn the_closest_edge_wins() {
        assert_eq!(snap(103, 50, [100, 155].into_iter(), 8), 105);
        assert_eq!(snap(103, 50, [90, 170].into_iter(), 8), 103);
        assert_eq!(snap(103, 50, std::iter::empty(), 8), 103);
    }

    #[test]
    fn the_bar_does_not_cover_the_panel_and_fits() {
        for language in [AppLanguage::English, AppLanguage::Deutsch, AppLanguage::Greek] {
            let small = RECT { right: AREA.left + 640, bottom: AREA.top + 480, ..AREA };
            for (area, scale) in [(AREA, 1.0), (AREA, 1.5), (small, 1.5)] {
                let m = Mover::new(area, scale, OverlaySettings::default(), language);
                assert!(m.bar.size.0 <= area.right - area.left, "{language:?} {scale}");
                assert!(m.bar.buttons.windows(2).all(|two| two[0].1.right <= two[1].1.left));
            }
        }
        let mut m = mover(OverlayMode::Advanced);
        let own = m.bar_at();
        m.overlay.spots.advanced = Some([5_000, 0]);
        assert!(m.bar_at().y >= m.panel(OverlayMode::Advanced).unwrap().bottom);
        m.overlay.spots.advanced = Some([0, 10_000]);
        assert_eq!(m.bar_at(), own);
    }

    #[test]
    fn a_custom_mode_without_rows_cannot_be_held() {
        let overlay = OverlaySettings { mode: OverlayMode::Custom, rows: Vec::new(), ..Default::default() };
        let mut m = Mover::new(AREA, 1.0, overlay, AppLanguage::English);
        m.point(POINT { x: AREA.left + 20, y: AREA.top + 20 });
        assert!(!m.press() && m.held.is_none());
    }

    /// All of it with real windows, far away from every screen.
    #[test]
    #[ignore = "opens windows"]
    fn it_moves_the_panel_over_a_window() {
        use windows::Win32::UI::WindowsAndMessaging::{WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_VISIBLE};
        let core = TestCore::new();
        core.hold().config.overlay = OverlaySettings { mode: OverlayMode::Simple, place: OverlayPlace::TopLeft, ..Default::default() };
        // SAFETY: a window of this thread, which ends with it.
        let game = unsafe {
            let style: WINDOW_EX_STYLE = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            CreateWindowExW(style, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, -9000, -9000, 1280, 720, None, None, None, None).unwrap()
        };
        let hand = std::thread::spawn(|| {
            while CATCHER.load(Ordering::Acquire) == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            let send = |message, x: isize, y: isize| {
                let catcher = HWND(CATCHER.load(Ordering::Acquire) as *mut _);
                // SAFETY: only posts.
                unsafe { PostMessageW(catcher, message, WPARAM(0), LPARAM(y << 16 | x)).unwrap() };
                std::thread::sleep(Duration::from_millis(30));
            };
            send(WM_LBUTTONDOWN, 30, 25);
            send(WM_MOUSEMOVE, 640, 400);
            send(WM_LBUTTONUP, 640, 400);
            send(WM_CLOSE, 0, 0);
        });
        run(&core.arc(), game.0 as isize).unwrap();
        hand.join().unwrap();
        let [across, down] = core.hold().config.overlay.spots.simple.expect("moved");
        assert!((4_500..5_800).contains(&across) && (5_000..6_200).contains(&down), "{across} {down}");
        assert_eq!(CATCHER.load(Ordering::Acquire), 0);
        // SAFETY: made above.
        let _ = unsafe { DestroyWindow(game) };
    }

    /// Dev aid: the bar in a picture, without a window.
    #[test]
    #[ignore = "writes a picture to NOXCLIP_MOVER"]
    fn what_the_bar_looks_like() {
        let mut all = image::RgbImage::from_pixel(1100, 420, image::Rgb([70, 90, 80]));
        for (i, language) in [AppLanguage::English, AppLanguage::Deutsch, AppLanguage::Greek].into_iter().enumerate() {
            let bar = Bar::in_scale(language, 1.5);
            let mut canvas = bar.paint(OverlayMode::Advanced, i == 1, Some(Button::Mode(OverlayMode::Custom))).unwrap();
            for (n, p) in canvas.pixels().chunks_exact(4).enumerate() {
                let (x, y) = (n as u32 % bar.size.0 as u32, n as u32 / bar.size.0 as u32);
                if x + 20 < 1100 {
                    all.put_pixel(20 + x, i as u32 * 135 + 15 + y, image::Rgb([p[2], p[1], p[0]]));
                }
            }
        }
        all.save(std::env::var("NOXCLIP_MOVER").unwrap()).unwrap();
    }
}
