//! The window of the snipping tool, which the Start menu opens. "New" freezes the screen;
//! what to make, what to take and a delay can be chosen before. All in one line, see [`places`].
//! The key does without the window.

mod places;

use std::cell::RefCell;
use std::mem::size_of;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use rewarp::canvas::{Canvas, Rgb};
use rewarp::config::{Hotkey, SnipBar};
use rewarp::screenshot::app::{self, Wish};
use rewarp::ui_kit::icons;
use windows::core::{w, GUID, PCWSTR, PROPVARIANT};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, ClientToScreen, EndPaint, InvalidateRect, DT_CENTER, DT_LEFT, PAINTSTRUCT, SRCCOPY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::super::core::{hold, Core};
use super::super::lifecycle::{catching, Claim};
use super::bar::{Bar, Button, Look, Take, BACK, GROOVE, HOW, LIME, TEXT};
use super::choice::Shape;
use super::tip::Tip;
use super::{card, last, scale_at, snip, tell_failure, Film, Made, SNIPPING};
use places::{delay, Part, Places, WAITS};

/// Setup looks for it too. Tests must not find the one of the user.
const CLASS: PCWSTR = if cfg!(test) { w!("RewarpSnippingToolTest") } else { w!("RewarpSnippingTool") };
const TITLE: PCWSTR = w!("Rewarp Snipping Tool");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
/// From other threads and programs: a screenshot is wanted, or this window.
const NEW: u32 = WM_APP + 1;
const TO_FRONT: u32 = WM_APP + 2;
/// The style has changed in the settings: 1 is the small one.
const STYLED: u32 = WM_APP + 3;

/// The plus sign, and from there to the word, in points.
const SIGN: f32 = 16.0;
const BESIDE: f32 = 5.0;

/// How long the pointer rests on something, in milliseconds, before a few words appear.
const RESTS: u32 = 400;
const TIP: usize = 1;

const LIME_LIT: Rgb = [199, 250, 94];
const LIME_HELD: Rgb = [160, 212, 50];
const ON_LIME: Rgb = [12, 12, 13];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    New,
    Close,
}

struct Tool {
    bar: Bar,
    canvas: Canvas,
    places: Places,
    scale: f32,
    /// Icons only.
    small: bool,
    /// It was minimized when the style changed, so that comes when it is back.
    small_later: Option<bool>,
    take: Take,
    shape: Shape,
    wait: u32,
    /// The key that does the same, if the recorder listens to it.
    key: String,
    under: Option<Part>,
    /// A few words about it, once the pointer rests there.
    tip: Option<Tip>,
    /// "New" is held down.
    held: bool,
    /// A screenshot or a recording is being made.
    busy: bool,
    /// It was in front when that began, and is again afterwards.
    in_front: bool,
    asks: Option<Asks>,
}

impl Tool {
    fn new(scale: f32, small: bool, (take, shape): (Take, Shape), key: String) -> Result<Self, String> {
        let bar = Bar::tight(scale);
        let places = Places::new(&bar, small)?;
        let canvas = Canvas::new(places.size.0, places.size.1)?;
        let mut tool = Self {
            bar, canvas, places, scale, small, small_later: None, take, shape, wait: 0, key,
            under: None, tip: None, held: false, busy: false, in_front: true, asks: None,
        };
        tool.compose();
        Ok(tool)
    }

    /// The window is on a screen where things are larger or smaller, or in its other style.
    fn resize(&mut self, scale: f32, small: bool) -> Result<(), String> {
        let chosen = (self.take, self.shape);
        let new = Self::new(scale, small, chosen, self.key.clone())?;
        *self = Self { wait: self.wait, busy: self.busy, in_front: self.in_front, asks: self.asks, ..new };
        self.compose();
        Ok(())
    }

    fn pick(&mut self, button: Button) {
        match button {
            Button::Photo => self.take = Take::Photo,
            Button::Video => self.take = Take::Video,
            Button::Text => self.take = Take::Text,
            Button::Area => self.shape = Shape::Area,
            Button::Window => self.shape = Shape::Window,
            Button::Screen => self.shape = Shape::Screen,
            Button::Delay => {
                let next = WAITS.into_iter().find(|secs| *secs > self.wait);
                self.wait = next.unwrap_or(0);
            }
            _ => {}
        }
        last::keep((self.take, self.shape));
    }

