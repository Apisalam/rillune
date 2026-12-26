//! Songs as files: in the format that was chosen, with the sound that was set or as they
//! were made, whole or a part of them, named and tagged. The sound goes through the very
//! effects that are heard while a song plays, only faster than it would play.

use crate::{
    dsp::{Effects, Parameters},
    model::{Preset, Settings, Track},
    process::CommandExt as _,
    provider::{self, Tools},
    spectrum::Levels,
};
use anyhow::{Context, Result};
use rodio::Source;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

/// What a song is saved as: what it is called in here, what it is called in the window,
/// what that means, the file's ending, and how many kilobits a second of it takes.
pub struct Format {
    pub key: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    ending: &'static str,
    kbps: f64,
    codec: &'static [&'static str],
}
pub const FORMATS: [Format; 8] = [
    Format { key: "same", name: "As it is", note: "Nothing changed", ending: "", kbps: 0., codec: &[] },
    Format { key: "flac", name: "FLAC", note: "Every sample kept", ending: "flac", kbps: 940., codec: &["-c:a", "flac", "-f", "flac"] },
    Format { key: "mp3-320", name: "MP3 320", note: "Plays everywhere", ending: "mp3", kbps: 320., codec: &["-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3", "-f", "mp3"] },
    Format { key: "mp3-256", name: "MP3 256", note: "Plays everywhere", ending: "mp3", kbps: 256., codec: &["-c:a", "libmp3lame", "-b:a", "256k", "-id3v2_version", "3", "-f", "mp3"] },
    Format { key: "mp3-192", name: "MP3 192", note: "Plays everywhere", ending: "mp3", kbps: 192., codec: &["-c:a", "libmp3lame", "-b:a", "192k", "-id3v2_version", "3", "-f", "mp3"] },
    Format { key: "aac-256", name: "AAC", note: "256 kbit/s, for phones", ending: "m4a", kbps: 256., codec: &["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart", "-f", "ipod"] },
    Format { key: "opus-160", name: "Opus", note: "160 kbit/s, small", ending: "opus", kbps: 160., codec: &["-c:a", "libopus", "-b:a", "160k", "-f", "opus"] },
    Format { key: "wav", name: "WAV", note: "Uncompressed", ending: "wav", kbps: 1411., codec: &["-c:a", "pcm_s16le", "-f", "wav"] },
];
pub fn format(key: &str) -> &'static Format {
    FORMATS.iter().find(|f| f.key == key).unwrap_or(&FORMATS[0])
}

/// A sound as the Sound Lab has it, under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    pub name: String,
    pub eq: [f32; 10],
    pub reverb: f32,
    pub echo: f32,
    pub distortion: f32,
    pub pitch: f32,
    pub speed: f32,
    pub linked: bool,
    pub normalize: bool,
    pub preamp: f32,
    pub balance: f32,
    pub ranges: [[f32; 2]; 3],
}
impl Default for Shape {
    fn default() -> Self {
        Self::of("", Parameters::default())
    }
}
impl Shape {
    fn of(name: &str, p: Parameters) -> Self {
        Self {
            name: name.into(),
            eq: p.eq,
            reverb: p.reverb,
            echo: p.echo,
            distortion: p.distortion,
            pitch: p.pitch,
            speed: p.speed,
            linked: p.linked,
            normalize: p.normalize,
            preamp: p.preamp,
            balance: p.balance,
            ranges: p.ranges,
        }
    }
    /// The sound as it is set now.
    pub fn now(settings: &Settings) -> Self {
        Self::of("The sound as it is set now", Parameters::from(settings))
    }
    pub fn preset(p: &Preset, settings: &Settings) -> Self {
        let mut s = settings.clone();
        (s.eq, s.reverb, s.echo, s.distortion, s.pitch, s.speed, s.ranges) = (p.eq, p.reverb, p.echo, p.distortion, p.pitch, p.speed, p.ranges);
        Self::of(&p.name, Parameters::from(&s))
    }
    pub fn parameters(&self) -> Parameters {
        Parameters {
            eq: self.eq,
            reverb: self.reverb,
            echo: self.echo,
            distortion: self.distortion,
            normalize: self.normalize,
            pitch: self.pitch,
            speed: self.speed.clamp(0.4, 2.5),
            linked: self.linked,
            preamp: self.preamp,
            balance: self.balance,
            ranges: self.ranges,
        }
    }
    /// What it does, in a few words.
    pub fn words(&self) -> String {
        let mut out = Vec::new();
        if (self.speed - 1.).abs() > 0.004 {
            out.push(format!("speed {:.2}", self.speed));
        }
        if self.pitch.abs() > 0.04 && !self.linked {
            out.push(format!("pitch {:+.1}", self.pitch));
        }
        for (name, amount) in [("reverb", self.reverb), ("echo", self.echo), ("drive", self.distortion)] {
            if amount > 0.004 {
                out.push(format!("{name} {:.0}%", amount * 100.));
            }
        }
        if self.eq.iter().any(|g| g.abs() > 0.05) {
            out.push("equaliser".into());
        }
        if self.preamp.abs() > 0.05 {
            out.push(format!("preamp {:+.1} dB", self.preamp));
        }
        if self.normalize {
            out.push("even loudness".into());
        }
        if out.is_empty() { "Nothing changed".into() } else { capital(&out.join(", ")) }
    }
    fn changes(&self) -> bool {
        self.words() != "Nothing changed" || self.balance != 0.
    }
}
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// How a song is to be saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub format: String,
    pub sound: Option<Shape>,
    /// Seconds of the song; an end of 0 is the song's own.
    pub from: f64,
    pub to: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Where the parts begin, and their names. Empty for one file.
    pub parts: Vec<(f64, String)>,
    /// The file's name with `{artist}`, `{title}` and `{album}` in it, and its folder.
    pub name: String,
    pub folder: String,
    pub cover: bool,
    pub tags: bool,
    pub lyrics: bool,
}
pub const NAME: &str = "{artist} - {title}";
impl Default for Options {
    fn default() -> Self {
        Self { format: "same".into(), sound: None, from: 0., to: 0., fade_in: 0., fade_out: 0., parts: Vec::new(), name: NAME.into(), folder: String::new(), cover: true, tags: true, lyrics: true }
    }
}
impl Options {
    fn end(&self, duration: f64) -> f64 {
        if self.to > 0. && (duration <= 0. || self.to < duration) { self.to } else { duration }
    }
    pub fn whole(&self, duration: f64) -> bool {
        self.from <= 0.004 && (self.to <= 0. || duration > 0. && self.to >= duration - 0.004)
    }
    /// Whether the sound itself has to be made anew, rather than carried over.
    pub fn touches(&self, duration: f64) -> bool {
        !self.whole(duration) || !self.parts.is_empty() || self.fade_in > 0. || self.fade_out > 0. || self.sound.as_ref().is_some_and(Shape::changes)
    }
    fn speed(&self) -> f64 {
        self.sound.as_ref().map_or(1., |s| f64::from(s.speed.clamp(0.4, 2.5)))
    }
    /// How long what is made lasts.
    pub fn length(&self, duration: f64) -> f64 {
        ((self.end(duration) - self.from).max(0.)) / self.speed()
    }
}

