//! What the listener has played: play counts for every song from the library's own
//! history, and a log of each play with its time, kept beside the library, so the
//! Stats page can rank songs and artists over the last four weeks, six months or all
//! time.
//!
//! The library's history table keeps one row per song (the last time it was played
//! and how many times in all), which answers "all time" but not "this month". So from
//! now on each play is also written to `plays.sqlite` with its time. Before the log
//! existed, a song counts in a window only if it was last played inside it, and then
//! with its whole count: the closest honest reading of what there is.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// One song's plays as the history knows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub count: u32,
    pub last: i64,
}

/// Every song's play count and last play, from the library's history table.
pub fn history(database: &Path) -> HashMap<String, Heard> {
    let Ok(connection) = rusqlite::Connection::open_with_flags(
        database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return HashMap::new();
    };
    let _ = connection.busy_timeout(std::time::Duration::from_secs(2));
    connection
        .prepare("SELECT id, coalesce(count,0), coalesce(played,0) FROM history")
        .and_then(|mut st| {
            st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Heard {
                        count: r.get::<_, i64>(1)?.max(0) as u32,
                        last: r.get::<_, i64>(2)?,
                    },
                ))
            })?
            .collect()
        })
        .unwrap_or_default()
}

/// The play log beside the library.
pub fn log_path(data: &Path) -> PathBuf {
    data.join("plays.sqlite")
}

fn open_log(path: &Path) -> rusqlite::Result<rusqlite::Connection> {
    let connection = rusqlite::Connection::open(path)?;
    connection.busy_timeout(std::time::Duration::from_secs(2))?;
    connection.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS plays(id TEXT NOT NULL, at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS plays_at ON plays(at);",
    )?;
    Ok(connection)
}

/// Write down that a song was played to the end, now.
pub fn log_play(path: &Path, id: &str, at: i64) {
    match open_log(path) {
        Ok(connection) => {
            if let Err(error) =
                connection.execute("INSERT INTO plays(id, at) VALUES(?1, ?2)", rusqlite::params![id, at])
            {
                eprintln!("Rillune play log: {error}");
            }
        }
        Err(error) => eprintln!("Rillune play log: {error}"),
    }
}

/// Plays per song since `since` (Unix seconds), from the log.
pub fn logged_since(path: &Path, since: i64) -> HashMap<String, u32> {
    if !path.is_file() {
        return HashMap::new();
    }
    let Ok(connection) = open_log(path) else {
        return HashMap::new();
    };
    connection
        .prepare("SELECT id, count(*) FROM plays WHERE at >= ?1 GROUP BY id")
        .and_then(|mut st| {
            st.query_map([since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u32)))?
                .collect()
        })
        .unwrap_or_default()
}

/// Each play with its time since `since`, the oldest first.
pub fn plays_since(path: &Path, since: i64) -> Vec<(String, i64)> {
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(connection) = open_log(path) else { return Vec::new() };
    connection
        .prepare("SELECT id, at FROM plays WHERE at >= ?1 ORDER BY at LIMIT 60000")
        .and_then(|mut st| st.query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .unwrap_or_default()
}

/// When the log started, if it has anything in it.
pub fn log_start(path: &Path) -> Option<i64> {
    if !path.is_file() {
        return None;
    }
    open_log(path)
        .ok()?
        .query_row("SELECT min(at) FROM plays", [], |r| r.get::<_, Option<i64>>(0))
        .ok()
        .flatten()
}

/// A day, as it is written everywhere: 2026-11-29.
pub fn date(seconds: u64) -> String {
    if seconds == 0 {
        return String::new();
    }
    // Days to a civil date (Howard Hinnant's algorithm).
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The ranges the Stats page offers, with how far back each reaches.
pub const RANGES: [(&str, Option<i64>); 3] = [
    ("4 weeks", Some(28 * 86_400)),
    ("6 months", Some(182 * 86_400)),
    ("All time", None),
];

/// Plays per song inside a range ending `now`: the log where it reaches, and for
/// the time before the log began, the history's count for songs last played then.
pub fn counts_in_range(
    history: &HashMap<String, Heard>,
    logged: &HashMap<String, u32>,
    log_start: Option<i64>,
    now: i64,
    reach: Option<i64>,
) -> HashMap<String, u32> {
    let Some(reach) = reach else {
        return history
            .iter()
            .filter(|(_, h)| h.count > 0)
            .map(|(id, h)| (id.clone(), h.count))
            .collect();
    };
    let since = now - reach;
    let mut counts = logged.clone();
    // Before the log began only the history speaks, and only for songs whose last
    // play falls inside the window and before the log started.
    let gap_end = log_start.unwrap_or(i64::MAX);
    if since < gap_end {
        for (id, heard) in history {
            if heard.count > 0 && heard.last >= since && heard.last < gap_end {
                *counts.entry(id.clone()).or_default() += heard.count;
            }
        }
    }
    counts
}

/// The top `limit` ids by count, ties broken by id so the order is stable.
pub fn top(counts: &HashMap<String, u32>, limit: usize) -> Vec<(String, u32)> {
    let mut ranked: Vec<(String, u32)> = counts
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(id, n)| (id.clone(), *n))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(limit);
    ranked
}

/// Song counts summed per artist, given each song's artist.
pub fn by_artist(
    counts: &HashMap<String, u32>,
    artist_of: &dyn Fn(&str) -> Option<String>,
) -> HashMap<String, u32> {
    let mut artists: HashMap<String, u32> = HashMap::new();
    for (id, n) in counts {
        if let Some(artist) = artist_of(id).filter(|a| !a.trim().is_empty()) {
            *artists.entry(artist.trim().to_string()).or_default() += n;
        }
    }
    artists
}

/// What the Stats page shows for one range.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub range: String,
    /// The top songs with their plays.
    pub songs: Vec<(crate::model::Track, u32)>,
    /// The top artists: name, plays, a cover from one of their songs.
    pub artists: Vec<(String, u32, Option<PathBuf>)>,
    pub plays: u32,
    pub seconds: f64,
    pub distinct_songs: usize,
    pub distinct_artists: usize,
    /// When the timestamped log began, if it has.
    pub logged_from: Option<i64>,
}

