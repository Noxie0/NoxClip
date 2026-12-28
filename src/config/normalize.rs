//! Putting right what a hand-edited or old settings file may contain.

use super::paths::default_clips_folder;
use super::settings::{DEFAULT_MUSIC_APP, DEFAULT_VOICE_APP};
use super::{AppConfig, OverlayItem, OverlayRow, OverlaySpots, DEFAULT_DISCORD_APP_ID};
use std::ops::RangeInclusive;

/// Qualities that can be chosen; lower numbers look better.
pub const QP_RANGE: RangeInclusive<u32> = 14..=32;
pub const OVERLAY_MARGIN_RANGE: RangeInclusive<u32> = 0..=200;
pub const OVERLAY_SIZE_RANGE: RangeInclusive<u32> = 50..=250;
/// With less nobody would find it again.
pub const OVERLAY_INK_RANGE: RangeInclusive<u32> = 10..=100;
pub const OVERLAY_ROUND_RANGE: RangeInclusive<u32> = 0..=24;
const COMPRESS_MB_RANGE: RangeInclusive<u32> = 5..=1000;
/// Less would make everything load again all the time.
const LIMIT_MB_RANGE: RangeInclusive<u32> = 64..=65_536;
/// With less, almost every new clip would push out an older one.
const SMALLEST_STORAGE_GB: u32 = 10;
/// The Discord applications of Rewarp and of its former name.
const FORMER_DISCORD_APP_IDS: [&str; 2] = ["1574498981218746409", "1584129210803298368"];

/// Brings loaded settings into the ranges the app works with. Doing it twice
/// changes nothing more.
pub fn normalize_loaded_config(mut cfg: AppConfig) -> AppConfig {
    cfg.app.discord_id = current_discord_id(&cfg.app.discord_id);
    trim_or(&mut cfg.library.folder, default_clips_folder);
    trim_or(&mut cfg.sound.voice.app, || DEFAULT_VOICE_APP.to_owned());
    trim_or(&mut cfg.sound.music.app, || DEFAULT_MUSIC_APP.to_owned());
    if cfg.library.limit_gb != 0 {
        cfg.library.limit_gb = cfg.library.limit_gb.max(SMALLEST_STORAGE_GB);
    }
    cfg.replay.after_secs = allowed_post_buffer(cfg.replay.after_secs);
    for app in cfg.sound.apps_mut() {
        app.volume = app.volume.min(100);
    }
    cfg.video.quality = limit(cfg.video.quality, &QP_RANGE);
    cfg.sharing.mb = limit(cfg.sharing.mb, &COMPRESS_MB_RANGE);
    let limits = &mut cfg.limits;
    for mb in [&mut limits.replay_mb, &mut limits.editing_mb].into_iter().filter(|mb| **mb != 0) {
        *mb = limit(*mb, &LIMIT_MB_RANGE);
    }
    limits.cpu_percent = limit(limits.cpu_percent, &(10..=100));
    cfg.sound.left_out = tidy_names(&cfg.sound.left_out);
    cfg.overlay.excluded = tidy_names(&cfg.overlay.excluded);
    let overlay = &mut cfg.overlay;
    overlay.margin = limit(overlay.margin, &OVERLAY_MARGIN_RANGE);
    (overlay.across, overlay.down) = (overlay.across.min(1000), overlay.down.min(1000));
    let spots = &mut overlay.spots;
    for part in [&mut spots.simple, &mut spots.advanced, &mut spots.expanded, &mut spots.custom].into_iter().flatten().flatten() {
        *part = (*part).min(OverlaySpots::WHOLE);
    }
    every_row_once(&mut overlay.rows);
    let look = &mut overlay.look;
    look.size = limit(look.size, &OVERLAY_SIZE_RANGE);
    look.ink_opacity = limit(look.ink_opacity, &OVERLAY_INK_RANGE);
    look.back_opacity = look.back_opacity.min(100);
    look.round = limit(look.round, &OVERLAY_ROUND_RANGE);
    cfg.app.sounds_off = cfg.app.sounds_off.iter().flat_map(|s| s.split()).collect();
    cfg
}

