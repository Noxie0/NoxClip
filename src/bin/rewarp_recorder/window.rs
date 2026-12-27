//! Opening the window (`rewarp.exe`), as fast as possible. Starting a program
//! can take seconds while the virus scanner looks at a new version, so it never
//! happens on the thread with the tray icon and the hotkeys.

use std::process::Command;
use std::sync::atomic::AtomicBool;

use super::lifecycle::Claim;

/// A click opens the existing window or starts one off the tray thread.
pub(super) fn open() {
    static OPENING: AtomicBool = AtomicBool::new(false);
    let Some(opening) = Claim::take(&OPENING) else { return };
    std::thread::spawn(move || {
        let _opening = opening;
        if !rewarp::win_ffi::show_existing_window() {
            let started = std::env::current_exe()
                .and_then(|me| Command::new(me.with_file_name("rewarp.exe")).spawn());
            match started {
                Ok(child) => rewarp::win_ffi::allow_foreground(child.id()),
                Err(e) => rewarp::log::error("daemon", &format!("the window could not be started: {e}")),
            }
        }
    });
}

/// After an update the old window may still be open. It can only be closed from
/// here: with admin rights it does not listen to Setup.
pub(super) fn close_outdated() {
    let dir = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf()));
    if dir.is_some_and(|dir| rewarp::old_name::window_is_outdated(&dir)) && rewarp::win_ffi::is_rewarp_ui_open() {
        rewarp::log::info("daemon", "closing the window from before the update");
        rewarp::win_ffi::quit_window();
    }
}

/// The whole app ends: the window closes too.
pub(super) fn quit() {
    if rewarp::win_ffi::is_rewarp_ui_open() {
        rewarp::win_ffi::quit_window();
    }
}
