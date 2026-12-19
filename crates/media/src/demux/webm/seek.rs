//! Seek points for indexed WebM files read via Symphonia.
use super::{header, uint, CLUSTER, EBML, SEGMENT};
use crate::source::RangedSource;
use symphonia::core::formats::{SeekTo, Track};
use symphonia::core::units::{Time, TimeBase};

const DOC_TYPE: u32 = 0x4282;
const SEEK_HEAD: u32 = 0x114D9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const CUES: u32 = 0x1C53BB6B;
const CUE_POINT: u32 = 0xBB;
const CUE_TIME: u32 = 0xB3;
const CUE_POSITIONS: u32 = 0xB7;
const CUE_TRACK: u32 = 0xF7;
const CUE_CLUSTER: u32 = 0xF1;

fn element<'a>(bytes: &mut &'a [u8]) -> Option<(u32, &'a [u8])> {
    let (id, size, hl) = header(bytes).ok()??;
    let end = hl.checked_add(usize::try_from(size).ok()?)?;
    let data = bytes.get(hl..end)?;
    *bytes = &bytes[end..];
    Some((id, data))
}

fn field(mut bytes: &[u8], id: u32) -> Option<&[u8]> {
    let mut result = None;
    while !bytes.is_empty() {
        let (tag, data) = element(&mut bytes)?;
        if tag == id && result.replace(data).is_some() {
            return None;
        }
    }
    result
}

fn number(bytes: &[u8], id: u32) -> Option<u64> {
    let data = field(bytes, id)?;
    (1..=8).contains(&data.len()).then(|| uint(data))
}

// Locate Cues before the first Cluster or through a SeekHead. As with the
// reader's initial probe, never scan the clusters to find a trailing index.
fn cues_position(mut b: &[u8]) -> Option<(u64, u64)> {
    let len = b.len();
    let (EBML, ebml) = element(&mut b)? else { return None };
    if field(ebml, DOC_TYPE)? != b"webm" {
        return None;
    }
    let (SEGMENT, size, hl) = header(b).ok()?? else { return None };
    b = &b[hl..];
    let start = (len - b.len()) as u64;
    let location = |offset| Some((start.checked_add(offset)?, size.checked_sub(offset)?));
    loop {
        let offset = (len - b.len()) as u64 - start;
        let (id, mut body) = element(&mut b)?;
        match id {
            CLUSTER => return None,
            CUES => return location(offset),
            SEEK_HEAD => while !body.is_empty() {
                let (tag, entry) = element(&mut body)?;
                if tag == SEEK && number(entry, SEEK_ID)? == CUES as u64 {
                    return location(number(entry, SEEK_POSITION)?);
                }
            },
            _ => {}
        }
    }
}

fn video_tick(mut cues: &[u8], track: u32, target: u64) -> Option<u64> {
    let mut last = None;
    let mut first_in_cluster = 0;
    while !cues.is_empty() {
        let (tag, point) = element(&mut cues)?;
        if tag != CUE_POINT { continue; }
        let time = number(point, CUE_TIME)?;
        if time > target { break; }
        let positions = field(point, CUE_POSITIONS)?;
        if number(positions, CUE_TRACK)? != track as u64 { return None; }
        let cluster = number(positions, CUE_CLUSTER)?;
        match last {
            None if time != 0 => return None,
            Some((t, c)) if time <= t || cluster < c => return None,
            Some((_, c)) if cluster != c => first_in_cluster = time,
            _ => {}
        }
        last = Some((time, cluster));
    }
    // Symphonia 0.6.1 seeks to a block even in coarse mode. When a cue
    // has CueRelativePosition the reader bypasses the Cluster Timestamp
    // and treats CueTime as nanoseconds. Seek one tick before this cluster's
    // first key on the video track, so the reader enters the cluster normally.
    // The video decoder skips any preceding inter frames after a flush.
    last.map(|_| first_in_cluster.saturating_sub(1))
}

