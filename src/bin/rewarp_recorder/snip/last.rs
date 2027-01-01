//! The buttons that were chosen last. The bar opens with the same area, window or
//! screen again, also after a restart, but always on Photo.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rewarp::config::AppConfig;

use super::bar::Take;
use super::choice::Shape;

type Chosen = (Take, Shape);

static LAST: Mutex<Option<Chosen>> = Mutex::new(None);

fn file() -> PathBuf {
    AppConfig::app_data_dir().join("snip.json")
}

pub(super) fn chosen() -> Chosen {
    let known = LAST.lock().ok().and_then(|last| *last);
    opens_with(known.or_else(|| read(&file())))
}

/// For the window of the snipping tool, which stays open: also a video or text.
pub(super) fn same() -> Chosen {
    LAST.lock().ok().and_then(|last| *last).unwrap_or_else(chosen)
}

/// The key is for screenshots: a video or text is chosen anew each time.
fn opens_with(last: Option<Chosen>) -> Chosen {
    (Take::Photo, last.map_or(Shape::Area, |(_, shape)| shape))
}

pub(super) fn keep(chosen: Chosen) {
    let Ok(mut last) = LAST.lock() else { return };
    // Tests leave the user's file alone.
    if last.replace(chosen) != Some(chosen) && !cfg!(test) {
        write(&file(), chosen);
    }
}

fn read(file: &Path) -> Option<Chosen> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

fn write(file: &Path, chosen: Chosen) {
    if let Ok(text) = serde_json::to_string(&chosen) {
        let _ = std::fs::write(file, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_always_opens_on_photo() {
        assert_eq!(opens_with(None), (Take::Photo, Shape::Area));
        assert_eq!(opens_with(Some((Take::Video, Shape::Screen))), (Take::Photo, Shape::Screen));
        assert_eq!(opens_with(Some((Take::Text, Shape::Window))), (Take::Photo, Shape::Window));
    }

    #[test]
    fn it_comes_back_from_the_file() {
        let file = std::env::temp_dir().join(format!("rewarp_snip_{}.json", std::process::id()));
        assert_eq!(read(&file), None);
        write(&file, (Take::Video, Shape::Screen));
        assert_eq!(read(&file), Some((Take::Video, Shape::Screen)));
        std::fs::write(&file, "?").unwrap();
        assert_eq!(read(&file), None);
        let _ = std::fs::remove_file(file);
    }
}
