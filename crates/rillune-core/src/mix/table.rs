//! The sound of the two free decks: both songs, their tempo, their bands, the fader and the
//! mix that runs by itself, block by block. Both are made here together, so that each always
//! knows on which beat the other one is. Nothing here opens an output, reads a file or waits.

use super::{
    analyse::{Analysis, Kind},
    plan::Style,
};
use rodio::Source;
use std::{
    f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}},
        mpsc,
    },
    time::Duration,
};

/// Frames made at once: everything that is asked for happens at the next of them.
pub(super) const BLOCK: usize = 256;
/// How far from its own tempo a song is taken to stay in step with the other.
pub(super) const REACH: [f64; 2] = [0.86, 1.16];
/// A song comes in this fast, in seconds, so that a drum keeps its attack, and goes this fast.
const IN: f64 = 0.004;
const OUT: f64 = 0.014;
/// Between the song itself and its stretched sound.
const OVER: f64 = 0.02;
/// Where the bass ends and where the high notes begin.
const EDGES: [f64; 2] = [250., 2_500.];
/// So much is over full scale in a decoded song before it is cut off.
const ROOM: f32 = 1.5;
/// The limiter behind this hands everything on so much later.
const LATER: f64 = 0.005;

/// A whole song in memory, stereo, at the rate of the output.
pub(super) struct Sound {
    pub samples: Vec<i16>,
    pub rate: u32,
    pub beats: Option<Beats>,
    pub bpm: f64,
}
impl Sound {
    pub fn pack(v: f32) -> i16 {
        (v * (32_767. / ROOM)).round() as i16
    }
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }
    /// From a frame on, with silence before the song and after it.
    fn read(&self, from: i64, out: &mut [f32]) {
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            let at = from + i as i64;
            let there = usize::try_from(at).ok().and_then(|at| self.samples.get(at * 2..at * 2 + 2));
            (f[0], f[1]) = there.map_or((0., 0.), |s| (f32::from(s[0]) * (ROOM / 32_767.), f32::from(s[1]) * (ROOM / 32_767.)));
        }
    }
}

/// The beats of a song as an even line: a beat that was heard a little beside its place does
/// not pull at the other song.
pub(super) struct Beats {
    at: Vec<f64>,
    /// The first that begins a bar.
    bar: usize,
}
impl Beats {
    pub fn of(a: &Analysis) -> Option<Self> {
        if a.kind != Kind::Beat || a.beats.len() < 16 || a.bpm < 30. {
            return None;
        }
        let heard: Vec<f64> = a.beats.iter().map(|b| f64::from(b.at)).collect();
        const EACH: usize = 12;
        let line = |i: usize, keep: &dyn Fn(usize) -> bool| {
            let (from, to) = (i.saturating_sub(EACH), (i + EACH + 1).min(heard.len()));
            let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64);
            for j in (from..to).filter(|j| keep(*j)) {
                let x = j as f64 - i as f64;
                let w = 1. - x.abs() / (EACH + 1) as f64;
                let y = heard[j] - heard[i];
                (n, sx, sy, sxx, sxy) = (n + w, sx + w * x, sy + w * y, sxx + w * x * x, sxy + w * x * y);
            }
            let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx).max(1e-9);
            (heard[i] + (sy - slope * sx) / n.max(1e-9), slope)
        };
        let mut at: Vec<f64> = (0..heard.len())
            .map(|i| {
                let (here, step) = line(i, &|_| true);
                let near = |j: usize| (heard[j] - here - step * (j as f64 - i as f64)).abs() < 0.02;
                let left = (i.saturating_sub(EACH)..(i + EACH + 1).min(heard.len())).filter(|j| near(*j)).count();
                if left >= EACH { line(i, &near).0 } else { here }
            })
            .collect();
        for i in 1..at.len() {
            at[i] = at[i].max(at[i - 1] + 0.1);
        }
        Some(Self { at, bar: a.bar as usize % 4 })
    }
    /// From one beat to the next, around a moment.
    pub fn period(&self, t: f64) -> f64 {
        let i = self.at.partition_point(|b| *b <= t);
        let a = i.saturating_sub(5).min(self.at.len() - 9);
        (self.at[a + 8] - self.at[a]) / 8.
    }
    /// How many beats after the first one that begins a bar a moment is.
    pub fn phase(&self, t: f64) -> f64 {
        let last = self.at.len() - 1;
        let at = if t < self.at[0] {
            (t - self.at[0]) / self.period(t)
        } else if t >= self.at[last] {
            last as f64 + (t - self.at[last]) / self.period(t)
        } else {
            let i = self.at.partition_point(|b| *b <= t) - 1;
            i as f64 + (t - self.at[i]) / (self.at[i + 1] - self.at[i])
        };
        at - self.bar as f64
    }
    /// When so many beats after it are.
    pub fn time(&self, phase: f64) -> f64 {
        let (x, last) = (phase + self.bar as f64, self.at.len() - 1);
        if x < 0. {
            self.at[0] + x * self.period(0.)
        } else if x >= last as f64 {
            self.at[last] + (x - last as f64) * self.period(self.at[last])
        } else {
            let i = x as usize;
            self.at[i] + (x - i as f64) * (self.at[i + 1] - self.at[i])
        }
    }
    pub fn nearest(&self, t: f64) -> f64 {
        self.time(self.phase(t).round())
    }
}
/// How many beats of a song go with one of the other's: half or double the tempo is the same
/// beat to dance to.
pub(super) fn fold(leads: f64, own: f64) -> f64 {
    let gap = |k: &f64| (leads * k / own.max(1e-6)).max(1e-6).ln().abs();
    [1., 2., 0.5].into_iter().min_by(|a, b| gap(a).total_cmp(&gap(b))).unwrap_or(1.)
}

