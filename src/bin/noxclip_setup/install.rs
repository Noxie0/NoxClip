//! What installing, updating, repairing and removing NoxClip does on disk and
//! in the registry. Never touches clips. No UI. Made after the installer of the
//! original.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rewarp::config::AppConfig;
use rewarp::installed::{self, SETUP_EXE};
use rewarp::ipc::RECORDER_EXE;
use rewarp::screenshot::app;
use rewarp::self_update::{self, remove_replaced, APP_EXE};
use rewarp::updater::{self, ReleaseInfo};
use rewarp::win_ffi::{
    can_be_admin, is_elevated, set_start_with_windows, start_as_admin, start_as_user, start_task_for, to_wide_null,
    STARTUP_NAME,
};
use rewarp::{scripted, stats};
use windows::core::{Interface, PCWSTR, PROPVARIANT};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};

/// The programs, put in here by tools/build.ps1.
const APP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/noxclip.exe"));
const RECORDER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/noxclip-recorder.exe"));

/// The first version with a shortcut for the snipping tool.
const FIRST_WITH_SNIPPING: &str = "2.6.0-noxclip.1";
const ICON: &str = "noxclip.ico";
const PORTABLE: &str = "portable.flag";
const ADMIN: &str = "Only an administrator can change this folder.";

/// `progress` while NoxClip is being closed, which can take long.
pub const CLOSING: u32 = 55;
/// Followed by `--dir`: this program then only ends that NoxClip.
pub const FORCE_QUIT: &str = "--force-quit";

/// Where NoxClip goes, and whether it keeps everything in that folder.
#[derive(Clone)]
pub struct Target {
    pub dir: String,
    pub portable: bool,
    // For a new install.
    pub desktop: bool,
    pub start_menu: bool,
    pub start_with_windows: bool,
}

impl Target {
    pub fn at(dir: &Path) -> Self {
        Self {
            dir: dir.to_string_lossy().into_owned(),
            portable: dir.join(PORTABLE).exists(),
            desktop: true,
            start_menu: true,
            start_with_windows: true,
        }
    }

    /// NoxClip is there already. One of its programs is enough: the other may
    /// be what has to be repaired.
    pub fn exists(&self) -> bool {
        [APP_EXE, RECORDER_EXE].iter().any(|name| self.path().join(name).is_file())
    }

    pub fn version(&self) -> Option<String> {
        installed::version_in(&self.path())
    }

    fn path(&self) -> PathBuf {
        PathBuf::from(self.dir.trim())
    }
}

/// What Setup would do with what is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Install,
    Update,
    Repair,
}

impl Task {
    /// `new`: the version that would be put there.
    pub fn of(target: &Target, new: &str) -> Self {
        Self::with(target.exists(), target.version().as_deref(), new)
    }

    fn with(exists: bool, there: Option<&str>, new: &str) -> Self {
        match there {
            _ if !exists => Self::Install,
            Some(there) if !updater::is_newer_build(new, there) => Self::Repair,
            // Without an entry nobody knows which one it is.
            _ => Self::Update,
        }
    }
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn usual_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").map_or_else(|| PathBuf::from(r"C:\NoxClip"), |d| d.join("Programs").join("NoxClip"))
}

fn asked_for() -> Option<PathBuf> {
    std::env::args_os().skip_while(|a| a != "--dir").nth(1).map(PathBuf::from)
}

/// The NoxClip that is meant, or `None` if there is none yet.
fn found() -> Option<Target> {
    if let Some(dir) = asked_for() {
        return Some(Target::at(&dir)).filter(Target::exists);
    }
    let me = std::env::current_exe().ok();
    // Setup can lie in a folder with a copy of NoxClip, such as Downloads. That
    // is only the one meant if it is portable, or if this is its own Setup.
    let belongs = me.as_deref().and_then(Path::file_name).is_some_and(|name| name.eq_ignore_ascii_case(SETUP_EXE));
    let beside = me.as_deref().and_then(Path::parent).map(Path::to_path_buf).filter(|dir| belongs || dir.join(PORTABLE).exists());
    [beside, installed::folder(), Some(usual_dir())].into_iter().flatten().map(|dir| Target::at(&dir)).find(Target::exists)
}

