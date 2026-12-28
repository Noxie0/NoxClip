//! The helper program with admin rights: where it is, and getting it there.
//!
//! It lies in Program Files, where only administrators can change it, because
//! the task that starts it does so with admin rights and without asking. It has
//! no trigger: the recorder runs it while the overlay is shown.

use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use crate::win_ffi::{start_as_admin, tasks};

/// Raised when the helper has to be replaced, which asks the user again.
pub const VERSION: u32 = 2;
pub const EXE: &str = "noxclip-sensors.exe";
const TASK: &str = "NoxClip Sensors";

/// What the helper is asked to do. Without any it measures.
pub const SET_UP: &str = "--set-up";
pub const REMOVE: &str = "--remove";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stand {
    Missing,
    /// There, but not the version this NoxClip needs.
    Old,
    Ready,
}

/// Its folder. Not from the environment, which any program of the user can
/// change.
pub fn folder() -> Option<PathBuf> {
    // SAFETY: Windows gives a text that we copy and free.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(|text| PathBuf::from(text).join("NoxClip Sensors"))
    }
}

/// Of any version.
pub fn is_there() -> bool {
    folder().is_some_and(|folder| folder.join(EXE).is_file())
}

pub fn stand() -> Stand {
    if !is_there() {
        return Stand::Missing;
    }
    tasks::xml_of(TASK).map_or(Stand::Missing, |xml| stand_of(&xml))
}

fn stand_of(task: &str) -> Stand {
    let version = task.split_once("<Version>").and_then(|(_, rest)| rest.split_once('<')).and_then(|(version, _)| version.trim().parse().ok());
    if version == Some(VERSION) { Stand::Ready } else { Stand::Old }
}

/// Lets the helper run. It ends by itself when nobody wants it any more.
pub fn start() -> bool {
    tasks::run(TASK).is_ok()
}

