//! Where our cards are: in the lower right corner of a screen, above the
//! taskbar while that can be seen, and one above the other. A card asks again
//! and again, so it follows a game to another screen or another size.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{BOOL, FALSE, HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible, GWL_EXSTYLE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use super::core::hold;
use super::snip::{screen_info, seen};

/// To the edges of the screen, and between two cards. In points.
const GAP: f32 = 16.0;
const LOOKS_EVERY: Duration = Duration::from_millis(400);
/// To a new place on the same screen.
const GLIDES: f32 = 0.16;

/// What tells which screen it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    /// The one this window is on, wherever it goes.
    Window(isize),
    Point(POINT),
    /// Far away from every screen.
    #[cfg(test)]
    Nowhere,
}

/// A screen as a card needs to know it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Room {
    screen: isize,
    /// How much larger things are there; 1 is 100 %.
    pub(super) scale: f32,
    /// Without the taskbar, unless a window in full screen hides that.
    free: RECT,
}

impl Room {
    /// `None` when the window is gone.
    pub(super) fn find(by: By) -> Option<Self> {
        // SAFETY: these take any window and any point; there is always a
        // nearest screen. A minimised window counts where it was before.
        let screen = unsafe {
            match by {
                By::Window(hwnd) => {
                    let hwnd = HWND(hwnd as *mut _);
                    if !IsWindow(hwnd).as_bool() {
                        return None;
                    }
                    MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
                }
                By::Point(at) => MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST),
                #[cfg(test)]
                By::Nowhere => return Some(Self { screen: 0, scale: 1.0, free: RECT { left: -9000, top: -9000, right: -8000, bottom: -8000 } }),
            }
        };
        Self::on(screen)
    }

    /// `None` when there is no such screen any more.
    fn on(screen: HMONITOR) -> Option<Self> {
        let (scale, info) = screen_info(screen);
        let (whole, beside) = (info.rcMonitor, info.rcWork);
        let free = if whole != beside && is_covered(whole) { whole } else { beside };
        (whole.right > whole.left).then_some(Self { screen: screen.0 as isize, scale, free })
    }
}

/// Whether a window in full screen hides the taskbar of this screen: it does
/// if it comes first from the front.
fn is_covered(screen: RECT) -> bool {
    struct Search {
        screen: RECT,
        covered: bool,
    }
    unsafe extern "system" fn look(hwnd: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the one below, and nobody else uses it.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        if is_taskbar_on(hwnd, search.screen) {
            return FALSE;
        }
        search.covered = is_app_over(hwnd, search.screen);
        if search.covered { FALSE } else { TRUE }
    }
    let mut search = Search { screen, covered: false };
    // SAFETY: `search` outlives the call, which is over when it returns. It
    // gives an error when `look` ends it early.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.covered
}

fn is_taskbar_on(hwnd: HWND, screen: RECT) -> bool {
    let (mut class, mut area) = ([0_u16; 32], RECT::default());
    // SAFETY: these accept any window, and what they fill outlives them.
    let (len, shown) = unsafe { (GetClassNameW(hwnd, &mut class) as usize, IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut area).is_ok()) };
    let middle = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
    shown && ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&String::from_utf16_lossy(&class[..len]).as_str()) && holds(&screen, middle)
}

/// Not ours, and none of the invisible ones other programs lay over a game.
fn is_app_over(hwnd: HWND, screen: RECT) -> bool {
    let mut owner = 0;
    // SAFETY: as above.
    let (style, ours) = unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32, GetCurrentProcessId())
    };
    owner != ours
        && style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
        && seen(hwnd).is_some_and(|w| w.left <= screen.left && w.top <= screen.top && w.right >= screen.right && w.bottom >= screen.bottom)
}

fn holds(area: &RECT, at: POINT) -> bool {
    (area.left..area.right).contains(&at.x) && (area.top..area.bottom).contains(&at.y)
}

/// The cards that are open, the lowest one first.
static OPEN: Mutex<Vec<Slot>> = Mutex::new(Vec::new());

struct Slot {
    id: u32,
    screen: isize,
    /// In pixels, with the gap below it.
    height: i32,
}

/// The place of one card for as long as this lives.
pub(super) struct Place {
    id: u32,
    by: By,
    room: Room,
    size: (i32, i32),
    from: POINT,
    to: POINT,
    since: Instant,
    /// `None`: at the next tick.
    looked: Option<Instant>,
    drawn: Cell<POINT>,
}

