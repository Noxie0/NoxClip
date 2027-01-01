//! Shows the game that NoxClip clips as the user's Discord status, over Discord's
//! local pipe.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows::Win32::System::Pipes::{
    PeekNamedPipe, SetNamedPipeHandleState, PIPE_NOWAIT, PIPE_READMODE_BYTE,
};

const PIPE_PREFIX: &str = r"\\.\pipe\discord-ipc-";
const PIPE_COUNT: u32 = 10;

const KIND_HELLO: u32 = 0;
const KIND_MESSAGE: u32 = 1;

const MAX_WAIT: Duration = Duration::from_millis(1500);
const LOOK_EVERY: Duration = Duration::from_millis(10);
const MAX_ANSWER: usize = 256 * 1024;
/// Discord refuses the whole status if one text is longer.
const MAX_TEXT: usize = 128;

/// The name of the picture in our application at Discord.
const PICTURE: &str = "logo";
const PICTURE_TEXT: &str = "NoxClip";

/// What the status says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub title: String,
    pub details: String,
    pub state: &'static str,
    /// Unix seconds; Discord counts up from here.
    pub since: i64,
}

impl Activity {
    /// Nothing without a game: the recorder runs all day.
    pub fn of(game: Option<&str>, replay_on: bool, since: i64) -> Option<Self> {
        let game = game
            .map(str::trim)
            .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("desktop"))?;
        let state = if replay_on {
            "Instant replay on"
        } else {
            "Instant replay paused"
        };
        Some(Self {
            title: format!("{game} with NoxClip"),
            details: format!("Clipping {game}"),
            state,
            since,
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "name": shorten(&self.title),
            "details": shorten(&self.details),
            "state": self.state,
            "status_display_type": 0,
            "timestamps": { "start": self.since },
            "assets": { "large_image": PICTURE, "large_text": PICTURE_TEXT },
        })
    }
}

/// The connection to Discord, if there is one.
#[derive(Default)]
pub struct DiscordRpcClient {
    link: Option<Link>,
    sent: u64,
    /// The last trouble in the log. We try again every few seconds, and the
    /// same line each time would fill it.
    logged: Option<String>,
}

impl DiscordRpcClient {
    pub fn is_connected_to(&self, app_id: &str) -> bool {
        self.link.as_ref().is_some_and(|link| link.app_id == app_id)
    }

    /// Sets the status, connecting first if needed. True if Discord took it.
    pub fn show(&mut self, app_id: &str, activity: &Activity) -> bool {
        self.show_on(PIPE_PREFIX, app_id, activity)
    }

    /// Removes the status and closes the connection.
    pub fn clear(&mut self) {
        if self.link.is_some() {
            self.set_activity(None);
            self.link = None;
        }
    }

    fn show_on(&mut self, pipe_prefix: &str, app_id: &str, activity: &Activity) -> bool {
        if !self.is_connected_to(app_id) {
            self.link = None;
            match Link::open(pipe_prefix, app_id) {
                Ok(link) => self.link = Some(link),
                Err(error) => self.log_trouble("cannot connect", &error),
            }
        }
        self.set_activity(Some(activity))
    }

    fn set_activity(&mut self, activity: Option<&Activity>) -> bool {
        let Some(link) = self.link.as_mut() else {
            return false;
        };
        self.sent += 1;
        let mut args = json!({ "pid": std::process::id() });
        if let Some(activity) = activity {
            args["activity"] = activity.to_json();
        }
        let message = json!({
            "cmd": "SET_ACTIVITY",
            "args": args,
            "nonce": format!("rewarp-{}", self.sent),
        });
        let answer = link.ask(KIND_MESSAGE, &message);
        let accepted = answer.as_ref().is_ok_and(Answer::accepted);
        if accepted {
            self.logged = None;
        } else {
            self.link = None;
        }
        if let Err(error) = answer {
            self.log_trouble("status not sent", &error);
        }
        accepted
    }

    /// Says nothing when Discord is not running, or refused us: that is in the
    /// log already.
    fn log_trouble(&mut self, what: &str, error: &io::Error) {
        if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) {
            return;
        }
        let text = format!("{what}: {error}");
        if self.logged.as_ref() != Some(&text) {
            crate::log::warn("discord", &text);
            self.logged = Some(text);
        }
    }
}

struct Link {
    app_id: String,
    pipe: File,
}

impl Link {
    /// Greets the first Discord that answers. One that refuses the app id ends
    /// the search: the others would refuse it as well. `NotFound` means that no
    /// Discord is running.
    fn open(pipe_prefix: &str, app_id: &str) -> io::Result<Self> {
        let mut trouble = io::Error::from(ErrorKind::NotFound);
        for number in 0..PIPE_COUNT {
            let pipe = match open_pipe(&format!("{pipe_prefix}{number}")) {
                Ok(pipe) => pipe,
                Err(error) => {
                    if error.kind() != ErrorKind::NotFound {
                        trouble = error;
                    }
                    continue;
                }
            };
            let mut link = Self {
                app_id: app_id.to_owned(),
                pipe,
            };
            let hello = json!({ "v": 1, "client_id": app_id });
            match link.ask(KIND_HELLO, &hello) {
                Ok(answer) if answer.accepted() => return Ok(link),
                Ok(_) => return Err(ErrorKind::ConnectionRefused.into()),
                Err(error) => trouble = error,
            }
        }
        Err(trouble)
    }

