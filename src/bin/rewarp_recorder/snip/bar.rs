//! The bar at the top while the screen stands still: what to make, what to take,
//! a delay, and a way out. Only icons, so that it hides little; the line below
//! says in words what they are, or what to do next.

use rewarp::canvas::{Canvas, Font, Rgb};
use rewarp::ui_kit::icons;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{DRAW_TEXT_FORMAT, DT_CENTER, DT_LEFT, DT_NOCLIP, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER};

use super::choice::Shape;

pub(super) const BACK: Rgb = [30, 30, 33];
/// Behind the buttons of which one is chosen.
pub(super) const GROOVE: Rgb = [18, 18, 20];
/// A fine line around everything, so it stands out on dark pictures too.
const RIM_INK: Rgb = [58, 58, 64];
const LIT: Rgb = [48, 48, 53];
const CHOSEN: Rgb = [62, 62, 69];
const TEXT: Rgb = [236, 236, 239];
pub(super) const MUTED: Rgb = [168, 168, 176];
pub(super) const LIME: Rgb = [182, 240, 60];

/// In points.
pub(super) const HIGH: f32 = 34.0;
/// Between the groups.
pub(super) const APART: f32 = 8.0;
pub(super) const ICON: f32 = 17.0;
const EDGE: f32 = 6.0;
/// Around the buttons in a groove.
const RIM: f32 = 3.0;
const WIDE: f32 = 36.0;
/// The one with a menu also has an arrow.
const WIDE_WITH_ARROW: f32 = 46.0;
const ARROW: f32 = 14.0;
const TOP: f32 = 16.0;
/// The line below the bar: how far, and how high.
const HINT: (f32, f32) = (7.0, 27.0);
const ROW: f32 = 30.0;
const MENU_W: f32 = 108.0;

/// How far the shadow reaches, and how much lower it is.
const SHADE: (f32, f32) = (9.0, 3.0);

/// What one can wait, in seconds.
pub(super) const WAITS: [u32; 4] = [3, 5, 10, 15];

pub(super) const HOW: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_VCENTER.0 | DT_SINGLELINE.0 | DT_NOPREFIX.0 | DT_NOCLIP.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Photo,
    Video,
    Text,
    Area,
    Window,
    Screen,
    /// Opens the menu with those below.
    Delay,
    Wait(u32),
    Close,
}

/// What is made of the marked part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Take {
    Photo,
    Video,
    Text,
}

/// What the bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Look {
    pub(super) take: Take,
    pub(super) shape: Shape,
    /// The menu of the delay is open.
    pub(super) open: bool,
}

pub(super) const KINDS: [Button; 3] = [Button::Photo, Button::Video, Button::Text];
pub(super) const PLACES: [Button; 3] = [Button::Area, Button::Window, Button::Screen];

impl Button {
    /// The icon, and whether it is from the bold set.
    fn icon(self) -> (&'static str, bool) {
        match self {
            Self::Photo => (icons::PHOTO, false),
            Self::Video => (icons::VIDEO, false),
            Self::Text => (icons::TEXT, true),
            Self::Area => (icons::AREA, true),
            Self::Window => (icons::WINDOW, false),
            Self::Screen => (icons::DESKTOP, false),
            Self::Delay | Self::Wait(_) => (icons::TIMER, false),
            Self::Close => (icons::CLOSE, true),
        }
    }

    /// Shown while the pointer is on it. English.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Photo => "Screenshot",
            Self::Video => "Record video",
            Self::Text => "Copy text",
            Self::Area => "Select an area",
            Self::Window => "Select a window",
            Self::Screen => "Full screen",
            Self::Delay | Self::Wait(_) => "Delay",
            Self::Close => "Close (Esc)",
        }
    }

    pub(super) fn is_chosen(self, look: Look) -> bool {
        match self {
            Self::Photo => look.take == Take::Photo,
            Self::Video => look.take == Take::Video,
            Self::Text => look.take == Take::Text,
            Self::Area => look.shape == Shape::Area,
            Self::Window => look.shape == Shape::Window,
            Self::Screen => look.shape == Shape::Screen,
            Self::Delay | Self::Wait(_) | Self::Close => false,
        }
    }
}

/// What to do next.
fn next_step(look: Look) -> &'static str {
    match (look.shape, look.take) {
        (Shape::Window, _) => "Click a window",
        (Shape::Screen, _) => "Click the screen you want",
        (Shape::Area, Take::Photo) => "Drag an area or click a window",
        (Shape::Area, Take::Video) => "Drag an area or click a window to record",
        (Shape::Area, Take::Text) => "Drag over text or click a window",
    }
}

pub(super) struct Bar {
    icons: Font,
    pub(super) bold_icons: Font,
    arrow: Font,
    pub(super) font: Font,
    pub(super) small: Font,
    scale: f32,
}

/// Where everything is.
struct Parts {
    whole: RECT,
    grooves: [RECT; 2],
    buttons: Vec<(Button, RECT)>,
}

impl Bar {
    /// Width of a screen on which it has some room, in points.
    pub(super) const NEEDS: f32 = 480.0;

