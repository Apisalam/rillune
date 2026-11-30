//! Playing on other devices: the outputs of this computer, and on the local network
//! whatever understands DLNA or Google Cast.
//!
//! A device on the network is given the sound Rillune makes, effects and crossfades
//! included, as one recording without an end that it fetches from a small server here
//! (`serve.rs`). The engine plays into that instead of an output of the computer, so the
//! queue, seeking and everything else stay as they are.
mod cast;
mod dlna;
mod net;
mod serve;
#[cfg(test)]
mod tests;

use anyhow::Result;
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// What a device is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looks {
    Speaker,
    Tv,
    Headphones,
    Computer,
}
/// How a device on the network is spoken to.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Dlna(dlna::Doors),
    Cast,
}
impl Way {
    pub fn name(&self) -> &'static str {
        match self {
            Way::Dlna(_) => "DLNA",
            Way::Cast => "Cast",
        }
    }
}
/// A device on the network that can play.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model: String,
    pub address: SocketAddr,
    pub looks: Looks,
    pub way: Way,
}
/// An output of this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// What the system calls it, which is what the settings keep.
    pub id: String,
    pub name: String,
    pub of: String,
    pub looks: Looks,
    pub bluetooth: bool,
    /// What the system uses when nothing else is said.
    pub default: bool,
}

/// How the sound is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Flac,
    Mp3,
    Wav,
}
impl Format {
    fn mime(self) -> &'static str {
        match self {
            Format::Flac => "audio/flac",
            Format::Mp3 => "audio/mpeg",
            Format::Wav => "audio/wav",
        }
    }
    fn ending(self) -> &'static str {
        match self {
            Format::Flac => "flac",
            Format::Mp3 => "mp3",
            Format::Wav => "wav",
        }
    }
    fn of_ending(ending: &str) -> Option<Self> {
        [Format::Flac, Format::Mp3, Format::Wav].into_iter().find(|f| f.ending() == ending)
    }
    /// For DLNA: it is sent as it comes, cannot be sought in and does not end.
    fn features(self) -> String {
        let profile = if self == Format::Mp3 { "DLNA.ORG_PN=MP3;" } else { "" };
        format!("{profile}DLNA.ORG_OP=00;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=0D700000000000000000000000000000")
    }
}
/// What a device can show while it plays.
#[derive(Clone, Debug, Default, PartialEq)]
struct About {
    title: String,
    artist: String,
    cover: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Starting,
    Playing,
    Paused,
    Failed,
}
#[derive(Clone, Debug, PartialEq)]
struct Status {
    phase: Phase,
    /// Seconds since the recording began, as the device plays it.
    position: Option<f64>,
    volume: Option<f32>,
}
/// The device was reached and said no, in these words.
#[derive(Debug)]
struct Refused(String);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Refused {}
trait Receiver: Send {
    fn load(&mut self, url: &str, format: Format, about: &About) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
    fn volume(&mut self, volume: f32) -> Result<()>;
    fn status(&mut self) -> Result<Status>;
    /// Somebody else plays on it now.
    fn taken(&self) -> bool {
        false
    }
    fn leave(&mut self) {}
    /// How long until it is asked again how it is.
    fn patience(&self) -> Duration;
}

/// Look for devices, for a few seconds. Each is handed on as it answers, and may be again.
pub fn look(time: Duration, found: impl Fn(Device) + Sync) {
    std::thread::scope(|s| {
        s.spawn(|| dlna::look(None, time, &found));
        cast::look(None, time, &found);
    });
}
/// The outputs of this computer, as the system has them.
pub fn outputs() -> Vec<Output> {
    use rodio::cpal::{
        DeviceType, InterfaceType,
        traits::{DeviceTrait, HostTrait},
    };
    let host = rodio::cpal::default_host();
    let default = host.default_output_device().and_then(|d| d.description().ok()).map(|d| d.name().to_owned()).unwrap_or_default();
    let mut all: Vec<Output> = host
        .output_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| d.description().ok())
        .map(|d| {
            let (name, of) = crate::audio::output_name(d.name());
            let bluetooth = d.interface_type() == InterfaceType::Bluetooth;
            let looks = looks(&format!("{name} {of}"), matches!(d.device_type(), DeviceType::Headphones | DeviceType::Headset), matches!(d.interface_type(), InterfaceType::Hdmi | InterfaceType::DisplayPort));
            Output { default: d.name() == default, id: d.name().to_owned(), name, of, looks, bluetooth }
        })
        .collect();
    all.sort_by_key(|o| !o.default);
    all.dedup_by(|a, b| a.id == b.id);
    all
}
/// What an output is, by what the system knows of it and by its name.
fn looks(name: &str, worn: bool, screen: bool) -> Looks {
    let name = name.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if worn || says(&["headphone", "headset", "earbud", "airpods", "buds", "kopfhörer", "slušalice"]) {
        Looks::Headphones
    } else if screen || says(&["hdmi", "displayport", "monitor", " tv", "nvidia high definition", "amd high definition", "intel(r) display"]) {
        Looks::Tv
    } else {
        Looks::Speaker
    }
}

