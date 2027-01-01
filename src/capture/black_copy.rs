//! Notices that the copy of a full screen game is black: the driver keeps the
//! picture of some OpenGL games from Windows.

use std::sync::atomic::{AtomicBool, Ordering};

/// So many black pictures of a full screen game in a row are no loading screen.
const BLACK_FOR: u32 = 100;

static COPY_IS_BLACK: AtomicBool = AtomicBool::new(false);

/// Whether a game has the screen to itself and its copy has been black for ten
/// seconds: the driver keeps the picture from Windows.
pub fn copy_is_black() -> bool {
    COPY_IS_BLACK.load(Ordering::Relaxed)
}

/// Counts black pictures. A single good one in between does not end it: every
/// second or so one gets through.
#[derive(Default)]
pub(super) struct BlackCopy(u32);

impl BlackCopy {
    pub(super) fn look(&mut self, black: bool) {
        COPY_IS_BLACK.store(self.count(black), Ordering::Relaxed);
    }

    fn count(&mut self, black: bool) -> bool {
        self.0 = if black { (self.0 + 1).min(BLACK_FOR * 2) } else { self.0 / 2 };
        self.0 >= BLACK_FOR
    }
}

/// The copy is over.
impl Drop for BlackCopy {
    fn drop(&mut self) {
        COPY_IS_BLACK.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_black_copy_is_noticed_although_some_pictures_get_through() {
        let mut copy = BlackCopy::default();
        assert!(!(0..BLACK_FOR - 1).any(|_| copy.count(true)), "it may be loading");
        assert!(copy.count(true));
        let mut copy = BlackCopy::default();
        assert!((0..BLACK_FOR * 4).any(|n| copy.count(n % 60 != 59)));
        // A game that is only dark now and then, and one that is back.
        let mut copy = BlackCopy::default();
        assert!(!(0..BLACK_FOR * 10).any(|n| copy.count(n % 20 < 15)));
        let mut copy = BlackCopy(BLACK_FOR * 2);
        copy.count(false);
        assert!(!copy.count(false));
    }
}
