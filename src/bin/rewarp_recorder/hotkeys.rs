//! Hotkeys: registered with Windows, and read from raw keyboard input as well
//! because some games swallow the registered ones. Programs like the NVIDIA
//! overlay can keep both from us, so the keys are also looked at directly.
//! While a program that runs as administrator is in front, only the registered
//! ones arrive. Push to talk lives here too.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::WindowsAndMessaging::GetMessageTime;

use rewarp::config::Hotkey;

use super::snip::badge::Badge;
use super::*;

pub(super) const WM_REBIND_HOTKEYS: u32 = WM_APP + 3;
/// Try again for the hotkeys that another program held.
pub(super) const WM_RETRY_HOTKEYS: u32 = WM_APP + 4;

/// The hotkeys that do something once when pressed. Push to talk is held.
fn actions() -> impl Iterator<Item = Hotkey> {
    Hotkey::ALL.into_iter().filter(|key| *key != Hotkey::PushToTalk)
}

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

/// The hotkeys in use: modifiers and key.
static HOTKEYS: Mutex<Vec<(Hotkey, u32, u32)>> = Mutex::new(Vec::new());

/// Hotkeys that another program already holds, as they are in the settings.
static TAKEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(super) fn taken_hotkeys() -> Vec<String> {
    TAKEN.lock().map(|taken| taken.clone()).unwrap_or_default()
}

