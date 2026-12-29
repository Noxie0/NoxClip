//! The window of the snipping tool, which the Start menu opens. "New" freezes the screen;
//! what to make, what to take and a delay can be chosen before. The key does without it.

use std::cell::RefCell;
use std::mem::size_of;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use rewarp::canvas::{Canvas, Rgb};
use rewarp::config::Hotkey;
use rewarp::screenshot::app::{self, Wish};
use rewarp::ui_kit::icons;
use windows::core::{w, GUID, PCWSTR, PROPVARIANT};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, BitBlt, EndPaint, InvalidateRect, DT_CENTER, DT_LEFT, PAINTSTRUCT, SRCCOPY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::super::core::{hold, Core};
use super::super::lifecycle::{catching, Claim};
use super::bar::{self, Bar, Button, Look, Take, BACK, GROOVE, HOW, KINDS, LIME, MUTED, PLACES};
use super::choice::Shape;
use super::{card, last, scale_at, snip, tell_failure, Film, Made, SNIPPING};

/// Setup looks for it too. Tests must not find the one of the user.
const CLASS: PCWSTR = if cfg!(test) { w!("RewarpSnippingToolTest") } else { w!("RewarpSnippingTool") };
const TITLE: PCWSTR = w!("Rewarp Snipping Tool");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
/// From other threads and programs: a screenshot is wanted, or this window.
const NEW: u32 = WM_APP + 1;
const TO_FRONT: u32 = WM_APP + 2;

/// In points.
const MARGIN: f32 = 14.0;
const GAP: f32 = 9.0;
const HIGH: f32 = 38.0;
const HINT: f32 = 38.0;

/// How long one can wait, in seconds.
const WAITS: [Button; 4] = [Button::Wait(0), Button::Wait(3), Button::Wait(5), Button::Wait(10)];

/// Between the icon and the word of "New".
const BESIDE: f32 = 5.0;

const LIME_LIT: Rgb = [199, 250, 94];
const LIME_HELD: Rgb = [160, 212, 50];
const ON_LIME: Rgb = [12, 12, 13];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    New,
    Choice(Button),
}

/// Where everything is.
struct Places {
    size: (i32, i32),
    grooves: [RECT; 3],
    parts: Vec<(Part, RECT)>,
    hint: RECT,
}

impl Places {
    /// What to make beside "New"; below it what to take, and the delay.
    fn new(bar: &Bar, canvas: &Canvas) -> Self {
        let [margin, gap, rim, high, hint] = [MARGIN, GAP, bar::RIM, HIGH, HINT].map(|points| bar.px(points));
        let row = |buttons: &[Button], left: i32, top: i32| {
            let mut x = left + rim;
            let mut parts = Vec::new();
            for button in buttons {
                let right = x + wide(bar, canvas, *button);
                parts.push((Part::Choice(*button), RECT { left: x, top: top + rim, right, bottom: top + high - rim }));
                x = right;
            }
            (RECT { left, top, right: x + rim, bottom: top + high }, parts)
        };
        let (first, second) = (margin, margin + high + gap);
        let (places, below) = row(&PLACES, margin, second);
        let (waits, waiting) = row(&WAITS, places.right + gap, second);
        let wide = row(&KINDS, 0, first).0.right;
        let (kinds, above) = row(&KINDS, waits.right - wide, first);
        // It gets what is left of its row.
        let new = RECT { left: margin, top: first, right: kinds.left - gap, bottom: first + high };
        let parts = std::iter::once((Part::New, new)).chain(above).chain(below).chain(waiting).collect();
        let hint = RECT { left: 0, top: second + high, right: waits.right + margin, bottom: second + high + hint };
        Self { size: (hint.right, hint.bottom), grooves: [kinds, places, waits], parts, hint }
    }
}

fn seconds(secs: u32) -> String {
    format!("{secs} s")
}

/// Only the first delay has an icon beside its word.
fn wide(bar: &Bar, canvas: &Canvas, button: Button) -> i32 {
    let (icon, word) = match button {
        Button::Wait(secs @ 1..) => (0.0, canvas.measure(&seconds(secs), &bar.font).0),
        _ => (bar::ICON + bar::BESIDE, canvas.measure(button.name(), &bar.font).0),
    };
    bar.px(bar::INSET * 2.0 + icon) + word
}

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
    take: Take,
    shape: Shape,
    wait: u32,
    /// The key that does the same, if the recorder listens to it.
    key: String,
    under: Option<Part>,
    /// "New" is held down.
    held: bool,
    /// A screenshot or a recording is being made.
    busy: bool,
    /// It was in front when that began, and is again afterwards.
    in_front: bool,
    asks: Option<Asks>,
}

