use crate::model::Settings;
use crate::spectrum::{Levels, Spectrum};
use rodio::Source;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Copy)]
pub struct Parameters {
    pub eq: [f32; 10],
    pub reverb: f32,
    pub echo: f32,
    pub distortion: f32,
    pub normalize: bool,
    /// Semitones up or down, on its own: the tempo does not move.
    pub pitch: f32,
    /// The playback speed. The song is resampled at it here, and the shifter takes
    /// back the pitch change that brings, so a faster song is not a higher one.
    pub speed: f32,
    /// Speed and pitch move together, as on a turntable: the shifter stays out of it
    /// and the pitch is whatever the speed makes it.
    pub linked: bool,
    /// Decibels before everything else.
    pub preamp: f32,
    /// From all left to all right.
    pub balance: f32,
    /// Where the echo, the reverb and the drive work, in hertz.
    pub ranges: [[f32; 2]; 3],
}
impl Default for Parameters {
    fn default() -> Self {
        Self { eq: [0.; 10], reverb: 0., echo: 0., distortion: 0., normalize: false, pitch: 0., speed: 1., linked: false, preamp: 0., balance: 0., ranges: [ALL_HZ; 3] }
    }
}
impl From<&Settings> for Parameters {
    fn from(s: &Settings) -> Self {
        Self {
            eq: s.eq,
            reverb: s.reverb,
            echo: s.echo,
            distortion: s.distortion,
            normalize: s.normalize,
            pitch: s.pitch,
            speed: s.speed,
            linked: s.linked(),
            balance: if s.balance.is_finite() { s.balance.clamp(-1., 1.) } else { 0. },
            ranges: s.ranges.map(tidy_range),
            preamp: if s.preamp.is_finite() { s.preamp.clamp(-12., 12.) } else { 0. },
        }
    }
}
impl Parameters {
    /// How far the shifter moves the sound: the pitch asked for, less what the
    /// speed's resampling adds.
    pub fn transpose(&self) -> f32 {
        if self.linked {
            return 0.;
        }
        let speed = self.speed.clamp(0.4, 2.5);
        self.pitch.clamp(-12., 12.) - 12. * speed.log2()
    }
}