/// What one mix does by itself.
#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub to: usize,
    /// Where the old song begins to go, and where the new one comes in at that moment.
    pub leave: f64,
    pub enter: f64,
    pub seconds: f64,
    /// None when they are not in step.
    pub beats: u16,
    pub style: Style,
}
struct Mixing {
    plan: Plan,
    begun: bool,
    /// The place of the fader and the beat of the old song as it began, and how much of it is
    /// over when no beat counts it.
    fade: f32,
    beat: f64,
    time: f64,
    /// Where the listener has the bass of both.
    bass: [f32; 2],
}

pub(super) enum Act {
    Put(usize, Option<Arc<Sound>>, f64),
    Run(usize, bool),
    Jump(usize, f64),
    Band(usize, usize, f32),
    Fade(f32),
    Step(usize, bool),
    Tempo(usize, f64),
    Mix(Plan),
    Stay,
    Tap(Option<Arc<Ring>>),
    /// The gain of what everybody hears, and of what is heard ahead.
    Volume(f32),
    Ear(f32),
}
/// The tempos have gone too far apart, a song is over, a mix is done.
pub(super) const APART: u32 = 1;
pub(super) const ENDED: u32 = 2;
pub(super) const MIXED: u32 = 4;

/// What is heard now, for whoever draws it.
#[derive(Default)]
pub(super) struct Shown {
    place: [AtomicU64; 2],
    beat: [AtomicU32; 2],
    rate: [AtomicU32; 2],
    bands: [[AtomicU32; 3]; 2],
    running: [AtomicBool; 2],
    step: [AtomicBool; 2],
    fade: AtomicU32,
    /// Below nothing when none runs.
    mixing: AtomicU32,
    pub blocks: AtomicU64,
    /// How many songs have been put on a side: everything else here is about them.
    pub puts: AtomicU32,
    pub events: AtomicU32,
}
impl Shown {
    fn get(v: &AtomicU32) -> f32 {
        f32::from_bits(v.load(Relaxed))
    }
    /// Seconds into the song.
    pub fn place(&self, i: usize) -> f64 {
        f64::from_bits(self.place[i].load(Relaxed))
    }
    pub fn beat(&self, i: usize) -> f32 {
        Self::get(&self.beat[i])
    }
    pub fn rate(&self, i: usize) -> f32 {
        Self::get(&self.rate[i])
    }
    pub fn bands(&self, i: usize) -> [f32; 3] {
        [0, 1, 2].map(|b| Self::get(&self.bands[i][b]))
    }
    pub fn running(&self, i: usize) -> bool {
        self.running[i].load(Relaxed)
    }
    pub fn step(&self, i: usize) -> bool {
        self.step[i].load(Relaxed)
    }
    pub fn fade(&self) -> f32 {
        Self::get(&self.fade)
    }
    pub fn mixing(&self) -> Option<f32> {
        Some(Self::get(&self.mixing)).filter(|x| *x >= 0.)
    }
}

/// A song as it sounds from one place on: itself, or stretched to another tempo.
struct Voice {
    plain: bool,
    next: i64,
    stretch: signalsmith_stretch::Stretch,
    before: i64,
    after: usize,
    /// The next frame the stretcher is to be given, and how much it had at the start of each
    /// block: what is heard is a while behind.
    fed: i64,
    part: f64,
    made: usize,
    given: [i64; Voice::KEEP],
    input: Vec<f32>,
}
impl Voice {
    const KEEP: usize = 128;
    fn new(rate: u32) -> Self {
        let stretch = if cfg!(any(target_os = "android", target_os = "ios")) {
            signalsmith_stretch::Stretch::preset_cheaper(2, rate)
        } else {
            signalsmith_stretch::Stretch::preset_default(2, rate)
        };
        let (before, after) = (stretch.input_latency(), stretch.output_latency());
        Self { plain: true, next: 0, stretch, before: before as i64, after, fed: 0, part: 0., made: 0, given: [0; Self::KEEP], input: vec![0.; (before + after) * 4] }
    }
    /// The next frame it gives is the one at this place.
    fn start(&mut self, song: &Sound, place: f64, rate: f64, plain: bool) {
        self.plain = plain;
        if plain {
            self.next = place.round() as i64;
            return;
        }
        let blocks = self.after.div_ceil(BLOCK);
        let early = (blocks * BLOCK - self.after) as f64;
        self.fed = (place + self.before as f64 - early * rate).round() as i64;
        (self.part, self.made) = (0., 0);
        self.given[0] = self.fed;
        self.stretch.reset();
        song.read(self.fed - (self.input.len() / 2) as i64, &mut self.input);
        self.stretch.seek(&self.input, rate);
        // The first it gives is from before this place.
        let mut away = [0.; BLOCK * 2];
        for _ in 0..blocks {
            self.render(song, rate, &mut away);
        }
    }
    /// The place in the song of the next frame it gives.
    fn place(&self) -> f64 {
        if self.plain {
            return self.next as f64;
        }
        let at = self.made as f64 - self.after as f64;
        let i = (at / BLOCK as f64).floor();
        if i < 0. {
            return self.given[0] as f64 - self.before as f64;
        }
        let (a, b) = (self.given[i as usize % Self::KEEP] as f64, self.given[(i as usize + 1) % Self::KEEP] as f64);
        a + (b - a) * (at / BLOCK as f64 - i) - self.before as f64
    }
    fn render(&mut self, song: &Sound, rate: f64, out: &mut [f32; BLOCK * 2]) {
        if self.plain {
            song.read(self.next, out);
            self.next += BLOCK as i64;
            return;
        }
        let want = self.part + BLOCK as f64 * rate;
        let n = (want as usize).min(self.input.len() / 2);
        self.part = want - n as f64;
        song.read(self.fed, &mut self.input[..n * 2]);
        self.stretch.process(&self.input[..n * 2], &mut out[..]);
        self.fed += n as i64;
        self.made += BLOCK;
        self.given[self.made / BLOCK % Self::KEEP] = self.fed;
    }
}

