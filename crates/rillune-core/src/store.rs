use crate::model::{Queue, Settings, Track};
use anyhow::{Context, Result};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, ToSql, params};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// The one way a record is written, so a single ingest and a batch cannot drift
/// apart.
const UPSERT: &str = "INSERT INTO tracks VALUES(?1,?2,?3,?4,?5,?6,?7) \
    ON CONFLICT(id) DO UPDATE SET title=excluded.title,artist=excluded.artist,\
    album=excluded.album,modified=excluded.modified,data=excluded.data";

/// What a catalogue already knows beats what a fresh lookup just found: likes,
/// blocks, play counts and a cover that was already fetched stay put, and so do
/// the technical facts of a file whose tags could not be read a second time.
fn merge(old: Option<Track>, mut t: Track) -> Track {
    let Some(old) = old else { return t };
    t.liked = old.liked;
    t.blocked = old.blocked;
    t.plays = old.plays;
    t.skips = old.skips;
    if t.cover.is_none() {
        t.cover = old.cover;
    }
    // A copy from before its file's gaps were looked up does not open them again.
    if t.is_local() && t.modified == old.modified && t.artist.trim().is_empty() && !old.artist.is_empty() {
        t.title.clone_from(&old.title);
        t.artist.clone_from(&old.artist);
    }
    if t.is_local() && t.modified == old.modified && t.album.trim().is_empty() {
        t.album.clone_from(&old.album);
        if t.thumbnail.is_empty() {
            t.thumbnail.clone_from(&old.thumbnail);
        }
    }
    if t.codec.is_empty() {
        t.codec = old.codec;
        t.bitrate = old.bitrate;
        t.sample_rate = old.sample_rate;
        t.bit_depth = old.bit_depth;
    }
    t
}

/// The accent of older versions and of Rillune Night, moved to the default once.
const OLD_ACCENT: &str = "#B69DF8";

/// What a list shows: everything but what the listener hid. Written the same everywhere, since
/// the indexes hold the answer for these very words. A row that cannot be read is hidden: asked
/// without a look at that first, one of them fails the list, the index and the start.
macro_rules! hidden {
    () => {
        "CASE WHEN json_valid(data) THEN coalesce(json_extract(data,'$.blocked'),0) ELSE 1 END"
    };
}
macro_rules! shown {
    () => {
        concat!(hidden!(), "=0")
    };
}
macro_rules! liked {
    () => {
        "CASE WHEN json_valid(data) THEN json_extract(data,'$.liked') END=1"
    };
}
const SHOWN: &str = shown!();
const LIKED: &str = liked!();
/// The songs somebody is credited on beside others, by name: ?1 as it stands in the song, which
/// is looked for first and opens nearly none of them, and ?2 as it is. It reads every song, so
/// it is asked only for a name that has no songs of its own.
const CREDITED: &str = "instr(data,?1)>0 AND EXISTS(SELECT 1 FROM json_each(CASE WHEN json_valid(data) THEN data ELSE '{}' END,'$.credits') c WHERE json_extract(c.value,'$.name')=?2)";
fn quoted(name: &str) -> String {
    serde_json::to_string(name).unwrap_or_default()
}

/// Every list, count and search is read out of one of these, without opening the songs it does
/// not show: with 50,000 songs that was a tenth of a second each time.
const INDEXES: [(&str, &str); 6] = [
    ("song_title", concat!("tracks(title COLLATE NOCASE,artist,album,local,", hidden!(), ")")),
    ("song_artist", concat!("tracks(artist COLLATE NOCASE,title COLLATE NOCASE,artist,", hidden!(), ")")),
    ("song_album", concat!("tracks(album COLLATE NOCASE,title COLLATE NOCASE,album,", hidden!(), ")")),
    ("song_added", concat!("tracks(modified DESC,title COLLATE NOCASE,local,", hidden!(), ")")),
    ("song_liked", concat!("tracks(modified DESC,title COLLATE NOCASE) WHERE ", liked!(), " AND ", shown!())),
    ("heard_last", "history(played DESC)"),
];
/// Those of older versions, which the ones above answer for as well.
const OLD_INDEXES: [&str; 3] = ["track_title", "track_artist", "track_album"];

/// The songs a listener hears, the last first, and what joined the library last.
const HISTORY: &str = "SELECT t.data FROM history h JOIN tracks t ON t.id=h.id ORDER BY h.played DESC LIMIT 200";
const HEARD: &str = "SELECT t.data,h.played,h.count,h.skips FROM history h JOIN tracks t ON t.id=h.id ORDER BY h.played DESC LIMIT ?1";
const NEWEST: &str = "SELECT data FROM tracks ORDER BY modified DESC LIMIT ?1";
const LIKED_LAST: &str = concat!("SELECT data FROM tracks WHERE ", liked!(), " AND ", shown!(), " ORDER BY modified DESC LIMIT ?1");

/// Artists or records, each with how many songs it has, in the order they are listed.
pub type Groups = Arc<Vec<(String, usize)>>;

pub struct Store {
    connection: Connection,
    /// The artists and the records as they were last counted, and what the file was like then.
    /// They are asked for with every song that starts, and hardly ever others.
    groups: RefCell<[Option<(i64, Groups)>; 2]>,
    #[cfg(test)]
    counted: std::cell::Cell<usize>,
    /// How many times songs were written, one or many at once.
    #[cfg(test)]
    written: std::cell::Cell<usize>,
}
/// The shape of the library this Rillune writes.
const VERSION: i64 = 3;
/// How long somebody else may hold the library before the listener is told so.
const PATIENCE: Duration = Duration::from_secs(15);
/// The most one saved thing may take: a full queue of 5,000 songs from a service is about 5 MB.
const STATE: usize = 32 * 1024 * 1024;

fn code(error: &anyhow::Error) -> Option<ErrorCode> {
    error.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code)
}
/// Whether the library is only in use by somebody else.
fn busy(error: &anyhow::Error) -> bool {
    matches!(code(error), Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked))
}
/// A length without an end was once written as nothing at all, which is no number.
fn mended(data: &str) -> std::borrow::Cow<'_, str> {
    const LOST: &str = "\"duration\":null";
    if data.contains(LOST) { data.replace(LOST, "\"duration\":0.0").into() } else { data.into() }
}
/// The song that was written down so, if it can still be read.
pub(crate) fn written(data: &str) -> Option<Track> {
    serde_json::from_str(data).or_else(|_| serde_json::from_str(&mended(data))).ok()
}
/// The song in a row's first column. One that cannot be read is left out, so that the others
/// are still there; its row stays as it is.
fn song(row: &rusqlite::Row) -> Option<Track> {
    let found = row.get_ref(0).ok()?.as_str().ok().and_then(written);
    if found.is_none() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| crate::secret::log("Rillune library: a song in it cannot be read and is left out."));
    }
    found
}
fn songs(mut rows: rusqlite::Rows) -> Result<Vec<Track>> {
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.extend(song(row));
    }
    Ok(out)
}
/// How many songs a playlist lists, without taking the list apart.
fn listed(ids: &str) -> usize {
    // Between two names stands `","`. Only a name with a quote of its own could hold that, and
    // then it is written with a backslash.
    match ids.trim() {
        "" | "[]" => 0,
        ids if ids.contains(['\\', ' ', '\n']) => serde_json::from_str::<Vec<serde::de::IgnoredAny>>(ids).map_or(0, |all| all.len()),
        ids => ids.matches("\",\"").count() + 1,
    }
}
/// Some of the songs a playlist lists: the others are passed over, not copied.
fn some_of(ids: &str, offset: usize, limit: usize) -> serde_json::Result<Vec<String>> {
    struct Part(usize, usize);
    impl<'de> serde::de::Visitor<'de> for Part {
        type Value = Vec<String>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a list of songs")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut all: A) -> Result<Vec<String>, A::Error> {
            let mut out = Vec::new();
            for _ in 0..self.0 {
                if all.next_element::<serde::de::IgnoredAny>()?.is_none() {
                    return Ok(out);
                }
            }
            while out.len() < self.1 {
                match all.next_element()? {
                    Some(id) => out.push(id),
                    None => return Ok(out),
                }
            }
            while all.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }
    serde::Deserializer::deserialize_seq(&mut serde_json::Deserializer::from_str(ids), Part(offset, limit))
}
/// TIDAL's songs are played and never kept, also not as a playlist of Rillune's.
fn only_played(track: &Track) -> bool {
    track.source.starts_with("TIDAL")
}

const ONLY_PLAYED: &str = "Songs from TIDAL are played, and not copied into a playlist.";

