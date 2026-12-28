//! Frames per second of every program, from the events Windows gives out when
//! a program hands over a finished picture (ETW, like PresentMon). Nothing is
//! put into the game.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use rewarp::stats::link::{Frames, POINTS, POINT_MS, TIMES};
use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW, CONTROLTRACE_HANDLE, ENABLE_TRACE_PARAMETERS,
    ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID, EVENT_RECORD,
    EVENT_TRACE_CONTROL, EVENT_TRACE_CONTROL_FLUSH, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, PROCESSTRACE_HANDLE, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;

const NAME: PCWSTR = w!("NoxClipFrames");
const SECOND: i64 = 10_000_000;
/// How far back the average and the slowest pictures go.
const KEPT: i64 = 60 * SECOND;
const POINT: i64 = POINT_MS as i64 * 10_000;

/// Who tells about a picture. An event can come from several for the same one,
/// so only the first of these that a program has counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Source {
    /// Direct3D 10 to 12, and Vulkan where the driver goes that way.
    Dxgi,
    Direct3D9,
    /// Everything else: Vulkan and OpenGL.
    Kernel,
}

struct Provider {
    source: Source,
    guid: GUID,
    keyword: u64,
    events: &'static [u16],
}

const PROVIDERS: [Provider; 3] = [
    // Present and PresentMultiplaneOverlay, when they begin.
    Provider { source: Source::Dxgi, guid: GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9), keyword: 0x2, events: &[42, 55] },
    Provider { source: Source::Direct3D9, guid: GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9), keyword: 0, events: &[1] },
    Provider { source: Source::Kernel, guid: GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d), keyword: 0x800_0000, events: &[184] },
];

/// The program only asks whether a picture could be shown.
const PRESENT_TEST: u32 = 1;

/// When the pictures of the last minute came. The key has the program, who
/// told, and what the pictures were shown in: a program can have several.
#[derive(Default)]
struct Pictures(HashMap<(u32, Source, u64), VecDeque<i64>>);

impl Pictures {
    fn shown(&mut self, pid: u32, source: Source, place: u64, at: i64) {
        let times = self.0.entry((pid, source, place)).or_default();
        // Those of two processor cores can come in the wrong order.
        let place = times.partition_point(|time| *time <= at);
        times.insert(place, at);
        while times.front().is_some_and(|first| *first < at - KEPT) {
            times.pop_front();
        }
    }

    /// Every program that shows any.
    fn programs(&mut self, now: i64) -> Vec<Frames> {
        // Two seconds: what is on its way arrives a little later, and a game
        // that hangs for a moment is still there.
        self.0.retain(|_, times| times.back().is_some_and(|last| *last > now - 2 * SECOND));
        let mut best: HashMap<u32, (Source, f32, &VecDeque<i64>)> = HashMap::new();
        for ((pid, source, _), times) in &self.0 {
            let Some(fps) = rate(times, SECOND) else { continue };
            let known = best.entry(*pid).or_insert((*source, fps, times));
            if *source < known.0 || *source == known.0 && fps > known.1 {
                *known = (*source, fps, times);
            }
        }
        let mut programs: Vec<Frames> = best.into_iter().map(|(pid, (_, fps, times))| frames_of(pid, fps, times)).collect();
        programs.sort_unstable_by_key(|frames| frames.pid);
        programs
    }
}

/// From the first to the last picture of this long, so it does not matter how
/// late the last ones were delivered.
fn rate(times: &VecDeque<i64>, over: i64) -> Option<f32> {
    let last = times.back()?;
    let from = times.partition_point(|time| *time < last - over);
    let took = last - times.get(from)?;
    (took > 0).then(|| ((times.len() - from - 1) as f64 * SECOND as f64 / took as f64) as f32)
}

fn frames_of(pid: u32, fps: f32, times: &VecDeque<i64>) -> Frames {
    let mut took: Vec<i64> = times.iter().zip(times.iter().skip(1)).map(|(from, to)| to - from).collect();
    took.sort_unstable_by(|a, b| b.cmp(a));
    Frames {
        pid,
        fps,
        average: rate(times, KEPT).unwrap_or(0.0),
        low_1: low(&took, 100),
        low_01: low(&took, 1_000),
        graph: graph(times),
        // In 0.01 ms, and only the lower half: it starts over twice a day.
        times: times.iter().skip(times.len().saturating_sub(TIMES)).map(|time| (time / 100) as u32).collect(),
    }
}

