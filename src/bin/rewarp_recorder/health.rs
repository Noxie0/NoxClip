//! Looks from outside whether the capture really brings pictures, and tells the
//! user when it does not: a replay that stopped in silence is only noticed when
//! the clip is missing.

use std::sync::atomic::{AtomicU64, AtomicU8};

use windows::Win32::UI::WindowsAndMessaging::IsIconic;

use super::*;

const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Looks without a new picture until it counts as broken. The capture starts
/// itself again after three seconds; that gets a chance first. Counted in looks
/// and not by the clock, which goes on while the PC sleeps.
const PATIENCE: u32 = 10;

/// Goes up whenever the capture hands on pictures.
pub(super) static PICTURES: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Health {
    /// Nothing to record.
    Waiting,
    /// The user switched the replay off.
    Off,
    Good,
    Broken,
}

static HEALTH: AtomicU8 = AtomicU8::new(Health::Waiting as u8);

pub(super) fn health() -> Health {
    match HEALTH.load(Ordering::Acquire) {
        n if n == Health::Off as u8 => Health::Off,
        n if n == Health::Good as u8 => Health::Good,
        n if n == Health::Broken as u8 => Health::Broken,
        _ => Health::Waiting,
    }
}

/// Why there are no pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Trouble {
    NoPictures,
    NoSource,
    NoEncoder,
}

static TROUBLE: AtomicU8 = AtomicU8::new(Trouble::NoPictures as u8);

/// What came of opening the capture.
pub(super) fn opened(trouble: Trouble) {
    TROUBLE.store(trouble as u8, Ordering::Release);
}

fn why() -> &'static str {
    if rewarp::capture::copy_is_black() {
        return "the game is black in full screen, use borderless";
    }
    match TROUBLE.load(Ordering::Acquire) {
        n if n == Trouble::NoSource as u8 => "the picture of the game cannot be opened",
        n if n == Trouble::NoEncoder as u8 => "the encoder of the graphics card is not available",
        _ => "no pictures arrive",
    }
}

/// What one look saw.
#[derive(Debug, Clone, Copy)]
struct Look {
    /// The replay is on, or a recording runs.
    on: bool,
    /// There is something to record.
    source: bool,
    moved: bool,
    /// A minimised game shows nothing, and measuring stops the capture.
    excused: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum News {
    Lost,
    /// After so many looks.
    Back(u32),
}

struct Watch {
    now: Health,
    without: u32,
}

impl Watch {
    fn new() -> Self {
        Self { now: Health::Waiting, without: 0 }
    }

    fn look(&mut self, seen: Look) -> Option<News> {
        if !seen.on || !seen.source {
            self.now = if seen.on { Health::Waiting } else { Health::Off };
            self.without = 0;
            return None;
        }
        if seen.moved {
            let broken = std::mem::replace(&mut self.now, Health::Good) == Health::Broken;
            let without = std::mem::take(&mut self.without);
            return broken.then_some(News::Back(without));
        }
        if seen.excused {
            return None;
        }
        self.without += 1;
        if self.without < PATIENCE || self.now == Health::Broken {
            return None;
        }
        self.now = Health::Broken;
        Some(News::Lost)
    }
}

pub(super) fn run_health(core: &Core, stop: &AtomicBool) {
    if crash::CAME_BACK.swap(false, Ordering::AcqRel) {
        // The tray icon has to be there to say something.
        if !sleep_unless_stopped(stop, Duration::from_secs(2)) {
            return;
        }
        let text = "The recorder crashed and was started again";
        hold(core).push_event(text);
        play(Chime::Problem);
        tray::tell(text, "What was not saved before the crash is gone.");
    }
    let mut watch = Watch::new();
    let mut last = PICTURES.load(Ordering::Acquire);
    while sleep_unless_stopped(stop, LOOK_EVERY) {
        let (on, source, window) = {
            let c = hold(core);
            let on = c.config.replay.on || c.is_recording() || c.area.is_some();
            (on, c.has_capture_source(), c.recorded_window())
        };
        let count = PICTURES.load(Ordering::Acquire);
        let moved = std::mem::replace(&mut last, count) != count && !rewarp::capture::copy_is_black();
        // SAFETY: only asks; a window that is gone is not minimised.
        let minimised = window.is_some_and(|w| unsafe { IsIconic(HWND(w as *mut _)) }.as_bool());
        let excused = minimised || PROBE_ACTIVE.load(Ordering::Acquire);
        let news = watch.look(Look { on, source, moved, excused });
        if HEALTH.swap(watch.now as u8, Ordering::AcqRel) != watch.now as u8 {
            tray::post(WM_HEALTH);
        }
        match news {
            Some(News::Lost) => {
                let why = why();
                rewarp::log::error("health", &format!("not recording for {PATIENCE} s: {why}"));
                hold(core).push_event(format!("Not recording: {why}"));
                play(Chime::Problem);
                snip::show_trouble("Not recording", why);
                tray::tell("Not recording", &format!("Clips cannot be saved now: {why}. Trying again."));
            }
            Some(News::Back(secs)) => {
                hold(core).push_event(format!("Recording works again after {secs} s"));
                play(Chime::Fixed);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Look = Look { on: true, source: true, moved: true, excused: false };
    const STILL: Look = Look { moved: false, ..GOOD };

    fn broken() -> Watch {
        let mut watch = Watch::new();
        assert_eq!(watch.look(GOOD), None);
        for _ in 1..PATIENCE {
            assert_eq!(watch.look(STILL), None);
            assert_eq!(watch.now, Health::Good, "a short gap is nothing to worry about");
        }
        assert_eq!(watch.look(STILL), Some(News::Lost));
        watch
    }

    #[test]
    fn a_lost_picture_is_told_once_and_so_is_its_return() {
        let mut watch = broken();
        assert_eq!(watch.now, Health::Broken);
        assert_eq!(watch.look(STILL), None);
        assert_eq!(watch.look(GOOD), Some(News::Back(PATIENCE + 1)));
        assert_eq!((watch.now, watch.look(GOOD)), (Health::Good, None));
    }

    #[test]
    fn a_capture_that_never_starts_is_told_too() {
        let mut watch = Watch::new();
        let news: Vec<_> = (0..PATIENCE * 2).filter_map(|_| watch.look(STILL)).collect();
        assert_eq!(news, [News::Lost]);
    }

    #[test]
    fn nothing_is_wrong_without_a_game_or_when_switched_off() {
        for (seen, now) in [(Look { source: false, ..STILL }, Health::Waiting), (Look { on: false, ..STILL }, Health::Off)] {
            let mut watch = broken();
            for _ in 0..PATIENCE * 2 {
                assert_eq!(watch.look(seen), None);
                assert_eq!(watch.now, now);
            }
        }
    }

    #[test]
    fn a_minimised_game_is_no_alarm() {
        let mut watch = Watch::new();
        watch.look(GOOD);
        for _ in 0..PATIENCE * 2 {
            assert_eq!(watch.look(Look { excused: true, ..STILL }), None);
        }
        assert_eq!(watch.now, Health::Good);
    }
}
