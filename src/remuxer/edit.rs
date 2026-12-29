//! Trims, cuts and mutes clips. Pictures are copied as they are, except for the few between the
//! beginning of a piece and the next key frame. Sound is encoded again only where its loudness
//! changes. The result is always an MP4.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::aac::{AacEncoder, BEST_BYTES_PER_SEC};
use super::decoder_setup::{KeyHead, Setup};
use super::edit_sound::{shown_name, Silence, SoundCopy, SoundPlan, NO_SILENCE};
use super::mp4_boxes::{build_aac_stsd, build_pcm_sowt_stsd, with_pasp, SOUND_RATE};
use super::mp4_mux::{ClipFile, ClipTrack};
use super::mp4_parse::{present_samples, probe_mp4_metadata, read_movie, Mp4Metadata, ParsedTrack};
use super::pcm::FRAME_BYTES;
use super::pieces::{Frames, Piece};
use super::remade_sound::RemadeSound;
use crate::capture::{make_again, Again};
use crate::library::rights::{is_refusal, when_free, REFUSED};
use crate::library::Mark;
use crate::mf::MediaFoundation;
use super::{is_mix_track_name, MuxedSample, TempFile, WRITE_BUFFER};

const SHORTEST_CLIP: f64 = 0.25;
/// Cuts and remaining pieces up to this length are slips of the hand.
pub(super) const SLIP: f64 = 0.05;
const MB: u64 = 1024 * 1024;
const DISK_RESERVE: u64 = 500 * MB;
const AAC_PACKET_FRAMES: u32 = 1024;
/// A clip with hardly any key frames would be made again to its end. More than this takes too
/// long and gets too large.
const MOST_AGAIN_SECS: f64 = 60.0;
const PCM_PACKET_BYTES: usize = 4096;

/// What to do with a clip. Times are seconds of the source; sound tracks are counted without
/// the mix.
#[derive(Debug, Clone, Default)]
pub struct ClipEditSpec<'a> {
    pub start_secs: f32,
    pub end_secs: f32,
    pub cut_ranges: &'a [(f32, f32)],
    pub muted_audio_tracks: &'a [usize],
    pub audio_mute_ranges: &'a [(usize, f32, f32)],
    pub track_volumes: &'a [(usize, f32)],
    pub cancel: Option<&'a AtomicBool>,
}

/// Makes pictures of a clip again. The tests have one of their own, as theirs show nothing.
pub(super) type Maker<'a> = &'a dyn Fn(
    &Again,
    &dyn Fn(&[u8]) -> bool,
    &mut dyn FnMut(&[u8], bool) -> Result<(), String>,
) -> Result<(), String>;

pub fn edit_mp4_lossless(
    src: &Path,
    dst: &Path,
    spec: &ClipEditSpec,
) -> Result<Mp4Metadata, String> {
    edit_mp4_with_segments(src, dst, spec).map(|(meta, _)| meta)
}

/// Also returns the pieces that were really kept. They begin with the picture that is on the
/// screen at that time, or at the key frame before if that picture cannot be made again.
pub fn edit_mp4_with_segments(
    src: &Path,
    dst: &Path,
    spec: &ClipEditSpec,
) -> Result<(Mp4Metadata, Vec<(f32, f32)>), String> {
    edit_with(src, dst, spec, &make_again)
}

pub(super) fn edit_with(
    src: &Path,
    dst: &Path,
    spec: &ClipEditSpec,
    maker: Maker<'_>,
) -> Result<(Mp4Metadata, Vec<(f32, f32)>), String> {
    if dst.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("mkv")) {
        return Err("Edited clips are saved as MP4".into());
    }
    let wanted = kept_ranges(spec.start_secs, spec.end_secs, spec.cut_ranges);
    if wanted.is_empty() {
        return Err("Nothing left in clip after cuts".into());
    }
    let source = File::open(src).map_err(|e| format!("open source clip: {e}"))?;
    let source_len = source.metadata().map_err(|e| format!("open source clip: {e}"))?.len();
    let folder = dst.parent().unwrap_or(Path::new(""));
    if !folder.as_os_str().is_empty() {
        fs::create_dir_all(folder).map_err(|e| format!("create folder: {e}"))?;
    }
    check_free_space(folder, source_len)?;

    let temp = TempFile::beside(dst, "mp4.trimtmp");
    // The source is closed when this returns, so it can be replaced.
    let pieces = write_edit(src, source, source_len, &temp.path, spec, &wanted, maker)?;
    let meta = probe_mp4_metadata(&temp.path).map_err(|e| format!("verify trimmed mp4: {e}"))?;
    check_cancelled(spec)?;
    put_in_place(temp, dst)?;
    Ok((meta, pieces.into_iter().map(|(a, b)| (a as f32, b as f32)).collect()))
}

