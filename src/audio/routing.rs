//! Decides which programs belong on which track.

use super::sessions::SessionScan;
use crate::config::{AppConfig, SoundSettings, APP_TRACKS};

/// Where the sound of a track comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Route {
    /// Everything on the output device.
    Everything,
    /// Everything but this program (the root of its tree).
    AllBut(u32),
    Only(Vec<u32>),
    /// This program, the game, and everything but it: two streams that can
    /// differ in volume.
    Both(u32),
}

impl Route {
    pub(super) fn nothing() -> Self {
        Self::Only(Vec::new())
    }

    pub(super) fn is_nothing(&self) -> bool {
        matches!(self, Self::Only(programs) if programs.is_empty())
    }

    /// Everything but `out`. Windows can leave out only one program, so
    /// otherwise it is each of `rest`.
    fn all_but(out: &[u32], rest: Vec<u32>) -> Self {
        match out {
            [] => Self::Everything,
            [pid] => Self::AllBut(*pid),
            _ => Self::Only(rest),
        }
    }
}

/// How loud a stream is recorded, on the track of the game or on the one with
/// everything else.
pub(super) fn volume_of(sound: &SoundSettings, the_game: Option<u32>, program: u32, only: bool) -> u32 {
    let (game, rest) = (sound.output_volume, sound.rest_volume);
    let is_game = the_game == Some(program);
    match (sound.records_game(), sound.records_rest()) {
        (_, false) => game,
        (false, true) => rest,
        _ if is_game && only => game,
        _ if is_game || only => rest,
        // All in one stream: both are as loud, or could not be told apart.
        _ if the_game.is_some() => game,
        _ => rest,
    }
}

/// The programs on each track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Plan {
    /// The game, and with it everything else if that has no track of its own.
    pub(super) game: Route,
    /// Everything else, if it has one.
    pub(super) other: Option<Route>,
    /// One for each slot of the settings.
    pub(super) programs: [Vec<u32>; APP_TRACKS],
}

/// Whether a program is the one named in the settings, with or without ".exe".
fn is_app(exe: &str, name: &str) -> bool {
    let bare = |s: &str| s.trim().to_ascii_lowercase().trim_end_matches(".exe").to_owned();
    !name.trim().is_empty() && bare(exe) == bare(name)
}

impl Plan {
    /// `the_game`: the root of the program that is played, if there is one.
    /// The desktop has none, and its sound is all there is to record.
    pub(super) fn new(playing: &[SessionScan], cfg: &AppConfig, the_game: Option<u32>) -> Self {
        let mut roots: Vec<(u32, &str)> = playing.iter().map(|s| (s.root_pid, s.exe_name.as_str())).collect();
        roots.sort_unstable();
        roots.dedup();
        let left_out = |exe: &str| cfg.sound.left_out.iter().any(|e| is_app(exe, e));
        // One that is on the list twice stays on its first track.
        let mut elsewhere: Vec<u32> = roots.iter().filter(|(_, exe)| left_out(exe)).map(|r| r.0).collect();
        let programs = cfg.sound.recorded_apart().map(|app| {
            let is_it = |exe: &str| app.is_some_and(|app| is_app(exe, app));
            let found = roots.iter().filter(|(pid, exe)| is_it(exe) && !elsewhere.contains(pid));
            let found: Vec<u32> = found.map(|r| r.0).collect();
            elsewhere.extend(&found);
            found
        });

        let elsewhere = |(pid, _): &(u32, &str)| elsewhere.contains(pid);
        let (records_game, records_rest) = (cfg.sound.records_game(), cfg.sound.records_rest());
        let (out, rest): (Vec<_>, Vec<_>) = roots.iter().copied().partition(elsewhere);
        let mut out: Vec<u32> = out.iter().map(|r| r.0).collect();
        let mut rest: Vec<u32> = rest.iter().map(|r| r.0).collect();
        if cfg.sound.separate_tracks {
            // Nothing but the game is on its track. The desktop has none.
            let game = the_game.filter(|game| records_game && !out.contains(game));
            let others = if the_game.is_some() { records_rest } else { records_game || records_rest };
            if let Some(game) = the_game.filter(|game| !out.contains(game)) {
                // Also before it makes its first sound.
                out.push(game);
                rest.retain(|pid| *pid != game);
            }
            return Self {
                game: game.map_or_else(Route::nothing, |game| Route::Only(vec![game])),
                other: others.then(|| Route::all_but(&out, rest)),
                programs,
            };
        }
        if let Some(game) = the_game.filter(|game| !records_game && !out.contains(game)) {
            // Also before it makes its first sound.
            out.push(game);
            rest.retain(|pid| *pid != game);
        }
        // A game on the list of apps is recorded there.
        let as_loud = cfg.sound.output_volume == cfg.sound.rest_volume;
        let apart = the_game.filter(|game| records_game && !as_loud && !out.contains(game));
        let game = match (the_game, apart) {
            _ if !records_game && !records_rest => Route::nothing(),
            (Some(game), _) if !records_rest => Route::Only(if out.contains(&game) { Vec::new() } else { vec![game] }),
            (_, Some(game)) if out.is_empty() => Route::Both(game),
            (_, Some(game)) => {
                rest.extend(Some(game).filter(|game| !rest.contains(game)));
                Route::Only(rest)
            }
            _ => Route::all_but(&out, rest),
        };
        Self { game, other: None, programs }
    }