/// Where a song is, in seconds of the song itself: written by the effects as they
/// take the song in, read by the engine. rodio's own clock counts what comes out, and
/// only learns of a new speed at the decoder's next span, which a stream never has.
#[derive(Clone, Default)]
pub struct Clock {
    at: Arc<std::sync::atomic::AtomicU64>,
    /// Frames of silence handed on while the song waited for data: heard, but no part
    /// of the song, so they do not move its place.
    silent: Arc<std::sync::atomic::AtomicU64>,
    /// A place the song is to be moved to when its sound is next taken, in microseconds
    /// and one more, or nothing (0). The output moves it there: nobody waits for that.
    wanted: Arc<std::sync::atomic::AtomicU64>,
    /// Why the last such move could not be made.
    failed: Arc<Mutex<Option<String>>>,
    /// How much further on the song is than what has come out of it says, in seconds: during
    /// a mix it may play at another tempo, or have begun elsewhere than at its start.
    ahead: Arc<std::sync::atomic::AtomicU64>,
}
impl Clock {
    /// Move the song to a place, as soon as its sound is next taken. Its place is said to
    /// be there at once.
    pub fn move_to(&self, seconds: f64) {
        let seconds = seconds.max(0.);
        self.set(seconds);
        self.wanted.store((seconds * 1e6) as u64 + 1, std::sync::atomic::Ordering::Release);
    }
    /// Why the song could not be moved where it was asked to, once.
    pub fn failed(&self) -> Option<String> {
        self.failed.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
    pub fn seconds(&self) -> f32 {
        f64::from_bits(self.at.load(std::sync::atomic::Ordering::Relaxed)) as f32
    }
    fn set(&self, seconds: f64) {
        self.at.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
    pub fn silent_frame(&self) {
        self.silent.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    pub fn silent(&self) -> u64 {
        self.silent.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Such a frame was thrown away before anybody heard it.
    pub(crate) fn unheard(&self) {
        // Only the thread of the output ever changes it.
        self.silent.store(self.silent().saturating_sub(1), std::sync::atomic::Ordering::Relaxed);
    }
    pub(crate) fn shift(&self, seconds: f64) {
        self.ahead.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

/// A fade in or out, moved along sample by sample as the song is heard, so pausing pauses
/// it and nothing steps. Equal power: two songs fading into each other stay as loud.
#[derive(Clone, Default)]
pub struct Fade(Arc<std::sync::atomic::AtomicU32>);
impl Fade {
    const IN: u32 = 1 << 30;
    const OUT: u32 = 2 << 30;
    fn set(&self, kind: u32, seconds: f32) {
        let millis = ((seconds.max(0.) * 1000.) as u32).min(60_000);
        self.0.store(kind | millis, std::sync::atomic::Ordering::Release);
    }
    pub fn come_in(&self, seconds: f32) {
        self.set(Self::IN, seconds);
    }
    pub fn go_out(&self, seconds: f32) {
        self.set(Self::OUT, seconds);
    }
    /// At full volume from here on.
    pub fn full(&self) {
        self.0.store(0, std::sync::atomic::Ordering::Release);
    }
}

/// Keeps the loudest moments under full scale. It turns the sound down just before they
/// come and lets go slowly, so a boost is heard as louder and not as broken.
pub(crate) struct Limiter {
    channels: usize,
    held: Vec<f32>,
    at: usize,
    ahead: usize,
    gain: f32,
    release: f32,
    /// The loudest frame still inside the window, and how old it is.
    peak: f32,
    age: usize,
    /// Frames of silence still to push through at the end.
    drain: usize,
    /// Not watching, it only hands the sound on, as much later.
    watching: bool,
}
impl Limiter {
    const CEILING: f32 = 0.985;
    pub(crate) fn new(channels: usize, rate: u32) -> Self {
        let ahead = (rate as usize / 200).max(8);
        Self { channels, held: vec![0.; ahead * channels], at: 0, ahead, gain: 1., release: 1. - (-1. / (0.12 * rate as f32)).exp(), peak: 0., age: 0, drain: ahead * channels, watching: true }
    }
    fn reset(&mut self) {
        self.held.fill(0.);
        (self.at, self.gain, self.peak, self.age, self.drain) = (0, 1., 0., 0, self.ahead * self.channels);
    }
    pub(crate) fn watch(&mut self, on: bool) {
        self.watching = on;
    }
    /// One sample in, the one from `ahead` frames ago out.
    pub(crate) fn push(&mut self, sample: f32, channel: usize) -> f32 {
        let out = std::mem::replace(&mut self.held[self.at], sample);
        self.at = (self.at + 1) % self.held.len();
        let loud = sample.abs();
        if loud >= self.peak {
            (self.peak, self.age) = (loud, 0);
        }
        if channel == 0 {
            self.age += 1;
            if self.age > self.ahead {
                // The loudest has passed; the next loudest still inside is found.
                self.peak = self.held.iter().fold(0f32, |m, v| m.max(v.abs()));
                self.age = 0;
            }
            let want = if self.watching && self.peak > Self::CEILING { Self::CEILING / self.peak } else { 1. };
            if want < self.gain {
                // Down within the look-ahead, up again over a tenth of a second.
                self.gain += (want - self.gain) * (6. / self.ahead as f32).min(1.);
            } else {
                self.gain += (want - self.gain) * self.release;
                if !self.watching && self.gain > 0.9999 {
                    self.gain = 1.;
                }
            }
        }
        (out * self.gain).clamp(-1., 1.)
    }
}

/// Playback speed: the song read at a moving point between its frames, along a cubic
/// through the four around it. It runs here rather than in rodio, which re-reads a
/// source's rate only at span boundaries: a streamed song has none, so a new speed
/// was never heard and only its pitch correction was. At a speed of one the song
/// passes through untouched.
struct Varispeed {
    channels: usize,
    speed: f64,
    /// How far between the middle two frames the next one is read.
    at: f64,
    /// Four frames, oldest first, interleaved. Empty while the song passes through.
    window: Vec<f32>,
    out: Vec<f32>,
    read: usize,
    /// Frames taken from the song.
    taken: u64,
    /// Samples of the current frame handed on so far, while passing through.
    part: usize,
    /// Frames of silence fed after the end.
    ended: usize,
}
impl Varispeed {
    fn new(channels: usize) -> Self {
        Self {
            channels,
            speed: 1.,
            at: 0.,
            window: Vec::with_capacity(channels * 4),
            out: Vec::with_capacity(channels),
            read: 0,
            taken: 0,
            part: 0,
            ended: 0,
        }
    }
    fn reset(&mut self, taken: u64) {
        self.window.clear();
        self.out.clear();
        (self.read, self.at, self.taken, self.part, self.ended) = (0, 0., taken, 0, 0);
    }
    /// One frame of the song into the window; silence once it has ended.
    fn pull(&mut self, song: &mut impl Iterator<Item = f32>) {
        if self.window.len() >= self.channels * 4 {
            self.window.drain(..self.channels);
        }
        let mut got = false;
        for _ in 0..self.channels {
            let sample = if self.ended == 0 { song.next() } else { None };
            got |= sample.is_some();
            self.window.push(sample.unwrap_or(0.));
        }
        if got {
            self.taken += 1
        } else {
            self.ended += 1
        }
    }
    fn next(&mut self, song: &mut impl Iterator<Item = f32>) -> Option<f32> {
        if self.read < self.out.len() {
            self.read += 1;
            return Some(self.out[self.read - 1]);
        }
        let c = self.channels;
        if self.window.is_empty() {
            // Only between two frames may the song stop passing through, or the
            // channels would trade places.
            if self.speed == 1. || self.part != 0 {
                let sample = song.next()?;
                self.part += 1;
                if self.part == c {
                    self.part = 0;
                    self.taken += 1;
                }
                return Some(sample);
            }
            self.pull(song);
            if self.ended > 0 {
                return None;
            }
            // The frame before the first is the first again, so nothing jumps.
            self.window.extend_from_within(..);
            self.pull(song);
            self.pull(song);
            self.at = 0.;
        }
        // The middle pair has run off the end of the song.
        if self.ended > 2 {
            return None;
        }
        let t = self.at as f32;
        let (t2, t3) = (t * t, t * t * t);
        self.out.clear();
        for ch in 0..c {
            let [a, b, d, e] = [0, 1, 2, 3].map(|i| self.window[i * c + ch]);
            let (before, after) = ((d - a) * 0.5, (e - b) * 0.5);
            self.out.push(
                (2. * t3 - 3. * t2 + 1.) * b
                    + (t3 - 2. * t2 + t) * before
                    + (3. * t2 - 2. * t3) * d
                    + (t3 - t2) * after,
            );
        }
        self.at += self.speed;
        while self.at >= 1. {
            self.at -= 1.;
            self.pull(song);
        }
        self.read = 1;
        self.out.first().copied()
    }
}

/// Frames the pitch shifter takes in and gives out at a time.
const SHIFT_BLOCK: usize = 512;

/// Independent pitch: the Signalsmith Stretch time-stretcher run at a time ratio of
/// one, transposing by the semitones asked for. One sample in, one sample out, a
/// fixed delay behind (a block plus the stretcher's own latency); off, it costs
/// nothing and delays nothing.
pub struct Shifter {
    stretch: Option<signalsmith_stretch::Stretch>,
    channels: usize,
    rate: u32,
    semitones: f32,
    input: Vec<f32>,
    output: Vec<f32>,
    read: usize,
    /// Silence still to feed after the song ends, so its last moment is heard.
    drain: usize,
}
impl Shifter {
    pub fn new(channels: usize, rate: u32) -> Self {
        Self {
            stretch: None,
            channels: channels.max(1),
            rate,
            semitones: 0.,
            input: Vec::with_capacity(SHIFT_BLOCK * channels.max(1)),
            output: Vec::new(),
            read: 0,
            drain: 0,
        }
    }
    pub fn active(&self) -> bool {
        self.semitones.abs() > 0.01
    }
    /// The delay, in frames, between a sample going in and coming back out.
    pub fn latency(&self) -> usize {
        self.stretch.as_ref().map_or(0, |s| SHIFT_BLOCK + s.input_latency() + s.output_latency())
    }
    pub fn set(&mut self, semitones: f32) {
        if (semitones - self.semitones).abs() < 0.001 {
            return;
        }
        let was = self.active();
        self.semitones = semitones;
        if !self.active() {
            return;
        }
        let (channels, rate) = (self.channels, self.rate);
        let stretch = self.stretch.get_or_insert_with(|| {
            // A phone gets the lighter analysis; the desktop the default one.
            if cfg!(any(target_os = "android", target_os = "ios")) {
                signalsmith_stretch::Stretch::preset_cheaper(channels as u32, rate)
            } else {
                signalsmith_stretch::Stretch::preset_default(channels as u32, rate)
            }
        });
        stretch.set_transpose_factor_semitones(semitones, None);
        if !was {
            self.reset();
        }
    }
    pub fn reset(&mut self) {
        if let Some(s) = &mut self.stretch {
            s.reset();
        }
        self.input.clear();
        self.output.clear();
        self.read = 0;
        self.drain = self.latency() * self.channels;
    }
    pub fn push(&mut self, sample: f32) -> f32 {
        self.input.push(sample);
        let out = self.output.get(self.read).copied().unwrap_or(0.);
        self.read += 1;
        if self.input.len() == SHIFT_BLOCK * self.channels
            && let Some(stretch) = &mut self.stretch
        {
            self.output.resize(self.input.len(), 0.);
            stretch.process(&self.input, &mut self.output);
            self.input.clear();
            self.read = 0;
        }
        out
    }
    /// After the song ends: the next sample of its tail, or nothing once it is out.
    pub fn drain(&mut self) -> Option<f32> {
        if !self.active() || self.drain == 0 {
            return None;
        }
        self.drain -= 1;
        Some(self.push(0.))
    }
}

/// Freeverb's tunings at 44.1 kHz: eight combs and four allpasses per channel, the
/// right channel's a little longer so the two sides do not match.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

struct Comb {
    buffer: Vec<f32>,
    at: usize,
    store: f32,
}
impl Comb {
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buffer[self.at];
        self.store = out * (1. - damp) + self.store * damp;
        self.buffer[self.at] = input + self.store * feedback;
        self.at = (self.at + 1) % self.buffer.len();
        out
    }
}
struct Allpass {
    buffer: Vec<f32>,
    at: usize,
}
impl Allpass {
    fn process(&mut self, input: f32) -> f32 {
        let held = self.buffer[self.at];
        self.buffer[self.at] = input + held * 0.5;
        self.at = (self.at + 1) % self.buffer.len();
        held - input
    }
}

/// A Freeverb-style room: parallel damped combs into series allpasses, one bank per
/// channel. `amount` (0 to 1) sets both how much of the room is heard and how large
/// it is.
pub struct Reverb {
    banks: Vec<(Vec<Comb>, Vec<Allpass>)>,
}
impl Reverb {
    pub fn new(channels: usize, rate: u32) -> Self {
        let scale = |n: usize, ch: usize| {
            (((n + if ch % 2 == 1 { STEREO_SPREAD } else { 0 }) as f64) * f64::from(rate) / 44_100.)
                .round()
                .max(1.) as usize
        };
        let banks = (0..channels.max(1))
            .map(|ch| {
                (
                    COMBS.iter().map(|&n| Comb { buffer: vec![0.; scale(n, ch)], at: 0, store: 0. }).collect(),
                    ALLPASSES.iter().map(|&n| Allpass { buffer: vec![0.; scale(n, ch)], at: 0 }).collect(),
                )
            })
            .collect();
        Self { banks }
    }
    /// The wet signal for one sample of one channel.
    pub fn process(&mut self, channel: usize, input: f32, amount: f32) -> f32 {
        let amount = amount.clamp(0., 1.);
        // Freeverb's room 0.5 to 0.9 maps to feedback 0.84 to 0.952.
        let feedback = (0.5 + 0.4 * amount) * 0.28 + 0.7;
        let damp = 0.2;
        let banks = self.banks.len();
        let (combs, allpasses) = &mut self.banks[channel % banks];
        let input = input * 0.015;
        let mut out: f32 = combs.iter_mut().map(|c| c.process(input, feedback, damp)).sum();
        for a in allpasses.iter_mut() {
            out = a.process(out);
        }
        out * 3. * amount
    }
    pub fn clear(&mut self) {
        for (combs, allpasses) in &mut self.banks {
            for c in combs {
                c.buffer.fill(0.);
                c.store = 0.;
            }
            for a in allpasses {
                a.buffer.fill(0.);
            }
        }
    }
}

/// Riff's loudness rule: aim the running level at -17 dBFS, never more than 9 dB
/// up or down, and change slowly enough that the music does not pump.
pub struct Leveller {
    mean_square: f32,
    gain: f32,
}
impl Default for Leveller {
    fn default() -> Self {
        Self {
            mean_square: 0.,
            gain: 1.,
        }
    }
}
impl Leveller {
    const TARGET: f32 = 0.141_25; // -17 dBFS
    const MIN_GAIN: f32 = 0.354_8; // -9 dB
    const MAX_GAIN: f32 = 2.818_4; // +9 dB
    pub fn apply(&mut self, sample: f32) -> f32 {
        // About two seconds of memory for the level, a fifth of a second for the gain.
        self.mean_square = self.mean_square * 0.999_99 + sample * sample * 0.000_01;
        if self.mean_square > 1e-6 {
            let wanted = (Self::TARGET / self.mean_square.sqrt()).clamp(Self::MIN_GAIN, Self::MAX_GAIN);
            self.gain += (wanted - self.gain) * 0.000_1;
        }
        limit(sample * self.gain)
    }
}
/// A soft limiter: transparent below -0.5 dB, a gentle knee above it, never past full scale.
pub fn limit(sample: f32) -> f32 {
    const KNEE: f32 = 0.944;
    let magnitude = sample.abs();
    if magnitude <= KNEE {
        return sample;
    }
    let over = magnitude - KNEE;
    let shaped = KNEE + (1. - KNEE) * (over / (1. - KNEE)).tanh();
    shaped.copysign(sample)
}
#[derive(Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}
impl Default for Biquad {
    fn default() -> Self {
        Self {
            b: [1., 0., 0.],
            a: [0., 0.],
        }
    }
}
impl Biquad {
    fn peaking(rate: f32, frequency: f32, gain: f32) -> Self {
        if gain.abs() < 0.01 {
            return Self::default();
        }
        let a = 10f32.powf(gain.clamp(-12., 12.) / 40.);
        let w = 2. * std::f32::consts::PI * frequency.min(rate * 0.44) / rate;
        let alpha = w.sin() / 2.;
        let norm = 1. + alpha / a;
        Self {
            b: [
                (1. + alpha * a) / norm,
                (-2. * w.cos()) / norm,
                (1. - alpha * a) / norm,
            ],
            a: [(-2. * w.cos()) / norm, (1. - alpha / a) / norm],
        }
    }
}
/// A transition's hand on the sound of one song, after everything else: how loud it is, and
/// how much bass it has. It comes as late as the shifter makes the song.
#[derive(Default)]
struct Hand {
    turn: crate::mix::Turn,
    /// The song waits for its turn: nothing of it is heard, and nothing is counted.
    waiting: bool,
    on: bool,
    late: std::collections::VecDeque<(f32, f32)>,
    gain: f32,
    bass: f32,
    b: [f32; 3],
    a: [f32; 2],
    z: Vec<[f32; 2]>,
    tick: u32,
}
impl Hand {
    const HZ: f32 = 180.;
    /// Before every frame.
    fn look(&mut self, rate: f32, channels: usize, late: usize) {
        let now = self.turn.shape();
        if now.is_none() && !self.on {
            return;
        }
        if !self.on {
            self.on = true;
            self.z = vec![[0.; 2]; channels];
            (self.bass, self.tick) = (f32::NAN, 0);
        }
        self.late.push_back(now.unwrap_or((1., 0.)));
        while self.late.len() > late + 1 {
            self.late.pop_front();
        }
        let (gain, bass) = if self.late.len() > late { self.late[0] } else { (1., 0.) };
        self.gain = gain;
        if self.tick.is_multiple_of(32) && bass != self.bass {
            self.shelf(rate, bass);
        }
        self.tick = self.tick.wrapping_add(1);
        // As it was, and the filter has nothing left to say.
        if now.is_none() && gain == 1. && self.bass == 0. && self.late.iter().all(|v| *v == (1., 0.)) && self.z.iter().flatten().all(|v| v.abs() < 1e-6) {
            self.on = false;
            self.late.clear();
        }
    }
    fn shelf(&mut self, rate: f32, db: f32) {
        self.bass = db;
        let a = 10f32.powf(db / 40.);
        let (sin, cos) = (std::f32::consts::TAU * Self::HZ / rate).sin_cos();
        let k = 2. * a.sqrt() * sin * std::f32::consts::FRAC_1_SQRT_2;
        let n = (a + 1.) + (a - 1.) * cos + k;
        self.b = [a * ((a + 1.) - (a - 1.) * cos + k) / n, 2. * a * ((a - 1.) - (a + 1.) * cos) / n, a * ((a + 1.) - (a - 1.) * cos - k) / n];
        self.a = [-2. * ((a - 1.) + (a + 1.) * cos) / n, ((a + 1.) + (a - 1.) * cos - k) / n];
    }
    fn apply(&mut self, x: f32, channel: usize) -> f32 {
        let z = &mut self.z[channel];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y * self.gain
    }
}
/// One filter of the second order, with what it remembers of one channel.
#[derive(Clone, Copy, Default)]
struct Second {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}
impl Second {
    /// `kind` 0 lets the low through, 1 the high, 2 everything, turned as the two together
    /// turn it.
    fn new(rate: f64, hz: f64, kind: u8) -> Self {
        let w = std::f64::consts::TAU * hz.clamp(5., rate * 0.49) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin * std::f64::consts::FRAC_1_SQRT_2;
        let n = 1. + alpha;
        let b = match kind {
            0 => [(1. - cos) / 2., 1. - cos, (1. - cos) / 2.],
            1 => [(1. + cos) / 2., -(1. + cos), (1. + cos) / 2.],
            _ => [1. - alpha, -2. * cos, 1. + alpha],
        };
        Self { b: b.map(|v| v / n), a: [-2. * cos / n, (1. - alpha) / n], z: [0.; 2] }
    }
    fn push(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The whole of hearing: an effect on it is an effect on everything.
pub const ALL_HZ: [f32; 2] = [20., 20_000.];
/// Whether a range leaves nothing out.
pub fn everything(range: [f32; 2]) -> bool {
    range[0] <= ALL_HZ[0] + 1. && range[1] >= ALL_HZ[1] - 100.
}
/// A range as it can be used: in order, inside hearing, and at least half an octave wide.
pub fn tidy_range(range: [f32; 2]) -> [f32; 2] {
    let [a, b] = range.map(|v| if v.is_finite() { v.clamp(ALL_HZ[0], ALL_HZ[1]) } else { ALL_HZ[0] });
    let (low, high) = (a.min(b), a.max(b));
    let high = high.max(low * 1.4).min(ALL_HZ[1]);
    [low.min(high / 1.4), high]
}

/// Takes a range of frequencies out of the sound and leaves the rest beside it. Put back
/// together untouched they are as loud as before at every frequency.
#[derive(Clone)]
struct Part {
    low: [Second; 2],
    above: [Second; 2],
    turn: Second,
    mid: [Second; 2],
    high: [Second; 2],
}
impl Part {
    fn new(rate: f64, [from, to]: [f32; 2]) -> Self {
        let pair = |hz: f32, kind| [Second::new(rate, f64::from(hz), kind); 2];
        Self { low: pair(from, 0), above: pair(from, 1), turn: Second::new(rate, f64::from(to), 2), mid: pair(to, 0), high: pair(to, 1) }
    }
    /// The range, and everything else.
    fn split(&mut self, x: f32) -> (f32, f32) {
        let through = |f: &mut [Second; 2], x: f64| {
            let once = f[0].push(x);
            f[1].push(once)
        };
        let x = f64::from(x);
        let low = through(&mut self.low, x);
        let above = through(&mut self.above, x);
        let mid = through(&mut self.mid, above);
        let high = through(&mut self.high, above);
        (mid as f32, (self.turn.push(low) + high) as f32)
    }
}

/// An effect's range for each channel, when it has one.
#[derive(Default)]
struct Ranged {
    range: [f32; 2],
    parts: Vec<Part>,
}
impl Ranged {
    fn set(&mut self, range: [f32; 2], rate: u32, channels: usize) {
        if self.range == range {
            return;
        }
        self.range = range;
        self.parts = if everything(range) { Vec::new() } else { vec![Part::new(f64::from(rate), tidy_range(range)); channels] };
    }
    /// What the effect is to hear of this sample, and what passes it by.
    fn split(&mut self, channel: usize, sample: f32) -> (f32, f32) {
        match self.parts.get_mut(channel) {
            Some(p) => p.split(sample),
            None => (sample, 0.),
        }
    }
    fn clear(&mut self) {
        for p in &mut self.parts {
            for f in p.low.iter_mut().chain(&mut p.above).chain(&mut p.mid).chain(&mut p.high).chain([&mut p.turn]) {
                f.z = [0.; 2];
            }
        }
    }
}

pub struct Effects<S> {
    inner: S,
    control: Arc<Mutex<Parameters>>,
    settings: Parameters,
    equalizer_enabled: bool,
    eq: [Biquad; 10],
    history: Vec<[[f32; 2]; 10]>,
    delay: Vec<f32>,
    cursor: usize,
    channel: usize,
    varispeed: Varispeed,
    clock: Clock,
    shifter: Shifter,
    /// Made the first time the reverb is turned up.
    reverb: Option<Reverb>,
    /// Where each effect works: echo, reverb, drive.
    ranged: [Ranged; 3],
    tick: usize,
    spectrum: Spectrum,
    levels: Arc<Mutex<Levels>>,
    measured: u64,
    leveller: Leveller,
    limiter: Limiter,
    limiting: bool,
    /// The preamp as a factor.
    preamp: f32,
    /// Told of the first sample this song gives.
    started: Arc<std::sync::atomic::AtomicBool>,
    fade: Fade,
    /// The fade being done: what it is, how many frames it has, and how far it is.
    fading: (u32, f32, f32),
    fade_gain: f32,
    hand: Hand,
    heard: usize,
    /// Whether any bars are on screen, looked up every 1024 samples.
    watched: bool,
}
/// What the ten bands together do to a tone of this pitch, in decibels.
pub fn response(eq: &[f32; 10], hz: f32) -> f32 {
    const RATE: f32 = 48_000.;
    let w = std::f32::consts::TAU * hz.clamp(1., RATE * 0.49) / RATE;
    let mut db = 0.;
    for (i, gain) in eq.iter().enumerate() {
        if gain.abs() < 0.01 {
            continue;
        }
        let b = Biquad::peaking(RATE, 31.25 * 2f32.powi(i as i32), *gain);
        // |H|² of a second order section, with cos and sin of one and two steps.
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2. * w).sin_cos();
        let size = |x0: f32, x1: f32, x2: f32| (x0 + x1 * c1 + x2 * c2).powi(2) + (x1 * s1 + x2 * s2).powi(2);
        db += 10. * (size(b.b[0], b.b[1], b.b[2]) / size(1., b.a[0], b.a[1]).max(1e-12)).max(1e-12).log10();
    }
    db
}

impl<S: Source> Effects<S> {
    pub fn new(inner: S, control: Arc<Mutex<Parameters>>, levels: Arc<Mutex<Levels>>) -> Self {
        let channels = inner.channels().get() as usize;
        let rate = inner.sample_rate().get() as usize;
        Self {
            inner,
            control,
            settings: Parameters::default(),
            equalizer_enabled: false,
            eq: [Biquad::default(); 10],
            history: vec![[[0.; 2]; 10]; channels],
            delay: vec![0.; rate * channels],
            cursor: 0,
            channel: 0,
            varispeed: Varispeed::new(channels),
            clock: Clock::default(),
            shifter: Shifter::new(channels, rate as u32),
            reverb: None,
            ranged: Default::default(),
            tick: 0,
            spectrum: Spectrum::new(channels).with_stride(8),
            levels,
            measured: 0,
            leveller: Leveller::default(),
            limiter: Limiter::new(channels.max(1), rate as u32),
            limiting: false,
            preamp: 1.,
            started: Arc::default(),
            fade: Fade::default(),
            fading: (0, 0., 0.),
            fade_gain: 1.,
            hand: Hand::default(),
            heard: 0,
            watched: crate::spectrum::watched(),
        }
    }
    /// Keep this clock at the song's place.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }
    pub fn with_fade(mut self, fade: Fade) -> Self {
        self.fade = fade;
        self
    }
    /// The part this song has in a transition.
    pub fn with_turn(mut self, turn: crate::mix::Turn) -> Self {
        self.hand.turn = turn;
        self
    }
    /// The flag that goes up with the song's first sample.
    pub fn with_start(mut self, started: Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.started = started;
        self
    }
    /// Whether anything is done to the sound that could make it too loud.
    fn shaped(&self) -> bool {
        self.equalizer_enabled
            || self.settings.preamp != 0.
            || self.settings.echo != 0.
            || self.settings.reverb != 0.
            || self.settings.distortion != 0.
    }
    /// How loud the fade has this sample. None once it has faded out.
    fn faded(&mut self) -> Option<f32> {
        let channels = self.history.len();
        if self.heard.is_multiple_of(channels) {
            let asked = self.fade.0.load(std::sync::atomic::Ordering::Acquire);
            if asked != self.fading.0 {
                let frames = (asked & 0x3FFF_FFFF) as f32 / 1000. * self.inner.sample_rate().get() as f32;
                self.fading = (asked, frames, 0.);
            }
            let (asked, frames, at) = self.fading;
            let x = if frames > 0. { (at / frames).min(1.) } else { 1. };
            self.fade_gain = match asked & !0x3FFF_FFFF {
                Fade::IN => (x * std::f32::consts::FRAC_PI_2).sin(),
                Fade::OUT if x >= 1. => return None,
                Fade::OUT => (x * std::f32::consts::FRAC_PI_2).cos(),
                _ => 1.,
            };
            self.fading.2 = at + 1.;
        }
        self.heard = self.heard.wrapping_add(1);
        Some(self.fade_gain)
    }
    /// The place in the song being heard: what has been taken in, less what the
    /// shifter still holds.
    fn tell_the_time(&self) {
        // The place asked for is the place, until the song is moved there.
        if self.clock.wanted.load(std::sync::atomic::Ordering::Acquire) != 0 {
            return;
        }
        let rate = f64::from(self.inner.sample_rate().get());
        let held = if self.shifter.active() {
            self.shifter.latency() as f64 * self.varispeed.speed
        } else {
            0.
        };
        self.clock.set(((self.varispeed.taken as f64 - held - self.clock.silent() as f64) / rate + f64::from_bits(self.clock.ahead.load(std::sync::atomic::Ordering::Relaxed))).max(0.));
    }
    /// Hand the analyser one sample of what is actually being sent to the device,
    /// and publish a reading every eighth window: about forty times a second at
    /// any rate a recording plays at, which is more often than the bars are
    /// redrawn and far too rare to hear.
    fn analyse(&mut self, sample: f32) {
        if !self.watched {
            return;
        }
        self.spectrum.push(sample);
        self.measured += 1;
        if !self.measured.is_multiple_of(8) {
            return;
        }
        if let Ok(mut published) = self.levels.try_lock() {
            *published = Levels {
                bins: *self.spectrum.bins(),
                windows: self.spectrum.windows(),
            };
        }
    }
}
impl<S: Source> Iterator for Effects<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let channel = self.heard % self.history.len();
        if channel == 0 {
            self.hand.waiting = self.hand.turn.waits();
        }
        if self.hand.waiting {
            self.heard = self.heard.wrapping_add(1);
            return self.inner.next().map(|_| 0.);
        }
        self.started.store(true, std::sync::atomic::Ordering::Release);
        let wanted = self.clock.wanted.swap(0, std::sync::atomic::Ordering::AcqRel);
        if wanted != 0
            && let Err(e) = self.try_seek(Duration::from_micros(wanted - 1))
        {
            *self.clock.failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string());
        }
        let mut sample = self.shape()?;
        if channel == 0 {
            let late = if self.shifter.active() { self.shifter.latency() } else { 0 };
            self.hand.look(self.inner.sample_rate().get() as f32, self.history.len(), late);
        }
        if self.hand.on {
            sample = self.hand.apply(sample, channel);
        }
        let mut gain = self.faded()?;
        // The side turned away from grows quieter; the other stays as it is.
        let balance = self.settings.balance;
        if balance != 0. && self.history.len() == 2 && (channel == 0) == (balance > 0.) {
            gain *= 1. - balance.abs();
        }
        Some(if gain == 1. { sample } else { sample * gain })
    }
}
impl<S: Source> Effects<S> {
    fn shape(&mut self) -> Option<f32> {
        if self.tick == 0
            && let Ok(settings) = self.control.try_lock()
        {
            if self.settings.eq != settings.eq {
                self.equalizer_enabled = settings.eq.iter().any(|v| v.abs() > 0.01);
                for (i, freq) in [
                    31., 62., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
                ]
                .into_iter()
                .enumerate()
                {
                    self.eq[i] = Biquad::peaking(
                        self.inner.sample_rate().get() as f32,
                        freq,
                        settings.eq[i],
                    );
                }
            }
            self.settings = *settings;
            let rate = self.inner.sample_rate().get();
            for (i, range) in self.settings.ranges.into_iter().enumerate() {
                self.ranged[i].set(range, rate, self.history.len());
            }
            self.preamp = 10f32.powf(self.settings.preamp / 20.);
            self.shifter.set(self.settings.transpose());
            self.varispeed.speed = f64::from(self.settings.speed.clamp(0.4, 2.5));
        }
        if self.tick == 0 {
            self.watched = crate::spectrum::watched();
        }
        if self.tick.is_multiple_of(256) {
            self.tell_the_time();
        }
        let mut sample = match self.varispeed.next(&mut self.inner) {
            Some(sample) => sample,
            // The song is over, but a shifted song still has its last moment inside
            // the shifter.
            None => {
                let tail = match self.shifter.drain() {
                    Some(tail) => tail,
                    // And a limited one has its last few milliseconds in the limiter.
                    None if self.limiting && self.limiter.drain > 0 => {
                        self.limiter.drain -= 1;
                        0.
                    }
                    None => return None,
                };
                let channel = self.channel;
                self.channel = (self.channel + 1) % self.history.len();
                return Some(if self.limiting { self.limiter.push(tail, channel) } else { tail.clamp(-1., 1.) });
            }
        };
        self.tick = (self.tick + 1) % 1024;
        if self.shifter.active() {
            sample = self.shifter.push(sample);
        }
        if self.settings.normalize {
            sample = self.leveller.apply(sample);
        }
        // Once the sound has been shaped it stays in the limiter to the end of the song:
        // leaving would skip the few milliseconds it holds.
        self.limiting |= self.shaped();
        if !self.limiting {
            self.channel = (self.channel + 1) % self.history.len();
            self.analyse(sample);
            return Some(sample);
        }
        if self.settings.preamp != 0. {
            sample *= self.preamp;
        }
        if self.equalizer_enabled {
            for (eq, state) in self.eq.iter().zip(self.history[self.channel].iter_mut()) {
                let out = eq.b[0] * sample + state[0];
                state[0] = eq.b[1] * sample - eq.a[0] * out + state[1];
                state[1] = eq.b[2] * sample - eq.a[1] * out;
                sample = out;
            }
        }
        let channels = self.history.len();
        let rate = self.inner.sample_rate().get() as usize;
        let read = |ms: usize| {
            self.delay[(self.cursor + self.delay.len()
                - (rate * channels * ms / 1000).min(self.delay.len() - 1))
                % self.delay.len()]
        };
        let echo = read(320) * self.settings.echo * 0.5;
        let (into_echo, _) = self.ranged[0].split(self.channel, sample);
        self.delay[self.cursor] = (into_echo + echo).clamp(-1.5, 1.5);
        let reverb = if self.settings.reverb > 0.0001 {
            let rate = self.inner.sample_rate().get();
            let room = self.reverb.get_or_insert_with(|| Reverb::new(channels, rate));
            let (into_room, _) = self.ranged[1].split(self.channel, sample);
            room.process(self.channel, into_room, self.settings.reverb)
        } else {
            0.
        };
        // The dry sound gives a little room to the wet, so a full reverb is not louder.
        sample = sample * (1. - 0.25 * self.settings.reverb) + echo + reverb;
        let drive = self.settings.distortion;
        if drive > 0.0001 {
            // Only the range is driven; the rest goes round it untouched.
            let (hot, rest) = self.ranged[2].split(self.channel, sample);
            sample = rest + hot * (1. - drive) + (hot * (1. + drive * 15.)).tanh() * drive;
        }
        self.cursor = (self.cursor + 1) % self.delay.len();
        let channel = self.channel;
        self.channel = (self.channel + 1) % channels;
        let out = self.limiter.push(if sample.is_finite() { sample.clamp(-16., 16.) } else { 0. }, channel);
        self.analyse(out);
        Some(out)
    }
}
impl<S: Source> Source for Effects<S> {
    /// None: neither the rate nor the channels change from start to end (the speed is
    /// applied here), so the mixer converts the song in one unbroken run.
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        self.inner.channels()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.inner.try_seek(pos)?;
        let rate = f64::from(self.inner.sample_rate().get());
        self.varispeed.reset((pos.as_secs_f64() * rate) as u64);
        self.clock.silent.store(0, std::sync::atomic::Ordering::Relaxed);
        self.clock.set(pos.as_secs_f64());
        self.delay.fill(0.);
        self.history.fill([[0.; 2]; 10]);
        self.cursor = 0;
        self.channel = 0;
        self.heard = 0;
        self.limiter.reset();
        self.limiting = false;
        self.shifter.reset();
        self.hand.on = false;
        self.hand.late.clear();
        if let Some(room) = &mut self.reverb {
            room.clear();
        }
        self.ranged.iter_mut().for_each(Ranged::clear);
        // A jump in the song leaves the old sound in the analyser's window, and
        // the bars would keep dancing to a part of the song that has gone.
        self.spectrum = Spectrum::new(self.history.len()).with_stride(8);
        Ok(())
    }
}
/// What is heard, measured: level, pitch, tempo, gaps, clicks and clipping.
#[cfg(test)]
mod listening {
    use super::*;

    const RATE: usize = 48_000;
    struct Sound(Vec<f32>, usize);
    impl Iterator for Sound {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            self.1 += 1;
            self.0.get(self.1 - 1).copied()
        }
    }
    impl Source for Sound {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> rodio::ChannelCount {
            rodio::ChannelCount::new(2).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            rodio::SampleRate::new(RATE as u32).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }
    fn tone(hz: f32, seconds: f32, level: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize)
            .flat_map(|i| [(i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * level; 2])
            .collect()
    }
    fn noise(seed: u64, seconds: f32) -> Vec<f32> {
        let mut rng = fastrand::Rng::with_seed(seed);
        (0..(seconds * RATE as f32) as usize).flat_map(|_| [(rng.f32() - 0.5) * 0.6; 2]).collect()
    }
    fn effects(sound: Vec<f32>, p: Parameters) -> Effects<Sound> {
        Effects::new(Sound(sound, 0), Arc::new(Mutex::new(p)), Arc::default())
    }
    fn level(s: &[f32]) -> f32 {
        10. * (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).max(1e-12).log10()
    }
    fn pitch(s: &[f32]) -> f32 {
        let left: Vec<f32> = s.iter().step_by(2).copied().collect();
        left.windows(2).filter(|w| w[0] <= 0. && w[1] > 0.).count() as f32 * RATE as f32 / left.len() as f32
    }

    #[test]
    fn two_songs_fading_into_each_other_stay_as_loud() {
        let (a, b) = (Fade::default(), Fade::default());
        let mut one = effects(noise(1, 8.), Parameters::default()).with_fade(a.clone());
        let mut two = effects(noise(2, 8.), Parameters::default()).with_fade(b.clone());
        let before: Vec<f32> = one.by_ref().take(RATE * 2).collect();
        a.go_out(4.);
        b.come_in(4.);
        let mix: Vec<f32> = (0..RATE * 2 * 4).map(|_| one.next().unwrap_or(0.) + two.next().unwrap_or(0.)).collect();
        for (i, part) in mix.chunks(RATE / 2).enumerate() {
            let off = level(part) - level(&before);
            assert!(off.abs() < 1., "{off:.2} dB at {i}");
        }
        assert!(one.next().is_none(), "the old song is gone");
        assert!((level(&two.take(RATE).collect::<Vec<_>>()) - level(&before)).abs() < 0.5);
    }

    #[test]
    fn a_fade_neither_steps_nor_runs_on_while_nothing_is_heard() {
        let fade = Fade::default();
        let mut song = effects(vec![0.5; RATE * 2 * 4], Parameters::default()).with_fade(fade.clone());
        fade.come_in(1.);
        let half: Vec<f32> = song.by_ref().take(RATE).collect();
        assert!((half[half.len() - 1] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01, "half way in is -3 dB");
        let biggest = half.windows(4).map(|w| (w[2] - w[0]).abs()).fold(0., f32::max);
        assert!(biggest < 0.0001, "{biggest}");
        // Nobody pulled for a while; it goes on from where it was.
        std::thread::sleep(Duration::from_millis(50));
        let next = song.next().unwrap();
        assert!((next - half[half.len() - 1]).abs() < 0.001);
        fade.full();
        song.next();
        assert_eq!(song.next(), Some(0.5));
        fade.go_out(0.);
        song.next();
        song.next();
        assert_eq!(song.next(), None);
    }

    #[test]
    fn faster_is_higher_and_slower_is_deeper_while_they_are_one() {
        for speed in [0.5f32, 0.75, 0.9, 1., 1.1, 1.5, 2.] {
            let mut s = Settings::default();
            s.set_speed(speed);
            let heard: Vec<f32> = effects(tone(440., 6., 0.3), Parameters::from(&s)).collect();
            let seconds = heard.len() as f32 / RATE as f32 / 2.;
            assert!((seconds - 6. / speed).abs() < 0.05, "{speed}: {seconds} s");
            let hz = pitch(&heard[RATE / 2..heard.len() - RATE / 2]);
            assert!((hz - 440. * speed).abs() < 440. * speed * 0.01, "{speed}: {hz} Hz");
        }
        let mut s = Settings::default();
        s.set_linked(false);
        s.set_speed(1.5);
        let heard: Vec<f32> = effects(tone(440., 6., 0.3), Parameters::from(&s)).collect();
        let hz = pitch(&heard[RATE..heard.len() - RATE]);
        assert!((hz - 440.).abs() < 9., "parted, the pitch stays: {hz}");
    }

    #[test]
    fn a_boost_is_louder_and_never_clips_or_clicks() {
        for (preamp, eq) in [(12., [0.; 10]), (0., [12.; 10]), (6., [12., 0., 0., 12., 0., 0., 0., 0., 0., 0.])] {
            let p = Parameters { preamp, eq, ..Parameters::default() };
            // Quiet, then loud, then quiet: the limiter has to come and go.
            let mut sound = tone(200., 1., 0.1);
            sound.extend(tone(200., 1., 0.9));
            sound.extend(tone(200., 1., 0.1));
            let length = sound.len();
            let heard: Vec<f32> = effects(sound, p).collect();
            let peak = heard.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak <= 1., "{peak}");
            let over = heard.iter().filter(|v| v.abs() >= 0.9999).count();
            assert!(over < 40, "{over} samples at full scale");
            assert!(heard.len() >= length && heard.len() < length + RATE / 50, "nothing of the song is lost");
            // A sine's own steepest step, at full level, and a little more.
            let steepest = heard.windows(4).map(|w| (w[2] - w[0]).abs()).fold(0., f32::max);
            assert!(steepest < 200. * std::f32::consts::TAU / RATE as f32 * 1.6, "{steepest}");
        }
    }

    #[test]
    fn the_curve_drawn_is_the_curve_heard() {
        let eq = [0., 4., 0., -6., 0., 9., 0., 0., -3., 0.];
        for hz in [62.5, 250., 1000., 3000., 8000.] {
            let heard: Vec<f32> = effects(tone(hz, 2., 0.2), Parameters { eq, ..Parameters::default() }).collect();
            let got = level(&heard[RATE..RATE * 3]) - level(&tone(hz, 1., 0.2));
            let drawn = response(&eq, hz);
            assert!((got - drawn).abs() < 0.4, "{hz} Hz: {got:.2} heard, {drawn:.2} drawn");
        }
        assert_eq!(response(&[0.; 10], 440.), 0.);
    }

    /// How loud one tone is inside a sound.
    fn part(heard: &[f32], hz: f32) -> f32 {
        let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
        let (mut re, mut im) = (0f64, 0f64);
        for (i, v) in left.iter().enumerate() {
            let w = f64::from(hz) * std::f64::consts::TAU * i as f64 / RATE as f64;
            re += f64::from(*v) * w.cos();
            im += f64::from(*v) * w.sin();
        }
        (20. * (2. * (re * re + im * im).sqrt() / left.len() as f64).max(1e-9).log10()) as f32
    }

    #[test]
    fn a_range_taken_out_and_put_back_changes_nothing() {
        for range in [[20., 250.], [250., 4000.], [2000., 20_000.], [20., 20_000.], [100., 141.]] {
            for hz in [40f32, 90., 250., 700., 2000., 5000., 12_000.] {
                let mut p = Part::new(RATE as f64, range);
                let sound = tone(hz, 1., 0.5);
                let out: Vec<f32> = sound.iter().step_by(2).flat_map(|v| { let (a, b) = p.split(*v); [a + b; 2] }).collect();
                let off = part(&out[RATE..], hz) - part(&sound[RATE..], hz);
                assert!(off.abs() < 0.1, "{range:?} at {hz} Hz: {off} dB");
            }
        }
    }

    #[test]
    fn drive_on_the_bass_leaves_the_rest_alone() {
        let both = |range: [f32; 2]| {
            let sound: Vec<f32> = tone(60., 2., 0.3).iter().zip(tone(5000., 2., 0.3)).map(|(a, b)| a + b).collect();
            let p = Parameters { distortion: 0.8, ranges: [ALL_HZ, ALL_HZ, range], ..Parameters::default() };
            let heard: Vec<f32> = effects(sound, p).collect();
            let heard = &heard[RATE..RATE * 3];
            // The third harmonic of each, which only drive puts there.
            (part(heard, 180.), part(heard, 15_000.), part(heard, 5000.))
        };
        let (bass, treble, plain) = both([20., 250.]);
        assert!(bass > -25. && treble < -60., "bass only: {bass} {treble}");
        // The limiter takes a little off everything: the driven bass is louder than before.
        assert!((plain - 20. * 0.3f32.log10()).abs() < 2., "the treble is as loud as it was: {plain}");
        let (bass, treble, _) = both([2000., 20_000.]);
        assert!(bass < -45. && treble > -35., "treble only: {bass} {treble}");
        let (bass, _, _) = both(ALL_HZ);
        assert!(bass > -40., "everything");
    }

    #[test]
    fn an_echo_of_the_treble_has_no_bass_in_it() {
        let mut sound: Vec<f32> = tone(60., 0.2, 0.4).iter().zip(tone(5000., 0.2, 0.4)).map(|(a, b)| a + b).collect();
        sound.resize(RATE * 2, 0.);
        let p = Parameters { echo: 1., ranges: [[2000., 20_000.], ALL_HZ, ALL_HZ], ..Parameters::default() };
        let heard: Vec<f32> = effects(sound, p).collect();
        // The echo comes 320 ms later, when the song itself is silent.
        let echo = &heard[RATE * 2 * 36 / 100..RATE * 2 * 50 / 100];
        assert!(part(echo, 5000.) > -25. && part(echo, 60.) < -55., "{} {}", part(echo, 5000.), part(echo, 60.));
    }

    #[test]
    fn a_range_is_always_one_that_can_be_used() {
        assert_eq!(tidy_range([500., 100.]), [100., 500.]);
        assert_eq!(tidy_range([f32::NAN, 99_999.]), ALL_HZ);
        let [low, high] = tidy_range([20_000., 20_000.]);
        assert!(high <= 20_000. && high / low > 1.39);
        assert!(everything(ALL_HZ) && !everything([20., 250.]) && !everything([250., 20_000.]));
    }

    #[test]
    fn a_song_nothing_is_done_to_comes_out_as_it_went_in() {
        let sound = noise(3, 1.);
        let heard: Vec<f32> = effects(sound.clone(), Parameters::default()).collect();
        assert_eq!(heard, sound);
    }

    #[test]
    fn one_song_behind_another_leaves_no_gap() {
        // One tone cut in two, as the songs of a live record are: put back together it
        // is the same tone, with no click where it was cut.
        let whole = tone(440., 2., 0.5);
        let cut = RATE + RATE / 7 * 2;
        let (send, mut heard) = rodio::queue::queue(false);
        let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        send.append(effects(whole[..cut].to_vec(), Parameters::default()));
        send.append(effects(whole[cut..].to_vec(), Parameters::default()).with_start(started.clone()));
        let mut out = Vec::new();
        while out.len() < whole.len() {
            let Some(v) = heard.next() else { break };
            out.push(v);
            if out.len() == cut - 2 {
                assert!(!started.load(std::sync::atomic::Ordering::Acquire), "the second has not begun");
            }
        }
        let steepest = out.windows(4).map(|w| (w[2] - w[0]).abs()).fold(0., f32::max);
        assert!(steepest < 0.5 * 440. * std::f32::consts::TAU / RATE as f32 * 1.05, "{steepest}");
        assert_eq!(out, whole);
        assert!(started.load(std::sync::atomic::Ordering::Acquire));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_leveller_lifts_quiet_music_and_tames_loud_music_within_nine_decibels() {
        let tone = |amplitude: f32, n: usize| -> f32 {
            let mut l = Leveller::default();
            let mut last = 0f32;
            for i in 0..n {
                let s = amplitude * ((i as f32) * 0.05).sin();
                last = last.max(l.apply(s).abs());
                if i < n - 48_000 {
                    last = 0.;
                }
            }
            last
        };
        let quiet = tone(0.02, 600_000);
        assert!(quiet > 0.02 * 2.5 && quiet <= 0.02 * 2.82 + 1e-3, "quiet lifted by at most 9 dB: {quiet}");
        let loud = tone(0.9, 600_000);
        assert!(loud < 0.9 * 0.5, "loud brought down: {loud}");
        assert!(limit(3.) <= 1. && limit(-3.) >= -1. && limit(0.5) == 0.5);
    }

    #[test]
    fn equalizer_identity_and_extremes_are_finite() {
        let eq = Biquad::peaking(48000., 1000., 0.);
        assert_eq!(eq.b, [1., 0., 0.]);
        for f in [31., 1000., 16000.] {
            for g in [-12., 12.] {
                let e = Biquad::peaking(8000., f, g);
                assert!(e.b.iter().chain(e.a.iter()).all(|v| v.is_finite()));
            }
        }
    }

    const RATE: u32 = 48_000;

    /// Render `input` (interleaved) through the effects with these settings.
    fn render(input: Vec<f32>, channels: u16, parameters: Parameters) -> Vec<f32> {
        let source = rodio::buffer::SamplesBuffer::new(
            std::num::NonZero::new(channels).unwrap(),
            std::num::NonZero::new(RATE).unwrap(),
            input,
        );
        let control = Arc::new(Mutex::new(parameters));
        let levels = Arc::new(Mutex::new(Levels::default()));
        Effects::new(source, control, levels).collect()
    }
    fn tone(frequency: f32, seconds: f32, channels: usize) -> Vec<f32> {
        let frames = (seconds * RATE as f32) as usize;
        (0..frames)
            .flat_map(|i| {
                let s = 0.5 * (2. * std::f32::consts::PI * frequency * i as f32 / RATE as f32).sin();
                std::iter::repeat_n(s, channels)
            })
            .collect()
    }
    /// The strongest frequency in one channel of `samples`, between 100 Hz and 2 kHz,
    /// found with a Goertzel scan at 1 Hz steps and refined to a tenth of a hertz.
    fn dominant(samples: &[f32], channels: usize) -> f32 {
        let mono: Vec<f32> = samples.iter().step_by(channels).copied().collect();
        let power = |f: f32| {
            let w = 2. * std::f32::consts::PI * f / RATE as f32;
            let coefficient = 2. * w.cos();
            let (mut s1, mut s2) = (0f32, 0f32);
            for (i, x) in mono.iter().enumerate() {
                // A Hann window keeps a neighbouring bin from winning by leakage.
                let hann = 0.5 - 0.5 * (2. * std::f32::consts::PI * i as f32 / mono.len() as f32).cos();
                let s = x * hann + coefficient * s1 - s2;
                s2 = s1;
                s1 = s;
            }
            s1 * s1 + s2 * s2 - coefficient * s1 * s2
        };
        let coarse = (100..2000).map(|f| f as f32).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap();
        (0..=20)
            .map(|i| coarse - 1. + i as f32 * 0.1)
            .max_by(|a, b| power(*a).total_cmp(&power(*b)))
            .unwrap()
    }
    /// The steady middle of a render: past the shifter's start-up, before its tail.
    fn middle(samples: &[f32], channels: usize) -> &[f32] {
        let frames = samples.len() / channels;
        &samples[frames / 3 * channels..frames * 2 / 3 * channels]
    }

    #[test]
    fn a_tone_shifted_up_an_octave_lands_on_880() {
        let out = render(tone(440., 2., 2), 2, Parameters { pitch: 12., ..Parameters::default() });
        let f = dominant(middle(&out, 2), 2);
        assert!((f - 880.).abs() < 880. * 0.01, "440 Hz up twelve semitones is 880, not {f}");
    }

    #[test]
    fn a_fifth_up_and_three_semitones_down_land_where_they_should() {
        for (semitones, wanted) in [(7., 440. * 2f32.powf(7. / 12.)), (-3., 440. * 2f32.powf(-3. / 12.))] {
            let out = render(tone(440., 2., 1), 1, Parameters { pitch: semitones, ..Parameters::default() });
            let f = dominant(middle(&out, 1), 1);
            assert!((f - wanted).abs() < wanted * 0.01, "{semitones} semitones: wanted {wanted:.1}, got {f:.1}");
        }
    }

    #[test]
    fn pitch_does_not_change_the_length_of_the_song() {
        let input = tone(440., 1.5, 2);
        let out = render(input.clone(), 2, Parameters { pitch: 5., ..Parameters::default() });
        // The tail inside the shifter is let out at the end, so a shifted song is a
        // fixed latency longer and never shorter or stretched.
        let shifter = {
            let mut s = Shifter::new(2, RATE);
            s.set(5.);
            s.latency()
        };
        assert_eq!(out.len(), input.len() + shifter * 2);
        assert!(shifter < RATE as usize / 4, "the delay stays under a quarter second: {shifter} frames");
    }

    #[test]
    fn speed_keeps_the_pitch_by_shifting_against_the_resampling() {
        // Read at 1.5x, 440 Hz would be 660 Hz; the shifter takes it back down.
        let p = Parameters { speed: 1.5, ..Parameters::default() };
        assert!((p.transpose() + 12. * 1.5f32.log2()).abs() < 1e-4);
        let out = render(tone(440., 2., 1), 1, p);
        let f = dominant(middle(&out, 1), 1);
        assert!((f - 440.).abs() < 440. * 0.01, "at 1.5x, {f:.1}");
        // Linked, the pitch goes where the speed takes it.
        let out = render(tone(440., 2., 1), 1, Parameters { speed: 1.5, linked: true, ..Parameters::default() });
        let f = dominant(middle(&out, 1), 1);
        assert!((f - 660.).abs() < 660. * 0.01, "linked at 1.5x, {f:.1}");
        // With no pitch and no speed the shifter is not in the way at all.
        let plain = tone(440., 0.5, 2);
        assert_eq!(render(plain.clone(), 2, Parameters::default()), plain);
    }

    #[test]
    fn reverb_leaves_a_tail_that_dies_away() {
        // A click, then two seconds of silence.
        let channels = 2;
        let mut input = vec![0f32; RATE as usize * 2 * channels];
        for s in input.iter_mut().take(48 * channels) {
            *s = 0.8;
        }
        let dry = render(input.clone(), channels as u16, Parameters::default());
        let wet = render(input, channels as u16, Parameters { reverb: 0.8, ..Parameters::default() });
        let energy = |v: &[f32], from_ms: usize, to_ms: usize| -> f32 {
            let at = |ms: usize| ms * RATE as usize / 1000 * channels;
            v[at(from_ms)..at(to_ms)].iter().map(|s| s * s).sum()
        };
        assert_eq!(energy(&dry, 50, 2000), 0., "without reverb the click is all there is");
        let windows: Vec<f32> = (0..6).map(|i| energy(&wet, 50 + i * 200, 250 + i * 200)).collect();
        assert!(windows[0] > 1e-3, "the room answers the click: {windows:?}");
        for w in windows.windows(2) {
            assert!(w[1] < w[0], "the tail decays: {windows:?}");
        }
        assert!(windows[5] < windows[0] * 0.1, "and has mostly died away within the second: {windows:?}");
        // Both sides ring, and not identically: the right bank is a little longer.
        let left: Vec<f32> = wet.iter().step_by(2).copied().collect();
        let right: Vec<f32> = wet.iter().skip(1).step_by(2).copied().collect();
        assert_ne!(left[RATE as usize / 10..RATE as usize / 5], right[RATE as usize / 10..RATE as usize / 5]);
        assert!(wet.iter().all(|s| s.is_finite() && s.abs() <= 1.));
    }
}
