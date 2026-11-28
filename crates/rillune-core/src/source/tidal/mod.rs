//! TIDAL, for a listener with their own subscription.
//!
//! Sign-in uses TIDAL's device flow: Rillune asks for a short code, the listener
//! confirms it at `link.tidal.com` in their browser, and TIDAL hands back a token
//! that is refreshed from then on. The client id and secret that flow needs are
//! entered in Connections; Rillune does not ship any. Catalogue calls and stream
//! addresses come from `api.tidal.com/v1`. Streams protected by DRM are refused
//! rather than played — Rillune never decrypts anything.

pub mod parse;

use super::{Card, Found, Page, Stream, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const SOURCE: &str = "TIDAL";
const API: &str = "https://api.tidal.com/v1";
const AUTH: &str = "https://auth.tidal.com/v1/oauth2";
const SCOPE: &str = "r_usr w_usr w_sub";

/// A signed-in TIDAL account. Kept in the data folder, readable only by this user.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub client_id: String,
    pub client_secret: String,
    pub access: String,
    pub refresh: String,
    /// Seconds since the epoch when the access token stops working.
    pub expires: u64,
    pub user_id: u64,
    pub country: String,
    pub name: String,
}

/// What the listener confirms in their browser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    /// The address to open, with the code already in it.
    pub link: String,
    pub expires_in: u64,
    pub interval: u64,
}

/// How a TIDAL recording arrives.
#[derive(Clone, Debug, PartialEq)]
pub enum Delivery {
    /// One file, read in byte ranges like any other stream.
    File(Stream),
    /// An initialisation segment and numbered media segments, joined in order.
    Segments {
        urls: Vec<String>,
        mime: String,
        sample_rate: u32,
        bit_depth: u8,
    },
}

/// The qualities TIDAL streams in that Rillune can decode. `LOW` is HE-AAC, which
/// the native decoders do not read cleanly, so it is never asked for.
pub const QUALITIES: [(&str, &str); 3] = [
    ("HIGH", "High (AAC 320)"),
    ("LOSSLESS", "Lossless (FLAC 16-bit)"),
    ("HI_RES_LOSSLESS", "Max (FLAC up to 24-bit)"),
];

static ACCOUNT: Mutex<Option<Account>> = Mutex::new(None);
static QUALITY: Mutex<String> = Mutex::new(String::new());

/// The quality streams are asked for, as set in Connections.
pub fn set_quality(value: &str) {
    if let Ok(mut q) = QUALITY.lock() {
        *q = value.into();
    }
}
pub fn quality() -> String {
    QUALITY
        .lock()
        .ok()
        .map(|q| q.clone())
        .filter(|q| QUALITIES.iter().any(|(k, _)| k == q))
        .unwrap_or_else(|| "LOSSLESS".into())
}
static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Reads the saved account from the data folder, if one is there.
pub fn load(data: &Path) {
    let path = data.join("tidal.json");
    if let Ok(mut f) = FILE.lock() {
        *f = Some(path.clone());
    }
    let account = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Account>(&b).ok())
        .filter(|a| !a.refresh.is_empty());
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = account;
    }
}

fn save(account: Option<&Account>) -> Result<()> {
    let path = FILE
        .lock()
        .ok()
        .and_then(|f| f.clone())
        .context("Rillune has nowhere to keep the TIDAL sign-in")?;
    match account {
        Some(a) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(a)?)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
            }
            std::fs::rename(&tmp, &path)?;
        }
        None => {
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(())
}

/// The signed-in account, if any.
pub fn account() -> Option<Account> {
    ACCOUNT.lock().ok().and_then(|a| a.clone())
}

pub fn signed_in() -> bool {
    account().is_some()
}

pub fn sign_out() -> Result<()> {
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = None;
    }
    save(None)
}

fn form(url: &str, fields: &[(&str, &str)], basic: Option<(&str, &str)>) -> Result<(u16, Value)> {
    let body: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields.iter())
        .finish();
    let mut request = http::client()
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body);
    if let Some((id, secret)) = basic {
        request = request.basic_auth(id, Some(secret));
    }
    let response = request.send().map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let status = response.status().as_u16();
    let bytes = http::body(response, 1024 * 1024)?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, v))
}

