//! Exclusive-mode output on Windows, for bit-perfect playback.
//!
//! In shared mode every sound goes through the Windows mixer, which resamples to
//! the rate set in the control panel and applies its own processing. In exclusive
//! mode Rillune owns the device: rodio's mixer (`rodio::mixer::mixer`) feeds a WASAPI
//! exclusive, event-driven render loop directly, at the song's own sample rate when
//! the device takes it, in the deepest integer format it offers. With the volume at
//! full and no effects on, the samples the device receives are the file's.
//!
//! Other apps cannot play on that device while Rillune holds it, which is why it is a
//! choice in Settings and off by default.

use anyhow::Result;
use rodio::mixer::Mixer;

/// The format the device was opened in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    /// Bits the device takes per sample, and how many of them carry sound.
    pub store_bits: u16,
    pub valid_bits: u16,
    pub float: bool,
    pub channels: u16,
}
impl Format {
    pub fn describe(&self) -> String {
        format!(
            "exclusive, {}",
            self.words()
        )
    }
    /// "44.1 kHz, 24-bit".
    pub fn words(&self) -> String {
        format!("{} kHz, {}-bit{}", f64::from(self.rate) / 1000., self.valid_bits, if self.float { " float" } else { "" })
    }
}

/// The rates to ask the device for, in order: the song's own first, then the usual
/// ones, so a device that refuses 88.2 kHz still plays, resampled by rodio.
pub fn rate_order(wanted: u32, device_default: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for rate in [wanted, device_default, 48_000, 44_100, 96_000, 192_000] {
        if rate > 0 && !out.contains(&rate) {
            out.push(rate);
        }
    }
    out
}

/// One sample, `-1.0..=1.0`, as the device's integer: the exact inverse of how the
/// decoder turned a file's integer into a float (`x / 2^(bits-1)`), so a 16-bit or
/// 24-bit file reaches a 24-bit device unchanged.
pub fn to_int(sample: f32, valid_bits: u16) -> i32 {
    let scale = (1i64 << (valid_bits - 1)) as f64;
    let value = (f64::from(sample) * scale).round();
    value.clamp(-scale, scale - 1.) as i32
}

/// Write `samples` into `out` in the device's format, little-endian.
pub fn encode(samples: &[f32], format: &Format, out: &mut Vec<u8>) {
    out.clear();
    for &s in samples {
        let s = if s.is_finite() { s.clamp(-1., 1.) } else { 0. };
        match (format.float, format.store_bits) {
            (true, _) => out.extend_from_slice(&s.to_le_bytes()),
            (false, 16) => out.extend_from_slice(&(to_int(s, 16) as i16).to_le_bytes()),
            (false, 24) => out.extend_from_slice(&to_int(s, 24).to_le_bytes()[..3]),
            // 24 valid bits in a 32-bit container sit in the high bytes.
            (false, _) => out.extend_from_slice(&(to_int(s, format.valid_bits) << (32 - format.valid_bits)).to_le_bytes()),
        }
    }
}

/// An exclusive stream, rendering for as long as it lives.
pub struct Exclusive {
    mixer: Mixer,
    pub format: Format,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Exclusive {
    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }
    /// Whether the render loop has stopped by itself (the device went away).
    pub fn failed(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}
impl Drop for Exclusive {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(windows)]
pub fn open(device: &str, rate: u32) -> Result<Exclusive> {
    use std::sync::{Arc, atomic::AtomicBool, mpsc};
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let name = device.to_owned();
    let halt = stop.clone();
    let thread = std::thread::Builder::new()
        .name("rillune-exclusive".into())
        .spawn(move || windows::run(&name, rate, &halt, tx))?;
    match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok((mixer, format))) => Ok(Exclusive { mixer, format, stop, thread: Some(thread) }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(anyhow::anyhow!(e))
        }
        Err(_) => {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            anyhow::bail!("The device did not open in exclusive mode in time.")
        }
    }
}

#[cfg(not(windows))]
pub fn open(_device: &str, _rate: u32) -> Result<Exclusive> {
    anyhow::bail!("Exclusive output is a Windows feature; on Linux, choose an ALSA hw: device.")
}

#[cfg(windows)]
mod windows {
    use super::{Format, encode, rate_order};
    use rodio::mixer::Mixer;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    use wasapi::{Direction, SampleType, StreamMode, WaveFormat};

