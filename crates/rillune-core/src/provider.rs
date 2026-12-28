use crate::process::CommandExt;
use crate::{
    model::{Track, digest},
    work::Ticket,
};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

static PREPARING: AtomicU32 = AtomicU32::new(0);

/// Riff asks the YouTube extractor for its default player and falls back to
/// `android_vr`, which is what keeps "Sign in to confirm you're not a bot"
/// refusals and HTTP 403 responses from stopping a track.
pub const YT_PLAYERS: [&str; 2] = [
    "--extractor-args",
    "youtube:player_client=default,android_vr",
];

/// The label for Riff's Music catalogue. Riff links a YouTube song id to
/// `music.youtube.com/watch?v=` everywhere, and Rillune reads YouTube through it.
pub const MUSIC: &str = "YouTube Music";
/// The plain YouTube source Rillune used to have. It is gone: songs, settings and
/// queues that still name it are moved to YouTube Music (`migrate_track`), where
/// the same video id plays.
pub const LEGACY_YOUTUBE: &str = "YouTube";
/// Songs from YouTube Music, and any old song still labelled plain YouTube, share
/// one extractor and one set of player-client workarounds.
pub fn is_youtube(source: &str) -> bool {
    source == LEGACY_YOUTUBE || source == MUSIC
}
/// Said for a song of TIDAL's in a build that has no TIDAL.
pub const ABSENT: &str = "This song comes from a service that is not in this version of Rillune.";
/// The source a stored value means now: plain YouTube is YouTube Music.
pub fn current_source(source: &str) -> &str {
    // TIDAL, as an earlier version kept it, was only ever a name; signed in, it is TIDAL.
    if source == LEGACY_YOUTUBE || source == "TIDAL" && !crate::source::tidal::signed_in() { MUSIC } else { source }
}
/// The Music address for a video id.
pub fn music_link(video: &str) -> String {
    format!("https://music.youtube.com/watch?v={video}")
}
/// Move a song saved from plain YouTube to YouTube Music: the label, and the link,
/// which keeps its video id. The song's own id stays, so playlists and the history
/// still find it. Returns whether anything changed.
pub fn migrate_track(t: &mut Track) -> bool {
    // A song kept from TIDAL in an earlier version is found by its name.
    if t.source == "TIDAL" && !t.id.starts_with("tidal:") {
        t.source = "TIDAL import".into();
        t.location = format!("ytsearch1:{} {}", t.artist, t.title);
        return true;
    }
    if t.source != LEGACY_YOUTUBE {
        return false;
    }
    t.source = MUSIC.into();
    if let Some(video) = crate::source::ytm::parse_video(&t.location).or_else(|| crate::source::ytm::parse_video(&t.id)) {
        t.location = music_link(&video);
        if t.source_id.is_empty() {
            t.source_id = video;
        }
    }
    true
}
/// Whether this is a phone, where no helper program can be fetched and run.
const PHONE: bool = cfg!(any(target_os = "android", target_os = "ios"));
/// The yt-dlp search target for a source, and the label its results carry.
/// `ytmsearch` is the same extractor pointed at the Music catalogue, which is
/// songs rather than uploads, so a plain query returns recordings instead of
/// lyric videos and live takes.
pub fn search_target(source: &str, query: &str) -> (String, &'static str) {
    match source {
        "SoundCloud" => (format!("scsearch16:{query}"), "SoundCloud"),
        // The Music shelf used to ask yt-dlp for a YouTube Music prefix and the
        // tool answered "Unsupported url scheme: ytmsearch16". Measured on the
        // build Linux ships (2026.03.17), only `ytsearch` and `scsearch` exist:
        // `ytmsearch` is a youtube-dl name and `ymsearch` is not recognised
        // either. So Music reads the same catalogue through a prefix the tool
        // knows, and the results still arrive labelled as Music and linked into
        // music.youtube.com, where the same id plays in the Music player.
        _ => (format!("ytsearch16:{query}"), MUSIC),
    }
}

const GONE: &str = "This song is not available where you are.";
/// Whether a recording is the trouble, and not the way to it: taken down, private, or kept
/// from this country. Asking again does not help, another song or another upload does.
pub fn gone(error: &str) -> bool {
    let e = error.to_lowercase();
    ["video unavailable", "not available where you are", "no longer available", "video has been removed", "private video", "video is private", "not available in your country", "video is not available", "video isn't available", "has blocked it"].iter().any(|w| e.contains(w))
}

/// Another upload of the same song, for one that is kept from the listener: the same
/// title, the same artist and as good as the same length, in the open catalogue.
fn elsewhere(t: &Track, file: &Path, quality: crate::source::Quality, canceled: &dyn Fn() -> bool) -> Option<Ready> {
    use crate::source::{ytm, Filter};
    let query = format!("{} {}", t.artist, t.title);
    for filter in [Filter::Songs, Filter::Videos] {
        let Ok(found) = ytm::search(&query, filter, &crate::work::Ticket::detached()) else { continue };
        for other in found.tracks.iter().filter(|c| same_song(t, c)).take(2) {
            if canceled() {
                return None;
            }
            if let Ok(ready) = ytm::stream(&other.source_id, quality, canceled).and_then(|s| take(t.clone(), s, None, file, canceled)) {
                return Some(ready);
            }
        }
    }
    None
}
/// Opus has to arrive whole before any of it is heard. For a song that is a moment, for an
/// hour's mix it is minutes over a phone's connection: that comes as AAC, which is heard
/// as it arrives and is as good as the same.
fn prompt(quality: crate::source::Quality, seconds: f64) -> crate::source::Quality {
    // A phone plays YouTube in AAC at every step: it needs no decoder of its own, is heard as
    // it arrives and spares the battery. The step still counts for TIDAL and SoundCloud.
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return crate::source::Quality::Medium;
    }
    match quality {
        crate::source::Quality::High | crate::source::Quality::Max if seconds > 15. * 60. => crate::source::Quality::Medium,
        q => q,
    }
}
/// Whether another recording may stand in for a song without anybody being told.
fn same_song(wanted: &Track, c: &Track) -> bool {
    let own = crate::source::ytm::parse_video(&wanted.id).or_else(|| crate::source::ytm::parse_video(&wanted.location));
    let length = wanted.duration <= 0. || c.duration <= 0. || (c.duration - wanted.duration).abs() <= 4.;
    own.as_deref() != Some(c.source_id.as_str()) && length && match_score(wanted, c) >= 0.75
}

/// What a tool failure means to someone who only wants the song to play. The
/// line yt-dlp printed is kept at the end, because that is what a bug report
/// needs, but it should not be the first thing a listener reads.
pub fn explain(raw: &str) -> String {
    // It is shown, and copied into reports: no sign-in and no signed address goes with it.
    let raw = crate::secret::clean(raw);
    let raw = raw.as_str();
    // What was said in plain words before is not said twice.
    if gone(raw) {
        return GONE.into();
    }
    let lower = raw.to_ascii_lowercase();
    let friendly = if lower.contains("sign in to confirm") || lower.contains("not a bot") {
        "The service wants proof you are not a bot. Signing in with a browser under Settings can clear this."
    } else if lower.contains("403") || lower.contains("forbidden") {
        "The service refused this recording from your network. Signing in with a browser under Settings can clear this."
    } else if lower.contains("unsupported url scheme") {
        "This version of yt-dlp cannot search that service. Update it under Settings."
    } else if lower.contains("cookies")
        && (lower.contains("could not") || lower.contains("not found"))
    {
        "The saved sign-in could not be read from that browser."
    } else if lower.contains("network is unreachable")
        || lower.contains("unable to download api page")
        || lower.contains("timed out")
        || lower.contains("temporary failure in name resolution")
    {
        // What the tool said of sockets and proxies says no more than this, at great length.
        return NO_ANSWER.into();
    } else if lower.contains("requested formats are not available")
        || lower.contains("no video formats")
    {
        "No playable audio was offered for this recording."
    } else {
        return raw.to_owned();
    };
    if raw.starts_with(friendly) {
        return raw.to_owned();
    }
    // Enough of what the tool said to know it by.
    let mut short: String = raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(161).collect();
    if short.chars().count() > 160 {
        short.pop();
        short.push('\u{2026}');
    }
    format!("{friendly} ({short})")
}
const NO_ANSWER: &str = "Nothing answered on the internet. Check the connection and try again.";

/// Riff gives a metadata lookup or a stream request a minute, with a little
/// slack so a slow response is not cut off at the boundary.
pub const SOURCE_SECONDS: u64 = 65;
/// Riff's own window for a full file download: `executeYtDlp(args, 60000)`.
pub const DOWNLOAD_SECONDS: u64 = 60;