impl Tool {
    fn new(scale: f32, (take, shape): (Take, Shape), key: String) -> Result<Self, String> {
        let bar = Bar::new(scale, false);
        let places = Places::new(&bar, &Canvas::new(1, 1)?);
        let canvas = Canvas::new(places.size.0, places.size.1)?;
        let mut tool =
            Self { bar, canvas, places, scale, take, shape, wait: 0, key, under: None, held: false, busy: false, in_front: true, asks: None };
        tool.compose();
        Ok(tool)
    }

    /// The window is on a screen where things are larger or smaller.
    fn resize(&mut self, scale: f32) -> Result<(), String> {
        let chosen = (self.take, self.shape);
        let new = Self::new(scale, chosen, self.key.clone())?;
        *self = Self { wait: self.wait, busy: self.busy, in_front: self.in_front, asks: self.asks, ..new };
        self.compose();
        Ok(())
    }

    fn at(&self, p: POINT) -> Option<Part> {
        let holds = |a: &RECT| (a.left..a.right).contains(&p.x) && (a.top..a.bottom).contains(&p.y);
        self.places.parts.iter().find(|(_, place)| holds(place)).map(|(part, _)| *part)
    }

    fn pick(&mut self, button: Button) {
        match button {
            Button::Photo => self.take = Take::Photo,
            Button::Video => self.take = Take::Video,
            Button::Text => self.take = Take::Text,
            Button::Area => self.shape = Shape::Area,
            Button::Window => self.shape = Shape::Window,
            Button::Screen => self.shape = Shape::Screen,
            Button::Wait(secs) => self.wait = secs,
            Button::Kind | Button::Where | Button::Delay | Button::Close => {}
        }
        last::keep((self.take, self.shape));
    }

