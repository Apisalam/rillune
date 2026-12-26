//! What is known of songs for mixing them: heard once from the file Rillune has anyway, in
//! the background, and written down beside the library in a table of its own.

use super::analyse::{Analyser, Analysis, Beat, VERSION};
use super::plan::{Around, ByHand, Transition, plan, plan_by_hand};
use crate::{model::Track, process::CommandExt as _};
use anyhow::{Context, Result};
use rodio::{Decoder, Source};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// As many songs are remembered. Those not asked for the longest go first.
const MOST: i64 = 20_000;
/// So many are held in memory at once.
const HELD: usize = 600;
/// The player asks here between two pauses of its own: it never waits longer for a library
/// that is being written to, and asks again after `AGAIN`.
const PATIENCE: Duration = Duration::from_millis(100);
const AGAIN: Duration = Duration::from_secs(2);
/// Nothing longer is listened to: it is a mix already, or a book.
const LONGEST: f64 = 3. * 3600.;

/// What a list shows of a song. `known` is false until Rillune has heard it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub known: bool,
    /// None when it has no steady beat.
    pub bpm: Option<f32>,
    /// "8A".
    pub key: Option<String>,
    /// How lively it is, 0 to 1.
    pub energy: f32,
}
impl From<&Analysis> for About {
    fn from(a: &Analysis) -> Self {
        Self { known: true, bpm: (a.kind == super::Kind::Beat).then_some(a.bpm), key: a.key.map(|k| k.code()), energy: a.drive }
    }
}

/// Whether Rillune may listen to a song at all, and mix it: TIDAL's are never touched.
pub fn may(t: &Track) -> bool {
    !crate::source::tidal::is_tidal(t)
}

#[derive(Default)]
struct Inner {
    /// Where the library is, until its table has been opened or could not be.
    data: Option<PathBuf>,
    db: Option<Connection>,
    /// The library was busy: not asked again before this.
    busy: Option<Instant>,
    held: HashMap<String, (Stamp, Arc<Analysis>)>,
    /// Known not to be there: not looked for again.
    missing: HashSet<String>,
    pairs: HashMap<(String, String), ByHand>,
    /// First the songs of the player, then those of a list.
    soon: VecDeque<(String, PathBuf)>,
    later: VecDeque<(String, PathBuf)>,
    now: Option<String>,
    failed: HashSet<(String, Stamp)>,
    running: bool,
}
/// A file as it was: another length or another date is another recording.
type Stamp = (u64, u64);
fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    Some((m.len(), at))
}

