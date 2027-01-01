//! How large the video gets, from the size of what is recorded and the settings.

use super::*;

pub(super) fn even(size: (u32, u32)) -> (u32, u32) {
    (size.0 & !1, size.1 & !1)
}

pub(super) fn usable(size: (u32, u32)) -> bool {
    size.0 >= MIN_SOURCE.0 && size.1 >= MIN_SOURCE.1
}

/// The source's size before its first picture, if it can be known.
pub(super) fn source_size(native: bool, source: &Source, own: Option<(u32, u32)>) -> Option<(u32, u32)> {
    let hint = source.size_hint.filter(|_| native);
    [hint, own].into_iter().flatten().find(|size| usable(*size))
}

/// The best guess when it cannot. `shown`: the size of what is seen for now,
/// such as the screen when the game's window is gone.
pub(super) fn likely_size(native: bool, source: &Source, shown: Option<(u32, u32)>, preset: (u32, u32)) -> (u32, u32) {
    let screen = source.window.filter(|_| native).and_then(monitor_size_of);
    [shown, screen].into_iter().flatten().find(|size| usable(*size)).unwrap_or(preset)
}

/// What the settings and the encoder say about the size of a video.
#[derive(Clone, Copy)]
pub(super) struct Sizing {
    /// The screen the source is on, if it is a window.
    pub(super) screen: Option<(u32, u32)>,
    /// The source is a window with a title bar. Nothing stretches that.
    pub(super) in_window: bool,
    /// As large as the source.
    pub(super) native: bool,
    /// Enlarge a small source to the preset. Only for measuring.
    pub(super) upscale: bool,
    /// The chosen resolution.
    pub(super) preset: (u32, u32),
    /// More than this the encoder does not take.
    pub(super) longest: u32,
}

impl Sizing {
    pub(super) fn video(&self, source: (u32, u32)) -> (u32, u32) {
        let source = self.screen.filter(|screen| fills(source, *screen)).unwrap_or(source);
        if self.native {
            within(self.longest, source)
        } else if self.upscale {
            self.preset
        } else {
            fit(self.preset, source, !self.in_window)
        }
    }

    /// Whether a recording goes on in its size. `natural`: the size the video would have
    /// otherwise, if that is known.
    pub(super) fn keeps(&self, recorded: (u32, u32), natural: Option<(u32, u32)>) -> bool {
        recorded.0.max(recorded.1) <= self.longest && natural.is_none_or(|natural| keeps_size(recorded, natural))
    }
}

/// Windows says of a game that fills the screen that it is a line or two smaller while another
/// window is in front. A video of that size would blur the game from then on.
fn fills(source: (u32, u32), screen: (u32, u32)) -> bool {
    let missing = |source: u32, screen: u32| screen.checked_sub(source).is_some_and(|missing| missing <= 4);
    missing(source.0, screen.0) && missing(source.1, screen.1)
}

/// The longest side a codec can have on today's graphics cards.
pub(super) fn longest_side(codec: VideoCodec) -> u32 {
    if codec == VideoCodec::H264 { 4096 } else { 8192 }
}

/// Made smaller in its shape if a side is longer than `most`.
fn within(most: u32, size: (u32, u32)) -> (u32, u32) {
    let longest = size.0.max(size.1);
    if longest <= most {
        return size;
    }
    let smaller = |n: u32| ((u64::from(n) * u64::from(most) / u64::from(longest)) as u32).max(146);
    even((smaller(size.0), smaller(size.1)))
}

pub(super) fn size_of_area([left, top, right, bottom]: [u32; 4]) -> (u32, u32) {
    (right.saturating_sub(left), bottom.saturating_sub(top))
}

fn is_upright((width, height): (u32, u32)) -> bool {
    height > width
}

/// The chosen resolution, turned if the source is higher than wide: 1080p of a
/// screen on its side is 1080x1920.
fn turned_like(source: (u32, u32), preset: (u32, u32)) -> (u32, u32) {
    if is_upright(source) == is_upright(preset) { preset } else { (preset.1, preset.0) }
}

