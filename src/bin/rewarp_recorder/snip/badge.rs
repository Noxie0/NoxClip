//! A short word at the top of the screen about what a hotkey just did. Clicks go
//! through it, it takes no focus and is not in recordings.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use rewarp::borderless::has_screen_to_itself;
use rewarp::canvas::{Canvas, Font, Rgb};
use rewarp::config::AppLanguage;
use rewarp::i18n::tr;
use rewarp::ui_kit::icons;
use rewarp::ui_kit::theme::{color, rgb};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, PeekMessageW, SetWindowLongPtrW,
    SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_TRANSPARENT,
};

use super::scale_at;
use super::sheet::{self, Motion, Sheet};
use crate::core::{hold, Core};
use crate::lifecycle::catching;

/// In points.
const HEIGHT: f32 = 40.0;
const PAD: f32 = 16.0;
const ICON: f32 = 20.0;
const BESIDE: f32 = 10.0;
const FROM_TOP: f32 = 28.0;
const STAYS: Duration = Duration::from_millis(1_800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Badge {
    MicrophoneOn,
    MicrophoneOff,
    BenchmarkStarting,
    BenchmarkStarted,
    /// With the average frame rate.
    BenchmarkSaved(u32),
    BenchmarkTooShort,
    BenchmarkFailed,
    NoGame,
    NoHelper,
}

impl Badge {
    fn look(self) -> (&'static str, Rgb, &'static str) {
        let (good, bad, runs) = (rgb(color::SUCCESS), rgb(color::DANGER), rgb(color::ACCENT_DEFAULT));
        let wrong = rgb(color::WARNING);
        match self {
            Self::MicrophoneOn => (icons::MIC, good, "Microphone on"),
            Self::MicrophoneOff => (icons::MIC_OFF, bad, "Microphone muted"),
            Self::BenchmarkStarting => (icons::SPEED, rgb(color::TEXT_MUTED), "Starting benchmark"),
            Self::BenchmarkStarted => (icons::SPEED, runs, "Benchmark started"),
            Self::BenchmarkSaved(_) => (icons::SPEED, good, "Benchmark saved"),
            Self::BenchmarkTooShort => (icons::WARNING, wrong, "Benchmark was too short"),
            Self::BenchmarkFailed => (icons::WARNING, wrong, "No benchmark"),
            Self::NoGame => (icons::WARNING, wrong, "No game in front"),
            Self::NoHelper => (icons::WARNING, wrong, "Set up the helper on the FPS page"),
        }
    }

    fn words(self, language: AppLanguage) -> String {
        let words = tr(language, self.look().2);
        match self {
            Self::BenchmarkSaved(fps) => format!("{words}  ·  {fps} FPS"),
            _ => words.to_owned(),
        }
    }
}

/// What is shown next, and whether there is a thread that shows it.
struct Shown {
    next: Option<(Badge, AppLanguage)>,
    runs: bool,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { next: None, runs: false });

/// Returns at once. A newer one takes the place of the last.
pub(crate) fn show(core: &Core, badge: Badge) {
    // Nothing on the screen of whoever runs the tests, and nothing that throws
    // a game out of its full screen.
    if cfg!(test) || has_screen_to_itself() {
        return;
    }
    let language = hold(core).config.app.language;
    let mut shown = hold(&SHOWN);
    shown.next = Some((badge, language));
    if shown.runs {
        return;
    }
    let spawned = thread::Builder::new().name("badge".into()).spawn(|| {
        if let Err(e) = catching(run) {
            rewarp::log::warn("badge", &format!("not shown: {e}"));
            let mut shown = hold(&SHOWN);
            (shown.next, shown.runs) = (None, false);
        }
    });
    shown.runs = spawned.is_ok();
}

/// The window, for this thread.
struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn run() -> Result<(), String> {
    let window = Window(sheet::open(w!("NoxClipBadge"), Some(on_message)).map_err(|e| e.to_string())?);
    // SAFETY: the window belongs to this thread; only its style changes.
    unsafe {
        let style = GetWindowLongPtrW(window.0, GWL_EXSTYLE);
        SetWindowLongPtrW(window.0, GWL_EXSTYLE, style | WS_EX_TRANSPARENT.0 as isize);
    }
    let (scale, place) = where_to();
    let mut motion = Motion::new();
    let mut since = Instant::now();
    let mut picture: Option<(Sheet, POINT)> = None;
    loop {
        let next = hold(&SHOWN).next.take();
        let is_new = next.is_some();
        if let Some((badge, language)) = next {
            if motion.is_leaving() {
                motion = Motion::new();
            }
            since = Instant::now();
            let (sheet, width) = draw(badge, language, scale)?;
            picture = Some((sheet, POINT { x: place.x - width / 2, y: place.y }));
        }
        if since.elapsed() >= STAYS {
            motion.leave();
        }
        if motion.is_gone() {
            let mut shown = hold(&SHOWN);
            // One may have come at the last moment.
            if shown.next.is_none() {
                shown.runs = false;
                return Ok(());
            }
            continue;
        }
        let (there, moves) = motion.now();
        if let Some((sheet, at)) = picture.as_ref().filter(|_| is_new || moves) {
            sheet.show(window.0, *at, there);
        }
        answer_messages(window.0, is_new);
        thread::sleep(Duration::from_millis(if moves { 10 } else { 40 }));
    }
}

/// The middle of the top of the screen the user looks at, and its scale.
fn where_to() -> (f32, POINT) {
    let mut front = RECT::default();
    // SAFETY: the out parameter outlives the call; without a window it stays 0.
    let _ = unsafe { GetWindowRect(GetForegroundWindow(), &mut front) };
    let (scale, room) = scale_at(POINT { x: (front.left + front.right) / 2, y: (front.top + front.bottom) / 2 });
    (scale, POINT { x: (room.left + room.right) / 2, y: room.top + (FROM_TOP * scale) as i32 })
}

/// The picture, and how wide it is without its shadow.
fn draw(badge: Badge, language: AppLanguage, scale: f32) -> Result<(Sheet, i32), String> {
    let (mut canvas, round) = paint(badge, language, scale)?;
    let whole = canvas.whole();
    let mut sheet = Sheet::new(whole.right, whole.bottom, round, scale)?;
    sheet.take(&mut canvas);
    Ok((sheet, whole.right))
}

fn paint(badge: Badge, language: AppLanguage, scale: f32) -> Result<(Canvas, f32), String> {
    let px = |points: f32| (points * scale).round() as i32;
    let (icon, ink, _) = badge.look();
    let (words, font) = (badge.words(language), Font::new(px(14.0)));
    let wide = Canvas::new(1, 1)?.measure(&words, &font).0;
    let (width, height) = (px(PAD * 2.0 + ICON + BESIDE) + wide + 2, px(HEIGHT));
    let mut canvas = Canvas::new(width, height)?;
    let whole = canvas.whole();
    canvas.fill(whole, 0.0, rgb(color::MENU), 1.0);
    let line = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    let sign = RECT { left: px(PAD), right: px(PAD + ICON), ..whole };
    canvas.write(icon, &Font::icons(px(ICON)), sign, line | DT_CENTER, ink);
    let place = RECT { left: px(PAD + ICON + BESIDE), ..whole };
    canvas.write(&words, &font, place, line | DT_LEFT, rgb(color::TEXT_BRIGHT));
    Ok((canvas, HEIGHT / 2.0 * scale))
}

/// Or Windows takes the window for one that hangs. `to_top`: some games put
/// themselves on top as well.
fn answer_messages(window: HWND, to_top: bool) {
    let mut message = MSG::default();
    // SAFETY: the message outlives the calls; the window is ours.
    unsafe {
        while PeekMessageW(&mut message, window, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        if to_top {
            let _ = SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: passes on what we got.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Badge; 9] = [
        Badge::MicrophoneOn,
        Badge::MicrophoneOff,
        Badge::BenchmarkStarting,
        Badge::BenchmarkStarted,
        Badge::BenchmarkSaved(144),
        Badge::BenchmarkTooShort,
        Badge::BenchmarkFailed,
        Badge::NoGame,
        Badge::NoHelper,
    ];

    #[test]
    fn every_badge_is_translated() {
        for badge in ALL {
            let english = badge.words(AppLanguage::English);
            for language in [AppLanguage::Deutsch, AppLanguage::Greek] {
                assert_ne!(badge.words(language), english, "{badge:?}");
            }
        }
        assert_eq!(Badge::BenchmarkSaved(144).words(AppLanguage::English), "Benchmark saved  ·  144 FPS");
    }

    #[test]
    fn muted_and_not_muted_look_different() {
        let on = Badge::MicrophoneOn.look();
        let off = Badge::MicrophoneOff.look();
        assert!(on.0 != off.0 && on.1 != off.1);
        for badge in ALL {
            let (mut canvas, _) = paint(badge, AppLanguage::English, 1.0).unwrap();
            let [r, g, b] = badge.look().1;
            assert!(canvas.pixels().chunks_exact(4).any(|p| p[..3] == [b, g, r]), "no icon: {badge:?}");
        }
    }

    /// Dev aid: all of them in a picture, without a window.
    #[test]
    #[ignore = "writes a picture to NOXCLIP_BADGES"]
    fn what_they_look_like() {
        let mut all = image::RgbImage::from_pixel(700, 9 * 90, image::Rgb([70, 90, 80]));
        for (i, badge) in ALL.into_iter().enumerate() {
            let (mut canvas, _) = paint(badge, AppLanguage::English, 1.5).unwrap();
            let whole = canvas.whole();
            for (n, p) in canvas.pixels().chunks_exact(4).enumerate() {
                let (x, y) = (n as u32 % whole.right as u32, n as u32 / whole.right as u32);
                all.put_pixel(20 + x, i as u32 * 90 + 15 + y, image::Rgb([p[2], p[1], p[0]]));
            }
        }
        all.save(std::env::var("NOXCLIP_BADGES").unwrap()).unwrap();
    }
}