/// Puts the helper in place, for which Windows asks the user. Waits for the
/// outcome, so not for the thread of a window.
pub fn set_up(program: &[u8]) -> Result<(), String> {
    if program.is_empty() {
        return Err("This build has no helper in it".to_owned());
    }
    // Started from here, it copies itself.
    let folder = std::env::temp_dir().join(format!("NoxClip-Sensors-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let exe = folder.join(EXE);
    let result = std::fs::write(&exe, program).map_err(|e| e.to_string()).and_then(|()| {
        if !start_as_admin(&exe, SET_UP) {
            return Err("Windows was not allowed to make changes".to_owned());
        }
        wait_for(|| stand() == Stand::Ready).then_some(()).ok_or_else(|| "The helper could not be installed".to_owned())
    });
    // It may still be closing.
    wait_for(|| std::fs::remove_file(&exe).is_ok());
    let _ = std::fs::remove_dir(&folder);
    result
}

/// Takes it away again; Windows asks for this too.
pub fn remove() -> Result<(), String> {
    let exe = folder().map(|folder| folder.join(EXE)).filter(|exe| exe.is_file());
    let Some(exe) = exe else { return Ok(()) };
    if !start_as_admin(&exe, REMOVE) {
        return Err("Windows was not allowed to make changes".to_owned());
    }
    wait_for(|| !exe.exists()).then_some(()).ok_or_else(|| "The helper could not be removed".to_owned())
}

fn wait_for(done: impl Fn() -> bool) -> bool {
    (0..150).any(|_| {
        let done = done();
        if !done {
            std::thread::sleep(Duration::from_millis(100));
        }
        done
    })
}

/// The part that runs as administrator.
pub mod as_admin {
    use super::*;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};

    /// Copies this program into its folder and makes the task.
    pub fn set_up() -> Result<(), String> {
        let folder = folder().ok_or("Program Files was not found")?;
        let user = crate::win_ffi::session_user().ok_or("no user is signed in")?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let exe = folder.join(EXE);
        // An older one that measures right now goes when it is not wanted; its
        // file can be moved until then.
        if exe.exists() {
            put_away(&exe)?;
        }
        std::fs::copy(&me, &exe).map_err(|e| e.to_string())?;
        let _ = std::fs::write(folder.join("PawnIO-LICENSE.txt"), include_bytes!("../../assets/pawnio/COPYING"));
        tasks::create(TASK, &task_xml(&exe, &user)).map_err(|e| e.message())
    }

    pub fn remove() -> Result<(), String> {
        let _ = tasks::delete(TASK);
        let folder = folder().ok_or("Program Files was not found")?;
        let _ = std::fs::remove_file(folder.join("PawnIO-LICENSE.txt"));
        put_away(&folder.join(EXE))?;
        let _ = std::fs::remove_dir(&folder);
        Ok(())
    }

    /// A program that runs, as this one may, cannot be deleted but moved.
    fn put_away(exe: &Path) -> Result<(), String> {
        if !exe.exists() || std::fs::remove_file(exe).is_ok() {
            return Ok(());
        }
        let windows = std::path::Path::new(&crate::win_ffi::system_exe("")).parent().map(|dir| dir.join("Temp")).unwrap_or_default();
        let away = [windows.as_path(), exe.parent().unwrap_or(exe)]
            .map(|dir| dir.join(format!("noxclip-sensors-{}.old", std::process::id())))
            .into_iter()
            .find(|away| std::fs::rename(exe, away).is_ok())
            .ok_or("The old helper is in use")?;
        // SAFETY: the text outlives the call. Without a new name the file is
        // deleted when Windows starts next.
        let _ = unsafe { MoveFileExW(&HSTRING::from(away.as_path()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
        Ok(())
    }
}

fn task_xml(exe: &Path, user: &str) -> String {
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let (exe, user) = (escape(&exe.to_string_lossy()), escape(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Version>{VERSION}</Version>
    <Author>NoxClip</Author>
    <Description>Reads the frame rate and the CPU temperature for the NoxClip overlay. Only runs while the overlay is shown.</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>6</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{exe}"</Command>
    </Exec>
  </Actions>
</Task>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_says_which_version_is_there() {
        let xml = task_xml(Path::new(r"C:\Program Files\NoxClip Sensors\noxclip-sensors.exe"), r"PC\Jörg & Co");
        assert_eq!(stand_of(&xml), Stand::Ready);
        assert!(xml.contains(r"PC\Jörg &amp; Co"));
        assert!(!xml.contains("Trigger"), "never by itself");
        assert_eq!(stand_of(&xml.replace(&format!("<Version>{VERSION}<"), "<Version>0<")), Stand::Old);
        assert_eq!(stand_of("<Task></Task>"), Stand::Old);
    }

    #[test]
    fn it_lies_where_only_administrators_write() {
        let folder = folder().unwrap();
        assert!(folder.parent().unwrap().join("Common Files").is_dir(), "{folder:?}");
    }

    #[test]
    fn an_empty_helper_is_not_installed() {
        assert!(set_up(&[]).is_err());
    }

    /// The helper that is installed on this PC against a window that shows a
    /// known number of pictures, far away from every screen.
    #[test]
    #[ignore = "needs the helper to be installed"]
    fn the_helper_counts_our_pictures() {
        use super::super::link::{Board, Wanted};
        use std::time::Instant;
        use windows::core::{w, Interface};
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
        use windows::Win32::Graphics::Dxgi::{
            IDXGIDevice, IDXGIFactory2, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};

        assert_eq!(stand(), Stand::Ready);
        let _wanted = Wanted::new().unwrap();
        assert!(start());
        let (device, _context) = crate::gpu::create_device(None).unwrap();
        // SAFETY: COM calls with checked results; the window ends with the test.
        let chain = unsafe {
            let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, -9000, -9000, 64, 64, None, None, None, None).unwrap();
            let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetParent().unwrap();
            let like = DXGI_SWAP_CHAIN_DESC1 {
                Width: 64,
                Height: 64,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            factory.CreateSwapChainForHwnd(&device, hwnd, &like, None, None).unwrap()
        };
        let began = Instant::now();
        let mut shown = 0;
        let mut pace = crate::pace::Pacer::new(100);
        while began.elapsed() < Duration::from_secs(8) {
            pace.wait();
            // SAFETY: as above.
            let _ = unsafe { chain.Present(0, DXGI_PRESENT(0)) };
            shown += 1;
        }
        let really = shown as f32 / began.elapsed().as_secs_f32();
        let sensors = Board::open().and_then(|board| board.read()).expect("the helper runs");
        let ours = sensors.frames_of(std::process::id()).expect("our pictures were seen");
        println!("shown {really:.1}, measured {:.1}, average {:.1}, 1% low {:.1}", ours.fps, ours.average, ours.low_1);
        println!("processor: {:?} °C, {:?} W", sensors.cpu_temperature, sensors.cpu_watts);
        for frames in &sensors.programs {
            println!("  {} {:.1}", crate::game_detector::resolve_pid_exe_name(frames.pid).unwrap_or_default(), frames.fps);
        }
        assert!((ours.fps - really).abs() < really * 0.05);
    }
}
