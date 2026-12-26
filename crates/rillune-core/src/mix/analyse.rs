//! What a song is made of, found out from its samples as they are decoded: its tempo and
//! beats, its key, how loud it is, and where it begins and ends.
//!
//! The song is brought down to about 11 kHz and one channel first. That keeps everything
//! needed here (drums, bass, chords) and makes the rest cheap. Samples are let go of as
//! they are measured, so an hour-long recording takes little more memory than a short one.

use super::{Key, fft::Fft};
use serde::{Deserialize, Serialize};

/// Notes from an older way of listening are thrown away.
pub const VERSION: u32 = 1;
/// The rate the song is brought down to, or a little beside it.
const LOW_RATE: f32 = 11_025.;
/// The window beats are looked for in, and how often one is taken: 172 times a second.
const WINDOW: usize = 512;
const PER_SECOND: f32 = 172.27;
/// The window chords are looked for in.
const LONG: usize = 4096;
/// Bands of the onset detector, and the lowest ones, where the kick is.
const BANDS: usize = 20;
/// Slowest and fastest beat looked for, in beats a minute.
const SLOWEST: f32 = 55.;
const FASTEST: f32 = 215.;
/// Loudness is noted twice a second, the outline ten times.
const ENERGY_STEP: f32 = 0.5;
pub const OUTLINE_STEP: f32 = 0.1;
/// What kind of sound it is, as far as mixing goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Music with a beat to hold on to.
    Beat,
    /// Music whose beat is not certain.
    #[default]
    Loose,
    /// Quiet and loud by turns with no steady beat, as an orchestra is.
    Free,
    /// Somebody speaks.
    Talk,
}

/// One beat: when, in seconds of the song, and how clearly it is struck (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beat {
    pub at: f32,
    pub clear: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Analysis {
    /// How long the sound is that was listened to, in seconds.
    pub duration: f32,
    /// Beats a minute, and how sure that is, 0 to 1. Half or double of it may be what a
    /// person taps; the planner knows.
    pub bpm: f32,
    pub certain: f32,
    #[serde(skip)]
    pub beats: Vec<Beat>,
    /// Which beats begin a bar: those whose place in the list leaves this rest by four. A
    /// guess, and how good a one.
    pub bar: u8,
    pub bar_certain: f32,
    pub key: Option<Key>,
    pub key_certain: f32,
    /// How loud it is as a whole, near enough in LUFS, and its loudest sample.
    pub loudness: f32,
    pub peak: f32,
    /// How loud it is every half second: 0 is -70 dB or less, three steps are a decibel.
    #[serde(skip)]
    pub energy: Vec<u8>,
    /// Its outline, ten times a second: the loudest sample of each, 0 to 255.
    #[serde(skip)]
    pub outline: Vec<u8>,
    /// How lively it is, 0 to 1: loud, busy and bright together.
    pub drive: f32,
    /// Where the sound begins and ends, in seconds.
    pub from: f32,
    pub to: f32,
    /// Where the song has come up to its full strength, and where it leaves it for good.
    pub intro: f32,
    pub outro: f32,
    /// It is turned down at its end rather than finished.
    pub fades: bool,
    pub kind: Kind,
    /// How much of it is short pauses, as speech has between its words.
    pub pauses: f32,
}
impl Analysis {
    /// How loud it is at a moment, in dB.
    pub fn level(&self, at: f32) -> f32 {
        let i = (at.max(0.) / ENERGY_STEP) as usize;
        self.energy.get(i.min(self.energy.len().saturating_sub(1))).map_or(-70., |e| f32::from(*e) / 3. - 70.)
    }
    /// The first beat that begins a bar.
    pub fn first_bar(&self) -> Option<f32> {
        self.beats.iter().skip(self.bar as usize).step_by(4).next().map(|b| b.at)
    }
    /// The beats between two moments as an even grid, when they are one. A song that drifts
    /// is even enough over a few bars.
    pub fn grid(&self, from: f32, to: f32) -> Option<Grid> {
        let a = self.beats.partition_point(|b| b.at < from - 0.05);
        let b = self.beats.partition_point(|b| b.at <= to + 0.05);
        Grid::fit(self.beats.get(a..b)?, a)
    }
}

