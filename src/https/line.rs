//! One server that is asked several things over the same connection. Sends a
//! lot in small pieces, and hands back the whole answer, also when it is a no.

use windows::Win32::Networking::WinHttp::{
    WinHttpWriteData, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES,
    WINHTTP_FLAG_ESCAPE_DISABLE, WINHTTP_FLAG_ESCAPE_DISABLE_QUERY, WINHTTP_QUERY_RAW_HEADERS_CRLF,
};

use super::*;

/// Sent at once: enough for a fast line, and little enough to be stopped soon.
const PIECE: usize = 64 * 1024;
const LOOK_UP_MS: i32 = 20_000;
const SEND_MS: i32 = 60_000;
/// A server may take its time to put a big file together.
const ANSWER_MS: i32 = 120_000;

pub struct Ask<'a> {
    pub verb: &'a str,
    /// With the query. Sent exactly like this.
    pub path: &'a str,
    /// Lines such as `Accept: text/plain`.
    pub headers: &'a str,
    pub body: &'a [u8],
}

#[derive(Debug, Default)]
pub struct Answer {
    pub status: u32,
    pub headers: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn is_fine(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.headers.lines().filter_map(|line| line.split_once(':'));
        lines.find(|(one, _)| one.trim().eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
    }
}

pub struct Line {
    // Closed in this order.
    connection: Handle,
    _session: Handle,
    flags: WINHTTP_OPEN_REQUEST_FLAGS,
}

impl Line {
    /// Does not connect yet. `secure`: https. `near`: in one's own network,
    /// where no proxy is needed.
    pub fn to(host: &str, port: u16, secure: bool, near: bool) -> Result<Self, Fail> {
        let way = if near { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
        // SAFETY: the handles are checked, and the strings outlive the calls.
        unsafe {
            let session = handle(WinHttpOpen(w!("Rewarp"), way, PCWSTR::null(), PCWSTR::null(), 0))?;
            let on = 1_u32.to_ne_bytes();
            let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_IPV6_FAST_FALLBACK, Some(&on));
            WinHttpSetTimeouts(session.0, LOOK_UP_MS, CONNECT_MS, SEND_MS, ANSWER_MS)?;
            let connection = handle(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
            let plain = WINHTTP_FLAG_ESCAPE_DISABLE.0 | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY.0;
            let flags = WINHTTP_OPEN_REQUEST_FLAGS(plain | if secure { WINHTTP_FLAG_SECURE.0 } else { 0 });
            Ok(Self { connection, _session: session, flags })
        }
    }

    /// `sent` hears how much of the body has gone, and says whether to go on.
    /// Whatever the server says is an answer; it is never followed elsewhere.
    pub fn ask(&self, what: &Ask, sent: &mut dyn FnMut(usize) -> bool) -> Result<Answer, Fail> {
        let size = u32::try_from(what.body.len()).map_err(|_| Fail::Other("Too big to send".into()))?;
        let headers: Vec<u16> = what.headers.encode_utf16().collect();
        let not_by_itself = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        // SAFETY: the handles are checked and open; strings and buffers outlive
        // the calls that use them.
        unsafe {
            let request = handle(WinHttpOpenRequest(
                self.connection.0,
                &HSTRING::from(what.verb),
                &HSTRING::from(what.path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                self.flags,
            ))?;
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&not_by_itself.to_ne_bytes()))?;
            let headers = (!headers.is_empty()).then_some(headers.as_slice());
            WinHttpSendRequest(request.0, headers, None, 0, size, 0)?;
            let mut gone = 0;
            for piece in what.body.chunks(PIECE) {
                if !sent(gone) {
                    return Err(Fail::Stopped);
                }
                let mut wrote = 0;
                WinHttpWriteData(request.0, Some(piece.as_ptr().cast()), piece.len() as u32, &mut wrote)?;
                if wrote as usize != piece.len() {
                    return Err(Fail::Other("The connection was lost".into()));
                }
                gone += piece.len();
            }
            if !sent(gone) {
                return Err(Fail::Stopped);
            }
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            let headers = headers_of(&request)?;
            let status = status_in(&headers).ok_or_else(|| Fail::Other("Not a web server".into()))?;
            Ok(Answer { status, headers, body: body_of(&request)? })
        }
    }
}

/// All lines, the first one with the status.
unsafe fn headers_of(request: &Handle) -> Result<String, Fail> {
    let ask = |to: Option<*mut c_void>, len: &mut u32| {
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, PCWSTR::null(), to, len, std::ptr::null_mut())
    };
    // Fails, but says how long they are.
    let mut bytes = 0;
    let _ = ask(None, &mut bytes);
    let mut text = vec![0_u16; bytes as usize / 2 + 1];
    ask(Some(text.as_mut_ptr().cast()), &mut bytes)?;
    Ok(String::from_utf16_lossy(&text[..bytes as usize / 2]))
}