/// One filter of the second order for both channels at once.
#[derive(Clone, Copy)]
struct Second {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}
impl Second {
    /// `kind` 0 lets the low through, 1 the high, 2 everything, turned as the two together do.
    fn new(rate: f64, hz: f64, q: f64, kind: u8) -> Self {
        let (sin, cos) = (TAU * hz / rate).sin_cos();
        let alpha = sin / (2. * q);
        let n = 1. + alpha;
        let b = match kind {
            0 => [(1. - cos) / 2., 1. - cos, (1. - cos) / 2.],
            1 => [(1. + cos) / 2., -(1. + cos), (1. + cos) / 2.],
            _ => [1. - alpha, -2. * cos, 1. + alpha],
        };
        Self { b: b.map(|v| v / n), a: [-2. * cos / n, (1. - alpha) / n], z: [[0.; 2]; 2] }
    }
    #[inline(always)]
    fn push(&mut self, x: [f64; 2]) -> [f64; 2] {
        let mut y = [0.; 2];
        for c in 0..2 {
            y[c] = self.b[0] * x[c] + self.z[0][c];
            self.z[0][c] = self.b[1] * x[c] - self.a[0] * y[c] + self.z[1][c];
            self.z[1][c] = self.b[2] * x[c] - self.a[1] * y[c];
        }
        y
    }
}
/// The sound in three bands that fall off by 48 dB an octave and are, put back together, as
/// loud as before at every frequency.
struct Bands {
    low: [Second; 4],
    turn: [Second; 2],
    above: [Second; 4],
    middle: [Second; 4],
    high: [Second; 4],
}
impl Bands {
    fn new(rate: f64) -> Self {
        // Two Butterworth filters of the fourth order, one after the other.
        const Q: [f64; 2] = [0.541_196_1, 1.306_563];
        let four = |hz, kind| [0, 1, 0, 1].map(|i| Second::new(rate, hz, Q[i], kind));
        Self { low: four(EDGES[0], 0), turn: Q.map(|q| Second::new(rate, EDGES[1], q, 2)), above: four(EDGES[0], 1), middle: four(EDGES[1], 0), high: four(EDGES[1], 1) }
    }
    fn clear(&mut self) {
        let Self { low, turn, above, middle, high } = self;
        for f in low.iter_mut().chain(turn).chain(above).chain(middle).chain(high) {
            f.z = [[0.; 2]; 2];
        }
    }
    /// High, middle and bass, as the knobs stand from left to right.
    #[inline(always)]
    fn split(&mut self, x: [f64; 2]) -> [[f64; 2]; 3] {
        let through = |f: &mut [Second], x: [f64; 2]| f.iter_mut().fold(x, |x, f| f.push(x));
        let low = through(&mut self.low, x);
        let above = through(&mut self.above, x);
        [through(&mut self.high, above), through(&mut self.middle, above), through(&mut self.turn, low)]
    }
}
/// What a knob does: nothing is left at -1, 1 is 6 dB more.
pub(super) fn knob(v: f32) -> f32 {
    if v <= 0. { (1. + v).max(0.).powi(2) } else { 10f32.powf(v.min(1.) * 6. / 20.) }
}

