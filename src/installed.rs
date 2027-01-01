//! The entry of NoxClip in Windows' list of installed apps. Setup makes it; the
//! program keeps its version right, since it can also update itself.

use std::fs;
use std::path::{Path, PathBuf};

use windows::core::{Interface, PCWSTR, PROPVARIANT};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

use crate::ipc::RECORDER_EXE;
use crate::screenshot::app;
use crate::win_ffi::{reg_delete_key, reg_set_number, reg_set_string, reg_string, to_wide_null};
use crate::{log, updater};

/// Setup, copied beside the programs to repair and remove them.
pub const SETUP_EXE: &str = "NoxClip-Setup.exe";
pub const ICON: &str = "noxclip.ico";
/// The first version with a shortcut for the snipping tool.
const FIRST_WITH_SNIPPING: &str = "2.6.0-noxclip.1";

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

fn in_start_menu(file: &str) -> Option<PathBuf> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(roaming.join(r"Microsoft\Windows\Start Menu\Programs").join(file))
}

pub fn start_menu_link() -> Option<PathBuf> {
    in_start_menu(&format!("{}.lnk", name()))
}

pub fn snipping_link() -> Option<PathBuf> {
    in_start_menu(&format!("{} Snipping Tool.lnk", name()))
}

pub fn had_no_snipping(version: &str) -> bool {
    updater::is_newer_build(FIRST_WITH_SNIPPING, version)
}

/// After an update without Setup: the shortcut of the snipping tool, which the
/// version before did not have. Only once, and only beside the one of NoxClip,
/// so nobody gets it who wants none. Before the version in the entry is renewed.
pub fn add_snipping(dir: &Path) {
    if !version_in(dir).is_some_and(|before| had_no_snipping(&before)) || !start_menu_link().is_some_and(|link| link.exists()) {
        return;
    }
    let Some(link) = snipping_link() else { return };
    if let Err(e) = create_shortcut(&link, &dir.join(RECORDER_EXE), dir, &dir.join(ICON), true) {
        log::warn("updater", &format!("no shortcut for the snipping tool: {e}"));
    }
}

/// `snipping`: for the snipping tool, which Windows then knows by its own name.
pub fn create_shortcut(link: &Path, exe: &Path, dir: &Path, icon: &Path, snipping: bool) -> windows::core::Result<()> {
    if let Some(folder) = link.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let wide = |p: &Path| to_wide_null(&p.to_string_lossy());
    let _com = crate::mf::Com::start();
    // SAFETY: every text lives until the end of the block.
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let (exe, dir, icon, link) = (wide(exe), wide(dir), wide(icon), wide(link));
        shortcut.SetPath(PCWSTR(exe.as_ptr()))?;
        shortcut.SetWorkingDirectory(PCWSTR(dir.as_ptr()))?;
        shortcut.SetIconLocation(PCWSTR(icon.as_ptr()), 0)?;
        if snipping {
            shortcut.SetArguments(PCWSTR(to_wide_null(app::TOOL).as_ptr()))?;
            let store: IPropertyStore = shortcut.cast()?;
            store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(app::TOOL_ID))?;
            store.Commit()?;
        }
        shortcut.cast::<IPersistFile>()?.Save(PCWSTR(link.as_ptr()), true)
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

    #[test]
    fn versions_before_had_no_snipping_tool() {
        assert!(had_no_snipping("2.5.6-noxclip.4"));
        assert!(!had_no_snipping("2.6.0-noxclip.1") && !had_no_snipping("2.6.1-noxclip.1"));
    }

    #[test]
    fn a_shortcut_is_made() {
        let dir = std::env::temp_dir().join(format!("noxclip-link-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join("NoxClip.lnk");
        create_shortcut(&link, &dir.join("noxclip.exe"), &dir, &dir.join(ICON), false).unwrap();
        assert!(fs::metadata(&link).unwrap().len() > 100);
        create_shortcut(&link, &dir.join(RECORDER_EXE), &dir, &dir.join(ICON), true).unwrap();
        let bytes = fs::read(&link).unwrap();
        for text in [app::TOOL, app::TOOL_ID] {
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(bytes.windows(wide.len()).any(|part| part == wide), "{text}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
