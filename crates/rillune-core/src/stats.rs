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
         CREATE INDEX IF NOT EXISTS plays_at ON plays(at);
         CREATE TABLE IF NOT EXISTS listened(id TEXT NOT NULL, at INTEGER NOT NULL, seconds REAL NOT NULL);
         CREATE INDEX IF NOT EXISTS listened_at ON listened(at);",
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
                crate::secret::log(format_args!("Rillune play log: {error}"));
            }
        }
        Err(error) => crate::secret::log(format_args!("Rillune play log: {error}")),
    }
}

/// The same on a thread of its own, where a window counts a play: the log is opened and
/// written there, and what the library's journal holds is put away after it.
pub fn log_play_soon(log: PathBuf, library: Option<PathBuf>, id: String, at: i64) {
    let _ = std::thread::Builder::new().name("rillune-played".into()).spawn(move || {
        log_play(&log, &id, at);
        if let Some(library) = library {
            crate::store::Store::settle(&library);
        }
    });
}

/// How long a song was really heard, up to now.
pub fn log_listened(path: &Path, id: &str, at: i64, seconds: f64) {
    let written = open_log(path).and_then(|c| c.execute("INSERT INTO listened(id, at, seconds) VALUES(?1, ?2, ?3)", rusqlite::params![id, at, seconds]));
    if let Err(error) = written {
        crate::secret::log(format_args!("Rillune play log: {error}"));
    }
}

/// Since when it is known how long songs were heard, and how long that was since `since`.
pub fn listened(path: &Path, since: i64) -> (Option<i64>, f64) {
    if !path.is_file() {
        return (None, 0.);
    }
    let Ok(connection) = open_log(path) else { return (None, 0.) };
    let start = connection.query_row("SELECT min(at - CAST(seconds AS INTEGER)) FROM listened", [], |r| r.get(0)).unwrap_or_default();
    let seconds = connection.query_row("SELECT total(seconds) FROM listened WHERE at >= ?1", [since], |r| r.get(0)).unwrap_or_default();
    (start, seconds)
}

/// Adds up how long each song is heard: by the clock, only while something sounds.
pub struct Listening {
    log: Option<PathBuf>,
    id: String,
    seconds: f64,
    last: std::time::Instant,
    sounded: bool,
    writer: Option<Writer>,
}
type Writer = (std::sync::mpsc::Sender<(String, i64, f64)>, Option<std::thread::JoinHandle<()>>);
impl Listening {
    /// How much is kept in memory at most before it is written down.
    const KEEP: f64 = 30.;

