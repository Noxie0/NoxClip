//! Frames per second of a recording: presets, own rates, and typing one in.

use serde::{Deserialize, Serialize};

use super::clip_length::plain_number;
use super::labels::LabelCache;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRate {
    Fps30,
    Fps60,
    Fps120,
    /// As saved. Limited when used, not when read, so a hand-edited file keeps
    /// what was written in it.
    Custom(u32),
}

const PLACES: usize = FrameRate::CUSTOM_MAX as usize + 1;

impl FrameRate {
    pub const CUSTOM_MIN: u32 = 15;
    pub const CUSTOM_MAX: u32 = 240;

    /// The presets, slowest first.
    pub const ALL: [Self; 3] = [Self::Fps30, Self::Fps60, Self::Fps120];

    pub fn as_u32(self) -> u32 {
        match self {
            Self::Fps30 => 30,
            Self::Fps60 => 60,
            Self::Fps120 => 120,
            Self::Custom(fps) => limit(fps),
        }
    }

    pub fn is_custom(self) -> bool {
        matches!(self, Self::Custom(_))
    }

    /// More than the usual 60.
    pub fn is_high(self) -> bool {
        self.as_u32() > 60
    }

    /// Reads a typed rate such as `144`, `144 fps` or `59.94`. `None` when it
    /// makes no sense; otherwise limited to what is allowed.
    pub fn parse_custom(input: &str) -> Option<u32> {
        let text = input.trim().to_lowercase().replace(',', ".");
        let number = ["fps", "hz"].iter().find_map(|unit| text.strip_suffix(unit)).unwrap_or(&text);
        let fps = plain_number(number.trim()).filter(|fps| *fps > 0.0)?;
        Some(limit(fps.round().min(f64::from(Self::CUSTOM_MAX)) as u32))
    }

    /// The next multiple of ten above or below, for the plus and minus buttons.
    pub fn custom_step(fps: u32, up: bool) -> u32 {
        let fps = limit(fps);
        limit(if up { (fps / 10 + 1) * 10 } else { (fps - 1) / 10 * 10 })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fps30 => "30 fps",
            Self::Fps60 => "60 fps",
            Self::Fps120 => "120 fps",
            Self::Custom(fps) => {
                static KEPT: LabelCache<PLACES> = LabelCache::new();
                KEPT.get(limit(fps), |fps| format!("{fps} fps"))
            }
        }
    }

    /// For places where the frame rate follows a resolution.
    pub fn compact_label(self) -> &'static str {
        match self {
            Self::Fps30 => "30fps",
            Self::Fps60 => "60fps",
            Self::Fps120 => "120fps",
            Self::Custom(fps) => {
                static KEPT: LabelCache<PLACES> = LabelCache::new();
                KEPT.get(limit(fps), |fps| format!("{fps}fps"))
            }
        }
    }

    /// Something that is `slow` at 30 fps, 1 at 60 and `fast` at 120, for this
    /// rate: every doubling multiplies it once more.
    pub(super) fn grown(self, slow: f32, fast: f32) -> f32 {
        let doublings = (self.as_u32() as f32 / 60.0).log2();
        if doublings < 0.0 { slow.powf(-doublings) } else { fast.powf(doublings) }
    }
}

fn limit(fps: u32) -> u32 {
    fps.clamp(FrameRate::CUSTOM_MIN, FrameRate::CUSTOM_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_rates_are_understood() {
        let cases = [("144", 144), (" 180 fps ", 180), ("165Hz", 165), ("59.94", 60), ("59,94", 60), ("5", 15), ("0.2", 15), ("999", 240)];
        for (input, fps) in cases {
            assert_eq!(FrameRate::parse_custom(input), Some(fps), "{input:?}");
        }
        for input in ["", " ", "fps", "0", "-60", "abc", "1e2", "60 fps fps", "60/2", "inf", "nan", "1.2.3"] {
            assert_eq!(FrameRate::parse_custom(input), None, "{input:?}");
        }
    }

    #[test]
    fn steps_go_to_the_next_ten() {
        for (from, down, up) in [(15, 15, 20), (20, 15, 30), (60, 50, 70), (144, 140, 150), (240, 230, 240), (9999, 230, 240)] {
            assert_eq!((FrameRate::custom_step(from, false), FrameRate::custom_step(from, true)), (down, up), "{from}");
        }
    }

    #[test]
    fn own_rates_read_like_the_presets() {
        for preset in FrameRate::ALL {
            let own = FrameRate::Custom(preset.as_u32());
            assert_eq!((own.label(), own.compact_label()), (preset.label(), preset.compact_label()));
            assert!(own != preset && own.is_custom() && !preset.is_custom());
            assert_eq!(own.is_high(), preset == FrameRate::Fps120);
        }
        assert_eq!((FrameRate::Custom(1).as_u32(), FrameRate::Custom(u32::MAX).label()), (15, "240 fps"));
    }

    #[test]
    fn growth_goes_through_the_presets_without_a_jump() {
        let at = |fps| FrameRate::Custom(fps).grown(0.65, 1.55);
        assert_eq!((at(30), at(60), at(120)), (0.65, 1.0, 1.55));
        assert!((15..240).all(|fps| at(fps) < at(fps + 1)));
        assert!((at(240) - 1.55 * 1.55).abs() < 1e-4);
    }

    #[test]
    fn it_is_saved_like_an_own_clip_length() {
        assert_eq!(serde_json::to_string(&FrameRate::Fps60).unwrap(), "\"Fps60\"");
        let own = serde_json::to_string(&FrameRate::Custom(180)).unwrap();
        assert_eq!(own, "{\"Custom\":180}");
        assert_eq!(serde_json::from_str::<FrameRate>(&own).unwrap(), FrameRate::Custom(180));
    }
}
