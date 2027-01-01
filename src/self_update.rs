//! Puts a new version in the place of the old one. The new `noxclip.exe` does
//! it: the old one downloads it, starts it with [`ARG`] and ends. It closes the
//! recorder, swaps both programs and opens the window again.
//!
//! The parts that close and swap come from the installer of the original.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND};

use crate::game_detector::{end_ids, program_path, running_ids};
use crate::ipc::{send_request, Reply, Request, RECORDER_EXE};
use crate::{log, win_ffi};

/// Followed by the folder NoxClip is in.
pub const ARG: &str = "--install";
pub const APP_EXE: &str = "noxclip.exe";

const RECORDING: &str = "A recording is running. Stop it first, then try again.";
const PHOTO: &str = "The screenshot editor is open. Close it first, then try again.";
const STILL_RUNS: &str = "The recorder does not close. Quit it from the tray icon, then try again.";
pub const STILL_OPEN: &str = "NoxClip is still open. Close it, then try again.";

/// Whether something failed only because NoxClip runs. [`force_close`] helps.
pub fn is_in_use(why: &str) -> bool {
    [RECORDING, PHOTO, STILL_RUNS, STILL_OPEN].contains(&why)
}

/// Where the new recorder waits, beside the new `noxclip.exe`.
pub fn recorder_beside(app: &Path) -> PathBuf {
    let name = app.file_stem().unwrap_or_default().to_string_lossy();
    app.with_file_name(format!("{name}-recorder.exe"))
}

/// Updates the NoxClip in `dir` and opens it. When that fails, the old one is
/// opened, and the user is told why.
pub fn run(dir: &Path) {
    let result = update(dir);
    match &result {
        Ok(()) => {
            log::info("updater", &format!("now {}", crate::fork::version()));
            crate::installed::add_snipping(dir);
        }
        Err(why) => log::error("updater", why),
    }
    // The recorder first: the replay should not wait for the window. One that
    // still runs keeps the second away.
    for exe in [RECORDER_EXE, APP_EXE] {
        if let Err(why) = Command::new(dir.join(exe)).current_dir(dir).spawn() {
            log::error("updater", &format!("{exe} could not be started: {why}"));
        }
    }
    if let Err(why) = result {
        let text = win_ffi::to_wide_null(&format!("NoxClip was not updated. {why}"));
        // SAFETY: the text ends with a zero and outlives the call.
        unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("NoxClip"), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND) };
    }
}

fn update(dir: &Path) -> Result<(), String> {
    let (app, recorder) = (dir.join(APP_EXE), dir.join(RECORDER_EXE));
    if !app.is_file() || !recorder.is_file() {
        return Err("It is not in its folder any more.".to_owned());
    }
    // Before anything is closed.
    let read = |path: &Path| fs::read(path).map_err(|why| format!("The new version could not be read: {why}"));
    let me = std::env::current_exe().map_err(|why| why.to_string())?;
    let (new_app, new_recorder) = (read(&me)?, read(&recorder_beside(&me))?);
    replace(dir, &new_app, &new_recorder)
}

/// Closes the NoxClip in `dir`, if it runs, and puts these programs there.
pub fn replace(dir: &Path, new_app: &[u8], new_recorder: &[u8]) -> Result<(), String> {
    close(dir)?;
    remove_replaced(dir);
    put_in_place(&[(&dir.join(APP_EXE), new_app), (&dir.join(RECORDER_EXE), new_recorder)])
}

/// Ends the recorder in `dir` without losing anything, and asks the window to
/// close. Does nothing if neither runs.
pub fn close(dir: &Path) -> Result<(), String> {
    let (app, recorder) = (dir.join(APP_EXE), dir.join(RECORDER_EXE));
    if running_from(&app).is_empty() && running_from(&recorder).is_empty() {
        return Ok(());
    }
    if crate::photo::window_is_open() {
        return Err(PHOTO.to_owned());
    }
    // A scripted run stays away from the window of the user.
    let close_window = || if !crate::scripted::alone() { win_ffi::quit_window() };
    let runs = || running_from(&recorder);
    end_recorder(send_request, &runs, &close_window, Duration::from_millis(100))?;
    // The snipping tool is the same program, but answers no requests.
    for _ in 0..50 {
        if runs().is_empty() || crate::scripted::alone() {
            break;
        }
        crate::screenshot::app::close_tool();
        sleep(Duration::from_millis(100));
    }
    if !runs().is_empty() {
        return Err(STILL_RUNS.to_owned());
    }
    Ok(())
}

