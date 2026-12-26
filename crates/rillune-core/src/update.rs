//! Updates from GitHub Releases.
//!
//! Rillune looks at the latest release of its public repository and compares the release's
//! tag with its own version. A newer one is offered only when its package for this kind of copy
//! is in the release's signed list (`SHA256SUMS`, signed by tools/sign-release.ps1 into
//! `SHA256SUMS.sig`): the signature has to hold for the key Rillune is built with, and the list
//! has to name that version. The package is downloaded and checked against the SHA-256 the list
//! gives it, and only then does updater.rs put it in place. Whoever could change the files on
//! GitHub, without the key, cannot make Rillune install anything.
//!
//! Nothing is sent but the request itself: no identifier, no library details.

use crate::{
    source::http,
    updater::{self, Way},
};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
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
/// The public half of the key releases are signed with (tools/make-update-key.ps1).
const KEY: &str = include_str!("../update-key.pem");
/// A release's signed list of files, and its signature.
const LIST: &str = "SHA256SUMS";
const SIGNATURE: &str = "SHA256SUMS.sig";
/// The list is short; anything longer is not it.
const LIST_MOST: usize = 64 * 1024;
/// What GitHub says about a release, with its notes.
const ANSWER_MOST: usize = 4 * 1024 * 1024;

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
    /// The installer's SHA-256 as the release's signed list gives it: there only when the
    /// signature holds, the list names this version and has a line for the installer.
    pub sha256: Option<String>,
}

