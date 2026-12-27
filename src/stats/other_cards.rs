//! Cards of any maker, by what Windows itself knows: the counters the Task
//! Manager shows, and the temperature from the driver.

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

use super::counters::{Counter, Query};
use super::{Card, Fan, Memory};

pub(super) struct Counters {
    query: Query,
    engines: Counter,
    memory: Counter,
    card: LUID,
    memory_total: u64,
}

impl Counters {
    /// The card with the most memory of its own.
    pub(super) fn open() -> Option<Self> {
        let (card, memory_total) = largest_card()?;
        let query = Query::new()?;
        let engines = query.add(r"\GPU Engine(*engtype_3D)\Utilization Percentage")?;
        let memory = query.add(r"\GPU Adapter Memory(*)\Dedicated Usage")?;
        // Loads are counted from here on.
        query.collect();
        Some(Self { query, engines, memory, card, memory_total })
    }

    pub(super) fn read(&self) -> Card {
        let fresh = self.query.collect();
        let ours = name_part(self.card);
        // One value for each program that uses the card.
        let sum = |counter| {
            let all = fresh.then(|| self.query.values(counter)).flatten()?;
            Some(all.iter().filter(|(name, _)| name.contains(&ours)).map(|(_, value)| value).sum::<f64>())
        };
        let driver = ask_driver(self.card);
        Card {
            load: sum(self.engines).map(|load| load.min(100.0) as f32),
            temperature: driver.as_ref().map(|d| d.temperature as f32 / 10.0).filter(|degrees| *degrees > 0.0),
            memory: sum(self.memory).filter(|_| self.memory_total > 0).map(|used| Memory { used: used as u64, total: self.memory_total }),
            fan: driver.map(|d| Fan::Rpm(d.fan_rpm)).filter(|fan| *fan != Fan::Rpm(0)),
            ..Default::default()
        }
    }
}
fn largest_card() -> Option<(LUID, u64)> {
    // SAFETY: COM calls with checked results.
    let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok()?;
    let cards = (0..)
        .map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok())
        .filter_map(|card| unsafe { card.GetDesc1() }.ok())
        .filter(|card| card.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
        .map(|card| (card.AdapterLuid, card.DedicatedVideoMemory as u64));
    first_largest(cards)
}

/// The first of two that are the same: it has the main screen.
fn first_largest(cards: impl Iterator<Item = (LUID, u64)>) -> Option<(LUID, u64)> {
    cards.reduce(|best, next| if next.1 > best.1 { next } else { best })
}

/// How the counters name a card, in small letters.
fn name_part(card: LUID) -> String {
    format!("luid_0x{:08x}_0x{:08x}", card.HighPart, card.LowPart)
}

/// `D3DKMT_ADAPTER_PERFDATA`.
#[repr(C)]
#[derive(Default)]
struct PerfData {
    physical_card: u32,
    memory_hz: u64,
    max_memory_hz: u64,
    max_memory_hz_overclocked: u64,
    memory_bandwidth: u64,
    pcie_bandwidth: u64,
    fan_rpm: u32,
    power: u32,
    /// Tenths of a degree Celsius; 0 if the driver does not say.
    temperature: u32,
    power_state_override: u8,
}

#[repr(C)]
struct OpenCard {
    luid: LUID,
    handle: u32,
}

#[repr(C)]
struct AskCard {
    handle: u32,
    what: u32,
    data: *mut PerfData,
    size: u32,
}

/// `KMTQAITYPE_ADAPTERPERFDATA`
const PERF_DATA: u32 = 62;

#[link(name = "gdi32")]
extern "system" {
    fn D3DKMTOpenAdapterFromLuid(open: *mut OpenCard) -> i32;
    fn D3DKMTQueryAdapterInfo(ask: *const AskCard) -> i32;
    fn D3DKMTCloseAdapter(handle: *const u32) -> i32;
}

fn ask_driver(card: LUID) -> Option<PerfData> {
    let mut open = OpenCard { luid: card, handle: 0 };
    let mut data = PerfData::default();
    // SAFETY: the structs are those of d3dkmthk.h and outlive the calls. The
    // card is closed again.
    let known = unsafe {
        if D3DKMTOpenAdapterFromLuid(&mut open) < 0 {
            return None;
        }
        let ask = AskCard { handle: open.handle, what: PERF_DATA, data: &mut data, size: size_of::<PerfData>() as u32 };
        let known = D3DKMTQueryAdapterInfo(&ask) >= 0;
        D3DKMTCloseAdapter(&open.handle);
        known
    };
    known.then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_are_named_like_the_counters() {
        assert_eq!(name_part(LUID { LowPart: 0x1_2AB, HighPart: 0 }), "luid_0x00000000_0x000012ab");
    }

    #[test]
    fn the_first_of_two_same_cards_counts() {
        let card = |n, memory| (LUID { LowPart: n, HighPart: 0 }, memory);
        assert_eq!(first_largest([card(1, 2), card(2, 8), card(3, 8)].into_iter()), Some(card(2, 8)));
        assert_eq!(first_largest([].into_iter()), None);
    }
}
