//! The Overlay page, Custom: what the panel shows in that mode, in which order,
//! and how large and in which colour each of it is.

use egui::{Align, Align2, Color32, CursorIcon, Id, Layout, Pos2, Rect, Rounding, Sense, Stroke, Ui, UiBuilder, Vec2};
use rewarp::config::{OverlayItem, OverlayMode, OverlayRow, OverlaySettings, OVERLAY_SIZE_RANGE};
use rewarp::ui_kit::theme::{color, radius, space};
use rewarp::ui_kit::tick::paint_tick;
use rewarp::ui_kit::{icons, Button};

use super::kit::{self, card, divider, row};
use super::overlay_look::with_example;
use super::overlay_move::Mover;
use crate::state::RewarpUiState;
use crate::ui::photo::colors;
use crate::ui::tr_ui;

const ROW_H: f32 = 44.0;
const GRIP_W: f32 = 28.0;
/// For the controls on the right of a row.
const CONTROLS_W: f32 = 300.0;
const SLIDER_W: f32 = 110.0;

pub(super) fn page(ui: &mut Ui, state: &mut RewarpUiState, now: f64) {
    with_example(ui, state, now, Some(OverlayMode::Custom), |ui, state, overlay| {
        card(ui, "", |ui| {
            row(ui, "Custom mode", tr_ui("Shows only what you tick below."), |ui| {
                let used = overlay.mode == OverlayMode::Custom;
                let label = tr_ui(if used { "In use" } else { "Use this mode" });
                if ui.add(Button::secondary(label).enabled(!used)).clicked() {
                    overlay.mode = OverlayMode::Custom;
                }
            });
            divider(ui);
            row(ui, "Position", tr_ui("Each mode has its own position."), |ui| {
                if ui.add(Button::secondary(tr_ui("Move overlay"))).clicked() {
                    Mover::open(ui.ctx(), state, OverlayMode::Custom);
                }
            });
        });
        card(ui, "What it shows", |ui| list(ui, overlay));
        card(ui, "", |ui| {
            row(ui, "Default selection", tr_ui("Items, order, sizes and colors as they were at first."), |ui| {
                if ui.add(Button::secondary(tr_ui("Reset"))).clicked() {
                    overlay.rows = OverlaySettings::default().rows;
                }
            });
        });
    });
}

/// Drag a row by its grip to put it elsewhere.
fn list(ui: &mut Ui, overlay: &mut OverlaySettings) {
    let common = (overlay.look.text, overlay.look.graph);
    let rows = &mut overlay.rows;
    let size = Vec2::new(ui.available_width(), ROW_H * rows.len() as f32);
    let (all, _) = ui.allocate_exact_size(size, Sense::hover());
    let last = rows.len().saturating_sub(1);
    let mut moved = None;
    for (n, row) in rows.iter_mut().enumerate() {
        let place = Rect::from_min_size(all.min + Vec2::new(0.0, n as f32 * ROW_H), Vec2::new(all.width(), ROW_H));
        let id = Id::new(("overlay_item", row.item as u8));
        let grip = Rect::from_min_size(place.min, Vec2::new(GRIP_W, ROW_H));
        let held = ui.interact(grip, id.with("grip"), Sense::drag());
        if let Some(pointer) = held.interact_pointer_pos().filter(|_| held.dragged()) {
            let to = place_at(pointer.y - all.top(), last);
            moved = (to != n).then_some((n, to)).or(moved);
        }
        if held.dragged() {
            ui.painter().rect_filled(place, Rounding::same(radius::MD), color::HOVER);
        }
        let lit = held.hovered() || held.dragged();
        icons::paint(ui.painter(), grip.center(), icons::GRIP, 16.0, if lit { color::TEXT } else { color::TEXT_DIM });
        held.on_hover_cursor(if lit && ui.input(|i| i.pointer.primary_down()) { CursorIcon::Grabbing } else { CursorIcon::Grab });

        let words = Rect::from_min_max(Pos2::new(grip.right(), place.top()), Pos2::new((place.right() - CONTROLS_W).max(grip.right()), place.bottom()));
        let ticked = ui.interact(words, id.with("tick"), Sense::click());
        if ticked.clicked() {
            row.on = !row.on;
        }
        paint_tick(ui.painter(), Pos2::new(words.left() + 12.0, words.center().y), row.on);
        let ink = if row.on || ticked.hovered() { color::TEXT } else { color::TEXT_MUTED };
        ui.painter().text(Pos2::new(words.left() + 30.0, words.center().y), Align2::LEFT_CENTER, tr_ui(row.item.label()), kit::label_font(), ink);
        ticked.on_hover_cursor(CursorIcon::PointingHand);
        if row.on {
            let right = Rect::from_min_max(Pos2::new(words.right(), place.top()), place.max);
            let mut ui = ui.new_child(UiBuilder::new().id_salt(id).max_rect(right).layout(Layout::right_to_left(Align::Center)));
            ui.spacing_mut().item_spacing.x = space::SM;
            controls(&mut ui, id, row, if row.item == OverlayItem::Graph { common.1 } else { common.0 });
        }
    }
    if let Some((from, to)) = moved {
        let row = rows.remove(from);
        rows.insert(to, row);
    }
}

