//! The Overlay page, Appearance: where the panel over a game is and what it
//! looks like, with an example that can be moved by hand.

use std::ops::RangeInclusive;

use egui::epaint::Mesh;
use egui::{Align2, Color32, ColorImage, CursorIcon, Id, Pos2, Rect, Rounding, Sense, Shape, Stroke, TextureHandle, TextureOptions, Ui, Vec2};
use rewarp::config::{
    AppLanguage, OverlayLook, OverlayMode, OverlayRow, OverlaySettings, OverlaySpots, OVERLAY_INK_RANGE, OVERLAY_ROUND_RANGE, OVERLAY_SIZE_RANGE,
};
use rewarp::stats::panel::{place_of, room_for, rows_of, Picture, Values};
use rewarp::ui_kit::theme::{color, radius, text};
use rewarp::ui_kit::{Button, Toggle};
use windows::Win32::Foundation::RECT;

use super::commit_soon;
use super::kit::{self, block, card, divider, row};
use super::overlay_move::Mover;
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
    with_example(ui, state, now, None, |ui, state, overlay| {
        card(ui, "", |ui| {
            row(ui, "Position", tr_ui("Each mode has its own position."), |ui| {
                if ui.add(Button::secondary(tr_ui("Move overlay"))).clicked() {
                    Mover::open(ui.ctx(), state, overlay.mode);
                }
            });
        });
        let look = &mut overlay.look;
        card(ui, "Text", |ui| {
            slider(ui, "Size", "", &mut look.size, OVERLAY_SIZE_RANGE, "%");
            divider(ui);
            colour(ui, "Value color", "", &mut look.text);
            divider(ui);
            colour(ui, "Label color", "", &mut look.names);
            divider(ui);
            colour(ui, "Graph color", tr_ui("In the Expanded and Custom modes."), &mut look.graph);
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
                    *overlay = as_at_first(overlay);
                }
            });
        });
    });
}

/// A page about the overlay with the example above it, which stays in sight.
/// `mode`: the one the example shows, if not the one that is used.
pub(super) fn with_example(
    ui: &mut Ui,
    state: &mut RewarpUiState,
    now: f64,
    mode: Option<OverlayMode>,
    add: impl FnOnce(&mut Ui, &mut RewarpUiState, &mut OverlaySettings),
) {
    let mut overlay = state.snapshot.config.overlay.clone();
    let language = state.snapshot.config.app.language;
    let name = if mode.is_some() { "overlay_example_custom" } else { "overlay_example" };
    // Drawn last, over the rest: it stays in sight while the page scrolls.
    let height_id = Id::new((name, "height"));
    let height = ui.data(|d| d.get_temp::<f32>(height_id)).unwrap_or(EXAMPLE_TALL);
    let (place, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    add(ui, state, &mut overlay);
    let top = example_top(place.top(), ui.cursor().top() - height, ui.clip_rect().y_range());
    let place = Rect::from_min_size(Pos2::new(place.left(), top), place.size());
    let mut over = ui.new_child(egui::UiBuilder::new().id_salt(name).max_rect(place));
    // What it covers must not get the clicks.
    over.interact(place, Id::new((name, "cover")), Sense::click_and_drag());
    over.painter().rect_filled(place, Rounding::ZERO, color::BG);
    let used = overlay.mode;
    overlay.mode = mode.unwrap_or(used);
    card(&mut over, "", |ui| block(ui, |ui| example(ui, name, &mut overlay, language)));
    overlay.mode = used;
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
        rows: now.rows.clone(),
        ..Default::default()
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
    rows: Vec<OverlayRow>,
    look: OverlayLook,
    language: AppLanguage,
    scale: f32,
}

/// The panel over something like a game.
fn example(ui: &mut Ui, name: &str, overlay: &mut OverlaySettings, language: AppLanguage) {
    let (stage, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), EXAMPLE_TALL), Sense::hover());
    scene(ui, stage);
    ui.painter().rect_stroke(stage.expand(1.5), Rounding::same(radius::MD), Stroke::new(3.0_f32, color::SURFACE));
    let rows = rows_of(overlay, &Values::example(), language);
    if rows.is_empty() {
        let words = tr_ui("Tick something to see it here.");
        ui.painter().text(stage.center(), Align2::CENTER_CENTER, words, text::body(), Color32::WHITE);
        return;
    }
    let room = room_for(overlay.mode, &rows);
    let size = overlay.look.size as f32 / 100.0;
    // All of it has to be seen, however large it is.
    let fits = (stage.width() / (room.0 * size)).min(stage.height() / (room.1 * size));
    let scale = EXAMPLE_SCALE.min(fits * 0.96) * ui.ctx().pixels_per_point();
    panel(ui, name, stage, overlay, language, scale);
}

