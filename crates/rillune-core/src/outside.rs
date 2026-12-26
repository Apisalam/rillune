//! What comes from outside Rillune, before anything is done with it: text in whatever way it
//! was written, lengths that are no lengths, files on other people's servers, and readers that
//! may trip over a broken file. And the way back: files written whole or not at all.

use anyhow::Result;
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
    time::Duration,
};

/// The longest anything lasts, in seconds: a month. What is said to be longer is not known.
const LONGEST: f64 = 31. * 86_400.;

/// A length or a place in a song as somebody else wrote it. No number, less than nothing or
/// longer than anything lasts is 0, which everywhere means that it is not known.
pub fn seconds(said: f64) -> f64 {
    if said > 0. && said <= LONGEST { said } else { 0. }
}

/// The same as a time to wait or to show.
pub fn duration(said: f64) -> Duration {
    Duration::from_secs_f64(seconds(said))
}

/// The start of a text somebody else sent, on one line and without what cannot be shown.
pub fn line(text: &str, most: usize) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(most).collect::<String>().trim().to_owned()
}

/// Text however it was written: UTF-8 or UTF-16 with its mark, UTF-8 without one, and
/// otherwise what older programs on this computer write.
pub fn text(bytes: &[u8]) -> String {
    let wide = |from: &[u8], unit: fn([u8; 2]) -> u16| {
        let units = from.chunks_exact(2).map(|p| unit([p[0], p[1]]));
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect::<String>()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            // Cut off in the middle of a letter, it is still UTF-8, if it had such letters before.
            Err(e) if e.error_len().is_none() && !bytes[..e.valid_up_to()].is_ascii() => String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned(),
            Err(_) => own_letters(bytes),
        },
    }
}

/// Bytes in the letters this Windows is set to, where every program before Unicode wrote.
#[cfg(windows)]
fn own_letters(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_ACP, GetACP, MultiByteToWideChar};
    const UTF8: u32 = 65001;
    let Ok(n) = i32::try_from(bytes.len()) else { return western(bytes) };
    // SAFETY: the first call only counts, and the second writes no more than was counted into
    // a buffer of that size.
    unsafe {
        if GetACP() == UTF8 {
            return western(bytes);
        }
        let need = MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), n, std::ptr::null_mut(), 0);
        if need <= 0 {
            return western(bytes);
        }
        let mut wide = vec![0u16; need as usize];
        let got = MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), n, wide.as_mut_ptr(), need);
        String::from_utf16_lossy(&wide[..got.clamp(0, need) as usize])
    }
}
#[cfg(not(windows))]
fn own_letters(bytes: &[u8]) -> String {
    western(bytes)
}

/// Windows-1252, which is Latin-1 with quotes and dashes where Latin-1 has nothing.
fn western(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { HIGH[usize::from(b) - 0x80] } else { char::from(b) }).collect()
}

/// A file from outside, no larger than it may be. It is never read to its end to find out.
pub fn read(path: &Path, most: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(most + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() as u64 <= most, "That file is too large");
    Ok(bytes)
}

/// Whether a path somebody else wrote may be looked at. Merely asking for a file on another
/// computer tells Windows to sign in there, and a name on the internet is nobody the listener
/// knows; one of their own network, or the server the list itself lies on, is.
pub fn may_open(path: &Path, beside: &Path) -> bool {
    match server(path) {
        Server::None => true,
        Server::Named(name) => at_home(&name) || matches!(server(beside), Server::Named(own) if own.eq_ignore_ascii_case(&name)),
        Server::Device => false,
    }
}
/// The share on another computer that a path lies on, if it does.
pub fn share(path: &Path) -> Option<PathBuf> {
    matches!(server(path), Server::Named(_)).then(|| {
        let root = path.components().take(1).map(|p| p.as_os_str()).collect::<PathBuf>();
        root.join(std::path::MAIN_SEPARATOR_STR)
    })
}
#[derive(Debug, PartialEq)]
enum Server {
    None,
    Named(String),
    /// No file: a pipe, a port.
    Device,
}
fn server(path: &Path) -> Server {
    use std::path::Prefix;
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => Server::None,
            Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => Server::Named(server.to_string_lossy().into_owned()),
            Prefix::DeviceNS(_) | Prefix::Verbatim(_) => Server::Device,
        },
        _ => Server::None,
    }
}
/// A name or a number only a network at home has, without the port behind it.
pub fn at_home(server: &str) -> bool {
    // "server@SSL@8080" is a web server to Windows.
    let name = server.split('@').next().unwrap_or_default().to_ascii_lowercase();
    if let Ok(ip) = name.parse::<std::net::Ipv4Addr>() {
        return ip.is_private() || ip.is_loopback() || ip.is_link_local();
    }
    if name.is_empty() || name.starts_with("0x") || name.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return false;
    }
    !name.contains('.') || [".local", ".lan", ".home", ".internal", ".home.arpa"].iter().any(|end| name.ends_with(end))
}