/// The row at this distance from the top of the list.
fn place_at(y: f32, last: usize) -> usize {
    ((y / ROW_H).max(0.0) as usize).min(last)
}

/// `common`: the colour it has as long as it has none of its own.
fn controls(ui: &mut Ui, id: Id, row: &mut OverlayRow, common: [u8; 3]) {
    colour(ui, id.with("colour"), &mut row.color, common);
    kit::value_label(ui, &format!("{}%", row.size), 44.0);
    let mut size = row.size as f32;
    let range = *OVERLAY_SIZE_RANGE.start() as f32..=*OVERLAY_SIZE_RANGE.end() as f32;
    if kit::slider(ui, &format!("overlay_item_{}", row.item as u8), &mut size, range, SLIDER_W) {
        row.size = size.round() as u32;
    }
    // The graph has no name.
    if row.item != OverlayItem::Graph {
        let name = kit::small_tile(ui, Vec2::new(68.0, 28.0), tr_ui("Label"), row.name);
        if name.on_hover_text(tr_ui("Shows the name beside the value.")).clicked() {
            row.name = !row.name;
        }
    }
}

fn colour(ui: &mut Ui, id: Id, own: &mut Option<[u8; 3]>, common: [u8; 3]) {
    let now = own.unwrap_or(common);
    let (rect, button) = ui.allocate_exact_size(Vec2::splat(kit::CONTROL_H), Sense::click());
    let button = button.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr_ui("Color"));
    let mut open = kit::is_dropdown_open(ui, id);
    if button.clicked() {
        open = !open;
        kit::set_dropdown_open(ui, id, open);
    }
    if open || button.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(radius::MD), color::HOVER);
    }
    let [r, g, b] = now;
    ui.painter().circle(rect.center(), 9.0, Color32::from_rgb(r, g, b), Stroke::new(1.0_f32, color::CARD_EDGE_HOVER));
    if open {
        kit::dropdown_menu(ui, id, rect, 240.0, |ui| {
            if kit::option(ui, "Same as the others", own.is_none()) {
                *own = None;
                return true;
            }
            if let Some(new) = colors::menu(ui, id, now) {
                *own = Some(new);
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SettingsCategory;
    use crate::ui::tests::{click, context, frame, texts, with_ui};
    use egui::{Event, Modifiers, PointerButton};

    #[test]
    fn a_row_goes_where_the_pointer_is() {
        assert_eq!(place_at(-50.0, 5), 0);
        assert_eq!(place_at(ROW_H * 2.5, 5), 2);
        assert_eq!(place_at(9_999.0, 5), 5);
    }

    #[test]
    fn ticks_and_the_mode_are_kept() {
        let (ctx, mut state) = (context(), RewarpUiState::for_tests());
        state.open_settings(SettingsCategory::Overlay, 2);
        let on = |state: &RewarpUiState, item| state.snapshot.config.overlay.rows.iter().any(|row| row.item == item && row.on);
        assert!(on(&state, OverlayItem::Fps));
        click(&ctx, &mut state, "FPS");
        assert!(!on(&state, OverlayItem::Fps));
        click(&ctx, &mut state, "Use this mode");
        assert_eq!(state.snapshot.config.overlay.mode, OverlayMode::Custom);
        assert!(texts(&frame(&ctx, &mut state, vec![])).iter().any(|t| t == "In use"));
    }

    #[test]
    fn rows_are_dragged_by_their_grip() {
        let ctx = context();
        let mut overlay = OverlaySettings::default();
        let before: Vec<_> = overlay.rows.iter().map(|row| row.item).collect();
        let mut run = |events: Vec<Event>| {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 1200.0));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| list(ui, &mut overlay));
            });
        };
        let at = |n: f32| Pos2::new(GRIP_W / 2.0, ROW_H * (n + 0.5));
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        run(vec![]);
        run(vec![Event::PointerMoved(at(0.0))]);
        run(vec![button(at(0.0), true)]);
        for n in [1.0, 2.0, 3.0] {
            run(vec![Event::PointerMoved(at(n))]);
        }
        run(vec![button(at(3.0), false)]);
        let after: Vec<_> = overlay.rows.iter().map(|row| row.item).collect();
        assert_eq!(after[..4], [before[1], before[2], before[3], before[0]]);
        assert_eq!(after[4..], before[4..]);
    }

    #[test]
    fn nothing_ticked_is_no_trouble() {
        let mut overlay = OverlaySettings::default();
        overlay.rows.iter_mut().for_each(|row| row.on = false);
        with_ui(|ui| list(ui, &mut overlay));
    }

    #[test]
    fn the_words_are_translated() {
        let words = [
            "Custom mode", "What it shows", "Default selection", "Same as the others", "In use", "Use this mode", "GPU temp", "GPU clock", "GPU power",
            "GPU fan", "CPU temp", "CPU clock", "CPU power", "Frame time graph", "Shows what you choose under Custom.",
        ];
        for word in words {
            assert_ne!(rewarp::i18n::tr_dyn(rewarp::config::AppLanguage::Greek, word), word);
        }
    }
}
