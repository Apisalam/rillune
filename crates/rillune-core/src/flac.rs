//! Whether a FLAC is all there, asked before one is kept as a download.
//!
//! A FLAC says at its beginning how many samples it has and, from most programs, what sum
//! they come to (MD5). Reading it once from end to end shows whether that is true: a file
//! that was cut short, or that has a hole or a changed byte in it, is told from a whole one.

use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use symphonia::core::{codecs::DecoderOptions, errors::Error, formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint};

const BROKEN: &str = "The FLAC that came is broken, so it was not kept";

/// What a FLAC says of itself in its first block.
#[derive(Debug, PartialEq)]
struct Header {
    rate: u32,
    /// None when whoever made it did not say.
    frames: Option<u64>,
    summed: bool,
}

/// The header, or nothing when the file is no FLAC at all.
fn header(file: &Path) -> Result<Option<Header>> {
    let mut f = File::open(file)?;
    let mut start = [0u8; 10];
    let n = f.by_ref().take(10).read(&mut start)?;
    // Some programs put tags of the MP3 kind in front of it.
    if n == 10 && start.starts_with(b"ID3") {
        let long = start[6..].iter().fold(0u64, |n, b| n << 7 | u64::from(b & 0x7f));
        f.seek(SeekFrom::Start(10 + long))?;
    } else {
        f.seek(SeekFrom::Start(0))?;
    }
    let mut b = [0u8; 42];
    let mut have = 0;
    while have < b.len() {
        match f.read(&mut b[have..])? {
            0 => break,
            n => have += n,
        }
    }
    if have < 4 || !b.starts_with(b"fLaC") {
        return Ok(None);
    }
    ensure!(have == b.len() && b[4] & 0x7f == 0 && b[5..8] == [0, 0, 34], "{BROKEN}: it does not say what is in it.");
    let about = &b[8..];
    let rate = u32::from(about[10]) << 12 | u32::from(about[11]) << 4 | u32::from(about[12]) >> 4;
    ensure!(rate > 0, "{BROKEN}: it does not say what is in it.");
    let frames = u64::from(about[13] & 0x0f) << 32 | u64::from(u32::from_be_bytes([about[14], about[15], about[16], about[17]]));
    Ok(Some(Header { rate, frames: (frames > 0).then_some(frames), summed: about[18..34].iter().any(|b| *b != 0) }))
}

/// Reads a FLAC from end to end and says what is wrong with it, if anything is. Any other
/// kind of file is left alone.
pub fn check(file: &Path, canceled: &dyn Fn() -> bool) -> Result<()> {
    let Some(says) = header(file)? else {
        // One that is called a FLAC and is none is as good as broken.
        ensure!(!file.extension().is_some_and(|e| e.eq_ignore_ascii_case("flac")), "{BROKEN}: it is no FLAC.");
        return Ok(());
    };
    let mut hint = Hint::new();
    hint.with_extension("flac");
    let stream = MediaSourceStream::new(Box::new(File::open(file)?), Default::default());
    let mut format = symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default()).map_err(|_| anyhow::anyhow!("{BROKEN}: its beginning cannot be read."))?.format;
    let track = format.default_track().context("The FLAC has nothing in it.")?;
    let mut decoder = match symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions { verify: says.summed }) {
        Ok(d) => d,
        // A rare kind that is not read here. That does not make it broken.
        Err(_) => return Ok(()),
    };
    let mut frames = 0u64;
    loop {
        ensure!(!canceled(), "Canceled");
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::IoError(e)) => return Err(e.into()),
            Err(_) => bail!("{BROKEN}: a part of it cannot be read."),
        };
        // A damaged part is passed over in silence. What comes behind it then begins too late.
        ensure!(packet.ts() == frames, "{BROKEN}: a part of it is missing {}.", at(frames, says.rate));
        match decoder.decode(&packet) {
            Ok(sound) => frames += sound.frames() as u64,
            Err(Error::Unsupported(_)) => return Ok(()),
            Err(_) => bail!("{BROKEN}: a part of it cannot be read {}.", at(frames, says.rate)),
        }
    }
    ensure!(frames > 0, "{BROKEN}: there is no sound in it.");
    if let Some(all) = says.frames {
        ensure!(frames >= all, "{BROKEN}: it ends {}, and should go on to {}.", at(frames, says.rate), clock(all, says.rate));
        ensure!(frames == all, "{BROKEN}: it is longer than it says.");
    }
    ensure!(decoder.finalize().verify_ok != Some(false), "{BROKEN}: its sound is not what it was made from.");
    Ok(())
}

/// The same, and a broken one is deleted.
pub fn check_or_drop(file: &Path, canceled: &dyn Fn() -> bool) -> Result<()> {
    let found = check(file, canceled);
    if found.is_err() {
        let _ = std::fs::remove_file(file);
    }
    found
}