/// The NoxClip that is installed, or the usual place for it.
pub fn find_target() -> Target {
    found().unwrap_or_else(|| Target::at(&asked_for().unwrap_or_else(usual_dir)))
}

fn settings_in(data: &Path) -> Option<AppConfig> {
    AppConfig::exists_in(data).then(|| AppConfig::load_from_dir(data))
}

/// Where that NoxClip keeps its settings.
fn data_dir(of: &Target) -> PathBuf {
    if of.portable {
        return of.path().join("data");
    }
    env_dir("APPDATA").unwrap_or_default().join(installed::name())
}

/// The folder with the clips, if NoxClip has been used.
pub fn clips_folder() -> Option<PathBuf> {
    settings_in(&data_dir(&found()?)).map(|cfg| PathBuf::from(cfg.library.folder))
}

fn needs_admin(dir: &Path) -> bool {
    !is_elevated() && updater::needs_admin(dir)
}

/// For a NoxClip in a folder like Program Files this program starts once more,
/// as administrator, and does the same there. False if that is not needed, or
/// the answer to Windows was no. Never as somebody else: Setup would then see
/// the settings and shortcuts of that account.
pub fn goes_on_as_admin() -> bool {
    if !can_be_admin() || !found().is_some_and(|target| needs_admin(&target.path())) {
        return false;
    }
    let args: Vec<String> = std::env::args().skip(1).map(|arg| format!("\"{arg}\"")).collect();
    std::env::current_exe().is_ok_and(|me| start_as_admin(&me, &args.join(" ")))
}

/// Installs, updates or repairs. `newer` is a release that is newer than what
/// is in this Setup; it is downloaded and used instead. `progress` goes from 0
/// to 100. When it fails, the recorder that was closed for it runs again.
///
/// The recorder runs afterwards if it did before; `start`: in any case.
/// `force`: a NoxClip that runs is ended without a question.
pub fn install(to: &Target, newer: Option<&ReleaseInfo>, progress: &AtomicU32, start: bool, force: bool) -> Result<(), String> {
    let recorder = to.path().join(RECORDER_EXE);
    let ran = !self_update::running_from(&recorder).is_empty();
    let result = put_everything(to, newer, progress, start || ran, force);
    if let Err(why) = &result {
        rewarp::log::error("installer", why);
        if ran && recorder.exists() && self_update::running_from(&recorder).is_empty() {
            start_recorder(&recorder);
        }
    }
    result
}

/// Opens the NoxClip that was just installed, for when Setup is closed.
pub fn open(to: &Target) {
    let recorder = to.path().join(RECORDER_EXE);
    if self_update::running_from(&recorder).is_empty() {
        start_recorder(&recorder);
    }
    start_normally(&to.path().join(APP_EXE));
}

/// The task that old versions left starts it as administrator once more, which
/// it needs to remove that task. It then goes on without.
fn start_recorder(exe: &Path) {
    if !start_task_for(STARTUP_NAME, exe) {
        start_normally(exe);
    }
}

/// Never as administrator, even if this program runs as one.
fn start_normally(exe: &Path) {
    // Only one NoxClip runs at a time, and that is not the one of a check.
    if scripted::var("REWARP_DEV_NAME").is_some() || is_elevated() && start_as_user(exe) {
        return;
    }
    if let Err(why) = Command::new(exe).current_dir(exe.parent().unwrap_or(Path::new(""))).spawn() {
        rewarp::log::warn("installer", &format!("{} could not be started: {why}", exe.display()));
    }
}