pub struct Notes {
    inner: Mutex<Inner>,
    wake: Condvar,
    ffmpeg: Mutex<PathBuf>,
    /// The songs Rillune has kept from the network, by the names it gives them.
    cache: PathBuf,
    version: AtomicU64,
    over: AtomicBool,
}
impl Notes {
    /// `data` is the folder with the library. None: nothing is written down.
    pub fn open(data: Option<&Path>, cache: PathBuf, ffmpeg: PathBuf) -> Arc<Self> {
        let inner = Inner { data: data.map(|d| d.join("library.sqlite")), ..Inner::default() };
        Arc::new(Self { inner: Mutex::new(inner), wake: Condvar::new(), ffmpeg: Mutex::new(ffmpeg), cache, version: AtomicU64::new(1), over: AtomicBool::new(false) })
    }
    fn table(path: &Path) -> Result<Connection> {
        let db = Connection::open(path)?;
        db.busy_timeout(PATIENCE)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS mix_songs(id TEXT PRIMARY KEY, size INTEGER NOT NULL, changed INTEGER NOT NULL, version INTEGER NOT NULL, seen INTEGER NOT NULL, data TEXT NOT NULL, beats BLOB NOT NULL, energy BLOB NOT NULL, outline BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS mix_pairs(a TEXT NOT NULL, b TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(a, b));
             CREATE TABLE IF NOT EXISTS mix_marks(id TEXT NOT NULL, at REAL NOT NULL, PRIMARY KEY(id, at));",
        )?;
        Ok(db)
    }
    fn pairs(db: &Connection) -> Result<HashMap<(String, String), ByHand>> {
        let mut ask = db.prepare("SELECT a, b, data FROM mix_pairs")?;
        let rows = ask.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get::<_, String>(2)?)))?;
        Ok(rows.flatten().filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?))).collect())
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        // Whoever does not mix never opens it. A library that is not there yet may come.
        if inner.busy.is_none_or(|t| Instant::now() >= t) && inner.data.as_ref().is_some_and(|p| p.is_file()) && let Some(path) = inner.data.take() {
            match Self::table(&path).and_then(|db| Ok((Self::pairs(&db)?, db))) {
                Ok((kept, db)) => {
                    (inner.db, inner.busy) = (Some(db), None);
                    inner.pairs.extend(kept);
                }
                Err(e) if busy(&e) => (inner.data, inner.busy) = (Some(path), Some(Instant::now() + AGAIN)),
                // Without the table everything works, and is heard again next time.
                Err(_) => inner.busy = None,
            }
            inner.missing.clear();
        }
        inner
    }
    pub fn set_ffmpeg(&self, to: &Path) {
        *self.ffmpeg.lock().unwrap_or_else(|p| p.into_inner()) = to.to_owned();
    }
    pub(super) fn ffmpeg(&self) -> PathBuf {
        self.ffmpeg.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    /// Goes up whenever something new is known, or a pair was set by hand.
    pub fn version(&self) -> u64 {
        self.version.load(Relaxed)
    }
    fn changed(&self) {
        self.version.fetch_add(1, Relaxed);
    }

    /// What is known of a song, whichever file it was heard from.
    pub fn get(&self, id: &str) -> Option<Arc<Analysis>> {
        self.find(&mut self.lock(), id).map(|(_, a)| a)
    }
    /// What is known of the very file that is played.
    pub fn of(&self, id: &str, path: &Path) -> Option<Arc<Analysis>> {
        let (was, a) = self.find(&mut self.lock(), id)?;
        (Some(was) == stamp(path)).then_some(a)
    }
    pub fn about(&self, t: &Track) -> About {
        if !may(t) {
            return About::default();
        }
        self.get(&t.id).map(|a| About::from(&*a)).unwrap_or_default()
    }
    fn find(&self, inner: &mut Inner, id: &str) -> Option<(Stamp, Arc<Analysis>)> {
        if let Some(found) = inner.held.get(id) {
            return Some(found.clone());
        }
        if inner.missing.contains(id) {
            return None;
        }
        let read = inner.db.as_ref().and_then(|db| read(db, id).ok().flatten());
        match read {
            Some(found) => {
                Self::hold(inner, id, found.clone());
                Some(found)
            }
            None => {
                inner.missing.insert(id.to_owned());
                None
            }
        }
    }
    fn hold(inner: &mut Inner, id: &str, found: (Stamp, Arc<Analysis>)) {
        if inner.held.len() >= HELD {
            inner.held.clear();
        }
        inner.missing.remove(id);
        inner.held.insert(id.to_owned(), found);
    }

    /// The file Rillune has of a song, if it has one: it never fetches one for this.
    pub fn file(&self, t: &Track) -> Option<PathBuf> {
        if !may(t) {
            return None;
        }
        let path = if t.is_local() { PathBuf::from(&t.location) } else { self.cache.join(format!("{}.audio", crate::model::digest(t.id.as_bytes()))) };
        path.is_file().then_some(path)
    }
    /// Listen to this file soon, before the songs of a list.
    pub fn listen(self: &Arc<Self>, t: &Track, path: &Path) {
        if may(t) {
            self.ask(&t.id, path, true);
        }
    }
    /// Listen to the songs of a list Rillune has files of, when there is nothing nearer to do.
    /// Those asked for before and not begun are let go of. How many there are to hear.
    pub fn learn(self: &Arc<Self>, tracks: &[Track]) -> usize {
        self.lock().later.clear();
        tracks.iter().filter_map(|t| Some((t, self.file(t)?))).filter(|(t, path)| self.ask(&t.id, path, false)).count()
    }
    /// How many are still to be heard, the one being heard with them.
    pub fn waiting(&self) -> usize {
        let inner = self.lock();
        inner.soon.len() + inner.later.len() + usize::from(inner.now.is_some())
    }
    fn ask(self: &Arc<Self>, id: &str, path: &Path, soon: bool) -> bool {
        let Some(stamp) = stamp(path) else { return false };
        let mut inner = self.lock();
        if inner.now.as_deref() == Some(id) || inner.soon.iter().any(|(i, _)| i == id) || inner.failed.contains(&(id.to_owned(), stamp)) {
            return false;
        }
        if self.find(&mut inner, id).is_some_and(|(was, _)| was == stamp) {
            return false;
        }
        let job = (id.to_owned(), path.to_owned());
        if soon {
            inner.later.retain(|(i, _)| i != id);
            inner.soon.push_back(job);
            // The player has gone on; what it asked for long ago is not needed.
            while inner.soon.len() > 4 {
                inner.soon.pop_front();
            }
        } else if inner.later.iter().any(|(i, _)| i == id) {
            return false;
        } else {
            inner.later.push_back(job);
        }
        if !inner.running {
            inner.running = true;
            let notes = Arc::downgrade(self);
            if std::thread::Builder::new().name("rillune-mix".into()).spawn(move || work(&notes)).is_err() {
                inner.running = false;
            }
        }
        self.wake.notify_all();
        true
    }
    /// Listen now, on this thread.
    pub fn hear(&self, id: &str, path: &Path) -> Result<Arc<Analysis>> {
        self.hear_while(id, path, &|| false)
    }
    /// The same, given up as soon as `over` says so.
    pub(super) fn hear_while(&self, id: &str, path: &Path, over: &dyn Fn() -> bool) -> Result<Arc<Analysis>> {
        let was = stamp(path).context("the file is not there")?;
        let heard = analyse_file(path, &self.ffmpeg(), &|| self.over.load(Relaxed) || over())?;
        let found = (was, Arc::new(heard));
        let mut inner = self.lock();
        if let Some(db) = &inner.db {
            // Not written, it is still known until Rillune is closed.
            let _ = write(db, id, was, &found.1);
        }
        Self::hold(&mut inner, id, found.clone());
        drop(inner);
        self.changed();
        Ok(found.1)
    }

    /// What is known of a song without its beats and its outline, for looking through a whole
    /// library: nothing of it stays in memory.
    pub(super) fn light(&self, id: &str) -> Option<Arc<Analysis>> {
        let inner = self.lock();
        if let Some((_, a)) = inner.held.get(id) {
            return Some(a.clone());
        }
        if inner.missing.contains(id) {
            return None;
        }
        let data: String = inner.db.as_ref()?.prepare_cached("SELECT data FROM mix_songs WHERE id = ?1 AND version = ?2").ok()?.query_row(params![id, VERSION], |r| r.get(0)).ok()?;
        Some(Arc::new(serde_json::from_str(&data).ok()?))
    }
    /// The marks the listener has set in a song for the decks, in seconds, in order.
    pub(super) fn marks(&self, id: &str) -> Vec<f32> {
        let inner = self.lock();
        let read = || -> Result<Vec<f32>> {
            let Some(db) = &inner.db else { return Ok(Vec::new()) };
            let mut ask = db.prepare_cached("SELECT at FROM mix_marks WHERE id = ?1 ORDER BY at")?;
            Ok(ask.query_map([id], |r| Ok(r.get::<_, f64>(0)? as f32))?.flatten().filter(|at| at.is_finite()).collect())
        };
        read().unwrap_or_default()
    }
    pub(super) fn set_marks(&self, id: &str, marks: &[f32]) -> Result<()> {
        let mut inner = self.lock();
        anyhow::ensure!(inner.busy.is_none(), "The library is busy. Try again in a moment.");
        let Some(db) = &mut inner.db else { return Ok(()) };
        let all = db.transaction()?;
        all.execute("DELETE FROM mix_marks WHERE id = ?1", [id])?;
        for at in marks {
            all.execute("INSERT OR IGNORE INTO mix_marks(id, at) VALUES(?1, ?2)", params![id, f64::from(*at)])?;
        }
        Ok(all.commit()?)
    }

    /// How the listener has these two meet, if they have said so.
    pub fn by_hand(&self, a: &str, b: &str) -> Option<ByHand> {
        self.lock().pairs.get(&(a.to_owned(), b.to_owned())).copied()
    }
    /// Keep a transition for this pair of songs. None: Rillune chooses again.
    pub fn keep(&self, a: &str, b: &str, set: Option<ByHand>) -> Result<()> {
        let mut inner = self.lock();
        anyhow::ensure!(inner.busy.is_none(), "The library is busy. Try again in a moment.");
        let key = (a.to_owned(), b.to_owned());
        match set {
            Some(s) => inner.pairs.insert(key, s),
            None => inner.pairs.remove(&key),
        };
        let done = match (&inner.db, set) {
            (Some(db), Some(s)) => db.execute("INSERT OR REPLACE INTO mix_pairs(a, b, data) VALUES(?1, ?2, ?3)", params![a, b, serde_json::to_string(&s)?]).map(drop),
            (Some(db), None) => db.execute("DELETE FROM mix_pairs WHERE a = ?1 AND b = ?2", [a, b]).map(drop),
            (None, _) => Ok(()),
        };
        drop(inner);
        self.changed();
        Ok(done?)
    }
    /// How two songs meet: as the listener set it, or as Rillune chooses.
    pub fn meet(&self, a: (&str, &Analysis), b: (&str, &Analysis), around: &Around) -> Transition {
        match self.by_hand(a.0, b.0) {
            Some(set) => plan_by_hand(a.1, b.1, &set, around),
            None => plan(a.1, b.1, around),
        }
    }
}
/// Whether somebody else is writing to the library, which will be over.
fn busy(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    matches!(e.downcast_ref::<rusqlite::Error>().and_then(|e| e.sqlite_error_code()), Some(DatabaseBusy | DatabaseLocked))
}
impl Drop for Notes {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
    }
}

