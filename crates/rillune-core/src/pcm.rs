//! FFmpeg as a decoder: a file the native decoders cannot read, or a stream from the
//! web. It runs as a process of its own and hands over samples through a short queue.
//!
//! A stream is kept going the whole way: FFmpeg reconnects by itself, and when it gives
//! up, or the address stops working, a new one is asked for and the song carries on from
//! the same sample.

use crate::{dsp::Clock, process::CommandExt, source::RemoteStream};
use anyhow::{Context, Result};
use rodio::Source;
use std::{
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

/// Asks a provider for a working address again.
pub type Renew = Arc<dyn Fn() -> Result<RemoteStream> + Send + Sync>;

/// What FFmpeg reads from.
#[derive(Clone)]
pub enum Input {
    File(PathBuf),
    Stream(RemoteStream, Option<Renew>),
}

/// How many times in a row a stream may break without any of it arriving in between.
const TRIES: usize = 5;
/// The rates worth asking FFmpeg for; anything else is heard at 48 kHz.
const RATES: [u32; 7] = [32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// What FFmpeg says about a recording as it opens it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub duration: f64,
    pub codec: String,
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub bitrate: u32,
}
impl Found {
    /// One line of what FFmpeg prints: `Duration: 00:03:20.10, start: …, bitrate: 910 kb/s`
    /// or `Stream #0:0: Audio: flac, 44100 Hz, stereo, s32 (24 bit)`.
    pub(crate) fn read(&mut self, line: &str) {
        if let Some(rest) = line.split("Duration: ").nth(1) {
            let mut seconds = 0.;
            for part in rest.split(',').next().unwrap_or_default().trim().split(':') {
                let Ok(n) = part.parse::<f64>() else { return };
                seconds = seconds * 60. + n;
            }
            self.duration = crate::outside::seconds(seconds);
            if let Some(kbps) = rest.split("bitrate: ").nth(1).and_then(|r| r.split(' ').next()?.parse().ok()) {
                self.bitrate = kbps;
            }
        } else if let Some(rest) = line.split(": Audio: ").nth(1)
            && line.contains("Stream #0:")
            && self.codec.is_empty()
        {
            self.codec = match rest.split([' ', ',']).next().unwrap_or_default() {
                "flac" => "FLAC".into(),
                "aac" => "AAC".into(),
                "mp3" | "mp3float" => "MP3".into(),
                "vorbis" => "VORBIS".into(),
                "opus" => "OPUS".into(),
                other if other.starts_with("pcm") => "WAV".into(),
                other => other.to_ascii_uppercase(),
            };
            for part in rest.split(", ") {
                if let Some(hz) = part.strip_suffix(" Hz").and_then(|n| n.parse().ok()) {
                    self.sample_rate = hz;
                }
                if part.contains(" kb/s") && self.bitrate == 0 {
                    self.bitrate = part.split(' ').next().and_then(|n| n.parse().ok()).unwrap_or_default();
                }
            }
            if matches!(self.codec.as_str(), "FLAC" | "WAV" | "ALAC") {
                self.bit_depth = if rest.contains("(24 bit)") || rest.contains("s24") {
                    24
                } else if rest.contains("s32") {
                    32
                } else {
                    16
                };
            }
        }
    }
}

struct Control {
    canceled: AtomicBool,
    generation: AtomicU64,
    seek: AtomicU64,
    child: Mutex<Option<Child>>,
    error: Arc<Mutex<String>>,
    /// Nothing has arrived for a while although the song is not over.
    waiting: Arc<AtomicBool>,
    found: Arc<Mutex<Found>>,
}
impl Control {
    /// A read that waits for the network ends at once.
    fn interrupt(&self) {
        if let Ok(mut child) = self.child.try_lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
    }
    fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
}

pub struct Pcm {
    control: Arc<Control>,
    receiver: flume::Receiver<(u64, Vec<f32>)>,
    buffer: Vec<f32>,
    offset: usize,
    rate: u32,
    duration: Option<Duration>,
    clock: Clock,
    silence: usize,
    ended: bool,
}
pub struct DecoderTask {
    control: Arc<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for DecoderTask {
    fn drop(&mut self) {
        self.control.canceled.store(true, Ordering::Release);
        self.control.interrupt();
        // A thread that is asking a provider for an address may take its time; it ends
        // by itself, and the player does not wait for it.
        if let Some(thread) = self.thread.take() {
            for _ in 0..50 {
                if thread.is_finished() {
                    let _ = thread.join();
                    return;
                }
                self.control.interrupt();
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}
impl Pcm {
    /// `duration` and `rate` are what is known about the recording, or nothing.
    pub fn new(ffmpeg: &Path, input: Input, duration: f64, rate: u32, clock: Clock) -> Result<(Self, DecoderTask)> {
        anyhow::ensure!(
            ffmpeg.is_file(),
            "{}",
            if cfg!(any(target_os = "android", target_os = "ios")) { "This recording cannot be read. It may be damaged." } else { "FFmpeg is required for this audio format. Choose its path in Settings." }
        );
        let rate = if RATES.contains(&rate) { rate } else { 48_000 };
        let (send, receiver) = flume::bounded(32);
        let control = Arc::new(Control {
            canceled: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            seek: AtomicU64::new(0f64.to_bits()),
            child: Mutex::new(None),
            error: Arc::default(),
            waiting: Arc::default(),
            found: Arc::default(),
        });
        let shared = control.clone();
        let ffmpeg = ffmpeg.to_owned();
        let thread = std::thread::Builder::new().name("rillune-pcm".into()).spawn(move || {
            if let Err(error) = run(&ffmpeg, input, duration, rate, &shared, &send) {
                *shared.error.lock().unwrap_or_else(|p| p.into_inner()) = without_addresses(&error.to_string());
            }
            if let Some(mut child) = shared.child.lock().unwrap_or_else(|p| p.into_inner()).take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        })?;
        let task = DecoderTask { control: control.clone(), thread: Some(thread) };
        Ok((
            Self {
                control,
                receiver,
                buffer: Vec::new(),
                offset: 0,
                rate,
                duration: Some(crate::outside::duration(duration)).filter(|d| !d.is_zero()),
                clock,
                silence: 0,
                ended: false,
            },
            task,
        ))
    }
    pub fn error(&self) -> Arc<Mutex<String>> {
        self.control.error.clone()
    }
    /// Whether the song is waiting for data.
    pub fn waiting(&self) -> Arc<AtomicBool> {
        self.control.waiting.clone()
    }
    /// What FFmpeg found out about the recording, once it has.
    pub fn found(&self) -> Arc<Mutex<Found>> {
        self.control.found.clone()
    }
}
impl Iterator for Pcm {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.offset < self.buffer.len() {
            let value = self.buffer[self.offset];
            self.offset += 1;
            return Some(value);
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
                Ok((generation, buffer)) if generation == self.control.generation() => {
                    self.control.waiting.store(false, Ordering::Release);
                    if buffer.is_empty() {
                        self.ended = true;
                        return None;
                    }
                    self.buffer = buffer;
                    self.offset = 1;
                    return Some(self.buffer[0]);
                }
                Ok(_) => continue,
                Err(flume::TryRecvError::Empty) => {
                    // A frame of silence, whole, so the channels never trade places;
                    // and one the clock does not count.
                    self.control.waiting.store(true, Ordering::Release);
                    self.clock.silent_frame();
                    self.silence = 1;
                    return Some(0.);
                }
                Err(flume::TryRecvError::Disconnected) => return None,
            }
        }
    }
}
impl Source for Pcm {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        rodio::SampleRate::new(self.rate).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.control.seek.store(pos.as_secs_f64().to_bits(), Ordering::Release);
        self.control.generation.fetch_add(1, Ordering::AcqRel);
        self.control.interrupt();
        self.buffer.clear();
        (self.offset, self.silence, self.ended) = (0, 0, false);
        while self.receiver.try_recv().is_ok() {}
        Ok(())
    }
}
impl Drop for Pcm {
    fn drop(&mut self) {
        self.control.canceled.store(true, Ordering::Release);
        self.control.interrupt();
    }
}

/// FFmpeg's arguments for a place in a recording.
fn arguments(input: &Input, at: f64, rate: u32) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = Vec::new();
    fn put(a: &mut Vec<std::ffi::OsString>, list: &[&str]) {
        a.extend(list.iter().map(std::ffi::OsString::from));
    }
    put(&mut a, &["-nostdin", "-hide_banner", "-nostats", "-loglevel", "level+info"]);
    let place = format!("{at:.6}");
    match input {
        Input::File(path) => {
            put(&mut a, &["-ss", &place, "-i"]);
            a.push(path.as_os_str().to_owned());
        }
        Input::Stream(s, _) => {
            put(&mut a, &[
                "-reconnect", "1",
                "-reconnect_streamed", "1",
                "-reconnect_delay_max", "5",
                // Microseconds: a server that says nothing for this long has gone.
                "-rw_timeout", "15000000",
                // Plain audio from the web, and nothing else: a playlist that names
                // files on this computer, or a protected stream, is not opened.
                "-protocol_whitelist", "http,https,tcp,tls",
                "-format_whitelist", "flac,aac,mp3,ogg,mov,matroska,wav",
                "-user_agent", if s.agent.is_empty() { "Rillune" } else { &s.agent },
            ]);
            if s.url.starts_with("https:") {
                put(&mut a, &["-tls_verify", "1"]);
            }
            let headers: String = s.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            if !headers.is_empty() {
                put(&mut a, &["-headers", &headers]);
            }
            // A server that cannot jump is read from the start up to the place.
            if s.seekable && at > 0. {
                put(&mut a, &["-ss", &place]);
            }
            put(&mut a, &["-i", &s.url]);
            if !s.seekable && at > 0. {
                put(&mut a, &["-ss", &place]);
            }
        }
    }
    put(&mut a, &["-vn", "-sn", "-dn", "-f", "f32le", "-acodec", "pcm_f32le", "-ar", &rate.to_string(), "-ac", "2", "pipe:1"]);
    a
}

/// An error in words, without the address: a stream's may carry the sign-in.
fn without_addresses(text: &str) -> String {
    text.split_whitespace()
        .map(|w| if w.contains("://") { "the stream" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The next line of what a process says. Of a very long one only the beginning.
pub(crate) fn next_line(from: &mut impl BufRead) -> Option<String> {
    const LONGEST: usize = 16 * 1024;
    let mut line = Vec::new();
    loop {
        let some = match from.fill_buf() {
            Ok(some) => some,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if some.is_empty() {
            return (!line.is_empty()).then(|| String::from_utf8_lossy(&line).into_owned());
        }
        let end = some.iter().position(|b| *b == b'\n');
        let part = &some[..end.unwrap_or(some.len())];
        line.extend_from_slice(&part[..part.len().min(LONGEST.saturating_sub(line.len()))]);
        let used = end.map_or(some.len(), |e| e + 1);
        from.consume(used);
        if end.is_some() {
            return Some(String::from_utf8_lossy(&line).trim_end_matches('\r').to_owned());
        }
    }
}

/// One run of FFmpeg: how many frames it gave, and how it ended.
enum End {
    Canceled,
    /// The listener jumped somewhere else.
    Moved,
    /// Nobody is listening any more.
    Gone,
    Done { ok: bool, said: String },
}

fn once(
    ffmpeg: &Path,
    input: &Input,
    at: f64,
    rate: u32,
    generation: u64,
    control: &Control,
    sender: &flume::Sender<(u64, Vec<f32>)>,
    frames: &mut u64,
) -> Result<End> {
    let mut child = Command::new(ffmpeg)
        .args(arguments(input, at, rate))
        .without_console()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut output = child.stdout.take().context("FFmpeg did not open audio output")?;
    let errors = child.stderr.take().context("FFmpeg did not open its error output")?;
    let found = control.found.clone();
    let listener = std::thread::spawn(move || {
        let mut heard = Found::default();
        let mut said = String::new();
        let mut errors = BufReader::new(errors);
        // A song's tags are printed as they are, in whatever letters. Read to the end all the
        // same: a process nobody listens to is stopped.
        while let Some(line) = next_line(&mut errors) {
            if line.contains("[error]") || line.contains("[fatal]") {
                if said.len() < 4096 {
                    let words = line.rsplit(']').next().unwrap_or_default().trim();
                    if !words.is_empty() && !said.contains(words) {
                        said.push_str(words);
                        said.push(' ');
                    }
                }
            } else if heard.codec.is_empty() {
                heard.read(&line);
                if !heard.codec.is_empty() {
                    *found.lock().unwrap_or_else(|p| p.into_inner()) = heard.clone();
                }
            }
        }
        said
    });
    *control.child.lock().unwrap_or_else(|p| p.into_inner()) = Some(child);
    let moved = || control.generation() != generation;
    let mut eof = false;
    'song: while !eof && !control.canceled() && !moved() {
        let mut bytes = [0u8; 8192];
        let mut filled = 0;
        while filled < bytes.len() {
            match output.read(&mut bytes[filled..]) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => filled += n,
                Err(_) => {
                    eof = true;
                    break;
                }
            }
        }
        // Whole frames: a process that was stopped may leave part of one behind.
        let samples: Vec<f32> = bytes[..filled - filled % 8]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        if samples.is_empty() {
            continue;
        }
        let count = samples.len() as u64 / 2;
        let mut packet = (generation, samples);
        loop {
            match sender.send_timeout(packet, Duration::from_millis(100)) {
                Ok(()) => break,
                Err(flume::SendTimeoutError::Timeout(value)) => {
                    if control.canceled() || moved() {
                        break 'song;
                    }
                    packet = value;
                }
                Err(flume::SendTimeoutError::Disconnected(_)) => {
                    control.interrupt();
                    return Ok(End::Gone);
                }
            }
        }
        *frames += count;
    }
    drop(output);
    let child = control.child.lock().unwrap_or_else(|p| p.into_inner()).take();
    let ok = match child {
        Some(mut child) => {
            if !eof {
                let _ = child.kill();
            }
            child.wait()?.success()
        }
        None => false,
    };
    let said = listener.join().unwrap_or_default();
    Ok(if control.canceled() {
        End::Canceled
    } else if moved() {
        End::Moved
    } else {
        End::Done { ok, said }
    })
}

/// The decoder's thread: run after run, until nobody listens.
fn run(
    ffmpeg: &Path,
    mut input: Input,
    known: f64,
    rate: u32,
    control: &Control,
    sender: &flume::Sender<(u64, Vec<f32>)>,
) -> Result<()> {
    'place: loop {
        let generation = control.generation();
        let mut at = f64::from_bits(control.seek.load(Ordering::Acquire));
        let mut tries = 0;
        loop {
            let mut frames = 0;
            let (ok, said) = match once(ffmpeg, &input, at, rate, generation, control, sender, &mut frames)? {
                End::Canceled | End::Gone => return Ok(()),
                End::Moved => continue 'place,
                End::Done { ok, said } => (ok, said),
            };
            let began = at;
            at += frames as f64 / f64::from(rate);
            let Input::Stream(stream, renew) = &mut input else {
                // Ended without a word: the system stopped it, as a phone may. It goes on
                // from where it was.
                if !ok && said.trim().is_empty() && tries < TRIES {
                    tries = if frames > u64::from(rate) { 1 } else { tries + 1 };
                    continue;
                }
                // FFmpeg's own words for a file that is no music help nobody.
                anyhow::ensure!(ok || frames > 0 || at > 0., "This recording cannot be read. It may be damaged.");
                anyhow::ensure!(ok, "{}", if said.trim().is_empty() { "FFmpeg could not decode this recording" } else { said.trim() });
                break;
            };
            let found = control.found.lock().unwrap_or_else(|p| p.into_inner()).duration;
            let whole = if found > 0. { found } else { known };
            // FFmpeg may call a broken connection the end. It is the end when the whole
            // length was heard, or when asking for the rest brought nothing at all.
            let cut = whole > 0. && at + 2. < whole && !(ok && frames == 0 && began > 0.);
            if ok && !cut {
                break;
            }
            tries = if frames > u64::from(rate) { 1 } else { tries + 1 };
            let words = if said.trim().is_empty() { "The connection was lost." } else { said.trim() };
            anyhow::ensure!(tries <= TRIES, "{words}");
            // A first failure is tried again at once, with a new address if there is
            // one to be had; after that a little later each time.
            for _ in 0..(tries - 1) * 20 {
                if control.canceled() {
                    return Ok(());
                }
                if control.generation() != generation {
                    continue 'place;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if let Some(renew) = renew {
                match renew() {
                    Ok(new) => *stream = new,
                    Err(e) if tries >= TRIES => return Err(e),
                    Err(_) => {}
                }
            } else {
                // Without a new address to ask for, a refusal is an answer.
                anyhow::ensure!(!said.contains("HTTP error 4") && !said.contains("Server returned 4"), "{words}");
            }
        }
        let mut end = (generation, Vec::new());
        loop {
            match sender.send_timeout(end, Duration::from_millis(50)) {
                Ok(()) => break,
                Err(flume::SendTimeoutError::Timeout(value)) => {
                    if control.canceled() {
                        return Ok(());
                    }
                    if control.generation() != generation {
                        continue 'place;
                    }
                    end = value;
                }
                Err(flume::SendTimeoutError::Disconnected(_)) => return Ok(()),
            }
        }
        // Everything is read; the listener may still jump back.
        while control.generation() == generation {
            if control.canceled() || sender.is_disconnected() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        net::{TcpListener, TcpStream},
        sync::atomic::AtomicUsize,
        time::Instant,
    };

    #[test]
    fn what_a_process_says_is_read_to_its_end() {
        let said = [b"one\r\n    title : Caf\xE9\n\n".to_vec(), vec![b'x'; 200_000], b"\nlast".to_vec()].concat();
        let mut from = BufReader::new(&said[..]);
        let lines: Vec<String> = std::iter::from_fn(|| next_line(&mut from)).collect();
        assert_eq!(lines.len(), 5);
        assert_eq!((lines[0].as_str(), lines[1].as_str(), lines[2].as_str(), lines[4].as_str()), ("one", "    title : Caf\u{FFFD}", "", "last"));
        assert_eq!(lines[3].len(), 16 * 1024, "of a long one the beginning");
    }

    #[test]
    fn what_ffmpeg_says_of_a_broken_file_is_no_more_than_that() {
        let good = "  Duration: 00:03:20.10, start: 0.000000, bitrate: 910 kb/s\n  Stream #0:0: Audio: flac, 44100 Hz, stereo, s32 (24 bit), 128 kb/s\n";
        crate::outside::broken::all("ffmpeg", 15_000, &[good.as_bytes()], |b| {
            let mut found = Found::default();
            String::from_utf8_lossy(b).lines().for_each(|l| found.read(l));
            assert!(found.duration.is_finite() && found.duration >= 0.);
            let _ = crate::outside::duration(found.duration);
        });
    }

    /// How the test server behaves.
    #[derive(Clone, Copy, PartialEq)]
    enum Way {
        Fine,
        /// Breaks off half way through the first answer.
        Drops,
        /// Says nothing for a second and a half, half way.
        Stalls,
        NoRanges,
        /// The first address stops working after half of it.
        Expires,
        Refuses,
    }
    struct Server {
        base: String,
        asked: Arc<AtomicUsize>,
    }
    fn serve(body: Vec<u8>, way: Way) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked = Arc::new(AtomicUsize::new(0));
        let body = Arc::new(body);
        let counter = asked.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let (body, counter) = (body.clone(), counter.clone());
                std::thread::spawn(move || answer(socket, &body, way, &counter));
            }
        });
        Server { base, asked }
    }
    fn answer(mut socket: TcpStream, body: &[u8], way: Way, asked: &AtomicUsize) {
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let (mut first, mut from) = (String::new(), None);
        reader.read_line(&mut first).ok();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(range) = lower.strip_prefix("range: bytes=") {
                from = range.split('-').next().and_then(|n| n.parse::<usize>().ok());
            }
        }
        let n = asked.fetch_add(1, Ordering::SeqCst);
        if way == Way::Refuses || (way == Way::Expires && n > 0 && first.contains("/old")) {
            let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        let start = if way == Way::NoRanges { 0 } else { from.unwrap_or(0).min(body.len()) };
        let head = if way == Way::NoRanges {
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
        } else if from.is_some() {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                body.len() - start,
                body.len().saturating_sub(1),
                body.len()
            )
        } else {
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n", body.len())
        };
        let _ = socket.write_all(head.as_bytes());
        let half = body.len() / 2;
        let breaks = matches!(way, Way::Drops | Way::Expires) && n == 0;
        for (i, part) in body[start..].chunks(4096).enumerate() {
            let at = start + i * 4096;
            if breaks && at > half {
                return;
            }
            if way == Way::Stalls && n == 0 && at > half && at - half <= 4096 {
                std::thread::sleep(Duration::from_millis(1500));
            }
            if socket.write_all(part).is_err() {
                return;
            }
        }
    }

    /// The FFmpeg of this computer, and a tone in a format, made by it.
    fn tone(name: &str, codec: &[&str]) -> Option<(PathBuf, Vec<u8>)> {
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            eprintln!("skipped: FFmpeg is not installed here");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("rillune-pcm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = dir.join(format!("{}-{name}", NEXT.fetch_add(1, Ordering::SeqCst)));
        // A tone that rises all the way, so every second of it sounds like no other.
        let ok = Command::new(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "aevalsrc='0.4*sin(2*PI*(200*t+40*t*t))':s=44100:d=12", "-ac", "2"])
            .args(codec)
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(ok, "FFmpeg could not make {name}");
        Some((ffmpeg, std::fs::read(path).unwrap()))
    }
    const FLAC: &[&str] = &["-c:a", "flac", "-sample_fmt", "s16"];
    fn stream(url: String) -> RemoteStream {
        RemoteStream { url, sample_rate: 44_100, seekable: true, ..RemoteStream::default() }
    }
    /// Everything a stream gives, without the silence of waiting.
    fn hear(pcm: &mut Pcm, most: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let start = Instant::now();
        while out.len() < most && start.elapsed() < Duration::from_secs(60) {
            let waited = pcm.clock.silent();
            match pcm.next() {
                None => break,
                Some(v) => {
                    if pcm.clock.silent() > waited {
                        pcm.next();
                        std::thread::sleep(Duration::from_millis(2));
                    } else {
                        out.push(v);
                    }
                }
            }
        }
        let error = pcm.error().lock().unwrap().clone();
        assert!(error.is_empty(), "{error}");
        out
    }
    /// What the tone is at a moment: how high it sounds, from its zero crossings.
    fn pitch(samples: &[f32]) -> f64 {
        let left: Vec<f32> = samples.iter().step_by(2).take(4410).copied().collect();
        left.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count() as f64 * 10.
    }
    fn near(heard: f64, second: f64) -> bool {
        (heard - (200. + 80. * second)).abs() < 25.
    }

    #[test]
    fn a_stream_gets_the_flags_that_keep_it_going_and_a_file_gets_none() {
        let words = |i: &Input, at: f64| {
            arguments(i, at, 44_100).iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
        };
        let file = words(&Input::File("a b.flac".into()), 3.);
        assert!(!file.contains("reconnect") && !file.contains("whitelist") && file.contains("-ss 3.000000 -i a b.flac"));
        let mut s = stream("https://example.com/a.flac".into());
        s.headers = vec![("Authorization".into(), "Bearer x".into())];
        let web = words(&Input::Stream(s.clone(), None), 3.);
        assert!(web.contains("-reconnect 1 -reconnect_streamed 1 -reconnect_delay_max 5"), "{web}");
        assert!(web.contains("-tls_verify 1") && web.contains("-headers Authorization: Bearer x\r\n"));
        assert!(web.contains("-ss 3.000000 -i https://example.com/a.flac"), "jumps before opening");
        assert!(!web.contains("crypto"), "nothing protected is opened");
        s.seekable = false;
        assert!(words(&Input::Stream(s, None), 3.).contains("-i https://example.com/a.flac -ss 3.000000"));
    }

    #[test]
    fn a_file_that_is_no_music_says_so_in_plain_words() {
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            eprintln!("skipped: FFmpeg is not installed here");
            return;
        }
        let path = std::env::temp_dir().join(format!("rillune-no-music-{}.mp3", std::process::id()));
        std::fs::write(&path, b"no music at all ".repeat(4000)).unwrap();
        let (pcm, _task) = Pcm::new(&ffmpeg, Input::File(path.clone()), 0., 0, Clock::default()).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while pcm.error().lock().unwrap().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let said = pcm.error().lock().unwrap().clone();
        let _ = std::fs::remove_file(&path);
        assert_eq!(said, "This recording cannot be read. It may be damaged.");
    }

    #[test]
    fn what_ffmpeg_says_about_a_recording_is_understood() {
        let mut f = Found::default();
        f.read("[info]   Duration: 00:03:20.50, start: 0.000000, bitrate: 910 kb/s");
        f.read("[info]   Stream #0:0: Audio: flac, 96000 Hz, stereo, s32 (24 bit)");
        assert_eq!(f, Found { duration: 200.5, codec: "FLAC".into(), sample_rate: 96_000, bit_depth: 24, bitrate: 910 });
        let mut f = Found::default();
        f.read("[info]   Duration: N/A, bitrate: 128 kb/s");
        f.read("[info]   Stream #0:0: Audio: mp3 (mp3float), 44100 Hz, stereo, fltp, 128 kb/s");
        assert_eq!((f.duration, f.codec.as_str(), f.bit_depth), (0., "MP3", 0));
    }

    #[test]
    fn an_error_never_carries_the_address() {
        assert_eq!(without_addresses("Error opening input file https://x/a?token=secret. no"), "Error opening input file the stream no");
    }

    #[test]
    fn every_format_plays_from_the_web() {
        for (name, codec) in [
            ("a.flac", FLAC),
            ("a.mp3", &["-c:a", "libmp3lame"][..]),
            ("a.m4a", &["-c:a", "aac", "-movflags", "+faststart"][..]),
            ("a.aac", &["-c:a", "aac"][..]),
            ("a.ogg", &["-c:a", "libvorbis"][..]),
            ("b.ogg", &["-c:a", "libopus"][..]),
        ] {
            let Some((ffmpeg, body)) = tone(name, codec) else { return };
            let server = serve(body, Way::Fine);
            let (mut pcm, _task) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/{name}", server.base)), None), 12., 44_100, Clock::default()).unwrap();
            let heard = hear(&mut pcm, usize::MAX);
            let seconds = heard.len() as f64 / 88_200.;
            assert!((seconds - 12.).abs() < 0.2, "{name}: {seconds}");
            assert!(near(pitch(&heard[5 * 88_200..]), 5.05), "{name}");
            let found = pcm.found().lock().unwrap().clone();
            assert!(!found.codec.is_empty() && found.sample_rate > 0, "{name}: {found:?}");
        }
    }

    #[test]
    fn a_dropped_connection_loses_not_one_sample() {
        let Some((ffmpeg, body)) = tone("drop.flac", FLAC) else { return };
        let whole = {
            let server = serve(body.clone(), Way::Fine);
            let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a", server.base)), None), 12., 44_100, Clock::default()).unwrap();
            hear(&mut pcm, usize::MAX)
        };
        let server = serve(body, Way::Drops);
        let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a", server.base)), None), 12., 44_100, Clock::default()).unwrap();
        let heard = hear(&mut pcm, usize::MAX);
        assert!(server.asked.load(Ordering::SeqCst) > 1, "it reconnected");
        assert!(heard == whole, "{} samples, of {}", heard.len(), whole.len());
    }

    #[test]
    fn waiting_for_the_network_does_not_move_the_clock() {
        let Some((ffmpeg, body)) = tone("stall.flac", FLAC) else { return };
        let server = serve(body, Way::Stalls);
        let clock = Clock::default();
        let (pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a", server.base)), None), 12., 44_100, clock.clone()).unwrap();
        let waiting = pcm.waiting();
        let mut song = crate::dsp::Effects::new(pcm, Arc::default(), Arc::default()).with_clock(clock.clone());
        let (mut taken, mut waited) = (0u64, false);
        while let Some(_) = song.next() {
            taken += 1;
            waited |= taken > 88_200 && waiting.load(Ordering::Acquire);
            if waiting.load(Ordering::Acquire) && taken % 882 == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(waited, "it had to wait");
        let silent = clock.silent() as f64 / 44_100.;
        let played = taken as f64 / 88_200.;
        assert!((played - silent - 12.).abs() < 0.2, "{played} {silent}");
        assert!((f64::from(clock.seconds()) - 12.).abs() < 0.2, "{}", clock.seconds());
    }

    #[test]
    fn seeking_works_forward_back_and_from_the_very_end() {
        let Some((ffmpeg, body)) = tone("seek.flac", FLAC) else { return };
        for way in [Way::Fine, Way::NoRanges] {
            let server = serve(body.clone(), way);
            let mut s = stream(format!("{}/a", server.base));
            s.seekable = way == Way::Fine;
            let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(s, None), 12., 44_100, Clock::default()).unwrap();
            for to in [8., 2., 11., 0., 6.5] {
                pcm.try_seek(Duration::from_secs_f64(to)).unwrap();
                let heard = hear(&mut pcm, 20_000);
                assert!(near(pitch(&heard), to + 0.05), "{to}: {}", pitch(&heard));
            }
            let rest = hear(&mut pcm, usize::MAX);
            assert!(!rest.is_empty() && pcm.next().is_none());
            pcm.try_seek(Duration::from_secs(4)).unwrap();
            assert!(near(pitch(&hear(&mut pcm, 20_000)), 4.05), "back from the end");
        }
    }

    #[test]
    fn a_seek_does_not_wait_for_a_stalled_server() {
        let Some((ffmpeg, body)) = tone("stuck.flac", FLAC) else { return };
        let server = serve(body, Way::Stalls);
        let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a", server.base)), None), 12., 44_100, Clock::default()).unwrap();
        hear(&mut pcm, 5 * 88_200);
        let start = Instant::now();
        pcm.try_seek(Duration::from_secs(1)).unwrap();
        assert!(start.elapsed() < Duration::from_millis(100));
        assert!(near(pitch(&hear(&mut pcm, 20_000)), 1.05));
    }

    #[test]
    fn an_address_that_stops_working_is_asked_for_again() {
        let Some((ffmpeg, body)) = tone("expire.flac", FLAC) else { return };
        let server = serve(body, Way::Expires);
        let renewed = Arc::new(AtomicUsize::new(0));
        let (count, fresh) = (renewed.clone(), stream(format!("{}/new", server.base)));
        let renew: Renew = Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(fresh.clone())
        });
        let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/old", server.base)), Some(renew)), 12., 44_100, Clock::default()).unwrap();
        let heard = hear(&mut pcm, usize::MAX);
        assert_eq!(renewed.load(Ordering::SeqCst), 1);
        assert!((heard.len() as f64 / 88_200. - 12.).abs() < 0.1, "{}", heard.len());
        assert!(near(pitch(&heard[9 * 88_200..]), 9.05));
    }

    #[test]
    fn a_refusal_is_said_and_without_the_address() {
        let Some((ffmpeg, body)) = tone("refuse.flac", FLAC) else { return };
        let server = serve(body, Way::Refuses);
        let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a?token=secret", server.base)), None), 12., 44_100, Clock::default()).unwrap();
        let start = Instant::now();
        while pcm.next().is_some() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let error = pcm.error().lock().unwrap().clone();
        assert!(!error.is_empty() && !error.contains("secret") && !error.contains("127.0.0.1"), "{error}");
    }

    #[test]
    fn a_playlist_that_names_other_files_is_not_opened() {
        let Some((ffmpeg, _)) = tone("list.flac", FLAC) else { return };
        let list = b"#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\nfile:///C:/Windows/win.ini\n#EXT-X-ENDLIST\n".to_vec();
        let server = serve(list, Way::Fine);
        let (mut pcm, _t) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a.m3u8", server.base)), None), 0., 44_100, Clock::default()).unwrap();
        let start = Instant::now();
        // It is tried again a few times first: ten seconds on a computer with nothing else to do.
        while pcm.next().is_some() {
            assert!(start.elapsed() < Duration::from_secs(90), "still trying");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!pcm.error().lock().unwrap().is_empty(), "it ended without a word after {:?}", start.elapsed());
    }

    #[test]
    fn dropping_the_player_ends_the_process() {
        let Some((ffmpeg, body)) = tone("gone.flac", FLAC) else { return };
        let server = serve(body, Way::Stalls);
        let (mut pcm, task) = Pcm::new(&ffmpeg, Input::Stream(stream(format!("{}/a", server.base)), None), 12., 44_100, Clock::default()).unwrap();
        hear(&mut pcm, 88_200);
        let control = pcm.control.clone();
        drop(pcm);
        drop(task);
        std::thread::sleep(Duration::from_millis(200));
        assert!(control.child.lock().unwrap().is_none());
    }
}
