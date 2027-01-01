//! The setting of the NVIDIA driver that decides whether a game with OpenGL, such
//! as Minecraft or osu!, can be recorded in full screen. The driver puts such a
//! game past Windows onto the screen, and every copy of the screen is black then.
//! With "Prefer layered on DXGI Swapchain" it takes the usual way.
//!
//! The windows of NoxClip are drawn with OpenGL too and flicker that way, so they
//! get a profile of their own in the driver, which keeps them out of it.

use std::ffi::c_void;
use std::mem::{size_of, transmute_copy};

use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

/// "Vulkan/OpenGL present method", from NvApiDriverSettings.h.
const PRESENT_METHOD: u32 = 0x20D6_90F8;
/// "Prefer layered on DXGI Swapchain".
pub const LAYERED: u32 = 1;
/// "Prefer native".
const NATIVE: u32 = 0;
/// "Auto", as the driver comes.
pub const AUTO: u32 = 2;

const NOT_FOUND: i32 = -160;
const TEXT: usize = 2048;

/// The profile of our own windows, and the programs in it as the driver wants
/// them: in small letters.
const OWN: &str = "NoxClip";
const OWN_PROGRAMS: [&str; 3] = ["noxclip.exe", "noxclip-setup.exe", "noxclip-setup-x64.exe"];

type Handle = *mut c_void;
type Text = [u16; TEXT];

fn text(words: &str) -> Text {
    let mut all = [0; TEXT];
    // The last one stays 0.
    for (to, from) in all[..TEXT - 1].iter_mut().zip(words.encode_utf16()) {
        *to = from;
    }
    all
}

/// `NVDRS_PROFILE_V1`
#[repr(C)]
struct Profile {
    version: u32,
    name: Text,
    gpus: u32,
    is_predefined: u32,
    programs: u32,
    settings: u32,
}

/// `NVDRS_APPLICATION_V4`
#[repr(C)]
struct Program {
    version: u32,
    is_predefined: u32,
    name: Text,
    shown_name: Text,
    launcher: Text,
    file_in_folder: Text,
    flags: u32,
    command_line: Text,
}