fn work(notes: &std::sync::Weak<Notes>) {
    crate::mix::keep::gently();
    loop {
        let Some(n) = notes.upgrade() else { return };
        let job = {
            let mut inner = n.lock();
            let job = inner.soon.pop_front().or_else(|| inner.later.pop_front());
            match &job {
                Some((id, _)) => inner.now = Some(id.clone()),
                None => {
                    // Nothing to do for a while: the thread goes, and comes back when asked.
                    let (mut inner, waited) = n.wake.wait_timeout(inner, Duration::from_secs(5)).unwrap_or_else(|p| p.into_inner());
                    if waited.timed_out() && inner.soon.is_empty() && inner.later.is_empty() {
                        inner.running = false;
                        return;
                    }
                }
            }
            job
        };
        let Some((id, path)) = job else { continue };
        let was = stamp(&path);
        let heard = n.hear(&id, &path);
        let mut inner = n.lock();
        inner.now = None;
        if heard.is_err() && let Some(was) = was {
            inner.failed.insert((id, was));
        }
        let hurried = !inner.soon.is_empty();
        drop(inner);
        if !hurried {
            // A whole list is learnt beside everything else, not instead of it.
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}
/// This thread steps back for all others, where that is a call away.
fn gently() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        // SAFETY: the handle is this thread's own, and the call takes no memory.
        unsafe { SetThreadPriority(GetCurrentThread(), -1) };
    }
}

