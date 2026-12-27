//! The temperature and power of the processor, through PawnIO: a signed driver that only
//! runs signed modules. The two in `assets/pawnio` are part of the project
//! PawnIO.Modules (LGPL 2.1). Without the driver there is no temperature; it is
//! never installed from here.

use std::arch::x86_64::__cpuid;
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::System::IO::DeviceIoControl;

const AMD_MODULE: &[u8] = include_bytes!("../../../assets/pawnio/AMDFamily17.bin");
const INTEL_MODULE: &[u8] = include_bytes!("../../../assets/pawnio/IntelMSR.bin");

const DEVICE: u32 = 41_394 << 16;
const LOAD_MODULE: u32 = DEVICE | 0x821 << 2;
const CALL_FUNCTION: u32 = DEVICE | 0x841 << 2;
const NAME_LENGTH: usize = 32;

/// Where AMD processors from the first Ryzen on keep it.
const AMD_TEMPERATURE: u64 = 0x0005_9800;
const INTEL_TARGET: u64 = 0x1A2;
const INTEL_PACKAGE_STATUS: u64 = 0x1B1;
/// The unit of the energy it has used, and that energy.
const AMD_ENERGY: [u64; 2] = [0xC001_0299, 0xC001_029B];
const INTEL_ENERGY: [u64; 2] = [0x606, 0x611];

#[derive(Clone, Copy)]
enum Maker {
    /// With what this model adds to its temperature.
    Amd { added: f32 },
    Intel,
}

pub struct Processor {
    driver: HANDLE,
    /// Programs that read sensors take turns with this one.
    turn: Option<HANDLE>,
    maker: Maker,
    /// Joule for each step of the counter.
    energy_unit: Option<f64>,
    energy: Option<(u32, Instant)>,
}

impl Processor {
    /// `None` without the driver, or for a processor it does not know.
    pub fn open() -> Option<Self> {
        let (maker, module) = match maker().as_str() {
            "AuthenticAMD" => (Maker::Amd { added: added_by(&model()) }, AMD_MODULE),
            "GenuineIntel" => (Maker::Intel, INTEL_MODULE),
            _ => return None,
        };
        // SAFETY: constant names; the handles are closed in `drop`.
        let mut processor = unsafe {
            let access = GENERIC_READ.0 | GENERIC_WRITE.0;
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
            let driver = CreateFileW(w!(r"\\?\GLOBALROOT\Device\PawnIO"), access, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            Self { driver, turn: CreateMutexW(None, false, w!("Global\\Access_PCI")).ok(), maker, energy_unit: None, energy: None }
        };
        processor.control(LOAD_MODULE, module, &mut [])?;
        // A processor that does not answer now never will.
        processor.temperature()?;
        processor.energy_unit = processor.msr(processor.energy_registers()[0]).map(energy_unit);
        Some(processor)
    }

    fn energy_registers(&self) -> [u64; 2] {
        if matches!(self.maker, Maker::Intel) { INTEL_ENERGY } else { AMD_ENERGY }
    }

    fn msr(&self, register: u64) -> Option<u64> {
        self.call("ioctl_read_msr", register)
    }

    /// Since the last time this was asked.
    pub fn watts(&mut self) -> Option<f32> {
        let unit = self.energy_unit?;
        let (now, at) = (self.msr(self.energy_registers()[1])? as u32, Instant::now());
        let (before, then) = self.energy.replace((now, at))?;
        let watts = f64::from(now.wrapping_sub(before)) * unit / at.duration_since(then).as_secs_f64();
        (0.1..2_000.0).contains(&watts).then_some(watts as f32)
    }

    /// Degrees Celsius.
    pub fn temperature(&self) -> Option<f32> {
        let degrees = match self.maker {
            Maker::Amd { added } => amd_degrees(self.in_turn(|| self.call("ioctl_read_smn", AMD_TEMPERATURE))? as u32, added),
            Maker::Intel => intel_degrees(self.msr(INTEL_TARGET)?, self.msr(INTEL_PACKAGE_STATUS)?)?,
        };
        (1.0..150.0).contains(&degrees).then_some(degrees)
    }

    fn in_turn<T>(&self, read: impl FnOnce() -> Option<T>) -> Option<T> {
        let turn = self.turn?;
        // SAFETY: the mutex is open for as long as `self`.
        let mine = unsafe { WaitForSingleObject(turn, 50) };
        if mine != WAIT_OBJECT_0 && mine != WAIT_ABANDONED {
            return None;
        }
        let value = read();
        // SAFETY: it is this thread's turn.
        let _ = unsafe { ReleaseMutex(turn) };
        value
    }

    fn call(&self, function: &str, number: u64) -> Option<u64> {
        let mut input = [0; NAME_LENGTH + 8];
        input[..function.len()].copy_from_slice(function.as_bytes());
        input[NAME_LENGTH..].copy_from_slice(&number.to_le_bytes());
        let mut output = [0; 8];
        (self.control(CALL_FUNCTION, &input, &mut output)? == 8).then(|| u64::from_le_bytes(output))
    }

    /// Gives how many bytes came back.
    fn control(&self, code: u32, input: &[u8], output: &mut [u8]) -> Option<u32> {
        let mut returned = 0;
        let out = (!output.is_empty()).then(|| output.as_mut_ptr().cast());
        // SAFETY: both buffers are as long as given and outlive the call.
        unsafe { DeviceIoControl(self.driver, code, Some(input.as_ptr().cast()), input.len() as u32, out, output.len() as u32, Some(&mut returned), None) }.ok()?;
        Some(returned)
    }
}

impl Drop for Processor {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once.
        unsafe {
            let _ = CloseHandle(self.driver);
            if let Some(turn) = self.turn {
                let _ = CloseHandle(turn);
            }
        }
    }
}