    type Opened = Result<(Mixer, Format), String>;

    fn explain(e: &wasapi::WasapiError) -> String {
        use ::windows::Win32::Media::Audio::{AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED};
        if let wasapi::WasapiError::Windows(w) = e {
            if w.code() == AUDCLNT_E_DEVICE_IN_USE {
                return "Another app holds the device in exclusive mode.".into();
            }
            if w.code() == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
                return "Windows does not allow exclusive mode on this device (Sound settings, device properties, Advanced).".into();
            }
        }
        format!("The device refused exclusive mode: {e}")
    }

    pub(super) fn run(name: &str, rate: u32, stop: &AtomicBool, opened: mpsc::Sender<Opened>) {
        if let Err(e) = render(name, rate, stop, &opened) {
            let _ = opened.send(Err(e));
        }
    }

    fn render(name: &str, rate: u32, stop: &AtomicBool, opened: &mpsc::Sender<Opened>) -> Result<(), String> {
        let _ = wasapi::initialize_mta();
        let enumerator = wasapi::DeviceEnumerator::new().map_err(|e| e.to_string())?;
        let device = if name.is_empty() {
            enumerator.get_default_device(Direction::Render)
        } else {
            enumerator.get_device_collection(Direction::Render).and_then(|c| c.get_device_with_name(name))
        }
        .map_err(|e| format!("The output device was not found: {e}"))?;
        let mut client = device.get_iaudioclient().map_err(|e| e.to_string())?;
        // The format set for the device in Windows' Sound settings, which it takes in
        // exclusive mode whatever else it refuses.
        let own = device.get_device_format().ok();
        let native = own.as_ref().map_or(48_000, |f| f.get_samplespersec());
        // The deepest integer the device takes, at the song's rate if it can.
        let layouts: [(usize, usize, SampleType); 5] = [
            (32, 24, SampleType::Int),
            (24, 24, SampleType::Int),
            (32, 32, SampleType::Int),
            (16, 16, SampleType::Int),
            (32, 32, SampleType::Float),
        ];
        let mut asks: Vec<(usize, usize, SampleType, u32)> = Vec::new();
        for (i, r) in rate_order(rate, native).into_iter().enumerate() {
            asks.extend(layouts.iter().map(|&(s, v, k)| (s, v, k, r)));
            // After the song's own rate, the device's own format.
            if i == 0
                && let Some(f) = &own
                && f.get_nchannels() == 2
                && let Ok(kind) = f.get_subformat()
            {
                asks.push((f.get_bitspersample() as usize, f.get_validbitspersample() as usize, kind, f.get_samplespersec()));
            }
        }
        let mut chosen = None;
        let mut answer = String::new();
        for (store, valid, kind, r) in asks {
            let float = matches!(kind, SampleType::Float);
            let ask = WaveFormat::new(store, valid, kind, r as usize, 2, None);
            match client.is_supported_exclusive_with_quirks(&ask) {
                Ok(ok) => {
                    chosen = Some((ok, Format { rate: r, store_bits: store as u16, valid_bits: valid as u16, float, channels: 2 }));
                    break;
                }
                // What Windows itself said, for the message if nothing fits.
                Err(_) => {
                    if let Err(e) = client.is_supported(&ask, wasapi::ShareMode::Exclusive) {
                        answer = explain(&e);
                    }
                }
            }
        }
        let (wave, format) = chosen.ok_or_else(|| {
            // Refused outright is its own answer, not a format problem.
            if answer.starts_with("Windows does not allow") || answer.starts_with("Another app") {
                return answer.clone();
            }
            format!(
                "The device takes none of the usual formats in exclusive mode{}",
                if answer.is_empty() { ".".to_string() } else { format!(": {answer}") }
            )
        })?;
        let (default_period, _) = client.get_device_period().map_err(|e| e.to_string())?;
        let period = client.calculate_aligned_period_near(default_period, Some(128), &wave).map_err(|e| e.to_string())?;
        let mode = StreamMode::EventsExclusive { period_hns: period };
        if let Err(e) = client.initialize_client(&wave, Direction::Render, mode, None) {
            use ::windows::Win32::Media::Audio::AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED;
            let unaligned = matches!(&e, wasapi::WasapiError::Windows(w) if w.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED);
            if !unaligned {
                return Err(explain(&e));
            }
            // As Microsoft's own example does: take the aligned size, start again.
            let frames = client.get_buffer_size().map_err(|e| e.to_string())?;
            let period = wasapi::calculate_period_100ns(frames as i64, format.rate as i64);
            client = device.get_iaudioclient().map_err(|e| e.to_string())?;
            client
                .initialize_client(&wave, Direction::Render, StreamMode::EventsExclusive { period_hns: period }, None)
                .map_err(|e| explain(&e))?;
        }
        let event = client.set_get_eventhandle().map_err(|e| e.to_string())?;
        let render = client.get_audiorenderclient().map_err(|e| e.to_string())?;
        let channels = std::num::NonZero::new(2u16).expect("two");
        let (mixer, mut source) = rodio::mixer::mixer(channels, std::num::NonZero::new(format.rate).ok_or("no rate")?);
        let mut samples = Vec::new();
        let mut bytes = Vec::new();
        let mut fill = |frames: usize| -> Result<(), String> {
            samples.clear();
            // An empty mixer answers None but keeps its channel count in step, so
            // silence is written and the next player still starts on the left.
            samples.extend((0..frames * 2).map(|_| source.next().unwrap_or(0.)));
            encode(&samples, &format, &mut bytes);
            render.write_to_device(&bytes, None).map_err(|e| e.to_string())
        };
        let first = client.get_available_space_in_frames().map_err(|e| e.to_string())?;
        fill(first as usize)?;
        client.start_stream().map_err(|e| explain(&e))?;
        let _ = opened.send(Ok((mixer, format.clone())));
        while !stop.load(Ordering::Relaxed) {
            if event.wait_for_event(1000).is_err() {
                break;
            }
            let frames = client.get_available_space_in_frames().map_err(|e| e.to_string())?;
            fill(frames as usize)?;
        }
        let _ = client.stop_stream();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_go_back_exactly_as_the_decoder_brought_them() {
        // A 16-bit file's samples, as the decoder hands them over, come back as the
        // same integers at 16 bits and as the same values shifted at 24.
        for x in [-32768i32, -12345, -1, 0, 1, 777, 32767] {
            let s = x as f32 / 32768.;
            assert_eq!(to_int(s, 16), x);
            assert_eq!(to_int(s, 24), x * 256);
        }
        for x in [-8_388_608i32, -1, 0, 4_194_303, 8_388_607] {
            assert_eq!(to_int(x as f32 / 8_388_608., 24), x);
        }
        assert_eq!(to_int(1.0, 16), 32767, "full scale clips to the largest value");
        assert_eq!(to_int(-1.0, 16), -32768);
    }

    #[test]
    fn each_device_layout_is_written_the_way_it_is_laid_out() {
        let f = |store, valid, float| Format { rate: 44_100, store_bits: store, valid_bits: valid, float, channels: 2 };
        let mut out = Vec::new();
        let s = 0x12_3456 as f32 / 8_388_608.;
        encode(&[s], &f(24, 24, false), &mut out);
        assert_eq!(out, vec![0x56, 0x34, 0x12], "packed 24-bit, little-endian");
        encode(&[s], &f(32, 24, false), &mut out);
        assert_eq!(out, vec![0x00, 0x56, 0x34, 0x12], "24 bits in the top of 32");
        encode(&[0.5], &f(16, 16, false), &mut out);
        assert_eq!(out, 16384i16.to_le_bytes().to_vec());
        encode(&[0.25], &f(32, 32, true), &mut out);
        assert_eq!(out, 0.25f32.to_le_bytes().to_vec());
        encode(&[f32::NAN, 3.0], &f(16, 16, false), &mut out);
        assert_eq!(out, [0i16.to_le_bytes(), 32767i16.to_le_bytes()].concat(), "nothing out of range reaches the device");
    }

    #[test]
    fn the_songs_own_rate_is_asked_for_first() {
        assert_eq!(rate_order(88_200, 48_000), vec![88_200, 48_000, 44_100, 96_000, 192_000]);
        assert_eq!(rate_order(44_100, 44_100), vec![44_100, 48_000, 96_000, 192_000]);
        assert_eq!(rate_order(0, 48_000)[0], 48_000);
    }
}
