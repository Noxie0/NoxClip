//! The screen our window is on: how often it is meant to show a picture, and
//! whether it does.
//!
//! With G-SYNC switched on for windows too, the whole screen shows as many
//! pictures as the program in front draws, the pointer included. A window that
//! only draws when something changes then makes the whole PC look stuck until it
//! is closed. Blender and Windows Terminal have met this as well
//! (developer.blender.org/T94493, github.com/microsoft/terminal/issues/649).
//! Here it is noticed, and the window draws steadily while it is in front.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};

use crate::{log, win_ffi};

const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Below this part of what it is set to, a screen is held back.
const HELD_BACK: f32 = 0.85;
/// Seen this many times in a row: one look may fall into a hitch.
const SURE: u32 = 2;
const PICTURES: usize = 9;

static SET_TO: AtomicU32 = AtomicU32::new(0);
static FOLLOWS: AtomicBool = AtomicBool::new(false);

/// Pictures per second the screen is set to; `None` while that is unknown.
/// Costs nothing.
pub fn set_to_hz() -> Option<u32> {
    Some(SET_TO.load(Ordering::Relaxed)).filter(|hz| *hz > 0)
}

/// The whole screen shows only as many pictures as our window draws.
pub fn follows_us() -> bool {
    FOLLOWS.load(Ordering::Relaxed)
}

/// Watches the screen for as long as the program runs. `wake` is called when
/// the window has to begin to draw steadily.
pub fn watch(wake: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let mut found = HashSet::new();
        let mut looks = 0;
        loop {
            std::thread::sleep(LOOK_EVERY);
            let set_to = win_ffi::display_refresh_hz();
            SET_TO.store(set_to, Ordering::Relaxed);
            let Some(screen) = win_ffi::screen_we_are_in_front_on() else {
                looks = 0;
                continue;
            };
            if !found.contains(&screen.name) {
                let real = pictures_per_sec(&screen);
                looks = if real.is_some_and(|hz| is_held_back(hz, set_to)) { looks + 1 } else { 0 };
                // A laptop may slow its own screen down to save power.
                if looks == SURE && !(screen.built_in && win_ffi::is_on_battery_or_power_saver()) {
                    let real = real.unwrap_or(0.0);
                    log::warn("window", &format!("the screen shows {real:.0} instead of {set_to} pictures per second while nothing changes (G-SYNC for windows?); drawing steadily from now on"));
                    found.insert(screen.name.clone());
                }
            }
            let follows = found.contains(&screen.name);
            if follows && !FOLLOWS.swap(true, Ordering::Relaxed) {
                wake();
            } else if !follows {
                FOLLOWS.store(false, Ordering::Relaxed);
            }
        }
    });
}

fn is_held_back(real: f32, set_to: u32) -> bool {
    real < set_to as f32 * HELD_BACK
}

/// How many the screen shows right now. Takes as long as a few of them.
fn pictures_per_sec(screen: &win_ffi::Monitor) -> Option<f32> {
    let output = output_of(screen.handle)?;
    let next = || {
        // SAFETY: a call on a live object.
        unsafe { output.WaitForVBlank() }.ok()?;
        Some(win_ffi::qpc_now_100ns())
    };
    let times: Vec<i64> = std::iter::repeat_with(next).take(PICTURES + 1).collect::<Option<_>>()?;
    per_sec(&times)
}

/// By the gap in the middle, so a single late one does not count.
fn per_sec(times: &[i64]) -> Option<f32> {
    let mut gaps: Vec<i64> = times.windows(2).map(|t| t[1] - t[0]).collect();
    gaps.sort_unstable();
    let middle = *gaps.get(gaps.len() / 2)?;
    (middle > 0).then(|| 10_000_000.0 / middle as f32)
}

fn output_of(screen: isize) -> Option<IDXGIOutput> {
    // SAFETY: only asks; every result is owned.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let cards = (0..).map_while(|i| factory.EnumAdapters(i).ok());
        cards
            .flat_map(|card| (0..).map_while(move |i| card.EnumOutputs(i).ok()))
            .find(|output| output.GetDesc().is_ok_and(|d| d.Monitor.0 as isize == screen))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_gap_counts() {
        let ms = |all: &[i64]| all.iter().map(|t| t * 10_000).collect::<Vec<_>>();
        assert_eq!(per_sec(&ms(&[0, 10, 20, 30, 40])), Some(100.0));
        // One picture came late, and the one after it on time.
        assert_eq!(per_sec(&ms(&[0, 10, 38, 40, 50, 60])), Some(100.0));
        assert_eq!(per_sec(&ms(&[0, 20, 40])), Some(50.0));
        assert_eq!(per_sec(&[5]), None);
        assert_eq!(per_sec(&[5, 5, 5]), None);
    }

    #[test]
    fn a_little_slower_is_not_held_back() {
        assert!(!is_held_back(59.9, 60) && !is_held_back(143.8, 144) && !is_held_back(239.0, 240));
        assert!(is_held_back(48.0, 60) && is_held_back(40.0, 144));
        // Unknown.
        assert!(!is_held_back(60.0, 0));
    }

    #[test]
    #[ignore = "needs a screen that is on"]
    fn this_screen_shows_what_it_is_set_to() {
        for screen in win_ffi::monitors() {
            println!("{} ({:?}): {:?} pictures per second", screen.name, screen.model, pictures_per_sec(&screen));
        }
    }
}
