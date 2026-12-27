//! Push to talk. Windows tells when a key goes down, but not when it is let
//! go, so this one key is looked at: only with push to talk switched on, and
//! only while the microphone is recorded.

use std::time::{Duration, Instant};

use rewarp::audio::mic_fx;
use rewarp::config::AppConfig;
use rewarp::win_ffi::parse_hotkey_combo;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_CONTROL, VK_MENU, VK_SHIFT,
};

/// So that the end of a word is not cut off.
const STAYS_OPEN: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct TalkKey {
    /// When it was last seen down.
    held: Option<Instant>,
}

impl TalkKey {
    /// Opens the microphone while the key is down. For the thread that records
    /// the sound, with every bit of it.
    pub(super) fn look(&mut self, cfg: &AppConfig) {
        let mic = &cfg.sound.mic;
        if !mic.on || !mic.push_to_talk {
            self.held = None;
            return;
        }
        // Without a key the microphone stays open rather than silent for good.
        let open = parse_hotkey_combo(&cfg.keys.talk)
            .is_none_or(|(mods, vk)| self.is_open(mods, vk, Instant::now(), is_down));
        mic_fx::set_gate_open(open);
    }

    /// Ctrl and its like must be down with the key, not until it is let go.
    fn is_open(&mut self, mods: u32, vk: u32, now: Instant, is_down: impl Fn(u32) -> bool) -> bool {
        let with = [(MOD_SHIFT, VK_SHIFT), (MOD_CONTROL, VK_CONTROL), (MOD_ALT, VK_MENU)];
        let mut others = with.iter().filter(|(bit, _)| mods & bit.0 != 0);
        if is_down(vk) && (self.held.is_some() || others.all(|(_, key)| is_down(u32::from(key.0)))) {
            self.held = Some(now);
        } else if self.held.is_some_and(|last| now.duration_since(last) >= STAYS_OPEN) {
            self.held = None;
        }
        self.held.is_some()
    }
}

fn is_down(vk: u32) -> bool {
    // SAFETY: takes a number and only asks.
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_while_held_and_a_moment_longer() {
        const V: u32 = b'V' as u32;
        const CTRL: u32 = 0x11;
        let (start, mut talk) = (Instant::now(), TalkKey::default());
        let mut look = |ms, keys: &[u32]| {
            talk.is_open(MOD_CONTROL.0, V, start + Duration::from_millis(ms), |vk| keys.contains(&vk))
        };
        assert!(!look(0, &[]));
        assert!(!look(16, &[V]), "Ctrl is missing");
        assert!(look(32, &[V, CTRL]));
        assert!(look(500, &[V]), "Ctrl was let go first");
        assert!(look(740, &[]), "the end of a word");
        assert!(!look(760, &[]));
        assert!(!look(800, &[CTRL]));
    }
}
