//! Benchmarks: every frame time of a game from one press of the key to the
//! next, and how busy the PC was. Only counts while the game is in front.

use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use rewarp::audio::{play, Chime};
use rewarp::game_detector::{is_window_alive, shown_pid};
use rewarp::stats::benchmark::{self, Benchmark, Sample, Stitch, LEAST_SECS, MOST_SECS};
use rewarp::stats::{helper, Meter};
use rewarp::win_ffi::unix_now_secs;

use super::core::{hold, Core, DaemonCore};
use super::lifecycle::stopped;
use super::sensors::Helper;
use super::snip::badge::{self, Badge};
use super::stats_overlay::{is_in_front, size_of};

const LOOK_EVERY: Duration = Duration::from_millis(250);
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
/// So long in front without a single picture, and none will come.
const NOTHING_AFTER: Duration = Duration::from_secs(20);

/// Nobody went to the game for so long: it was forgotten.
const FORGOTTEN_AFTER: Duration = Duration::from_secs(10 * 60);

/// A benchmark somebody asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) game: String,
    /// Measured so far, `None` until the game is in front.
    pub(super) secs: Option<u32>,
}

impl DaemonCore {
    pub(super) fn ask_benchmark(&mut self, game: String) {
        if self.benchmark.is_none() {
            self.benchmark = Some(Asked { game, secs: None });
        }
    }

    pub(super) fn end_benchmark(&mut self) {
        self.benchmark = None;
    }

    /// The key: ends the one that runs, or starts one of `game`. False if there
    /// is no game.
    fn toggle_benchmark(&mut self, game: Option<String>) -> bool {
        if self.benchmark.is_some() {
            self.end_benchmark();
            return true;
        }
        match game {
            Some(game) => self.ask_benchmark(game),
            None => {
                self.push_event("No benchmark: no game is in front");
                return false;
            }
        }
        true
    }
}

pub(super) fn key_pressed(core: &Core) {
    let ready = helper::stand() == helper::Stand::Ready;
    let said = {
        let mut c = hold(core);
        let game = c.active_game.clone().filter(|_| c.active_hwnd.is_some_and(is_in_front));
        if c.benchmark.is_none() && !ready {
            c.push_event("No benchmark: the helper is not set up");
            Some(Badge::NoHelper)
        } else if !c.toggle_benchmark(game) {
            Some(Badge::NoGame)
        } else {
            // What became of one that ended is told by the thread that saves it.
            c.benchmark.is_some().then_some(Badge::BenchmarkStarting)
        }
    };
    let Some(said) = said else { return };
    if said != Badge::BenchmarkStarting {
        play(Chime::Problem);
    }
    badge::show(core, said);
}

/// One that runs, with all that measures for it.
struct Running {
    result: Benchmark,
    helper: Helper,
    meter: Meter,
    stitch: Stitch,
    /// Of `result`, in 0.01 ms.
    took: u64,
    window: Option<isize>,
    asked_at: Instant,
    began: bool,
    sampled_at: Option<Instant>,
    /// In front since then, without any picture so far.
    nothing_since: Option<Instant>,
}

impl Running {
    fn new(game: String, card: String) -> Self {
        Self {
            result: Benchmark { game, card, ..Default::default() },
            helper: Helper::wanted(),
            meter: Meter::new(false),
            stitch: Stitch::default(),
            took: 0,
            window: None,
            asked_at: Instant::now(),
            began: false,
            sampled_at: None,
            nothing_since: None,
        }
    }

    fn secs(&self) -> f32 {
        (self.took as f64 / 100_000.0) as f32
    }

    /// `game`: its window, if it is in front.
    fn look(&mut self, game: Option<isize>) {
        let Some(game) = game else {
            self.stitch.cut();
            (self.sampled_at, self.nothing_since) = (None, None);
            // Keeps the helper awake for when the player is back.
            let _ = self.helper.sensors();
            return;
        };
        self.window = Some(game);
        let times = shown_pid(game).and_then(|pid| self.helper.times_of(pid));
        let Some(times) = times.filter(|times| !times.is_empty()) else {
            // A game that hangs is still being measured, one without a helper
            // is not.
            if !self.began {
                self.nothing_since.get_or_insert_with(Instant::now);
            }
            return;
        };
        if !self.began {
            self.began = true;
            self.result.began_unix = unix_now_secs();
            self.result.size = size_of(game);
            play(Chime::RecordStart);
        }
        let new = self.stitch.add(&times);
        self.took += new.iter().map(|took| u64::from(*took)).sum::<u64>();
        self.result.frames.extend(new);
        self.sample();
    }

