//! The rules that tell a game from other windows, by title, class and program
//! name. Nothing here asks Windows, so all of it can be tested.

use crate::game_detector::{apps, known};

const MAX_NAME_CHARS: usize = 36;

/// What a window's class says about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Part of Windows itself, or a dialog.
    Desktop,
    /// Made with something that only apps use.
    App,
    /// Made with something that games use.
    Engine,
}

fn kind_of(class: &str) -> Option<Kind> {
    Some(match class.to_ascii_lowercase().as_str() {
        "#32770" | "progman" | "workerw" | "shell_traywnd" | "shell_secondarytraywnd" => Kind::Desktop,
        // The new Run dialog: its window is as large as the screen.
        "shelluxframewindowclass" => Kind::Desktop,
        // Unreal and Unity, then Valorant and League, Source, old Roblox.
        "unrealwindow" | "unitywndclass" => Kind::Engine,
        "riotwindowclass" | "valve001" | "windowsclient" => Kind::Engine,
        "sdl_app" | "glfw30" | "lwjgl" | "cryengine" => Kind::Engine,
        // GTA V and FiveM.
        "grcwindow" => Kind::Engine,
        // Chrome and everything built on it, Firefox.
        "chrome_widgetwin_1" | "mozillawindowclass" => Kind::App,
        // Explorer, both consoles, the Task Manager.
        "cabinetwclass" | "consolewindowclass" | "cascadia_hosting_window_class" => Kind::App,
        "taskmanagerwindow" | "applicationframewindow" | "windows.ui.core.corewindow" => Kind::App,
        "xamlexplorerhostislandwindow" | "toplevelwindowforoverflowxamlisland" => Kind::App,
        _ => return None,
    })
}

pub(super) fn is_engine_class(class: &str) -> bool {
    kind_of(class) == Some(Kind::Engine)
}

/// Apps that can fill the screen or use a game's window class. `title` is in
/// small letters.
fn is_app_title(title: &str) -> bool {
    let is_whole = matches!(title, "steam" | "noxclip" | "rewarp" | "rewarp setup" | "rewind" | "rewind setup");
    let has_part = [
        // Launchers and what starts Roblox.
        "riot client", "epic games launcher", "bloxstrap", "fishstrap",
        "discord", "spotify", "obs studio", "visual studio", "antigravity",
        // Pieces of Windows.
        "program manager", "notification center", "snipping tool",
        "xaml explorer", "taskbarextendeduiflyout",
    ];
    is_whole || has_part.iter().any(|part| title.contains(part))
}

/// Endings Unreal Engine gives its programs, longest first.
const UNREAL_ENDINGS: &[&str] =
    &["-win64-shipping", "_win64_shipping", "-shipping", "_shipping", "-win64", "_win64"];

/// Endings that say what a program is rather than which game it belongs to.
const ROLE_ENDINGS: &[&str] = &["client", "application", "launcher", "game"];

/// How a found game is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Look {
    pub(super) exe_name: String,
    pub(super) display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Whatever program it belongs to.
    Never,
    /// Not by its look; the program may still say otherwise.
    No,
    Game(Look),
}

/// Judges a window by what can be seen of it.
pub(super) fn judge_look(
    title: &str,
    class: &str,
    fullscreen: bool,
    custom: &[String],
    ignored: &[String],
) -> Verdict {
    let title = title.trim();
    let kind = kind_of(class);
    if title.is_empty() || kind == Some(Kind::Desktop) {
        return Verdict::Never;
    }
    let listed = |entry: &&String| entry_matches(entry, title) || entry_matches(entry, class);
    if ignored.iter().any(|entry| listed(&entry)) {
        return Verdict::Never;
    }
    if let Some(entry) = custom.iter().find(listed) {
        return Verdict::Game(Look {
            exe_name: normalize_game_entry(entry),
            display_name: readable_name(entry),
        });
    }

    let lower = title.to_ascii_lowercase();
    // The Roblox of the Microsoft Store runs in a frame that apps use.
    if (kind == Some(Kind::App) && lower != "roblox") || is_app_title(&lower) {
        return Verdict::No;
    }
    let display_name = match known::by_title(title) {
        Some(name) => name.to_owned(),
        None if fullscreen || kind == Some(Kind::Engine) => shortened(title),
        None => return Verdict::No,
    };
    Verdict::Game(Look { exe_name: class.to_owned(), display_name })
}

pub(super) fn is_ours(exe: &str) -> bool {
    ["noxclip.exe", "rewarp.exe", crate::ipc::RECORDER_EXE].iter().any(|own| exe.eq_ignore_ascii_case(own))
}

