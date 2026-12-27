//! Register shortcuts with Windows. Watch chosen keys only in games, for
//! conflicts, or for push to talk while enabled.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetMessageTime};

use rewarp::config::Hotkey;

use super::*;

pub(super) const WM_REBIND_HOTKEYS: u32 = WM_APP + 3;
/// Try again for the hotkeys that another program held.
pub(super) const WM_RETRY_HOTKEYS: u32 = WM_APP + 4;

/// The number Windows knows it by.
fn id(key: Hotkey) -> i32 {
    key as i32 + 1
}

/// Keys that are held down with others, and all the ways they come in.
const MODIFIERS: [(u32, [VIRTUAL_KEY; 3]); 4] = [
    (MOD_SHIFT.0, [VK_SHIFT, VK_LSHIFT, VK_RSHIFT]),
    (MOD_CONTROL.0, [VK_CONTROL, VK_LCONTROL, VK_RCONTROL]),
    (MOD_ALT.0, [VK_MENU, VK_LMENU, VK_RMENU]),
    (MOD_WIN.0, [VK_LWIN, VK_RWIN, VK_RWIN]),
];

const ALL_MODIFIERS: u32 = MOD_SHIFT.0 | MOD_CONTROL.0 | MOD_ALT.0 | MOD_WIN.0;

/// The modifiers for which `is_down` holds.
fn modifiers(is_down: impl Fn(u16) -> bool) -> u32 {
    MODIFIERS.iter().filter(|(_, keys)| keys.iter().any(|k| is_down(k.0))).map(|(bit, _)| bit).sum()
}

fn key_is_down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

/// Down now, or pressed and let go again since it was last asked about.
fn key_was_pressed(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(vk)) != 0 }
}

/// Registration and polling change together, including when a retry succeeds.
#[derive(Default)]
struct Bindings {
    actions: Vec<(Hotkey, u32, u32)>,
    taken: Vec<(Hotkey, String)>,
    talk: Option<(u32, u32)>,
    game: Option<isize>,
}

impl Bindings {
    fn watches(&self, action: Hotkey) -> bool {
        self.game.is_some() || self.taken.iter().any(|(key, _)| *key == action)
    }

    fn active(&self) -> bool {
        self.talk.is_some() || !self.taken.is_empty() || self.game.is_some() && !self.actions.is_empty()
    }
}

static KEYS: Mutex<Bindings> = Mutex::new(Bindings {
    actions: Vec::new(), taken: Vec::new(), talk: None, game: None,
});
static CHANGED: std::sync::Condvar = std::sync::Condvar::new();

pub(super) fn foreground_game(hwnd: Option<isize>) {
    let mut keys = hold(&KEYS);
    if keys.game != hwnd {
        keys.game = hwnd;
        CHANGED.notify_one();
    }
}

pub(super) fn wake_hotkeys() {
    // Synchronize with the stop check immediately before waiting.
    let _guard = hold(&KEYS);
    CHANGED.notify_all();
}

pub(super) fn taken_hotkeys() -> Vec<String> {
    hold(&KEYS).taken.iter().map(|(_, text)| text.clone()).collect()
}

pub(super) unsafe fn unregister_all_hotkeys(hwnd: HWND) {
    for action in Hotkey::ALL {
        let _ = UnregisterHotKey(hwnd, id(action));
    }
}

pub(super) unsafe fn register_all_hotkeys(hwnd: HWND, cfg: &AppConfig) {
    unregister_all_hotkeys(hwnd);
    let mut next = Bindings::default();
    for action in Hotkey::ALL {
        let combo = &cfg.keys[action];
        let Some((mods, vk)) = parse_hotkey_combo(combo) else { continue };
        let required = mods & ALL_MODIFIERS;
        if action == Hotkey::PushToTalk {
            if !cfg.sound.mic.push_to_talk {
                continue;
            }
            next.talk = Some((required, vk));
        }
        if next.actions.iter().any(|(_, m, k)| (*m, *k) == (required, vk)) {
            continue;
        }
        next.actions.push((action, required, vk));
        if let Err(e) = RegisterHotKey(hwnd, id(action), HOT_KEY_MODIFIERS(mods), vk) {
            rewarp::log::warn("hotkeys", &format!("\"{combo}\" failed to register: {e}"));
            next.taken.push((action, combo.to_owned()));
        }
    }
    let mut keys = hold(&KEYS);
    next.game = keys.game;
    if next.talk != keys.talk || next.talk.is_none() {
        rewarp::audio::mic_fx::set_gate_open(next.talk.is_none());
    }
    *keys = next;
    CHANGED.notify_one();
}