/// How playing on a device goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Starting,
    Playing,
    /// Nothing is played on it at the moment.
    Resting,
    /// It was stopped there, or somebody else plays on it now.
    Stopped,
    /// It does not answer any more, or would not play. Why.
    Lost(String),
}
/// A device that plays, as the window shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Elsewhere {
    pub id: String,
    pub name: String,
    pub stage: Stage,
    pub volume: Option<f32>,
}

struct Wanted {
    /// The playing the device should be at.
    playing: Option<u64>,
    about: About,
    volume: Option<f32>,
}
struct Inner {
    server: serve::Server,
    wanted: Mutex<Wanted>,
    wake: Condvar,
    stage: Mutex<(Stage, Option<f32>)>,
    /// How far the device is behind what has been made, in milliseconds, once that is known.
    behind: std::sync::atomic::AtomicU32,
    stop: AtomicBool,
}
fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
/// A device Rillune plays on, for as long as this is kept.
pub struct Remote {
    pub device: Device,
    inner: Arc<Inner>,
    talker: Option<std::thread::JoinHandle<()>>,
}
impl Remote {
    /// Leave the device quiet, and give it a moment to hear that before the program ends.
    pub fn finish(mut self) {
        let talker = self.talker.take();
        drop(self);
        let until = Instant::now() + Duration::from_millis(1500);
        while talker.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    /// Begin with a device. It answers later: see `state`.
    pub fn open(device: Device, ffmpeg: &Path) -> Result<Self> {
        let local = net::toward(device.address.ip()).ok_or_else(|| anyhow::anyhow!("This computer is not on a network."))?;
        let inner = Arc::new(Inner {
            server: serve::Server::open(local, device.address.ip(), ffmpeg)?,
            wanted: Mutex::new(Wanted { playing: None, about: About::default(), volume: None }),
            wake: Condvar::new(),
            stage: Mutex::new((Stage::Starting, None)),
            behind: std::sync::atomic::AtomicU32::new(UNKNOWN),
            stop: AtomicBool::new(false),
        });
        let (i, d, ffmpeg) = (inner.clone(), device.clone(), ffmpeg.to_owned());
        let talker = std::thread::Builder::new().name("rillune-remote".into()).spawn(move || control(&i, &d, &ffmpeg))?;
        Ok(Self { device, inner, talker: Some(talker) })
    }
    pub fn mixer(&self) -> rodio::mixer::Mixer {
        self.inner.server.mixer()
    }
    /// Whether something is on its way to the device.
    pub fn going(&self) -> bool {
        self.inner.server.playing().is_some()
    }
    /// Whether the device was told to come for it.
    pub fn started(&self) -> bool {
        held(&self.inner.wanted).playing.is_some()
    }
    /// A new beginning at this rate, with a new mixer. Nothing is heard until `start`.
    pub fn fresh(&self, rate: u32) {
        self.hush();
        self.inner.server.fresh(rate);
    }
    /// The same, with the mixer there is.
    pub fn again(&self) {
        self.hush();
        self.inner.server.again();
    }
    /// Do something that waits for the sound to run, while it runs unheard.
    pub fn running<T: Send>(&self, act: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            let acting = s.spawn(act);
            while !acting.is_finished() {
                self.inner.server.run();
                std::thread::sleep(Duration::from_micros(200));
            }
            acting.join().unwrap_or_else(|p| std::panic::resume_unwind(p))
        })
    }
    /// The device comes for what is in the mixer now.
    pub fn start(&self, title: &str, artist: &str, cover: Option<PathBuf>) {
        self.inner.server.cover(cover);
        let playing = self.inner.server.playing();
        let mut w = held(&self.inner.wanted);
        w.playing = playing;
        w.about = About { title: title.into(), artist: artist.into(), cover: playing.and_then(|p| self.inner.server.cover_url(p)) };
        let mut stage = held(&self.inner.stage);
        // One that is lost stays lost: nobody speaks to it any more.
        if !matches!(stage.0, Stage::Lost(_)) {
            stage.0 = Stage::Starting;
        }
        self.inner.wake.notify_all();
    }
    /// Quiet at once: what is on its way is thrown away.
    pub fn hush(&self) {
        self.inner.server.hush();
        self.inner.behind.store(UNKNOWN, Ordering::Relaxed);
        held(&self.inner.wanted).playing = None;
        self.inner.wake.notify_all();
    }
    pub fn volume(&self, volume: f32) {
        held(&self.inner.wanted).volume = Some(volume.clamp(0., 1.));
        held(&self.inner.stage).1 = Some(volume.clamp(0., 1.));
        self.inner.wake.notify_all();
    }
    /// The seconds between the sound being made and being heard there.
    pub fn behind(&self) -> f32 {
        match self.inner.behind.load(Ordering::Relaxed) {
            // It has not begun: nothing of what was made has been heard.
            UNKNOWN => self.inner.server.made() as f32,
            millis => millis as f32 / 1000.,
        }
    }
    pub fn state(&self) -> Elsewhere {
        let (stage, volume) = held(&self.inner.stage).clone();
        Elsewhere { id: self.device.id.clone(), name: self.device.name.clone(), stage, volume }
    }
}
impl Drop for Remote {
    fn drop(&mut self) {
        self.inner.server.hush();
        self.inner.stop.store(true, Ordering::Release);
        self.inner.wake.notify_all();
    }
}

