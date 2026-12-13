//! Playing from the best copy there is: a song asked for from a streaming service plays
//! from the listener's own file or their own music server when the same recording is
//! there in full quality.

use crate::{
    model::Track,
    provider,
    source::subsonic,
    work::Ticket,
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

static ON: AtomicBool = AtomicBool::new(false);
/// The service the listener chose at the top: its copy of a song comes first.
static PREFER: Mutex<String> = Mutex::new(String::new());

/// The service chosen to search first on. TIDAL and SoundCloud play their own copy of a
/// song from elsewhere when they have the same recording.
pub fn prefer(source: &str) {
    if let Ok(mut p) = PREFER.lock()
        && *p != source
    {
        *p = source.to_owned();
        drop(p);
        forget();
    }
}

/// The same recording on the preferred service, if it is one that is asked.
fn preferred(wanted: &Track, words: &str, ticket: &Ticket) -> Option<Track> {
    let prefer = PREFER.lock().ok()?.clone();
    if wanted.source == prefer {
        return None;
    }
    let songs = if prefer == crate::source::tidal::SOURCE {
        if !crate::source::tidal::signed_in() || !crate::source::tidal::plays() || crate::source::tidal::previews_only() {
            return None;
        }
        let account = crate::source::tidal::fresh(&crate::store::data_dir()).ok()?;
        crate::source::tidal::search(&account, words).ok()?
    } else if prefer == crate::source::soundcloud::SOURCE {
        crate::source::soundcloud::search(words, ticket).ok()?
    } else {
        return None;
    };
    songs.into_iter().find(|t| same(wanted, t))
}
/// What was found for a song this session, or that nothing was.
static FOUND: Mutex<Option<HashMap<String, Option<Track>>>> = Mutex::new(None);

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on {
        forget();
    }
}
/// Look again: an account came or went, or the library changed.
pub fn forget() {
    if let Ok(mut found) = FOUND.lock() {
        *found = None;
    }
}

pub(crate) fn kept() -> usize {
    FOUND.lock().ok().and_then(|f| f.as_ref().map(HashMap::len)).unwrap_or(0)
}

/// Whether the two are the same recording, sure enough to swap one for the other
/// without the listener noticing anything but the sound.
fn same(wanted: &Track, other: &Track) -> bool {
    if !wanted.isrc.is_empty() && wanted.isrc.eq_ignore_ascii_case(&other.isrc) {
        return true;
    }
    wanted.duration > 0.
        && other.duration > 0.
        && (wanted.duration - other.duration).abs() <= 3.
        // Both ways round: "Hello" is all inside "Hello Goodbye", but not the reverse.
        && provider::match_score(wanted, other) >= 0.9
        && provider::match_score(other, wanted) >= 0.9
}

/// A read-only connection to the listener's library, for looking a recording up.
fn library_db(database: &Path) -> Option<rusqlite::Connection> {
    let connection = rusqlite::Connection::open_with_flags(
        database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = connection.busy_timeout(std::time::Duration::from_secs(1));
    Some(connection)
}

/// The listener's own file of this recording in an open library, lossless ones first.
fn own_in(connection: &rusqlite::Connection, wanted: &Track) -> Option<Track> {
    let mut st = connection
        .prepare("SELECT data FROM tracks WHERE local=1 AND (title=?1 COLLATE NOCASE OR artist=?2 COLLATE NOCASE)")
        .ok()?;
    let rows = st.query_map([&wanted.title, &wanted.artist], |r| r.get::<_, String>(0)).ok()?;
    let mut files: Vec<Track> = rows
        .flatten()
        .filter_map(|data| serde_json::from_str::<Track>(&data).ok())
        .filter(|t| same(wanted, t) && Path::new(&t.location).is_file())
        .collect();
    files.sort_by_key(|t| (std::cmp::Reverse(rank(t)), std::cmp::Reverse(t.bitrate)));
    files.into_iter().next()
}

/// The listener's own file of this recording, lossless ones first.
fn own(wanted: &Track, database: &Path) -> Option<Track> {
    own_in(&library_db(database)?, wanted)
}

/// How good a copy is, as a rank: 3 hi-res (deeper than CD), 2 lossless, 1 lossy, 0 unknown.
/// Within a rank the bitrate tells them apart.
pub fn rank(t: &Track) -> u8 {
    let codec = t.codec.to_ascii_lowercase();
    let lossless = t.bit_depth >= 16 || matches!(codec.as_str(), "flac" | "alac" | "wav" | "aiff" | "aif" | "pcm" | "ape" | "wavpack" | "wv");
    if t.bit_depth >= 24 || t.sample_rate > 48_000 {
        3
    } else if lossless {
        2
    } else if t.bitrate > 0 || !codec.is_empty() {
        1
    } else {
        0
    }
}

/// How good TIDAL's own copy of a track is, from the media tags it carries ("HIRES_LOSSLESS",
/// "LOSSLESS", "HIGH"): the same rank as `rank`, so the two can be compared.
pub fn tidal_rank(quality_tags: &str) -> u8 {
    let tags = quality_tags.to_ascii_uppercase();
    if tags.contains("HIRES") || tags.contains("ATMOS") || tags.contains("MAX") {
        3
    } else if tags.contains("LOSSLESS") {
        2
    } else {
        1
    }
}

/// Whether the listener already has a recording, and how their copy stands to TIDAL's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Have {
    /// Not in the library.
    No,
    /// In the library, at least as good as TIDAL offers.
    Yes,
    /// In the library, but TIDAL has it in better quality.
    Lesser,
}

