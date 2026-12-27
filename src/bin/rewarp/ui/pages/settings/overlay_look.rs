//! The Overlay page, Appearance: where the panel over a game is and what it
//! looks like, with an example that can be moved by hand.

use std::ops::RangeInclusive;

use egui::epaint::Mesh;
use egui::{Color32, ColorImage, CursorIcon, Id, Pos2, Rect, Rounding, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui, Vec2};
use rewarp::config::{
    AppLanguage, OverlayLook, OverlayMode, OverlayPlace, OverlaySettings, OVERLAY_INK_RANGE, OVERLAY_MARGIN_RANGE, OVERLAY_ROUND_RANGE,
    OVERLAY_SIZE_RANGE,
};
use rewarp::stats::panel::{lines_of, place_of, room_for, Picture, Values};
use rewarp::ui_kit::theme::{color, radius};
use rewarp::ui_kit::{Button, Toggle};
use windows::Win32::Foundation::RECT;

use super::commit_soon;
use super::kit::{self, block, card, divider, row};
use super::recording::DD_W;
use crate::state::RewarpUiState;
use crate::ui::photo::colors;
use crate::ui::tr_ui;

const SLIDER_W: f32 = 220.0;
const EXAMPLE_TALL: f32 = 240.0;
/// With less room than this the example scrolls away with the rest.
const ROOM_TO_STAY: f32 = 560.0;
/// How large the example is beside the real thing.
const EXAMPLE_SCALE: f32 = 0.7;

pub(super) fn page(ui: &mut Ui, state: &mut RewarpUiState, now: f64) {
    let mut overlay = state.snapshot.config.overlay.clone();
    let language = state.snapshot.config.app.language;
    // Drawn last, over the rest: it stays in sight while the page scrolls.
    let height_id = Id::new("overlay_example_height");
    let height = ui.data(|d| d.get_temp::<f32>(height_id)).unwrap_or(EXAMPLE_TALL);
    let (place, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    card(ui, "", |ui| position(ui, &mut overlay));
    let look = &mut overlay.look;
    card(ui, "Text", |ui| {
        slider(ui, "Size", "", &mut look.size, OVERLAY_SIZE_RANGE, "%");
        divider(ui);
        colour(ui, "Value color", "", &mut look.text);
        divider(ui);
        colour(ui, "Label color", "", &mut look.names);
        divider(ui);
        colour(ui, "Graph color", tr_ui("Only in the Expanded mode."), &mut look.graph);
        divider(ui);
        slider(ui, "Text opacity", "", &mut look.ink_opacity, OVERLAY_INK_RANGE, "%");
        divider(ui);
        row(ui, "Shadow", tr_ui("Easier to read without a background."), |ui| {
            ui.add(Toggle::new(&mut look.shadow, color::ACCENT_DEFAULT));
        });
    });
    card(ui, "Background", |ui| {
        colour(ui, "Background color", "", &mut look.back);
        divider(ui);
        slider(ui, "Background opacity", "", &mut look.back_opacity, 0..=100, "%");
        divider(ui);
        slider(ui, "Rounded corners", "", &mut look.round, OVERLAY_ROUND_RANGE, " px");
    });
    card(ui, "", |ui| {
        row(ui, "Default appearance", tr_ui("Position, size and colors as they were at first."), |ui| {
            if ui.add(Button::secondary(tr_ui("Reset"))).clicked() {
                overlay = as_at_first(&overlay);
            }
        });
    });
    let top = example_top(place.top(), ui.cursor().top() - height, ui.clip_rect().y_range());
    let place = Rect::from_min_size(Pos2::new(place.left(), top), place.size());
    let mut over = ui.new_child(egui::UiBuilder::new().id_salt("overlay_example").max_rect(place));
    over.painter().rect_filled(place, Rounding::ZERO, color::BG);
    card(&mut over, "", |ui| block(ui, |ui| example(ui, &mut overlay, language)));
    let needed = over.min_rect().height();
    if (needed - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(height_id, needed));
        ui.ctx().request_discard("height of the example");
    }
    if overlay != state.snapshot.config.overlay {
        state.snapshot.config.overlay = overlay;
        commit_soon(ui, state, now);
    }
}

/// Its own place, or the top of what is seen of the page, but not below the last
/// place it can have.
fn example_top(own: f32, last: f32, seen: egui::Rangef) -> f32 {
    if seen.span() < ROOM_TO_STAY {
        return own;
    }
    own.max(seen.min.min(last))
}

