//! Two decks for a listener who mixes by hand: two songs side by side, each with its tempo, its
//! bands and its marks, a fader between them, and what fits next.
//!
//! Only sound that is a file on this computer goes on a deck. A song that is not one yet is
//! fetched first, whole, the way the player fetches it, and only when the listener asks for that
//! song. Nothing of TIDAL's is touched, nothing counts as listened to, and nothing is ever played
//! on a device of the network. The ordinary player is paused for as long as this is open.

use super::{
    Around, ByHand, Notes, Style, Transition,
    analyse::{Analysis, Kind},
    deck::Bus,
    plan::{self, Why},
    table::{APART, Act, Beats, ENDED, Feed, Listener, Plan, REACH, Ring, Shown, Sound, Table, fold},
};
use crate::{
    audio::{Command, Engine, Lent, perceived},
    model::Track,
};
use anyhow::{Context, Result};
use std::{
    any::Any,
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::{Acquire, Relaxed, Release}},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}
impl Side {
    pub fn other(self) -> Self {
        if self == Side::Left { Side::Right } else { Side::Left }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Band {
    High,
    Middle,
    Bass,
}

/// What the listener does.
pub enum Do {
    /// Put a song on a side, stopped at its first beat. A side that plays is not loaded over.
    /// One that is not on this computer yet is fetched first.
    Load(Side, Box<Track>),
    /// Take the song off a side, playing or not. One that is on its way is let go of, and what
    /// lay there before it stays.
    Off(Side),
    Play(Side),
    Pause(Side),
    /// To this many seconds into the song. In step it lands on the same beat of the bar.
    Seek(Side, f32),
    /// -1 is silent, 0 as it is, 1 is 6 dB more.
    Band(Side, Band, f32),
    /// -1 is the left one only, 1 the right one only.
    Fade(f32),
    /// To a mark, by its place in the list.
    Cue(Side, usize),
    /// Set a mark here, on the nearest beat.
    Mark(Side),
    /// Take one of the listener's own marks away.
    Unmark(Side, usize),
    /// This side takes the other's tempo and beat, and keeps them.
    Step(Side, bool),
    /// 0.92 to 1.08 of the song's own tempo. It ends In step for this side.
    Tempo(Side, f32),
    /// From the side that is heard to the other one. Again: it stops where it is.
    Mix,
    /// Hear the side that is not on yet, on a second output by its name.
    Ahead(Option<String>),
    /// The listener's volume for what everybody hears, 0 to 1. Listening ahead stays as it is.
    Volume(f32),
    /// The volume of what is heard ahead, 0 to 1. What everybody hears stays as it is.
    AheadVolume(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub name: String,
    pub at: f32,
    /// Set by the listener, not found.
    pub own: bool,
}
#[derive(Clone)]
pub struct Deck {
    pub track: Option<Track>,
    pub loading: bool,
    /// How much of it has come, 0 to 1, while it is being fetched. Nothing otherwise.
    pub fetching: Option<f32>,
    pub playing: bool,
    /// In seconds of the song, as it is heard.
    pub position: f32,
    pub length: f32,
    /// As it plays, and its own. 0 while nobody knows, or when it has no steady beat.
    pub bpm: f32,
    pub own_bpm: f32,
    pub key: String,
    /// How loud it is all the way round the disc: `RING` values from 0 to 1.
    pub ring: Arc<[f32]>,
    /// The same finer, `WAVE` values for each second of the song, and where its bars begin.
    pub wave: Arc<[f32]>,
    pub bars: Arc<[f32]>,
    pub marks: Vec<Mark>,
    pub in_step: bool,
    /// High, middle and bass.
    pub bands: [f32; 3],
    /// How far into its beat it is, 0 to 1.
    pub beat: f32,
}
impl Default for Deck {
    fn default() -> Self {
        Self { track: None, loading: false, fetching: None, playing: false, position: 0., length: 0., bpm: 0., own_bpm: 0., key: String::new(), ring: Arc::from([]), wave: Arc::from([]), bars: Arc::from([]), marks: Vec::new(), in_step: false, bands: [0.; 3], beat: 0. }
    }
}
#[derive(Clone, Default)]
pub struct State {
    /// Left and right.
    pub decks: [Deck; 2],
    pub fade: f32,
    pub ahead: Option<String>,
    /// How loud that is, 0 to 1, also while nobody listens ahead.
    pub ahead_volume: f32,
    /// How much of the mix that runs by itself is over. Nothing when none does.
    pub mixing: Option<f32>,
    /// How that goes, or would: "16 beats, bass swap".
    pub plan: String,
    /// What there is to say about what was asked for last. It stands long enough to be seen,
    /// and is nothing for a moment before the same is said again.
    pub said: Option<String>,
    /// Goes up with everything but the places in the songs.
    pub version: u64,
}
/// A song that goes well after another one, and why.
#[derive(Clone, Debug)]
pub struct Fits {
    pub track: Track,
    pub why: String,
    pub bpm: f32,
    pub key: String,
}

pub const RING: usize = 96;
pub const WAVE: usize = 16;
/// Songs are held in memory whole. Nobody mixes longer ones.
const LONGEST: f64 = 20. * 60.;
/// So many marks of the listener's own in one song.
const MARKS: usize = 8;
/// A mark is jumped to this much before its beat, which comes in with its full attack.
const LEAD: f32 = 0.005;
const TOO_LONG: &str = "Songs longer than 20 minutes don't fit on a deck.";

/// An output that is open. It closes when this goes.
struct Card {
    mixer: rodio::mixer::Mixer,
    rate: u32,
    name: String,
    gone: Arc<AtomicBool>,
    _open: Box<dyn Any>,
}
type Opener = Box<dyn FnMut(&str) -> Result<Card> + Send>;
fn card(name: &str) -> Result<Card> {
    let (device, name) = crate::audio::find(name)?;
    let gone: Arc<AtomicBool> = Arc::default();
    let sink = crate::audio::shared(device, &name, gone.clone())?;
    Ok(Card { mixer: sink.mixer().clone(), rate: sink.config().sample_rate().get(), name, gone, _open: Box::new(sink) })
}
/// The name of an output without what the system adds to it.
fn short(name: &str) -> &str {
    name.split(" (").next().filter(|n| !n.is_empty()).unwrap_or("The output")
}

/// Brings a song onto this computer and says where it lies. It is told whether it is still
/// wanted, and tells how many bytes have come out of how many.
pub type Fetch = Arc<dyn Fn(&Track, &dyn Fn() -> bool, &mut dyn FnMut(u64, u64)) -> Result<PathBuf> + Send + Sync>;
/// The way the player does it: into the cache, or from the listener's own better copy.
pub fn fetch(tools: crate::provider::Tools, cache: PathBuf, quality: crate::source::Quality) -> Fetch {
    Arc::new(move |t, canceled, told| crate::render::recording(&tools, t, &cache, quality, canceled, told).map(|(_, path)| path))
}
/// Whether a song can go on a deck.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Can {
    /// Its file is here.
    Now,
    /// It has to be fetched first.
    Fetched,
    /// Never, and in words why not.
    Not(String),
}

enum Message {
    Do(Do),
    Loaded(usize, u64, Result<Box<Loaded>, String>),
    Quit,
}

/// The two decks, open. Dropping it closes both outputs and lets the ordinary player go on.
pub struct Decks {
    send: mpsc::Sender<Message>,
    state: Arc<Mutex<State>>,
    shown: Arc<Shown>,
    thread: Option<JoinHandle<()>>,
}
impl Decks {
    /// Pauses the ordinary player first; both never sound together.
    /// Without a `fetch`, as offline, only songs that are here already go on a deck.
    pub fn open(notes: Arc<Notes>, engine: &Engine, fetch: Option<Fetch>) -> Result<Self> {
        let lent = Arc::new(Lent);
        let (reply, device) = mpsc::sync_channel(1);
        engine.send(Command::Lend(Arc::downgrade(&lent), reply))?;
        let (device, volume) = device.recv_timeout(Duration::from_secs(4)).map_err(|_| anyhow::anyhow!("The player is busy. Try again in a moment."))?;
        Self::start(notes, lent, device, volume, Box::new(card), fetch)
    }
    fn start(notes: Arc<Notes>, lent: Arc<Lent>, device: String, volume: f32, open: Opener, fetch: Option<Fetch>) -> Result<Self> {
        let (send, messages) = mpsc::channel();
        let (ready, opened) = mpsc::sync_channel(1);
        let (state, own) = (Arc::new(Mutex::new(State::default())), send.clone());
        let known = state.clone();
        let thread = std::thread::Builder::new().name("rillune-decks".into()).spawn(move || match Owner::new(notes, lent, device, volume, open, fetch, known, own) {
            Ok(mut owner) => {
                if ready.send(Ok(owner.shown.clone())).is_ok() {
                    owner.run(&messages);
                }
            }
            Err(e) => {
                let _ = ready.send(Err(e));
            }
        })?;
        // An output that does not answer is not waited for.
        let shown = opened.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow::anyhow!("The output does not answer. Choose another one in Settings."))??;
        Ok(Self { send, state, shown, thread: Some(thread) })
    }
    /// Never waits.
    pub fn send(&self, what: Do) {
        let _ = self.send.send(Message::Do(what));
    }
    pub fn state(&self) -> State {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner()).clone();
        for (i, d) in state.decks.iter_mut().enumerate() {
            d.bands = self.shown.bands(i);
            if d.loading || d.track.is_none() {
                continue;
            }
            d.position = (self.shown.place(i) as f32).clamp(0., d.length);
            d.playing = self.shown.running(i);
            d.in_step = self.shown.step(i);
            d.bpm = d.own_bpm * self.shown.rate(i);
            d.beat = self.shown.beat(i);
        }
        state.fade = self.shown.fade();
        state.mixing = self.shown.mixing();
        state
    }
    /// The outputs of this computer, for listening ahead.
    pub fn outputs() -> Vec<String> {
        crate::audio::devices()
    }
    /// Whether a song can go on a deck: at once, or once it has been fetched.
    pub fn can(track: &Track, notes: &Notes) -> Can {
        if !super::keep::may(track) {
            return Can::Not("TIDAL songs are played as they are, so they can't go on a deck.".into());
        }
        if track.duration > LONGEST {
            return Can::Not(TOO_LONG.into());
        }
        if notes.file(track).is_some() {
            return Can::Now;
        }
        if track.is_local() {
            return Can::Not("The file of this song isn't there anymore.".into());
        }
        match crate::render::may(track) {
            Ok(()) => Can::Fetched,
            Err(why) => Can::Not(why.into()),
        }
    }
    /// Whether it can go on one now, and in words why not.
    pub fn may(track: &Track, notes: &Notes) -> Result<(), String> {
        match Self::can(track, notes) {
            Can::Now => Ok(()),
            Can::Fetched => Err("This song isn't on this computer yet.".into()),
            Can::Not(why) => Err(why),
        }
    }
    /// The songs among these that go best after this one, the best first. It looks through
    /// what Rillune has heard already: a whole library takes a moment, so not on the thread
    /// that draws.
    pub fn fits(notes: &Notes, playing: &Track, among: &[Track], most: usize) -> Vec<Fits> {
        let Some(now) = notes.light(&playing.id).filter(|a| super::keep::may(playing) && a.kind == Kind::Beat) else { return Vec::new() };
        let mut found: Vec<(f32, &Track, Fits)> = among
            .iter()
            .filter(|t| t.id != playing.id && super::keep::may(t) && t.duration <= LONGEST)
            .filter_map(|t| {
                let a = notes.light(&t.id)?;
                let why = why(&now, &a)?;
                Some((super::order::step(&now, &a), t, Fits { track: t.clone(), why, bpm: a.bpm, key: a.key.map(|k| k.code()).unwrap_or_default() }))
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The disk is asked last, and only about as many as are shown. One that was here once and
        // has made room since can be fetched again.
        found.into_iter().filter(|(_, t, _)| !matches!(Self::can(t, notes), Can::Not(_))).map(|(_, _, f)| f).take(most).collect()
    }
}
impl Drop for Decks {
    fn drop(&mut self) {
        let _ = self.send.send(Message::Quit);
        if let Some(t) = self.thread.take() {
            wait(t, Duration::from_secs(3));
        }
    }
}
/// A thread is waited for, but not for ever: a system that does not close an output, or a
/// decoder that reads and reads, must not hold the window.
fn wait(thread: JoinHandle<()>, most: Duration) {
    let from = Instant::now();
    while !thread.is_finished() {
        if from.elapsed() > most {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let _ = thread.join();
}

/// Why a song goes well after another: its key, or its mood, and what happens to the tempo.
/// None when it does not.
fn why(now: &Analysis, next: &Analysis) -> Option<String> {
    if next.kind != Kind::Beat || now.bpm <= 0. || next.bpm <= 0. {
        return None;
    }
    let k = fold(f64::from(now.bpm), f64::from(next.bpm)) as f32;
    let as_heard = next.bpm / k;
    let ratio = as_heard / now.bpm;
    if !(0.92..=1.08).contains(&ratio) {
        return None;
    }
    let (off, share) = ((as_heard - now.bpm).round(), ((ratio - 1.) * 100.).round());
    let time = if k > 1. { ", twice the beat" } else if k < 1. { ", half the beat" } else { "" };
    let tempo = if off == 0. { format!("same tempo{time}") } else { format!("{:.0} BPM {}{time}", off.abs(), if off > 0. { "up" } else { "down" }) };
    let percent = if share == 0. { format!("same tempo{time}") } else { format!("{:.0} percent {}{time}", share.abs(), if share > 0. { "faster" } else { "slower" }) };
    let lift = next.drive - now.drive;
    let key = now.key.zip(next.key).and_then(|(a, b)| {
        let ((n, x), (m, y)) = (a.camelot(), b.camelot());
        match (a.distance(b), x == y) {
            (0, _) => Some("Same key"),
            (1, false) => Some(if y == 'B' { "The same notes in major" } else { "The same notes in minor" }),
            (1, true) if n % 12 + 1 == m => Some("One step up in key"),
            (1, true) => Some("One step down in key"),
            _ => None,
        }
    });
    match key {
        Some(key) => Some(format!("{key}, {tempo}")),
        None if lift > 0.12 => Some(format!("Lift in energy, {percent}")),
        None if lift < -0.12 => Some(format!("Calmer, {percent}")),
        // The keys of both are known and rub against each other.
        None if now.key.zip(next.key).is_some_and(|(a, b)| a.distance(b) > 3) => None,
        None => Some(if off == 0. { "Same tempo".into() } else { format!("Close in tempo, {tempo}") }),
    }
}

/// A song as it lies on a deck.
struct Loaded {
    sound: Arc<Sound>,
    heard: Option<Arc<Analysis>>,
    ring: Arc<[f32]>,
    wave: Arc<[f32]>,
    bars: Arc<[f32]>,
    marks: Vec<Mark>,
    first: f64,
}
/// To another sample rate, with a filter long enough that nobody hears it.
struct Resample {
    /// Every so many frames in there are so many out.
    from: u64,
    to: u64,
    half: usize,
    phases: usize,
    taps: Vec<f32>,
    held: Vec<f32>,
    /// The place in the song of the first frame held, and the next one out.
    base: i64,
    next: u64,
}
impl Resample {
    fn new(from: u32, to: u32) -> Self {
        let common = { let (mut a, mut b) = (from, to); while b > 0 { (a, b) = (b, a % b); } a.max(1) };
        let (from, to) = (u64::from(from / common), u64::from(to / common));
        let narrow = (to as f64 / from as f64).min(1.);
        let half = (32. / narrow).ceil() as usize;
        let phases = to.min(1024) as usize;
        let cut = narrow * 0.955;
        // Kaiser's window.
        let bessel = |x: f64| { let (mut sum, mut term) = (1., 1.); for k in 1..30 { term *= (x / 2. / f64::from(k)).powi(2); sum += term; } sum };
        let mut taps = Vec::with_capacity(phases * half * 2);
        for p in 0..phases {
            let row: Vec<f64> = (0..half * 2)
                .map(|i| {
                    let x = i as f64 - (half as f64 - 1.) - p as f64 / phases as f64;
                    let w = 1. - (x / half as f64).powi(2);
                    let sinc = if x.abs() < 1e-9 { 1. } else { (std::f64::consts::PI * x * cut).sin() / (std::f64::consts::PI * x * cut) };
                    if w <= 0. { 0. } else { sinc * bessel(8.5 * w.sqrt()) }
                })
                .collect();
            let sum: f64 = row.iter().sum();
            taps.extend(row.iter().map(|v| (v / sum) as f32));
        }
        // Silence before the first frame.
        Self { from, to, half, phases, taps, held: vec![0.; half * 2], base: -(half as i64), next: 0 }
    }
    fn push(&mut self, frames: &[f32], out: &mut Vec<i16>) {
        self.held.extend_from_slice(frames);
        let (half, end) = (self.half as i64, self.base + (self.held.len() / 2) as i64);
        loop {
            let at = self.next * self.from;
            let (whole, rest) = ((at / self.to) as i64, at % self.to);
            if whole + half >= end {
                break;
            }
            let phase = (rest * self.phases as u64 / self.to) as usize;
            let taps = &self.taps[phase * self.half * 2..(phase + 1) * self.half * 2];
            let first = (whole - half + 1 - self.base) as usize * 2;
            let (mut l, mut r) = (0f32, 0f32);
            for (f, t) in self.held[first..first + self.half * 4].chunks_exact(2).zip(taps) {
                (l, r) = (l + f[0] * t, r + f[1] * t);
            }
            out.extend([Sound::pack(l), Sound::pack(r)]);
            self.next += 1;
        }
        let gone = ((self.next * self.from / self.to) as i64 - half - self.base).max(0) as usize;
        if gone > 1 << 16 {
            self.held.drain(..gone * 2);
            self.base += gone as i64;
        }
    }
    fn finish(&mut self, out: &mut Vec<i16>) {
        self.push(&vec![0.; self.half * 2 + 2], out);
    }
}
fn load(track: &Track, path: &Path, notes: &Notes, rate: u32, over: &dyn Fn() -> bool) -> Result<Loaded> {
    anyhow::ensure!(path.is_file(), "The file of {} isn't there anymore.", track.title);
    let mut samples: Vec<i16> = Vec::with_capacity((track.duration.clamp(0., LONGEST) * f64::from(rate)) as usize * 2 + 4096);
    let (mut stereo, mut other) = (Vec::new(), None::<Resample>);
    let most = (LONGEST * f64::from(rate)) as usize * 2;
    let long = std::cell::Cell::new(false);
    let read = super::keep::each_part(path, &notes.ffmpeg(), 0., LONGEST + 60., &|| over() || long.get(), &mut |part, hz, channels| {
        let c = channels as usize;
        stereo.clear();
        stereo.extend(part.chunks_exact(c).flat_map(|f| [f[0], f[1.min(c - 1)]]));
        if hz == rate {
            samples.extend(stereo.iter().map(|v| Sound::pack(*v)));
        } else {
            other.get_or_insert_with(|| Resample::new(hz, rate)).push(&stereo, &mut samples);
        }
        long.set(samples.len() > most);
    });
    anyhow::ensure!(!long.get(), TOO_LONG);
    read.map_err(|_| anyhow::anyhow!("{} can't be read. The file may be damaged.", track.title))?;
    if let Some(r) = &mut other {
        r.finish(&mut samples);
    }
    anyhow::ensure!(samples.len() > rate as usize / 5 && samples.iter().any(|s| s.unsigned_abs() > 20), "There is no sound in {}.", track.title);
    samples.shrink_to_fit();
    let heard = notes.of(&track.id, path).or_else(|| notes.hear_while(&track.id, path, over).ok());
    let beats = heard.as_deref().and_then(Beats::of);
    let ring = ring(&samples);
    let wave = wave(&samples, rate);
    let bars = beats.as_ref().map(|b| bars(b, samples.len() as f64 / 2. / f64::from(rate))).unwrap_or_default();
    let first = heard.as_deref().map_or(0., |a| first(a, beats.as_ref()));
    let mut marks = heard.as_deref().map(|a| found(a, beats.as_ref())).unwrap_or_default();
    let seconds = samples.len() as f32 / 2. / rate as f32;
    marks.extend(notes.marks(&track.id).into_iter().filter(|at| *at < seconds).map(own));
    let bpm = heard.as_deref().filter(|_| beats.is_some()).map_or(0., |a| f64::from(a.bpm));
    Ok(Loaded { sound: Arc::new(Sound { samples, rate, beats, bpm }), heard, ring, wave, bars, marks, first: (first - f64::from(LEAD)).max(0.) })
}
/// Its loudness in so many parts, from the quietest that counts to the loudest.
fn ring(samples: &[i16]) -> Arc<[f32]> {
    let frames = samples.len() / 2;
    let parts: Vec<f32> = (0..RING)
        .map(|i| {
            let part = &samples[frames * i / RING * 2..frames * (i + 1) / RING * 2];
            (part.iter().map(|s| f32::from(*s).powi(2)).sum::<f32>() / part.len().max(1) as f32).sqrt()
        })
        .collect();
    let top = parts.iter().copied().fold(1., f32::max);
    parts.iter().map(|v| ((20. * (v.max(1e-3) / top).log10() + 30.) / 30.).clamp(0., 1.)).collect()
}
/// How loud it is from moment to moment, 0 to 1 of its loudest. In proportion, so that a beat
/// stands out of what is between two of them.
fn wave(samples: &[i16], rate: u32) -> Arc<[f32]> {
    let each = (rate as usize / WAVE).max(1) * 2;
    let parts: Vec<f32> = samples.chunks(each).map(|p| (p.iter().map(|s| f32::from(*s).powi(2)).sum::<f32>() / p.len() as f32).sqrt()).collect();
    let top = parts.iter().copied().fold(1., f32::max);
    parts.iter().map(|v| v / top).collect()
}
/// When each bar of a song begins, in seconds.
fn bars(beats: &Beats, seconds: f64) -> Arc<[f32]> {
    let first = (beats.phase(0.) / 4.).ceil() as i64;
    (first..first + 4000).map(|n| beats.time(n as f64 * 4.)).take_while(|at| *at < seconds).map(|at| at as f32).collect()
}
/// Where a song begins on a deck.
fn first(a: &Analysis, beats: Option<&Beats>) -> f64 {
    let from = f64::from(a.from);
    // The first beat that is heard, whichever it is of its bar.
    beats.map_or(from, |b| b.nearest(from)).max(0.)
}
fn own(at: f32) -> Mark {
    Mark { name: format!("{}:{:02}", at as u32 / 60, at as u32 % 60), at, own: true }
}
/// Where a song begins, where all of it has come in, and where it breaks out after a quieter
/// part. What cannot be told is left out.
fn found(a: &Analysis, beats: Option<&Beats>) -> Vec<Mark> {
    let mark = |name: &str, at: f64| Mark { name: name.into(), at: at as f32, own: false };
    let begins = first(a, beats);
    let mut out = vec![mark("Intro", begins)];
    let Some(b) = beats else { return out };
    // Mean loudness over beats before or after a bar line.
    let level = |from: f64, to: f64| {
        let (from, to) = (b.time(from), b.time(to));
        let n = 8;
        (0..n).map(|i| a.level((from + (to - from) * (f64::from(i) + 0.5) / f64::from(n)) as f32)).sum::<f32>() / n as f32
    };
    let bar = |t: f64| (b.phase(t) / 4.).round() * 4.;
    let full = bar(f64::from(a.intro));
    let start = b.phase(begins);
    let mut after = start + 16.;
    if full - start >= 8. {
        out.push(mark("Verse", b.time(full)));
        after = full + 16.;
    }
    let last = b.phase(f64::from(a.outro.min(a.to)));
    let mut best: Option<(f32, f64)> = None;
    let mut at = (after / 4.).ceil() * 4.;
    while at + 8. < last {
        // Half a second belongs to both sides of the line.
        let rise = level(at + 0.5, at + 8.) - level(at - 8., at - 1.);
        if rise > 3. && best.is_none_or(|(r, _)| rise > r + 0.5) {
            best = Some((rise, at));
        }
        at += 4.;
    }
    if let Some((_, at)) = best {
        out.push(mark("Drop", b.time(at)));
    }
    out
}

const HERE: u32 = u32::MAX;
/// What is on its way onto a side.
struct Loading {
    track: Track,
    id: u64,
    over: Arc<AtomicBool>,
    /// Play was pressed meanwhile.
    play: bool,
    /// How much of it has come, in thousandths; `HERE` once it is all here.
    part: Arc<AtomicU32>,
    /// What was shown of that last.
    seen: u32,
    thread: Option<JoinHandle<()>>,
}
#[derive(Default)]
struct Half {
    track: Option<Track>,
    song: Option<Box<Loaded>>,
    loading: Option<Loading>,
}
impl Half {
    fn beats(&self) -> Option<&Beats> {
        self.song.as_ref()?.sound.beats.as_ref()
    }
    fn bpm(&self) -> f64 {
        self.song.as_ref().map_or(0., |s| s.sound.bpm)
    }
}
/// Another output, for the listener alone.
struct Ahead {
    card: Card,
    _bus: Bus,
    gone: Arc<AtomicBool>,
}
impl Drop for Ahead {
    fn drop(&mut self) {
        self.gone.store(true, Release);
    }
}
struct Owner {
    notes: Arc<Notes>,
    /// The ordinary player stays quiet for as long as this is here.
    _lent: Arc<Lent>,
    device: String,
    open: Opener,
    fetch: Option<Fetch>,
    state: Arc<Mutex<State>>,
    own: mpsc::Sender<Message>,
    table: Arc<Mutex<Table>>,
    acts: mpsc::Sender<Act>,
    shown: Arc<Shown>,
    rate: u32,
    out: Option<(Card, Bus, Arc<AtomicBool>)>,
    ahead: Option<Ahead>,
    ear: f32,
    halves: [Half; 2],
    /// Songs the table may still hold: they are let go of here, not where the sound is made.
    kept: Vec<Arc<dyn Any + Send + Sync>>,
    old: Vec<JoinHandle<()>>,
    count: u64,
    /// What is said now and since when, what waits to be said, and whether it has served.
    said: Option<String>,
    since: Instant,
    words: VecDeque<String>,
    done: bool,
    plan: String,
    planned: Instant,
    /// What the table was like at the last look, how many blocks it had made, and since when
    /// it has not made another.
    was: ([bool; 2], [bool; 2], bool),
    blocks: (u64, Instant),
    changed: bool,
}
impl Owner {
    fn new(notes: Arc<Notes>, lent: Arc<Lent>, device: String, volume: f32, mut open: Opener, fetch: Option<Fetch>, state: Arc<Mutex<State>>, own: mpsc::Sender<Message>) -> Result<Self> {
        let card = open(&device)?;
        // Beyond this nobody hears the difference, and it costs twice as much.
        let rate = if card.rate > 100_000 { card.rate / card.rate.div_ceil(100_000) } else { card.rate.max(8_000) };
        let (table, acts, shown) = Table::new(rate);
        let mut owner = Self {
            notes,
            _lent: lent,
            device,
            open,
            fetch,
            state,
            own,
            table: Arc::new(Mutex::new(table)),
            acts,
            shown,
            rate,
            out: None,
            ahead: None,
            // As loud as the music was when the decks were opened, and not so quiet that one
            // would think it does not work.
            ear: volume.clamp(0.3, 1.),
            halves: Default::default(),
            kept: Vec::new(),
            old: Vec::new(),
            count: 0,
            said: None,
            since: Instant::now(),
            words: VecDeque::new(),
            done: false,
            plan: String::new(),
            planned: Instant::now(),
            was: Default::default(),
            blocks: (0, Instant::now()),
            changed: true,
        };
        owner.act(Act::Volume(perceived(volume)));
        owner.act(Act::Ear(perceived(owner.ear)));
        owner.play_on(card);
        owner.publish();
        Ok(owner)
    }
    fn play_on(&mut self, card: Card) {
        let bus = Bus::new(&card.mixer, const { std::num::NonZero::new(2).unwrap() }, std::num::NonZero::new(self.rate).unwrap_or(const { std::num::NonZero::new(48_000).unwrap() }));
        let (feed, gone) = Feed::new(self.table.clone(), self.rate);
        bus.mixer().add(feed);
        self.out = Some((card, bus, gone));
        self.blocks = (self.shown.blocks.load(Acquire), Instant::now());
        self.guard();
    }
    fn act(&self, act: Act) {
        let _ = self.acts.send(act);
    }
    fn say(&mut self, what: impl Into<String>) {
        let what = what.into();
        // A knob that is turned where nothing can be done says so once.
        if self.words.back() != Some(&what) && self.words.len() < 4 {
            self.words.push_back(what);
        }
        self.done = true;
        self.speak();
    }
    /// The limiter looks while two songs may come together, or something was turned up.
    fn guard(&self) {
        if let Some((_, bus, _)) = &self.out {
            let up = (0..2).any(|i| self.shown.bands(i).iter().any(|b| *b > 0.));
            bus.guard(up || (0..2).all(|i| self.halves[i].song.is_some()));
        }
    }
    /// Whoever looks thirty times a second sees everything that is said, and the pause between
    /// two of them.
    fn speak(&mut self) {
        const SEEN: Duration = Duration::from_millis(150);
        if self.said.is_some() {
            if self.done && self.since.elapsed() >= SEEN {
                (self.said, self.since, self.changed) = (None, Instant::now(), true);
            }
        } else if self.since.elapsed() >= SEEN
            && let Some(next) = self.words.pop_front()
        {
            (self.said, self.since, self.changed) = (Some(next), Instant::now(), true);
            self.done = !self.words.is_empty();
        }
    }
    fn run(&mut self, messages: &mpsc::Receiver<Message>) {
        loop {
            match messages.recv_timeout(Duration::from_millis(30)) {
                Ok(Message::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(Message::Do(what)) => {
                    // Turning the volume answers nothing.
                    self.done |= !matches!(what, Do::Volume(_) | Do::AheadVolume(_));
                    if let Err(e) = self.take(what) {
                        self.say(crate::outside::said(&e));
                    }
                }
                Ok(Message::Loaded(i, id, result)) => self.loaded(i, id, result),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            self.look();
        }
        self.close();
    }
    fn close(&mut self) {
        for h in &mut self.halves {
            if let Some(l) = h.loading.take() {
                l.over.store(true, Relaxed);
                self.old.extend(l.thread);
            }
        }
        self.ahead = None;
        if let Some((card, bus, gone)) = self.out.take() {
            // A moment for the last sound to go: cut off, it would crack.
            self.act(Act::Run(0, false));
            self.act(Act::Run(1, false));
            if self.shown.running(0) || self.shown.running(1) {
                std::thread::sleep(Duration::from_millis(60));
            }
            gone.store(true, Release);
            drop(bus);
            drop(card);
        }
        for t in self.old.drain(..) {
            wait(t, Duration::from_millis(1500));
        }
    }
    /// What has happened by itself since the last look.
    fn look(&mut self) {
        self.watch();
        self.speak();
        for l in self.halves.iter_mut().filter_map(|h| h.loading.as_mut()) {
            let part = l.part.load(Relaxed);
            self.changed |= part != l.seen;
            l.seen = part;
        }
        if self.out.is_none() {
            self.table.lock().unwrap_or_else(|p| p.into_inner()).still();
        }
        let events = self.shown.events.swap(0, Acquire);
        if events & APART != 0 {
            self.say("The tempos have gone too far apart to stay in step.");
        }
        self.changed |= events & ENDED != 0;
        let now = ([0, 1].map(|i| self.shown.running(i)), [0, 1].map(|i| self.shown.step(i)), self.shown.mixing().is_some());
        if now != self.was {
            self.was = now;
            self.changed = true;
        }
        self.guard();
        self.kept.retain(|s| Arc::strong_count(s) > 1);
        self.old.retain(|t| !t.is_finished());
        if self.shown.mixing().is_none() && (self.changed || self.planned.elapsed() > Duration::from_secs(1)) {
            self.planned = Instant::now();
            let words = self.mix_from().and_then(|from| self.plan(from)).map(|(_, words)| words).unwrap_or_default();
            if words != self.plan {
                self.plan = words;
                self.changed = true;
            }
        }
        if self.changed {
            self.publish();
        }
    }
    /// An output that was unplugged, or that has stopped taking sound without a word.
    fn watch(&mut self) {
        let blocks = self.shown.blocks.load(Acquire);
        if blocks != self.blocks.0 {
            self.blocks = (blocks, Instant::now());
        }
        // One that is far away takes a while to begin.
        let patience = Duration::from_millis(if self.blocks.0 == 0 { 8000 } else { 2000 });
        if self.out.as_ref().is_some_and(|(card, ..)| card.gone.load(Acquire) || self.blocks.1.elapsed() > patience)
            && let Some((card, bus, gone)) = self.out.take()
        {
            gone.store(true, Release);
            let name = short(&card.name).to_owned();
            drop(bus);
            // Closing one that hangs may hang as well.
            drop(card);
            self.say(format!("{name} has gone. The decks are paused."));
        }
        if self.ahead.as_ref().is_some_and(|a| a.card.gone.load(Acquire))
            && let Some(a) = self.ahead.take()
        {
            self.act(Act::Tap(None));
            self.say(format!("{} has gone. Listening ahead is off.", short(&a.card.name)));
        }
    }
    fn publish(&mut self) {
        self.changed = false;
        let decks = self.halves.each_ref().map(|h| match (&h.loading, &h.song) {
            (Some(l), _) => Deck { track: Some(l.track.clone()), loading: true, fetching: (l.seen != HERE).then_some(l.seen as f32 / 1000.), length: l.track.duration as f32, ..Deck::default() },
            (None, Some(s)) => Deck {
                track: h.track.clone(),
                length: s.sound.seconds() as f32,
                own_bpm: s.sound.bpm as f32,
                key: s.heard.as_ref().and_then(|a| a.key).map(|k| k.code()).unwrap_or_default(),
                ring: s.ring.clone(),
                wave: s.wave.clone(),
                bars: s.bars.clone(),
                marks: s.marks.clone(),
                ..Deck::default()
            },
            _ => Deck::default(),
        });
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let version = state.version + 1;
        *state = State { decks, ahead: self.ahead.as_ref().map(|a| a.card.name.clone()), ahead_volume: self.ear, plan: self.plan.clone(), said: self.said.clone(), version, ..State::default() };
    }

    fn take(&mut self, what: Do) -> Result<()> {
        let clean = |v: f32, from: f32, to: f32| if v.is_nan() { None } else { Some(v.clamp(from, to)) };
        match what {
            Do::Load(side, track) => self.load(side as usize, *track)?,
            Do::Off(side) => self.off(side as usize),
            Do::Play(side) => {
                let i = side as usize;
                if let Some(l) = &mut self.halves[i].loading {
                    l.play = true;
                    return Ok(());
                }
                self.song(i)?;
                self.sound()?;
                self.act(Act::Run(i, true));
            }
            Do::Pause(side) => {
                if let Some(l) = &mut self.halves[side as usize].loading {
                    l.play = false;
                }
                self.act(Act::Run(side as usize, false));
            }
            Do::Seek(side, to) => {
                self.song(side as usize)?;
                if let Some(to) = clean(to, 0., 1e6) {
                    self.act(Act::Jump(side as usize, f64::from(to)));
                }
            }
            Do::Band(side, band, v) => {
                if let Some(v) = clean(v, -1., 1.) {
                    self.act(Act::Band(side as usize, band as usize, v));
                }
            }
            Do::Fade(v) => {
                if let Some(v) = clean(v, -1., 1.) {
                    self.act(Act::Fade(v));
                }
            }
            Do::Cue(side, n) => {
                if let Some(m) = self.song(side as usize)?.marks.get(n) {
                    self.act(Act::Jump(side as usize, f64::from((m.at - LEAD).max(0.))));
                }
            }
            Do::Mark(side) => self.mark(side as usize)?,
            Do::Unmark(side, n) => {
                let i = side as usize;
                let Some(m) = self.song(i)?.marks.get(n) else { return Ok(()) };
                anyhow::ensure!(m.own, "{} was found in the song and stays.", m.name);
                self.keep_marks(i, |marks| drop(marks.remove(n)))?;
            }
            Do::Step(side, false) => self.act(Act::Step(side as usize, false)),
            Do::Step(side, true) => {
                let i = side as usize;
                self.song(i)?;
                anyhow::ensure!(self.halves[1 - i].song.is_some() && self.halves[1 - i].loading.is_none(), "Load a song on the other side first.");
                for h in [&self.halves[i], &self.halves[1 - i]] {
                    anyhow::ensure!(h.beats().is_some(), "{} has no steady beat, so it can't go in step.", h.track.as_ref().map_or("This song", |t| t.title.as_str()));
                }
                anyhow::ensure!(self.near(i), "The tempos are too far apart to go in step.");
                self.act(Act::Step(i, true));
            }
            Do::Tempo(side, v) => {
                self.song(side as usize)?;
                if let Some(v) = clean(v, 0.92, 1.08) {
                    let v = if (v - 1.).abs() < 5e-4 { 1. } else { f64::from(v) };
                    self.act(Act::Tempo(side as usize, v));
                }
            }
            Do::Mix => {
                if self.shown.mixing().is_some() {
                    self.act(Act::Stay);
                    return Ok(());
                }
                anyhow::ensure!((0..2).any(|i| self.shown.running(i)), "Play a song first.");
                let from = self.mix_from().context("Load a song on the other side first.")?;
                let (plan, words) = self.plan(from).context("Load a song on the other side first.")?;
                self.plan = words;
                self.changed = true;
                self.act(Act::Mix(plan));
            }
            Do::Volume(v) => {
                if let Some(v) = clean(v, 0., 1.) {
                    self.act(Act::Volume(perceived(v)));
                }
            }
            Do::AheadVolume(v) => {
                if let Some(v) = clean(v, 0., 1.) {
                    self.changed |= self.ear != v;
                    self.ear = v;
                    self.act(Act::Ear(perceived(v)));
                }
            }
            Do::Ahead(None) => {
                self.act(Act::Tap(None));
                self.changed |= self.ahead.take().is_some();
            }
            Do::Ahead(Some(name)) => self.listen(name)?,
        }
        Ok(())
    }
    fn song(&self, i: usize) -> Result<&Loaded> {
        let h = &self.halves[i];
        anyhow::ensure!(h.loading.is_none(), "The song is still being loaded.");
        h.song.as_deref().context("Load a song first.")
    }
    /// An output that has gone is opened again when somebody wants to hear something.
    fn sound(&mut self) -> Result<()> {
        if self.out.is_none() {
            let card = (self.open)(&self.device)?;
            self.play_on(card);
        }
        Ok(())
    }
    fn listen(&mut self, name: String) -> Result<()> {
        if self.ahead.as_ref().is_some_and(|a| a.card.name == name) {
            return Ok(());
        }
        anyhow::ensure!(self.out.as_ref().is_none_or(|(c, ..)| c.name != name), "The decks play on {} already. Choose another output to listen ahead.", short(&name));
        self.act(Act::Tap(None));
        self.changed |= self.ahead.take().is_some();
        let card = (self.open)(&name).with_context(|| format!("{} does not open.", short(&name)))?;
        let ring = Ring::new();
        self.kept.push(ring.clone());
        let bus = Bus::new(&card.mixer, const { std::num::NonZero::new(2).unwrap() }, std::num::NonZero::new(self.rate).context("rate")?);
        bus.guard(true);
        let (listener, gone) = Listener::new(ring.clone(), self.rate);
        bus.mixer().add(listener);
        self.act(Act::Tap(Some(ring)));
        self.ahead = Some(Ahead { card, _bus: bus, gone });
        self.changed = true;
        Ok(())
    }

    fn load(&mut self, i: usize, track: Track) -> Result<()> {
        // What was taken off a moment ago may still be said to play: the output has not heard of it yet.
        anyhow::ensure!(self.halves[i].song.is_none() || !self.shown.running(i), "Pause this side before you load another song on it.");
        let path = self.notes.file(&track);
        let fetch = match Decks::can(&track, &self.notes) {
            Can::Now => None,
            Can::Fetched => Some(self.fetch.clone().context("This song isn't on this computer, and Rillune is offline.")?),
            Can::Not(why) => anyhow::bail!(why),
        };
        self.let_be(i);
        self.count += 1;
        let (id, over, part) = (self.count, Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(if fetch.is_some() { 0 } else { HERE })));
        let (notes, rate, send, t, stop, come) = (self.notes.clone(), self.rate, self.own.clone(), track.clone(), over.clone(), part.clone());
        let thread = std::thread::Builder::new().name("rillune-deck-load".into()).spawn(move || {
            let done = crate::outside::guarded(&format!("{} can't be read. The file may be damaged.", t.title), || {
                let path = match (path, fetch) {
                    (_, Some(fetch)) => fetch(&t, &|| stop.load(Relaxed), &mut |have, all| {
                        // The last of it is said when it is there: until then it is not all of it.
                        come.store(if all > 0 { (have.saturating_mul(1000) / all).min(999) as u32 } else { 0 }, Relaxed);
                    })
                    .with_context(|| format!("{} did not load", t.title))?,
                    (Some(path), None) => path,
                    (None, None) => anyhow::bail!("The file of this song isn't there anymore."),
                };
                come.store(HERE, Relaxed);
                load(&t, &path, &notes, rate, &|| stop.load(Relaxed))
            });
            let _ = send.send(Message::Loaded(i, id, done.map(Box::new).map_err(|e| crate::outside::said(&e))));
        })?;
        let seen = part.load(Relaxed);
        self.halves[i].loading = Some(Loading { track, id, over, play: false, part, seen, thread: Some(thread) });
        self.changed = true;
        Ok(())
    }
    /// What is on its way to a side is not wanted any more. Whether anything was.
    fn let_be(&mut self, i: usize) -> bool {
        let Some(l) = self.halves[i].loading.take() else { return false };
        l.over.store(true, Relaxed);
        self.old.extend(l.thread);
        self.changed = true;
        true
    }
    fn off(&mut self, i: usize) {
        if self.let_be(i) || self.halves[i].song.is_none() {
            return;
        }
        // It fades out in a moment; the table then lets go of its tempo and of being in step.
        self.act(Act::Put(i, None, 0.));
        if let Some(song) = self.halves[i].song.take() {
            self.kept.push(song.sound);
        }
        self.halves[i].track = None;
        self.changed = true;
    }
    fn loaded(&mut self, i: usize, id: u64, result: Result<Box<Loaded>, String>) {
        let Some(l) = self.halves[i].loading.take_if(|l| l.id == id) else { return };
        self.old.extend(l.thread);
        self.changed = true;
        match result {
            Ok(song) => {
                self.kept.push(song.sound.clone());
                let puts = self.shown.puts.load(Acquire);
                self.act(Act::Put(i, Some(song.sound.clone()), song.first));
                // It is shown once it is there, or it would stand at another song's place first.
                let from = Instant::now();
                while self.out.is_some() && self.shown.puts.load(Acquire) == puts && from.elapsed() < Duration::from_millis(100) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                (self.halves[i].song, self.halves[i].track) = (Some(song), Some(l.track));
                if l.play {
                    match self.sound() {
                        Ok(()) => self.act(Act::Run(i, true)),
                        Err(e) => self.say(crate::outside::said(&e)),
                    }
                }
            }
            Err(e) => self.say(e),
        }
    }
    fn mark(&mut self, i: usize) -> Result<()> {
        let place = self.shown.place(i);
        let song = self.song(i)?;
        let at = song.sound.beats.as_ref().map_or(place, |b| b.nearest(place)).clamp(0., song.sound.seconds()) as f32;
        anyhow::ensure!(!song.marks.iter().any(|m| m.own && (m.at - at).abs() < 0.05), "There is a mark here already.");
        anyhow::ensure!(song.marks.iter().filter(|m| m.own).count() < MARKS, "This song has {MARKS} marks of yours already. Take one away first.");
        self.keep_marks(i, |marks| {
            let place = marks.iter().position(|m| m.own && m.at > at).unwrap_or(marks.len());
            marks.insert(place, own(at));
        })
    }
    fn keep_marks(&mut self, i: usize, change: impl FnOnce(&mut Vec<Mark>)) -> Result<()> {
        let (Some(song), Some(track)) = (&mut self.halves[i].song, &self.halves[i].track) else { return Ok(()) };
        change(&mut song.marks);
        self.changed = true;
        let marks = song.marks.clone();
        let own: Vec<f32> = marks.iter().filter(|m| m.own).map(|m| m.at).collect();
        self.notes.set_marks(&track.id, &own).context("The mark is set, but could not be kept for another day.")?;
        // The same song may lie on the other side.
        let same = self.halves[1 - i].track.as_ref().is_some_and(|t| t.id == track.id);
        if same && let Some(other) = &mut self.halves[1 - i].song {
            other.marks = marks;
        }
        Ok(())
    }
    /// Whether this side can take the other's tempo.
    fn near(&self, i: usize) -> bool {
        let (own, leads) = (self.halves[i].bpm(), self.halves[1 - i].bpm() * f64::from(self.shown.rate(1 - i)));
        own > 0. && leads > 0. && (REACH[0]..=REACH[1]).contains(&(leads * fold(leads, own) / own))
    }
    /// The side that is heard, when there is another to go to.
    fn mix_from(&self) -> Option<usize> {
        if !self.halves.iter().all(|h| h.song.is_some() && h.loading.is_none()) {
            return None;
        }
        let left = self.shown.fade() <= 0.;
        Some(match [self.shown.running(0), self.shown.running(1)] {
            [true, false] => 0,
            [false, true] => 1,
            _ => usize::from(!left),
        })
    }
    /// How one side goes over into the other from here on, and in words.
    fn plan(&self, from: usize) -> Option<(Plan, String)> {
        let to = 1 - from;
        let (old, new) = (self.halves[from].song.as_ref()?, self.halves[to].song.as_ref()?);
        let seconds = old.sound.seconds();
        let place = self.shown.place(from);
        let ids = (&self.halves[from].track.as_ref()?.id, &self.halves[to].track.as_ref()?.id);
        let around = Around { from: (place + 0.3) as f32, now: true, even: true, ..Around::default() };
        let mut t = match (&old.heard, &new.heard) {
            (Some(a), Some(b)) => {
                let t = match self.notes.by_hand(ids.0, ids.1) {
                    // Set for the end of the song, and wanted now.
                    Some(set) => plan::plan_by_hand(a, b, &ByHand { leave: around.from, ..set }, &around),
                    None => plan::plan(a, b, &around),
                };
                if t.join { plan::fade(a, b, &around, Why::NoTime) } else { t }
            }
            // Nobody knows anything of one of them.
            _ => Transition { join: false, style: Style::Blend, leave: around.from, enter: new.first as f32, seconds: 3., ..Transition::join(Why::BeatUnsure) },
        };
        let left = (seconds - place) as f32;
        if t.join || left < 1. {
            t = Transition { join: false, style: Style::Cut, leave: place as f32, enter: new.first as f32, seconds: 0.03, beats: 0, ..t };
        }
        // An echo is not left here: what it had is a fade as long.
        if t.style == Style::EchoOut {
            t.style = Style::Blend;
        }
        let beats = (self.halves[from].beats(), self.halves[to].beats());
        if !self.near(to) || beats.0.is_none() || beats.1.is_none() {
            t.beats = 0;
        } else if self.shown.step(0) || self.shown.step(1) {
            // They run together already: from the next bar on.
            if let Some(b) = beats.0 && self.shown.running(to) && t.style != Style::Cut {
                let bar = (b.phase(place + 0.3) / 4.).ceil() * 4.;
                let room = (b.phase(seconds) - bar) as i32;
                t.beats = if t.beats > 0 && i32::from(t.beats) <= room { t.beats } else { [16u16, 8, 4].into_iter().find(|n| i32::from(*n) <= room).unwrap_or(0) };
                t.leave = b.time(bar) as f32;
                t.style = if t.beats >= 16 { Style::BassSwap } else { Style::Blend };
            }
        }
        if t.beats == 0 {
            t.style = if t.style == Style::Cut { Style::Cut } else { Style::Blend };
            t.seconds = t.seconds.min((left - 0.4).max(0.03));
        }
        let words = match (t.style, t.beats) {
            (Style::Cut, 0) => "Cut".into(),
            (Style::Cut, _) => "Cut on the beat".into(),
            (style, 0) => format!("{:.0} seconds, {}", t.seconds.max(1.), style.name().to_lowercase()),
            (style, n) => format!("{n} beats, {}", style.name().to_lowercase()),
        };
        Some((Plan { to, leave: f64::from(t.leave), enter: f64::from(t.enter), seconds: f64::from(t.seconds), beats: t.beats, style: t.style }, words))
    }
}

#[cfg(test)]
#[path = "decks_tests.rs"]
mod tests;