impl Release {
    /// Whether everything is there to install it here. A release's packages come one after
    /// the other and are signed when they are there, so for a while there is a version and
    /// nothing to install.
    pub fn here(&self) -> bool {
        self.installer.is_some() && self.sha256.is_some()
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

/// Where a release's signed list of files and its signature are.
#[derive(Clone, Debug, PartialEq)]
struct Signed {
    list: String,
    signature: String,
}

/// Read GitHub's description of a release: the release, and where its signed list is.
fn parse(release: &serde_json::Value, way: &Way) -> Option<(Release, Option<Signed>)> {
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
    let url = |name: &str| assets.iter().find(|a| a.name == name).map(|a| a.url.clone());
    let signed = url(LIST).zip(url(SIGNATURE)).map(|(list, signature)| Signed { list, signature });
    Some((
        Release {
            version: tag.trim_start_matches(['v', 'V']).to_string(),
            notes: release["body"].as_str().unwrap_or("").trim().to_string(),
            page: release["html_url"].as_str().unwrap_or("").to_string(),
            installer,
            sha256: None,
        },
        signed,
    ))
}

/// The latest release, if it is newer than `running`. `Ok(None)` means up to date
/// (or no release published yet). It can be installed when [`Release::here`] says so: its
/// package is in the release's signed list. A list that is there but whose signature does not
/// hold, or that is for another version, is an error, and nothing is offered.
pub fn latest_after(running: &str) -> Result<Option<Release>> {
    let way = updater::way();
    let found = match by_interface(&way) {
        Ok(found) => found.filter(|(r, _)| newer(&r.version, running)),
        // The interface answers sixty questions an hour for everybody who shares a
        // connection. The release's page has no such limit.
        Err(first) => by_page(&way, running).map_err(|_| first)?,
    };
    let Some((mut release, signed)) = found else { return Ok(None) };
    if let (Some(installer), Some(signed)) = (&release.installer, signed) {
        release.sha256 = vouched(&signed, &release.version, &installer.name)?;
    }
    Ok(Some(release))
}

/// The release as its page has it: where it leads says the version, and the files have the
/// names they always have.
fn by_page(way: &Way, running: &str) -> Result<Option<(Release, Option<Signed>)>> {
    let ask = client(Duration::from_secs(15))?;
    let page = ask.head(format!("https://github.com/{REPO}/releases/latest")).send().context("could not reach GitHub")?;
    let Some(version) = version_of(page.url().path()) else { bail!("GitHub answered {}", page.status()) };
    if !newer(&version, running) {
        return Ok(None);
    }
    let at = |name: &str| format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
    let there = |name: String| -> Option<Asset> {
        let url = at(&name);
        let answer = ask.head(&url).send().ok().filter(|r| r.status().is_success())?;
        let size = answer.headers().get(reqwest::header::CONTENT_LENGTH)?.to_str().ok()?.parse().ok()?;
        Some(Asset { name, url, size })
    };
    let installer = way.file(&version).and_then(there);
    let notes = ask
        .get(format!("https://raw.githubusercontent.com/{REPO}/v{version}/packaging/release-{version}.md"))
        .send()
        .and_then(|r| r.error_for_status())
        .ok()
        .and_then(|r| http::body(r, ANSWER_MOST).ok())
        .map(|b| crate::outside::text(&b))
        .unwrap_or_default();
    // Whether the list is there is found out when it is read.
    let signed = Signed { list: at(LIST), signature: at(SIGNATURE) };
    Ok(Some((Release { page: page.url().to_string(), version, notes, installer, sha256: None }, Some(signed))))
}

/// The version in the path of a release's page: digits and dots, and nothing else, because
/// it becomes part of an address.
fn version_of(path: &str) -> Option<String> {
    let v = path.strip_prefix(&format!("/{REPO}/releases/tag/v"))?;
    (!v.is_empty() && v.len() < 24 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then(|| v.to_owned())
}

fn by_interface(way: &Way) -> Result<Option<(Release, Option<Signed>)>> {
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
    let release: serde_json::Value = serde_json::from_slice(&http::body(response, ANSWER_MOST)?).context("GitHub's answer was not readable")?;
    Ok(parse(&release, way))
}

/// The latest release, if it is newer than this Rillune.
pub fn latest() -> Result<Option<Release>> {
    latest_after(current())
}

/// The installer's SHA-256 from the release's signed list. None while the list, or its line
/// for the installer, is not there yet.
fn vouched(signed: &Signed, version: &str, file: &str) -> Result<Option<String>> {
    let ask = client(Duration::from_secs(15))?;
    let fetch = |url: &str| -> Result<Option<Vec<u8>>> {
        let answer = ask.get(url).send().context("could not reach GitHub")?;
        if answer.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let answer = answer.error_for_status().context("could not download the release's list of files")?;
        Ok(Some(http::body(answer, LIST_MOST).context("could not read the release's list of files")?))
    };
    let (Some(list), Some(signature)) = (fetch(&signed.list)?, fetch(&signed.signature)?) else { return Ok(None) };
    listed(&key()?, &list, &signature, version, file)
}

/// The 32 bytes of the public key, from the PEM file OpenSSL wrote it to.
fn key() -> Result<[u8; 32]> {
    // What every Ed25519 public key starts with in that form.
    const ED25519: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
    let inside: String = KEY.lines().filter(|l| !l.starts_with("-----")).collect();
    let der = base64::engine::general_purpose::STANDARD.decode(inside.trim()).context("the update key is not readable")?;
    ensure!(der.len() == 44 && der[..12] == ED25519, "the update key is not an Ed25519 key");
    Ok(<[u8; 32]>::try_from(&der[12..])?)
}

/// The SHA-256 a signed list gives `file`. Only when `signature` (base64, as sign-release.ps1
/// writes it) holds for `key` over exactly the list's bytes, and the list's first line names
/// `version`, so that an older release's list cannot be passed off as a newer one's. None
/// when the list has no line for the file.
fn listed(key: &[u8; 32], list: &[u8], signature: &[u8], version: &str, file: &str) -> Result<Option<String>> {
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
    let signature = base64::engine::general_purpose::STANDARD
        .decode(String::from_utf8_lossy(signature).trim())
        .ok()
        .filter(|s| s.len() == 64);
    let holds = signature.is_some_and(|s| UnparsedPublicKey::new(&ED25519, key).verify(list, &s).is_ok());
    ensure!(holds, "this update's signature does not hold, so it is not offered");
    let text = std::str::from_utf8(list).context("the release's list of files is not text")?;
    let mut lines = text.lines();
    ensure!(
        lines.next() == Some(format!("# Rillune {version}").as_str()),
        "this update's signed list is for another version, so it is not offered"
    );
    Ok(lines.find_map(|line| {
        let (hash, name) = line.split_once("  ")?;
        (name == file && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    }))
}

/// Download the release's installer into `dir`, check its size and the SHA-256 its signed list
/// gives it, and return where it is. `progress` hears the bytes so far and the total, and says
/// whether to go on.
pub fn download(release: &Release, dir: &Path, mut progress: impl FnMut(u64, u64) -> bool) -> Result<PathBuf> {
    let installer = release.installer.as_ref().context("this release has nothing to install here")?;
    let expected = release
        .sha256
        .as_deref()
        .context("this release's signed list does not have its package for this computer, so it is not installed")?;
    if installer.size > MOST {
        bail!("the installer is larger than expected");
    }
    // For each piece of it: a server that says nothing for a minute has gone.
    let ask = client(Duration::from_secs(60))?;

    std::fs::create_dir_all(dir)?;
    // Only the file name GitHub gives, never a path, so it lands in `dir`.
    let name = Path::new(&installer.name)
        .file_name()
        .context("the installer has no file name")?
        .to_owned();
    let path = dir.join(&name);
    let part = dir.join(format!("{}.part", name.to_string_lossy()));
    let mut response = ask
        .get(&installer.url)
        .send()
        .and_then(|r| r.error_for_status())
        .context("could not download the update")?;
    let total = response.content_length().unwrap_or(installer.size);
    let arrived = (|| {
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
                bail!("Canceled");
            }
        }
        file.sync_all()?;
        drop(file);
        let hash = format!("{:x}", hasher.finalize());
        if (installer.size > 0 && done != installer.size) || hash != expected {
            bail!("the downloaded update is not the file its signed list names, so it was thrown away");
        }
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        Ok(std::fs::rename(&part, &path)?)
    })();
    if let Err(e) = arrived {
        // However it ended, half a package is of no use to anybody.
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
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
    fn a_release_finds_its_installer_and_signed_list() {
        let json = serde_json::json!({
            "tag_name": "v0.3.0",
            "body": "Faster.",
            "html_url": "https://github.com/Apisalam/rillune/releases/tag/v0.3.0",
            "assets": [
                { "name": "rillune_0.3.0_amd64.deb", "browser_download_url": "https://x/deb", "size": 10 },
                { "name": "Rillune Setup 0.3.0.exe", "browser_download_url": "https://x/exe", "size": 20 },
                { "name": "Rillune Setup 0.3.0.exe.sha256", "browser_download_url": "https://x/sha", "size": 90 },
                { "name": "SHA256SUMS", "browser_download_url": "https://x/sums", "size": 300 },
                { "name": "SHA256SUMS.sig", "browser_download_url": "https://x/sig", "size": 89 },
            ]
        });
        let (release, signed) = parse(&json, &Way::Setup).unwrap();
        assert_eq!(release.version, "0.3.0");
        assert_eq!(release.installer.as_ref().unwrap().url, "https://x/exe");
        assert_eq!(signed, Some(Signed { list: "https://x/sums".into(), signature: "https://x/sig".into() }));
        // Found is not vouched for: only the signed list makes it something to install.
        assert!(!release.here());
        assert!(Release { sha256: Some("a".repeat(64)), ..release }.here());
    }

    #[test]
    fn a_release_whose_package_is_still_being_made_is_not_installed() {
        let json = serde_json::json!({ "tag_name": "v9.0.0", "assets": [
            { "name": "Rillune-Setup-9.0.0.exe", "browser_download_url": "https://x/exe", "size": 20 },
            { "name": "Rillune-9.0.0.dmg", "browser_download_url": "https://x/dmg", "size": 20 },
            { "name": "SHA256SUMS", "browser_download_url": "https://x/sums", "size": 20 },
        ] });
        assert_eq!(parse(&json, &Way::Setup).unwrap().1, None, "a list without its signature is no list");
        assert!(parse(&json, &Way::Bundle("/Applications/Rillune.app".into())).unwrap().0.installer.is_some());
        assert!(parse(&json, &Way::Deb).unwrap().0.installer.is_none());
        assert!(parse(&json, &Way::Never("by hand")).unwrap().0.installer.is_none());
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
        let r = parse(&serde_json::json!({ "tag_name": "v9", "body": notes, "assets": [] }), &Way::Setup).unwrap().0;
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

    /// A list as sign-release.ps1 writes it, signed with a key made for the test.
    fn signed_list(version: &str, lines: &[(&str, &str)]) -> (aws_lc_rs::signature::Ed25519KeyPair, Vec<u8>, Vec<u8>) {
        let pair = aws_lc_rs::signature::Ed25519KeyPair::generate().unwrap();
        let mut list = format!("# Rillune {version}\n");
        for (hash, name) in lines {
            list.push_str(&format!("{hash}  {name}\n"));
        }
        let signature = base64::engine::general_purpose::STANDARD.encode(pair.sign(list.as_bytes()).as_ref()) + "\n";
        (pair, list.into_bytes(), signature.into_bytes())
    }

    fn public(pair: &aws_lc_rs::signature::Ed25519KeyPair) -> [u8; 32] {
        use aws_lc_rs::signature::KeyPair as _;
        pair.public_key().as_ref().try_into().unwrap()
    }

    #[test]
    fn only_a_list_signed_with_the_key_and_for_this_version_vouches_for_a_file() {
        let (setup, apk) = ("a".repeat(64), "B".repeat(64));
        let (pair, list, signature) = signed_list("0.6.0", &[(&setup, "Rillune-Setup-0.6.0.exe"), (&apk, "Rillune-0.6.0.apk")]);
        let key = public(&pair);
        let found = |file: &str| listed(&key, &list, &signature, "0.6.0", file);
        assert_eq!(found("Rillune-Setup-0.6.0.exe").unwrap(), Some(setup.clone()));
        assert_eq!(found("Rillune-0.6.0.apk").unwrap(), Some(apk.to_lowercase()));
        // Not there yet: the Mac's package comes later, and is signed when it is there.
        assert_eq!(found("Rillune-0.6.0.dmg").unwrap(), None);
        assert_eq!(found("rillune-setup-0.6.0.exe").unwrap(), None, "a name is the name");

        // An older release's list, passed off as a newer one's.
        assert!(listed(&key, &list, &signature, "0.7.0", "Rillune-Setup-0.6.0.exe").is_err());
        // One letter changed: another file.
        let mut changed = list.clone();
        let at = changed.iter().position(|&b| b == b'a').unwrap();
        changed[at] = b'c';
        assert!(listed(&key, &changed, &signature, "0.6.0", "Rillune-Setup-0.6.0.exe").is_err());
        // Signed, but not with the key Rillune is built with.
        let other = aws_lc_rs::signature::Ed25519KeyPair::generate().unwrap();
        assert!(listed(&public(&other), &list, &signature, "0.6.0", "Rillune-Setup-0.6.0.exe").is_err());
        for bad in [&b""[..], b"not a signature", &signature[..20]] {
            assert!(listed(&key, &list, bad, "0.6.0", "Rillune-Setup-0.6.0.exe").is_err());
        }
        // A line that is not a SHA-256 vouches for nothing.
        let (pair, list, signature) = signed_list("0.6.0", &[("not-a-hash", "Rillune-Setup-0.6.0.exe")]);
        assert_eq!(listed(&public(&pair), &list, &signature, "0.6.0", "Rillune-Setup-0.6.0.exe").unwrap(), None);
    }

    #[test]
    fn rillune_is_built_with_its_release_key_and_openssl_signs_for_it() {
        let key = key().expect("crates/rillune-core/update-key.pem is the public half of an Ed25519 key");
        // Made with tools/sign-release.ps1's own command and the release key. It signs a sentence
        // that is no list of files, so it vouches for nothing.
        let sentence = b"Rillune's update key, checked by its tests.\n";
        let signature = b"9aHZCFy5vGeUwkPjzl0GWMuTgejoQsB0ZNN+WaZGW3erqGfuR2R742d80WizAGABwa8h6GccPvYuSw283/WgDw==";
        use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
        let raw = base64::engine::general_purpose::STANDARD.decode(signature).unwrap();
        assert!(UnparsedPublicKey::new(&ED25519, &key).verify(sentence, &raw).is_ok());
        assert!(UnparsedPublicKey::new(&ED25519, &key).verify(b"Rillune's update key, checked by its tests!\n", &raw).is_err());
        assert!(listed(&key, sentence, signature, "0.6.0", "Rillune-Setup-0.6.0.exe").is_err(), "it is no list");
    }

    #[test]
    fn nothing_is_downloaded_that_the_signed_list_does_not_name() {
        let release = Release {
            version: "9.0.0".into(),
            notes: String::new(),
            page: String::new(),
            installer: Some(Asset { name: "Rillune-Setup-9.0.0.exe".into(), url: "http://127.0.0.1:9/never".into(), size: 1 }),
            sha256: None,
        };
        let dir = std::env::temp_dir().join(format!("rillune-unsigned-{}", std::process::id()));
        let e = download(&release, &dir, |_, _| true).unwrap_err().to_string();
        assert!(e.contains("signed list"), "{e}");
        assert!(!dir.exists(), "nothing was written");
    }

    /// Answers every request on this computer with `body`, as GitHub answers for a package.
    fn serve(body: &'static [u8]) -> String {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/Rillune-Setup-9.0.0.exe", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut asked = [0u8; 2048];
                let _ = stream.read(&mut asked);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
        });
        at
    }

    #[test]
    fn a_package_that_is_not_the_one_signed_for_is_thrown_away() {
        const PACKAGE: &[u8] = b"the new Rillune, as it was signed for";
        let signed_for = format!("{:x}", Sha256::digest(PACKAGE));
        let release = |url: String, sha256: &str| Release {
            version: "9.0.0".into(),
            notes: String::new(),
            page: String::new(),
            installer: Some(Asset { name: "Rillune-Setup-9.0.0.exe".into(), url, size: PACKAGE.len() as u64 }),
            sha256: Some(sha256.into()),
        };
        let dir = std::env::temp_dir().join(format!("rillune-signed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let kept = download(&release(serve(PACKAGE), &signed_for), &dir, |_, _| true).unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), PACKAGE);
        std::fs::remove_file(&kept).unwrap();

        // The same size, one letter changed: someone else's file.
        let e = download(&release(serve(b"the new Rillune, as it was signed fur"), &signed_for), &dir, |_, _| true).unwrap_err().to_string();
        assert!(e.contains("thrown away"), "{e}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing is left to install");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_package_that_breaks_off_leaves_nothing_behind() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x.exe", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 2048]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\nhalf");
        });
        let release = Release { version: "9.0.0".into(), notes: String::new(), page: String::new(), installer: Some(Asset { name: "x.exe".into(), url, size: 1000 }), sha256: Some("a".repeat(64)) };
        let dir = std::env::temp_dir().join(format!("rillune-half-{}", std::process::id()));
        let e = download(&release, &dir, |_, _| true).unwrap_err().to_string();
        assert!(e.contains("broke off"), "{e}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_lists_and_notes_vouch_for_nothing() {
        let hash = "a".repeat(64);
        let (pair, list, signature) = signed_list("0.6.0", &[(&hash, "R.exe")]);
        let key = public(&pair);
        crate::outside::broken::all("signed list", 1000, &[&list], |b| {
            assert!(b == list || listed(&key, b, &signature, "0.6.0", "R.exe").is_err());
        });
        crate::outside::broken::all("signature", 4000, &[&signature], |b| drop(listed(&key, &list, b, "0.6.0", "R.exe")));
        let good = br#"{"tag_name":"v9.0.0","body":"**R** [a](b)\n# New\n- One [x](y) [z\n","assets":[{"name":"Rillune-Setup-9.0.0.exe","browser_download_url":"https://x/e","size":20}]}"#;
        crate::outside::broken::all("release", 6000, &[good], |b| {
            if let Ok(v) = serde_json::from_slice(b)
                && let Some((r, _)) = parse(&v, &Way::Setup)
            {
                r.story();
                newer(&r.version, current());
            }
        });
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
    /// What `tools/sign-release.ps1 -DryRun` wrote, read the way Rillune reads a release's list.
    /// Run by hand: `RILLUNE_SIGNED=dist/signed-<version> cargo test signed_by_the_script -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_list_signed_by_the_script_holds() {
        let dir = std::path::PathBuf::from(std::env::var("RILLUNE_SIGNED").expect("RILLUNE_SIGNED names the folder"));
        let version = dir.file_name().unwrap().to_string_lossy().trim_start_matches("signed-").to_string();
        let list = std::fs::read(dir.join(super::LIST)).unwrap();
        let signature = std::fs::read(dir.join(super::SIGNATURE)).unwrap();
        let key = super::key().unwrap();
        let names: Vec<String> = String::from_utf8(list.clone()).unwrap().lines().skip(1).map(|l| l.split_once("  ").unwrap().1.to_owned()).collect();
        assert!(!names.is_empty());
        for name in names {
            let hash = super::listed(&key, &list, &signature, &version, &name).unwrap().expect("every line vouches for its file");
            println!("{hash}  {name}");
        }
        assert!(super::listed(&key, &list, &signature, "99.0.0", "x").is_err(), "and for no other version");
    }

    /// Asks the real page. Run by hand: `cargo test now_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_page_tells_what_the_interface_does() {
        let way = crate::updater::Way::Setup;
        let ((a, _), (b, _)) = (super::by_interface(&way).unwrap().unwrap(), super::by_page(&way, "0.0.1").unwrap().unwrap());
        assert_eq!((&a.version, &a.installer.as_ref().unwrap().url, a.installer.as_ref().unwrap().size), (&b.version, &b.installer.as_ref().unwrap().url, b.installer.as_ref().unwrap().size));
        assert!(b.installer.is_some() && a.story().len() == b.story().len());
        assert!(super::by_page(&way, &a.version).unwrap().is_none());
    }
}
