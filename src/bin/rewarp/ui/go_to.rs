//! Shows what another program of ours wished for, see `rewarp::go_to`.

use eframe::egui;
use rewarp::go_to::{take_wish, wish, GoTo};

use super::pages::LibraryView;
use super::viewer;
use crate::state::{Leaving, NavTab, RewarpUiState};

/// A clip that was saved just now may come to the library a little later, also
/// because the window only starts.
const COMES_WITHIN_SECS: f64 = 15.0;

/// Opens the app, or brings it to the front, with the screenshots.
pub fn screenshots() {
    wish(&GoTo::Screenshots);
    let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
    if let Err(e) = started {
        rewarp::log::warn("window", &format!("the app did not open: {e}"));
    }
}

/// Goes where it was wished for just now.
pub fn look(state: &mut RewarpUiState, now: f64) {
    match take_wish() {
        Some(GoTo::Screenshots) => state.navigate(NavTab::Screenshots),
        Some(GoTo::Clip(file)) => wants_clip(state, file, now),
        None => {}
    }
}

fn wants_clip(state: &mut RewarpUiState, file: String, now: f64) {
    state.navigate(NavTab::AllClips);
    state.pages.view = LibraryView::All;
    state.pages.wanted_clip = Some((file, now + COMES_WITHIN_SECS));
}

/// Once a frame: opens the clip as soon as it is there.
pub fn open_wanted_clip(ctx: &egui::Context, state: &mut RewarpUiState, now: f64) {
    let Some((file, until)) = &state.pages.wanted_clip else { return };
    // What is being edited stays; the clips are behind it.
    let busy = state.editor.is_some() || state.photo.is_some();
    let clip = state.snapshot.library.clips.iter().find(|clip| clip.file.eq_ignore_ascii_case(file)).cloned();
    if clip.is_none() && !busy && now < *until {
        return;
    }
    state.pages.wanted_clip = None;
    let Some(clip) = clip.filter(|clip| !busy && state.viewer.clip != Some(clip.id)) else { return };
    if viewer::has_unsaved_edits(state) {
        state.viewer.ask_discard = Some(Leaving::ForClip(clip.id));
    } else {
        state.viewer.list = None;
        state.open_clip_modal_with_ctx(ctx, &clip, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::context;
    use crate::ui::viewer::tests::clip;

    #[test]
    fn a_clicked_clip_opens_from_any_page_once_it_is_there() {
        let (ctx, mut state) = (context(), RewarpUiState::for_tests());
        let saved = clip(7);
        state.navigate(NavTab::Fps);
        wants_clip(&mut state, saved.file.to_uppercase(), 0.0);
        assert!(state.browsing.page == NavTab::AllClips && state.pages.view == LibraryView::All);
        state.snapshot.library.clips.clear();
        open_wanted_clip(&ctx, &mut state, 1.0);
        assert!(state.viewer.clip.is_none() && state.pages.wanted_clip.is_some(), "not in the library yet");

        state.snapshot.library.clips.push(saved.clone());
        open_wanted_clip(&ctx, &mut state, 2.0);
        assert!(state.viewer.clip == Some(7) && state.pages.wanted_clip.is_none());

        // Edits of another clip are not lost without a question.
        state.snapshot.library.clips.push(clip(8));
        state.viewer.muted_tracks.push(0);
        wants_clip(&mut state, clip(8).file, 3.0);
        open_wanted_clip(&ctx, &mut state, 3.0);
        assert!(state.viewer.clip == Some(7) && state.viewer.ask_discard == Some(Leaving::ForClip(8)));
    }

    #[test]
    fn one_that_never_comes_is_forgotten() {
        let (ctx, mut state) = (context(), RewarpUiState::for_tests());
        wants_clip(&mut state, "gone.mp4".into(), 0.0);
        open_wanted_clip(&ctx, &mut state, COMES_WITHIN_SECS);
        assert!(state.pages.wanted_clip.is_none() && state.viewer.clip.is_none());
    }
}
