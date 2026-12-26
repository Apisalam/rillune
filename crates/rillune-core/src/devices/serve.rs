//! The sound of the player as a recording without an end, for one device on the local
//! network. It runs only while that device plays, answers no one else, and its address
//! cannot be guessed.
use super::Format;
use crate::process::CommandExt as _;
use anyhow::{Context, Result};
use rodio::{
    Source,
    mixer::{Mixer, MixerSource},
};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// How far ahead of the clock the sound is made, so that the device has something to
/// begin with and to fall back on.
const LEAD: f64 = 2.5;
/// How much of it is kept, for a device that asks twice before it plays.
const KEPT: f64 = 12.;
const CHANNELS: usize = 2;

/// The sound that is being made, and what of it is still there.
struct Sound {
    /// Which playing this is. Everything that belongs to another one ends.
    playing: u64,
    going: bool,
    mixer: Mixer,
    source: MixerSource,
    rate: u32,
    /// Samples, the first of which is number `first`.
    kept: VecDeque<f32>,
    first: u64,
    made: u64,
    /// The sample a device has been given, and the clock it is made against.
    given: u64,
    since: Option<(Instant, u64)>,
    cover: Option<PathBuf>,
    ended: bool,
}
pub(super) struct Server {
    inner: Arc<Inner>,
    address: SocketAddr,
}
struct Inner {
    sound: Mutex<Sound>,
    more: Condvar,
    /// The only one that may ask.
    device: IpAddr,
    secret: String,
    ffmpeg: PathBuf,
    asked: AtomicU64,
    connections: AtomicUsize,
    stop: AtomicBool,
}
impl Inner {
    fn lock(&self) -> MutexGuard<'_, Sound> {
        self.sound.lock().unwrap_or_else(|p| p.into_inner())
    }
}
fn mixer(rate: u32) -> (Mixer, MixerSource) {
    let channels = std::num::NonZero::new(CHANNELS as u16).unwrap_or(std::num::NonZero::<u16>::MIN);
    rodio::mixer::mixer(channels, std::num::NonZero::new(rate).unwrap_or(std::num::NonZero::<u32>::MIN))
}
impl Server {
    pub fn open(local: IpAddr, device: IpAddr, ffmpeg: &Path) -> Result<Self> {
        let listener = TcpListener::bind((local, 0)).context("Rillune could not open a way for the device to fetch the music.")?;
        let address = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let mut secret = [0u8; 16];
        getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("No random numbers: {e}"))?;
        let (m, source) = mixer(48_000);
        let inner = Arc::new(Inner {
            sound: Mutex::new(Sound {
                playing: 0,
                going: false,
                mixer: m,
                source,
                rate: 48_000,
                kept: VecDeque::new(),
                first: 0,
                made: 0,
                given: 0,
                since: None,
                cover: None,
                ended: false,
            }),
            more: Condvar::new(),
            device,
            secret: secret.iter().map(|b| format!("{b:02x}")).collect(),
            ffmpeg: ffmpeg.to_owned(),
            asked: AtomicU64::new(0),
            connections: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        });
        let door = inner.clone();
        std::thread::Builder::new().name("rillune-serve".into()).spawn(move || {
            while !door.stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((socket, from)) => {
                        // Nobody but the device, and not more often than it has reason to.
                        if from.ip().to_canonical() != door.device.to_canonical() || door.connections.load(Ordering::Relaxed) >= 8 {
                            continue;
                        }
                        let room = door.clone();
                        door.connections.fetch_add(1, Ordering::Relaxed);
                        let started = std::thread::Builder::new().name("rillune-serve-one".into()).spawn(move || {
                            let _ = crate::outside::guarded("", || Ok(answer(&room, socket)?));
                            room.connections.fetch_sub(1, Ordering::Relaxed);
                        });
                        if started.is_err() {
                            door.connections.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(40)),
                }
            }
        })?;
        Ok(Self { inner, address })
    }
    pub fn mixer(&self) -> Mixer {
        self.inner.lock().mixer.clone()
    }
    /// A new playing, with a mixer of its own: what was on its way is thrown away. It is
    /// heard from the moment the device comes for it.
    pub fn fresh(&self, rate: u32) -> u64 {
        let mut s = self.inner.lock();
        let rate = if rate > 0 && rate.is_multiple_of(44_100) { 44_100 } else { 48_000 };
        (s.mixer, s.source) = mixer(rate);
        s.rate = rate;
        s.playing += 1;
        s.going = true;
        s.kept = VecDeque::new();
        (s.first, s.made, s.given, s.since) = (0, 0, 0, None);
        self.inner.asked.store(0, Ordering::Release);
        self.inner.more.notify_all();
        s.playing
    }
    /// The same mixer from here on, with nothing on its way.
    pub fn again(&self) {
        let mut s = self.inner.lock();
        s.playing += 1;
        s.going = true;
        s.kept = VecDeque::new();
        (s.first, s.made, s.given, s.since) = (0, 0, 0, None);
        self.inner.asked.store(0, Ordering::Release);
        self.inner.more.notify_all();
    }
    /// Let some sound run and go, for what only happens while sound runs.
    pub fn run(&self) {
        let mut s = self.inner.lock();
        for _ in 0..64 * CHANNELS {
            s.source.next();
        }
    }
    pub fn cover(&self, cover: Option<PathBuf>) {
        self.inner.lock().cover = cover;
    }
    /// Nothing more of what is on its way is given out.
    pub fn hush(&self) {
        let mut s = self.inner.lock();
        s.playing += 1;
        s.going = false;
        s.kept = VecDeque::new();
        (s.first, s.made, s.given, s.since) = (0, 0, 0, None);
        self.inner.more.notify_all();
    }
    /// The playing that is going on.
    pub fn playing(&self) -> Option<u64> {
        let s = self.inner.lock();
        s.going.then_some(s.playing)
    }
    /// How many times the device has come for this playing.
    pub fn asked(&self) -> u64 {
        self.inner.asked.load(Ordering::Acquire)
    }
    /// The seconds of sound made since this playing began.
    pub fn made(&self) -> f64 {
        let s = self.inner.lock();
        s.made as f64 / CHANNELS as f64 / f64::from(s.rate)
    }
    pub fn url(&self, playing: u64, format: Format) -> String {
        format!("http://{}/{}/{playing}.{}", self.address, self.inner.secret, format.ending())
    }
    pub fn cover_url(&self, playing: u64) -> Option<String> {
        self.inner.lock().cover.as_ref()?;
        Some(format!("http://{}/{}/cover-{playing}", self.address, self.inner.secret))
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        let mut s = self.inner.lock();
        s.ended = true;
        s.going = false;
        s.kept = VecDeque::new();
        self.inner.more.notify_all();
    }
}

