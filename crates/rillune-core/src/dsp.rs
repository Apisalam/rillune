use crate::model::Settings;
use crate::spectrum::{Levels, Spectrum};
use rodio::Source;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Default)]
pub struct Parameters {
    pub eq: [f32; 10],
    pub reverb: f32,
    pub echo: f32,
    pub distortion: f32,
    pub normalize: bool,
}
impl From<&Settings> for Parameters {
    fn from(s: &Settings) -> Self {
        Self {
            eq: s.eq,
            reverb: s.reverb,
            echo: s.echo,
            distortion: s.distortion,
            normalize: s.normalize,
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
            tick: 0,
            spectrum: Spectrum::new(channels).with_stride(8),
            levels,
            measured: 0,
            leveller: Leveller::default(),
            watched: crate::spectrum::watched(),
        }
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
        let mut sample = self.inner.next()?;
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
        }
        if self.tick == 0 {
            self.watched = crate::spectrum::watched();
        }
        self.tick = (self.tick + 1) % 1024;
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
        let reverb = (read(67) + read(113)) * self.settings.reverb * 0.23;
        self.delay[self.cursor] = (sample + echo + reverb).clamp(-1.5, 1.5);
        sample += echo + reverb;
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
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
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
        self.delay.fill(0.);
        self.history.fill([[0.; 2]; 10]);
        self.cursor = 0;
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
}
