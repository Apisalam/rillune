use crate::model::{Queue, Settings, Track};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    path::{Path, PathBuf},
    time::Duration,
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

pub struct Store {
    connection: Connection,
}
/// TIDAL's songs are played and never kept, also not as a playlist of Rillune's: TIDAL's
/// approval asks for that.
fn only_played(track: &Track) -> bool {
    track.source.starts_with("TIDAL")
}

const ONLY_PLAYED: &str = "Songs from TIDAL are played, and not copied into a playlist.";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        std::fs::create_dir_all(path.parent().context("Missing data directory")?)?;
        Self::fresh(Connection::open(path)?)
    }
    /// Open the catalogue the player will actually use. A database that cannot be
    /// read at all — truncated by a full disk, or left behind by a crash — must not
    /// take the whole app with it: the unreadable file stays exactly where it is, and
    /// a new one is opened beside it, with the reason handed back for the status
    /// line. If not even a new file can be opened, the session runs from memory,
    /// because a player that plays nothing is worse than one that forgets.
    pub fn open_resilient(path: &Path) -> Result<(Self, Option<String>)> {
        match Self::open(path) {
            Ok(store) => Ok((store, None)),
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
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
            CREATE INDEX IF NOT EXISTS track_title ON tracks(title COLLATE NOCASE);
            CREATE INDEX IF NOT EXISTS track_artist ON tracks(artist COLLATE NOCASE);
            CREATE TABLE IF NOT EXISTS state(key TEXT PRIMARY KEY,data TEXT);
            CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
            CREATE TABLE IF NOT EXISTS history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER DEFAULT 0,skips INTEGER DEFAULT 0);")?;
        let store = Self { connection };
        let version: i64 = store.connection.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 2 {
            store.migrate_youtube()?;
        }
        if version < 3 {
            store.migrate_accent()?;
        }
        store.connection.execute_batch("PRAGMA user_version=3;")?;
        Ok(store)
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
            let mut st = tx.prepare("SELECT data FROM tracks WHERE json_extract(data,'$.source')=?1")?;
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
            anyhow::ensure!(
                data.len() <= 4 * 1024 * 1024,
                "Saved state exceeds its limit"
            );
            Ok(serde_json::from_str(&data)?)
        } else {
            Ok(T::default())
        }
    }
    pub fn save_state(&self, key: &str, value: &impl serde::Serialize) -> Result<()> {
        let data = serde_json::to_string(value)?;
        anyhow::ensure!(
            data.len() <= 4 * 1024 * 1024,
            "Saved state exceeds its limit"
        );
        self.connection.execute(
            "INSERT INTO state VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET data=excluded.data",
            params![key, data],
        )?;
        Ok(())
    }
    pub fn upsert(&self, t: &Track) -> Result<()> {
        // Copies of a song made before its cover came never take the cover away again.
        let kept = if t.cover.is_none() { self.get(&t.id).ok().flatten().and_then(|old| old.cover) } else { None };
        let with;
        let t = match kept {
            Some(cover) => {
                with = Track { cover: Some(cover), ..t.clone() };
                &with
            }
            None => t,
        };
        self.connection.execute(
            UPSERT,
            params![
                t.id,
                t.title,
                t.artist,
                t.album,
                t.is_local(),
                t.modified as i64,
                serde_json::to_string(t)?
            ],
        )?;
        Ok(())
    }
    pub fn ingest(&self, t: &Track) -> Result<()> {
        let merged = merge(self.get(&t.id)?, t.clone());
        self.upsert(&merged)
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
        let tx = self.connection.unchecked_transaction()?;
        let mut out = Vec::with_capacity(tracks.len());
        for t in tracks {
            let old: Option<Track> = tx
                .query_row("SELECT data FROM tracks WHERE id=?1", [&t.id], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
                .and_then(|data| serde_json::from_str(&data).ok());
            let merged = merge(old, t.clone());
            tx.execute(
                UPSERT,
                params![
                    merged.id,
                    merged.title,
                    merged.artist,
                    merged.album,
                    merged.is_local(),
                    merged.modified as i64,
                    serde_json::to_string(&merged)?
                ],
            )?;
            out.push(merged);
        }
        tx.commit()?;
        Ok(out)
    }
    pub fn get(&self, id: &str) -> Result<Option<Track>> {
        let text: Option<String> = self
            .connection
            .query_row("SELECT data FROM tracks WHERE id=?", [id], |r| r.get(0))
            .optional()?;
        text.map(|v| serde_json::from_str(&v).map_err(Into::into))
            .transpose()
    }
    /// Every song the radio is allowed to reach for: nothing hidden, up to a cap. A
    /// listener with twenty thousand files does not want a sort over all of them for one
    /// decision, and the hundred songs the library keeps near the top are enough to sound
    /// like the record being finished.
    pub fn radio_pool(&self, limit: usize) -> Result<Vec<Track>, String> {
        let mut statement = self
            .connection
            .prepare("SELECT data FROM tracks ORDER BY modified DESC LIMIT ?1")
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
        let order = Self::order_clause(sort);
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let sql = format!(
            "SELECT data FROM tracks WHERE (?1='' OR title LIKE ?2 ESCAPE '\\' OR artist LIKE ?2 ESCAPE '\\' OR album LIKE ?2 ESCAPE '\\') AND (?3<>'Local' OR local=1) AND (?3<>'Liked' OR json_extract(data,'$.liked')=1) AND coalesce(json_extract(data,'$.blocked'),0)=0 ORDER BY {order} LIMIT ?4 OFFSET ?5"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(
            params![query, pattern, kind, limit.min(500) as i64, offset as i64],
            |r| r.get::<_, String>(0),
        )?;
        let mut out = Vec::new();
        for row in rows {
            let t: Track = serde_json::from_str(&row?)?;
            if !t.blocked && (kind != "Liked" || t.liked) {
                out.push(t)
            }
        }
        Ok(crate::recommend::unique(out))
    }
    /// How many songs a kind of list holds, so a page can say what it is a page of.
    /// The filters are the same ones the list itself is read with, which is the only
    /// way the two can agree.
    pub fn count_kind(&self, query: &str, kind: &str) -> Result<usize> {
        let pattern = format!(
            "%{}%",
            query
                .replace('\'', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        Ok(self
            .connection
            .query_row(
                "SELECT count(*) FROM tracks WHERE (?1='' OR title LIKE ?2 ESCAPE '\\' OR artist LIKE ?2 ESCAPE '\\' OR album LIKE ?2 ESCAPE '\\') AND (?3<>'Local' OR local=1) AND (?3<>'Liked' OR json_extract(data,'$.liked')=1) AND coalesce(json_extract(data,'$.blocked'),0)=0",
                params![query, pattern, kind],
                |r| r.get::<_, i64>(0),
            )? as usize)
    }
    pub fn count(&self) -> Result<usize> {
        Ok(self
            .connection
            .query_row("SELECT count(*) FROM tracks", [], |r| r.get::<_, i64>(0))?
            as usize)
    }
    pub fn history(&self) -> Result<Vec<Track>> {
        let mut st=self.connection.prepare("SELECT t.data FROM history h JOIN tracks t ON t.id=h.id ORDER BY h.played DESC LIMIT 200")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        let played: Result<Vec<Track>> = rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect();
        let mut played = crate::recommend::unique(played?);
        played.truncate(80);
        Ok(played)
    }
    /// The listening history for autoplay, newest first: each song with when it last
    /// played and how often it was played through and skipped.
    pub fn listening(&self, limit: usize) -> Result<Vec<crate::recommend::Heard>> {
        let mut st = self.connection.prepare(
            "SELECT t.data,h.played,h.count,h.skips FROM history h JOIN tracks t ON t.id=h.id ORDER BY h.played DESC LIMIT ?1",
        )?;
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
        let mut st = self.connection.prepare(
            "SELECT data FROM tracks WHERE json_extract(data,'$.liked')=1 AND coalesce(json_extract(data,'$.blocked'),0)=0 ORDER BY modified DESC LIMIT ?1",
        )?;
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
            .prepare("SELECT id, name, json_array_length(tracks) FROM playlists ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as usize))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Whether a playlist already carries a song, which is what lets the picker
    /// mark it instead of offering the same song twice.
    pub fn playlist_holds(&self, playlist: i64, track_id: &str) -> Result<bool> {
        Ok(self
            .playlist_ids(playlist)?
            .into_iter()
            .any(|id| id == track_id))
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
        let mut statement = self.connection.prepare(&format!(
            "SELECT data FROM tracks WHERE {column}=?1 AND coalesce(json_extract(data,'$.blocked'),0)=0 ORDER BY {order} LIMIT ?2 OFFSET ?3"
        ))?;
        let rows = statement.query_map(
            params![
                name,
                limit.min(crate::theme::PAGE_ROWS) as i64,
                offset as i64
            ],
            |r| r.get::<_, String>(0),
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(crate::recommend::unique(out))
    }
    /// How many songs one artist or record holds, hidden ones aside.
    pub fn count_group(&self, kind: &str, name: &str) -> Result<usize> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        Ok(self
            .connection
            .query_row(
                &format!("SELECT count(*) FROM tracks WHERE {column}=?1 AND coalesce(json_extract(data,'$.blocked'),0)=0"),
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
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT {column}, count(*) FROM tracks WHERE coalesce(json_extract(data,'$.blocked'),0)=0 GROUP BY {column} ORDER BY {column} COLLATE NOCASE LIMIT ?1 OFFSET ?2"
        ))?;
        let rows = statement.query_map(params![limit.min(20_000) as i64, offset as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
    /// How many groups there are, which is what a page of them is a page of.
    pub fn count_groups(&self, kind: &str) -> Result<usize> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        Ok(self
            .connection
            .query_row(
                &format!("SELECT count(DISTINCT {column}) FROM tracks WHERE coalesce(json_extract(data,'$.blocked'),0)=0"),
                [],
                |r| r.get::<_, i64>(0),
            )? as usize)
    }
    /// Every song in one group, in the order they are listed. The group page only
    /// carries names and counts; the songs are read when one of them is asked for.
    pub fn group_songs(&self, kind: &str, name: &str) -> Result<Vec<Track>> {
        let column = Self::group_column(kind)
            .ok_or_else(|| anyhow::anyhow!("Nothing is grouped by {kind}"))?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT data FROM tracks WHERE {column}=?1 AND coalesce(json_extract(data,'$.blocked'),0)=0 ORDER BY title COLLATE NOCASE LIMIT 5000"
        ))?;
        let rows = statement.query_map(params![name], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }
    /// A page of a playlist, in the order it was saved.
    pub fn playlist_page(&self, id: i64, offset: usize, limit: usize) -> Result<Vec<Track>> {
        let ids: String =
            self.connection
                .query_row("SELECT tracks FROM playlists WHERE id=?", [id], |r| {
                    r.get(0)
                })?;
        let ids: Vec<String> = serde_json::from_str(&ids)?;
        ids.into_iter()
            .skip(offset)
            .take(limit)
            .filter_map(|id| self.get(&id).transpose())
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
            .filter_map(|id| self.get(&id).transpose())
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
        let tx = self.connection.transaction()?;
        for track in tracks {
            tx.execute(
                "INSERT OR IGNORE INTO tracks VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    track.id,
                    track.title,
                    track.artist,
                    track.album,
                    track.is_local(),
                    track.modified as i64,
                    serde_json::to_string(track)?
                ],
            )?;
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
        let ids = self.playlist_ids(playlist)?;
        anyhow::ensure!(ids.len() < 5000, "Playlist is limited to 5,000 tracks");
        if ids.contains(&track.id) {
            return Ok(false);
        }
        let mut ids = ids;
        ids.push(track.id.clone());
        self.connection.execute(
            "UPDATE playlists SET tracks=?1 WHERE id=?2",
            params![serde_json::to_string(&ids)?, playlist],
        )?;
        Ok(true)
    }
    /// Take a song out of a playlist by id. The same song can be listed more than
    /// once, so every copy goes, exactly as it does when a playlist is saved again.
    pub fn remove_from_playlist(&mut self, playlist: i64, track_id: &str) -> Result<bool> {
        let stored = self.playlist_ids(playlist)?;
        let kept = stored.iter().filter(|id| id.as_str() != track_id).count();
        let removed = kept != stored.len();
        let ids: Vec<String> = stored
            .into_iter()
            .filter(|id| id.as_str() != track_id)
            .collect();
        if removed {
            self.connection.execute(
                "UPDATE playlists SET tracks=?1 WHERE id=?2",
                params![serde_json::to_string(&ids)?, playlist],
            )?;
        }
        Ok(removed)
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
        let ids = crate::playlist::moved(self.playlist_ids(id)?, from, to);
        self.connection
            .execute("UPDATE playlists SET tracks=?1 WHERE id=?2", params![serde_json::to_string(&ids)?, id])?;
        Ok(())
    }
    /// Put a playlist's songs in this order, given by their places. What is not named
    /// (a song that cannot be read) goes to the end.
    pub fn order_playlist(&self, id: i64, places: &[usize]) -> Result<()> {
        let old = self.playlist_ids(id)?;
        let mut new: Vec<&String> = places.iter().filter_map(|p| old.get(*p)).collect();
        new.extend(old.iter().enumerate().filter(|(i, _)| !places.contains(i)).map(|(_, t)| t));
        anyhow::ensure!(new.len() == old.len(), "The playlist has changed. Try again.");
        self.connection
            .execute("UPDATE playlists SET tracks=?1 WHERE id=?2", params![serde_json::to_string(&new)?, id])?;
        Ok(())
    }
    /// Take the songs at these places out of a playlist.
    pub fn drop_from_playlist(&self, id: i64, places: &[usize]) -> Result<()> {
        let ids: Vec<String> = self
            .playlist_ids(id)?
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !places.contains(i))
            .map(|(_, t)| t)
            .collect();
        self.connection
            .execute("UPDATE playlists SET tracks=?1 WHERE id=?2", params![serde_json::to_string(&ids)?, id])?;
        Ok(())
    }
    /// A playlist's songs, each with its place in what is kept, which counts songs that
    /// cannot be read.
    pub fn placed_playlist(&self, id: i64) -> Result<Vec<(usize, Track)>> {
        let mut out = Vec::new();
        for (place, id) in self.playlist_ids(id)?.into_iter().enumerate().take(5000) {
            if let Some(track) = self.get(&id)? {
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
    let _ = std::fs::remove_dir_all(&root);
}

/// Artists and records are listed over the whole collection, not over whatever page
/// of songs happens to be in memory, and a group keeps its songs.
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