    fn ask(&mut self, kind: u32, message: &Value) -> io::Result<Answer> {
        let bytes = frame(kind, &message.to_string()).ok_or(ErrorKind::InvalidInput)?;
        self.send(&bytes)?;
        self.receive()
    }

    /// The pipe does not block, so a full one takes only a part or nothing.
    fn send(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        let until = Instant::now() + MAX_WAIT;
        while !bytes.is_empty() {
            match self.pipe.write(bytes)? {
                0 if Instant::now() >= until => return Err(ErrorKind::TimedOut.into()),
                0 => std::thread::sleep(LOOK_EVERY),
                written => bytes = bytes.get(written..).unwrap_or_default(),
            }
        }
        Ok(())
    }

    fn receive(&mut self) -> io::Result<Answer> {
        let mut head = [0u8; 8];
        self.read_all(&mut head)?;
        let [k0, k1, k2, k3, l0, l1, l2, l3] = head;
        let kind = u32::from_le_bytes([k0, k1, k2, k3]);
        let length = u32::from_le_bytes([l0, l1, l2, l3]) as usize;
        if length > MAX_ANSWER {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut body = vec![0u8; length];
        self.read_all(&mut body)?;
        Ok(Answer {
            kind,
            text: String::from_utf8_lossy(&body).into_owned(),
        })
    }

    /// Reads in pieces, since an answer may be larger than the pipe's buffer.
    fn read_all(&mut self, into: &mut [u8]) -> io::Result<()> {
        let until = Instant::now() + MAX_WAIT;
        let mut filled = 0;
        while filled < into.len() {
            if self.waiting_bytes()? == 0 {
                if Instant::now() >= until {
                    return Err(ErrorKind::TimedOut.into());
                }
                std::thread::sleep(LOOK_EVERY);
                continue;
            }
            match self.pipe.read(into.get_mut(filled..).unwrap_or_default())? {
                0 => return Err(ErrorKind::UnexpectedEof.into()),
                count => filled += count,
            }
        }
        Ok(())
    }

    fn waiting_bytes(&self) -> io::Result<u32> {
        let mut waiting = 0u32;
        // SAFETY: the handle lives as long as `self.pipe`.
        unsafe { PeekNamedPipe(raw(&self.pipe), None, 0, None, Some(&mut waiting), None) }
            .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(waiting)
    }
}

struct Answer {
    kind: u32,
    text: String,
}

impl Answer {
    fn accepted(&self) -> bool {
        let json = serde_json::from_str::<Value>(&self.text).unwrap_or_default();
        let accepted = self.kind == KIND_MESSAGE && json.is_object() && json["evt"] != "ERROR";
        if !accepted {
            // The rest of it is another one every time.
            let why = json["data"]["message"].as_str().or(json["message"].as_str()).unwrap_or("it does not say why");
            crate::log::warn_once("discord", &format!("the status was refused ({}): {why}", self.kind));
        }
        accepted
    }
}

fn open_pipe(path: &str) -> io::Result<File> {
    // Whoever owns the pipe may learn who we are, but not act as us.
    let pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(path)?;
    let mode = PIPE_READMODE_BYTE | PIPE_NOWAIT;
    // SAFETY: valid handle, and `mode` outlives the call.
    unsafe { SetNamedPipeHandleState(raw(&pipe), Some(&mode), None, None) }
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(pipe)
}

fn raw(pipe: &File) -> HANDLE {
    HANDLE(pipe.as_raw_handle())
}

fn frame(kind: u32, json: &str) -> Option<Vec<u8>> {
    let length = u32::try_from(json.len()).ok()?;
    let mut bytes = Vec::with_capacity(8 + json.len());
    bytes.extend_from_slice(&kind.to_le_bytes());
    bytes.extend_from_slice(&length.to_le_bytes());
    bytes.extend_from_slice(json.as_bytes());
    Some(bytes)
}

fn shorten(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE};

    fn hades() -> Activity {
        Activity::of(Some("Hades"), true, 7).unwrap()
    }

    #[test]
    fn texts_name_the_game() {
        let playing = hades();
        assert_eq!(playing.title, "Hades with NoxClip");
        assert_eq!(playing.details, "Clipping Hades");
        assert_eq!(playing.state, "Instant replay on");
        assert_eq!(playing.since, 7);
        assert_eq!(Activity::of(Some("Hades"), false, 7).unwrap().state, "Instant replay paused");
    }

