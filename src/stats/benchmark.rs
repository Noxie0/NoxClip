//! Benchmarks of a game: what is kept of one, the file it lies in, and the
//! numbers and curves that are read from it. The recorder measures, the window
//! shows.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::link::TIMES;

/// Frame times are kept in steps of 0.01 ms.
pub const STEPS_PER_MS: f32 = 100.0;
/// Shorter ones say nothing about a game.
pub const LEAST_SECS: f32 = 3.0;
/// It ends by itself then.
pub const MOST_SECS: f32 = 60.0 * 60.0;

/// How busy the PC was at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sample {
    /// Seconds of the benchmark. Time away from the game does not count.
    pub at: f32,
    /// Percent, and degrees Celsius.
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub cpu_temperature: Option<f32>,
    pub gpu_temperature: Option<f32>,
}

/// One benchmark as it lies on the disk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Benchmark {
    pub game: String,
    pub began_unix: i64,
    pub card: String,
    /// Of the picture, in pixels.
    pub size: Option<(u32, u32)>,
    /// How long each picture took, in 0.01 ms.
    pub frames: Vec<u32>,
    pub samples: Vec<Sample>,
}

/// The numbers of a benchmark. Times are in milliseconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub secs: f32,
    pub frames: usize,
    pub average: f32,
    /// The frame rate of the slowest hundredth and thousandth. 0: too few
    /// pictures to tell.
    pub low_1: f32,
    pub low_01: f32,
    pub median_ms: f32,
    pub p95_ms: f32,
    pub p99_ms: f32,
    pub slowest_ms: f32,
    pub stutters: usize,
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub cpu_temperature: Option<f32>,
    pub gpu_temperature: Option<f32>,
}

/// What held the frame rate back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Card,
    /// The processor, the game itself, or a limit that was set.
    Other,
}

impl Summary {
    /// `None` if the card does not tell its load.
    pub fn limit(&self) -> Option<Limit> {
        const BUSY: f32 = 93.0;
        self.gpu.map(|load| if load >= BUSY { Limit::Card } else { Limit::Other })
    }
}

fn ms(steps: u32) -> f32 {
    steps as f32 / STEPS_PER_MS
}

impl Benchmark {
    pub fn secs(&self) -> f32 {
        secs_of(self.frames.iter().map(|f| u64::from(*f)).sum())
    }

    pub fn summary(&self) -> Summary {
        let secs = self.secs();
        if secs <= 0.0 {
            return Summary::default();
        }
        let mut sorted = self.frames.clone();
        sorted.sort_unstable();
        let at = |part: f32| ms(sorted[((sorted.len() - 1) as f32 * part).round() as usize]);
        Summary {
            secs,
            frames: self.frames.len(),
            average: self.frames.len() as f32 / secs,
            low_1: low(&sorted, 100),
            low_01: low(&sorted, 1_000),
            median_ms: at(0.5),
            p95_ms: at(0.95),
            p99_ms: at(0.99),
            slowest_ms: at(1.0),
            stutters: stutters(&self.frames),
            cpu: mean(self.samples.iter().filter_map(|s| s.cpu)),
            gpu: mean(self.samples.iter().filter_map(|s| s.gpu)),
            cpu_temperature: mean(self.samples.iter().filter_map(|s| s.cpu_temperature)),
            gpu_temperature: mean(self.samples.iter().filter_map(|s| s.gpu_temperature)),
        }
    }

    /// The frame rate over time as (seconds, frames per second), in at most
    /// `points` steps of half a second or more.
    pub fn rates(&self, points: usize) -> Vec<(f32, f32)> {
        let step = (self.secs() / points.max(1) as f32).max(0.5);
        let mut rates = Vec::new();
        let (mut count, mut took, mut all) = (0u32, 0u64, 0u64);
        for frame in &self.frames {
            count += 1;
            took += u64::from(*frame);
            if secs_of(took) >= step {
                all += took;
                rates.push((secs_of(all) - secs_of(took) / 2.0, count as f32 / secs_of(took)));
                (count, took) = (0, 0);
            }
        }
        rates
    }