fn runs(ffmpeg: &Path) -> bool {
    use crate::process::CommandExt as _;
    use std::process::{Command, Stdio};
    Command::new(ffmpeg).arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).without_console().status().is_ok_and(|s| s.success())
}
fn open(device: &Device) -> Result<(Box<dyn Receiver>, Vec<Format>)> {
    Ok(match &device.way {
        Way::Dlna(doors) => {
            let (r, f) = dlna::Renderer::open(doors)?;
            (Box::new(r), f)
        }
        Way::Cast => {
            let (c, f) = cast::Cast::open(device.address)?;
            (Box::new(c), f)
        }
    })
}
/// How long a device has to come for the music once it was told to.
const COMES: Duration = Duration::from_secs(12);
const UNKNOWN: u32 = u32::MAX;
/// How long it may stay silent about itself.
const ANSWERS: Duration = Duration::from_secs(12);

/// Speaks to the device until the player is done with it.
fn control(inner: &Inner, device: &Device, ffmpeg: &Path) {
    let tell = |stage: Stage| held(&inner.stage).0 = stage;
    let stopped = || inner.stop.load(Ordering::Acquire);
    let (mut receiver, mut formats) = match open(device) {
        Ok(x) => x,
        Err(_) => return tell(Stage::Lost(format!("{} does not answer.", device.name))),
    };
    // Without FFmpeg there is only one way to send it.
    if !runs(ffmpeg) {
        formats.retain(|f| *f == Format::Wav);
    }
    // What is playing there, as which format, since when, and whether it ever sounded.
    let mut on: Option<u64> = None;
    let mut which = 0;
    let mut since = Instant::now();
    let mut sounded = false;
    let mut answered = Instant::now();
    let mut asked: Option<Instant> = None;
    // A volume that was set is not overruled by what the device said just before.
    let mut set = Instant::now();
    loop {
        let (playing, about, volume) = {
            let mut w = held(&inner.wanted);
            if w.playing == on && w.volume.is_none() && !stopped() {
                w = inner.wake.wait_timeout(w, receiver.patience().min(Duration::from_millis(250))).unwrap_or_else(|p| p.into_inner()).0;
            }
            (w.playing, w.about.clone(), w.volume.take())
        };
        if stopped() {
            if on.is_some() {
                let _ = receiver.stop();
            }
            receiver.leave();
            return;
        }
        if let Some(v) = volume {
            set = Instant::now();
            let _ = receiver.volume(v);
        }
        let begin = |receiver: &mut Box<dyn Receiver>, playing: u64, which: usize| {
            let format = formats.get(which).copied().unwrap_or(Format::Wav);
            receiver.load(&inner.server.url(playing, format), format, &about)
        };
        let failed = |e: &anyhow::Error| if e.is::<Refused>() { format!("{} said: {e}", device.name) } else { format!("{} stopped answering.", device.name) };
        if playing != on {
            match playing {
                None => {
                    on = None;
                    let _ = receiver.stop();
                    tell(Stage::Resting);
                    continue;
                }
                Some(p) => {
                    // Whoever skips through ten songs hears the one they stop at.
                    std::thread::sleep(Duration::from_millis(120));
                    if held(&inner.wanted).playing != playing {
                        continue;
                    }
                    (since, sounded, asked) = (Instant::now(), false, None);
                    answered = Instant::now();
                    on = Some(p);
                    tell(Stage::Starting);
                    if let Err(e) = begin(&mut receiver, p, which) {
                        if e.is::<Refused>() && which + 1 < formats.len() {
                            which += 1;
                            on = None;
                        } else {
                            return tell(Stage::Lost(failed(&e)));
                        }
                    }
                    continue;
                }
            }
        }
        if asked.is_some_and(|a| a.elapsed() < receiver.patience()) {
            continue;
        }
        asked = Some(Instant::now());
        let status = match receiver.status() {
            Ok(s) => {
                answered = Instant::now();
                s
            }
            Err(_) if answered.elapsed() > ANSWERS => return tell(Stage::Lost(format!("{} stopped answering.", device.name))),
            Err(_) => continue,
        };
        if let Some(v) = status.volume
            && set.elapsed() > Duration::from_secs(2)
        {
            held(&inner.stage).1 = Some(v);
        }
        let Some(p) = on else {
            tell(Stage::Resting);
            continue;
        };
        if held(&inner.wanted).playing != on {
            continue;
        }
        if receiver.taken() {
            on = None;
            held(&inner.wanted).playing = None;
            inner.server.hush();
            tell(Stage::Stopped);
            continue;
        }
        let came = inner.server.asked() > 0;
        match status.phase {
            Phase::Playing if came => {
                if !sounded {
                    (sounded, since) = (true, Instant::now());
                }
                tell(Stage::Playing);
                let behind = status.position.filter(|at| *at > 0.).map(|at| inner.server.made() - at);
                if let Some(behind) = behind.filter(|b| (0. ..30.).contains(b)) {
                    inner.behind.store((behind * 1000.) as u32, Ordering::Relaxed);
                } else if since.elapsed() > Duration::from_secs(4) && inner.behind.load(Ordering::Relaxed) == UNKNOWN {
                    // A device that does not count: about what they all hold ready.
                    inner.behind.store(3000, Ordering::Relaxed);
                }
            }
            Phase::Starting | Phase::Paused if sounded => {}
            // It had been playing: somebody stopped it there.
            Phase::Idle if sounded => {
                on = None;
                held(&inner.wanted).playing = None;
                inner.server.hush();
                tell(Stage::Stopped);
            }
            _ => {
                let late = since.elapsed() > COMES;
                let cannot = status.phase == Phase::Failed && since.elapsed() > Duration::from_millis(600);
                if !cannot && !late {
                    continue;
                }
                // What it cannot play as one format it may as another.
                if (cannot || came) && which + 1 < formats.len() {
                    which += 1;
                    since = Instant::now();
                    if let Err(e) = begin(&mut receiver, p, which) {
                        return tell(Stage::Lost(failed(&e)));
                    }
                } else if came {
                    return tell(Stage::Lost(format!("{} cannot play what Rillune sends.", device.name)));
                } else {
                    return tell(Stage::Lost(format!("{} could not reach this computer. A firewall may be in the way.", device.name)));
                }
            }
        }
    }
}