/// Whether the listener already owns the same recording as this TIDAL track, as a file in
/// their library, and whether TIDAL's copy would be an improvement on it.
pub fn have(tidal: &Track) -> Have {
    match library_db(&crate::store::data_dir().join("library.sqlite")) {
        Some(connection) => have_in(&connection, tidal),
        None => Have::No,
    }
}

/// `have`, against an already-open library.
fn have_in(connection: &rusqlite::Connection, tidal: &Track) -> Have {
    match own_in(connection, tidal) {
        Some(mine) if tidal_rank(&tidal.quality) > rank(&mine) => Have::Lesser,
        Some(_) => Have::Yes,
        None => Have::No,
    }
}

/// Of a batch of TIDAL tracks to keep (an album, a playlist, an artist's work), the ones
/// worth keeping: each recording only once, in its best edition, and never one the listener
/// already owns as well as or better than TIDAL offers it. Waves' "skip what you have,
/// fullest edition", on Rillune's own client.
pub fn worth_keeping(tracks: Vec<Track>) -> Vec<Track> {
    let connection = library_db(&crate::store::data_dir().join("library.sqlite"));
    best_editions(tracks)
        .into_iter()
        .filter(|t| !matches!(connection.as_ref().map_or(Have::No, |c| have_in(c, t)), Have::Yes))
        .collect()
}

/// One edition of each recording from a batch: the one TIDAL offers in the best quality, so
/// an artist's singles that an album already holds fall away.
fn best_editions(tracks: Vec<Track>) -> Vec<Track> {
    let mut best: Vec<Track> = Vec::new();
    for t in tracks {
        if let Some(there) = best.iter_mut().find(|o| same(&t, o)) {
            if tidal_rank(&t.quality) > tidal_rank(&there.quality) {
                *there = t;
            }
        } else {
            best.push(t);
        }
    }
    best
}

