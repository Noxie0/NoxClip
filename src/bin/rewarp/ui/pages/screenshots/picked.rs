//! Choosing several screenshots, with Ctrl, Shift or the box on each, and the
//! bar with what can be done to all of them.

use std::path::{Path, PathBuf};

use egui::{Key, Ui};
use rewarp::ui_kit::icons;

use super::work::Job;
use super::{Screenshots, Shot};
use crate::state::RewarpUiState;
use crate::ui::pages::selection::bar::{self, Chosen, Pressed, Tool};

#[derive(Default)]
pub(super) struct Picked {
    paths: Vec<PathBuf>,
    /// Where a range with Shift starts.
    anchor: Option<PathBuf>,
}

impl Picked {
    pub(super) fn has(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| p == path)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub(super) fn len(&self) -> usize {
        self.paths.len()
    }

    pub(super) fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn flip(&mut self, path: &Path) {
        let before = self.paths.len();
        self.paths.retain(|p| p != path);
        if self.paths.len() == before {
            self.paths.push(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
    }

    /// Everything from the last one clicked to this one.
    pub(super) fn up_to(&mut self, list: &[Shot], path: &Path) {
        let place = |path: &Path| list.iter().position(|s| s.path == path);
        let Some(to) = place(path) else { return };
        let from = self.anchor.as_deref().and_then(place).unwrap_or(to);
        for shot in &list[from.min(to)..=from.max(to)] {
            if !self.has(&shot.path) {
                self.paths.push(shot.path.clone());
            }
        }
        self.anchor.get_or_insert_with(|| path.to_owned());
    }

    pub(super) fn all(&mut self, list: &[Shot]) {
        self.paths = list.iter().map(|s| s.path.clone()).collect();
    }

    /// Lets go of those that are not in the list any more.
    pub(super) fn only_from(&mut self, list: &[Shot]) {
        if self.paths.is_empty() {
            return;
        }
        let there: std::collections::HashSet<&Path> = list.iter().map(|s| s.path.as_path()).collect();
        self.paths.retain(|p| there.contains(p.as_path()));
    }

    pub(super) fn moved(&mut self, from: &Path, to: &Path) {
        for path in self.paths.iter_mut().chain(&mut self.anchor).filter(|p| *p == from) {
            to.clone_into(path);
        }
    }
}

impl Screenshots {
    /// Stars all that are picked, or takes the stars away if all have one.
    pub(super) fn star_picked(&mut self) {
        let all = self.picked_are_favorites();
        for path in self.picked.paths().to_vec() {
            if self.list.iter().flatten().any(|s| s.path == path && s.favorite == all) {
                self.star(&path);
            }
        }
    }

    pub(super) fn picked_are_favorites(&self) -> bool {
        let is_favorite = |path: &PathBuf| self.list.iter().flatten().any(|s| s.path == *path && s.favorite);
        self.picked.paths().iter().all(is_favorite)
    }

    pub(super) fn delete_picked(&mut self) {
        self.to_delete = self.picked.paths.clone();
    }

    /// One as a picture, more of them as files.
    pub(super) fn copy_picked(&mut self) {
        self.ask(Job::Copy(self.picked.paths.clone()));
    }

    /// Everything the page shows.
    pub(super) fn pick_all(&mut self) {
        let shown = self.shown();
        self.picked.all(&shown);
    }

    pub(in crate::ui::pages) fn some_picked(&self) -> bool {
        !self.picked.is_empty()
    }

    pub(in crate::ui::pages) fn pick_none(&mut self) {
        self.picked.clear();
    }
}

/// Esc, Ctrl+A, Ctrl+C, Delete and F, as in the library.
pub(super) fn keys(ui: &Ui, page: &mut Screenshots) {
    let hit = |key| ui.input(|i| i.key_pressed(key) && !i.modifiers.any());
    if ui.input(|i| i.modifiers.command && i.key_pressed(Key::A)) {
        page.pick_all();
    } else if page.picked.is_empty() {
    } else if hit(Key::Escape) {
        page.picked.clear();
    } else if hit(Key::Delete) {
        page.delete_picked();
    } else if hit(Key::F) {
        page.star_picked();
    } else if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
        page.copy_picked();
    }
}

/// The bar, while some are picked.
pub(super) fn bar(ctx: &egui::Context, state: &mut RewarpUiState) {
    let page = &mut state.pages.screenshots;
    let shown = !page.picked.is_empty() && page.large.is_none() && state.photo.is_none();
    let chosen = shown.then(|| {
        let star = if page.picked_are_favorites() { "Unfavorite" } else { "Favorite" };
        let tool = |icon, label, tip| Tool { icon, label, tip, danger: false };
        Chosen {
            count: page.picked.len(),
            all: page.picked.len() >= page.shown().len(),
            words: ["screenshot selected", "screenshots selected"],
            tools: vec![
                tool(icons::FAVORITE, star, "Shortcut: F"),
                tool(icons::COPY, "Copy", "Ready to paste. Shortcut: Ctrl+C"),
                Tool { icon: icons::TRASH, label: "Delete", tip: "Moves to the Trash. Shortcut: Delete", danger: true },
            ],
        }
    });
    match bar::show(ctx, "screenshots", chosen).1 {
        Some(Pressed::All) => page.pick_all(),
        Some(Pressed::Clear) => page.picked.clear(),
        Some(Pressed::Tool(0, _)) => page.star_picked(),
        Some(Pressed::Tool(1, _)) => page.copy_picked(),
        Some(Pressed::Tool(..)) => page.delete_picked(),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::state::NavTab;
    use crate::ui::tests::{click, context, frame, key, texts, with_ctrl};

    /// Beside favorite clips the keys and the bar are for one kind at a time.
    #[test]
    fn one_kind_is_chosen_at_a_time() {
        let clips = std::env::temp_dir().join(format!("rewarp-picked-{}", std::process::id()));
        let folder = clips.join("Screenshots");
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            image::RgbaImage::new(16, 9).save(folder.join(name)).unwrap();
        }
        let (ctx, mut state) = (context(), RewarpUiState::for_tests());
        state.snapshot.config.library.folder = clips.to_string_lossy().into_owned();
        state.snapshot.library.clips = (1..=4).map(crate::ui::viewer::tests::clip).collect();
        state.snapshot.library.clips.iter_mut().for_each(|c| c.favorite = c.id != 4);
        state.navigate(NavTab::Screenshots);
        for _ in 0..500 {
            frame(&ctx, &mut state, vec![]);
            if state.pages.screenshots.list.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        frame(&ctx, &mut state, with_ctrl(Key::A));
        assert_eq!(state.pages.screenshots.picked.len(), 3);
        frame(&ctx, &mut state, key(Key::Escape));
        let first = state.pages.screenshots.shown()[0].path.clone();
        state.pages.screenshots.picked.flip(&first);
        click(&ctx, &mut state, "Select all");
        assert_eq!(state.pages.screenshots.picked.len(), 3);

        // As if all of them had a star; the folder is not read again meanwhile.
        let star = |state: &mut RewarpUiState| {
            let page = &mut state.pages.screenshots;
            page.list.iter_mut().flatten().for_each(|s| s.favorite = true);
            page.list_rev += 1;
        };
        state.navigate(NavTab::Favorites);
        for _ in 0..20 {
            frame(&ctx, &mut state, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        star(&mut state);
        frame(&ctx, &mut state, with_ctrl(Key::A));
        assert_eq!((state.marked.ids.len(), state.pages.screenshots.picked.len()), (3, 0), "the clips come first");
        assert!(!texts(&frame(&ctx, &mut state, vec![])).iter().any(|t| t.contains("screenshots selected")));
        state.marked.clear();
        state.pages.screenshots.picked.flip(&first);
        frame(&ctx, &mut state, with_ctrl(Key::A));
        assert_eq!((state.marked.ids.len(), state.pages.screenshots.picked.len()), (0, 3));
        state.pages.screenshots.picked.clear();

        // Without clips they are the only ones.
        state.snapshot.library.clips.clear();
        state.clips_rev += 1;
        frame(&ctx, &mut state, with_ctrl(Key::A));
        assert_eq!(state.pages.screenshots.picked.len(), 3);
        let _ = std::fs::remove_dir_all(clips);
    }
}
