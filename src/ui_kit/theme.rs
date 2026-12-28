//! Design tokens. The only place colours, radii, spacing and type sizes are defined.
//!
//! Style rules (from the design review):
//! - Surfaces are separated by tone, not borders. Borders only on floating
//!   layers (dialogs, menus, popovers).
//! - Navigation and buttons are greyscale. The main button is white.
//! - The accent colour is reserved for "live" state: toggles, tick-boxes,
//!   the playhead, recording indicators.

use egui::{Color32, FontFamily, FontId};

/// Tells the buttons in `ui` that they lie on `color::POPOVER`.
pub fn on_popover(ui: &mut egui::Ui) {
    ui.visuals_mut().widgets.inactive.weak_bg_fill = color::GREY_BUTTON;
}

/// What grey buttons are filled with here: at rest and under the pointer.
pub fn grey_button(ui: &egui::Ui) -> (Color32, Color32) {
    if ui.visuals().widgets.inactive.weak_bg_fill == color::GREY_BUTTON {
        (color::GREY_BUTTON, color::GREY_BUTTON_HOVER)
    } else {
        (color::RAISED, color::HOVER)
    }
}

/// Catppuccin Mocha, the palette everything below is made of:
/// <https://catppuccin.com/palette>
mod mocha {
    use egui::Color32;

    pub const MAUVE: Color32 = Color32::from_rgb(203, 166, 247);
    pub const RED: Color32 = Color32::from_rgb(243, 139, 168);
    pub const PEACH: Color32 = Color32::from_rgb(250, 179, 135);
    pub const YELLOW: Color32 = Color32::from_rgb(249, 226, 175);
    pub const GREEN: Color32 = Color32::from_rgb(166, 227, 161);
    pub const TEXT: Color32 = Color32::from_rgb(205, 214, 244);
    pub const SUBTEXT0: Color32 = Color32::from_rgb(166, 173, 200);
    pub const OVERLAY1: Color32 = Color32::from_rgb(127, 132, 156);
    pub const SURFACE2: Color32 = Color32::from_rgb(88, 91, 112);
    pub const SURFACE1: Color32 = Color32::from_rgb(69, 71, 90);
    pub const SURFACE0: Color32 = Color32::from_rgb(49, 50, 68);
    pub const BASE: Color32 = Color32::from_rgb(30, 30, 46);
    pub const MANTLE: Color32 = Color32::from_rgb(24, 24, 37);
    pub const CRUST: Color32 = Color32::from_rgb(17, 17, 27);
}

/// The same colour for what is drawn without egui.
pub const fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// Surface and text colours, darkest to lightest.
pub mod color {
    use super::mocha;
    use egui::Color32;

    /// Content frame (the rounded panel inset in the window).
    pub const BG: Color32 = mocha::MANTLE;
    /// Window background: behind the rail, library panel and frame.
    pub const SIDE: Color32 = mocha::CRUST;
    /// The line around the picture in the editor: shows where it ends on black.
    pub const PICTURE_EDGE: Color32 = mocha::SURFACE1;
    /// Cards, inputs, grouped setting blocks.
    pub const SURFACE: Color32 = mocha::BASE;
    /// Secondary buttons, selected rows, dropdowns.
    pub const RAISED: Color32 = mocha::SURFACE0;
    /// Hover state for anything on `RAISED` or `SURFACE`.
    pub const HOVER: Color32 = Color32::from_rgb(59, 61, 79);
    /// Back of a button without one of its own (icon buttons, Cancel) under the
    /// pointer. Let through, so it is lighter than whatever it lies on.
    pub const HOVER_VEIL: Color32 = Color32::from_rgba_premultiplied(24, 25, 28, 29);
    /// Dialogs, menus, popovers.
    pub const POPOVER: Color32 = mocha::BASE;
    /// Right-click menus and dropdown lists: darker than pop-outs, with a
    /// visible edge and dividers, and brighter text.
    pub const MENU: Color32 = mocha::MANTLE;
    pub const MENU_EDGE: Color32 = mocha::SURFACE1;
    pub const MENU_DIVIDER: Color32 = mocha::SURFACE0;
    pub const MENU_HOVER: Color32 = mocha::SURFACE0;
    pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(232, 236, 252);
    /// Inset box inside a pop-out (status area, hotkey field).
    pub const INSET: Color32 = mocha::CRUST;
    /// Border for floating layers only.
    pub const LINE: Color32 = mocha::SURFACE0;
    /// Edge of the content frame and of cards: dark, never white.
    pub const FRAME_LINE: Color32 = mocha::SURFACE0;
    /// Hairline divider inside a surface (e.g. between setting rows).
    pub const LINE_SOFT: Color32 = Color32::from_rgb(42, 43, 60);
    /// Thin edge around a hovered clip card.
    pub const CARD_EDGE_HOVER: Color32 = mocha::SURFACE2;
    /// Grey buttons on dialogs and pop-outs, where `RAISED` would not be seen,
    /// and their hover.
    pub const GREY_BUTTON: Color32 = mocha::SURFACE1;
    pub const GREY_BUTTON_HOVER: Color32 = mocha::SURFACE2;
    /// Key caps in the top bar and settings.
    pub const KEYCAP: Color32 = mocha::SURFACE0;
    /// Full-screen dimming behind a dialog.
    pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);

    pub const TEXT: Color32 = mocha::TEXT;
    pub const TEXT_MUTED: Color32 = mocha::SUBTEXT0;
    pub const TEXT_DIM: Color32 = mocha::OVERLAY1;
    /// Text drawn on a white (primary) button.
    pub const ON_PRIMARY: Color32 = mocha::CRUST;
    /// Primary (white) button and its hover.
    pub const PRIMARY: Color32 = mocha::TEXT;
    pub const PRIMARY_HOVER: Color32 = TEXT_BRIGHT;

    pub const DANGER: Color32 = mocha::RED;
    pub const DANGER_BG: Color32 = Color32::from_rgba_premultiplied(39, 22, 27, 41);
    pub const DANGER_BG_HOVER: Color32 = Color32::from_rgba_premultiplied(58, 33, 40, 61);
    /// Fill of the "Stop recording" button and its hover, with `ON_PRIMARY` on it.
    pub const RECORD: Color32 = mocha::RED;
    pub const RECORD_HOVER: Color32 = Color32::from_rgb(247, 165, 188);
    pub const WARNING: Color32 = mocha::PEACH;
    pub const SUCCESS: Color32 = mocha::GREEN;
    pub const FAVORITE: Color32 = mocha::YELLOW;

    /// Accent, used sparingly: switches that are on, ticks, small dots, the
    /// playhead and the button that saves your work. Selections and sliders
    /// are white or grey.
    pub const ACCENT_DEFAULT: Color32 = mocha::MAUVE;
    /// The accent main button (saving your work) under the pointer.
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(218, 190, 250);
    /// Soft accent tint behind a tick in a notification (premultiplied, ~14%).
    pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(29, 23, 35, 36);
}