    pub(super) fn new(scale: f32) -> Self {
        let px = |points: f32| (points * scale).round() as i32;
        Self {
            icons: Font::icons(px(ICON)),
            bold_icons: Font::bold_icons(px(ICON - 1.0)),
            arrow: Font::bold_icons(px(10.0)),
            font: Font::new(px(13.0)),
            small: Font::new(px(12.0)),
            scale,
        }
    }

    pub(super) fn px(&self, points: f32) -> i32 {
        (points * self.scale).round() as i32
    }

    /// Icons side by side in their groove.
    pub(super) fn group(&self, left: i32, top: i32, buttons: [Button; 3]) -> (RECT, Vec<(Button, RECT)>) {
        let (rim, high, wide) = (self.px(RIM), self.px(HIGH), self.px(WIDE));
        let place = |n: usize| {
            let left = left + rim + wide * n as i32;
            RECT { left, top: top + rim, right: left + wide, bottom: top + high - rim }
        };
        let groove = RECT { left, top, right: place(buttons.len()).left + rim, bottom: top + high };
        (groove, buttons.into_iter().enumerate().map(|(n, button)| (button, place(n))).collect())
    }

    fn parts(&self, screen: RECT) -> Parts {
        let [edge, high, apart, arrow] = [EDGE, HIGH, APART, WIDE_WITH_ARROW].map(|points| self.px(points));
        let top = screen.top + self.px(TOP);
        // First from 0 on, then to the middle of the screen.
        let (kinds, mut buttons) = self.group(edge, top + edge, KINDS);
        let (places, more) = self.group(kinds.right + apart, top + edge, PLACES);
        let row = |left: i32, wide: i32| RECT { left, right: left + wide, ..places };
        let delay = row(places.right + apart, arrow);
        let close = row(delay.right, high);
        buttons.extend(more.into_iter().chain([(Button::Delay, delay), (Button::Close, close)]));
        let wide = close.right + edge;
        let left = (screen.left + screen.right - wide) / 2;
        let moved = |r: RECT| RECT { left: r.left + left, right: r.right + left, ..r };
        Parts {
            whole: RECT { left, top, right: left + wide, bottom: top + high + edge * 2 },
            grooves: [kinds, places].map(moved),
            buttons: buttons.into_iter().map(|(b, r)| (b, moved(r))).collect(),
        }
    }

    /// The menu of the delay, and its rows.
    fn menu(&self, parts: &Parts) -> (RECT, Vec<(Button, RECT)>) {
        let opener = parts.buttons.iter().find(|(b, _)| *b == Button::Delay).map_or(parts.whole, |b| b.1);
        let (edge, row, wide) = (self.px(5.0), self.px(ROW), self.px(MENU_W));
        let (left, top) = ((opener.left + opener.right - wide) / 2, parts.whole.bottom + self.px(HINT.0));
        let place = RECT { left, top, right: left + wide, bottom: top + edge * 2 + row * WAITS.len() as i32 };
        let line = |n: usize| {
            let top = top + edge + row * n as i32;
            RECT { left: left + edge, top, right: place.right - edge, bottom: top + row }
        };
        (place, WAITS.into_iter().enumerate().map(|(n, secs)| (Button::Wait(secs), line(n))).collect())
    }

    /// Everything one can click on now.
    pub(super) fn buttons(&self, screen: RECT, open: bool) -> Vec<(Button, RECT)> {
        let parts = self.parts(screen);
        let rows = if open { self.menu(&parts).1 } else { Vec::new() };
        parts.buttons.into_iter().chain(rows).collect()
    }

    /// The bar and, when it is open, the menu: nothing can be marked there.
    pub(super) fn covers(&self, screen: RECT, open: bool) -> Vec<RECT> {
        let parts = self.parts(screen);
        let menu = open.then(|| self.menu(&parts).0);
        std::iter::once(parts.whole).chain(menu).collect()
    }

    /// Everything it may paint on.
    pub(super) fn reach(&self, screen: RECT) -> RECT {
        let parts = self.parts(screen);
        let menu = self.menu(&parts).0;
        let shade = self.px(SHADE.0 + SHADE.1);
        RECT {
            left: parts.whole.left.min(menu.left) - shade,
            right: parts.whole.right.max(menu.right) + shade,
            top: parts.whole.top - shade,
            bottom: menu.bottom + shade,
        }
    }

    /// A dark card with a fine edge and a soft shadow.
    fn card(&self, on: &mut Canvas, r: RECT, round: f32) {
        let grown = |r: RECT, by: i32, down: i32| RECT { left: r.left - by, top: r.top - by + down, right: r.right + by, bottom: r.bottom + by + down };
        for step in 1..=5 {
            let by = SHADE.0 * step as f32 / 5.0;
            on.fill(grown(r, self.px(by), self.px(SHADE.1)), (round + by) * self.scale, [0; 3], 0.07);
        }
        let line = self.px(1.0).max(1);
        on.fill(r, round * self.scale, RIM_INK, 1.0);
        on.fill(grown(r, -line, 0), round * self.scale - line as f32, BACK, 1.0);
    }

