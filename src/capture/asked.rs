//! A question to Windows, asked on a thread of its own.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread;

/// Whether a game has the screen to itself is something the taskbar is asked
/// about, and while that is busy the answer can take a second. No picture waits
/// for it.
pub(super) struct Asked {
    ask: SyncSender<()>,
    answers: Receiver<bool>,
    /// The answer is still to come.
    open: bool,
}

impl Asked {
    /// Without its thread there never is an answer.
    pub(super) fn new(question: impl Fn() -> bool + Send + 'static) -> Self {
        let (ask, asked) = sync_channel(1);
        let (answer, answers) = sync_channel(1);
        let _ = thread::Builder::new().name("asks windows".into()).spawn(move || {
            while asked.recv().is_ok() && answer.send(question()).is_ok() {}
        });
        Self { ask, answers, open: false }
    }

    /// Does nothing while the last answer is still to come.
    pub(super) fn ask(&mut self) {
        self.open = self.open || self.ask.try_send(()).is_ok();
    }

    /// Each answer once.
    pub(super) fn answer(&mut self) -> Option<bool> {
        let answer = self.answers.try_recv().ok()?;
        self.open = false;
        Some(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, Instant};

    fn wait_for(asked: &mut Asked) -> bool {
        let start = Instant::now();
        loop {
            if let Some(answer) = asked.answer() {
                return answer;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no answer");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn nobody_waits_for_a_slow_answer() {
        let (go, wait) = mpsc::channel::<()>();
        let count = Arc::new(AtomicU32::new(0));
        let counted = count.clone();
        let mut asked = Asked::new(move || {
            let _ = wait.recv();
            counted.fetch_add(1, Ordering::SeqCst) == 0
        });
        assert_eq!(asked.answer(), None, "nothing was asked");
        for _ in 0..5 {
            asked.ask();
            assert_eq!(asked.answer(), None);
        }
        go.send(()).unwrap();
        assert!(wait_for(&mut asked));
        assert_eq!(asked.answer(), None, "each answer once");
        // Asked five times, answered once: then the next one.
        asked.ask();
        go.send(()).unwrap();
        assert!(!wait_for(&mut asked));
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn its_thread_ends_with_it() {
        let (alive, over) = mpsc::channel::<()>();
        let mut asked = Asked::new(move || alive.send(()).is_ok());
        asked.ask();
        assert!(wait_for(&mut asked));
        assert!(over.recv().is_ok());
        drop(asked);
        assert_eq!(over.recv_timeout(Duration::from_secs(20)), Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