fn read(db: &Connection, id: &str) -> Result<Option<(Stamp, Arc<Analysis>)>> {
    let row = db
        .prepare_cached("SELECT size, changed, data, beats, energy, outline FROM mix_songs WHERE id = ?1 AND version = ?2")?
        .query_row(params![id, VERSION], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Vec<u8>>(3)?, r.get::<_, Vec<u8>>(4)?, r.get::<_, Vec<u8>>(5)?)))
        .optional()?;
    let Some((size, changed, data, beats, energy, outline)) = row else { return Ok(None) };
    let mut a: Analysis = serde_json::from_str(&data)?;
    a.beats = beats.chunks_exact(5).map(|b| Beat { at: f32::from_le_bytes([b[0], b[1], b[2], b[3]]), clear: f32::from(b[4]) / 255. }).collect();
    (a.energy, a.outline) = (energy, outline);
    Ok(Some(((size as u64, changed as u64), Arc::new(a))))
}
fn write(db: &Connection, id: &str, stamp: Stamp, a: &Analysis) -> Result<()> {
    let beats: Vec<u8> = a.beats.iter().flat_map(|b| b.at.to_le_bytes().into_iter().chain([(b.clear * 255.).round() as u8])).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    db.execute(
        "INSERT OR REPLACE INTO mix_songs(id, size, changed, version, seen, data, beats, energy, outline) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![id, stamp.0 as i64, stamp.1 as i64, VERSION, now as i64, serde_json::to_string(a)?, beats, a.energy, a.outline],
    )?;
    if now.is_multiple_of(50) {
        db.execute("DELETE FROM mix_songs WHERE id IN (SELECT id FROM mix_songs ORDER BY seen DESC LIMIT -1 OFFSET ?1)", [MOST])?;
    }
    Ok(())
}