/// The other program may have closed since.
pub(super) unsafe fn retry_taken_hotkeys(hwnd: HWND, cfg: &AppConfig) {
    let mut keys = hold(&KEYS);
    keys.taken.retain(|(action, combo)| {
        if cfg.keys[*action] != *combo {
            return false;
        }
        let Some((mods, vk)) = parse_hotkey_combo(combo) else { return false };
        RegisterHotKey(hwnd, id(*action), HOT_KEY_MODIFIERS(mods), vk).is_err()
    });
    CHANGED.notify_one();
}

/// Keys that nobody types with. They also work while Shift or the like is held
/// for something else, as when running in a game.
fn works_with_others(vk: u32) -> bool {
    const PAUSE: u32 = 0x13;
    const SCROLL_LOCK: u32 = 0x91;
    // F1 to F24, and the media keys.
    matches!(vk, 0x70..=0x87 | 0xA6..=0xB7 | PAUSE | SCROLL_LOCK)
}

/// What a key does with these modifiers held. `talk`: push to talk.
fn action_for(hotkeys: &[(Hotkey, u32, u32)], talk: Option<(u32, u32)>, held: u32, vk: u32) -> Option<Hotkey> {
    let set_to = |mods: u32| hotkeys.iter().find(|(_, m, key)| (*m, *key) == (mods, vk)).map(|(action, ..)| *action);
    if let Some(action) = set_to(held) {
        return Some(action);
    }
    let meant_otherwise =
        held & MOD_WIN.0 != 0 || talk == Some((held, vk)) || rewarp::win_ffi::windows_uses(held, vk);
    if meant_otherwise || !works_with_others(vk) { None } else { set_to(0) }
}

/// Windows says a registered hotkey was pressed.
pub(super) fn hotkey_message(id: i32) {
    let time = unsafe { GetMessageTime() } as u32;
    let set = hold(&KEYS).actions.iter().find(|(action, ..)| self::id(*action) == id).copied();
    if let Some((action, _, vk)) = set.filter(|(a, ..)| *a != Hotkey::PushToTalk) {
        pressed(action, vk, (time, time));
    }
}

/// A key press can arrive twice (registered hotkey and watched keys), with
/// the time of the press (ms since Windows started), which tells them apart from a
/// second press even when this thread was held up in between. Each key counts by
/// itself: with a modifier just let go, the later ones could mean another hotkey.
/// The action runs on its own thread: the message loop must never wait, or keys
/// get lost.
fn pressed(action: Hotkey, vk: u32, between: (u32, u32)) {
    static LAST: Mutex<[Option<(u32, u32)>; 256]> = Mutex::new([None; 256]);
    if let (Ok(mut last), Ok(key)) = (LAST.lock(), usize::try_from(vk & 0xFF)) {
        if !accept_press(&mut last[key], between) {
            return;
        }
    }
    let at = qpc_now_100ns();
    if let Some(core) = TRAY_CORE.get() {
        thread::spawn(move || run(action, core, at));
    }
}

fn accept_press(last: &mut Option<(u32, u32)>, press: (u32, u32)) -> bool {
    if last.is_some_and(|prev| same_press(prev, press)) {
        return false;
    }
    *last = Some(press);
    true
}

/// Whether two times (from and until, ms, wrapping) belong to one key press.
fn same_press(prev: (u32, u32), new: (u32, u32)) -> bool {
    const APART: i32 = 250;
    let gap = |from: u32, until: u32| until.wrapping_sub(from) as i32;
    gap(prev.1, new.0) < APART && gap(new.1, prev.0) < APART
}

/// `at`: capture clock when the key went down.
fn run(action: Hotkey, core: &'static Arc<Mutex<DaemonCore>>, at: i64) {
    let with_core = |change: &dyn Fn(&mut DaemonCore)| {
        if let Ok(mut g) = core.lock() {
            change(&mut g);
        }
    };
    match action {
        Hotkey::SaveClip => {
            if let Err(e) = trigger_save_clip(core) {
                with_core(&|g| g.push_event(format!("Clip not saved: {e}")));
            }
        }
        Hotkey::Microphone => with_core(&|g| {
            let on = !g.config.sound.mic.on;
            g.set_microphone(on);
            g.push_event(if on { "Microphone unmuted" } else { "Microphone muted" });
        }),
        Hotkey::Bookmark => {
            with_core(&|g| g.add_bookmark(at));
            play(Chime::Bookmark);
        }
        Hotkey::Record => drop(toggle_recording(core)),
        // Runs on its own worker; the result lands in recent_events.
        Hotkey::Screenshot => snip::screenshot_key(core),
        Hotkey::QuickScreenshot => snip::quick_screenshot(core),
        Hotkey::Replay => {
            with_core(&|g| g.set_replay(!g.config.replay.on));
            play(Chime::Clip);
        }
        // Held, not pressed; see the gate of the microphone.
        Hotkey::PushToTalk => {}
    }
}