    /// The longest frame time in each of `points` equal parts, as (seconds,
    /// milliseconds): a stutter is seen however long the benchmark is.
    pub fn slowest(&self, points: usize) -> Vec<(f32, f32)> {
        let step = (self.secs() / points.max(1) as f32).max(f32::EPSILON);
        let mut slowest: Vec<(f32, f32)> = Vec::new();
        let (mut all, mut part) = (0u64, usize::MAX);
        for frame in &self.frames {
            all += u64::from(*frame);
            let now = (secs_of(all) / step) as usize;
            match slowest.last_mut().filter(|_| now == part) {
                Some(last) => last.1 = last.1.max(ms(*frame)),
                None => slowest.push((secs_of(all), ms(*frame))),
            }
            part = now;
        }
        slowest
    }

    /// How much of the time was spent at each frame rate: (from, percent), in
    /// steps that are returned too. What is above the last one is in it.
    pub fn spread(&self) -> (u32, Vec<(u32, f32)>) {
        const BARS: u32 = 24;
        let total: u64 = self.frames.iter().map(|f| u64::from(*f)).sum();
        if total == 0 {
            return (0, Vec::new());
        }
        let mut sorted = self.frames.clone();
        sorted.sort_unstable();
        let rate = |frame: u32| 1_000.0 / ms(frame.max(1));
        // A few pictures right after each other must not stretch the scale.
        let highest = rate(sorted[sorted.len() / 100]);
        let step = [5, 10, 20, 25, 50, 100].into_iter().find(|step| highest / *step as f32 <= BARS as f32).unwrap_or(200);
        let bars = (highest / step as f32) as usize + 1;
        let mut times = vec![0u64; bars];
        for frame in &self.frames {
            times[((rate(*frame) / step as f32) as usize).min(bars - 1)] += u64::from(*frame);
        }
        let first = times.iter().position(|time| *time > 0).unwrap_or(0);
        let shares = times.iter().enumerate().skip(first);
        (step, shares.map(|(i, time)| (i as u32 * step, *time as f32 / total as f32 * 100.0)).collect())
    }
}

fn secs_of(steps: u64) -> f32 {
    (steps as f64 / 1_000.0 / f64::from(STEPS_PER_MS)) as f32
}

fn mean(values: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, count) = values.fold((0.0, 0u32), |(sum, count), value| (sum + value, count + 1));
    (count > 0).then(|| sum / count as f32)
}

/// Counted like in the overlay: the mean of the slowest, one of `each`.
/// `sorted` has the longest last.
fn low(sorted: &[u32], each: usize) -> f32 {
    let slowest = &sorted[sorted.len() - sorted.len() / each..];
    let sum: u64 = slowest.iter().map(|f| u64::from(*f)).sum();
    if sum > 0 { slowest.len() as f32 / secs_of(sum) } else { 0.0 }
}

/// Pictures that took more than twice as long as the ones just before, and long
/// enough to be noticed.
fn stutters(frames: &[u32]) -> usize {
    const BEFORE: usize = 30;
    const NOTICED: u32 = (8.0 * STEPS_PER_MS) as u32;
    let mut sum: u64 = frames.iter().take(BEFORE).map(|f| u64::from(*f)).sum();
    let mut found = 0;
    for (i, frame) in frames.iter().enumerate().skip(BEFORE) {
        let usual = (sum / BEFORE as u64) as u32;
        if *frame > usual * 2 && *frame > usual + NOTICED {
            found += 1;
        }
        sum = sum + u64::from(*frame) - u64::from(frames[i - BEFORE]);
    }
    found
}

/// Puts what is read twice a second back into one row of frame times.
#[derive(Debug, Default)]
pub struct Stitch {
    last: Option<u32>,
}