#[derive(Clone, Default)]
pub struct Tools {
    pub yt_dlp: PathBuf,
    pub ffmpeg: PathBuf,
    /// A browser whose saved sign-in yt-dlp may read, so a service that
    /// refuses anonymous listeners still answers. Empty means no cookies.
    pub cookies: Option<String>,
}
impl Tools {
    pub fn discover(yt: &str, ff: &str) -> Self {
        Self::discover_in(yt, ff, &crate::tools::bin_dir())
    }
    /// Resolution order mirrors Riff's `resolveBinary`: saved setting, then the
    /// environment override, then Rillune's own bin folder, then a bin folder
    /// beside the executable, WinGet links, Scoop, Chocolatey and WinGet
    /// packages, and only as a last resort the copy a Riff install left behind.
    /// A bare name is returned when nothing is found so the error message still
    /// names the tool.
    pub fn discover_in(yt: &str, ff: &str, bin: &Path) -> Self {
        Self {
            yt_dlp: resolve(
                crate::tools::YT_NAME,
                yt,
                crate::tools::env_override("YTDLP"),
                bin,
                true,
            ),
            ffmpeg: resolve(
                crate::tools::FF_NAME,
                ff,
                crate::tools::env_override("FFMPEG"),
                bin,
                false,
            ),
            cookies: None,
        }
    }
    pub fn available(&self) -> bool {
        runnable(&self.yt_dlp) && runnable(&self.ffmpeg)
    }
    /// yt-dlp only finds FFmpeg when it is told where it is. Mirrors Riff's
    /// `ytDlpCommand`, which appends `--ffmpeg-location` to every call.
    pub fn ffmpeg_dir(&self) -> Option<PathBuf> {
        self.ffmpeg
            .is_file()
            .then(|| self.ffmpeg.parent())
            .flatten()
            .map(Path::to_path_buf)
    }
    pub fn with_cookies(mut self, browser: &str) -> Self {
        self.cookies =
            (!browser.trim().is_empty() && browser != "None").then(|| browser.trim().to_owned());
        self
    }
    pub fn yt_args(&self, base: &[&str]) -> Vec<OsString> {
        let mut a = args(base);
        if let Some(browser) = self.cookies.as_deref() {
            a.push("--cookies-from-browser".into());
            a.push(browser.into());
        }
        if let Some(directory) = self.ffmpeg_dir() {
            a.push("--ffmpeg-location".into());
            a.push(directory.into_os_string());
        }
        a
    }
}
fn resolve(
    name: &str,
    custom: &str,
    override_path: Option<PathBuf>,
    bin: &Path,
    shared_with_riff: bool,
) -> PathBuf {
    // A place that was set on another computer, or where nothing is any more, is no place.
    if runnable(Path::new(custom)) {
        return PathBuf::from(custom);
    }
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let legacy = shared_with_riff
        .then(|| {
            local_app_data
                .as_ref()
                .map(|p| p.join("Riff/bin").join(name))
        })
        .flatten();
    let next_to_app = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("bin").join(name)));
    // What came with Rillune: in a Mac's app, and beside the program on Linux.
    let came_along = |folder: &str| std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join(folder).join(name)));
    let search = [
        override_path,
        Some(bin.join(name)),
        came_along("Helpers"),
        came_along("lib/rillune"),
        next_to_app.clone(),
        local_app_data
            .as_ref()
            .map(|p| p.join(r"Microsoft\WinGet\Links").join(name)),
        std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("scoop/shims").join(name)),
        Some(PathBuf::from(r"C:\ProgramData\chocolatey\bin").join(name)),
        local_app_data
            .as_ref()
            .and_then(|p| winget_package(p, name))
            .or(next_to_app)
            .or(legacy)
            .or(Some(PathBuf::from(name))),
    ];
    let path = std::env::var_os("PATH").and_then(|list| on_path(name, &list));
    search
        .into_iter()
        .flatten()
        .chain(path)
        .find(|path| runnable(path))
        .unwrap_or_else(|| PathBuf::from(name))
}
/// Riff is a Windows app and never looks at PATH, but the ordinary way to get
/// yt-dlp or FFmpeg on Linux and macOS is a package that puts the tool on the
/// path, so a system install is honoured after Rillune's own folder and before
/// the bare name that only produces an error message.
fn on_path(name: &str, list: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(list).find_map(|directory| {
        let candidate = Path::new(&directory).join(name);
        runnable(&candidate).then_some(candidate)
    })
}
/// A tool only counts when this machine can actually run it. On Unix a file
/// without an executable bit starts as "Permission denied", which is a worse
/// answer than passing over it for one that works — a download that never had
/// its mode set, or a Windows binary sitting in the folder from an earlier
/// build, both land there.
pub fn runnable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    true
}
/// Recursively look inside `%LOCALAPPDATA%\Microsoft\WinGet\Packages`, keeping
/// Riff's limit of three levels and its rule that only packages whose folder is
/// named after the tool are searched.
fn winget_package(local_app_data: &Path, name: &str) -> Option<PathBuf> {
    let root = local_app_data.join(r"Microsoft\WinGet\Packages");
    if !root.is_dir() {
        return None;
    }
    let key = name.trim_end_matches(".exe").to_ascii_lowercase();
    winget_search(&root, 0, name, &key)
}
fn winget_search(directory: &Path, depth: usize, name: &str, key: &str) -> Option<PathBuf> {
    if depth > 3 {
        return None;
    }
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth == 0
                && !path
                    .file_name()
                    .is_some_and(|folder| folder.to_string_lossy().to_lowercase().contains(key))
            {
                continue;
            }
            if let Some(hit) = winget_search(&path, depth + 1, name, key) {
                return Some(hit);
            }
        } else if path
            .file_name()
            .is_some_and(|file| file.to_string_lossy().eq_ignore_ascii_case(name))
        {
            return Some(path);
        }
    }
    None
}
/// Ends a process with everything it has started. yt-dlp for Windows is two processes, and
/// the one that fetches would go on without the one that is known here.
fn end(child: &mut std::process::Child) {
    let id = child.id().to_string();
    #[cfg(windows)]
    let _ = Command::new(std::env::var_os("SystemRoot").map_or_else(|| "taskkill".into(), |w| PathBuf::from(w).join("System32").join("taskkill.exe")))
        .args(["/T", "/F", "/PID", &id])
        .without_console()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(unix)]
    let _ = Command::new("kill").args(["-KILL", "--", &format!("-{id}")]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill();
    let _ = child.wait();
}
/// Where yt-dlp unpacks itself, 30 MB each time. It clears that away when it is through, but
/// not when it is ended, as it is with every request that is not needed any more: then they
/// were left in the computer's own folder for such things, for good.
struct Unpacked(PathBuf);
impl Unpacked {
    fn new(all: &Path) -> Option<Self> {
        static RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n == 0 {
            // What a Rillune left that was ended itself.
            Self::sweep(all, Duration::from_secs(24 * 3600));
        }
        let own = all.join(format!("{}-{n}", std::process::id()));
        std::fs::create_dir_all(&own).ok().map(|()| Self(own))
    }
    fn sweep(all: &Path, older: Duration) {
        for entry in std::fs::read_dir(all).into_iter().flatten().flatten() {
            let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e >= older));
            if old && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}