/// Use only the seek index already fetched by the reader. Fall back to the
/// regular file seek for unindexed, multi-track or scaled cue tables.
pub(crate) fn video_target(src: &RangedSource, video: Option<&Track>, segment: Option<TimeBase>, to: Time) -> Option<SeekTo> {
    let video = video?;
    let (track_id, tb) = (video.id, video.time_base?);
    // The MKV reader multiplies track ticks by the numerator to select a cue.
    if tb != segment? || tb.numer.get() != 1 || src.total().is_none() {
        return None;
    }
    let target = u64::try_from(tb.calc_timestamp(to)?.get()).ok()?;
    let (pos, max) = src.with_buffered(0, cues_position)??;
    let tick = src.with_buffered(pos, |mut b| {
        let len = b.len();
        let (CUES, cues) = element(&mut b)? else { return None };
        if (len - b.len()) as u64 > max { return None; }
        video_tick(cues, track_id, target)
    })??;
    Some(SeekTo::Timestamp { ts: i64::try_from(tick).ok()?.into(), track_id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demux::webm::build::{el, uint as u};
    use crate::demux::webm::{CLUSTER_TIMESTAMP, CODEC_ID, DEFAULT_DURATION, INFO, PIXEL_HEIGHT, PIXEL_WIDTH, SIMPLE_BLOCK, TIMESTAMP_SCALE, TRACKS, TRACK_ENTRY, TRACK_NUMBER, TRACK_TYPE, VIDEO};
    use symphonia::core::formats::{probe::Hint, FormatOptions, SeekMode};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;

    fn point(t: u64, track: u64, cluster: u64, relative: u64) -> Vec<u8> {
        let position = el(CUE_POSITIONS, &[u(CUE_TRACK, track), u(CUE_CLUSTER, cluster), u(0xF0, relative)].concat());
        el(CUE_POINT, &[u(CUE_TIME, t), position].concat())
    }

    /// Three clusters, one key and two inter frames each. Later keys
    /// start ten ticks after the cluster timestamp. Cues follow the media.
    fn indexed_file() -> Vec<u8> {
        let ebml = el(EBML, &el(0x4282, b"webm"));
        let info = el(INFO, &[u(TIMESTAMP_SCALE, 1_000_000), el(0x4D80, b"mux"), el(0x5741, b"write")].concat());
        let video = el(VIDEO, &[u(PIXEL_WIDTH, 16), u(PIXEL_HEIGHT, 16)].concat());
        let entry = el(TRACK_ENTRY, &[u(TRACK_NUMBER, 1), u(0x73C5, 1), u(TRACK_TYPE, 1), u(DEFAULT_DURATION, 40_000_000), el(CODEC_ID, b"V_VP9"), video].concat());
        let head = |offset| el(SEEK_HEAD, &el(SEEK, &[el(SEEK_ID, &CUES.to_be_bytes()), u(SEEK_POSITION, offset)].concat()));
        let mut segment = [head(0), info, el(TRACKS, &entry)].concat();
        let mut cues = Vec::new();
        for (start, delta) in [(0, 0), (110, 10), (230, 10)] {
            let mut cluster = u(CLUSTER_TIMESTAMP, start);
            cues.extend(point(start + delta, 1, segment.len() as u64, cluster.len() as u64));
            for dt in [0, 40, 80] {
                let (flags, data) = if dt == 0 { (0x80, 0x82) } else { (0, 0x86) };
                cluster.extend(el(SIMPLE_BLOCK, &[0x81, 0, delta as u8 + dt, flags, data]));
            }
            segment.extend(el(CLUSTER, &cluster));
        }
        let seek_head = head(segment.len() as u64);
        segment[..seek_head.len()].copy_from_slice(&seek_head);
        segment.extend(el(CUES, &cues));
        [ebml, el(SEGMENT, &segment)].concat()
    }

    #[test]
    fn indexed_webm_seeks_to_preceding_video_key_and_rewinds() {
        let src = RangedSource::from_bytes(indexed_file(), "video/webm");
        let mss = MediaSourceStream::new(Box::new(src.reader()), MediaSourceStreamOptions::default());
        let mut f = symphonia::default::get_probe().probe(&Hint::new(), mss, FormatOptions::default(), MetadataOptions::default()).unwrap();
        for (millis, expected) in [(189, 120), (275, 240), (120, 120), (119, 0), (0, 0)] {
            let time = Time::from_nanos(millis * 1_000_000);
            let position = video_target(&src, f.tracks().first(), f.media_info().time_base, time).unwrap();
            f.seek(SeekMode::Accurate, position).unwrap();
            loop {
                let p = f.next_packet().unwrap().unwrap();
                if crate::video::is_key("vp9", &p.data) {
                    assert_eq!(p.pts.get(), expected, "target {millis}");
                    break;
                }
            }
        }
    }

    #[test]
    fn webm_seek_groups_keys_in_a_cluster_and_rejects_bad_indexes() {
        let first = point(0, 1, 10, 4);
        let second = point(160, 1, 50, 4);
        let third = point(200, 1, 50, 16);
        assert_eq!(video_tick(&[first.clone(), second.clone(), third].concat(), 1, 200), Some(159));
        for other in [point(120, 1, 60, 4), point(200, 1, 30, 4), point(200, 2, 60, 4)] {
            assert!(video_tick(&[first.clone(), second.clone(), other].concat(), 1, 210).is_none());
        }
        assert!(video_tick(&second, 1, 200).is_none());
    }

    #[test]
    fn inline_cues_stay_within_the_webm_segment() {
        let cues = el(CUES, &point(0, 1, 128, 4));
        let seg = el(SEGMENT, &cues);
        let webm = el(EBML, &el(DOC_TYPE, b"webm"));
        let mkv = el(EBML, &el(DOC_TYPE, b"matroska"));
        let offset = (webm.len() + seg.len() - cues.len()) as u64;
        assert_eq!(cues_position(&[webm.clone(), seg.clone()].concat()), Some((offset, cues.len() as u64)));
        assert!(cues_position(&[mkv, seg].concat()).is_none());
        let mut bytes = indexed_file();
        let tb = TimeBase::try_new(1, 1000).unwrap();
        let bad_tb = TimeBase::try_new(1, 500).unwrap();
        let src = RangedSource::from_bytes(bytes.clone(), "video/webm");
        let mut track = Track::new(1);
        track.with_time_base(tb);
        let video = Some(&track);
        assert!(video_target(&src, video, Some(bad_tb), Time::ZERO).is_none());
        let outside = RangedSource::from_bytes([webm, el(SEGMENT, &[]), cues].concat(), "video/webm");
        assert!(video_target(&outside, video, Some(tb), Time::ZERO).is_none());
        bytes.pop();
        let truncated = RangedSource::from_bytes(bytes, "video/webm");
        assert!(video_target(&truncated, video, Some(tb), Time::ZERO).is_none());
    }
}