    /// What appears beside it: its name, or what it is for if the name is on it.
    fn about(&self, part: Part) -> String {
        match part {
            Part::New => {
                let what = match self.take {
                    Take::Photo => "New screenshot",
                    Take::Video => "New recording",
                    Take::Text => "Copy text from the screen",
                };
                if self.key.is_empty() { what.to_owned() } else { format!("{what} ({})", self.key) }
            }
            Part::Choice(button) if !self.small => button.about().to_owned(),
            Part::Choice(Button::Delay) if self.wait > 0 => format!("Delay: {}", delay(self.wait)),
            Part::Choice(Button::Delay) => delay(0),
            Part::Choice(button) => button.name().to_owned(),
        }
    }

    fn compose(&mut self) {
        let whole = self.canvas.whole();
        self.canvas.fill(whole, 0.0, BACK, 1.0);
        let round = 9.0 * self.scale;
        for groove in self.places.grooves {
            self.canvas.fill(groove, round, GROOVE, 1.0);
        }
        let look = Look { take: self.take, shape: self.shape, open: None };
        for (part, place) in &self.places.parts {
            let lit = self.under == Some(*part);
            match *part {
                Part::New => {
                    let back = if self.held && lit { LIME_HELD } else if lit { LIME_LIT } else { LIME };
                    self.canvas.fill(*place, round, back, 1.0);
                    let (sign, between) = (self.bar.px(SIGN), self.bar.px(BESIDE));
                    let word = self.canvas.measure("New", &self.bar.font).0;
                    let left = (place.left + place.right - sign - between - word) / 2;
                    let there = RECT { left, right: left + sign, ..*place };
                    self.canvas.write(icons::ADD, &self.bar.bold_icons, there, DT_CENTER | HOW, ON_LIME);
                    let there = RECT { left: there.right + between, ..*place };
                    self.canvas.write("New", &self.bar.font, there, DT_LEFT | HOW, ON_LIME);
                }
                Part::Choice(button) => {
                    let waits = button == Button::Delay;
                    let chosen = if waits { self.wait > 0 } else { button.is_chosen(look) };
                    let ink = self.bar.back(&mut self.canvas, *place, chosen && !waits, lit);
                    let (words, short) = (if chosen { TEXT } else { ink }, format!("{} s", self.wait));
                    if !self.small {
                        let word = if waits { delay(self.wait) } else { button.name().to_owned() };
                        self.bar.label(&mut self.canvas, button, &word, *place, words, chosen);
                        continue;
                    }
                    let (icon, font) = self.bar.icon(button);
                    let there = if waits { RECT { left: place.left + self.bar.px(4.0), right: place.left + self.bar.px(30.0), ..*place } } else { *place };
                    self.canvas.write(icon, font, there, DT_CENTER | HOW, if chosen { LIME } else { ink });
                    if waits {
                        let there = RECT { left: there.right + self.bar.px(2.0), ..*place };
                        self.canvas.write(&short, &self.bar.font, there, DT_LEFT | HOW, words);
                    }
                }
            }
        }
    }
}

thread_local! {
    static OPEN: RefCell<Option<Tool>> = const { RefCell::new(None) };
}

fn with_tool<T>(job: impl FnOnce(&mut Tool) -> T) -> Option<T> {
    OPEN.with_borrow_mut(|open| open.as_mut().map(job))
}

/// Changes something, which is then painted anew.
fn change(hwnd: HWND, how: impl FnOnce(&mut Tool)) {
    with_tool(|tool| {
        how(tool);
        tool.compose();
    });
    // SAFETY: only marks the window; the painting comes later.
    let _ = unsafe { InvalidateRect(hwnd, None, false) };
}

// ---- from outside ----

/// The window, also of another program.
fn find() -> Option<HWND> {
    // SAFETY: the name is constant.
    unsafe { FindWindowW(CLASS, None) }.ok()
}

/// The same as a click on "New". False if the window is not there to be clicked.
pub(super) fn press_new() -> bool {
    // SAFETY: both accept a window that is gone meanwhile.
    find().is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd).as_bool() && PostMessageW(hwnd, NEW, WPARAM(0), LPARAM(0)).is_ok() })
}

