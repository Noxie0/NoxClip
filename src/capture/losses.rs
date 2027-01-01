//! Pictures that are missing in the video because the PC was too busy. Nobody
//! can see why a video is uneven, so the log says it.

use super::laps::Lap;
use super::SECOND;

const LOOK_EVERY: i64 = 5 * SECOND;
/// While it goes on, one line for all of this time.
const SAY_EVERY: i64 = 60 * SECOND;
/// A gap this long is no hurry, but a PC that slept.
const PAUSE: i64 = 2 * SECOND;
const MS: i64 = SECOND / 1000;

/// Counts since the last look.
#[derive(Default)]
pub(super) struct Losses {
    since: Option<i64>,
    long: bool,
    wanted: i64,
    /// Nothing was captured for them.
    skipped: i64,
    /// The encoder had no room, for a picture or for a place to put one.
    refused: i64,
    /// What took the longest before a picture that came too late.
    slowest: Lap,
}

impl Losses {
    /// A picture is on its way. `steps`: how many it is further than the last
    /// one, so 1 is right. `refused`: how many the encoder had no room for.
    /// `longest`: what took the most time since the last one.
    /// Returns what the log should say, if anything.
    pub(super) fn count(&mut self, now: i64, steps: i64, step: i64, refused: u32, longest: Lap) -> Option<String> {
        let steps = steps.max(1);
        if steps * step > PAUSE {
            *self = Self::default();
        }
        let since = *self.since.get_or_insert(now);
        if steps * step <= PAUSE {
            self.wanted += steps;
            self.skipped += steps - 1;
            self.refused += i64::from(refused);
            if steps > 1 && longest.1 > self.slowest.1 {
                self.slowest = longest;
            }
        }
        let passed = now - since;
        if passed < if self.long { SAY_EVERY } else { LOOK_EVERY } {
            return None;
        }
        let missing = self.skipped.max(self.refused);
        let (wanted, refused, (what, took)) = (self.wanted, self.refused, self.slowest);
        // One in fifty is nothing anybody sees.
        let long = missing * 50 >= wanted;
        *self = Self { since: Some(now), long, ..Self::default() };
        long.then(|| {
            let slowest = if took > 0 { format!(", longest wait {} ms: {what}", took / MS) } else { String::new() };
            format!("{missing} of {wanted} pictures are missing in {} s, {refused} times the encoder had no room{slowest}", passed / SECOND)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: i64 = SECOND / 60;

    /// Runs for so many seconds, with every `lost`th picture missing.
    fn run(losses: &mut Losses, from: i64, secs: i64, lost: i64) -> Vec<String> {
        let mut said = Vec::new();
        let mut at = 0;
        for n in 1.. {
            let steps = if lost > 0 && n % lost == 0 { 2 } else { 1 };
            at += steps * STEP;
            if at >= secs * SECOND {
                return said;
            }
            let took = ("scaling", steps * STEP);
            said.extend(losses.count(from + at, steps, STEP, u32::from(steps > 1), took));
        }
        said
    }

    #[test]
    fn a_smooth_video_is_nothing_to_talk_about() {
        assert!(run(&mut Losses::default(), 0, 30, 0).is_empty());
        assert!(run(&mut Losses::default(), 0, 30, 80).is_empty(), "one in eighty");
    }

    #[test]
    fn it_is_said_at_once_and_then_once_a_minute() {
        let said = run(&mut Losses::default(), 0, 130, 9);
        assert_eq!(said.len(), 3, "{said:?}");
        assert_eq!(said[0], "30 of 302 pictures are missing in 5 s, 30 times the encoder had no room, longest wait 33 ms: scaling");
        assert!(said[1].contains(" in 60 s"), "{said:?}");
    }

    #[test]
    fn a_pc_that_slept_has_lost_nothing() {
        let mut losses = Losses::default();
        assert!(run(&mut losses, 0, 4, 0).is_empty());
        assert_eq!(losses.count(3600 * SECOND, 3600 * 60, STEP, 0, ("waiting", 3600 * SECOND)), None);
        assert!(run(&mut losses, 3600 * SECOND, 20, 0).is_empty());
    }
}