/// Whether a song may be saved, and otherwise why not. What another service or a source
/// the listener attached plays is only played.
pub fn may(track: &Track) -> Result<(), &'static str> {
    let source = track.source.as_str();
    // TIDAL's own songs never, signed in or not, and whatever TIDAL would give: Rillune has no
    // authorization to keep them.
    if crate::source::tidal::is_tidal(track) {
        return Err(crate::source::tidal::NOT_KEPT);
    }
    if source == crate::source::spotify::SOURCE || source.starts_with("Spotify") || source.starts_with("TIDAL") {
        return Err("Songs from Spotify are played, and not saved.");
    }
    if !track.is_local() && crate::plugin::manager().named(source).is_some() {
        return Err("It comes from a source you attached, and those are not saved.");
    }
    if track.id.is_empty() {
        return Err("There is nothing to save.");
    }
    Ok(())
}

/// About how large the file will be.
pub fn estimate(track: &Track, options: &Options) -> u64 {
    let f = format(&options.format);
    let kbps = if f.key == "same" { source_kbps(track) } else { f.kbps };
    (options.length(track.duration) * kbps * 125.) as u64
}
/// The same for several. What a service did not say the length of is taken to be as long as
/// the others are; where none is known, nothing is.
pub fn estimate_all(tracks: &[Track], options: &Options) -> u64 {
    let known: Vec<u64> = tracks.iter().filter(|t| t.duration > 0.).map(|t| estimate(t, options)).collect();
    match known.len() as u64 {
        0 => 0,
        n => known.iter().sum::<u64>() / n * tracks.len() as u64,
    }
}
fn source_kbps(track: &Track) -> f64 {
    match track.bitrate {
        0 if lossless(track) => 940.,
        0 => 150.,
        n => f64::from(n),
    }
}
pub fn lossless(track: &Track) -> bool {
    matches!(track.codec.to_ascii_uppercase().as_str(), "FLAC" | "ALAC" | "WAV" | "AIFF" | "WAVPACK" | "APE")
}

/// A name a file can have on any system.
pub fn file_stem(track: &Track, pattern: &str) -> String {
    let or = |s: &str, d: &str| if s.trim().is_empty() { d.to_owned() } else { s.trim().to_owned() };
    let name = pattern
        .replace("{artist}", &or(&track.artist, "Unknown artist"))
        .replace("{title}", &or(&track.title, "Untitled"))
        .replace("{album}", &or(&track.album, "Single"));
    let mut name = crate::download::sanitize(&name, "Untitled");
    name.retain(|c| !c.is_control());
    let name = name.trim_matches(['.', ' ']).to_owned();
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let taken = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if name.is_empty() || taken { format!("_{name}") } else { name }
}

/// A name nothing has yet.
fn free(folder: &Path, stem: &str, ending: &str) -> PathBuf {
    let mut path = folder.join(format!("{stem}.{ending}"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}).{ending}"));
        n += 1;
    }
    path
}

/// What FFmpeg says of a file: how it is made, how long it is.
pub fn probe(ffmpeg: &Path, file: &Path) -> crate::pcm::Found {
    let mut found = crate::pcm::Found::default();
    if let Ok(out) = Command::new(ffmpeg).args(["-hide_banner", "-nostdin", "-i"]).arg(file).stdin(Stdio::null()).without_console().output() {
        for line in String::from_utf8_lossy(&out.stderr).lines() {
            found.read(line);
        }
    }
    found
}

