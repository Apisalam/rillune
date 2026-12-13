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

use crate::source::{Stream, http};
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
    },
    time::{Duration, Instant},
};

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
        self.moved.notify_all();
    }
}

fn active() -> &'static Mutex<HashMap<PathBuf, Arc<Progress>>> {
    static ACTIVE: OnceLock<Mutex<HashMap<PathBuf, Arc<Progress>>>> = OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

pub(crate) fn kept() -> usize {
    active().lock().unwrap_or_else(|p| p.into_inner()).len()
}

/// The download of `stream` into `path`, started if it is not already running.
pub fn fetch(stream: &Stream, path: &Path) -> Arc<Progress> {
    let mut map = active().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(p) = map.get(path)
        && p.error().is_none()
    {
        p.abandoned.store(false, Ordering::Release);
        return p.clone();
    }
    let progress = Arc::new(Progress {
        inner: Mutex::new(Inner {
            total: (stream.length > 0).then_some(stream.length),
            ..Inner::default()
        }),
        moved: Condvar::new(),
        part: path.with_extension("part"),
        done_path: path.to_owned(),
        abandoned: AtomicBool::new(false),
        memory: None,
    });
    map.insert(path.to_owned(), progress.clone());
    drop(map);
    let job = progress.clone();
    let stream = stream.clone();
    let spawned = std::thread::Builder::new()
        .name("rillune-stream".into())
        .spawn(move || {
            let result = download(&stream, &job);
            if let Err(e) = result {
                let _ = std::fs::remove_file(&job.part);
                job.update(|i| i.error = Some(e.to_string()));
            }
            active()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&job.done_path);
        });
    if let Err(e) = spawned {
        progress.update(|i| i.error = Some(format!("Could not start the download: {e}")));
    }
    progress
}

/// The download of a segmented stream into `path`: the initialisation segment and
/// then each media segment, joined in order into one file.
pub fn fetch_segments(urls: &[String], path: &Path) -> Arc<Progress> {
    fetch_segments_with(urls, path, None, None)
}

