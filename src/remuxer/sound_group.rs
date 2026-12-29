//! Clips from before version 2.6 play their sound twice on an iPhone: the mix, and one of
//! the separate tracks with it. Those were alternatives to each other, but not to the mix.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::is_mix_track_name;
use super::mp4_boxes::{GROUP_AT, SOUND_GROUP};
use super::mp4_parse::{be16, box_extent, handler_name};

/// Puts the mix of such a clip into the group of its other sounds, which changes two
/// bytes of the file. False if there is nothing to do.
///
/// The file keeps its date: folders are sorted by it, and a project of the editor
/// knows by it that the clip is still the same.
pub fn group_sounds(path: &Path) -> io::Result<bool> {
    if lone_mix(&mut File::open(path)?)?.is_none() {
        return Ok(false);
    }
    // Looked for anew: by now the name may be that of another file.
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let Some(at) = lone_mix(&mut file)? else { return Ok(false) };
    let made = file.metadata()?.modified()?;
    file.seek(SeekFrom::Start(at))?;
    file.write_all(&SOUND_GROUP.to_be_bytes())?;
    let _ = file.set_modified(made);
    Ok(true)
}

/// Where the contents of a box are in the file.
struct Contents {
    tag: [u8; 4],
    from: u64,
    to: u64,
}

fn boxes_in(file: &mut File, from: u64, to: u64) -> io::Result<Vec<Contents>> {
    let (mut found, mut at) = (Vec::new(), from);
    while at < to {
        let head = read(file, at, 16)?;
        let Some((tag, header, size)) = box_extent(&head, to - at) else { break };
        found.push(Contents { tag, from: at + header, to: at + size });
        at += size;
    }
    Ok(found)
}

/// Up to `most` bytes, less at the end of the file.
fn read(file: &mut File, at: u64, most: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn first<'a>(boxes: &'a [Contents], tag: &[u8; 4]) -> Option<&'a Contents> {
    boxes.iter().find(|b| b.tag == *tag)
}

/// Where the group of the mix is written, if it is in none and other sounds are in one.
/// Only finds the mix of a clip of ours.
fn lone_mix(file: &mut File) -> io::Result<Option<u64>> {
    let len = file.metadata()?.len();
    let whole = boxes_in(file, 0, len)?;
    let Some(moov) = first(&whole, b"moov") else { return Ok(None) };
    let (mut mix, mut others) = (None, false);
    for track in boxes_in(file, moov.from, moov.to)?.iter().filter(|b| b.tag == *b"trak") {
        let inside = boxes_in(file, track.from, track.to)?;
        let (Some(tkhd), Some(mdia)) = (first(&inside, b"tkhd"), first(&inside, b"mdia")) else { continue };
        let media = boxes_in(file, mdia.from, mdia.to)?;
        let Some(hdlr) = first(&media, b"hdlr") else { continue };
        let (head, handler) = (read(file, tkhd.from, 84)?, read(file, hdlr.from, 64)?);
        // Ours all have the short kind of `tkhd`.
        let is_sound = head.first() == Some(&0) && handler.get(8..12) == Some(b"soun");
        match be16(&head, GROUP_AT) {
            Some(0) if is_sound && is_mix_track_name(&handler_name(&handler)) => mix = Some(tkhd.from + GROUP_AT as u64),
            Some(1..) if is_sound => others = true,
            _ => {}
        }
    }
    Ok(mix.filter(|_| others))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{recording, save};
    use super::super::{edit_mp4_lossless, ClipEditSpec, MIX_TRACK_NAME};
    use super::*;
    use crate::config::VideoCodec;
    use crate::test_dir::TestDir;
    use std::time::{Duration, SystemTime};

    /// As it was written before: the mix in no group.
    fn older(path: &Path) -> Vec<u8> {
        let mut bytes = std::fs::read(path).unwrap();
        let name = bytes.windows(MIX_TRACK_NAME.len()).rposition(|w| w == MIX_TRACK_NAME.as_bytes()).unwrap();
        let tkhd = bytes[..name].windows(4).rposition(|w| w == b"tkhd").unwrap();
        bytes[tkhd + 4 + GROUP_AT..][..2].copy_from_slice(&[0, 0]);
        std::fs::write(path, &bytes).unwrap();
        bytes
    }

    #[test]
    fn the_mix_of_older_clips_joins_the_other_sounds() {
        let dir = TestDir::new("sound-group");
        let (path, edited) = (dir.join("clip.mp4"), dir.join("edited.mp4"));
        save(&path, &recording(VideoCodec::H264), VideoCodec::H264, true);
        let new = std::fs::read(&path).unwrap();
        assert!(!group_sounds(&path).unwrap(), "a new one is right already");

        assert_ne!(older(&path), new);
        let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
        assert!(group_sounds(&path).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), new);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), long_ago);
        assert!(!group_sounds(&path).unwrap());

        // An edit of an older one is right as well.
        older(&path);
        edit_mp4_lossless(&path, &edited, &ClipEditSpec { start_secs: 0.0, end_secs: 100.0, ..Default::default() }).unwrap();
        assert!(!group_sounds(&edited).unwrap());
    }

    #[test]
    fn other_files_are_left_alone() {
        let dir = TestDir::new("sound-group-others");
        let path = dir.join("clip.mp4");
        save(&path, &recording(VideoCodec::H264), VideoCodec::H264, false);
        let alone = older(&path);
        assert!(!group_sounds(&path).unwrap(), "one sound has no others");
        assert_eq!(std::fs::read(&path).unwrap(), alone);

        let named = dir.join("named.mp4");
        save(&named, &recording(VideoCodec::H264), VideoCodec::H264, true);
        let mut bytes = older(&named);
        let name = bytes.windows(MIX_TRACK_NAME.len()).rposition(|w| w == MIX_TRACK_NAME.as_bytes()).unwrap();
        bytes[name] = b'X';
        std::fs::write(&named, &bytes).unwrap();
        assert!(!group_sounds(&named).unwrap(), "not a mix of ours");

        for broken in [&b"hello"[..], b"", &bytes[..bytes.len() - 200], &[0; 64]] {
            std::fs::write(&path, broken).unwrap();
            assert!(!group_sounds(&path).unwrap());
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
        assert!(group_sounds(&dir.join("none.mp4")).is_err());
    }
}
