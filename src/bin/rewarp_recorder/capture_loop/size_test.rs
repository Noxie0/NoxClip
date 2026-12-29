//! Real windows that are recorded: one changes its size, one is painted anew
//! as often as the screen.

use super::*;
use crate::testing::{game, one_at_a_time, TestCore};
use rewarp::config::{FrameRate, Resolution};
use rewarp::recorder::{read_spool_meta, read_spool_parts, remove_spool};
use rewarp::ring_buffer::PacketTrack;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, FindWindowW, PeekMessageW, SetWindowPos, MSG, PM_REMOVE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, WINDOW_EX_STYLE, WINDOW_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_VISIBLE,
};

const SECS_PER_SIZE: Duration = Duration::from_millis(2500);
/// A white area; Windows paints it.
const WHITE: WINDOW_STYLE = WINDOW_STYLE(6);

/// Shown without taking the keyboard from whoever uses the PC.
fn open_window((width, height): (i32, i32)) -> HWND {
    let look: WINDOW_EX_STYLE = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    // SAFETY: a plain window of a class Windows has, used on this thread only.
    unsafe {
        CreateWindowExW(look, w!("Static"), w!("Rewarp test"), WS_POPUP | WS_VISIBLE | WHITE, 0, 0, width, height, None, None, None, None)
    }
    .unwrap()
}

/// A video that came of it.
struct Made {
    size: (u32, u32),
    secs: f64,
    /// When each picture was taken, in 100 ns.
    times: Vec<i64>,
}