/// The hotkeys' own keys, looked at directly.
#[derive(Default)]
struct Watched(Vec<(u32, bool)>);

impl Watched {
    /// Which of these keys went down since the last look. A key seen for the
    /// first time counts once it has been up: it may still be held from being
    /// chosen as the hotkey.
    fn went_down(&mut self, keys: impl Iterator<Item = u32>, is_down: impl Fn(u32) -> bool) -> Vec<u32> {
        let mut now: Vec<(u32, bool)> = Vec::new();
        let mut new = Vec::new();
        for vk in keys {
            if now.iter().any(|(k, _)| *k == vk) {
                continue;
            }
            let down = is_down(vk);
            if down && self.0.iter().any(|(k, was_down)| *k == vk && !was_down) {
                new.push(vk);
            }
            now.push((vk, down));
        }
        self.0 = now;
        new
    }
}

/// Sleep indefinitely between games unless a taken key or push to talk
/// needs checking. Forget the old edges and timestamps across a long wait.
pub(super) fn watch_hotkeys(stop: &AtomicBool) {
    let mut watched = Watched::default();
    let mut looked = unsafe { GetTickCount() };
    let mut talking = None;
    let mut keys = hold(&KEYS);
    while !stopped(stop) {
        if !keys.active() {
            watched.0.clear();
            talking = None;
            keys = CHANGED.wait(keys).unwrap_or_else(|e| e.into_inner());
            looked = unsafe { GetTickCount() };
            continue;
        }
        // A focus change can precede the game watch's next look.
        if keys.game.is_some_and(|game| game != unsafe { GetForegroundWindow() }.0 as isize) {
            keys.game = None;
            continue;
        }
        let talk = keys.talk;
        let selected = keys.actions.iter().filter(|(action, ..)| keys.watches(*action))
            .map(|(.., vk)| *vk).chain(talk.map(|(_, vk)| vk));
        let now = unsafe { GetTickCount() };
        for vk in watched.went_down(selected, |vk| key_was_pressed(vk as u16)) {
            let held = modifiers(key_is_down);
            if let Some((required, key)) = talk {
                if key == vk && held & required == required {
                    talking = Some((key, Instant::now()));
                    rewarp::audio::mic_fx::set_gate_open(true);
                }
            }
            if let Some(action) = action_for(&keys.actions, talk, held, vk) {
                if action != Hotkey::PushToTalk && keys.watches(action) {
                    pressed(action, vk, (looked, unsafe { GetTickCount() }));
                }
            }
        }
        // Leave the end of the last word intact, even if key-up was lost.
        if let Some((vk, last)) = &mut talking {
            if talk.is_none_or(|(_, key)| key != *vk) {
                talking = None;
            } else if key_is_down(*vk as u16) {
                *last = Instant::now();
            } else if last.elapsed() >= Duration::from_millis(250) {
                rewarp::audio::mic_fx::set_gate_open(false);
                talking = None;
            }
        }
        looked = now;
        keys = CHANGED.wait_timeout(keys, Duration::from_millis(16))
            .unwrap_or_else(|e| e.into_inner()).0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_keys_with_a_reason_are_watched() {
        let mut keys = Bindings {
            actions: vec![(Hotkey::SaveClip, 0, 0x79), (Hotkey::Record, 0, 0x77)],
            ..Default::default()
        };
        assert!(!keys.active());
        keys.game = Some(1);
        assert!(keys.active() && keys.watches(Hotkey::Record));
        keys.game = None;
        keys.taken.push((Hotkey::SaveClip, "F10".into()));
        assert!(keys.active() && keys.watches(Hotkey::SaveClip));
        assert!(!keys.watches(Hotkey::Record));
        keys.taken.clear();
        assert!(!keys.active());
        keys.talk = Some((0, 0x56));
        assert!(keys.active() && !keys.watches(Hotkey::SaveClip));
        keys.talk = None;
        assert!(!keys.active());
    }

    #[test]
    fn a_registered_and_a_watched_press_run_once_in_either_order() {
        let (message, sampled) = ((100, 100), (90, 106));
        for (first, second) in [(message, sampled), (sampled, message)] {
            let mut last = None;
            assert!(accept_press(&mut last, first));
            assert!(!accept_press(&mut last, second));
            assert!(accept_press(&mut last, (500, 500)));
        }
    }

    #[test]
    fn one_press_is_not_taken_for_two() {
        let at = |time| (time, time);
        assert!(same_press(at(1_000), at(1_000)));
        assert!(same_press(at(1_016), at(1_000)), "the later one may carry the earlier time");
        assert!(!same_press(at(1_000), at(1_400)));
        assert!(same_press(at(u32::MAX - 5), at(10)), "the clock wraps after 49 days");
        // Noticed late on a busy PC, but it happened somewhere in between.
        assert!(same_press(at(1_000), (900, 1_900)));
        assert!(same_press((900, 1_900), at(1_000)));
        assert!(!same_press(at(1_000), (1_400, 1_900)));
    }

    #[test]
    fn a_hotkey_works_while_running_in_a_game() {
        const F4: u32 = 0x73;
        const F7: u32 = 0x76;
        const F8: u32 = 0x77;
        let (shift, ctrl, alt, win) = (MOD_SHIFT.0, MOD_CONTROL.0, MOD_ALT.0, MOD_WIN.0);
        let keys = [
            (Hotkey::SaveClip, 0, F8),
            (Hotkey::Record, 0, F7),
            (Hotkey::Bookmark, ctrl, F7),
            (Hotkey::Replay, 0, F4),
            (Hotkey::Microphone, 0, u32::from(b'M')),
        ];
        let does = |held, vk| action_for(&keys, Some((alt, F8)), held, vk);
        assert_eq!(does(0, F8), Some(Hotkey::SaveClip));
        assert_eq!(does(shift, F8), Some(Hotkey::SaveClip));
        assert_eq!(does(shift | ctrl, F8), Some(Hotkey::SaveClip));
        // What is set for just these keys comes first.
        assert_eq!(does(ctrl, F7), Some(Hotkey::Bookmark));
        assert_eq!(does(shift, F7), Some(Hotkey::Record));
        assert_eq!(does(alt, F8), None, "push to talk");
        // Not in place of what Windows does with them, nor while typing.
        assert_eq!(does(win, F8), None);
        assert_eq!(does(alt, F4), None);
        assert_eq!(does(shift, u32::from(b'M')), None);
        assert_eq!(does(0, u32::from(b'M')), Some(Hotkey::Microphone));
    }

    #[test]
    fn a_key_another_program_holds_is_reported_until_it_is_free() {
        let mut cfg = AppConfig {
            keys: rewarp::config::Hotkeys { save_clip: "Ctrl+Alt+Shift+F23".to_owned(), ..Default::default() },
            ..Default::default()
        };
        for other in [
            &mut cfg.keys.mic,
            &mut cfg.keys.bookmark,
            &mut cfg.keys.record,
            &mut cfg.keys.replay,
            &mut cfg.keys.screenshot,
            &mut cfg.keys.quick_screenshot,
        ] {
            *other = "None".to_owned();
        }
        let (mods, vk) = parse_hotkey_combo(&cfg.keys.save_clip).unwrap();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let (ready, held) = std::sync::mpsc::channel();
        let other = thread::spawn(move || unsafe {
            RegisterHotKey(HWND::default(), 99, HOT_KEY_MODIFIERS(mods), vk).unwrap();
            ready.send(()).unwrap();
            let _ = wait.recv();
            let _ = UnregisterHotKey(HWND::default(), 99);
        });
        held.recv().unwrap();
        unsafe {
            register_all_hotkeys(HWND::default(), &cfg);
            assert_eq!(taken_hotkeys(), [cfg.keys.save_clip.clone()]);
            retry_taken_hotkeys(HWND::default(), &cfg);
            assert_eq!(taken_hotkeys().len(), 1, "still held");
            release.send(()).unwrap();
            other.join().unwrap();
            retry_taken_hotkeys(HWND::default(), &cfg);
            assert!(taken_hotkeys().is_empty());
            unregister_all_hotkeys(HWND::default());
        }
    }

    #[test]
    fn a_watched_key_counts_when_it_goes_down() {
        let mut watched = Watched::default();
        let mut look = |down: bool| watched.went_down([0x77, 0x77].into_iter(), |_| down).len();
        assert_eq!(look(true), 0, "still held from being chosen");
        assert_eq!(look(false), 0);
        assert_eq!(look(true), 1);
        assert_eq!(look(true), 0, "held down");
        assert_eq!(look(false), 0);
        assert_eq!(look(true), 1);
    }
}
