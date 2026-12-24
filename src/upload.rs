//! Uploads a clip or screenshot to pic.noxie.xyz and gives the link to it. Speaks the same
//! two calls as the page itself: one form for a small file, or numbered parts
//! for a large one. The file is read piece by piece, never as a whole.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use serde::Deserialize;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WinHttpWriteData, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_IPV6_FAST_FALLBACK,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::https::{handle, Fail, Server};

const HOST: &str = "pic.noxie.xyz";
/// The page cuts files at this size, as Cloudflare takes at most 100 MB at once.
const PART: u64 = 90 * 1024 * 1024;
const MOST: u64 = 5 * 1024 * 1024 * 1024;
/// Sent at once: small enough that "Stop" and the percentage feel immediate.
const PIECE: usize = 64 * 1024;
const LONGEST_ANSWER: usize = 64 * 1024;
const CONNECT_MS: i32 = 10_000;
const SEND_MS: i32 = 60_000;
/// The server puts the parts together before it answers.
const ANSWER_MS: i32 = 120_000;

pub const CANCELLED: &str = "Cancelled";

#[derive(Deserialize)]
struct Answer {
    url: Option<String>,
    error: Option<String>,
}

/// Uploads the file and gives its link. `progress` is in percent.
pub fn upload(file: &Path, progress: &AtomicU32, cancel: &AtomicBool) -> Result<String, String> {
    let server = Server { host: HOST, port: 443, flags: WINHTTP_FLAG_SECURE };
    upload_to(&server, file, PART, progress, cancel)
}

fn upload_to(server: &Server, file: &Path, part: u64, progress: &AtomicU32, cancel: &AtomicBool) -> Result<String, String> {
    let kind = mime(file).ok_or("This kind of file cannot be uploaded")?;
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut source = File::open(file).map_err(|e| e.to_string())?;
    let size = source.metadata().map_err(|e| e.to_string())?.len();
    if size == 0 {
        return Err("The file is empty".into());
    }
    if size > MOST {
        return Err("The file is larger than 5 GB".into());
    }

    let id = random_id()?;
    let boundary = format!("----clip{id}");
    let parts = size.div_ceil(part);
    let mut answer = None;
    for index in 0..parts {
        let start = index * part;
        let len = part.min(size - start);
        let (path, head) = if parts == 1 {
            ("/upload", file_field(&boundary, "file", &name, kind))
        } else {
            let mut head = String::new();
            for (field, value) in [("uploadId", id.clone()), ("index", index.to_string()), ("total", parts.to_string()), ("totalSize", size.to_string())] {
                head += &format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n");
            }
            ("/upload/chunk", head + &file_field(&boundary, "chunk", "chunk", "application/octet-stream"))
        };
        source.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let form = Form { boundary: &boundary, head, len };
        let sent = |here: u64| {
            // 100 only once the server has confirmed it.
            let percent = ((start + here) * 100 / size).min(99);
            progress.store(percent as u32, Ordering::Release);
        };
        answer = Some(post(server, path, &form, &mut source, &sent, cancel)?);
    }
    let url = answer.and_then(|a| a.url).ok_or("The server gave no link")?;
    if !url.starts_with("https://") || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("The server gave no usable link".into());
    }
    progress.store(100, Ordering::Release);
    Ok(url)
}

fn mime(file: &Path) -> Option<&'static str> {
    let ending = file.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ending.as_str() {
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    })
}

fn random_id() -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0_u8; 8];
    // SAFETY: fills exactly the bytes it is given.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn file_field(boundary: &str, field: &str, name: &str, kind: &str) -> String {
    // Nothing in the name may end the header early.
    let name: String = name.chars().map(|c| if c == '"' || c == '\\' || c.is_control() { '_' } else { c }).collect();
    format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {kind}\r\n\r\n")
}

struct Form<'a> {
    boundary: &'a str,
    /// Everything before the bytes of the file.
    head: String,
    /// How many bytes of the file follow.
    len: u64,
}

fn words(fail: windows::core::Error) -> String {
    format!("Network error: {}", Fail::from(fail))
}