    /// Draws it on what is there already. `over` is under the pointer.
    pub(super) fn paint(&self, on: &mut Canvas, screen: RECT, look: Look, over: Option<Button>) {
        let parts = self.parts(screen);
        self.card(on, parts.whole, 12.0);
        for groove in parts.grooves {
            on.fill(groove, 9.0 * self.scale, GROOVE, 1.0);
        }
        for (button, place) in &parts.buttons {
            let held_open = *button == Button::Delay && look.open;
            self.button(on, *button, *place, button.is_chosen(look), over == Some(*button) || held_open);
        }
        if look.open {
            let (menu, rows) = self.menu(&parts);
            self.card(on, menu, 11.0);
            for (button, place) in rows {
                let ink = self.back(on, place, false, over == Some(button));
                if let Button::Wait(secs) = button {
                    on.write(&format!("{secs} seconds"), &self.font, place, DT_CENTER | HOW, ink);
                }
            }
            return;
        }
        let words = over.map_or_else(|| next_step(look), Button::name);
        let wide = on.measure(words, &self.small).0 + self.px(22.0);
        let left = (screen.left + screen.right - wide) / 2;
        let top = parts.whole.bottom + self.px(HINT.0);
        let place = RECT { left, top, right: left + wide, bottom: top + self.px(HINT.1) };
        self.card(on, place, 8.0);
        on.write(words, &self.small, place, DT_CENTER | HOW, TEXT);
    }

    /// What lies behind a button. Gives the ink for what is written on it.
    fn back(&self, on: &mut Canvas, place: RECT, chosen: bool, lit: bool) -> Rgb {
        if !chosen && !lit {
            return MUTED;
        }
        on.fill(place, 7.0 * self.scale, if chosen { CHOSEN } else { LIT }, 1.0);
        TEXT
    }

    /// Its icon, with an arrow if it has a menu.
    pub(super) fn button(&self, on: &mut Canvas, button: Button, place: RECT, chosen: bool, lit: bool) {
        let ink = self.back(on, place, chosen, lit);
        let (icon, font) = self.icon(button);
        let arrow = if button == Button::Delay { self.px(ARROW) } else { 0 };
        on.write(icon, font, RECT { right: place.right - arrow, ..place }, DT_CENTER | HOW, if chosen { LIME } else { ink });
        if arrow > 0 {
            on.write(icons::CHEVRON_DOWN, &self.arrow, RECT { left: place.right - arrow - self.px(5.0), ..place }, DT_CENTER | HOW, ink);
        }
    }

    /// The same with a word instead of an arrow.
    pub(super) fn worded(&self, on: &mut Canvas, button: Button, word: &str, place: RECT, chosen: bool, lit: bool) {
        let ink = self.back(on, place, false, lit);
        let (icon, font) = self.icon(button);
        let middle = place.left + self.px(30.0);
        on.write(icon, font, RECT { left: place.left + self.px(6.0), right: middle, ..place }, DT_CENTER | HOW, if chosen { LIME } else { ink });
        on.write(word, &self.font, RECT { left: middle + self.px(3.0), ..place }, DT_LEFT | HOW, if chosen { TEXT } else { ink });
    }

    fn icon(&self, button: Button) -> (&'static str, &Font) {
        let (icon, bold) = button.icon();
        (icon, if bold { &self.bold_icons } else { &self.icons })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_its_place() {
        let screen = RECT { left: 100, top: 50, right: 2020, bottom: 1130 };
        let within = |a: &RECT, b: &RECT| a.left >= b.left && a.right <= b.right && a.top >= b.top && a.bottom <= b.bottom;
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let bar = Bar::new(scale);
            let parts = bar.parts(screen);
            assert_eq!(parts.buttons.len(), 8);
            assert!(parts.buttons.windows(2).all(|b| b[0].1.right <= b[1].1.left));
            assert!(parts.buttons.iter().all(|(_, b)| within(b, &parts.whole)));
            let (wide, high) = (parts.whole.right - parts.whole.left, parts.whole.bottom - parts.whole.top);
            assert!(wide as f32 <= 350.0 * scale && high as f32 <= 48.0 * scale, "{wide} x {high} at {scale}");
            let (before, behind) = (parts.whole.left - screen.left, screen.right - parts.whole.right);
            assert!((before - behind).abs() <= 1, "in the middle");
            let reach = bar.reach(screen);
            let (menu, rows) = bar.menu(&parts);
            assert!(within(&menu, &reach) && rows.iter().all(|(_, r)| within(r, &menu)));
            // The line below fits into what is painted anew.
            let canvas = Canvas::new(1, 1).unwrap();
            let fits = |words: &str| canvas.measure(words, &bar.small).0 + bar.px(22.0) <= reach.right - reach.left;
            assert!(parts.buttons.iter().all(|(button, _)| fits(button.name())));
            for (take, shape) in [Take::Photo, Take::Video, Take::Text].into_iter().flat_map(|t| [(t, Shape::Area), (t, Shape::Window), (t, Shape::Screen)]) {
                assert!(fits(next_step(Look { take, shape, open: false })), "{take:?} {shape:?} at {scale}");
            }
        }
    }
}