/// A part of the screen keeps its shape: no larger than the chosen
/// resolution, and large enough for every encoder.
pub(super) fn area_video_size(native: bool, preset: (u32, u32), area: (u32, u32)) -> (u32, u32) {
    const SMALLEST: f64 = 256.0;
    let preset = turned_like(area, preset);
    let (w, h) = (f64::from(area.0.max(1)), f64::from(area.1.max(1)));
    let down = if native { 1.0 } else { (f64::from(preset.0) / w).min(f64::from(preset.1) / h).min(1.0) };
    let up = (SMALLEST / (w * down).min(h * down)).max(1.0);
    // Whatever is very long and thin stays below what encoders take.
    let scale = (down * up).min(4096.0 / w.max(h));
    let size = |n: f64| (((n * scale).round() as u32) & !1).max(146);
    (size(w), size(h))
}

/// Wide sources (3:2, 16:10, 21:9) keep their shape, and so do upright ones.
/// What is between them, such as 4:3, gets that of the preset: many play it
/// stretched over a 16:9 screen. Not in a window, though.
pub(super) fn keeps_shape(source: (u32, u32)) -> bool {
    const NARROWEST: f64 = 1.49;
    let shape = f64::from(source.0) / f64::from(source.1.max(1));
    // 1366x768 and the like count as 16:9.
    is_upright(source) || shape >= NARROWEST && !same_shape(source, (16, 9), 0.01)
}

pub(super) fn same_shape(a: (u32, u32), b: (u32, u32), tolerance: f64) -> bool {
    let shape = |(w, h): (u32, u32)| f64::from(w.max(1)) / f64::from(h.max(1));
    (shape(a) / shape(b) - 1.0).abs() <= tolerance
}

/// How large a source is shown in a video of the size `video` that would
/// rather have the size `wanted`: whole, with black at the sides if the shape
/// is another one.
pub(super) fn shown_in(video: (u32, u32), wanted: (u32, u32)) -> (u32, u32) {
    if wanted.0 == 0 || wanted.1 == 0 || same_shape(video, wanted, 0.02) {
        return video;
    }
    let [vw, vh, w, h] = [video.0, video.1, wanted.0, wanted.1].map(u64::from);
    let (width, height) = if vw * h <= vh * w { (vw, vw * h / w) } else { (vh * w / h, vh) };
    let (width, height) = even((width as u32, height as u32));
    (width.max(2), height.max(2))
}

/// Whether a video of the size `now` will not do for a source that wants
/// `wanted`. Below "Native" a smaller source still does, and so does one that
/// is only a little larger.
pub(super) fn needs_new_video(native: bool, now: (u32, u32), wanted: (u32, u32)) -> bool {
    if native { now != wanted } else { !same_shape(now, wanted, 0.02) || 10 * pixels(wanted) > 11 * pixels(now) }
}

/// Another size begins another file, so a recording keeps the one it has.
/// Unless the video could have more than twice the pixels, as when a small
/// start window becomes the game: that would stay blurred to the end.
pub(super) fn keeps_size(recorded: (u32, u32), wanted: (u32, u32)) -> bool {
    pixels(wanted) <= 2 * pixels(recorded)
}

fn pixels((width, height): (u32, u32)) -> u64 {
    u64::from(width) * u64::from(height)
}

/// The largest size within `preset` that does not enlarge the source. If that is `stretched`
/// over the screen, it gets as wide as it looks there, so that no line is lost.
pub(super) fn fit(preset: (u32, u32), source: (u32, u32), stretched: bool) -> (u32, u32) {
    let preset = turned_like(source, preset);
    let has_its_shape = same_shape(source, preset, 0.01);
    // A few pixels more or less are no reason to scale, which would only blur it.
    let as_it_is = has_its_shape && source.0 <= preset.0 && source.1 <= preset.1;
    if source.1 > 0 && (as_it_is || keeps_shape(source) || !stretched && !has_its_shape) {
        let (w, h) = (f64::from(source.0), f64::from(source.1));
        let most = (f64::from(preset.0) / w).min(f64::from(preset.1) / h);
        // Some encoders take nothing smaller than 146.
        let scale = most.min(1.0).max(146.0 / w.min(h)).min(most);
        let size = |n: f64| (((n * scale).round() as u32) & !1).max(146);
        return (size(w), size(h));
    }
    // From here on in the shape of the preset.
    if source.0 == 0 || source.1 == 0 {
        return preset;
    }
    let [pw, ph, sw, sh] = [preset.0, preset.1, source.0, source.1].map(u64::from);
    let (width, height) = if sw * ph <= sh * pw { (pw * sh / ph.max(1), sh) } else { (sw, ph * sw / pw.max(1)) };
    let (width, height) = even((width.min(pw) as u32, height.min(ph) as u32));
    (width.max(2), height.max(2))
}
