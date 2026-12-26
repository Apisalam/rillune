//! Invented songs to test with, whose tempo, key and shape are known because they were made
//! so. Nothing here was ever a recording.

use std::f32::consts::TAU;

pub struct Song {
    pub rate: u32,
    pub channels: usize,
    pub seconds: f32,
    /// The tempo at the start and at the end: a drummer who hurries.
    pub bpm: [f32; 2],
    pub pattern: &'static str,
    /// Chords, a bar each, as semitones from C and whether they are minor ones.
    pub chords: Vec<(u8, bool)>,
    /// Silence before the first beat.
    pub before: f32,
    pub after: f32,
    /// How unevenly it is played, in seconds.
    pub loose: f32,
    pub level: f32,
    pub drums: f32,
    /// The last seconds are turned down.
    pub fade: f32,
    /// Bars without drums at the start.
    pub quiet_bars: usize,
    pub seed: u64,
}
impl Default for Song {
    fn default() -> Self {
        Self { rate: 44_100, channels: 2, seconds: 60., bpm: [120.; 2], pattern: "house", chords: vec![(0, false), (9, true), (5, false), (7, false)], before: 0., after: 0., loose: 0., level: 0.5, drums: 1., fade: 0., quiet_bars: 0, seed: 1 }
    }
}
impl Song {
    pub fn at(bpm: f32) -> Self {
        Self { bpm: [bpm; 2], ..Self::default() }
    }
    /// When each beat is struck, as it was meant.
    pub fn beats(&self) -> Vec<f32> {
        let mut out = Vec::new();
        let mut t = self.before as f64;
        while t < f64::from(self.seconds - self.after) - 0.05 {
            out.push(t as f32);
            let x = (t as f32 / self.seconds).clamp(0., 1.);
            t += 60. / f64::from(self.bpm[0] + (self.bpm[1] - self.bpm[0]) * x);
        }
        out
    }
    /// The samples, channel by channel.
    pub fn make(&self) -> Vec<f32> {
        let rate = self.rate as f32;
        let n = (self.seconds * rate) as usize;
        let mut mono = vec![0f32; n];
        let mut rng = fastrand::Rng::with_seed(self.seed);
        let beats = self.beats();
        let mut hit = |at: f32, kind: char, gain: f32| {
            let at = at + (rng.f32() - 0.5) * 2. * self.loose;
            let from = (at.max(0.) * rate).round() as usize;
            let long = match kind {
                'k' => 0.22,
                's' => 0.16,
                'c' => 0.012,
                _ => 0.045,
            };
            for i in 0..(long * rate) as usize {
                let t = i as f32 / rate;
                let v = match kind {
                    // A pitch that drops into the bass.
                    'k' => (TAU * (48. * t + 5.5 * (1. - (-t * 38.).exp()))).sin() * (-t * 17.).exp() * (t * 900.).min(1.),
                    's' => ((rng.f32() - 0.5) * 1.3 + (TAU * 190. * t).sin() * 0.4) * (-t * 26.).exp(),
                    'c' => (TAU * 1000. * t).sin(),
                    _ => (rng.f32() - 0.5) * 0.8 * (-t * 80.).exp(),
                };
                if let Some(m) = mono.get_mut(from + i) {
                    *m += v * gain * self.drums;
                }
            }
        };
        for (i, w) in beats.iter().enumerate() {
            let next = beats.get(i + 1).copied().unwrap_or(*w + 60. / self.bpm[1]);
            let part = |x: f32| w + (next - w) * x;
            if i / 4 < self.quiet_bars {
                continue;
            }
            match (self.pattern, i % 4) {
                ("clicks", _) => hit(*w, 'c', 0.9),
                ("none", _) => {}
                ("house", b) => {
                    hit(*w, 'k', 0.9);
                    hit(part(0.5), 'h', 0.5);
                    if b % 2 == 1 {
                        hit(*w, 's', 0.5);
                    }
                }
                ("rock", b) => {
                    hit(*w, 'h', 0.5);
                    hit(part(0.5), 'h', 0.4);
                    hit(*w, if b % 2 == 0 { 'k' } else { 's' }, 0.8);
                    if b == 2 {
                        hit(part(0.5), 'k', 0.6);
                    }
                }
                // Sixteenths over a snare on two and four, as fast songs have.
                ("busy", b) => {
                    for s in 0..4 {
                        hit(part(s as f32 / 4.), 'h', 0.45);
                    }
                    hit(*w, if b % 2 == 0 { 'k' } else { 's' }, 0.8);
                }
                // Half as fast as it is counted: a kick on one, a snare on three.
                (_, b) => {
                    hit(*w, 'h', 0.4);
                    hit(part(0.5), 'h', 0.3);
                    if b == 0 {
                        hit(*w, 'k', 0.9);
                    }
                    if b == 2 {
                        hit(*w, 's', 0.8);
                    }
                }
            }
        }
        // Chords, with a bass note and a few overtones.
        if !self.chords.is_empty() {
            for (bar, first) in beats.chunks(4).enumerate() {
                let (root, minor) = self.chords[bar % self.chords.len()];
                let from = (first[0] * rate) as usize;
                let to = beats.get(bar * 4 + 4).map_or((self.seconds - self.after).max(0.) * rate, |t| t * rate) as usize;
                let third = if minor { 3 } else { 4 };
                for (note, gain) in [(-24, 0.30), (0, 0.1), (third, 0.1), (7, 0.1), (12, 0.06)] {
                    let hz = 261.6256 * 2f32.powf((f32::from(root) + note as f32) / 12.);
                    for i in from..to.min(n) {
                        let t = (i - from) as f32 / rate;
                        let soft = (t * 60.).min(1.) * (((to - i) as f32 / rate) * 60.).min(1.) * (-t * 0.5).exp();
                        let x = TAU * hz * t;
                        mono[i] += (x.sin() + 0.4 * (2. * x).sin() + 0.2 * (3. * x).sin()) * gain * soft;
                    }
                }
            }
        }
        let top = mono.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
        let end = self.seconds - self.after;
        for (i, m) in mono.iter_mut().enumerate() {
            let left = end - i as f32 / rate;
            let down = if self.fade > 0. { (left / self.fade).clamp(0., 1.).powi(2) } else { 1. };
            *m *= self.level / top * down;
        }
        mono.iter().flat_map(|v| std::iter::repeat_n(*v, self.channels)).collect()
    }
}