    pub fn new(log: Option<PathBuf>) -> Self {
        Self { log, id: String::new(), seconds: 0., last: std::time::Instant::now(), sounded: false, writer: None }
    }
    /// What plays at `now`, and whether it sounds.
    pub fn look(&mut self, now: std::time::Instant, id: Option<&str>, sounds: bool) {
        let passed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        // A computer that slept in between heard nothing.
        if self.sounded && passed < 5. {
            self.seconds += passed;
        }
        self.sounded = sounds;
        let other = id.is_some_and(|id| id != self.id);
        if other || !sounds || self.seconds >= Self::KEEP {
            self.keep(false);
        }
        if other {
            self.id = id.unwrap_or_default().to_owned();
        }
    }
    /// Writes down what was heard. On a thread of its own, so that no disk holds up the
    /// sound; the last time it is waited for.
    pub fn keep(&mut self, last: bool) {
        if let Some(log) = &self.log
            && self.seconds > 0.
            && !self.id.is_empty()
        {
            let log = log.clone();
            let (to, _) = self.writer.get_or_insert_with(|| {
                let (to, what) = std::sync::mpsc::channel::<(String, i64, f64)>();
                let work = std::thread::Builder::new().name("rillune-listened".into()).spawn(move || {
                    for (id, at, seconds) in what {
                        log_listened(&log, &id, at, seconds);
                    }
                });
                (to, work.ok())
            });
            let _ = to.send((self.id.clone(), crate::integrations::unix_now(), std::mem::take(&mut self.seconds)));
        }
        if last
            && let Some((to, work)) = self.writer.take()
        {
            drop(to);
            if let Some(work) = work {
                let _ = work.join();
            }
        }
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

const ONE: &str = "SELECT data FROM tracks WHERE id=?1";

/// Build the report for a range from the library and the play log.
pub fn report(data: &Path, range: &str, now: i64) -> Report {
    let database = data.join("library.sqlite");
    let log = log_path(data);
    let heard = history(&database);
    let start = log_start(&log);
    let reach = RANGES.iter().find(|(name, _)| *name == range).and_then(|(_, r)| *r);
    let logged = reach.map(|r| logged_since(&log, now - r)).unwrap_or_default();
    let counts = counts_in_range(&heard, &logged, start, now, reach);
    // The songs themselves, and none but those that count.
    let mut songs: HashMap<String, crate::model::Track> = HashMap::new();
    if let Ok(connection) = rusqlite::Connection::open_with_flags(
        &database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        let _ = connection.busy_timeout(std::time::Duration::from_secs(2));
        if let Ok(mut statement) = connection.prepare(ONE) {
            for id in counts.keys() {
                if let Ok(data) = statement.query_row([id], |r| r.get::<_, String>(0))
                    && let Some(track) = crate::store::written(&data)
                {
                    songs.insert(id.clone(), track);
                }
            }
        }
    }
    let counts: HashMap<String, u32> = counts.into_iter().filter(|(id, _)| songs.contains_key(id)).collect();
    let artists = by_artist(&counts, &|id| songs.get(id).map(|t| t.artist.clone()));
    // Only who is shown needs a cover, of the song of theirs that was played most: whether a
    // file is there is asked of the disk.
    let ranked = top(&artists, 30);
    let mut cover_of: HashMap<&str, Option<PathBuf>> = ranked.iter().map(|(name, _)| (name.as_str(), None)).collect();
    for (id, _) in top(&counts, usize::MAX) {
        if let Some(track) = songs.get(&id)
            && let Some(cover) = cover_of.get_mut(track.artist.trim())
            && cover.is_none()
        {
            *cover = track.cover.clone().filter(|c| c.is_file());
        }
    }
    Report {
        range: range.to_string(),
        plays: counts.values().sum(),
        seconds: {
            // As long as it really sounded. Before that was written down, a play is taken
            // for the whole song.
            let (known, seconds) = listened(&log, reach.map_or(0, |r| now - r));
            let counted = known.map(|from| logged_since(&log, from)).unwrap_or_default();
            let before = |id: &String, n: u32| n.saturating_sub(counted.get(id).copied().unwrap_or(0));
            let guessed: f64 = counts.iter().map(|(id, n)| songs.get(id).map_or(0., |t| t.duration.max(0.)) * f64::from(before(id, *n))).sum();
            seconds + guessed
        },
        distinct_songs: counts.len(),
        distinct_artists: artists.len(),
        songs: top(&counts, 50)
            .into_iter()
            .filter_map(|(id, n)| songs.get(&id).cloned().map(|t| (t, n)))
            .collect(),
        artists: ranked
            .iter()
            .map(|(name, n)| (name.clone(), *n, cover_of.get(name.as_str()).cloned().flatten()))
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
    fn only_what_sounds_is_counted() {
        let path = std::env::temp_dir().join(format!("rillune-listened-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut l = Listening::new(Some(path.clone()));
        let t0 = std::time::Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        l.last = t0;
        l.look(at(0), Some("a"), true);
        l.look(at(2000), Some("a"), true);
        // paused for a while, and goes on
        l.look(at(4000), Some("a"), false);
        l.look(at(60_000), Some("a"), true);
        l.look(at(61_000), Some("a"), true);
        // the computer slept
        l.look(at(400_000), Some("a"), true);
        l.look(at(401_000), Some("b"), true);
        l.look(at(404_000), Some("b"), true);
        l.keep(true);
        let (since, seconds) = listened(&path, 0);
        assert!((seconds - 9.).abs() < 0.01, "{seconds}");
        assert!(since.is_some());
        assert_eq!(listened(&path, i64::MAX).1, 0.);
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", path.display()));
        }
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

    /// The songs that were heard are read, not the whole library to find them: opening the
    /// Stats page did, with every cover looked for on the disk.
    #[test]
    fn a_report_reads_only_what_was_heard() {
        let dir = std::env::temp_dir().join(format!("rillune-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cover = dir.join("c.jpg");
        std::fs::write(&cover, b"x").unwrap();
        let store = crate::store::Store::open(&dir.join("library.sqlite")).unwrap();
        let song = |id: &str, artist: &str, cover: Option<PathBuf>| crate::model::Track { id: id.into(), title: id.into(), artist: artist.into(), duration: 100., cover, ..Default::default() };
        store.ingest_all(&[song("a", "Kai", Some(dir.join("gone.jpg"))), song("b", "Kai ", Some(cover.clone())), song("c", "Zara", None), song("never", "Ada", None)]).unwrap();
        for (id, artist, times) in [("a", "Kai", 3), ("b", "Kai ", 1), ("c", "Zara", 2)] {
            (0..times).for_each(|_| store.heard(&song(id, artist, None), false).unwrap());
        }
        let r = report(&dir, "All time", crate::integrations::unix_now());
        assert_eq!((r.plays, r.distinct_songs, r.distinct_artists), (6, 3, 2));
        assert_eq!(r.songs.iter().map(|(t, n)| format!("{}{n}", t.id)).collect::<String>(), "a3c2b1");
        assert_eq!(r.artists, [("Kai".to_owned(), 4, Some(cover)), ("Zara".to_owned(), 2, None)]);
        assert!((r.seconds - 600.).abs() < 0.1);
        let c = rusqlite::Connection::open(dir.join("library.sqlite")).unwrap();
        let how: String = c.query_row(&format!("EXPLAIN QUERY PLAN {ONE}"), ["a"], |r| r.get(3)).unwrap();
        assert!(how.contains("SEARCH tracks USING INDEX"), "{how}");
        drop((store, c));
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
