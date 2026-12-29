//! What a report leaves out: the user name, what clips, screenshots and the
//! folders they are in are called, and the titles of windows.

use std::ops::Range;

use crate::config::AppConfig;
use crate::game_detector::is_our_name;

/// What comes after these is the name of a clip, a screenshot or a folder.
const NAMED: [&str; 9] = [
    "Saved clip: ",
    "Recording saved: ",
    "Renamed clip to ",
    "Saved edits to ",
    "Exported edited clip: ",
    "Edited clip saved: ",
    "Screenshot saved: ",
    "Moved to ",
    "clips moved to ",
];

/// Where a line has the name of a game: what is before it, and what after it.
const GAMES: [(&str, &str); 7] = [
    ("[game] closed ", ""),
    ("[event] Recording started: ", ""),
    ("[event] Stopping recording (", ")..."),
    ("[sound] ", ": default speakers, "),
    ("[sound] ", ": chosen speakers, "),
    // Before 2.6.
    ("[sound] ", ": device '"),
    ("[game] ", " is gone, so it is not pinned any more"),
];
const FOUND: &str = "[game] found ";
/// What a clip or recording of no game is of.
const DESKTOP: &str = "Desktop";
/// In place of the name of a game we do not know. That is what its window says,
/// and anything can stand in there.
pub(super) const TITLE: &str = "<title>";

/// Endings of files that people name. Their names and folders are left out
/// wherever they stand.
const FILES: [&str; 10] = [".mp4", ".mkv", ".mov", ".webm", ".avi", ".png", ".jpg", ".jpeg", ".mp3", ".wav"];

const HOME: &str = "%USERPROFILE%";

/// What this report leaves out wherever it stands.
pub(super) struct Private {
    /// The user folder and the user name.
    words: Vec<(String, &'static str)>,
    /// Every game with what it is called in the report, the longest first: one
    /// title can be the beginning of another.
    games: Vec<(String, String)>,
}

impl Private {
    /// `log`: all there is, as a game may have been found long before the part
    /// that is sent.
    pub(super) fn of(log: &str, config: &AppConfig) -> Self {
        let mut games = found_games(log);
        let listed = config.games.added.iter().chain(&config.games.ignored).chain(config.games.profiles.iter().map(|own| &own.game));
        for name in listed.filter(|name| !can_be_told(name)) {
            // As it is, and as it stands in the settings.
            let quoted = serde_json::to_string(name).unwrap_or_default();
            for name in [name, quoted.trim_matches('"')] {
                if !games.iter().any(|(game, _)| game == name) {
                    games.push((name.to_owned(), TITLE.to_owned()));
                }
            }
        }
        games.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        Self { words: words(), games }
    }

    /// What the report calls a game.
    fn called<'a>(&'a self, name: &'a str) -> &'a str {
        if name == DESKTOP || can_be_told(name) {
            return name;
        }
        self.games.iter().find(|(game, _)| game == name).map_or(TITLE, |(_, instead)| instead)
    }