pub(super) unsafe fn register_raw_keyboard_input(hwnd: HWND) {
    // Any keyboard, also while another program is in front.
    let keyboards = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    let _ = RegisterRawInputDevices(&[keyboards], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
}

pub(super) unsafe fn unregister_all_hotkeys(hwnd: HWND) {
    for action in actions() {
        let _ = UnregisterHotKey(hwnd, id(action));
    }
}

pub(super) unsafe fn register_all_hotkeys(hwnd: HWND, cfg: &AppConfig) {
    unregister_all_hotkeys(hwnd);
    let talk = parse_hotkey_combo(&cfg.keys.talk).filter(|_| cfg.sound.mic.push_to_talk);
    PTT_VK.store(talk.map_or(0, |(_, vk)| vk), Ordering::Relaxed);
    PTT_MODS.store(talk.map_or(0, |(mods, _)| mods), Ordering::Relaxed);
    // Without a key the microphone stays open rather than silent for good.
    rewarp::audio::mic_fx::set_gate_open(talk.is_none());

    let mut in_use = Vec::new();
    let mut taken = Vec::new();
    for action in actions() {
        let combo = &cfg.keys[action];
        let Some((mods, vk)) = parse_hotkey_combo(combo) else { continue };
        // Two of our own on one key: the first one gets it.
        if in_use.iter().any(|(_, m, k)| (*m, *k) == (mods & ALL_MODIFIERS, vk)) {
            continue;
        }
        in_use.push((action, mods & ALL_MODIFIERS, vk));
        if let Err(e) = RegisterHotKey(hwnd, id(action), HOT_KEY_MODIFIERS(mods), vk) {
            rewarp::log::warn("hotkeys", &format!("\"{combo}\" failed to register: {e}"));
            taken.push(combo.to_owned());
        }
    }
    if let Ok(mut hotkeys) = HOTKEYS.lock() {
        *hotkeys = in_use;
    }
    if let Ok(mut t) = TAKEN.lock() {
        *t = taken;
    }
}

/// The other program may have closed since.
pub(super) unsafe fn retry_taken_hotkeys(hwnd: HWND, cfg: &AppConfig) {
    let Ok(mut taken) = TAKEN.lock() else { return };
    taken.retain(|combo| {
        let action = actions().find(|a| cfg.keys[*a] == *combo);
        let Some((action, (mods, vk))) = action.zip(parse_hotkey_combo(combo)) else { return false };
        RegisterHotKey(hwnd, id(action), HOT_KEY_MODIFIERS(mods), vk).is_err()
    });
}

/// Virtual key of push to talk, 0 when it is off.
static PTT_VK: AtomicU32 = AtomicU32::new(0);
/// Modifier keys (MOD_*) that must be down with it.
static PTT_MODS: AtomicU32 = AtomicU32::new(0);

/// Does nothing while a game that runs as administrator is in front: a
/// registered hotkey cannot be held.
///
/// Opens the microphone at once and watches the key itself until it is let
/// go: a key-up message can get lost (lock screen, admin prompt), and the
/// microphone must never stay open because of that. Closes a moment later so
/// the end of a word is not cut off.
fn push_to_talk_pressed(vk: u16) {
    static WATCHING: AtomicBool = AtomicBool::new(false);
    let wanted = PTT_MODS.load(Ordering::Relaxed) & (MOD_SHIFT.0 | MOD_CONTROL.0 | MOD_ALT.0);
    if modifiers(key_is_down) & wanted != wanted || WATCHING.swap(true, Ordering::AcqRel) {
        return;
    }
    rewarp::audio::mic_fx::set_gate_open(true);
    thread::spawn(move || {
        let mut up_for = 0;
        while up_for < 5 {
            thread::sleep(Duration::from_millis(50));
            up_for = if key_is_down(vk) { 0 } else { up_for + 1 };
        }
        // Push to talk may have been switched off meanwhile: then stay open.
        rewarp::audio::mic_fx::set_gate_open(PTT_VK.load(Ordering::Relaxed) == 0);
        WATCHING.store(false, Ordering::Release);
    });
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

/// A key went down with these modifiers held, at some moment between two times.
fn key_pressed(held: u32, vk: u32, between: (u32, u32)) {
    let hotkeys = HOTKEYS.lock().map(|h| h.clone()).unwrap_or_default();
    let talk = (PTT_MODS.load(Ordering::Relaxed) & ALL_MODIFIERS, PTT_VK.load(Ordering::Relaxed));
    if let Some(action) = action_for(&hotkeys, Some(talk), held, vk) {
        pressed(action, vk, between);
    }
}

/// Windows says a registered hotkey was pressed.
pub(super) fn hotkey_message(id: i32) {
    let time = unsafe { GetMessageTime() } as u32;
    let set = HOTKEYS.lock().ok().and_then(|h| h.iter().find(|(action, ..)| self::id(*action) == id).copied());
    if let Some((action, _, vk)) = set {
        pressed(action, vk, (time, time));
    }
}

/// A key press arrives up to three times (hotkey, raw input, watched keys), with
/// the time of the press (ms since Windows started), which tells them apart from a
/// second press even when this thread was held up in between. Each key counts by
/// itself: with a modifier just let go, the later ones could mean another hotkey.
/// The action runs on its own thread: the message loop must never wait, or keys
/// get lost.
fn pressed(action: Hotkey, vk: u32, between: (u32, u32)) {
    static LAST: Mutex<[Option<(u32, u32)>; 256]> = Mutex::new([None; 256]);
    if let (Ok(mut last), Ok(key)) = (LAST.lock(), usize::try_from(vk & 0xFF)) {
        if last[key].is_some_and(|prev| same_press(prev, between)) {
            return;
        }
        last[key] = Some(between);
    }
    let at = qpc_now_100ns();
    if let Some(core) = TRAY_CORE.get() {
        thread::spawn(move || run(action, core, at));
    }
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
        Hotkey::Microphone => {
            let on = {
                let mut g = self::core::hold(core);
                let on = !g.config.sound.mic.on;
                g.set_microphone(on);
                g.push_event(if on { "Microphone unmuted" } else { "Microphone muted" });
                on
            };
            snip::badge::show(core, if on { Badge::MicrophoneOn } else { Badge::MicrophoneOff });
        }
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
        Hotkey::Overlay => with_core(&|g| {
            g.config.overlay.on = !g.config.overlay.on;
            g.save_settings();
        }),
        Hotkey::OverlayMode => with_core(&|g| {
            g.config.overlay.next_mode();
            g.save_settings();
        }),
        Hotkey::Benchmark => benchmark::key_pressed(core),
        // Held, not pressed; see the gate of the microphone.
        Hotkey::PushToTalk => {}
    }
}

/// Which keys are down, going by raw input.
struct Keys {
    down: [bool; 256],
    /// Time of each key's last "down" message. A held key repeats them; after
    /// a longer pause its "up" got lost (lock screen, admin prompt).
    down_at: [u32; 256],
}

impl Keys {
    /// Takes in a message. For a key that was just pressed: the modifiers held
    /// with it.
    fn change(&mut self, vk: u8, is_up: bool, time: u32) -> Option<u32> {
        let key = usize::from(vk);
        let was_down = std::mem::replace(&mut self.down[key], !is_up);
        let is_modifier = MODIFIERS.iter().any(|(_, keys)| keys.iter().any(|k| k.0 == u16::from(vk)));
        if is_modifier || is_up {
            return None;
        }
        let last = std::mem::replace(&mut self.down_at[key], time);
        let repeats = was_down && time.wrapping_sub(last) < 1_200;
        (!repeats).then(|| modifiers(|k| self.down[usize::from(k)]))
    }
}

pub(super) unsafe fn handle_raw_input(lparam: LPARAM) {
    static KEYS: Mutex<Keys> = Mutex::new(Keys { down: [false; 256], down_at: [0; 256] });

    // One RAWINPUT holds any keyboard packet, so a single fixed-size read is
    // enough and avoids the usual two-call size negotiation.
    let mut raw: RAWINPUT = std::mem::zeroed();
    let head = std::mem::size_of::<RAWINPUTHEADER>() as u32;
    let mut size = std::mem::size_of::<RAWINPUT>() as u32;
    let handle = HRAWINPUT(lparam.0 as *mut _);
    let copied = GetRawInputData(handle, RID_INPUT, Some(std::ptr::from_mut(&mut raw).cast()), &mut size, head);
    if copied == u32::MAX || copied < head || raw.header.dwType != RIM_TYPEKEYBOARD.0 {
        return;
    }
    let key = raw.data.keyboard;
    let Some(vk) = u8::try_from(key.VKey).ok().filter(|vk| *vk != 0) else { return };
    let is_up = u32::from(key.Flags) & RI_KEY_BREAK != 0;
    if !is_up && u32::from(vk) == PTT_VK.load(Ordering::Relaxed) {
        push_to_talk_pressed(vk.into());
    }
    let held = KEYS.lock().ok().and_then(|mut keys| keys.change(vk, is_up, GetMessageTime() as u32));
    // A modifier whose "up" got lost does not count.
    let Some(held) = held.map(|held| held & modifiers(key_is_down)) else { return };
    let time = GetMessageTime() as u32;
    key_pressed(held, vk.into(), (time, time));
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
            let known = self.0.iter().any(|(k, _)| *k == vk);
            now.push((vk, down || !known));
        }
        self.0 = now;
        new
    }
}

