//! Playlists: what would suit one, what is in it twice, its order, and handing it on as
//! text to paste or as a file other players read.

use crate::{
    model::{Track, similar},
    recommend::{service_radio, song_key},
    source::{Filter, norm, ytm},
    work::Ticket,
};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

/// Suggestions shown at once.
pub const IDEAS: usize = 10;
/// Songs of the playlist that are asked about. More says little more and takes longer.
const SEEDS: usize = 8;
/// Of one artist, at most this many among the ideas.
const ONE_ARTIST: usize = 2;

/// The songs that speak for a playlist: spread over all of it, so that a long list is
/// not judged by its beginning, with a second look at what was added last.
pub fn seeds(tracks: &[Track], rng: &mut fastrand::Rng) -> Vec<Track> {
    if tracks.len() <= SEEDS {
        return tracks.to_vec();
    }
    let late = 3;
    let mut out: Vec<usize> = Vec::new();
    for i in 0..SEEDS - late {
        let (from, to) = (i * tracks.len() / (SEEDS - late), (i + 1) * tracks.len() / (SEEDS - late));
        out.push(rng.usize(from..to.max(from + 1)));
    }
    let tail = (tracks.len() / 5).max(late);
    for _ in 0..late {
        out.push(tracks.len() - 1 - rng.usize(..tail));
    }
    out.sort_unstable();
    out.dedup();
    out.into_iter().map(|i| tracks[i].clone()).collect()
}

/// One list of answers for each seed, best first. Online the services are asked, all at
/// once; what they cannot say the library answers. An empty playlist has a `name` to go
/// by, unless it is the one it was given, and the seeds are what was heard lately.
pub fn gather(name: Option<&str>, seeds: &[Track], pool: &[Track], online: bool, ticket: &Ticket) -> Vec<Vec<Track>> {
    let mut lists: Vec<Vec<Track>> = Vec::new();
    if online && !seeds.is_empty() {
        lists = std::thread::scope(|s| {
            let asked: Vec<_> = seeds.iter().map(|seed| s.spawn(move || service_radio(seed, "Balanced", ticket).unwrap_or_default())).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_default()).collect()
        });
    }
    let name = name.map(str::trim).filter(|n| !n.is_empty() && !n.starts_with("My playlist"));
    if online && let Some(name) = name {
        // Asked for by name, so it counts for more than what happens to have been heard.
        let found = ytm::search(name, Filter::Songs, ticket).map(|f| f.tracks).unwrap_or_default();
        lists.extend([found.clone(), found.clone(), found]);
    }
    let have: Vec<String> = seeds.iter().map(|t| t.id.clone()).collect();
    lists.extend(seeds.iter().map(|seed| similar(seed, pool, &have, 25, "Balanced")));
    if lists.iter().all(Vec::is_empty) {
        lists.push(pool.to_vec());
    }
    lists
}

/// The best of what was gathered: what several seeds lead to first, at most two songs of
/// one artist, and none that is in the playlist, hidden, or was shown before.
pub fn pick(lists: Vec<Vec<Track>>, tracks: &[Track], shown: &HashSet<String>, blocked: &[String], count: usize) -> Vec<Track> {
    let inside: HashSet<String> = tracks.iter().map(song_key).collect();
    let ids: HashSet<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
    let blocked: HashSet<String> = blocked.iter().map(|a| norm(a)).collect();
    let mut found: HashMap<String, (f64, usize, Track)> = HashMap::new();
    let mut order = 0;
    for list in lists {
        for (rank, track) in list.into_iter().enumerate() {
            let key = song_key(&track);
            if track.id.is_empty()
                || track.blocked
                || ids.contains(track.id.as_str())
                || inside.contains(&key)
                || shown.contains(&key)
                || blocked.contains(&norm(&track.artist))
            {
                continue;
            }
            let worth = 1. / (1. + rank as f64 * 0.12);
            order += 1;
            found.entry(key).or_insert((0., order, track)).0 += worth;
        }
    }
    let mut all: Vec<(f64, usize, Track)> = found.into_values().collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut of: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for (_, _, track) in all {
        let artist = norm(&track.artist);
        let n = of.entry(artist.clone()).or_default();
        if !artist.is_empty() && *n >= ONE_ARTIST {
            continue;
        }
        *n += 1;
        out.push(track);
        if out.len() == count {
            break;
        }
    }
    out
}

/// What marks a song as shown, to pass back to `pick`.
pub fn mark(track: &Track) -> String {
    song_key(track)
}

/// Where a song stands a second time: the same recording, whatever upload it came from.
pub fn doubles(tracks: &[Track]) -> Vec<usize> {
    let mut seen = HashSet::new();
    let mut ids = HashSet::new();
    tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            let again = !ids.insert(t.id.clone());
            let same = !t.title.trim().is_empty() && !t.artist.trim().is_empty() && !seen.insert(song_key(t));
            again || same
        })
        .map(|(i, _)| i)
        .collect()
}

