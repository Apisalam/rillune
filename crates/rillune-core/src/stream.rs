//! Playing a song while it downloads.
//!
//! A song from a service is fetched in byte ranges into the audio cache, and
//! playback starts as soon as the first few hundred kilobytes are on disk instead of
//! after the whole file. The file a download writes is the same file the cache
//! keeps afterwards, so a song heard once plays offline from then on.
//!
//! Two rules keep the sound smooth:
//! - The audio device never waits for the network. Decoding runs on its own thread
//!   and hands finished samples over through a short queue; if the network falls
//!   behind, the device gets a moment of silence instead of a stall.
//! - Every download is shared. A preload and a play request for the same song read
//!   one download, and a download nobody is listening to any more stops.

use crate::{
    patience::{self, Fault, Patience},
    source::{Stream, http},
};
use anyhow::Result;
use rodio::Source;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Said when a service refuses the address it gave for a song.
pub const EXPIRED: &str = "The address of this recording expired. Play it again.";
/// How much has to be on disk before playback may start.
pub const START_BYTES: u64 = 256 * 1024;
/// The first range is small so the first sound comes quickly; later ranges are
/// larger so a long song does not cost hundreds of requests. Google throttles
/// unranged reads of its media, which is why the file is never asked for whole.
const FIRST_RANGE: u64 = 512 * 1024;
const RANGE: u64 = 2 * 1024 * 1024;
/// The largest file a song may be. Riff's own ceiling for a recording.
const MAX_BYTES: u64 = 192 * 1024 * 1024;
/// What is written to the disk may be larger: a long song in HiRes is.
const MAX_ON_DISK: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Default)]
struct Inner {
    written: u64,
    total: Option<u64>,
    done: bool,
    error: Option<String>,
    /// The download has seen that nobody needs it, and is on its way out.
    stopping: bool,
    /// Nothing is asked of the service before this moment, by any part of the download.
    resting: Option<Instant>,
}

/// How far a download has got. Readers wait on it; the download thread moves it.
pub struct Progress {
    inner: Mutex<Inner>,
    moved: Condvar,
    /// Where the bytes are written while they arrive.
    pub part: PathBuf,
    /// Where the finished file ends up.
    pub done_path: PathBuf,
    abandoned: AtomicBool,
    /// Held only in memory, never on the disk (TIDAL's songs), and let go with the song.
    memory: Option<Mutex<Vec<u8>>>,
}
impl Progress {
    pub fn in_memory(&self) -> bool {
        self.memory.is_some()
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn update(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.lock());
        self.moved.notify_all();
    }
    pub fn written(&self) -> u64 {
        self.lock().written
    }
    pub fn total(&self) -> Option<u64> {
        self.lock().total
    }
    pub fn done(&self) -> bool {
        self.lock().done
    }
    pub fn error(&self) -> Option<String> {
        self.lock().error.clone()
    }
    /// Waits until `bytes` are on disk, the download finished or failed, the
    /// deadline passed, or `canceled` says to stop. Returns what is on disk.
    pub fn wait_for(
        &self,
        bytes: u64,
        deadline: Duration,
        canceled: impl Fn() -> bool,
    ) -> Result<u64> {
        let start = Instant::now();
        let mut inner = self.lock();
        loop {
            if let Some(e) = &inner.error {
                anyhow::bail!(e.clone());
            }
            // The whole song means the finished file: the last byte is written a moment
            // before the file has its name, and opening it then finds nothing.
            let whole = inner.total.is_some_and(|t| bytes >= t);
            if inner.done || (!whole && inner.written >= bytes) {
                return Ok(inner.written);
            }
            anyhow::ensure!(!canceled(), "Canceled");
            anyhow::ensure!(
                start.elapsed() < deadline,
                "The music service is answering too slowly. Try again."
            );
            inner = self
                .moved
                .wait_timeout(inner, Duration::from_millis(50))
                .map(|(g, _)| g)
                .unwrap_or_else(|p| p.into_inner().0);
        }
    }
    /// Tells the download nobody needs it any more.
    pub fn abandon(&self) {
        self.abandoned.store(true, Ordering::Release);
        self.wake();
    }
    /// Has everybody who waits look again. Holding the lock for a moment means nobody is
    /// between looking and waiting, and misses it.
    fn wake(&self) {
        drop(self.lock());
        self.moved.notify_all();
    }
    /// The whole download leaves the service alone for this long.
    fn rest(&self, wait: Duration) {
        let until = Instant::now() + wait;
        self.update(|i| i.resting = Some(i.resting.map_or(until, |r| r.max(until))));
    }
    /// Asked by the download itself: whether to stop. Once it is told so there is no way back.
    fn given_up(&self) -> bool {
        let mut inner = self.lock();
        inner.stopping |= self.abandoned.load(Ordering::Acquire);
        inner.stopping
    }
    /// Whether somebody who wants the song again can have this download. One that is stopping
    /// is waited for, a moment, until it has let go of its file: the next one writes the same.
    fn taken_up(&self) -> bool {
        let mut inner = self.lock();
        while inner.stopping && !inner.done && inner.error.is_none() {
            inner = self.moved.wait(inner).unwrap_or_else(|p| p.into_inner());
        }
        if inner.error.is_some() {
            return false;
        }
        self.abandoned.store(false, Ordering::Release);
        true
    }
}

fn active() -> &'static Mutex<HashMap<PathBuf, Arc<Progress>>> {
    static ACTIVE: OnceLock<Mutex<HashMap<PathBuf, Arc<Progress>>>> = OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