fn post(
    server: &Server,
    path: &str,
    form: &Form,
    source: &mut impl Read,
    sent: &dyn Fn(u64),
    cancel: &AtomicBool,
) -> Result<Answer, String> {
    let tail = format!("\r\n--{}--\r\n", form.boundary);
    let total = u32::try_from(form.head.len() as u64 + form.len + tail.len() as u64).map_err(|_| "Too big to send")?;
    let headers: Vec<u16> = format!("Content-Type: multipart/form-data; boundary={}", form.boundary).encode_utf16().collect();
    // SAFETY: the handles are checked, and closed in the opposite order they
    // are made in; strings and buffers outlive the calls that use them.
    unsafe {
        let session = WinHttpOpen(w!("clip-uploader"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        let session = handle(session).map_err(|e| e.to_string())?;
        let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_IPV6_FAST_FALLBACK, Some(&1_u32.to_ne_bytes()));
        WinHttpSetTimeouts(session.0, CONNECT_MS, CONNECT_MS, SEND_MS, ANSWER_MS).map_err(words)?;
        let connection = handle(WinHttpConnect(session.0, &HSTRING::from(server.host), server.port, 0)).map_err(|e| e.to_string())?;
        let request = WinHttpOpenRequest(
            connection.0,
            w!("POST"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            server.flags,
        );
        let request = handle(request).map_err(|e| e.to_string())?;
        // The clip goes to this server and nowhere else.
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_REDIRECTS.to_ne_bytes())).map_err(words)?;
        WinHttpSendRequest(request.0, Some(&headers), None, 0, total, 0).map_err(words)?;

        let write = |mut bytes: &[u8]| -> Result<(), String> {
            while !bytes.is_empty() {
                let mut written = 0_u32;
                WinHttpWriteData(request.0, Some(bytes.as_ptr().cast()), bytes.len() as u32, &mut written).map_err(words)?;
                if written == 0 {
                    return Err("The connection was lost".into());
                }
                bytes = &bytes[written as usize..];
            }
            Ok(())
        };
        write(form.head.as_bytes())?;
        let mut buffer = vec![0_u8; PIECE];
        let mut here = 0_u64;
        while here < form.len {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let want = (form.len - here).min(PIECE as u64) as usize;
            source.read_exact(&mut buffer[..want]).map_err(|e| e.to_string())?;
            write(&buffer[..want])?;
            here += want as u64;
            sent(here);
        }
        write(tail.as_bytes())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(words)?;

        let (mut status, mut len) = (0_u32, std::mem::size_of::<u32>() as u32);
        let to = Some(std::ptr::from_mut(&mut status).cast());
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, what, PCWSTR::null(), to, &mut len, std::ptr::null_mut()).map_err(words)?;
        let mut body = Vec::new();
        loop {
            let mut read = 0_u32;
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), PIECE as u32, &mut read).map_err(words)?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > LONGEST_ANSWER {
                return Err("The answer is too big".into());
            }
        }
        let answer: Option<Answer> = serde_json::from_slice(&body).ok();
        if status != 200 {
            return Err(answer.and_then(|a| a.error).unwrap_or_else(|| format!("The server answered {status}")));
        }
        answer.ok_or_else(|| "The server gave an unexpected answer".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread::JoinHandle;
    use windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS;

    /// A server on this PC that gives these answers, one per request, and
    /// returns what it was sent.
    fn serve(answers: Vec<(u32, &'static str)>) -> (u16, JoinHandle<Vec<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            answers
                .into_iter()
                .map(|(status, body)| {
                    let (mut line, _) = listener.accept().unwrap();
                    let mut asked = Vec::new();
                    let mut part = [0; 4096];
                    while !asked.ends_with(b"--\r\n") {
                        let n = line.read(&mut part).unwrap();
                        assert!(n > 0, "ended early");
                        asked.extend_from_slice(&part[..n]);
                    }
                    let len = body.len();
                    write!(line, "HTTP/1.1 {status} X\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}").unwrap();
                    asked
                })
                .collect()
        });
        (port, server)
    }

    fn send(answers: Vec<(u32, &'static str)>, part: u64) -> (Result<String, String>, Vec<String>, u32) {
        let dir = TestDir::new("upload");
        let file = dir.join("My clip.mp4");
        std::fs::write(&file, b"0123456789").unwrap();
        let (port, server) = serve(answers);
        let here = Server { host: "127.0.0.1", port, flags: WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let progress = AtomicU32::new(0);
        let result = upload_to(&here, &file, part, &progress, &AtomicBool::new(false));
        let asked = server.join().unwrap().into_iter().map(|a| String::from_utf8(a).unwrap()).collect();
        (result, asked, progress.into_inner())
    }

    #[test]
    fn a_small_clip_goes_in_one_form() {
        let (result, asked, progress) = send(vec![(200, r#"{"url":"https://pic.noxie.xyz/a","raw":"x"}"#)], 100);
        assert_eq!(result.as_deref(), Ok("https://pic.noxie.xyz/a"));
        assert_eq!(progress, 100);
        assert!(asked[0].starts_with("POST /upload HTTP/1.1"), "{}", asked[0]);
        assert!(asked[0].contains("name=\"file\"; filename=\"My clip.mp4\"\r\nContent-Type: video/mp4\r\n\r\n0123456789\r\n--"));
    }

    #[test]
    fn a_large_clip_goes_in_numbered_parts() {
        let ok = r#"{"ok":true}"#;
        let (result, asked, _) = send(vec![(200, ok), (200, ok), (200, r#"{"url":"https://pic.noxie.xyz/b"}"#)], 4);
        assert_eq!(result.as_deref(), Ok("https://pic.noxie.xyz/b"));
        for (i, bytes) in ["0123", "4567", "89"].iter().enumerate() {
            assert!(asked[i].starts_with("POST /upload/chunk HTTP/1.1"));
            assert!(asked[i].contains(&format!("name=\"index\"\r\n\r\n{i}\r\n")));
            assert!(asked[i].contains("name=\"total\"\r\n\r\n3\r\n"));
            assert!(asked[i].contains("name=\"totalSize\"\r\n\r\n10\r\n"));
            assert!(asked[i].contains(&format!("application/octet-stream\r\n\r\n{bytes}\r\n--")));
        }
    }

    #[test]
    fn what_the_server_says_is_passed_on() {
        assert_eq!(send(vec![(413, r#"{"error":"Too large"}"#)], 100).0, Err("Too large".into()));
        assert_eq!(send(vec![(502, "<html>")], 100).0, Err("The server answered 502".into()));
        assert!(send(vec![(200, r#"{"url":"javascript:x"}"#)], 100).0.is_err());
    }

    #[test]
    fn screenshots_are_sent_as_pictures() {
        assert_eq!(mime(Path::new("a.PNG")), Some("image/png"));
        assert_eq!(mime(Path::new("a.jpg")), Some("image/jpeg"));
    }

    #[test]
    fn other_files_are_not_sent() {
        let never = Server { host: "127.0.0.1", port: 1, flags: WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let result = upload_to(&never, Path::new("clip.mkv"), PART, &AtomicU32::new(0), &AtomicBool::new(false));
        assert_eq!(result, Err("This kind of file cannot be uploaded".into()));
    }
}