/// Even noise.
pub fn noise(rate: u32, seconds: f32, level: f32, seed: u64) -> Vec<f32> {
    let mut rng = fastrand::Rng::with_seed(seed);
    (0..(seconds * rate as f32) as usize * 2).map(|_| (rng.f32() - 0.5) * 2. * level).collect()
}

/// Something like a voice: syllables of uneven length and pitch, breaths, and pauses.
pub fn speech(rate: u32, seconds: f32, seed: u64) -> Vec<f32> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let n = (seconds * rate as f32) as usize;
    let mut out = Vec::with_capacity(n * 2);
    let mut phase = 0f32;
    while out.len() < n * 2 {
        for _ in 0..rng.usize(3..11) {
            let (long, hz, hiss) = (0.09 + rng.f32() * 0.17, 95. + rng.f32() * 70., rng.f32() < 0.3);
            let len = (long * rate as f32) as usize;
            let formant = 400. + rng.f32() * 900.;
            for i in 0..len {
                let x = i as f32 / len as f32;
                phase = (phase + hz * (1.1 - 0.2 * x) / rate as f32).fract();
                let mut v = 0.;
                for h in 1..=14 {
                    let f = hz * h as f32;
                    v += (TAU * phase * h as f32).sin() / (1. + ((f - formant) / 250.).powi(2));
                }
                if hiss {
                    v = v * 0.3 + (rng.f32() - 0.5) * 0.7;
                }
                let v = v * 0.25 * (std::f32::consts::PI * x).sin().sqrt();
                out.extend([v, v]);
            }
            out.extend(std::iter::repeat_n(0.0005, (rng.f32() * 0.05 * rate as f32) as usize * 2));
        }
        out.extend(std::iter::repeat_n(0.0005, ((0.25 + rng.f32() * 0.7) * rate as f32) as usize * 2));
    }
    out.truncate(n * 2);
    out
}

/// Long swelling chords with no beat, now quiet and now loud, as an orchestra plays them.
pub fn strings(rate: u32, seconds: f32, seed: u64) -> Vec<f32> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let n = (seconds * rate as f32) as usize;
    let mut mono = vec![0f32; n];
    let mut at = 0.;
    while at < seconds {
        let long = 1.3 + rng.f32() * 3.5;
        let gain = 0.3 * 10f32.powf(-28. * (0.5 + 0.5 * (at * 0.09).sin()) / 20.);
        for _ in 0..4 {
            let hz = 130.8 * 2f32.powf([0, 2, 4, 5, 7, 9, 11, 12, 16, 19][rng.usize(..10)] as f32 / 12.);
            for i in 0..((long + 0.8) * rate as f32) as usize {
                let t = i as f32 / rate as f32;
                let soft = (t / 0.6).min(1.) * ((long + 0.8 - t) / 0.7).clamp(0., 1.);
                if let Some(m) = mono.get_mut((at * rate as f32) as usize + i) {
                    *m += ((TAU * hz * t).sin() + 0.3 * (TAU * 2. * hz * t).sin()) * gain * soft * 0.4;
                }
            }
        }
        at += long;
    }
    mono.iter().flat_map(|v| [*v, *v]).collect()
}