/// Even beats over a part of a song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// The place in the song's list of beats of the first one here, and when it is.
    pub first: usize,
    pub at: f32,
    /// Seconds from beat to beat.
    pub period: f32,
    /// How far the beats that were heard are from it, in seconds (root mean square), and how
    /// clearly they are struck.
    pub off: f32,
    pub clear: f32,
    pub count: usize,
}
impl Grid {
    fn fit(beats: &[Beat], first: usize) -> Option<Self> {
        if beats.len() < 6 {
            return None;
        }
        // A straight line through the beats, then once more without those that are far off it.
        let line = |keep: &dyn Fn(usize) -> bool| {
            let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64);
            for (i, b) in beats.iter().enumerate().filter(|(i, _)| keep(*i)) {
                let (x, y) = (i as f64, f64::from(b.at));
                (n, sx, sy, sxx, sxy) = (n + 1., sx + x, sy + y, sxx + x * x, sxy + x * y);
            }
            let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx).max(1e-9);
            (((sy - slope * sx) / n.max(1.)) as f32, slope as f32, n as usize)
        };
        let (at, period, _) = line(&|_| true);
        let off = |at: f32, period: f32, i: usize| beats[i].at - at - period * i as f32;
        let rms = |at: f32, period: f32| (((0..beats.len()).map(|i| off(at, period, i).powi(2)).sum::<f32>()) / beats.len() as f32).sqrt();
        let limit = (rms(at, period) * 2.).max(0.006);
        let (at2, period2, kept) = line(&|i| off(at, period, i).abs() <= limit);
        let (at, period) = if kept * 4 >= beats.len() * 3 { (at2, period2) } else { (at, period) };
        (period > 0.2 && period < 1.5).then(|| Self {
            first,
            at,
            period,
            off: rms(at, period),
            clear: beats.iter().map(|b| b.clear).sum::<f32>() / beats.len() as f32,
            count: beats.len(),
        })
    }
    /// When a beat of the song's list is, by this grid.
    pub fn beat(&self, index: usize) -> f32 {
        self.at + self.period * (index as f32 - self.first as f32)
    }
}

