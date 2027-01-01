//! What a program died of, for the log: a crash that is no panic of ours comes
//! mostly from the graphics driver, and the name of the file says so.

use std::ffi::c_void;
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The log may be in use by whatever crashed, and then never gets free.
const WRITTEN_WITHIN: Duration = Duration::from_millis(300);

/// What Windows hands to a filter: it points to a record of what happened.
pub type What = *const *const Record;
pub type Filter = unsafe extern "system" fn(What) -> i32;

/// The beginning of Windows' `EXCEPTION_RECORD`.
#[repr(C)]
pub struct Record {
    code: u32,
    flags: u32,
    next: *const c_void,
    address: *const c_void,
}

#[link(name = "kernel32")]
extern "system" {
    fn SetUnhandledExceptionFilter(filter: Filter) -> *const c_void;
}

/// Has `filter` called when this program crashes.
pub fn on_crash(filter: Filter) {
    // SAFETY: the function given is there as long as the program.
    unsafe { SetUnhandledExceptionFilter(filter) };
}

/// Which error it was, and where.
#[derive(Clone, Copy)]
pub struct Crash {
    code: u32,
    address: usize,
}

impl Crash {
    /// # Safety
    /// `what` must be what Windows has given to a filter.
    pub unsafe fn read(what: What) -> Self {
        if what.is_null() || (*what).is_null() {
            return Self { code: 0, address: 0 };
        }
        let record = &**what;
        Self { code: record.code, address: record.address as usize }
    }

    /// Writes it into the log on another thread, because this one is in no
    /// state for it, and only waits a moment for that. `noticed`: the user
    /// was using it, so the window offers to send a report the next time.
    pub fn log(self, target: &'static str, then: &'static str, noticed: bool) {
        let note = std::thread::spawn(move || {
            crate::log::error(target, &format!("CRASH {self}; {then}"));
            if noticed {
                crate::log::leave_crash_mark();
            }
        });
        let end = Instant::now() + WRITTEN_WITHIN;
        while !note.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Like `0xc0000005 in nvoglv64.dll+0x1f3a40`.
impl fmt::Display for Crash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#010x}", self.code)?;
        match file_at(self.address) {
            Some((file, from)) => write!(f, " in {file}+{:#x}", self.address - from),
            None => write!(f, " at {:#x}", self.address),
        }
    }
}

/// The program file that has this address, and where it begins.
fn file_at(address: usize) -> Option<(String, usize)> {
    let mut module = HMODULE::default();
    let mut path = [0_u16; 512];
    // SAFETY: with these flags the address is only looked up, and the module is
    // not held. The buffer outlives the call.
    let len = unsafe {
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        GetModuleHandleExW(flags, PCWSTR(address as *const u16), &mut module).ok()?;
        GetModuleFileNameW(module, &mut path) as usize
    };
    let path = String::from_utf16_lossy(&path[..len]);
    let file = Path::new(&path).file_name()?.to_string_lossy().into_owned();
    Some((file, module.0 as usize))
}

/// Writes a crash of the window into the log. Windows does the rest as always.
pub fn log_crashes_of_the_window() {
    on_crash(window_crashed);
}

unsafe extern "system" fn window_crashed(what: What) -> i32 {
    /// Windows goes on with what it does for any program.
    const GO_ON: i32 = 0;
    static HANDLED: AtomicBool = AtomicBool::new(false);
    if !HANDLED.swap(true, Ordering::AcqRel) {
        Crash::read(what).log("ui", "the window closed", true);
    }
    GO_ON
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_names_the_file_it_was_in() {
        let of = |address: *const c_void| {
            let record = Record { code: 0xc000_0005, flags: 0, next: std::ptr::null(), address };
            let record: *const Record = &record;
            // SAFETY: it looks like what Windows gives.
            unsafe { Crash::read(&record) }.to_string()
        };
        let here = of(a_crash_names_the_file_it_was_in as *const c_void);
        let own = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert!(here.starts_with(&format!("0xc0000005 in {own}+0x")), "{here}");
        assert_eq!(of(std::ptr::null()), "0xc0000005 at 0x0");
        // SAFETY: nothing is read then.
        assert_eq!(unsafe { Crash::read(std::ptr::null()) }.to_string(), "0x00000000 at 0x0");
    }

    /// Crashes for real, so it runs alone:
    /// `cargo test --lib a_real_crash -- --ignored`
    #[test]
    #[ignore = "ends the test program"]
    fn a_real_crash_is_written_down() {
        log_crashes_of_the_window();
        std::thread::spawn(|| unsafe { std::ptr::null_mut::<u32>().write_volatile(1) }).join().unwrap();
    }
}