/// The same, with each piece turned into what is kept as it arrives (`unwrap`), and TIDAL's
/// playback session sent with every piece (`session`), as for a TIDAL song that is kept.
pub fn fetch_segments_with(urls: &[String], path: &Path, unwrap: Option<Unwrap>, session: Option<String>) -> Arc<Progress> {
    let mut map = active().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(p) = map.get(path)
        && p.error().is_none()
    {
        p.abandoned.store(false, Ordering::Release);
        return p.clone();
    }
    let progress = Arc::new(Progress {
        inner: Mutex::new(Inner::default()),
        moved: Condvar::new(),
        part: path.with_extension("part"),
        done_path: path.to_owned(),
        abandoned: AtomicBool::new(false),
        memory: None,
    });
    map.insert(path.to_owned(), progress.clone());
    drop(map);
    let job = progress.clone();
    let urls = urls.to_vec();
    let spawned = std::thread::Builder::new()
        .name("rillune-segments".into())
        .spawn(move || {
            if let Err(e) = download_segments(&urls, &job, unwrap, session.as_deref()) {
                let _ = std::fs::remove_file(&job.part);
                job.update(|i| i.error = Some(e.to_string()));
            }
            active()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&job.done_path);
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

/// `session`: TIDAL's playback session, sent with every piece as its own Player does.
pub fn fetch_segments_in_memory(urls: &[String], unwrap: Option<Unwrap>, session: Option<String>) -> Arc<Progress> {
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
        let result = (|| -> Result<u64> {
            let mut offset = 0u64;
            let count = urls.len();
            for (first, some) in urls.chunks(AT_ONCE).enumerate() {
                // Nobody holds the song any more: stop fetching it.
                let Some(progress) = job.upgrade() else { anyhow::bail!("Canceled") };
                let pieces: Vec<Result<Option<Vec<u8>>>> = std::thread::scope(|scope| {
                    let jobs: Vec<_> = some
                        .iter()
                        .enumerate()
                        .map(|(i, url)| {
                            let index = first * AT_ONCE + i;
                            let progress = &progress;
                            let session = session.as_deref();
                            scope.spawn(move || piece(url, index > 1 && index + 1 == count, progress, session))
                        })
                        .collect();
                    jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow::anyhow!("The stream broke off.")))).collect()
                });
                for (i, bytes) in pieces.into_iter().enumerate() {
                    let Some(bytes) = bytes? else { break };
                    let bytes = match unwrap {
                        Some(unwrap) => unwrap(first * AT_ONCE + i, bytes)?,
                        None => bytes,
                    };
                    offset += bytes.len() as u64;
                    anyhow::ensure!(offset <= MAX_BYTES, "This recording is larger than Rillune will hold.");
                    if let Some(m) = &progress.memory {
                        m.lock().unwrap_or_else(|p| p.into_inner()).extend_from_slice(&bytes);
                    }
                    progress.update(|i| i.written = offset);
                }
            }
            anyhow::ensure!(offset > 0, "No audio was returned");
            Ok(offset)
        })();
        if let Some(progress) = job.upgrade() {
            match result {
                Ok(total) => progress.update(|i| {
                    i.done = true;
                    i.total = Some(total);
                }),
                Err(e) => progress.update(|i| i.error = Some(e.to_string())),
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

/// One segment, or nothing if it may be missing and is.
fn piece(url: &str, may_miss: bool, progress: &Progress, session: Option<&str>) -> Result<Option<Vec<u8>>> {
    let mut attempt = 0;
    loop {
        anyhow::ensure!(!progress.abandoned.load(Ordering::Acquire), "Canceled");
        let mut ask = http::media().get(url);
        if let Some(s) = session {
            ask = ask.header("x-playback-session-id", s);
        }
        match ask.send() {
            Ok(r) if r.status().is_success() => match http::body(r, MAX_BYTES as usize) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(e) if attempt >= 3 => return Err(e),
                Err(_) => {}
            },
            Ok(r) if r.status().as_u16() == 404 && may_miss => return Ok(None),
            Ok(r) if matches!(r.status().as_u16(), 401 | 403 | 410) => {
                anyhow::bail!("The address of this recording expired. Play it again.")
            }
            Ok(r) if attempt >= 3 => anyhow::bail!("The music service stopped answering ({}).", r.status().as_u16()),
            Err(e) if attempt >= 3 => anyhow::bail!(http::explain(&e)),
            _ => {}
        }
        attempt += 1;
        std::thread::sleep(Duration::from_millis(300 * attempt));
    }
}

fn download_segments(urls: &[String], progress: &Progress, unwrap: Option<Unwrap>, session: Option<&str>) -> Result<()> {
    anyhow::ensure!(!urls.is_empty(), "No audio was offered");
    if let Some(dir) = progress.part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = File::create(&progress.part)?;
    let mut offset = 0u64;
    for (first, some) in urls.chunks(AT_ONCE).enumerate() {
        let pieces: Vec<Result<Option<Vec<u8>>>> = std::thread::scope(|scope| {
            let jobs: Vec<_> = some
                .iter()
                .enumerate()
                .map(|(i, url)| {
                    let index = first * AT_ONCE + i;
                    // A timeline that counts one segment more than the server holds is
                    // common; the last missing segment ends the song rather than failing it.
                    scope.spawn(move || piece(url, index > 1 && index + 1 == urls.len(), progress, session))
                })
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(anyhow::anyhow!("The download broke off.")))).collect()
        });
        for (i, bytes) in pieces.into_iter().enumerate() {
            let Some(bytes) = bytes? else { break };
            let bytes = match unwrap {
                Some(unwrap) => unwrap(first * AT_ONCE + i, bytes)?,
                None => bytes,
            };
            file.write_all(&bytes)?;
            offset += bytes.len() as u64;
            anyhow::ensure!(offset <= MAX_ON_DISK, "This recording is larger than Rillune will keep.");
            progress.update(|i| i.written = offset);
        }
    }
    file.flush()?;
    drop(file);
    anyhow::ensure!(offset > 0, "No audio was returned");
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

fn download(stream: &Stream, progress: &Progress) -> Result<()> {
    if let Some(dir) = progress.part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = File::create(&progress.part)?;
    let mut offset = 0u64;
    let mut total = progress.total();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        if let Some(t) = total
            && offset >= t
        {
            break;
        }
        if progress.abandoned.load(Ordering::Acquire) {
            anyhow::bail!("Canceled");
        }
        let size = if offset == 0 { FIRST_RANGE } else { RANGE };
        let end = total.map_or(offset + size - 1, |t| (offset + size).min(t) - 1);
        let mut attempt = 0;
        let response = loop {
            let r = http::media()
                .get(&stream.url)
                .header("User-Agent", &stream.agent)
                .header("Range", format!("bytes={offset}-{end}"))
                .send();
            match r {
                Ok(r) if r.status().is_success() => break r,
                Ok(r) if matches!(r.status().as_u16(), 403 | 410) => {
                    anyhow::bail!("The address of this recording expired. Play it again.")
                }
                Ok(r) if attempt >= 3 => {
                    anyhow::bail!("The music service stopped answering ({}).", r.status().as_u16())
                }
                Err(e) if attempt >= 3 => anyhow::bail!(http::explain(&e)),
                _ => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(300 * attempt));
                }
            }
        };
        if total.is_none() {
            total = response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next())
                .and_then(|v| v.parse().ok())
                .or_else(|| (response.status().as_u16() == 200).then(|| response.content_length()).flatten());
            progress.update(|i| i.total = total);
        }
        anyhow::ensure!(
            total.is_none_or(|t| t <= MAX_BYTES),
            "This recording is larger than Rillune will keep."
        );
        let whole = response.status().as_u16() == 200;
        let mut body = response;
        let before = offset;
        loop {
            if progress.abandoned.load(Ordering::Acquire) {
                anyhow::bail!("Canceled");
            }
            let n = match body.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    // A connection dropped mid-range: ask again from where it stopped.
                    if offset > before {
                        break;
                    }
                    return Err(e.into());
                }
            };
            file.write_all(&buffer[..n])?;
            offset += n as u64;
            anyhow::ensure!(offset <= MAX_BYTES, "This recording is larger than Rillune will keep.");
            progress.update(|i| i.written = offset);
        }
        // A server that ignores ranges sends everything once; cut short, what came is
        // not the song and must not be kept as one.
        anyhow::ensure!(!whole || total.is_none_or(|t| offset >= t), "The connection closed before the song had arrived.");
        if whole || (total.is_none() && offset == before) {
            // The server sent the whole file, or the end of a file of unknown size.
            break;
        }
        if total.is_none() && offset - before < size {
            break;
        }
    }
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

