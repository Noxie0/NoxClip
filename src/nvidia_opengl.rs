//! The setting of the NVIDIA driver that decides whether a game with OpenGL, such
//! as Minecraft or osu!, can be recorded in full screen. The driver puts such a
//! game past Windows onto the screen, and every copy of the screen is black then.
//! With "Prefer layered on DXGI Swapchain" it takes the usual way.

use std::ffi::c_void;
use std::mem::{size_of, transmute_copy};

use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

/// "Vulkan/OpenGL present method", from NvApiDriverSettings.h.
const PRESENT_METHOD: u32 = 0x20D6_90F8;
/// "Prefer layered on DXGI Swapchain".
pub const LAYERED: u32 = 1;
/// "Auto", as the driver comes.
pub const AUTO: u32 = 2;

const NOT_FOUND: i32 = -160;
const TEXT: usize = 2048;

type Handle = *mut c_void;

/// `NVDRS_SETTING_V1`. The values are unions; of ours only the number counts.
#[repr(C)]
struct Setting {
    version: u32,
    name: [u16; TEXT],
    id: u32,
    kind: u32,
    location: u32,
    is_predefined: u32,
    has_predefined: u32,
    predefined: [u32; 1025],
    current: [u32; 1025],
}

const VERSION: u32 = size_of::<Setting>() as u32 | 1 << 16;
const _: () = assert!(size_of::<Setting>() == 0x3020);

impl Setting {
    fn new(value: u32) -> Box<Self> {
        let mut new = Box::new(Self {
            version: VERSION,
            name: [0; TEXT],
            id: PRESENT_METHOD,
            kind: 0,
            location: 0,
            is_predefined: 0,
            has_predefined: 0,
            predefined: [0; 1025],
            current: [0; 1025],
        });
        new.current[0] = value;
        new
    }
}

/// Finds a function by its number. `T` has to be the type it really has.
unsafe fn function<T: Copy>(query: unsafe extern "C" fn(u32) -> *const c_void, number: u32) -> Result<T, String> {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    let found = query(number);
    if found.is_null() {
        return Err(format!("the driver has no function {number:#x}"));
    }
    Ok(transmute_copy(&found))
}

fn done(what: &str, code: i32) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("{what}: NVAPI error {code}")) }
}

/// The settings of the driver, loaded.
struct Driver {
    query: unsafe extern "C" fn(u32) -> *const c_void,
    session: Handle,
    /// The settings for all programs.
    all: Handle,
}

impl Driver {
    /// `None` without an NVIDIA driver.
    fn open() -> Option<Result<Self, String>> {
        // SAFETY: the library stays loaded, and the functions are called as the
        // header of NVIDIA has them.
        unsafe {
            let library = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let query = GetProcAddress(library, s!("nvapi_QueryInterface"))?;
            Some(Self::load(transmute_copy(&query)))
        }
    }

    unsafe fn load(query: unsafe extern "C" fn(u32) -> *const c_void) -> Result<Self, String> {
        let initialize: unsafe extern "C" fn() -> i32 = function(query, 0x0150_E828)?;
        let create: unsafe extern "C" fn(*mut Handle) -> i32 = function(query, 0x0694_D52E)?;
        let load: unsafe extern "C" fn(Handle) -> i32 = function(query, 0x375D_BD6B)?;
        let global: unsafe extern "C" fn(Handle, *mut Handle) -> i32 = function(query, 0x617B_FF9F)?;
        done("start", initialize())?;
        let mut session = std::ptr::null_mut();
        done("session", create(&mut session))?;
        let mut driver = Self { query, session, all: std::ptr::null_mut() };
        done("load", load(session))?;
        done("profile", global(session, &mut driver.all))?;
        Ok(driver)
    }

    fn read(&self) -> Result<u32, String> {
        let mut setting = Setting::new(AUTO);
        // SAFETY: the setting has the size its version says and outlives the call.
        let code = unsafe {
            let get: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 = function(self.query, 0x73BF_8338)?;
            get(self.session, self.all, PRESENT_METHOD, &mut *setting)
        };
        if code == NOT_FOUND {
            return Ok(AUTO);
        }
        done("read", code)?;
        Ok(setting.current[0])
    }

    fn write(&self, value: u32) -> Result<(), String> {
        let mut setting = Setting::new(value);
        // SAFETY: as in `read`.
        unsafe {
            let set: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32 = function(self.query, 0x577D_D202)?;
            let save: unsafe extern "C" fn(Handle) -> i32 = function(self.query, 0xFCBC_7E14)?;
            done("write", set(self.session, self.all, &mut *setting))?;
            done("save", save(self.session))
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: the session is ours and not used any more.
        unsafe {
            if let Ok(destroy) = function::<unsafe extern "C" fn(Handle) -> i32>(self.query, 0xDAD9_CFF8) {
                destroy(self.session);
            }
        }
    }
}

/// The value now; `None` without an NVIDIA card, or if the driver does not say.
/// Takes a moment.
pub fn read() -> Option<u32> {
    let value = Driver::open()?.and_then(|driver| driver.read());
    value.inspect_err(|e| crate::log::warn_once("nvidia", e)).ok()
}

/// Changes it for all programs. Games see it when they are started again.
pub fn write(value: u32) -> Result<(), String> {
    Driver::open().ok_or("There is no NVIDIA driver")?.and_then(|driver| driver.write(value))
}

/// What to go back to, from `AppSettings::opengl_before`: nothing if NoxClip
/// did not change it, or if it was changed again since.
pub fn goes_back_to(before: i64, now: Option<u32>) -> Option<u32> {
    u32::try_from(before).ok().filter(|_| now == Some(LAYERED))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_change_is_taken_back() {
        assert_eq!(goes_back_to(2, Some(LAYERED)), Some(2));
        assert_eq!(goes_back_to(-1, Some(LAYERED)), None, "the user had it that way");
        assert_eq!(goes_back_to(2, Some(0)), None, "the user has changed it since");
        assert_eq!(goes_back_to(2, None), None);
    }

    /// Dev aid: the driver of this PC answers, and takes the value it has.
    #[test]
    #[ignore = "needs an NVIDIA card"]
    fn the_driver_answers() {
        let now = read().unwrap();
        println!("{now}");
        write(now).unwrap();
        assert_eq!(read(), Some(now));
    }
}
