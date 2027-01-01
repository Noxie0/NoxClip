//! Starting with Windows: the usual entry for this user, which Windows shows
//! under Settings > Apps > Startup and in the Task Manager. It needs no admin
//! rights, and neither does the recorder. The switch in the settings makes and
//! removes it, and so does Setup. The package from the Microsoft Store has an
//! entry of its own kind, see `store`.

use std::path::Path;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::{reg_delete_value, reg_first_byte, reg_set_string, reg_string, tasks, to_wide_null};
use crate::store;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes what is on and off in its own list.
const SWITCHED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// Our entry. Setup knows it by this name too.
pub const STARTUP_NAME: &str = "NoxClipRecorder";

fn entry() -> Option<String> {
    reg_string(HKEY_CURRENT_USER, RUN_KEY, STARTUP_NAME)
}

/// The mark of our entry in Windows' list, if it has one.
fn mark() -> Option<u8> {
    reg_first_byte(HKEY_CURRENT_USER, SWITCHED_KEY, STARTUP_NAME)
}

/// The mark begins with an even number for on and an odd one for off.
fn means_off(mark: u8) -> bool {
    mark & 1 == 1
}

fn enabled(has_entry: bool, approval: Option<u8>) -> bool {
    has_entry && !approval.is_some_and(means_off)
}

/// Whether the entry starts this recorder, and not that of another Rewarp.
fn starts(entry: &str, recorder: &Path) -> bool {
    let started = Path::new(entry.trim().trim_matches('"'));
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    started.as_os_str().eq_ignore_ascii_case(recorder)
        || real(started).is_some_and(|started| real(recorder) == Some(started))
}

fn has_entry(recorder: &Path) -> bool {
    entry().is_some_and(|entry| starts(&entry, recorder))
}

/// Looks at the drive, so not for every frame.
pub fn is_start_with_windows_enabled(recorder: &Path) -> bool {
    if store::is_store_app() {
        return store::starts_with_windows();
    }
    entry_is_on(recorder)
}

/// Also for the website version, asked by the one from the Store.
pub(crate) fn entry_is_on(recorder: &Path) -> bool {
    enabled(has_entry(recorder), mark())
}

/// Never points the user's autostart at a development build: debug, or a
/// program still inside a cargo `target` folder.
fn is_being_developed(exe: &Path) -> bool {
    cfg!(debug_assertions)
        || exe
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .any(|c| c == "target" || c.starts_with("target-"))
}

/// Change only our Run entry. Windows keeps its own approval decision.
pub fn set_start_with_windows(on: bool, recorder: &Path) -> Result<(), String> {
    if store::is_store_app() {
        return store::start_with_windows(on);
    }
    if is_being_developed(recorder) {
        return Ok(());
    }
    if on {
        let made = reg_set_string(HKEY_CURRENT_USER, RUN_KEY, STARTUP_NAME, &format!("\"{}\"", recorder.to_string_lossy()));
        return if made { Ok(()) } else { Err("Couldn't set NoxClip to start with Windows".to_owned()) };
    }
    if has_entry(recorder) {
        reg_delete_value(HKEY_CURRENT_USER, RUN_KEY, STARTUP_NAME);
    }
    if has_entry(recorder) {
        return Err("Couldn't turn off starting with Windows".to_owned());
    }
    Ok(())
}


// ---- What Setup and the overlay helper need ----

fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{name}>"))? + name.len() + 2;
    Some(xml[start..].split('<').next()?.trim())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Whether the task starts this file. Letters outside ASCII came back garbled
/// from the console, so only the rest is compared.
fn task_starts(xml: &str, exe: &Path) -> bool {
    let plain = |s: &str| -> String {
        s.chars().filter(|c| c.is_ascii() && !matches!(c, '"' | '?')).collect::<String>().to_ascii_lowercase()
    };
    tag(xml, "Command").is_some_and(|c| plain(&c.replace("&quot;", "").replace("&amp;", "&")) == plain(&exe.to_string_lossy()))
}

/// Runs a task, if it starts this file.
pub fn start_task_for(name: &str, exe: &Path) -> bool {
    tasks::xml_of(name).is_some_and(|xml| task_starts(&xml, exe)) && tasks::run(name).is_ok()
}

/// Starts a program as the signed-in user, without the admin rights this one
/// has. Windows does that through a task, which is gone again at once.
pub fn start_as_user(exe: &Path) -> bool {
    let Some(user) = session_user() else { return false };
    let name = format!("RewarpStart{}", std::process::id());
    let started = tasks::create(&name, &once_as_user(exe, &user)).is_ok() && tasks::run(&name).is_ok();
    // It is on its way once Windows has taken the order.
    std::thread::sleep(Duration::from_millis(300));
    let _ = tasks::delete(&name);
    started
}

