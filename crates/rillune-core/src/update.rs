//! Updates from GitHub Releases.
//!
//! Rillune looks at the latest release of its public repository, compares the
//! release's tag with its own version and, on Windows, downloads the installer the
//! release carries, checks it against the SHA-256 published beside it and runs it
//! quietly: the installer closes Rillune, replaces it and starts it again. On other
//! systems the release page is opened instead, since a package manager or the
//! install script owns the files there.
//!
//! Nothing is sent but the request itself: no identifier, no library details.

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The public repository releases are published to.
pub const REPO: &str = "Apisalam/rillune";
/// How long between two automatic looks.
pub const EVERY: Duration = Duration::from_secs(12 * 60 * 60);
/// No installer is larger than this; anything bigger is refused.
const MOST: u64 = 200 * 1024 * 1024;

/// A file a release carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// The latest release, when it is newer than this Rillune.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// The version, without the leading `v` of the tag.
    pub version: String,
    /// The release notes, as written on GitHub.
    pub notes: String,
    /// The release's page, for systems where Rillune does not install itself.
    pub page: String,
    /// The file to install on this kind of machine, when the release has one.
    pub installer: Option<Asset>,
    /// The installer's SHA-256, published as `<installer>.sha256`.
    pub checksum: Option<Asset>,
}

