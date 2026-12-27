//! Turns a game that has the screen to itself into a window without a frame
//! that fills the same screen, so that other windows can be seen over it. Only
//! does what the player could: presses Alt+Enter and moves the window. Nothing
//! is put into the game.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, HWND_NOTOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    WS_CAPTION, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

use crate::game_detector::monitor_for_hwnd;
use crate::win_ffi::monitor_rect;

/// A game can take this long to leave full screen.
const LEAVES_WITHIN: Duration = Duration::from_secs(4);
/// It places its own window after that; ours has to be the last word.
const SETTLES: Duration = Duration::from_millis(400);

/// Exclusive full screen: nothing can be seen over the game, and some windows
/// on top would throw it out of it.
pub fn has_screen_to_itself() -> bool {
    // SAFETY: only asks.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Whether keys are held that would make something else of Alt+Enter.
pub fn is_busy_with_keys() -> bool {
    // SAFETY: only asks.
    [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN].iter().any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

/// Takes up to some seconds. The game has to be in front and in full screen.
pub fn make_borderless(game: isize) -> Result<(), &'static str> {
    let hwnd = HWND(game as *mut _);
    // SAFETY: only asks.
    let in_front = || unsafe { GetForegroundWindow() } == hwnd;
    if !in_front() || !has_screen_to_itself() {
        return Err("the game is not in full screen");
    }
    if !press_alt_enter() {
        return Err("Windows does not let the keys through");
    }
    let start = Instant::now();
    while has_screen_to_itself() {
        if start.elapsed() > LEAVES_WITHIN {
            return Err("the game stays in full screen");
        }
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(SETTLES);
    if !in_front() {
        return Err("another window came to the front");
    }
    fill_screen(hwnd)
}

fn press_alt_enter() -> bool {
    let send = |key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| {
        // SAFETY: plain numbers in and out.
        let scan = unsafe { MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_VSC) } as u16;
        let ki = KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags | KEYEVENTF_SCANCODE, ..Default::default() };
        let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
        // SAFETY: one whole input of the size that is given.
        let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) } == 1;
        // Games that look at the keys once per frame miss shorter presses.
        thread::sleep(Duration::from_millis(40));
        sent
    };
    let down = send(VK_MENU, KEYBD_EVENT_FLAGS(0)) && send(VK_RETURN, KEYBD_EVENT_FLAGS(0));
    // Let go in any case, or Alt would stay down.
    let up = [send(VK_RETURN, KEYEVENTF_KEYUP), send(VK_MENU, KEYEVENTF_KEYUP)];
    down && up == [true, true]
}

fn fill_screen(hwnd: HWND) -> Result<(), &'static str> {
    let screen = monitor_for_hwnd(hwnd.0 as isize).and_then(monitor_rect).ok_or("the screen is gone")?;
    let frame = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_MAXIMIZE;
    // SAFETY: a stale handle makes these fail and nothing else.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(frame.0 as isize));
        let (width, height) = (screen.right - screen.left, screen.bottom - screen.top);
        SetWindowPos(hwnd, HWND_NOTOPMOST, screen.left, screen.top, width, height, SWP_FRAMECHANGED | SWP_NOACTIVATE)
    }
    .map_err(|_| "Windows does not let the window be moved")
}