impl Store {
    /// The library in this file, made if there is none. While somebody else holds it, it is
    /// waited for. One that can only be read is opened to be read.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_within(path, PATIENCE)
    }
    fn open_within(path: &Path, patience: Duration) -> Result<Self> {
        std::fs::create_dir_all(path.parent().context("Missing data directory")?)?;
        let since = Instant::now();
        loop {
            let error = match Connection::open(path).map_err(anyhow::Error::from).and_then(Self::fresh) {
                Ok(store) => return Ok(store),
                Err(error) => error,
            };
            if busy(&error) {
                if since.elapsed() < patience {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                return Err(error.context("Another program is using the library"));
            }
            let kept_out = matches!(code(&error), Some(ErrorCode::ReadOnly | ErrorCode::CannotOpen | ErrorCode::PermissionDenied));
            if kept_out
                && path.is_file()
                && let Ok(store) = Self::only_to_read(path)
            {
                return Ok(store);
            }
            return Err(error);
        }
    }
    /// A library whose file or folder may not be written to.
    fn only_to_read(path: &Path) -> Result<Self> {
        let look = |connection: Connection| -> Result<Self> {
            connection.busy_timeout(Duration::from_secs(3))?;
            connection.prepare("SELECT 1 FROM tracks LIMIT 1")?.exists([])?;
            Ok(Self::over(connection))
        };
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let found = Connection::open_with_flags(path, flags).map_err(anyhow::Error::from).and_then(look);
        // The journal needs a file of its own, which cannot be made in a folder that is closed.
        // The library is all there without one, unless a journal lies beside it: then what is in
        // that would be missing, and it is not read past.
        let mut journal = path.as_os_str().to_owned();
        journal.push("-wal");
        if found.is_ok() || std::fs::metadata(journal).is_ok_and(|m| m.len() > 0) {
            return found;
        }
        let url = url::Url::from_file_path(path).map_err(|()| anyhow::anyhow!("Not a whole path"))?;
        look(Connection::open_with_flags(format!("{url}?immutable=1"), flags | OpenFlags::SQLITE_OPEN_URI)?)
    }
    /// Whether nothing can be written into this library.
    pub fn read_only(&self) -> bool {
        self.connection.is_readonly("main").unwrap_or(false)
    }
    /// What the listener should know about the library they opened, if anything.
    pub fn notice(&self) -> Option<String> {
        if self.read_only() {
            return Some("Your library can only be read here, so likes, plays and playlists are not kept.".into());
        }
        let version: i64 = self.connection.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0);
        (version > VERSION).then(|| "This library was last used by a newer Rillune. What that one added stays as it is.".into())
    }
    /// Open the catalogue the player will actually use. A database that cannot be
    /// read at all — truncated by a full disk, or left behind by a crash — must not
    /// take the whole app with it: the unreadable file stays exactly where it is, and
    /// a new one is opened beside it, with the reason handed back for the status
    /// line. If not even a new file can be opened, the session runs from memory,
    /// because a player that plays nothing is worse than one that forgets.
    /// A library that is only in use by somebody else is not damaged: nothing takes its place.
    pub fn open_resilient(path: &Path) -> Result<(Self, Option<String>)> {
        Self::resilient(path, PATIENCE)
    }
    fn resilient(path: &Path, patience: Duration) -> Result<(Self, Option<String>)> {
        match Self::open_within(path, patience) {
            Ok(store) => {
                // Told here only when nothing can be kept: whoever asks saves nothing then.
                let said = store.read_only().then(|| store.notice()).flatten();
                Ok((store, said))
            }
            Err(error) if busy(&error) => Err(error),
            Err(error) => {
                let fresh = path.with_file_name(
                    path.file_stem()
                        .map(|stem| format!("{}-fresh.sqlite", stem.to_string_lossy()))
                        .unwrap_or_else(|| "library-fresh.sqlite".into()),
                );
                let reason = error.to_string();
                match Self::open(&fresh) {
                    Ok(store) => Ok((
                        store,
                        Some(format!(
                            "The saved catalogue could not be opened, so Rillune started a new one beside it. The old file is still at {}. ({reason})",
                            path.display()
                        )),
                    )),
                    Err(fresh) => Ok((
                        Self::fresh(Connection::open_in_memory()?)?,
                        Some(format!(
                            "The saved catalogue could not be opened, and neither could a new file, so this session is kept in memory only. ({reason}; {fresh})"
                        )),
                    )),
                }
            }
        }
    }
    fn fresh(connection: Connection) -> Result<Self> {
        connection.busy_timeout(Duration::from_secs(3))?;
        if connection.is_readonly("main")? {
            return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_READONLY), None).into());
        }
        // The journal beside the library is cut short again after something large went through it.
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA journal_size_limit=4194304;
            CREATE TABLE IF NOT EXISTS tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
            CREATE TABLE IF NOT EXISTS state(key TEXT PRIMARY KEY,data TEXT);
            CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
            CREATE TABLE IF NOT EXISTS history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER DEFAULT 0,skips INTEGER DEFAULT 0);")?;
        let store = Self::over(connection);
        let version: i64 = store.connection.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        // A newer Rillune's library stays as that one made it, its number above all: by that it
        // knows what it has done already.
        if version > VERSION {
            return Ok(store);
        }
        // They only make it faster. Without them, on a full disk say, the library is still all
        // there; one that is in use is waited for by whoever opens it.
        if let Err(error) = store.index() {
            if busy(&error) {
                return Err(error);
            }
            crate::secret::log(format_args!("Rillune library, its indexes: {error}"));
        }
        if version < 2 {
            store.migrate_youtube()?;
        }
        if version < 3 {
            store.migrate_accent()?;
        }
        // Written once: another thread that opens the library waits for nobody.
        if version != VERSION {
            store.connection.pragma_update(None, "user_version", VERSION)?;
        }
        Ok(store)
    }
    fn over(connection: Connection) -> Self {
        Self {
            connection,
            groups: RefCell::default(),
            #[cfg(test)]
            counted: Default::default(),
            #[cfg(test)]
            written: Default::default(),
        }
    }
    /// The indexes, made once: the first start with a large library takes a moment longer.
    fn index(&self) -> Result<()> {
        let there: Vec<String> = self
            .connection
            .prepare("SELECT name FROM sqlite_master WHERE type='index'")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let has = |name: &str| there.iter().any(|t| t == name);
        if INDEXES.iter().all(|(name, _)| has(name)) && !OLD_INDEXES.iter().any(|name| has(name)) {
            return Ok(());
        }
        let tx = self.connection.unchecked_transaction()?;
        // The old ones first: the new ones take their place in the file.
        for name in OLD_INDEXES {
            tx.execute_batch(&format!("DROP INDEX IF EXISTS {name}"))?;
        }
        for (name, on) in INDEXES {
            tx.execute_batch(&format!("CREATE INDEX IF NOT EXISTS {name} ON {on}"))?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Where the library is, to read it on another thread. Nowhere, if it is in memory only.
    pub fn path(&self) -> Option<PathBuf> {
        self.connection.path().filter(|p| !p.is_empty()).map(PathBuf::from)
    }
    /// The library once more, only to be read, for a thread of its own: nothing is made or
    /// changed, and it waits for nobody.
    pub fn to_read(path: &Path) -> Result<Self> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        connection.busy_timeout(Duration::from_secs(3))?;
        Ok(Self::over(connection))
    }
    /// Read on a thread of its own what `read` wants of the library, or here and now if the
    /// library is in memory only.
    pub fn apart(&self, name: &str, read: impl FnOnce(&Store) + Send + 'static) {
        let Some(path) = self.path() else { return read(self) };
        let _ = std::thread::Builder::new().name(name.into()).spawn(move || match Self::to_read(&path) {
            Ok(store) => read(&store),
            Err(error) => crate::secret::log(format_args!("Rillune library: {error}")),
        });
    }
    /// Put the library's journal away into it, on a thread that may wait for the disk. Else
    /// whoever writes the thousandth page has to: mostly the window.
    pub fn settle(path: &Path) {
        if let Ok(c) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
            let _ = c.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()));
        }
    }
    /// Version 3: the violet of older versions and of the Rillune Night theme becomes the
    /// default accent, once. In dark mode the two are hardly told apart; in light mode only
    /// the default turns to the soft peach, and that is what everybody who never chose is
    /// meant to see. Purple chosen again from here on stays purple.
    fn migrate_accent(&self) -> Result<()> {
        let data: Option<String> = self.connection.query_row("SELECT data FROM state WHERE key='settings'", [], |r| r.get(0)).optional()?;
        if let Some(data) = data
            && let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&data)
            && value["accent"].as_str().is_some_and(|a| a.trim().eq_ignore_ascii_case(OLD_ACCENT))
        {
            value["accent"] = format!("#{:06X}", crate::theme::DEFAULT_ACCENT).into();
            self.connection.execute("UPDATE state SET data=?1 WHERE key='settings'", [value.to_string()])?;
        }
        Ok(())
    }
    /// Version 2: plain YouTube is gone. Every song, the saved queue and the search
    /// shelf that still name it move to YouTube Music, in one transaction.
    fn migrate_youtube(&self) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        let rows: Vec<String> = {
            let mut st = tx.prepare("SELECT data FROM tracks WHERE CASE WHEN json_valid(data) THEN json_extract(data,'$.source') END=?1")?;
            st.query_map([crate::provider::LEGACY_YOUTUBE], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        for data in rows {
            let Ok(mut track) = serde_json::from_str::<Track>(&data) else { continue };
            if crate::provider::migrate_track(&mut track) {
                tx.execute("UPDATE tracks SET data=?2 WHERE id=?1", params![track.id, serde_json::to_string(&track)?])?;
            }
        }
        let read = |key: &str| -> Result<Option<String>> {
            Ok(tx.query_row("SELECT data FROM state WHERE key=?1", [key], |r| r.get::<_, String>(0)).optional()?)
        };
        if let Some(data) = read("queue")?
            && let Ok(mut queue) = serde_json::from_str::<Queue>(&data)
        {
            let mut changed = false;
            for t in &mut queue.tracks {
                changed |= crate::provider::migrate_track(t);
            }
            if changed {
                tx.execute("UPDATE state SET data=?1 WHERE key='queue'", [serde_json::to_string(&queue)?])?;
            }
        }
        if let Some(data) = read("settings")?
            && let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&data)
            && value["music_source"] == crate::provider::LEGACY_YOUTUBE
        {
            value["music_source"] = crate::provider::MUSIC.into();
            tx.execute("UPDATE state SET data=?1 WHERE key='settings'", [value.to_string()])?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Whether anything was ever kept under a name.
    pub fn has_state(&self, key: &str) -> bool {
        self.connection.query_row("SELECT 1 FROM state WHERE key=?", [key], |_| Ok(())).is_ok()
    }
    pub fn state<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> Result<T> {
        let data: Option<String> = self
            .connection
            .query_row("SELECT data FROM state WHERE key=?", [key], |r| r.get(0))
            .optional()?;
        if let Some(data) = data {
            anyhow::ensure!(data.len() <= STATE, "Saved state exceeds its limit");
            Ok(serde_json::from_str(&data).or_else(|e| serde_json::from_str(&mended(&data)).map_err(|_| e))?)
        } else {
            Ok(T::default())
        }
    }
    pub fn save_state(&self, key: &str, value: &impl serde::Serialize) -> Result<()> {
        let data = serde_json::to_string(value)?;
        anyhow::ensure!(data.len() <= STATE, "Saved state exceeds its limit");
        self.connection.execute(
            // What is as it was is not written again.
            "INSERT INTO state VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET data=excluded.data WHERE data IS NOT excluded.data",
            params![key, data],
        )?;
        Ok(())
    }
    pub fn upsert(&self, t: &Track) -> Result<()> {
        let old = self.readable(&t.id)?;
        // Copies of a song made before its cover came never take the cover away again.
        let kept = if t.cover.is_none() { old.as_ref().and_then(|old| old.cover.clone()) } else { None };
        let with;
        let t = match kept {
            Some(cover) => {
                with = Track { cover: Some(cover), ..t.clone() };
                &with
            }
            None => t,
        };
        self.write(old.as_ref(), t)
    }
    /// Write a song down, unless it is there just like this.
    fn write(&self, old: Option<&Track>, t: &Track) -> Result<()> {
        // No end, or no number, cannot be written down: the song could not be read again.
        if !t.duration.is_finite() {
            return self.write(old, &Track { duration: 0., ..t.clone() });
        }
        if old == Some(t) {
            return Ok(());
        }
        #[cfg(test)]
        if self.connection.is_autocommit() {
            self.written.set(self.written.get() + 1);
        }
        self.connection.prepare_cached(UPSERT)?.execute(params![
            t.id,
            t.title,
            t.artist,
            t.album,
            t.is_local(),
            t.modified as i64,
            serde_json::to_string(t)?
        ])?;
        if old.is_none_or(|old| (&old.artist, &old.album, old.blocked) != (&t.artist, &t.album, t.blocked)) {
            self.regroup();
        }
        Ok(())
    }
    /// The artists and records are others than they were counted as.
    fn regroup(&self) {
        *self.groups.borrow_mut() = [None, None];
    }
    pub fn ingest(&self, t: &Track) -> Result<()> {
        let old = self.readable(&t.id)?;
        let merged = merge(old.clone(), t.clone());
        self.write(old.as_ref(), &merged)
    }
    /// A song that came without its length has it once it plays.
    pub fn learn_length(&self, id: &str, seconds: f64) {
        if seconds > 0.
            && let Ok(Some(mut t)) = self.get(id)
            && t.duration <= 0.
        {
            t.duration = seconds;
            let _ = self.upsert(&t);
        }
    }
    /// Bring a batch of records in at once. Written one at a time, SQLite commits
    /// each record on its own and a two-thousand-song import spends its time
    /// waiting on the disk; in one transaction the same records go through in a
    /// fraction of the time. The rows come back exactly as they are stored, so a
    /// caller that shows them keeps the likes, plays and covers this catalogue
    /// already knows about.
    pub fn ingest_all(&self, tracks: &[Track]) -> Result<Vec<Track>> {
        let tx = self.at_once()?;
        let mut out = Vec::with_capacity(tracks.len());
        for t in tracks {
            let old = self.readable(&t.id)?;
            let merged = merge(old.clone(), t.clone());
            self.write(old.as_ref(), &merged)?;
            out.push(merged);
        }
        tx.commit()?;
        Ok(out)
    }
    /// Songs read from their files again: what the listener said of them, and how often they
    /// were played, stays. All of them in one go.
    pub fn reread(&self, tracks: Vec<Track>) -> Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        let tx = self.at_once()?;
        for mut t in tracks {
            let old = self.readable(&t.id)?;
            if let Some(old) = &old {
                (t.liked, t.blocked, t.plays, t.skips) = (old.liked, old.blocked, old.plays, old.skips);
                if t.cover.is_none() {
                    t.cover = old.cover.clone();
                }
            }
            self.write(old.as_ref(), &t)?;
        }
        tx.commit()?;
        Ok(())
    }
    /// To write several things in one go. It takes its turn at the start: one that only reads at
    /// first is turned away without a wait if something else wrote in the meantime.
    fn at_once(&self) -> Result<rusqlite::Transaction<'_>> {
        #[cfg(test)]
        self.written.set(self.written.get() + 1);
        Ok(rusqlite::Transaction::new_unchecked(&self.connection, rusqlite::TransactionBehavior::Immediate)?)
    }
    /// How many times the disk was gone to for songs.
    #[cfg(test)]
    pub(crate) fn written(&self) -> usize {
        self.written.get()
    }
    /// A song, unless there is none or what is written of it cannot be read. For lists, which
    /// are shown without it, and for whoever has the song anew and writes it again.
    pub fn readable(&self, id: &str) -> Result<Option<Track>> {
        let mut statement = self.connection.prepare_cached("SELECT data FROM tracks WHERE id=?")?;
        let mut rows = statement.query([id])?;
        Ok(rows.next()?.and_then(song))
    }
    pub fn get(&self, id: &str) -> Result<Option<Track>> {
        let mut statement = self.connection.prepare_cached("SELECT data FROM tracks WHERE id=?")?;
        let mut rows = statement.query([id])?;
        // Read where it lies, not copied first.
        rows.next()?.map(|row| Ok(serde_json::from_str(row.get_ref(0)?.as_str()?)?)).transpose()
    }
    /// Every song the radio is allowed to reach for: nothing hidden, up to a cap. A
    /// listener with twenty thousand files does not want a sort over all of them for one
    /// decision, and the hundred songs the library keeps near the top are enough to sound
    /// like the record being finished.
    pub fn radio_pool(&self, limit: usize) -> Result<Vec<Track>, String> {
        let mut statement = self
            .connection
            .prepare(NEWEST)
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(rusqlite::params![limit as i64], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?;
        let mut tracks = Vec::new();
        for row in rows {
            let text = row.map_err(|e| e.to_string())?;
            if let Ok(track) = serde_json::from_str::<Track>(&text)
                && !track.blocked
            {
                tracks.push(track);
            }
        }
        Ok(tracks)
    }

    pub fn page(
        &self,
        query: &str,
        kind: &str,
        sort: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Track>> {
        let sql = Self::page_sql(query, kind, sort);
        let (pattern, limit, offset) = (Self::pattern(query), limit.min(500) as i64, offset as i64);
        let given: &[&dyn ToSql] = if query.is_empty() { &[&limit, &offset] } else { &[&limit, &offset, &pattern] };
        let mut statement = self.connection.prepare_cached(&sql)?;
        let mut rows = statement.query(given)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let Some(t) = song(row) else { continue };
            if !t.blocked && (kind != "Liked" || t.liked) {
                out.push(t)
            }
        }
        Ok(crate::recommend::unique(out))
    }
    /// By title, songs of the same name follow one another as they came into the library, which
    /// the index alone would settle by artist. The places are settled first, from the index, and
    /// only the songs of this page are read.
    fn page_sql(query: &str, kind: &str, sort: &str) -> String {
        let (which, order) = (Self::which(query, kind, 3), Self::order_clause(sort));
        if order == Self::order_clause("Title") {
            return format!("SELECT t.data FROM (SELECT rowid AS place FROM tracks WHERE {which} ORDER BY {order},rowid LIMIT ?1 OFFSET ?2) CROSS JOIN tracks t ON t.rowid=place");
        }
        format!("SELECT data FROM tracks WHERE {which} ORDER BY {order} LIMIT ?1 OFFSET ?2")
    }
    /// What is searched for, wherever it stands in a name.
    fn pattern(query: &str) -> String {
        format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
    }
    /// The songs of a kind of list that a search leaves, `at` being the number its pattern is
    /// given by. Only what is asked is in it, so that an index can answer.
    fn which(query: &str, kind: &str, at: usize) -> String {
        let mut which = SHOWN.to_owned();
        match kind {
            // The index of what is liked holds nothing but that.
            "Liked" => which = format!("{LIKED} AND {SHOWN}"),
            // The sign keeps it from choosing an index by it: nearly every song is one.
            "Local" => which += " AND +local=1",
            _ => {}
        }
        if !query.is_empty() {
            which += &format!(" AND (title LIKE ?{at} ESCAPE '\\' OR artist LIKE ?{at} ESCAPE '\\' OR album LIKE ?{at} ESCAPE '\\')");
        }
        which
    }
    /// How many songs a kind of list holds, so a page can say what it is a page of.
    /// The filters are the same ones the list itself is read with, which is the only
    /// way the two can agree.
    pub fn count_kind(&self, query: &str, kind: &str) -> Result<usize> {
        let pattern = Self::pattern(query);
        let given: &[&dyn ToSql] = if query.is_empty() { &[] } else { &[&pattern] };
        let mut statement = self.connection.prepare_cached(&Self::count_sql(query, kind))?;
        Ok(statement.query_row(given, |r| r.get::<_, i64>(0))? as usize)
    }
    fn count_sql(query: &str, kind: &str) -> String {
        format!("SELECT count(*) FROM tracks WHERE {}", Self::which(query, kind, 1))
    }
    pub fn count(&self) -> Result<usize> {
        Ok(self
            .connection
            .query_row("SELECT count(*) FROM tracks", [], |r| r.get::<_, i64>(0))?
            as usize)
    }
    pub fn history(&self) -> Result<Vec<Track>> {
        let mut st = self.connection.prepare_cached(HISTORY)?;
        let mut played = crate::recommend::unique(songs(st.query([])?)?);
        played.truncate(80);
        Ok(played)
    }
    /// The listening history for autoplay, newest first: each song with when it last
    /// played and how often it was played through and skipped.
    pub fn listening(&self, limit: usize) -> Result<Vec<crate::recommend::Heard>> {
        let mut st = self.connection.prepare(HEARD)?;
        let rows = st.query_map([limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (data, at, plays, skips) = row?;
            if let Ok(track) = serde_json::from_str::<Track>(&data) {
                out.push(crate::recommend::Heard { track, at, plays: plays.max(0) as u32, skips: skips.max(0) as u32 });
            }
        }
        Ok(out)
    }
    /// The songs the listener liked, newest first.
    pub fn liked(&self, limit: usize) -> Result<Vec<Track>> {
        let mut st = self.connection.prepare(LIKED_LAST)?;
        let rows = st.query_map([limit as i64], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).filter_map(|d| serde_json::from_str(&d).ok()).collect())
    }
    pub fn heard(&self, t: &Track, skipped: bool) -> Result<()> {
        // The queue's copy may be old: what the library knows (a like, a cover) stays.
        self.ingest(t)?;
        self.connection.execute("INSERT INTO history VALUES(?1,unixepoch(),?2,?3) ON CONFLICT(id) DO UPDATE SET played=unixepoch(),count=count+?2,skips=skips+?3",params![t.id,(!skipped) as i32,skipped as i32])?;
        Ok(())
    }
    pub fn playlists(&self) -> Result<Vec<(i64, String)>> {
        let mut st = self
            .connection
            .prepare("SELECT id,name FROM playlists ORDER BY id")?;
        Ok(st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// Name and size of every playlist, for the picker that decides where a song
    /// should go. The count comes straight out of the stored list, so one read
    /// answers for the whole dialog.
    pub fn playlist_picks(&self) -> Result<Vec<(i64, String, usize)>> {
        let mut st = self
            .connection
            .prepare_cached("SELECT id, name, tracks FROM playlists ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, listed(r.get_ref(2)?.as_str().unwrap_or_default())))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Whether a playlist already carries a song, which is what lets the picker
    /// mark it instead of offering the same song twice.
    pub fn playlist_holds(&self, playlist: i64, track_id: &str) -> Result<bool> {
        // Looked for as it is written: this is asked of every playlist for each song that
        // starts, and to take ten thousand names apart for it takes a hundred times as long.
        let written = serde_json::to_string(track_id)?;
        Ok(self
            .connection
            .prepare_cached("SELECT tracks FROM playlists WHERE id=?")?
            .query_row([playlist], |r| {
                // A quote after a backslash is part of a name and begins none.
                let begins = |ids: &str, at: usize| !ids[..at].ends_with('\\');
                Ok(r.get_ref(0)?.as_str().is_ok_and(|ids| ids.match_indices(&written).any(|(at, _)| begins(ids, at))))
            })?)
    }
    /// The ORDER BY a sort asks for. One place decides it, so the order a listener
    /// chose means the same thing in the library, in the favourites and on an artist.
    fn order_clause(sort: &str) -> &'static str {
        match sort {
            "Artist" => "artist COLLATE NOCASE,title COLLATE NOCASE",
            "Album" => "album COLLATE NOCASE,title COLLATE NOCASE",
            // Riff's file list also sorts by the day the recording joined the
            // collection, which is the file's own date, and by the order it was put
            // in by hand.
            "Added (newest)" => "modified DESC,title COLLATE NOCASE",
            "Added (oldest)" => "modified ASC,title COLLATE NOCASE",
            "Manual" => "rowid",
            _ => "title COLLATE NOCASE",
        }
    }
    /// Every song by one artist or on one record, in the order the listener chose, a
    /// page at a time. This is what an artist or album page is made of.
    pub fn group_page(
        &self,
        kind: &str,
        name: &str,
        sort: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Track>> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        let order = Self::order_clause(sort);
        let limit = limit.min(crate::theme::PAGE_ROWS) as i64;
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT data FROM tracks WHERE {column}=?1 COLLATE NOCASE AND {column}=?1 AND {SHOWN} ORDER BY {order} LIMIT ?2 OFFSET ?3"
        ))?;
        let own = songs(statement.query(params![name, limit, offset as i64])?)?;
        if own.is_empty() && kind == "Artist" && self.count_group(kind, name)? == 0 {
            let mut statement = self.connection.prepare_cached(&format!("SELECT data FROM tracks WHERE {CREDITED} AND {SHOWN} ORDER BY {order} LIMIT ?3 OFFSET ?4"))?;
            return Ok(crate::recommend::unique(songs(statement.query(params![quoted(name), name, limit, offset as i64])?)?));
        }
        Ok(crate::recommend::unique(own))
    }
    /// How many songs an artist's page by name is made of: their own or, when they have none
    /// here, those they are credited on.
    pub fn count_by(&self, name: &str) -> Result<usize> {
        let own = self.count_group("Artist", name)?;
        if own > 0 {
            return Ok(own);
        }
        let mut statement = self.connection.prepare_cached(&format!("SELECT count(*) FROM tracks WHERE {CREDITED} AND {SHOWN}"))?;
        Ok(statement.query_row(params![quoted(name), name], |r| r.get::<_, i64>(0))? as usize)
    }
    /// How many songs one artist or record holds, hidden ones aside. The name is asked for twice,
    /// here and wherever a group is read: without regard to case, which the index answers, and as
    /// it is written, which is what a group is. Else every song is read for each group shown.
    pub fn count_group(&self, kind: &str, name: &str) -> Result<usize> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        Ok(self
            .connection
            .query_row(
                &format!("SELECT count(*) FROM tracks WHERE {column}=?1 COLLATE NOCASE AND {column}=?1 AND {SHOWN}"),
                params![name],
                |r| r.get::<_, i64>(0),
            )? as usize)
    }
    /// The column a kind of group is read by. Anything else is asked for by name, so
    /// this cannot be talked into reading a column that is not there.
    fn group_column(kind: &str) -> Option<&'static str> {
        match kind {
            "Artist" => Some("artist"),
            "Album" => Some("album"),
            _ => None,
        }
    }
    /// The groups of the collection — every artist, or every record — with how many
    /// songs each holds, in the order they are listed, a page at a time. Grouping by
    /// hand over one page of songs would hide the artists whose songs come later, so
    /// the database does it over the whole collection.
    pub fn groups(&self, kind: &str, offset: usize, limit: usize) -> Result<Vec<(String, usize)>> {
        Ok(self.all_groups(kind)?.iter().skip(offset).take(limit.min(20_000)).cloned().collect())
    }
    /// All of them, counted once and kept until an artist or a record is another: here, or by
    /// another thread that writes into the library.
    pub fn all_groups(&self, kind: &str) -> Result<Groups> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        let at = usize::from(kind == "Album");
        let version: i64 = self.connection.prepare_cached("PRAGMA data_version")?.query_row([], |r| r.get(0))?;
        if let Some((_, groups)) = self.groups.borrow()[at].as_ref().filter(|(then, _)| *then == version) {
            return Ok(groups.clone());
        }
        #[cfg(test)]
        self.counted.set(self.counted.get() + 1);
        let mut statement = self.connection.prepare_cached(&Self::groups_sql(column))?;
        let mut rows = statement.query([])?;
        let mut all: Vec<(String, usize)> = Vec::new();
        // Names that differ only in their case stand together, one song of each after the other.
        let mut alike = 0;
        while let Some(row) = rows.next()? {
            let name = row.get_ref(0)?.as_str()?;
            if let Some((_, n)) = all[alike..].iter_mut().find(|(known, _)| known == name) {
                *n += 1;
                continue;
            }
            if all.get(alike).is_some_and(|(first, _)| !first.eq_ignore_ascii_case(name)) {
                all[alike..].sort_unstable();
                alike = all.len();
            }
            all.push((name.to_owned(), 1));
        }
        all[alike..].sort_unstable();
        all.shrink_to_fit();
        let groups = Arc::new(all);
        self.groups.borrow_mut()[at] = Some((version, groups.clone()));
        Ok(groups)
    }
    fn groups_sql(column: &str) -> String {
        format!("SELECT {column} FROM tracks WHERE {SHOWN} ORDER BY {column} COLLATE NOCASE")
    }
    /// How many groups there are, which is what a page of them is a page of.
    pub fn count_groups(&self, kind: &str) -> Result<usize> {
        Ok(self.all_groups(kind)?.len())
    }
    /// Every song in one group, in the order they are listed. The group page only
    /// carries names and counts; the songs are read when one of them is asked for.
    pub fn group_songs(&self, kind: &str, name: &str) -> Result<Vec<Track>> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT data FROM tracks WHERE {column}=?1 COLLATE NOCASE AND {column}=?1 AND {SHOWN} ORDER BY title COLLATE NOCASE LIMIT 5000"
        ))?;
        let own = songs(statement.query(params![name])?)?;
        if own.is_empty() && kind == "Artist" {
            let mut statement = self.connection.prepare(&format!("SELECT data FROM tracks WHERE {CREDITED} AND {SHOWN} ORDER BY title COLLATE NOCASE LIMIT 5000"))?;
            return songs(statement.query(params![quoted(name), name])?);
        }
        Ok(own)
    }
    /// A page of a playlist, in the order it was saved.
    pub fn playlist_page(&self, id: i64, offset: usize, limit: usize) -> Result<Vec<Track>> {
        let ids: Vec<String> = {
            let mut statement = self.connection.prepare_cached("SELECT tracks FROM playlists WHERE id=?")?;
            statement.query_row([id], |r| Ok(some_of(r.get_ref(0)?.as_str()?, offset, limit)))??
        };
        ids.into_iter()
            .filter_map(|id| self.readable(&id).transpose())
            .collect()
    }
    /// How many songs a playlist holds, whether or not they can all be read.
    pub fn count_playlist(&self, id: i64) -> usize {
        let ids: Option<String> = self
            .connection
            .query_row("SELECT tracks FROM playlists WHERE id=?", [id], |r| {
                r.get::<_, String>(0)
            })
            .ok();
        serde_json::from_str::<Vec<String>>(&ids.unwrap_or_default())
            .map(|ids| ids.len())
            .unwrap_or_default()
    }
    pub fn playlist(&self, id: i64) -> Result<Vec<Track>> {
        let ids: String =
            self.connection
                .query_row("SELECT tracks FROM playlists WHERE id=?", [id], |r| {
                    r.get(0)
                })?;
        let ids: Vec<String> = serde_json::from_str(&ids)?;
        ids.into_iter()
            .take(5000)
            .filter_map(|id| self.readable(&id).transpose())
            .collect()
    }
    /// Save a playlist, or make a new one, and answer with the id it now has —
    /// the caller often wants to put something in it straight away.
    pub fn save_playlist(&mut self, id: Option<i64>, name: &str, tracks: &[Track]) -> Result<i64> {
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        anyhow::ensure!(!name.is_empty(), "Enter a playlist name");
        anyhow::ensure!(tracks.len() <= 5000, "Playlist is limited to 5,000 tracks");
        anyhow::ensure!(!tracks.iter().any(only_played), "{ONLY_PLAYED}");
        *self.groups.get_mut() = [None, None];
        let tx = self.connection.transaction()?;
        {
            let mut there = tx.prepare("SELECT 1 FROM tracks WHERE id=?1")?;
            let mut insert = tx.prepare("INSERT OR IGNORE INTO tracks VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
            for track in tracks {
                if there.exists([&track.id])? {
                    continue;
                }
                insert.execute(params![
                    track.id,
                    track.title,
                    track.artist,
                    track.album,
                    track.is_local(),
                    track.modified as i64,
                    mended(&serde_json::to_string(track)?)
                ])?;
            }
        }
        let ids: Vec<_> = tracks.iter().map(|t| &t.id).collect();
        match id {
            Some(id) => {
                tx.execute(
                    "UPDATE playlists SET name=?1,tracks=?2 WHERE id=?3",
                    params![name, serde_json::to_string(&ids)?, id],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO playlists(name,tracks) VALUES(?1,?2)",
                    params![name, serde_json::to_string(&ids)?],
                )?;
            }
        }
        tx.commit()?;
        Ok(match id {
            Some(id) => id,
            None => self.connection.last_insert_rowid(),
        })
    }
    /// Put one song at the end of a playlist. It is stored first, so a song that
    /// came from a search or an import still has a record of its own, and a song
    /// already in the playlist is left where it is rather than listed twice.
    pub fn add_to_playlist(&mut self, playlist: i64, track: &Track) -> Result<bool> {
        anyhow::ensure!(!only_played(track), "{ONLY_PLAYED}");
        self.ingest(track)?;
        self.relist(playlist, |mut ids| {
            anyhow::ensure!(ids.len() < 5000, "Playlist is limited to 5,000 tracks");
            if !ids.contains(&track.id) {
                ids.push(track.id.clone());
            }
            Ok(ids)
        })
    }
    /// Change which songs a playlist lists, and answer whether that made it another. What is
    /// there is read and written in one turn: a download that adds a song at the same moment
    /// waits, and neither writes over what the other did.
    fn relist(&self, playlist: i64, change: impl FnOnce(Vec<String>) -> Result<Vec<String>>) -> Result<bool> {
        let turn = self.at_once()?;
        let old = self.playlist_ids(playlist)?;
        let new = change(old.clone())?;
        if new == old {
            return Ok(false);
        }
        turn.execute("UPDATE playlists SET tracks=?1 WHERE id=?2", params![serde_json::to_string(&new)?, playlist])?;
        turn.commit()?;
        Ok(true)
    }
    /// Take a song out of a playlist by id. The same song can be listed more than
    /// once, so every copy goes, exactly as it does when a playlist is saved again.
    pub fn remove_from_playlist(&mut self, playlist: i64, track_id: &str) -> Result<bool> {
        self.relist(playlist, |ids| Ok(ids.into_iter().filter(|id| id != track_id).collect()))
    }
    fn playlist_ids(&self, playlist: i64) -> Result<Vec<String>> {
        let ids: String = self.connection.query_row(
            "SELECT tracks FROM playlists WHERE id=?",
            [playlist],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&ids)?)
    }
    /// Another name for a playlist. Its songs are not touched: some of them may be ones
    /// that cannot be read today, and saving what was read would lose the rest.
    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        anyhow::ensure!(!name.is_empty(), "Enter a playlist name");
        let taken: i64 = self.connection.query_row(
            "SELECT count(*) FROM playlists WHERE name=?1 AND id<>?2",
            params![name, id],
            |r| r.get(0),
        )?;
        anyhow::ensure!(taken == 0, "There is a playlist with this name already");
        self.connection.execute("UPDATE playlists SET name=?1 WHERE id=?2", params![name, id])?;
        Ok(())
    }
    /// A playlist exactly as it is kept, to put back with `put_playlist`.
    pub fn kept_playlist(&self, id: i64) -> Result<(String, String)> {
        Ok(self
            .connection
            .query_row("SELECT name,tracks FROM playlists WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }
    /// Put a playlist back as it was: over the one that has its number, or as a new one.
    pub fn put_playlist(&self, id: i64, name: &str, kept: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO playlists(id,name,tracks) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET name=?2,tracks=?3",
            params![id, name, kept],
        )?;
        Ok(())
    }
    /// Move the songs at these places in a playlist so that they stand together before
    /// the song at `to`, in the order they had.
    pub fn move_in_playlist(&self, id: i64, from: &[usize], to: usize) -> Result<()> {
        self.relist(id, |ids| Ok(crate::playlist::moved(ids, from, to))).map(|_| ())
    }
    /// Put a playlist's songs in this order, given by their places. What is not named
    /// (a song that cannot be read) goes to the end.
    pub fn order_playlist(&self, id: i64, places: &[usize]) -> Result<()> {
        self.relist(id, |old| {
            let mut new: Vec<String> = places.iter().filter_map(|p| old.get(*p).cloned()).collect();
            new.extend(old.iter().enumerate().filter(|(i, _)| !places.contains(i)).map(|(_, t)| t.clone()));
            anyhow::ensure!(new.len() == old.len(), "The playlist has changed. Try again.");
            Ok(new)
        })
        .map(|_| ())
    }
    /// Take the songs at these places out of a playlist.
    pub fn drop_from_playlist(&self, id: i64, places: &[usize]) -> Result<()> {
        self.relist(id, |ids| Ok(ids.into_iter().enumerate().filter(|(i, _)| !places.contains(i)).map(|(_, t)| t).collect())).map(|_| ())
    }
    /// A playlist's songs, each with its place in what is kept, which counts songs that
    /// cannot be read.
    pub fn placed_playlist(&self, id: i64) -> Result<Vec<(usize, Track)>> {
        let mut out = Vec::new();
        for (place, id) in self.playlist_ids(id)?.into_iter().enumerate().take(5000) {
            if let Some(track) = self.readable(&id)? {
                out.push((place, track));
            }
        }
        Ok(out)
    }
    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM playlists WHERE id=?", [id])?;
        Ok(())
    }
    pub fn restore(&self) -> Result<(Settings, Queue)> {
        Ok((self.state("settings")?, self.state("queue")?))
    }
}
/// What is heard and who is signed in is nobody else's business on a computer that several
/// people use. A folder that was chosen for it stays as it is, if it was there before.
#[cfg(target_os = "linux")]
pub fn keep_private(dir: &Path) {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let chosen = std::env::var_os("RILLUNE_DATA_DIR").is_some_and(|v| !v.is_empty());
    if !dir.exists() {
        if let Some(above) = dir.parent() {
            let _ = std::fs::create_dir_all(above);
        }
        let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
    } else if !chosen {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
}

pub fn data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("RILLUNE_DATA_DIR")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    // Where a desktop keeps its application data. Windows uses LOCALAPPDATA and
    // macOS its application support folder; Linux follows the XDG data home,
    // which Riff (an Electron app, whose data lives in ~/.config) does not
    // name, but a sqlite catalogue and a cover cache are data rather than
    // settings. /tmp is only ever the last resort, because a library kept there
    // disappears at the next reboot.
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    };
    base.unwrap_or_else(std::env::temp_dir).join("Rillune-GPUI")
}