impl Place {
    /// For a card of this size in pixels, above those that are there already.
    pub(super) fn new(by: By, room: Room, size: (i32, i32)) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        hold(&OPEN).push(Slot { id, screen: room.screen, height: 0 });
        let (now, none) = (Instant::now(), POINT::default());
        let mut place = Self { id, by, room, size, from: none, to: none, since: now, looked: Some(now), drawn: Cell::new(none) };
        place.settle();
        place.from = place.to;
        place
    }

    pub(super) fn scale(&self) -> f32 {
        self.room.scale
    }

    /// Its window is another one now.
    pub(super) fn follow(&mut self, by: By) {
        if by != self.by {
            (self.by, self.looked) = (by, None);
        }
    }

    /// The screens have changed.
    pub(super) fn look_again(&mut self) {
        self.looked = None;
        self.look();
    }

    /// At every tick: the screen can have another size, the taskbar comes and
    /// goes, and so do the cards below.
    pub(super) fn look(&mut self) {
        if self.looked.is_none_or(|t| t.elapsed() >= LOOKS_EVERY) {
            self.looked = Some(Instant::now());
            // Without its window it stays on this screen.
            let room = Room::find(self.by).or_else(|| Room::on(HMONITOR(self.room.screen as *mut _)));
            self.room = room.unwrap_or(self.room);
        }
        self.settle();
    }

    /// The card was made again for another scale.
    pub(super) fn resize(&mut self, size: (i32, i32)) {
        self.size = size;
        self.settle();
    }

    fn settle(&mut self) {
        let gap = (GAP * self.room.scale) as i32;
        let below: i32 = {
            let mut open = hold(&OPEN);
            let mine = open.iter().position(|slot| slot.id == self.id).unwrap_or(0);
            (open[mine].screen, open[mine].height) = (self.room.screen, self.size.1 + gap);
            open[..mine].iter().filter(|slot| slot.screen == self.room.screen).map(|slot| slot.height).sum()
        };
        let free = self.room.free;
        let to = POINT { x: free.right - self.size.0 - gap, y: free.bottom - self.size.1 - gap - below };
        if to != self.to {
            // On another screen it is at once.
            self.from = if to.x == self.to.x { self.now() } else { to };
            (self.to, self.since) = (to, Instant::now());
        }
    }

    fn now(&self) -> POINT {
        let part = (self.since.elapsed().as_secs_f32() / GLIDES).min(1.0);
        let left = (1.0 - part).powi(3);
        let between = |from: i32, to: i32| to + ((from - to) as f32 * left).round() as i32;
        POINT { x: between(self.from.x, self.to.x), y: between(self.from.y, self.to.y) }
    }

    /// The card's upper left corner for the next picture.
    pub(super) fn draw(&self) -> POINT {
        let at = self.now();
        self.drawn.set(at);
        at
    }

    /// Where it is in the last picture.
    pub(super) fn drawn(&self) -> POINT {
        self.drawn.get()
    }

    /// Whether another picture is needed. Also when some were missed: the last
    /// one shows it where it belongs.
    pub(super) fn moves(&self) -> bool {
        self.from != self.to && self.since.elapsed().as_secs_f32() < GLIDES || self.now() != self.drawn.get()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        hold(&OPEN).retain(|slot| slot.id != self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen of its own for each test, so that they do not disturb each other.
    fn room(screen: isize) -> Room {
        Room { screen, scale: 1.0, free: RECT { left: 0, top: 0, right: 1920, bottom: 1032 } }
    }

    fn at(place: &Place) -> (i32, i32) {
        (place.to.x, place.to.y)
    }

    #[test]
    fn cards_are_one_above_the_other_and_come_down() {
        let first = Place::new(By::Nowhere, room(-1), (290, 207));
        let mut second = Place::new(By::Nowhere, room(-1), (324, 62));
        let elsewhere = Place::new(By::Nowhere, room(-2), (324, 62));
        assert_eq!((at(&first), at(&second)), ((1614, 809), (1580, 1032 - 16 - 207 - 16 - 62)));
        assert_eq!(at(&elsewhere), (1580, 954));
        second.draw();
        assert!(!second.moves());
        drop(first);
        second.settle();
        assert_eq!(at(&second), (1580, 954));
        assert!(second.moves() && second.now().y < 954, "it glides");
        // However few pictures there were meanwhile, it ends there.
        second.since -= Duration::from_secs(1);
        assert!(second.moves());
        assert_eq!((second.draw().y, second.moves()), (954, false));
    }

    #[test]
    fn it_goes_with_the_screen() {
        let mut place = Place::new(By::Nowhere, room(-3), (324, 62));
        // The game hides the taskbar: down with it. A smaller picture: there at once.
        place.room.free.bottom = 1080;
        place.settle();
        assert_eq!((place.from.y, at(&place)), (954, (1580, 1002)));
        place.room.free = RECT { left: 0, top: 0, right: 1280, bottom: 960 };
        place.settle();
        assert_eq!((place.now().x, place.now().y), (940, 882));
        // Made again for 200 %.
        place.room.scale = 2.0;
        place.resize((648, 124));
        assert_eq!(at(&place), (1280 - 32 - 648, 960 - 32 - 124));
    }

    #[test]
    fn a_window_that_is_gone_moves_nothing() {
        assert!(Room::find(By::Window(0x7fff_fff1)).is_none());
        let mut place = Place::new(By::Nowhere, room(-4), (100, 50));
        let before = place.to;
        place.follow(By::Window(0x7fff_fff1));
        place.look();
        assert_eq!(place.to, before);
        assert!(Room::find(By::Point(POINT::default())).is_some_and(|room| room.scale >= 1.0));
    }
}
