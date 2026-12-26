//! Downloads a track to the downloads folder, the way Riff's `/api/download`
//! does: yt-dlp extracts and converts the audio, tags and cover art travel with
//! the file, and the finished file is added to the library.

use crate::{
    library, model,
    provider::{self, Tools},
    source::tidal,
    store::Store,
};
use anyhow::Result;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// The formats Riff offers in its download dialog (`validFormats`).
pub const FORMATS: [&str; 6] = ["mp3", "m4a", "flac", "opus", "wav", "ogg"];
/// The quality chips Riff shows, passed straight to `--audio-quality`.
pub const QUALITIES: [(&str, &str); 4] =
    [("0", "Best"), ("2", "High"), ("4", "Good"), ("5", "Small")];
/// File types Riff treats as leftovers when a download goes wrong.
const TRASH: [&str; 13] = [
    "webp", "webm", "part", "ytdl", "temp", "jpg", "jpeg", "png", "json", "vtt", "m4a", "opus",
    "mp4",
];

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub url: String,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub format: String,
    pub quality: String,
    pub source: String,
}
impl Request {
    /// The key Riff uses so the same track is not downloaded twice at once.
    pub fn key(&self) -> String {
        let chosen = format(&self.format);
        [
            if self.id.is_empty() {
                self.url.as_str()
            } else {
                self.id.as_str()
            },
            &sanitize(&self.artist, "unknown artist"),
            &sanitize(&self.title, "untitled"),
            chosen,
            &quality(&self.quality),
        ]
        .join("\u{1}")
    }
    pub fn file_name(&self) -> String {
        file_name(&self.artist, &self.title, format(&self.format))
    }
}

/// Riff's `sanitizeFilename`: drop characters Windows forbids, fold the spaces.
pub fn sanitize(value: &str, fallback: &str) -> String {
    let kept: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    let folded = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed: String = folded.trim().chars().take(180).collect();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed
    }
}
pub fn file_name(artist: &str, title: &str, extension: &str) -> String {
    format!("{}.{extension}", stem(artist, title))
}
/// The name without its ending. No disk takes one of more than 255 bytes, and what is being
/// made has a longer ending than what is made.
fn stem(artist: &str, title: &str) -> String {
    const LONGEST: usize = 230;
    let short = |s: String, most: usize| {
        let mut end = s.len().min(most);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].trim_end().to_owned()
    };
    let (artist, title) = (sanitize(artist, "unknown artist"), sanitize(title, "untitled"));
    let all = format!("{artist} - {title}");
    if all.len() <= LONGEST {
        return all;
    }
    short(format!("{} - {title}", short(artist, LONGEST / 3)), LONGEST)
}
/// Anything outside Riff's list becomes MP3.
pub fn format(value: &str) -> &'static str {
    FORMATS
        .iter()
        .find(|f| **f == value)
        .copied()
        .unwrap_or("mp3")
}
/// Riff only accepts digits for `--audio-quality`, and defaults to best.
pub fn quality(value: &str) -> String {
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        value.to_owned()
    } else {
        "0".into()
    }
}
/// What Riff considers a failed download worth trying again for.
pub fn retryable(error: &str) -> bool {
    let text = error.to_ascii_lowercase();
    text.contains("403")
        || text.contains("not a bot")
        || text.contains("sign in to confirm")
        || text.contains("drm protected")
}

/// The yt-dlp line behind Riff's download: convert to the chosen format, keep
/// the tags, and carry the cover art into the file when the container allows it.
pub fn yt_args(tools: &Tools, request: &Request, downloads: &Path) -> Vec<OsString> {
    let extension = format(&request.format);
    let bitrate = quality(&request.quality);
    // A % in a name or a folder is no instruction to yt-dlp.
    let template = downloads.join(stem(&request.artist, &request.title)).to_string_lossy().replace('%', "%%") + ".%(ext)s";
    let mut base: Vec<&str> = vec![
        "--no-playlist",
        "--no-warnings",
        "-x",
        "--audio-format",
        extension,
        "--audio-quality",
        &bitrate,
        "--embed-metadata",
        "-o",
        &template,
    ];
    if matches!(extension, "mp3" | "m4a" | "flac" | "opus" | "ogg") {
        base.extend(["--embed-thumbnail", "--convert-thumbnails", "jpg"]);
    }
    if provider::is_youtube(&request.source)
        || request.url.starts_with("ytsearch")
        || request.url.starts_with("ytmsearch")
    {
        base.extend(provider::YT_PLAYERS);
    }
    base.push("--");
    base.push(&request.url);
    tools.yt_args(&base)
}