/// One filter of the second order.
#[derive(Clone, Copy)]
struct Second {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Second {
    fn push(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
    /// What the ear makes of loudness (ITU-R BS.1770): less of the deep, more of the high.
    fn ear(rate: f32) -> [Self; 2] {
        let w = std::f32::consts::TAU * (1681. / rate).min(0.45);
        let (s, c) = w.sin_cos();
        let a = 10f32.powf(4. / 40.);
        let (alpha, root) = (s / (2. * 0.7072), a.sqrt());
        let n = (a + 1.) - (a - 1.) * c + 2. * root * alpha;
        let high = Self {
            b: [a * ((a + 1.) + (a - 1.) * c + 2. * root * alpha) / n, -2. * a * ((a - 1.) + (a + 1.) * c) / n, a * ((a + 1.) + (a - 1.) * c - 2. * root * alpha) / n],
            a: [2. * ((a - 1.) - (a + 1.) * c) / n, ((a + 1.) - (a - 1.) * c - 2. * root * alpha) / n],
            z: [0.; 2],
        };
        let (s, c) = (std::f32::consts::TAU * 38. / rate).sin_cos();
        let alpha = s / (2. * 0.5);
        let n = 1. + alpha;
        let low = Self { b: [(1. + c) / 2. / n, -(1. + c) / n, (1. + c) / 2. / n], a: [-2. * c / n, (1. - alpha) / n], z: [0.; 2] };
        [high, low]
    }
}

/// Listens to a song from its first sample to its last.
pub struct Analyser {
    channels: usize,
    /// Every how many frames one is kept, and the filter that takes away what is too high
    /// for that.
    every: usize,
    rate: f32,
    taps: Vec<f32>,
    line: Vec<f32>,
    at: usize,
    left: usize,
    /// The frame that is arriving.
    sum: f32,
    part: usize,
    peak: f32,
    outline: Vec<u8>,
    /// The loudest sample of this tenth of a second, and how many frames of it are to come.
    top: f32,
    top_left: f64,
    tenth: f64,
    /// The low samples somebody still needs, and how many before them have gone. Places are
    /// counted from the start of the song, with half a window of silence in front.
    low: Vec<f32>,
    gone: usize,
    hop: usize,
    short_at: usize,
    short: Fft,
    long: Fft,
    edges: Vec<(usize, usize)>,
    bands: [[f32; BANDS]; 2],
    spare: [Vec<f32>; 2],
    /// Everything that rises, and only what rises in the bass, at each step.
    rise: Vec<f32>,
    deep: Vec<f32>,
    /// The energy of each step, as it is and as the ear has it.
    plain: Vec<f32>,
    heard: Vec<f32>,
    ear: [Second; 2],
    ear_at: usize,
    ear_sum: f32,
    bright: [f64; 2],
    /// Where the next long window begins, and what each was made of: the octave in 120 parts.
    long_at: usize,
    chroma: Vec<[f32; 12]>,
    octave: [f64; 120],
}
impl Analyser {
    pub fn new(rate: u32, channels: u16) -> Self {
        let every = (rate as f32 / LOW_RATE).round().max(1.) as usize;
        let low_rate = rate as f32 / every as f32;
        // A window over a sinc, as long as the step asks for.
        let half = if every == 1 { 0 } else { every * 6 };
        let cut = 0.42 / every as f32;
        let mut taps: Vec<f32> = (0..=half * 2)
            .map(|i| {
                let x = i as f32 - half as f32;
                let sinc = if x == 0. { 1. } else { (std::f32::consts::TAU * cut * x).sin() / (std::f32::consts::TAU * cut * x) };
                let across = if half == 0 { 0. } else { x / (half as f32 + 1.) };
                sinc * (0.54 + 0.46 * (std::f32::consts::PI * across).cos())
            })
            .collect();
        let whole: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= whole);
        // The bands of the onset detector: even in pitch from 45 Hz up.
        let bin = low_rate / WINDOW as f32;
        let top = (low_rate * 0.45).min(5000.);
        let mut edges = Vec::with_capacity(BANDS);
        let mut from = 1usize;
        for i in 1..=BANDS {
            let to = ((45. * (top / 45.).powf(i as f32 / BANDS as f32)) / bin).round() as usize;
            let to = to.max(from + 1).min(WINDOW / 2);
            edges.push((from.min(to - 1), to));
            from = to;
        }
        Self {
            channels: channels.max(1) as usize,
            every,
            rate: low_rate,
            line: vec![0.; taps.len() * 2],
            taps,
            at: 0,
            left: 1,
            sum: 0.,
            part: 0,
            peak: 0.,
            outline: Vec::new(),
            top: 0.,
            top_left: f64::from(rate) / 10.,
            tenth: f64::from(rate) / 10.,
            // The first window has its middle on the first sample.
            low: vec![0.; WINDOW / 2],
            gone: 0,
            hop: (low_rate / PER_SECOND).round().max(1.) as usize,
            short_at: 0,
            short: Fft::new(WINDOW),
            long: Fft::new(LONG),
            edges,
            bands: [[0.; BANDS]; 2],
            spare: [vec![0.; LONG / 2], vec![0.; LONG / 2]],
            rise: Vec::new(),
            deep: Vec::new(),
            plain: Vec::new(),
            heard: Vec::new(),
            ear: Second::ear(low_rate),
            ear_at: WINDOW / 2,
            ear_sum: 0.,
            bright: [0.; 2],
            long_at: WINDOW / 2,
            chroma: Vec::new(),
            octave: [0.; 120],
        }
    }
    /// Samples of the song, channel by channel, as many as there are.
    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            let s = if s.is_finite() { s } else { 0. };
            self.top = self.top.max(s.abs());
            self.sum += s;
            self.part += 1;
            if self.part == self.channels {
                let mono = self.sum / self.channels as f32;
                (self.sum, self.part) = (0., 0);
                self.top_left -= 1.;
                if self.top_left <= 0. {
                    self.top_left += self.tenth;
                    self.sketch();
                }
                self.frame(mono);
            }
        }
        self.measure();
    }
    fn sketch(&mut self) {
        self.outline.push((self.top * 255.).round().min(255.) as u8);
        self.peak = self.peak.max(self.top);
        self.top = 0.;
    }
    fn frame(&mut self, x: f32) {
        if self.every == 1 {
            self.low.push(x);
            return;
        }
        // Written twice, so that the filter always reads one straight run.
        let n = self.taps.len();
        self.line[self.at] = x;
        self.line[self.at + n] = x;
        self.at = (self.at + 1) % n;
        self.left -= 1;
        if self.left == 0 {
            self.left = self.every;
            let run = &self.line[self.at..self.at + n];
            // Eight sums side by side: the compiler makes one of them.
            let mut sums = [0f32; 8];
            let (a, b) = (run.chunks_exact(8), self.taps.chunks_exact(8));
            let rest: f32 = a.remainder().iter().zip(b.remainder()).map(|(x, t)| x * t).sum();
            for (x, t) in a.zip(b) {
                for i in 0..8 {
                    sums[i] += x[i] * t[i];
                }
            }
            self.low.push(sums.iter().sum::<f32>() + rest);
        }
    }
    /// Measure what has arrived. What nobody needs any more goes.
    fn measure(&mut self) {
        let there = self.gone + self.low.len();
        while self.ear_at < there {
            let [high, low] = &mut self.ear;
            let y = low.push(high.push(self.low[self.ear_at - self.gone]));
            self.ear_sum += y * y;
            self.ear_at += 1;
            if (self.ear_at - WINDOW / 2).is_multiple_of(self.hop) {
                self.heard.push(self.ear_sum / self.hop as f32);
                self.ear_sum = 0.;
            }
        }
        while self.short_at + self.hop + WINDOW <= there {
            self.beat_windows(self.short_at - self.gone);
            self.short_at += self.hop * 2;
        }
        // The long windows overlap by a half, and are taken two at a time.
        while self.long_at + LONG + LONG / 2 <= there {
            self.chord_windows(self.long_at - self.gone);
            self.long_at += LONG;
        }
        let needed = self.short_at.min(self.long_at).min(self.ear_at);
        // Not for every few samples: moving the rest costs, too.
        if needed - self.gone > LONG {
            self.low.drain(..needed - self.gone);
            self.gone = needed;
        }
    }
    /// How much rises from one short window to the next, twice.
    fn beat_windows(&mut self, from: usize) {
        let half = WINDOW / 2;
        let mut power = [[0f32; WINDOW / 2]; 2];
        let [a, b] = &mut power;
        self.short.power(&self.low[from..from + WINDOW], &self.low[from + self.hop..from + self.hop + WINDOW], [a, b]);
        for (n, power) in power.iter().enumerate() {
            let mut now = [0f32; BANDS];
            let (mut rise, mut deep) = (0., 0.);
            // Against the window before the last: an onset takes more than one step to come in.
            let before = self.bands[0];
            for (i, &(lo, hi)) in self.edges.iter().enumerate() {
                let level: f32 = power[lo..hi].iter().sum();
                // Loudness as the ear has it, nearly: quiet noise stays small.
                now[i] = (1. + 3e4 * level).ln();
                let up = (now[i] - before[i]).max(0.);
                rise += up;
                if i < 3 {
                    deep += up;
                }
            }
            self.bands = [self.bands[1], now];
            self.rise.push(rise);
            self.deep.push(deep);
            let start = from + n * self.hop + half;
            self.plain.push(self.low[start..start + self.hop].iter().map(|x| x * x).sum::<f32>() / self.hop as f32);
            let split = half / 3;
            self.bright[0] += f64::from(power[1..split].iter().sum::<f32>());
            self.bright[1] += f64::from(power[split..].iter().sum::<f32>());
        }
    }
    /// The notes in two long windows.
    fn chord_windows(&mut self, from: usize) {
        let [mut a, mut b] = std::mem::take(&mut self.spare);
        self.long.power(&self.low[from..from + LONG], &self.low[from + LONG / 2..from + LONG / 2 + LONG], [&mut a, &mut b]);
        let bin = self.rate / LONG as f32;
        for power in [&a, &b] {
            let mut chroma = [0f32; 12];
            let (lo, hi) = ((60. / bin) as usize, ((2100. / bin) as usize).min(LONG / 2 - 2));
            for k in lo.max(1)..hi {
                let (l, m, r) = (power[k - 1], power[k], power[k + 1]);
                if m <= l || m < r || m < 1e-9 {
                    continue;
                }
                // Where the top of the peak lies between the bins.
                let (l, m, r) = (l.max(1e-12).ln(), m.ln(), r.max(1e-12).ln());
                let shift = 0.5 * (l - r) / (l - 2. * m + r).min(-1e-6);
                let hz = (k as f32 + shift.clamp(-0.5, 0.5)) * bin;
                // From C, in octaves.
                let place = (hz / 261.6256).log2().rem_euclid(1.);
                // Loud notes count for more, not for everything; high ones are overtones.
                let weight = (m * 0.25).exp() * (400. / hz).min(1.).sqrt();
                self.octave[((place * 120.) as usize).min(119)] += f64::from(weight);
                chroma[((place * 12. + 0.5) as usize) % 12] += weight;
            }
            self.chroma.push(chroma);
        }
        self.spare = [a, b];
    }
    /// The song is over: what it was.
    pub fn finish(mut self) -> Analysis {
        let frames = self.low.len() + self.gone - WINDOW / 2;
        self.low.resize(self.low.len() + LONG * 2, 0.);
        self.measure();
        // Steps that lie wholly in the silence that was added are not the song's.
        let steps = frames.div_ceil(self.hop).min(self.rise.len()).min(self.heard.len());
        for v in [&mut self.rise, &mut self.deep, &mut self.plain, &mut self.heard] {
            v.truncate(steps);
        }
        if self.top > 0. {
            self.sketch();
        }
        let step = self.hop as f32 / self.rate;
        // The filter in front hands everything on a little late.
        let late = self.taps.len() as f32 / 2. / (self.rate * self.every as f32);
        let mut out = Analysis { duration: frames as f32 / self.rate, peak: self.peak, outline: std::mem::take(&mut self.outline), ..Analysis::default() };
        if steps == 0 {
            return out;
        }
        loudness(&mut out, &self.heard, step);
        edges(&mut out, &self.plain, step);
        let onsets = tidy(&self.rise, step);
        let beats = beats(&onsets, step);
        self.key(&mut out);
        settle(&mut out, &onsets, &beats, step);
        self.bar(&mut out, step);
        // An onset is seen as its window begins to take it in, which is a little before it is
        // heard: the longer the window, the more. Measured with clicks and drums (tests.rs).
        let early = 0.19 * (WINDOW as f32 / self.rate - 0.040);
        for b in &mut out.beats {
            b.at = (b.at + early - late).max(0.);
        }
        let bright = (self.bright[1] / (self.bright[0] + self.bright[1]).max(1e-12)) as f32;
        let busy = onsets.iter().filter(|o| **o > 1.5).count() as f32 / out.duration.max(1.);
        out.drive = (((out.loudness + 30.) / 24.).clamp(0., 1.) * 0.5 + (busy / 60.).clamp(0., 1.) * 0.3 + (bright * 4.).sqrt().clamp(0., 1.) * 0.2).clamp(0., 1.);
        out
    }
    fn key(&self, out: &mut Analysis) {
        // How far the instruments are tuned from where they should be, in parts of a semitone.
        let (mut x, mut y) = (0f64, 0f64);
        for (i, v) in self.octave.iter().enumerate() {
            let turn = (i as f64 + 0.5) / 10. * std::f64::consts::TAU;
            (x, y) = (x + v * turn.cos(), y + v * turn.sin());
        }
        let tuned = y.atan2(x) / std::f64::consts::TAU;
        let mut notes = [0f64; 12];
        for (i, v) in self.octave.iter().enumerate() {
            let place = (i as f64 + 0.5) / 10. - tuned;
            let near = place.round();
            let off = place - near;
            notes[near.rem_euclid(12.) as usize % 12] += v * (-(off * off) / 0.045).exp();
        }
        // How much each note of a scale is used (Krumhansl and Kessler).
        const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
        const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
        let total: f64 = notes.iter().sum();
        if total <= 0. {
            return;
        }
        let alike = |profile: &[f64; 12], tonic: usize| {
            let (ma, mb) = (total / 12., profile.iter().sum::<f64>() / 12.);
            let (mut ab, mut aa, mut bb) = (0., 0., 0.);
            for i in 0..12 {
                let (a, b) = (notes[(i + tonic) % 12] - ma, profile[i] - mb);
                (ab, aa, bb) = (ab + a * b, aa + a * a, bb + b * b);
            }
            ab / (aa * bb).sqrt().max(1e-12)
        };
        let mut all: Vec<(f64, Key)> = (0..24).map(|i| (alike(if i < 12 { &MAJOR } else { &MINOR }, i % 12), Key { tonic: (i % 12) as u8, minor: i >= 12 })).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Noise has every note alike, and is in no key.
        let even = (notes.iter().map(|v| (v - total / 12.).powi(2)).sum::<f64>() / 12.).sqrt() / (total / 12.);
        out.key_certain = ((all[0].0 - all[1].0) * 4. + (all[0].0 - 0.5).max(0.) * 0.8).clamp(0., 1.) as f32 * (even * 2.5).clamp(0., 1.) as f32;
        if out.key_certain > 0.12 {
            out.key = Some(all[0].1);
        }
    }
    /// Which of four beats begins the bar: chords change there, and the kick is there.
    fn bar(&self, out: &mut Analysis, step: f32) {
        if out.beats.len() < 16 {
            return;
        }
        let window = LONG as f32 / 2. / self.rate;
        // The chords heard from one moment to another; a window's own middle is its moment.
        let heard = |from: f32, to: f32| {
            let (a, b) = (((from / window) - 0.5).ceil().max(0.) as usize, ((to / window) - 0.5).ceil().max(0.) as usize);
            let mut sum = [0f32; 12];
            for c in self.chroma.get(a..b.min(self.chroma.len())).unwrap_or_default() {
                (0..12).for_each(|i| sum[i] += c[i]);
            }
            let size = sum.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            sum.map(|v| v / size)
        };
        let n = out.beats.len();
        let mut change = vec![0f32; n];
        let mut kick = vec![0f32; n];
        for i in 0..n {
            let at = out.beats[i].at;
            let period = if i + 1 < n { out.beats[i + 1].at - at } else { at - out.beats[i - 1].at };
            let (before, after) = (heard(at - period * 2., at), heard(at, at + period * 2.));
            change[i] = 1. - (0..12).map(|k| before[k] * after[k]).sum::<f32>();
            let s = (at / step) as usize;
            kick[i] = self.deep.get(s.saturating_sub(2)..(s + 4).min(self.deep.len())).unwrap_or_default().iter().copied().fold(0., f32::max);
        }
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let mut score = [0f32; 4];
        for (v, weight) in [(&change, 1.6f32), (&kick, 1.)] {
            let m = mean(v);
            let spread = (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-6);
            for (p, s) in score.iter_mut().enumerate() {
                let own: Vec<f32> = v.iter().skip(p).step_by(4).copied().collect();
                *s += weight * (mean(&own) - m) / spread;
            }
        }
        let best = (0..4).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
        let next = (0..4).filter(|p| *p != best).map(|p| score[p]).fold(f32::MIN, f32::max);
        out.bar = best as u8;
        out.bar_certain = ((score[best] - next) / 1.5).clamp(0., 1.);
    }
}

