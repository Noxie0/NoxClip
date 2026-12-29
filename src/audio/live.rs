//! Tests with the real sound of this PC. Keep nothing of what they hear.
//! `cargo test --lib a_tone_is_recorded -- --ignored --nocapture`
//! `cargo test --lib only_the_game_is_on -- --ignored --nocapture`
//! `cargo test --lib another_recorder -- --ignored --nocapture`

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use super::sessions::scan_sessions;
use super::{devices, out, AudioCaptureManager, SoundStream};
use crate::config::AppConfig;
use crate::ring_buffer::{EncodedPacket, PacketTrack};

/// Does not fit into 10 ms, so that one of them missing is noticed.
const HZ: f64 = 1_037.0;
/// What the browser plays.
const OTHER_HZ: f64 = 1_637.0;
/// Of 32,768: nobody hears that.
const LEVEL: f32 = 20.0;
/// Which tone `plays_a_tone` plays.
const TONE: &str = "REWARP_TEST_TONE";

fn turn(frame: usize, hz: f64) -> f64 {
    frame as f64 * hz / 48_000.0 * std::f64::consts::TAU
}

#[test]
#[ignore = "a program that is started by the tests below"]
fn plays_a_tone() {
    let hz = std::env::var(TONE).ok().and_then(|hz| hz.parse().ok()).unwrap_or(HZ);
    let tone = (0..48_000 * LONGEST as usize).map(|i| [turn(i, hz).sin() as f32 * LEVEL / 32_768.0; 2]);
    out::play(tone.collect::<Vec<_>>().leak(), 1.0);
    until_told(|| {});
}

#[test]
#[ignore = "a program that is started by the tests below"]
fn records_all_that_plays() {
    let device = devices::wanted(devices::Way::Out, "").unwrap();
    let mut stream = SoundStream::of_output(&device).unwrap();
    until_told(move || {
        stream.read(1.0);
    });
}

/// Longer than any of the tests takes, in seconds.
const LONGEST: u64 = 30;

/// Goes on with it until the test that started this program is over.
fn until_told(mut go_on: impl FnMut()) {
    println!("running as {}", std::process::id());
    let (done, over) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        drop(done);
    });
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(LONGEST) && over.recv_timeout(Duration::from_millis(20)) == Err(mpsc::RecvTimeoutError::Timeout) {
        go_on();
    }
}

/// Another program, until this is dropped.
struct Program {
    program: Child,
    pid: u32,
}

impl Program {
    fn that_plays(hz: f64) -> Self {
        Self::start("audio::live::plays_a_tone", hz)
    }