/// Only what this page is about.
fn as_at_first(now: &OverlaySettings) -> OverlaySettings {
    OverlaySettings {
        on: now.on,
        mode: now.mode,
        borderless: now.borderless,
        excluded: now.excluded.clone(),
        ..Default::default()
    }
}

fn position(ui: &mut Ui, overlay: &mut OverlaySettings) {
    let custom = overlay.place == OverlayPlace::Custom;
    let about = if custom { "Drag it in the picture above, or use the sliders." } else { "The corner of the game it is in." };
    row(ui, "Position", tr_ui(about), |ui| {
        let options = OverlayPlace::ALL.map(|place| (place, place.label()));
        if let Some(place) = kit::choice(ui, "overlay_place", overlay.place, &options, DD_W) {
            overlay.place = place;
        }
    });
    divider(ui);
    if custom {
        thousandths(ui, "Horizontal", &mut overlay.across);
        divider(ui);
        thousandths(ui, "Vertical", &mut overlay.down);
    } else {
        slider(ui, "Distance from the edges", "", &mut overlay.margin, OVERLAY_MARGIN_RANGE, " px");
    }
}

fn slider(ui: &mut Ui, label: &str, about: &str, value: &mut u32, range: RangeInclusive<u32>, unit: &str) {
    row(ui, label, about, |ui| {
        let mut now = *value as f32;
        kit::value_label(ui, &format!("{value}{unit}"), 60.0);
        if kit::slider(ui, label, &mut now, *range.start() as f32..=*range.end() as f32, SLIDER_W) {
            *value = now.round() as u32;
        }
    });
}

/// Finer than percent, or it would jump on a large screen.
fn thousandths(ui: &mut Ui, label: &str, value: &mut u32) {
    row(ui, label, "", |ui| {
        let mut now = *value as f32;
        kit::value_label(ui, &format!("{:.1}%", now / 10.0), 60.0);
        if kit::slider(ui, label, &mut now, 0.0..=1000.0, SLIDER_W) {
            *value = now.round() as u32;
        }
    });
}

fn colour(ui: &mut Ui, label: &str, about: &str, value: &mut [u8; 3]) {
    row(ui, label, about, |ui| {
        let id = Id::new(("overlay_colour", label));
        let [r, g, b] = *value;
        let (button, open) = kit::dropdown_button(ui, id, &format!("#{r:02X}{g:02X}{b:02X}"), 120.0);
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
        ui.painter().circle(dot.center(), 10.0, Color32::from_rgb(r, g, b), Stroke::new(1.0_f32, color::CARD_EDGE_HOVER));
        if open {
            kit::dropdown_menu(ui, id, button.rect, 240.0, |ui| {
                if let Some(new) = colors::menu(ui, id, *value) {
                    *value = new;
                }
                false
            });
        }
    });
}

/// What the picture of the example was made for.
#[derive(Clone, PartialEq)]
struct Made {
    mode: OverlayMode,
    look: OverlayLook,
    language: AppLanguage,
    scale: f32,
}

