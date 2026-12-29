//! A few words in a small box beside what the pointer rests on. The mouse goes
//! through it.

use rewarp::canvas::{Canvas, Font, Rgb};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::DT_CENTER;
use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, DestroyWindow, GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TRANSPARENT};

use super::bar::{HOW, TEXT};
use super::super::sheet::{self, Sheet};

const BACK: Rgb = [48, 48, 53];

/// In points.
const HIGH: f32 = 28.0;
const AWAY: f32 = 10.0;

/// Gone when dropped.
pub(super) struct Tip(HWND);

impl Tip {
    /// Below `place`, or above it where `room` ends. All in pixels of the screen.
    pub(super) fn open(words: &str, place: RECT, room: RECT, scale: f32) -> Result<Self, String> {
        let (sheet, size) = draw(words, scale)?;
        let hwnd = sheet::open(w!("RewarpSnipTip"), Some(on_message)).map_err(|e| e.to_string())?;
        // SAFETY: the window belongs to this thread.
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_TRANSPARENT.0 as isize) };
        sheet.show(hwnd, beside(size, place, room, (AWAY * scale).round() as i32), 1.0);
        Ok(Self(hwnd))
    }
}

impl Drop for Tip {
    fn drop(&mut self) {
        // SAFETY: made by `open` on this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: passes on what we got.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn draw(words: &str, scale: f32) -> Result<(Sheet, (i32, i32)), String> {
    let px = |points: f32| (points * scale).round() as i32;
    let font = Font::new(px(12.5));
    let size = (Canvas::new(1, 1)?.measure(words, &font).0 + px(22.0), px(HIGH));
    let mut canvas = Canvas::new(size.0, size.1)?;
    let whole = canvas.whole();
    canvas.fill(whole, 0.0, BACK, 1.0);
    canvas.write(words, &font, whole, DT_CENTER | HOW, TEXT);
    let mut sheet = Sheet::new(size.0, size.1, 8.0 * scale, scale)?;
    sheet.take(&mut canvas);
    Ok((sheet, size))
}

/// Where its corner goes.
fn beside((wide, high): (i32, i32), place: RECT, room: RECT, away: i32) -> POINT {
    let below = place.bottom + away;
    POINT {
        x: ((place.left + place.right - wide) / 2).min(room.right - wide).max(room.left),
        y: if below + high <= room.bottom { below } else { place.top - away - high },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_below_or_where_there_is_room() {
        let room = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        let at = |left: i32, top: i32| {
            let p = beside((100, 28), RECT { left, top, right: left + 40, bottom: top + 30 }, room, 10);
            (p.x, p.y)
        };
        assert_eq!((at(500, 300), at(500, 765), at(5, 300), at(955, 300)), ((470, 340), (470, 727), (0, 340), (900, 340)));
        let wide = |words: &str, scale: f32| draw(words, scale).unwrap().1.0;
        assert!(wide("New screenshot (Ctrl+Shift+F7)", 1.0) < 260 && wide("Photo", 2.0) > wide("Photo", 1.0));
    }

    /// Dev aid: how it looks, in `REWARP_DUMP_DIR`.
    #[test]
    #[ignore = "needs REWARP_DUMP_DIR"]
    fn tip_looks() {
        let (mut sheet, _) = draw("New screenshot (F7)", 1.5).unwrap();
        let to = std::path::Path::new(&std::env::var("REWARP_DUMP_DIR").unwrap()).join("tip.png");
        rewarp::screenshot::save_png(&to, super::super::tests::on_grey(sheet.pixels())).unwrap();
    }
}
