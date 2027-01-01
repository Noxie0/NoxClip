//! What the window is to show when it comes to the front, wished for by another
//! program of ours: the recorder, or a window with only the photo editor in it.
//! The app may be open already or start only now, so the wish is a small file.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Older ones were not heard, and mean nothing any more.
const FRESH: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoTo {
    Screenshots,
    /// The clip with this file.
    Clip(String),
}

fn file() -> PathBuf {
    crate::config::AppConfig::app_data_dir().join("go_to")
}

/// Before the app is opened or brought to the front.
pub fn wish(what: &GoTo) {
    write(&file(), what);
}

/// What was wished for just now. It counts once.
pub fn take_wish() -> Option<GoTo> {
    take(&file())
}

fn write(file: &Path, what: &GoTo) {
    let words = if let GoTo::Clip(clip) = what { clip } else { "" };
    if let Err(e) = std::fs::write(file, words) {
        crate::log::warn("window", &format!("it does not hear what to show: {e}"));
    }
}

fn take(file: &Path) -> Option<GoTo> {
    let about = std::fs::metadata(file).ok()?;
    let words = std::fs::read_to_string(file);
    let _ = std::fs::remove_file(file);
    let fresh = about.modified().ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age < FRESH);
    let words = words.ok().filter(|_| fresh)?;
    Some(if words.is_empty() { GoTo::Screenshots } else { GoTo::Clip(words) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_counts_once_and_not_for_long() {
        let file = std::env::temp_dir().join(format!("rewarp_go_{}", std::process::id()));
        assert_eq!(take(&file), None);
        for what in [GoTo::Screenshots, GoTo::Clip(r"D:\Clips\é.mp4".into())] {
            write(&file, &what);
            assert_eq!((take(&file), take(&file)), (Some(what), None));
        }
        write(&file, &GoTo::Screenshots);
        let old = std::time::SystemTime::now() - FRESH * 2;
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        assert!(take(&file).is_none() && !file.exists());
    }
}
