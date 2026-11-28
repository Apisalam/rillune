use crate::process::CommandExt;
use anyhow::{Context, Result};
use rodio::Source;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

struct Control {
    canceled: AtomicBool,
    generation: AtomicU64,
    seek: AtomicU64,
    child: Mutex<Option<Child>>,
    error: Arc<Mutex<String>>,
}
pub struct Pcm {
    control: Arc<Control>,
    receiver: flume::Receiver<(u64, Vec<f32>)>,
    buffer: Vec<f32>,
    offset: usize,
    duration: Option<Duration>,
}
pub struct DecoderTask {
    control: Arc<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for DecoderTask {
    fn drop(&mut self) {
        self.control.canceled.store(true, Ordering::Release);
        if let Ok(mut child) = self.control.child.try_lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl Pcm {
    pub fn new(ffmpeg: &Path, path: &Path, duration: f64) -> Result<(Self, DecoderTask)> {
        anyhow::ensure!(
            ffmpeg.is_file(),
            "FFmpeg is required for this audio format. Choose its path in Connections."
        );
        let (send, receiver) = flume::bounded(32);
        let control = Arc::new(Control {
            canceled: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            seek: AtomicU64::new(0f64.to_bits()),
            child: Mutex::new(None),
            error: Arc::new(Mutex::new(String::new())),
        });
        let shared = control.clone();
        let ffmpeg = ffmpeg.to_owned();
        let path = path.to_owned();
        let thread = std::thread::Builder::new()
            .name("rillune-pcm".into())
            .spawn(move || decode(ffmpeg, path, shared, send))?;
        let task = DecoderTask {
            control: control.clone(),
            thread: Some(thread),
        };
        Ok((
            Self {
                control,
                receiver,
                buffer: Vec::new(),
                offset: 0,
                duration: (duration > 0. && duration.is_finite())
                    .then(|| Duration::from_secs_f64(duration)),
            },
            task,
        ))
    }
    pub fn error(&self) -> Arc<Mutex<String>> {
        self.control.error.clone()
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
        loop {
            match self.receiver.try_recv() {
                Ok((generation, buffer))
                    if generation == self.control.generation.load(Ordering::Acquire) =>
                {
                    self.buffer = buffer;
                    self.offset = 0;
                    if !self.buffer.is_empty() {
                        return self.next();
                    }
                }
                Ok(_) => continue,
                Err(flume::TryRecvError::Empty) => return Some(0.),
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
        rodio::SampleRate::new(48000).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.control
            .seek
            .store(pos.as_secs_f64().to_bits(), Ordering::Release);
        self.control.generation.fetch_add(1, Ordering::AcqRel);
        self.buffer.clear();
        self.offset = 0;
        while self.receiver.try_recv().is_ok() {}
        Ok(())
    }
}
impl Drop for Pcm {
    fn drop(&mut self) {
        self.control.canceled.store(true, Ordering::Release);
        if let Ok(mut child) = self.control.child.try_lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
    }
}
fn decode(
    ffmpeg: PathBuf,
    path: PathBuf,
    control: Arc<Control>,
    sender: flume::Sender<(u64, Vec<f32>)>,
) {
    let result = (|| -> Result<()> {
        loop {
            if control.canceled.load(Ordering::Acquire) {
                return Ok(());
            }
            let generation = control.generation.load(Ordering::Acquire);
            let seek = f64::from_bits(control.seek.load(Ordering::Acquire));
            let mut child = Command::new(&ffmpeg)
                .args([
                    "-nostdin",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-ss",
                    &format!("{seek:.6}"),
                    "-i",
                ])
                .arg(&path)
                .args([
                    "-vn",
                    "-sn",
                    "-dn",
                    "-f",
                    "f32le",
                    "-acodec",
                    "pcm_f32le",
                    "-ar",
                    "48000",
                    "-ac",
                    "2",
                    "pipe:1",
                ])
                .without_console()
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let mut output = child
                .stdout
                .take()
                .context("FFmpeg did not open audio output")?;
            let errors = child
                .stderr
                .take()
                .context("FFmpeg did not open its error output")?;
            let read_error = std::thread::spawn(move || {
                let mut out = String::new();
                let _ = errors.take(16 * 1024).read_to_string(&mut out);
                out
            });
            *control
                .child
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(child);
            let mut eof = false;
            loop {
                if control.canceled.load(Ordering::Acquire)
                    || control.generation.load(Ordering::Acquire) != generation
                {
                    break;
                }
                let mut bytes = [0u8; 8192];
                let mut filled = 0;
                while filled < bytes.len() {
                    match output.read(&mut bytes[filled..]) {
                        Ok(0) => {
                            eof = true;
                            break;
                        }
                        Ok(n) => filled += n,
                        Err(e) => return Err(e.into()),
                    }
                }
                if filled > 0 {
                    let samples = bytes[..filled]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .collect();
                    let mut packet = (generation, samples);
                    loop {
                        match sender.send_timeout(packet, Duration::from_millis(100)) {
                            Ok(()) => break,
                            Err(flume::SendTimeoutError::Timeout(value)) => {
                                if control.canceled.load(Ordering::Acquire)
                                    || control.generation.load(Ordering::Acquire) != generation
                                {
                                    break;
                                }
                                packet = value;
                            }
                            Err(flume::SendTimeoutError::Disconnected(_)) => return Ok(()),
                        }
                    }
                }
                if eof {
                    break;
                }
            }
            drop(output);
            let status = if let Some(mut child) = control
                .child
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
            {
                if !eof {
                    let _ = child.kill();
                }
                Some(child.wait()?)
            } else {
                None
            };
            let error = read_error.join().unwrap_or_default();
            if control.canceled.load(Ordering::Acquire) {
                return Ok(());
            }
            if control.generation.load(Ordering::Acquire) != generation {
                continue;
            }
            anyhow::ensure!(
                status.is_some_and(|s| s.success()),
                "{}",
                if error.trim().is_empty() {
                    "FFmpeg could not decode this recording"
                } else {
                    error.trim()
                }
            );
            return Ok(());
        }
    })();
    if let Err(error) = result {
        *control
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = error.to_string();
    }
    if let Some(mut child) = control
        .child
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}