/// Make more sound if it is time for it. The readers do this themselves, so that nothing
/// is made that nobody fetches.
fn make(s: &mut Sound, now: Instant) {
    let per_second = u64::from(s.source.sample_rate().get()) * CHANNELS as u64;
    let lead = (LEAD * per_second as f64) as u64;
    let made = s.made;
    let (began, at) = *s.since.get_or_insert((now, made));
    let due = at + (now.duration_since(began).as_secs_f64() * per_second as f64) as u64 + lead;
    // A device that does not fetch holds the sound up, and is not given it all at once
    // afterwards.
    let most = s.given + 2 * lead;
    if due > most {
        s.since = Some((now, most.saturating_sub(lead)));
    }
    let mut want = due.min(most).saturating_sub(s.made).min(per_second);
    want -= want % CHANNELS as u64;
    for _ in 0..want {
        // An empty mixer says None and stays in step: silence.
        let x = s.source.next().unwrap_or(0.);
        s.kept.push_back(if x.is_finite() { x.clamp(-1., 1.) } else { 0. });
    }
    s.made += want;
    let room = (KEPT * per_second as f64) as usize;
    while s.kept.len() > room {
        s.kept.pop_front();
        s.first += 1;
    }
}
/// The next piece of the sound from a place on, or None once there is no more.
fn piece(inner: &Inner, playing: u64, at: &mut u64, out: &mut Vec<f32>) -> Option<()> {
    out.clear();
    let mut s = inner.lock();
    loop {
        if s.ended || s.playing != playing || !s.going {
            return None;
        }
        make(&mut s, Instant::now());
        *at = (*at).max(s.first);
        if *at < s.made {
            let from = (*at - s.first) as usize;
            let n = (s.kept.len() - from).min(16 * 1024);
            out.extend(s.kept.range(from..from + n));
            *at += n as u64;
            s.given = s.given.max(*at);
            return Some(());
        }
        s = inner.more.wait_timeout(s, Duration::from_millis(20)).unwrap_or_else(|p| p.into_inner()).0;
    }
}