impl Drop for Unpacked {
    fn drop(&mut self) {
        // Windows holds on to the files of a process for a moment after its end.
        for wait in [0, 50, 200, 500] {
            std::thread::sleep(Duration::from_millis(wait));
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
        }
    }
}
/// The end of what a process says, however much it is. It is read to the last, since one that
/// is not listened to any more stops.
fn last_words(mut from: impl Read) -> Vec<u8> {
    const KEPT: usize = 32 * 1024;
    let (mut said, mut some) = (Vec::new(), [0u8; 4096]);
    while let Ok(n) = from.read(&mut some) {
        if n == 0 {
            break;
        }
        said.extend_from_slice(&some[..n]);
        if said.len() > 2 * KEPT {
            said.drain(..said.len() - KEPT);
        }
    }
    said
}
pub fn run(
    tool: &Path,
    args: &[OsString],
    limit: usize,
    seconds: u64,
    canceled: impl Fn() -> bool,
) -> Result<Vec<u8>> {
    let mut command = Command::new(tool);
    let unpacks = tool.file_stem().is_some_and(|n| n.to_string_lossy().starts_with("yt-dlp"));
    let place = if unpacks { Unpacked::new(&crate::store::data_dir().join("unpacked")) } else { None };
    if let Some(place) = &place {
        for name in ["TEMP", "TMP", "TMPDIR"] {
            command.env(name, &place.0);
        }
    }
    // A group of its own, so that it can be ended together with what it starts.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .without_console()
        .spawn()
        .with_context(|| {
            format!(
                "Could not start {}. Set its path in Connections.",
                tool.file_name().unwrap_or_default().to_string_lossy()
            )
        })?;
    let stdout = child.stdout.take().context("Missing tool output")?;
    let stderr = child.stderr.take().context("Missing tool errors")?;
    let (sent, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = sent.send(stdout.take(limit as u64 + 1).read_to_end(&mut bytes).map(|_| bytes));
    });
    let (sent, errors) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sent.send(last_words(stderr));
    });
    let start = Instant::now();
    let result = loop {
        if canceled() || start.elapsed() > Duration::from_secs(seconds) {
            end(&mut child);
            break Err(anyhow::anyhow!(if canceled() {
                "Canceled"
            } else {
                "The music source timed out. Try again."
            }));
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                end(&mut child);
                break Err(error.into());
            }
        }
    };
    // Stopped, nobody waits for what it still had to say.
    let status = result?;
    // It is over, and what it said is there at once, unless something it started holds on to
    // the line.
    const REST: Duration = Duration::from_secs(5);
    let bytes = read.recv_timeout(REST).context("The music source did not finish its answer. Try again.")??;
    let errors = errors.recv_timeout(REST).unwrap_or_default();
    anyhow::ensure!(
        bytes.len() <= limit,
        "Music source response exceeded its limit"
    );
    anyhow::ensure!(
        status.success(),
        "{}",
        crate::secret::clean(
            String::from_utf8_lossy(&errors)
                .lines()
                .rfind(|s| s.contains("ERROR"))
                .unwrap_or("Music source could not load this recording")
        )
    );
    Ok(bytes)
}
fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}
fn text(v: &Value, name: &str) -> String {
    v[name]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(500)
        .collect()
}
fn track(v: &Value, source: &str) -> Option<Track> {
    let id = text(v, "id");
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return None;
    }
    let source = current_source(source);
    let location = if source == MUSIC {
        music_link(&id)
    } else {
        let candidate = text(v, "webpage_url");
        if candidate.is_empty() {
            text(v, "url")
        } else {
            candidate
        }
    };
    let parsed = url::Url::parse(&location).ok()?;
    let of = |site: &str| parsed.host_str().is_some_and(|h| h == site || h.strip_suffix(site).is_some_and(|sub| sub.ends_with('.')));
    if parsed.scheme() != "https" || (source == "SoundCloud" && !of("soundcloud.com")) || (is_youtube(source) && !of("youtube.com")) {
        return None;
    }
    let thumbnail = v["thumbnails"]
        .as_array()
        .and_then(|a| a.iter().rev().find_map(|v| v["url"].as_str()))
        .or_else(|| v["thumbnail"].as_str())
        .unwrap_or_default()
        .to_owned();
    let artist = v["artist"]
        .as_str()
        .or_else(|| v["uploader"].as_str())
        .or_else(|| v["channel"].as_str())
        .unwrap_or_default();
    let (artist, title) = if source == "SoundCloud" {
        credit(&text(v, "title"), artist)
    } else {
        (artist.to_owned(), text(v, "title"))
    };
    Some(Track {
        id: {
            let shelf = if source == MUSIC {
                "ytmusic".to_owned()
            } else {
                source.to_ascii_lowercase()
            };
            format!("{shelf}:{id}")
        },
        title,
        artist: artist.chars().take(180).collect(),
        album: text(v, "album"),
        source: source.into(),
        location: parsed.into(),
        thumbnail,
        duration: crate::outside::seconds(v["duration"].as_f64().unwrap_or_default()),
        ..Track::default()
    })
}
/// SoundCloud names the account that uploaded a song, and labels, fans and the
/// artists themselves put the real credit in the title: "Teedra Moses - Be Your
/// Girl (Kaytranada Edition)". The credit in the title wins over the account, so
/// the artist rules of autoplay and the match against other services see the
/// artist rather than the label.
pub(crate) fn credit(title: &str, uploader: &str) -> (String, String) {
    for separator in [" - ", " \u{2013} ", " \u{2014} "] {
        if let Some((who, what)) = title.split_once(separator) {
            let (who, what) = (who.trim(), what.trim());
            if !who.is_empty() && !what.is_empty() && who.chars().count() <= 80 {
                return (who.to_owned(), what.to_owned());
            }
        }
    }
    (uploader.to_owned(), title.to_owned())
}
pub fn search(tools: &Tools, query: &str, source: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let query: String = query
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    // The Music shelf is read from YouTube Music itself: songs, with their record and
    // length, in a fraction of the time a helper process takes to start. yt-dlp is
    // the fallback when the service cannot be reached that way.
    if let Some(info) = crate::plugin::manager().named(source) {
        if info.id == "local" {
            crate::plugin::manager().select(info.id)?;
        }
        return crate::plugin::manager().search(info.id, &query, ticket);
    }
    let source = if crate::source::tidal::OFFERED { source } else { current_source(source) };
    if source == crate::source::tidal::SOURCE {
        return crate::source::tidal::catalogue().search(&crate::store::data_dir(), &query);
    }
    if source == crate::source::subsonic::SOURCE {
        return crate::source::subsonic::search(&query, ticket);
    }
    if source == crate::source::archive::SOURCE {
        return crate::source::archive::search(&query, ticket);
    }
    if source == MUSIC {
        match crate::source::ytm::search(&query, crate::source::Filter::Songs, ticket) {
            Ok(found) if !found.tracks.is_empty() => return Ok(found.tracks),
            Ok(_) => {}
            Err(_) if ticket.canceled() => anyhow::bail!("Canceled"),
            // The helper is for an answer that cannot be read. A service that says no, or a
            // line that is down, says the same to it, a minute later.
            Err(e) if !e.is::<crate::source::ytm::Unreadable>() => return Err(e),
            Err(_) => {}
        }
    }
    // SoundCloud is read directly as well, and the helper is what is left where that fails.
    if source == crate::source::soundcloud::SOURCE {
        match crate::source::soundcloud::search(&query, ticket) {
            Ok(found) if !found.is_empty() || PHONE => return Ok(found),
            Err(e) if PHONE || ticket.canceled() => return Err(e),
            _ => {}
        }
    }
    let (target, shelf) = search_target(source, &query);
    let mut found = search_page(tools, &target, shelf, ticket)?;
    if shelf == "SoundCloud" {
        found.retain(|t| !preview(t));
    }
    // SoundCloud is a second catalogue and can come up empty where YouTube Music
    // is not; a Music search already reads YouTube, so asking it twice adds noise.
    if found.is_empty() && shelf == "SoundCloud" && !ticket.canceled() {
        found = search_page(tools, &format!("ytsearch16:{query}"), MUSIC, ticket)?;
    }
    Ok(found)
}
/// SoundCloud lists a song only its subscribers may hear as thirty seconds of it, and
/// gives exactly that as its length.
fn preview(t: &Track) -> bool {
    (29.9..=30.1).contains(&t.duration)
}
/// One yt-dlp flat search: the target decides the shelf and `source` labels the
/// results, so a fallback keeps honest provenance.
fn search_page(tools: &Tools, target: &str, source: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let mut a = tools.yt_args(&[
        "--ignore-config",
        "--flat-playlist",
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--socket-timeout",
        "12",
        "--retries",
        "1",
    ]);
    if is_youtube(source) {
        a.extend(args(&YT_PLAYERS));
    }
    a.extend(args(&["--"]));
    a.push(target.into());
    let bytes = run(&tools.yt_dlp, &a, 8 * 1024 * 1024, SOURCE_SECONDS, || {
        ticket.canceled()
    })?;
    let v: Value = serde_json::from_slice(&bytes)?;
    Ok(v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| track(v, source))
        .take(40)
        .collect())
}
pub fn playlist(tools: &Tools, link: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let url = url::Url::parse(link).context("Paste a playlist link")?;
    let host = url.host_str().unwrap_or_default();
    anyhow::ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Use a secure playlist link"
    );
    if host == "open.spotify.com" {
        return spotify_playlist(&url, ticket);
    }
    if host == "deezer.com" || host.ends_with(".deezer.com") {
        return crate::imports::deezer(&url, ticket).map(|(_, t)| t);
    }
    if host == "music.apple.com" {
        return crate::imports::apple(&url, ticket).map(|(_, t)| t);
    }
    // A YouTube Music playlist reads best from YouTube Music itself: records,
    // lengths and covers, a hundred songs a page.
    if host == "music.youtube.com"
        && let Some(list) = url.query_pairs().find(|(k, _)| k == "list").map(|(_, v)| v.into_owned())
        && let Ok(page) = crate::source::ytm::whole(&list, ticket)
        && !page.tracks.is_empty()
    {
        return Ok(page.tracks);
    }
    let source = match host {
        // A YouTube playlist link still imports; its songs play from YouTube Music.
        "youtube.com" | "www.youtube.com" | "music.youtube.com" => MUSIC,
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com" | "on.soundcloud.com" => "SoundCloud",
        _ => anyhow::bail!(
            "Use a public Spotify, Deezer, Apple Music, YouTube or SoundCloud playlist link."
        ),
    };
    anyhow::ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Use a secure playlist link"
    );
    if source == crate::source::soundcloud::SOURCE {
        match crate::source::soundcloud::playlist(&url, ticket) {
            Ok(found) if !found.is_empty() => return Ok(found),
            Err(e) if PHONE || ticket.canceled() => return Err(e),
            _ => anyhow::ensure!(!PHONE, "That playlist has no songs SoundCloud gives to everybody."),
        }
    }
    let mut a = tools.yt_args(&[
        "--ignore-config",
        "--flat-playlist",
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--playlist-end",
        "500",
        "--socket-timeout",
        "12",
        "--retries",
        "1",
    ]);
    if is_youtube(source) {
        a.extend(args(&YT_PLAYERS));
    }
    a.extend(args(&["--"]));
    a.push(link.into());
    let bytes = run(&tools.yt_dlp, &a, 8 * 1024 * 1024, SOURCE_SECONDS, || {
        ticket.canceled()
    })?;
    let v: Value = serde_json::from_slice(&bytes)?;
    Ok(v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| track(v, source))
        .take(500)
        .collect())
}
/// A recording ready to open: where its bytes are, and — while it is still arriving —
/// the download that is filling them in.
#[derive(Clone)]
pub struct Ready {
    pub track: Track,
    pub path: PathBuf,
    pub progress: Option<std::sync::Arc<crate::stream::Progress>>,
    /// The container and codec, so the decoder does not have to guess from bytes
    /// that have not all arrived.
    pub mime: String,
    /// Not a file at all: an address FFmpeg plays, and how to ask for a new one.
    pub stream: Option<(crate::source::RemoteStream, Option<crate::pcm::Renew>)>,
}
impl Ready {
    /// Whether it cannot play any more, and has to be asked for anew: its address has run out,
    /// or it broke off while it was arriving.
    pub fn spent(&self) -> bool {
        self.stream.as_ref().is_some_and(|(s, _)| s.expired()) || self.progress.as_ref().is_some_and(|p| p.error().is_some())
    }
    pub fn file(track: Track, path: PathBuf) -> Self {
        Self {
            track,
            path,
            progress: None,
            mime: String::new(),
            stream: None,
        }
    }
    /// Whether the bytes are still arriving.
    pub fn streaming(&self) -> bool {
        self.progress.as_ref().is_some_and(|p| !p.done())
    }
}