fn check_client(id: &str) -> Result<()> {
    anyhow::ensure!(
        !id.trim().is_empty(),
        "Enter a TIDAL client ID first."
    );
    anyhow::ensure!(
        id.len() <= 128 && id.bytes().all(|b| b.is_ascii_graphic()),
        "That TIDAL client ID is not valid."
    );
    Ok(())
}

/// Asks TIDAL for a code the listener confirms in their browser.
pub fn start_login(client_id: &str) -> Result<DeviceCode> {
    check_client(client_id)?;
    let (status, v) = form(
        &format!("{AUTH}/device_authorization"),
        &[("client_id", client_id.trim()), ("scope", SCOPE)],
        None,
    )?;
    anyhow::ensure!(
        status == 200,
        "TIDAL would not start a sign-in with that client ID ({}).",
        v["userMessage"].as_str().or(v["error_description"].as_str()).unwrap_or("refused")
    );
    let code = parse::device_code(&v).context("TIDAL's answer had no sign-in code")?;
    Ok(code)
}

/// Checks once whether the listener has confirmed the code. `Ok(None)` means not yet.
pub fn poll_login(client_id: &str, client_secret: &str, device_code: &str) -> Result<Option<Account>> {
    check_client(client_id)?;
    let secret = if client_secret.trim().is_empty() {
        client_id.trim()
    } else {
        client_secret.trim()
    };
    let (status, v) = form(
        &format!("{AUTH}/token"),
        &[
            ("client_id", client_id.trim()),
            ("client_secret", secret),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("scope", SCOPE),
        ],
        None,
    )?;
    if status != 200 {
        return match v["error"].as_str() {
            Some("authorization_pending") | Some("slow_down") => Ok(None),
            Some("expired_token") => anyhow::bail!("The sign-in code expired. Start again."),
            _ => anyhow::bail!(
                "TIDAL refused the sign-in: {}",
                v["error_description"].as_str().or(v["userMessage"].as_str()).unwrap_or("unknown reason")
            ),
        };
    }
    let mut account = Account {
        client_id: client_id.trim().into(),
        client_secret: secret.into(),
        access: v["access_token"].as_str().unwrap_or_default().into(),
        refresh: v["refresh_token"].as_str().unwrap_or_default().into(),
        expires: now() + v["expires_in"].as_u64().unwrap_or(3600),
        user_id: v["user"]["userId"].as_u64().unwrap_or_default(),
        country: v["user"]["countryCode"].as_str().unwrap_or_default().into(),
        name: v["user"]["username"]
            .as_str()
            .or(v["user"]["email"].as_str())
            .unwrap_or_default()
            .into(),
    };
    anyhow::ensure!(!account.access.is_empty(), "TIDAL sent no access token");
    // The session names the country the catalogue is read in and the account id.
    let session = http::client()
        .get(format!("{API}/sessions"))
        .bearer_auth(&account.access)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let s: Value = serde_json::from_slice(&http::body(session, 256 * 1024)?)?;
    if let Some(country) = s["countryCode"].as_str() {
        account.country = country.into();
    }
    if let Some(user) = s["userId"].as_u64() {
        account.user_id = user;
    }
    if account.country.is_empty() {
        account.country = "US".into();
    }
    save(Some(&account))?;
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = Some(account.clone());
    }
    Ok(Some(account))
}

/// A token that is good for at least another minute, refreshed if it is not.
fn token() -> Result<Account> {
    let mut account = account().context("Sign in to TIDAL under Connections first.")?;
    if account.expires > now() + 60 {
        return Ok(account);
    }
    let (status, v) = form(
        &format!("{AUTH}/token"),
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &account.refresh),
            ("client_id", &account.client_id),
            ("client_secret", &account.client_secret),
            ("scope", SCOPE),
        ],
        None,
    )?;
    if status != 200 {
        if matches!(status, 400 | 401) {
            let _ = sign_out();
            anyhow::bail!("The TIDAL sign-in has ended. Sign in again under Connections.");
        }
        anyhow::bail!("TIDAL could not renew the sign-in ({status}).");
    }
    account.access = v["access_token"].as_str().unwrap_or_default().into();
    // TIDAL may rotate the refresh token; the new one replaces the old.
    if let Some(r) = v["refresh_token"].as_str().filter(|r| !r.is_empty()) {
        account.refresh = r.into();
    }
    account.expires = now() + v["expires_in"].as_u64().unwrap_or(3600);
    save(Some(&account))?;
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = Some(account.clone());
    }
    Ok(account)
}