impl Program {
    fn new(name: &str) -> Box<Self> {
        Box::new(Self {
            version: size_of::<Self>() as u32 | 4 << 16,
            is_predefined: 0,
            name: text(name),
            shown_name: text(OWN),
            launcher: [0; TEXT],
            file_in_folder: [0; TEXT],
            flags: 0,
            command_line: [0; TEXT],
        })
    }
}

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

    /// The profile that has this program, if there is one.
    fn profile_with(&self, program: &str) -> Result<Option<Handle>, String> {
        let (mut profile, mut found) = (std::ptr::null_mut(), Program::new(""));
        let name = text(program);
        // SAFETY: as in `read`; the name ends with a 0.
        let code = unsafe {
            let find: unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut Program) -> i32 = function(self.query, 0xEEE5_66B2)?;
            find(self.session, name.as_ptr(), &mut profile, &mut *found)
        };
        Ok((code == 0).then_some(profile))
    }

    fn profile_named(&self, name: &str) -> Result<Option<Handle>, String> {
        let (mut profile, name) = (std::ptr::null_mut(), text(name));
        // SAFETY: as above.
        let code = unsafe {
            let find: unsafe extern "C" fn(Handle, *const u16, *mut Handle) -> i32 = function(self.query, 0x7E4A_9A0B)?;
            find(self.session, name.as_ptr(), &mut profile)
        };
        Ok((code == 0).then_some(profile))
    }

    /// Gives the programs the usual way, in the profile `name`. One the user made
    /// for them counts more. Whether anything had to be changed.
    fn keep_out(&self, name: &str, programs: &[&str]) -> Result<bool, String> {
        let mut missing = Vec::new();
        for program in programs {
            if self.profile_with(program)?.is_none() {
                missing.push(*program);
            }
        }
        if missing.is_empty() {
            return Ok(false);
        }
        let profile = match self.profile_named(name)? {
            Some(profile) => profile,
            None => self.new_profile(name)?,
        };
        for program in missing {
            let mut program = Program::new(program);
            // SAFETY: as in `read`.
            unsafe {
                let add: unsafe extern "C" fn(Handle, Handle, *mut Program) -> i32 = function(self.query, 0x4347_A9DE)?;
                done("program", add(self.session, profile, &mut *program))?;
            }
        }
        self.set(profile, NATIVE)?;
        self.save()?;
        Ok(true)
    }

    fn new_profile(&self, name: &str) -> Result<Handle, String> {
        let version = size_of::<Profile>() as u32 | 1 << 16;
        let mut about = Profile { version, name: text(name), gpus: 0, is_predefined: 0, programs: 0, settings: 0 };
        let mut profile = std::ptr::null_mut();
        // SAFETY: as in `read`.
        unsafe {
            let create: unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32 = function(self.query, 0xCC17_6068)?;
            done("new profile", create(self.session, &mut about, &mut profile))?;
        }
        Ok(profile)
    }

    fn forget(&self, name: &str) -> Result<(), String> {
        let Some(profile) = self.profile_named(name)? else { return Ok(()) };
        // SAFETY: as in `read`.
        unsafe {
            let delete: unsafe extern "C" fn(Handle, Handle) -> i32 = function(self.query, 0x1709_3206)?;
            done("delete", delete(self.session, profile))?;
        }
        self.save()
    }

    fn read(&self, profile: Handle) -> Result<u32, String> {
        let mut setting = Setting::new(AUTO);
        // SAFETY: the setting has the size its version says and outlives the call.
        let code = unsafe {
            let get: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 = function(self.query, 0x73BF_8338)?;
            get(self.session, profile, PRESENT_METHOD, &mut *setting)
        };
        if code == NOT_FOUND {
            return Ok(AUTO);
        }
        done("read", code)?;
        Ok(setting.current[0])
    }

    /// Nothing counts before [`Self::save`].
    fn set(&self, profile: Handle, value: u32) -> Result<(), String> {
        let mut setting = Setting::new(value);
        // SAFETY: as in `read`.
        unsafe {
            let set: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32 = function(self.query, 0x577D_D202)?;
            done("write", set(self.session, profile, &mut *setting))
        }
    }

    fn save(&self) -> Result<(), String> {
        // SAFETY: as in `read`.
        unsafe {
            let save: unsafe extern "C" fn(Handle) -> i32 = function(self.query, 0xFCBC_7E14)?;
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
    let value = Driver::open()?.and_then(|driver| driver.read(driver.all));
    value.inspect_err(|e| crate::log::warn_once("nvidia", e)).ok()
}

/// Changes it for all programs. Games see it when they are started again.
pub fn write(value: u32) -> Result<(), String> {
    Driver::open().ok_or("There is no NVIDIA driver")?.and_then(|driver| {
        driver.set(driver.all, value)?;
        driver.save()
    })
}

/// Keeps the windows of NoxClip out of it, whatever holds for all programs. To be
/// called before a window opens, or it only counts for the next one.
pub fn keep_own_windows_out() {
    match Driver::open().map(|driver| driver?.keep_out(OWN, &OWN_PROGRAMS)) {
        Some(Ok(true)) => crate::log::info("nvidia", "NoxClip has its own profile in the driver now"),
        Some(Err(e)) => crate::log::warn_once("nvidia", &format!("NoxClip has no profile of its own in the driver: {e}")),
        Some(Ok(false)) | None => {}
    }
}

/// When NoxClip is uninstalled.
pub fn forget_own_windows() {
    if let Some(Err(e)) = Driver::open().map(|driver| driver?.forget(OWN)) {
        crate::log::warn("nvidia", &format!("the profile of NoxClip stays in the driver: {e}"));
    }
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

    /// Dev aid: a made-up program gets a profile, and it goes again.
    #[test]
    #[ignore = "needs an NVIDIA card"]
    fn a_program_is_kept_out_and_forgotten() {
        let (name, programs) = ("NoxClip test", ["noxclip-test-a.exe", "noxclip-test-b.exe"]);
        let open = || Driver::open().unwrap().unwrap();
        let start = std::time::Instant::now();
        assert_eq!(open().keep_out(name, &programs), Ok(true));
        println!("made in {:?}", start.elapsed());
        let start = std::time::Instant::now();
        let driver = open();
        assert_eq!(driver.keep_out(name, &programs), Ok(false), "once is enough");
        println!("looked in {:?}", start.elapsed());
        for program in programs {
            let profile = driver.profile_with(program).unwrap().unwrap();
            assert_eq!(driver.read(profile), Ok(NATIVE));
        }
        open().forget(name).unwrap();
        assert!(open().profile_with(programs[0]).unwrap().is_none() && open().profile_named(name).unwrap().is_none());
    }
}