/// A file that is still being written, read as if it were whole: a read past what
/// has arrived waits for it.
pub struct Growing {
    /// No file when the song is held in memory.
    file: Option<File>,
    pos: u64,
    progress: Arc<Progress>,
}
impl Growing {
    pub fn open(progress: Arc<Progress>) -> io::Result<Self> {
        let file = if progress.in_memory() { None } else { Some(File::open(&progress.part).or_else(|_| File::open(&progress.done_path))?) };
        Ok(Self {
            file,
            pos: 0,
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
                        file.seek(SeekFrom::Start(self.pos))?;
                        file.read(&mut buf[..n])?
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
            if start.elapsed() > Duration::from_secs(30) {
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
    canceled: AtomicBool,
    error: Arc<Mutex<String>>,
}

/// A decoder run on its own thread, so the device thread that pulls samples never
/// waits for a disk or a network. An empty batch marks the end of the song.
pub struct Buffered {
    control: Arc<Control>,
    receiver: flume::Receiver<(u64, Vec<f32>)>,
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
                .then(|| Duration::from_secs_f64(fallback_duration))
        });
        let control = Arc::new(Control {
            generation: AtomicU64::new(0),
            seek: Mutex::new(None),
            canceled: AtomicBool::new(false),
            error: Arc::new(Mutex::new(String::new())),
        });
        // About three quarters of a second ahead at 48 kHz stereo: enough to ride out
        // a hiccup, little enough that a seek is heard at once.
        let (sender, receiver) = flume::bounded(16);
        let shared = control.clone();
        let frame = channels.get() as usize;
        std::thread::Builder::new()
            .name("rillune-decode".into())
            .spawn(move || {
                let batch = frame * 1024;
                'run: loop {
                    if shared.canceled.load(Ordering::Acquire) {
                        return;
                    }
                    let generation = shared.generation.load(Ordering::Acquire);
                    if let Some(pos) = shared.seek.lock().unwrap_or_else(|p| p.into_inner()).take()
                        && let Err(e) = decoder.try_seek(pos)
                    {
                        *shared.error.lock().unwrap_or_else(|p| p.into_inner()) =
                            format!("This recording cannot jump there yet: {e}");
                    }
                    let mut samples = Vec::with_capacity(batch);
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
                    let mut packets = vec![(generation, samples)];
                    if end {
                        packets.push((generation, Vec::new()));
                    }
                    for mut packet in packets {
                        loop {
                            match sender.send_timeout(packet, Duration::from_millis(100)) {
                                Ok(()) => break,
                                Err(flume::SendTimeoutError::Timeout(p)) => {
                                    if shared.canceled.load(Ordering::Acquire) {
                                        return;
                                    }
                                    if shared.generation.load(Ordering::Acquire) != generation {
                                        continue 'run;
                                    }
                                    packet = p;
                                }
                                Err(flume::SendTimeoutError::Disconnected(_)) => return,
                            }
                        }
                    }
                    if end {
                        // Wait for a seek back into the song, or for the end.
                        while shared.generation.load(Ordering::Acquire) == generation {
                            if shared.canceled.load(Ordering::Acquire) || sender.is_disconnected() {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(30));
                        }
                    }
                }
            })?;
        Ok(Self {
            control,
            receiver,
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
                    self.buffer = batch;
                    self.offset = 1;
                    return Some(self.buffer[0]);
                }
                Ok(_) => continue,
                Err(flume::TryRecvError::Empty) => {
                    // The decoder fell behind: a frame of silence, not a stall.
                    self.clock.silent_frame();
                    self.silence = self.channels.get() as usize - 1;
                    return Some(0.);
                }
                Err(flume::TryRecvError::Disconnected) => return None,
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
        *self.control.seek.lock().unwrap_or_else(|p| p.into_inner()) = Some(pos);
        self.control.generation.fetch_add(1, Ordering::AcqRel);
        self.buffer.clear();
        self.offset = 0;
        self.silence = 0;
        self.ended = false;
        while self.receiver.try_recv().is_ok() {}
        Ok(())
    }
}
impl Drop for Buffered {
    fn drop(&mut self) {
        self.control.canceled.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