/// Build the report for a range from the library and the play log.
pub fn report(data: &Path, range: &str, now: i64) -> Report {
    let database = data.join("library.sqlite");
    let log = log_path(data);
    let heard = history(&database);
    let start = log_start(&log);
    let reach = RANGES.iter().find(|(name, _)| *name == range).and_then(|(_, r)| *r);
    let logged = reach.map(|r| logged_since(&log, now - r)).unwrap_or_default();
    let counts = counts_in_range(&heard, &logged, start, now, reach);
    // The songs themselves, read once from the catalogue for the ids that count.
    let mut songs: HashMap<String, crate::model::Track> = HashMap::new();
    if let Ok(connection) = rusqlite::Connection::open_with_flags(
        &database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        let _ = connection.busy_timeout(std::time::Duration::from_secs(2));
        if let Ok(mut statement) = connection.prepare("SELECT id, data FROM tracks") {
            if let Ok(rows) = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                for (id, data) in rows.flatten() {
                    if counts.contains_key(&id)
                        && let Ok(track) = serde_json::from_str::<crate::model::Track>(&data)
                    {
                        songs.insert(id, track);
                    }
                }
            }
        }
    }
    let counts: HashMap<String, u32> = counts.into_iter().filter(|(id, _)| songs.contains_key(id)).collect();
    let artists = by_artist(&counts, &|id| songs.get(id).map(|t| t.artist.clone()));
    let mut cover_of: HashMap<String, PathBuf> = HashMap::new();
    for track in songs.values() {
        if let Some(cover) = track.cover.clone().filter(|c| c.is_file()) {
            cover_of.entry(track.artist.trim().to_string()).or_insert(cover);
        }
    }
    Report {
        range: range.to_string(),
        plays: counts.values().sum(),
        seconds: counts
            .iter()
            .map(|(id, n)| songs.get(id).map_or(0., |t| t.duration.max(0.)) * f64::from(*n))
            .sum(),
        distinct_songs: counts.len(),
        distinct_artists: artists.len(),
        songs: top(&counts, 50)
            .into_iter()
            .filter_map(|(id, n)| songs.get(&id).cloned().map(|t| (t, n)))
            .collect(),
        artists: top(&artists, 30)
            .into_iter()
            .map(|(name, n)| {
                let cover = cover_of.get(&name).cloned();
                (name, n, cover)
            })
            .collect(),
        logged_from: start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(count: u32, last: i64) -> Heard {
        Heard { count, last }
    }

    #[test]
    fn all_time_is_the_history_count() {
        let mut h = HashMap::new();
        h.insert("a".to_string(), heard(5, 10));
        h.insert("b".to_string(), heard(0, 10));
        let counts = counts_in_range(&h, &HashMap::new(), None, 1_000, None);
        assert_eq!(counts.get("a"), Some(&5));
        assert!(!counts.contains_key("b"));
    }

    #[test]
    fn a_window_counts_the_log_and_what_came_before_it() {
        let day = 86_400;
        let now = 100 * day;
        let mut h = HashMap::new();
        h.insert("old".to_string(), heard(9, now - 60 * day)); // outside four weeks
        h.insert("recent".to_string(), heard(3, now - 20 * day)); // before the log, inside
        h.insert("logged".to_string(), heard(7, now - day)); // after the log began
        let mut logged = HashMap::new();
        logged.insert("logged".to_string(), 2);
        let start = Some(now - 10 * day);
        let counts = counts_in_range(&h, &logged, start, now, Some(28 * day));
        assert_eq!(counts.get("old"), None);
        assert_eq!(counts.get("recent"), Some(&3));
        assert_eq!(counts.get("logged"), Some(&2), "the log alone speaks once it exists");
    }

    #[test]
    fn the_log_writes_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("rillune-plays-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = log_path(&dir);
        log_play(&path, "x", 100);
        log_play(&path, "x", 200);
        log_play(&path, "y", 50);
        let since = logged_since(&path, 90);
        assert_eq!(since.get("x"), Some(&2));
        assert_eq!(since.get("y"), None);
        assert_eq!(log_start(&path), Some(50));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ranking_is_by_count_then_name_and_artists_add_up() {
        let mut counts = HashMap::new();
        counts.insert("b".to_string(), 3);
        counts.insert("a".to_string(), 3);
        counts.insert("c".to_string(), 9);
        counts.insert("d".to_string(), 0);
        assert_eq!(
            top(&counts, 3),
            vec![("c".to_string(), 9), ("a".to_string(), 3), ("b".to_string(), 3)]
        );
        let artists = by_artist(&counts, &|id| match id {
            "a" | "b" => Some("Kai".into()),
            "c" => Some("Zara".into()),
            _ => None,
        });
        assert_eq!(artists.get("Kai"), Some(&6));
        assert_eq!(artists.get("Zara"), Some(&9));
    }
}
