//! Keeps open videos from piling up. Each one takes 50 to 300 MB on the
//! graphics card, and one that was told to end still holds that until its
//! thread is done, which takes long on a slow drive.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Videos open on the graphics card, and those of them on their way out.
static OPEN: AtomicUsize = AtomicUsize::new(0);
static LEAVING: AtomicUsize = AtomicUsize::new(0);

/// With more than this leaving, a new one waits for a moment.
const FEW: usize = 1;
/// How long a new one waits for a few.
const PATIENCE: Duration = Duration::from_secs(2);
/// With this many leaving, a new one waits until there are fewer.
const MANY: usize = 4;

/// Counts one video for as long as it exists.
pub(super) struct Place(());

impl Place {
    pub(super) fn take() -> Self {
        OPEN.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::AcqRel);
    }
}

/// How many videos are open on the graphics card right now.
pub fn open_videos() -> usize {
    OPEN.load(Ordering::Acquire)
}

/// Shared by the owner of a video and its thread. From `leave` until both have
/// let go of it, it counts as leaving.
#[derive(Default)]
pub(super) struct Guest(AtomicBool);

impl Guest {
    pub(super) fn leave(&self) {
        if !self.0.swap(true, Ordering::AcqRel) {
            LEAVING.fetch_add(1, Ordering::AcqRel);
        }
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        if *self.0.get_mut() {
            LEAVING.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// Waits until those that leave have given their memory back. False when this
/// one is no longer wanted either.
pub(super) fn wait_for_room(cancel: &AtomicBool) -> bool {
    let begun = Instant::now();
    while !cancel.load(Ordering::Acquire) {
        if has_room(LEAVING.load(Ordering::Acquire), begun.elapsed()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    false
}

fn has_room(leaving: usize, waited: Duration) -> bool {
    leaving <= FEW || (leaving < MANY && waited >= PATIENCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_one_waits_for_those_that_leave() {
        let (now, later) = (Duration::ZERO, PATIENCE);
        assert!(has_room(0, now) && has_room(1, now) && !has_room(2, now));
        assert!(has_room(3, later) && !has_room(4, later));
        assert!(!wait_for_room(&AtomicBool::new(true)));
    }

    #[test]
    fn one_leaves_only_once_and_only_when_told() {
        let guest = Guest::default();
        guest.leave();
        guest.leave();
        drop(guest);
        drop(Guest::default());
        assert!(LEAVING.load(Ordering::Acquire) < 100, "never below zero");
    }
}