    #[test]
    fn without_a_game_there_is_no_status() {
        for nothing in [None, Some(""), Some("Desktop")] {
            assert_eq!(Activity::of(nothing, true, 0), None);
        }
    }

    #[test]
    fn status_has_our_picture_and_no_links() {
        let json = hades().to_json();
        assert_eq!(json["assets"], json!({ "large_image": "logo", "large_text": "NoxClip" }));
        assert_eq!(json["timestamps"]["start"], 7);
        assert_eq!(json["name"], "Hades with NoxClip");
        assert!(!json.to_string().contains("http"));
    }

    #[test]
    fn long_names_are_cut() {
        let json = Activity::of(Some(&"ä".repeat(300)), true, 0).unwrap().to_json();
        assert_eq!(json["details"].as_str().unwrap().chars().count(), 128);
    }

    #[test]
    fn frame_has_kind_and_length_in_front() {
        assert_eq!(
            frame(1, "{}").unwrap(),
            [1, 0, 0, 0, 2, 0, 0, 0, 0x7B, 0x7D]
        );
    }

    /// Plays Discord on pipe 0 of its own prefix: answers each message with the
    /// next of `answers`, then hangs up. Returns the messages it got.
    fn fake_discord(
        prefix: &str,
        answers: Vec<(u32, &'static str)>,
    ) -> std::thread::JoinHandle<Vec<Value>> {
        use std::os::windows::io::FromRawHandle;
        let name = HSTRING::from(format!("{prefix}0"));
        let handle = unsafe {
            CreateNamedPipeW(
                &name,
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE,
                1,
                4096,
                4096,
                0,
                None,
            )
        };
        assert!(!handle.is_invalid());
        let mut pipe = unsafe { File::from_raw_handle(handle.0) };
        std::thread::spawn(move || {
            let _ = unsafe { ConnectNamedPipe(raw(&pipe), None) };
            let mut got = Vec::new();
            for (kind, text) in answers {
                let mut head = [0u8; 8];
                pipe.read_exact(&mut head).unwrap();
                let length = u32::from_le_bytes(head[4..].try_into().unwrap());
                let mut body = vec![0u8; length as usize];
                pipe.read_exact(&mut body).unwrap();
                got.push(serde_json::from_slice(&body).unwrap());
                pipe.write_all(&frame(kind, text).unwrap()).unwrap();
            }
            // Stay until the client leaves, so it can read the last answer.
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
            got
        })
    }

    fn test_prefix(name: &str) -> String {
        format!(r"\\.\pipe\rewarp-test-{}-{name}-", std::process::id())
    }

    #[test]
    fn greets_shows_and_clears() {
        let prefix = test_prefix("ok");
        let discord = fake_discord(
            &prefix,
            vec![(1, r#"{"evt":"READY"}"#), (1, "{}"), (1, "{}")],
        );
        let mut client = DiscordRpcClient::default();
        assert!(client.show_on(&prefix, "42", &hades()));
        assert!(client.is_connected_to("42"));
        assert!(!client.is_connected_to("43"));
        client.clear();
        assert!(!client.is_connected_to("42"));
        let got = discord.join().unwrap();
        assert_eq!(got[0], json!({ "v": 1, "client_id": "42" }));
        assert_eq!(got[1]["cmd"], "SET_ACTIVITY");
        assert_eq!(got[1]["nonce"], "rewarp-1");
        assert_eq!(got[2]["nonce"], "rewarp-2");
        assert!(got[2]["args"].get("activity").is_none());
    }

    #[test]
    fn refusal_closes_the_connection() {
        let prefix = test_prefix("no");
        let discord = fake_discord(&prefix, vec![(1, "{}"), (1, r#"{"evt":"ERROR"}"#)]);
        let mut client = DiscordRpcClient::default();
        assert!(!client.show_on(&prefix, "42", &hades()));
        assert!(!client.is_connected_to("42"));
        discord.join().unwrap();
    }

    #[test]
    fn a_silent_discord_does_not_hang_us() {
        let prefix = test_prefix("mute");
        let discord = fake_discord(&prefix, Vec::new());
        let start = Instant::now();
        let mut client = DiscordRpcClient::default();
        assert!(!client.show_on(&prefix, "42", &hades()));
        assert!(start.elapsed() >= MAX_WAIT);
        assert!(start.elapsed() < Duration::from_secs(4));
        assert!(client.logged.is_some(), "the log says why there is no status");
        discord.join().unwrap();
    }

    #[test]
    fn no_discord_is_no_trouble() {
        let mut client = DiscordRpcClient::default();
        assert!(!client.show_on(&test_prefix("none"), "42", &hades()));
        assert_eq!(client.logged, None);
    }

    #[test]
    #[ignore = "needs a running Discord; greets it and shows nothing"]
    fn live_discord_answers() {
        assert!(Link::open(PIPE_PREFIX, crate::config::DEFAULT_DISCORD_APP_ID).is_ok());
    }
}