/// Runs a reader over something from outside. One that trips over a broken file costs that
/// file, and not the thread it runs on with everything that was still to be done there.
pub fn guarded<T>(what: &str, job: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).unwrap_or_else(|_| Err(anyhow::anyhow!("{what}")))
}

/// What a music file says of itself, or nothing when its tags cannot be made sense of.
pub fn tags(file: &Path) -> Option<lofty::file::TaggedFile> {
    guarded("", || Ok(lofty::read_from_path(file)?)).ok()
}

/// Writes a file beside its place and then puts it there, so that a full disk or a computer
/// that stops leaves the file there was. With `own`, nobody else on this computer reads it.
pub fn write(path: &Path, bytes: &[u8], own: bool) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}-{}.part", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let part: PathBuf = path.with_file_name(name);
    let done = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // From the first moment, and not only once the secret is in it.
            options.mode(if own { 0o600 } else { 0o666 });
        }
        #[cfg(not(unix))]
        let _ = own;
        let mut file = options.open(&part)?;
        std::io::Write::write_all(&mut file, bytes)?;
        // Else the name can be on the disk before what it names.
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part, path)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

/// Deletes a secret, and what a computer that stopped in the middle of writing it left of it.
pub fn forget(path: &Path) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    for left in path.parent().and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten() {
        let n = left.file_name().to_string_lossy().into_owned();
        if n.strip_prefix(&name).is_some_and(|rest| rest.starts_with('.') && rest.ends_with(".part")) {
            let _ = std::fs::remove_file(left.path());
        }
    }
    std::fs::remove_file(path)
}

/// Puts a file that cannot be read aside under a name of its own, once, so that what follows
/// does not write over it.
pub fn set_aside(path: &Path) {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".unreadable");
    let aside = path.with_file_name(name);
    if !aside.exists() {
        let _ = std::fs::rename(path, aside);
    }
}

/// What a file that could not be written means to a listener.
pub fn unwritten(error: &std::io::Error) -> &'static str {
    use std::io::ErrorKind::*;
    match error.kind() {
        StorageFull | QuotaExceeded | FileTooLarge => "The disk is full.",
        PermissionDenied | ReadOnlyFilesystem => "The folder cannot be written to.",
        NotFound => "The folder is not there any more.",
        _ => "The file could not be written.",
    }
}

/// What went wrong, for the listener: a full disk or a folder that is gone in plain words, and
/// anything else as it was said, without secrets in it.
pub fn said(error: &anyhow::Error) -> String {
    use std::io::ErrorKind::*;
    match error.chain().find_map(|e| e.downcast_ref::<std::io::Error>()) {
        Some(disk) if disk.raw_os_error().is_some() && matches!(disk.kind(), StorageFull | QuotaExceeded | FileTooLarge | PermissionDenied | ReadOnlyFilesystem | NotFound) => unwritten(disk).into(),
        _ => crate::secret::clean(&error.to_string()),
    }
}

/// Breaks good examples in the ways the world does: turned bits, missing and doubled pieces,
/// pieces of other examples, numbers no program expects. Always the same for the same seed, so
/// that what was found is found again.
#[cfg(test)]
pub(crate) mod broken {
    use std::time::{Duration, Instant};

    const ODD: [&[u8]; 34] = [
        b"\0", b"\xFF\xFE", b"\xEF\xBB\xBF", b"\xC3", b"\r", b"\n", b"\"", b"'", b"<", b">", b"[", b"]", b"(", b")", b"{", b"}", b":", b",", b"%", b"&#0;", b"-1", b"0", b"1e999", b"NaN", b"inf",
        b"99999999999999999999", b"18446744073709551615", b"-9223372036854775808", b"4294967295", "\u{130}\u{1E9E}\u{212A}".as_bytes(), "\u{1F3B5}".as_bytes(), "\u{202E}".as_bytes(), b"../../", b"\\\\x\\y\\",
    ];