pub(crate) fn kept() -> usize {
    active().lock().unwrap_or_else(|p| p.into_inner()).len()
}

/// How to ask, once, for a new address when the one in use is refused partway: the same way
/// the first one was asked for. It is told how to see that nobody waits for it any more.
pub type Renew<T> = Box<dyn FnOnce(&dyn Fn() -> bool) -> Result<T> + Send>;

/// The download of `stream` into `path`, started if it is not already running.
pub fn fetch(stream: &Stream, path: &Path, renew: Option<Renew<Stream>>) -> Arc<Progress> {
    let stream = stream.clone();
    shared(path, (stream.length > 0).then_some(stream.length), "rillune-stream", move |job| download(stream, renew, job))
}

/// The download of a segmented stream into `path`: the initialisation segment and
/// then each media segment, joined in order into one file.
pub fn fetch_segments(urls: &[String], path: &Path, renew: Option<Renew<Vec<String>>>) -> Arc<Progress> {
    let urls = urls.to_vec();
    shared(path, None, "rillune-segments", move |job| download_segments(urls, renew, job))
}

const BROKE: &str = "The download broke off. Try again.";

/// The one download into `path`: the one that runs already, or this one on a thread of its own.
fn shared(path: &Path, total: Option<u64>, name: &str, work: impl FnOnce(&Arc<Progress>) -> Result<()> + Send + 'static) -> Arc<Progress> {
    let running = || active().lock().unwrap_or_else(|p| p.into_inner());
    let mut map = running();
    while let Some(p) = map.get(path).cloned() {
        // One that is stopping is waited for, and meanwhile every other song goes its way.
        drop(map);
        if p.taken_up() {
            return p;
        }
        map = running();
        // Unless somebody else began it anew in between, this one's place is free.
        if map.get(path).is_none_or(|now| Arc::ptr_eq(now, &p)) {
            break;
        }
    }
    let progress = Arc::new(Progress {
        inner: Mutex::new(Inner { total, ..Inner::default() }),
        moved: Condvar::new(),
        part: path.with_extension("part"),
        done_path: path.to_owned(),
        abandoned: AtomicBool::new(false),
        memory: None,
    });
    map.insert(path.to_owned(), progress.clone());
    drop(map);
    let job = progress.clone();
    let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
        // Whatever happens in there, those who wait are told, and the song can be asked for again.
        if let Err(e) = crate::outside::guarded(BROKE, || work(&job)) {
            let _ = std::fs::remove_file(&job.part);
            job.update(|i| i.error = Some(crate::outside::said(&e)));
        }
        let mut map = active().lock().unwrap_or_else(|p| p.into_inner());
        // Another download may have taken its place by now.
        if map.get(&job.done_path).is_some_and(|p| Arc::ptr_eq(p, &job)) {
            map.remove(&job.done_path);
        }
    });
    if let Err(e) = spawned {
        progress.update(|i| i.error = Some(format!("Could not start the download: {e}")));
    }
    progress
}

/// The pieces of a song held in memory only: nothing of it touches the disk, and it is
/// gone when the last reader lets go of it. For songs that may not be kept (TIDAL).
/// Each piece, as it arrives, may be turned into what is kept: its place in the order, and
/// its bytes.
pub type Unwrap = fn(usize, Vec<u8>) -> Result<Vec<u8>>;

pub fn fetch_segments_in_memory(urls: &[String], unwrap: Option<Unwrap>) -> Arc<Progress> {
    let progress = Arc::new(Progress {
        inner: Mutex::new(Inner::default()),
        moved: Condvar::new(),
        part: PathBuf::new(),
        done_path: PathBuf::new(),
        abandoned: AtomicBool::new(false),
        memory: Some(Mutex::new(Vec::new())),
    });
    let job = Arc::downgrade(&progress);
    let urls = urls.to_vec();
    let spawned = std::thread::Builder::new().name("rillune-memory".into()).spawn(move || {
        let mut offset = 0u64;
        let result = crate::outside::guarded(BROKE, || segments(urls, None, &|| job.upgrade(), &mut |progress, index, bytes| {
            let bytes = match unwrap {
                Some(unwrap) => unwrap(index, bytes)?,
                None => bytes,
            };
            offset += bytes.len() as u64;
            anyhow::ensure!(offset <= MAX_BYTES, "This recording is larger than Rillune will hold.");
            if let Some(m) = &progress.memory {
                m.lock().unwrap_or_else(|p| p.into_inner()).extend_from_slice(&bytes);
            }
            progress.update(|i| i.written = offset);
            Ok(())
        }))
        .and_then(|()| {
            anyhow::ensure!(offset > 0, "No audio was returned");
            Ok(offset)
        });
        if let Some(progress) = job.upgrade() {
            match result {
                Ok(total) => progress.update(|i| {
                    i.done = true;
                    i.total = Some(total);
                }),
                Err(e) => progress.update(|i| i.error = Some(crate::outside::said(&e))),
            }
        }
    });
    if let Err(e) = spawned {
        progress.update(|i| i.error = Some(format!("Could not start the stream: {e}")));
    }
    progress
}

/// How many segments are asked for at a time.
const AT_ONCE: usize = 4;