/// TIDAL answers a client it thinks is misbehaving with 429 or an abuse refusal;
/// further requests only prolong it, so the app backs off for a while.
static BACKOFF_UNTIL: Mutex<u64> = Mutex::new(0);

fn get(path: &str, params: &[(&str, String)], ticket: &Ticket) -> Result<Value> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let until = BACKOFF_UNTIL.lock().map(|g| *g).unwrap_or(0);
    anyhow::ensure!(
        now() >= until,
        "TIDAL asked Rillune to slow down. Try again in {} seconds.",
        until.saturating_sub(now())
    );
    let account = token()?;
    let mut address = url::Url::parse(&format!("{API}/{path}"))?;
    {
        let mut pairs = address.query_pairs_mut();
        pairs.append_pair("countryCode", &account.country);
        for (k, v) in params {
            pairs.append_pair(k, v);
        }
    }
    let response = http::client()
        .get(address)
        .bearer_auth(&account.access)
        .send()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let status = response.status().as_u16();
    let bytes = http::body(response, 8 * 1024 * 1024)?;
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status == 429 || (status == 403 && v["subStatus"].as_u64() == Some(4005)) {
        if let Ok(mut g) = BACKOFF_UNTIL.lock() {
            *g = now() + 120;
        }
        anyhow::bail!("TIDAL asked Rillune to slow down. Try again in a couple of minutes.");
    }
    if status == 401 {
        // A token TIDAL no longer accepts: renew on the next call.
        if let Ok(mut slot) = ACCOUNT.lock()
            && let Some(a) = slot.as_mut()
        {
            a.expires = 0;
        }
    }
    anyhow::ensure!(
        (200..300).contains(&status),
        "{}",
        v["userMessage"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("TIDAL answered with an error ({status})."))
    );
    Ok(v)
}

/// Songs, artists, records and playlists matching a query.
pub fn search(query: &str, ticket: &Ticket) -> Result<Found> {
    let query: String = query.trim().chars().filter(|c| !c.is_control()).take(180).collect();
    if query.is_empty() {
        return Ok(Found::default());
    }
    let v = get(
        "search",
        &[
            ("query", query),
            ("types", "TRACKS,ALBUMS,ARTISTS,PLAYLISTS".into()),
            ("limit", "50".into()),
        ],
        ticket,
    )?;
    Ok(parse::search(&v))
}

/// An album (`tidal-album:123`), artist (`tidal-artist:123`) or playlist
/// (`tidal-playlist:uuid`).
pub fn page(id: &str, ticket: &Ticket) -> Result<Page> {
    let (kind, key) = id
        .split_once(':')
        .context("That TIDAL page id is not valid")?;
    anyhow::ensure!(
        !key.is_empty()
            && key.len() <= 64
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "That TIDAL page id is not valid"
    );
    let mut page = match kind {
        "tidal-album" => {
            let album = get(&format!("albums/{key}"), &[], ticket)?;
            let tracks = get(&format!("albums/{key}/tracks"), &[("limit", "100".into())], ticket)?;
            parse::album_page(&album, &tracks)
        }
        "tidal-playlist" => {
            let list = get(&format!("playlists/{key}"), &[], ticket)?;
            let tracks = get(
                &format!("playlists/{key}/tracks"),
                &[("limit", "500".into())],
                ticket,
            )?;
            parse::playlist_page(&list, &tracks)
        }
        "tidal-artist" => {
            let artist = get(&format!("artists/{key}"), &[], ticket)?;
            let top = get(
                &format!("artists/{key}/toptracks"),
                &[("limit", "20".into())],
                ticket,
            )?;
            let albums = get(&format!("artists/{key}/albums"), &[("limit", "50".into())], ticket)
                .unwrap_or(Value::Null);
            let singles = get(
                &format!("artists/{key}/albums"),
                &[("filter", "EPSANDSINGLES".into()), ("limit", "50".into())],
                ticket,
            )
            .unwrap_or(Value::Null);
            let similar = get(&format!("artists/{key}/similar"), &[("limit", "20".into())], ticket)
                .unwrap_or(Value::Null);
            parse::artist_page(&artist, &top, &albums, &singles, &similar)
        }
        _ => anyhow::bail!("That TIDAL page id is not valid"),
    };
    page.id = id.into();
    Ok(page)
}