/// Looks at the hotkeys' keys about 60 times a second.
pub(super) fn watch_hotkeys(stop: &AtomicBool) {
    let mut watched = Watched::default();
    // On a busy PC there can be a long time between two looks.
    let mut looked = unsafe { GetTickCount() };
    while !stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(16));
        let hotkeys = HOTKEYS.lock().map(|h| h.clone()).unwrap_or_default();
        let talk = PTT_VK.load(Ordering::Relaxed);
        let now = unsafe { GetTickCount() };
        let keys = hotkeys.iter().map(|(.., vk)| *vk).chain((talk != 0).then_some(talk));
        for vk in watched.went_down(keys, |vk| key_is_down(vk as u16)) {
            if vk == talk {
                push_to_talk_pressed(vk as u16);
            }
            key_pressed(modifiers(key_is_down), vk, (looked, unsafe { GetTickCount() }));
        }
        looked = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_press_is_not_taken_for_two() {
        let at = |time| (time, time);
        assert!(same_press(at(1_000), at(1_000)));
        assert!(same_press(at(1_016), at(1_000)), "raw input may carry the earlier time");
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
            &mut cfg.keys.overlay,
            &mut cfg.keys.overlay_mode,
            &mut cfg.keys.benchmark,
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

    #[test]
    fn keys_count_once_and_with_what_is_held() {
        let mut keys = Keys { down: [false; 256], down_at: [0; 256] };
        let (ctrl, shift, c) = (VK_LCONTROL.0 as u8, VK_SHIFT.0 as u8, b'C');
        assert_eq!(keys.change(ctrl, false, 10), None);
        assert_eq!(keys.change(shift, false, 20), None);
        assert_eq!(keys.change(c, false, 30), Some(MOD_CONTROL.0 | MOD_SHIFT.0));
        assert_eq!(keys.change(c, false, 530), None, "held down");
        assert_eq!(keys.change(c, false, 560), None);
        assert_eq!(keys.change(c, true, 600), None);
        assert_eq!(keys.change(ctrl, true, 610), None);
        assert_eq!(keys.change(c, false, 700), Some(MOD_SHIFT.0));
        assert_eq!(keys.change(c, false, 5_000), Some(MOD_SHIFT.0), "its \"up\" got lost");
    }
}