/// Waits until the service may be asked again. No, if nobody wants the song any more or the
/// part of the download this is for has `failed`.
fn ready(progress: &Arc<Progress>, failed: &AtomicBool) -> bool {
    loop {
        // Held in memory, it is nobody's once only the download itself holds it.
        if progress.given_up() || failed.load(Ordering::Acquire) || progress.in_memory() && Arc::strong_count(progress) == 1 {
            return false;
        }
        let inner = progress.lock();
        let left = inner.resting.map_or(Duration::ZERO, |r| r.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return true;
        }
        // Looked at again now and then: a song in memory is let go of without a word.
        if !progress.abandoned.load(Ordering::Acquire) && !failed.load(Ordering::Acquire) {
            drop(progress.moved.wait_timeout(inner, left.min(Duration::from_secs(1))));
        }
    }
}

/// One segment, or nothing if it may be missing and is.
fn piece(url: &str, may_miss: bool, progress: &Arc<Progress>, failed: &AtomicBool) -> Result<Option<Vec<u8>>, Fault> {
    let mut patience = Patience::default();
    while ready(progress, failed) {
        let sent = http::media().get(url).send();
        if may_miss && sent.as_ref().is_ok_and(|r| r.status().as_u16() == 404) {
            return Ok(None);
        }
        let got = patience::answered(sent).and_then(|r| {
            if r.content_length().is_some_and(|l| l > MAX_BYTES) {
                return Err(Fault::Refused("This recording is larger than Rillune will keep.".into()));
            }
            http::body(r, MAX_BYTES as usize).map_err(|e| Fault::Passing(e.to_string(), None))
        });
        match got {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(Fault::Passing(said, asked)) => match patience.again(asked) {
                // The others wait as well: they would hear the same.
                Some(wait) => progress.rest(wait),
                None => return Err(Fault::Refused(said)),
            },
            Err(fault) => return Err(fault),
        }
    }
    Err(Fault::Refused("Canceled".into()))
}

/// Up to `AT_ONCE` segments from `at` on, those that came before the first that did not, and
/// what was the matter with that one.
fn some_pieces(urls: &[String], at: usize, progress: &Arc<Progress>) -> (Vec<Option<Vec<u8>>>, Option<Fault>) {
    let failed = AtomicBool::new(false);
    let why = Mutex::new(None);
    let mut came = Vec::new();
    std::thread::scope(|scope| {
        let jobs: Vec<_> = urls[at..]
            .iter()
            .take(AT_ONCE)
            .enumerate()
            .map(|(i, url)| {
                let (failed, why) = (&failed, &why);
                // A timeline that counts one segment more than the server holds is
                // common; the last missing segment ends the song rather than failing it.
                let may_miss = at + i > 1 && at + i + 1 == urls.len();
                scope.spawn(move || {
                    piece(url, may_miss, progress, failed)
                        .map_err(|fault| {
                            // The first says what was the matter; the others stop asking.
                            why.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert(fault);
                            failed.store(true, Ordering::Release);
                            progress.wake();
                        })
                        .ok()
                })
            })
            .collect();
        let all: Vec<_> = jobs.into_iter().map(|j| j.join().ok().flatten()).collect();
        came.extend(all.into_iter().map_while(|p| p));
    });
    let short = came.len() < AT_ONCE.min(urls.len() - at);
    let why = why.into_inner().unwrap_or_else(|p| p.into_inner());
    (came, short.then(|| why.unwrap_or_else(|| Fault::Refused("The download broke off.".into()))))
}

/// Every segment in order, each given to `keep` with its place. `hold` has the download, for
/// as long as anybody wants it.
fn segments(
    mut urls: Vec<String>,
    mut renew: Option<Renew<Vec<String>>>,
    hold: &dyn Fn() -> Option<Arc<Progress>>,
    keep: &mut dyn FnMut(&Progress, usize, Vec<u8>) -> Result<()>,
) -> Result<()> {
    anyhow::ensure!(!urls.is_empty(), "No audio was offered");
    let mut at = 0;
    while at < urls.len() {
        // Nobody holds the song any more: stop fetching it.
        let Some(progress) = hold() else { anyhow::bail!("Canceled") };
        let (came, fault) = some_pieces(&urls, at, &progress);
        for bytes in came {
            let Some(bytes) = bytes else { return Ok(()) };
            keep(&progress, at, bytes)?;
            at += 1;
        }
        match fault {
            None => {}
            Some(Fault::Expired) => {
                let Some(renew) = renew.take() else { anyhow::bail!(EXPIRED) };
                let new = renew(&|| progress.given_up())?;
                // Another cut of the song does not go on where this one stopped.
                anyhow::ensure!(new.len() == urls.len() && new != urls, EXPIRED);
                urls = new;
            }
            Some(Fault::Refused(said) | Fault::Passing(said, _)) => anyhow::bail!(said),
        }
    }
    Ok(())
}

fn download_segments(urls: Vec<String>, renew: Option<Renew<Vec<String>>>, progress: &Arc<Progress>) -> Result<()> {
    if let Some(dir) = progress.part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = File::create(&progress.part)?;
    let mut offset = 0u64;
    segments(urls, renew, &|| Some(progress.clone()), &mut |progress, _, bytes| {
        file.write_all(&bytes)?;
        offset += bytes.len() as u64;
        anyhow::ensure!(offset <= MAX_ON_DISK, "This recording is larger than Rillune will keep.");
        progress.update(|i| i.written = offset);
        Ok(())
    })?;
    finish(file, offset, progress)
}

