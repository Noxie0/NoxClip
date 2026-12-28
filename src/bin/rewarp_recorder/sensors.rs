//! What the helper with admin rights measures, for the overlay and benchmarks.
//! It runs as long as one of these is there.

use std::time::{Duration, Instant};

use rewarp::stats::helper;
use rewarp::stats::link::{Board, Sensors, Wanted};

/// Between two tries to start the helper.
pub(super) const HELPER_EVERY: Duration = Duration::from_secs(15);

pub(super) struct Helper {
    board: Option<Board>,
    _wanted: Option<Wanted>,
    asked: Option<Instant>,
}

impl Helper {
    pub(super) fn wanted() -> Self {
        Self { board: None, _wanted: Wanted::new(), asked: None }
    }

    pub(super) fn sensors(&mut self) -> Option<Sensors> {
        self.read(Board::read)
    }

    /// When the last pictures of a program came, see `Frames::times`.
    pub(super) fn times_of(&mut self, pid: u32) -> Option<Vec<u32>> {
        self.read(|board| board.times_of(pid))
    }

    /// `None` while no helper measures. Then it is started now and then.
    fn read<T>(&mut self, what: impl Fn(&Board) -> Option<T>) -> Option<T> {
        if self.board.is_none() {
            self.board = Board::open();
        }
        if let Some(found) = self.board.as_ref().and_then(what) {
            return Some(found);
        }
        self.board = None;
        if self.asked.is_none_or(|at| at.elapsed() >= HELPER_EVERY) {
            self.asked = Some(Instant::now());
            if helper::stand() == helper::Stand::Ready && !helper::start() {
                rewarp::log::warn("sensors", "the helper for the frame rate does not start");
            }
        }
        None
    }
}