/// How alike two recordings' names are, for matching a song imported from another
/// service to one this player can stream. Riff's `scoreImportedCandidate`: the title
/// counts most, the artist next, and the length breaks ties and rules out a live
/// take or an hour-long mix.
pub fn match_score(wanted: &Track, candidate: &Track) -> f64 {
    let words = |s: &str| -> std::collections::HashSet<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 1 && !matches!(*w, "the" | "feat" | "ft" | "official" | "audio" | "video" | "lyrics" | "remastered"))
            .map(str::to_owned)
            .collect()
    };
    let overlap = |a: &std::collections::HashSet<String>, b: &std::collections::HashSet<String>| {
        if a.is_empty() {
            return 0.;
        }
        a.intersection(b).count() as f64 / a.len() as f64
    };
    let title = overlap(&words(&wanted.title), &words(&format!("{} {}", candidate.title, candidate.artist)));
    let artist = overlap(&words(&wanted.artist), &words(&format!("{} {}", candidate.artist, candidate.title)));
    let mut score = title * 0.6 + artist * 0.3;
    if wanted.duration > 0. && candidate.duration > 0. {
        let off = (wanted.duration - candidate.duration).abs();
        score += if off <= 3. { 0.1 } else if off <= 10. { 0.05 } else if off > 60. { -0.3 } else { 0. };
    }
    let lower = candidate.title.to_lowercase();
    for word in ["live", "cover", "karaoke", "instrumental", "remix", "sped up", "slowed", "8d"] {
        if lower.contains(word) && !wanted.title.to_lowercase().contains(word) {
            score -= 0.15;
        }
    }
    score
}

/// A Spotify song. Its own audio is DRM-protected and never touched: the same
/// recording is found on YouTube Music (by ISRC first),
/// and played from there. The song keeps its Spotify identity, so likes, playlists
/// and the history stay with it, and says where it plays from.
fn spotify(
    t: &Track,
    file: &Path,
    quality: crate::source::Quality,
    tools: &Tools,
    canceled: &dyn Fn() -> bool,
) -> Result<Ready> {
    let ticket = crate::work::Ticket::detached();
    let (found, _) = crate::source::spotify::resolve(t, &ticket)?;
    anyhow::ensure!(!canceled(), "Canceled");
    let mut ready = {
        let quality = match quality {
            crate::source::Quality::High | crate::source::Quality::Max if !tools.ffmpeg.is_file() => {
                crate::source::Quality::Medium
            }
            q => prompt(q, found.duration),
        };
        direct(&found, file, quality, canceled)?
    };
    let played = std::mem::take(&mut ready.track);
    let mut shown = t.clone();
    shown.plays_from = played.source.clone();
    shown.codec = played.codec;
    shown.bitrate = played.bitrate;
    shown.sample_rate = played.sample_rate;
    shown.bit_depth = played.bit_depth;
    if shown.duration <= 0. {
        shown.duration = played.duration;
    }
    if shown.thumbnail.is_empty() {
        shown.thumbnail = played.thumbnail;
    }
    ready.track = shown;
    Ok(ready)
}

/// A song read straight from YouTube Music: the address of its audio from the
/// service, the bytes from a shared download that starts playback after the first
/// quarter megabyte. An imported song is matched to a recording first.
fn direct(
    t: &Track,
    file: &Path,
    quality: crate::source::Quality,
    canceled: &dyn Fn() -> bool,
) -> Result<Ready> {
    use crate::source::ytm;
    let mut info = t.clone();
    let video = match ytm::parse_video(&t.id).or_else(|| ytm::parse_video(&t.location)) {
        Some(v) => v,
        None => {
            let query = format!("{} {}", t.artist, t.title);
            let found = ytm::search(&query, crate::source::Filter::Songs, &crate::work::Ticket::detached())?;
            anyhow::ensure!(!canceled(), "Canceled");
            let best = found
                .tracks
                .iter()
                .map(|c| (match_score(t, c), c))
                .filter(|(s, _)| *s >= 0.45)
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, c)| c.clone())
                .context("No matching recording was found on YouTube Music")?;
            info.source = MUSIC.into();
            info.location = best.location.clone();
            info.source_id = best.source_id.clone();
            if info.thumbnail.is_empty() {
                info.thumbnail = best.thumbnail.clone();
            }
            if info.album.is_empty() {
                info.album = best.album.clone();
            }
            if info.duration <= 0. {
                info.duration = best.duration;
            }
            best.source_id
        }
    };
    lasting(&info, ytm::forget, move |canceled| ytm::stream(&video, quality, canceled), file, canceled)
}
/// A song whose address may run out, before its beginning is here or while it plays. Either
/// way `address` is asked for one new address, and never for a third.
fn lasting(
    info: &Track,
    forget: fn(),
    address: impl Fn(&dyn Fn() -> bool) -> Result<crate::source::Stream> + Clone + Send + 'static,
    file: &Path,
    canceled: &dyn Fn() -> bool,
) -> Result<Ready> {
    let renewed = Arc::new(AtomicBool::new(false));
    let mut first = true;
    anew(forget, canceled, || {
        anyhow::ensure!(std::mem::take(&mut first) || !renewed.swap(true, Ordering::AcqRel), crate::stream::EXPIRED);
        let s = address(canceled)?;
        let (address, renewed) = (address.clone(), renewed.clone());
        let renew: crate::stream::Renew<_> = Box::new(move |canceled| {
            anyhow::ensure!(!renewed.swap(true, Ordering::AcqRel), crate::stream::EXPIRED);
            forget();
            address(canceled)
        });
        take(info.clone(), s, Some(renew), file, canceled)
    })
}
/// A song from YouTube, asked for once more when its address is refused after all. The address
/// answers a first byte and may still refuse the song, and the visitor token it was given for is
/// kept for an hour: with the same one, playing again would be refused again.
fn anew(forget: fn(), canceled: &dyn Fn() -> bool, mut ask: impl FnMut() -> Result<Ready>) -> Result<Ready> {
    match ask() {
        Err(e) if e.to_string() == crate::stream::EXPIRED && !canceled() => {
            forget();
            ask()
        }
        r => r,
    }
}
/// The song under a stream that answered.
fn take(mut info: Track, s: crate::source::Stream, renew: Option<crate::stream::Renew<crate::source::Stream>>, file: &Path, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    let progress = crate::stream::fetch(&s, file, renew);
    info.codec = s.codec();
    info.bitrate = s.bitrate.saturating_add(500) / 1000;
    info.sample_rate = s.sample_rate;
    info.bit_depth = 0;
    let waited = if s.native() {
        progress.wait_for(crate::stream::START_BYTES, Duration::from_secs(25), canceled)
    } else {
        // Opus arrives in WebM, which the native decoders do not read, so FFmpeg
        // decodes it — from the whole file, which arrives in a second or two.
        progress.wait_for(u64::MAX, Duration::from_secs(90), canceled)
    };
    if let Err(e) = waited {
        if canceled() {
            progress.abandon();
        }
        return Err(e);
    }
    if !s.native() || progress.done() {
        return Ok(Ready {
            track: info,
            path: file.to_owned(),
            progress: None,
            mime: s.mime, stream: None,
        });
    }
    Ok(Ready {
        track: info,
        path: progress.part.clone(),
        progress: Some(progress),
        mime: s.mime, stream: None,
    })
}

/// A song that is one file at one address. A FLAC, MP3 or AAC file plays while it
/// arrives; anything else once it is here.
fn plain(t: &Track, s: &crate::source::Stream, file: &Path, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    // Its address is the same for as long as it is there: there is no new one to ask for.
    let progress = crate::stream::fetch(s, file, None);
    let waited = if s.native() {
        progress.wait_for(crate::stream::START_BYTES, Duration::from_secs(40), canceled)
    } else {
        progress.wait_for(u64::MAX, Duration::from_secs(180), canceled)
    };
    if let Err(e) = waited {
        if canceled() {
            progress.abandon();
        }
        return Err(e);
    }
    if !s.native() || progress.done() {
        return Ok(Ready { track: described(t, file), path: file.to_owned(), progress: None, mime: s.mime.clone(), stream: None });
    }
    Ok(Ready { track: t.clone(), path: progress.part.clone(), progress: Some(progress), mime: s.mime.clone(), stream: None })
}

