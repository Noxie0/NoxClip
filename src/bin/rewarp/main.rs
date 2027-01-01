#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod art;
#[cfg(any(debug_assertions, feature = "dev"))]
mod dev;
#[cfg(not(any(debug_assertions, feature = "dev")))]
#[path = "no_dev.rs"]
mod dev;
mod game_icon;
mod newest_first;
mod state;
mod ui;
mod window_place;

use rewarp::{self_update, store, win_ffi};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if rewarp::read_text::by_app::answer(&args) {
        return;
    }
    if let Some(dir) = value_of(&args, self_update::ARG) {
        rewarp::log::install_panic_hook("updater");
        return self_update::run(&PathBuf::from(dir));
    }
    // After an update that was not made by Setup, its entry still has the old one.
    std::thread::spawn(|| {
        if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(std::path::Path::parent) {
            rewarp::installed::keep_version(dir, &rewarp::fork::version());
        }
    });
    dev::boot_mark("main");
    let scripted = dev::window_pos().is_some();
    if scripted {
        rewarp::audio::out::SILENT.store(true, Ordering::Relaxed);
    }
    if !store::is_ready() {
        store::ask_to_remove_the_website_version();
        return;
    }
    let role = match photo_to_edit(&args) {
        Some(path) => Role::Photo(path),
        None if scripted || win_ffi::become_the_window() => Role::Window,
        // The one that is open has come to the front.
        None => return,
    };
    rewarp::log::install_panic_hook("ui");
    rewarp::log::starting();
    rewarp::crash::log_crashes_of_the_window();
    std::thread::spawn(rewarp::health::watch_the_window);
    app::run(role, scripted, setup_step(&args));
}

/// What follows this argument.
fn value_of<'a>(args: &'a [String], wanted: &str) -> Option<&'a String> {
    args.get(args.iter().position(|a| a == wanted)? + 1)
}

/// What this process is for.
pub(crate) enum Role {
    /// Shows its window right away.
    Window,
    /// Only the photo editor, beside whatever else is open.
    Photo(PathBuf),
}

/// `--photo <file>`, from the card after a screenshot.
fn photo_to_edit(args: &[String]) -> Option<PathBuf> {
    value_of(args, rewarp::photo::PHOTO_ARG).map(PathBuf::from).filter(|path| path.is_file())
}

/// The step asked for with `--onboarding` or `--onboarding=N`.
fn setup_step(args: &[String]) -> Option<usize> {
    args.iter().find_map(|arg| {
        let rest = arg.strip_prefix("--onboarding")?;
        if rest.is_empty() {
            return Some(0);
        }
        rest.strip_prefix('=').map(|n| n.parse().unwrap_or(0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_has_to_exist() {
        let photo = |args: &[&str]| photo_to_edit(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
        let here = std::env::current_exe().unwrap();
        assert_eq!(photo(&["--photo", &here.to_string_lossy()]), Some(here));
        assert_eq!(photo(&["--photo", "C:/no/such.png"]), None);
        assert_eq!(photo(&["--photo"]), None);
    }

    #[test]
    fn setup_argument() {
        let step = |arg: &str| setup_step(&["--other".into(), arg.into()]);
        assert_eq!(step("--onboarding"), Some(0));
        assert_eq!(step("--onboarding=3"), Some(3));
        assert_eq!(step("--onboarding=x"), Some(0));
        assert_eq!(step("--onboardings"), None);
        assert_eq!(step("onboarding"), None);
    }
}