/// What a file from before it was there does not have goes to the end, unticked.
fn every_row_once(rows: &mut Vec<OverlayRow>) {
    let mut seen = Vec::new();
    rows.retain(|row| {
        let new = !seen.contains(&row.item);
        seen.push(row.item);
        new
    });
    rows.extend(OverlayItem::ALL.into_iter().filter(|item| !seen.contains(item)).map(|item| OverlayRow { on: false, ..OverlayRow::new(item) }));
    for row in rows {
        row.size = limit(row.size, &OVERLAY_SIZE_RANGE);
    }
}

/// Seconds after the key press that are really kept: 5, 10, 15 or none.
pub(super) fn allowed_post_buffer(secs: u32) -> u32 {
    if matches!(secs, 5 | 10 | 15) {
        secs
    } else {
        0
    }
}

fn current_discord_id(id: &str) -> String {
    match id.trim() {
        own if !own.is_empty() && !FORMER_DISCORD_APP_IDS.contains(&own) => own.to_owned(),
        _ => DEFAULT_DISCORD_APP_ID.to_owned(),
    }
}

fn trim_or(text: &mut String, default: impl FnOnce() -> String) {
    let trimmed = text.trim();
    *text = if trimmed.is_empty() {
        default()
    } else {
        trimmed.to_owned()
    };
}

fn limit(value: u32, range: &RangeInclusive<u32>) -> u32 {
    value.clamp(*range.start(), *range.end())
}

