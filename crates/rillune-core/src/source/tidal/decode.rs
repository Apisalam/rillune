//! From what TIDAL gave to what Rillune's own engine plays: reading the DASH manifest, taking
//! the FLAC out of its MP4 pieces, and handing the pieces to the engine as a stream held in
//! memory. Nothing here decodes sound, and nothing here opens anything encrypted: the engine
//! (`audio`, with symphonia) decodes this stream as it decodes every other.

use super::catalogue::seconds;
use super::resolve::ResolvedStream;
use anyhow::{Context, Result};
use std::sync::Arc;

/// Starts fetching a song's pieces, in memory only, for the engine to play as they come: the
/// stream, and the container and codec it is in.
pub fn hand_over(s: &ResolvedStream) -> (Arc<crate::stream::Progress>, &'static str) {
    let progress = crate::stream::fetch_segments_in_memory(&s.urls, s.flac.then_some(flac_of_piece as crate::stream::Unwrap));
    (progress, if s.flac { "audio/flac" } else { "audio/mp4" })
}

/// How many seconds the pieces of a manifest add up to, by its own timeline: what is really in
/// it, whatever length it says it has. Zero when it does not say, and without end when a piece
/// is repeated until the end (`r="-1"`), which says nothing of how long that is.
pub fn timeline(mpd: &str) -> f64 {
    let number = |s: &str, name: &str| s.find(&format!(" {name}=\"")).and_then(|i| s[i + name.len() + 3..].split('"').next()?.parse::<f64>().ok());
    let Some(template) = mpd.find("<SegmentTemplate").map(|at| &mpd[at..]) else { return 0. };
    let scale = number(&template[..template.find('>').unwrap_or(template.len())], "timescale").unwrap_or(1.).max(1.);
    let pieces = template.split("<S ").skip(1).map(|s| {
        let s = format!(" {}", s.split('>').next().unwrap_or_default());
        let again = number(&s, "r").unwrap_or(0.);
        if again < 0. { f64::INFINITY } else { number(&s, "d").unwrap_or(0.) * (again + 1.) }
    });
    pieces.sum::<f64>() / scale
}

/// What a DASH manifest says of its sound: seconds, sample rate, bits and kilobits a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sound {
    pub seconds: f64,
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub kbps: u32,
}

pub fn sound_of(mpd: &str) -> Sound {
    let value = |name: &str| -> Option<&str> {
        let key = format!("{name}=\"");
        let at = mpd.find(&key)? + key.len();
        Some(&mpd[at..at + mpd[at..].find('"')?])
    };
    // TIDAL names a representation "FLAC,44100,16".
    let bits = value("Representation id").and_then(|id| id.split(',').nth(2)?.parse().ok()).unwrap_or(0);
    Sound {
        seconds: value("mediaPresentationDuration").map(seconds).unwrap_or(0.),
        sample_rate: value("audioSamplingRate").and_then(|r| r.parse().ok()).unwrap_or(0),
        bit_depth: bits,
        kbps: value("bandwidth").and_then(|b| b.parse::<u32>().ok()).map_or(0, |b| b / 1000),
    }
}

/// The boxes of an MP4 piece at one level: their kind and what is inside them.
fn boxes(mut b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    while b.len() >= 8 {
        let mut size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64;
        let mut head = 8;
        if size == 1 && b.len() >= 16 {
            size = u64::from_be_bytes(b[8..16].try_into().unwrap_or_default());
            head = 16;
        } else if size == 0 {
            size = b.len() as u64;
        }
        if size < head as u64 || size > b.len() as u64 {
            break;
        }
        out.push((&b[4..8], &b[head..size as usize]));
        b = &b[size as usize..];
    }
    out
}

