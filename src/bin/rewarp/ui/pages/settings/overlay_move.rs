//! Moving the overlay by hand: the whole screen, with the panel as large as over
//! a game, and a bar to choose the mode whose place it is.

use egui::{Align, Area, CentralPanel, Context, Frame, Id, Key, Layout, Order, Pos2, Rect, RichText, Rounding, UiBuilder, Vec2};
use rewarp::config::OverlayMode;
use rewarp::ui_kit::theme::{color, radius, space, text};
use rewarp::ui_kit::Button;

use super::{commit_soon, kit, overlay_look};
use crate::state::RewarpUiState;
use crate::ui::tr_ui;

const BAR: Vec2 = Vec2::new(760.0, 88.0);
const MODES_W: f32 = 580.0;
/// Between the bar and what is around it.
const GAP: f32 = 24.0;

/// The overlay is being moved.
pub(crate) struct Mover {
    /// Which one. The mode shown over games stays as it is.
    mode: OverlayMode,
    was_fullscreen: bool,
}

impl Mover {
    pub(super) fn open(ctx: &Context, state: &mut RewarpUiState, mode: OverlayMode) {
        kit::close_dropdowns(ctx);
        state.settings.mover = Some(Self { mode, was_fullscreen: state.frame.fullscreen });
        state.frame.fullscreen = true;
        ctx.request_repaint();
    }
}

/// True if it is open, and covers everything.
pub(in crate::ui) fn render(ctx: &Context, state: &mut RewarpUiState, now: f64) -> bool {
    let Some(mut mover) = state.settings.mover.take() else { return false };
    let stage = visible(ctx);
    let shown = CentralPanel::default()
        .frame(Frame::none())
        .show(ctx, |ui| {
            overlay_look::scene(ui, ctx.screen_rect());
            let language = state.snapshot.config.app.language;
            let scale = ctx.native_pixels_per_point().unwrap_or_else(|| ctx.pixels_per_point());
            let mut overlay = state.snapshot.config.overlay.clone();
            let own = std::mem::replace(&mut overlay.mode, mover.mode);
            let shown = overlay_look::panel(ui, "overlay_move", stage, &mut overlay, language, scale);
            overlay.mode = own;
            if overlay != state.snapshot.config.overlay {
                state.snapshot.config.overlay = overlay;
                commit_soon(ui, state, now);
            }
            shown
        })
        .inner;

    // Out of the way while the panel is held, so it can go to the top as well.
    let held = shown.is_some_and(|(_, held)| held);
    let mut done = !state.frame.close_notice && ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter));
    if !held {
        done |= bar(ctx, bar_place(stage, shown.map(|(panel, _)| panel)), &mut mover.mode);
    }
    if done {
        state.frame.fullscreen = mover.was_fullscreen;
        ctx.request_repaint();
    } else {
        state.settings.mover = Some(mover);
    }
    true
}

/// The screen. The window is a pixel larger on one side.
fn visible(ctx: &Context) -> Rect {
    let (screen, dots) = (ctx.screen_rect(), ctx.pixels_per_point());
    let (left, top, right, bottom) = rewarp::win_ffi::fullscreen_pad_px();
    let pad = |x: i32, y: i32| Vec2::new(x as f32, y as f32) / dots;
    Rect::from_min_max(screen.min + pad(left, top), screen.max - pad(right, bottom))
}

/// At the top in the middle, or below the panel when that is there.
fn bar_place(stage: Rect, panel: Option<Rect>) -> Rect {
    let size = Vec2::new(BAR.x.min(stage.width()), BAR.y);
    let at = |top: f32| Rect::from_min_size(Pos2::new(stage.center().x - size.x / 2.0, top), size);
    let own = at(stage.top() + GAP);
    match panel.filter(|panel| panel.intersects(own)) {
        Some(panel) => at((panel.bottom() + GAP).min(stage.bottom() - size.y - GAP)),
        None => own,
    }
}

/// True if the user is done.
fn bar(ctx: &Context, place: Rect, mode: &mut OverlayMode) -> bool {
    let area = Area::new(Id::new("overlay_move_bar")).order(Order::Foreground).fixed_pos(place.min).constrain(false);
    area.show(ctx, |ui| {
        ui.allocate_rect(place, egui::Sense::click_and_drag());
        ui.painter().rect_filled(place, Rounding::same(radius::LG), color::SURFACE);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(place.shrink(space::MD)).layout(Layout::top_down(Align::Center)));
        let done = inside
            .horizontal(|ui| {
                ui.allocate_ui(Vec2::new(MODES_W, kit::CONTROL_H), |ui| {
                    if let Some(new) = kit::segmented(ui, "overlay_move_mode", &OverlayMode::ALL.map(|m| (m, m.label())), *mode) {
                        *mode = new;
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(Button::accent(tr_ui("Done"))).clicked()).inner
            })
            .inner;
        inside.add_space(space::SM);
        inside.label(RichText::new(tr_ui("Drag the overlay to where you want it.")).font(text::caption()).color(color::TEXT_MUTED));
        done
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SettingsCategory;
    use crate::ui::tests::{click, context, frame, texts};
    use egui::{Event, Modifiers, PointerButton};

    #[test]
    fn the_bar_does_not_cover_the_panel() {
        let stage = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let own = bar_place(stage, None);
        assert_eq!((own.center().x, own.top()), (960.0, GAP));
        let corner = Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 400.0));
        assert_eq!(bar_place(stage, Some(corner)), own);
        let middle = Rect::from_min_size(Pos2::new(900.0, 0.0), Vec2::new(200.0, 400.0));
        assert!(!bar_place(stage, Some(middle)).intersects(middle));
        let tall = Rect::from_min_size(Pos2::new(900.0, 0.0), Vec2::new(200.0, 1080.0));
        assert!(stage.contains_rect(bar_place(stage, Some(tall))));
    }

    #[test]
    fn a_hand_moves_only_the_chosen_mode() {
        let (ctx, mut state) = (context(), RewarpUiState::for_tests());
        state.snapshot.config.overlay.mode = OverlayMode::Advanced;
        state.open_settings(SettingsCategory::Overlay, 1);
        click(&ctx, &mut state, "Move overlay");
        assert!(state.settings.mover.is_some() && state.frame.fullscreen);
        click(&ctx, &mut state, "Simple");

        // From the corner it starts in to the middle.
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let (from, to) = (Pos2::new(30.0, 25.0), Pos2::new(640.0, 400.0));
        frame(&ctx, &mut state, vec![Event::PointerMoved(from)]);
        frame(&ctx, &mut state, vec![button(from, true)]);
        frame(&ctx, &mut state, vec![Event::PointerMoved(to)]);
        let held = texts(&frame(&ctx, &mut state, vec![]));
        assert!(!held.iter().any(|t| t == "Done"), "the bar is out of the way");
        frame(&ctx, &mut state, vec![button(to, false)]);

        let overlay = &state.snapshot.config.overlay;
        let [across, down] = overlay.spots.simple.expect("moved");
        assert!((4_000..6_000).contains(&across) && (4_000..6_000).contains(&down), "{across} {down}");
        assert_eq!((overlay.spots.advanced, overlay.spots.expanded), (None, None));
        assert_eq!(overlay.mode, OverlayMode::Advanced, "what games show stays");

        click(&ctx, &mut state, "Done");
        assert!(state.settings.mover.is_none() && !state.frame.fullscreen);
    }
}
