//! What a report leaves out: the user name, what clips, screenshots and the
//! folders they are in are called, and the titles of windows.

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

/// Endings of files that people name. Their names and folders are left out
/// wherever they stand.
const FILES: [&str; 10] = [".mp4", ".mkv", ".mov", ".webm", ".avi", ".png", ".jpg", ".jpeg", ".mp3", ".wav"];

const HOME: &str = "%USERPROFILE%";

/// The user folder and the Windows user name of this PC.
pub(super) fn words() -> Vec<(String, &'static str)> {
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

/// Takes out these words, clip names and everything else that is private.
pub(super) fn scrub(log: &str, private: &[(String, &str)]) -> String {
    let titles = titles(log);
    // The user name goes last: "Edi" is also in "Saved edits to", and the rest
    // is found by such words.
    let (homes, names): (Vec<_>, Vec<_>) = private.iter().partition(|(_, instead)| *instead == HOME);
    let replaced = |line: String, words: &[&(String, &str)]| words.iter().fold(line, |line, (word, instead)| replace_ignoring_case(&line, word, instead));
    let mut out = String::with_capacity(log.len());
    for whole in log.split_inclusive('\n') {
        let mut line = whole.trim_end_matches(['\r', '\n']).to_owned();
        let ending = &whole[line.len()..];
        if let Some(start) = name_in(&line) {
            line.truncate(start);
            line.push_str("<name>");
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

/// Games we do not know are called what their window says, and anything can
/// stand in there. With what is shown instead: the program.
fn titles(log: &str) -> Vec<(String, String)> {
    const WINDOW: [&str; 2] = [" (full screen, window class ", " (in a window, window class "];
    let mut titles = Vec::new();
    for (_, found) in log.lines().filter_map(|line| line.split_once("[game] found ")) {
        let known = WINDOW.iter().find_map(|about| found.split_once(about)).and_then(|(game, _)| game.rsplit_once(": "));
        // Before 2.6 only with the class of the window.
        let Some((name, program)) = known.or_else(|| found.rsplit_once(" (").map(|(name, class)| (name, class.trim_end_matches(')')))) else { continue };
        let instead = if program.to_ascii_lowercase().ends_with(".exe") { program } else { "<title>" };
        if name.chars().count() > 3 && !is_our_name(name, program) && !titles.iter().any(|(title, _)| title == name) {
            titles.push((name.to_owned(), instead.to_owned()));
        }
    }
    // One title can be the beginning of another.
    titles.sort_by_key(|(title, _)| std::cmp::Reverse(title.len()));
    titles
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
            ("Dev", "[sound] Quake: device 'Alice's AirPods', separate tracks true", "[sound] Quake: <user>ice 'chosen', separate tracks true"),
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
        let line = |name: &str| format!("[sound] Quake: device '{name}', separate tracks true, 1920x1080");
        assert_eq!(scrub(&line("Marlo's AirPods"), &[]), line("chosen"));
        assert_eq!(scrub(&line("default"), &[]), line("default"));
    }
}