/// TIDAL's own radio for a song.
pub fn radio(track: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let id = track_id(track).context("That TIDAL song id is not valid")?;
    let v = get(&format!("tracks/{id}/radio"), &[("limit", "50".into())], ticket)?;
    Ok(parse::items(&v["items"]))
}

/// The songs the account has liked, newest first.
pub fn favorites(ticket: &Ticket) -> Result<Vec<Track>> {
    let account = token()?;
    let v = get(
        &format!("users/{}/favorites/tracks", account.user_id),
        &[
            ("limit", "1000".into()),
            ("order", "DATE".into()),
            ("orderDirection", "DESC".into()),
        ],
        ticket,
    )?;
    Ok(v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| parse::track(&i["item"]))
        .collect())
}

/// The account's own playlists, as cards.
pub fn playlists(ticket: &Ticket) -> Result<Vec<Card>> {
    let account = token()?;
    let v = get(
        &format!("users/{}/playlists", account.user_id),
        &[("limit", "200".into())],
        ticket,
    )?;
    Ok(v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(parse::playlist_card)
        .collect())
}

/// TIDAL's lyrics answer for a song: timed subtitles and plain words, either of which
/// may be empty. `crate::lyrics::parse::tidal_lyrics` reads it, so the reading can be
/// checked against a saved answer.
pub fn lyrics(track: &str, ticket: &Ticket) -> Result<Value> {
    let id = track_id(track).context("That TIDAL song id is not valid")?;
    get(&format!("tracks/{id}/lyrics"), &[], ticket)
}

/// The number inside `tidal:123` or a TIDAL link.
pub fn track_id(text: &str) -> Option<String> {
    let id = if let Some(rest) = text.strip_prefix("tidal:") {
        rest.to_owned()
    } else if let Ok(url) = url::Url::parse(text) {
        if !url.host_str().is_some_and(|h| h.ends_with("tidal.com")) {
            return None;
        }
        let parts: Vec<_> = url.path_segments()?.collect();
        let i = parts.iter().position(|p| *p == "track")?;
        parts.get(i + 1)?.to_string()
    } else {
        text.to_owned()
    };
    (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// How to fetch a song's audio at the asked quality.
pub fn stream(track: &str, quality: &str, ticket: &Ticket) -> Result<(Delivery, String)> {
    let id = track_id(track).context("That TIDAL song id is not valid")?;
    let quality = match quality {
        "HIGH" | "LOSSLESS" | "HI_RES_LOSSLESS" => quality,
        _ => "LOSSLESS",
    };
    let v = get(
        &format!("tracks/{id}/playbackinfopostpaywall"),
        &[
            ("audioquality", quality.into()),
            ("playbackmode", "STREAM".into()),
            ("assetpresentation", "FULL".into()),
        ],
        ticket,
    )?;
    let delivery = parse::playback(&v).map_err(|e| anyhow::anyhow!(e))?;
    let given = v["audioQuality"].as_str().unwrap_or(quality).to_owned();
    Ok((delivery, given))
}

/// Pauses between sign-in checks, as TIDAL asks.
pub fn poll_interval(code: &DeviceCode) -> Duration {
    Duration::from_secs(code.interval.clamp(2, 30))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_id_is_found_in_every_shape_it_arrives_in() {
        assert_eq!(track_id("tidal:12345").as_deref(), Some("12345"));
        assert_eq!(
            track_id("https://tidal.com/browse/track/12345?u").as_deref(),
            Some("12345")
        );
        assert_eq!(track_id("https://listen.tidal.com/track/777").as_deref(), Some("777"));
        assert_eq!(track_id("https://example.com/browse/track/12345"), None);
        assert_eq!(track_id("tidal:12a45"), None);
        assert_eq!(track_id("tidal:"), None);
    }

    #[test]
    fn a_client_id_is_checked_before_it_is_sent() {
        assert!(check_client("").is_err());
        assert!(check_client("has space").is_err());
        assert!(check_client("abcDEF123").is_ok());
    }

    #[test]
    fn nothing_is_asked_of_tidal_without_a_sign_in() {
        if let Ok(mut slot) = ACCOUNT.lock() {
            *slot = None;
        }
        let err = search("x", &Ticket::detached()).unwrap_err().to_string();
        assert!(err.contains("Sign in"), "{err}");
    }
}
