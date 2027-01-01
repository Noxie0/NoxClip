//! Lets OpenGL games be recorded in full screen on NVIDIA cards, see
//! `rewarp::nvidia_opengl`. Done once by itself, and the user is told. The driver
//! takes a moment to answer, so it is asked on another thread.

use std::sync::mpsc::{channel, Receiver};
use std::thread;

use rewarp::nvidia_opengl::{self, AUTO, LAYERED};

use super::RewarpUiState;

/// What the driver said.
struct Answer {
    before: Option<u32>,
    /// `None`: nothing was to be changed.
    changed: Option<Result<u32, String>>,
    by_itself: bool,
}

#[derive(Default)]
pub struct OpenGl {
    asked: bool,
    answer: Option<Receiver<Answer>>,
    /// Whether the driver has it that way. `None` without an NVIDIA card.
    pub on: Option<bool>,
    /// It was changed just now, and the user has to hear of it.
    pub tell: bool,
}

impl RewarpUiState {
    /// Once a frame.
    pub fn poll_opengl(&mut self, now_secs: f64) {
        // Tests and scripted runs leave the driver alone.
        if !self.opengl.asked && self.link.answered && !self.only_photo && !cfg!(test) && !rewarp::scripted::alone() {
            self.opengl.asked = true;
            let first = !self.snapshot.config.app.opengl_done;
            self.ask_driver(move |now| (first && now != LAYERED).then_some(LAYERED), true);
        }
        let Some(answer) = self.opengl.answer.as_ref().and_then(|answer| answer.try_recv().ok()) else { return };
        self.opengl.answer = None;
        self.take_opengl(answer, now_secs);
    }

    fn ask_driver(&mut self, wanted: impl FnOnce(u32) -> Option<u32> + Send + 'static, by_itself: bool) {
        let (tx, rx) = channel();
        let waker = self.waker.clone();
        self.opengl.answer = Some(rx);
        thread::spawn(move || {
            // A new driver may have forgotten it.
            if by_itself {
                nvidia_opengl::keep_own_windows_out();
            }
            let before = nvidia_opengl::read();
            let changed = before.and_then(wanted).map(|value| nvidia_opengl::write(value).map(|()| value));
            let _ = tx.send(Answer { before, changed, by_itself });
            waker.wake();
        });
    }

    fn take_opengl(&mut self, answer: Answer, now_secs: f64) {
        // Another card may be put in later, so without one nothing is noted.
        let Some(before) = answer.before else { return };
        self.opengl.on = Some(before == LAYERED);
        let app = &mut self.snapshot.config.app;
        let own_is_new = !std::mem::replace(&mut app.opengl_own, true);
        match answer.changed {
            None if app.opengl_done && !own_is_new => return,
            None => {}
            Some(Ok(value)) => {
                rewarp::log::info("nvidia", &format!("OpenGL present method changed from {before} to {value}"));
                self.opengl.on = Some(value == LAYERED);
                self.opengl.tell = answer.by_itself;
                app.opengl_before = if value == LAYERED { i64::from(before) } else { -1 };
            }
            Some(Err(why)) => {
                rewarp::log::warn("nvidia", &format!("the OpenGL present method was not changed: {why}"));
                if !answer.by_itself {
                    self.show_banner("Could not change the NVIDIA setting", now_secs);
                }
                return;
            }
        }
        self.snapshot.config.app.opengl_done = true;
        self.push_config_update(now_secs);
    }

    /// The user wants it so, or as it was before.
    pub fn set_opengl(&mut self, on: bool) {
        let before = u32::try_from(self.snapshot.config.app.opengl_before).unwrap_or(AUTO);
        self.opengl.on = Some(on);
        self.ask_driver(move |_| Some(if on { LAYERED } else { before }), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(state: &mut RewarpUiState, before: Option<u32>, changed: Option<u32>, by_itself: bool) {
        state.take_opengl(Answer { before, changed: changed.map(Ok), by_itself }, 0.0);
    }

    #[test]
    fn it_is_done_once_and_told() {
        let mut state = RewarpUiState::for_tests();
        after(&mut state, None, None, true);
        assert!(!state.snapshot.config.app.opengl_done && state.opengl.on.is_none(), "no NVIDIA card");

        after(&mut state, Some(AUTO), Some(LAYERED), true);
        let app = &state.snapshot.config.app;
        assert_eq!((app.opengl_done, app.opengl_before, app.opengl_own), (true, 2, true));
        assert!(state.opengl.tell && state.opengl.on == Some(true));

        // Changed back by the user: it stays so.
        after(&mut state, Some(LAYERED), Some(AUTO), false);
        let app = &state.snapshot.config.app;
        assert_eq!((app.opengl_done, app.opengl_before, state.opengl.on), (true, -1, Some(false)));
    }

    #[test]
    fn nothing_is_said_when_it_was_that_way() {
        let mut state = RewarpUiState::for_tests();
        after(&mut state, Some(LAYERED), None, true);
        let app = &state.snapshot.config.app;
        assert_eq!((app.opengl_done, app.opengl_before, state.opengl.tell), (true, -1, false));
    }
}