/// The frame rate of the slowest pictures, one of `each`. 0 until there are
/// enough to tell. `took` has the longest first.
fn low(took: &[i64], each: usize) -> f32 {
    let slowest = &took[..took.len() / each];
    let sum: i64 = slowest.iter().sum();
    if sum > 0 { (slowest.len() as f64 * SECOND as f64 / sum as f64) as f32 } else { 0.0 }
}

/// The longest wait for a picture at every point, up to the newest.
fn graph(times: &VecDeque<i64>) -> Vec<f32> {
    let mut points = vec![0.0f32; POINTS];
    let Some(end) = times.back().map(|last| last / POINT) else { return points };
    let start = end - POINTS as i64 + 1;
    for (to, from) in times.iter().rev().zip(times.iter().rev().skip(1)) {
        if to / POINT < start {
            break;
        }
        let ms = (to - from) as f32 / 10_000.0;
        for point in (from / POINT).max(start)..=to / POINT {
            let point = &mut points[(point - start) as usize];
            *point = point.max(ms);
        }
    }
    points
}

pub struct Trace {
    session: CONTROLTRACE_HANDLE,
    reader: PROCESSTRACE_HANDLE,
    thread: Option<JoinHandle<()>>,
    pictures: Arc<Mutex<Pictures>>,
}

/// The settings of a session with room for its name after them.
#[repr(C)]
struct Properties {
    settings: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

impl Properties {
    fn new() -> Self {
        // SAFETY: plain numbers, for which 0 is fine.
        let mut all: Self = unsafe { std::mem::zeroed() };
        all.settings.Wnode.BufferSize = size_of::<Self>() as u32;
        all.settings.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // The exact clock.
        all.settings.Wnode.ClientContext = 1;
        all.settings.BufferSize = 64;
        all.settings.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        all.settings.FlushTimer = 1;
        all.settings.LoggerNameOffset = std::mem::offset_of!(Self, name) as u32;
        all
    }
}

fn control(session: CONTROLTRACE_HANDLE, what: EVENT_TRACE_CONTROL) {
    let mut properties = Properties::new();
    // SAFETY: the struct is as large as it says and outlives the call.
    let _ = unsafe { ControlTraceW(session, NAME, std::ptr::from_mut(&mut properties).cast(), what) };
}

impl Trace {
    pub fn start() -> Result<Self, WIN32_ERROR> {
        let worked = |answer: WIN32_ERROR| if answer == ERROR_SUCCESS { Ok(()) } else { Err(answer) };
        // One that was left when this program was ended goes on without it.
        control(CONTROLTRACE_HANDLE::default(), EVENT_TRACE_CONTROL_STOP);
        let mut session = CONTROLTRACE_HANDLE::default();
        let mut properties = Properties::new();
        // SAFETY: as in `control`.
        worked(unsafe { StartTraceW(&mut session, NAME, std::ptr::from_mut(&mut properties).cast()) })?;
        let mut trace = Self { session, reader: PROCESSTRACE_HANDLE::default(), thread: None, pictures: Arc::default() };
        for provider in &PROVIDERS {
            worked(enable(session, provider))?;
        }
        trace.read()?;
        Ok(trace)
    }

    fn read(&mut self) -> Result<(), WIN32_ERROR> {
        let mut name: Vec<u16> = unsafe { NAME.as_wide() }.iter().copied().chain([0]).collect();
        let mut file = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        file.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        file.Anonymous2.EventRecordCallback = Some(on_event);
        // The thread below has a share in them, which lasts longer than the
        // last event.
        let pictures = self.pictures.clone();
        file.Context = Arc::as_ptr(&pictures).cast_mut().cast();
        // SAFETY: name and struct outlive the call.
        self.reader = unsafe { OpenTraceW(&mut file) };
        if self.reader.Value == u64::MAX {
            // SAFETY: only reads the error of this thread.
            return Err(unsafe { windows::Win32::Foundation::GetLastError() });
        }
        let reader = self.reader;
        self.thread = Some(std::thread::spawn(move || {
            // SAFETY: the reader is open. Returns when the session ends.
            let _ = unsafe { ProcessTrace(&[reader], None, None) };
            drop(pictures);
        }));
        Ok(())
    }

