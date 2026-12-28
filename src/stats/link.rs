//! Between the recorder and the helper with admin rights. The helper writes
//! what it measures onto a [`Board`] that everybody signed in can read. It takes
//! nothing in: all it looks at is whether [`Wanted`] still exists, and it ends
//! when that is gone.

use std::sync::atomic::{fence, AtomicI32, AtomicU32, Ordering};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, HANDLE, HLOCAL, INVALID_HANDLE_VALUE};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};

const BOARD: PCWSTR = w!("Local\\NoxClipSensorsBoard");
const WANTED: PCWSTR = w!("Local\\NoxClipSensorsWanted");
/// Windows and administrators may do everything, whoever is signed in at this
/// PC may read.
const RULES: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)";
/// Older than this, and the helper is gone.
const STALE_MS: u32 = 3_000;
const UNKNOWN: i32 = i32::MIN;
/// Programs that show pictures at the same time. A PC has far fewer.
pub const PROGRAMS: usize = 32;
/// Points of the graph, and the time each stands for.
pub const POINTS: usize = 100;
pub const POINT_MS: u32 = 50;
/// The last pictures of each program, enough for more than a second at 1500 a
/// second.
pub const TIMES: usize = 2_048;
/// Numbers for each program before its graph.
const NUMBERS: usize = 5;

/// Changes to this need a new [`super::helper::VERSION`].
#[repr(C)]
struct Shared {
    version: AtomicU32,
    /// Odd while it is written.
    turn: AtomicU32,
    beat: AtomicU32,
    /// Tenths of a degree Celsius.
    cpu: AtomicI32,
    /// Tenths of a watt.
    cpu_power: AtomicI32,
    count: AtomicU32,
    /// Process id, tenths of the four frame rates, and the graph in 0.01 ms.
    programs: [[AtomicU32; NUMBERS + POINTS]; PROGRAMS],
    /// Of each program how many, and then when its last pictures came.
    times: [[AtomicU32; 1 + TIMES]; PROGRAMS],
}

/// The pictures one program shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frames {
    pub pid: u32,
    /// Frames per second, in the last second.
    pub fps: f32,
    /// In the last minute: of all, of the slowest hundredth, and of the
    /// slowest thousandth.
    pub average: f32,
    pub low_1: f32,
    pub low_01: f32,
    /// The longest time between two pictures in each [`POINT_MS`], in
    /// milliseconds. The newest comes last.
    pub graph: Vec<f32>,
    /// When the last pictures came, in 0.01 ms on a clock that starts over.
    /// Oldest first. Empty unless read with [`Board::times_of`].
    pub times: Vec<u32>,
}

impl Frames {
    fn write(&self, to: &[AtomicU32; NUMBERS + POINTS]) {
        let tenths = [self.fps, self.average, self.low_1, self.low_01].map(|fps| (fps * 10.0).round() as u32);
        let graph = (0..POINTS).map(|i| self.graph.get(i).map_or(0, |ms| (ms * 100.0).round() as u32));
        for (place, value) in to.iter().zip([self.pid].into_iter().chain(tenths).chain(graph)) {
            place.store(value, Ordering::Relaxed);
        }
    }

    fn read(from: &[AtomicU32; NUMBERS + POINTS]) -> Self {
        let number = |i: usize| from[i].load(Ordering::Relaxed);
        let tenths = |i| number(i) as f32 / 10.0;
        let graph = (NUMBERS..NUMBERS + POINTS).map(|i| number(i) as f32 / 100.0).collect();
        Self { pid: number(0), fps: tenths(1), average: tenths(2), low_1: tenths(3), low_01: tenths(4), graph, times: Vec::new() }
    }

    fn write_times(&self, to: &[AtomicU32; 1 + TIMES]) {
        let last = &self.times[self.times.len().saturating_sub(TIMES)..];
        to[0].store(last.len() as u32, Ordering::Relaxed);
        for (place, time) in to[1..].iter().zip(last) {
            place.store(*time, Ordering::Relaxed);
        }
    }
}

/// What the helper measured last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sensors {
    pub cpu_temperature: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub programs: Vec<Frames>,
}

impl Sensors {
    pub fn frames_of(&self, pid: u32) -> Option<&Frames> {
        self.programs.iter().find(|frames| frames.pid == pid)
    }
}