/// Puts the open window in front. False if there is none.
pub(super) fn bring_to_front() -> bool {
    // SAFETY: as above. The other program may put its window in front then, as we now could.
    find().is_some_and(|hwnd| unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(hwnd, TO_FRONT, WPARAM(0), LPARAM(0)).is_ok()
    })
}

/// How it looks from now on, also if it is open already.
pub(in super::super) fn restyle(bar: SnipBar) {
    if let Some(hwnd) = find() {
        // SAFETY: as above.
        let _ = unsafe { PostMessageW(hwnd, STYLED, WPARAM(usize::from(bar == SnipBar::Small)), LPARAM(0)) };
    }
}

/// Opens the window beside the recorder, or brings it to the front.
pub(in super::super) fn open(core: &Core) {
    // One window at a time, also when it is asked for twice in a moment.
    static RUNS: AtomicBool = AtomicBool::new(false);
    if bring_to_front() {
        return;
    }
    let Some(claim) = Claim::take(&RUNS) else { return };
    let shared = core.clone();
    let spawned = thread::Builder::new().name("snipping tool".into()).spawn(move || {
        let _claim = claim;
        let key = hold(&shared).config.keys[Hotkey::Screenshot].clone();
        if let Err(e) = catching(|| run(&shared, key, false)) {
            tell_failure(&shared, &e);
        }
    });
    if let Err(e) = spawned {
        tell_failure(core, &e.to_string());
    }
}

// ---- the window ----

/// Shows the window until the user closes it. `alone`: there is no recorder, so a part of the
/// screen that is to be recorded is given back.
pub(super) fn run(core: &Core, key: String, alone: bool) -> Result<Option<Film>, String> {
    let mut at = POINT::default();
    // SAFETY: the out parameter outlives the call.
    let _ = unsafe { GetCursorPos(&mut at) };
    let (scale, room) = scale_at(at);
    let small = hold(core).config.screenshots.bar == SnipBar::Small;
    OPEN.set(Some(Tool::new(fitting(scale, small, room), small, last::chosen(), key)?));
    let window = Window::open(scale, room).map_err(|e| format!("The snipping tool's window: {e}"))?;
    loop {
        match next_wish() {
            Asks::Close => return Ok(None),
            // The recorder was started meanwhile. It can do more, so it goes on from here.
            Asks::New if alone && rewarp::ipc::is_recorder_running() => {
                drop(window);
                app::pass_on(Wish::Snip);
                return Ok(None);
            }
            Asks::New => {
                if let Some(film) = make(core, window.0, alone) {
                    return Ok(Some(film));
                }
            }
        }
    }
}

/// What the user does next.
fn next_wish() -> Asks {
    super::forget_quit();
    let mut message = MSG::default();
    loop {
        if let Some(asks) = with_tool(|tool| tool.asks.take()).flatten() {
            return asks;
        }
        // SAFETY: the message outlives the calls.
        unsafe {
            if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
                return Asks::Close;
            }
            DispatchMessageW(&message);
        }
    }
}

/// Makes what is chosen while the window is out of the way. Gives a film back that needs the
/// whole recorder.
fn make(core: &Core, hwnd: HWND, alone: bool) -> Option<Film> {
    // The key was quicker.
    let claim = Claim::take(&SNIPPING)?;
    let (chosen, wait) = with_tool(|tool| {
        tool.busy = true;
        ((tool.take, tool.shape), tool.wait)
    })?;
    hide(hwnd);
    let made = catching(|| snip(core, chosen, wait));
    drop(claim);
    // Something else may have been chosen on the bar.
    let (take, shape) = last::chosen();
    change(hwnd, |tool| (tool.take, tool.shape) = (take, shape));
    let made = match made {
        Ok(Some(Made::Film(part))) if alone => return Some(Film { from_tool: true, ..part }),
        Ok(Some(Made::Film(part))) => part.run(core).map(|()| Some(Made::Done)),
        made => made,
    };
    // The keyboard stays where the picture is wanted.
    come_back(hwnd, matches!(made, Ok(None)));
    match made {
        Ok(Some(Made::Shot(card, room))) => card::show(card, room),
        Ok(_) => {}
        Err(e) => tell_failure(core, &e),
    }
    None
}

