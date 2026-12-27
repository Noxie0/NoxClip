//! Closing the Rewarp that is running, so that its files can be replaced.

use super::*;

/// Asks the recorder and the window to close, so nothing being saved is lost.
/// Refused while a recording runs.
pub(super) fn close_rewarp() -> Result<(), String> {
    close("Rewarp", |window| is_hwnd_process_exe(window, "rewarp.exe"), send_request, || running_ids(&[RECORDER_EXE]))
}

/// The same for our Rewind, and makes sure of it: its files get other names,
/// so nothing else would notice that it still runs. Only the one in `dir`:
/// BioBuch's has the same names.
pub(super) fn close_old(dir: &Path) -> Result<(), String> {
    let runs = || running_ids_in(dir, &[old_name::RECORDER_EXE, old_name::FIRST_RECORDER_EXE]);
    let is_ours = |window| is_hwnd_process_exe(window, old_name::APP_EXE) && is_hwnd_process_in(window, dir);
    close(old_name::NAME, is_ours, send_request_to_old, runs)?;
    kill(dir, &[old_name::APP_EXE, old_name::RECORDER_EXE, old_name::FIRST_RECORDER_EXE]);
    Ok(())
}

pub(super) const RECORDING: &str = "A recording is running. Stop it first, then try again.";

pub(super) const PHOTO: &str = "The screenshot editor is open. Close it first, then try again.";

type Ask = fn(&Request) -> Result<rewarp::ipc::Reply, String>;

pub(super) fn close(title: &str, is_ours: impl Fn(HWND) -> bool, ask: Ask, runs: impl Fn() -> Vec<u32>) -> Result<(), String> {
    let title = to_wide_null(title);
    let close_window = || {
        // SAFETY: plain calls; the window is only asked to close.
        unsafe {
            if let Ok(window) = FindWindowW(None, PCWSTR(title.as_ptr())) {
                if is_ours(window) {
                    let _ = PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    };
    end_recorder(ask, runs, &close_window, Duration::from_millis(100))?;
    sleep(Duration::from_millis(450));
    Ok(())
}

/// Closes the recorder and the window. An open window starts a recorder that is
/// gone anew, at once, so it goes as soon as the recorder agreed to close. Up to
/// 2.1.2 the graphics driver could also crash the recorder while it closed, and
/// a crashed one starts again. So there is a second look, or the new one would
/// be in the way of the setup.
///
/// `runs`: the ids of the recorders that run.
pub(super) fn end_recorder(ask: Ask, runs: impl Fn() -> Vec<u32>, close_window: &dyn Fn(), step: Duration) -> Result<(), String> {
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

pub(super) fn kill_rewarp(dir: &Path) {
    kill(dir, &["rewarp.exe", RECORDER_EXE]);
}

/// Ends these programs in `dir`: the window, and the names of the recorder.
pub(super) fn kill(dir: &Path, programs: &[&str]) {
    let recorder_runs = || !running_ids_in(dir, &programs[1..]).is_empty();
    if running_ids_in(dir, programs).is_empty() {
        return;
    }
    end_programs_in(dir, programs);
    // Windows lists a program for a moment after its end.
    for _ in 0..10 {
        sleep(Duration::from_millis(100));
        if !recorder_runs() {
            return;
        }
    }
    // The recorder may run as administrator; then Windows has to ask.
    end_as_admin(dir, programs);
}

/// Followed by a folder and names: this program then only ends those in there,
/// and shows nothing.
pub const END_PROGRAMS: &str = "--end-programs";

pub(super) const OURS: [&str; 5] =
    ["rewarp.exe", RECORDER_EXE, old_name::APP_EXE, old_name::RECORDER_EXE, old_name::FIRST_RECORDER_EXE];

/// Ends the programs named, but never one that is not ours. Takes what this
/// program was started with.
pub fn end_asked(args: impl Iterator<Item = String>) {
    let mut asked = args.skip_while(|a| !a.eq_ignore_ascii_case(END_PROGRAMS)).skip(1);
    if let Some(dir) = asked.next() {
        end_programs_in(Path::new(&dir), &ours_among(asked));
    }
}

pub(super) fn to_end(dir: &Path, programs: &[&str]) -> String {
    // An administrator may not have the same network drives.
    let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
    let mut dir = dir.to_string_lossy().into_owned();
    if dir.ends_with('\\') {
        // A single one would belong to the quotation mark.
        dir.push('\\');
    }
    format!("{END_PROGRAMS} \"{dir}\" {}", programs.join(" "))
}

pub(super) fn ours_among(names: impl Iterator<Item = String>) -> Vec<&'static str> {
    names.filter_map(|name| OURS.into_iter().find(|our| our.eq_ignore_ascii_case(&name))).collect()
}

/// Starts this program once more, as administrator, only to end the others.
pub(super) fn end_as_admin(dir: &Path, programs: &[&str]) {
    let Ok(me) = std::env::current_exe() else { return };
    if !start_as_admin(&me, &to_end(dir, programs)) {
        return;
    }
    for _ in 0..50 {
        if running_ids_in(dir, programs).is_empty() {
            break;
        }
        sleep(Duration::from_millis(100));
    }
}
