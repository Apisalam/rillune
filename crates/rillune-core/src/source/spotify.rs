//! Songs of Spotify playlists, as their public links name them. Spotify's audio is
//! protected and never touched: each song is played from YouTube Music, where it is found
//! by its ISRC or its name. The song keeps its identity and says where it really plays
//! from (`Track::plays_from`).

use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};

pub const SOURCE: &str = "Spotify";

/// Earlier versions could sign in. What they kept of that is of no use any more, and goes.
pub fn forget_sign_in(data: &std::path::Path) {
    let _ = std::fs::remove_file(data.join("spotify.json"));
}

/// How a Spotify song was matched to something that plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Basis {
    /// The same recording: the ISRC agrees.
    Isrc,
    /// The closest by title, artist and length.
    Score(f64),
}
/// The best stand-in for `wanted` among `candidates`: the same ISRC first, then the
/// closest match scoring at least `threshold`.
pub fn pick(wanted: &Track, candidates: &[Track], threshold: f64) -> Option<(Track, Basis)> {
    if !wanted.isrc.is_empty()
        && let Some(same) = candidates.iter().find(|c| c.isrc.eq_ignore_ascii_case(&wanted.isrc))
    {
        return Some((same.clone(), Basis::Isrc));
    }
    candidates
        .iter()
        .map(|c| (crate::provider::match_score(wanted, c), c))
        .filter(|(s, _)| *s >= threshold)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(s, c)| (c.clone(), Basis::Score(s)))
}
/// Find a Spotify song on YouTube Music. Its search finds a recording by ISRC
/// more often than not; the name is asked as well and the closest answer wins.
pub fn resolve_music(wanted: &Track, ticket: &Ticket) -> Result<Option<(Track, Basis)>> {
    use crate::source::{Filter, ytm};
    let mut candidates = Vec::new();
    if !wanted.isrc.is_empty()
        && let Ok(found) = ytm::search(&wanted.isrc, Filter::Songs, ticket)
    {
        candidates.extend(found.tracks.into_iter().take(3));
    }
    candidates.extend(ytm::search(&format!("{} {}", wanted.artist, wanted.title), Filter::Songs, ticket)?.tracks);
    Ok(pick(wanted, &candidates, 0.45))
}
/// What a Spotify song plays from: YouTube Music.
pub fn resolve(wanted: &Track, ticket: &Ticket) -> Result<(Track, Basis)> {
    resolve_music(wanted, ticket)?.with_context(|| format!("\"{}\" was not found on YouTube Music.", wanted.title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_recording_wins_over_a_closer_name() {
        let wanted = Track { title: "Weird Fishes/Arpeggi".into(), artist: "Radiohead".into(), duration: 318.186, isrc: "GBU4B0700012".into(), source: SOURCE.into(), ..Track::default() };
        let same = Track { id: "yt:1".into(), title: "Weird Fishes / Arpeggi (Remastered)".into(), artist: "Radiohead".into(), isrc: "GBU4B0700012".into(), ..Track::default() };
        let named = Track { id: "yt:2".into(), title: "Weird Fishes/Arpeggi".into(), artist: "Radiohead".into(), duration: 318., isrc: "OTHER".into(), ..Track::default() };
        let (found, basis) = pick(&wanted, &[named.clone(), same.clone()], 0.6).unwrap();
        assert_eq!((found.id.as_str(), basis), ("yt:1", Basis::Isrc));
        // Without an ISRC match, the closest name and length win, above the bar.
        let (found, basis) = pick(&wanted, &[named.clone()], 0.6).unwrap();
        assert_eq!(found.id, "yt:2");
        assert!(matches!(basis, Basis::Score(s) if s > 0.9));
        let cover = Track { id: "yt:3".into(), title: "Weird Fishes (karaoke cover)".into(), artist: "Somebody".into(), ..Track::default() };
        assert!(pick(&wanted, &[cover], 0.6).is_none(), "nothing close enough is nothing");
    }

    #[test]
    fn what_an_earlier_sign_in_left_goes() {
        let dir = std::env::temp_dir().join(format!("rillune-signed-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("spotify.json"), "{}").unwrap();
        std::fs::write(dir.join("other.json"), "{}").unwrap();
        forget_sign_in(&dir);
        forget_sign_in(&dir);
        assert!(!dir.join("spotify.json").exists() && dir.join("other.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