fn set_look(hwnd: HWND, what: DWMWINDOWATTRIBUTE, value: u32) {
    // SAFETY: a number of four bytes, which outlives the call. Older versions of Windows do not know all.
    let _ = unsafe { DwmSetWindowAttribute(hwnd, what, (&raw const value).cast(), size_of::<u32>() as u32) };
}

/// At once, and gone from the screen when this returns.
fn hide(hwnd: HWND) {
    drop_tip(hwnd);
    set_look(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
    // SAFETY: the window belongs to this thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        for _ in 0..2 {
            let _ = DwmFlush();
        }
    }
    // The window behind it shows that it is in front now.
    thread::sleep(Duration::from_millis(40));
}

fn come_back(hwnd: HWND, with_keys: bool) {
    let back = with_tool(|tool| {
        tool.busy = false;
        (tool.asks != Some(Asks::Close)).then_some(tool.in_front)
    });
    let Some(in_front) = back.flatten() else { return };
    // SAFETY: the window belongs to this thread.
    unsafe {
        if in_front {
            // Above the others, but not for good.
            for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
                let _ = SetWindowPos(hwnd, place, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            if with_keys {
                let _ = SetForegroundWindow(hwnd);
            }
        } else {
            // Behind the game it was behind before.
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }
    }
    set_look(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 0);
}

/// Gone when dropped, and what it shows with it.
struct Window(HWND);

impl Window {
    /// In the middle of `room`, where things are so much larger.
    fn open(scale: f32, room: RECT) -> windows::core::Result<Self> {
        let size = with_tool(|tool| tool.places.size).unwrap_or((1, 1));
        // SAFETY: the names are constant, the window procedure lives as long as the program, and
        // the window is made, used and ended on this thread.
        unsafe {
            let instance = HINSTANCE::from(GetModuleHandleW(None)?);
            let icon = |what| {
                let side = GetSystemMetrics(what);
                // The program's own, which has the number 1.
                LoadImageW(instance, PCWSTR(1 as _), IMAGE_ICON, side, side, LR_SHARED).map_or(HICON::default(), |icon| HICON(icon.0))
            };
            let description = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                hIcon: icon(SM_CXICON),
                hIconSm: icon(SM_CXSMICON),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            // Fails if the class is there already, which is fine.
            RegisterClassExW(&description);
            let (wide, high) = outer(size, scale);
            // Tests keep away from what the user is doing.
            let (x, y) = if cfg!(test) { (-9000, -9000) } else { ((room.left + room.right - wide) / 2, (room.top + room.bottom - high) / 2) };
            let window = Self(CreateWindowExW(WS_EX_APPWINDOW, CLASS, TITLE, STYLE, x, y, wide, high, None, None, instance, None)?);
            let hwnd = window.0;
            set_look(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
            set_look(hwnd, DWMWA_CAPTION_COLOR, u32::from_le_bytes([BACK[0], BACK[1], BACK[2], 0]));
            if let Some(Err(e)) = std::env::current_exe().ok().map(|me| tell_taskbar(hwnd, Some(&me))) {
                rewarp::log::warn("screenshot", &format!("the taskbar does not know the snipping tool: {e}"));
            }
            let _ = ShowWindow(hwnd, if cfg!(test) { SW_SHOWNOACTIVATE } else { SW_SHOW });
            if !cfg!(test) {
                let _ = SetForegroundWindow(hwnd);
            }
            Ok(window)
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Windows keeps the texts for good otherwise.
        let _ = tell_taskbar(self.0, None);
        // SAFETY: made on this thread.
        let _ = unsafe { DestroyWindow(self.0) };
        OPEN.set(None);
    }
}

/// Its size with the title bar.
fn outer((width, height): (i32, i32), scale: f32) -> (i32, i32) {
    let mut area = RECT { left: 0, top: 0, right: width, bottom: height };
    // SAFETY: the area outlives the call.
    let _ = unsafe { AdjustWindowRectExForDpi(&mut area, STYLE, false, WS_EX_APPWINDOW, (scale * 96.0).round() as u32) };
    (area.right - area.left, area.bottom - area.top)
}

/// On a very narrow screen it still has to fit.
fn fitting(scale: f32, small: bool, room: RECT) -> f32 {
    scale.min((room.right - room.left) as f32 / Places::needs(small))
}

/// On a screen where things are so much larger, or in the other style. Its middle stays in the
/// middle of `place`.
fn resize(hwnd: HWND, scale: f32, small: bool, place: RECT) {
    drop_tip(hwnd);
    let middle = (place.left + place.right) / 2;
    let room = scale_at(POINT { x: middle, y: place.top }).1;
    let size = with_tool(|tool| {
        let restyled = tool.small != small;
        tool.resize(fitting(scale, small, room), small).map(|()| (outer(tool.places.size, scale), restyled))
    });
    let Some(Ok(((wide, high), restyled))) = size else { return };
    let mut left = middle - wide / 2;
    // While it is dragged to another screen it is partly outside.
    if restyled {
        left = left.min(room.right - wide).max(room.left);
    }
    // SAFETY: the window belongs to this thread.
    unsafe {
        let _ = SetWindowPos(hwnd, None, left, place.top, wide, high, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(hwnd, None, false);
    }
}

fn change_style(hwnd: HWND, small: bool) {
    // SAFETY: only asks.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        with_tool(|tool| tool.small_later = Some(small));
        return;
    }
    let mut place = RECT::default();
    // SAFETY: the window belongs to this thread, and the place outlives the call.
    let scale = unsafe {
        let _ = GetWindowRect(hwnd, &mut place);
        GetDpiForWindow(hwnd) as f32 / 96.0
    };
    if with_tool(|tool| tool.small != small) == Some(true) {
        resize(hwnd, scale, small, place);
    }
}

/// Pinned to the taskbar it opens this window again, and not the recorder. Without `me`, the
/// path of this program, all of that is taken back.
fn tell_taskbar(hwnd: HWND, me: Option<&Path>) -> windows::core::Result<()> {
    const APP: GUID = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);
    let _com = rewarp::mf::Com::start();
    // SAFETY: the window belongs to this thread.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd)? };
    // What it starts, its icon and its name. The ID comes last, which makes the others count.
    for pid in 2..=5 {
        let text = me.map(|me| match pid {
            2 => format!("\"{}\" {}", me.display(), app::TOOL),
            3 => format!("{},0", me.with_file_name("rewarp.exe").display()),
            4 => "Rewarp Snipping Tool".to_owned(),
            _ => app::TOOL_ID.to_owned(),
        });
        let value = text.map_or_else(PROPVARIANT::default, |text| PROPVARIANT::from(text.as_str()));
        // SAFETY: both outlive the call, which copies them.
        unsafe { store.SetValue(&PROPERTYKEY { fmtid: APP, pid }, &value)? };
    }
    Ok(())
}

fn paint(hwnd: HWND) {
    let mut job = PAINTSTRUCT::default();
    // SAFETY: called for WM_PAINT; begin and end belong together, and the canvas lives as long.
    unsafe {
        let dc = BeginPaint(hwnd, &mut job);
        with_tool(|tool| {
            let (width, height) = tool.places.size;
            let _ = BitBlt(dc, 0, 0, width, height, tool.canvas.dc(), 0, 0, SRCCOPY);
        });
        let _ = EndPaint(hwnd, &job);
    }
}

fn pointer(lparam: LPARAM) -> POINT {
    POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) }
}