impl Stitch {
    /// `times`: when the last pictures came, in 0.01 ms on a clock that starts
    /// over, oldest first. Returns how long each new one took.
    pub fn add(&mut self, times: &[u32]) -> Vec<u32> {
        /// The very newest wait for the next look: some of another processor
        /// core may still come in between.
        const SETTLE: i32 = (50.0 * STEPS_PER_MS) as i32;
        let Some(newest) = times.last() else { return Vec::new() };
        let mut settled = times.iter().copied().filter(|time| newest.wrapping_sub(*time) as i32 >= SETTLE).peekable();
        // What came before the start does not count.
        let Some(mut last) = self.last.or_else(|| settled.clone().last()) else { return Vec::new() };
        // More came than fits: goes on behind the gap.
        if let Some(first) = settled.peek().filter(|_| times.len() >= TIMES) {
            if first.wrapping_sub(last) as i32 > 0 {
                last = *first;
            }
        }
        let mut took = Vec::new();
        for time in settled {
            let since = time.wrapping_sub(last) as i32;
            if since > 0 {
                took.push(since as u32);
                last = time;
            }
        }
        self.last = Some(last);
        took
    }

    /// What comes next does not follow on what was before.
    pub fn cut(&mut self) {
        self.last = None;
    }
}

/// One in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub file: PathBuf,
    pub game: String,
    pub began_unix: i64,
    pub summary: Summary,
}

pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("benchmarks")
}

/// Returns its file, which has a name of its own.
pub fn save(folder: &Path, benchmark: &Benchmark) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let text = serde_json::to_vec(benchmark)?;
    let names = (0..100).map(|n| if n == 0 { format!("{}.json", benchmark.began_unix) } else { format!("{}-{n}.json", benchmark.began_unix) });
    let file = names.map(|name| folder.join(name)).find(|file| !file.exists()).ok_or(std::io::ErrorKind::AlreadyExists)?;
    // Whole or not at all.
    let part = file.with_extension("part");
    std::fs::write(&part, text)?;
    std::fs::rename(&part, &file)?;
    Ok(file)
}

pub fn load(file: &Path) -> Option<Benchmark> {
    let benchmark: Benchmark = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (!benchmark.frames.is_empty()).then_some(benchmark)
}