/// A process that is ended when nobody needs it any more.
struct Held(Child);
impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A file's samples as FFmpeg reads them, in stereo.
struct Pipe {
    from: From,
    rate: u32,
}
enum From {
    Ffmpeg(BufReader<ChildStdout>, #[allow(dead_code)] Held),
    Own(Box<dyn Iterator<Item = f32> + Send>),
}
impl Pipe {
    fn open(ffmpeg: &Path, file: &Path, rate: u32) -> Result<Self> {
        if !ffmpeg.is_file() {
            return Ok(Self { from: From::Own(crate::bare::samples(file, rate)?), rate });
        }
        let mut child = Command::new(ffmpeg)
            .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(file)
            .args(["-vn", "-sn", "-dn", "-f", "f32le", "-acodec", "pcm_f32le", "-ar", &rate.to_string(), "-ac", "2", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .without_console()
            .spawn()
            .context("FFmpeg could not be started.")?;
        let out = BufReader::with_capacity(256 * 1024, child.stdout.take().context("FFmpeg gave nothing.")?);
        Ok(Self { from: From::Ffmpeg(out, Held(child)), rate })
    }
}
impl Iterator for Pipe {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let out = match &mut self.from {
            From::Ffmpeg(out, _) => out,
            From::Own(samples) => return samples.next(),
        };
        let mut four = [0; 4];
        out.read_exact(&mut four).ok()?;
        let x = f32::from_le_bytes(four);
        Some(if x.is_finite() { x } else { 0. })
    }
}
impl Source for Pipe {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        std::num::NonZero::new(2).unwrap_or(std::num::NonZero::<u16>::MIN)
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        std::num::NonZero::new(self.rate).unwrap_or(std::num::NonZero::<u32>::MIN)
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// The part of a file between two moments, with the sound that is wanted on it.
pub fn sound(ffmpeg: &Path, file: &Path, rate: u32, from: f64, to: f64, shape: Option<&Shape>) -> Result<Box<dyn Source<Item = f32> + Send>> {
    let mut pipe = Pipe::open(ffmpeg, file, rate)?;
    let at = |seconds: f64| (crate::outside::seconds(seconds) * f64::from(rate)).round() as usize * 2;
    let skip = at(from);
    // The place is counted in samples, so that a cut is where it was asked for.
    for _ in 0..skip {
        if pipe.next().is_none() {
            break;
        }
    }
    let most = if to > 0. { at(to).saturating_sub(skip) } else { usize::MAX };
    let part = Part { inner: pipe, left: most };
    Ok(match shape.filter(|s| s.changes()) {
        Some(shape) => {
            let mut e = Effects::new(part, Arc::new(Mutex::new(shape.parameters())), Arc::new(Mutex::new(Levels::default())));
            // The shifter gives its first sound late. Playing, nobody hears that; in a
            // file it would be a gap at the front.
            for _ in 0..delay(shape, rate) * 2 {
                e.next();
            }
            Box::new(e)
        }
        None => Box::new(part),
    })
}
/// How many frames late a sound comes out of its effects.
fn delay(shape: &Shape, rate: u32) -> usize {
    let mut s = crate::dsp::Shifter::new(2, rate);
    s.set(shape.parameters().transpose());
    if s.active() { s.latency() } else { 0 }
}
struct Part {
    inner: Pipe,
    left: usize,
}
impl Iterator for Part {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        self.left = self.left.checked_sub(1)?;
        self.inner.next()
    }
}
impl Source for Part {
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
        None
    }
}

/// Read samples through an encoder into a file.
fn encode(ffmpeg: &Path, samples: &mut dyn Iterator<Item = f32>, rate: u32, codec: &[&str], to: &Path, canceled: &dyn Fn() -> bool, made: &mut dyn FnMut(u64)) -> Result<()> {
    let mut child = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "f32le", "-ar", &rate.to_string(), "-ac", "2", "-i", "pipe:0", "-map_metadata", "-1"])
        .args(codec)
        .arg("-y")
        .arg(to)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .without_console()
        .spawn()
        .context("FFmpeg could not be started.")?;
    let input = child.stdin.take().context("FFmpeg takes nothing.")?;
    let errors = child.stderr.take();
    let mut held = Held(child);
    let said = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(e) = errors {
            let _ = e.take(16 * 1024).read_to_string(&mut text);
        }
        text
    });
    let mut out = BufWriter::with_capacity(256 * 1024, input);
    let mut n = 0u64;
    let mut written = Ok(());
    for x in samples {
        written = out.write_all(&x.to_le_bytes());
        if written.is_err() {
            break;
        }
        n += 1;
        if n % 96_000 == 0 {
            anyhow::ensure!(!canceled(), "Canceled");
            made(n / 2);
        }
    }
    let written = written.and_then(|()| out.flush());
    drop(out);
    let ok = held.0.wait()?.success();
    let said = said.join().unwrap_or_default();
    if !ok || written.is_err() {
        anyhow::bail!(why(&said));
    }
    Ok(())
}
/// What FFmpeg said went wrong, as it concerns the listener.
fn why(said: &str) -> String {
    let low = said.to_lowercase();
    if low.contains("no space left") || low.contains("disk full") || low.contains("not enough space") {
        "The disk is full.".into()
    } else if low.contains("permission denied") || low.contains("access is denied") {
        "The folder cannot be written to.".into()
    } else if low.contains("unknown encoder") {
        "This FFmpeg cannot make that format.".into()
    } else {
        let line = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("FFmpeg stopped.");
        line.split_whitespace().map(|w| if w.contains(":\\") || w.starts_with('/') { "the file" } else { w }).collect::<Vec<_>>().join(" ")
    }
}

/// Carry a recording over into a file of its own, untouched.
fn copy(ffmpeg: &Path, from: &Path, to: &Path, ending: &str, canceled: &dyn Fn() -> bool) -> Result<()> {
    let container = match ending {
        "m4a" => "ipod",
        "opus" => "opus",
        "ogg" => "ogg",
        "mp3" => "mp3",
        "flac" => "flac",
        "wav" => "wav",
        _ => "matroska",
    };
    let mut a: Vec<std::ffi::OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-i"].map(Into::into).to_vec();
    a.push(from.into());
    a.extend(["-vn", "-sn", "-dn", "-map", "0:a:0", "-c", "copy", "-map_metadata", "-1", "-f", container, "-y"].map(std::ffi::OsString::from));
    a.push(to.into());
    provider::run(ffmpeg, &a, 64 * 1024, 120, canceled).map(|_| ()).map_err(|e| anyhow::anyhow!(why(&e.to_string())))
}
fn own_ending(codec: &str) -> (&'static str, &'static str) {
    match codec.to_ascii_uppercase().as_str() {
        "OPUS" => ("opus", "opus-160"),
        "AAC" | "M4A" | "MP4" => ("m4a", "aac-256"),
        "MP3" => ("mp3", "mp3-320"),
        "FLAC" => ("flac", "flac"),
        "VORBIS" | "OGG" => ("ogg", "opus-160"),
        "WAV" | "PCM" => ("wav", "wav"),
        _ => ("mka", "flac"),
    }
}