    /// Takes it all out of a text, and with it the names of clips and files.
    pub(super) fn scrub(&self, log: &str) -> String {
        // The user name goes last: "Edi" is also in "Saved edits to", and the rest
        // is found by such words.
        let (homes, names): (Vec<_>, Vec<_>) = self.words.iter().partition(|(_, instead)| *instead == HOME);
        let replaced = |line: String, words: &[&(String, &str)]| words.iter().fold(line, |line, (word, instead)| replace_ignoring_case(&line, word, instead));
        // A very short title would also hit ordinary words. It is only left out
        // where a line names the game.
        let titles: Vec<_> = self.games.iter().filter(|(name, instead)| name != instead && name.chars().count() > 3).collect();
        let mut out = String::with_capacity(log.len());
        for whole in log.split_inclusive('\n') {
            let mut line = whole.trim_end_matches(['\r', '\n']).to_owned();
            let ending = &whole[line.len()..];
            if let Some(start) = name_in(&line) {
                line.truncate(start);
                line.push_str("<name>");
            }
            if let Some((place, _)) = game_in(&line) {
                let called = self.called(&line[place.clone()]).to_owned();
                line.replace_range(place, &called);
            }
            for (title, instead) in &titles {
                if line.contains(title) {
                    line = line.replace(title, instead);
                }
            }
            line = without_files(&replaced(without_device(line), &homes));
            out.push_str(&replaced(line, &names));
            out.push_str(ending);
        }
        out
    }
}

/// Whether a game with this name can be named: it is one we know, or a program.
pub(super) fn can_be_told(name: &str) -> bool {
    is_our_name(name, "") || name.to_ascii_lowercase().ends_with(".exe")
}

/// The user folder and the Windows user name of this PC.
fn words() -> Vec<(String, &'static str)> {
    let mut words = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(|h| h.to_string_lossy().into_owned()) {
        words.push((home.replace('/', "\\"), HOME));
        words.push((home.replace('\\', "/"), HOME));
    }
    if let Some(name) = std::env::var_os("USERNAME").map(|n| n.to_string_lossy().into_owned()) {
        // A very short name would also hit ordinary words.
        if name.chars().count() >= 3 {
            words.push((name, "<user>"));
        }
    }
    words
}

/// Where the name begins that ends this message or line.
fn name_in(line: &str) -> Option<usize> {
    NAMED.iter().find_map(|n| line.find(n).map(|at| at + n.len()))
}

/// What a message says before the name in it, if it has one.
pub fn without_name(message: &str) -> &str {
    name_in(message).map_or(message, |at| message[..at].trim_end())
}

/// Where the name of a game is in a line, and what follows it if the game was
/// found there: its program, or before 2.6 only the class of its window.
fn game_in(line: &str) -> Option<(Range<usize>, Option<&str>)> {
    const WINDOW: [&str; 2] = [" (full screen, window class ", " (in a window, window class "];
    if let Some(from) = line.find(FOUND).map(|at| at + FOUND.len()) {
        let found = &line[from..];
        let known = WINDOW.iter().find_map(|about| found.split_once(about)).and_then(|(game, _)| game.rsplit_once(": "));
        let older = || found.rsplit_once(" (").map(|(name, class)| (name, class.trim_end_matches(')')));
        return known.or_else(older).map(|(name, program)| (from..from + name.len(), Some(program)));
    }
    GAMES.iter().find_map(|(before, after)| {
        let from = line.find(before)? + before.len();
        let len = if after.is_empty() { line.len() - from } else { line[from..].rfind(after)? };
        Some((from..from + len, None))
    })
}

/// Every game that was found, with what a report calls it: its name if that is
/// from us or from its program, else the program.
fn found_games(log: &str) -> Vec<(String, String)> {
    let mut games: Vec<(String, String)> = Vec::new();
    for line in log.lines() {
        let Some((place, Some(program))) = game_in(line) else { continue };
        let name = &line[place];
        let called = match program {
            _ if is_our_name(name, program) => name,
            _ if can_be_told(program) => program,
            _ => TITLE,
        };
        match games.iter_mut().find(|(game, _)| game == name) {
            Some((_, known)) if known == TITLE => called.clone_into(known),
            Some(_) => {}
            None => games.push((name.to_owned(), called.to_owned())),
        }
    }
    games
}

/// Versions before 2.6 wrote down which speakers were chosen, and headphones
/// can have the name of their owner.
fn without_device(line: String) -> String {
    const BEFORE: &str = "device '";
    const AFTER: &str = "', separate tracks";
    let Some(from) = line.find(BEFORE).map(|at| at + BEFORE.len()) else { return line };
    match line[from..].find(AFTER) {
        Some(len) if &line[from..from + len] != "default" => format!("{}chosen{}", &line[..from], &line[from + len..]),
        _ => line,
    }
}

fn without_files(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((name_ends, ends)) = next_file(rest) {
        let (begins, instead) = file_in(&rest[..name_ends]);
        for part in [&rest[..begins], instead.as_str(), "<name>", &rest[name_ends..ends]] {
            out.push_str(part);
        }
        rest = &rest[ends..];
    }
    out.push_str(rest);
    out
}

/// Where the ending of the next file begins and ends.
fn next_file(text: &str) -> Option<(usize, usize)> {
    let small = text.to_ascii_lowercase();
    let ends = |end: usize| !small[end..].starts_with(char::is_alphanumeric);
    let of = |ending: &str| small.match_indices(ending).map(|(at, _)| (at, at + ending.len())).find(|(_, end)| ends(*end));
    FILES.iter().filter_map(|ending| of(ending)).min()
}

/// Where the file begins that `text` ends with, and what is shown of its path.
fn file_in(text: &str) -> (usize, String) {
    let stands_alone = |at: usize| !text[..at].ends_with(char::is_alphanumeric);
    let drive = text.match_indices(":\\").chain(text.match_indices(":/")).filter_map(|(at, _)| {
        let from = at.checked_sub(1).filter(|&from| text.as_bytes()[from].is_ascii_alphabetic())?;
        stands_alone(from).then(|| (from, format!("{}…\\", &text[from..at + 2])))
    });
    let home = text.rfind(HOME).map(|at| (at, format!("{HOME}\\…\\")));
    let server = text.match_indices("\\\\").filter(|(at, _)| text[..*at].chars().next_back().is_none_or(|c| c.is_whitespace() || "\"'(".contains(c)));
    let server = server.last().map(|(at, _)| (at, "\\\\…\\".to_owned()));
    if let Some(path) = drive.chain(home).chain(server).max_by_key(|(at, _)| *at) {
        return path;
    }
    // Only its name, which can have neither of these in it.
    let after = |sign: &str| text.rfind(sign).map(|at| at + sign.len());
    let message = text.find("] ").map(|at| at + 2);
    (after(": ").max(after("\"")).max(message).unwrap_or(0), String::new())
}

fn replace_ignoring_case(text: &str, word: &str, instead: &str) -> String {
    if word.is_empty() {
        return text.to_owned();
    }
    let (low_text, low_word) = (text.to_lowercase(), word.to_lowercase());
    // Lowercase can change lengths outside ASCII; then only exact matches.
    if low_text.len() != text.len() || low_word.len() != word.len() {
        return text.replace(word, instead);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in low_text.match_indices(&low_word) {
        if i < last || !text.is_char_boundary(i) || !text.is_char_boundary(i + word.len()) {
            continue;
        }
        out.push_str(&text[last..i]);
        out.push_str(instead);
        last = i + word.len();
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrub(log: &str, words: &[(String, &'static str)]) -> String {
        Private { words: words.to_vec(), games: found_games(log) }.scrub(log)
    }

    #[test]
    fn private_words_and_clip_names_are_taken_out() {
        let private = vec![(r"C:\Users\Marlo".to_owned(), HOME), ("marlo".to_owned(), "<user>")];
        let log = "2026-12-21 17:00:38 WARN  recorder [library] all clips are missing in c:\\users\\MARLO\\Desktop\\vid\n\
                   2026-12-21 17:00:39 INFO  recorder [event] Saved clip: marlo's ace on Bind\r\n\
                   2026-12-21 17:00:39 INFO  recorder [event] Saved edits to my 1v4\n\
                   2026-12-21 17:00:40 INFO  app      [start] Rewarp 2.1.2 app starting\n";
        let clean = scrub(log, &private);
        assert!(clean.contains("missing in %USERPROFILE%\\Desktop\\vid\n"), "{clean}");
        assert!(clean.contains("Saved clip: <name>\r\n") && clean.contains("Saved edits to <name>\n"), "{clean}");
        assert!(!clean.to_lowercase().contains("marlo"), "{clean}");
        assert!(clean.ends_with("app starting\n"));
    }

    /// "Edi" is in "edits", "Ren" in "Renamed", and "User" in the place that
    /// stands for the user folder.
    #[test]
    fn a_user_name_can_be_a_part_of_other_words() {
        for (user, line, clean) in [
            ("Edi", "[event] Saved edits to Edi and Alice", "[event] Saved <user>ts to <name>"),
            ("Ren", "[event] Renamed clip to ace of Alice", "[event] <user>amed clip to <name>"),
            ("Dev", "[sound] Valorant: device 'Alice's AirPods', separate tracks true", "[sound] Valorant: <user>ice 'chosen', separate tracks true"),
            ("User", r"[x] C:\Users\User\Videos\ace.mp4 is gone", r"[x] %<user>PROFILE%\…\<name>.mp4 is gone"),
        ] {
            let private = [(format!(r"C:\Users\{user}"), HOME), (user.to_owned(), "<user>")];
            assert_eq!(scrub(line, &private), clean);
        }
    }

    #[test]
    fn a_message_ends_before_a_name() {
        assert_eq!(without_name("Moved to Failed attempts with Alice"), "Moved to");
        assert_eq!(without_name("3 clips moved to Alice"), "3 clips moved to");
        assert_eq!(without_name("Could not compress: disk full"), "Could not compress: disk full");
    }

    #[test]
    fn titles_of_windows_are_left_out() {
        let log = "a [game] found Letter to Alice - Writer: writer.exe (full screen, window class Writer)\n\
                   a [game] closed Letter to Alice - Writer\n\
                   a [game] found Valorant: VALORANT-Win64-Shipping.exe (full screen, window class UnrealWindow)\n\
                   a [game] found My Tool: My_Tool-Win64.exe (in a window, window class x)\n\
                   a [game] found Old Game (UnityWndClass)\n\
                   a [game] closed Old Game\n\
                   a [game] closed Valorant\n";
        let clean = "a [game] found writer.exe: writer.exe (full screen, window class Writer)\n\
                     a [game] closed writer.exe\n\
                     a [game] found Valorant: VALORANT-Win64-Shipping.exe (full screen, window class UnrealWindow)\n\
                     a [game] found My Tool: My_Tool-Win64.exe (in a window, window class x)\n\
                     a [game] found <title> (UnityWndClass)\n\
                     a [game] closed <title>\n\
                     a [game] closed Valorant\n";
        assert_eq!(scrub(log, &[]), clean);
    }

    /// The part that is sent may begin after it was found, and some titles are
    /// so short that they are in other words as well.
    #[test]
    fn titles_are_left_out_wherever_a_line_names_the_game() {
        let found = "a [game] found Ann: chat.exe (in a window, window class x)\n\
                     a [game] found Quake: Quake.exe (in a window, window class x)\n\
                     a [game] found Diary of Alice (Writer)\n";
        let rest = |ann: &str, alice: &str, bob: &str| {
            format!(
                "a [event] Recording started: {ann}\n\
                 a [sound] {ann}: default speakers, separate tracks true\n\
                 a [event] Stopping recording ({ann})...\n\
                 a [game] closed {ann}\n\
                 a [sound] {alice}: chosen speakers, separate tracks true\n\
                 a [capture] {alice} is another size now\n\
                 a [game] {bob} is gone, so it is not pinned any more\n\
                 a [game] closed {bob}\n\
                 a [event] Announcement\n\
                 a [game] closed Quake\n\
                 a [event] Recording started: Desktop\n\
                 a [sound] Valorant: default speakers, separate tracks true\n"
            )
        };
        let log = rest("Ann", "Diary of Alice", "Bob");
        let private = Private::of(&format!("{found}{log}"), &AppConfig::default());
        // Nobody knows any more what Bob was.
        assert_eq!(private.scrub(&log), rest("chat.exe", TITLE, TITLE));
    }

    #[test]
    fn titles_in_the_settings_are_left_out_too() {
        use crate::config::{GameProfile, GameSettings};
        let profile = |game: &str| GameProfile { game: game.into(), ..Default::default() };
        let games = GameSettings {
            added: vec!["my_game.exe".into(), "Alice's tool".into()],
            profiles: vec![profile("Valorant"), profile(r#"Letter to "Alice" - Writer"#)],
            ..Default::default()
        };
        let config = AppConfig { games, ..Default::default() };
        let line = |a: &str, b: &str| format!(r#"[settings] "added":["my_game.exe","{a}"],"profiles":[{{"game":"Valorant"}},{{"game":"{b}"}}]"#);
        let log = line("Alice's tool", r#"Letter to \"Alice\" - Writer"#);
        assert_eq!(Private::of(&log, &config).scrub(&log), line(TITLE, TITLE));
        let sent = crate::report::settings(&config);
        assert!(!sent.contains("Alice") && sent.contains("my_game.exe") && sent.contains("Valorant"), "{sent}");
    }

    #[test]
    fn files_lose_their_names_and_folders() {
        for (line, clean) in [
            (
                r"[trim] 5.74-14.50 s of D:\Media\My Clips\ace on Bind.mp4 to D:\Media\My Clips\ace.on.Bind (2).MP4",
                r"[trim] 5.74-14.50 s of D:\…\<name>.mp4 to D:\…\<name>.MP4",
            ),
            (r"[library] not deleted (open or protected): %USERPROFILE%\Videos\a b.mp4.tmp", r"[library] not deleted (open or protected): %USERPROFILE%\…\<name>.mp4.tmp"),
            (r#"[x] "\\nas\video\Fortnite\win.mkv" is gone"#, r#"[x] "\\…\<name>.mkv" is gone"#),
            (r#"[x] cannot read "D:\\Media\\win.mkv""#, r#"[x] cannot read "D:\…\<name>.mkv""#),
            ("[x] It is saved, but not in the library: my best one (3).mp4", "[x] It is saved, but not in the library: <name>.mp4"),
            ("2026-12-21 17:00:38 WARN  app      [ui] squad wipe.png is broken", "2026-12-21 17:00:38 WARN  app      [ui] <name>.png is broken"),
            // Nothing private in these.
            ("[capture] H.264, .mp4x and 60.0 fps", "[capture] H.264, .mp4x and 60.0 fps"),
            (r"[clips] folder D:\Media at 12:30: fine", r"[clips] folder D:\Media at 12:30: fine"),
        ] {
            assert_eq!(scrub(line, &[]), clean);
        }
    }

    #[test]
    fn the_chosen_speakers_are_left_out() {
        let line = |name: &str| format!("[sound] Valorant: device '{name}', separate tracks true, 1920x1080");
        assert_eq!(scrub(&line("Marlo's AirPods"), &[]), line("chosen"));
        assert_eq!(scrub(&line("default"), &[]), line("default"));
    }
}