/// `under` is what the pointer is on now.
fn point(hwnd: HWND, under: Option<Part>) {
    if with_tool(|tool| tool.under != under) != Some(true) {
        return;
    }
    change(hwnd, |tool| tool.under = under);
    // At once when there was one already.
    let at_once = drop_tip(hwnd);
    if under.is_some() && at_once {
        show_tip(hwnd);
    } else if under.is_some() {
        // SAFETY: the window belongs to this thread.
        unsafe { SetTimer(hwnd, TIP, RESTS, None) };
    }
}

/// True if there was one.
fn drop_tip(hwnd: HWND) -> bool {
    // SAFETY: fails if there is no such timer, which is fine.
    let _ = unsafe { KillTimer(hwnd, TIP) };
    // Its window ends after the tool is given back.
    let tip = with_tool(|tool| tool.tip.take()).flatten();
    tip.is_some()
}

/// Says what the pointer rests on.
fn show_tip(hwnd: HWND) {
    drop_tip(hwnd);
    let wanted = with_tool(|tool| {
        let part = tool.under.filter(|_| !tool.busy)?;
        let place = tool.places.of(part)?;
        // Below the window and not in it.
        Some((tool.about(part), RECT { top: 0, bottom: tool.places.size.1, ..place }, tool.scale))
    });
    let Some((words, place, scale)) = wanted.flatten() else { return };
    let mut corner = POINT::default();
    // SAFETY: the window belongs to this thread, and the corner outlives the call.
    let _ = unsafe { ClientToScreen(hwnd, &mut corner) };
    let place = RECT { left: place.left + corner.x, right: place.right + corner.x, top: place.top + corner.y, bottom: place.bottom + corner.y };
    let tip = Tip::open(&words, place, scale_at(corner).1, scale).ok();
    with_tool(|tool| tool.tip = tip);
}

