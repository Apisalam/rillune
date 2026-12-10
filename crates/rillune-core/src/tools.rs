//! First-run tool setup: Rillune installs yt-dlp (and FFmpeg when missing) into
//! its own bin folder, verifying the published SHA-256 checksum before the file
//! is put in place. Behaviour follows Riff's `src/server/tools.js`.
use crate::{model::digest, process::CommandExt, provider::Tools};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::sleep,
    time::{Duration, Instant, UNIX_EPOCH},
};

/// What each tool is called on this platform. Only Windows carries the `.exe`;
/// a package manager on Linux or macOS installs the bare name onto PATH.
pub const YT_NAME: &str = if cfg!(windows) {
    "yt-dlp.exe"
} else {
    "yt-dlp"
};
pub const FF_NAME: &str = if cfg!(windows) {
    "ffmpeg.exe"
} else {
    "ffmpeg"
};
pub const FFPROBE_NAME: &str = if cfg!(windows) {
    "ffprobe.exe"
} else {
    "ffprobe"
};
pub const YT_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
pub const FF_BASE: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download";
pub const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Rillune/0.2";
pub const UPDATE_STAMP: &str = ".ytdlp-update-stamp";
const DAY_MS: u64 = 24 * 3600 * 1000;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Status {
    #[default]
    Idle,
    Downloading,
    Done,
    Error,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ToolState {
    #[default]
    Pending,
    Downloading,
    Ready,
    Failed,
}
#[derive(Clone, Default, Debug)]
pub struct Setup {
    pub status: Status,
    pub tool: String,
    pub percent: u8,
    pub error: String,
    pub ytdlp: bool,
    pub ffmpeg: bool,
}
impl Setup {
    pub fn ready(&self) -> bool {
        self.ytdlp && self.ffmpeg
    }
    pub fn state_for(&self, name: &str) -> ToolState {
        let present = if name == "yt-dlp" {
            self.ytdlp
        } else {
            self.ffmpeg
        };
        if present {
            return ToolState::Ready;
        }
        if self.status == Status::Error {
            return if self.tool == name {
                ToolState::Failed
            } else {
                ToolState::Pending
            };
        }
        if self.status == Status::Downloading && self.tool == name {
            ToolState::Downloading
        } else {
            ToolState::Pending
        }
    }
}
pub type Shared = Arc<Mutex<Setup>>;
pub fn shared() -> Shared {
    Arc::new(Mutex::new(Setup::default()))
}
fn note(state: &Shared, edit: impl FnOnce(&mut Setup)) {
    if let Ok(mut setup) = state.lock() {
        edit(&mut setup);
    }
}
/// Seed the progress state from what is already on disk.
pub fn fresh(state: &Shared, ytdlp: bool, ffmpeg: bool) -> Setup {
    let mut setup = Setup {
        status: Status::Idle,
        tool: String::new(),
        percent: 0,
        error: String::new(),
        ytdlp,
        ffmpeg,
    };
    if setup.ready() {
        setup.status = Status::Done;
    }
    *state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = setup.clone();
    setup
}
/// Start (or restart) a download round, as Riff's `/api/tools/install` does.
pub fn restart(state: &Shared, ytdlp: bool, ffmpeg: bool) {
    note(state, |setup| {
        setup.status = Status::Downloading;
        setup.tool.clear();
        setup.percent = 0;
        setup.error.clear();
        setup.ytdlp = ytdlp;
        setup.ffmpeg = ffmpeg;
    });
}
pub fn bin_dir() -> PathBuf {
    crate::store::data_dir().join("bin")
}
pub fn stamp_path() -> PathBuf {
    bin_dir().join(UPDATE_STAMP)
}
pub fn env_override(key: &str) -> Option<PathBuf> {
    let value = std::env::var_os(format!("RILLUNE_{key}"))?;
    if value.is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}
/// The release asset that runs here. yt-dlp publishes a standalone binary per
/// platform, and the names are not interchangeable: `yt-dlp.exe` is a Windows
/// program and `yt-dlp_linux` is the one for this machine.
pub fn yt_asset() -> &'static str {
    if cfg!(windows) {
        if cfg!(target_arch = "aarch64") {
            "yt-dlp_arm64.exe"
        } else if cfg!(target_pointer_width = "32") {
            "yt-dlp_x86.exe"
        } else {
            "yt-dlp.exe"
        }
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    }
}
/// FFmpeg builds come as a zip on Windows and as a compressed tarball on Linux,
/// and only the Windows archive carries a `bin` folder with an `.exe` inside.
/// For a Mac there is none: Rillune's app brings its own.
pub fn ffmpeg_asset() -> Option<&'static str> {
    Some(if cfg!(windows) {
        if cfg!(target_arch = "aarch64") {
            "ffmpeg-master-latest-winarm64-gpl.zip"
        } else {
            "ffmpeg-master-latest-win64-gpl.zip"
        }
    } else if cfg!(not(target_os = "linux")) {
        return None;
    } else if cfg!(target_arch = "aarch64") {
        "ffmpeg-master-latest-linuxarm64-gpl.tar.xz"
    } else {
        "ffmpeg-master-latest-linux64-gpl.tar.xz"
    })
}
/// An executable downloaded from a release is not executable on Unix until the
/// mode is set; Windows has no such bit.
pub fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    let _ = path;
}
pub fn expected_hash(sums: &str, file: &str) -> Option<String> {
    for line in sums.lines() {
        let line = line.trim();
        let Some((hash, name)) = line.split_once([' ', '\t']) else {
            continue;
        };
        let name = name.trim().trim_start_matches('*').trim();
        let name = name.strip_prefix("./").unwrap_or(name);
        if name.eq_ignore_ascii_case(file)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("Open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
pub fn verified(path: &Path, want: &str) -> Result<()> {
    anyhow::ensure!(want.len() == 64, "No checksum published for this file");
    let got = sha256_file(path)?;
    anyhow::ensure!(
        got.eq_ignore_ascii_case(want),
        "Checksum mismatch. Expected {want}, received {got}."
    );
    Ok(())
}
fn client() -> Result<reqwest::blocking::Client> {
    Ok(crate::source::http::builder()
        .user_agent(AGENT)
        .timeout(Duration::from_secs(90))
        .build()?)
}
pub fn get_text(url: &str) -> Result<String> {
    let response = client()?
        .get(url)
        .send()
        .with_context(|| format!("Request {url}"))?;
    anyhow::ensure!(
        response.status().is_success(),
        "HTTP {} for {url}",
        response.status()
    );
    let text = response.text()?;
    anyhow::ensure!(text.len() <= 512 * 1024, "Checksum list is too large");
    Ok(text)
}
pub fn download(url: &str, dest: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let mut last: Option<anyhow::Error> = None;
    for attempt in 0..5 {
        let mut done = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        let request = client()?.get(url);
        let request = if done > 0 {
            request.header("Range", format!("bytes={done}-"))
        } else {
            request
        };
        match request.send() {
            Ok(response) => {
                let partial = response.status().as_u16() == 206;
                if !(response.status().is_success() || partial) {
                    last = Some(anyhow::anyhow!("HTTP {} for {url}", response.status()));
                } else {
                    if !partial && done > 0 {
                        done = 0;
                        let _ = std::fs::remove_file(dest);
                    }
                    let total = response.content_length().map(|n| n + done).unwrap_or(0);
                    let saved = copy_body(response, dest, partial, done, total, progress);
                    match saved {
                        Ok(()) => return Ok(()),
                        Err(error) => last = Some(error),
                    }
                }
            }
            Err(error) => last = Some(error.into()),
        }
        sleep(Duration::from_millis(1200 * (attempt + 1) as u64));
    }
    match curl(url, dest, progress) {
        Ok(()) => Ok(()),
        Err(_) => Err(last.unwrap_or_else(|| anyhow::anyhow!("Download failed: {url}"))),
    }
}
fn copy_body(
    mut body: reqwest::blocking::Response,
    dest: &Path,
    append: bool,
    mut done: u64,
    total: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    let mut file = options
        .open(dest)
        .with_context(|| format!("Write {}", dest.display()))?;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = body.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        done += read as u64;
        if total > 0 {
            progress(done.min(total), total);
        }
    }
    file.flush()?;
    anyhow::ensure!(
        total == 0 || done >= total,
        "Download ended early after {done} of {total} bytes"
    );
    Ok(())
}
fn hide(command: &mut Command) -> &mut Command {
    command.without_console().stdin(Stdio::null())
}
fn curl(url: &str, dest: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let before = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    let mut command = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    command
        .args([
            "-L",
            "--fail",
            "--retry",
            "5",
            "--retry-delay",
            "2",
            "-C",
            "-",
            "-A",
            AGENT,
            "-o",
        ])
        .arg(dest)
        .arg(url);
    let status = hide(&mut command)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?
        .wait()?;
    let after = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    anyhow::ensure!(status.success() && after > 0, "curl could not fetch {url}");
    progress(after, after.max(before));
    Ok(())
}
fn clip(stream: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    stream.take(32 * 1024).read_to_end(&mut bytes)?;
    Ok(bytes)
}
/// Runs a tool to completion and returns its standard output. Failure text comes
/// from whichever stream carried it, so a failed `yt-dlp -U` still explains why.
pub fn wait(program: &Path, arguments: &[&str], seconds: u64) -> Result<String> {
    let mut command = Command::new(program);
    command.args(arguments);
    let mut child: Child = hide(&mut command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Start {}", program.display()))?;
    let written = child.stdout.take().context("Missing tool output")?;
    let errors = child.stderr.take().context("Missing tool errors")?;
    let output = std::thread::spawn(move || clip(written));
    let trouble = std::thread::spawn(move || clip(errors));
    let text = |reader: std::thread::Result<Result<Vec<u8>>>| {
        String::from_utf8_lossy(&reader.ok().and_then(|value| value.ok()).unwrap_or_default())
            .into_owned()
    };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = text(output.join());
                let logs = text(trouble.join());
                let detail = logs
                    .lines()
                    .chain(out.lines())
                    .rfind(|line| !line.trim().is_empty())
                    .unwrap_or("");
                anyhow::ensure!(
                    status.success(),
                    "{}",
                    if detail.is_empty() {
                        format!("{} exited with {}", program.display(), status)
                    } else {
                        detail.to_owned()
                    }
                );
                return Ok(if out.trim().is_empty() { logs } else { out });
            }
            Ok(None) => {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = output.join();
                    let _ = trouble.join();
                    anyhow::bail!("{} timed out", program.display());
                }
                sleep(Duration::from_millis(50));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = output.join();
                let _ = trouble.join();
                return Err(error.into());
            }
        }
    }
}
pub fn winget_install(package: &str) -> bool {
    let candidates = [
        PathBuf::from("winget.exe"),
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join(r"Microsoft\WinGet\Links\winget.exe"))
            .unwrap_or_default(),
    ];
    for program in candidates.iter().filter(|p| p != &&PathBuf::from("")) {
        if wait(
            program,
            &[
                "install",
                "--id",
                package,
                "-e",
                "--accept-source-agreements",
                "--accept-package-agreements",
                "--silent",
                "--disable-interactivity",
            ],
            180,
        )
        .is_ok()
        {
            return true;
        }
    }
    false
}
fn safe_move(from: &Path, to: &Path) -> Result<()> {
    let mut last: Option<std::io::Error> = None;
    for attempt in 0..3 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last = Some(error);
                if std::fs::copy(from, to).is_ok() {
                    let _ = std::fs::remove_file(from);
                    return Ok(());
                }
                sleep(Duration::from_millis(500 * (attempt + 1) as u64));
            }
        }
    }
    Err(anyhow::Error::new(
        last.unwrap_or_else(|| std::io::Error::other("Move failed")),
    ))
}
pub fn install_yt_dlp(progress: &mut dyn FnMut(u8)) -> Result<PathBuf> {
    let asset = yt_asset();
    let sums = get_text(&format!("{YT_BASE}/SHA2-256SUMS"))?;
    let want = expected_hash(&sums, asset)
        .with_context(|| format!("No checksum published for {asset}"))?;
    let directory = bin_dir();
    std::fs::create_dir_all(&directory)?;
    let target = directory.join(YT_NAME);
    let temporary = directory.join(format!("{}.download", asset));
    let url = format!("{YT_BASE}/{asset}");
    let send = |done: u64, total: u64| {
        // The guard above is the check; clippy would rather see checked_div, and
        // a division by a size that is already known to be positive is clearer
        // here than an unwrap on an Option.
        #[allow(clippy::manual_checked_ops)]
        if total > 0 {
            progress(((done * 100) / total).min(99) as u8);
        }
    };
    if let Err(error) = download(&url, &temporary, &mut { send }) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = verified(&temporary, &want) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    safe_move(&temporary, &target)?;
    make_executable(&target);
    progress(100);
    Ok(target)
}
fn find_file(directory: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    if depth > 4 {
        return None;
    }
    let entries = std::fs::read_dir(directory).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(hit) = find_file(&path, name, depth + 1) {
                return Some(hit);
            }
        } else if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
        {
            return Some(path);
        }
    }
    None
}
/// The programs that may unpack an archive here, the likeliest first.
fn unpackers() -> Vec<PathBuf> {
    if cfg!(windows) {
        let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        vec![system.join(r"System32\tar.exe"), "tar.exe".into()]
    } else {
        ["/usr/bin/tar", "/bin/tar", "/usr/bin/bsdtar", "tar"].map(PathBuf::from).to_vec()
    }
}
pub fn extract(archive: &Path, work: &Path) -> Result<()> {
    std::fs::create_dir_all(work)?;
    let mut last = anyhow::anyhow!("There is no program here that unpacks archives (tar).");
    for tar in unpackers() {
        if tar.is_absolute() && !tar.is_file() {
            continue;
        }
        match wait(&tar, &["-xf", &archive.to_string_lossy(), "-C", &work.to_string_lossy()], 240) {
            Ok(_) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(last)
}
fn percent_of(done: u64, total: u64) -> u8 {
    // As above: the guard is the check.
    #[allow(clippy::manual_checked_ops)]
    if total > 0 {
        ((done * 100) / total).min(99) as u8
    } else {
        0
    }
}
/// A Mac's FFmpeg: the builds yt-dlp's project makes are for Windows and Linux only, so for a
/// Mac they come from Martin Riedl's builds, for Apple's own chips and for Intel, each with a
/// checksum beside it. The app brings its own; this is for when it is not there.
const MAC_FF_BASE: &str = "https://ffmpeg.martin-riedl.de/redirect/latest/macos";

fn install_mac_ffmpeg(progress: &mut dyn FnMut(u8)) -> Result<()> {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };
    let directory = bin_dir();
    std::fs::create_dir_all(&directory)?;
    for (n, name) in [FF_NAME, FFPROBE_NAME].into_iter().enumerate() {
        // The address of the latest is a redirect to one of a version, whose checksum sits beside it.
        let found = client()?.head(format!("{MAC_FF_BASE}/{arch}/release/{name}.zip")).send()?.error_for_status()?;
        let at = found.url().clone();
        anyhow::ensure!(at.scheme() == "https" && at.host_str() == Some("ffmpeg.martin-riedl.de"), "FFmpeg was offered from somewhere else: {at}");
        let want = expected_hash(&get_text(&format!("{at}.sha256"))?, &format!("{name}.zip")).with_context(|| format!("No checksum published for {name}"))?;
        let archive = std::env::temp_dir().join(format!("rillune-mac-{name}-{}.zip", std::process::id()));
        let work = std::env::temp_dir().join(format!("rillune-mac-{name}-{}", std::process::id()));
        let result = (|| -> Result<()> {
            download(at.as_str(), &archive, &mut |done, total| progress((n as u8) * 50 + percent_of(done, total) / 2))?;
            verified(&archive, &want)?;
            extract(&archive, &work)?;
            let source = find_file(&work, name, 0).with_context(|| format!("{name} was not inside the archive"))?;
            let target = directory.join(name);
            std::fs::copy(&source, &target).with_context(|| format!("Install {name}"))?;
            make_executable(&target);
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&work);
        let _ = std::fs::remove_file(&archive);
        result?;
    }
    progress(100);
    Ok(())
}

pub fn install_ffmpeg(progress: &mut dyn FnMut(u8)) -> Result<()> {
    if cfg!(target_os = "macos") {
        return install_mac_ffmpeg(progress);
    }
    let asset = ffmpeg_asset().context("FFmpeg cannot be fetched for this system. Choose a copy of your own in Settings.")?;
    let sums = get_text(&format!("{FF_BASE}/checksums.sha256"))?;
    let want = expected_hash(&sums, asset)
        .with_context(|| format!("No checksum published for {asset}"))?;
    let tag = digest(format!("{asset}{}", std::process::id()).as_bytes());
    let archive = std::env::temp_dir().join(format!("rillune-{asset}"));
    let work = std::env::temp_dir().join(format!("rillune-ffmpeg-{}", &tag[..12]));
    let result = (|progress: &mut dyn FnMut(u8)| -> Result<()> {
        download(
            &format!("{FF_BASE}/{asset}"),
            &archive,
            &mut |done, total| progress(percent_of(done, total)),
        )?;
        verified(&archive, &want)?;
        progress(99);
        extract(&archive, &work)?;
        let directory = bin_dir();
        std::fs::create_dir_all(&directory)?;
        for name in [FF_NAME, FFPROBE_NAME] {
            let source = find_file(&work, name, 0)
                .with_context(|| format!("{name} was not inside the archive"))?;
            let target = directory.join(name);
            std::fs::copy(&source, &target).with_context(|| format!("Install {name}"))?;
            make_executable(&target);
        }
        Ok(())
    })(progress);
    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::remove_file(&archive);
    if result.is_ok() {
        progress(100);
    }
    result
}
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|t| t.as_millis() as u64)
        .unwrap_or_default()
}
pub fn update_due(stamp: u64, now: u64) -> bool {
    now.saturating_sub(stamp) >= DAY_MS
}
pub fn managed(tools: &Tools) -> bool {
    tools.yt_dlp.parent() == Some(bin_dir().as_path()) && tools.yt_dlp.is_file()
}
pub fn update_if_managed(tools: &Tools) -> bool {
    if !managed(tools) {
        return false;
    }
    let stamp = std::fs::read_to_string(stamp_path())
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let now = now_ms();
    if !update_due(stamp, now) {
        return false;
    }
    if wait(&tools.yt_dlp, &["-U"], 120).is_err() {
        return false;
    }
    if !tools.yt_dlp.is_file() {
        let _ = install_yt_dlp(&mut |_| {});
    }
    let _ = std::fs::write(stamp_path(), now_ms().to_string());
    true
}
/// Mirrors Riff's `ensureTools`: install what is missing, verify checksums,
/// fall back to WinGet on Windows, and keep the shared progress state updated.
pub fn ensure(state: &Shared, tools: &Tools) -> Result<()> {
    std::fs::create_dir_all(bin_dir())?;
    let (mut ytdlp, mut ffmpeg) = (tools.yt_dlp.is_file(), tools.ffmpeg.is_file());
    note(state, |setup| {
        if setup.status == Status::Downloading {
            return;
        }
        setup.status = Status::Downloading;
        setup.error = String::new();
        setup.percent = 0;
        setup.ytdlp = ytdlp;
        setup.ffmpeg = ffmpeg;
    });
    if state
        .lock()
        .is_ok_and(|setup| setup.status != Status::Downloading)
    {
        return Ok(());
    }
    let result = (|| -> Result<()> {
        if !ytdlp {
            note(state, |setup| {
                setup.tool = "yt-dlp".into();
                setup.percent = 0;
            });
            let installed = install_yt_dlp(&mut |percent| {
                note(state, |setup| setup.percent = percent);
            });
            if let Err(error) = installed
                && !winget_install("yt-dlp.yt-dlp")
            {
                return Err(error);
            }
            ytdlp = Tools::discover("", "").yt_dlp.is_file();
            if !ytdlp {
                anyhow::bail!("yt-dlp could not be installed.");
            }
        }
        if !ffmpeg {
            note(state, |setup| {
                setup.tool = "ffmpeg".into();
                setup.percent = 0;
            });
            let installed = install_ffmpeg(&mut |percent| {
                note(state, |setup| setup.percent = percent);
            });
            if let Err(error) = installed
                && !winget_install("Gyan.FFmpeg")
            {
                return Err(error);
            }
            ffmpeg = Tools::discover("", "").ffmpeg.is_file();
            if !ffmpeg {
                anyhow::bail!("FFmpeg could not be installed.");
            }
        }
        Ok(())
    })();
    note(state, |setup| {
        setup.ytdlp = ytdlp;
        setup.ffmpeg = ffmpeg;
        setup.percent = if result.is_ok() { 100 } else { setup.percent };
        setup.status = if result.is_ok() {
            Status::Done
        } else {
            Status::Error
        };
        setup.error = result
            .as_ref()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        setup.tool = if result.is_ok() {
            String::new()
        } else {
            setup.tool.clone()
        };
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksum_lists_resolve_pinned_assets() {
        let sums = "b5b9dd  ./yt-dlp.exe\n\
                    aaaabbbbccccddddeeeeffff0000111122223333444455556666777788889999 *yt-dlp.exe\n\
                    ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00 dist/yt-dlp\n";
        assert_eq!(
            expected_hash(sums, "yt-dlp.exe").unwrap(),
            "aaaabbbbccccddddeeeeffff0000111122223333444455556666777788889999"
        );
        assert_eq!(expected_hash(sums, "yt-dlp"), None);
        assert_eq!(expected_hash("garbage line", "yt-dlp.exe"), None);
        assert_eq!(
            expected_hash(sums, "dist/yt-dlp").as_deref(),
            Some("ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00ff00"),
            "names are matched exactly, like Riff's sums parser"
        );
        assert!(!expected_hash(sums, "yt-dlp.exe").unwrap().contains(' '));
        assert_eq!(expected_hash(sums, "yt-dlp.exe").unwrap().len(), 64);
    }
    #[test]
    fn the_release_names_are_the_ones_this_platform_publishes() {
        // Trimmed copies of the sums files the installers fetch. A name this
        // platform made up, or a Windows asset asked for on Linux, fails here
        // rather than halfway through a download.
        let yt_sums = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *yt-dlp_linux\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *yt-dlp_linux_aarch64\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *yt-dlp_macos\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *yt-dlp.exe\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *yt-dlp_arm64.exe";
        let ff_sums = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *ffmpeg-master-latest-linux64-gpl.tar.xz\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *ffmpeg-master-latest-linuxarm64-gpl.tar.xz\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *ffmpeg-master-latest-win64-gpl.zip\n\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *ffmpeg-master-latest-winarm64-gpl.zip";
        let yt = yt_asset();
        let ffmpeg = ffmpeg_asset();
        assert!(
            expected_hash(yt_sums, yt).is_some(),
            "{yt} is not a published yt-dlp release for this platform"
        );
        assert_eq!(ffmpeg.is_none(), !cfg!(any(windows, target_os = "linux")), "a Mac brings its own");
        assert!(
            ffmpeg.is_none_or(|f| expected_hash(ff_sums, f).is_some()),
            "{ffmpeg:?} is not a published FFmpeg build for this platform"
        );
        if cfg!(windows) {
            assert_eq!(
                (YT_NAME, FF_NAME, FFPROBE_NAME),
                ("yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe")
            );
        } else {
            assert_eq!(
                (YT_NAME, FF_NAME, FFPROBE_NAME),
                ("yt-dlp", "ffmpeg", "ffprobe")
            );
        }
    }
    #[test]
    fn a_verified_file_reports_mismatches() {
        let tag = digest(format!("{:?}", std::time::SystemTime::now()).as_bytes());
        let path = std::env::temp_dir().join(format!("rillune-sum-{tag}.bin"));
        std::fs::write(&path, b"rillune checksum probe").unwrap();
        let want = sha256_file(&path).unwrap();
        verified(&path, &want).unwrap();
        let error = verified(&path, &"0".repeat(64)).unwrap_err().to_string();
        assert!(error.starts_with("Checksum mismatch"), "{error}");
        assert!(verified(&path, "short").is_err());
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn managed_updates_wait_a_day() {
        let now = 1_750_000_000_000;
        assert!(!update_due(now, now));
        assert!(!update_due(now, now + DAY_MS - 1));
        assert!(update_due(now, now + DAY_MS));
        assert!(update_due(0, now), "a missing stamp updates immediately");
    }
    #[test]
    fn download_progress_marks_the_active_tool() {
        let state = shared();
        note(&state, |setup| {
            setup.status = Status::Downloading;
            setup.tool = "yt-dlp".into();
            setup.percent = 42;
        });
        let setup = state.lock().unwrap().clone();
        assert_eq!(setup.state_for("yt-dlp"), ToolState::Downloading);
        assert_eq!(setup.state_for("ffmpeg"), ToolState::Pending);
        assert_eq!(setup.percent, 42);
        note(&state, |setup| {
            setup.status = Status::Error;
            setup.error = "yt-dlp checksum mismatch".into();
        });
        let setup = state.lock().unwrap().clone();
        assert_eq!(setup.state_for("yt-dlp"), ToolState::Failed);
        assert_eq!(setup.state_for("ffmpeg"), ToolState::Pending);
        assert!(!setup.ready());
        note(&state, |setup| {
            setup.ytdlp = true;
            setup.ffmpeg = true;
            setup.status = Status::Done;
        });
        let setup = state.lock().unwrap().clone();
        assert!(setup.ready());
        assert_eq!(setup.state_for("ffmpeg"), ToolState::Ready);
    }
    #[test]
    fn installed_tools_resolve_from_the_bin_folder() {
        let tag = digest(format!("{:?}", std::time::SystemTime::now()).as_bytes());
        let bin = std::env::temp_dir().join(format!("rillune-bin-{tag}"));
        std::fs::create_dir_all(&bin).unwrap();
        for name in [YT_NAME, FF_NAME] {
            std::fs::write(bin.join(name), b"stub").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
        let tools = Tools::discover_in("", "", &bin);
        assert_eq!(tools.yt_dlp, bin.join(YT_NAME));
        assert_eq!(tools.ffmpeg, bin.join(FF_NAME));
        assert!(tools.available());
        std::fs::remove_file(bin.join(YT_NAME)).unwrap();
        let tools = Tools::discover_in("", "", &bin);
        assert_ne!(
            tools.yt_dlp,
            bin.join(YT_NAME),
            "a deleted tool is never reported as the removed file"
        );
        let custom = bin.join(FF_NAME);
        let tools = Tools::discover_in("", custom.to_str().unwrap(), &bin);
        assert_eq!(tools.ffmpeg, custom);
        std::fs::remove_dir_all(&bin).ok();
    }
    #[test]
    fn the_download_survives_a_partial_file() {
        let tag = digest(format!("{:?}", std::time::SystemTime::now()).as_bytes());
        let path = std::env::temp_dir().join(format!("rillune-dl-{tag}.bin"));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, b"partial-").unwrap();
        let mut seen = Vec::new();
        let send = |done: u64, total: u64| seen.push((done, total));
        let error = download("http://127.0.0.1:9/missing-file", &path, &mut { send })
            .unwrap_err()
            .to_string();
        assert!(error.contains("127.0.0.1:9"), "{error}");
        assert!(seen.is_empty(), "an unreachable host reports no progress");
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            Some(&b"partial-"[..]),
            "a failed download keeps the partial file so the next attempt can resume"
        );
        let _ = std::fs::remove_file(&path);
    }
}