/// The whole song is here: it gets its name, and everybody who waits is told.
fn finish(mut file: File, offset: u64, progress: &Progress) -> Result<()> {
    file.flush()?;
    drop(file);
    anyhow::ensure!(offset > 0, "No audio was returned");
    // Rust opens files on Windows with delete sharing, so a reader that still holds
    // the partial file open does not stop it being renamed into the cache.
    if std::fs::rename(&progress.part, &progress.done_path).is_err() {
        std::fs::copy(&progress.part, &progress.done_path)?;
        let _ = std::fs::remove_file(&progress.part);
    }
    progress.update(|i| {
        i.done = true;
        i.total = Some(offset);
        i.written = offset;
    });
    Ok(())
}

/// What a range that was answered brought.
enum Came {
    /// All of it. There may be more after it.
    Range,
    /// The end of the song.
    End,
}

/// A song that arrives in ranges, and how far it is.
struct Ranges<'a> {
    file: File,
    offset: u64,
    total: Option<u64>,
    buffer: Vec<u8>,
    progress: &'a Arc<Progress>,
}
impl Ranges<'_> {
    /// Asks for the next range and writes what comes of it. What came stays written when it
    /// breaks off: the next one is asked for from there.
    fn next(&mut self, stream: &Stream) -> Result<Came, Fault> {
        let refused = |why: &str| Fault::Refused(why.into());
        let size = if self.offset == 0 { FIRST_RANGE } else { RANGE };
        let end = self.total.map_or(self.offset + size, |t| (self.offset + size).min(t)) - 1;
        let sent = http::media()
            .get(&stream.url)
            .header("User-Agent", &stream.agent)
            .header("Range", format!("bytes={}-{end}", self.offset))
            .send();
        // Asked for what is behind the end of a song that never said how long it is.
        if self.total.is_none() && self.offset > 0 && sent.as_ref().is_ok_and(|r| r.status().as_u16() == 416) {
            return Ok(Came::End);
        }
        let mut body = patience::answered(sent)?;
        let whole = body.status().as_u16() == 200;
        let range = body.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes ")).and_then(|v| v.split_once('/'));
        let total = range.and_then(|(_, t)| t.parse().ok()).or_else(|| whole.then(|| body.content_length()).flatten());
        let from = range.and_then(|(r, _)| r.split('-').next()?.parse::<u64>().ok());
        // Joined to what is here already, anything else would be noise.
        if !whole && from.is_some_and(|f| f != self.offset) || self.offset > 0 && self.total.zip(total).is_some_and(|(a, b)| a != b) {
            return Err(refused("The music service sent another part of the song than it was asked for."));
        }
        if self.total.is_none() || self.offset == 0 && total.is_some() {
            self.total = total;
            self.progress.update(|i| i.total = total);
        }
        if self.total.is_some_and(|t| t > MAX_BYTES) {
            return Err(refused("This recording is larger than Rillune will keep."));
        }
        // A server that ignores ranges begins at the beginning, which is here already.
        let mut skip = if whole { self.offset } else { 0 };
        let before = self.offset;
        loop {
            if self.progress.given_up() {
                return Err(refused("Canceled"));
            }
            let n = match body.read(&mut self.buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => return Err(Fault::Passing("The connection closed before the song had arrived.".into(), None)),
            };
            let old = skip.min(n as u64);
            skip -= old;
            let new = &self.buffer[old as usize..n];
            if new.is_empty() {
                continue;
            }
            self.file.write_all(new).map_err(|e| Fault::Refused(format!("The song could not be written: {e}")))?;
            self.offset += new.len() as u64;
            if self.offset > MAX_BYTES {
                return Err(refused("This recording is larger than Rillune will keep."));
            }
            let offset = self.offset;
            self.progress.update(|i| i.written = offset);
        }
        match self.total {
            Some(t) if self.offset >= t => Ok(Came::End),
            // Cut short, what came is not the song and must not be kept as one.
            Some(_) if whole || self.offset == before => Err(Fault::Passing("The connection closed before the song had arrived.".into(), None)),
            Some(_) => Ok(Came::Range),
            None if whole || self.offset - before < size => Ok(Came::End),
            None => Ok(Came::Range),
        }
    }
}

fn download(mut stream: Stream, mut renew: Option<Renew<Stream>>, progress: &Arc<Progress>) -> Result<()> {
    if let Some(dir) = progress.part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut song = Ranges { file: File::create(&progress.part)?, offset: 0, total: progress.total(), buffer: vec![0u8; 64 * 1024], progress };
    let mut patience = Patience::default();
    let never = AtomicBool::new(false);
    loop {
        anyhow::ensure!(ready(progress, &never), "Canceled");
        let before = song.offset;
        let came = song.next(&stream);
        // A little further is a new place, which has all the patience again. A line that
        // brings next to nothing each time runs out of it.
        if song.offset - before >= 64 * 1024 {
            patience = Patience::default();
        }
        match came {
            Ok(Came::End) => break,
            Ok(Came::Range) => {}
            Err(Fault::Passing(said, asked)) => match patience.again(asked) {
                Some(wait) => progress.rest(wait),
                None => anyhow::bail!(said),
            },
            // What is here goes on playing while a new address is asked for.
            Err(Fault::Expired) => {
                let Some(renew) = renew.take() else { anyhow::bail!(EXPIRED) };
                let new = renew(&|| progress.given_up())?;
                anyhow::ensure!(new.url != stream.url && goes_on(&stream, &new, &song), EXPIRED);
                stream = new;
                patience = Patience::default();
            }
            Err(Fault::Refused(said)) => anyhow::bail!(said),
        }
    }
    let Ranges { file, offset, .. } = song;
    finish(file, offset, progress)
}

