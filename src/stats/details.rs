//! What only the expanded overlay shows: the clock and the busiest core of the
//! processor, the network, and the memory of the game.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

use super::counters::{Counter, Query};

/// `None` is what this PC does not tell.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Details {
    pub cpu_mhz: Option<f32>,
    /// Percent.
    pub busiest_core: Option<f32>,
    /// Bytes per second.
    pub download: Option<f64>,
    pub upload: Option<f64>,
}

pub(super) struct DetailCounters {
    query: Query,
    base_mhz: Option<Counter>,
    /// Percent of the base clock.
    speed: Option<Counter>,
    cores: Option<Counter>,
    received: Option<Counter>,
    sent: Option<Counter>,
}

impl DetailCounters {
    pub(super) fn open() -> Option<Self> {
        let query = Query::new()?;
        let counters = Self {
            base_mhz: query.add(r"\Processor Information(*)\Processor Frequency"),
            speed: query.add(r"\Processor Information(*)\% Processor Performance"),
            cores: query.add(r"\Processor(*)\% Processor Time"),
            received: query.add(r"\Network Interface(*)\Bytes Received/sec"),
            sent: query.add(r"\Network Interface(*)\Bytes Sent/sec"),
            query,
        };
        counters.query.collect();
        Some(counters)
    }

    pub(super) fn read(&self) -> Details {
        if !self.query.collect() {
            return Details::default();
        }
        let values = |counter: Option<Counter>| counter.and_then(|counter| self.query.values(counter)).unwrap_or_default();
        let total = |counter| values(counter).into_iter().find(|(name, _)| name == "_total").map(|(_, value)| value);
        Details {
            cpu_mhz: total(self.base_mhz).zip(total(self.speed)).map(|(base, percent)| (base * percent / 100.0) as f32),
            busiest_core: highest(&values(self.cores)).map(|load| load.clamp(0.0, 100.0) as f32),
            download: highest(&values(self.received)),
            upload: highest(&values(self.sent)),
        }
    }
}

/// Of a single one. Virtual network cards count the same bytes once more, so
/// adding them up would be wrong.
fn highest(values: &[(String, f64)]) -> Option<f64> {
    values.iter().filter(|(name, _)| name != "_total").map(|(_, value)| *value).reduce(f64::max)
}

/// Bytes of memory a program has in use.
pub fn memory_of(pid: u32) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: the struct is as large as given, and the handle is closed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let known = GetProcessMemoryInfo(process, &mut counters, size_of::<PROCESS_MEMORY_COUNTERS>() as u32).is_ok();
        let _ = CloseHandle(process);
        known.then_some(counters.WorkingSetSize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_total_is_no_core() {
        let of = |values: &[(&str, f64)]| highest(&values.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect::<Vec<_>>());
        assert_eq!(of(&[("0", 20.0), ("1", 90.0), ("_total", 95.0)]), Some(90.0));
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn this_program_uses_memory() {
        assert!(memory_of(std::process::id()).is_some_and(|bytes| bytes > 1 << 20));
        assert_eq!(memory_of(u32::MAX), None);
    }
}
