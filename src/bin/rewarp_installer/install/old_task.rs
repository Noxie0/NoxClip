//! Up to 2.5.1 a task in Windows started the recorder as administrator. Only an
//! administrator may remove it, so Setup asks Windows for that once.

use rewarp::library::rights::let_user_change;
use rewarp::win_ffi::{has_task_for, remove_task_of, STARTUP_NAME};

use super::*;

/// Followed by the folder of Rewarp: this program then only removes the old
/// task of the recorder in there, and shows nothing.
pub const REMOVE_OLD_TASK: &str = "--remove-old-task";

/// Without asking, as far as Windows allows it.
pub(super) fn remove_here(dir: &Path) {
    remove_task_of(STARTUP_NAME, &dir.join(RECORDER_EXE));
}

/// Removes the task, if there is one. After a no the recorder goes on as
/// before, and the next update asks again.
pub(super) fn remove(dir: &Path) {
    let left = || has_task_for(STARTUP_NAME, &dir.join(RECORDER_EXE));
    if !left() {
        return;
    }
    if is_elevated() {
        return finish(dir);
    }
    // As somebody else it would look at the settings of that account.
    let asked = can_be_admin()
        && std::env::current_exe().is_ok_and(|me| start_as_admin(&me, &format!("{REMOVE_OLD_TASK} \"{}\"", dir.display())));
    // It goes last, after the clips.
    if !asked || !(0..100).any(|_| {
        sleep(Duration::from_millis(100));
        !left()
    }) {
        rewarp::log::warn("installer", "the old startup task is still there");
    }
}

/// As administrator. Takes what this program was started with.
pub fn remove_asked(args: impl Iterator<Item = String>) {
    if let Some(dir) = args.skip_while(|a| !a.eq_ignore_ascii_case(REMOVE_OLD_TASK)).nth(1) {
        finish(Path::new(&dir));
    }
}

/// Clips from back then belong to the administrators too.
fn finish(dir: &Path) {
    if let Some(cfg) = settings_in(&data_dir(&Target::at(dir))) {
        let_user_change(Path::new(&cfg.library.folder));
    }
    remove_here(dir);
}
