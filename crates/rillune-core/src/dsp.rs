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
}
impl Default for Parameters {
    fn default() -> Self {
        Self { eq: [0.; 10], reverb: 0., echo: 0., distortion: 0., normalize: false, pitch: 0., speed: 1., linked: false }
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
            linked: s.link_pitch,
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
pub struct Clock(Arc<std::sync::atomic::AtomicU64>);
impl Clock {
    pub fn seconds(&self) -> f32 {
        f64::from_bits(self.0.load(std::sync::atomic::Ordering::Relaxed)) as f32
    }
    fn set(&self, seconds: f64) {
        self.0.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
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
            if cfg!(target_os = "android") {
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
    tick: usize,
    spectrum: Spectrum,
    levels: Arc<Mutex<Levels>>,
    measured: u64,
    leveller: Leveller,
    /// Whether any bars are on screen, looked up every 1024 samples.
    watched: bool,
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
            tick: 0,
            spectrum: Spectrum::new(channels).with_stride(8),
            levels,
            measured: 0,
            leveller: Leveller::default(),
            watched: crate::spectrum::watched(),
        }
    }
    /// Keep this clock at the song's place.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }
    /// The place in the song being heard: what has been taken in, less what the
    /// shifter still holds.
    fn tell_the_time(&self) {
        let rate = f64::from(self.inner.sample_rate().get());
        let held = if self.shifter.active() {
            self.shifter.latency() as f64 * self.varispeed.speed
        } else {
            0.
        };
        self.clock.set(((self.varispeed.taken as f64 - held) / rate).max(0.));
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
                let tail = self.shifter.drain()?;
                self.channel = (self.channel + 1) % self.history.len();
                return Some(tail.clamp(-1., 1.));
            }
        };
        self.tick = (self.tick + 1) % 1024;
        if self.shifter.active() {
            sample = self.shifter.push(sample);
        }
        if self.settings.normalize {
            sample = self.leveller.apply(sample);
        }
        if !self.equalizer_enabled
            && self.settings.echo == 0.
            && self.settings.reverb == 0.
            && self.settings.distortion == 0.
        {
            self.channel = (self.channel + 1) % self.history.len();
            self.analyse(sample);
            return Some(sample);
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
        self.delay[self.cursor] = (sample + echo).clamp(-1.5, 1.5);
        let reverb = if self.settings.reverb > 0.0001 {
            let rate = self.inner.sample_rate().get();
            let room = self.reverb.get_or_insert_with(|| Reverb::new(channels, rate));
            room.process(self.channel, sample, self.settings.reverb)
        } else {
            0.
        };
        // The dry sound gives a little room to the wet, so a full reverb is not louder.
        sample = sample * (1. - 0.25 * self.settings.reverb) + echo + reverb;
        let drive = self.settings.distortion;
        if drive > 0.0001 {
            sample = sample * (1. - drive) + (sample * (1. + drive * 15.)).tanh() * drive;
        }
        self.cursor = (self.cursor + 1) % self.delay.len();
        self.channel = (self.channel + 1) % channels;
        let out = if sample.is_finite() {
            sample.clamp(-1., 1.)
        } else {
            0.
        };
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
        self.clock.set(pos.as_secs_f64());
        self.delay.fill(0.);
        self.history.fill([[0.; 2]; 10]);
        self.cursor = 0;
        self.channel = 0;
        self.shifter.reset();
        if let Some(room) = &mut self.reverb {
            room.clear();
        }
        // A jump in the song leaves the old sound in the analyser's window, and
        // the bars would keep dancing to a part of the song that has gone.
        self.spectrum = Spectrum::new(self.history.len()).with_stride(8);
        Ok(())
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