/// Tenths, for numbers that can be unknown.
fn tenths(value: Option<f32>) -> i32 {
    value.map_or(UNKNOWN, |value| (value * 10.0).round() as i32)
}

fn from_tenths(value: i32) -> Option<f32> {
    (value != UNKNOWN).then_some(value as f32 / 10.0)
}

pub struct Board {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// SAFETY: all that is behind the pointer are atomics.
unsafe impl Send for Board {}

impl Board {
    /// For the helper. `None` if there is one already.
    pub fn create() -> Option<Self> {
        Self::create_named(BOARD)
    }

    /// For the recorder. `None` while no helper runs.
    pub fn open() -> Option<Self> {
        Self::open_named(BOARD)
    }

    fn create_named(name: PCWSTR) -> Option<Self> {
        let mut rules = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text and all structs outlive the calls; the rules are
        // given back after their only use.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(RULES), SDDL_REVISION_1, &mut rules, None).ok()?;
            let access = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: rules.0, bInheritHandle: false.into() };
            let mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&access), PAGE_READWRITE, 0, size_of::<Shared>() as u32, name);
            let existed = GetLastError() == ERROR_ALREADY_EXISTS;
            LocalFree(HLOCAL(rules.0));
            let mapping = mapping.ok()?;
            if existed {
                let _ = CloseHandle(mapping);
                return None;
            }
            let board = Self::view(mapping, FILE_MAP_WRITE | FILE_MAP_READ)?;
            board.shared().version.store(super::helper::VERSION, Ordering::Release);
            Some(board)
        }
    }

    fn open_named(name: PCWSTR) -> Option<Self> {
        // SAFETY: only asks for a mapping by name.
        let mapping = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, name) }.ok()?;
        Self::view(mapping, FILE_MAP_READ)
    }

    /// Fails for a mapping that is too small to be ours.
    fn view(mapping: HANDLE, access: windows::Win32::System::Memory::FILE_MAP) -> Option<Self> {
        // SAFETY: the mapping is ours to use and to close.
        let view = unsafe { MapViewOfFile(mapping, access, 0, 0, size_of::<Shared>()) };
        if view.Value.is_null() {
            // SAFETY: as above.
            let _ = unsafe { CloseHandle(mapping) };
            return None;
        }
        Some(Self { mapping, view })
    }

    fn shared(&self) -> &Shared {
        // SAFETY: the view is as large as the struct, page aligned, and lives
        // as long as `self`. Every pattern of bits is a valid atomic.
        unsafe { &*self.view.Value.cast::<Shared>() }
    }

    /// Only for the one who created it.
    pub fn write(&self, sensors: &Sensors) {
        let to = self.shared();
        to.turn.fetch_add(1, Ordering::AcqRel);
        fence(Ordering::SeqCst);
        to.cpu.store(tenths(sensors.cpu_temperature), Ordering::Relaxed);
        to.cpu_power.store(tenths(sensors.cpu_watts), Ordering::Relaxed);
        for (place, frames) in to.programs.iter().zip(&sensors.programs) {
            frames.write(place);
        }
        for (place, frames) in to.times.iter().zip(&sensors.programs) {
            frames.write_times(place);
        }
        to.count.store(sensors.programs.len().min(PROGRAMS) as u32, Ordering::Relaxed);
        to.beat.store(ticks(), Ordering::Relaxed);
        to.turn.fetch_add(1, Ordering::Release);
    }

    /// `None` if the helper has written nothing for a while, or is another
    /// version.
    pub fn read(&self) -> Option<Sensors> {
        self.read_whole(|from| {
            let count = (from.count.load(Ordering::Relaxed) as usize).min(PROGRAMS);
            Sensors {
                cpu_temperature: from_tenths(from.cpu.load(Ordering::Relaxed)),
                cpu_watts: from_tenths(from.cpu_power.load(Ordering::Relaxed)),
                programs: from.programs[..count].iter().map(Frames::read).collect(),
            }
        })
    }

    /// [`Frames::times`] of one program, which are left out of [`Self::read`].
    /// Empty if it shows nothing.
    pub fn times_of(&self, pid: u32) -> Option<Vec<u32>> {
        self.read_whole(|from| {
            let count = (from.count.load(Ordering::Relaxed) as usize).min(PROGRAMS);
            let place = from.programs[..count].iter().position(|program| program[0].load(Ordering::Relaxed) == pid);
            place.map_or_else(Vec::new, |place| {
                let times = &from.times[place];
                let count = (times[0].load(Ordering::Relaxed) as usize).min(TIMES);
                times[1..=count].iter().map(|time| time.load(Ordering::Relaxed)).collect()
            })
        })
    }

    /// Reads until nothing was written in between.
    fn read_whole<T>(&self, read: impl Fn(&Shared) -> T) -> Option<T> {
        let from = self.shared();
        if from.version.load(Ordering::Acquire) != super::helper::VERSION {
            return None;
        }
        for _ in 0..100 {
            let turn = from.turn.load(Ordering::Acquire);
            if turn % 2 == 1 {
                std::thread::yield_now();
                continue;
            }
            let found = read(from);
            let beat = from.beat.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if from.turn.load(Ordering::Relaxed) == turn {
                let fresh = turn > 0 && ticks().wrapping_sub(beat) < STALE_MS;
                return fresh.then_some(found);
            }
        }
        None
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        // SAFETY: both were made with `self` and are given back once.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
        }
    }
}