    /// Whether programs are recorded one by one. Then a new one is only heard
    /// once it was found.
    pub(super) fn is_one_by_one(&self) -> bool {
        matches!(self.other.as_ref().unwrap_or(&self.game), Route::Only(_))
            || self.programs.iter().any(|pids| !pids.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_left_out_or_on_a_track_of_their_own() {
        let app = |pid, exe: &str| SessionScan::of(pid, exe);
        let all = [app(1, "game.exe"), app(2, "Discord.exe"), app(3, "spotify.exe"), app(2, "Discord.exe"), app(4, "brave.exe")];
        let plan = |out: &[&str], tracks: [&str; 4]| {
            let mut cfg = AppConfig::default();
            cfg.sound.left_out = out.iter().map(|s| (*s).to_owned()).collect();
            cfg.sound.separate_tracks = true;
            for (app, exe) in cfg.sound.apps_mut().into_iter().zip(tracks) {
                *app = crate::config::ProgramSound { on: true, app: exe.into(), ..Default::default() };
            }
            let plan = Plan::new(&all, &cfg, None);
            assert!(plan.game.is_nothing(), "the desktop is no game");
            (plan.other.unwrap(), plan.programs)
        };
        let chat = ["Discord.exe", "None", "", ""];
        // Chat has its own track, the rest is on another one.
        assert_eq!(plan(&[], chat), (Route::AllBut(2), [vec![2], vec![], vec![], vec![]]));
        // Left out: on no track at all.
        assert_eq!(plan(&["discord"], chat), (Route::AllBut(2), [vec![], vec![], vec![], vec![]]));
        assert_eq!(
            plan(&[], ["Discord.exe", "Spotify", "", "Brave.exe"]),
            (Route::Only(vec![1]), [vec![2], vec![3], vec![], vec![4]])
        );
        // Never on two tracks.
        assert_eq!(
            plan(&[], ["", "spotify", "Spotify.exe", ""]),
            (Route::AllBut(3), [vec![], vec![3], vec![], vec![]])
        );
    }

    /// The game track had the browser on it, and everything else that played.
    #[test]
    fn nothing_but_the_game_is_on_its_track() {
        let app = |pid, exe: &str| SessionScan::of(pid, exe);
        let all = [app(1, "game.exe"), app(2, "Discord.exe"), app(3, "spotify.exe"), app(4, "brave.exe")];
        let mut cfg = AppConfig::default();
        cfg.sound.separate_tracks = true;
        let plan = |cfg: &AppConfig, playing: &[SessionScan], game| {
            let plan = Plan::new(playing, cfg, game);
            (plan.game, plan.other)
        };
        let only = |pids: &[u32]| Route::Only(pids.to_vec());
        // Discord has its own track, so there are two programs to leave out.
        assert_eq!(plan(&cfg, &all, Some(1)), (only(&[1]), Some(only(&[3, 4]))));
        assert!(cfg.sound.add_app("Spotify.exe"));
        assert_eq!(plan(&cfg, &all, Some(1)), (only(&[1]), Some(only(&[4]))));
        // Without the apps Windows can leave out the game, also before its first sound.
        assert_eq!(plan(&cfg, &all[..1], Some(1)), (only(&[1]), Some(Route::AllBut(1))));
        assert_eq!(plan(&cfg, &all[3..], Some(9)), (only(&[9]), Some(Route::AllBut(9))));
        assert_eq!(plan(&cfg, &all[3..], None), (only(&[]), Some(Route::Everything)));
        // They can differ in volume without anything else changing.
        cfg.sound.rest_volume = 40;
        assert_eq!(plan(&cfg, &all, Some(1)), (only(&[1]), Some(only(&[4]))));
        for (program, only, volume) in [(1, true, 100), (4, true, 40), (1, false, 40)] {
            assert_eq!(volume_of(&cfg.sound, Some(1), program, only), volume);
        }
        // Each tick by itself.
        cfg.sound.only_game = true;
        assert_eq!(plan(&cfg, &all, Some(1)), (only(&[1]), None));
        assert_eq!(plan(&cfg, &all, None), (only(&[]), Some(only(&[1, 4]))), "the desktop is all there is");
        (cfg.sound.only_game, cfg.sound.game) = (false, false);
        assert_eq!(plan(&cfg, &all, Some(1)), (only(&[]), Some(only(&[4]))));
        cfg.sound.only_game = true;
        for game in [None, Some(1)] {
            assert_eq!(plan(&cfg, &all, game), (only(&[]), None));
        }
        // A game on the list of apps is recorded there.
        (cfg.sound.only_game, cfg.sound.game) = (false, true);
        assert!(cfg.sound.add_app("game.exe"));
        assert_eq!(plan(&cfg, &all, Some(1)), (only(&[]), Some(only(&[4]))));
    }

    #[test]
    fn new_programs_are_looked_for_where_they_are_recorded_one_by_one() {
        let app = |pid, exe: &str| SessionScan::of(pid, exe);
        let is_one_by_one = |cfg: &AppConfig, playing: &[SessionScan], game| Plan::new(playing, cfg, game).is_one_by_one();
        let mut cfg = AppConfig::default();
        cfg.sound.separate_tracks = true;
        assert!(!is_one_by_one(&cfg, &[app(4, "brave.exe")], None));
        assert!(!is_one_by_one(&cfg, &[app(4, "brave.exe")], Some(1)));
        assert!(is_one_by_one(&cfg, &[app(2, "Discord.exe")], Some(1)));
        cfg.sound.left_out = vec!["a.exe".into(), "b.exe".into()];
        assert!(is_one_by_one(&cfg, &[app(5, "a.exe"), app(6, "b.exe")], None), "nothing else plays yet");
    }

    #[test]
    fn the_ticks_for_the_game_and_everything_else() {
        let app = |pid, exe: &str| SessionScan::of(pid, exe);
        let all = [app(1, "game.exe"), app(2, "Discord.exe"), app(3, "brave.exe")];
        let plan = |game: bool, rest: bool, running: Option<u32>| {
            let mut cfg = AppConfig::default();
            (cfg.sound.game, cfg.sound.only_game) = (game, !rest);
            let plan = Plan::new(&all, &cfg, running);
            (plan.game, plan.programs[0].clone())
        };
        // Discord is on the list: heard with all the others, or by itself.
        assert_eq!(plan(true, true, Some(1)), (Route::Everything, vec![]));
        assert_eq!(plan(true, false, Some(1)), (Route::Only(vec![1]), vec![2]));
        assert_eq!(plan(false, true, Some(1)), (Route::AllBut(1), vec![]));
        assert_eq!(plan(false, true, Some(9)), (Route::AllBut(9), vec![]), "a game that is silent so far");
        for running in [None, Some(1)] {
            assert_eq!(plan(false, false, running), (Route::Only(vec![]), vec![2]));
        }
        // The desktop is not a game.
        assert_eq!(plan(true, false, None), (Route::AllBut(2), vec![2]));
    }

    #[test]
    fn a_game_on_a_list_is_not_on_the_game_track_as_well() {
        let app = |pid, exe: &str| SessionScan::of(pid, exe);
        let all = [app(1, "game.exe"), app(3, "brave.exe")];
        let mut cfg = AppConfig::default();
        cfg.sound.only_game = true;
        assert!(cfg.sound.add_app("game.exe"));
        let plan = Plan::new(&all, &cfg, Some(1));
        assert_eq!((plan.game, plan.programs.concat()), (Route::Only(vec![]), vec![1]));
        cfg.sound.remove_app("game.exe");
        cfg.sound.left_out = vec!["game.exe".into()];
        assert_eq!(Plan::new(&all, &cfg, Some(1)).game, Route::Only(vec![]));
    }

    #[test]
    fn the_game_and_the_rest_can_differ_in_volume() {
        let app = |pid, exe: &str| SessionScan::of(pid, exe);
        let all = [app(1, "game.exe"), app(2, "Discord.exe"), app(3, "brave.exe")];
        let mut cfg = AppConfig::default();
        (cfg.sound.output_volume, cfg.sound.rest_volume) = (80, 100);
        let route = |cfg: &AppConfig, running| Plan::new(&all, cfg, running).game;
        assert_eq!(route(&cfg, Some(1)), Route::Both(1));
        assert_eq!(route(&cfg, None), Route::Everything);
        let volume = |cfg: &AppConfig, running, program, only| volume_of(&cfg.sound, running, program, only);
        assert_eq!((volume(&cfg, Some(1), 1, true), volume(&cfg, Some(1), 1, false)), (80, 100));
        assert_eq!((volume(&cfg, Some(1), 0, false), volume(&cfg, None, 0, false)), (80, 100));
        // With something left out as well, each program is recorded by itself.
        cfg.sound.left_out = vec!["brave.exe".into()];
        assert_eq!(route(&cfg, Some(1)), Route::Only(vec![1, 2]));
        assert_eq!((volume(&cfg, Some(1), 1, true), volume(&cfg, Some(1), 2, true)), (80, 100));
        assert_eq!(route(&cfg, Some(9)), Route::Only(vec![1, 2, 9]), "a game that is silent so far");
        // No volume is the same as no tick.
        cfg.sound.rest_volume = 0;
        assert_eq!(route(&cfg, Some(1)), Route::Only(vec![1]));
        cfg.sound.output_volume = 0;
        assert_eq!(route(&cfg, Some(1)), Route::Only(vec![]));
    }
}