/// What goes into a file beside its sound.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    pub cover: Option<PathBuf>,
    pub lyrics: String,
}

fn tag(file: &Path, track: &Track, title: &str, options: &Options, extras: &Extras) -> Result<()> {
    use lofty::{
        config::WriteOptions,
        file::{AudioFile, TaggedFileExt},
        picture::{MimeType, Picture, PictureType},
        tag::{Accessor, ItemKey, Tag},
    };
    let mut tagged = lofty::read_from_path(file)?;
    let kind = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(kind));
    }
    let Some(t) = tagged.primary_tag_mut() else { return Ok(()) };
    if options.tags {
        t.set_title(title.to_owned());
        if !track.artist.is_empty() {
            t.set_artist(track.artist.clone());
        }
        if !track.album.is_empty() {
            t.set_album(track.album.clone());
        }
    }
    if options.lyrics && !extras.lyrics.is_empty() {
        t.insert_text(ItemKey::Lyrics, extras.lyrics.clone());
    }
    if options.cover
        && let Some(cover) = extras.cover.as_deref()
        && let Ok(bytes) = std::fs::read(cover)
        && bytes.len() < 8 * 1024 * 1024
    {
        let mime = if bytes.starts_with(b"\x89PNG") { MimeType::Png } else { MimeType::Jpeg };
        t.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, bytes));
    }
    tagged.save_to_path(file, WriteOptions::default())?;
    Ok(())
}

/// The tag an earlier build put the id of a song it kept from TIDAL in. It is only read now:
/// nothing is kept from TIDAL.
const TIDAL_TAG: &str = "TIDAL_ID";
const TIDAL_TRACK: &str = "https://tidal.com/browse/track/";

/// The TIDAL id of a song kept from TIDAL, from its file's tags.
pub fn tidal_id_of(file: &Path) -> Option<String> {
    use lofty::{
        file::TaggedFileExt,
        tag::{ItemKey, ItemValue},
    };
    let tagged = lofty::read_from_path(file).ok()?;
    let found = tagged.tags().iter().flat_map(|t| t.items()).find_map(|item| {
        let text = match item.value() {
            ItemValue::Text(s) | ItemValue::Locator(s) => s.as_str(),
            ItemValue::Binary(_) => return None,
        };
        match item.key() {
            ItemKey::Unknown(k) if k.eq_ignore_ascii_case(TIDAL_TAG) || k.ends_with(&format!(":{TIDAL_TAG}")) => Some(text.to_owned()),
            ItemKey::AudioSourceUrl => text.strip_prefix(TIDAL_TRACK).map(str::to_owned),
            _ => None,
        }
    })?;
    let id = found.trim().to_owned();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then_some(id)
}

#[cfg(test)]
pub(crate) fn tag_for_test(file: &Path, track: &Track) {
    tag(file, track, &track.title, &Options::default(), &Extras::default()).unwrap();
}
/// Marks a file as earlier builds marked a song they kept from TIDAL: a comment of that name in
/// FLAC and Ogg, a freeform atom in MP4, the source's address in ID3.
#[cfg(test)]
pub(crate) fn mark_for_test(file: &Path, id: &str) {
    use lofty::{
        config::WriteOptions,
        file::{AudioFile, TaggedFileExt},
        tag::{ItemKey, ItemValue, TagItem, TagType},
    };
    let mut tagged = lofty::read_from_path(file).unwrap();
    let kind = tagged.primary_tag_type();
    tagged.primary_tag_mut().unwrap().insert_unchecked(match kind {
        TagType::Id3v2 => TagItem::new(ItemKey::AudioSourceUrl, ItemValue::Locator(format!("{TIDAL_TRACK}{id}"))),
        TagType::Mp4Ilst => TagItem::new(ItemKey::Unknown(format!("----:com.apple.iTunes:{TIDAL_TAG}")), ItemValue::Text(id.into())),
        _ => TagItem::new(ItemKey::Unknown(TIDAL_TAG.into()), ItemValue::Text(id.into())),
    });
    tagged.save_to_path(file, WriteOptions::default()).unwrap();
}

