//! A real window that changes its size while it is recorded.

use super::*;
use crate::testing::{game, one_at_a_time, TestCore};
use rewarp::config::Resolution;
use rewarp::recorder::{read_spool_meta, read_spool_parts, remove_spool};
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, SetWindowPos, MSG, PM_REMOVE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, WINDOW_EX_STYLE, WINDOW_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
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

/// Records a window that has these sizes one after the other. Gives the size
/// and the length of every video that comes of it. `anew`: the game makes
/// another window for each size.
fn record(resolution: Resolution, sizes: &[(i32, i32)], anew: bool) -> Vec<(u32, u32, f64)> {
    let core = TestCore::new();
    let mut window = open_window(sizes[0]);
    {
        let mut c = core.hold();
        c.config.video.resolution = resolution;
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
    let made = parts.iter().map(|p| (p.format.width, p.format.height, p.secs())).collect();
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
            let made = record(resolution, &sizes, anew);
            println!("{resolution:?}, new windows: {anew}: {made:?}");
            assert_eq!(made.len(), 1, "{made:?}");
            let (width, height, secs) = made[0];
            assert_eq!((width, height), (1280, 720));
            assert!((secs - 10.0).abs() < 1.5, "{secs} s");
        }
    }
}

#[test]
#[ignore = "needs a graphics card, and shows a white window for a while"]
fn a_small_start_window_does_not_make_the_game_blurred() {
    let _turn = one_at_a_time();
    let made = record(Resolution::Native, &[(640, 400), (1280, 720), (640, 400)], false);
    println!("{made:?}");
    let sizes: Vec<_> = made.iter().map(|&(width, height, _)| (width, height)).collect();
    assert_eq!(sizes, [(640, 400), (1280, 720)]);
}