/// The list with what stood at `from` standing together before what stood at `to`.
pub fn moved<T>(list: Vec<T>, from: &[usize], to: usize) -> Vec<T> {
    let (mut before, mut taken, mut after) = (Vec::new(), Vec::new(), Vec::new());
    for (i, x) in list.into_iter().enumerate() {
        match (from.contains(&i), i < to) {
            (true, _) => taken.push(x),
            (_, true) => before.push(x),
            _ => after.push(x),
        }
    }
    before.extend(taken);
    before.extend(after);
    before
}

/// The songs a search of this playlist leaves.
pub fn find(tracks: &[Track], words: &str) -> Vec<usize> {
    let words: Vec<String> = words.split_whitespace().map(norm).filter(|w| !w.is_empty()).collect();
    tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            let text = norm(&format!("{} {} {}", t.title, t.artist, t.album));
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .map(|(i, _)| i)
        .collect()
}

/// The songs as words: one to a line, with a link where there is one.
pub fn as_text(name: &str, tracks: &[Track]) -> String {
    let mut out = format!("{name}\n\n");
    for (i, t) in tracks.iter().enumerate() {
        let _ = write!(out, "{}. {}", i + 1, t.title);
        if !t.artist.is_empty() {
            let _ = write!(out, " \u{2013} {}", t.artist);
        }
        // Where a file is on this computer is nobody else's business.
        if t.location.starts_with("https://") {
            let _ = write!(out, "  {}", t.location);
        }
        out.push('\n');
    }
    out
}