/// Ends everything that runs from `dir` at once. What was not saved is lost;
/// only a full recording is found again at the next start. False if something
/// still runs, which then has admin rights.
pub fn force_close(dir: &Path) -> bool {
    // The window first, or it would start the recorder again.
    let files = [dir.join(APP_EXE), dir.join(RECORDER_EXE)];
    for _ in 0..10 {
        for file in &files {
            end_ids(&running_from(file));
        }
        if files.iter().all(|file| running_from(file).is_empty()) {
            return true;
        }
        sleep(Duration::from_millis(100));
    }
    false
}

/// The ids of the programs that run from this very file.
pub fn running_from(exe: &Path) -> Vec<u32> {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    let Ok(wanted) = exe.canonicalize() else { return Vec::new() };
    let mut ids = running_ids(&[&name]);
    ids.retain(|id| program_path(*id).and_then(|path| path.canonicalize().ok()).as_ref() == Some(&wanted));
    ids
}

type Ask = fn(&Request) -> Result<Reply, String>;
/// Closes the recorder and the window. An open window starts a recorder that is
/// gone anew, at once, so it goes as soon as the recorder agreed to close. Up to
/// 2.1.2 the graphics driver could also crash the recorder while it closed, and
/// a crashed one starts again. So there is a second look, or the new one would
/// be in the way of the update.
///
/// `runs`: the ids of the recorders that run.
fn end_recorder(ask: Ask, runs: &dyn Fn() -> Vec<u32>, close_window: &dyn Fn(), step: Duration) -> Result<(), String> {
    /// It saves what it is working on first, for 2 minutes at most.
    const SAVES_FOR: usize = 1300;
    const ROUNDS: usize = 3;
    /// Until one that crashed answers again.
    const COMES_BACK: u32 = 25;
    for _ in 0..ROUNDS {
        let mut asked = runs();
        match ask(&Request::Quit) {
            Ok(answer) if !answer.ok => return Err(RECORDING.to_owned()),
            Ok(_) => close_window(),
            // Not running.
            Err(_) => {
                close_window();
                return Ok(());
            }
        }
        if asked.is_empty() {
            // It started after the first look.
            asked = runs();
        }
        // It stops answering long before it is done. Another one saves nothing.
        for _ in 0..SAVES_FOR {
            if !runs().iter().any(|id| asked.contains(id)) {
                break;
            }
            sleep(step);
        }
        let answers = || ask(&Request::State).is_ok();
        let back = (0..COMES_BACK).any(|_| {
            sleep(step);
            answers()
        });
        if !back {
            return Ok(());
        }
    }
    Ok(())
}

/// Puts program files in place: all of them, or none. The new ones are written
/// whole beside the old ones before those are touched, so a full disk or a
/// power cut leaves the NoxClip that was there.
fn put_in_place(files: &[(&Path, &[u8])]) -> Result<(), String> {
    let result = write_new(files).and_then(|()| swap_all(files));
    for (exe, _) in files {
        let _ = fs::remove_file(new_name(exe));
    }
    result.map_err(|(exe, e)| {
        let name = exe.file_name().unwrap_or_default().to_string_lossy().into_owned();
        format!("{name} could not be replaced: {e}")
    })
}

type Failed = (PathBuf, io::Error);

fn new_name(exe: &Path) -> PathBuf {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    exe.with_file_name(format!("{name}.new"))
}

fn write_new(files: &[(&Path, &[u8])]) -> Result<(), Failed> {
    for (exe, data) in files {
        let written = fs::File::create(new_name(exe)).and_then(|mut file| {
            io::Write::write_all(&mut file, data)?;
            file.sync_all()
        });
        written.map_err(|e| (exe.to_path_buf(), e))?;
    }
    Ok(())
}

fn swap_all(files: &[(&Path, &[u8])]) -> Result<(), Failed> {
    let mut done: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    for (exe, _) in files {
        match swap_in(exe) {
            Ok(away) => done.push((exe, away)),
            Err(e) => {
                for (exe, away) in done.iter().rev() {
                    take_back(exe, away.as_deref());
                }
                return Err((exe.to_path_buf(), e));
            }
        }
    }
    // One that still runs is removed later.
    for away in done.into_iter().filter_map(|(_, away)| away) {
        let _ = fs::remove_file(away);
    }
    Ok(())
}

/// Puts the old file back in the place of the new one. When it cannot be, the
/// new one stays: a program of either version is better than none.
fn take_back(exe: &Path, away: Option<&Path>) {
    let Some(away) = away else {
        let _ = fs::remove_file(exe);
        return;
    };
    let new = new_name(exe);
    if move_patiently(exe, &new).is_ok() && move_patiently(away, exe).is_err() && fs::copy(away, exe).is_err() {
        let _ = move_patiently(&new, exe);
    }
}

const REPLACED: &str = ".replaced";

/// Where an update puts a program file that still runs.
fn replaced_name(exe: &Path) -> PathBuf {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    (0..).map(|n| exe.with_file_name(format!("{name}.{n}{REPLACED}"))).find(|p| !p.exists()).unwrap_or_default()
}

