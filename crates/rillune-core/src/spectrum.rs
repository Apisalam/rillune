//! What the visualizer bars are drawn from: the sound that is actually playing.
//!
//! Riff asks the Web Audio graph for `getByteFrequencyData`, which hands back 64
//! bytes from a 128 point transform of the audio, each one a decibel reading
//! squeezed into 0..=255. Rillune has no Web Audio graph, so this module measures
//! the same thing out of the samples the player is already pulling through its
//! effects chain: a 128 sample window, Hann weighted, and the 64 magnitudes a
//! real input would have.

/// The window the transform looks at, in samples. Riff's analyser uses 128.
pub const WINDOW: usize = 128;
/// How many magnitudes a real input of this window has, and how many bytes Riff's
/// analyser returns.
pub const BINS: usize = WINDOW / 2;
/// The decibel span Web Audio squeezes into those bytes.
/// Riff's web analyser used -100 to -30 dB; music sits well above -30 in this
/// transform, so every loud bar pinned at the top. The span is moved up to give
/// the loud end room: a kick drum reaches the top, a quiet passage does not.
const MIN_DECIBELS: f32 = -85.;
const MAX_DECIBELS: f32 = -15.;

/// When something last drew bars, in milliseconds from the first look. The player
/// only measures while bars are on screen; nobody watching, the transform is skipped
/// and playback costs a fraction of what it did.
static WATCHED_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn clock_ms() -> u64 {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
/// Say that bars are being drawn now; measuring goes on for half a second more.
pub fn watch() {
    WATCHED_UNTIL.store(clock_ms() + 500, std::sync::atomic::Ordering::Relaxed);
}
/// Whether anything has drawn bars in the last half second.
pub fn watched() -> bool {
    clock_ms() < WATCHED_UNTIL.load(std::sync::atomic::Ordering::Relaxed)
}

/// Turn a decibel reading into the byte Riff's analyser would have reported.
pub fn byte_for(decibels: f32) -> u8 {
    if !decibels.is_finite() {
        return 0;
    }
    let span = (decibels - MIN_DECIBELS) / (MAX_DECIBELS - MIN_DECIBELS);
    (span.clamp(0., 1.) * 255.).round() as u8
}

/// Read the same way back, which is what the bar heights are built from.
pub fn decibels_for(byte: u8) -> f32 {
    MIN_DECIBELS + (f32::from(byte) / 255.) * (MAX_DECIBELS - MIN_DECIBELS)
}

/// What the analyser publishes for the interface to read. `windows` counts how
/// many windows have been measured, so a drawing loop can tell a fresh reading from
/// one the player left behind.
#[derive(Clone, Copy)]
pub struct Levels {
    pub bins: [u8; BINS],
    pub windows: u64,
}
impl Default for Levels {
    fn default() -> Self {
        Self {
            bins: [0; BINS],
            windows: 0,
        }
    }
}

pub struct Spectrum {
    windows: u64,
    frames: Vec<f32>,
    hann: Vec<f32>,
    cosine: Vec<f32>,
    sine: Vec<f32>,
    bins: [u8; BINS],
    channels: usize,
    channel: usize,
    filled: usize,
    /// Measure one window in this many. At 44.1 kHz every window is 344 a second;
    /// bars redraw 25 times a second, so the player measures one in eight.
    stride: u32,
    skipped: u32,
}

impl Spectrum {
    /// Measure only one window in `stride`, skipping the rest.
    pub fn with_stride(mut self, stride: u32) -> Self {
        self.stride = stride.max(1);
        self
    }
    /// Measure a stream with `channels` interleaved channels. The twiddles and the
    /// window are built once, because this runs inside the audio callback.
    pub fn new(channels: usize) -> Self {
        let channels = channels.max(1);
        let hann: Vec<f32> = (0..WINDOW)
            .map(|n| 0.5 - 0.5 * (2. * std::f32::consts::PI * n as f32 / (WINDOW - 1) as f32).cos())
            .collect();
        // cos/sin for every bin against every position, so a bin is one dot product.
        let mut cosine = vec![0.; BINS * WINDOW];
        let mut sine = vec![0.; BINS * WINDOW];
        for bin in 0..BINS {
            for position in 0..WINDOW {
                let angle =
                    2. * std::f32::consts::PI * bin as f32 * position as f32 / WINDOW as f32;
                cosine[bin * WINDOW + position] = angle.cos();
                sine[bin * WINDOW + position] = -angle.sin();
            }
        }
        Self {
            windows: 0,
            frames: vec![0.; WINDOW],
            hann,
            cosine,
            sine,
            bins: [0; BINS],
            channels,
            channel: 0,
            filled: 0,
            stride: 1,
            skipped: 0,
        }
    }

    /// Hand the analyser one sample of an interleaved stream. A window is filled
    /// once every channel of `WINDOW` frames has arrived, then measured.
    pub fn push(&mut self, sample: f32) {
        // The channels of one frame are added together and divided later, because
        // bars are drawn from one line either way.
        self.frames[self.filled] += sample;
        self.channel += 1;
        if self.channel >= self.channels {
            self.channel = 0;
            self.filled += 1;
            if self.filled >= WINDOW {
                self.filled = 0;
                self.skipped += 1;
                if self.skipped < self.stride {
                    self.frames.fill(0.);
                } else {
                    self.skipped = 0;
                    self.measure();
                }
            }
        }
    }

    /// How many windows have been measured so far.
    pub fn windows(&self) -> u64 {
        self.windows
    }

    /// The last measurement, in the same bytes Riff's analyser returns.
    pub fn bins(&self) -> &[u8; BINS] {
        &self.bins
    }

    fn measure(&mut self) {
        self.windows += 1;
        // The Hann window halves the level of a steady tone; the sum of the window
        // puts it back, which is the same normalisation a spectrum analyser uses.
        let gain: f32 = self.hann.iter().sum::<f32>().max(1.);
        let mix = self.channels as f32;
        let mut window = [0.; WINDOW];
        for (n, value) in window.iter_mut().enumerate() {
            *value = self.frames[n] / mix * self.hann[n];
        }
        // The window is used up by the measurement. Left in place it would add the
        // last window on top of the next one, which acts like a comb filter and
        // quietly eats the very thing being measured.
        self.frames.fill(0.);
        for bin in 0..BINS {
            let (mut real, mut imaginary) = (0., 0.);
            let row = bin * WINDOW;
            for n in 0..WINDOW {
                let value = window[n];
                real += value * self.cosine[row + n];
                imaginary += value * self.sine[row + n];
            }
            let magnitude = real.hypot(imaginary) / gain;
            let decibels = 20. * magnitude.max(1e-10).log10();
            self.bins[bin] = byte_for(decibels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fill a window with a steady tone, then read the analyser.
    fn tone(frequency: f32, rate: f32, channels: usize) -> Spectrum {
        let mut spectrum = Spectrum::new(channels);
        // Two full windows so the second measurement is of a clean window. Each
        // frame of the interleaved stream carries the same tone.
        for frame in 0..(WINDOW * 2) {
            let phase = 2. * std::f32::consts::PI * frequency * frame as f32 / rate;
            for _ in 0..channels {
                spectrum.push(phase.sin());
            }
        }
        spectrum
    }

    #[test]
    fn a_steady_tone_lights_the_band_it_is_in() {
        // At an 8 kHz sample rate a 128 sample window puts each of the 64 bands
        // 62.5 Hz apart, so a 1 kHz tone belongs to band 16 and nothing else
        // should read as loud.
        let spectrum = tone(1000., 8000., 1);
        let bins = spectrum.bins();
        assert!(
            bins[16] > 180,
            "a full scale 1 kHz tone should read loud in its own band, got {}",
            bins[16]
        );
        assert!(
            bins[0] < bins[16],
            "direct current is not the loudest thing"
        );
        assert!(bins[40] < bins[16], "nothing far away should match it");
        assert!(
            bins[16] >= bins[15].max(bins[17]),
            "its own band beats its neighbours: {} against {} and {}",
            bins[16],
            bins[15],
            bins[17]
        );
    }

    #[test]
    fn silence_reads_as_silence() {
        let mut spectrum = Spectrum::new(2);
        for _ in 0..(WINDOW * 4) {
            spectrum.push(0.);
        }
        assert_eq!(spectrum.bins(), &[0u8; BINS]);
    }

    #[test]
    fn a_stereo_stream_is_measured_once_per_frame_not_once_per_sample() {
        // A mono 500 Hz tone and the same tone on both channels must land in the
        // same place at the same level.
        let one = tone(500., 8000., 1);
        let two = tone(500., 8000., 2);
        let (left, right) = (one.bins(), two.bins());
        let band = 8;
        assert!(
            (i32::from(left[band]) - i32::from(right[band])).abs() <= 4,
            "stereo changed the reading: {} against {}",
            left[band],
            right[band]
        );
    }

    #[test]
    fn the_bytes_are_a_decibel_ruler_with_the_web_audio_marks() {
        assert_eq!(byte_for(MAX_DECIBELS), 255);
        assert_eq!(byte_for(MIN_DECIBELS), 0);
        assert_eq!(byte_for(MIN_DECIBELS - 40.), 0, "below the floor is zero");
        assert_eq!(
            byte_for(MAX_DECIBELS + 40.),
            255,
            "and above the ceiling is full"
        );
        assert_eq!(byte_for(f32::NEG_INFINITY), 0, "silence has no decibels");
        // Half way up the ruler is half way between the two marks.
        let half = (i32::from(byte_for((MIN_DECIBELS + MAX_DECIBELS) / 2.)) - 128).abs();
        assert!(half <= 1, "the middle of the ruler is {half} off centre");
        assert!((decibels_for(255) - MAX_DECIBELS).abs() < 0.01);
        assert!((decibels_for(0) - MIN_DECIBELS).abs() < 0.01);
    }
    /// The same recording the file checks make: 440 Hz at 48 kHz, two channels,
    /// written a thousand counts into the sixteen bit range. A 128 sample window at
    /// that rate puts the bands 375 Hz apart, so 440 Hz belongs to band 1, and two
    /// bands away has to be quiet.
    #[test]
    fn a_recorded_tone_lights_the_band_it_was_recorded_at() {
        let mut spectrum = Spectrum::new(2);
        for frame in 0..(WINDOW * 8) {
            let value =
                (2. * std::f32::consts::PI * 440. * frame as f32 / 48000.).sin() * (1000. / 32768.);
            spectrum.push(value);
            spectrum.push(value);
        }
        let bins = spectrum.bins();
        assert!(
            bins[1] >= bins[0].max(bins[2]),
            "440 Hz sits in band 1, and its own band must win: {:?}",
            &bins[..4]
        );
        // About -30 dBFS: well up the scale, with room above it for louder music.
        assert!(
            bins[1] > 150,
            "a tone at that level reads well up the scale: {}",
            bins[1]
        );
        assert!(
            bins[6] < 40,
            "two bands away is not where the tone is: {:?}",
            &bins[..8]
        );
    }
}