/// Whether a new address has the very same file behind it, so that the song can go on from
/// where it is: the same kind of sound, and as long to the byte.
fn goes_on(old: &Stream, new: &Stream, song: &Ranges) -> bool {
    new.mime == old.mime && (new.length == 0 || song.total.is_none_or(|t| t == new.length)) && (song.offset == 0 || song.total.is_some() && new.bitrate == old.bitrate)
}

/// A file that is still being written, read as if it were whole: a read past what
/// has arrived waits for it.
pub struct Growing {
    /// No file when the song is held in memory.
    file: Option<File>,
    pos: u64,
    /// Where the file itself stands, which is only moved when that is another place.
    stands: u64,
    progress: Arc<Progress>,
}
impl Growing {
    pub fn open(progress: Arc<Progress>) -> io::Result<Self> {
        let file = if progress.in_memory() { None } else { Some(File::open(&progress.part).or_else(|_| File::open(&progress.done_path))?) };
        Ok(Self {
            file,
            pos: 0,
            stands: 0,
            progress,
        })
    }
}
impl Read for Growing {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let start = Instant::now();
        let mut inner = self.progress.lock();
        loop {
            if self.pos < inner.written {
                let n = ((inner.written - self.pos) as usize).min(buf.len());
                drop(inner);
                let got = match (&mut self.file, &self.progress.memory) {
                    (Some(file), _) => {
                        if self.stands != self.pos {
                            self.stands = file.seek(SeekFrom::Start(self.pos))?;
                        }
                        let got = file.read(&mut buf[..n])?;
                        self.stands += got as u64;
                        got
                    }
                    (None, Some(memory)) => {
                        let held = memory.lock().unwrap_or_else(|p| p.into_inner());
                        let from = self.pos as usize;
                        let n = n.min(held.len().saturating_sub(from));
                        buf[..n].copy_from_slice(&held[from..from + n]);
                        n
                    }
                    (None, None) => 0,
                };
                self.pos += got as u64;
                return Ok(got);
            }
            if inner.done || inner.total.is_some_and(|t| self.pos >= t) {
                return Ok(0);
            }
            if let Some(e) = &inner.error {
                return Err(io::Error::other(e.clone()));
            }
            // A wait the service asked for is not a download that stalled.
            if inner.resting.map_or(start, |r| r.max(start)).elapsed() > Duration::from_secs(30) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "The download stalled"));
            }
            inner = self
                .progress
                .moved
                .wait_timeout(inner, Duration::from_millis(100))
                .map(|(g, _)| g)
                .unwrap_or_else(|p| p.into_inner().0);
        }
    }
}
impl Seek for Growing {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => {
                let total = match self.progress.total() {
                    Some(t) => t,
                    None => self
                        .progress
                        .wait_for(u64::MAX, Duration::from_secs(60), || false)
                        .map_err(io::Error::other)?,
                };
                total as i128 + d as i128
            }
        };
        if target < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

struct Control {
    generation: AtomicU64,
    seek: Mutex<Option<Duration>>,
    /// Told of a jump and of the end, for a decoder that has nothing left to do.
    moved: Condvar,
    canceled: AtomicBool,
    error: Arc<Mutex<String>>,
}

/// How many batches are decoded ahead of what is heard.
const AHEAD: usize = 16;