/// Words with their times, as other players read them.
pub fn lyric_text(l: &crate::lyrics::Lyrics) -> String {
    l.lines
        .iter()
        .map(|(at, line)| if l.synchronized { format!("[{:02}:{:05.2}]{line}", (*at / 60.) as u32, at % 60.) } else { line.clone() })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Make the file, or the files, out of a recording that is on the disk. Nothing has its
/// final name before it is whole.
pub fn make(ffmpeg: &Path, source: &Path, track: &Track, options: &Options, folder: &Path, extras: &Extras, canceled: &dyn Fn() -> bool, progress: &mut dyn FnMut(f32)) -> Result<Vec<PathBuf>> {
    // Without FFmpeg there is what this program can make by itself.
    let bare = !ffmpeg.is_file();
    anyhow::ensure!(!bare || matches!(options.format.as_str(), "same" | "flac" | "wav"), "Downloading in that format needs FFmpeg. Settings has a button that gets it.");
    std::fs::create_dir_all(folder).map_err(|e| anyhow::anyhow!(crate::outside::unwritten(&e)))?;
    let found = if bare { crate::bare::probe(source) } else { probe(ffmpeg, source) };
    let duration = if found.duration > 0. { found.duration } else { track.duration };
    let (from, end) = (options.from.max(0.), options.end(duration));
    anyhow::ensure!(end - from > 0.05 || duration <= 0., "There is nothing between the two ends of the cut.");
    let mut codec = if found.codec.is_empty() { track.codec.clone() } else { found.codec.clone() };
    if codec.is_empty() {
        codec = source.extension().unwrap_or_default().to_string_lossy().into_owned();
    }
    let chosen = format(&options.format);
    let touched = options.touches(duration);
    let (copied, key) = own_ending(&codec);
    let carry = !touched && (chosen.key == "same" || chosen.ending == copied && chosen.key == "flac");
    let made = if chosen.key != "same" { chosen } else { format(if bare && key != "wav" && !carry { "flac" } else { key }) };
    let ending = if carry { copied } else { made.ending };
    // The parts, each with where it starts and ends in the song.
    let mut cuts: Vec<(f64, f64, String)> = Vec::new();
    if options.parts.is_empty() {
        cuts.push((from, end, String::new()));
    } else {
        let mut starts: Vec<(f64, String)> = options.parts.iter().filter(|(at, _)| *at >= from && (end <= 0. || *at < end - 0.05)).cloned().collect();
        starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (i, (at, name)) in starts.iter().enumerate() {
            let until = starts.get(i + 1).map_or(end, |n| n.0);
            cuts.push((*at, until, if name.trim().is_empty() { format!("Part {}", i + 1) } else { name.trim().to_owned() }));
        }
        anyhow::ensure!(!cuts.is_empty(), "None of the parts begins inside the song.");
    }
    let rate = if bare && found.sample_rate > 0 { found.sample_rate } else if [44_100, 48_000, 88_200, 96_000, 176_400, 192_000].contains(&found.sample_rate) { found.sample_rate } else { 48_000 };
    // Opus knows 48 kHz alone.
    let rate = if made.ending == "opus" && !carry { 48_000 } else { rate };
    let deep = found.bit_depth > 16 || touched && lossless(&Track { codec: codec.clone(), ..Track::default() });
    let stem = file_stem(track, if options.name.trim().is_empty() { NAME } else { &options.name });
    let total: f64 = cuts.iter().map(|c| (c.1 - c.0).max(0.)).sum::<f64>().max(0.01);
    let mut before = 0.;
    let mut out: Vec<PathBuf> = Vec::new();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for (i, (start, until, name)) in cuts.iter().enumerate() {
        let temp = folder.join(format!(".rillune-{}-{}.{ending}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let result = (|| -> Result<()> {
            if carry && bare {
                return crate::bare::copy(source, &temp, ending);
            }
            if carry {
                return copy(ffmpeg, source, &temp, ending, canceled);
            }
            let mut args: Vec<&str> = made.codec.to_vec();
            if deep && made.key == "flac" {
                args.splice(2..2, ["-sample_fmt", "s32", "-bits_per_raw_sample", "24"]);
            } else if made.key == "flac" {
                args.splice(2..2, ["-sample_fmt", "s16"]);
            } else if deep && made.key == "wav" {
                args[1] = "pcm_s24le";
            }
            let speed = options.speed();
            let frames = ((until - start).max(0.) / speed * f64::from(rate)).round();
            let (first, last) = ((options.fade_in.max(0.) * f64::from(rate)).min(frames), (options.fade_out.max(0.) * f64::from(rate)).min(frames));
            let mut n = 0u64;
            let mut samples = sound(ffmpeg, source, rate, *start, *until, options.sound.as_ref())?.map(|x| {
                let frame = (n / 2) as f64;
                n += 1;
                let mut gain = 1.;
                if first > 0. && frame < first {
                    gain *= frame / first;
                }
                if last > 0. && frame > frames - last {
                    gain *= ((frames - frame) / last).max(0.);
                }
                if gain >= 1. { x } else { x * gain as f32 }
            });
            let mut told = |done: u64| {
                let part = (done as f64 / frames.max(1.)).min(1.) * (until - start);
                progress(((before + part) / total).min(0.99) as f32);
            };
            if bare {
                crate::bare::encode(&mut samples, rate, made.key, deep, &temp, canceled, &mut told)?;
            } else {
                encode(ffmpeg, &mut samples, rate, &args, &temp, canceled, &mut told)?;
            }
            // A recording that cannot be read, or stops half way, is not a song.
            let got = (n / 2) as f64;
            anyhow::ensure!(got > 0., "The recording could not be read.");
            anyhow::ensure!(*until <= 0. || frames - got < f64::from(rate) * 1.5 + frames * 0.02, "The recording breaks off before its end.");
            Ok(())
        })();
        let finished = result.and_then(|()| {
            anyhow::ensure!(!canceled(), "Canceled");
            anyhow::ensure!(temp.metadata().is_ok_and(|m| m.len() > 64), "Nothing was made.");
            let title = if name.is_empty() { track.title.clone() } else { name.clone() };
            // A file without its tags is better than no file.
            let _ = tag(&temp, track, &title, options, extras);
            if ending == "flac" {
                crate::flac::check(&temp, canceled)?;
            }
            let stem = if name.is_empty() { stem.clone() } else { crate::download::sanitize(&format!("{stem} - {:02} {name}", i + 1), "Part") };
            let mut path = free(folder, &stem, ending);
            let mut moved = std::fs::rename(&temp, &path);
            // Android hides a file that the app saved before it was installed anew, and lets
            // nothing take its place: the next name is tried.
            for n in 2..20 {
                if !moved.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) {
                    break;
                }
                path = free(folder, &format!("{stem} ({n})"), ending);
                moved = std::fs::rename(&temp, &path);
            }
            moved?;
            Ok(path)
        });
        match finished {
            Ok(path) => out.push(path),
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                // Half of a split is not what was asked for.
                for path in &out {
                    let _ = std::fs::remove_file(path);
                }
                return Err(e);
            }
        }
        before += (until - start).max(0.);
        progress((before / total).min(1.) as f32);
    }
    Ok(out)
}

