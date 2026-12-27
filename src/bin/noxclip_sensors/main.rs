//! The helper that runs as administrator while the overlay is shown: counts
//! the pictures programs show and reads the temperature of the processor.
//!
//! It takes no orders and opens no files of the user. Whoever is signed in can
//! read what it measures, see `rewarp::stats::link`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cpu;
mod frames;

use std::time::Duration;

use rewarp::stats::helper::{self, as_admin};
use rewarp::stats::link::{Board, Sensors, Wanted};

const EVERY: Duration = Duration::from_millis(500);
/// Looks in a row at which nobody wanted it. The recorder may just be starting
/// again.
const UNWANTED: u32 = 6;

fn main() {
    rewarp::win_ffi::harden_dll_search_order();
    let done = match std::env::args().nth(1).as_deref() {
        Some(helper::SET_UP) => as_admin::set_up(),
        Some(helper::REMOVE) => as_admin::remove(),
        _ => {
            measure();
            Ok(())
        }
    };
    if let Err(why) = done {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

fn measure() {
    let Some(board) = Board::create() else { return };
    let trace = frames::Trace::start();
    let mut cpu = cpu::Processor::open();
    if cfg!(debug_assertions) {
        println!("frames: {:?}, processor: {}", trace.as_ref().err(), cpu.is_some());
    }
    let mut unwanted = 0;
    while unwanted < UNWANTED {
        unwanted = if Wanted::by_anybody() { 0 } else { unwanted + 1 };
        std::thread::sleep(EVERY);
        let programs = trace.as_ref().map_or_else(|_| Vec::new(), frames::Trace::programs);
        let (cpu_temperature, cpu_watts) = cpu.as_mut().map_or((None, None), |cpu| (cpu.temperature(), cpu.watts()));
        board.write(&Sensors { cpu_temperature, cpu_watts, programs });
    }
}