    pub fn programs(&self) -> Vec<Frames> {
        // Else they come when a buffer is full, or once a second.
        control(self.session, EVENT_TRACE_CONTROL_FLUSH);
        std::thread::sleep(std::time::Duration::from_millis(20));
        // SAFETY: takes nothing.
        let now = unsafe { GetSystemTimePreciseAsFileTime() };
        let now = i64::from(now.dwHighDateTime) << 32 | i64::from(now.dwLowDateTime);
        self.pictures.lock().map(|mut pictures| pictures.programs(now)).unwrap_or_default()
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        control(self.session, EVENT_TRACE_CONTROL_STOP);
        if let Some(thread) = self.thread.take() {
            // SAFETY: opened in `read`, closed once.
            let _ = unsafe { CloseTrace(self.reader) };
            let _ = thread.join();
        }
    }
}

/// Only the events we count: the kernel tells about far more.
fn enable(session: CONTROLTRACE_HANDLE, provider: &Provider) -> WIN32_ERROR {
    // `EVENT_FILTER_EVENT_ID`: 1 to let these in, how many, and their numbers.
    let mut ids: Vec<u16> = vec![1, provider.events.len() as u16];
    ids.extend(provider.events);
    let mut filter = EVENT_FILTER_DESCRIPTOR { Ptr: ids.as_ptr() as u64, Size: (ids.len() * 2) as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
    let parameters = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableFilterDesc: &mut filter,
        FilterDescCount: 1,
        ..Default::default()
    };
    const INFORMATION: u8 = 4;
    // SAFETY: everything pointed to outlives the call.
    unsafe {
        EnableTraceEx2(session, &provider.guid, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, INFORMATION, provider.keyword, 0, 0, Some(&parameters))
    }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows gives a valid record for the time of the call, and the
    // context is the one set in `read`.
    let (record, pictures) = unsafe { (&*record, &*(*record).UserContext.cast::<Mutex<Pictures>>()) };
    let head = &record.EventHeader;
    let Some(provider) = PROVIDERS.iter().find(|p| p.guid == head.ProviderId) else { return };
    if !provider.events.contains(&head.EventDescriptor.Id) || record.UserData.is_null() {
        return;
    }
    // SAFETY: the data is as long as the record says.
    let data = unsafe { std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength.into()) };
    const FROM_32_BIT: u16 = 0x20;
    let Some(place) = place_of(provider.source, data, head.Flags & FROM_32_BIT != 0) else { return };
    if let Ok(mut pictures) = pictures.lock() {
        pictures.shown(head.ProcessId, provider.source, place, head.TimeStamp);
    }
}