/// What other players read. `kind` is the file's extension.
pub fn as_file(kind: &str, name: &str, tracks: &[Track]) -> String {
    let one = |s: &str| s.replace(['\r', '\n'], " ");
    // Another player needs to know where a file lies, and gets that in an M3U. In a table that
    // is shown to others it only says what the listener is called on this computer.
    let place = |t: &'_ Track| if t.is_local() { String::new() } else { t.location.clone() };
    match kind {
        "csv" => {
            let cell = |s: &str| {
                // A cell that begins like a formula would be run by a spreadsheet.
                let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_owned() };
                format!("\"{}\"", one(&s).replace('"', "\"\""))
            };
            let mut out = "Title,Artist,Album,Seconds,Source,Location\n".to_owned();
            for t in tracks {
                let _ = writeln!(out, "{},{},{},{},{},{}", cell(&t.title), cell(&t.artist), cell(&t.album), t.duration.round() as u64, cell(&t.source), cell(&place(t)));
            }
            out
        }
        "json" => {
            let songs: Vec<serde_json::Value> = tracks
                .iter()
                .map(|t| serde_json::json!({"title": t.title, "artist": t.artist, "album": t.album, "duration": t.duration, "source": t.source, "location": place(t)}))
                .collect();
            serde_json::to_string_pretty(&serde_json::json!({"name": name, "tracks": songs})).unwrap_or_default()
        }
        _ => {
            let mut out = format!("#EXTM3U\n#PLAYLIST:{}\n", one(name));
            for t in tracks {
                let _ = writeln!(out, "#EXTINF:{},{} - {}\n{}", t.duration.round() as u64, one(&t.artist), one(&t.title), one(&t.location));
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs() -> Vec<Track> {
        vec![
            Track { title: "A \"b\"".into(), artist: "=cmd".into(), duration: 61.4, source: "YouTube Music".into(), location: "https://music.youtube.com/watch?v=x".into(), ..Track::default() },
            Track { title: "Own\nfile".into(), artist: "Me".into(), source: "Local".into(), location: "C:\\music\\a.flac".into(), ..Track::default() },
        ]
    }

    fn song(id: &str, artist: &str) -> Track {
        Track { id: id.into(), title: format!("Song {id}"), artist: artist.into(), source: "YouTube Music".into(), ..Track::default() }
    }

    #[test]
    fn ideas_hold_nothing_twice_nothing_inside_and_two_of_an_artist() {
        let inside = vec![song("a", "Ann"), song("b", "Bo")];
        let lists = vec![
            vec![song("a", "Ann"), song("c", "Cy"), song("d", "Cy"), song("e", "Cy"), song("f", "Fay")],
            vec![song("f", "Fay"), song("g", "Gus"), Track { blocked: true, ..song("h", "Hal") }, Track { id: "other".into(), ..song("b", "Bo") }],
        ];
        let out = pick(lists.clone(), &inside, &HashSet::new(), &["gus".into()], 10);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.iter().filter(|i| ["c", "d", "e"].contains(i)).count(), 2);
        assert!(!ids.contains(&"a") && !ids.contains(&"other") && !ids.contains(&"g") && !ids.contains(&"h"));
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
        // Found by two seeds: above what one seed found at the same place or better.
        assert_eq!(ids[0], "f");
        let shown: HashSet<String> = out.iter().map(mark).collect();
        assert!(pick(lists, &inside, &shown, &["gus".into()], 10).iter().all(|t| !ids.contains(&t.id.as_str())));
    }

    #[test]
    fn seeds_come_from_all_over_a_long_playlist_and_are_few() {
        let all: Vec<Track> = (0..5000).map(|i| song(&i.to_string(), "A")).collect();
        for s in 0..20 {
            let got: Vec<usize> = seeds(&all, &mut fastrand::Rng::with_seed(s)).iter().map(|t| t.id.parse().unwrap()).collect();
            assert!(got.len() <= SEEDS && got.iter().any(|i| *i < 1000) && got.iter().any(|i| *i >= 4000), "{got:?}");
        }
        assert!(seeds(&[], &mut fastrand::Rng::with_seed(1)).is_empty());
        assert_eq!(seeds(&all[..3], &mut fastrand::Rng::with_seed(1)).len(), 3);
    }

    #[test]
    fn an_empty_playlist_offline_is_answered_by_the_library() {
        let pool = vec![song("a", "Ann"), song("b", "Bo")];
        let lists = gather(Some("My playlist #1"), &[], &pool, false, &Ticket::detached());
        assert_eq!(pick(lists, &[], &HashSet::new(), &[], 10).len(), 2);
    }

    #[test]
    fn songs_move_together_and_nothing_is_lost() {
        let list = vec![0, 1, 2, 3, 4];
        assert_eq!(moved(list.clone(), &[0], 3), [1, 2, 0, 3, 4]);
        assert_eq!(moved(list.clone(), &[4], 0), [4, 0, 1, 2, 3]);
        assert_eq!(moved(list.clone(), &[1, 3], 5), [0, 2, 4, 1, 3]);
        assert_eq!(moved(list.clone(), &[2], 2), list);
        assert_eq!(moved(list.clone(), &[2], 99), [0, 1, 3, 4, 2]);
    }

    #[test]
    fn doubles_are_the_later_ones() {
        let all = vec![song("a", "Ann"), song("b", "Bo"), song("a", "Ann"), Track { id: "x".into(), ..song("b", "bo") }];
        assert_eq!(doubles(&all), [2, 3]);
        assert_eq!(find(&all, "bo SONG"), [1, 3]);
    }

    #[test]
    fn a_playlist_is_renamed_moved_and_put_back_with_every_song() {
        let root = std::env::temp_dir().join(format!("rillune-list-{}", std::process::id()));
        let mut db = crate::store::Store::open(&root.join("t.sqlite")).unwrap();
        let id = db.save_playlist(None, "One", &[song("a", "A"), song("b", "B"), song("c", "C")]).unwrap();
        db.save_playlist(None, "Two", &[]).unwrap();
        assert!(db.rename_playlist(id, "Two").is_err());
        db.rename_playlist(id, "Uno").unwrap();
        db.move_in_playlist(id, &[2], 0).unwrap();
        let ids = |db: &crate::store::Store| db.playlist(id).unwrap().into_iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(&db), ["c", "a", "b"]);
        let (name, kept) = db.kept_playlist(id).unwrap();
        db.drop_from_playlist(id, &[0, 2]).unwrap();
        assert_eq!(ids(&db), ["a"]);
        db.put_playlist(id, &name, &kept).unwrap();
        assert_eq!(ids(&db), ["c", "a", "b"]);
        db.delete_playlist(id).unwrap();
        db.put_playlist(id, &name, &kept).unwrap();
        assert_eq!((db.kept_playlist(id).unwrap().0.as_str(), ids(&db).len()), ("Uno", 3));
        drop(db);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn text_has_links_and_no_paths() {
        let text = as_text("Night", &songs());
        assert!(text.starts_with("Night\n\n1. A \"b\" \u{2013} =cmd  https://music.youtube.com/watch?v=x\n"));
        assert!(!text.contains("C:\\music"));
    }

    #[test]
    fn files_hold_every_song_and_nothing_a_spreadsheet_would_run() {
        let csv = as_file("csv", "Night", &songs());
        assert_eq!(csv.lines().count(), 3);
        assert!(csv.contains("\"A \"\"b\"\"\",\"'=cmd\",") && csv.contains("\"Own file\""));
        let m3u = as_file("m3u8", "Night", &songs());
        assert!(m3u.starts_with("#EXTM3U\n#PLAYLIST:Night\n#EXTINF:61,=cmd - A \"b\"\nhttps://"));
        let json: serde_json::Value = serde_json::from_str(&as_file("json", "Night", &songs())).unwrap();
        assert!(!csv.contains("music\\a.flac") && !json.to_string().contains("a.flac"), "where a file lies stays here");
        assert!(m3u.contains("C:\\music\\a.flac"), "another player here has to find it");
        assert_eq!((json["name"].as_str(), json["tracks"].as_array().map(Vec::len)), (Some("Night"), Some(2)));
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let dir = std::env::temp_dir().join(format!("rillune-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for kind in ["csv", "json"] {
            let path = dir.join(format!("Night.{kind}"));
            std::fs::write(&path, as_file(kind, "Night", &songs())).unwrap();
            let (_, tracks) = crate::imports::playlist_file(&path).unwrap();
            assert_eq!(tracks.len(), 2, "{kind}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