/// Removes those that no longer run.
pub fn remove_replaced(dir: &Path) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().ends_with(REPLACED) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Gives the new file its name. Returns where the old one is now, if there was
/// one. Windows lets a program that runs change its name, but not its content.
/// That helps with a window that runs as administrator and so cannot be closed
/// from here: it goes on until it is closed.
fn swap_in(exe: &Path) -> io::Result<Option<PathBuf>> {
    let away = exe.exists().then(|| replaced_name(exe));
    if let Some(away) = &away {
        move_patiently(exe, away)?;
    }
    if let Err(e) = move_patiently(&new_name(exe), exe) {
        if let Some(away) = &away {
            if move_patiently(away, exe).is_err() {
                let _ = fs::copy(away, exe);
            }
        }
        return Err(e);
    }
    Ok(away)
}

fn move_patiently(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..4 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        sleep(Duration::from_millis(150));
    }
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win_ffi::system_exe;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;

    const NO_WINDOW: u32 = 0x0800_0000;

    #[test]
    fn a_folder_without_noxclip_is_left_alone() {
        let dir = test_folder("elsewhere");
        fs::write(dir.join(APP_EXE), "only the window").unwrap();
        assert!(update(&dir).is_err());
        assert_eq!(fs::read(dir.join(APP_EXE)).unwrap(), b"only the window");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_runs_from_the_folder_can_be_ended() {
        let (dir, other) = (test_folder("forced"), test_folder("not-forced"));
        let run = |exe: PathBuf| {
            fs::copy(system_exe("ping.exe"), &exe).unwrap();
            Command::new(exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap()
        };
        let mut ours = [run(dir.join(APP_EXE)), run(dir.join(RECORDER_EXE))];
        let mut stranger = run(other.join(RECORDER_EXE));
        assert!(ours.iter_mut().all(|p| p.try_wait().unwrap().is_none()));
        assert!(force_close(&dir));
        assert!(ours.iter_mut().all(|p| p.try_wait().unwrap().is_some()));
        assert!(stranger.try_wait().unwrap().is_none(), "one from elsewhere goes on");
        assert!(force_close(&dir), "nothing runs any more");
        let _ = stranger.kill();
        let _ = stranger.wait();
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn only_programs_from_that_file_count() {
        let me = std::env::current_exe().unwrap();
        assert!(running_from(&me).contains(&std::process::id()));
        assert!(running_from(&Path::new(r"C:\nowhere").join(me.file_name().unwrap())).is_empty());
    }

    /// A recorder that crashes while closing, and is back after a moment.
    #[test]
    fn a_recorder_that_comes_back_is_closed_again() {
        use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::SeqCst};
        static ASKED_TO_CLOSE: AtomicU32 = AtomicU32::new(0);
        static GONE_FOR: AtomicI32 = AtomicI32::new(0);
        fn ask(request: &Request) -> Result<Reply, String> {
            if matches!(request, Request::Quit) {
                let first = ASKED_TO_CLOSE.fetch_add(1, SeqCst) == 0;
                GONE_FOR.store(if first { 5 } else { i32::MAX }, SeqCst);
                return Ok(Reply::ok("closing"));
            }
            if GONE_FOR.fetch_sub(1, SeqCst) > 0 {
                return Err("not there".to_owned());
            }
            Ok(Reply::ok("here"))
        }
        assert!(end_recorder(ask, &Vec::new, &|| (), Duration::ZERO).is_ok());
        assert_eq!(ASKED_TO_CLOSE.load(SeqCst), 2);
        assert!(GONE_FOR.load(SeqCst) > 0);
    }

    /// It no longer answers, but still writes a clip.
    #[test]
    fn a_recorder_that_saves_is_waited_for() {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        static SAVES_FOR: AtomicU32 = AtomicU32::new(400);
        fn ask(request: &Request) -> Result<Reply, String> {
            match request {
                Request::Quit => Ok(Reply::ok("closing")),
                _ => Err("not there".to_owned()),
            }
        }
        let saves = || if SAVES_FOR.fetch_sub(1, SeqCst) > 1 { vec![7] } else { Vec::new() };
        assert!(end_recorder(ask, &saves, &|| (), Duration::ZERO).is_ok());
        assert_eq!(SAVES_FOR.load(SeqCst), 0);
    }

    #[test]
    fn a_recorder_that_records_is_left_alone() {
        fn ask(_: &Request) -> Result<Reply, String> {
            Ok(Reply::err("Cannot shut down while a recording is in progress".to_owned()))
        }
        let window = std::cell::Cell::new(true);
        assert_eq!(end_recorder(ask, &|| vec![7], &|| window.set(false), Duration::ZERO), Err(RECORDING.to_owned()));
        assert!(window.get(), "the window stays open as well");
    }

    /// Not there at the first look, and then asked to close.
    #[test]
    fn a_recorder_that_only_just_started_is_waited_for() {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        static LOOKED: AtomicU32 = AtomicU32::new(0);
        fn ask(request: &Request) -> Result<Reply, String> {
            if matches!(request, Request::Quit) { Ok(Reply::ok("closing")) } else { Err("not there".to_owned()) }
        }
        let runs = || if (1..50).contains(&LOOKED.fetch_add(1, SeqCst)) { vec![7] } else { Vec::new() };
        assert!(end_recorder(ask, &runs, &|| (), Duration::ZERO).is_ok());
        assert!(LOOKED.load(SeqCst) > 50, "it was not waited for");
    }

    /// The open window starts the next recorder the moment the first is gone.
    #[test]
    fn a_new_recorder_is_not_taken_for_one_that_saves() {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        static RUNS: AtomicU32 = AtomicU32::new(1);
        static LOOKED: AtomicU32 = AtomicU32::new(0);
        static WINDOW: AtomicU32 = AtomicU32::new(1);
        fn ask(request: &Request) -> Result<Reply, String> {
            if RUNS.load(SeqCst) == 0 {
                return Err("not there".to_owned());
            }
            if matches!(request, Request::Quit) {
                let next = if WINDOW.load(SeqCst) == 1 { RUNS.load(SeqCst) + 1 } else { 0 };
                RUNS.store(next, SeqCst);
            }
            Ok(Reply::ok("here"))
        }
        let runs = || {
            LOOKED.fetch_add(1, SeqCst);
            Some(RUNS.load(SeqCst)).filter(|id| *id != 0).into_iter().collect()
        };
        assert!(end_recorder(ask, &runs, &|| WINDOW.store(0, SeqCst), Duration::ZERO).is_ok());
        assert_eq!((RUNS.load(SeqCst), WINDOW.load(SeqCst)), (0, 0));
        assert!(LOOKED.load(SeqCst) < 10, "it waited for the new one");
    }

    /// Its window may run as administrator, so it cannot be closed from here.
    #[test]
    fn a_program_that_runs_can_be_replaced() {
        let dir = std::env::temp_dir().join(format!("rewarp_replace_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("waits.exe");
        fs::copy(system_exe("PING.EXE"), &exe).unwrap();
        let mut runs = Command::new(&exe).args(["-n", "30", "127.0.0.1"]).creation_flags(NO_WINDOW).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(fs::write(&exe, "new").is_err());
        put_in_place(&[(&exe, b"new")]).unwrap();
        put_in_place(&[(&exe, b"newer")]).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"newer");
        remove_replaced(&dir);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "the one that runs is still there");
        runs.kill().unwrap();
        runs.wait().unwrap();
        for _ in 0..20 {
            remove_replaced(&dir);
            if fs::read_dir(&dir).unwrap().count() == 1 {
                break;
            }
            sleep(Duration::from_millis(100));
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    fn test_folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rewarp_{name}_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn without_the_old_program_the_new_one_stays() {
        let dir = test_folder("take-back");
        let (app, away) = (dir.join("app.exe"), dir.join("app.exe.replaced"));
        fs::write(&app, "new").unwrap();
        take_back(&app, Some(&away));
        assert_eq!(fs::read(&app).unwrap(), b"new");
        fs::write(&away, "old").unwrap();
        take_back(&app, Some(&away));
        assert_eq!(fs::read(&app).unwrap(), b"old");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_update_leaves_both_old_programs() {
        let dir = test_folder("rollback");
        let (app, recorder) = (dir.join("app.exe"), dir.join("recorder.exe"));
        fs::write(&app, "old app").unwrap();
        fs::write(&recorder, "old recorder").unwrap();
        let both: [(&Path, &[u8]); 2] = [(&app, b"new app"), (&recorder, b"new recorder")];
        let as_before = || {
            assert_eq!(fs::read(&app).unwrap(), b"old app");
            assert_eq!(fs::read(&recorder).unwrap(), b"old recorder");
            assert_eq!(fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().path().is_file()).count(), 2);
        };

        // The second cannot be written: the first is not touched.
        fs::create_dir(new_name(&recorder)).unwrap();
        assert!(put_in_place(&both).unwrap_err().starts_with("recorder.exe could not be replaced"));
        as_before();
        fs::remove_dir(new_name(&recorder)).unwrap();

        // Both are written, but the second cannot be moved: the first goes back.
        let held = fs::File::options().read(true).share_mode(1).open(&recorder).unwrap();
        assert!(put_in_place(&both).is_err());
        as_before();
        drop(held);

        put_in_place(&both).unwrap();
        assert_eq!((fs::read(&app).unwrap(), fs::read(&recorder).unwrap()), (b"new app".to_vec(), b"new recorder".to_vec()));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