/// A page has to know what it is a page of: the favourites list counts the songs that
/// are liked and nothing else, and a blocked song is in neither count.
#[test]
fn a_list_counts_itself_the_way_it_reads_itself() {
    let root = std::env::temp_dir().join(format!("rillune-count-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let store = Store::open(&root.join("count.sqlite")).unwrap();
    for (title, liked, blocked) in [
        ("One", true, false),
        ("Two", true, false),
        ("Three", false, false),
        ("Four", true, true),
    ] {
        let track = Track {
            id: title.into(),
            title: title.into(),
            artist: "Someone".into(),
            source: "Local".into(),
            location: format!("/music/{title}.flac"),
            liked,
            blocked,
            ..Track::default()
        };
        store.upsert(&track).unwrap();
    }
    assert_eq!(
        store.count_kind("", "All").unwrap(),
        3,
        "blocked songs count nowhere"
    );
    assert_eq!(
        store.count_kind("", "Local").unwrap(),
        3,
        "everything here is local"
    );
    assert_eq!(
        store.count_kind("", "Liked").unwrap(),
        2,
        "the favourites list counts two, not three"
    );
    assert_eq!(
        store.count_kind("Thre", "All").unwrap(),
        1,
        "a search narrows the count, and it looks at artists too — every song here is
         by Someone"
    );
    assert_eq!(
        store.count_kind("Thre", "Liked").unwrap(),
        0,
        "and it narrows the favourites the same way"
    );
    assert_eq!(
        store.count().unwrap(),
        4,
        "the index counts what was imported"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Opening an artist or a record shows its songs, in the order the listener chose,
/// a page at a time, and never shows a song that was blocked.
#[test]
fn a_group_answers_with_its_songs_a_page_at_a_time() {
    let root = std::env::temp_dir().join(format!("rillune-group-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let store = Store::open(&root.join("group-page.sqlite")).unwrap();
    for (title, artist, added, blocked) in [
        ("Arrow", "Kai", 100, false),
        ("Beacon", "Kai", 300, false),
        ("Cove", "Kai", 200, true),
        ("Delta", "Kai", 400, false),
        ("Ember", "Zara", 500, false),
    ] {
        let mut track = Track {
            id: title.into(),
            title: title.into(),
            artist: artist.into(),
            album: "Same".into(),
            source: "Local".into(),
            location: format!("/music/{title}.flac"),
            blocked,
            ..Track::default()
        };
        track.modified = added;
        store.upsert(&track).unwrap();
    }
    let titles = |sort: &str, offset: usize, limit: usize| {
        store
            .group_page("Artist", "Kai", sort, offset, limit)
            .unwrap()
            .into_iter()
            .map(|song| song.title)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        titles("Title", 0, 2),
        ["Arrow", "Beacon"],
        "in the chosen order"
    );
    assert_eq!(
        titles("Title", 2, 2),
        ["Delta"],
        "and the rest on the next page"
    );
    assert_eq!(
        titles("Added (newest)", 0, 10),
        ["Delta", "Beacon", "Arrow"],
        "newest first, with the blocked song left out"
    );
    assert_eq!(
        store.count_group("Artist", "Kai").unwrap(),
        3,
        "hidden songs aside"
    );
    assert!(
        store
            .group_page("Artist", "Nobody", "Title", 0, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.count_group("Artist", "Nobody").unwrap(), 0);
    assert!(store.group_page("Year", "Kai", "Title", 0, 10).is_err());
    // Somebody who only sings on songs of others has a page of those by name.
    let credit = |name: &str| crate::model::Credit { name: name.into(), ..Default::default() };
    for (title, blocked) in [("Echo", false), ("Foil", false), ("Gone", true)] {
        let song = Track { id: title.into(), title: title.into(), artist: "Kai & Mo \"M\"".into(), credits: vec![credit("Kai"), credit("Mo \"M\"")], source: "Local".into(), location: format!("/music/{title}.flac"), blocked, ..Track::default() };
        store.upsert(&song).unwrap();
    }
    let by = |name: &str, offset, limit| store.group_page("Artist", name, "Title", offset, limit).unwrap().into_iter().map(|t| t.title).collect::<Vec<_>>();
    assert_eq!((by("Mo \"M\"", 0, 1), by("Mo \"M\"", 1, 9), store.count_by("Mo \"M\"").unwrap()), (vec!["Echo".to_owned()], vec!["Foil".to_owned()], 2));
    assert_eq!((store.group_songs("Artist", "Mo \"M\"").unwrap().len(), store.count_by("Mo").unwrap(), by("Mo", 0, 9).len()), (2, 0, 0), "a part of a name is nobody");
    assert_eq!((by("Kai", 0, 9), by("Kai", 3, 9).len(), store.count_by("Kai").unwrap()), (vec!["Arrow".to_owned(), "Beacon".into(), "Delta".into()], 0, 3), "who has songs of their own has those");
    let _ = std::fs::remove_dir_all(&root);
}

/// Artists and records are listed over the whole collection, not over whatever page
/// of songs happens to be in memory, and a group keeps its songs.
/// An artist or a record is found by an index, and only as its name is written.
#[test]
fn a_group_is_read_by_its_index_and_as_it_is_written() {
    let store = Store::fresh(Connection::open_in_memory().unwrap()).unwrap();
    for (id, artist, album) in [("a", "ABBA", "Gold"), ("b", "Abba", "gold"), ("c", "ABBA", "Arrival"), ("d", "", "")] {
        store.upsert(&Track { id: id.into(), title: id.into(), artist: artist.into(), album: album.into(), ..Track::default() }).unwrap();
    }
    let ids = |kind, name| store.group_songs(kind, name).unwrap().into_iter().map(|t| t.id).collect::<String>();
    assert_eq!((ids("Artist", "ABBA"), ids("Artist", "Abba"), ids("Album", "gold"), ids("Album", "")), ("ac".into(), "b".into(), "b".into(), "d".into()));
    assert_eq!((store.count_group("Artist", "ABBA").unwrap(), store.count_group("Album", "GOLD").unwrap()), (2, 0));
    for (column, index) in [("artist", "song_artist"), ("album", "song_album")] {
        let how: String = store
            .connection
            .query_row(&format!("EXPLAIN QUERY PLAN SELECT data FROM tracks WHERE {column}=?1 COLLATE NOCASE AND {column}=?1 AND {SHOWN} ORDER BY title COLLATE NOCASE LIMIT 24"), ["x"], |r| r.get(3))
            .unwrap();
        assert!(how.contains("SEARCH") && how.contains(index), "{how}");
    }
}

/// No list of the window opens every song to find those it shows. With 50,000 songs one that did
/// took a tenth of a second, and a song that started asked for five of them.
#[test]
fn no_list_reads_the_whole_library() {
    let store = Store::fresh(Connection::open_in_memory().unwrap()).unwrap();
    let plan = |sql: &str| {
        let mut st = store.connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        for i in 1..=st.parameter_count() {
            // What a search is given: it stands anywhere in a name.
            st.raw_bind_parameter(i, "%1%").unwrap();
        }
        let mut rows = st.raw_query();
        let mut how = String::new();
        while let Some(row) = rows.next().unwrap() {
            how += &format!("{} | ", row.get::<_, String>(3).unwrap());
        }
        how
    };
    let mut asked: Vec<(String, &str)> = vec![
        (HISTORY.into(), "heard_last"),
        (HEARD.into(), "heard_last"),
        (NEWEST.into(), "song_added"),
        (LIKED_LAST.into(), "song_liked"),
        (Store::groups_sql("artist"), "COVERING INDEX song_artist"),
        (Store::groups_sql("album"), "COVERING INDEX song_album"),
        (Store::page_sql("", "Liked", "Added (newest)"), "song_liked"),
        (Store::page_sql("", "Local", "Added (newest)"), "song_added"),
        (Store::page_sql("", "Local", "Title"), "song_title"),
        (Store::page_sql("the", "", "Title"), "song_title"),
        (Store::page_sql("the", "Local", "Title"), "song_title"),
        (Store::count_sql("", "Liked"), "song_liked"),
        (Store::count_sql("", "Local"), "COVERING INDEX song_"),
        (Store::count_sql("", ""), "COVERING INDEX song_"),
        (Store::count_sql("the", ""), "COVERING INDEX song_title"),
    ];
    for (sort, index) in [("Title", "song_title"), ("Artist", "song_artist"), ("Album", "song_album"), ("Added (newest)", "song_added"), ("Added (oldest)", "song_added")] {
        asked.push((Store::page_sql("", "", sort), index));
    }
    for (sql, index) in asked {
        let how = plan(&sql);
        assert!(how.contains(index), "{sql}\n{how}");
        // Read in the order it is shown in: sorted afterwards, the whole of it is read first.
        assert!(!how.contains("USE TEMP B-TREE FOR ORDER BY"), "{sql}\n{how}");
    }
}

/// Songs of one name are listed as they came into the library, on whichever page they fall and
/// however they are found: an index that holds the artist as well would put them by artist.
#[test]
fn songs_of_one_name_keep_the_order_they_came_in() {
    let root = std::env::temp_dir().join(format!("rillune-one-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let store = Store::open(&root.join("library.sqlite")).unwrap();
    let artists = ["Zara", "Kai", "Mo", "Ada", "Yan", "Bo"];
    let all: Vec<Track> = artists.iter().enumerate().map(|(i, artist)| Track { id: format!("s{i}"), title: if i % 2 == 0 { "Intro" } else { "intro" }.into(), artist: (*artist).into(), album: format!("Record {}", 9 - i), source: "Local".into(), liked: true, ..Track::default() }).collect();
    store.ingest_all(&all).unwrap();
    for (query, kind) in [("", ""), ("", "Local"), ("", "Liked"), ("intro", ""), ("intro", "Local")] {
        let read = |offset, n| store.page(query, kind, "Title", offset, n).unwrap().into_iter().map(|t| t.artist).collect::<Vec<_>>();
        assert_eq!(read(0, 50), artists, "{query} {kind}");
        assert_eq!([read(0, 2), read(2, 2), read(4, 2)].concat(), artists, "{query} {kind}, page by page");
    }
    // The places come from the index alone, or the last page would read every song before it.
    let sql = format!("EXPLAIN QUERY PLAN {}", Store::page_sql("", "", "Title"));
    let how: Vec<String> = store.connection.prepare(&sql).unwrap().query_map([1, 0], |r| r.get(3)).unwrap().flatten().collect();
    assert!(how.iter().any(|h| h.contains("COVERING INDEX song_title")), "{how:?}");
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// Every song that starts asks for the artists. They are counted when one is another, and only
/// then, whoever changes it.
#[test]
fn artists_are_counted_once_until_one_is_another() {
    let root = std::env::temp_dir().join(format!("rillune-counted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let path = root.join("library.sqlite");
    let mut store = Store::open(&path).unwrap();
    let song = |id: &str, artist: &str| Track { id: id.into(), title: id.into(), artist: artist.into(), album: "One".into(), source: "Local".into(), ..Track::default() };
    let all: Vec<Track> = (0..40).map(|i| song(&format!("s{i}"), ["Kai", "kai", "Zara", "KAI"][i % 4])).collect();
    store.ingest_all(&all).unwrap();
    let artists = |store: &Store| store.groups("Artist", 0, 100).unwrap().iter().map(|(name, n)| format!("{name}{n}")).collect::<Vec<_>>().join(" ");
    assert_eq!(artists(&store), "KAI10 Kai10 kai10 Zara10");
    let counted = store.counted.get();
    // Played, liked, given a cover, in a list: the artists are the same.
    for t in &all[..20] {
        store.heard(t, false).unwrap();
        store.upsert(&Track { liked: true, cover: Some("c.jpg".into()), ..t.clone() }).unwrap();
        store.learn_length(&t.id, 200.);
        store.save_state("queue", &t).unwrap();
        Store::settle(&path);
        assert_eq!(artists(&store), "KAI10 Kai10 kai10 Zara10");
        assert_eq!(store.count_groups("Artist").unwrap(), 4);
    }
    assert_eq!(store.counted.get(), counted, "not once more");
    // Hidden, named anew, new, and new by way of a playlist.
    store.upsert(&Track { blocked: true, ..all[0].clone() }).unwrap();
    assert_eq!(artists(&store), "KAI10 Kai9 kai10 Zara10");
    store.upsert(&song("s1", "Zara")).unwrap();
    assert_eq!(artists(&store), "KAI10 Kai9 kai9 Zara11");
    store.ingest(&song("new", "Ada")).unwrap();
    assert_eq!(artists(&store), "Ada1 KAI10 Kai9 kai9 Zara11");
    store.save_playlist(None, "L", &[song("other", "Ada")]).unwrap();
    assert_eq!(artists(&store), "Ada2 KAI10 Kai9 kai9 Zara11");
    // An import writes beside the window.
    Store::open(&path).unwrap().ingest(&song("far", "Ada")).unwrap();
    assert_eq!(artists(&store), "Ada3 KAI10 Kai9 kai9 Zara11");
    assert_eq!(artists(&Store::to_read(&path).unwrap()), "Ada3 KAI10 Kai9 kai9 Zara11", "and it can be read elsewhere");
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// What is as it was is not written again, and a library that is opened once more is not either.
#[test]
fn only_what_is_another_is_written() {
    let root = std::env::temp_dir().join(format!("rillune-written-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let path = root.join("library.sqlite");
    let store = Store::open(&path).unwrap();
    let t = Track { id: "a".into(), title: "A".into(), artist: "Kai".into(), ..Track::default() };
    store.upsert(&t).unwrap();
    store.save_state("settings", &Settings::default()).unwrap();
    let before = store.connection.total_changes();
    store.upsert(&t).unwrap();
    store.ingest(&t).unwrap();
    store.ingest_all(&[t.clone(), t.clone()]).unwrap();
    store.save_state("settings", &Settings::default()).unwrap();
    assert_eq!(store.connection.total_changes(), before);
    let version = || store.connection.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0)).unwrap();
    let was = version();
    drop(Store::open(&path).unwrap());
    assert_eq!(version(), was, "to open it changes nothing");
    store.upsert(&Track { title: "B".into(), ..t }).unwrap();
    assert_eq!(store.get("a").unwrap().unwrap().title, "B");
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// A playlist is read as it is written, and says the same as if it were taken apart.
#[test]
fn a_playlist_is_counted_and_searched_as_it_is_written() {
    let strange = ["plain", "two \"words\"", "a\",\"b", "back\\slash", "caf\u{e9}", "", "plain2"];
    for n in 0..=strange.len() {
        let ids: Vec<&str> = strange[..n].to_vec();
        let written = serde_json::to_string(&ids).unwrap();
        assert_eq!(listed(&written), n, "{written}");
        for (offset, limit) in [(0, 0), (0, 2), (2, 3), (5, 9), (99, 1)] {
            let want: Vec<&str> = ids.iter().copied().skip(offset).take(limit).collect();
            assert_eq!(some_of(&written, offset, limit).unwrap(), want, "{offset} {limit} of {written}");
        }
    }
    assert!(some_of("no list", 0, 1).is_err());
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let songs: Vec<Track> = strange.iter().filter(|s| !s.is_empty()).map(|s| Track { id: (*s).into(), title: "x".into(), ..Track::default() }).collect();
    let id = store.save_playlist(None, "Strange", &songs).unwrap();
    for t in &songs {
        assert!(store.playlist_holds(id, &t.id).unwrap(), "{}", t.id);
    }
    for other in ["plai", "lain2", "words", "slash", "b"] {
        assert!(!store.playlist_holds(id, other).unwrap(), "{other}");
    }
    assert_eq!(store.playlist_picks().unwrap(), [(id, "Strange".to_owned(), 6)]);
}

/// The indexes of an older version go, and the new ones take their place in the file. With both
/// the library would be a tenth larger, and each song written into three indexes for nothing.
#[test]
fn the_old_indexes_make_room_for_the_new() {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch(
            "CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
             CREATE INDEX track_title ON tracks(title COLLATE NOCASE);
             CREATE INDEX track_artist ON tracks(artist COLLATE NOCASE);
             CREATE INDEX track_album ON tracks(album COLLATE NOCASE);
             PRAGMA user_version=3;",
        )
        .unwrap();
    let store = Store::fresh(connection).unwrap();
    let names: Vec<String> = store.connection.prepare("SELECT name FROM sqlite_master WHERE type='index' AND sql IS NOT NULL ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
    assert_eq!(names, ["heard_last", "song_added", "song_album", "song_artist", "song_liked", "song_title"]);
}

/// A search counts what it finds, also with an apostrophe or a sign that means something else.
#[test]
fn a_search_counts_what_it_finds() {
    let store = Store::fresh(Connection::open_in_memory().unwrap()).unwrap();
    for title in ["Don't Look", "100% Real", "Back\\slash", "Under_score", "Other"] {
        store.upsert(&Track { id: title.into(), title: title.into(), ..Track::default() }).unwrap();
    }
    for query in ["don't", "%", "\\", "_", "o", "nothing"] {
        assert_eq!(store.count_kind(query, "").unwrap(), store.page(query, "", "Title", 0, 50).unwrap().len(), "{query}");
    }
    assert_eq!(store.count_kind("don't", "").unwrap(), 1);
}

#[test]
fn groups_are_counted_over_the_whole_collection() {
    let root = std::env::temp_dir().join(format!("rillune-groups-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let store = Store::open(&root.join("groups.sqlite")).unwrap();
    for (title, artist, album, blocked) in [
        ("One", "Kai", "First", false),
        ("Two", "Kai", "First", false),
        ("Three", "Zara", "Second", false),
        ("Four", "Zara", "Second", true),
        ("Five", "", "", false),
    ] {
        store
            .upsert(&Track {
                id: title.into(),
                title: title.into(),
                artist: artist.into(),
                album: album.into(),
                source: "Local".into(),
                location: format!("/music/{title}.flac"),
                blocked,
                ..Track::default()
            })
            .unwrap();
    }
    let artists = store.groups("Artist", 0, 100).unwrap();
    assert_eq!(
        artists,
        vec![
            ("".to_string(), 1),
            ("Kai".to_string(), 2),
            ("Zara".to_string(), 1)
        ],
        "in listing order, with the blocked song not counted and the nameless one kept"
    );
    assert_eq!(store.count_groups("Artist").unwrap(), 3);
    assert_eq!(
        store.count_groups("Album").unwrap(),
        3,
        "two records and no record"
    );
    assert_eq!(
        store
            .group_songs("Artist", "Kai")
            .unwrap()
            .into_iter()
            .map(|track| track.title)
            .collect::<Vec<_>>(),
        ["One", "Two"],
        "a group answers with its songs, by title"
    );
    assert_eq!(store.group_songs("Artist", "Zara").unwrap().len(), 1);
    assert_eq!(
        store.groups("Artist", 1, 1).unwrap(),
        vec![("Kai".to_string(), 2)],
        "a page of groups is a page, not the whole list"
    );
    assert!(
        store.groups("Year", 0, 10).is_err(),
        "nothing is grouped by year"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// TIDAL's songs never go into a playlist of Rillune's, saved whole or one at a time.
#[test]
fn tidal_songs_are_not_copied_into_a_playlist() {
    let root = std::env::temp_dir().join(format!("rillune-playlist-tidal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut store = Store::open(&root.join("list.sqlite")).unwrap();
    let mine = Track { id: "mine".into(), title: "Mine".into(), source: "Local".into(), location: "/music/mine.flac".into(), ..Track::default() };
    let theirs = Track { id: "tidal:1".into(), title: "Theirs".into(), source: "TIDAL".into(), ..Track::default() };
    assert!(store.save_playlist(None, "Both", &[mine.clone(), theirs.clone()]).unwrap_err().to_string().contains("TIDAL"));
    assert!(store.playlists().unwrap().is_empty(), "nothing half made");
    let list = store.save_playlist(None, "Mine", std::slice::from_ref(&mine)).unwrap();
    assert!(store.add_to_playlist(list, &theirs).is_err());
    assert_eq!(store.count_playlist(list), 1);
    assert!(store.get("tidal:1").unwrap().is_none(), "not even kept as a song");
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// A long playlist is read a page at a time and can say how long it is, even when a
/// song in it no longer exists.
#[test]
fn a_playlist_is_read_a_page_at_a_time() {
    let root = std::env::temp_dir().join(format!("rillune-playlist-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut store = Store::open(&root.join("list.sqlite")).unwrap();
    let mut tracks = Vec::new();
    for index in 0..7 {
        let track = Track {
            id: format!("song-{index}"),
            title: format!("Song {index}"),
            artist: "Someone".into(),
            source: "Local".into(),
            location: format!("/music/{index}.flac"),
            ..Track::default()
        };
        store.upsert(&track).unwrap();
        tracks.push(track);
    }
    store.save_playlist(None, "Long", &tracks).unwrap();
    let list = store.playlists().unwrap()[0].0;
    assert_eq!(
        store.count_playlist(list),
        7,
        "the whole playlist is counted"
    );
    assert_eq!(
        store
            .playlist_page(list, 0, 3)
            .unwrap()
            .into_iter()
            .map(|track| track.title)
            .collect::<Vec<_>>(),
        ["Song 0", "Song 1", "Song 2"],
        "in the order it was saved"
    );
    assert_eq!(
        store
            .playlist_page(list, 6, 3)
            .unwrap()
            .into_iter()
            .map(|track| track.title)
            .collect::<Vec<_>>()
            .len(),
        1,
        "and the last page is as short as it should be"
    );
    assert!(
        store.playlist_page(list, 20, 3).unwrap().is_empty(),
        "past the end is empty"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// The order the listener chose is the order they get, including the two the
/// library keeps for itself: the day the file arrived, and the hand made order.
#[test]
fn the_library_answers_to_every_sort() {
    let root = std::env::temp_dir().join(format!("rillune-sort-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let store = Store::open(&root.join("sort.sqlite")).unwrap();
    // Deliberately mixed case, deliberately out of order, deliberately different
    // dates: the rowid order is the order these four were put in.
    for (title, artist, album, added) in [
        ("Beta", "Zara", "Second", 300_u64),
        ("alpha", "Kai", "Third", 100),
        ("Gamma", "Kai", "First", 200),
    ] {
        let mut track = Track {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            source: "Local".into(),
            ..Track::default()
        };
        track.id = track.location.clone() + title;
        track.modified = added;
        store.upsert(&track).unwrap();
    }
    let order = |sort: &str| {
        store
            .page("", "All", sort, 0, 10)
            .unwrap()
            .into_iter()
            .map(|track| track.title)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order("Title"),
        ["alpha", "Beta", "Gamma"],
        "a is before B, whatever the case"
    );
    assert_eq!(
        order("Added (newest)"),
        ["Beta", "Gamma", "alpha"],
        "the newest recording first"
    );
    assert_eq!(
        order("Added (oldest)"),
        ["alpha", "Gamma", "Beta"],
        "the oldest recording first"
    );
    assert_eq!(
        order("Manual"),
        ["Beta", "alpha", "Gamma"],
        "the order the collection was built in"
    );
    assert_eq!(
        order("Artist"),
        ["alpha", "Gamma", "Beta"],
        "two songs by one artist stay together, by title"
    );
    assert_eq!(order("Album"), ["Gamma", "Beta", "alpha"], "by record");
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A catalogue from before plain YouTube was removed opens with every trace of it
    /// moved to YouTube Music: the songs, the saved queue and the search shelf.
    #[test]
    fn an_older_catalogue_moves_plain_youtube_to_music() {
        let old = Track {
            id: "youtube:dQw4w9WgXcQ".into(),
            title: "Song".into(),
            source: "YouTube".into(),
            location: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            liked: true,
            ..Track::default()
        };
        let sc = Track { id: "soundcloud:1".into(), source: "SoundCloud".into(), ..Track::default() };
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
                 CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
                 PRAGMA user_version=1;",
            )
            .unwrap();
        for t in [&old, &sc] {
            connection
                .execute(UPSERT, params![t.id, t.title, t.artist, t.album, false, 0i64, serde_json::to_string(t).unwrap()])
                .unwrap();
        }
        let queue = Queue { tracks: vec![old.clone()], current: Some(0), ..Queue::default() };
        connection.execute("INSERT INTO state VALUES('queue',?1)", [serde_json::to_string(&queue).unwrap()]).unwrap();
        connection.execute("INSERT INTO state VALUES('settings',?1)", [r#"{"music_source":"YouTube","volume":0.3}"#]).unwrap();
        let store = Store::fresh(connection).unwrap();
        let moved = store.get(&old.id).unwrap().expect("the song keeps its id");
        assert_eq!(moved.source, crate::provider::MUSIC);
        assert_eq!(moved.location, "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
        assert!(moved.liked, "and everything the listener gave it");
        assert_eq!(store.get(&sc.id).unwrap().unwrap().source, "SoundCloud");
        let (settings, queue) = store.restore().unwrap();
        assert_eq!(settings.music_source, crate::provider::MUSIC);
        assert_eq!(settings.volume, 0.3);
        assert_eq!(queue.tracks[0].source, crate::provider::MUSIC);
        let version: i64 = store.connection.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, 3);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_library_lives_in_the_data_home_rather_than_in_temporary_storage() {
        if std::env::var_os("RILLUNE_DATA_DIR").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let dir = data_dir();
        assert!(
            !dir.starts_with(std::env::temp_dir()),
            "a catalogue kept in {} does not survive a reboot",
            dir.display()
        );
        assert!(
            dir.ends_with("Rillune-GPUI"),
            "Rillune keeps its own folder: {}",
            dir.display()
        );
    }
    #[test]
    fn a_batch_import_keeps_what_the_library_already_knows() {
        let dir = std::env::temp_dir().join(format!("rillune-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Store::open(&dir.join("library.sqlite")).unwrap();
        let first = track(&dir, "First");
        db.ingest(&first).unwrap();
        let mut liked = first.clone();
        liked.liked = true;
        db.upsert(&liked).unwrap();
        let saved = db
            .ingest_all(&[first.clone(), track(&dir, "Second")])
            .unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(db.count().unwrap(), 2);
        assert!(saved[0].liked, "a fresh lookup cannot un-like a song");
        assert!(!saved[1].liked);
        assert_eq!(
            saved.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            vec!["First", "Second"],
            "a batch comes back in the order it went in"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Opening a big playlist is the moment a listener waits, so the read is
    /// measured rather than assumed fast.
    #[test]
    fn a_two_thousand_song_playlist_opens_without_a_stall() {
        let dir = std::env::temp_dir().join(format!("rillune-big-pl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tracks: Vec<Track> = (0..2000).map(|i| track(&dir, &format!("{i:04}"))).collect();
        let mut db = Store::open(&dir.join("library.sqlite")).unwrap();
        db.ingest_all(&tracks).unwrap();
        db.save_playlist(None, "Everything", &tracks).unwrap();
        let id = db.playlists().unwrap()[0].0;
        let started = Instant::now();
        let loaded = db.playlist(id).unwrap();
        let opened = started.elapsed();
        assert_eq!(loaded.len(), 2000, "every song came back");
        println!("2000-song playlist opened in {} ms", opened.as_millis());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A queue holds its songs as they were when it was made. Playing one of them to the
    /// end once took away the cover that had come since, and the like given since.
    #[test]
    fn playing_an_old_copy_of_a_song_takes_nothing_away() {
        let dir = std::env::temp_dir().join(format!("rillune-heard-{}", std::process::id()));
        let mut db = Store::open(&dir.join("t.sqlite")).unwrap();
        let old = Track { id: "a".into(), title: "A".into(), ..Track::default() };
        db.upsert(&old).unwrap();
        db.upsert(&Track { liked: true, blocked: false, cover: Some("c.jpg".into()), ..old.clone() }).unwrap();
        db.heard(&old, false).unwrap();
        let list = db.save_playlist(None, "L", &[]).unwrap();
        db.add_to_playlist(list, &old).unwrap();
        let now = db.get("a").unwrap().unwrap();
        assert!(now.liked && now.cover.is_some());
        // A like taken back is a change, and is kept; the cover stays all the same.
        db.upsert(&old).unwrap();
        let now = db.get("a").unwrap().unwrap();
        assert!(!now.liked && now.cover.is_some());
        assert_eq!(db.history().unwrap().len(), 1);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A playlist is only useful if songs can be put into it and taken back out
    /// one at a time, which is what the row buttons do.
    // The library on a bad day: busy, read-only, from a newer Rillune, one row torn.
    fn unhappy(name: &str, songs: usize) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rillune-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.sqlite");
        let store = Store::open(&path).unwrap();
        for n in 0..songs {
            store.upsert(&numbered(n)).unwrap();
        }
        path
    }
    fn numbered(n: usize) -> Track {
        Track { id: format!("s{n}"), title: format!("Song {n}"), artist: "A".into(), album: "B".into(), source: "Local".into(), location: format!("{n}.flac"), duration: 60., ..Track::default() }
    }
    fn titles(store: &Store) -> usize {
        store.page("", "All", "Title", 0, 100).map_or(0, |p| p.len())
    }

    #[test]
    fn a_library_that_is_busy_is_not_taken_for_a_broken_one() {
        let path = unhappy("busy", 3);
        let fresh = path.with_file_name("library-fresh.sqlite");
        let other = Connection::open(&path).unwrap();
        // Without a journal beside it nobody else can even read it.
        other.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE").unwrap();
        // Held for good: the listener is told, and nothing takes the library's place.
        let error = Store::resilient(&path, Duration::ZERO).err().expect("somebody else has it");
        assert!(busy(&error) && format!("{error:#}").contains("Another program is using the library"), "{error:#}");
        assert!(!fresh.exists());
        // Held longer than one try waits.
        let wait = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            other.execute_batch("COMMIT").unwrap();
        });
        let (store, said) = Store::open_resilient(&path).unwrap();
        wait.join().unwrap();
        assert!(!fresh.exists(), "an empty library beside the full one: {said:?}");
        assert_eq!((store.count().unwrap(), said), (3, None));
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_library_that_can_only_be_read_is_read() {
        for journal in ["WAL", "DELETE"] {
            let path = unhappy(&format!("readonly-{journal}"), 3);
            Connection::open(&path).unwrap().query_row(&format!("PRAGMA journal_mode={journal}"), [], |_| Ok(())).unwrap();
            let before = std::fs::read(&path).unwrap();
            let mut may = std::fs::metadata(&path).unwrap().permissions();
            may.set_readonly(true);
            std::fs::set_permissions(&path, may.clone()).unwrap();
            // Who runs Linux as its administrator may write into every file, this one too.
            if std::fs::OpenOptions::new().write(true).open(&path).is_ok() {
                eprintln!("not tried: nothing is read-only for this user");
                return;
            }
            let (found, said) = Store::open_resilient(&path).unwrap();
            let (count, listed, only, wrote) = (found.count().unwrap(), titles(&found), found.read_only(), found.upsert(&numbered(9)).is_ok());
            drop(found);
            #[allow(clippy::permissions_set_readonly_false)]
            may.set_readonly(false);
            std::fs::set_permissions(&path, may).unwrap();
            assert_eq!((count, listed, only, wrote), (3, 3, true, false), "{journal}");
            assert!(said.is_some_and(|s| s.contains("can only be read")), "{journal}: the listener is told");
            assert!(!path.with_file_name("library-fresh.sqlite").exists());
            assert_eq!(std::fs::read(&path).unwrap(), before);
            // The way that is left where no journal can be made beside it.
            let url = format!("{}?immutable=1", url::Url::from_file_path(&path).unwrap());
            assert_eq!(Store::over(Connection::open_with_flags(url, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI).unwrap()).count().unwrap(), 3);
            assert!(!Store::open(&path).unwrap().read_only(), "and written again once it may be");
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
        }
    }

    #[test]
    fn a_newer_library_keeps_its_version() {
        let path = unhappy("newer", 1);
        let look = || {
            let c = Connection::open(&path).unwrap();
            let indexes: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE type='index'", [], |r| r.get(0)).unwrap();
            (c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), indexes)
        };
        assert_eq!(Store::open(&path).unwrap().notice(), None);
        Connection::open(&path).unwrap().execute_batch("PRAGMA user_version=9; DROP INDEX song_added; CREATE INDEX track_title ON tracks(title)").unwrap();
        let before = look();
        let (store, _) = Store::open_resilient(&path).unwrap();
        assert!(store.notice().is_some_and(|s| s.contains("newer Rillune")));
        assert_eq!(titles(&store), 1);
        drop(store);
        assert_eq!((look(), before.0), (before, 9), "nothing of its making was changed");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn one_unreadable_song_does_not_hide_the_others() {
        let path = unhappy("row", 5);
        let mut store = Store::open(&path).unwrap();
        let list = store.save_playlist(None, "Night", &(0..5).map(numbered).collect::<Vec<_>>()).unwrap();
        for n in 0..5 {
            store.heard(&numbered(n), false).unwrap();
        }
        const TORN: &str = "{\"id\":";
        Connection::open(&path).unwrap().execute("UPDATE tracks SET data=?1 WHERE id='s2'", [TORN]).unwrap();
        let read = |store: &Store| {
            [
                titles(store),
                store.history().unwrap().len(),
                store.group_page("Artist", "A", "Title", 0, 50).unwrap().len(),
                store.group_songs("Album", "B").unwrap().len(),
                store.playlist_page(list, 0, 50).unwrap().len(),
                store.playlist(list).unwrap().len(),
                store.placed_playlist(list).unwrap().len(),
            ]
        };
        assert_eq!(read(&store), [4; 7]);
        // It still has its place in the playlist and its row in the library.
        assert_eq!(store.count_playlist(list), 5);
        let kept: String = store.connection.query_row("SELECT data FROM tracks WHERE id='s2'", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, TORN);
        assert_eq!((store.count_kind("", "").unwrap(), store.count_kind("song", "").unwrap(), store.count_group("Artist", "A").unwrap()), (4, 4, 4));
        // As an old version left it: moved over and given its indexes all the same.
        store.connection.execute_batch("DROP INDEX song_title; DROP INDEX song_liked; PRAGMA user_version=0").unwrap();
        drop(store);
        let (store, said) = Store::open_resilient(&path).unwrap();
        assert_eq!((read(&store), said), ([4; 7], None));
        let indexes: i64 = store.connection.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('song_title','song_liked')", [], |r| r.get(0)).unwrap();
        assert_eq!(indexes, 2);
        // Whoever has the song anew mends it.
        store.ingest(&numbered(2)).unwrap();
        assert_eq!(read(&store), [5; 7]);
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_length_without_end_does_not_make_a_song_unreadable() {
        let path = unhappy("endless", 0);
        let mut store = Store::open(&path).unwrap();
        for (n, duration) in [f64::INFINITY, f64::NAN, f64::NEG_INFINITY].into_iter().enumerate() {
            let t = Track { duration, ..numbered(n) };
            store.upsert(&t).unwrap();
            store.ingest(&t).unwrap();
            store.save_playlist(None, &format!("List {n}"), &[Track { duration, ..numbered(n + 10) }]).unwrap();
            store.save_state("queue", &Queue { tracks: vec![t], ..Queue::default() }).unwrap();
            assert_eq!(store.restore().unwrap().1.tracks[0].duration, 0.);
        }
        assert_eq!(titles(&store), 6);
        assert!(store.page("", "", "Title", 0, 9).unwrap().iter().all(|t| t.duration == 0.));
        // One an earlier version wrote.
        store.connection.execute("UPDATE tracks SET data=replace(data,'\"duration\":0.0','\"duration\":null')", []).unwrap();
        assert_eq!(titles(&store), 6);
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Five thousand songs from a service, with long addresses, are more than 4 MB.
    #[test]
    fn a_full_queue_is_kept() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let tracks: Vec<Track> = (0..5000).map(|n| Track { thumbnail: format!("https://i.ytimg.com/{}", "x".repeat(700)), ..numbered(n) }).collect();
        store.save_state("queue", &Queue { tracks, current: Some(4000), ..Queue::default() }).unwrap();
        let (_, queue) = store.restore().unwrap();
        assert_eq!((queue.tracks.len(), queue.current), (5000, Some(4000)));
    }

    /// The window and a download change the same playlist at the same moment.
    #[test]
    fn two_at_once_both_change_a_playlist() {
        let path = unhappy("two", 60);
        let mut store = Store::open(&path).unwrap();
        // Known songs: nothing else is written that would have the two take turns.
        let list = store.save_playlist(None, "Night", &(40..60).map(numbered).collect::<Vec<_>>()).unwrap();
        std::thread::scope(|s| {
            for half in 0..2 {
                let path = &path;
                s.spawn(move || {
                    let mut own = Store::open(path).unwrap();
                    for n in (0..40).filter(|n| n % 2 == half) {
                        assert!(own.add_to_playlist(list, &numbered(n)).unwrap());
                        if n < 20 {
                            assert!(own.remove_from_playlist(list, &format!("s{}", n + 40)).unwrap());
                        }
                    }
                });
            }
        });
        let mut there = store.playlist_ids(list).unwrap();
        there.sort_unstable();
        let mut want: Vec<String> = (0..40).map(|n| format!("s{n}")).collect();
        want.sort_unstable();
        assert_eq!(there, want);
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// As long as the library cannot be opened, the one beside it is: what was put there the
    /// last time is there again.
    #[test]
    fn the_library_beside_a_broken_one_is_opened_again() {
        let path = unhappy("beside", 0);
        std::fs::write(&path, b"torn".repeat(900)).unwrap();
        let _ = std::fs::remove_file(path.with_file_name("library.sqlite-wal"));
        let (store, said) = Store::open_resilient(&path).unwrap();
        assert!(said.is_some());
        store.upsert(&numbered(1)).unwrap();
        drop(store);
        let (store, said) = Store::open_resilient(&path).unwrap();
        assert!(said.is_some() && store.count().unwrap() == 1);
        drop(store);
        assert_eq!(std::fs::read(&path).unwrap(), b"torn".repeat(900));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A truncated or corrupt database is the worst day a library can have, and
    /// the player has to keep playing through it.
    #[test]
    fn an_unreadable_library_is_left_alone_and_the_player_carries_on() {
        let dir = std::env::temp_dir().join(format!("rillune-ruined-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.sqlite");
        std::fs::write(&path, b"not a database at all, not even close").unwrap();
        let (store, warning) = Store::open_resilient(&path).unwrap();
        let warning = warning.expect("the listener is told what happened");
        assert!(
            warning.contains("could not be opened"),
            "the message says what went wrong: {warning}"
        );
        assert_eq!(store.count().unwrap(), 0, "the new library starts empty");
        let one = track(&dir, "Keeper");
        store.ingest(&one).unwrap();
        assert_eq!(store.count().unwrap(), 1, "and it takes songs");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"not a database at all, not even close",
            "nothing was written over the file that could not be read"
        );
        assert!(
            dir.join("library-fresh.sqlite").exists(),
            "the new one sits beside it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn songs_go_into_a_playlist_and_come_back_out() {
        let dir = std::env::temp_dir().join(format!("rillune-pl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = Store::open(&dir.join("library.sqlite")).unwrap();
        let one = track(&dir, "One");
        let two = track(&dir, "Two");
        let created = db
            .save_playlist(None, "Road", std::slice::from_ref(&one))
            .unwrap();
        assert_eq!(created, db.playlists().unwrap()[0].0);
        let id = db.playlists().unwrap()[0].0;
        assert!(
            db.add_to_playlist(id, &two).unwrap(),
            "the song was not there"
        );
        assert!(
            !db.add_to_playlist(id, &two).unwrap(),
            "the same song is not listed twice"
        );
        assert_eq!(db.playlist(id).unwrap().len(), 2);
        assert_eq!(
            db.playlist(id)
                .unwrap()
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            vec!["One", "Two"],
            "a song joins the end of the list"
        );
        assert!(db.remove_from_playlist(id, &one.id).unwrap());
        assert_eq!(db.playlist(id).unwrap().len(), 1);
        assert!(
            !db.remove_from_playlist(id, &one.id).unwrap(),
            "taking out what is not there changes nothing"
        );
        // A song added from a search is stored on the way in, so the playlist can
        // still name it after the library is opened again.
        let far = track(&dir, "Far");
        assert!(db.add_to_playlist(id, &far).unwrap());
        assert!(db.get(&far.id).unwrap().is_some());
        // The picker reads names and sizes in one pass, and knows a song is inside.
        let picks = db.playlist_picks().unwrap();
        assert_eq!(
            picks
                .iter()
                .map(|(_, name, count)| (name.as_str(), *count))
                .collect::<Vec<_>>(),
            vec![("Road", 2)],
            "the picker counts what is really stored"
        );
        assert!(db.playlist_holds(id, &two.id).unwrap());
        assert!(!db.playlist_holds(id, &one.id).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// at a time SQLite commits each on its own, so the batch path is measured
    /// against the single path in the same test, and the whole import has to fit
    /// inside a time a person would notice.
    /// Two thousand songs is a real collection, not a stress figure. Written one
    /// at a time SQLite commits each on its own, so the batch path is measured
    /// against the single path in the same test, and the whole import has to fit
    /// inside a time a person would notice.
    #[test]
    fn a_two_thousand_song_library_arrives_fast_enough_to_notice() {
        let dir = std::env::temp_dir().join(format!("rillune-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tracks: Vec<Track> = (0..2000).map(|i| track(&dir, &format!("{i:04}"))).collect();
        let db = Store::open(&dir.join("library.sqlite")).unwrap();
        let started = Instant::now();
        db.ingest_all(&tracks).unwrap();
        let batched = started.elapsed();
        assert_eq!(db.count().unwrap(), 2000);
        // The same records through the door one at a time, which is what a scan
        // used to do: SQLite commits each on its own, and the disk is the cost.
        let one = Store::open(&dir.join("one-by-one.sqlite")).unwrap();
        let started = Instant::now();
        for t in &tracks {
            one.ingest(t).unwrap();
        }
        let singly = started.elapsed();
        let started = Instant::now();
        let page = db.page("", "All", "Title", 0, 500).unwrap();
        let read = started.elapsed();
        assert_eq!(page.len(), 500, "the first page arrives whole");
        let started = Instant::now();
        let found = db.page("1234", "All", "Title", 0, 500).unwrap();
        let searched = started.elapsed();
        assert!(!found.is_empty(), "a song can be found by its number");
        println!(
            "2000 songs: written in {} ms as a batch and {} ms one at a time, first page in {} ms, searched in {} ms",
            batched.as_millis(),
            singly.as_millis(),
            read.as_millis(),
            searched.as_millis()
        );
        assert!(
            batched < Duration::from_millis(700),
            "a two-thousand-song import took {} ms",
            batched.as_millis()
        );
        assert!(
            read < Duration::from_millis(250),
            "the first page of a 2000-song library took {} ms",
            read.as_millis()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record for a test library, written without touching the disk.
    fn track(dir: &std::path::Path, name: &str) -> Track {
        Track {
            id: format!("local:{}", name),
            title: name.to_owned(),
            artist: "Catalogue".to_owned(),
            album: "Many".to_owned(),
            source: "Local".into(),
            location: dir
                .join(format!("{name}.flac"))
                .to_string_lossy()
                .into_owned(),
            duration: 182.,
            modified: 1_700_000_000,
            ..Track::default()
        }
    }

    #[test]
    fn catalogue_refresh_preserves_likes_and_literal_search() {
        let dir = std::env::temp_dir().join(format!(
            "rillune-db-{}",
            crate::model::digest(format!("{:?}", std::time::SystemTime::now()).as_bytes())
        ));
        let db = Store::open(&dir.join("library.sqlite")).unwrap();
        let t = Track {
            id: "test".into(),
            title: "100% real".into(),
            liked: true,
            ..Track::default()
        };
        db.upsert(&t).unwrap();
        let updated = Track {
            liked: false,
            ..t.clone()
        };
        db.ingest(&updated).unwrap();
        assert!(db.get("test").unwrap().unwrap().liked);
        assert_eq!(db.page("%", "Liked", "Title", 0, 50).unwrap().len(), 1);
        assert!(db.page("_", "Liked", "Title", 0, 50).unwrap().is_empty());
        db.save_state(
            "queue",
            &Queue {
                tracks: vec![t],
                current: Some(0),
                ..Queue::default()
            },
        )
        .unwrap();
        drop(db);
        assert_eq!(
            Store::open(&dir.join("library.sqlite"))
                .unwrap()
                .restore()
                .unwrap()
                .1
                .current,
            Some(0)
        );
    }
}

#[test]
fn the_old_violet_becomes_the_default_accent_once() {
    let dir = std::env::temp_dir().join(format!("rillune-accent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("library.sqlite");
    {
        let store = Store::open(&path).unwrap();
        store.connection.execute_batch("PRAGMA user_version=2;").unwrap();
        let s = Settings { accent: "#b69df8".into(), ..Settings::default() };
        store.save_state("settings", &s).unwrap();
    }
    let store = Store::open(&path).unwrap();
    let s: Settings = store.state("settings").unwrap();
    assert_eq!(crate::theme::accent(&s.accent), crate::theme::DEFAULT_ACCENT);
    // Purple chosen after the move stays purple.
    store.save_state("settings", &Settings { accent: "#B69DF8".into(), ..Settings::default() }).unwrap();
    drop(store);
    let s: Settings = Store::open(&path).unwrap().state("settings").unwrap();
    assert_eq!(s.accent, "#B69DF8");
    // Nobody's light mode is purple unless they chose it: the default is the peach there.
    let light = crate::theme::of(&Settings::default(), true);
    assert_eq!(light.accent, crate::theme::LIGHT_ACCENT);
    for t in crate::model::built_in_themes() {
        if t.name == "Rillune Night" {
            assert_eq!(crate::theme::accent(&t.accent), crate::theme::DEFAULT_ACCENT);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