/// Riff's ladder when a source refuses the download: search for the recording
/// by name, then try the original address once more.
pub fn attempts(request: &Request) -> Vec<String> {
    let query = format!(
        "{} - {} audio",
        sanitize(&request.artist, "unknown artist"),
        sanitize(&request.title, "untitled")
    );
    let search = if request.source == "SoundCloud" {
        format!("scsearch1:{query}")
    } else {
        format!("ytsearch1:{query}")
    };
    vec![search, request.url.clone()]
}

/// The files already sitting in the downloads folder, keyed the way Riff keys
/// them so a repeat click finds the file instead of downloading it again.
pub fn index(dir: &Path) -> HashMap<String, PathBuf> {
    let mut found = HashMap::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_file() || !model::supported(&path) {
                continue;
            }
            if let Some(stem) = path.file_stem() {
                found.insert(stem.to_string_lossy().to_lowercase(), path);
            }
        }
    }
    found
}
pub fn already_downloaded(dir: &Path, artist: &str, title: &str) -> Option<PathBuf> {
    let key = stem(artist, title).to_lowercase();
    index(dir).remove(&key)
}

/// Whether a file came of the download of this name. "A - Song 2.part" is somebody else's.
fn belongs(name: &str, stem: &str, id: &str) -> bool {
    name.strip_prefix(stem).is_some_and(|rest| rest.starts_with('.')) || id.len() >= 6 && name.contains(id)
}

/// Delete what a failed download left behind, keeping the finished file when
/// there is one. Mirrors Riff's `cleanupDownloadArtifacts`.
pub fn cleanup(
    dir: &Path,
    before: &HashSet<String>,
    base: &str,
    video_id: &str,
    chosen: &str,
    keep_success: bool,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if before.contains(&name) {
            continue;
        }
        let extension = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !belongs(&name, base, video_id) {
            continue;
        }
        if keep_success && extension == chosen {
            continue;
        }
        if TRASH.contains(&extension.as_str()) || !keep_success {
            let _ = fs::remove_file(path);
        }
    }
}

pub struct Outcome {
    pub path: PathBuf,
    pub track: model::Track,
    /// The file was already in the downloads folder, so nothing was fetched.
    pub already: bool,
}

/// Whether a path can be one of this computer. Settings that came from another one (a
/// library that was copied over) name folders that mean nothing here.
pub fn of_here(path: &str) -> bool {
    let p = path.trim();
    if cfg!(windows) {
        let b = p.as_bytes();
        p.starts_with(r"\\") || b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
    } else {
        p.starts_with('/') && !p.starts_with("//")
    }
}

/// Whether a saved folder still is one here, or can be made again where it was.
pub fn still_there(path: &str) -> bool {
    let p = Path::new(path.trim());
    of_here(path) && (p.is_dir() || p.parent().is_some_and(Path::is_dir))
}

/// A folder in few words, without the name of whose computer it is: "Downloads, Rillune".
pub fn folder_words(path: &Path) -> String {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    let inside = home.as_deref().filter(|h| !h.as_os_str().is_empty()).and_then(|h| path.strip_prefix(h).ok());
    let parts: Vec<String> = inside.unwrap_or(path).components().filter_map(|c| match c {
        std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
        _ => None,
    }).collect();
    let last = parts.len().saturating_sub(2);
    parts[last..].join(", ")
}