/// What a picture was shown in. `None` if none was.
fn place_of(source: Source, data: &[u8], from_32_bit: bool) -> Option<u64> {
    if source == Source::Kernel {
        // The graphics context comes first.
        return Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?).into());
    }
    // The swap chain, a pointer of that program, and then the flags.
    let pointer = if from_32_bit { 4 } else { 8 };
    let mut chain = [0; 8];
    chain[..pointer].copy_from_slice(data.get(..pointer)?);
    let flags = u32::from_le_bytes(data.get(pointer..pointer + 4)?.try_into().ok()?);
    (source != Source::Dxgi || flags & PRESENT_TEST == 0).then_some(u64::from_le_bytes(chain))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This many frames per second for some seconds, up to `until`.
    fn play(pictures: &mut Pictures, pid: u32, source: Source, place: u64, fps: i64, until: i64) {
        for n in (0..fps * 3).rev() {
            pictures.shown(pid, source, place, until - n * SECOND / fps);
        }
    }

    #[test]
    fn the_rate_is_that_of_the_last_second() {
        let (mut pictures, now) = (Pictures::default(), 100 * SECOND);
        play(&mut pictures, 1, Source::Dxgi, 5, 144, now - 3 * SECOND);
        play(&mut pictures, 1, Source::Dxgi, 5, 60, now);
        let programs = pictures.programs(now);
        assert_eq!(programs.len(), 1);
        assert!((programs[0].fps - 60.0).abs() < 0.1, "{programs:?}");
        assert!((programs[0].average - 102.0).abs() < 0.5, "over both: {programs:?}");
        // The last events are still on their way.
        assert!((pictures.programs(now + SECOND / 2)[0].fps - 60.0).abs() < 0.1);
        assert!(pictures.programs(now + 3 * SECOND).is_empty(), "it stopped");
        assert!(pictures.0.is_empty(), "and is forgotten");
    }

    #[test]
    fn a_picture_told_twice_counts_once() {
        let (mut pictures, now) = (Pictures::default(), 100 * SECOND);
        // Windows itself may report more than the game shows.
        play(&mut pictures, 1, Source::Kernel, 9, 200, now);
        play(&mut pictures, 1, Source::Dxgi, 5, 100, now);
        // A launcher window of the same program.
        play(&mut pictures, 1, Source::Dxgi, 6, 10, now);
        play(&mut pictures, 2, Source::Kernel, 9, 75, now);
        let rates: Vec<_> = pictures.programs(now).iter().map(|f| (f.pid, f.fps.round() as u32)).collect();
        assert_eq!(rates, [(1, 100), (2, 75)]);
    }

    #[test]
    fn one_picture_is_no_rate() {
        let mut pictures = Pictures::default();
        pictures.shown(1, Source::Dxgi, 5, SECOND);
        assert!(pictures.programs(SECOND).is_empty());
    }

    #[test]
    fn the_lows_are_those_of_the_slowest_pictures() {
        // 10 ms each, but ten of 20 ms and one of 100 ms.
        let mut took = vec![100_000i64; 989];
        took.splice(0..0, [200_000; 10]);
        took.insert(0, 1_000_000);
        assert_eq!(took.len(), 1_000);
        assert!((low(&took, 100) - 10_000.0 / 280.0).abs() < 0.01, "ten of them");
        assert_eq!(low(&took, 1_000), 10.0);
        assert_eq!(low(&took[..99], 100), 0.0, "too few to tell");
    }

    #[test]
    fn a_hitch_shows_in_the_graph() {
        let (mut pictures, end) = (Pictures::default(), 100 * SECOND);
        // 100 per second, and nothing for 200 ms one second before the end.
        for n in (0..1_000).filter(|n| !(101..120).contains(n)) {
            pictures.shown(1, Source::Dxgi, 5, end - n * SECOND / 100);
        }
        let graph = &pictures.programs(end)[0].graph;
        assert_eq!(graph.len(), POINTS);
        assert!(graph.iter().all(|ms| *ms >= 9.9), "no holes: {graph:?}");
        let hitch = graph.iter().filter(|ms| **ms > 150.0).count();
        assert!((4..=5).contains(&hitch), "as long as it took: {hitch}");
        assert!((graph[POINTS - 1] - 10.0).abs() < 0.1);
    }

    #[test]
    fn events_in_the_wrong_order_do_no_harm() {
        let mut pictures = Pictures::default();
        for at in [1, 3, 2, 4] {
            pictures.shown(1, Source::Dxgi, 5, at * SECOND / 10);
        }
        let program = &pictures.programs(SECOND)[0];
        assert_eq!(program.fps, 10.0);
        assert_eq!(program.times, [10_000, 20_000, 30_000, 40_000], "in 0.01 ms");
    }

    #[test]
    fn events_are_read_for_both_kinds_of_programs() {
        let wide = [1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 9, 9, 9, 9];
        assert_eq!(place_of(Source::Dxgi, &wide, false), Some(0x0807_0605_0403_0201));
        let narrow = [1, 2, 3, 4, 0, 0, 0, 0, 9, 9, 9, 9];
        assert_eq!(place_of(Source::Dxgi, &narrow, true), Some(0x0403_0201));
        let mut test = wide;
        test[8] = 1;
        assert_eq!(place_of(Source::Dxgi, &test, false), None, "nothing was shown");
        assert_eq!(place_of(Source::Direct3D9, &test, false), Some(0x0807_0605_0403_0201));
        assert_eq!(place_of(Source::Kernel, &wide, false), Some(0x0403_0201));
        assert_eq!(place_of(Source::Dxgi, &wide[..9], false), None, "cut off");
    }
}