    fn hint(&self) -> String {
        let what = match self.take {
            Take::Photo => "take a screenshot",
            Take::Video => "record your screen",
            Take::Text => "copy text from your screen",
        };
        let or = if self.key.is_empty() { String::new() } else { format!(" or {}", self.key) };
        format!("Press New{or} to {what}")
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
                    let (sign, between) = (self.bar.px(bar::ICON), self.bar.px(BESIDE));
                    let word = self.canvas.measure("New", &self.bar.font).0;
                    let left = (place.left + place.right - sign - between - word) / 2;
                    let there = RECT { left, right: left + sign, ..*place };
                    self.canvas.write(icons::ADD, &self.bar.bold_icons, there, DT_CENTER | HOW, ON_LIME);
                    let there = RECT { left: there.right + between, ..*place };
                    self.canvas.write("New", &self.bar.font, there, DT_LEFT | HOW, ON_LIME);
                }
                Part::Choice(button) => {
                    let chosen = button.is_chosen(look) || button == Button::Wait(self.wait);
                    let ink = self.bar.back(&mut self.canvas, *place, chosen, lit);
                    match button {
                        Button::Wait(secs @ 1..) => self.canvas.write(&seconds(secs), &self.bar.font, *place, DT_CENTER | HOW, ink),
                        _ => self.bar.label(&mut self.canvas, button, *place, ink, chosen),
                    }
                }
            }
        }
        let words = self.hint();
        self.canvas.write(&words, &self.bar.small, self.places.hint, DT_CENTER | HOW, MUTED);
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
    OPEN.set(Some(Tool::new(scale, last::chosen(), key)?));
    let window = Window::open(room).map_err(|e| format!("The snipping tool's window: {e}"))?;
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
    /// In the middle of `room`.
    fn open(room: RECT) -> windows::core::Result<Self> {
        let (scale, size) = with_tool(|tool| (tool.scale, tool.places.size)).unwrap_or((1.0, (1, 1)));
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
    if with_tool(|tool| tool.under != under) == Some(true) {
        change(hwnd, |tool| tool.under = under);
    }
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
            point(hwnd, with_tool(|tool| tool.at(pointer(lparam))).flatten());
        }
        WM_MOUSELEAVE => point(hwnd, None),
        WM_LBUTTONDOWN => match with_tool(|tool| tool.at(pointer(lparam))).flatten() {
            Some(Part::New) => {
                // SAFETY: the window belongs to this thread.
                unsafe { SetCapture(hwnd) };
                change(hwnd, |tool| (tool.held, tool.under) = (true, Some(Part::New)));
            }
            Some(Part::Choice(button)) => change(hwnd, |tool| tool.pick(button)),
            None => {}
        },
        WM_LBUTTONUP => {
            let clicked = with_tool(|tool| tool.held && tool.at(pointer(lparam)) == Some(Part::New)) == Some(true);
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
        WM_DPICHANGED => {
            let scale = (wparam.0 & 0xffff) as f32 / 96.0;
            let Some(Ok(size)) = with_tool(|tool| tool.resize(scale).map(|()| outer(tool.places.size, scale))) else { return LRESULT(0) };
            // SAFETY: Windows gives a valid place with this message.
            unsafe {
                let place = *(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, place.left, place.top, size.0, size.1, SWP_NOZORDER | SWP_NOACTIVATE);
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
        WM_CLOSE => {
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
mod tests {
    use super::*;

    fn tool(scale: f32) -> Tool {
        Tool::new(scale, (Take::Photo, Shape::Area), "F7".into()).unwrap()
    }

    fn middle(tool: &Tool, part: Part) -> POINT {
        let place = tool.places.parts.iter().find(|(p, _)| *p == part).unwrap().1;
        POINT { x: (place.left + place.right) / 2, y: (place.top + place.bottom) / 2 }
    }

    #[test]
    fn everything_has_its_place() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let tool = tool(scale);
            let (parts, (width, height)) = (&tool.places.parts, tool.places.size);
            assert_eq!(parts.len(), 11);
            for (i, (part, a)) in parts.iter().enumerate() {
                assert!(a.left >= 0 && a.right <= width && a.top >= 0 && a.bottom <= height, "{part:?}");
                assert!(parts[..i].iter().all(|(_, b)| super::super::choice::overlap(*a, *b).is_none()), "{part:?}");
                assert_eq!(tool.at(middle(&tool, *part)), Some(*part));
            }
            // "New" is the largest, and both rows end at the same edge.
            let new = parts[0].1;
            assert!(parts[1..].iter().all(|(_, r)| r.right - r.left < new.right - new.left));
            assert_eq!(tool.places.grooves[0].right, tool.places.grooves[2].right);
            assert_eq!((tool.at(POINT { x: 1, y: 1 }), tool.at(POINT { x: new.left, y: height - 5 })), (None, None));
        }
    }

    #[test]
    fn the_hint_says_what_new_does() {
        let mut tool = tool(1.0);
        assert_eq!(tool.hint(), "Press New or F7 to take a screenshot");
        tool.pick(Button::Video);
        tool.pick(Button::Screen);
        tool.pick(Button::Wait(5));
        assert_eq!((tool.take, tool.shape, tool.wait), (Take::Video, Shape::Screen, 5));
        // On another screen nothing of that is lost.
        tool.resize(1.5).unwrap();
        assert_eq!((tool.take, tool.shape, tool.wait, tool.scale), (Take::Video, Shape::Screen, 5, 1.5));
        assert_eq!(tool.hint(), "Press New or F7 to record your screen");
        tool.key.clear();
        assert_eq!(tool.hint(), "Press New to record your screen");
        for button in KINDS.iter().chain(&PLACES).chain(&WAITS) {
            tool.pick(*button);
            let wide = tool.canvas.measure(&tool.hint(), &tool.bar.small).0;
            assert!(wide < tool.places.size.0);
        }
    }

    /// Opens the real window, far away from every screen.
    #[test]
    fn it_opens_and_closes() {
        let core = super::super::super::testing::TestCore::new();
        let shared = core.arc();
        let shown = thread::spawn(move || run(&shared, "F7".into(), false).map(|film| film.is_none()));
        let hwnd = loop {
            if let Some(hwnd) = find() {
                break hwnd;
            }
            thread::sleep(Duration::from_millis(5));
        };
        let place = middle(&tool(unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) } as f32 / 96.0), Part::Choice(Button::Text));
        let at = LPARAM(((place.y << 16) | place.x) as isize);
        for (message, at) in [(WM_MOUSEMOVE, at), (WM_LBUTTONDOWN, at), (WM_LBUTTONUP, at), (WM_CLOSE, LPARAM(0))] {
            unsafe { PostMessageW(hwnd, message, WPARAM(0), at) }.unwrap();
        }
        assert_eq!(shown.join().unwrap(), Ok(true));
        assert_eq!(last::chosen().0, Take::Text);
        last::keep((Take::Photo, Shape::Area));
        assert!(!unsafe { IsWindow(hwnd) }.as_bool());
    }

    /// Dev aid: how it looks, in `REWARP_DUMP_DIR`.
    #[test]
    #[ignore = "needs REWARP_DUMP_DIR"]
    fn tool_looks() {
        for (name, scale) in [("tool_1", 1.0), ("tool_15", 1.5)] {
            let mut tool = tool(scale);
            tool.under = Some(Part::Choice(Button::Window));
            tool.compose();
            let (width, height) = tool.places.size;
            let bgra = tool.canvas.pixels().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            let to = std::path::Path::new(&std::env::var("REWARP_DUMP_DIR").unwrap()).join(format!("{name}.png"));
            rewarp::screenshot::save_png(&to, rewarp::screenshot::RawFrame { width: width as u32, height: height as u32, bgra }).unwrap();
        }
    }
}