/// The recording itself on the disk, fetched if it is not there. `told` hears how much of
/// it has come, in bytes.
pub fn recording(tools: &Tools, track: &Track, cache: &Path, quality: crate::source::Quality, canceled: &dyn Fn() -> bool, told: &mut dyn FnMut(u64, u64)) -> Result<(Track, PathBuf)> {
    may(track).map_err(|e| anyhow::anyhow!(e))?;
    let ready = provider::prepare(tools, track, cache, false, quality, canceled)?;
    anyhow::ensure!(ready.stream.is_none() && may(&ready.track).is_ok(), "It comes from a source you attached, and those are not saved.");
    let Some(p) = ready.progress.clone() else {
        anyhow::ensure!(ready.path.is_file(), "The file is not there any more.");
        whole(track, &ready.path, cache, canceled)?;
        return Ok((ready.track, ready.path));
    };
    wait(&p, canceled, told)?;
    whole(track, &p.done_path, cache, canceled)?;
    Ok((ready.track, p.done_path.clone()))
}

/// A broken FLAC from a service does not become a download, in FLAC or anything else. Its copy
/// in the cache goes, so that the next try fetches it anew. Only what lies in the cache is
/// Rillune's to delete: a song from a service may be played from the listener's own file, and
/// that one stays, whatever the song is called.
fn whole(track: &Track, file: &Path, cache: &Path, canceled: &dyn Fn() -> bool) -> Result<()> {
    if track.is_local() || !file.starts_with(cache) {
        return Ok(());
    }
    match crate::flac::check(file, canceled) {
        Err(e) if !canceled() => {
            let _ = std::fs::remove_file(file);
            Err(e)
        }
        r => r,
    }
}

/// Until a song is all here, saying how far it is.
fn wait(p: &crate::stream::Progress, canceled: &dyn Fn() -> bool, told: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let start = std::time::Instant::now();
    let mut last = (0, std::time::Instant::now());
    while !p.done() {
        if canceled() {
            p.abandon();
            anyhow::bail!("Canceled");
        }
        if let Some(e) = p.error() {
            anyhow::bail!(provider::explain(&e));
        }
        let have = p.written();
        told(have, p.total().unwrap_or(0));
        if have != last.0 {
            last = (have, std::time::Instant::now());
        }
        anyhow::ensure!(last.1.elapsed().as_secs() < 40 && start.elapsed().as_secs() < 1800, "The service did not answer.");
        std::thread::sleep(Duration::from_millis(60));
    }
    if let Some(e) = p.error() {
        anyhow::bail!(provider::explain(&e));
    }
    Ok(())
}