thread_local! {
    /// Set while a song from elsewhere is being played from its better copy.
    static SWAPPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A TIDAL song as it will sound: whether it is the whole song or TIDAL's preview of it, and
/// how long and how good what plays is.
fn tidal_played(t: &Track, p: &crate::source::tidal::ResolvedStream) -> Track {
    let codec = if p.flac { "FLAC" } else { "AAC" };
    let mut track = Track { codec: codec.into(), sample_rate: p.sound.sample_rate, bit_depth: p.sound.bit_depth, bitrate: p.sound.kbps, ..t.clone() };
    if p.m.preview.is_some() {
        // Said where it plays.
        track.quality = "PREVIEW".into();
    } else if track.quality == "PREVIEW" {
        // A song heard as a preview before, kept in the queue or the history that way, is the
        // whole song again once TIDAL gives it: no longer marked, and as long as it is.
        track.quality = match (p.flac, p.sound.bit_depth) {
            (true, 17..) => "LOSSLESS HIRES_LOSSLESS",
            (true, _) => "LOSSLESS",
            _ if p.sound.kbps >= 256 => "HIGH",
            _ => "LOW",
        }
        .into();
    }
    // As long as what plays, the preview's 30 seconds or the whole song.
    if p.sound.seconds > 0. {
        track.duration = p.sound.seconds;
    }
    track
}

/// A TIDAL song, as the resolver in use lets it play, held in memory only.
fn tidal(t: &Track, quality: crate::source::Quality, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    use crate::source::tidal;
    let how = tidal::resolver();
    // A preview only for a song asked for from TIDAL itself, never in place of one from elsewhere.
    anyhow::ensure!(how.whole_tracks() || !SWAPPING.with(std::cell::Cell::get), tidal::NEEDS_AUTHORIZATION);
    let parts = how.resolve(&crate::store::data_dir(), &t.source_id, quality)?;
    let (progress, mime) = tidal::decode::hand_over(&parts);
    // A little of it before the player begins, as with every stream.
    if let Err(e) = progress.wait_for(64 * 1024, Duration::from_secs(30), canceled) {
        progress.abandon();
        return Err(e);
    }
    Ok(Ready { track: tidal_played(t, &parts), path: PathBuf::new(), progress: Some(progress), mime: mime.into(), stream: None })
}

/// A song that comes in pieces, which are joined. It plays once they are all here, a
/// second or two later: how long it is, is not known before.
fn joined(t: &Track, file: &Path, quality: crate::source::Quality, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    let p = crate::source::soundcloud::stream(t, quality, canceled)?;
    let (song, was) = (t.clone(), (p.mime.clone(), p.bitrate));
    let renew: crate::stream::Renew<_> = Box::new(move |canceled| {
        let new = crate::source::soundcloud::stream(&song, quality, canceled)?;
        // Pieces of another kind of sound do not go behind these.
        anyhow::ensure!((new.mime, new.bitrate) == was, crate::stream::EXPIRED);
        Ok(new.urls)
    });
    let progress = crate::stream::fetch_segments(&p.urls, file, Some(renew));
    if let Err(e) = progress.wait_for(u64::MAX, Duration::from_secs(180), canceled) {
        if canceled() {
            progress.abandon();
        }
        return Err(e);
    }
    let track = Track { codec: p.codec.into(), bitrate: p.bitrate, bit_depth: 0, ..t.clone() };
    Ok(Ready { track, path: file.to_owned(), progress: None, mime: p.mime, stream: None })
}

/// A cached recording's codec, bitrate and rate, read from the file's own header
/// when the song arrived without them (it was saved by an earlier session).
/// A codec name a listener knows, from whatever a tool called it: yt-dlp says
/// `mp4a.40.2` or `opus`, and sometimes something that is not a codec at all.
fn codec_name(raw: &str) -> &'static str {
    let raw = raw.to_ascii_lowercase();
    if raw.contains("opus") {
        "OPUS"
    } else if raw.contains("mp4a") || raw.contains("aac") {
        "AAC"
    } else if raw.contains("flac") {
        "FLAC"
    } else if raw.contains("vorbis") {
        "VORBIS"
    } else if raw.contains("mp3") || raw.contains("mpeg") {
        "MP3"
    } else {
        ""
    }
}
/// Whether what a track says about its sound can be believed: a codec Rillune
/// names, and for a lossy one a bitrate no streaming service would go below.
fn plausible(t: &Track) -> bool {
    let known = matches!(t.codec.as_str(), "AAC" | "OPUS" | "MP3" | "VORBIS" | "FLAC");
    known && (t.codec == "FLAC" || t.bitrate >= 24)
}
fn described(t: &Track, file: &Path) -> Track {
    let mut info = t.clone();
    if plausible(&info) {
        return info;
    }
    use lofty::file::{AudioFile, TaggedFileExt};
    let tagged = crate::outside::guarded("", || Ok(lofty::probe::Probe::open(file)?.guess_file_type()?.read()?)).ok();
    if let Some(tagged) = tagged {
        let props = tagged.properties();
        info.bitrate = props.audio_bitrate().unwrap_or_default();
        info.sample_rate = props.sample_rate().unwrap_or_default();
        info.bit_depth = props.bit_depth().unwrap_or_default();
        info.codec = match tagged.file_type() {
            lofty::file::FileType::Mp4 => "AAC",
            lofty::file::FileType::Flac => "FLAC",
            lofty::file::FileType::Mpeg => "MP3",
            lofty::file::FileType::Opus => "OPUS",
            lofty::file::FileType::Vorbis => "VORBIS",
            _ => "",
        }
        .into();
    }
    // A fragmented MP4, which is how YouTube sends AAC, reports the bitrate of its
    // first fragment alone. The whole file over the whole song is the honest figure.
    if info.codec != "FLAC"
        && info.bitrate < 24
        && info.duration > 10.
        && let Ok(meta) = file.metadata()
    {
        info.bitrate = ((meta.len() as f64 * 8.) / info.duration / 1000.).round() as u32;
    }
    info
}

