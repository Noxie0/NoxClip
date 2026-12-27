//! The entry of NoxClip in Windows' list of installed apps. Setup makes it; the
//! program keeps its version right, since it can also update itself.

use std::path::{Path, PathBuf};

use windows::Win32::System::Registry::HKEY_CURRENT_USER;

use crate::win_ffi::{reg_delete_key, reg_set_number, reg_set_string, reg_string};

/// Setup, copied beside the programs to repair and remove them.
pub const SETUP_EXE: &str = "NoxClip-Setup.exe";

/// What it is called on this PC. A scripted check has a name of its own, so it
/// leaves the installed one alone.
pub fn name() -> String {
    crate::scripted::var("REWARP_DEV_NAME").unwrap_or_else(|| "NoxClip".to_owned())
}

fn key() -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}", name())
}

fn text(of: &str) -> Option<String> {
    reg_string(HKEY_CURRENT_USER, &key(), of)
}

/// Where NoxClip is installed.
pub fn folder() -> Option<PathBuf> {
    text("InstallLocation").filter(|dir| !dir.is_empty()).map(PathBuf::from)
}

/// The version in this folder, if the entry is about it.
pub fn version_in(dir: &Path) -> Option<String> {
    folder().filter(|installed| same(installed, dir)).and_then(|_| text("DisplayVersion"))
}

fn same(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    plain(a) == plain(b)
}

/// Makes the entry, or renews it.
pub fn register(dir: &Path, icon: &Path, version: &str) {
    let setup = format!("\"{}\"", dir.join(SETUP_EXE).display());
    for (name, text) in [
        ("DisplayName", name().as_str()),
        ("DisplayVersion", version),
        ("Publisher", "Noxie"),
        ("URLInfoAbout", crate::updater::RELEASES_PAGE_URL),
        ("InstallLocation", &dir.to_string_lossy()),
        ("DisplayIcon", &icon.to_string_lossy()),
        // "Change" in the settings of Windows: update, repair or remove.
        ("ModifyPath", &setup),
        ("UninstallString", &format!("{setup} --uninstall")),
        ("QuietUninstallString", &format!("{setup} --uninstall --quiet")),
    ] {
        reg_set_string(HKEY_CURRENT_USER, &key(), name, text);
    }
    reg_set_number(HKEY_CURRENT_USER, &key(), "NoRepair", 1);
}

pub fn forget() {
    reg_delete_key(HKEY_CURRENT_USER, &key());
}

/// For the program in `dir`: it may have been replaced without Setup.
pub fn keep_version(dir: &Path, version: &str) {
    if version_in(dir).is_some_and(|known| known != version) {
        reg_set_string(HKEY_CURRENT_USER, &key(), "DisplayVersion", version);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_can_be_written_in_two_ways() {
        assert!(same(Path::new(r"C:\Apps\NoxClip\"), Path::new(r"c:\apps\noxclip")));
        assert!(!same(Path::new(r"C:\Apps\NoxClip"), Path::new(r"C:\Apps\NoxClip2")));
    }
}