pub(super) fn is_desktop(class: &str) -> bool {
    kind_of(class) == Some(Kind::Desktop)
}

/// Settles a verdict with the program's file name, when it could be found.
pub(super) fn judge_program(
    look: Verdict,
    exe: Option<&str>,
    custom: &[String],
    ignored: &[String],
) -> Option<Look> {
    let by_look = match look {
        Verdict::Never => return None,
        Verdict::No => None,
        Verdict::Game(look) => Some(look),
    };
    let Some(exe) = exe else { return by_look };
    if is_ours(exe) || is_browser(exe) || ignored.iter().any(|entry| entry_matches(entry, exe)) {
        return None;
    }
    let program = |display_name| Look { exe_name: normalize_game_entry(exe), display_name };
    if custom.iter().any(|entry| entry_matches(entry, exe)) {
        return Some(program(readable_name(exe)));
    }
    // Steam's windows look like a game's. One the user has added is one.
    let is_added = |look: &Look| custom.iter().any(|entry| normalize_game_entry(entry) == look.exe_name);
    let by_look = by_look.filter(|look| !apps::is_never_a_game(exe) || is_added(look));
    let roblox = is_roblox(exe)
        && !ignored.iter().any(|entry| entry.to_ascii_lowercase().contains("roblox"));
    by_look.or_else(|| roblox.then(|| program("Roblox".to_owned())))
}

fn is_roblox(exe: &str) -> bool {
    let name = normalize_game_entry(exe).to_ascii_lowercase();
    matches!(name.as_str(), "robloxplayer.exe" | "robloxplayerbeta.exe")
}

/// Browsers go full screen for videos and show game names in their titles,
/// but are never a game.
pub(super) fn is_browser(exe: &str) -> bool {
    let name = normalize_game_entry(exe).to_ascii_lowercase();
    match name.strip_suffix(".exe").unwrap_or(&name) {
        "chrome" | "chromium" | "msedge" | "brave" | "opera" | "opera_gx" | "vivaldi" => true,
        "arc" | "thorium" | "duckduckgo" | "maxthon" | "iexplore" => true,
        // Firefox and its relatives.
        "firefox" | "zen" | "floorp" | "librewolf" | "waterfox" | "palemoon" => true,
        _ => false,
    }
}

/// The file name of a path, or the entry itself.
pub fn normalize_game_entry(raw: &str) -> String {
    let raw = raw.trim();
    raw.rsplit(['\\', '/']).next().unwrap_or(raw).trim().to_owned()
}

/// Whether a game has this name from us or from its program. Any other is the
/// title of its window.
pub fn is_our_name(name: &str, program: &str) -> bool {
    known::is_name(name) || name == readable_name(program)
}

/// Makes a program's file name fit to show.
fn readable_name(entry: &str) -> String {
    let entry = normalize_game_entry(entry);
    let words = bare_name(&entry).replace(['-', '_'], " ");
    let name = shortened(&words.split_whitespace().collect::<Vec<_>>().join(" "));
    if name.is_empty() {
        entry
    } else {
        name
    }
}

/// Whether a list of the user's has this game, by its program or its name.
pub fn is_listed(entries: &[String], exe: Option<&str>, name: Option<&str>) -> bool {
    entries.iter().any(|entry| [exe, name].into_iter().flatten().any(|known| entry_matches(entry, known)))
}

/// Whether an entry of the user's list means the thing called `name`.
fn entry_matches(entry: &str, name: &str) -> bool {
    let (entry, name) = (match_key(entry), match_key(name));
    if entry.len() >= 2 && name.contains(&entry) {
        return true;
    }
    ROLE_ENDINGS
        .iter()
        .find_map(|ending| entry.strip_suffix(ending))
        .is_some_and(|rest| rest.len() >= 4 && name.contains(rest))
}

/// Lower case letters and digits of the bare name.
fn match_key(text: &str) -> String {
    let text = normalize_game_entry(text);
    bare_name(&text)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn bare_name(file_name: &str) -> &str {
    without_ending(without_ending(file_name, &[".exe"]), UNREAL_ENDINGS)
}

/// Removes the first ending that fits, ignoring case.
fn without_ending<'a>(text: &'a str, endings: &[&str]) -> &'a str {
    endings
        .iter()
        .find_map(|ending| {
            let (start, end) = text.split_at_checked(text.len().checked_sub(ending.len())?)?;
            end.eq_ignore_ascii_case(ending).then_some(start)
        })
        .unwrap_or(text)
}