/// All of them, newest first. Reads every file, so not on the thread of a
/// window.
pub fn list(folder: &Path) -> Vec<Listed> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut all: Vec<Listed> = files
        .filter(|file| file.extension().is_some_and(|e| e == "json"))
        .filter_map(|file| {
            let benchmark = load(&file)?;
            Some(Listed { summary: benchmark.summary(), game: benchmark.game, began_unix: benchmark.began_unix, file })
        })
        .collect();
    all.sort_by(|a, b| (b.began_unix, &b.file).cmp(&(a.began_unix, &a.file)));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn of(frames: Vec<u32>) -> Benchmark {
        Benchmark { game: "Quake".into(), began_unix: 1_000, frames, ..Default::default() }
    }

    #[test]
    fn the_numbers_are_those_of_the_pictures() {
        // 10 ms each, ten of 20 ms and one of 100 ms.
        let mut frames = vec![1_000; 989];
        frames.extend([2_000; 10]);
        frames.insert(500, 10_000);
        let summary = of(frames).summary();
        assert_eq!(summary.frames, 1_000);
        assert!((summary.secs - 10.19).abs() < 0.001, "{summary:?}");
        assert!((summary.average - 1_000.0 / 10.19).abs() < 0.01);
        assert!((summary.low_1 - 10_000.0 / 280.0).abs() < 0.01, "ten slowest: {summary:?}");
        assert!((summary.low_01 - 10.0).abs() < 0.01);
        assert_eq!((summary.median_ms, summary.p95_ms, summary.slowest_ms), (10.0, 10.0, 100.0));
        assert_eq!(summary.stutters, 1);
        assert_eq!((summary.gpu, summary.limit()), (None, None));
        assert_eq!(of(Vec::new()).summary(), Summary::default());
        assert_eq!(of(vec![1_000; 50]).summary().low_1, 0.0, "too few to tell");
    }

    #[test]
    fn a_lower_frame_rate_is_no_stutter() {
        let mut frames = vec![500; 200];
        frames.extend([900; 200]);
        assert_eq!(stutters(&frames), 0);
        // Twice as long, but nobody sees 4 ms.
        frames[100] = 1_100;
        assert_eq!(stutters(&frames), 0);
        frames[100] = 2_500;
        assert_eq!(stutters(&frames), 1);
    }

    #[test]
    fn the_card_is_the_limit_when_it_is_busy() {
        let with = |gpu| {
            let sample = Sample { gpu: Some(gpu), ..Default::default() };
            Benchmark { samples: vec![sample; 3], ..of(vec![1_000; 500]) }.summary().limit()
        };
        assert_eq!((with(98.0), with(60.0)), (Some(Limit::Card), Some(Limit::Other)));
    }

    #[test]
    fn the_curves_cover_the_whole_time() {
        // Ten seconds at 100, then ten at 50, with one stutter.
        let mut frames = vec![1_000; 1_000];
        frames.extend([2_000; 500]);
        frames[300] = 15_000;
        let benchmark = of(frames);
        let rates = benchmark.rates(400);
        assert!((35..=41).contains(&rates.len()), "{}", rates.len());
        assert!((rates[1].1 - 100.0).abs() < 1.0 && (rates[rates.len() - 1].1 - 50.0).abs() < 1.0);
        assert!(rates.windows(2).all(|two| two[0].0 < two[1].0));
        assert!(benchmark.rates(10).len() <= 10);

        let slowest = benchmark.slowest(100);
        assert!((90..=101).contains(&slowest.len()), "{}", slowest.len());
        assert_eq!(slowest.iter().filter(|(_, ms)| *ms == 150.0).count(), 1);
        assert!((slowest[slowest.len() - 1].0 - benchmark.secs()).abs() < 0.3);
    }

    #[test]
    fn the_spread_is_by_time() {
        // Half the time at 100, half at 50.
        let mut frames = vec![1_000; 1_000];
        frames.extend([2_000; 500]);
        let (step, bars) = of(frames).spread();
        assert_eq!(step, 5);
        assert_eq!(bars[0], (50, 50.0));
        assert_eq!(bars[bars.len() - 1], (100, 50.0));
        assert!((bars.iter().map(|bar| bar.1).sum::<f32>() - 100.0).abs() < 0.01);
        assert_eq!(of(vec![100; 5_000]).spread().1.len(), 1, "very fast");
        assert!(of(Vec::new()).spread().1.is_empty());
    }

    #[test]
    fn looks_that_overlap_count_every_picture_once() {
        // One each 10 ms, around where the clock starts over.
        let start = u32::MAX - 100_000;
        let all: Vec<u32> = (0..400).map(|n| start.wrapping_add(n * 1_000)).collect();
        let mut stitch = Stitch::default();
        let mut took = Vec::new();
        for end in (50..=400).step_by(50) {
            took.extend(stitch.add(&all[usize::max(end, 120) - 120..end]));
        }
        assert!(took.iter().all(|t| *t == 1_000), "{took:?}");
        // From the first look on; the last 50 ms are still open.
        assert_eq!(took.len(), 350);
        stitch.cut();
        assert!(stitch.add(&all[..6]).is_empty(), "away in between");
        assert!(stitch.add(&[]).is_empty());

        // The PC hung, and so many came that some are gone.
        let many: Vec<u32> = (0..TIMES as u32).map(|n| 9_000_000 + n * 10).collect();
        let mut stitch = Stitch { last: Some(1_000_000) };
        assert!(stitch.add(&many).iter().all(|t| *t == 10));
        // But a game that hung shows it.
        let mut stitch = Stitch { last: Some(1_000_000) };
        assert_eq!(stitch.add(&[1_300_000, 1_310_000]), [300_000]);
    }

    #[test]
    fn they_are_listed_newest_first() {
        let dir = TestDir::new("benchmarks");
        assert!(list(&dir.join("none")).is_empty());
        let first = of(vec![1_000; 500]);
        let file = save(&dir, &first).unwrap();
        assert_eq!(load(&file), Some(first.clone()));
        let second = save(&dir, &first).unwrap();
        assert_ne!(file, second, "in the same second");
        save(&dir, &Benchmark { began_unix: 2_000, game: "Doom".into(), ..first }).unwrap();
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        let all = list(&dir);
        assert_eq!(all.iter().map(|b| b.game.as_str()).collect::<Vec<_>>(), ["Doom", "Quake", "Quake"]);
        assert!((all[0].summary.average - 100.0).abs() < 0.01);
    }
}
