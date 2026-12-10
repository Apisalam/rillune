//! Updates from GitHub Releases.
//!
//! Rillune looks at the latest release of its public repository, compares the release's tag
//! with its own version, downloads the file that belongs to this kind of copy and checks it
//! against the SHA-256 published beside it. updater.rs puts it in place.
//!
//! Nothing is sent but the request itself: no identifier, no library details.

use crate::updater::{self, Way};
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The public repository releases are published to.
pub const REPO: &str = "Apisalam/rillune";
/// How long between two automatic looks.
pub const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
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

impl Release {
    /// Whether everything is there to install it here. A release's packages come one after
    /// the other, so for a while there is a version and no file.
    pub fn here(&self) -> bool {
        self.installer.is_some() && self.checksum.is_some()
    }
    /// What it brings, for reading: kind (0 words, 1 heading, 2 entry of a list) and text.
    /// The list of files and what is known to be amiss stay on the release's page.
    pub fn story(&self) -> Vec<(u8, String)> {
        let mut out = Vec::new();
        let mut left_out = false;
        for line in self.notes.lines().map(str::trim) {
            if let Some(h) = line.strip_prefix('#') {
                let h = h.trim_start_matches('#').trim();
                left_out = matches!(h.to_ascii_lowercase().as_str(), "downloads" | "known limits");
                if !left_out {
                    out.push((1, plain(h)));
                }
            } else if left_out || line.is_empty() || line.starts_with('|') || line.starts_with("---") {
                continue;
            } else if let Some(entry) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                out.push((2, plain(entry)));
            } else {
                out.push((0, plain(line)));
            }
            if out.len() >= 60 {
                break;
            }
        }
        out
    }
}