/// Where finished files go: the folder the person chose, or the system Downloads
/// folder when the setting is empty — Riff's `getDownloadsDir()`.
pub fn folder(custom: &str) -> PathBuf {
    let wanted = custom.trim();
    if !wanted.is_empty() && of_here(wanted) {
        let path = PathBuf::from(wanted);
        if fs::create_dir_all(&path).is_ok() {
            return path;
        }
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Downloads")
}

/// A track can be downloaded when it arrived from a link, not from the hard disk, and never
/// when it is TIDAL's.
pub fn request_for(
    track: &model::Track,
    chosen_format: &str,
    chosen_quality: &str,
) -> Option<Request> {
    if track.source == "Local" || !track.location.starts_with("http") {
        return None;
    }
    if tidal::is_tidal(track) || tidal::is_address(&track.location) {
        return None;
    }
    // Spotify's audio is never fetched: a Spotify song downloads from YouTube Music,
    // found by name the way an imported song is.
    let url = if track.source == crate::source::spotify::SOURCE {
        format!("ytsearch1:{} {}", track.artist, track.title)
    } else {
        track.location.clone()
    };
    Some(Request {
        url,
        id: track.id.clone(),
        title: track.title.clone(),
        artist: track.artist.clone(),
        format: format(chosen_format).to_owned(),
        quality: quality(chosen_quality).to_owned(),
        source: track.source.clone(),
    })
}

/// One download handed to the worker thread, with the flag its cancel button flips.
pub struct Job {
    pub tools: Tools,
    pub request: Request,
    pub downloads: PathBuf,
    pub database: PathBuf,
    pub covers: PathBuf,
    pub cancel: Arc<AtomicBool>,
}
/// What the worker thread reports back, so the UI can name the file it wrote.
pub struct Report {
    pub key: String,
    pub label: String,
    pub result: Result<Outcome, String>,
}

/// Start the download thread. Riff's way: one file at a time, in the order they
/// were asked for, so asking for a second track never cancels the first.
pub fn queue() -> (mpsc::Sender<Job>, mpsc::Receiver<Report>) {
    let (asked, inbox) = mpsc::channel::<Job>();
    let (answer, results) = mpsc::channel::<Report>();
    // Without a thread the way to it is closed, and that is what asking finds.
    let _ = std::thread::Builder::new()
        .name("rillune-download".to_owned())
        .spawn(move || {
            while let Ok(job) = inbox.recv() {
                let key = job.request.key();
                let label = job.request.file_name();
                let stop = job.cancel.clone();
                // One that falls over takes none of those behind it along.
                let outcome = crate::outside::guarded("Download failed", || download(
                    &job.tools,
                    &job.request,
                    &job.downloads,
                    &job.database,
                    &job.covers,
                    &|| stop.load(Ordering::Relaxed),
                ));
                let report = Report {
                    key,
                    label,
                    result: outcome.map_err(|error| crate::outside::said(&error)),
                };
                if answer.send(report).is_err() {
                    break;
                }
            }
        });
    (asked, results)
}

/// Fetch one track into `downloads` and add it to the library.
pub fn download(
    tools: &Tools,
    request: &Request,
    downloads: &Path,
    database: &Path,
    covers: &Path,
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<Outcome> {
    anyhow::ensure!(
        tools.available(),
        "Set the paths to yt-dlp and FFmpeg first."
    );
    anyhow::ensure!(!request.url.trim().is_empty(), "Nothing to download.");
    // Asked again here, where the download begins, whoever made the request.
    anyhow::ensure!(
        request.source != tidal::SOURCE
            && !request.id.starts_with("tidal:")
            && !tidal::is_address(&request.url),
        tidal::NOT_KEPT
    );
    fs::create_dir_all(downloads)?;
    fs::create_dir_all(covers)?;
    let extension = format(&request.format);
    let name = file_name(&request.artist, &request.title, extension);
    let stem = name[..name.len() - extension.len() - 1].to_owned();
    if let Some(path) = already_downloaded(downloads, &request.artist, &request.title) {
        let track = index_track(&path, database, covers)?;
        return Ok(Outcome {
            path,
            track,
            already: true,
        });
    }
    let before: HashSet<String> = fs::read_dir(downloads)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            entry
                .path()
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .collect();
    let fallbacks = attempts(request);
    let primary = request.url.trim().to_owned();
    let mut target = primary.clone();
    let mut stage = 0usize;
    let mut failure = String::new();
    let mut succeeded = false;
    loop {
        if cancel() {
            break;
        }
        let step = Request {
            url: target.clone(),
            ..request.clone()
        };
        let args = yt_args(tools, &step, downloads);
        match provider::run(
            &tools.yt_dlp,
            &args,
            512 * 1024,
            provider::DOWNLOAD_SECONDS,
            cancel,
        ) {
            Ok(_) => {
                succeeded = true;
                break;
            }
            Err(error) => {
                failure = error.to_string();
                if !retryable(&failure) || cancel() {
                    break;
                }
                stage += 1;
                target = match stage {
                    1 => fallbacks[0].clone(),
                    2 => fallbacks[1].clone(),
                    _ => break,
                };
            }
        }
    }
    let candidate = downloads.join(&name);
    let produced = candidate
        .is_file()
        .then_some(candidate)
        .or_else(|| newest(downloads, &before, &stem, &request.id));
    cleanup(
        downloads,
        &before,
        &stem,
        &request.id,
        extension,
        produced.is_some(),
    );
    let path = produced.ok_or_else(|| {
        if cancel() {
            anyhow::anyhow!("Download canceled")
        } else {
            let reason = failure
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("the download did not finish in time");
            anyhow::anyhow!("Download failed: {reason}")
        }
    })?;
    // Before the library hears of it: a broken one is not kept.
    crate::flac::check_or_drop(&path, cancel)?;
    let track = index_track(&path, database, covers)?;
    anyhow::ensure!(succeeded || track.duration > 0., "Download failed");
    Ok(Outcome {
        path,
        track,
        already: false,
    })
}
/// The largest new file yt-dlp left behind when it chose another extension.
fn newest(dir: &Path, before: &HashSet<String>, stem: &str, id: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy().into_owned();
            let meta = fs::symlink_metadata(&path).ok()?;
            (!before.contains(&name)
                && meta.is_file()
                && model::supported(&path)
                && belongs(&name, stem, id))
            .then_some((meta.len(), path))
        })
        .max_by_key(|(size, _)| *size)
        .map(|(_, path)| path)
}
/// Read the finished file the way an imported file is read, keep its play
/// counts, and put its cover art in the cover cache.
pub(crate) fn index_track(path: &Path, database: &Path, covers: &Path) -> Result<model::Track> {
    // Two that finish at the same moment take turns: one that found the library busy
    // would not be in it.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let canonical = path.canonicalize()?;
    let mut track = crate::outside::guarded("The file cannot be read.", || model::Track::local(&canonical))?;
    let store = Store::open(database)?;
    if let Some(old) = store.get(&track.id)? {
        track.liked = old.liked;
        track.blocked = old.blocked;
        track.plays = old.plays;
        track.skips = old.skips;
    }
    track.cover = library::embedded_cover(&canonical, covers, &track.id);
    store.upsert(&track)?;
    Ok(track)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Request {
        Request {
            url: "https://youtu.be/abc".into(),
            id: "abc".into(),
            title: "Song: One".into(),
            artist: "A/B".into(),
            format: "flac".into(),
            quality: "5".into(),
            source: crate::provider::MUSIC.into(),
        }
    }
    fn line(request: &Request) -> String {
        // The downloads folder is a Windows path when running where Rillune
        // normally runs, and a plain absolute path in CI/on Linux, so the
        // expected output is derived from the same `Path` rather than hardcoded.
        line_in(
            request,
            Path::new(if cfg!(windows) {
                "C:\\downloads"
            } else {
                "/downloads"
            }),
        )
    }
    fn line_in(request: &Request, folder: &Path) -> String {
        yt_args(&Tools::default(), request, folder)
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn scratch(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("scratch")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[test]
    fn names_lose_everything_windows_refuses() {
        assert_eq!(sanitize("  A<b>c:d\"e/f\\g|h?i*  ", "x"), "Abcdefghi");
        assert_eq!(sanitize(" /// ", "unknown artist"), "unknown artist");
        assert_eq!(file_name("A/B", "Song: One", "mp3"), "AB - Song One.mp3");
        assert_eq!(sanitize(&"x".repeat(300), "x").chars().count(), 180);
    }
    #[test]
    fn a_name_fits_on_every_disk_and_means_only_itself() {
        let long = "\u{65e5}".repeat(300);
        for (a, t) in [(long.as_str(), long.as_str()), ("A", &long), (&long, "T"), (&"x".repeat(400), &"y".repeat(400))] {
            let name = file_name(a, t, "flac");
            assert!(name.len() <= 235 && name.contains(" - ") && name.ends_with(".flac"), "{} {name}", name.len());
        }
        assert_eq!(file_name("A\0\n\u{1b}B", "a\tb", "mp3"), "A B - a b.mp3");
        let r = Request { title: "100% %(id)s".into(), ..request() };
        let args = yt_args(&Tools::default(), &r, Path::new("50% off"));
        let at = args.iter().position(|a| a == "-o").unwrap();
        let template = args[at + 1].to_string_lossy().into_owned();
        assert!(template.starts_with("50%% off") && template.ends_with("AB - 100%% %%(id)s.%(ext)s"), "{template}");
        assert!(!args.iter().any(|a| a.to_string_lossy().contains("certificate")), "whom it talks to is always looked at");
    }
    #[test]
    fn one_download_leaves_the_files_of_the_next_alone() {
        let dir = scratch("beside");
        for name in ["A - Song 2.webm.part", "A - Song.f251.webm.part", "A - Song.webm", "A - Songs.jpg"] {
            fs::write(dir.join(name), b"x").unwrap();
        }
        cleanup(&dir, &HashSet::new(), "A - Song", "so", "mp3", false);
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["A - Song 2.webm.part", "A - Songs.jpg"]);
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn only_what_riff_offers_is_accepted() {
        assert_eq!(format("ogg"), "ogg");
        assert_eq!(format("exe"), "mp3");
        assert_eq!(quality("4"), "4");
        assert_eq!(quality("5k"), "0");
        assert_eq!(quality(""), "0");
        assert!(retryable("ERROR: HTTP Error 403: Forbidden"));
        assert!(retryable("Sign in to confirm you're not a bot"));
        assert!(!retryable("ERROR: Unsupported URL"));
    }
    #[test]
    fn the_download_line_matches_what_riff_asks_for() {
        let text = line(&request());
        assert!(
            text.contains("-x --audio-format flac --audio-quality 5 --embed-metadata"),
            "{text}"
        );
        let folder = Path::new(if cfg!(windows) {
            "C:\\downloads"
        } else {
            "/downloads"
        });
        let template = folder.join("AB - Song One.%(ext)s");
        assert!(
            text.contains(&format!("-o {}", template.to_string_lossy())),
            "{text}"
        );
        if cfg!(windows) {
            // The folder must stay a Windows path with backslashes, which is what
            // the Electron build writes into its yt-dlp arguments.
            assert!(
                text.contains(r"-o C:\downloads\AB - Song One.%(ext)s"),
                "{text}"
            );
        }
        assert!(text.contains("--embed-thumbnail --convert-thumbnails jpg"));
        assert!(text.contains("youtube:player_client=default,android_vr"));
        assert!(text.ends_with("-- https://youtu.be/abc"));
        let other = line(&Request {
            format: "wav".into(),
            source: "SoundCloud".into(),
            ..request()
        });
        assert!(!other.contains("--embed-thumbnail"));
        assert!(!other.contains("player_client"));
    }
    #[test]
    fn a_refused_source_is_tried_again_by_searching() {
        let fallback = attempts(&request());
        assert_eq!(fallback[0], "ytsearch1:AB - Song One audio");
        assert_eq!(fallback[1], "https://youtu.be/abc");
        assert_eq!(
            attempts(&Request {
                source: "SoundCloud".into(),
                ..request()
            })[0],
            "scsearch1:AB - Song One audio"
        );
    }
    #[test]
    fn the_same_track_is_not_fetched_twice() {
        let one = request();
        assert_eq!(one.key(), request().key());
        assert_ne!(
            one.key(),
            Request {
                format: "opus".into(),
                ..request()
            }
            .key()
        );
    }
    #[test]
    fn a_finished_file_is_found_and_strays_are_swept_up() {
        let dir = scratch("downloads");
        fs::write(dir.join("AB - Song One.mp3"), b"id3").unwrap();
        fs::write(dir.join("AB - Song One.mp4.part"), b"half").unwrap();
        assert_eq!(
            already_downloaded(&dir, "A/B", "Song: One"),
            Some(dir.join("AB - Song One.mp3"))
        );
        assert!(already_downloaded(&dir, "Someone", "Else").is_none());
        let before: HashSet<String> = ["AB - Song One.mp3", "keep.mp3"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        fs::write(dir.join("AB - Song One.mp4"), b"video").unwrap();
        fs::write(dir.join("keep.mp3"), b"older").unwrap();
        fs::write(dir.join("unrelated.mp3"), b"x").unwrap();
        cleanup(&dir, &before, "AB - Song One", "abc", "mp3", true);
        assert!(dir.join("AB - Song One.mp3").is_file());
        assert!(dir.join("keep.mp3").is_file());
        assert!(dir.join("unrelated.mp3").is_file());
        assert!(!dir.join("AB - Song One.mp4").is_file());
        assert_eq!(
            newest(&dir, &before, "AB - Song One", "abc"),
            None,
            "a pre-existing file is not mistaken for the new one"
        );
        fs::write(dir.join("AB - Song One.opus"), b"new").unwrap();
        assert_eq!(
            newest(&dir, &before, "AB - Song One", "abc"),
            Some(dir.join("AB - Song One.opus"))
        );
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_folder_of_another_computer_is_none_here() {
        let (win, unix) = ([r"C:\Users\a\Music", r"E:\x", r"\\nas\music", "D:/Music"], ["/Users/a/Music", "/home/a", "/mnt/x"]);
        assert!(win.iter().all(|p| of_here(p) == cfg!(windows)));
        assert!(unix.iter().all(|p| of_here(p) != cfg!(windows)));
        assert!(["", "Music", "music/x"].iter().all(|p| !of_here(p)));
        for foreign in if cfg!(windows) { unix } else { [win[0], win[1], win[2]] } {
            assert!(folder(foreign).ends_with("Downloads"), "{foreign}");
            assert!(!still_there(foreign));
        }
        assert!(still_there(&std::env::temp_dir().to_string_lossy()));
    }

    #[test]
    fn a_folder_is_named_without_whose_it_is() {
        let home = PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap());
        assert_eq!(folder_words(&home.join("Downloads").join("Rillune")), "Downloads, Rillune");
        assert_eq!(folder_words(&home.join("Music")), "Music");
        let who = home.file_name().unwrap().to_string_lossy().into_owned();
        for p in [home.join("a"), home.join("a").join("b").join("c"), home.join("Downloads")] {
            assert!(!folder_words(&p).contains(&who));
        }
    }

    #[test]
    fn a_chosen_folder_is_made_and_a_blank_one_falls_back() {
        let dir = scratch("folder");
        let nested = dir.join("deep").join("nested");
        assert_eq!(folder(&nested.to_string_lossy()), nested);
        assert!(nested.is_dir(), "a missing custom folder is created");
        assert!(folder("").ends_with("Downloads"));
        assert!(folder("   ").ends_with("Downloads"));
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn only_linked_tracks_are_offered_for_download() {
        let streamed = model::Track {
            id: "t1".into(),
            title: "Song One".into(),
            artist: "A/B".into(),
            source: crate::provider::MUSIC.into(),
            location: "https://youtu.be/abc".into(),
            ..Default::default()
        };
        let chosen =
            request_for(&streamed, "flac", "5k").expect("a linked track can be downloaded");
        assert_eq!(chosen.url, "https://youtu.be/abc");
        assert_eq!(chosen.format, "flac");
        assert_eq!(chosen.quality, "0");
        assert_eq!(chosen.file_name(), "AB - Song One.flac");
        assert!(
            request_for(
                &model::Track {
                    source: "Local".into(),
                    location: "https://youtu.be/abc".into(),
                    ..Default::default()
                },
                "mp3",
                "0"
            )
            .is_none()
        );
        assert!(
            request_for(
                &model::Track {
                    source: "Local".into(),
                    location: "C:\\music\\song.mp3".into(),
                    ..Default::default()
                },
                "mp3",
                "0"
            )
            .is_none()
        );
    }

    /// The download of the first window goes through yt-dlp. A TIDAL song is not handed to it,
    /// by its address or by its name, and neither is an address of TIDAL's that got there.
    #[test]
    fn a_tidal_song_is_never_handed_to_the_downloader() {
        let song = |source: &str, id: &str, location: &str| model::Track { source: source.into(), id: id.into(), title: "Theirs".into(), artist: "Somebody".into(), location: location.into(), ..Default::default() };
        for t in [
            song("TIDAL", "tidal:1", "https://tidal.com/browse/track/1"),
            song("Something else", "tidal:1", "https://example.com/1"),
            song("Something else", "x", "https://listen.tidal.com/track/1"),
        ] {
            assert!(request_for(&t, "flac", "0").is_none(), "{} {}", t.source, t.location);
        }
        assert!(request_for(&song("SoundCloud", "x", "https://soundcloud.com/a/tidal.com"), "flac", "0").is_some());
        let dir = std::env::temp_dir().join(format!("rillune-no-tidal-{}", std::process::id()));
        let tools = Tools { yt_dlp: std::env::current_exe().unwrap(), ffmpeg: std::env::current_exe().unwrap(), ..Tools::default() };
        let request = Request { url: "https://tidal.com/browse/track/1".into(), title: "Theirs".into(), ..Request::default() };
        let why = download(&tools, &request, &dir, &dir.join("library.sqlite"), &dir, &|| true).err().unwrap().to_string();
        assert_eq!(why, crate::source::tidal::NOT_KEPT);
        assert!(!dir.exists());
    }
}