struct Half {
    song: Option<Arc<Sound>>,
    voices: [Voice; 2],
    /// Which of the two is on, whether any is, and how far it has taken over from the other:
    /// frames, and whether both are at the same place of the song.
    now: usize,
    on: bool,
    over: Option<(usize, bool)>,
    /// Where it stands while nothing sounds, in frames.
    place: f64,
    running: bool,
    gain: f64,
    /// The tempo the listener set, the one it is on its way to, and the one it has now with
    /// what keeps it on the other's beat.
    tempo: f64,
    aim: f64,
    rate: f64,
    step: bool,
    fold: f64,
    jump: Option<f64>,
    bands: [f32; 3],
    heard: [f32; 3],
    split: Bands,
    wet: f32,
    /// Blocks since the bands, or the tempo, were last anything but as they are.
    calm: u32,
    even: u32,
    /// Blocks since it last gave a sound, and where its bass goes once it gives none.
    quiet: u32,
    after: Option<f32>,
    out: [f32; BLOCK * 2],
}
impl Half {
    fn new(rate: u32) -> Self {
        Self {
            song: None,
            voices: [Voice::new(rate), Voice::new(rate)],
            now: 0,
            on: false,
            over: None,
            place: 0.,
            running: false,
            gain: 0.,
            tempo: 1.,
            aim: 1.,
            rate: 1.,
            step: false,
            fold: 1.,
            jump: None,
            bands: [0.; 3],
            heard: [1.; 3],
            split: Bands::new(f64::from(rate)),
            wet: 0.,
            calm: 0,
            even: 1000,
            quiet: 1000,
            after: None,
            out: [0.; BLOCK * 2],
        }
    }
    fn place(&self) -> f64 {
        if self.on { self.voices[self.now].place() } else { self.jump.unwrap_or(self.place) }
    }
    fn beats(&self) -> Option<&Beats> {
        self.song.as_ref()?.beats.as_ref()
    }
    /// The bands stand where the knobs do from the next sample on: nobody hears this side.
    fn set_bands(&mut self) {
        self.split.clear();
        self.wet = 1.;
        self.heard = self.bands.map(knob);
    }
    fn bpm(&self) -> f64 {
        self.song.as_ref().map_or(0., |s| s.bpm)
    }
    /// One block of the song, with its bands, before the fader. `low` is the bass by itself
    /// when the mix handles it apart.
    fn render(&mut self, rate: f64, force: bool, low: &mut [f32; BLOCK * 2]) -> bool {
        self.quiet = if self.on { 0 } else { self.quiet.saturating_add(1) };
        // The filters ring on for a moment.
        let silent = self.quiet > 20;
        if silent {
            if let Some(v) = self.after.take() {
                self.bands[2] = v;
            }
            self.wet = 0.;
            self.calm = 1000;
            if self.bands != [0.; 3] || force {
                self.set_bands();
            }
        }
        let Self { song, voices, now, on, over, place, running, gain, jump, split, out, .. } = self;
        out.fill(0.);
        let Some(song) = song.as_ref() else {
            *running = false;
            return false;
        };
        let frames = song.frames() as f64;
        let mut ended = false;
        let even = self.tempo == 1. && !self.step && self.rate == 1.;
        self.even = if even { self.even.saturating_add(1) } else { 0 };
        // The song itself is back once its tempo has been its own for a moment.
        let plain = self.even > 40;
        if !*on {
            if let Some(to) = jump.take() {
                *place = to;
            }
            if *running {
                voices[*now].start(song, *place, self.rate, plain);
                (*on, *over) = (true, None);
            }
        } else if over.is_none() {
            let at = voices[*now].place();
            let (to, same) = match jump.take() {
                Some(to) => (Some(to), false),
                None => ((voices[*now].plain != plain).then_some(at), true),
            };
            if let Some(to) = to {
                *now = 1 - *now;
                voices[*now].start(song, to, self.rate, plain);
                *over = Some((0, same));
            }
        }
        if *on {
            voices[*now].render(song, self.rate, out);
            if let Some((done, same)) = *over {
                let mut old = [0.; BLOCK * 2];
                voices[1 - *now].render(song, self.rate, &mut old);
                for (i, (f, o)) in out.chunks_exact_mut(2).zip(old.chunks_exact(2)).enumerate() {
                    let t = (done + i) as f64 / rate;
                    let (new, old) = if same {
                        let k = smooth(t / OVER);
                        (k, 1. - k)
                    } else {
                        (smooth(t / IN), (smooth(t / OUT) * FRAC_PI_2).cos())
                    };
                    for c in 0..2 {
                        f[c] = f[c] * new as f32 + o[c] * old as f32;
                    }
                }
                *over = ((done + BLOCK) as f64 / rate < OVER).then_some((done + BLOCK, same));
            }
            let step = if *running { 1. / (IN * rate) } else { -1. / (OUT * rate) };
            if *gain < 1. || !*running {
                for f in out.chunks_exact_mut(2) {
                    *gain = (*gain + step).clamp(0., 1.);
                    let g = smooth(*gain) as f32;
                    (f[0], f[1]) = (f[0] * g, f[1] * g);
                }
            }
            *place = voices[*now].place();
            if *place >= frames {
                (*running, *gain, *place, *on, ended) = (false, 0., frames, false, true);
            } else if !*running && *gain <= 0. {
                *on = false;
            }
        }
        // The bands, when any of them is to be anything but as it is.
        let flat = self.bands == [0.; 3] && !force;
        self.calm = if flat { self.calm.saturating_add(1) } else { 0 };
        let wanted = !flat || (self.wet > 0. && self.calm < 200);
        low.fill(0.);
        if silent && !self.on {
            return ended;
        }
        if wanted && self.wet == 0. {
            split.clear();
            self.heard = [1.; 3];
        }
        if wanted || self.wet > 0. {
            let step = (if wanted { 1. } else { -1. }) / (OVER * rate) as f32;
            let to: [f32; 3] = std::array::from_fn(|b| {
                let (now, to) = (self.heard[b], knob(self.bands[b]));
                if (to - now).abs() < 1e-4 { to } else { now + (to - now) * 0.3 }
            });
            for (i, (f, l)) in out.chunks_exact_mut(2).zip(low.chunks_exact_mut(2)).enumerate() {
                let k = (i + 1) as f32 / BLOCK as f32;
                let parts = split.split([f64::from(f[0]), f64::from(f[1])]);
                let g: [f32; 3] = std::array::from_fn(|b| self.heard[b] + (to[b] - self.heard[b]) * k);
                self.wet = (self.wet + step).clamp(0., 1.);
                for c in 0..2 {
                    let rest = parts[0][c] as f32 * g[0] + parts[1][c] as f32 * g[1];
                    l[c] = parts[2][c] as f32 * g[2] * self.wet;
                    f[c] = f[c] * (1. - self.wet) + rest * self.wet;
                }
            }
            self.heard = to;
        }
        ended
    }
}
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
/// So many beats, brought to the nearest place within a bar.
fn wrap(x: f64, round: f64) -> f64 {
    x - (x / round).round() * round
}