/// Words without what marks them up: `**bold**`, `code` and `[text](address)`.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        let (before, from) = rest.split_at(i);
        out.push_str(before);
        match from.find("](").and_then(|m| from[m..].find(')').map(|e| (m, m + e))) {
            Some((m, e)) => {
                out.push_str(&from[1..m]);
                rest = &from[e + 1..];
            }
            None => {
                out.push('[');
                rest = &from[1..];
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "").chars().take(400).collect()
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

/// Read GitHub's description of a release.
fn parse(release: &serde_json::Value, way: &Way) -> Option<Release> {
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
    let installer = assets.iter().find(|a| way.wants(&a.name)).cloned();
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
    let way = updater::way();
    match by_interface(&way) {
        Ok(found) => Ok(found.filter(|r| newer(&r.version, running))),
        // The interface answers sixty questions an hour for everybody who shares a
        // connection. The release's page has no such limit.
        Err(first) => match by_page(&way, running) {
            Ok(found) => Ok(found),
            Err(_) => Err(first),
        },
    }
}

/// The release as its page has it: where it leads says the version, and the files have the
/// names they always have.
fn by_page(way: &Way, running: &str) -> Result<Option<Release>> {
    let http = client(Duration::from_secs(15))?;
    let page = http.head(format!("https://github.com/{REPO}/releases/latest")).send().context("could not reach GitHub")?;
    let Some(version) = version_of(page.url().path()) else { bail!("GitHub answered {}", page.status()) };
    if !newer(&version, running) {
        return Ok(None);
    }
    let there = |name: String| -> Option<Asset> {
        let url = format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
        let answer = http.head(&url).send().ok().filter(|r| r.status().is_success())?;
        let size = answer.headers().get(reqwest::header::CONTENT_LENGTH)?.to_str().ok()?.parse().ok()?;
        Some(Asset { name, url, size })
    };
    let installer = way.file(&version).and_then(there);
    let checksum = installer.as_ref().and_then(|i| there(format!("{}.sha256", i.name)));
    let notes = http
        .get(format!("https://raw.githubusercontent.com/{REPO}/v{version}/packaging/release-{version}.md"))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .unwrap_or_default();
    Ok(Some(Release { page: page.url().to_string(), version, notes, installer, checksum }))
}

/// The version in the path of a release's page: digits and dots, and nothing else, because
/// it becomes part of an address.
fn version_of(path: &str) -> Option<String> {
    let v = path.strip_prefix(&format!("/{REPO}/releases/tag/v"))?;
    (!v.is_empty() && v.len() < 24 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then(|| v.to_owned())
}

fn by_interface(way: &Way) -> Result<Option<Release>> {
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
    Ok(parse(&release, way))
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
/// return where it is. `progress` hears the bytes so far and the total, and says whether to
/// go on.
pub fn download(release: &Release, dir: &Path, mut progress: impl FnMut(u64, u64) -> bool) -> Result<PathBuf> {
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
        if !progress(done, total) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            bail!("Canceled");
        }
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

/// Where a downloaded version waits: in a folder nobody else can write to, because between
/// being checked and being installed it must not be exchanged.
pub fn download_dir() -> PathBuf {
    crate::store::data_dir().join("update")
}

/// Whether an automatic look is due. It goes by the clock, not by how long Rillune has been
/// open, so a computer that slept or an app that was closed for a week looks at once. Only a
/// look that GitHub answered counts; one that failed is tried again after a quarter of an hour,
/// an hour, and then every three hours. Just opened, an hour since the last look is enough.
pub fn due(checked: i64, tried: i64, misses: u32, now: i64, starting: bool) -> bool {
    if now < checked || now < tried {
        // A clock set back.
        return true;
    }
    if misses > 0 {
        let wait = [15 * 60, 60 * 60, 3 * 60 * 60][(misses as usize - 1).min(2)];
        return now - tried >= wait;
    }
    now - checked >= if starting { 60 * 60 } else { EVERY.as_secs() as i64 }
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
        let release = parse(&json, &Way::Setup).unwrap();
        assert!(release.here());
        assert_eq!(release.version, "0.3.0");
        assert_eq!(release.installer.unwrap().url, "https://x/exe");
        assert_eq!(release.checksum.unwrap().url, "https://x/sha");
    }

    #[test]
    fn a_release_whose_package_is_still_being_made_is_not_installed() {
        let json = serde_json::json!({ "tag_name": "v9.0.0", "assets": [
            { "name": "Rillune-Setup-9.0.0.exe", "browser_download_url": "https://x/exe", "size": 20 },
            { "name": "Rillune-9.0.0.dmg", "browser_download_url": "https://x/dmg", "size": 20 },
            { "name": "Rillune-9.0.0.dmg.sha256", "browser_download_url": "https://x/sum", "size": 20 },
        ] });
        assert!(!parse(&json, &Way::Setup).unwrap().here(), "no checksum yet");
        assert!(parse(&json, &Way::Bundle("/Applications/Rillune.app".into())).unwrap().here());
        assert!(!parse(&json, &Way::Deb).unwrap().here());
        assert!(!parse(&json, &Way::Never("by hand")).unwrap().here());
    }

    #[test]
    fn a_page_says_its_version_and_nothing_that_is_none() {
        assert_eq!(version_of("/Apisalam/rillune/releases/tag/v0.10.2").as_deref(), Some("0.10.2"));
        for bad in ["/Apisalam/rillune/releases", "/Apisalam/rillune/releases/tag/v", "/Apisalam/rillune/releases/tag/v1/../../x", "/somebody/else/releases/tag/v1.0.0", "/login"] {
            assert_eq!(version_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_is_new_reads_without_its_marks() {
        let notes = "**Rillune 9** mends `much`.\n\n## New\n- **One** [thing](https://x/y) [really]\n* Two\n\n## Downloads\n| a | b |\n- not this\n## Known limits\n- nor this\n## Better\nAll of it.";
        let r = parse(&serde_json::json!({ "tag_name": "v9", "body": notes, "assets": [] }), &Way::Setup).unwrap();
        let said: Vec<_> = r.story().into_iter().map(|(k, t)| format!("{k} {t}")).collect();
        assert_eq!(said, ["0 Rillune 9 mends much.", "1 New", "2 One thing [really]", "2 Two", "1 Better", "0 All of it."]);
    }

    #[test]
    fn drafts_and_pre_releases_are_not_offered() {
        let draft = serde_json::json!({ "tag_name": "v9.0.0", "draft": true, "assets": [] });
        let beta = serde_json::json!({ "tag_name": "v9.0.0", "prerelease": true, "assets": [] });
        assert!(parse(&draft, &Way::Setup).is_none());
        assert!(parse(&beta, &Way::Setup).is_none());
    }

    #[test]
    fn checksum_files_are_read_like_sha256sum_writes_them() {
        let hash = "a".repeat(64);
        assert_eq!(expected_hash(&format!("{hash}  Rillune Setup 0.3.0.exe\n")), Some(hash.clone()));
        assert_eq!(expected_hash(&hash.to_uppercase()), Some(hash));
        assert_eq!(expected_hash("not a hash"), None);
    }

    #[test]
    fn no_update_is_missed() {
        let (hour, day) = (60 * 60, 24 * 60 * 60);
        assert!(due(0, 0, 0, day, false), "never looked");
        assert!(!due(day, day, 0, day + 60, false) && !due(day, day, 0, day + 60, true));
        assert!(!due(day, day, 0, day + 5 * hour, false) && due(day, day, 0, day + 6 * hour, false), "every six hours while open");
        assert!(due(day, day, 0, day + hour, true), "an hour is enough at a start");
        assert!(due(day, day, 0, day * 9, false), "closed for a week, or asleep");
        assert!(due(day * 2, day * 2, 0, day, false), "a clock set back still looks");
        // GitHub did not answer: soon again, then less often.
        assert!(!due(day, day + 60, 1, day + 60 + 14 * 60, false) && due(day, day + 60, 1, day + 60 + 15 * 60, false));
        assert!(!due(day, day + 60, 2, day + 60 + 59 * 60, false) && due(day, day + 60, 2, day + 60 + hour, false));
        assert!(!due(day, day + 60, 7, day + 60 + 2 * hour, false) && due(day, day + 60, 7, day + 60 + 3 * hour, true));
    }
}

#[cfg(test)]
mod now_live {
    /// Asks the real page. Run by hand: `cargo test now_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_page_tells_what_the_interface_does() {
        let way = crate::updater::Way::Setup;
        let (a, b) = (super::by_interface(&way).unwrap().unwrap(), super::by_page(&way, "0.0.1").unwrap().unwrap());
        assert_eq!((&a.version, &a.installer.as_ref().unwrap().url, a.installer.as_ref().unwrap().size), (&b.version, &b.installer.as_ref().unwrap().url, b.installer.as_ref().unwrap().size));
        assert!(b.here() && a.story().len() == b.story().len());
        assert!(super::by_page(&way, &a.version).unwrap().is_none());
    }
}