/// While a screenshot is made, that one comes first.
fn ask_for_new(hwnd: HWND) {
    if with_tool(|tool| tool.busy) == Some(true) {
        return super::waiting::end();
    }
    // SAFETY: only asks.
    let in_front = unsafe { GetForegroundWindow() } == hwnd;
    with_tool(|tool| (tool.asks, tool.in_front) = (Some(Asks::New), in_front));
    card::close();
}

/// Somebody opened the tool again. While a screenshot is made it comes back by itself.
fn come_to_front(hwnd: HWND) {
    let free = with_tool(|tool| {
        // It was only waiting for the card to go.
        tool.asks = tool.asks.filter(|asks| *asks != Asks::Close);
        !tool.busy
    });
    if free == Some(true) {
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            let mut leaving = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            // SAFETY: the description outlives the call.
            let _ = unsafe { TrackMouseEvent(&mut leaving) };
            point(hwnd, with_tool(|tool| tool.places.at(pointer(lparam))).flatten());
        }
        WM_MOUSELEAVE => point(hwnd, None),
        WM_TIMER if wparam.0 == TIP => show_tip(hwnd),
        WM_LBUTTONDOWN => {
            drop_tip(hwnd);
            match with_tool(|tool| tool.places.at(pointer(lparam))).flatten() {
                Some(Part::New) => {
                    // SAFETY: the window belongs to this thread.
                    unsafe { SetCapture(hwnd) };
                    change(hwnd, |tool| (tool.held, tool.under) = (true, Some(Part::New)));
                }
                Some(Part::Choice(button)) => change(hwnd, |tool| tool.pick(button)),
                None => {}
            }
        }
        WM_LBUTTONUP => {
            let clicked = with_tool(|tool| tool.held && tool.places.at(pointer(lparam)) == Some(Part::New)) == Some(true);
            // SAFETY: gives up what was taken above.
            let _ = unsafe { ReleaseCapture() };
            if clicked {
                ask_for_new(hwnd);
            }
        }
        WM_CAPTURECHANGED => change(hwnd, |tool| tool.held = false),
        // Not again and again while it is held down.
        WM_KEYDOWN if lparam.0 & 1 << 30 == 0 && [VK_RETURN.0, VK_SPACE.0, u16::from(b'N')].map(usize::from).contains(&wparam.0) => ask_for_new(hwnd),
        NEW => ask_for_new(hwnd),
        TO_FRONT => come_to_front(hwnd),
        STYLED => change_style(hwnd, wparam.0 == 1),
        WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
            if let Some(small) = with_tool(|tool| tool.small_later.take()).flatten() {
                change_style(hwnd, small);
            }
        }
        WM_DPICHANGED => {
            // SAFETY: Windows gives a valid place with this message.
            let place = unsafe { *(lparam.0 as *const RECT) };
            let small = with_tool(|tool| tool.small) == Some(true);
            resize(hwnd, (wparam.0 & 0xffff) as f32 / 96.0, small, place);
        }
        WM_CLOSE => {
            drop_tip(hwnd);
            with_tool(|tool| tool.asks = Some(Asks::Close));
            // SAFETY: the window belongs to this thread. A card may still be there for a moment.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        // SAFETY: passes on what we got.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests;
