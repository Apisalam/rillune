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
    sync::atomic::{AtomicU32, Ordering},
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
            if let Ok(ready) = ytm::stream(&other.source_id, quality, canceled).and_then(|s| take(t.clone(), s, file, canceled)) {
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
        "Nothing answered on the internet. Check the connection and try again."
    } else if lower.contains("requested formats are not available")
        || lower.contains("no video formats")
    {
        "No playable audio was offered for this recording."
    } else {
        return raw.to_owned();
    };
    if raw.starts_with(friendly) { raw.to_owned() } else { format!("{friendly} ({raw})") }
}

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
pub fn run(
    tool: &Path,
    args: &[OsString],
    limit: usize,
    seconds: u64,
    canceled: impl Fn() -> bool,
) -> Result<Vec<u8>> {
    let mut child = Command::new(tool)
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
    let read = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr
            .take(32 * 1024)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let start = Instant::now();
    let result = loop {
        if canceled() || start.elapsed() > Duration::from_secs(seconds) {
            let _ = child.kill();
            let _ = child.wait();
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
                let _ = child.kill();
                let _ = child.wait();
                break Err(error.into());
            }
        }
    };
    let bytes = read
        .join()
        .map_err(|_| anyhow::anyhow!("Tool output reader ended"))??;
    let errors = errors
        .join()
        .map_err(|_| anyhow::anyhow!("Tool error reader ended"))??;
    let status = result?;
    anyhow::ensure!(
        bytes.len() <= limit,
        "Music source response exceeded its limit"
    );
    anyhow::ensure!(
        status.success(),
        "{}",
        String::from_utf8_lossy(&errors)
            .lines()
            .rfind(|s| s.contains("ERROR"))
            .unwrap_or("Music source could not load this recording")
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
    if parsed.scheme() != "https"
        || (source == "SoundCloud" && !parsed.host_str()?.ends_with("soundcloud.com"))
        || (is_youtube(source) && !parsed.host_str()?.ends_with("youtube.com"))
    {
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
        location,
        thumbnail,
        duration: v["duration"].as_f64().unwrap_or_default(),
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
    if source == crate::source::tidal::SOURCE {
        let account = crate::source::tidal::fresh(&crate::store::data_dir())?;
        return crate::source::tidal::search(&account, &query);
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
    let s = ytm::stream(&video, quality, canceled)?;
    take(info, s, file, canceled)
}
/// The song under a stream that answered.
fn take(mut info: Track, s: crate::source::Stream, file: &Path, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    let progress = crate::stream::fetch(&s, file);
    info.codec = s.codec();
    info.bitrate = (s.bitrate + 500) / 1000;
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
    let progress = crate::stream::fetch(s, file);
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

/// A TIDAL song, from the listener's own subscription, held in memory only.
/// What TIDAL gives for one song: its manifest, the addresses of its pieces, how it sounds,
/// and whether it is FLAC.
struct TidalParts {
    m: crate::source::tidal::Manifest,
    urls: Vec<String>,
    sound: crate::source::tidal::Sound,
    flac: bool,
}
fn tidal_parts(t: &Track, quality: crate::source::Quality, preview: bool) -> Result<TidalParts> {
    use crate::source::tidal;
    let account = tidal::fresh(&crate::store::data_dir())?;
    // The listener's own plan decides; Max asks for the highest it has.
    let m = tidal::manifest(&account, &t.source_id, quality, preview)?;
    let mpd = if m.mpd.is_empty() { crate::source::http::client().get(&m.uri).send()?.error_for_status()?.text()? } else { m.mpd.clone() };
    let base = if m.mpd.is_empty() { m.uri.rsplit_once('/').map_or("", |(b, _)| b) } else { "" };
    let urls = tidal::segments(&mpd, base)?;
    let sound = tidal::sound_of(&mpd);
    let flac = mpd.contains("codecs=\"flac\"");
    Ok(TidalParts { m, urls, sound, flac })
}

/// A TIDAL song kept on this device, as TIDAL's approval allows a subscriber: whole, in the
/// quality of the listener's plan, written into `dir` as it comes, with its playback session
/// sent along as TIDAL's own Player does. A preview is never kept: a listener without a plan,
/// or an app TIDAL gives only previews, keeps nothing. What it is, and how it is coming.
pub fn keep_tidal(t: &Track, dir: &Path, quality: crate::source::Quality) -> Result<(Track, std::sync::Arc<crate::stream::Progress>)> {
    let p = tidal_parts(t, quality, true)?;
    anyhow::ensure!(p.m.preview.is_none(), crate::source::tidal::NOT_KEPT);
    let name: String = t.source_id.chars().filter(char::is_ascii_alphanumeric).collect();
    let file = dir.join(format!("tidal-{name}.{}", if p.flac { "flac" } else { "m4a" }));
    let progress = crate::stream::fetch_segments_with(&p.urls, &file, p.flac.then_some(crate::source::tidal::flac_of_piece as crate::stream::Unwrap), Some(p.m.session.clone()));
    let codec = if p.flac { "FLAC" } else { "AAC" };
    let track = Track { codec: codec.into(), sample_rate: p.sound.sample_rate, bit_depth: p.sound.bit_depth, bitrate: p.sound.kbps, quality: String::new(), ..t.clone() };
    Ok((track, progress))
}

fn tidal(t: &Track, quality: crate::source::Quality, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    use crate::source::tidal;
    // A preview only for a song asked for from TIDAL itself, never in place of one from elsewhere.
    let TidalParts { m, urls, sound, flac } = tidal_parts(t, quality, !SWAPPING.with(std::cell::Cell::get))?;
    let progress = crate::stream::fetch_segments_in_memory(&urls, flac.then_some(tidal::flac_of_piece as crate::stream::Unwrap), Some(m.session.clone()));
    // A little of it before the player begins, as with every stream.
    if let Err(e) = progress.wait_for(64 * 1024, Duration::from_secs(30), canceled) {
        progress.abandon();
        return Err(e);
    }
    let codec = if flac { "FLAC" } else { "AAC" };
    let mut track = Track { codec: codec.into(), sample_rate: sound.sample_rate, bit_depth: sound.bit_depth, bitrate: sound.kbps, ..t.clone() };
    // What it is, for its play log once it sounds: the item and quality actually played.
    let played = crate::source::tidal_log::Played {
        session: m.session.clone(),
        product: t.source_id.clone(),
        quality: crate::source::tidal_log::quality_of(codec, u32::from(sound.bit_depth), sound.kbps),
        presentation: if m.preview.is_some() { "PREVIEW" } else { "FULL" },
    };
    crate::source::tidal_log::prepared(&t.id, played);
    if m.preview.is_some() {
        // Said where it plays, and as long as it is.
        track.quality = "PREVIEW".into();
        if sound.seconds > 0. {
            track.duration = sound.seconds;
        }
    }
    Ok(Ready { track, path: PathBuf::new(), progress: Some(progress), mime: if flac { "audio/flac" } else { "audio/mp4" }.into(), stream: None })
}

/// A song that comes in pieces, which are joined. It plays once they are all here, a
/// second or two later: how long it is, is not known before.
fn joined(t: &Track, file: &Path, quality: crate::source::Quality, canceled: &dyn Fn() -> bool) -> Result<Ready> {
    let p = crate::source::soundcloud::stream(t, quality, canceled)?;
    let progress = crate::stream::fetch_segments(&p.urls, file);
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
    let tagged = lofty::probe::Probe::open(file)
        .ok()
        .and_then(|p| p.guess_file_type().ok())
        .and_then(|p| p.read().ok());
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
        // One kept from TIDAL plays as its approval allows.
        crate::source::tidal_kept::before_playing(t)?;
        return Ok(Ready::file(t.clone(), PathBuf::from(&t.location)));
    }
    // TIDAL's songs are played from memory and never cached, kept or found elsewhere.
    if crate::source::tidal::is_tidal(t) {
        anyhow::ensure!(!offline, "TIDAL plays online. A song you keep plays offline too.");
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
        .send()?
        .error_for_status()?;
    let mut body = String::new();
    response
        .take(3 * 1024 * 1024 + 1)
        .read_to_string(&mut body)?;
    anyhow::ensure!(
        body.len() <= 3 * 1024 * 1024 && !ticket.canceled(),
        "Playlist canceled or too large"
    );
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
                duration: v["duration"].as_f64().unwrap_or_default() / 1000.,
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