/// TIDAL's FLAC comes in MP4 pieces; what is kept is the FLAC inside them, an ordinary FLAC
/// stream that is read and sought like any other. The first piece holds the FLAC's own
/// header (in its `dfLa` box), every other the frames themselves (in `mdat`).
pub fn flac_of_piece(index: usize, bytes: Vec<u8>) -> Result<Vec<u8>> {
    if index == 0 {
        let at = bytes.windows(4).position(|w| w == b"dfLa").context("TIDAL's FLAC has no header")?;
        anyhow::ensure!(at >= 4, "TIDAL's FLAC has no header");
        let size = u32::from_be_bytes(bytes[at - 4..at].try_into()?) as usize;
        // The box's own header, then a version and flags, then the FLAC metadata blocks.
        let blocks = bytes.get(at + 8..at - 4 + size).context("TIDAL's FLAC header is cut short")?;
        let mut out = b"fLaC".to_vec();
        out.extend_from_slice(blocks);
        return Ok(out);
    }
    let mut out = Vec::with_capacity(bytes.len());
    for (kind, inside) in boxes(&bytes) {
        if kind == b"mdat" {
            out.extend_from_slice(inside);
        }
    }
    anyhow::ensure!(!out.is_empty(), "A piece of the song came without sound");
    Ok(out)
}

/// The addresses of a DASH manifest's pieces, in order: the start, then each part. Only the
/// plain kinds TIDAL uses for audio: a `SegmentTemplate` with `$Number$` and a timeline.
pub fn segments(mpd: &str, base: &str) -> Result<Vec<String>> {
    let attr = |tag: &str, name: &str| -> Option<String> {
        let start = mpd.find(&format!("<{tag}"))?;
        let end = mpd[start..].find('>')? + start;
        let head = &mpd[start..end];
        let key = format!("{name}=\"");
        let at = head.find(&key)? + key.len();
        Some(head[at..at + head[at..].find('"')?].replace("&amp;", "&"))
    };
    let init = attr("SegmentTemplate", "initialization").context("The manifest has no start")?;
    let media = attr("SegmentTemplate", "media").context("The manifest has no parts")?;
    let first: u64 = attr("SegmentTemplate", "startNumber").and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut count = 0u64;
    let mut rest = mpd;
    while let Some(at) = rest.find("<S ") {
        let end = rest[at..].find("/>").map_or(rest.len(), |e| at + e);
        let s = &rest[at..end];
        let repeat = s.find("r=\"").and_then(|i| s[i + 3..].split('"').next()?.parse::<u64>().ok()).unwrap_or(0);
        count = count.saturating_add(repeat).saturating_add(1);
        rest = &rest[end..];
    }
    anyhow::ensure!(count > 0 && count < 20_000 && first < u64::MAX - count, "The manifest has no parts");
    let absolute = |u: &str| if u.starts_with("https://") { u.to_owned() } else { format!("{}/{u}", base.trim_end_matches('/')) };
    let mut out = vec![absolute(&init)];
    out.extend((first..first + count).map(|n| absolute(&media.replace("$Number$", &n.to_string()))));
    Ok(out)
}

#[cfg(test)]
mod broken {
    use super::*;

    #[test]
    fn a_broken_manifest_or_piece_is_said_and_costs_nothing_else() {
        let mpd = br#"<MPD mediaPresentationDuration="PT30.0S"><Representation id="FLAC,44100,16" codecs="flac" bandwidth="900000" audioSamplingRate="44100"><SegmentTemplate timescale="44100" initialization="https://x/i.mp4?a=1&amp;b" media="https://x/$Number$.mp4" startNumber="1"><SegmentTimeline><S d="176128" r="6"/><S d="90000"/></SegmentTimeline></SegmentTemplate></Representation></MPD>"#;
        crate::outside::broken::all("tidal manifest", 6000, &[mpd], |b| {
            let text = String::from_utf8_lossy(b);
            let _ = (segments(&text, "https://x"), timeline(&text));
            let _ = crate::outside::duration(sound_of(&text).seconds);
        });
        let piece = |kind: &[u8], inside: &[u8]| [&(inside.len() as u32 + 8).to_be_bytes()[..], kind, inside].concat();
        let start = piece(b"moov", &piece(b"dfLa", &[0; 42]));
        let part = [piece(b"moof", &[0; 30]), piece(b"mdat", &[7; 200])].concat();
        crate::outside::broken::all("tidal piece", 6000, &[&start, &part], |b| {
            let _ = (flac_of_piece(0, b.to_vec()), flac_of_piece(1, b.to_vec()));
        });
    }
}