/// Both decks.
pub(super) struct Table {
    rate: f64,
    halves: [Half; 2],
    acts: mpsc::Receiver<Act>,
    shown: Arc<Shown>,
    fade: f32,
    faded: f32,
    volume: f32,
    loud: f32,
    ear: f32,
    /// Where that is just now, on its way there.
    near: f32,
    mixing: Option<Mixing>,
    /// How much the bass passes the fader by, while it changes hands.
    apart: f32,
    tap: Option<Arc<Ring>>,
    /// A song that waits for the last sound of the one it follows. Whatever was asked for
    /// after it waits as well.
    put: Option<(usize, Option<Arc<Sound>>, f64)>,
    puts: u32,
    pub out: [f32; BLOCK * 2],
}
impl Table {
    pub fn new(rate: u32) -> (Self, mpsc::Sender<Act>, Arc<Shown>) {
        let (send, acts) = mpsc::channel();
        let shown = Arc::new(Shown::default());
        let table = Self {
            rate: f64::from(rate),
            halves: [Half::new(rate), Half::new(rate)],
            acts,
            shown: shown.clone(),
            fade: 0.,
            faded: 0.,
            volume: 0.,
            loud: 0.,
            ear: 0.,
            near: 0.,
            puts: 0,
            mixing: None,
            apart: 0.,
            tap: None,
            put: None,
            out: [0.; BLOCK * 2],
        };
        table.show([0., 0.]);
        (table, send, shown)
    }
    fn event(&self, what: u32) {
        self.shown.events.fetch_or(what, Release);
    }
    /// Seconds into both songs.
    fn places(&self) -> [f64; 2] {
        [0, 1].map(|i| self.halves[i].place() / self.rate)
    }
    fn sounding(&self, i: usize) -> bool {
        self.halves[i].running && self.halves[i].song.is_some()
    }
    /// A place near this one where the song is on the beat of the bar the other one is on,
    /// when the two are in step.
    fn align(&self, i: usize, to: f64) -> f64 {
        let (own, other) = (&self.halves[i], &self.halves[1 - i]);
        if !(own.step || other.step) || !self.sounding(1 - i) {
            return to;
        }
        let (Some(a), Some(b), Some(song)) = (own.beats(), other.beats(), own.song.as_ref()) else { return to };
        let k = if own.step { own.fold } else { 1. / other.fold };
        let there = b.phase(self.places()[1 - i]) * k;
        let phase = a.phase(to);
        let mut phase = phase + wrap(there - phase, 4.);
        if a.time(phase) < 0. {
            phase += 4.;
        } else if a.time(phase) >= song.seconds() {
            phase -= 4.;
        }
        a.time(phase)
    }
    fn act(&mut self, act: Act) {
        match act {
            Act::Put(i, song, place) => {
                self.stay();
                self.halves[i].running = false;
                self.put = Some((i, song, place));
                self.put();
            }
            Act::Run(i, on) => {
                if !on {
                    if self.mixing.is_some() {
                        self.stay();
                    }
                    self.halves[i].running = false;
                } else if !self.halves[i].running {
                    let h = &mut self.halves[i];
                    let Some(song) = &h.song else { return };
                    if h.jump.is_none() && h.place + 1. >= song.frames() as f64 {
                        h.jump = Some(0.);
                    }
                    let to = self.places()[i];
                    let there = self.align(i, to);
                    let rate = self.rate;
                    let h = &mut self.halves[i];
                    if there != to || h.jump.is_some() {
                        h.jump = Some(there * rate);
                    }
                    h.running = true;
                }
            }
            Act::Jump(i, to) => {
                self.stay();
                let to = if self.sounding(i) { self.align(i, to) } else { to };
                let end = self.halves[i].song.as_ref().map_or(0., |s| s.frames() as f64);
                self.halves[i].jump = Some((to * self.rate).clamp(0., end));
            }
            Act::Band(i, b, v) => {
                self.halves[i].bands[b] = v;
                if b == 2 {
                    self.halves[i].after = None;
                }
                if b == 2 && let Some(m) = &mut self.mixing {
                    // The listener takes the bass over: afterwards it stays there.
                    m.bass[i] = v;
                    m.plan.style = if m.plan.style == Style::BassSwap { Style::Blend } else { m.plan.style };
                }
            }
            Act::Fade(to) => {
                self.stay();
                self.fade = to;
            }
            Act::Step(i, on) => self.step(i, on),
            Act::Tempo(i, to) => {
                let h = &mut self.halves[i];
                (h.tempo, h.step) = (to, false);
            }
            Act::Mix(plan) => {
                self.mixing = Some(Mixing { plan, begun: false, fade: self.fade, beat: 0., time: 0., bass: [0, 1].map(|i| self.halves[i].bands[2]) });
            }
            Act::Stay => self.stay(),
            Act::Tap(ring) => self.tap = ring,
            Act::Volume(v) => self.volume = v,
            Act::Ear(v) => self.ear = v,
        }
    }
    fn acts(&mut self) {
        self.put();
        while self.put.is_none() && let Ok(act) = self.acts.try_recv() {
            self.act(act);
        }
    }
    fn put(&mut self) {
        let Some((i, song, place)) = self.put.take_if(|p| !self.halves[p.0].on) else { return };
        self.step(1 - i, false);
        let h = &mut self.halves[i];
        (h.song, h.gain, h.over, h.jump) = (song, 0., None, None);
        h.place = place * self.rate;
        (h.tempo, h.aim, h.rate, h.step, h.even) = (1., 1., 1., false, 1000);
        self.puts += 1;
    }
    /// A mix stops where it is.
    fn stay(&mut self) {
        self.mixing = None;
    }
    fn step(&mut self, i: usize, on: bool) {
        let h = &mut self.halves[i];
        if !on {
            if h.step {
                (h.step, h.tempo) = (false, h.aim);
            }
            return;
        }
        let was = h.step;
        h.step = true;
        let own = h.bpm();
        let other = &mut self.halves[1 - i];
        if other.step {
            (other.step, other.tempo) = (false, other.aim);
        }
        let leads = other.bpm() * other.aim;
        self.halves[i].fold = fold(leads, own);
        if !was && self.sounding(i) {
            let (now, to) = (self.places()[i], self.align(i, self.places()[i]));
            // On the beat already, it only stays there.
            if (now - to).abs() > 0.004 {
                self.halves[i].jump = Some(to * self.rate);
            }
        }
    }
    /// The mix that runs by itself moves the fader and the basses as a hand would.
    fn mix(&mut self) {
        let places = self.places();
        let Some(mut m) = self.mixing.take() else { return };
        let (to, from) = (m.plan.to, 1 - m.plan.to);
        let old = &self.halves[from];
        if !m.begun {
            if old.running && places[from] < m.plan.leave {
                self.mixing = Some(m);
                return;
            }
            let heard = self.halves[to].running && self.volume_of(to) > 0.03;
            let (enter, beats) = (m.plan.enter, m.plan.beats > 0);
            if beats && !self.halves[to].step && !self.halves[from].step {
                self.step(to, true);
            }
            if !heard {
                let place = self.align(to, enter).max(0.) * self.rate;
                let h = &mut self.halves[to];
                (h.jump, h.running) = (Some(place), true);
                if m.plan.style == Style::BassSwap {
                    h.bands[2] = -1.;
                    h.set_bands();
                }
            }
            m.begun = true;
            m.fade = self.fade;
            m.beat = self.halves[from].beats().map_or(0., |b| b.phase(places[from]));
        }
        m.time += BLOCK as f64 / self.rate;
        let old = &self.halves[from];
        let x = match old.beats().filter(|_| m.plan.beats > 0 && m.plan.style != Style::Cut) {
            Some(b) if old.running => (b.phase(places[from]) - m.beat) / f64::from(m.plan.beats),
            // The old song is over before its time.
            _ if !old.running => 1.,
            _ => m.time / m.plan.seconds.max(0.01),
        };
        let x = x.clamp(0., 1.);
        let end = if to == 0 { -1. } else { 1. };
        self.fade = m.fade + (end - m.fade) * x as f32;
        if m.plan.style == Style::BassSwap {
            // It changes hands within a beat, in the middle.
            let part = (1. / f64::from(m.plan.beats.max(4))).clamp(0.02, 0.25);
            let low = ((x - 0.5) / part + 0.5).clamp(0., 1.) as f32;
            // As a knob has to stand for this gain.
            let set = |full: f32, share: f32| (1. + full.min(0.)) * share.max(0.).sqrt() - 1. + full.max(0.) * share;
            self.halves[from].bands[2] = set(m.bass[from], (f32::cos(low * std::f32::consts::FRAC_PI_2)).max(0.));
            self.halves[to].bands[2] = set(m.bass[to], f32::sin(low * std::f32::consts::FRAC_PI_2));
        }
        if x >= 1. {
            // Silent by now, or as good as: it stops, and its bass is where it was.
            self.halves[from].running = false;
            self.halves[from].after = Some(m.bass[from]);
            self.halves[to].bands[2] = m.bass[to];
            self.fade = end;
            self.event(MIXED);
        } else {
            self.mixing = Some(m);
        }
    }
    fn gains(fade: f32) -> [f32; 2] {
        // At its ends one of them is there as it is and the other not at all.
        if fade <= -1. {
            return [1., 0.];
        }
        if fade >= 1. {
            return [0., 1.];
        }
        let (sin, cos) = ((f64::from(fade) + 1.) * FRAC_PI_4).sin_cos();
        [cos as f32, sin as f32]
    }
    /// How loud the fader lets this side be.
    fn volume_of(&self, i: usize) -> f32 {
        Self::gains(self.faded)[i]
    }
    /// How fast both have to go in this block.
    fn tempos(&mut self) {
        let places = self.places();
        for i in [0, 1] {
            if !self.halves[i].step {
                let h = &mut self.halves[i];
                let to = h.tempo;
                h.aim = if (h.aim - to).abs() < 2e-5 { to } else { h.aim + (to - h.aim) * 0.12 };
                h.rate = h.aim;
            }
        }
        for i in [0, 1] {
            if !self.halves[i].step {
                continue;
            }
            let (own, other) = (&self.halves[i], &self.halves[1 - i]);
            let (Some(a), Some(b)) = (own.beats(), other.beats()) else {
                self.step(i, false);
                continue;
            };
            let k = own.fold;
            let aim = other.aim * other.bpm() * k / own.bpm();
            if !(REACH[0]..=REACH[1]).contains(&aim) {
                self.step(i, false);
                self.event(APART);
                continue;
            }
            let mut rate = aim;
            if own.running && own.on && other.running && other.on {
                let (here, there) = (a.period(places[i]), b.period(places[1 - i]));
                let slip = wrap(b.phase(places[1 - i]) * k - a.phase(places[i]), 1.);
                rate = (other.rate * k * here / there).clamp(aim * 0.95, aim * 1.05) + (slip * here / 1.2).clamp(-0.02, 0.02);
            }
            let h = &mut self.halves[i];
            // It glides there from the tempo it had; what is asked for later is small.
            h.aim += (aim - h.aim) * 0.12;
            h.rate += (rate - h.rate) * 0.12;
        }
    }
    /// The next block of both, into `out`.
    pub fn block(&mut self) {
        self.acts();
        self.mix();
        self.tempos();
        let places = self.places();
        let force = self.mixing.as_ref().is_some_and(|m| m.plan.style == Style::BassSwap);
        let swaps = self.mixing.as_ref().is_some_and(|m| m.begun && m.plan.style == Style::BassSwap);
        let (apart, more) = (self.apart, BLOCK as f32 / (0.2 * self.rate as f32) * if swaps { 1. } else { -1. });
        self.apart = (apart + more).clamp(0., 1.);
        let further = self.apart - apart;
        self.out.fill(0.);
        let (was, step) = (self.faded, self.fade - self.faded);
        self.faded = if step.abs() < 1e-4 { self.fade } else { was + step * 0.4 };
        let (from, to) = (Self::gains(was), Self::gains(self.faded));
        let toward = |now: f32, to: f32| if (to - now).abs() < 1e-4 { to } else { now + (to - now) * 0.3 };
        let (loud, louder) = (self.loud, toward(self.loud, self.volume));
        self.loud = louder;
        let (near, nearer) = (self.near, toward(self.near, self.ear));
        self.near = nearer;
        let mut ahead = [0f32; BLOCK * 2];
        let mut low = [0f32; BLOCK * 2];
        for i in 0..2 {
            if self.halves[i].render(self.rate, force || apart + self.apart > 0., &mut low) {
                self.event(ENDED);
            }
            let h = &self.halves[i];
            for (n, (((o, a), f), l)) in self.out.chunks_exact_mut(2).zip(ahead.chunks_exact_mut(2)).zip(h.out.chunks_exact(2)).zip(low.chunks_exact(2)).enumerate() {
                let k = (n + 1) as f32 / BLOCK as f32;
                let v = loud + (louder - loud) * k;
                let e = near + (nearer - near) * k;
                let g = from[i] + (to[i] - from[i]) * k;
                let bass = g + (1. - g) * (apart + further * k);
                let other = from[1 - i] + (to[1 - i] - from[1 - i]) * k;
                for c in 0..2 {
                    o[c] += (f[c] * g + l[c] * bass) * v;
                    a[c] += (f[c] + l[c]) * other * e;
                }
            }
        }
        if let Some(ring) = &self.tap {
            ring.push(&ahead);
        }
        self.show(places);
        self.shown.blocks.fetch_add(1, Release);
    }
    /// What one side gave in the last block, before the fader.
    #[cfg(test)]
    pub fn side(&self, i: usize) -> &[f32] {
        &self.halves[i].out
    }
    /// No output takes anything: what was asked for is done without a sound, and nothing runs.
    pub fn still(&mut self) {
        self.quieten();
        self.acts();
        self.quieten();
        (self.faded, self.loud, self.near) = (self.fade, self.volume, self.ear);
        self.show(self.places());
    }
    fn quieten(&mut self) {
        self.mixing = None;
        for h in &mut self.halves {
            h.place = h.place();
            (h.running, h.on, h.gain, h.over, h.jump) = (false, false, 0., None, None);
            h.aim = if h.step { h.aim } else { h.tempo };
            h.rate = h.aim;
        }
    }
    fn show(&self, places: [f64; 2]) {
        let s = &self.shown;
        for (i, h) in self.halves.iter().enumerate() {
            let place = if h.on { (places[i] - LATER * h.rate).max(0.) } else { h.place() / self.rate };
            s.place[i].store(place.to_bits(), Relaxed);
            s.beat[i].store((h.beats().map_or(0., |b| b.phase(place).rem_euclid(1.)) as f32).to_bits(), Relaxed);
            // As it will be: without the little that keeps it on the beat.
            let rate = if h.step { let o = &self.halves[1 - i]; if o.step { h.aim } else { o.tempo * o.bpm() * h.fold / h.bpm().max(1.) } } else { h.tempo };
            s.rate[i].store((rate as f32).to_bits(), Relaxed);
            s.running[i].store(h.running, Relaxed);
            s.step[i].store(h.step, Relaxed);
            for b in 0..3 {
                s.bands[i][b].store(h.bands[b].to_bits(), Relaxed);
            }
        }
        s.fade.store(self.fade.to_bits(), Relaxed);
        s.puts.store(self.puts, Release);
        s.mixing.store(self.mixing.as_ref().map_or(-1., |m| if m.begun { let end = if m.plan.to == 0 { -1. } else { 1. }; if (end - m.fade).abs() < 1e-3 { 0. } else { (self.fade - m.fade) / (end - m.fade) } } else { 0. }).to_bits(), Relaxed);
    }
}