/// The panel over something like a game. Moving it makes the place a custom one.
fn example(ui: &mut Ui, overlay: &mut OverlaySettings, language: AppLanguage) {
    let (stage, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), EXAMPLE_TALL), Sense::hover());
    let painter = ui.painter().with_clip_rect(stage.intersect(ui.clip_rect()));
    // From dark to light, to see how it reads on both.
    let mut scene = Mesh::default();
    for (at, c) in [
        (stage.left_top(), Color32::from_rgb(28, 40, 62)),
        (stage.right_top(), Color32::from_rgb(126, 160, 190)),
        (stage.right_bottom(), Color32::from_rgb(214, 206, 176)),
        (stage.left_bottom(), Color32::from_rgb(38, 58, 48)),
    ] {
        scene.colored_vertex(at, c);
    }
    scene.add_triangle(0, 1, 2);
    scene.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(scene));
    ui.painter().rect_stroke(stage.expand(1.5), Rounding::same(radius::MD), Stroke::new(3.0_f32, color::SURFACE));

    let dots = ui.ctx().pixels_per_point();
    let lines = lines_of(overlay.mode, &Values::example(), language);
    let room = room_for(overlay.mode, &lines);
    let size = overlay.look.size as f32 / 100.0;
    // All of it has to be seen, however large it is.
    let fits = (stage.width() / (room.0 * size)).min(stage.height() / (room.1 * size));
    let scale = EXAMPLE_SCALE.min(fits * 0.96) * dots;
    let made = Made { mode: overlay.mode, look: overlay.look.clone(), language, scale };
    let key = Id::new("overlay_example");
    let kept = ui.data(|d| d.get_temp::<(Made, TextureHandle)>(key)).filter(|(before, _)| *before == made);
    let Some((_, picture)) = kept.or_else(|| {
        let mut picture = Picture::new(room, scale * size).ok()?;
        picture.draw(&lines, &overlay.look);
        let (width, height) = picture.size();
        let pixels = picture.pixels().chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3])).collect();
        let image = ColorImage { size: [width as usize, height as usize], pixels };
        let new = (made, ui.ctx().load_texture("overlay_example", image, TextureOptions::LINEAR));
        ui.data_mut(|d| d.insert_temp(key, new.clone()));
        Some(new)
    }) else {
        return;
    };

    let [width, height] = picture.size();
    let whole = RECT { left: 0, top: 0, right: (stage.width() * dots) as i32, bottom: (stage.height() * dots) as i32 };
    let at = place_of(whole, overlay, (width as i32, height as i32), scale);
    let corner = stage.min + Vec2::new(at.x as f32, at.y as f32) / dots;
    let panel = Rect::from_min_size(corner, Vec2::new(width as f32, height as f32) / dots);
    painter.image(picture.id(), panel, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

    let held_id = key.with("held");
    let resp = ui.interact(panel, key.with("panel"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
    let Some(pointer) = resp.interact_pointer_pos() else { return };
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(held_id, pointer - panel.min));
    }
    if resp.dragged() {
        let held = ui.data(|d| d.get_temp::<Vec2>(held_id)).unwrap_or_default();
        overlay.place = OverlayPlace::Custom;
        (overlay.across, overlay.down) = parts_of(pointer - held - stage.min, stage.size() - panel.size());
    }
}

/// Where that is in the room that is left, in thousandths.
fn parts_of(at: Vec2, room: Vec2) -> (u32, u32) {
    let part = |at: f32, room: f32| if room > 0.0 { (at / room * 1000.0).clamp(0.0, 1000.0).round() as u32 } else { 0 };
    (part(at.x, room.x), part(at.y, room.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_can_put_it_anywhere() {
        let room = Vec2::new(400.0, 200.0);
        assert_eq!(parts_of(Vec2::new(100.0, 200.0), room), (250, 1000));
        assert_eq!(parts_of(Vec2::new(-50.0, 900.0), room), (0, 1000), "not out of the game");
        assert_eq!(parts_of(Vec2::new(5.0, 5.0), Vec2::new(0.0, -10.0)), (0, 0), "no room at all");
    }

    #[test]
    fn the_example_stays_in_sight() {
        let seen = egui::Rangef::new(100.0, 900.0);
        assert_eq!(example_top(180.0, 1500.0, seen), 180.0, "not scrolled");
        assert_eq!(example_top(-300.0, 1500.0, seen), 100.0);
        assert_eq!(example_top(-900.0, 40.0, seen), 40.0, "the page ends");
        assert_eq!(example_top(-300.0, 1500.0, egui::Rangef::new(100.0, 500.0)), -300.0, "too small a window");
    }

    #[test]
    fn a_reset_keeps_what_is_not_on_this_page() {
        let mut overlay = OverlaySettings { on: true, mode: OverlayMode::Expanded, borderless: false, excluded: vec!["a.exe".into()], ..Default::default() };
        let before = overlay.clone();
        (overlay.place, overlay.margin, overlay.across, overlay.down) = (OverlayPlace::Custom, 3, 4, 5);
        overlay.look = OverlayLook { size: 200, back: [1, 2, 3], ..Default::default() };
        assert_eq!(as_at_first(&overlay), before);
    }

    #[test]
    fn the_words_are_translated() {
        let words = [
            "Appearance", "Horizontal", "Vertical", "Distance from the edges", "Value color", "Label color", "Graph color", "Text opacity",
            "Background", "Background color", "Background opacity", "Rounded corners", "Default appearance",
            "Drag it in the picture above, or use the sliders.",
        ];
        for word in words {
            assert_ne!(rewarp::i18n::tr_dyn(AppLanguage::Greek, word), word);
        }
    }
}