fn clock(frames: u64, rate: u32) -> String {
    let s = frames / u64::from(rate.max(1));
    format!("{}:{:02}", s / 60, s % 60)
}
fn at(frames: u64, rate: u32) -> String {
    format!("at {}", clock(frames, rate))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rillune-flac-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }
    /// Four seconds that were never a song, and the same with the sum of its samples in the
    /// header, as most programs write it.
    pub(crate) fn made(name: &str, deep: bool, summed: bool) -> PathBuf {
        let path = place(name);
        let mut rng = fastrand::Rng::with_seed(11);
        let sound: Vec<f32> = (0..4 * 44_100 * 2).map(|i| ((i / 2) as f32 * 0.04).sin() * 0.5 + rng.f32() * 0.01).collect();
        crate::bare::encode(&mut sound.iter().copied(), 44_100, "flac", deep, &path, &|| false, &mut |_| ()).unwrap();
        if summed {
            use md5::Digest;
            // The samples as they are in the file, in whole numbers, the lowest byte first.
            let stream = MediaSourceStream::new(Box::new(File::open(&path).unwrap()), Default::default());
            let mut format = symphonia::default::get_probe().format(&Hint::new(), stream, &Default::default(), &Default::default()).unwrap().format;
            let mut decoder = symphonia::default::get_codecs().make(&format.default_track().unwrap().codec_params, &Default::default()).unwrap();
            let mut sum = md5::Md5::new();
            while let Ok(p) = format.next_packet() {
                let symphonia::core::audio::AudioBufferRef::S32(b) = decoder.decode(&p).unwrap() else { panic!("not whole numbers") };
                use symphonia::core::audio::Signal;
                for i in 0..b.frames() {
                    for c in 0..2 {
                        // The decoder fills the 32 bits from the top.
                        if deep { sum.update(&(b.chan(c)[i] >> 8).to_le_bytes()[..3]) } else { sum.update((b.chan(c)[i] >> 16).to_le_bytes().split_at(2).0) }
                    }
                }
            }
            let mut all = std::fs::read(&path).unwrap();
            all[26..42].copy_from_slice(&sum.finalize());
            std::fs::write(&path, all).unwrap();
        }
        path
    }
    fn wrong(file: &Path) -> String {
        check(file, &|| false).unwrap_err().to_string()
    }

    #[test]
    fn a_whole_flac_is_whole_with_and_without_a_sum() {
        for (deep, summed) in [(false, false), (false, true), (true, false), (true, true)] {
            let f = made(&format!("whole-{deep}-{summed}.flac"), deep, summed);
            assert_eq!(header(&f).unwrap(), Some(Header { rate: 44_100, frames: Some(4 * 44_100), summed }));
            check(&f, &|| false).unwrap_or_else(|e| panic!("{deep} {summed}: {e}"));
        }
        assert_eq!(check(&made("stopped.flac", false, true), &|| true).unwrap_err().to_string(), "Canceled");
    }

    #[test]
    fn a_broken_flac_is_told_from_a_whole_one() {
        let whole = std::fs::read(made("base.flac", false, false)).unwrap();
        let summed = std::fs::read(made("summed.flac", false, true)).unwrap();
        let f = place("broken.flac");
        // Cut short anywhere, in the header as well.
        for part in [5, 30, 60, 90, 99] {
            std::fs::write(&f, &whole[..whole.len() * part / 100]).unwrap();
            assert!(wrong(&f).starts_with(BROKEN), "{part}");
        }
        for n in [0, 3, 4, 20, 41] {
            std::fs::write(&f, &whole[..n]).unwrap();
            assert!(wrong(&f).starts_with(BROKEN), "{n} bytes");
        }
        std::fs::write(&f, &whole[..whole.len() / 2]).unwrap();
        assert!(wrong(&f).contains("ends at 0:0") && wrong(&f).contains("go on to 0:04"), "{}", wrong(&f));
        // A piece missing from the middle, and one byte that is another.
        let mut hole = whole.clone();
        hole.drain(whole.len() / 3..whole.len() / 3 + 20_000);
        std::fs::write(&f, &hole).unwrap();
        assert!(wrong(&f).contains("missing"), "{}", wrong(&f));
        for n in 1..20 {
            let mut other = whole.clone();
            other[whole.len() * n / 20] ^= 0x10;
            std::fs::write(&f, &other).unwrap();
            assert!(check(&f, &|| false).is_err(), "a byte changed at {n} twentieths");
        }
        // Everything reads well, and still is not what was put in.
        let mut other = summed.clone();
        other[30] ^= 1;
        std::fs::write(&f, &other).unwrap();
        assert!(wrong(&f).contains("not what it was made from"), "{}", wrong(&f));
        // A page that says no, saved under the name of a song.
        std::fs::write(&f, "<html>Not found</html>").unwrap();
        assert!(wrong(&f).contains("no FLAC"));
        assert!(check_or_drop(&f, &|| false).is_err() && !f.exists());
        // Any other kind is none of its business.
        let mp3 = place("song.mp3");
        std::fs::write(&mp3, b"ID3 and whatever").unwrap();
        assert!(check_or_drop(&mp3, &|| false).is_ok() && mp3.exists());
    }

    /// The three ways a song becomes a file the listener keeps. A broken FLAC is told of in each,
    /// and nothing of it stays, neither in the folder nor in the cache nor in the library.
    #[test]
    fn no_broken_flac_stops_the_one_that_looks_at_it() {
        let whole = std::fs::read(made("mutated.flac", false, false)).unwrap();
        // A second of it is enough, and quick to read.
        let short = &whole[..whole.len() / 8];
        let f = place("any.flac");
        crate::outside::broken::files("flac", 400, &[short, &whole[..60]], &f, || assert!(check(&f, &|| false).is_err()));
    }

    #[test]
    fn a_broken_flac_is_never_kept_as_a_download() {
        use crate::{download, model::Track, provider::Tools, render};
        let dir = place("kept");
        let _ = std::fs::remove_dir_all(&dir);
        let (cache, folder) = (dir.join("cache"), dir.join("folder"));
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let whole = std::fs::read(made("kept-whole.flac", false, true)).unwrap();
        let short = &whole[..whole.len() * 2 / 3];
        let song = Track { id: "soundcloud:1".into(), source: "SoundCloud".into(), location: "https://soundcloud.com/x/y".into(), title: "Low Tide".into(), artist: "Marlow Vane".into(), codec: "FLAC".into(), duration: 4., ..Track::default() };
        let here = |d: &Path| std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
        let none = Tools { yt_dlp: "none".into(), ffmpeg: "none".into(), cookies: None };

        // Carried over as it came.
        let from = dir.join("came.flac");
        let options = render::Options { format: "same".into(), ..Default::default() };
        let make = || render::make(&none.ffmpeg, &from, &song, &options, &folder, &Default::default(), &|| false, &mut |_| ());
        std::fs::write(&from, short).unwrap();
        assert!(make().unwrap_err().to_string().starts_with(BROKEN));
        assert!(here(&folder).is_empty(), "{:?}", here(&folder));
        std::fs::write(&from, &whole).unwrap();
        assert_eq!(make().unwrap().len(), 1);

        // Fetched for a download, in whatever format: what is broken goes, and comes anew the next time.
        let kept = cache.join(format!("{}.audio", crate::model::digest(song.id.as_bytes())));
        let fetch = || render::recording(&none, &song, &cache, crate::source::Quality::Max, &|| false, &mut |_, _| ());
        std::fs::write(&kept, &whole).unwrap();
        assert_eq!(fetch().unwrap().1, kept);
        std::fs::write(&kept, short).unwrap();
        assert!(fetch().unwrap_err().to_string().starts_with(BROKEN));
        assert!(!kept.exists());
        // The listener's own file is not deleted, whatever is the matter with it.
        let own = Track { id: "own".into(), source: "Local".into(), location: from.to_string_lossy().into(), ..song.clone() };
        std::fs::write(&from, short).unwrap();
        let _ = render::recording(&none, &own, &cache, crate::source::Quality::Max, &|| false, &mut |_, _| ());
        assert!(from.exists());

        // Made by the helper program, played here by a script that hands over a file.
        for (body, good) in [(short, false), (&whole[..], true)] {
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(&from, body).unwrap();
            let to = folder.join("Marlow Vane - Low Tide.flac");
            #[cfg(windows)]
            let (tool, text) = (dir.join("helper.cmd"), format!("@copy /y \"{}\" \"{}\" >nul\r\n", from.display(), to.display()));
            #[cfg(not(windows))]
            let (tool, text) = (dir.join("helper"), format!("#!/bin/sh\ncp '{}' '{}'\n", from.display(), to.display()));
            std::fs::write(&tool, text).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let tools = Tools { yt_dlp: tool.clone(), ffmpeg: tool, cookies: None };
            let request = download::request_for(&song, "flac", "0").unwrap();
            let came = download::download(&tools, &request, &folder, &dir.join("library.db"), &dir.join("covers"), &|| false);
            assert_eq!(came.is_ok(), good, "{:?}", came.err().map(|e| e.to_string()));
            assert_eq!(to.exists(), good);
            assert_eq!(crate::store::Store::open(&dir.join("library.db")).unwrap().radio_pool(9).unwrap().len(), usize::from(good));
            if !good {
                assert!(download::download(&tools, &request, &folder, &dir.join("library.db"), &dir.join("covers"), &|| false).is_err_and(|e| e.to_string().starts_with(BROKEN)));
            }
        }
        // TIDAL's songs are not downloaded at all.
        assert!(download::request_for(&Track { source: "TIDAL".into(), id: "tidal:track:1".into(), ..song }, "flac", "0").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_ffmpeg_makes_is_whole() {
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            return;
        }
        for (name, form) in [("ff16.flac", "s16"), ("ff24.flac", "s32")] {
            let f = place(name);
            let done = std::process::Command::new(&ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=330:d=3:r=96000", "-ac", "2", "-sample_fmt", form]).arg(&f).status().unwrap();
            assert!(done.success() && header(&f).unwrap().unwrap().summed);
            check(&f, &|| false).unwrap();
        }
    }
}
