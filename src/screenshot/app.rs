//! Rewarp as the app Windows opens for screenshots. Win+Shift+S and Print
//! Screen open whichever app is the default for `ms-screenclip`. An app can
//! only offer itself for that; the user chooses it in the Windows settings.

use std::path::Path;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::{
    AssocQueryStringW, SHChangeNotify, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_PROGID, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, PostMessageW, ASFW_ANY, WM_CLOSE};

use crate::ipc::{self, Request};
use crate::{log, store};
use crate::win_ffi::{open_windows_settings, reg_delete_key, reg_delete_value, reg_set_string, reg_string};

const LINK: &str = "ms-screenclip:";
/// Windows only shows a hint with this one.
const HINT: &str = "ms-screenclip://discover";
const ID: &str = "NoxClip.Screenshot";
const APP: &str = r"Software\NoxClip";
const APPS: &str = r"Software\RegisteredApplications";
const CHOICE: &str = "ms-settings:defaultapps?registeredAppUser=NoxClip";
/// The argument in the shortcut of the snipping tool, and the shortcut's own
/// name for Windows. Setup makes it.
pub const TOOL: &str = "--snipping-tool";
pub const TOOL_ID: &str = "NoxClip.SnippingTool";

fn command(recorder: &Path) -> String {
    format!("\"{}\" \"%1\"", recorder.display())
}

/// Whether Windows would start this very recorder, and not that of another
/// Rewarp on the PC, as a portable one. Setup takes all of it back when it
/// removes Rewarp.
fn is_offered(recorder: &Path) -> bool {
    let now = reg_string(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ID}\shell\open\command"), "");
    now.is_some_and(|now| now.eq_ignore_ascii_case(&command(recorder)))
}

/// Puts Rewarp on the list in the Windows settings. Only when
/// the user asks for it. `recorder` is the program Windows is to start.
fn offer(recorder: &Path) {
    if is_offered(recorder) && reg_string(HKEY_CURRENT_USER, APPS, "NoxClip").is_some() {
        return;
    }
    let command = command(recorder);
    let class = format!(r"Software\Classes\{ID}");
    let open = format!(r"{class}\shell\open\command");
    let icon = format!("{},0", recorder.with_file_name("noxclip.exe").display());
    let about = format!(r"{APP}\Capabilities");
    let all = [
        (class.clone(), "", "NoxClip"),
        (class.clone(), "URL Protocol", ""),
        (format!(r"{class}\DefaultIcon"), "", &icon),
        (format!(r"{class}\Application"), "ApplicationName", "NoxClip"),
        (format!(r"{class}\Application"), "ApplicationIcon", &icon),
        (open, "", &command),
        (about.clone(), "ApplicationName", "NoxClip"),
        (about.clone(), "ApplicationDescription", "Screenshots and clips"),
        (about.clone(), "ApplicationIcon", &icon),
        (format!(r"{about}\UrlAssociations"), LINK.trim_end_matches(':'), ID),
        (APPS.to_owned(), "NoxClip", &about),
    ];
    if !all.iter().all(|(key, name, text)| reg_set_string(HKEY_CURRENT_USER, key, name, text)) {
        log::warn("screenshot", "Windows does not take NoxClip as an app for screenshots");
    }
    tell_windows();
}

/// Nothing of it stays. Windows goes back to its own tool.
pub fn withdraw(recorder: &Path) {
    if !is_offered(recorder) {
        return;
    }
    reg_delete_value(HKEY_CURRENT_USER, APPS, "NoxClip");
    reg_delete_key(HKEY_CURRENT_USER, APP);
    reg_delete_key(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ID}"));
    tell_windows();
}

fn tell_windows() {
    // SAFETY: this notice comes without data.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Whether the user chose Rewarp.
pub fn is_chosen() -> bool {
    if let Some(family) = store::family() {
        return current(ASSOCSTR_APPID).is_some_and(|app| app.starts_with(family));
    }
    current(ASSOCSTR_PROGID).is_some_and(|id| id == ID)
}

/// What Windows says about the app it opens now.
fn current(what: ASSOCSTR) -> Option<String> {
    // Without COM on this thread the answer may come from a part of Windows
    // that another thread is just putting away.
    let _com = crate::mf::Com::start();
    let mut text = [0_u16; 512];
    let mut length = text.len() as u32;
    // SAFETY: `length` is the room in `text`.
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, what, w!("ms-screenclip"), PCWSTR::null(), PWSTR(text.as_mut_ptr()), &mut length) };
    let text = text.get(..(length as usize).saturating_sub(1))?;
    found.is_ok().then(|| String::from_utf16_lossy(text))
}