fn check_free_space(folder: &Path, source_len: u64) -> Result<(), String> {
    let need = source_len.saturating_add(DISK_RESERVE);
    match crate::library::free_disk_space_bytes(folder) {
        Some(free) if free < need => Err(format!(
            "Low disk space: {} MB free, need {} MB (incl. 500 MB reserve)",
            free / MB,
            need / MB
        )),
        _ => Ok(()),
    }
}

pub(super) fn check_cancelled(spec: &ClipEditSpec) -> Result<(), String> {
    match spec.cancel {
        Some(flag) if flag.load(Ordering::Relaxed) => Err("Cancelled".into()),
        _ => Ok(()),
    }
}

/// Gives the finished file its name. A clip that has the name already steps aside first and
/// is deleted last, so there is a whole clip on the disk at every moment.
pub(super) fn put_in_place(temp: TempFile, dst: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| {
        crate::log::warn("remuxer", &format!("replace clip: {e}"));
        if is_refusal(&e) { REFUSED.to_owned() } else { format!("replace clip: {e}") }
    };
    if !dst.exists() {
        return temp.rename_to(dst).map_err(failed);
    }
    let mut backup = OsString::from(dst);
    backup.push(".bak");
    let backup = PathBuf::from(backup);
    match fs::remove_file(&backup) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(failed(e)),
        _ => {}
    }
    when_free(|| fs::rename(dst, &backup)).map_err(failed)?;
    if let Err(e) = temp.rename_to(dst) {
        return Err(match fs::rename(&backup, dst) {
            Ok(()) => failed(e),
            Err(_) => format!("replace clip: {e} (the clip is now {})", backup.display()),
        });
    }
    if let Err(e) = fs::remove_file(&backup) {
        crate::log::warn("remuxer", &format!("old clip left behind: {e}"));
    }
    Ok(())
}

// ---- what is kept ----

/// The parts of the clip between the cuts, in seconds.
fn kept_ranges(start: f32, end: f32, cuts: &[(f32, f32)]) -> Vec<(f64, f64)> {
    let start = f64::from(start).max(0.0);
    let end = f64::from(end).max(start + SHORTEST_CLIP);
    let mut cuts: Vec<(f64, f64)> = cuts
        .iter()
        .map(|&(a, b)| (f64::from(a.min(b)).max(start), f64::from(a.max(b)).min(end)))
        .filter(|(from, to)| to - from > SLIP)
        .collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut kept = Vec::new();
    let mut from = start;
    for (cut_start, cut_end) in cuts {
        kept.push((from, cut_start));
        from = from.max(cut_end);
    }
    kept.push((from, end));
    kept.retain(|(from, to)| to - from > SLIP);
    kept
}

pub fn kept_secs(start: f32, end: f32, cuts: &[(f32, f32)]) -> f32 {
    kept_ranges(start, end, cuts).iter().map(|(from, to)| to - from).sum::<f64>() as f32
}

/// Where the marks are in the new clip. Marks outside the kept pieces vanish.
pub fn kept_bookmarks(kept: &[(f32, f32)], marks: &[Mark]) -> Vec<Mark> {
    let place = |mark: &Mark| {
        let secs = mark.secs();
        let mut before = 0.0;
        for &(from, to) in kept {
            let (from, to) = (f64::from(from), f64::from(to));
            if (from..to).contains(&secs) {
                return Some(Mark { ms: ((before + secs - from) * 1000.0).round() as u32, ..*mark });
            }
            before += to - from;
        }
        None
    };
    marks.iter().filter_map(place).collect()
}

// ---- writing ----