fn ticks() -> u32 {
    // SAFETY: takes nothing.
    unsafe { GetTickCount() }
}

/// As long as somebody has one of these, the helper goes on.
pub struct Wanted(HANDLE);

// SAFETY: a handle belongs to the program, not to a thread.
unsafe impl Send for Wanted {}

impl Wanted {
    pub fn new() -> Option<Self> {
        // SAFETY: a constant name.
        unsafe { CreateEventW(None, true, false, WANTED) }.ok().map(Self)
    }

    pub fn by_anybody() -> bool {
        // SAFETY: as above; the handle is closed at once.
        unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, WANTED).map(|event| drop(CloseHandle(event))) }.is_ok()
    }
}

impl Drop for Wanted {
    fn drop(&mut self) {
        // SAFETY: ours, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let name = HSTRING::from(format!("Local\\NoxClipBoardTest{}", std::process::id()));
        let name = PCWSTR(name.as_ptr());
        assert!(Board::open_named(name).is_none());
        let helper = Board::create_named(name).unwrap();
        assert!(Board::create_named(name).is_none(), "only one writes");
        let reader = Board::open_named(name).unwrap();
        assert_eq!(reader.read(), None, "nothing was measured yet");

        let frames = |pid, fps: f32| Frames { pid, fps, average: fps - 1.0, low_1: fps / 2.0, low_01: 9.5, graph: (0..POINTS).map(|n| n as f32 / 4.0).collect(), times: Vec::new() };
        let sensors = Sensors { cpu_temperature: Some(61.5), cpu_watts: Some(88.1), programs: vec![frames(7, 144.0), frames(9, 60.0)] };
        helper.write(&sensors);
        let read = reader.read().unwrap();
        assert_eq!(read, sensors);
        assert_eq!((read.frames_of(9), read.frames_of(8)), (Some(&sensors.programs[1]), None));

        // More programs than there is room for.
        helper.write(&Sensors { programs: (0..200).map(|n| frames(n, 1.0)).collect(), ..Default::default() });
        let read = reader.read().unwrap();
        assert_eq!((read.cpu_temperature, read.programs.len()), (None, PROGRAMS));

        // Only the last ones fit.
        let long = Frames { times: (0..5_000).collect(), ..frames(3, 60.0) };
        helper.write(&Sensors { programs: vec![frames(1, 1.0), long], ..Default::default() });
        assert_eq!(reader.times_of(3).unwrap(), (5_000 - TIMES as u32..5_000).collect::<Vec<_>>());
        assert_eq!((reader.times_of(1), reader.times_of(2)), (Some(Vec::new()), Some(Vec::new())));
        assert!(reader.read().unwrap().programs[1].times.is_empty(), "the overlay does not need them");

        helper.shared().beat.store(ticks().wrapping_sub(STALE_MS), Ordering::Relaxed);
        assert_eq!(reader.read(), None, "the helper is gone");
        helper.write(&sensors);
        helper.shared().version.store(0, Ordering::Relaxed);
        assert_eq!(reader.read(), None, "another version");
    }
}