fn db(power: f32) -> f32 {
    10. * power.max(1e-10).log10()
}
/// The value a part of the others is below.
fn rank(values: &[f32], part: f32) -> f32 {
    let mut v = values.to_vec();
    if v.is_empty() {
        return 0.;
    }
    let i = ((v.len() - 1) as f32 * part) as usize;
    *v.select_nth_unstable_by(i, f32::total_cmp).1
}

fn loudness(out: &mut Analysis, heard: &[f32], step: f32) {
    // Two channels that say the same are twice as loud as one, and so is one played on two.
    let lufs = |power: f32| db(power * 2.) - 0.691;
    let n = ((ENERGY_STEP / step).round() as usize).max(1);
    let parts = (out.duration / ENERGY_STEP).ceil() as usize;
    out.energy = (0..parts)
        .map(|i| {
            let from = ((i as f32 * ENERGY_STEP / step) as usize).min(heard.len());
            let part = &heard[from..(from + n).min(heard.len())];
            let level = lufs(part.iter().sum::<f32>() / part.len().max(1) as f32);
            ((level + 70.) * 3.).clamp(0., 255.) as u8
        })
        .collect();
    // Blocks of 0.4 s, four times as often; quiet ones do not count (BS.1770).
    let (long, every) = (((0.4 / step) as usize).max(1), ((0.1 / step) as usize).max(1));
    let blocks: Vec<f32> = if heard.len() <= long { vec![heard.iter().sum::<f32>() / heard.len() as f32] } else { heard.windows(long).step_by(every).map(|w| w.iter().sum::<f32>() / long as f32).collect() };
    let over = |floor: f32| {
        let kept: Vec<f32> = blocks.iter().copied().filter(|b| lufs(*b) > floor).collect();
        if kept.is_empty() { -70. } else { lufs(kept.iter().sum::<f32>() / kept.len() as f32) }
    };
    out.loudness = over(over(-70.) - 10.);
}