/// Records a window that has these sizes one after the other. `anew`: the game
/// makes another window for each size.
fn record(resolution: Resolution, fps: FrameRate, sizes: &[(i32, i32)], anew: bool) -> Vec<Made> {
    let core = TestCore::new();
    let mut window = open_window(sizes[0]);
    {
        let mut c = core.hold();
        c.config.video.resolution = resolution;
        c.config.video.fps = fps;
        c.hardware = rewarp::capture::detect_hardware("");
        c.track_game(&game(window.0 as isize, "Quake"));
    }
    let sink = core.hold().packet_sink.clone();
    let (packets, received) = sync_channel(256);
    let writer = thread::spawn({
        let sink = sink.clone();
        move || run_packet_sink(&sink, &received)
    });
    let mut capture = Capture::new(core.arc(), sink, packets);
    let mut live = None;
    let mut run = |time: Duration| {
        let end = Instant::now() + time;
        while Instant::now() < end {
            let mut message = MSG::default();
            // SAFETY: the messages of the window of this thread.
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            Live::refresh(&mut live, &core.arc());
            capture.tick(live.as_ref().unwrap());
        }
    };
    run(Duration::from_secs(1));
    toggle_recording(&core.arc()).unwrap();
    run(SECS_PER_SIZE);
    for &(width, height) in &sizes[1..] {
        if anew {
            let old = std::mem::replace(&mut window, open_window((width, height)));
            core.hold().track_game(&game(window.0 as isize, "Quake"));
            // SAFETY: a window of this thread.
            unsafe { DestroyWindow(old) }.unwrap();
        } else {
            // SAFETY: a window of this thread.
            unsafe { SetWindowPos(window, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
        }
        run(SECS_PER_SIZE);
    }
    let spool = stop_recording_locked(&mut core.hold()).unwrap().finish();
    // SAFETY: a window of this thread.
    unsafe { DestroyWindow(window) }.unwrap();
    drop(capture);
    writer.join().unwrap();
    let details = read_spool_meta(&spool).unwrap();
    let parts = read_spool_parts(&spool, &details).unwrap();
    let made = parts
        .iter()
        .map(|p| Made {
            size: (p.format.width, p.format.height),
            secs: p.secs(),
            times: p.packets.iter().filter(|packet| packet.track == PacketTrack::Video).map(|packet| packet.pts_100ns).collect(),
        })
        .collect();
    drop(parts);
    remove_spool(&spool);
    made
}

#[test]
#[ignore = "needs a graphics card, and shows a white window for a while"]
fn a_recording_stays_one_video() {
    let _turn = one_at_a_time();
    let sizes = [(1280, 720), (1280, 672), (960, 720), (1280, 720)];
    for resolution in [Resolution::P1080, Resolution::Native] {
        for anew in [false, true] {
            let made = record(resolution, FrameRate::Fps60, &sizes, anew);
            let shown: Vec<_> = made.iter().map(|part| (part.size, part.secs)).collect();
            println!("{resolution:?}, new windows: {anew}: {shown:?}");
            assert_eq!(made.len(), 1, "{shown:?}");
            assert_eq!(made[0].size, (1280, 720));
            assert!((made[0].secs - 10.0).abs() < 1.5, "{} s", made[0].secs);
        }
    }
}

#[test]
#[ignore = "needs a graphics card, and shows a white window for a while"]
fn a_small_start_window_does_not_make_the_game_blurred() {
    let _turn = one_at_a_time();
    let made = record(Resolution::Native, FrameRate::Fps60, &[(640, 400), (1280, 720), (640, 400)], false);
    let sizes: Vec<_> = made.iter().map(|part| part.size).collect();
    assert_eq!(sizes, [(640, 400), (1280, 720)]);
}

/// Paints every window that is recorded, once for each picture of the screen.
fn keep_painting(stop: &AtomicBool) -> u32 {
    let mut painted = 0;
    while !stop.load(Ordering::Relaxed) {
        // SAFETY: a window of this process, if there is one; all is given back.
        unsafe {
            if let Ok(window) = FindWindowW(w!("Static"), w!("Rewarp test")) {
                let to = GetDC(window);
                let at = (painted * 7 % 1200) as i32;
                for (area, ink) in [((0, 1280), 0x0030_3030), ((at, at + 80), 0x0020_E0A0)] {
                    let brush = CreateSolidBrush(COLORREF(ink));
                    FillRect(to, &RECT { left: area.0, top: 0, right: area.1, bottom: 720 }, brush);
                    let _ = DeleteObject(brush);
                }
                ReleaseDC(window, to);
            }
            let _ = DwmFlush();
        }
        painted += 1;
    }
    painted
}

#[test]
#[ignore = "needs a graphics card, and shows a moving window for a while"]
fn every_frame_rate_is_reached() {
    let _turn = one_at_a_time();
    let stop = Arc::new(AtomicBool::new(false));
    let painter = thread::spawn({
        let stop = stop.clone();
        move || (keep_painting(&stop), Instant::now())
    });
    let began = Instant::now();
    let mut lines = Vec::new();
    for fps in [60, 90, 120, 144, 180, 240].map(FrameRate::Custom) {
        let made = record(Resolution::Native, fps, &[(1280, 720)], false);
        let times = &made[0].times;
        let mut gaps: Vec<f64> = times.windows(2).map(|two| (two[1] - two[0]) as f64 / 10_000.0).collect();
        gaps.sort_by(f64::total_cmp);
        let at = |part: f64| gaps[((gaps.len() - 1) as f64 * part) as usize];
        let rate = (times.len() - 1) as f64 / ((times[times.len() - 1] - times[0]) as f64 / 1e7);
        lines.push((fps.as_u32(), rate));
        println!(
            "{:>3} fps: {rate:.1} recorded, {} videos, ms between pictures: {:.1} / {:.1} / {:.1} / {:.1} (least, middle, 95 %, most)",
            fps.as_u32(), made.len(), at(0.0), at(0.5), at(0.95), at(1.0),
        );
    }
    stop.store(true, Ordering::Relaxed);
    let (painted, ended) = painter.join().unwrap();
    let screen = f64::from(painted) / (ended - began).as_secs_f64();
    println!("the screen: {screen:.1} pictures a second");
    for (wanted, rate) in lines {
        let most = f64::from(wanted).min(screen);
        assert!(rate > most * 0.93, "{wanted} fps: only {rate:.1}");
    }
}