/// Something like a game, from dark to light, to see how the panel reads on both.
pub(super) fn scene(ui: &Ui, stage: Rect) {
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
    ui.painter().with_clip_rect(stage.intersect(ui.clip_rect())).add(Shape::mesh(scene));
}

/// The panel in `stage`, where a hand can move it. That is the place of its mode
/// from then on. `scale`: pixels for each point. Returns where it is and whether
/// it is being held.
pub(super) fn panel(ui: &Ui, name: &str, stage: Rect, overlay: &mut OverlaySettings, language: AppLanguage, scale: f32) -> Option<(Rect, bool)> {
    let dots = ui.ctx().pixels_per_point();
    let made = Made { mode: overlay.mode, rows: overlay.rows.clone(), look: overlay.look.clone(), language, scale };
    let key = Id::new(name);
    let kept = ui.data(|d| d.get_temp::<(Made, TextureHandle)>(key)).filter(|(before, _)| *before == made);
    let (_, picture) = kept.or_else(|| {
        let rows = rows_of(overlay, &Values::example(), language);
        if rows.is_empty() {
            return None;
        }
        let size = overlay.look.size as f32 / 100.0;
        let mut picture = Picture::new(room_for(overlay.mode, &rows), scale * size).ok()?;
        picture.draw(&rows, &overlay.look);
        let (width, height) = picture.size();
        let pixels = picture.pixels().chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3])).collect();
        let image = ColorImage { size: [width as usize, height as usize], pixels };
        let new = (made, ui.ctx().load_texture(name, image, TextureOptions::LINEAR));
        ui.data_mut(|d| d.insert_temp(key, new.clone()));
        Some(new)
    })?;

    let [width, height] = picture.size();
    let whole = RECT { left: 0, top: 0, right: (stage.width() * dots).round() as i32, bottom: (stage.height() * dots).round() as i32 };
    let at = place_of(whole, overlay, (width as i32, height as i32), scale);
    let corner = stage.min + Vec2::new(at.x as f32, at.y as f32) / dots;
    let panel = Rect::from_min_size(corner, Vec2::new(width as f32, height as f32) / dots);
    let painter = ui.painter().with_clip_rect(stage.intersect(ui.clip_rect()));
    painter.image(picture.id(), panel, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

    let held_id = key.with("held");
    let resp = ui.interact(panel, key.with("panel"), Sense::drag());
    if let Some(pointer) = resp.interact_pointer_pos() {
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(held_id, pointer - panel.min));
        }
        if resp.dragged() {
            let held = ui.data(|d| d.get_temp::<Vec2>(held_id)).unwrap_or_default();
            let spot = parts_of(pointer - held - stage.min, stage.size() - panel.size());
            overlay.spots.set(overlay.mode, spot);
        }
    }
    let held = resp.dragged();
    resp.on_hover_cursor(if held { CursorIcon::Grabbing } else { CursorIcon::Grab });
    Some((panel, held))
}

/// Which part of the room that is left that is, see [`OverlaySpots::WHOLE`].
fn parts_of(at: Vec2, room: Vec2) -> [u32; 2] {
    let whole = OverlaySpots::WHOLE as f32;
    let part = |at: f32, room: f32| if room > 0.0 { (at / room * whole).clamp(0.0, whole).round() as u32 } else { 0 };
    [part(at.x, room.x), part(at.y, room.y)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_can_put_it_anywhere() {
        let room = Vec2::new(400.0, 200.0);
        assert_eq!(parts_of(Vec2::new(100.0, 200.0), room), [2_500, 10_000]);
        assert_eq!(parts_of(Vec2::new(-50.0, 900.0), room), [0, 10_000], "not out of the game");
        assert_eq!(parts_of(Vec2::new(5.0, 5.0), Vec2::new(0.0, -10.0)), [0, 0], "no room at all");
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
        overlay.spots.set(OverlayMode::Simple, [4, 5]);
        overlay.look = OverlayLook { size: 200, back: [1, 2, 3], ..Default::default() };
        assert_eq!(as_at_first(&overlay), before);
    }

    #[test]
    fn the_words_are_translated() {
        let words = [
            "Appearance", "Move overlay", "Value color", "Label color", "Graph color", "Text opacity",
            "Background", "Background color", "Background opacity", "Rounded corners", "Default appearance",
        ];
        for word in words {
            assert_ne!(rewarp::i18n::tr_dyn(AppLanguage::Greek, word), word);
        }
    }
}
