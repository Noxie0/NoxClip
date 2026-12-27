//! The Overlay page: what the panel over a game shows, and the helper that
//! measures what needs admin rights.

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use egui::Ui;
use rewarp::config::{Hotkey, OverlayMode, OverlayPlace};
use rewarp::stats::helper::{self, Stand};
use rewarp::ui_kit::theme::color;
use rewarp::ui_kit::{Button, Toggle};

use super::commit;
use super::game_lists::{self, GameList};
use super::kit::{self, card, divider, row};
use super::recording::{hotkey_row, DD_W};
use crate::state::RewarpUiState;
use crate::ui::tr_ui;

/// The helper, put into this program by tools/build.ps1.
const HELPER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/noxclip-sensors.exe"));

/// The helper as this page sees it.
#[derive(Default)]
pub(crate) struct Helper {
    /// Asked on a thread, since the Task Scheduler takes a moment.
    asked: Option<Receiver<Stand>>,
    stand: Option<Stand>,
    asked_at: f64,
    /// It is being installed or removed.
    work: Option<Receiver<Result<(), String>>>,
    failed: bool,
}

impl Helper {
    fn look(&mut self, ui: &Ui, now: f64) {
        if let Some(done) = self.work.as_ref().and_then(|work| work.try_recv().ok()) {
            self.work = None;
            if let Err(why) = &done {
                rewarp::log::warn("overlay", why);
            }
            self.failed = done.is_err();
            self.asked_at = 0.0;
        }
        if let Some(stand) = self.asked.as_ref().and_then(|asked| asked.try_recv().ok()) {
            (self.asked, self.stand) = (None, Some(stand));
        }
        let due = self.stand.is_none() || now - self.asked_at > 5.0;
        if self.asked.is_none() && self.work.is_none() && due {
            self.asked_at = now;
            let (tx, rx) = channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(helper::stand());
                ctx.request_repaint();
            });
            self.asked = Some(rx);
        }
    }

    fn start(&mut self, ui: &Ui, work: fn() -> Result<(), String>) {
        if self.work.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
        (self.work, self.failed) = (Some(rx), false);
    }
}

fn install() -> Result<(), String> {
    helper::set_up(HELPER)
}

pub(super) fn page(ui: &mut Ui, state: &mut RewarpUiState, now: f64) {
    state.settings.helper.look(ui, now);
    if state.settings.helper.work.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
    card(ui, "", |ui| {
        row(ui, "Show the overlay", tr_ui("Over your game, but not in your clips."), |ui| {
            if ui.add(Toggle::new(&mut state.snapshot.config.overlay.on, color::ACCENT_DEFAULT)).changed() {
                let missing = matches!(state.settings.helper.stand, Some(Stand::Missing | Stand::Old));
                if state.snapshot.config.overlay.on && missing {
                    state.settings.helper.start(ui, install);
                }
                commit(state, now);
            }
        });
        divider(ui);
        hotkey_row(ui, state, Hotkey::Overlay);
        divider(ui);
        hotkey_row(ui, state, Hotkey::OverlayMode);
        divider(ui);
        let mode = state.snapshot.config.overlay.mode;
        let about = match mode {
            OverlayMode::Simple => "Only the frame rate.",
            OverlayMode::Advanced => "Frame rate, usage, temperatures and memory.",
            OverlayMode::Expanded => "Also 1% lows, frame times, clocks, power and network.",
        };
        row(ui, "Mode", tr_ui(about), |ui| {
            if let Some(mode) = kit::segmented(ui, "overlay_mode", &OverlayMode::ALL.map(|m| (m, m.label())), mode) {
                state.snapshot.config.overlay.mode = mode;
                commit(state, now);
            }
        });
        divider(ui);
        row(ui, "Position", tr_ui("The corner of the game it is in."), |ui| {
            let options = OverlayPlace::ALL.map(|place| (place, place.label()));
            if let Some(place) = kit::choice(ui, "overlay_place", state.snapshot.config.overlay.place, &options, DD_W) {
                state.snapshot.config.overlay.place = place;
                commit(state, now);
            }
        });
        divider(ui);
        row(ui, "Make full screen games borderless", tr_ui("Full screen hides the overlay. Presses Alt+Enter in the game once."), |ui| {
            if ui.add(Toggle::new(&mut state.snapshot.config.overlay.borderless, color::ACCENT_DEFAULT)).changed() {
                commit(state, now);
            }
        });
    });
    card(ui, "", |ui| game_lists::list(ui, state, now, GameList::NoOverlay, "Excluded games", "The overlay is never shown over these."));
    card(ui, "Frame rate and CPU temperature", |ui| helper_row(ui, state));
}

fn helper_row(ui: &mut Ui, state: &mut RewarpUiState) {
    let helper = &mut state.settings.helper;
    let busy = helper.work.is_some() || helper.stand.is_none();
    let about = match helper.stand {
        _ if helper.failed => "That did not work. Try again and choose Yes when Windows asks.",
        Some(Stand::Ready) => "Installed. Only runs while you see the overlay.",
        Some(Stand::Old) => "Needs an update. Windows asks once for permission.",
        _ => "These need a small helper. Windows asks once for permission.",
    };
    row(ui, "Helper", tr_ui(about), |ui| {
        let (label, work): (_, fn() -> _) = match helper.stand {
            Some(Stand::Ready) => (tr_ui("Remove"), helper::remove),
            Some(Stand::Old) => (tr_ui("Update"), install),
            _ => (tr_ui("Install"), install),
        };
        if ui.add(Button::secondary(label).enabled(!busy)).clicked() {
            helper.start(ui, work);
        }
    });
}