/// Writes the new clip to `temp` and returns the pieces it really holds, in seconds.
fn write_edit(
    src: &Path,
    mut source: File,
    source_len: u64,
    temp: &Path,
    spec: &ClipEditSpec,
    wanted: &[(f64, f64)],
    maker: Maker<'_>,
) -> Result<Vec<(f64, f64)>, String> {
    let movie = read_movie(&mut source)?;
    let video = movie.video().ok_or("Source MP4 missing video track")?;
    let frames = present_samples(&video.samples, source_len);
    let frames = Frames::new(&frames, video.timescale);

    let file = File::create(temp).map_err(|e| format!("create trimmed mp4: {e}"))?;
    let mut writer = EditWriter {
        out: ClipFile::new(file)?,
        source: BufReader::with_capacity(WRITE_BUFFER, source),
        source_pos: None,
        // No sample is used twice, so more than the whole file means damaged tables.
        budget: source_len,
        spec,
    };
    let setup = Setup::read(&video.stsd_box);
    let clip = Clip { path: src, video, frames: &frames, setup: setup.as_ref() };
    let chosen = writer.choose_pieces(&clip, wanted, maker)?;
    if chosen.is_empty() {
        return Err("No video frames in selected range".into());
    }
    let pieces: Vec<_> = chosen.iter().map(|(piece, _)| (frames.secs(piece.from), frames.secs(piece.to))).collect();

    // Everything that can fail about the sound comes first, before gigabytes are copied.
    let plan = SoundPlan::new(movie.tracks.iter().filter(|t| !t.is_video).collect(), spec);
    let copies = plan.copies(&pieces, source_len)?;
    let remade = plan.remake(src, &pieces)?;

    let mut samples = Vec::new();
    for (piece, new) in chosen {
        samples.extend(new);
        for (i, frame) in frames.copied(&piece).enumerate() {
            let after_others = i == 0 && !samples.is_empty();
            let written = if after_others { writer.copy_key(&frame, &clip)? } else { writer.copy(&frame)? };
            let (cts_offset, is_sync) = (frame.cts_offset, frame.is_sync);
            samples.push(MuxedSample { cts_offset, is_sync, ..written });
        }
    }
    let mut tracks = vec![ClipTrack {
        sound: None,
        size: (video.width, video.height),
        turned: video.turned,
        timescale: video.timescale,
        stsd: with_pasp(&video.stsd_box),
        samples,
    }];
    if let Some(sound) = remade {
        tracks.push(writer.encode(sound)?);
    }
    for copy in &copies {
        tracks.push(writer.copy_sound(copy)?);
    }
    // Players only play tracks that are on, so without a mix it is the first one.
    let mut sounds = tracks.iter_mut().filter_map(|track| track.sound.as_mut());
    if !sounds.any(|(_, on)| *on) {
        if let Some((_, on)) = tracks.iter_mut().find_map(|track| track.sound.as_mut()) {
            *on = true;
        }
    }
    writer.out.finish(&tracks)?;
    Ok(pieces)
}

/// The pictures of the source.
struct Clip<'a> {
    path: &'a Path,
    video: &'a ParsedTrack,
    frames: &'a Frames<'a>,
    /// `None` if they are of a kind that cannot be made again.
    setup: Option<&'a Setup>,
}

struct EditWriter<'a> {
    out: ClipFile,
    source: BufReader<File>,
    /// Where the source is being read; `None` before the first time.
    source_pos: Option<u64>,
    /// How many bytes may still be copied.
    budget: u64,
    spec: &'a ClipEditSpec<'a>,
}

