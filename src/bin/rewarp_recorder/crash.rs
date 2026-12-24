//! Starts the recorder again when all of it crashes, as a broken graphics
//! driver can make it do in the middle of a game. A crash in one of its jobs
//! is handled by `supervised`, and footage that was being recorded by
//! `recover_interrupted_recordings` at the new start.

use std::os::windows::process::CommandExt;

use super::*;

/// One that crashes sooner would most likely do so again and again. So there is
/// a pause before each new try, which gets longer after a few of them. It never
/// gives up: a driver that is being updated is back some time.
const RAN_LONG_ENOUGH: Duration = Duration::from_secs(60);
const EARLY_TRIES: u32 = 3;
const EARLY_PAUSE: Duration = Duration::from_secs(20);
const LONGEST_PAUSE: Duration = Duration::from_secs(600);
const RESTART: &str = "--restart";

/// Whether this one was started after a crash, and after how many that came
/// early, one after the other.
fn restarts(args: impl Iterator<Item = String>) -> Option<u32> {
    args.filter_map(|arg| arg.strip_prefix(RESTART).map(|n| n.trim_start_matches('=').parse().unwrap_or(0))).next()
}

/// How the next one is started.
fn next_start(ran_for: Duration, early: u32) -> String {
    if ran_for >= RAN_LONG_ENOUGH {
        return RESTART.to_owned();
    }
    format!("{RESTART}={}", early.saturating_add(1))
}

/// How long the one after so many early crashes waits.
fn pause(early: u32) -> Duration {
    let doublings = early.saturating_sub(EARLY_TRIES).min(10);
    (EARLY_PAUSE * (1 << doublings)).min(LONGEST_PAUSE)
}

/// Set when this one was started after a crash, until the user was told.
pub(super) static CAME_BACK: AtomicBool = AtomicBool::new(false);

/// True for one that was started after a crash. Waits first if that came early.
pub(super) fn was_restarted() -> bool {
    let early = restarts(std::env::args());
    if let Some(n) = early.filter(|n| *n > 0) {
        thread::sleep(pause(n));
    }
    CAME_BACK.store(early.is_some(), Ordering::Release);
    early.is_some()
}

/// Set once the recorder ends anyway: a crash on the way out is no reason to
/// start again.
pub(super) static ENDING: AtomicBool = AtomicBool::new(false);

static PROGRAM: OnceLock<(PathBuf, Instant)> = OnceLock::new();

#[link(name = "kernel32")]
extern "system" {
    fn SetUnhandledExceptionFilter(filter: unsafe extern "system" fn(*const *const u32) -> i32) -> *const std::ffi::c_void;
}

pub(super) fn restart_after_crash() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = PROGRAM.set((exe, Instant::now()));
        // SAFETY: the function given is there as long as the program.
        unsafe { SetUnhandledExceptionFilter(crashed) };
    }
}

/// What went wrong is described by a record that begins with its number.
unsafe extern "system" fn crashed(what: *const *const u32) -> i32 {
    /// Ends the program at once, without a window from Windows.
    const END: i32 = 1;
    static HANDLED: AtomicBool = AtomicBool::new(false);
    if HANDLED.swap(true, Ordering::AcqRel) {
        return END;
    }
    if let Some((exe, started)) = PROGRAM.get() {
        let ending = ENDING.load(Ordering::Acquire);
        if !ending {
            let how = next_start(started.elapsed(), restarts(std::env::args()).unwrap_or(0));
            // Waits for this one to be gone.
            const NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new(exe).arg(how).creation_flags(NO_WINDOW).spawn();
        }
        let code = if what.is_null() || (*what).is_null() { 0 } else { **what };
        // Last, and on another thread: the log may be in use by the one that crashed.
        let note = thread::spawn(move || {
            let then = if ending { "it was closing" } else { "starting again" };
            rewarp::log::error("daemon", &format!("CRASH {code:#010x}; {then}"));
        });
        let end = Instant::now() + Duration::from_millis(300);
        while !note.is_finished() && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
    }
    END
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_early_crashes_the_pauses_get_longer_but_it_never_gives_up() {
        let args = |all: &[&str]| restarts(all.iter().map(|a| (*a).to_owned()));
        assert_eq!(args(&["rewarp-recorder.exe"]), None);
        assert_eq!(args(&["rewarp-recorder.exe", "--restart"]), Some(0));
        assert_eq!(args(&["rewarp-recorder.exe", "--restart=2"]), Some(2));
        let soon = Duration::from_secs(5);
        let mut early = 0;
        let mut waited = Vec::new();
        for _ in 0..10 {
            early = args(&[&next_start(soon, early)]).unwrap();
            waited.push(pause(early).as_secs());
        }
        assert_eq!(waited, [20, 20, 20, 40, 80, 160, 320, 600, 600, 600]);
        assert_eq!(pause(u32::MAX), LONGEST_PAUSE);
        // One that ran for a while begins to count anew.
        assert_eq!(next_start(RAN_LONG_ENOUGH, early), "--restart");
    }
}