/// Colours of the editor's tracks, so every kind is known at a glance: a deep
/// fill and a light ink of the same hue.
pub mod track {
    use egui::Color32;

    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct Tint {
        pub fill: Color32,
        pub ink: Color32,
    }

    const fn tint(fill: (u8, u8, u8), ink: (u8, u8, u8)) -> Tint {
        Tint { fill: Color32::from_rgb(fill.0, fill.1, fill.2), ink: Color32::from_rgb(ink.0, ink.1, ink.2) }
    }

    pub const VIDEO: Tint = tint((43, 45, 72), (180, 190, 254));
    pub const GAME: Tint = tint((28, 62, 62), (148, 226, 213));
    pub const MIC: Tint = tint((62, 47, 88), (203, 166, 247));
    pub const CHAT: Tint = tint((36, 53, 88), (137, 180, 250));
    pub const MUSIC: Tint = tint((80, 48, 74), (245, 194, 231));
    pub const TEXT: Tint = tint((84, 68, 38), (249, 226, 175));

    /// By the name of a clip's sound track.
    pub fn of_sound(name: &str) -> Tint {
        let n = name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        if has(&["mic"]) {
            MIC
        } else if has(&["voice", "chat", "comm", "discord"]) {
            CHAT
        } else if has(&["music", "spotify"]) {
            MUSIC
        } else {
            GAME
        }
    }
}

/// Curves and bars. Checked against `color::SURFACE`: they can be told apart by
/// colour-blind people too.
pub mod chart {
    use egui::Color32;

    pub const FIRST: Color32 = Color32::from_rgb(114, 135, 253);
    pub const SECOND: Color32 = Color32::from_rgb(208, 128, 26);
}

/// Spacing scale in points. Use these instead of literal numbers.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 24.0;
}

/// Corner radii.
pub mod radius {
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 12.0;
}

/// Fixed component sizes.
pub mod size {
    pub const BUTTON_H: f32 = 34.0;
    pub const BUTTON_H_SMALL: f32 = 28.0;
    pub const ICON: f32 = 18.0;
    pub const DIALOG_W: f32 = 360.0;
    pub const TOGGLE_W: f32 = 34.0;
    pub const TOGGLE_H: f32 = 20.0;
}

/// Font family names registered by [`super::fonts::install`].
pub const SEMIBOLD: &str = "rewarp-semibold";

pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Type scale.
pub mod text {
    use super::{semibold, FontFamily, FontId};

    pub fn caption() -> FontId {
        FontId::new(12.0, FontFamily::Proportional)
    }
    pub fn body() -> FontId {
        FontId::new(13.0, FontFamily::Proportional)
    }
    pub fn label() -> FontId {
        FontId::new(13.0, semibold())
    }
    pub fn title() -> FontId {
        FontId::new(15.0, semibold())
    }
    pub fn heading() -> FontId {
        FontId::new(20.0, semibold())
    }
    /// A number that is the point of its card.
    pub fn figure() -> FontId {
        FontId::new(30.0, semibold())
    }
    /// Top navigation bar labels (a touch larger, like Medal's).
    pub fn nav() -> FontId {
        FontId::new(14.5, semibold())
    }
    /// Right-click and dropdown menu rows (larger than body, like Medal).
    pub fn menu() -> FontId {
        FontId::new(14.5, FontFamily::Proportional)
    }
    /// Uppercase section label in side panels (FOLDERS, GAMES).
    pub fn section() -> FontId {
        FontId::new(11.0, semibold())
    }
}

/// Picks dark or light text so it stays readable on `bg`.
pub fn contrasting_text(bg: Color32) -> Color32 {
    let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if lum > 175.0 {
        color::ON_PRIMARY
    } else {
        Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_picks_dark_ink_on_light_backgrounds() {
        assert_eq!(contrasting_text(color::PRIMARY), color::ON_PRIMARY);
        assert_eq!(contrasting_text(color::BG), Color32::WHITE);
        assert_eq!(contrasting_text(color::ACCENT_DEFAULT), color::ON_PRIMARY);
    }
}