/// A recording's outline, from left to right: how loud each part of it gets, 0 to 1.
pub fn outline(ffmpeg: &Path, file: &Path, n: usize) -> Result<Vec<f32>> {
    let mut child = Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(file)
        .args(["-vn", "-f", "f32le", "-ar", "4000", "-ac", "1", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .without_console()
        .spawn()?;
    let mut bytes = Vec::new();
    if let Some(out) = child.stdout.take() {
        // An hour of it and no more.
        out.take(4000 * 4 * 3600).read_to_end(&mut bytes)?;
    }
    drop(Held(child));
    let all: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).abs()).collect();
    anyhow::ensure!(!all.is_empty() && n > 0, "Nothing could be read.");
    let level = |i: usize| {
        let (a, b) = (i * all.len() / n, ((i + 1) * all.len() / n).min(all.len()));
        let part = &all[a.min(all.len() - 1)..b.max(a + 1).min(all.len())];
        (part.iter().map(|x| x * x).sum::<f32>() / part.len().max(1) as f32).sqrt()
    };
    let levels: Vec<f32> = (0..n).map(level).collect();
    let top = levels.iter().copied().fold(0.01, f32::max);
    Ok(levels.into_iter().map(|l| (l / top).powf(0.8)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bench(name: &str) -> Option<(PathBuf, PathBuf)> {
        let ffmpeg = Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            eprintln!("skipped: FFmpeg is not installed here");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("rillune-render-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Some((ffmpeg, dir))
    }
    /// Six seconds that click once a second, over a tone.
    fn song(ffmpeg: &Path, dir: &Path) -> PathBuf {
        let path = dir.join("song.flac");
        let ok = Command::new(ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "aevalsrc='if(lt(mod(t,1),0.01),0.9,0.08*sin(2*PI*440*t))':s=44100:d=6", "-ac", "2", "-c:a", "flac", "-sample_fmt", "s16"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(ok.success());
        path
    }
    fn track() -> Track {
        Track { id: "t".into(), title: "One: two".into(), artist: "A/B".into(), album: "Al".into(), source: "Local".into(), duration: 6., ..Track::default() }
    }
    fn hear(ffmpeg: &Path, file: &Path) -> Vec<f32> {
        let mut p = Pipe::open(ffmpeg, file, 44_100).unwrap();
        let mut out = Vec::new();
        while let Some(x) = p.next() {
            out.push(x);
            p.next();
        }
        out
    }
    fn go(ffmpeg: &Path, song: &Path, dir: &Path, o: Options) -> Result<Vec<PathBuf>> {
        make(ffmpeg, song, &track(), &o, dir, &Extras { lyrics: "[00:01.00]Words".into(), ..Extras::default() }, &|| false, &mut |_| {})
    }

    #[test]
    fn a_length_that_is_not_known_is_not_none() {
        let song = |duration| Track { duration, ..Track::default() };
        let o = Options { format: "mp3-320".into(), ..Options::default() };
        let one = estimate(&song(200.), &o);
        assert!(one > 7_000_000);
        assert_eq!(estimate_all(&[song(200.), song(0.), song(0.)], &o), one * 3);
        assert_eq!(estimate_all(&[song(0.)], &o), 0);
    }
    #[test]
    fn every_format_is_made_named_tagged_and_read_back() {
        let Some((ffmpeg, dir)) = bench("formats") else { return };
        let source = song(&ffmpeg, &dir);
        for f in &FORMATS {
            let made = go(&ffmpeg, &source, &dir, Options { format: f.key.into(), ..Options::default() }).unwrap_or_else(|e| panic!("{}: {e}", f.key));
            assert_eq!(made.len(), 1, "{}", f.key);
            let name = made[0].file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.starts_with("AB - One two"), "{name}");
            let d = probe(&ffmpeg, &made[0]).duration;
            assert!((d - 6.).abs() < 0.12, "{}: {d}", f.key);
            let t = Track::local(&made[0]).unwrap();
            assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("One: two", "A/B", "Al"), "{}", f.key);
        }
        assert!(!std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".rillune")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_song_as_it_is_loses_not_one_sample() {
        let Some((ffmpeg, dir)) = bench("same") else { return };
        let source = song(&ffmpeg, &dir);
        let before = hear(&ffmpeg, &source);
        for key in ["same", "flac", "wav"] {
            let made = go(&ffmpeg, &source, &dir, Options { format: key.into(), ..Options::default() }).unwrap();
            assert_eq!(hear(&ffmpeg, &made[0]), before, "{key}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cut_is_where_it_was_asked_for() {
        let Some((ffmpeg, dir)) = bench("cut") else { return };
        let source = song(&ffmpeg, &dir);
        let made = go(&ffmpeg, &source, &dir, Options { format: "flac".into(), from: 1.5, to: 4.25, ..Options::default() }).unwrap();
        let heard = hear(&ffmpeg, &made[0]);
        assert!((heard.len() as f64 / 44_100. - 2.75).abs() < 0.001);
        // The clicks at two and three seconds of the song are half a second and one and a half in.
        let click = |from: f64| heard.iter().enumerate().skip((from * 44_100.) as usize).find(|(_, x)| x.abs() > 0.5).map(|(i, _)| i as f64 / 44_100.).unwrap();
        assert!((click(0.) - 0.5).abs() < 0.01 && (click(0.6) - 1.5).abs() < 0.01, "{} {}", click(0.), click(0.6));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fades_begin_and_end_in_silence() {
        let Some((ffmpeg, dir)) = bench("fade") else { return };
        let source = song(&ffmpeg, &dir);
        let made = go(&ffmpeg, &source, &dir, Options { format: "flac".into(), from: 0.5, to: 3.9, fade_in: 1., fade_out: 1., ..Options::default() }).unwrap();
        let heard = hear(&ffmpeg, &made[0]);
        let loud = |a: usize, b: usize| heard[a..b].iter().fold(0f32, |m, x| m.max(x.abs()));
        let n = heard.len();
        assert!(loud(0, 800) < 0.01 && loud(n - 800, n) < 0.01 && loud(60_000, 70_000) > 0.05);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_saved_is_what_is_heard() {
        let Some((ffmpeg, dir)) = bench("heard") else { return };
        let source = song(&ffmpeg, &dir);
        let shape = Shape { reverb: 0.5, pitch: 3., speed: 0.8, eq: [4., 0., 0., 0., 0., 0., 0., 0., 0., -3.], ..Shape::default() };
        // As the player does it: the same effects over the same samples.
        let mut played = Vec::new();
        let mut e = Effects::new(Pipe::open(&ffmpeg, &source, 44_100).unwrap(), Arc::new(Mutex::new(shape.parameters())), Arc::new(Mutex::new(Levels::default())));
        while let Some(x) = e.next() {
            played.push(x);
            e.next();
        }
        let late = delay(&shape, 44_100);
        played.drain(..late);
        let made = go(&ffmpeg, &source, &dir, Options { format: "flac".into(), sound: Some(shape), ..Options::default() }).unwrap();
        let saved = hear(&ffmpeg, &made[0]);
        assert_eq!(saved.len(), played.len());
        let worst = saved.iter().zip(&played).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 0.0002, "{worst}");
        assert!((saved.len() as f64 / 44_100. - 7.5).abs() < 0.02, "slower is longer: {}", saved.len() as f64 / 44_100.);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_pitched_song_does_not_begin_late() {
        let Some((ffmpeg, dir)) = bench("late") else { return };
        let source = song(&ffmpeg, &dir);
        let made = go(&ffmpeg, &source, &dir, Options { format: "flac".into(), sound: Some(Shape { pitch: 2., ..Shape::default() }), from: 0.5, ..Options::default() }).unwrap();
        let heard = hear(&ffmpeg, &made[0]);
        assert!((heard.len() as f64 / 44_100. - 5.5).abs() < 0.02, "{}", heard.len());
        let loudest = heard[..44_100].iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0 as f64 / 44_100.;
        assert!((loudest - 0.5).abs() < 0.06, "{loudest}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_song_is_split_into_its_parts() {
        let Some((ffmpeg, dir)) = bench("split") else { return };
        let source = song(&ffmpeg, &dir);
        let parts = vec![(3., "Second".into()), (0., "First".into()), (99., "Never".into())];
        let made = go(&ffmpeg, &source, &dir, Options { format: "mp3-192".into(), parts, ..Options::default() }).unwrap();
        let names: Vec<String> = made.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["AB - One two - 01 First.mp3", "AB - One two - 02 Second.mp3"]);
        for p in &made {
            assert!((probe(&ffmpeg, p).duration - 3.).abs() < 0.1);
        }
        assert_eq!(Track::local(&made[1]).unwrap().title, "Second");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_stopped_or_fails_leaves_nothing_behind() {
        let Some((ffmpeg, dir)) = bench("stop") else { return };
        let source = song(&ffmpeg, &dir);
        let there = || std::fs::read_dir(&dir).unwrap().count();
        let before = there();
        assert!(make(&ffmpeg, &source, &track(), &Options { format: "wav".into(), ..Options::default() }, &dir, &Extras::default(), &|| true, &mut |_| {}).is_err());
        assert!(go(&ffmpeg, &source, &dir, Options { from: 5., to: 2., ..Options::default() }).is_err());
        std::fs::write(dir.join("not music.flac"), b"nothing of the kind").unwrap();
        assert!(go(&ffmpeg, &dir.join("not music.flac"), &dir, Options { format: "mp3-320".into(), ..Options::default() }).is_err());
        assert_eq!(there(), before + 1);
        // A name that is taken is not written over.
        let a = go(&ffmpeg, &source, &dir, Options::default()).unwrap();
        let b = go(&ffmpeg, &source, &dir, Options::default()).unwrap();
        assert_ne!(a, b);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A song from a service can be played from the listener's own file, when that is the best copy
    /// there is, and is still called the service's. The file is theirs all the same.
    #[test]
    fn a_listeners_own_file_is_never_deleted_whatever_it_stands_in_for() {
        let dir = std::env::temp_dir().join(format!("rillune-own-stays-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (cache, music) = (dir.join("cache"), dir.join("music"));
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&music).unwrap();
        let (kept, own) = (cache.join("kept.audio"), music.join("Low Tide.flac"));
        for file in [&kept, &own] {
            std::fs::write(file, b"fLaC and then nothing that makes sense").unwrap();
        }
        let song = Track { source: provider::MUSIC.into(), plays_from: "Local".into(), codec: "FLAC".into(), ..track() };
        assert!(whole(&song, &kept, &cache, &|| false).is_err() && !kept.exists());
        assert!(whole(&song, &own, &cache, &|| false).is_ok());
        assert!(own.exists(), "the listener's own file is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_may_not_be_saved_is_not() {
        for source in ["Spotify", "Spotify import", "TIDAL import"] {
            assert!(may(&Track { source: source.into(), ..track() }).is_err(), "{source}");
        }
        // TIDAL's own songs never, signed in or not, whatever TIDAL would give.
        let tidal = Track { source: crate::source::tidal::SOURCE.into(), id: "tidal:1".into(), source_id: "1".into(), ..track() };
        assert_eq!(may(&tidal), Err(crate::source::tidal::NOT_KEPT));
        // Nor is one fetched to be made into a file, whatever asks for it: nothing is written.
        let dir = std::env::temp_dir().join(format!("rillune-never-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for t in [tidal.clone(), Track { source: "Something else".into(), ..tidal.clone() }] {
            let why = recording(&provider::Tools::default(), &t, &dir, crate::source::Quality::Max, &|| false, &mut |_, _| ()).err().expect("it was fetched");
            assert_eq!(why.to_string(), crate::source::tidal::NOT_KEPT);
        }
        assert!(!dir.exists(), "something was written for a TIDAL song");
        for source in ["Local", provider::MUSIC, "SoundCloud", crate::source::subsonic::SOURCE, crate::source::archive::SOURCE] {
            assert!(may(&Track { source: source.into(), ..track() }).is_ok(), "{source}");
        }
    }

    #[test]
    fn a_file_marked_as_kept_from_tidal_is_known_and_made_into_nothing() {
        let dir = std::env::temp_dir().join(format!("rillune-kept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone: Vec<f32> = (0..44_100 * 2).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.5).collect();
        let (kept, own) = (dir.join("kept.flac"), dir.join("own.flac"));
        for f in [&kept, &own] {
            crate::bare::encode(&mut tone.iter().copied(), 44_100, "flac", false, f, &|| false, &mut |_| ()).unwrap();
        }
        let mark = |f: &Path| {
            tag_for_test(f, &Track { title: "Kept".into(), ..track() });
            mark_for_test(f, "164866043");
        };
        mark(&kept);
        tag_for_test(&own, &Track { title: "Mine".into(), ..track() });
        assert_eq!(tidal_id_of(&kept).as_deref(), Some("164866043"));
        assert_eq!(tidal_id_of(&own), None);
        // In the other kinds of tags too, as a file made in another format has them.
        let ffmpeg = provider::Tools::discover("", "").ffmpeg;
        if ffmpeg.is_file() {
            for (ending, codec) in [("mp3", "libmp3lame"), ("m4a", "aac"), ("opus", "libopus")] {
                let f = dir.join(format!("kept.{ending}"));
                let made = Command::new(&ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=330:d=2:r=48000", "-c:a", codec]).arg(&f).status().unwrap();
                assert!(made.success(), "{ending}");
                mark(&f);
                assert_eq!(tidal_id_of(&f).as_deref(), Some("164866043"), "{ending}");
            }
        }
        // Where TIDAL is offered it is neither played nor made into another file, whoever is
        // signed in; it stays where it is. One's own file is as it was.
        let made = |f: &Path| recording(&provider::Tools::default(), &Track { source: "Local".into(), location: f.to_string_lossy().into(), ..track() }, &dir, crate::source::Quality::Max, &|| false, &mut |_, _| ());
        assert!(made(&own).is_ok());
        match made(&kept) {
            Err(e) => assert!(crate::source::tidal::OFFERED && e.to_string() == crate::source::tidal_kept::REFUSED, "{e}"),
            Ok(_) => assert!(!crate::source::tidal::OFFERED),
        }
        assert!(kept.is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_are_ones_a_file_can_have() {
        let t = |a: &str, b: &str| Track { artist: a.into(), title: b.into(), ..Track::default() };
        assert_eq!(file_stem(&t("AC/DC", "What? \"Why\""), NAME), "ACDC - What Why");
        assert_eq!(file_stem(&t("", ""), NAME), "Unknown artist - Untitled");
        assert_eq!(file_stem(&t("x", "con"), "{title}"), "_con");
        assert_eq!(file_stem(&t("x", "..\\..\\evil"), "{title}"), "evil");
        assert!(file_stem(&t("x", &"long ".repeat(200)), NAME).chars().count() <= 180);
    }

    #[test]
    fn an_outline_shows_where_it_is_loud() {
        let Some((ffmpeg, dir)) = bench("outline") else { return };
        let path = dir.join("half.wav");
        assert!(Command::new(&ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", "aevalsrc='if(lt(t,2),0.02,0.8)*sin(2*PI*300*t)':s=44100:d=4"]).arg(&path).status().unwrap().success());
        let o = outline(&ffmpeg, &path, 40).unwrap();
        assert!(o.len() == 40 && o[5] < 0.1 && o[30] > 0.9);
        let _ = std::fs::remove_dir_all(dir);
    }
}