    fn sample(&mut self) {
        if self.sampled_at.is_some_and(|at| at.elapsed() < SAMPLE_EVERY) {
            return;
        }
        let first = self.sampled_at.is_none();
        self.sampled_at = Some(Instant::now());
        let pc = self.meter.read();
        // The load is that since the last look, which was in another program.
        if first {
            return;
        }
        let cpu_temperature = self.helper.sensors().and_then(|sensors| sensors.cpu_temperature);
        self.result.samples.push(Sample {
            at: self.secs(),
            cpu: pc.cpu_load,
            gpu: pc.card.load,
            cpu_temperature,
            gpu_temperature: pc.card.temperature,
        });
    }

    fn is_over(&self) -> bool {
        if !self.began {
            return self.asked_at.elapsed() >= FORGOTTEN_AFTER;
        }
        self.secs() >= MOST_SECS || self.window.is_some_and(|window| !is_window_alive(window))
    }

    fn gets_nothing(&self) -> bool {
        self.nothing_since.is_some_and(|since| since.elapsed() >= NOTHING_AFTER)
    }
}

pub(super) fn run(core: &Core, stop: &AtomicBool) {
    rewarp::win_ffi::lower_thread_priority();
    let mut running: Option<Running> = None;
    while !stopped(stop) {
        let (asked, window, card) = {
            let c = hold(core);
            let window = c.active_hwnd.filter(|_| c.benchmark.as_ref().map(|asked| &asked.game) == c.active_game.as_ref());
            (c.benchmark.clone(), window, c.hardware.gpu.name.clone())
        };
        let same = running.as_ref().map(|r| &r.result.game) == asked.as_ref().map(|asked| &asked.game);
        if !same {
            if let Some(done) = running.take() {
                finish(core, done.began, &done.result);
            }
            running = asked.map(|asked| Running::new(asked.game, card));
        }
        if let Some(bench) = &mut running {
            let began = bench.began;
            bench.look(window.filter(|window| is_in_front(*window)));
            if bench.began && !began {
                badge::show(core, Badge::BenchmarkStarted);
            }
            let mut c = hold(core);
            if bench.gets_nothing() {
                c.end_benchmark();
                c.push_event("No benchmark: the frame rate of this game cannot be read");
                drop(c);
                play(Chime::Problem);
                badge::show(core, Badge::BenchmarkFailed);
                running = None;
            } else if bench.is_over() {
                // The next round saves it.
                c.end_benchmark();
            } else if let Some(asked) = c.benchmark.as_mut().filter(|_| bench.began) {
                asked.secs = Some(bench.secs() as u32);
            }
        }
        thread::sleep(LOOK_EVERY);
    }
    if let Some(done) = running {
        finish(core, done.began, &done.result);
    }
}

/// Saves it, if there is anything to save.
fn finish(core: &Core, began: bool, result: &Benchmark) {
    if !began {
        return;
    }
    play(Chime::RecordStop);
    if result.secs() < LEAST_SECS {
        hold(core).push_event("Benchmark not saved: it was too short");
        badge::show(core, Badge::BenchmarkTooShort);
        return;
    }
    let folder = benchmark::folder(hold(core).data_dir());
    let saved = benchmark::save(&folder, result);
    let said = if saved.is_ok() { Badge::BenchmarkSaved(result.summary().average.round() as u32) } else { Badge::BenchmarkFailed };
    badge::show(core, said);
    let mut c = hold(core);
    match saved {
        Ok(_) => {
            c.benchmarks_saved += 1;
            c.push_event(format!("Benchmark of {} saved", result.game));
        }
        Err(e) => c.push_event(format!("Benchmark not saved: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestCore;

    #[test]
    fn the_key_starts_and_ends_it() {
        let core = TestCore::new();
        let mut c = core.hold();
        assert!(!c.toggle_benchmark(None));
        assert!(c.benchmark.is_none());
        assert!(c.toggle_benchmark(Some("Quake".into())));
        assert_eq!(c.snapshot().benchmark.game.as_deref(), Some("Quake"));
        assert_eq!(c.snapshot().benchmark.secs, None, "waits for the game");
        // The window may ask for another one meanwhile.
        c.ask_benchmark("Doom".into());
        assert_eq!(c.benchmark.as_ref().unwrap().game, "Quake");
        // Also when the game is not in front any more.
        assert!(c.toggle_benchmark(None));
        assert!(c.benchmark.is_none());
    }

    #[test]
    fn only_a_real_one_is_saved() {
        let core = TestCore::new();
        let folder = benchmark::folder(core.hold().data_dir());
        let of = |pictures| Benchmark { game: "Quake".into(), began_unix: 5, frames: vec![1_000; pictures], ..Default::default() };
        finish(&core.arc(), false, &of(0));
        assert!(core.events().is_empty(), "the game never came to the front");
        finish(&core.arc(), true, &of(100));
        assert!(benchmark::list(&folder).is_empty());
        assert_eq!(core.events()[0], "Benchmark not saved: it was too short");
        finish(&core.arc(), true, &of(1_000));
        assert_eq!(benchmark::list(&folder).len(), 1);
        assert_eq!(core.hold().snapshot().benchmark.saved, 1);
    }
}
