//! Puts a file into the storage: a small one at once, a big one in parts, so
//! that a bad connection only costs one of them.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use super::sign::encode;
use super::storage::{tag, Problem, Size, Storage};

const PART: u64 = 16 * 1024 * 1024;
/// No storage takes more parts.
const MOST_PARTS: u64 = 10_000;
/// How many clips may have the same name.
const MOST_NAMES: u32 = 99;
/// Between the tries.
const WAITS: [Duration; 4] = if cfg!(test) { [Duration::from_millis(20); 4] } else { [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)] };

/// Hears how an upload goes.
pub trait Watch {
    /// So many bytes are there. False stops the upload.
    fn at(&mut self, bytes: u64) -> bool;

    /// It goes up in parts under this id, and nobody sees them until all are
    /// there. `None`: none of them are left.
    fn parts(&mut self, id: Option<&str>);
}

/// What a clip is to be called in the storage.
#[derive(Debug, PartialEq, Eq)]
pub enum Name {
    Free(String),
    /// It is there already.
    There(String),
}

impl Storage {
    /// `key`, or one with a number if another file has that name.
    pub fn name_for(&mut self, key: &str, size: u64) -> Result<Name, Problem> {
        let (stem, end) = key.rfind('.').filter(|dot| !key[*dot..].contains('/')).map_or((key, ""), |dot| key.split_at(dot));
        for number in 1..=MOST_NAMES {
            let name = if number == 1 { key.to_owned() } else { format!("{stem}_{number}{end}") };
            match self.size_of(&name)? {
                Size::Known(there) if there == size => return Ok(Name::There(name)),
                Size::Known(_) => {}
                Size::Nothing | Size::Secret => return Ok(Name::Free(name)),
            }
        }
        Err(Problem::Said("Too many files with this name".into()))
    }

    /// Replaces what has this name. Takes as long as it takes.
    pub fn upload(&mut self, file: &Path, key: &str, on: &mut dyn Watch) -> Result<(), Problem> {
        let mut file_now = File::open(file).map_err(|_| Problem::NoFile)?;
        let size = file_now.metadata().map_err(|_| Problem::NoFile)?.len();
        let kind = [("content-type", kind_of(file))];
        let each = part_size(size);
        let mut part = Vec::new();
        next_part(&mut file_now, each, &mut part)?;
        if (part.len() as u64) < each {
            return self.patiently(0, on, |storage, on| {
                storage.ask("PUT", key, "", &kind, &part, &mut |sent| on.at(sent as u64)).map(drop)
            });
        }

        let answer = self.patiently(0, on, |storage, _| storage.ask("POST", key, "uploads=", &kind, b"", &mut |_| true))?;
        let id = tag(&String::from_utf8_lossy(&answer.body), "UploadId").ok_or(Problem::NotStorage)?;
        on.parts(Some(&id));
        let result = self.in_parts(&mut file_now, each, part, key, &id, on);
        if result.is_ok() || self.call_off(key, &id).is_ok() {
            on.parts(None);
        }
        result
    }

    /// Takes away the parts of an upload that did not end.
    pub fn call_off(&mut self, key: &str, id: &str) -> Result<(), Problem> {
        match self.ask("DELETE", key, &format!("uploadId={}", encode(id, false)), &[], b"", &mut |_| true) {
            // Gone already.
            Err(Problem::Said(_) | Problem::NoBucket) => Ok(()),
            result => result.map(drop),
        }
    }

    fn in_parts(&mut self, file: &mut File, each: u64, mut part: Vec<u8>, key: &str, id: &str, on: &mut dyn Watch) -> Result<(), Problem> {
        let id = encode(id, false);
        let (mut list, mut number, mut there) = (String::new(), 0, 0);
        while !part.is_empty() {
            number += 1;
            let query = format!("partNumber={number}&uploadId={id}");
            let mark = self.patiently(there, on, |storage, on| {
                let answer = storage.ask("PUT", key, &query, &[], &part, &mut |sent| on.at(there + sent as u64))?;
                answer.header("etag").map(str::to_owned).ok_or(Problem::NotStorage)
            })?;
            let mark = mark.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            list += &format!("<Part><PartNumber>{number}</PartNumber><ETag>{mark}</ETag></Part>");
            there += part.len() as u64;
            next_part(file, each, &mut part)?;
        }
        let list = format!("<CompleteMultipartUpload xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{list}</CompleteMultipartUpload>");
        let query = format!("uploadId={id}");
        let kind = [("content-type", "application/xml")];
        let result = self.patiently(there, on, |storage, _| storage.ask("POST", key, &query, &kind, list.as_bytes(), &mut |_| true).map(drop));
        match result {
            // Its yes may have been lost on the way.
            Err(why) if self.size_of(key) != Ok(Size::Known(there)) => Err(why),
            _ => Ok(()),
        }
    }

    /// Tries again where that can help. `there`: how much of the file has
    /// arrived before.
    fn patiently<T>(&mut self, there: u64, on: &mut dyn Watch, mut attempt: impl FnMut(&mut Self, &mut dyn Watch) -> Result<T, Problem>) -> Result<T, Problem> {
        for wait in WAITS {
            match attempt(self, on) {
                Err(why) if why.passes() => {}
                result => return result,
            }
            let from = Instant::now();
            while from.elapsed() < wait {
                if !on.at(there) {
                    return Err(Problem::Stopped);
                }
                std::thread::sleep(wait.min(Duration::from_millis(100)));
            }
        }
        attempt(self, on)
    }
}

/// All parts but the last must have the same size.
fn part_size(size: u64) -> u64 {
    const MB: u64 = 1024 * 1024;
    // Some room, in case the file still grows.
    PART.max(size.div_ceil(MOST_PARTS - 1).next_multiple_of(MB))
}

/// Less than `each` only at the end of the file.
fn next_part(file: &mut File, each: u64, part: &mut Vec<u8>) -> Result<(), Problem> {
    part.clear();
    file.take(each).read_to_end(part).map(drop).map_err(|_| Problem::NoFile)
}

fn kind_of(file: &Path) -> &'static str {
    let end = file.extension().and_then(|end| end.to_str()).unwrap_or_default().to_ascii_lowercase();
    match end.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