/// A decoder run on its own thread, so the device thread that pulls samples never
/// waits for a disk or a network. An empty batch marks the end of the song.
pub struct Buffered {
    control: Arc<Control>,
    receiver: mpsc::Receiver<(u64, Vec<f32>)>,
    /// Batches that were heard go back to be filled again, so that the thread of the device
    /// neither asks for memory nor lets go of any.
    heard: mpsc::SyncSender<Vec<f32>>,
    buffer: Vec<f32>,
    offset: usize,
    channels: rodio::ChannelCount,
    rate: rodio::SampleRate,
    duration: Option<Duration>,
    silence: usize,
    ended: bool,
    clock: crate::dsp::Clock,
}
impl Buffered {
    /// The clock that is told about silence which is not part of the song.
    pub fn with_clock(mut self, clock: crate::dsp::Clock) -> Self {
        self.clock = clock;
        self
    }
    pub fn new<S>(mut decoder: S, fallback_duration: f64) -> Result<Self>
    where
        S: Source<Item = f32> + Send + 'static,
    {
        let channels = decoder.channels();
        let rate = decoder.sample_rate();
        let duration = decoder.total_duration().or_else(|| {
            (fallback_duration > 0. && fallback_duration.is_finite())
                .then(|| crate::outside::duration(fallback_duration))
                .filter(|d| !d.is_zero())
        });
        let control = Arc::new(Control {
            generation: AtomicU64::new(0),
            seek: Mutex::new(None),
            moved: Condvar::new(),
            canceled: AtomicBool::new(false),
            error: Arc::new(Mutex::new(String::new())),
        });
        // About three quarters of a second ahead at 48 kHz stereo: enough to ride out
        // a hiccup, little enough that a seek is heard at once.
        let (sender, receiver) = mpsc::sync_channel(AHEAD);
        // Room for every batch there is: those in the queue, the one that is heard, and the one
        // that waits to get in.
        let (heard, empty) = mpsc::sync_channel::<Vec<f32>>(AHEAD + 2);
        let shared = control.clone();
        let frame = channels.get() as usize;
        std::thread::Builder::new()
            .name("rillune-decode".into())
            .spawn(move || {
                let batch = frame * 1024;
                let failed = shared.error.clone();
                // Held until what went wrong is written down: whoever hears the song end asks why.
                let open = sender.clone();
                // A decoder that trips over a broken file ends the song, and says why.
                let done = crate::outside::guarded("This recording is damaged and cannot be played any further.", move || loop {
                    if shared.canceled.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    // Both at once: a jump that came in between would be taken for the one before,
                    // and what is decoded behind it thrown away.
                    let (generation, to) = {
                        let mut seek = shared.seek.lock().unwrap_or_else(|p| p.into_inner());
                        (shared.generation.load(Ordering::Acquire), seek.take())
                    };
                    if let Some(pos) = to
                        && let Err(e) = decoder.try_seek(pos)
                    {
                        *shared.error.lock().unwrap_or_else(|p| p.into_inner()) =
                            format!("This recording cannot jump there yet: {e}");
                    }
                    let mut samples = empty.try_recv().unwrap_or_else(|_| Vec::with_capacity(batch));
                    samples.clear();
                    samples.reserve(batch);
                    let mut end = false;
                    while samples.len() < batch {
                        match decoder.next() {
                            Some(s) => samples.push(s),
                            None => {
                                end = true;
                                break;
                            }
                        }
                    }
                    // Keep whole frames, so silence inserted later cannot swap channels.
                    samples.truncate(samples.len() - samples.len() % frame);
                    // Asleep while the queue is full, for as long as the song is paused. A jump
                    // empties the queue, and the end of the song closes it: both wake this up.
                    // (An empty batch would be the end of the song.)
                    if !samples.is_empty() && sender.send((generation, samples)).is_err() || end && sender.send((generation, Vec::new())).is_err() {
                        return Ok(());
                    }
                    if end {
                        // Wait for a seek back into the song, or for the end.
                        let mut seek = shared.seek.lock().unwrap_or_else(|p| p.into_inner());
                        while shared.generation.load(Ordering::Acquire) == generation {
                            if shared.canceled.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            seek = shared.moved.wait(seek).unwrap_or_else(|p| p.into_inner());
                        }
                    }
                });
                if let Err(e) = done {
                    *failed.lock().unwrap_or_else(|p| p.into_inner()) = e.to_string();
                }
                drop(open);
            })?;
        Ok(Self {
            control,
            receiver,
            heard,
            buffer: Vec::new(),
            offset: 0,
            channels,
            rate,
            duration,
            silence: 0,
            ended: false,
            clock: crate::dsp::Clock::default(),
        })
    }
    pub fn error(&self) -> Arc<Mutex<String>> {
        self.control.error.clone()
    }
}
impl Iterator for Buffered {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.offset < self.buffer.len() {
            let v = self.buffer[self.offset];
            self.offset += 1;
            return Some(v);
        }
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.);
        }
        if self.ended {
            return None;
        }
        loop {
            match self.receiver.try_recv() {
                Ok((g, batch)) if g == self.control.generation.load(Ordering::Acquire) => {
                    if batch.is_empty() {
                        self.ended = true;
                        return None;
                    }
                    let old = std::mem::replace(&mut self.buffer, batch);
                    if old.capacity() > 0 {
                        let _ = self.heard.try_send(old);
                    }
                    self.offset = 1;
                    return Some(self.buffer[0]);
                }
                Ok((_, old)) => {
                    let _ = self.heard.try_send(old);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    // The decoder fell behind: a frame of silence, not a stall.
                    self.clock.silent_frame();
                    self.silence = self.channels.get() as usize - 1;
                    return Some(0.);
                }
                Err(mpsc::TryRecvError::Disconnected) => return None,
            }
        }
    }
}
impl Source for Buffered {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        {
            let mut seek = self.control.seek.lock().unwrap_or_else(|p| p.into_inner());
            *seek = Some(pos);
            self.control.generation.fetch_add(1, Ordering::AcqRel);
        }
        self.control.moved.notify_all();
        self.buffer.clear();
        self.offset = 0;
        self.silence = 0;
        self.ended = false;
        let now = self.control.generation.load(Ordering::Acquire);
        while let Ok((g, batch)) = self.receiver.try_recv() {
            // The decoder can be there already.
            if g == now {
                self.ended = batch.is_empty();
                self.buffer = batch;
                break;
            }
            let _ = self.heard.try_send(batch);
        }
        Ok(())
    }
}
impl Drop for Buffered {
    fn drop(&mut self) {
        self.control.canceled.store(true, Ordering::Release);
        // Not between looking and waiting, where it would be missed.
        drop(self.control.seek.lock());
        self.control.moved.notify_all();
    }
}

#[cfg(test)]
mod trouble;
#[cfg(test)]
mod tests {
    use super::*;