fn answer(inner: &Arc<Inner>, mut socket: TcpStream) -> std::io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(20)))?;
    let _ = socket.set_nodelay(true);
    let mut head = Vec::new();
    let mut buffer = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = socket.read(&mut buffer)?;
        if n == 0 || head.len() > 8192 {
            return Ok(());
        }
        head.extend_from_slice(&buffer[..n]);
    }
    let text = String::from_utf8_lossy(&head);
    let mut words = text.lines().next().unwrap_or_default().split(' ');
    let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let path = path.split('?').next().unwrap_or_default();
    let refuse = |mut socket: TcpStream, why: &str| socket.write_all(format!("HTTP/1.1 {why}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
    let Some(name) = path.strip_prefix('/').and_then(|p| p.strip_prefix(inner.secret.as_str())).and_then(|p| p.strip_prefix('/')) else {
        return refuse(socket, "404 Not Found");
    };
    if !matches!(method, "GET" | "HEAD") {
        return refuse(socket, "405 Method Not Allowed");
    }
    if name.starts_with("cover-") {
        let cover = inner.lock().cover.clone();
        let Some(bytes) = cover.and_then(|c| std::fs::read(c).ok()).filter(|b| b.len() < 8 << 20) else {
            return refuse(socket, "404 Not Found");
        };
        let kind = if bytes.starts_with(b"\x89PNG") {
            "image/png"
        } else if bytes.starts_with(b"RIFF") {
            "image/webp"
        } else {
            "image/jpeg"
        };
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n", bytes.len());
        socket.write_all(head.as_bytes())?;
        if method == "GET" {
            socket.write_all(&bytes)?;
        }
        return Ok(());
    }
    let (playing, rate, going) = {
        let s = inner.lock();
        (s.playing, s.rate, s.going)
    };
    let wanted = name.split_once('.').and_then(|(n, ending)| Some((n.parse::<u64>().ok()?, Format::of_ending(ending)?)));
    let Some((_, format)) = wanted.filter(|(n, _)| *n == playing && going) else {
        return refuse(socket, "404 Not Found");
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nAccept-Ranges: none\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\ntransferMode.dlna.org: Streaming\r\ncontentFeatures.dlna.org: {}\r\nConnection: close\r\n\r\n",
        format.mime(),
        format.features(),
    );
    socket.write_all(head.as_bytes())?;
    if method == "HEAD" {
        return Ok(());
    }
    inner.asked.fetch_add(1, Ordering::AcqRel);
    let mut at = 0;
    let mut samples = Vec::new();
    if format == Format::Wav {
        socket.write_all(&wav_head(rate))?;
        let mut bytes = Vec::new();
        while piece(inner, playing, &mut at, &mut samples).is_some() {
            bytes.clear();
            bytes.extend(samples.iter().flat_map(|x| ((x * 32_767.).round() as i16).to_le_bytes()));
            socket.write_all(&bytes)?;
        }
        return Ok(());
    }
    // Encoded by FFmpeg: one thread puts the sound in, this one hands on what comes out.
    let codec: &[&str] = match format {
        Format::Flac => &["-c:a", "flac", "-compression_level", "4", "-sample_fmt", "s16", "-f", "flac"],
        _ => &["-c:a", "libmp3lame", "-b:a", "320k", "-write_xing", "0", "-id3v2_version", "0", "-f", "mp3"],
    };
    let mut child = Command::new(&inner.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-probesize", "32", "-analyzeduration", "0", "-f", "f32le", "-ar", &rate.to_string(), "-ac", "2", "-i", "pipe:0"])
        .args(codec)
        .args(["-flush_packets", "1", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .without_console()
        .spawn()?;
    let (Some(mut input), Some(mut output)) = (child.stdin.take(), child.stdout.take()) else { return Ok(()) };
    let room = inner.clone();
    let feeder = std::thread::Builder::new().name("rillune-serve-in".into()).spawn(move || {
        let mut bytes = Vec::new();
        while piece(&room, playing, &mut at, &mut samples).is_some() {
            bytes.clear();
            bytes.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
            if input.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let mut out = vec![0u8; 32 * 1024];
    let mut result = Ok(());
    loop {
        match output.read(&mut out) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                result = socket.write_all(&out[..n]);
                if result.is_err() {
                    break;
                }
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if let Ok(f) = feeder {
        let _ = f.join();
    }
    result
}

/// A WAV that says it is as long as one can be.
fn wav_head(rate: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF\xff\xff\xff\xffWAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&(CHANNELS as u16).to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data\xff\xff\xff\xff");
    h
}
