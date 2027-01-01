//! Tells once that a setting of the NVIDIA driver was changed, and takes it back.

use crate::state::RewarpUiState;
use crate::ui::tr_ui;
use eframe::egui::{self, Color32, Frame, Id, Key, Margin, Modifiers, RichText, Rounding, Ui, Vec2};
use rewarp::ui_kit::icons;
use rewarp::ui_kit::theme::{color, radius, semibold, space, text};
use rewarp::ui_kit::{modal, Button};

const WIDTH: f32 = 420.0;
/// In front of everything about this setting.
pub const EXPERIMENTAL: &str = "EXPERIMENTAL";
const DOWNSIDES: [&str; 3] = [
    "Slightly more input lag in OpenGL and Vulkan games",
    "A little less FPS in some of them",
    "A few programs may flicker",
];

pub fn render(ctx: &egui::Context, state: &mut RewarpUiState) {
    if !state.opengl.tell {
        return;
    }
    let ((ok, back), dismissed) = modal(ctx, Id::new("opengl_changed"), WIDTH, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(space::SM, 0.0);
        ui.label(RichText::new(tr_ui(EXPERIMENTAL)).font(text::heading()).color(color::WARNING));
        ui.add_space(space::XS);
        ui.label(RichText::new(tr_ui("An NVIDIA setting was changed")).font(text::title()).color(color::TEXT));
        ui.add_space(space::SM);
        words(ui, "Full screen OpenGL games like Minecraft and osu! were black in your clips. NoxClip fixed that for all games.");
        ui.add_space(space::MD);
        block(ui, color::INSET, |ui| {
            ui.label(RichText::new("Vulkan/OpenGL present method").font(text::caption()).color(color::TEXT_MUTED));
            ui.add_space(space::XS);
            ui.label(RichText::new("Prefer layered on DXGI Swapchain").font(strong()).color(color::TEXT));
        });
        ui.add_space(space::SM);
        block(ui, color::INSET, |ui| {
            ui.horizontal(|ui| {
                ui.label(icons::text(icons::WARNING, 15.0, color::WARNING));
                ui.label(RichText::new(tr_ui("Downsides")).font(strong()).color(color::WARNING));
            });
            for one in DOWNSIDES {
                ui.add_space(space::XS);
                ui.label(RichText::new(format!("\u{2022}  {}", tr_ui(one))).font(text::body()).color(color::TEXT));
            }
        });
        ui.add_space(space::MD);
        ui.label(RichText::new(tr_ui("Restart open games once.")).font(strong()).color(color::TEXT));
        ui.add_space(space::XS);
        words(ui, "You can change it later in Settings > Capture.");
        ui.add_space(space::XL);
        let ok = ui.add(Button::primary(tr_ui("OK")).full_width()).clicked();
        ui.add_space(space::SM);
        (ok, ui.add(Button::secondary(tr_ui("Change back")).full_width()).clicked())
    });
    // Enter and Esc both leave it as it is.
    let ok = ok || dismissed || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    state.opengl.tell = !ok && !back;
    if back {
        state.set_opengl(false);
    }
}

fn strong() -> egui::FontId {
    egui::FontId::new(13.0, semibold())
}

fn words(ui: &mut Ui, what: &str) {
    ui.label(RichText::new(tr_ui(what)).font(text::body()).color(color::TEXT_MUTED));
}

fn block(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui)) {
    Frame::none().fill(fill).rounding(Rounding::same(radius::MD)).inner_margin(Margin::same(space::MD)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{context, frame, key, texts};

    #[test]
    fn it_names_the_downsides_and_enter_keeps_the_setting() {
        let (ctx, mut state) = (context(), RewarpUiState::for_tests());
        (state.opengl.tell, state.opengl.on) = (true, Some(true));
        frame(&ctx, &mut state, vec![]);
        let shown = texts(&frame(&ctx, &mut state, vec![]));
        for one in DOWNSIDES.into_iter().chain([EXPERIMENTAL]) {
            assert!(shown.iter().any(|t| t.contains(one)), "{one}: {shown:?}");
        }
        frame(&ctx, &mut state, key(Key::Enter));
        assert!(!state.opengl.tell && state.opengl.on == Some(true));
    }
}