/// The programs to put in place, and their version.
fn programs(there: Option<&str>, newer: Option<&ReleaseInfo>) -> Result<(Vec<u8>, Vec<u8>, String), String> {
    if let Some(release) = newer {
        let (app, recorder) = updater::fetch_programs(release)?;
        return Ok((app, recorder, release.version.clone()));
    }
    if APP.is_empty() || RECORDER.is_empty() {
        return Err("This Setup is damaged. Download it again.".to_owned());
    }
    let ours = rewarp::fork::version();
    if there.is_some_and(|there| updater::is_newer_build(there, &ours)) {
        return Err("The installed NoxClip is newer than this Setup. Connect to the internet and open Setup again.".to_owned());
    }
    Ok((APP.to_vec(), RECORDER.to_vec(), ours))
}

/// Ends the NoxClip in `dir`, with admin rights if it has them.
pub fn force_quit(dir: &Path) -> Result<(), String> {
    if self_update::force_close(dir) {
        return Ok(());
    }
    let asked = can_be_admin()
        && std::env::current_exe().is_ok_and(|me| start_as_admin(&me, &format!("{FORCE_QUIT} --dir \"{}\"", dir.display())));
    let gone = || [APP_EXE, RECORDER_EXE].iter().all(|name| self_update::running_from(&dir.join(name)).is_empty());
    if asked && (0..100).any(|_| gone() || { sleep(Duration::from_millis(100)); false }) {
        return Ok(());
    }
    Err(self_update::STILL_OPEN.to_owned())
}

/// What the one with admin rights does.
pub fn force_quit_asked() {
    if let Some(dir) = asked_for() {
        self_update::force_close(&dir);
    }
}

fn put_everything(to: &Target, newer: Option<&ReleaseInfo>, progress: &AtomicU32, start: bool, force: bool) -> Result<(), String> {
    let step = |p| progress.store(p, Ordering::Release);
    let dir = to.dir.trim().trim_end_matches(['\\', '/']);
    if dir.is_empty() {
        return Err("Choose a folder first.".to_owned());
    }
    let (dir, existed) = (PathBuf::from(dir), to.exists());
    step(5);
    fs::create_dir_all(&dir).map_err(|e| format!("The folder could not be created: {e}"))?;
    if needs_admin(&dir) {
        return Err(ADMIN.to_owned());
    }
    step(10);
    // Before anything is closed.
    let there = to.version();
    let (new_app, new_recorder, version) = programs(there.as_deref(), newer)?;
    step(CLOSING);
    if force {
        force_quit(&dir)?;
    }
    self_update::replace(&dir, &new_app, &new_recorder)?;
    step(75);

    let (app, recorder, icon) = (dir.join(APP_EXE), dir.join(RECORDER_EXE), dir.join(ICON));
    let _ = fs::write(&icon, rewarp::app_icon::ico_bytes());
    if to.portable {
        fs::write(dir.join(PORTABLE), b"portable\n").map_err(|e| format!("{PORTABLE} could not be written: {e}"))?;
        let _ = fs::create_dir_all(dir.join("data"));
    } else {
        put_setup(&dir);
        let repairs = existed && there.as_deref() == Some(version.as_str());
        for (link, place) in shortcuts() {
            // An update does not bring back a shortcut someone removed; a
            // repair does for the Start menu, where nobody misses it by choice.
            let wanted = match place {
                Place::Desktop if existed => link.exists(),
                Place::Desktop => to.desktop,
                Place::StartMenu | Place::Snipping if !existed => to.start_menu,
                Place::StartMenu => link.exists() || repairs || there.is_none(),
                // Versions before had none.
                Place::Snipping => link.exists() || repairs || there.as_deref().is_none_or(|there| updater::is_newer_build(FIRST_WITH_SNIPPING, there)),
            };
            if !wanted {
                continue;
            }
            if let Err(e) = create_shortcut(&link, if place == Place::Snipping { &recorder } else { &app }, &dir, &icon, place == Place::Snipping) {
                rewarp::log::warn("installer", &format!("no shortcut at {}: {e}", link.display()));
            }
        }
        installed::register(&dir, &icon, &version);
    }
    // A portable copy would take the place of the one that is installed, and a
    // check has nothing to do in Windows' list.
    if !existed && !to.portable && scripted::var("REWARP_DEV_NAME").is_none() {
        if let Err(e) = set_start_with_windows(to.start_with_windows, &recorder) {
            rewarp::log::warn("installer", &e);
        }
    }
    step(90);
    if start {
        start_recorder(&recorder);
    }
    rewarp::log::info("installer", &format!("NoxClip {version} is in {}", dir.display()));
    step(100);
    Ok(())
}