/// Where the recording of a song is on this device, if all of it is.
pub fn kept(t: &Track, cache: &Path) -> Option<PathBuf> {
    let path = if t.is_local() { PathBuf::from(&t.location) } else { cache.join(format!("{}.audio", digest(t.id.as_bytes()))) };
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0).then_some(path)
}
pub fn prepare(
    tools: &Tools,
    t: &Track,
    cache: &Path,
    offline: bool,
    quality: crate::source::Quality,
    canceled: &dyn Fn() -> bool,
) -> Result<Ready> {
    if t.is_local() {
        // One marked as kept from TIDAL is not played, and not made into another file.
        crate::source::tidal_kept::before_playing(t)?;
        return Ok(Ready::file(t.clone(), PathBuf::from(&t.location)));
    }
    // TIDAL's songs are played from memory and never cached, kept or found elsewhere.
    if crate::source::tidal::is_tidal(t) {
        // A sign-in left by another build is not used either.
        anyhow::ensure!(crate::source::tidal::OFFERED, ABSENT);
        anyhow::ensure!(!offline, "TIDAL plays online, and Rillune is offline.");
        return tidal(t, quality, canceled);
    }
    // A song from an attached source: an address FFmpeg plays, or a file. Nothing of it
    // is copied into the cache.
    let sources = crate::plugin::manager();
    if let Some(info) = sources.named(&t.source) {
        anyhow::ensure!(!offline, "{} needs the internet, and Rillune is offline.", info.name);
        let (found, stream) = sources.stream(info.id, &t.source_id, &crate::work::Ticket::detached())?;
        anyhow::ensure!(!canceled(), "Canceled");
        let mut track = t.clone();
        if found.duration > 0. {
            track.duration = found.duration;
        }
        if let Some((s, _)) = &stream && s.sample_rate > 0 {
            track.sample_rate = s.sample_rate;
        }
        return match stream {
            Some((s, renew)) => Ok(Ready { stream: Some((s, Some(renew))), ..Ready::file(track, PathBuf::new()) }),
            None => {
                let path = PathBuf::from(&found.location);
                anyhow::ensure!(path.is_file(), "{} has no audio for that song.", info.name);
                Ok(Ready::file(track, path))
            }
        };
    }
    std::fs::create_dir_all(cache)?;
    // The best copy of the song first; if that one fails, the one that was asked for.
    if let Some(better) = crate::better::find(t, offline) {
        SWAPPING.with(|s| s.set(true));
        let tried = prepare(tools, &better, cache, offline, quality, canceled);
        SWAPPING.with(|s| s.set(false));
        match tried {
            Ok(mut ready) => {
                let played = std::mem::replace(&mut ready.track, t.clone());
                ready.track.plays_from = played.source;
                ready.track.codec = played.codec;
                ready.track.bitrate = played.bitrate;
                ready.track.sample_rate = played.sample_rate;
                ready.track.bit_depth = played.bit_depth;
                return Ok(ready);
            }
            Err(e) if canceled() => return Err(e),
            Err(_) => {}
        }
    }
    let file = cache.join(format!("{}.audio", digest(t.id.as_bytes())));
    if file.is_file() && file.metadata()?.len() > 0 {
        return Ok(Ready::file(described(t, &file), file));
    }
    anyhow::ensure!(!offline, "This recording has no offline copy");
    if t.source == crate::source::subsonic::SOURCE {
        return plain(t, &crate::source::subsonic::stream(t)?, &file, canceled);
    }
    if t.source == crate::source::archive::SOURCE {
        return plain(t, &crate::source::archive::stream(t)?, &file, canceled);
    }
    if t.source == crate::source::spotify::SOURCE {
        return spotify(t, &file, quality, tools, canceled);
    }
    if is_youtube(&t.source) || crate::imports::imported(&t.source) {
        // High and Max are Opus, which only FFmpeg decodes. Without it the song
        // still plays, in AAC, rather than failing after the download.
        let quality = match quality {
            crate::source::Quality::High | crate::source::Quality::Max if !tools.ffmpeg.is_file() => {
                crate::source::Quality::Medium
            }
            q => prompt(q, t.duration),
        };
        match direct(t, &file, quality, canceled) {
            Ok(ready) => return Ok(ready),
            Err(e) if canceled() => return Err(e),
            // A phone has no other route, so what is wrong with this one is what there is to say.
            Err(e) if PHONE => {
                if gone(&e.to_string()) {
                    return elsewhere(t, &file, quality, canceled).context(GONE);
                }
                return Err(e);
            }
            // The service's own route failed; yt-dlp may still get through.
            Err(_) => {}
        }
    }
    if t.source == crate::source::soundcloud::SOURCE {
        match joined(t, &file, quality, canceled) {
            Ok(ready) => return Ok(ready),
            Err(e) if PHONE || canceled() => return Err(e),
            Err(_) => {}
        }
    }
    anyhow::ensure!(!PHONE, "This song can only be played on a computer.");
    // Each attempt writes its own temporary file, so a preload and a play
    // request for the same recording cannot end up fighting over one download.
    let template = cache.join(format!(
        "{}.download.{}",
        digest(t.id.as_bytes()),
        PREPARING.fetch_add(1, Ordering::Relaxed)
    ));
    let mut a = tools.yt_args(&[
        "--ignore-config",
        "--no-playlist",
        "--no-warnings",
        "--no-progress",
        "--no-part",
        "--no-mtime",
        "--socket-timeout",
        "12",
        "--retries",
        "1",
        "--fragment-retries",
        "1",
        "--max-filesize",
        "128M",
        "-f",
        "bestaudio/best",
    ]);
    if is_youtube(&t.source) || crate::imports::imported(&t.source) {
        a.extend(args(&YT_PLAYERS));
    }
    a.extend(args(&["-o"]));
    a.push(template.as_os_str().to_owned());
    a.push("--print-json".into());
    a.push("--".into());
    a.push(t.location.clone().into());
    // The printed info dict lists every format the video offers, which is well
    // over a megabyte on its own, and Riff places no cap on this output at all.
    let result = run(&tools.yt_dlp, &a, 32 * 1024 * 1024, SOURCE_SECONDS, || {
        canceled()
            || template
                .metadata()
                .is_ok_and(|m| m.len() > 128 * 1024 * 1024)
    });
    let bytes = match result {
        Ok(b) => b,
        Err(e) => {
            let _ = std::fs::remove_file(&template);
            let said = explain(&e.to_string());
            if said == GONE && !canceled() && is_youtube(&t.source) && let Some(ready) = elsewhere(t, &file, quality, canceled) {
                return Ok(ready);
            }
            return Err(anyhow::anyhow!(said));
        }
    };
    anyhow::ensure!(!canceled(), "Canceled");
    anyhow::ensure!(
        template.is_file() && template.metadata()?.len() > 0,
        "No playable audio was returned"
    );
    let mut info = t.clone();
    if let Some(v) = String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line).ok())
    {
        info.codec = codec_name(&text(&v, "acodec")).into();
        info.bitrate = v["abr"].as_f64().unwrap_or_default().round() as u32;
        info.sample_rate = v["asr"].as_u64().unwrap_or_default() as u32;
        info.bit_depth = 0;
        if crate::imports::imported(&t.source) {
            info.source = MUSIC.into();
            let page = text(&v, "webpage_url");
            info.location = crate::source::ytm::parse_video(&page).map_or(page, |video| music_link(&video));
            if !text(&v, "thumbnail").is_empty() {
                info.thumbnail = text(&v, "thumbnail");
            }
        }
    }
    if let Err(error) = std::fs::rename(&template, &file) {
        // Another request saved this recording first; its copy is just as good.
        let _ = std::fs::remove_file(&template);
        anyhow::ensure!(
            file.is_file() && file.metadata()?.len() > 0,
            "The recording could not be saved: {error}"
        );
    }
    // When yt-dlp did not say, the file itself does.
    if !plausible(&info) {
        info.codec.clear();
        info = described(&info, &file);
    }
    Ok(Ready::file(info, file))
}
fn spotify_playlist(url: &url::Url, ticket: &Ticket) -> Result<Vec<Track>> {
    anyhow::ensure!(
        url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
        "Use a secure playlist link"
    );
    let parts: Vec<_> = url.path_segments().into_iter().flatten().collect();
    let i = parts
        .iter()
        .position(|p| *p == "playlist")
        .context("Use a Spotify playlist link")?;
    let id = parts.get(i + 1).context("Playlist ID is missing")?;
    anyhow::ensure!(
        id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        "Invalid playlist ID"
    );
    let client = crate::source::http::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client
        .get(format!("https://open.spotify.com/embed/playlist/{id}"))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| anyhow::anyhow!(crate::source::http::explain(&e)))?;
    let body = String::from_utf8_lossy(&crate::source::http::body(response, 3 * 1024 * 1024)?).into_owned();
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let marker = "id=\"__NEXT_DATA__\"";
    let start = body
        .find(marker)
        .context("Spotify did not expose this public playlist")?;
    let json_text = &body[start..];
    let json_text = &json_text[json_text.find('>').context("Invalid playlist data")? + 1..];
    let json_text = &json_text[..json_text
        .find("</script>")
        .context("Invalid playlist data")?];
    let json: Value = serde_json::from_str(json_text)?;
    let entity = &json["props"]["pageProps"]["state"]["data"]["entity"];
    let tracks = entity["trackList"]
        .as_array()
        .context("This playlist is private or unavailable")?;
    // The embed lists the first hundred songs; the rest come a hundred at a time
    // through the same anonymous access the embed player has.
    if let Some(token) = json["props"]["pageProps"]["state"]["settings"]["session"]["accessToken"].as_str()
        && let Ok(full) = crate::imports::spotify_full(id, token, ticket)
        && full.len() >= tracks.len()
    {
        return Ok(full);
    }
    if let Some(total) = entity["totalCount"].as_u64() {
        anyhow::ensure!(
            total as usize <= tracks.len(),
            "Spotify exposed only part of this playlist. Export its track list or use an authorized API application."
        );
    }
    let result: Vec<_> = tracks
        .iter()
        .take(100)
        .filter_map(|v| {
            let title = text(v, "title");
            let artist = text(v, "subtitle");
            if title.is_empty() {
                return None;
            }
            let uri = text(v, "uri");
            Some(Track {
                id: if uri.is_empty() {
                    format!("spotify:{}", digest(format!("{title} {artist}").as_bytes()))
                } else {
                    uri
                },
                // yt-dlp knows `ytsearch`, not the Music catalogue's prefix; the
                // direct route matches the song on YouTube Music before this is used.
                location: format!("ytsearch1:{artist} {title}"),
                title,
                artist,
                source: "Spotify import".into(),
                duration: crate::outside::seconds(v["duration"].as_f64().unwrap_or_default() / 1000.),
                ..Track::default()
            })
        })
        .collect();
    anyhow::ensure!(!result.is_empty(), "No publicly exposed songs were found");
    Ok(result)
}
pub fn trim_cache(dir: &Path, max_mib: u64, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let meta = std::fs::symlink_metadata(&p).ok()?;
            let stem = p.file_stem()?.to_str()?;
            if !meta.is_file() || stem.len() != 64 || !stem.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            // A partial download is someone's song arriving. It is only cleared once
            // it has sat untouched long enough that nothing can still be writing it.
            if p.extension().is_some_and(|x| x == "part") {
                let stale = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|age| age > Duration::from_secs(3600));
                if stale {
                    let _ = std::fs::remove_file(&p);
                }
                return None;
            }
            Some((meta.modified().ok(), meta.len(), p))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, n, _)| n).sum();
    files.sort_by_key(|(t, _, _)| *t);
    for (_, n, p) in files {
        if total <= max_mib.clamp(128, 4096) * 1024 * 1024 {
            break;
        }
        if !keep.contains(&p) && std::fs::remove_file(p).is_ok() {
            total = total.saturating_sub(n)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shell and what it says to do.
    fn shell(line: &str) -> (PathBuf, Vec<OsString>) {
        if cfg!(windows) {
            (PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("cmd.exe"), args(&["/d", "/c", line]))
        } else {
            ("/bin/sh".into(), args(&["-c", line]))
        }
    }
    #[test]
    fn what_a_tool_unpacked_goes_with_it() {
        let all = std::env::temp_dir().join(format!("rillune-unpacked-{}", std::process::id()));
        let left = all.join("1-0").join("_MEI1");
        std::fs::create_dir_all(&left).unwrap();
        let place = Unpacked::new(&all).unwrap();
        std::fs::create_dir_all(place.0.join("_MEI2")).unwrap();
        std::fs::write(place.0.join("_MEI2").join("a.dll"), b"x").unwrap();
        let own = place.0.clone();
        assert!(own.starts_with(&all));
        drop(place);
        assert!(!own.exists());
        // Another Rillune's is let be while it is new, and goes when it is old.
        Unpacked::sweep(&all, Duration::from_secs(3600));
        assert!(left.exists());
        Unpacked::sweep(&all, Duration::ZERO);
        assert!(!left.exists());
        let _ = std::fs::remove_dir_all(&all);
    }
    #[test]
    fn a_helper_is_stopped_with_what_it_has_started() {
        // The shell waits for another process, which holds the line the answer comes on.
        let (tool, line) = shell(if cfg!(windows) { "ping -n 30 127.0.0.1 & echo x" } else { "sleep 30; echo x" });
        let start = Instant::now();
        let stopped = run(&tool, &line, 1024 * 1024, 60, || start.elapsed() > Duration::from_millis(300)).unwrap_err();
        assert_eq!(stopped.to_string(), "Canceled");
        assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
        let slow = run(&tool, &line, 1024 * 1024, 0, || false).unwrap_err();
        assert!(slow.to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(16), "{:?}", start.elapsed());
    }
    #[test]
    fn what_a_helper_says_last_is_what_was_the_matter() {
        // Far more than a line holds: one that nobody reads would stop for ever.
        let much = [vec![b'w'; 300_000], b"\nERROR: gone\n".to_vec()].concat();
        let kept = last_words(&much[..]);
        assert!(kept.len() <= 64 * 1024 && kept.ends_with(b"ERROR: gone\n"));
        let (tool, line) = shell(if cfg!(windows) { "echo ERROR: password=hunter2x 1>&2 & exit 1" } else { "echo ERROR: password=hunter2x 1>&2; exit 1" });
        let said = run(&tool, &line, 1024, 20, || false).unwrap_err().to_string();
        assert!(said.starts_with("ERROR") && !said.contains("hunter2x"), "{said}");
        let (tool, line) = shell("echo 0123456789");
        assert!(run(&tool, &line, 4, 20, || false).unwrap_err().to_string().contains("limit"));
        assert!(run(&tool, &line, 64, 20, || false).unwrap().starts_with(b"0123456789"));
    }
    #[test]
    fn a_broken_answer_of_the_helper_is_no_song_or_a_sound_one() {
        let good = br#"{"entries":[{"id":"dQw4w9WgXcQ","title":"A - B","duration":212.5,"uploader":"Label","webpage_url":"https://soundcloud.com/a/b","thumbnails":[{"url":"https://i.ytimg.com/a.jpg"}]},{"id":"x","url":"https://www.youtube.com/watch?v=x","duration":1e300}]}"#;
        crate::outside::broken::all("yt-dlp", 8000, &[good], |b| {
            let Ok(v) = serde_json::from_slice::<Value>(b) else { return };
            for source in [MUSIC, "SoundCloud"] {
                for t in v["entries"].as_array().into_iter().flatten().filter_map(|v| track(v, source)) {
                    assert!(crate::outside::seconds(t.duration) == t.duration && t.location.starts_with("https://"));
                }
            }
        });
    }

    /// A manifest as TIDAL's `trackManifests` answers it, with its DASH manifest inside.
    fn tidal_answer(presentation: &str, reason: Option<&str>, mpd: &str) -> serde_json::Value {
        use base64::Engine as _;
        let uri = format!("data:application/dash+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(mpd));
        let mut a = serde_json::json!({"uri": uri, "formats": ["FLAC_HIRES"], "trackPresentation": presentation, "trackAudioNormalizationData": {"replayGain": -6.2}});
        if let Some(r) = reason {
            a["previewReason"] = r.into();
        }
        serde_json::json!({"data": {"id": "164866043", "type": "trackManifests", "attributes": a}})
    }

    /// The day TIDAL gives Rillune whole songs: its manifest says FULL, and the path that plays
    /// a preview today plays the whole song, in the plan's quality, with nothing to change. A
    /// song heard as a preview before, still marked so in the queue, comes back whole.
    #[test]
    fn a_whole_track_from_tidal_plays_whole_through_the_same_path() {
        use crate::source::{Quality, tidal};
        use tidal::resolve::stream_of as parts_of;
        // A song of 3:48 in FLAC 24-bit/96 kHz, in 57 pieces of four seconds and a last one.
        let whole = r#"<MPD mediaPresentationDuration="PT3M48S"><Period><AdaptationSet><Representation id="FLAC,96000,24" codecs="flac" bandwidth="3120000" audioSamplingRate="96000"><SegmentTemplate timescale="96000" initialization="https://sp.tidal.test/0.mp4?t=a" media="https://sp.tidal.test/$Number$.mp4?t=a" startNumber="1"><SegmentTimeline><S d="384000" r="56"/><S d="96000"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        // Max asks TIDAL for the best the plan has, hi-res first.
        assert!(tidal::formats(Quality::Max).starts_with("FLAC_HIRES"));
        let m = tidal::judge(tidal::manifest_of(&tidal_answer("FULL", None, whole)), false).expect("a whole song plays, also in place of one from elsewhere");
        assert!(!tidal::previews_only(), "TIDAL is known to give whole songs");
        let parts = parts_of(m, whole).unwrap();
        assert_eq!(parts.urls.len(), 1 + 58, "the start and every piece of the song");
        assert!(parts.flac);
        let heard_before = Track { id: "tidal:164866043".into(), source_id: "164866043".into(), source: tidal::SOURCE.into(), title: "Song".into(), quality: "PREVIEW".into(), duration: 29.907, location: "https://tidal.com/browse/track/164866043".into(), ..Track::default() };
        let track = tidal_played(&heard_before, &parts);
        assert_eq!((track.duration, track.quality.as_str()), (228., "LOSSLESS HIRES_LOSSLESS"), "whole, and no longer said to be a preview");
        assert_eq!((track.codec.as_str(), track.bit_depth, track.sample_rate, track.bitrate), ("FLAC", 24, 96000, 3120));
        assert_eq!(track.location, heard_before.location, "Open in TIDAL still leads there");
        // Today's answer through the same path: thirty seconds, marked as a preview, and
        // never played in place of a song from elsewhere.
        let preview = whole.replace("PT3M48S", "PT29.907S").replace(r#"r="56""#, r#"r="6""#);
        let answer = tidal_answer("PREVIEW", Some("FULL_REQUIRES_HIGHER_ACCESS_TIER"), &preview);
        assert!(tidal::judge(tidal::manifest_of(&answer), false).is_err());
        let m = tidal::judge(tidal::manifest_of(&answer), true).unwrap();
        assert!(tidal::previews_only());
        let track = tidal_played(&Track { quality: "LOSSLESS HIRES_LOSSLESS".into(), duration: 228., ..heard_before.clone() }, &parts_of(m, &preview).unwrap());
        assert_eq!((track.duration, track.quality.as_str()), (29.907, "PREVIEW"));
        // An encrypted song is not played, whatever it presents.
        let mut locked = tidal::manifest_of(&tidal_answer("FULL", None, whole));
        locked.encrypted = true;
        assert!(tidal::judge(locked, true).is_err());
    }

    #[test]
    fn a_tool_the_system_installed_is_found_on_the_path() {
        let tag = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or_default();
        let directory = std::env::temp_dir().join(format!("rillune-path-{tag}"));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(crate::tools::YT_NAME), b"stub").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                directory.join(crate::tools::YT_NAME),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        let list = std::env::join_paths(["/nonexistent", directory.to_str().unwrap()]).unwrap();
        assert_eq!(
            on_path(crate::tools::YT_NAME, &list).unwrap(),
            directory.join(crate::tools::YT_NAME),
            "a packaged tool on the path has to be usable"
        );
        assert!(on_path("rillune-no-such-tool", &list).is_none());
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    #[cfg(unix)]
    fn a_file_that_cannot_be_run_is_never_offered_as_a_tool() {
        use std::os::unix::fs::PermissionsExt;
        let tag = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or_default();
        let directory = std::env::temp_dir().join(format!("rillune-mode-{tag}"));
        std::fs::create_dir_all(&directory).unwrap();
        let tool = directory.join(crate::tools::YT_NAME);
        std::fs::write(&tool, b"stub").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            !runnable(&tool),
            "a downloaded file nobody made executable cannot be started"
        );
        let tools = Tools::discover_in("", "", &directory);
        assert_ne!(tools.yt_dlp, tool, "the unrunnable copy is passed over");
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(runnable(&tool));
        assert_eq!(Tools::discover_in("", "", &directory).yt_dlp, tool);
        std::fs::remove_dir_all(&directory).ok();
    }
    #[test]
    fn a_refusal_from_a_service_is_explained_in_words_a_listener_can_act_on() {
        let long = format!("ERROR: love: Unable to download API page: ('Unable to connect to proxy', {})", "NewConnectionError ".repeat(40));
        assert_eq!(explain(&long), NO_ANSWER, "no page of sockets for the listener");
        assert_eq!(explain(&explain(&long)), NO_ANSWER);
        let long = explain(&format!("ERROR: HTTP Error 403: Forbidden {}", "and more ".repeat(60)));
        assert!(long.contains("403") && long.chars().count() < 290 && explain(&long) == long, "{long}");
        let refusal = explain("ERROR: unable to download video data: HTTP Error 403: Forbidden");
        assert!(refusal.starts_with("The service refused"), "{refusal}");
        assert!(
            refusal.contains("HTTP Error 403"),
            "the line the tool printed stays in the message"
        );
        assert!(
            explain("ERROR: Unsupported url scheme: \"ytmsearch16\"").contains("cannot search")
        );
        assert!(
            explain("ERROR: [youtube] please sign in to confirm you're not a bot")
                .starts_with("The service wants proof")
        );
        assert_eq!(
            explain("something the app has never seen"),
            "something the app has never seen"
        );
    }

    #[test]
    fn a_browser_sign_in_reaches_every_tool_call() {
        let tools = Tools::default().with_cookies("firefox");
        let line = tools.yt_args(&["--no-playlist"]);
        let joined = line
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<String>>()
            .join(" ");
        assert!(
            joined.contains("--cookies-from-browser firefox"),
            "{joined}"
        );
        let plain = Tools::default().with_cookies("");
        assert!(plain.cookies.is_none(), "no sign in means no cookie flag");
        assert!(
            !plain
                .yt_args(&["--no-playlist"])
                .iter()
                .any(|a| a.to_string_lossy() == "--cookies-from-browser")
        );
    }

    #[test]
    fn every_youtube_search_reads_the_music_shelf() {
        assert_eq!(search_target("YouTube Music", "a b").0, "ytsearch16:a b");
        assert_eq!(search_target("YouTube Music", "a b").1, MUSIC);
        // An old setting that still says plain YouTube lands on the Music shelf.
        assert_eq!(search_target("YouTube", "a b").1, MUSIC);
        assert_eq!(search_target("SoundCloud", "a b").0, "scsearch16:a b");
        assert!(is_youtube("YouTube Music") && is_youtube(LEGACY_YOUTUBE));
        assert!(!is_youtube("SoundCloud"));
        assert_eq!(current_source("YouTube"), MUSIC);
        assert_eq!(current_source("SoundCloud"), "SoundCloud");
    }
    #[test]
    fn a_music_result_keeps_the_music_host_and_id() {
        let found = track(
            &serde_json::json!({"id": "abc123", "title": "Song", "uploader": "A/B"}),
            MUSIC,
        )
        .expect("a music search result");
        assert_eq!(found.location, "https://music.youtube.com/watch?v=abc123");
        assert_eq!(found.source, MUSIC);
        assert_eq!(found.id, "ytmusic:abc123");
        // A result asked for under the old label comes back as Music too.
        let old = track(&serde_json::json!({"id": "abc123", "title": "Song"}), "YouTube").unwrap();
        assert_eq!((old.source.as_str(), old.id.as_str()), (MUSIC, "ytmusic:abc123"));
    }
    #[test]
    fn a_saved_plain_youtube_song_moves_to_music_and_keeps_its_id() {
        let mut t = Track {
            id: "youtube:dQw4w9WgXcQ".into(),
            source: "YouTube".into(),
            location: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            ..Track::default()
        };
        assert!(migrate_track(&mut t));
        assert_eq!(t.source, MUSIC);
        assert_eq!(t.location, "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(t.id, "youtube:dQw4w9WgXcQ", "playlists and history still find it");
        assert_eq!(t.source_id, "dQw4w9WgXcQ");
        assert!(!migrate_track(&mut t), "a second pass changes nothing");
        let mut sc = Track { source: "SoundCloud".into(), ..Track::default() };
        assert!(!migrate_track(&mut sc));
    }
    #[test]
    fn a_soundcloud_upload_credits_the_artist_named_in_its_title() {
        let label = track(
            &serde_json::json!({"id": "1", "title": "\u{d3}lafur Arnalds - Near Light", "uploader": "Erased Tapes",
                "webpage_url": "https://soundcloud.com/erasedtapes/olafur-arnalds-near-light"}),
            "SoundCloud",
        )
        .unwrap();
        assert_eq!((label.artist.as_str(), label.title.as_str()), ("\u{d3}lafur Arnalds", "Near Light"));
        let own = track(
            &serde_json::json!({"id": "2", "title": "Lynn's Theme", "uploader": "Olafur Arnalds",
                "webpage_url": "https://soundcloud.com/olafur-arnalds/lynns-theme"}),
            "SoundCloud",
        )
        .unwrap();
        assert_eq!((own.artist.as_str(), own.title.as_str()), ("Olafur Arnalds", "Lynn's Theme"));
        let dash = credit("Life Story \u{2013} live", "Erased Tapes");
        assert_eq!(dash, ("Life Story".into(), "live".into()));
        assert_eq!(credit("A - ", "U"), ("U".into(), "A - ".into()), "an empty half is not a credit");
    }
    /// An address that answers the first byte and then refuses the song is not the end of it: the
    /// song is asked for once more, as somebody new, and only once.
    #[test]
    fn a_refused_address_is_asked_for_once_more_as_somebody_new() {
        use std::io::{Read, Write};
        use std::sync::atomic::AtomicUsize;
        static FORGOTTEN: AtomicUsize = AtomicUsize::new(0);
        fn forget() {
            FORGOTTEN.fetch_add(1, Ordering::SeqCst);
        }
        const LENGTH: usize = 400 * 1024;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let here = server.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut c in server.incoming().flatten() {
                let mut b = [0u8; 4096];
                let n = c.read(&mut b).unwrap_or(0);
                if String::from_utf8_lossy(&b[..n]).starts_with("GET /refused") {
                    let _ = c.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                } else {
                    let _ = c.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{LENGTH}\r\nContent-Length: {LENGTH}\r\nConnection: close\r\n\r\n", LENGTH - 1).as_bytes());
                    let _ = c.write_all(&vec![7u8; LENGTH]);
                }
            }
        });
        let dir = std::env::temp_dir().join(format!("rillune-anew-{}", std::process::id()));
        let at = |path: &str| crate::source::Stream { url: format!("http://{here}/{path}"), mime: "audio/mp4".into(), length: LENGTH as u64, ..Default::default() };
        let never = || false;
        // The token had gone stale: a new one is given an address that plays.
        let asked = std::cell::Cell::new(0);
        let ready = anew(forget, &never, || {
            asked.set(asked.get() + 1);
            take(Track::default(), at(if FORGOTTEN.load(Ordering::SeqCst) == 0 { "refused" } else { "given" }), None, &dir.join("a.audio"), &never)
        });
        assert!(ready.is_ok(), "{}", ready.err().unwrap());
        assert_eq!((asked.get(), FORGOTTEN.load(Ordering::SeqCst)), (2, 1));
        // Refused to anybody: said, and not asked for without end.
        asked.set(0);
        let e = anew(forget, &never, || {
            asked.set(asked.get() + 1);
            take(Track::default(), at("refused"), None, &dir.join("b.audio"), &never)
        });
        assert_eq!((e.err().unwrap().to_string().as_str(), asked.get()), (crate::stream::EXPIRED, 2));
        // However it is refused, at its beginning or behind it, there is one new address for a song.
        static GIVEN: AtomicUsize = AtomicUsize::new(0);
        let lasts = |good: usize, name: &str| {
            GIVEN.store(0, Ordering::SeqCst);
            let info = Track::default();
            let address = move |_: &dyn Fn() -> bool| {
                let n = GIVEN.fetch_add(1, Ordering::SeqCst);
                Ok(crate::source::Stream { url: format!("http://{here}/{}{n}", if n < good { "refused" } else { "given" }), mime: "audio/mp4".into(), length: LENGTH as u64, ..Default::default() })
            };
            (lasting(&info, forget, address, &dir.join(name), &never).is_ok(), GIVEN.load(Ordering::SeqCst))
        };
        assert_eq!([lasts(0, "c.audio"), lasts(1, "d.audio"), lasts(9, "e.audio")], [(true, 1), (true, 2), (false, 2)]);
        // What else went wrong is not asked for again.
        asked.set(0);
        let e = anew(forget, &never, || {
            asked.set(asked.get() + 1);
            anyhow::bail!("YouTube offered no audio for this recording.")
        });
        assert!(e.is_err() && asked.get() == 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_long_mix_does_not_wait_for_its_end() {
        use crate::source::Quality::*;
        assert_eq!([Max, High, Medium, Low].map(|q| prompt(q, 3600.)), [Medium, Medium, Medium, Low]);
        assert_eq!([Max, High].map(|q| prompt(q, 240.)), [Max, High]);
    }
    #[test]
    fn only_the_same_song_stands_in() {
        let of = |id: &str, title: &str, artist: &str, duration| Track { id: format!("ytmusic:{id}"), source_id: id.into(), title: title.into(), artist: artist.into(), duration, ..Track::default() };
        let wanted = of("aaaaaaaaaaa", "Low Tide", "Marlow Vane", 200.);
        assert!(same_song(&wanted, &of("bbbbbbbbbbb", "Low Tide", "Marlow Vane", 202.)));
        assert!(same_song(&wanted, &of("bbbbbbbbbbb", "Marlow Vane - Low Tide (Official Audio)", "Vane Records", 201.)));
        assert!(!same_song(&wanted, &of("aaaaaaaaaaa", "Low Tide", "Marlow Vane", 200.)), "itself");
        assert!(!same_song(&wanted, &of("bbbbbbbbbbb", "Low Tide", "Marlow Vane", 260.)), "another length");
        assert!(!same_song(&wanted, &of("bbbbbbbbbbb", "Low Tide (Live) (Cover)", "Marlow Vane", 200.)), "another performance");
        assert!(!same_song(&wanted, &of("bbbbbbbbbbb", "Low Tide", "Somebody Else", 200.)));
    }
    /// Against the live service: a video that is blocked in a country is called so.
    #[test]
    #[ignore]
    fn live_a_blocked_song() {
        let blocked = std::env::var("RILLUNE_BLOCKED").unwrap();
        let e = crate::source::ytm::stream(&blocked, crate::source::Quality::Medium, &|| false).err().unwrap().to_string();
        println!("{e}");
        assert!(gone(&e), "{e}");
    }
    #[test]
    fn a_recording_that_is_kept_from_the_listener_is_said_once() {
        let raw = "ERROR: [youtube] EDD-MnHrBAI: Video unavailable. This video is not available";
        assert!(gone(raw) && gone(GONE) && !gone("The service took too long to answer."));
        assert_eq!(explain(raw), GONE);
        assert_eq!(explain(&explain(raw)), GONE);
        let busy = explain("timed out");
        assert_eq!(explain(&busy), busy);
    }
    #[test]
    fn a_soundcloud_preview_is_not_a_song() {
        let of = |duration| preview(&Track { duration, ..Track::default() });
        assert!(of(30.) && of(29.99));
        assert!(!of(0.) && !of(28.) && !of(31.) && !of(205.2));
    }
    #[test]
    #[ignore = "reaches soundcloud.com"]
    fn live_soundcloud_songs_are_found_and_play_whole() {
        use rodio::Source;
        let tools = Tools::discover("", "");
        let dir = std::env::temp_dir().join(format!("rillune-sc-{}", std::process::id()));
        let mut wrong = Vec::new();
        for query in ["Kevin MacLeod Carefree", "Flume Never Be Like You", "Skrillex Bangarang", "Olafur Arnalds Near Light"] {
            let began = std::time::Instant::now();
            let found = search(&tools, query, "SoundCloud", &crate::work::Ticket::detached()).unwrap();
            println!("{query}: {} found in {:.1} s", found.len(), began.elapsed().as_secs_f32());
            for t in found.iter().take(3) {
                let began = std::time::Instant::now();
                let ready = match prepare(&tools, t, &dir, false, crate::source::Quality::Max, &|| false) {
                    Ok(r) => r,
                    Err(e) => {
                        wrong.push(format!("{} - {}: {e:#}", t.artist, t.title));
                        continue;
                    }
                };
                let took = began.elapsed().as_secs_f32();
                let path = match &ready.progress {
                    Some(p) => p.wait_for(u64::MAX, Duration::from_secs(60), || false).map(|_| p.done_path.clone()).unwrap(),
                    None => ready.path.clone(),
                };
                match rodio::Decoder::try_from(std::fs::File::open(&path).unwrap()) {
                    Ok(song) => {
                        let (rate, channels) = (song.sample_rate().get() as f64, song.channels().get() as f64);
                        let seconds = song.count() as f64 / rate / channels;
                        println!("  {} - {} [{}]: {} {} kbps, {seconds:.0} of {:.0} s, ready after {took:.1} s", t.artist, t.title, t.source, ready.track.codec, ready.track.bitrate, t.duration);
                        if (seconds - t.duration).abs() > 3. || seconds < 45. {
                            wrong.push(format!("{} - {}: {seconds:.0} s of {:.0}", t.artist, t.title, t.duration));
                        }
                    }
                    Err(e) => println!("  {} - {} [{}]: {} not for the built-in decoder ({e}), {:.0} s, ready after {took:.1} s", t.artist, t.title, t.source, ready.track.codec, t.duration),
                }
            }
        }
        std::fs::remove_dir_all(&dir).ok();
        assert!(wrong.is_empty(), "{}", wrong.join("
"));
    }
    #[test]
    fn a_link_from_elsewhere_is_not_mistaken_for_a_song() {
        assert!(
            track(
                &serde_json::json!({"id": "abc123", "url": "https://example.com/watch?v=abc123"}),
                "SoundCloud"
            )
            .is_none()
        );
    }
}