/// The table as an output takes it. Let go of, it hands on nothing more.
pub(super) struct Feed {
    pub table: Arc<Mutex<Table>>,
    pub gone: Arc<AtomicBool>,
    pub rate: u32,
    out: [f32; BLOCK * 2],
    at: usize,
}
impl Feed {
    pub fn new(table: Arc<Mutex<Table>>, rate: u32) -> (Self, Arc<AtomicBool>) {
        let gone = Arc::new(AtomicBool::new(false));
        (Self { table, gone: gone.clone(), rate, out: [0.; BLOCK * 2], at: BLOCK * 2 }, gone)
    }
}
impl Iterator for Feed {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.at >= self.out.len() {
            if self.gone.load(Acquire) {
                return None;
            }
            // Held only by an owner that believes this output has gone: it is not waited for.
            match self.table.try_lock() {
                Ok(mut t) => {
                    t.block();
                    self.out = t.out;
                }
                Err(_) => self.out.fill(0.),
            }
            self.at = 0;
        }
        self.at += 1;
        Some(self.out[self.at - 1])
    }
}
macro_rules! stereo {
    ($what:ty) => {
        impl Source for $what {
            fn current_span_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> rodio::ChannelCount {
                const { std::num::NonZero::new(2).unwrap() }
            }
            fn sample_rate(&self) -> rodio::SampleRate {
                std::num::NonZero::new(self.rate).unwrap_or(const { std::num::NonZero::new(48_000).unwrap() })
            }
            fn total_duration(&self) -> Option<Duration> {
                None
            }
        }
    };
}
stereo!(Feed);
stereo!(Listener);

