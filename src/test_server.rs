//! Tests only: a web server on this PC.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

/// Starts one and gives its port. `answer` gets the head of a request (its
/// first line and the headers) and what was sent with it; the answer is sent
/// as it is, and with `None` the connection ends.
pub fn start(mut answer: impl FnMut(&str, &[u8]) -> Option<Vec<u8>> + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for line in listener.incoming() {
            let mut line = line.unwrap();
            while let Some((head, body)) = request(&mut line) {
                match answer(&head, &body) {
                    Some(words) if line.write_all(&words).is_ok() => {}
                    _ => break,
                }
            }
        }
    });
    port
}

/// The next request; `None` when the connection has ended.
pub fn request(line: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let (mut all, mut part) = (Vec::new(), [0; 65_536]);
    let mut more = |all: &mut Vec<u8>| {
        let n = line.read(&mut part).unwrap_or(0);
        all.extend_from_slice(&part[..n]);
        n > 0
    };
    let end = loop {
        if let Some(end) = all.windows(4).position(|four| four == b"\r\n\r\n") {
            break end;
        }
        if !more(&mut all) {
            return None;
        }
    };
    let head = String::from_utf8(all[..end].to_vec()).unwrap();
    let size: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
    while all.len() < end + 4 + size {
        if !more(&mut all) {
            return None;
        }
    }
    Some((head, all.split_off(end + 4)))
}