impl EditWriter<'_> {
    /// The pieces, each with the pictures made again for its beginning. Those are written
    /// here, before anything else.
    fn choose_pieces(
        &mut self,
        clip: &Clip,
        wanted: &[(f64, f64)],
        maker: Maker<'_>,
    ) -> Result<Vec<(Piece, Vec<MuxedSample>)>, String> {
        let mut pieces = Vec::new();
        let mut free = 0;
        for wanted in wanted {
            let opens = |n: usize| self.key_head(clip, &clip.frames.all[n]).is_some_and(|key| key.opens);
            let Some(mut piece) = clip.frames.piece(*wanted, free, opens) else { continue };
            let mut new = Vec::new();
            if !piece.again.is_empty() {
                let begin = self.out.end();
                match self.make_again(clip, &piece, maker) {
                    Ok(samples) => new = samples,
                    Err(e) => {
                        check_cancelled(self.spec)?;
                        crate::log::warn("remuxer", &format!("a trim begins at the key frame before its start: {e}"));
                        self.out.back_to(begin)?;
                        let Some(earlier) = clip.frames.from_key_frame(&piece, free) else { continue };
                        piece = earlier;
                    }
                }
            }
            free = piece.copied.end;
            pieces.push((piece, new));
        }
        Ok(pieces)
    }

    fn make_again(&mut self, clip: &Clip, piece: &Piece, maker: Maker<'_>) -> Result<Vec<MuxedSample>, String> {
        let setup = clip.setup.ok_or("pictures of this kind cannot be made")?;
        let from = clip.frames.key_before(piece).ok_or("there is no key frame before it")?;
        let (times, lengths) = (clip.frames.shown(piece), clip.frames.new_lengths(piece));
        if clip.frames.secs(lengths.iter().map(|ticks| u64::from(*ticks)).sum()) > MOST_AGAIN_SECS {
            return Err("the next key frame is too far away".into());
        }
        let what = Again {
            path: clip.path,
            codec: setup.codec,
            size: (clip.video.width, clip.video.height),
            fps: clip.frames.fps(),
            from,
            times: &times,
        };
        let shift = i32::try_from(piece.shift).map_err(|_| "its times are damaged")?;
        let mut samples = Vec::with_capacity(lengths.len());
        maker(&what, &|packet| setup.fits(packet), &mut |packet, is_sync| {
            check_cancelled(self.spec)?;
            let ticks = *lengths.get(samples.len()).ok_or("there are too many pictures")?;
            let written = self.out.add(&setup.stored(packet, is_sync && setup.fits(packet)), ticks)?;
            samples.push(MuxedSample { cts_offset: shift, is_sync, ..written });
            Ok(())
        })?;
        if samples.len() < lengths.len() || !samples[0].is_sync {
            return Err("pictures are missing".into());
        }
        Ok(samples)
    }

    fn key_head(&mut self, clip: &Clip, frame: &MuxedSample) -> Option<KeyHead> {
        self.source_pos = None;
        clip.setup?.key_head(&mut self.source, frame)
    }

    /// Copies the key frame a piece begins with, or goes on with behind new pictures. What was
    /// before it may have been decoded in another way, so it gets the clip's decoder setup in
    /// front if it has none.
    fn copy_key(&mut self, frame: &MuxedSample, clip: &Clip) -> Result<MuxedSample, String> {
        let bare = self.key_head(clip, frame).is_some_and(|key| !key.has_sets);
        let Some(setup) = clip.setup.filter(|_| bare) else { return self.copy(frame) };
        self.charge(frame.size)?;
        let read_failed = |e: std::io::Error| format!("read source clip: {e}");
        self.seek(frame.offset).map_err(read_failed)?;
        let mut data = vec![0; frame.size as usize];
        self.source.read_exact(&mut data).map_err(read_failed)?;
        self.source_pos = Some(frame.offset + u64::from(frame.size));
        self.out.add(&setup.with_sets(&data), frame.duration_ticks)
    }

    fn copy(&mut self, sample: &MuxedSample) -> Result<MuxedSample, String> {
        self.charge(sample.size)?;
        self.seek(sample.offset).map_err(|e| format!("read source clip: {e}"))?;
        let written = self.out.copy(&mut self.source, sample.size, sample.duration_ticks)?;
        self.source_pos = Some(sample.offset + u64::from(sample.size));
        Ok(written)
    }

    /// Comes before each copied sample.
    fn charge(&mut self, size: u32) -> Result<(), String> {
        check_cancelled(self.spec)?;
        let left = self.budget.checked_sub(u64::from(size));
        self.budget = left.ok_or("read source clip: its tables are damaged")?;
        Ok(())
    }

    /// Short ways stay inside the buffer; a plain seek would throw it away each time.
    fn seek(&mut self, to: u64) -> std::io::Result<()> {
        match self.source_pos {
            Some(pos) => self.source.seek_relative(to as i64 - pos as i64),
            None => self.source.seek(SeekFrom::Start(to)).map(|_| ()),
        }
    }

    fn copy_sound(&mut self, copy: &SoundCopy<'_>) -> Result<ClipTrack, String> {
        let mut samples = Vec::with_capacity(copy.packets.len());
        for packet in &copy.packets {
            samples.push(match (&copy.silence, packet.muted) {
                (Some(Silence::Packet(data)), true) => {
                    check_cancelled(self.spec)?;
                    self.out.add(data, packet.sample.duration_ticks)?
                }
                (Some(Silence::Zeros), true) => {
                    self.charge(packet.sample.size)?;
                    self.out.copy(
                        &mut BufReader::new(std::io::repeat(0)),
                        packet.sample.size,
                        packet.sample.duration_ticks,
                    )?
                }
                (None, true) => return Err(NO_SILENCE.into()),
                (_, false) => self.copy(&packet.sample)?,
            });
        }
        let track = copy.track;
        let on = is_mix_track_name(&track.handler_name);
        let stsd = track.stsd_box.clone();
        Ok(ClipTrack::sound(shown_name(track), on, track.timescale, stsd, samples))
    }

    /// Makes a track and writes it as it comes.
    fn encode(&mut self, mut sound: RemadeSound) -> Result<ClipTrack, String> {
        let _mf = MediaFoundation::start().ok();
        // The encoder needs a whole packet to begin with.
        let long_enough = sound.len() >= AAC_PACKET_FRAMES as usize;
        let mut encoder = if long_enough { AacEncoder::new(BEST_BYTES_PER_SEC) } else { None };
        let name = std::mem::take(&mut sound.name);
        let (mut samples, mut packets) = (Vec::new(), Vec::new());
        sound.stretches(|pcm| {
            check_cancelled(self.spec)?;
            let Some(encoder) = &mut encoder else {
                for data in pcm.chunks(PCM_PACKET_BYTES) {
                    samples.push(self.out.add(data, (data.len() / FRAME_BYTES) as u32)?);
                }
                return Ok(());
            };
            encoder.push(pcm, &mut packets);
            for packet in packets.drain(..) {
                samples.push(self.out.add(&packet, AAC_PACKET_FRAMES)?);
            }
            Ok(())
        })?;
        let stsd = match &mut encoder {
            Some(encoder) => {
                encoder.finish(&mut packets);
                for packet in packets {
                    samples.push(self.out.add(&packet, AAC_PACKET_FRAMES)?);
                }
                build_aac_stsd(&encoder.config)
            }
            None => build_pcm_sowt_stsd(),
        };
        Ok(ClipTrack::sound(&name, true, SOUND_RATE, stsd, samples))
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn cuts_in_any_order() {
        let kept = kept_ranges(0.0, 10.0, &[(4.0, 2.0), (3.0, 5.0), (8.0, 20.0)]);
        assert_eq!(kept, [(0.0, 2.0), (5.0, 8.0)]);
        assert_eq!(kept_ranges(0.0, 10.0, &[(3.0, 3.04)]), [(0.0, 10.0)]);
        assert!(kept_ranges(0.0, 10.0, &[(0.0, 10.0)]).is_empty());
        assert_eq!(kept_ranges(0.0, 10.0, &[(1.0, 9.0), (2.0, 3.0)]), [(0.0, 1.0), (9.0, 10.0)]);
        assert_eq!(kept_ranges(-3.0, 0.1, &[]), [(0.0, 0.25)]);
        kept_ranges(f32::NAN, f32::INFINITY, &[(f32::NAN, 1.0), (f32::NEG_INFINITY, 2.0)]);
        assert!(kept_ranges(f32::INFINITY, 1.0, &[]).is_empty());
    }

    #[test]
    fn kept_length_and_bookmarks() {
        assert_eq!(kept_secs(0.0, 10.0, &[(2.0, 5.0)]), 7.0);
        assert_eq!(kept_secs(0.0, 10.0, &[(0.0, 10.0)]), 0.0);
        let marks = [1000, 5000, 12_000, 15_000, 29_000].map(Mark::plain);
        assert_eq!(kept_bookmarks(&[(2.0, 10.0), (14.0, 20.0)], &marks), [3000, 9000].map(Mark::plain));
    }
}