    /// A song let go of and wanted again at once arrives: it does not get the end of the
    /// download that was just stopped.
    #[test]
    fn a_song_wanted_again_as_it_is_let_go_of_still_arrives() {
        use std::io::Write as _;
        const LENGTH: usize = 96 * 1024;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let here = server.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut c in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let _ = c.read(&mut [0u8; 4096]);
                    let _ = c.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{LENGTH}\r\nContent-Length: {LENGTH}\r\nConnection: close\r\n\r\n", LENGTH - 1).as_bytes());
                    for some in [7u8; LENGTH].chunks(4096) {
                        if c.write_all(some).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_micros(300));
                    }
                });
            }
        });
        let dir = std::env::temp_dir().join(format!("rillune-again-{}", std::process::id()));
        let stream = Stream { url: format!("http://{here}/"), mime: "audio/mp4".into(), length: LENGTH as u64, ..Stream::default() };
        for n in 0..150u64 {
            let file = dir.join(format!("{n}.audio"));
            let first = fetch(&stream, &file, None);
            std::thread::sleep(Duration::from_micros(n * 97 % 6000));
            first.abandon();
            std::thread::sleep(Duration::from_micros(n * 31 % 700));
            let again = fetch(&stream, &file, None);
            let came = again.wait_for(LENGTH as u64, Duration::from_secs(10), || false);
            assert!(came.is_ok(), "time {n}: {}", came.err().unwrap());
            assert_eq!(std::fs::read(&file).unwrap(), [7u8; LENGTH], "time {n}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_download_that_falls_over_is_said_and_can_be_had_again() {
        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let path = std::env::temp_dir().join(format!("rillune-fell-{}.audio", std::process::id()));
        let first = shared(&path, None, "t", |_| panic!("inside a library"));
        let said = first.wait_for(1, Duration::from_secs(5), || false).unwrap_err().to_string();
        std::panic::set_hook(quiet);
        assert_eq!(said, BROKE);
        let again = shared(&path, None, "t", |job| {
            job.update(|i| (i.done, i.written) = (true, 1));
            Ok(())
        });
        assert_eq!(again.wait_for(1, Duration::from_secs(5), || false).unwrap(), 1);
        let full = anyhow::Error::from(io::Error::from_raw_os_error(if cfg!(windows) { 112 } else { 28 }));
        assert_eq!(crate::outside::said(&full), "The disk is full.");
    }

    #[test]
    fn one_that_is_stopping_holds_up_no_other_song() {
        let at = |n: &str| std::env::temp_dir().join(format!("rillune-stopping-{}-{n}.audio", std::process::id()));
        let (go, wait) = mpsc::channel::<()>();
        let first = shared(&at("a"), None, "t", move |job| {
            while !job.given_up() {
                std::thread::sleep(Duration::from_millis(2));
            }
            // A server that takes its time to let go.
            let _ = wait.recv_timeout(Duration::from_secs(10));
            anyhow::bail!("Canceled")
        });
        first.abandon();
        while !first.lock().stopping {
            std::thread::sleep(Duration::from_millis(2));
        }
        let path = at("a");
        let same = std::thread::spawn(move || shared(&path, None, "t", |job| Ok(job.update(|i| i.done = true))));
        std::thread::sleep(Duration::from_millis(50));
        let start = Instant::now();
        let other = shared(&at("b"), None, "t", |job| Ok(job.update(|i| i.done = true)));
        other.wait_for(1, Duration::from_secs(5), || false).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        go.send(()).unwrap();
        same.join().unwrap().wait_for(1, Duration::from_secs(5), || false).unwrap();
    }

    #[test]
    fn a_decoder_that_trips_ends_the_song_and_says_so() {
        struct Trips(u32);
        impl Iterator for Trips {
            type Item = f32;
            fn next(&mut self) -> Option<f32> {
                self.0 += 1;
                assert!(self.0 < 5000, "broken frame");
                Some(0.1)
            }
        }
        impl Source for Trips {
            fn current_span_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> rodio::ChannelCount {
                rodio::ChannelCount::new(2).unwrap()
            }
            fn sample_rate(&self) -> rodio::SampleRate {
                rodio::SampleRate::new(48_000).unwrap()
            }
            fn total_duration(&self) -> Option<Duration> {
                None
            }
        }
        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let song = Buffered::new(Trips(0), 1e300).unwrap();
        assert_eq!(song.total_duration(), None, "a length nobody can mean");
        let error = song.error();
        let start = Instant::now();
        let heard = song.take_while(|_| start.elapsed() < Duration::from_secs(5)).filter(|x| *x > 0.).count();
        std::panic::set_hook(quiet);
        assert_eq!(heard, 4096, "what came before it is heard");
        assert!(error.lock().unwrap().contains("damaged"));
    }

    #[test]
    fn a_growing_file_reads_what_has_arrived_and_waits_for_the_rest() {
        let dir = std::env::temp_dir().join(format!("rillune-grow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let done = dir.join("song.audio");
        let progress = Arc::new(Progress {
            inner: Mutex::new(Inner {
                total: Some(8),
                ..Inner::default()
            }),
            moved: Condvar::new(),
            part: done.with_extension("part"),
            done_path: done.clone(),
            abandoned: AtomicBool::new(false),
            memory: None,
        });
        std::fs::write(&progress.part, b"abcd").unwrap();
        progress.update(|i| i.written = 4);
        let mut reader = Growing::open(progress.clone()).unwrap();
        let writer = {
            let p = progress.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                let mut f = std::fs::OpenOptions::new().append(true).open(&p.part).unwrap();
                f.write_all(b"efgh").unwrap();
                f.flush().unwrap();
                drop(f);
                std::fs::rename(&p.part, &p.done_path).unwrap();
                p.update(|i| {
                    i.written = 8;
                    i.done = true;
                });
            })
        };
        let mut all = Vec::new();
        reader.read_to_end(&mut all).unwrap();
        writer.join().unwrap();
        assert_eq!(all, b"abcdefgh", "the reader waited for the second half");
        assert_eq!(reader.seek(SeekFrom::End(-2)).unwrap(), 6);
        let mut tail = [0u8; 2];
        reader.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, b"gh", "a renamed file is still readable through the open handle");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_song_in_memory_is_read_and_sought_without_a_file() {
        let progress = Arc::new(Progress {
            inner: Mutex::new(Inner::default()),
            moved: Condvar::new(),
            part: PathBuf::new(),
            done_path: PathBuf::new(),
            abandoned: AtomicBool::new(false),
            memory: Some(Mutex::new(Vec::new())),
        });
        let writer = progress.clone();
        let t = std::thread::spawn(move || {
            for chunk in [b"abcd".as_slice(), b"efgh"] {
                std::thread::sleep(Duration::from_millis(30));
                writer.memory.as_ref().unwrap().lock().unwrap().extend_from_slice(chunk);
                let len = writer.memory.as_ref().unwrap().lock().unwrap().len() as u64;
                writer.update(|i| i.written = len);
            }
            writer.update(|i| {
                i.done = true;
                i.total = Some(8);
            });
        });
        let mut r = Growing::open(progress.clone()).unwrap();
        let mut all = Vec::new();
        r.read_to_end(&mut all).unwrap();
        assert_eq!(all, b"abcdefgh");
        r.seek(SeekFrom::Start(5)).unwrap();
        let mut two = [0u8; 2];
        r.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"fg");
        t.join().unwrap();
        assert!(progress.in_memory() && progress.part.as_os_str().is_empty());
    }

    #[test]
    fn a_failed_download_is_reported_to_the_reader() {
        let progress = Arc::new(Progress {
            inner: Mutex::new(Inner::default()),
            moved: Condvar::new(),
            part: PathBuf::from("unused.part"),
            done_path: PathBuf::from("unused.audio"),
            abandoned: AtomicBool::new(false),
            memory: None,
        });
        progress.update(|i| i.error = Some("refused".into()));
        let waited = progress.wait_for(10, Duration::from_secs(1), || false);
        assert!(waited.unwrap_err().to_string().contains("refused"));
    }

    /// A source that yields a fixed number of stereo samples.
    struct Tone(usize);
    impl Iterator for Tone {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            (self.0 > 0).then(|| {
                self.0 -= 1;
                0.5
            })
        }
    }
    impl Source for Tone {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> rodio::ChannelCount {
            rodio::ChannelCount::new(2).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            rodio::SampleRate::new(48000).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
        fn try_seek(&mut self, _: Duration) -> Result<(), rodio::source::SeekError> {
            Ok(())
        }
    }

    /// Two minutes of sound that knows where it is: each frame is its own number, from 1 on.
    struct Counted(u32, Arc<AtomicBool>);
    impl Iterator for Counted {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            self.0 += 1;
            (self.0 <= 2 * 48_000 * 120).then(|| (self.0.div_ceil(2)) as f32)
        }
    }
    impl Source for Counted {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> rodio::ChannelCount {
            rodio::ChannelCount::new(2).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            rodio::SampleRate::new(48000).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
        fn try_seek(&mut self, to: Duration) -> Result<(), rodio::source::SeekError> {
            self.0 = (to.as_secs_f64() * 48_000.).round() as u32 * 2;
            Ok(())
        }
    }
    impl Drop for Counted {
        fn drop(&mut self) {
            self.1.store(true, Ordering::SeqCst);
        }
    }

    /// Paused for as long as one likes, jumped about in, and heard to its end and back again:
    /// the decoder sleeps in between, and every frame that is heard is the one that is due.
    #[test]
    fn a_decoder_that_sleeps_wakes_for_every_jump() {
        let gone = Arc::new(AtomicBool::new(false));
        let mut song = Buffered::new(Counted(0, gone.clone()), 120.).unwrap();
        // The first sound after a jump, past the silence until it is there.
        fn heard(song: &mut Buffered) -> Option<f32> {
            let start = Instant::now();
            loop {
                match song.next() {
                    Some(0.) => {}
                    v => return v,
                }
                assert!(start.elapsed() < Duration::from_secs(5), "it never woke");
                std::thread::yield_now();
            }
        }
        let mut rng = fastrand::Rng::with_seed(2);
        for n in 0..300 {
            if n % 60 == 0 {
                // Long enough for the queue to be full and the decoder asleep.
                std::thread::sleep(Duration::from_millis(60));
            }
            let to = rng.u32(1..119);
            song.try_seek(Duration::from_secs(u64::from(to))).unwrap();
            let first = (to * 48_000 + 1) as f32;
            assert_eq!(heard(&mut song), Some(first), "jump {n} to {to} s");
            assert_eq!([song.next(), heard(&mut song)], [Some(first), Some(first + 1.)]);
        }
        // To its end, and back from there.
        song.try_seek(Duration::from_millis(119_990)).unwrap();
        while heard(&mut song).is_some() {}
        std::thread::sleep(Duration::from_millis(60));
        song.try_seek(Duration::from_secs(7)).unwrap();
        assert_eq!(heard(&mut song), Some(7. * 48_000. + 1.));
        // Let go of while its decoder sleeps: the decoder goes too.
        std::thread::sleep(Duration::from_millis(60));
        drop(song);
        let start = Instant::now();
        while !gone.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(3), "the decoder is still there");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_buffered_decoder_never_blocks_and_ends_when_the_song_does() {
        let mut source = Buffered::new(Tone(5000), 1.).unwrap();
        let start = Instant::now();
        let mut real = 0;
        let mut silent = 0;
        while start.elapsed() < Duration::from_secs(5) {
            match source.next() {
                Some(v) if v == 0.5 => real += 1,
                Some(_) => silent += 1,
                None => break,
            }
        }
        assert_eq!(real, 5000, "every sample arrives");
        assert_eq!(silent % 2, 0, "silence comes in whole frames");
        assert!(source.next().is_none(), "the end stays the end");
    }
}