/// Starts a program as administrator. Windows asks the user first; false if the
/// answer was no.
pub fn start_as_admin(exe: &Path, args: &str) -> bool {
    let (exe, args) = (to_wide_null(&exe.to_string_lossy()), to_wide_null(args));
    // SAFETY: the texts live until the call returns, which is after the answer.
    let started = unsafe {
        let (exe, args) = (PCWSTR(exe.as_ptr()), PCWSTR(args.as_ptr()));
        ShellExecuteW(None, w!("runas"), exe, args, PCWSTR::null(), SW_SHOWNORMAL)
    };
    // 32 and less are errors.
    started.0 as isize > 32
}

/// `user` is the one to start for, as `DOMAIN\name`.
fn once_as_user(exe: &Path, user: &str) -> String {
    let folder = exe.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned();
    let (exe, folder, user) = (escape(&exe.to_string_lossy()), escape(&folder), escape(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>Rewarp</Author>
    <Description>Starts Rewarp once, without administrator rights.</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{exe}"</Command>
      <WorkingDirectory>{folder}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// The user signed in at this session. Not necessarily the one this process
/// runs as: a UAC prompt may have been answered with another account.
pub fn session_user() -> Option<String> {
    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSQuerySessionInformationW(server: isize, session: u32, class: i32, buf: *mut *mut u16, bytes: *mut u32) -> i32;
        fn WTSFreeMemory(p: *mut std::ffi::c_void);
    }
    /// The session this process is in.
    const CURRENT_SESSION: u32 = u32::MAX;
    const USER_NAME: i32 = 5;
    const DOMAIN_NAME: i32 = 7;
    let ask = |class| unsafe {
        let (mut p, mut bytes) = (std::ptr::null_mut(), 0);
        if WTSQuerySessionInformationW(0, CURRENT_SESSION, class, &mut p, &mut bytes) == 0 || p.is_null() {
            return None;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, bytes as usize / 2));
        WTSFreeMemory(p.cast());
        Some(s.trim_end_matches('\0').to_owned()).filter(|s| !s.is_empty())
    };
    Some(format!("{}\\{}", ask(DOMAIN_NAME)?, ask(USER_NAME)?))
}

/// Whether this process runs as administrator.
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: room for exactly the struct that is asked for.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let out = std::ptr::from_mut(&mut elevation).cast();
        let known = GetTokenInformation(token, TokenElevation, Some(out), size, &mut 0).is_ok();
        let _ = CloseHandle(token);
        known && elevation.TokenIsElevated != 0
    }
}

/// Whether the user of this process is an administrator, but it runs without
/// those rights. Anybody else has to sign in as another user for them.
pub fn can_be_admin() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevationType, TokenElevationTypeLimited, TOKEN_ELEVATION_TYPE, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let size = std::mem::size_of::<TOKEN_ELEVATION_TYPE>() as u32;
    // SAFETY: room for exactly the value that is asked for.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let known = GetTokenInformation(token, TokenElevationType, Some(std::ptr::from_mut(&mut kind).cast()), size, &mut 0).is_ok();
        let _ = CloseHandle(token);
        known && kind == TokenElevationTypeLimited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_of_windows_is_understood() {
        assert!([0x03, 0x07, 0x09].into_iter().all(means_off));
        assert!(![0x02, 0x06, 0x00].into_iter().any(means_off));
    }

    #[test]
    fn startup_needs_both_an_entry_and_windows_approval() {
        assert!(!enabled(false, None));
        assert!(!enabled(false, Some(2)));
        assert!(!enabled(true, Some(3)));
        assert!(enabled(true, None));
        assert!(enabled(true, Some(2)));
    }

    #[test]
    fn the_entry_of_another_rewarp_is_not_ours() {
        let dir = crate::test_dir::TestDir::new("startup");
        let recorder = |folder: &str| {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            let path = dir.join(folder).join("noxclip-recorder.exe");
            std::fs::write(&path, "").unwrap();
            path
        };
        let (ours, other) = (recorder("installed"), recorder("portable"));
        let entry = |path: &Path| format!("\"{}\"", path.display());
        assert!(starts(&entry(&ours), &ours) && starts(&entry(&ours).to_uppercase(), &ours));
        assert!(starts(&entry(&dir.join(r"portable\..\installed\noxclip-recorder.exe")), &ours));
        assert!(!starts(&entry(&other), &ours) && !starts("", &ours));
        assert!(!starts(&entry(&dir.join(r"gone\noxclip-recorder.exe")), &ours));
    }

    #[test]
    fn a_development_build_never_starts_with_windows() {
        for exe in [r"D:\Rewarp\target\release\noxclip-recorder.exe", r"D:\Rewarp\target-x\noxclip-recorder.exe"] {
            assert!(is_being_developed(Path::new(exe)));
        }
        let before = entry();
        set_start_with_windows(true, Path::new(r"C:\Programs\Rewarp\noxclip-recorder.exe")).unwrap();
        assert_eq!(entry(), before, "tests are debug builds");
    }
}