/// Listen to a whole file, decoded as the player decodes it.
pub fn analyse_file(path: &Path, ffmpeg: &Path, over: &dyn Fn() -> bool) -> Result<Analysis> {
    let mut found = None;
    each_part(path, ffmpeg, 0., LONGEST, over, &mut |part, rate, channels| {
        found.get_or_insert_with(|| Analyser::new(rate, channels)).push(part);
    })?;
    let a = found.context("nothing could be read")?;
    Ok(a.finish())
}
/// A stretch of a file as stereo at a rate, for hearing a transition beforehand.
pub(super) fn stretch_of(path: &Path, ffmpeg: &Path, from: f64, seconds: f64) -> Result<(Vec<f32>, u32)> {
    let (mut out, mut hz) = (Vec::new(), 0);
    each_part(path, ffmpeg, from, seconds, &|| false, &mut |part, rate, channels| {
        hz = rate;
        let c = channels as usize;
        out.extend(part.chunks_exact(c).flat_map(|f| [f[0], f[1.min(c - 1)]]));
    })?;
    Ok((out, hz))
}
/// The samples of a file from a place on, in parts, with their rate and channels.
pub(super) fn each_part(path: &Path, ffmpeg: &Path, from: f64, seconds: f64, over: &dyn Fn() -> bool, take: &mut dyn FnMut(&[f32], u32, u16)) -> Result<()> {
    let file = std::fs::File::open(path)?;
    // A decoder that gives up in a panic must not take this thread with it.
    let ours = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<bool> {
        let Ok(mut d) = Decoder::try_from(file) else { return Ok(false) };
        if from > 0. {
            d.try_seek(Duration::try_from_secs_f64(from)?).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        let (rate, channels) = (d.sample_rate().get(), d.channels().get());
        let mut left = (seconds * f64::from(rate)) as usize * channels as usize;
        let mut part = Vec::with_capacity(8192 * channels as usize);
        while left > 0 {
            anyhow::ensure!(!over(), "canceled");
            part.clear();
            part.extend(d.by_ref().take(left.min(8192 * channels as usize)));
            if part.is_empty() {
                break;
            }
            left -= part.len();
            take(&part, rate, channels);
        }
        Ok(true)
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("the recording could not be read")))?;
    if ours {
        return Ok(());
    }
    // What the player gives to FFmpeg goes there from here as well.
    anyhow::ensure!(ffmpeg.is_file(), "FFmpeg is not there");
    let mut child = std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-ss", &format!("{from:.4}"), "-i"])
        .arg(path)
        .args(["-t", &format!("{seconds:.3}"), "-vn", "-f", "f32le", "-ar", "44100", "-ac", "2", "pipe:1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .without_console()
        .spawn()?;
    let mut out = child.stdout.take().context("no output")?;
    let mut bytes = vec![0u8; 1 << 16];
    let done = (|| -> Result<()> {
        loop {
            anyhow::ensure!(!over(), "canceled");
            let mut full = 0;
            while full < bytes.len() {
                let n = out.read(&mut bytes[full..])?;
                if n == 0 {
                    break;
                }
                full += n;
            }
            if full == 0 {
                return Ok(());
            }
            let part: Vec<f32> = bytes[..full / 8 * 8].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            take(&part, 44_100, 2);
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    done
}