    /// One example, broken.
    pub fn one(rng: &mut fastrand::Rng, good: &[&[u8]]) -> Vec<u8> {
        let mut b = good[rng.usize(..good.len())].to_vec();
        for _ in 0..rng.usize(1..6) {
            let at = rng.usize(..=b.len());
            let end = (at + rng.usize(..=64)).min(b.len());
            match rng.u8(..9) {
                0 if !b.is_empty() => {
                    let i = at.min(b.len() - 1);
                    b[i] ^= 1 << rng.u8(..8);
                }
                1 if !b.is_empty() => {
                    let i = at.min(b.len() - 1);
                    b[i] = rng.u8(..);
                }
                2 => b.truncate(at),
                3 => drop(b.drain(at..end)),
                4 => {
                    let piece = b[at..end].to_vec();
                    let times = if b.len() < 1 << 16 { rng.usize(1..40) } else { 1 };
                    b.splice(at..at, piece.repeat(times));
                }
                5 | 6 => {
                    let odd = ODD[rng.usize(..ODD.len())];
                    b.splice(at..if rng.bool() { end } else { at }, odd.iter().copied());
                }
                7 => {
                    let other = good[rng.usize(..good.len())];
                    let from = rng.usize(..=other.len());
                    let to = (from + rng.usize(..=256)).min(other.len());
                    b.splice(at..at, other[from..to].iter().copied());
                }
                _ => {
                    // A number somewhere becomes another one.
                    if let Some(i) = b[at..].iter().position(u8::is_ascii_digit).map(|i| at + i) {
                        let n = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
                        let odd = ODD[rng.usize(20..29)];
                        b.splice(i..i + n, odd.iter().copied());
                    }
                }
            }
        }
        b
    }