/// Where the sound begins and ends, and where the song is at its full strength.
fn edges(out: &mut Analysis, plain: &[f32], step: f32) {
    let floor = 10f32.powf((out.loudness - 38.).clamp(-68., -46.) / 10.);
    let sounds = |p: &f32| *p > floor;
    let (Some(a), Some(b)) = (plain.iter().position(sounds), plain.iter().rposition(sounds)) else {
        (out.from, out.to) = (0., 0.);
        return;
    };
    // A few hundredths of a second at a time: how many are next to nothing beside
    // what is a second away?
    let few = ((0.06 / step) as usize).max(1);
    let short: Vec<f32> = plain[a..=b].chunks(few).map(|c| db(c.iter().sum::<f32>() / c.len() as f32)).collect();
    let quiet = (0..short.len()).filter(|i| short[*i] < short[i.saturating_sub(16)..(i + 17).min(short.len())].iter().copied().fold(-100., f32::max) - 24.).count();
    out.pauses = quiet as f32 / short.len() as f32;
    out.from = a as f32 * step;
    out.to = ((b + 1) as f32 * step).min(out.duration);
    // Over four half seconds, so that one loud drum is not a song at full strength.
    let level: Vec<f32> = out.energy.iter().map(|e| f32::from(*e) / 3. - 70.).collect();
    let smooth: Vec<f32> = (0..level.len()).map(|i| { let w = &level[i.saturating_sub(1)..(i + 3).min(level.len())]; w.iter().sum::<f32>() / w.len() as f32 }).collect();
    let (first, last) = ((out.from / ENERGY_STEP) as usize, ((out.to / ENERGY_STEP).ceil() as usize).min(smooth.len()));
    let inside = &smooth[first.min(last)..last];
    let full = rank(inside, 0.7) - 5.;
    let up = inside.iter().position(|l| *l >= full).unwrap_or(0);
    let down = inside.iter().rposition(|l| *l >= full).unwrap_or(0);
    out.intro = (out.from + up as f32 * ENERGY_STEP).max(out.from).min(out.to);
    out.outro = (out.from + (down + 1) as f32 * ENERGY_STEP).min(out.to);
    // Turned down: it only ever gets quieter, by a lot, and takes its time.
    let tail = &inside[down.min(inside.len())..];
    if tail.len() >= 8 {
        let falls = tail.windows(3).filter(|w| w[2] < w[0] + 0.5).count() as f32 / (tail.len() - 2) as f32;
        out.fades = falls > 0.85 && tail[0] - tail[tail.len() - 2] > 9.;
    }
}