/// What the taskbar knows Rewarp by. A program that gives itself no other name goes by its path.
pub fn taskbar_id(window: &Path) -> String {
    store::family().map_or_else(|| window.display().to_string(), |family| format!("{family}!Rewarp"))
}

/// The class of its window.
pub const TOOL_WINDOW: PCWSTR = w!("NoxClipSnippingTool");

/// Asks the snipping tool to close, if it is open.
pub fn close_tool() {
    // SAFETY: only finds a window and leaves it a message.
    unsafe {
        if let Ok(hwnd) = FindWindowW(TOOL_WINDOW, None) {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// The page of the Windows settings where the user chooses.
pub fn open_choice() {
    std::thread::spawn(|| {
        if let Ok(me) = std::env::current_exe() {
            offer(&me.with_file_name(ipc::RECORDER_EXE));
        }
        match store::family() {
            Some(family) => open_windows_settings(&format!("ms-settings:defaultapps?registeredAUMID={family}!Rewarp")),
            None => open_windows_settings(CHOICE),
        }
    });
}

/// What this program was started for, if not as the recorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    /// A screenshot right away, for Windows.
    Snip,
    /// The window of the snipping tool, from the Start menu.
    Tool,
}

pub fn wish(mut args: impl Iterator<Item = String>) -> Option<Wish> {
    args.find_map(|arg| {
        let link = arg.get(..LINK.len()).is_some_and(|start| start.eq_ignore_ascii_case(LINK));
        if arg == TOOL { Some(Wish::Tool) } else { link.then_some(Wish::Snip) }
    })
}

/// Whether it only asks for the hint of Windows, which Rewarp does not have.
pub fn is_hint(mut args: impl Iterator<Item = String>) -> bool {
    args.any(|arg| arg.to_ascii_lowercase().starts_with(HINT))
}

/// Has the recorder that runs do it. Any page on the web can open such a link,
/// so nothing else in it counts.
pub fn pass_on(wish: Wish) {
    let request = match wish {
        Wish::Snip => Request::Screenshot,
        Wish::Tool => Request::SnippingTool,
    };
    let ask = || {
        // SAFETY: lets the recorder put its window in front, as we now could.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        ipc::send_request(&request)
    };
    if ask().is_ok() {
        return;
    }
    ipc::ensure_daemon_running();
    if let Err(e) = ask() {
        log::warn("screenshot", &format!("the recorder does not open the snipping tool: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_link_of_windows_and_the_shortcut_count() {
        let asked = |arg: &str| wish(["--x", arg].map(str::to_owned).into_iter());
        for link in ["ms-screenclip:", "MS-ScreenClip:?source=HotKey", "ms-screenclip://capture/image", "ms-screenclip:--snipping-tool"] {
            assert_eq!(asked(link), Some(Wish::Snip), "{link}");
        }
        for other in ["--restart", "ms-screen", "ms-settings:", "größe größe größe", "--snipping"] {
            assert_eq!(asked(other), None, "{other}");
        }
        assert_eq!(asked(TOOL), Some(Wish::Tool));
    }

    #[test]
    fn windows_names_an_app() {
        assert_ne!(current(ASSOCSTR_PROGID).as_deref(), Some(""));
        let app = current(ASSOCSTR_APPID);
        println!("{app:?}");
        assert!(is_chosen() || current(ASSOCSTR_PROGID).as_deref() != Some(ID));
    }

    /// Changes what Windows knows about Rewarp on this PC, and takes it back.
    #[test]
    #[ignore = "registers an app for the user"]
    fn it_comes_and_goes() {
        let (one, other) = (Path::new(r"C:\Nowhere\noxclip-recorder.exe"), Path::new(r"D:\Nowhere\noxclip-recorder.exe"));
        assert!(reg_string(HKEY_CURRENT_USER, APPS, "NoxClip").is_none(), "NoxClip is offered already");
        offer(one);
        assert!(is_offered(one) && !is_offered(other) && !is_chosen());
        let about = reg_string(HKEY_CURRENT_USER, APPS, "NoxClip").unwrap();
        assert_eq!(reg_string(HKEY_CURRENT_USER, &(about + r"\UrlAssociations"), "ms-screenclip").as_deref(), Some(ID));
        withdraw(other);
        assert!(is_offered(one), "that of another NoxClip stays");
        withdraw(one);
        assert!(!is_offered(one) && reg_string(HKEY_CURRENT_USER, APPS, "NoxClip").is_none());
    }
}
