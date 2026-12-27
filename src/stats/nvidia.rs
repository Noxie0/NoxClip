//! NVIDIA cards, through the library that comes with their driver (NVML).

use std::ffi::c_void;

use windows::core::{s, w, PCSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

use super::{Card, Fan, Memory};

type Device = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

/// `nvmlMemory_v2_t`. Unlike the first one it does not count what the driver
/// keeps for itself as in use.
#[repr(C)]
#[derive(Default)]
struct MemoryInfo {
    version: u32,
    total: u64,
    reserved: u64,
    free: u64,
    used: u64,
}

const MEMORY_VERSION: u32 = size_of::<MemoryInfo>() as u32 | 2 << 24;
const ON_THE_CHIP: u32 = 0;
const GRAPHICS_CLOCK: u32 = 0;

type GetUtilization = unsafe extern "C" fn(Device, *mut Utilization) -> i32;
type GetTemperature = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type GetClock = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type GetNumber = unsafe extern "C" fn(Device, *mut u32) -> i32;
type GetMemory = unsafe extern "C" fn(Device, *mut MemoryInfo) -> i32;

pub(super) struct Nvidia {
    library: HMODULE,
    device: Device,
    shutdown: unsafe extern "C" fn() -> i32,
    utilization: GetUtilization,
    temperature: GetTemperature,
    memory: Option<GetMemory>,
    clock: Option<GetClock>,
    power: Option<GetNumber>,
    fan: Option<GetNumber>,
}

/// Looks up a function. `T` has to be the type it really has.
unsafe fn function<T: Copy>(library: HMODULE, name: PCSTR) -> Option<T> {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    GetProcAddress(library, name).map(|found| std::mem::transmute_copy(&found))
}

impl Nvidia {
    /// The card with the most memory: a laptop or an old second card is not
    /// what a game runs on.
    pub(super) fn open() -> Option<Self> {
        // SAFETY: the types are those of nvml.h. The library stays loaded for
        // as long as anything from it is used.
        unsafe {
            let library = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = Self::start(library);
            if found.is_none() {
                let _ = FreeLibrary(library);
            }
            found
        }
    }

    unsafe fn start(library: HMODULE) -> Option<Self> {
        let init: unsafe extern "C" fn() -> i32 = function(library, s!("nvmlInit_v2"))?;
        let shutdown = function(library, s!("nvmlShutdown"))?;
        let count: unsafe extern "C" fn(*mut u32) -> i32 = function(library, s!("nvmlDeviceGetCount_v2"))?;
        let handle: unsafe extern "C" fn(u32, *mut Device) -> i32 = function(library, s!("nvmlDeviceGetHandleByIndex_v2"))?;
        let mut card = Self {
            library,
            device: std::ptr::null_mut(),
            shutdown,
            utilization: function(library, s!("nvmlDeviceGetUtilizationRates"))?,
            temperature: function(library, s!("nvmlDeviceGetTemperature"))?,
            memory: function(library, s!("nvmlDeviceGetMemoryInfo_v2")),
            clock: function(library, s!("nvmlDeviceGetClockInfo")),
            power: function(library, s!("nvmlDeviceGetPowerUsage")),
            fan: function(library, s!("nvmlDeviceGetFanSpeed")),
        };
        if init() != 0 {
            // Nothing to shut down.
            std::mem::forget(card);
            return None;
        }
        let mut cards = 0;
        let _ = count(&mut cards);
        let mut largest = None;
        for index in 0..cards {
            let mut device = std::ptr::null_mut();
            if handle(index, &mut device) != 0 {
                continue;
            }
            card.device = device;
            let size = card.memory().map_or(0, |memory| memory.total);
            if largest.is_none_or(|(_, most)| size > most) {
                largest = Some((device, size));
            }
        }
        let Some((device, _)) = largest else {
            shutdown();
            std::mem::forget(card);
            return None;
        };
        card.device = device;
        Some(card)
    }

    pub(super) fn read(&self) -> Card {
        let mut load = Utilization::default();
        let mut degrees = 0;
        // SAFETY: the device came from this library, which is still loaded.
        let (load_known, degrees_known) = unsafe {
            ((self.utilization)(self.device, &mut load) == 0, (self.temperature)(self.device, ON_THE_CHIP, &mut degrees) == 0)
        };
        Card {
            load: load_known.then_some(load.gpu as f32),
            temperature: degrees_known.then_some(degrees as f32),
            memory: self.memory(),
            // SAFETY: as above.
            mhz: self.clock.and_then(|ask| number(|to| unsafe { ask(self.device, GRAPHICS_CLOCK, to) })),
            watts: self.power.and_then(|ask| number(|to| unsafe { ask(self.device, to) })).map(|milliwatts| milliwatts / 1_000.0),
            fan: self.fan.and_then(|ask| number(|to| unsafe { ask(self.device, to) })).map(|percent| Fan::Percent(percent as u32)),
        }
    }

    fn memory(&self) -> Option<Memory> {
        let mut info = MemoryInfo { version: MEMORY_VERSION, ..Default::default() };
        // SAFETY: as above; the struct says which version it is.
        let known = unsafe { self.memory?(self.device, &mut info) } == 0;
        known.then_some(Memory { used: info.used, total: info.total })
    }
}

/// What `ask` writes, if it says that it worked.
fn number(ask: impl FnOnce(*mut u32) -> i32) -> Option<f32> {
    let mut value = 0;
    (ask(&mut value) == 0).then_some(value as f32)
}

impl Drop for Nvidia {
    fn drop(&mut self) {
        // SAFETY: started in `open`, and nothing from it is used any more.
        unsafe {
            (self.shutdown)();
            let _ = FreeLibrary(self.library);
        }
    }
}