/// Onsets measured against what is around them: a quiet passage has beats as well.
fn tidy(rise: &[f32], step: f32) -> Vec<f32> {
    let near = (0.4 / step) as usize;
    let far = (4. / step) as usize;
    let mut sum = vec![0f64; rise.len() + 1];
    for (i, r) in rise.iter().enumerate() {
        sum[i + 1] = sum[i] + f64::from(*r);
    }
    let mean = |s: &[f64], i: usize, w: usize| {
        let (a, b) = (i.saturating_sub(w), (i + w + 1).min(s.len() - 1));
        ((s[b] - s[a]) / (b - a).max(1) as f64) as f32
    };
    let raised: Vec<f32> = (0..rise.len()).map(|i| (rise[i] - mean(&sum, i, near)).max(0.)).collect();
    let mut square = vec![0f64; rise.len() + 1];
    for (i, r) in raised.iter().enumerate() {
        square[i + 1] = square[i] + f64::from(*r * *r);
    }
    // Nearly silent places do not become loud ones.
    let whole = mean(&square, rise.len() / 2, rise.len()).sqrt();
    (0..rise.len()).map(|i| raised[i] / mean(&square, i, far).sqrt().max(whole * 0.25).max(0.8)).collect()
}

/// The places of the beats, in steps, by the tempo of each part and then beat by beat.
fn beats(onsets: &[f32], step: f32) -> Vec<usize> {
    let long = (8. / step) as usize;
    if onsets.len() < (3. / step) as usize {
        return Vec::new();
    }
    // Tempos to choose from, each a little faster than the last.
    let ratio = 1.012f32;
    let count = ((FASTEST / SLOWEST).ln() / ratio.ln()).ceil() as usize + 1;
    let lags: Vec<f32> = (0..count).map(|i| 60. / (SLOWEST * ratio.powi(i as i32)) / step).collect();
    let most = (lags[0] * 4.) as usize + 2;
    let every = (2. / step) as usize;
    let parts = onsets.len().div_ceil(every);
    let mut score = vec![0f32; parts * count];
    let mut alike = vec![0f32; most + 1];
    for p in 0..parts {
        let middle = p * every + every / 2;
        let from = middle.saturating_sub(long / 2).min(onsets.len().saturating_sub(long));
        let part = &onsets[from..(from + long).min(onsets.len())];
        let mean = part.iter().sum::<f32>() / part.len() as f32;
        let flat: Vec<f32> = part.iter().map(|o| o - mean).collect();
        let own = flat.iter().map(|o| o * o).sum::<f32>().max(1e-6);
        for (lag, a) in alike.iter_mut().enumerate() {
            *a = if lag >= flat.len() { 0. } else { dot(&flat[lag..], &flat[..flat.len() - lag]) / own };
        }
        // The best near a place: the tempos stand further apart than the steps at the slow end.
        let near = |lag: f32| {
            let i = lag.round() as usize;
            if i + 1 > most { 0. } else { alike[i - 1].max(alike[i]).max(alike[i + 1]) }
        };
        for (c, lag) in lags.iter().enumerate() {
            let bpm = 60. / (lag * step);
            // People feel beats near 120 a minute, and hardly at 60 or 200.
            let liked = (-0.5 * ((bpm / 122.).log2() / 0.75).powi(2)).exp();
            let s = near(*lag) + 0.55 * near(lag * 2.) + 0.35 * near(lag * 4.) + 0.2 * near(lag * 3.);
            score[p * count + c] = s.max(0.) * liked;
        }
    }
    // The way through the parts that is best as a whole: a tempo changes little, or not at all.
    let mut best = score[..count].to_vec();
    let mut from = vec![0u16; parts * count];
    for p in 1..parts {
        let mut now = vec![0f32; count];
        let (top, high) = best.iter().enumerate().fold((0, f32::MIN), |m, (i, v)| if *v > m.1 { (i, *v) } else { m });
        for c in 0..count {
            // From anywhere, at a price; or from close by for less.
            let mut pick = (top, high - 0.9);
            for d in c.saturating_sub(6)..(c + 7).min(count) {
                let v = best[d] - 0.035 * d.abs_diff(c) as f32;
                if v > pick.1 {
                    pick = (d, v);
                }
            }
            now[c] = pick.1 + score[p * count + c];
            from[p * count + c] = pick.0 as u16;
        }
        best = now;
    }
    let mut way = vec![0usize; parts];
    way[parts - 1] = (0..count).max_by(|a, b| best[*a].total_cmp(&best[*b])).unwrap_or(0);
    for p in (1..parts).rev() {
        way[p - 1] = usize::from(from[p * count + way[p]]);
    }
    // Beat after beat: on onsets, and as far from each other as the tempo says.
    let mut total = vec![0f32; onsets.len()];
    let mut before = vec![u32::MAX; onsets.len()];
    let mut costs: Vec<Option<(usize, Vec<f32>)>> = vec![None; count];
    for t in 0..onsets.len() {
        let c = way[(t / every).min(parts - 1)];
        let (low, cost) = costs[c].get_or_insert_with(|| {
            let lag = lags[c];
            let low = (lag * 0.6) as usize;
            (low, (low..=(lag * 1.6) as usize).map(|d| 90. * (d as f32 / lag).ln().powi(2)).collect())
        });
        let mut pick = (u32::MAX, 0f32);
        for (i, cost) in cost.iter().enumerate() {
            let Some(at) = t.checked_sub(*low + i) else { break };
            let v = total[at] - cost;
            if v > pick.1 {
                pick = (at as u32, v);
            }
        }
        total[t] = onsets[t].min(6.) + pick.1;
        before[t] = pick.0;
    }
    let tail = onsets.len() - (lags[way[parts - 1]] * 1.2) as usize;
    let mut at = (tail..onsets.len()).max_by(|a, b| total[*a].total_cmp(&total[*b])).unwrap_or(0);
    let mut out = vec![at];
    while before[at] != u32::MAX {
        at = before[at] as usize;
        out.push(at);
    }
    out.reverse();
    out
}
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 8];
    let (x, y) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = x.remainder().iter().zip(y.remainder()).map(|(p, q)| p * q).sum();
    for (p, q) in x.zip(y) {
        for i in 0..8 {
            sums[i] += p[i] * q[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// The beats as moments, the tempo, how sure all that is, and what kind of sound it is.
fn settle(out: &mut Analysis, onsets: &[f32], beats: &[usize], step: f32) {
    let strike = |b: usize| (b.saturating_sub(2)..(b + 3).min(onsets.len())).map(|i| onsets[i]).fold(0., f32::max);
    let (from, to) = (out.from - 0.1, out.to + 0.1);
    let all: Vec<Beat> = beats
        .iter()
        .map(|&b| {
            // Between two steps, where the onset is strongest.
            let near = (b.saturating_sub(2)..(b + 3).min(onsets.len())).max_by(|x, y| onsets[*x].total_cmp(&onsets[*y])).unwrap_or(b);
            let (l, m, r) = (near.checked_sub(1).map_or(0., |i| onsets[i]), onsets[near], onsets.get(near + 1).copied().unwrap_or(0.));
            let bend = l - 2. * m + r;
            let shift = if m > 0.8 && bend < -1e-3 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0. };
            let place = if m > 0.8 { near as f32 + shift } else { b as f32 };
            Beat { at: place * step, clear: (strike(b) / 5.).clamp(0., 1.) }
        })
        .filter(|b| b.at >= from && b.at <= to)
        .collect();
    out.beats = all;
    if out.beats.len() < 6 {
        out.beats.clear();
        out.kind = kind(out, 0.);
        return;
    }
    // The tempo is what most of the song has: straight lines through sixteen beats each.
    let mut periods = Vec::new();
    let mut even = Vec::new();
    for (i, part) in out.beats.chunks(16).enumerate() {
        if let Some(g) = Grid::fit(part, i * 16) {
            periods.push(g.period);
            even.push((1. - g.off / g.period / 0.06).clamp(0., 1.));
        }
    }
    if periods.is_empty() {
        out.beats.clear();
        out.kind = kind(out, 0.);
        return;
    }
    out.bpm = 60. / rank(&periods, 0.5);
    // A beat is one when more happens on it than elsewhere, and it comes evenly.
    let on = out.beats.iter().map(|b| b.clear * 5.).sum::<f32>() / out.beats.len() as f32;
    let mut between = 0.;
    for w in beats.windows(2) {
        // A third and two thirds of the way: neither on a beat nor on the half of one.
        between += strike(w[0] + (w[1] - w[0]) * 35 / 100) + strike(w[0] + (w[1] - w[0]) * 65 / 100);
    }
    between /= (beats.len() - 1).max(1) as f32 * 2.;
    let stands_out = ((on - between) / (on + between + 0.3)).clamp(0., 1.);
    // What hardly moves at all, a steady tone, has no beat however evenly it does so.
    let there = ((on - 0.25) / 0.2).clamp(0., 1.);
    let evenness = even.iter().sum::<f32>() / even.len() as f32;
    out.certain = ((stands_out - 0.12) / 0.4).clamp(0., 1.) * there * evenness * ((out.beats.len() as f32 - 6.) / 14.).clamp(0., 1.);
    out.kind = kind(out, out.certain);
}
fn kind(out: &Analysis, certain: f32) -> Kind {
    let (a, b) = ((out.from / ENERGY_STEP).ceil() as usize, (out.outro.max(out.from) / ENERGY_STEP) as usize);
    let inside: Vec<f32> = out.energy.get(a..b.max(a).min(out.energy.len())).unwrap_or_default().iter().map(|e| f32::from(*e) / 3. - 70.).collect();
    if certain >= 0.35 {
        return Kind::Beat;
    }
    if inside.len() < 8 {
        return Kind::Loose;
    }
    let range = rank(&inside, 0.95) - rank(&inside, 0.1);
    if out.pauses > 0.1 { Kind::Talk } else if range > 13. { Kind::Free } else { Kind::Loose }
}
