//! Tells once that a setting of the NVIDIA driver was changed, and takes it back.

use crate::state::RewarpUiState;
use crate::ui::tr_ui;
use eframe::egui;
use rewarp::ui_kit::{ConfirmDialog, DialogOutcome};

const ABOUT: &str = "OpenGL games like Minecraft and osu! were black in full screen. NoxClip set \"Vulkan/OpenGL present method\" to \"Prefer layered on DXGI Swapchain\" for all games. Downsides: OpenGL and Vulkan games can have slightly more input lag or a little less FPS, and a few programs may flicker. Restart open games once. You can change it later in Settings > Capture.";

pub fn render(ctx: &egui::Context, state: &mut RewarpUiState) {
    if !state.opengl.tell {
        return;
    }
    // "OK" is the way out, so Esc leaves it as it is.
    let answer = ConfirmDialog::new("opengl_changed", tr_ui("An NVIDIA setting was changed"), tr_ui(ABOUT))
        .confirm(tr_ui("Change back"))
        .cancel(tr_ui("OK"))
        .show(ctx);
    state.opengl.tell = answer == DialogOutcome::Open;
    if answer == DialogOutcome::Confirmed {
        state.set_opengl(false);
    }
}
