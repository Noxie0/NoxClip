//! What a screenshot costs the recording while a game keeps the graphics card
//! busy. Nothing is shown and nothing is captured:
//! `cargo test --lib busy_test -- --ignored --nocapture`
//! `REWARP_TEST_FILL=5000` also fills so many MB of the card.

use std::time::Instant;

use windows::Win32::Foundation::BOOL;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT;

use super::*;
use crate::pace::Pacer;

const SECS: u32 = 24;
const WARM_UP: u32 = 4;
/// A screenshot every so many pictures.
const EVERY: u32 = 30;

/// Like a game: always two pictures of work ahead of the card. Gives how many it made a second.
fn keep_busy(card: &str, fill_mb: usize, stop: &AtomicBool) -> f64 {
    let (device, context, _) = hardware::open_recording_device(card).unwrap();
    let desc = surface::picture_desc((4096, 4096), DXGI_FORMAT_R16G16B16A16_FLOAT);
    // 128 MB each.
    let big = (0..(fill_mb / 128).max(2)).map_while(|_| surface::new_texture(&device, &desc).ok()).collect::<Vec<_>>();
    println!("{} MB on the card", big.len() * 128);
    let (mut ahead, mut n, mut pictures, start) = (VecDeque::new(), 0, 0, Instant::now());
    while !stop.load(Ordering::Relaxed) {
        // SAFETY: everything belongs to this device, which only this thread uses.
        unsafe {
            for _ in 0..8 {
                n += 1;
                context.CopyResource(&big[n % big.len()], &big[(n + 1) % big.len()]);
            }
            let mut query = None;
            device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut query)).unwrap();
            let query = query.unwrap();
            context.End(&query);
            context.Flush();
            ahead.push_back(query);
            pictures += 1;
            while ahead.len() > 2 {
                let mut over = BOOL(0);
                let _ = context.GetData(&ahead[0], Some((&raw mut over).cast()), size_of::<BOOL>() as u32, 0);
                if over.as_bool() {
                    ahead.pop_front();
                } else {
                    thread::sleep(std::time::Duration::from_micros(200));
                }
            }
        }
    }
    f64::from(pictures) / start.elapsed().as_secs_f64()
}

#[test]
#[ignore = "keeps the graphics card busy for half a minute"]
fn a_screenshot_costs_no_pictures() {
    let _timer = crate::win_ffi::TimerPeriodGuard::acquire_1ms();
    crate::win_ffi::boost_current_thread_priority();
    let fill = std::env::var("REWARP_TEST_FILL").ok().and_then(|mb| mb.parse().ok()).unwrap_or(0);
    let hw = detect_hardware("");
    let mut pipe = GpuCapturePipeline::open(&AppConfig::default(), &hw, Source::default()).expect("a pipeline");
    let picture = surface::black_picture(&pipe.stage.device, &pipe.stage.context, (1920, 1080)).unwrap();
    let (fps, stop) = (pipe.fps, AtomicBool::new(false));
    println!("{}, {} fps, {:?}", hw.gpu.name, fps, pipe.active_codec);
    thread::scope(|s| {
        let game = s.spawn(|| keep_busy(&hw.gpu.name, fill, &stop));
        let mut pace = Pacer::new(fps);
        // How long reading back, taking in and encoding took, by the pictures since a screenshot.
        let mut took = vec![Vec::new(); EVERY as usize];
        let (mut arrived, mut late, mut asked) = (Vec::new(), 0, None);
        for n in 0..SECS * fps {
            let counts = n >= WARM_UP * fps;
            if counts && n % EVERY == 0 {
                let (tx, rx) = mpsc::channel();
                pipe.request_screenshot(tx);
                asked = Some((Instant::now(), rx));
            }
            let (start, before) = (Instant::now(), pipe.grid.slot);
            pipe.stage.poll_readings();
            let read = start.elapsed();
            let next = pipe.stage.take_in(&picture).flatten().or_else(|| pipe.stage.repeat());
            let taken = start.elapsed();
            if let Some(next) = next {
                pipe.encode(next);
            }
            pipe.encoding.finished();
            if counts {
                let ms = |of: std::time::Duration| of.as_secs_f32() * 1000.0;
                took[(n % EVERY) as usize].push([ms(read), ms(taken - read), ms(start.elapsed() - taken)]);
                late += (pipe.grid.slot - before - 1).max(0);
            }
            if asked.as_ref().is_some_and(|(_, rx): &(Instant, mpsc::Receiver<crate::screenshot::RawFrame>)| rx.try_recv().is_ok()) {
                arrived.push(asked.take().unwrap().0.elapsed().as_secs_f32() * 1000.0);
            }
            pace.wait();
        }
        stop.store(true, Ordering::Relaxed);
        println!("the game made {:.0} pictures a second", game.join().unwrap());
        let longest = |of: &[[f32; 3]], part: usize| of.iter().map(|t| t[part]).fold(0.0, f32::max);
        let say = |what: &str, of: &[[f32; 3]]| println!("{what}: longest read {:.1}, take in {:.1}, encode {:.1} ms", longest(of, 0), longest(of, 1), longest(of, 2));
        for n in 0..8 {
            say(&format!("{n} after a screenshot"), &took[n]);
        }
        say("all others", &took[8..].concat());
        let slowest = arrived.iter().copied().fold(0.0, f32::max);
        println!("{} screenshots arrived, the slowest after {slowest:.0} ms; {late} of {} pictures are missing", arrived.len(), (SECS - WARM_UP) * fps);
    });
}
