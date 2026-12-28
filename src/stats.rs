//! How busy the PC is, for the overlay over a game: processor, graphics card
//! and memory. What needs admin rights, the frame rate and the temperature of
//! the processor, comes from a small helper program (`link`, `helper`).

pub mod benchmark;
mod counters;
mod details;
pub mod helper;
pub mod link;
mod nvidia;
mod other_cards;
pub mod panel;

pub use details::{memory_of, Details};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

/// Bytes in use, and all there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}

/// Makers tell it in one way or the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fan {
    Percent(u32),
    Rpm(u32),
}

/// What a graphics card says about itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Card {
    /// Percent.
    pub load: Option<f32>,
    /// Degrees Celsius.
    pub temperature: Option<f32>,
    pub memory: Option<Memory>,
    pub mhz: Option<f32>,
    pub watts: Option<f32>,
    pub fan: Option<Fan>,
}

/// Everything at one moment. `None` is what this PC does not tell.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub cpu_load: Option<f32>,
    pub card: Card,
    pub ram: Option<Memory>,
    /// Only from a [`Meter`] that is asked for them.
    pub details: Details,
}

enum Cards {
    Nvidia(nvidia::Nvidia),
    Other(other_cards::Counters),
    None,
}

/// Measures again and again. Loads only add up between two looks, so one of
/// these is kept.
pub struct Meter {
    cpu: Option<Times>,
    cards: Cards,
    details: Option<details::DetailCounters>,
}

impl Meter {
    pub fn new(with_details: bool) -> Self {
        let cards = nvidia::Nvidia::open()
            .map(Cards::Nvidia)
            .or_else(|| other_cards::Counters::open().map(Cards::Other))
            .unwrap_or(Cards::None);
        let details = if with_details { details::DetailCounters::open() } else { None };
        Self { cpu: Times::now(), cards, details }
    }

    pub fn read(&mut self) -> Reading {
        let now = Times::now();
        let cpu_load = self.cpu.zip(now).and_then(|(before, now)| now.load_since(before));
        self.cpu = now;
        let card = match &self.cards {
            Cards::Nvidia(card) => card.read(),
            Cards::Other(counters) => counters.read(),
            Cards::None => Card::default(),
        };
        let details = self.details.as_ref().map(details::DetailCounters::read).unwrap_or_default();
        Reading { cpu_load, card, ram: ram(), details }
    }
}

/// Time all cores together have spent since Windows started, in 100 ns.
#[derive(Debug, Clone, Copy)]
struct Times {
    idle: u64,
    all: u64,
}

impl Times {
    fn now() -> Option<Self> {
        let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
        // SAFETY: three separate structs that outlive the call.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // The time of the kernel includes the idle time.
        Some(Self { idle: ticks(idle), all: ticks(kernel) + ticks(user) })
    }

    fn load_since(self, before: Self) -> Option<f32> {
        let all = self.all.checked_sub(before.all).filter(|all| *all > 0)?;
        let idle = self.idle.checked_sub(before.idle)?.min(all);
        Some((all - idle) as f32 / all as f32 * 100.0)
    }
}

fn ram() -> Option<Memory> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the struct is writable and carries its own size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(Memory { used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys), total: status.ullTotalPhys })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_is_what_was_not_idle() {
        let before = Times { idle: 100, all: 1_000 };
        assert_eq!(Times { idle: 175, all: 1_100 }.load_since(before), Some(25.0));
        assert_eq!(Times { idle: 100, all: 1_100 }.load_since(before), Some(100.0));
        assert_eq!(before.load_since(before), None, "no time went by");
        // The two clocks are not read at the very same moment.
        assert_eq!(Times { idle: 201, all: 1_100 }.load_since(before), Some(0.0));
        assert_eq!(Times { idle: 0, all: 0 }.load_since(before), None);
    }

    #[test]
    fn this_pc_tells_its_load_and_memory() {
        let mut meter = Meter { cpu: Times::now(), cards: Cards::None, details: details::DetailCounters::open() };
        std::thread::sleep(std::time::Duration::from_millis(120));
        let now = meter.read();
        assert!(now.cpu_load.is_some_and(|load| (0.0..=100.0).contains(&load)), "{now:?}");
        assert!(now.ram.is_some_and(|ram| ram.used > 0 && ram.used < ram.total), "{now:?}");
        assert!(now.details.busiest_core.is_some() && now.details.cpu_mhz.is_some_and(|mhz| mhz > 100.0), "{now:?}");
    }

    /// Dev aid: what this PC says, by both ways to ask a card.
    #[test]
    #[ignore = "needs a graphics card"]
    fn what_this_pc_says() {
        let nvidia = nvidia::Nvidia::open();
        let other = other_cards::Counters::open();
        let mut meter = Meter::new(true);
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            println!("{:?}\n  nvidia {:?}\n  other  {:?}", meter.read(), nvidia.as_ref().map(nvidia::Nvidia::read), other.as_ref().map(other_cards::Counters::read));
        }
    }
}