/// This program goes beside the others, to repair and remove them.
fn put_setup(dir: &Path) {
    let Ok(me) = std::env::current_exe() else { return };
    let to = dir.join(SETUP_EXE);
    if fs::canonicalize(&me).ok() == fs::canonicalize(&to).ok() {
        return;
    }
    if let Err(e) = fs::copy(me, to) {
        rewarp::log::warn("installer", &format!("Setup was not kept: {e}"));
    }
}

/// Removes the program. Clips always stay; `keep`: so do the settings, projects
/// and backups. Gives a line about what could not be removed.
pub fn uninstall(keep: bool, progress: &AtomicU32, force: bool) -> Result<Option<&'static str>, String> {
    let step = |p| progress.store(p, Ordering::Release);
    let Some(target) = found() else {
        installed::forget();
        return Ok(None);
    };
    let dir = target.path();
    if needs_admin(&dir) {
        return Err(ADMIN.to_owned());
    }
    step(CLOSING);
    if force {
        force_quit(&dir)?;
    }
    self_update::close(&dir)?;
    let (app, recorder) = (dir.join(APP_EXE), dir.join(RECORDER_EXE));
    // It may ask about unsaved work.
    let asked = Instant::now();
    while !self_update::running_from(&app).is_empty() {
        if asked.elapsed() > Duration::from_secs(40) {
            return Err(self_update::STILL_OPEN.to_owned());
        }
        sleep(Duration::from_millis(100));
    }
    step(60);
    // A check has not installed it, so it is not its to remove.
    let ours = scripted::var("REWARP_DEV_NAME").is_none() && !target.portable;
    let mut left = None;
    if ours {
        let _ = set_start_with_windows(false, &recorder);
        rewarp::screenshot::app::withdraw(&recorder);
        if stats::helper::is_there() && stats::helper::remove().is_err() {
            left = Some("The overlay helper is still there. Open Setup again to remove it.");
        }
    }
    step(65);
    for exe in [&app, &recorder] {
        remove_patiently(exe).map_err(|e| format!("{} could not be removed: {e}", exe.file_name().unwrap_or_default().to_string_lossy()))?;
    }
    if !target.portable {
        for (link, _) in shortcuts() {
            let _ = fs::remove_file(link);
        }
        installed::forget();
    }
    if !keep {
        forget_everything(&data_dir(&target));
    }
    step(85);
    let _ = fs::remove_file(dir.join(ICON));
    remove_replaced(&dir);
    if !(keep && target.portable) {
        let _ = fs::remove_file(dir.join(PORTABLE));
    }
    // This may be the program that runs right now. Windows does not delete
    // that, but lets it move to where leftovers get cleaned up.
    let setup = dir.join(SETUP_EXE);
    if fs::remove_file(&setup).is_err() {
        let _ = fs::rename(&setup, std::env::temp_dir().join(format!("NoxClip-Setup-{}.old.exe", std::process::id())));
    }
    // Only goes if nothing else is in it.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let _ = fs::remove_dir(&dir);
    step(100);
    Ok(left)
}

/// Settings, projects and the list of clips, and the backups beside the clips.
fn forget_everything(data: &Path) {
    // Only a folder that is certainly NoxClip's.
    if !AppConfig::exists_in(data) {
        return;
    }
    let clips = PathBuf::from(AppConfig::load_from_dir(data).library.folder);
    if clips.is_absolute() {
        rewarp::backup::delete_all(&clips);
    }
    // Clips kept in there, against all advice, stay.
    if !rewarp::library::is_inside(data, &clips) {
        let _ = fs::remove_dir_all(data);
    }
}

