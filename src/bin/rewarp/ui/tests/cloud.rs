//! What is shown of the cloud storage, and when.

use super::rest::with_clips;
use super::*;
use crate::state::{NavTab, SettingsCategory};
use rewarp::config::UploadTo;

/// What the menu of a clip says.
fn menu(state: &mut RewarpUiState, clip: i64) -> Vec<String> {
    let ctx = context();
    state.navigate(NavTab::AllClips);
    frame(&ctx, state, vec![]);
    pages::open_clip_menu(&ctx, state, clip, Pos2::new(500.0, 300.0));
    frame(&ctx, state, vec![]);
    texts(&frame(&ctx, state, vec![]))
}

fn has(shown: &[String], words: &str) -> bool {
    shown.iter().any(|text| text == words)
}

#[test]
fn nothing_about_it_until_a_storage_is_connected() {
    let mut state = with_clips();
    let shown = menu(&mut state, 1);
    assert!(has(&shown, "Copy to clipboard"));
    assert!(has(&shown, "Upload"), "to pic.noxie.xyz");
    for words in ["Copy link", "Remove from cloud"] {
        assert!(!has(&shown, words), "{words}");
    }

    let mut state = state.with_uploads();
    let there = menu(&mut state, 1);
    assert!(has(&there, "Copy link") && has(&there, "Remove from cloud") && !has(&there, "Upload"));
    let going = menu(&mut state, 2);
    assert!(has(&going, "Stop upload") && has(&going, "40%") && !has(&going, "Copy link"));
    assert!(has(&menu(&mut state, 3), "Stop upload"), "it waits");
    assert!(has(&menu(&mut state, 4), "Upload"));
}

#[test]
fn a_clip_goes_there_from_the_menu() {
    let (ctx, mut state) = (context(), with_clips().with_uploads());
    state.navigate(NavTab::AllClips);
    frame(&ctx, &mut state, vec![]);
    pages::open_clip_menu(&ctx, &mut state, 4, Pos2::new(500.0, 300.0));
    click(&ctx, &mut state, "Upload");
    assert_eq!(state.uploads.on_their_way(), (3, Some(40)));
    let shown = texts(&frame(&ctx, &mut state, vec![]));
    assert!(has(&shown, "Uploading to your cloud storage…"), "{shown:?}");

    pages::open_clip_menu(&ctx, &mut state, 1, Pos2::new(500.0, 300.0));
    click(&ctx, &mut state, "Remove from cloud");
    let shown = texts(&frame(&ctx, &mut state, vec![]));
    assert!(has(&shown, "Remove this clip from your cloud storage?"));
    click(&ctx, &mut state, "Cancel");
    assert!(!state.pages.cloud.is_open());
}

#[test]
fn the_page_of_a_connected_storage() {
    let (ctx, mut state) = (context(), with_clips().with_uploads());
    state.open_settings(SettingsCategory::Cloud, 0);
    frame(&ctx, &mut state, vec![]);
    let shown = texts(&frame(&ctx, &mut state, vec![]));
    assert!(has(&shown, "s3.example.com") && has(&shown, "Links work for 7 days until this is set up."), "{shown:?}");
    assert!(shown.iter().any(|text| text.starts_with("Bucket: clips") && text.contains("1 clip")), "{shown:?}");
    assert!(shown.iter().any(|text| text.starts_with("2 clips left") && text.ends_with("40%")), "{shown:?}");

    click(&ctx, &mut state, "Set up");
    let shown = texts(&frame(&ctx, &mut state, vec![]));
    assert!(has(&shown, "Everyone who has a link can open the clip.") && has(&shown, "https://s3.example.com/clips"), "{shown:?}");
    click(&ctx, &mut state, "Cancel");

    click(&ctx, &mut state, "Disconnect");
    click(&ctx, &mut state, "Disconnect");
    assert!(!state.snapshot.config.cloud.is_connected() && state.uploads.on_their_way().0 == 0);
    let shown = texts(&frame(&ctx, &mut state, vec![]));
    assert!(has(&shown, "Create a bucket"), "{shown:?}");
}

#[test]
fn a_clip_never_goes_to_another_provider_than_chosen() {
    let (ctx, mut state) = (context(), with_clips());
    state.snapshot.config.sharing.upload_to = UploadTo::Own;
    state.upload(&[4], 0.0);
    assert!(state.waiting.upload.is_none() && state.pages.cloud.is_open(), "it asks for a storage first");

    let mut state = with_clips().with_uploads();
    state.upload(&[4], 0.0);
    assert!(state.waiting.upload.is_none() && state.uploads.on_their_way().0 == 3);

    let mut state = with_clips();
    state.open_settings(SettingsCategory::Cloud, 0);
    frame(&ctx, &mut state, vec![]);
    let shown = texts(&frame(&ctx, &mut state, vec![]));
    assert!(has(&shown, "pic.noxie.xyz") && !has(&shown, "Cloudflare R2"), "{shown:?}");
    click(&ctx, &mut state, "Own storage");
    assert!(has(&texts(&frame(&ctx, &mut state, vec![])), "Cloudflare R2"));
}

/// Each step is one line, and its fields begin where its words begin.
#[test]
fn the_guide_is_in_line() {
    let (ctx, mut state) = (context(), RewarpUiState::for_tests());
    state.snapshot.config.sharing.upload_to = UploadTo::Own;
    state.open_settings(SettingsCategory::Cloud, 0);
    for provider in ["Cloudflare R2", "Backblaze B2", "Amazon S3", "Other"] {
        click(&ctx, &mut state, provider);
        let output = frame(&ctx, &mut state, vec![]);
        let mut lefts = Vec::new();
        for shape in &output.shapes {
            let Shape::Text(text) = &shape.shape else { continue };
            let place = text.visual_bounding_rect();
            // The card with the steps.
            if place.left() < 495.0 || place.top() < 240.0 || place.left() > 520.0 {
                continue;
            }
            assert_eq!(text.galley.rows.len(), 1, "{provider}: {:?}", text.galley.text());
            lefts.push((text.pos.x, text.galley.text().to_owned()));
        }
        assert!(lefts.len() >= 8, "{provider}: {lefts:?}");
        // Words, or what an empty field says.
        assert!(lefts.iter().all(|(left, _)| *left == 501.0 || *left == 501.0 + 16.0), "{provider}: {lefts:?}");
    }
}