/// Sound on its way from one output to another: one puts in, one takes out, nobody waits.
pub(super) struct Ring {
    frames: Vec<AtomicU64>,
    put: AtomicU64,
    taken: AtomicU64,
}
impl Ring {
    const LONG: usize = 1 << 14;
    pub fn new() -> Arc<Self> {
        Arc::new(Self { frames: (0..Self::LONG).map(|_| AtomicU64::new(0)).collect(), put: AtomicU64::new(0), taken: AtomicU64::new(0) })
    }
    pub fn push(&self, frames: &[f32]) {
        let (mut put, taken) = (self.put.load(Relaxed), self.taken.load(Acquire));
        for f in frames.chunks_exact(2) {
            if put - taken >= Self::LONG as u64 {
                // Nobody takes it.
                break;
            }
            self.frames[put as usize % Self::LONG].store(u64::from(f[0].to_bits()) << 32 | u64::from(f[1].to_bits()), Relaxed);
            put += 1;
        }
        self.put.store(put, Release);
    }
    fn frame(&self, at: u64) -> [f32; 2] {
        let v = self.frames[at as usize % Self::LONG].load(Relaxed);
        [f32::from_bits((v >> 32) as u32), f32::from_bits(v as u32)]
    }
}
/// The other end of it. Two sound cards never run quite alike: this one takes a little faster
/// or slower, so that it neither runs dry nor falls behind.
pub(super) struct Listener {
    ring: Arc<Ring>,
    pub rate: u32,
    gone: Arc<AtomicBool>,
    at: f64,
    speed: f64,
    /// How much was waiting, on average.
    level: f64,
    gain: f32,
    going: bool,
    right: Option<f32>,
}
impl Listener {
    pub fn new(ring: Arc<Ring>, rate: u32) -> (Self, Arc<AtomicBool>) {
        let gone = Arc::new(AtomicBool::new(false));
        (Self { ring, rate, gone: gone.clone(), at: 0., speed: 1., level: 0., gain: 0., going: false, right: None }, gone)
    }
}
impl Iterator for Listener {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(r) = self.right.take() {
            return Some(r);
        }
        if self.gone.load(Relaxed) {
            return None;
        }
        // About a twentieth of a second lies between the two.
        let want = f64::from(self.rate) * 0.05;
        let waiting = self.ring.put.load(Acquire) as f64 - self.at;
        if waiting > want * 4. {
            // It was not taken for a while: from here on again.
            self.at += (waiting - want).floor();
            (self.level, self.gain) = (want, 0.);
        }
        if !self.going {
            if waiting < want {
                self.right = Some(0.);
                return Some(0.);
            }
            (self.going, self.level) = (true, waiting);
        }
        self.level += (waiting - self.level) / (f64::from(self.rate) * 0.5);
        self.speed = 1. + ((self.level - want) / want * 0.01).clamp(-0.004, 0.004);
        let low = waiting < 400.;
        self.gain = (self.gain + if low { -0.004 } else { 0.004 }).clamp(0., 1.);
        if waiting < 4. {
            self.going = false;
            self.gain = 0.;
            self.right = Some(0.);
            return Some(0.);
        }
        let (i, x) = (self.at as u64, self.at.fract() as f32);
        let (a, b, c, d) = (self.ring.frame(i), self.ring.frame(i + 1), self.ring.frame(i + 2), self.ring.frame(i + 3));
        let out = [0, 1].map(|n| {
            let (a, b, c, d) = (a[n], b[n], c[n], d[n]);
            (b + 0.5 * x * (c - a + x * (2. * a - 5. * b + 4. * c - d + x * (3. * (b - c) + d - a)))) * self.gain
        });
        self.at += self.speed;
        self.ring.taken.store(self.at as u64, Release);
        self.right = Some(out[1]);
        Some(out[0])
    }
}