/// The better copy of a song from a streaming service, if there is one.
pub fn find(wanted: &Track, offline: bool) -> Option<Track> {
    let streamed = provider::is_youtube(&wanted.source)
        || crate::imports::imported(&wanted.source)
        || wanted.source == crate::source::spotify::SOURCE
        || wanted.source == crate::source::soundcloud::SOURCE;
    let own_first = ON.load(Ordering::Relaxed);
    let chosen = PREFER.lock().map(|p| !p.is_empty() && *p != wanted.source && (*p == crate::source::tidal::SOURCE || *p == crate::source::soundcloud::SOURCE)).unwrap_or(false);
    if !streamed || !(own_first || chosen) {
        return None;
    }
    if let Ok(found) = FOUND.lock()
        && let Some(known) = found.as_ref().and_then(|f| f.get(&wanted.id))
    {
        return known.clone();
    }
    let ticket = Ticket::detached();
    let words = format!("{} {}", wanted.artist.split(", ").next().unwrap_or_default(), wanted.title);
    // Your own file or server first, as always; then the service chosen at the top.
    let best = own_first
        .then(|| own(wanted, &crate::store::data_dir().join("library.sqlite")))
        .flatten()
        .or_else(|| {
            let songs = (own_first && !offline && subsonic::signed_in()).then(|| subsonic::search(&words, &ticket).ok())??;
            songs.into_iter().filter(|t| same(wanted, t)).min_by_key(|t| t.bit_depth == 0)
        })
        .or_else(|| (!offline && chosen).then(|| preferred(wanted, &words, &ticket)).flatten());
    if !offline && let Ok(mut found) = FOUND.lock() {
        let found = found.get_or_insert_default();
        if found.len() > 2000 {
            found.clear();
        }
        found.insert(wanted.id.clone(), best.clone());
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, seconds: f64) -> Track {
        Track { id: title.into(), title: title.into(), artist: artist.into(), duration: seconds, source: provider::MUSIC.into(), ..Track::default() }
    }

    #[test]
    fn only_the_same_recording_takes_a_songs_place() {
        let hello = song("Hello", "Adele", 295.);
        assert!(same(&hello, &song("Hello", "Adele", 296.5)));
        assert!(!same(&hello, &song("Hello", "Adele", 320.)), "another cut");
        assert!(!same(&hello, &song("Hello", "Lionel Richie", 295.)), "another singer");
        assert!(!same(&hello, &song("Hello Goodbye", "Adele", 295.)), "another song");
        assert!(!same(&hello, &song("Hello (Live)", "Adele", 295.)), "another evening");
        assert!(!same(&hello, &song("Hello", "Adele", 0.)), "nothing to go by");
        let isrc = Track { isrc: "GBBKS1500214".into(), ..song("Hallo", "ADELE", 0.) };
        assert!(same(&Track { isrc: "gbbks1500214".into(), ..hello }, &isrc));
    }

    #[test]
    fn the_listeners_own_lossless_file_comes_first() {
        let dir = std::env::temp_dir().join(format!("rillune-better-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let database = dir.join("library.sqlite");
        let store = crate::store::Store::open(&database).unwrap();
        for (name, bits) in [("a.mp3", 0), ("b.flac", 24), ("gone.flac", 24)] {
            let path = dir.join(name);
            if name != "gone.flac" {
                std::fs::write(&path, b"x").unwrap();
            }
            let file = Track { id: name.into(), source: "Local".into(), location: path.to_string_lossy().into(), bit_depth: bits, bitrate: 320, ..song("Hello", "Adele", 295.) };
            store.upsert(&file).unwrap();
        }
        assert_eq!(own(&song("Hello", "Adele", 295.), &database).unwrap().id, "b.flac");
        assert!(own(&song("Someone Like You", "Adele", 285.), &database).is_none());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quality_ranks_hi_res_over_lossless_over_lossy() {
        let flac_hd = Track { codec: "FLAC".into(), bit_depth: 24, sample_rate: 96_000, ..Track::default() };
        let flac_cd = Track { codec: "FLAC".into(), bit_depth: 16, sample_rate: 44_100, bitrate: 900_000, ..Track::default() };
        let aac = Track { codec: "AAC".into(), bitrate: 320_000, ..Track::default() };
        assert_eq!((rank(&flac_hd), rank(&flac_cd), rank(&aac)), (3, 2, 1));
        assert_eq!((tidal_rank("LOSSLESS HIRES_LOSSLESS"), tidal_rank("LOSSLESS"), tidal_rank("HIGH")), (3, 2, 1));
    }

    #[test]
    fn keeping_skips_what_you_have_unless_tidal_is_better_and_takes_one_edition() {
        let dir = std::env::temp_dir().join(format!("rillune-have-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let database = dir.join("library.sqlite");
        let store = crate::store::Store::open(&database).unwrap();
        // A CD-quality lossless file of "Owned" is already in the library.
        let path = dir.join("owned.flac");
        std::fs::write(&path, b"x").unwrap();
        let mine = Track { id: "owned.flac".into(), source: "Local".into(), location: path.to_string_lossy().into(), codec: "FLAC".into(), bit_depth: 16, sample_rate: 44_100, bitrate: 900_000, ..song("Owned", "Artist", 200.) };
        store.upsert(&mine).unwrap();
        drop(store);
        let connection = library_db(&database).unwrap();

        let tidal = |title: &str, tags: &str| Track { source: crate::source::tidal::SOURCE.into(), quality: tags.into(), ..song(title, "Artist", if title == "Owned" { 200. } else { 180. }) };
        // Owned at CD quality: TIDAL lossless is no better, hi-res is; a new song is not owned.
        assert_eq!(have_in(&connection, &tidal("Owned", "LOSSLESS")), Have::Yes);
        assert_eq!(have_in(&connection, &tidal("Owned", "HIRES_LOSSLESS")), Have::Lesser);
        assert_eq!(have_in(&connection, &tidal("New", "LOSSLESS")), Have::No);

        // A batch with a duplicate edition: one of each recording, the best TIDAL has.
        let batch = vec![
            tidal("New", "LOSSLESS"),
            tidal("New", "HIRES_LOSSLESS"),
            tidal("Owned", "LOSSLESS"),
            tidal("Owned", "HIRES_LOSSLESS"),
        ];
        let editions = best_editions(batch);
        assert_eq!(editions.len(), 2);
        assert!(editions.iter().all(|t| t.quality.contains("HIRES")));
        // Keeping drops "Owned" only when TIDAL is no better than the CD file.
        let kept: Vec<_> = editions.iter().cloned().filter(|t| !matches!(have_in(&connection, t), Have::Yes)).collect();
        assert_eq!(kept.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["New", "Owned"]);
        let lossless_only: Vec<_> = vec![tidal("Owned", "LOSSLESS")].into_iter().filter(|t| !matches!(have_in(&connection, t), Have::Yes)).collect();
        assert!(lossless_only.is_empty(), "an owned CD track is not kept again at the same quality");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
