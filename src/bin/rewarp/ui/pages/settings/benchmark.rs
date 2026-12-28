//! The card on the FPS page that says what is measured and with which key.

use egui::Ui;
use rewarp::config::Hotkey;

use super::kit::{self, divider, row};
use super::overlay::helper_row;
use super::recording::{hotkey_row, DEVICE_DD_W};
use crate::state::RewarpUiState;
use crate::ui::tr_ui;

/// `game`: the one a click on "Start" measures.
pub(in super::super) fn card(ui: &mut Ui, state: &mut RewarpUiState, game: &mut Option<String>, now: f64) {
    state.settings.helper.look(ui, now);
    if state.settings.helper.work.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    kit::card(ui, "", |ui| {
        // Without it there is nothing to measure.
        if !state.settings.helper.is_ready() {
            helper_row(ui, state);
            divider(ui);
        }
        let games = state.snapshot.capture.games.clone();
        let asked = state.snapshot.benchmark.clone();
        let about = match (&asked.game, asked.secs) {
            (Some(_), Some(secs)) => format!("{} {}:{:02}", tr_ui("Measuring:"), secs / 60, secs % 60),
            (Some(_), None) => tr_ui("Starts as soon as you are in the game.").to_owned(),
            (None, _) if games.is_empty() => tr_ui("Open a game first.").to_owned(),
            (None, _) => tr_ui("Only counts while you are in the game.").to_owned(),
        };
        row(ui, "Game", &about, |ui| {
            let shown = asked.game.as_ref().or(game.as_ref()).map_or(tr_ui("No game is open"), String::as_str).to_owned();
            if asked.game.is_some() || games.is_empty() {
                kit::caption(ui, &shown);
                return;
            }
            kit::dropdown(ui, "benchmark_game", &shown, DEVICE_DD_W, DEVICE_DD_W, |ui| {
                let picked = games.iter().find(|name| kit::option(ui, name, game.as_ref() == Some(*name)));
                if let Some(name) = picked {
                    *game = Some(name.clone());
                }
                picked.is_some()
            });
        });
        divider(ui);
        hotkey_row(ui, state, Hotkey::Benchmark);
    });
}