/// From the first line, like `HTTP/1.1 200 OK`.
fn status_in(headers: &str) -> Option<u32> {
    headers.lines().next()?.split_whitespace().nth(1)?.parse().ok()
}

unsafe fn body_of(request: &Handle) -> Result<Vec<u8>, Fail> {
    let mut body = Vec::new();
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        let mut read = 0;
        WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), CHUNK as u32, &mut read)?;
        if read == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&buffer[..read as usize]);
        if body.len() > MOST_IN_MEMORY {
            return Err(Fail::Other("The answer is too big".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::request;
    use std::io::Read;
    use std::net::TcpListener;

    #[test]
    fn several_things_go_over_one_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut line, _) = listener.accept().unwrap();
            let (head, body) = request(&mut line).unwrap();
            assert!(head.starts_with("PUT /a%20b/%2Bc?partNumber=1&uploadId=x%2F HTTP/1.1\r\n"), "{head}");
            assert!(head.contains("\r\nX-Test: yes"), "{head}");
            assert!(body.len() == 200_000 && body.iter().all(|b| *b == 7));
            line.write_all(b"HTTP/1.1 200 OK\r\nETag: \"abc\"\r\nContent-Length: 0\r\n\r\n").unwrap();
            // The same connection.
            let (head, body) = request(&mut line).unwrap();
            assert!(head.starts_with("DELETE /gone HTTP/1.1\r\n") && body.is_empty(), "{head}");
            line.write_all(b"HTTP/1.1 301 Moved\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 6\r\n\r\n<Code>").unwrap();
        });
        let line = Line::to("127.0.0.1", port, false, true).unwrap();
        let mut heard = Vec::new();
        let big = vec![7; 200_000];
        let put = Ask { verb: "PUT", path: "/a%20b/%2Bc?partNumber=1&uploadId=x%2F", headers: "X-Test: yes", body: &big };
        let answer = line.ask(&put, &mut |gone| { heard.push(gone); true }).unwrap();
        assert!(answer.is_fine());
        assert_eq!((answer.status, answer.header("etag"), answer.header("nothing")), (200, Some("\"abc\""), None));
        assert_eq!(heard, [0, 65_536, 131_072, 196_608, 200_000]);

        let answer = line.ask(&Ask { verb: "DELETE", path: "/gone", headers: "", body: b"" }, &mut |_| true).unwrap();
        assert!(!answer.is_fine());
        assert_eq!((answer.status, answer.body.as_slice()), (301, b"<Code>".as_slice()));
        server.join().unwrap();
    }

    #[test]
    fn it_can_be_stopped_on_the_way() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut line, _) = listener.accept().unwrap();
            let mut all = 0;
            while let Ok(n @ 1..) = line.read(&mut [0; 4096]) {
                all += n;
            }
            all
        });
        let line = Line::to("127.0.0.1", port, false, true).unwrap();
        let big = vec![7; 300_000];
        let answer = line.ask(&Ask { verb: "PUT", path: "/x", headers: "", body: &big }, &mut |gone| gone < 100_000);
        assert_eq!(answer.unwrap_err(), Fail::Stopped);
        drop(line);
        assert!(server.join().unwrap() < 200_000);
    }

    #[test]
    fn nobody_there() {
        // Nothing listens on this one.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let line = Line::to("127.0.0.1", port, false, true).unwrap();
        let answer = line.ask(&Ask { verb: "GET", path: "/", headers: "", body: b"" }, &mut |_| true);
        assert!(matches!(answer, Err(Fail::Windows(12029))), "{answer:?}");
    }
}
