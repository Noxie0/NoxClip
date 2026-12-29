//! Where everything is in the window of the snipping tool: all in one line, with a word
//! beside each icon or, in the small style, without.

use rewarp::canvas::Canvas;
use windows::Win32::Foundation::{POINT, RECT};

use super::super::bar::{Bar, Button, KINDS, PLACES, RIM};

/// In points.
const MARGIN: f32 = 8.0;
const HIGH: f32 = 34.0;
const APART: f32 = 8.0;
const NEW_WIDE: f32 = 74.0;
/// In the small style.
const ICON_WIDE: f32 = 34.0;
const DELAY_WIDE: f32 = 58.0;

/// How long one can wait, in seconds. Each click on the delay takes the next one.
pub(super) const WAITS: [u32; 4] = [0, 3, 5, 10];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    New,
    Choice(Button),
}

pub(super) struct Places {
    pub(super) size: (i32, i32),
    pub(super) grooves: [RECT; 2],
    pub(super) parts: Vec<(Part, RECT)>,
}

impl Places {
    /// Width of a screen on which there is room for it, in points.
    pub(super) fn needs(small: bool) -> f32 {
        if small { 410.0 } else { 760.0 }
    }

    pub(super) fn new(bar: &Bar, small: bool) -> Result<Self, String> {
        let canvas = Canvas::new(1, 1)?;
        let [margin, gap, high, rim] = [MARGIN, APART, HIGH, RIM].map(|points| bar.px(points));
        let wide = |button: Button| match button {
            Button::Delay if small => bar.px(DELAY_WIDE),
            _ if small => bar.px(ICON_WIDE),
            // It keeps its width whatever is chosen.
            Button::Delay => WAITS.map(|secs| bar.wide(canvas.measure(&delay(secs), &bar.font).0)).into_iter().max().unwrap_or(0),
            button => bar.wide(canvas.measure(button.name(), &bar.font).0),
        };
        let place = |left: i32, wide: i32| RECT { left, top: margin, right: left + wide, bottom: margin + high };
        let new = place(margin, bar.px(NEW_WIDE));
        let mut parts = vec![(Part::New, new)];
        // Side by side in their groove.
        let mut group = |left: i32, buttons: [Button; 3]| {
            let mut x = left + rim;
            for button in buttons {
                let all = place(x, wide(button));
                parts.push((Part::Choice(button), RECT { top: all.top + rim, bottom: all.bottom - rim, ..all }));
                x = all.right;
            }
            place(left, x + rim - left)
        };
        let kinds = group(new.right + gap, KINDS);
        let places = group(kinds.right + gap, PLACES);
        let last = place(places.right + gap, wide(Button::Delay));
        parts.push((Part::Choice(Button::Delay), last));
        Ok(Self { size: (last.right + margin, high + margin * 2), grooves: [kinds, places], parts })
    }

    pub(super) fn of(&self, part: Part) -> Option<RECT> {
        self.parts.iter().find(|(p, _)| *p == part).map(|(_, place)| *place)
    }

    pub(super) fn at(&self, p: POINT) -> Option<Part> {
        let holds = |a: &RECT| (a.left..a.right).contains(&p.x) && (a.top..a.bottom).contains(&p.y);
        self.parts.iter().find(|(_, place)| holds(place)).map(|(part, _)| *part)
    }
}

pub(super) fn delay(secs: u32) -> String {
    if secs == 0 { "No delay".to_owned() } else { format!("{secs} seconds") }
}