    fn start(what: &str, hz: f64) -> Self {
        // Started by itself it would count as a part of this program.
        let mut program = Command::new("cmd")
            .arg("/c")
            .arg(std::env::current_exe().unwrap())
            .args([what, "--exact", "--ignored", "--nocapture"])
            .env(TONE, hz.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(program.stdout.take().unwrap()).lines().map_while(Result::ok);
        let pid = said.find_map(|line| line.split_once("running as ")?.1.trim().parse().ok()).expect("it runs");
        Self { program, pid }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // It stops when nobody can tell it anything any more.
        drop(self.program.stdin.take());
        let _ = self.program.wait();
    }
}

fn left_side(packet: &EncodedPacket) -> Vec<i16> {
    packet.data.read().unwrap().as_chunks::<4>().0.iter().map(|f| i16::from_le_bytes([f[0], f[1]])).collect()
}

/// How loud a tone is in this sound.
fn level(sound: &[i16], hz: f64) -> f64 {
    let (mut s, mut c) = (0.0, 0.0);
    for (i, v) in sound.iter().enumerate() {
        let (sin, cos) = turn(i, hz).sin_cos();
        s += f64::from(*v) * sin;
        c += f64::from(*v) * cos;
    }
    s.hypot(c) * 2.0 / sound.len().max(1) as f64
}

/// The browser was heard on the track of the game.
#[test]
#[ignore = "plays two very quiet tones for some seconds"]
fn only_the_game_is_on_its_track() {
    let (game, _browser) = (Program::that_plays(HZ), Program::that_plays(OTHER_HZ));
    std::thread::sleep(Duration::from_millis(700));
    let mut sounds = AudioCaptureManager::new(Arc::new(|| true));
    let mut recorded = |separate: bool, with_apps: bool, the_game: Option<u32>| {
        let mut cfg = AppConfig::default();
        cfg.sound.mic.on = false;
        cfg.sound.separate_tracks = separate;
        cfg.sound.voice.on = with_apps;
        sounds.clear();
        sounds.set_game(the_game);
        let (start, mut tracks) = (Instant::now(), [Vec::new(), Vec::new()]);
        while start.elapsed() < Duration::from_secs(4) {
            sounds.refresh(&cfg);
            for packet in sounds.read(&cfg) {
                match packet.track {
                    PacketTrack::GameAudio => tracks[0].extend(left_side(&packet)),
                    PacketTrack::OtherAudio => tracks[1].extend(left_side(&packet)),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // All streams are open after a second.
        let levels = tracks.map(|sound| [HZ, OTHER_HZ].map(|hz| level(sound.get(48_000..).unwrap_or(&[]), hz)));
        println!("separate {separate}, game {the_game:?}: {:?} and {:?}: {levels:.1?}", sounds.game.route, sounds.other.route);
        assert!(!sounds.fell_back);
        levels.map(|track| track.map(|level| level > f64::from(LEVEL) / 2.0))
    };
    let game = Some(game.pid);
    for with_apps in [false, true] {
        assert_eq!(recorded(true, with_apps, game), [[true, false], [false, true]], "each on its own track");
    }
    assert_eq!(recorded(true, true, None), [[false, false], [true, true]], "the desktop has no game");
    assert_eq!(recorded(false, true, game), [[true, true], [false, false]], "all on one track");
}

/// How loud the tone is in each 10 ms, and how far it has turned since the
/// piece before, in frames.
fn follow(sound: &[i16]) -> Vec<(f64, f64)> {
    let mut last = 0.0;
    let pieces = sound.chunks_exact(480).enumerate().map(|(piece, sound)| {
        let (mut s, mut c) = (0.0, 0.0);
        for (i, v) in sound.iter().enumerate() {
            let (sin, cos) = turn(piece * 480 + i, HZ).sin_cos();
            s += f64::from(*v) * sin / 240.0;
            c += f64::from(*v) * cos / 240.0;
        }
        let at = c.atan2(s) / std::f64::consts::TAU;
        let moved = at - last - (at - last).round();
        last = at;
        (s.hypot(c), moved * 48_000.0 / HZ)
    });
    pieces.collect()
}

#[test]
#[ignore = "plays a very quiet tone and keeps every core busy for some seconds"]
fn a_tone_is_recorded_without_a_hole() {
    let player = Program::that_plays(HZ);
    std::thread::sleep(Duration::from_millis(700));
    let mut cfg = AppConfig::default();
    cfg.sound.mic.on = false;
    cfg.sound.rest_volume = 0;
    let mut sounds = AudioCaptureManager::new(Arc::new(|| true));
    sounds.set_game(Some(player.pid));

    let (start, mut busy, mut slow) = (Instant::now(), false, 0);
    let (mut sound, mut next) = (Vec::new(), None);
    while start.elapsed() < Duration::from_secs(12) {
        sounds.refresh(&cfg);
        for packet in sounds.read(&cfg).iter().filter(|p| p.track == PacketTrack::GameAudio) {
            let apart = next.map_or(0, |next: i64| packet.pts_100ns - next);
            assert!(apart.abs() <= 1, "{apart} between two packets");
            next = Some(packet.pts_100ns + packet.duration_100ns);
            sound.extend(left_side(packet));
        }
        if start.elapsed() > Duration::from_secs(6) && !std::mem::replace(&mut busy, true) {
            let until = Instant::now() + Duration::from_secs(6);
            for _ in 0..std::thread::available_parallelism().map_or(8, usize::from) * 2 {
                std::thread::spawn(move || while Instant::now() < until {});
            }
        }
        // Now and then something takes its time.
        let pause = if start.elapsed().as_secs() / 3 > slow { slow += 1; 800 } else { 20 };
        std::thread::sleep(Duration::from_millis(pause));
    }

    let pieces = follow(&sound);
    let from = pieces.iter().position(|(level, _)| *level > f64::from(LEVEL) / 2.0).expect("the tone") + 5;
    let level = pieces[from..].iter().map(|p| p.0).sum::<f64>() / (pieces.len() - from) as f64;
    let quiet = pieces[from..].iter().filter(|p| (p.0 / level - 1.0).abs() > 0.3).count();
    let jumps: Vec<_> = pieces.iter().enumerate().skip(from).filter(|(_, p)| p.1.abs() > 1.6).map(|(i, p)| (i * 10, p.1.round())).collect();
    println!("{} s of a tone at {level:.1}, {quiet} pieces quieter or louder, jumps {jumps:?}", (pieces.len() - from) / 100);
    assert!(pieces.len() > 1_050 && quiet == 0 && jumps.is_empty());
}

/// Windows says of it that it is as loud as all that plays. With that on other
/// tracks it seemed to be missing, and everything went on one track.
#[test]
#[ignore = "needs some program that plays, and another one records it"]
fn another_recorder_does_not_put_everything_on_one_track() {
    let recorder = Program::start("audio::live::records_all_that_plays", 0.0);
    let mut cfg = AppConfig::default();
    cfg.sound.mic.on = false;
    cfg.sound.separate_tracks = true;
    let others = scan_sessions().into_iter().filter(|s| s.root_pid != recorder.pid);
    cfg.sound.left_out = others.map(|s| s.exe_name).collect();
    let mut sounds = AudioCaptureManager::new(Arc::new(|| true));
    let (mut loud, mut looks) = (0, 0);
    while looks < 40 {
        sounds.refresh(&cfg);
        sounds.read(&cfg);
        loud += usize::from(scan_sessions().iter().any(|s| s.root_pid == recorder.pid && s.peak > 0.003));
        looks += 1;
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("{:?}, the recorder seems to play in {loud} of {looks} looks", sounds.other.route);
    assert!(loud > looks / 2, "nothing plays, so this says nothing");
    assert!(!sounds.fell_back);
}