    /// Tries `read` on broken examples until `rounds` are through, or for `RILLUNE_BREAK`
    /// seconds when that is set. No single one may take longer than a second, and none may
    /// panic; the seed is said, so that it can be looked at again.
    pub fn all(name: &str, rounds: u64, good: &[&[u8]], read: impl Fn(&[u8]) + std::panic::RefUnwindSafe) {
        each(name, rounds, good, |_| (), read);
    }
    /// The same for what is read from a file. How long the disk takes to write it is not
    /// what is asked here, and is not counted.
    pub fn files(name: &str, rounds: u64, good: &[&[u8]], file: &std::path::Path, read: impl Fn() + std::panic::RefUnwindSafe) {
        each(name, rounds, good, |b| std::fs::write(file, b).unwrap(), |_| read());
    }
    fn each(name: &str, rounds: u64, good: &[&[u8]], before: impl Fn(&[u8]), read: impl Fn(&[u8]) + std::panic::RefUnwindSafe) {
        for g in good {
            before(g);
            read(g);
        }
        let long = std::env::var("RILLUNE_BREAK").ok().and_then(|s| s.parse().ok()).map(Duration::from_secs);
        let first = if long.is_some() { 1 << 32 } else { 0 };
        let began = Instant::now();
        let mut seed = first;
        while long.map_or(seed < rounds, |l| began.elapsed() < l) {
            let bytes = one(&mut fastrand::Rng::with_seed(seed), good);
            before(&bytes);
            let start = Instant::now();
            let done = std::panic::catch_unwind(|| read(&bytes));
            let show = String::from_utf8_lossy(&bytes[..bytes.len().min(600)]).into_owned();
            assert!(done.is_ok(), "{name}, seed {seed}: it panicked over {show:?}");
            assert!(start.elapsed() < Duration::from_secs(1), "{name}, seed {seed}: {} bytes took {:?}: {show:?}", bytes.len(), start.elapsed());
            seed += 1;
        }
        eprintln!("{name}: {} broken ones in {:?}", seed - first, began.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_however_it_was_written() {
        let word = "Beyoncé — “Déjà vu”";
        let units: Vec<u16> = word.encode_utf16().collect();
        let mut little = vec![0xFF, 0xFE];
        little.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        let mut big = vec![0xFE, 0xFF];
        big.extend(units.iter().flat_map(|u| u.to_be_bytes()));
        for bytes in [word.as_bytes().to_vec(), ["\u{feff}", word].concat().into_bytes(), little, big] {
            assert_eq!(text(&bytes), word);
        }
        assert_eq!(western(b"Beyonc\xE9 \x97 \x93D\xE9j\xE0 vu\x94"), word);
        assert!(!text(b"Beyonc\xE9, Bj\xF6rk").contains('\u{FFFD}'), "older programs' letters are letters");
        assert_eq!(text(&word.as_bytes()[..10]), "Beyoncé ", "cut off inside a letter");
        assert_eq!(text(b"Caf\xE9").chars().count(), 4, "and this is no cut");
        assert_eq!(text(&[0xFF, 0xFE, 0x41]), "", "half a letter is none");
        assert_eq!(text(b""), "");
    }

    #[test]
    fn a_length_nobody_can_mean_is_not_known() {
        assert_eq!([200.5, 0., -3., f64::NAN, f64::INFINITY, 1e300].map(seconds), [200.5, 0., 0., 0., 0., 0.]);
        assert_eq!(duration(f64::MAX), Duration::ZERO);
        assert_eq!(line("a\r\nb\0c   ", 4), "a  b");
    }

    #[test]
    #[cfg(windows)]
    fn a_list_from_a_stranger_does_not_sign_in_on_their_server() {
        let here = Path::new("E:\\Lists\\a.m3u");
        let may = |p: &str| may_open(Path::new(p), here);
        for fine in ["E:\\Music\\a.mp3", "a.mp3", "..\\a.mp3", "\\\\nas\\music\\a.mp3", "\\\\192.168.1.4\\music\\a.mp3", "//nas/music/a.mp3", "\\\\nas.local\\m\\a.mp3", "\\\\?\\E:\\a.mp3"] {
            assert!(may(fine), "{fine}");
        }
        for not in ["\\\\evil.example\\x\\a.mp3", "//evil.example/x/a.mp3", "\\\\203.0.113.9\\x\\a.mp3", "\\\\evil.example@SSL\\x\\a.mp3", "\\\\?\\UNC\\evil.example\\x\\a.mp3", "\\\\3405803785\\x\\a.mp3", "\\\\.\\pipe\\x"] {
            assert!(!may(not), "{not}");
        }
        assert_eq!(share(Path::new("//nas/music/x/a.mp3")), Some("\\\\nas\\music\\".into()));
        assert_eq!(share(here), None);
        assert!(may_open(Path::new("\\\\files.example\\m\\a.mp3"), Path::new("\\\\files.example\\m\\a.m3u")), "the list lies there itself");
    }

    #[test]
    fn a_file_is_written_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("rillune-whole-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("list.json");
        write(&path, b"one", false).unwrap();
        write(&path, b"two", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(write(&dir.join("gone/list.json"), b"x", false).is_err());
        // Something in the way: nothing is left lying beside it.
        std::fs::create_dir_all(dir.join("folder/inside")).unwrap();
        assert!(write(&dir.join("folder"), b"x", false).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no half files");
        set_aside(&path);
        assert!(!path.exists() && dir.join("list.json.unreadable").is_file());
        assert!(read(&dir.join("list.json.unreadable"), 2).is_err() && read(&dir.join("list.json.unreadable"), 3).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_reader_that_trips_costs_one_file() {
        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let out: Result<()> = guarded("This file is broken.", || panic!("inside a library"));
        std::panic::set_hook(quiet);
        assert_eq!(out.unwrap_err().to_string(), "This file is broken.");
    }

    /// The tags, the cover and the sound of a file, as adding it to the library and playing it
    /// read them. Each kind of file is made by FFmpeg and then broken.
    #[test]
    fn a_broken_music_file_is_read_as_far_as_it_goes() {
        let ffmpeg = crate::provider::Tools::discover("", "").ffmpeg;
        if !ffmpeg.is_file() {
            eprintln!("skipped: FFmpeg is not installed here");
            return;
        }
        let dir = std::env::temp_dir().join(format!("rillune-broken-files-{}", std::process::id()));
        let covers = dir.join("covers");
        std::fs::create_dir_all(&covers).unwrap();
        let picture = dir.join("p.png");
        let run = |args: &[&str], out: &Path| {
            use crate::process::CommandExt as _;
            std::process::Command::new(&ffmpeg).args(["-v", "error", "-y"]).args(args).arg(out).without_console().status().is_ok_and(|s| s.success())
        };
        assert!(run(&["-f", "lavfi", "-i", "color=red:s=16x16", "-frames:v", "1"], &picture));
        let png = picture.to_string_lossy().into_owned();
        for kind in ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aiff"] {
            let whole = dir.join(format!("whole.{kind}"));
            let sound = ["-f", "lavfi", "-i", "sine=f=300:d=0.4"];
            let tags = ["-metadata", "title=Night", "-metadata", "artist=B\u{f6}", "-metadata", "track=3/9", "-metadata", "date=2020"];
            let with = matches!(kind, "mp3" | "flac" | "m4a") && run(&[&sound[..], &["-i", &png, "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v", "attached_pic"], &tags].concat(), &whole);
            if !with && !run(&[&sound[..], &tags].concat(), &whole) {
                eprintln!("skipped: this FFmpeg makes no {kind}");
                continue;
            }
            let good = std::fs::read(&whole).unwrap();
            // Mostly at the beginning, where what is read stands.
            let start = &good[..good.len().min(3000)];
            let file = dir.join(format!("broken.{kind}"));
            let (file, covers, tried) = (&file, &covers, std::sync::atomic::AtomicUsize::new(0));
            broken::files(kind, 60, &[&good, start], file, || {
                let _ = crate::model::Track::local(file);
                // Slow without optimisation, so not every time.
                if tried.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 10 == 1 {
                    let _ = crate::library::embedded_cover(file, covers, "x");
                }
                // The decoder of MP3 divides by zero over some of them. The player reads through
                // the same guard, so that it costs the song and not the player.
                let _ = guarded("damaged", || {
                    rodio::Decoder::try_from(std::fs::File::open(file)?)?.take(10_000).for_each(drop);
                    Ok(())
                });
            });
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