/// Windows does not care about the case of program names, so neither does the
/// search for duplicates.
fn tidy_names(names: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names.iter().map(|name| name.trim()) {
        if !name.is_empty() && !kept.iter().any(|k| k.eq_ignore_ascii_case(name)) {
            kept.push(name.to_owned());
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiSound;

    #[test]
    fn the_overlay_stays_visible() {
        let mut wrong = AppConfig::default();
        let overlay = &mut wrong.overlay;
        (overlay.margin, overlay.across, overlay.down) = (9_999, 9_999, 1_001);
        overlay.spots.simple = Some([7, 99_999]);
        (overlay.look.size, overlay.look.ink_opacity, overlay.look.back_opacity, overlay.look.round) = (0, 0, 300, 99);
        let right = normalize_loaded_config(wrong).overlay;
        assert_eq!((right.margin, right.across, right.down), (200, 1000, 1000));
        assert_eq!((right.spots.simple, right.spots.advanced), (Some([7, 10_000]), None));
        assert_eq!((right.look.size, right.look.ink_opacity, right.look.back_opacity, right.look.round), (50, 10, 100, 24));
        assert_eq!(normalize_loaded_config(AppConfig::default()).overlay, AppConfig::default().overlay);
    }

    #[test]
    fn the_custom_overlay_has_every_item_once() {
        let row = |item, size| OverlayRow { size, on: true, ..OverlayRow::new(item) };
        let cfg = normalized(|c| c.overlay.rows = vec![row(OverlayItem::Time, 9_999), row(OverlayItem::Cpu, 100), row(OverlayItem::Time, 100)]);
        let rows = cfg.overlay.rows;
        assert_eq!((rows.len(), rows[0].item, rows[0].size, rows[1].item), (OverlayItem::ALL.len(), OverlayItem::Time, 250, OverlayItem::Cpu));
        assert!(rows[2..].iter().all(|row| !row.on), "nothing new is ticked");
    }

    #[test]
    fn sounds_that_were_one_are_off_together() {
        let cfg = normalized(|c| c.app.sounds_off = vec![UiSound::Microphone, UiSound::Clip]);
        assert_eq!(cfg.app.sounds_off, [UiSound::MicOn, UiSound::MicOff, UiSound::Clip]);
    }
    use crate::config::ClipLength;

    fn normalized(change: impl FnOnce(&mut AppConfig)) -> AppConfig {
        let mut cfg = AppConfig::default();
        change(&mut cfg);
        let once = normalize_loaded_config(cfg);
        assert_eq!(normalize_loaded_config(once.clone()), once);
        once
    }

    #[test]
    fn defaults_are_already_right() {
        assert_eq!(normalized(|_| ()), AppConfig::default());
    }

    #[test]
    fn numbers_are_limited() {
        for (from, to) in [(0, 0), (1, 10), (5, 10), (10, 10), (9000, 9000)] {
            assert_eq!(normalized(|c| c.library.limit_gb = from).library.limit_gb, to);
        }
        for (from, to) in [(5, 5), (7, 0), (10, 10), (15, 15), (20, 0)] {
            let cfg = normalized(|c| c.replay.after_secs = from);
            assert_eq!(cfg.replay.after_secs, to);
        }
        for (from, to) in [(5, 14), (20, 20), (40, 32)] {
            assert_eq!(normalized(|c| c.video.quality = from).video.quality, to);
        }
        for (from, to) in [(0, 0), (1, 64), (256, 256)] {
            assert_eq!(normalized(|c| c.limits.replay_mb = from).limits.replay_mb, to);
        }
        assert_eq!(normalized(|c| c.limits.cpu_percent = 0).limits.cpu_percent, 10);
        for (from, to) in [(2, 5), (9000, 1000)] {
            assert_eq!(normalized(|c| c.sharing.mb = from).sharing.mb, to);
        }
        let loud = normalized(|c| {
            c.sound.voice.volume = 250;
            c.sound.music.volume = 101;
            c.sound.fourth.volume = 101;
        });
        assert_eq!(
            (loud.sound.voice.volume, loud.sound.music.volume, loud.sound.fourth.volume),
            (100, 100, 100)
        );
    }

    #[test]
    fn blank_texts_become_the_default() {
        let cfg = normalized(|c| {
            c.sound.music.app = "  ".into();
            c.sound.voice.app = " TeamSpeak.exe ".into();
            c.library.folder = "\t".into();
        });
        assert_eq!(cfg.sound.music.app, "Spotify.exe");
        assert_eq!(cfg.sound.voice.app, "TeamSpeak.exe");
        assert_eq!(cfg.library.folder, default_clips_folder());
    }

    #[test]
    fn only_the_former_discord_ids_are_replaced() {
        for id in ["", "  ", " 1574498981218746409 ", "1584129210803298368"] {
            let cfg = normalized(|c| c.app.discord_id = id.into());
            assert_eq!(cfg.app.discord_id, DEFAULT_DISCORD_APP_ID);
        }
        assert_eq!(
            normalized(|c| c.app.discord_id = " 42 ".into()).app.discord_id,
            "42"
        );
    }

    #[test]
    fn excluded_apps_are_tidied() {
        let names = [" Chrome.exe ", "", "chrome.EXE", "obs64.exe"];
        let cfg = normalized(|c| c.sound.left_out = names.map(String::from).to_vec());
        assert_eq!(cfg.sound.left_out, ["Chrome.exe", "obs64.exe"]);
    }

    #[test]
    fn other_values_are_left_alone() {
        let odd = AppConfig {
            replay: crate::config::ReplaySettings {
                length: ClipLength::Custom(99_999),
                countdown_secs: 99,
                ..Default::default()
            },
            video: crate::config::VideoSettings { mbps: 5000, ..Default::default() },
            sound: crate::config::SoundSettings {
                mic: crate::config::MicSettings { volume: 300, ..Default::default() },
                output_volume: 300,
                ..Default::default()
            },
            app: crate::config::AppSettings { sound_volume: 300, ..Default::default() },
            library: crate::config::LibrarySettings { trash_days: 0, ..Default::default() },
            ..Default::default()
        };
        assert_eq!(normalize_loaded_config(odd.clone()), odd);
    }
}