/// A file that is gone already is fine.
fn remove_patiently(path: &Path) -> io::Result<()> {
    for _ in 0..15 {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => sleep(Duration::from_millis(200)),
            _ => return Ok(()),
        }
    }
    fs::remove_file(path)
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Desktop,
    StartMenu,
    /// Of the snipping tool, in the Start menu too.
    Snipping,
}

fn shortcuts() -> Vec<(PathBuf, Place)> {
    let file = format!("{}.lnk", installed::name());
    let desktop = desktop().map(|dir| (dir.join(&file), Place::Desktop));
    let start = env_dir("APPDATA").map(|d| (d.join(r"Microsoft\Windows\Start Menu\Programs").join(&file), Place::StartMenu));
    let snipping = start.as_ref().map(|(link, _)| (link.with_file_name(format!("{} Snipping Tool.lnk", installed::name())), Place::Snipping));
    desktop.into_iter().chain(start).chain(snipping).collect()
}

/// OneDrive can have it somewhere else than in the folder of the user.
fn desktop() -> Option<PathBuf> {
    // SAFETY: Windows gives a text that we copy and free.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from)
    }
}

/// `snipping`: for the snipping tool, which Windows then knows by its own name.
fn create_shortcut(link: &Path, exe: &Path, dir: &Path, icon: &Path, snipping: bool) -> windows::core::Result<()> {
    if let Some(folder) = link.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let wide = |p: &Path| to_wide_null(&p.to_string_lossy());
    let _com = rewarp::mf::Com::start();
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

    fn test_folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("noxclip-setup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_there_is_to_do() {
        let task = |exists, there| Task::with(exists, there, "2.5.5-noxclip.3");
        assert_eq!(task(false, None), Task::Install);
        assert_eq!(task(false, Some("2.5.5-noxclip.3")), Task::Install, "the entry is all that is left");
        assert_eq!(task(true, Some("2.5.5-noxclip.2")), Task::Update);
        assert_eq!(task(true, Some("2.5.4-noxclip.9")), Task::Update);
        assert_eq!(task(true, Some("2.5.5-noxclip.3")), Task::Repair);
        assert_eq!(task(true, Some("2.5.6-noxclip.1")), Task::Repair);
        assert_eq!(task(true, None), Task::Update, "it was put there by hand");
    }

    #[test]
    fn a_repair_never_goes_back_to_an_older_version() {
        // Test builds have no programs in them, which is found out first.
        let why = programs(Some("99.0.0-noxclip.1"), None).unwrap_err();
        assert!(why.contains(if APP.is_empty() { "damaged" } else { "newer" }), "{why}");
    }

    #[test]
    fn one_program_that_is_missing_can_be_repaired() {
        let dir = test_folder("half");
        assert!(!Target::at(&dir).exists());
        fs::write(dir.join(RECORDER_EXE), "x").unwrap();
        assert!(Target::at(&dir).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_folder_with_settings_is_forgotten() {
        let dir = test_folder("data");
        fs::write(dir.join("something.txt"), "of somebody").unwrap();
        forget_everything(&dir);
        assert!(dir.join("something.txt").exists());

        let mut cfg = AppConfig::default();
        cfg.library.folder = dir.join("clips").to_string_lossy().into_owned();
        cfg.save_to_dir(&dir).unwrap();
        forget_everything(&dir);
        assert!(dir.exists(), "the clips are in there");

        cfg.library.folder = std::env::temp_dir().join("noxclip-setup-no-clips").to_string_lossy().into_owned();
        cfg.save_to_dir(&dir).unwrap();
        forget_everything(&dir);
        assert!(!dir.exists());
    }

    #[test]
    fn a_shortcut_is_made() {
        let dir = test_folder("link");
        let link = dir.join("NoxClip.lnk");
        create_shortcut(&link, &dir.join(APP_EXE), &dir, &dir.join(ICON), false).unwrap();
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