fn shortened(name: &str) -> String {
    let short: String = name.chars().take(MAX_NAME_CHARS).collect();
    short.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|e| (*e).to_owned()).collect()
    }

    /// The shown name, judged by look alone and without user lists.
    fn shown(title: &str, class: &str, fullscreen: bool) -> Option<String> {
        name_of(judge_look(title, class, fullscreen, &[], &[]))
    }

    fn name_of(verdict: Verdict) -> Option<String> {
        judge_program(verdict, None, &[], &[]).map(|look| look.display_name)
    }

    #[test]
    fn windows_are_judged_by_their_look() {
        assert_eq!(shown("VALORANT  ", "UnrealWindow", true).as_deref(), Some("Valorant"));
        assert_eq!(shown("Old Game", "SomethingElse", true).as_deref(), Some("Old Game"));
        assert_eq!(shown("Small Game", "sdl_APP", false).as_deref(), Some("Small Game"));
        assert_eq!(shown("Roblox", "ApplicationFrameWindow", false).as_deref(), Some("Roblox"));
        assert_eq!(shown("FiveM® by Cfx.re - GTA V Roleplay", "grcWindow", false).as_deref(), Some("FiveM"));
        assert_eq!(shown(r"D:\FiveM\server.cfg - Notepad++", "Notepad++", false), None);
        assert_eq!(shown("Notes", "Notepad", false), None);
        assert_eq!(shown("Minecraft Wiki - Brave", "Chrome_WidgetWin_1", true), None);
        assert_eq!(shown("NoxClip", "x", true), None);
        assert_eq!(shown("Steam", "SDL_app", false), None);
        assert_eq!(shown("OBS Studio 31", "x", true), None);
    }

    #[test]
    fn the_shell_and_dialogs_are_never_games() {
        let custom = list(&["setup.exe"]);
        for (title, class) in [("", "UnrealWindow"), ("Setup", "Progman"), ("Setup", "#32770"), ("Run Dialog", "ShellUXFrameWindowClass")] {
            let look = judge_look(title, class, true, &custom, &[]);
            assert_eq!(look, Verdict::Never);
            assert_eq!(judge_program(look, Some("setup.exe"), &custom, &[]), None);
        }
    }

    #[test]
    fn long_titles_are_shortened() {
        let name = shown(&"ab ".repeat(30), "x", true).unwrap();
        assert!(name.chars().count() <= MAX_NAME_CHARS);
        assert_eq!(shown(&"é".repeat(50), "x", true).unwrap().chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn the_users_lists_win_over_the_look() {
        let look = judge_look("Notes", "Notepad", false, &list(&["notes.exe"]), &[]);
        let expected = Look { exe_name: "notes.exe".into(), display_name: "notes".into() };
        assert_eq!(look, Verdict::Game(expected));

        let ignored = list(&[r"C:\Riot\VALORANT.exe"]);
        assert_eq!(judge_look("VALORANT", "UnrealWindow", true, &[], &ignored), Verdict::Never);
    }

    #[test]
    fn rewarp_is_no_game() {
        for own in ["noxclip.exe", "NoxClip.exe", "rewarp.exe", crate::ipc::RECORDER_EXE] {
            let look = judge_look("NoxClip Photo", "Window Class", true, &[], &[]);
            assert_eq!(judge_program(look, Some(own), &[], &[]), None);
        }
    }

    /// Its menus are windows of a kind that games use.
    #[test]
    fn steam_is_no_game_but_its_games_are() {
        let look = judge_look("Menu", "SDL_app", false, &[], &[]);
        for own in ["steam.exe", "steamwebhelper.exe", "SteamWebHelper.exe", "gameoverlayui64.exe"] {
            assert_eq!(judge_program(look.clone(), Some(own), &[], &[]), None, "{own}");
        }
        let game = judge_program(look, Some("steamworld.exe"), &[], &[]);
        assert_eq!(game.map(|game| game.display_name).as_deref(), Some("Menu"));
    }

    #[test]
    fn the_program_decides_in_the_end() {
        let game = judge_look("Old Game", "SomeClass", true, &[], &[]);
        let decide = |look: &Verdict, exe, custom: &[&str], ignored: &[&str]| {
            judge_program(look.clone(), exe, &list(custom), &list(ignored))
        };
        // The class stays when the look was enough.
        assert_eq!(decide(&game, Some("old.exe"), &[], &[]).unwrap().exe_name, "SomeClass");
        assert_eq!(decide(&game, None, &[], &[]).unwrap().display_name, "Old Game");
        assert_eq!(decide(&game, Some("old.exe"), &[], &["old.exe"]), None);

        let custom = decide(&Verdict::No, Some("My_Tool-Win64.exe"), &["my_tool"], &[]).unwrap();
        assert_eq!(custom.display_name, "My Tool");
        assert_eq!(custom.exe_name, "My_Tool-Win64.exe");
        assert_eq!(decide(&Verdict::No, Some("other.exe"), &["my_tool"], &[]), None);
    }

    #[test]
    fn the_windows_of_steam_are_no_games() {
        const STEAM: Option<&str> = Some("SteamWebHelper.exe");
        for (title, fullscreen) in [("Sign in to Steam", false), ("Friends List", false), ("Steam Big Picture Mode", true)] {
            let look = judge_look(title, "SDL_app", fullscreen, &[], &[]);
            assert!(matches!(look, Verdict::Game(_)), "{title}");
            assert_eq!(judge_program(look.clone(), STEAM, &[], &[]), None, "{title}");
            assert!(judge_program(look, Some("hollow_knight.exe"), &[], &[]).is_some());
        }
        // Unless the user says so, by the program or by the title.
        for added in ["steamwebhelper.exe", "Big Picture"] {
            let added = list(&[added]);
            let look = judge_look("Steam Big Picture Mode", "SDL_app", true, &added, &[]);
            assert!(judge_program(look, STEAM, &added, &[]).is_some(), "{added:?}");
        }
    }

    #[test]
    fn the_snipping_tool_is_no_game_in_any_language() {
        let look = judge_look("Overlay d'outil Capture", "Windows.UI.Input", true, &[], &[]);
        assert!(matches!(look, Verdict::Game(_)));
        assert_eq!(judge_program(look, Some("SnippingTool.exe"), &[], &[]), None);
    }

    #[test]
    fn roblox_is_known_by_its_program() {
        let decide = |ignored: &[&str]| {
            judge_program(Verdict::No, Some("robloxplayerbeta.exe"), &[], &list(ignored))
        };
        assert_eq!(decide(&[]).unwrap().display_name, "Roblox");
        assert_eq!(decide(&["Roblox Studio"]), None);
    }

    #[test]
    fn browsers_are_never_games() {
        assert!(is_browser(r"C:\Program Files\Google\Chrome.EXE"));
        assert!(is_browser("opera_gx"));
        assert!(!is_browser("archeage.exe"));
        let video = judge_look("Elden Ring trailer", "SomeClass", true, &[], &[]);
        assert_eq!(judge_program(video, Some("firefox.exe"), &list(&["firefox.exe"]), &[]), None);
    }

    #[test]
    fn entries_are_reduced_to_a_file_name() {
        assert_eq!(normalize_game_entry(" C:/a/b.exe "), "b.exe");
        assert_eq!(normalize_game_entry(r"D:\x/y\z.exe"), "z.exe");
        assert_eq!(normalize_game_entry("plain"), "plain");
    }

    #[test]
    fn file_names_become_readable() {
        assert_eq!(readable_name(r"D:\Games\My_Game-Win64-Shipping.exe"), "My Game");
        assert_eq!(readable_name("VALORANT-Win64-Shipping.EXE"), "VALORANT");
        assert_eq!(readable_name("a--b__c.exe"), "a b c");
        assert_eq!(readable_name("-.exe"), "-.exe");
        assert_eq!(readable_name("é.exe"), "é");
    }

    #[test]
    fn a_game_is_listed_by_program_or_name() {
        let (exe, name) = (Some("RocketLeague.exe"), Some("Rocket League"));
        assert!(is_listed(&list(&["rocketleague.exe"]), exe, None));
        assert!(is_listed(&list(&["other.exe", "Rocket League"]), None, name));
        assert!(is_listed(&list(&["Grand Theft Auto V"]), Some("GTA5.exe"), Some("Grand Theft Auto V")));
        assert!(!is_listed(&list(&["other.exe"]), exe, name));
        assert!(!is_listed(&[], exe, name));
        assert!(!is_listed(&list(&["other.exe"]), None, None));
    }

    #[test]
    fn entries_match_loosely() {
        assert!(entry_matches("MinecraftLauncher.exe", "Minecraft 1.21"));
        assert!(entry_matches("my-game", "MyGame-Win64-Shipping.exe"));
        assert!(!entry_matches("OsuGame.exe", "osu"));
        assert!(!entry_matches("x", "xbox"));
        assert!(!entry_matches("", "anything"));
    }
}