/// This Rillune's version.
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// A version as numbers: `v1.2.10` is `[1, 2, 10]`. Anything after a `-` or `+`
/// (a pre-release or build tag) is left out.
fn numbers(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Whether `candidate` is a later version than `running`.
pub fn newer(candidate: &str, running: &str) -> bool {
    let (mut a, mut b) = (numbers(candidate), numbers(running));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a > b
}

fn client(timeout: Duration) -> Result<reqwest::blocking::Client> {
    crate::source::http::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(timeout)
        .user_agent(concat!("Rillune/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("could not start the update check")
}

/// Whether a release's file is the one to install here: the installer on Windows,
/// the app package on a phone.
fn wanted(name: &str, phone: bool) -> bool {
    let name = name.to_ascii_lowercase();
    if phone { name.ends_with(".apk") } else { name.ends_with(".exe") && name.contains("setup") }
}

/// Read GitHub's description of a release.
fn parse(release: &serde_json::Value) -> Option<Release> {
    if release["draft"].as_bool() == Some(true) || release["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let tag = release["tag_name"].as_str()?;
    let assets: Vec<Asset> = release["assets"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Asset {
                        name: a["name"].as_str()?.to_string(),
                        url: a["browser_download_url"].as_str()?.to_string(),
                        size: a["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let installer = assets.iter().find(|a| wanted(&a.name, cfg!(target_os = "android"))).cloned();
    let checksum = installer.as_ref().and_then(|i| {
        let wanted = format!("{}.sha256", i.name).to_ascii_lowercase();
        assets.iter().find(|a| a.name.to_ascii_lowercase() == wanted).cloned()
    });
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        notes: release["body"].as_str().unwrap_or("").trim().to_string(),
        page: release["html_url"].as_str().unwrap_or("").to_string(),
        installer,
        checksum,
    })
}

/// The latest release, if it is newer than `running`. `Ok(None)` means up to date
/// (or no release published yet).
pub fn latest_after(running: &str) -> Result<Option<Release>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let response = client(Duration::from_secs(15))?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .context("could not reach GitHub")?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        bail!("GitHub answered {}", response.status());
    }
    let release: serde_json::Value = response.json().context("GitHub's answer was not readable")?;
    Ok(parse(&release).filter(|r| newer(&r.version, running)))
}

/// The latest release, if it is newer than this Rillune.
pub fn latest() -> Result<Option<Release>> {
    latest_after(current())
}

/// The hex SHA-256 in a `.sha256` file: the first word, as `sha256sum` writes it.
fn expected_hash(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?.to_ascii_lowercase();
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
}

/// Download the release's installer into `dir`, check its size and SHA-256, and
/// return where it is. `progress` hears the bytes so far and the total.
pub fn download(release: &Release, dir: &Path, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    let installer = release.installer.as_ref().context("this release has nothing to install here")?;
    let checksum = release
        .checksum
        .as_ref()
        .context("this release has no checksum for its installer, so it is not installed")?;
    if installer.size > MOST {
        bail!("the installer is larger than expected");
    }
    let http = client(Duration::from_secs(15 * 60))?;
    let hash_text = http
        .get(&checksum.url)
        .send()
        .and_then(|r| r.error_for_status())
        .context("could not download the checksum")?
        .text()
        .context("could not read the checksum")?;
    let expected = expected_hash(&hash_text).context("the checksum file is not a SHA-256")?;

    std::fs::create_dir_all(dir)?;
    // Only the file name GitHub gives, never a path, so it lands in `dir`.
    let name = Path::new(&installer.name)
        .file_name()
        .context("the installer has no file name")?
        .to_owned();
    let path = dir.join(&name);
    let part = dir.join(format!("{}.part", name.to_string_lossy()));
    let mut response = http
        .get(&installer.url)
        .send()
        .and_then(|r| r.error_for_status())
        .context("could not download the update")?;
    let total = response.content_length().unwrap_or(installer.size);
    let mut file = std::fs::File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let read = response.read(&mut buffer).context("the download broke off")?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > MOST {
            bail!("the installer is larger than expected");
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])?;
        progress(done, total);
    }
    file.flush()?;
    drop(file);
    let hash = format!("{:x}", hasher.finalize());
    if (installer.size > 0 && done != installer.size) || hash != expected {
        let _ = std::fs::remove_file(&part);
        bail!("the downloaded update did not match its checksum, so it was thrown away");
    }
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// Start a downloaded installer quietly. It closes Rillune, installs over it and
/// starts the new version, so the caller should quit straight after.
pub fn install(installer: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new(installer)
            .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/UPDATE=1"])
            .spawn()
            .context("could not start the installer")?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = installer;
        bail!("updates install themselves on Windows only")
    }
}

/// Where downloaded installers wait.
pub fn download_dir() -> PathBuf {
    std::env::temp_dir().join("rillune-update")
}

/// Whether an automatic look is due, given the Unix second of the last one.
pub fn due(last_checked: i64, now: i64) -> bool {
    now.saturating_sub(last_checked) >= EVERY.as_secs() as i64 || now < last_checked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("0.3.0", "0.2.0"));
        assert!(newer("v0.2.10", "0.2.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("v0.2.0", "0.2"));
        assert!(!newer("0.1.9", "0.2.0"));
        assert!(!newer("0.3.0-beta", "0.3.0"));
    }

    #[test]
    fn a_release_finds_its_installer_and_checksum() {
        let json = serde_json::json!({
            "tag_name": "v0.3.0",
            "body": "Faster.",
            "html_url": "https://github.com/Apisalam/rillune/releases/tag/v0.3.0",
            "assets": [
                { "name": "rillune_0.3.0_amd64.deb", "browser_download_url": "https://x/deb", "size": 10 },
                { "name": "Rillune Setup 0.3.0.exe", "browser_download_url": "https://x/exe", "size": 20 },
                { "name": "Rillune Setup 0.3.0.exe.sha256", "browser_download_url": "https://x/sha", "size": 90 },
            ]
        });
        let release = parse(&json).unwrap();
        assert_eq!(release.version, "0.3.0");
        assert_eq!(release.installer.unwrap().url, "https://x/exe");
        assert_eq!(release.checksum.unwrap().url, "https://x/sha");
    }

    #[test]
    fn each_kind_of_machine_takes_its_own_file() {
        for (name, phone, desktop) in [
            ("Rillune-Setup-0.3.0.exe", false, true),
            ("Rillune-0.3.0.apk", true, false),
            ("Rillune-0.3.0.apk.sha256", false, false),
            ("rillune_0.3.0_amd64.deb", false, false),
        ] {
            assert_eq!((wanted(name, true), wanted(name, false)), (phone, desktop), "{name}");
        }
    }

    #[test]
    fn drafts_and_pre_releases_are_not_offered() {
        let draft = serde_json::json!({ "tag_name": "v9.0.0", "draft": true, "assets": [] });
        let beta = serde_json::json!({ "tag_name": "v9.0.0", "prerelease": true, "assets": [] });
        assert!(parse(&draft).is_none());
        assert!(parse(&beta).is_none());
    }

    #[test]
    fn checksum_files_are_read_like_sha256sum_writes_them() {
        let hash = "a".repeat(64);
        assert_eq!(expected_hash(&format!("{hash}  Rillune Setup 0.3.0.exe\n")), Some(hash.clone()));
        assert_eq!(expected_hash(&hash.to_uppercase()), Some(hash));
        assert_eq!(expected_hash("not a hash"), None);
    }

    #[test]
    fn a_look_is_due_twice_a_day() {
        let day = 24 * 60 * 60;
        assert!(due(0, day));
        assert!(!due(day, day + 60));
        assert!(due(day, day + day / 2));
        assert!(due(day * 2, day), "a clock set back still checks");
    }
}