/// The register has it as a power of one half.
fn energy_unit(register: u64) -> f64 {
    0.5f64.powi((register >> 8 & 0x1F) as i32)
}

fn amd_degrees(value: u32, added: f32) -> f32 {
    const OTHER_RANGE: u32 = 0x80000;
    const OTHER_POINT: u32 = 0x30000;
    let degrees = (value >> 21) as f32 * 0.125;
    let shifted = value & OTHER_RANGE != 0 || value & OTHER_POINT == OTHER_POINT;
    degrees - if shifted { 49.0 } else { 0.0 } - added
}

/// It says how far it is from its limit.
fn intel_degrees(target: u64, status: u64) -> Option<f32> {
    const VALID: u64 = 1 << 31;
    let limit = (target >> 16 & 0xFF) as f32;
    let below = (status >> 16 & 0x7F) as f32;
    (status & VALID != 0 && limit > 0.0).then_some(limit - below)
}

/// Some early models report more than they have, so that all fans are the same
/// (the table is that of k10temp in Linux).
fn added_by(model: &str) -> f32 {
    const TABLE: [(&str, f32); 6] =
        [("1600X", 20.0), ("1700X", 20.0), ("1800X", 20.0), ("2700X", 10.0), ("Threadripper 19", 27.0), ("Threadripper 29", 27.0)];
    TABLE.iter().find(|(name, _)| model.contains(name)).map_or(0.0, |(_, added)| *added)
}

fn maker() -> String {
    // SAFETY: every 64-bit processor has it.
    #[allow(unused_unsafe)]
    let id = unsafe { __cpuid(0) };
    text(&[id.ebx, id.edx, id.ecx])
}

fn model() -> String {
    // SAFETY: as above; asked only for AMD, which has these.
    #[allow(unused_unsafe)]
    let parts: Vec<u32> = (0x8000_0002..=0x8000_0004)
        .map(|leaf| unsafe { __cpuid(leaf) })
        .flat_map(|id| [id.eax, id.ebx, id.ecx, id.edx])
        .collect();
    text(&parts)
}

fn text(parts: &[u32]) -> String {
    let bytes: Vec<u8> = parts.iter().flat_map(|part| part.to_le_bytes()).take_while(|byte| *byte != 0).collect();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_values_become_degrees() {
        assert_eq!(amd_degrees(500 << 21, 0.0), 62.5);
        assert_eq!(amd_degrees(888 << 21 | 0x80000, 0.0), 62.0);
        assert_eq!(amd_degrees(888 << 21 | 0x30000, 0.0), 62.0);
        assert_eq!(amd_degrees(888 << 21 | 0x10000, 0.0), 111.0, "only both bits together");
        assert_eq!(amd_degrees(656 << 21, 20.0), 62.0);
    }

    #[test]
    fn the_energy_unit_is_read() {
        assert_eq!(energy_unit(0x000A_1003), 1.0 / 65_536.0);
        assert_eq!(energy_unit(0x000A_0E03), 1.0 / 16_384.0);
    }

    #[test]
    fn intel_values_become_degrees() {
        assert_eq!(intel_degrees(100 << 16, 1 << 31 | 38 << 16), Some(62.0));
        assert_eq!(intel_degrees(100 << 16, 38 << 16), None, "not valid");
        assert_eq!(intel_degrees(0, 1 << 31 | 38 << 16), None, "the limit is not known");
    }

    #[test]
    fn only_early_models_add_something() {
        assert_eq!(added_by("AMD Ryzen 7 5800X3D 8-Core Processor"), 0.0);
        assert_eq!(added_by("AMD Ryzen 7 2700X Eight-Core Processor"), 10.0);
        assert_eq!(added_by("AMD Ryzen Threadripper 2990WX 32-Core Processor"), 27.0);
        assert_eq!(added_by("AMD Ryzen Threadripper 3970X 32-Core Processor"), 0.0);
    }

    #[test]
    fn this_processor_has_a_name() {
        assert!(!maker().is_empty());
    }
}
