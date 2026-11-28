//! Spotify, as a library and a catalogue: the listener's liked songs, playlists and
//! followed artists, and search. Spotify's audio is protected by DRM and is never
//! played or decrypted; every Spotify song is played from TIDAL (by ISRC, then by
//! the closest match) when the listener is signed in there, and otherwise from
//! YouTube Music. The song keeps its Spotify identity and says where it really plays
//! from (`Track::plays_from`).
//!
//! Sign-in is the authorization-code flow with PKCE, which needs no client secret:
//! the listener registers their own app on the Spotify developer dashboard, enters
//! its client ID in Connections, and adds `REDIRECT` as its redirect URI. Rillune
//! ships no client ID. The browser comes back to a one-shot listener on
//! 127.0.0.1, the code is exchanged for tokens, and the refresh token is kept in the
//! data folder, readable only by this user.

use super::{Card, Found, Kind, Page, Shelf, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const SOURCE: &str = "Spotify";
const API: &str = "https://api.spotify.com/v1";
const ACCOUNTS: &str = "https://accounts.spotify.com";
/// The port the browser comes back to. Fixed, because Spotify only sends a listener
/// back to a redirect URI registered exactly.
pub const PORT: u16 = 8898;
pub const REDIRECT: &str = "http://127.0.0.1:8898/callback";
const SCOPES: &str =
    "user-library-read playlist-read-private playlist-read-collaborative user-follow-read user-read-private";
/// How long the browser has to come back.
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);

/// A signed-in Spotify account.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub client_id: String,
    pub access: String,
    pub refresh: String,
    /// Seconds since the epoch when the access token stops working.
    pub expires: u64,
    pub user: String,
    pub name: String,
    pub country: String,
}

static ACCOUNT: Mutex<Option<Account>> = Mutex::new(None);
static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
static BACKOFF_UNTIL: Mutex<u64> = Mutex::new(0);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default()
}

/// Reads the saved account from the data folder, if one is there.
pub fn load(data: &Path) {
    let path = data.join("spotify.json");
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
        .context("Rillune has nowhere to keep the Spotify sign-in")?;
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
fn keep(account: Account) -> Result<Account> {
    save(Some(&account))?;
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = Some(account.clone());
    }
    Ok(account)
}

fn check_client(id: &str) -> Result<()> {
    anyhow::ensure!(!id.trim().is_empty(), "Enter your Spotify client ID first.");
    anyhow::ensure!(
        id.trim().len() <= 64 && id.trim().bytes().all(|b| b.is_ascii_alphanumeric()),
        "That Spotify client ID is not valid."
    );
    Ok(())
}

/// The secret half of PKCE and the value the browser must hand back unchanged.
#[derive(Clone, Debug)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}
impl Pkce {
    pub fn new() -> Result<Self> {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
        let mut bytes = [0u8; 96];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("No randomness for the sign-in: {e}"))?;
        let verifier: String = bytes[..64].iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect();
        let state: String = bytes[64..].iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self { challenge: challenge(&verifier), verifier, state })
    }
}
/// `BASE64URL(SHA256(verifier))`, without padding (RFC 7636).
pub fn challenge(verifier: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
}
pub fn authorize_url(client_id: &str, pkce: &Pkce) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id.trim())
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("state", &pkce.state)
        .append_pair("scope", SCOPES)
        .finish();
    format!("{ACCOUNTS}/authorize?{query}")
}

/// A sign-in under way: the address to open in a browser, and the listener the
/// browser comes back to. Made on the thread that can open a browser; finished on
/// one that may wait.
pub struct Login {
    pub url: String,
    client_id: String,
    pkce: Pkce,
    listener: TcpListener,
}
/// Start a sign-in: claim the port first, so a busy port is said before a browser
/// opens for nothing.
pub fn begin(client_id: &str) -> Result<Login> {
    check_client(client_id)?;
    let listener = TcpListener::bind(("127.0.0.1", PORT)).with_context(|| {
        format!("Port {PORT} is in use, so Spotify has nowhere to send the browser back. Close what uses it and try again.")
    })?;
    listener.set_nonblocking(true)?;
    let pkce = Pkce::new()?;
    Ok(Login { url: authorize_url(client_id, &pkce), client_id: client_id.trim().into(), pkce, listener })
}

/// What came back to the redirect address.
#[derive(Debug, PartialEq)]
pub enum Callback {
    Code(String),
    Refused(String),
    /// Something else (a browser asking for its icon): answer it and keep waiting.
    Other,
}
/// Read the request line the browser sent: `GET /callback?code=…&state=… HTTP/1.1`.
pub fn parse_callback(request: &str, state: &str) -> Callback {
    let Some(target) = request.lines().next().and_then(|line| line.split_whitespace().nth(1)) else {
        return Callback::Other;
    };
    let Ok(url) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Callback::Other;
    };
    if url.path() != "/callback" {
        return Callback::Other;
    }
    let get = |k: &str| url.query_pairs().find(|(key, _)| key == k).map(|(_, v)| v.into_owned());
    if get("state").as_deref() != Some(state) {
        return Callback::Refused("The answer from Spotify did not match this sign-in.".into());
    }
    if let Some(error) = get("error") {
        return Callback::Refused(if error == "access_denied" {
            "The sign-in was turned down in the browser.".into()
        } else {
            format!("Spotify refused the sign-in ({error}).")
        });
    }
    match get("code") {
        Some(code) if !code.is_empty() => Callback::Code(code),
        _ => Callback::Refused("Spotify sent no code back.".into()),
    }
}
fn answer(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Rillune</title><body style=\"font-family:sans-serif;background:#111;color:#eee;display:grid;place-items:center;height:90vh\"><p>{message}</p>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
/// Wait for the browser, then trade the code for tokens and read who signed in.
pub fn finish(login: Login, ticket: &Ticket) -> Result<Account> {
    let started = Instant::now();
    let code = loop {
        anyhow::ensure!(!ticket.canceled(), "Sign-in canceled.");
        anyhow::ensure!(started.elapsed() < SIGN_IN_WAIT, "The browser did not come back in time. Start again.");
        match login.listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buffer = [0u8; 8192];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                match parse_callback(&request, &login.pkce.state) {
                    Callback::Code(code) => {
                        answer(&mut stream, "200 OK", "Rillune is signed in to Spotify. You can close this tab.");
                        break code;
                    }
                    Callback::Refused(why) => {
                        answer(&mut stream, "400 Bad Request", &why);
                        anyhow::bail!(why);
                    }
                    Callback::Other => answer(&mut stream, "404 Not Found", "Nothing here."),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.into()),
        }
    };
    let (status, v) = form(&[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", REDIRECT),
        ("client_id", &login.client_id),
        ("code_verifier", &login.pkce.verifier),
    ])?;
    anyhow::ensure!(
        status == 200,
        "Spotify would not finish the sign-in ({}). Check that {REDIRECT} is a redirect URI of your app.",
        v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("no reason given")
    );
    let mut account = Account {
        client_id: login.client_id,
        access: v["access_token"].as_str().unwrap_or_default().into(),
        refresh: v["refresh_token"].as_str().unwrap_or_default().into(),
        expires: now() + v["expires_in"].as_u64().unwrap_or(3600),
        ..Account::default()
    };
    anyhow::ensure!(!account.access.is_empty() && !account.refresh.is_empty(), "Spotify sent no tokens back.");
    let me = request(&account, "me", &[])?.1;
    account.user = me["id"].as_str().unwrap_or_default().into();
    account.name = me["display_name"].as_str().unwrap_or_default().into();
    account.country = me["country"].as_str().unwrap_or_default().into();
    keep(account)
}

fn form(fields: &[(&str, &str)]) -> Result<(u16, Value)> {
    let body: String = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields.iter()).finish();
    let response = http::client()
        .post(format!("{ACCOUNTS}/api/token"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let status = response.status().as_u16();
    let bytes = http::body(response, 1024 * 1024)?;
    Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
}

/// A working access token, renewed when it is about to run out.
fn token() -> Result<Account> {
    let account = account().context("Sign in to Spotify under Connections first.")?;
    if account.expires > now() + 60 {
        return Ok(account);
    }
    renew(account)
}
fn renew(mut account: Account) -> Result<Account> {
    let (status, v) = form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &account.refresh),
        ("client_id", &account.client_id),
    ])?;
    if status != 200 {
        if matches!(status, 400 | 401) {
            let _ = sign_out();
            anyhow::bail!("The Spotify sign-in has ended. Sign in again under Connections.");
        }
        anyhow::bail!("Spotify could not renew the sign-in ({status}).");
    }
    account.access = v["access_token"].as_str().unwrap_or_default().into();
    // Spotify may rotate the refresh token; the new one replaces the old.
    if let Some(r) = v["refresh_token"].as_str().filter(|r| !r.is_empty()) {
        account.refresh = r.into();
    }
    account.expires = now() + v["expires_in"].as_u64().unwrap_or(3600);
    keep(account)
}

fn request(account: &Account, path: &str, params: &[(&str, String)]) -> Result<(u16, Value)> {
    let mut address = url::Url::parse(&format!("{API}/{path}"))?;
    if !params.is_empty() {
        let mut pairs = address.query_pairs_mut();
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
    let wait = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let bytes = http::body(response, 8 * 1024 * 1024)?;
    if status == 429 {
        let wait = wait.unwrap_or(30).clamp(1, 600);
        if let Ok(mut g) = BACKOFF_UNTIL.lock() {
            *g = now() + wait;
        }
        anyhow::bail!("Spotify asked Rillune to slow down. Try again in {wait} seconds.");
    }
    Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
}

/// One API call, with the token renewed once if Spotify no longer takes it.
fn get(path: &str, params: &[(&str, String)], ticket: &Ticket) -> Result<Value> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let until = BACKOFF_UNTIL.lock().map(|g| *g).unwrap_or(0);
    anyhow::ensure!(now() >= until, "Spotify asked Rillune to slow down. Try again in {} seconds.", until - now());
    let mut account = token()?;
    let (mut status, mut v) = request(&account, path, params)?;
    if status == 401 {
        account = renew(account)?;
        (status, v) = request(&account, path, params)?;
    }
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    anyhow::ensure!(
        (200..300).contains(&status),
        "{}",
        v["error"]["message"]
            .as_str()
            .map(|m| format!("Spotify: {m} ({status})."))
            .unwrap_or_else(|| format!("Spotify answered with an error ({status})."))
    );
    Ok(v)
}

/// Follow `next` links from a paged answer, gathering `items` (or `pick(page)`), up to `cap`.
fn pages(path: &str, params: &[(&str, String)], cap: usize, ticket: &Ticket, pick: fn(&Value) -> &Value) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut page = get(path, params, ticket)?;
    loop {
        let body = pick(&page);
        out.extend(body["items"].as_array().into_iter().flatten().cloned());
        let next = body["next"].as_str().unwrap_or_default();
        if out.len() >= cap || next.is_empty() || ticket.canceled() {
            break;
        }
        // `next` is a full address on the API; only its path and query are taken.
        let Some(rest) = next.strip_prefix(&format!("{API}/")) else { break };
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let params: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
        let params: Vec<(&str, String)> = params.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        page = get(path, &params, ticket)?;
    }
    out.truncate(cap);
    Ok(out)
}

fn largest_image(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .max_by_key(|i| i["width"].as_u64().unwrap_or(0))
        .and_then(|i| i["url"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// One Spotify track, as a Rillune song. Episodes, local files and tracks with no
/// id are left out.
pub fn track(v: &Value) -> Option<Track> {
    let id = v["id"].as_str().filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))?;
    if v["type"].as_str().is_some_and(|t| t != "track") || v["is_local"].as_bool() == Some(true) {
        return None;
    }
    let artists: Vec<&str> = v["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    Some(Track {
        id: format!("spotify:{id}"),
        title: v["name"].as_str().unwrap_or_default().chars().take(300).collect(),
        artist: artists.join(", ").chars().take(180).collect(),
        album: v["album"]["name"].as_str().unwrap_or_default().chars().take(300).collect(),
        source: SOURCE.into(),
        location: format!("https://open.spotify.com/track/{id}"),
        thumbnail: largest_image(&v["album"]["images"]),
        duration: v["duration_ms"].as_f64().unwrap_or_default() / 1000.,
        source_id: id.into(),
        artist_id: v["artists"][0]["id"].as_str().unwrap_or_default().into(),
        album_id: v["album"]["id"].as_str().unwrap_or_default().into(),
        isrc: v["external_ids"]["isrc"].as_str().unwrap_or_default().to_uppercase(),
        explicit: v["explicit"].as_bool().unwrap_or(false),
        ..Track::default()
    })
}
fn tracks(items: &[Value]) -> Vec<Track> {
    // Liked songs and playlist items wrap the track; search answers do not.
    items.iter().filter_map(|i| if i["track"].is_object() { track(&i["track"]) } else { track(i) }).collect()
}
fn playlist_card(v: &Value) -> Option<Card> {
    let id = v["id"].as_str().filter(|id| !id.is_empty())?;
    let owner = v["owner"]["display_name"].as_str().unwrap_or_default();
    let count = v["tracks"]["total"].as_u64().or(v["items"]["total"].as_u64());
    Some(Card {
        kind: Kind::Playlist,
        id: format!("spotify-playlist:{id}"),
        title: v["name"].as_str().unwrap_or_default().into(),
        subtitle: match count {
            Some(n) if owner.is_empty() => format!("{n} songs"),
            Some(n) => format!("{owner} · {n} songs"),
            None => owner.into(),
        },
        thumbnail: largest_image(&v["images"]),
        track: None,
    })
}
fn artist_card(v: &Value) -> Option<Card> {
    let id = v["id"].as_str().filter(|id| !id.is_empty())?;
    Some(Card {
        kind: Kind::Artist,
        id: format!("spotify-artist:{id}"),
        title: v["name"].as_str().unwrap_or_default().into(),
        subtitle: "Artist".into(),
        thumbnail: largest_image(&v["images"]),
        track: None,
    })
}
fn album_card(v: &Value) -> Option<Card> {
    let id = v["id"].as_str().filter(|id| !id.is_empty())?;
    let year = v["release_date"].as_str().unwrap_or_default().get(..4).unwrap_or_default();
    Some(Card {
        kind: if v["album_type"] == "single" { Kind::Single } else { Kind::Album },
        id: format!("spotify-album:{id}"),
        title: v["name"].as_str().unwrap_or_default().into(),
        subtitle: year.into(),
        thumbnail: largest_image(&v["images"]),
        track: None,
    })
}

/// The account's liked songs, newest first.
pub fn liked(ticket: &Ticket) -> Result<Vec<Track>> {
    Ok(tracks(&pages("me/tracks", &[("limit", "50".into())], 2000, ticket, |v| v)?))
}
/// The account's playlists, its own and the ones it follows.
pub fn playlists(ticket: &Ticket) -> Result<Vec<Card>> {
    Ok(pages("me/playlists", &[("limit", "50".into())], 500, ticket, |v| v)?.iter().filter_map(playlist_card).collect())
}
/// The artists the account follows.
pub fn followed_artists(ticket: &Ticket) -> Result<Vec<Card>> {
    let mut out = Vec::new();
    let mut after = String::new();
    loop {
        let mut params = vec![("type", "artist".to_string()), ("limit", "50".to_string())];
        if !after.is_empty() {
            params.push(("after", after.clone()));
        }
        let v = get("me/following", &params, ticket)?;
        out.extend(v["artists"]["items"].as_array().into_iter().flatten().filter_map(artist_card));
        after = v["artists"]["cursors"]["after"].as_str().unwrap_or_default().into();
        if after.is_empty() || out.len() >= 500 || ticket.canceled() {
            break;
        }
    }
    Ok(out)
}
/// Songs, artists and playlists matching a query.
pub fn search(query: &str, ticket: &Ticket) -> Result<Found> {
    let query: String = query.trim().chars().filter(|c| !c.is_control()).take(180).collect();
    if query.is_empty() {
        return Ok(Found::default());
    }
    let v = get("search", &[("q", query), ("type", "track,artist,playlist,album".into()), ("limit", "20".into())], ticket)?;
    Ok(parse_search(&v))
}
pub fn parse_search(v: &Value) -> Found {
    let list = |key: &str| v[key]["items"].as_array().cloned().unwrap_or_default();
    let mut cards: Vec<Card> = list("artists").iter().filter_map(artist_card).collect();
    cards.extend(list("albums").iter().filter_map(album_card));
    cards.extend(list("playlists").iter().filter_map(playlist_card));
    Found { tracks: tracks(&list("tracks")), cards }
}
/// Full tracks (with their ISRC) for up to fifty ids at a time.
fn full_tracks(ids: &[String], ticket: &Ticket) -> Result<Vec<Track>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(50) {
        let v = get("tracks", &[("ids", chunk.join(","))], ticket)?;
        out.extend(v["tracks"].as_array().into_iter().flatten().filter_map(track));
    }
    Ok(out)
}
fn key<'a>(id: &'a str, prefix: &str) -> Result<&'a str> {
    let key = id.strip_prefix(prefix).context("That Spotify page id is not valid")?;
    anyhow::ensure!(
        !key.is_empty() && key.len() <= 64 && key.bytes().all(|b| b.is_ascii_alphanumeric()),
        "That Spotify page id is not valid"
    );
    Ok(key)
}
/// A page to open: the listener's library (`spotify-library`), liked songs
/// (`spotify-liked`), a playlist, an artist or a record.
pub fn page(id: &str, ticket: &Ticket) -> Result<Page> {
    let mut page = if id == "spotify-library" {
        let me = account().map(|a| a.name).unwrap_or_default();
        Page {
            kind: Kind::Playlist,
            title: "Your Spotify".into(),
            subtitle: me,
            detail: "Liked songs, then your playlists and the artists you follow".into(),
            tracks: liked(ticket)?,
            shelves: vec![
                Shelf { title: "Your playlists".into(), cards: playlists(ticket).unwrap_or_default(), more: String::new() },
                Shelf { title: "Artists you follow".into(), cards: followed_artists(ticket).unwrap_or_default(), more: String::new() },
            ],
            ..Page::default()
        }
    } else if id == "spotify-liked" {
        Page { kind: Kind::Playlist, title: "Liked Songs".into(), subtitle: "Spotify".into(), tracks: liked(ticket)?, ..Page::default() }
    } else if id.starts_with("spotify-playlist:") {
        let key = key(id, "spotify-playlist:")?;
        let v = get(&format!("playlists/{key}"), &[("fields", "name,description,owner(display_name),images".into())], ticket)?;
        let items = pages(&format!("playlists/{key}/tracks"), &[("limit", "100".into())], 5000, ticket, |v| v)?;
        Page {
            kind: Kind::Playlist,
            title: v["name"].as_str().unwrap_or_default().into(),
            subtitle: v["owner"]["display_name"].as_str().unwrap_or_default().into(),
            description: v["description"].as_str().unwrap_or_default().into(),
            thumbnail: largest_image(&v["images"]),
            tracks: tracks(&items),
            ..Page::default()
        }
    } else if id.starts_with("spotify-artist:") {
        let key = key(id, "spotify-artist:")?;
        let artist = get(&format!("artists/{key}"), &[], ticket)?;
        let market = account().map(|a| a.country).filter(|c| !c.is_empty()).unwrap_or_else(|| "US".into());
        let top = get(&format!("artists/{key}/top-tracks"), &[("market", market)], ticket)?;
        let albums = get(&format!("artists/{key}/albums"), &[("include_groups", "album,single".into()), ("limit", "50".into())], ticket)
            .unwrap_or(Value::Null);
        Page {
            kind: Kind::Artist,
            title: artist["name"].as_str().unwrap_or_default().into(),
            detail: artist["followers"]["total"].as_u64().map(|n| format!("{n} followers")).unwrap_or_default(),
            thumbnail: largest_image(&artist["images"]),
            tracks: top["tracks"].as_array().into_iter().flatten().filter_map(track).collect(),
            shelves: vec![Shelf {
                title: "Records".into(),
                cards: albums["items"].as_array().into_iter().flatten().filter_map(album_card).collect(),
                more: String::new(),
            }],
            ..Page::default()
        }
    } else if id.starts_with("spotify-album:") {
        let key = key(id, "spotify-album:")?;
        let album = get(&format!("albums/{key}"), &[], ticket)?;
        // A record's own track list leaves out the ISRC, which the match to TIDAL
        // leans on, so the full tracks are read as well.
        let ids: Vec<String> = album["tracks"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["id"].as_str().map(str::to_owned))
            .collect();
        Page {
            kind: Kind::Album,
            title: album["name"].as_str().unwrap_or_default().into(),
            subtitle: album["artists"][0]["name"].as_str().unwrap_or_default().into(),
            detail: album["release_date"].as_str().unwrap_or_default().get(..4).unwrap_or_default().into(),
            thumbnail: largest_image(&album["images"]),
            tracks: full_tracks(&ids, ticket)?,
            ..Page::default()
        }
    } else {
        anyhow::bail!("That Spotify page id is not valid");
    };
    page.id = id.into();
    Ok(page)
}

/// How a Spotify song was matched to something that plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Basis {
    /// The same recording: the ISRC agrees.
    Isrc,
    /// The closest by title, artist and length.
    Score(f64),
}
/// The best stand-in for `wanted` among `candidates`: the same ISRC first, then the
/// closest match scoring at least `threshold`.
pub fn pick(wanted: &Track, candidates: &[Track], threshold: f64) -> Option<(Track, Basis)> {
    if !wanted.isrc.is_empty()
        && let Some(same) = candidates.iter().find(|c| c.isrc.eq_ignore_ascii_case(&wanted.isrc))
    {
        return Some((same.clone(), Basis::Isrc));
    }
    candidates
        .iter()
        .map(|c| (crate::provider::match_score(wanted, c), c))
        .filter(|(s, _)| *s >= threshold)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(s, c)| (c.clone(), Basis::Score(s)))
}
/// Find a Spotify song on TIDAL, when signed in there.
pub fn resolve_tidal(wanted: &Track, ticket: &Ticket) -> Result<Option<(Track, Basis)>> {
    use crate::source::tidal;
    if !tidal::signed_in() {
        return Ok(None);
    }
    let mut candidates = Vec::new();
    if !wanted.isrc.is_empty()
        && let Ok(found) = tidal::search(&wanted.isrc, ticket)
    {
        candidates.extend(found.tracks);
    }
    if !candidates.iter().any(|c| c.isrc.eq_ignore_ascii_case(&wanted.isrc)) {
        candidates.extend(tidal::search(&format!("{} {}", wanted.artist, wanted.title), ticket)?.tracks);
    }
    Ok(pick(wanted, &candidates, 0.6))
}
/// Find a Spotify song on YouTube Music. Its search finds a recording by ISRC
/// more often than not; the name is asked as well and the closest answer wins.
pub fn resolve_music(wanted: &Track, ticket: &Ticket) -> Result<Option<(Track, Basis)>> {
    use crate::source::{Filter, ytm};
    let mut candidates = Vec::new();
    if !wanted.isrc.is_empty()
        && let Ok(found) = ytm::search(&wanted.isrc, Filter::Songs, ticket)
    {
        candidates.extend(found.tracks.into_iter().take(3));
    }
    candidates.extend(ytm::search(&format!("{} {}", wanted.artist, wanted.title), Filter::Songs, ticket)?.tracks);
    Ok(pick(wanted, &candidates, 0.45))
}
/// What a Spotify song plays from: TIDAL when signed in and found there, otherwise
/// YouTube Music.
pub fn resolve(wanted: &Track, ticket: &Ticket) -> Result<(Track, Basis)> {
    match resolve_tidal(wanted, ticket) {
        Ok(Some(found)) => return Ok(found),
        Err(_) if ticket.canceled() => anyhow::bail!("Canceled"),
        _ => {}
    }
    resolve_music(wanted, ticket)?.with_context(|| format!("\"{}\" was not found on TIDAL or YouTube Music.", wanted.title))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "id": "4iV5W9uYEdYUVa79Axb7Rh", "type": "track", "name": "Weird Fishes/Arpeggi",
            "duration_ms": 318_186, "explicit": false, "is_local": false,
            "external_ids": {"isrc": "gbu4b0700012"},
            "artists": [{"id": "4Z8W4fKeB5YxbusRsdQVPb", "name": "Radiohead"}],
            "album": {"id": "5vkqYmiPBYLaalcmjujWxK", "name": "In Rainbows",
                "images": [{"url": "https://i.scdn.co/small", "width": 64}, {"url": "https://i.scdn.co/large", "width": 640}]}
        })
    }

    #[test]
    fn a_spotify_track_becomes_a_song_that_names_its_recording() {
        let t = track(&sample()).unwrap();
        assert_eq!(t.id, "spotify:4iV5W9uYEdYUVa79Axb7Rh");
        assert_eq!(t.source, SOURCE);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Weird Fishes/Arpeggi", "Radiohead", "In Rainbows"));
        assert_eq!(t.isrc, "GBU4B0700012", "the ISRC is kept, in capitals");
        assert_eq!(t.thumbnail, "https://i.scdn.co/large", "the largest cover");
        assert!((t.duration - 318.186).abs() < 1e-6);
        assert_eq!(t.artist_id, "4Z8W4fKeB5YxbusRsdQVPb");
        // An episode, a local file and a removed track are not songs.
        assert!(track(&json!({"id": "x1", "type": "episode", "name": "Talk"})).is_none());
        assert!(track(&json!({"id": "x2", "type": "track", "is_local": true, "name": "Mine"})).is_none());
        assert!(track(&json!({"id": null, "name": "Gone"})).is_none());
        // Liked songs and playlist items wrap the track, with nulls for removed ones.
        let items = vec![json!({"added_at": "2024", "track": sample()}), json!({"track": null}), sample()];
        assert_eq!(tracks(&items).len(), 2);
    }

    #[test]
    fn a_search_answer_reads_songs_artists_records_and_playlists() {
        let v = json!({
            "tracks": {"items": [sample()]},
            "artists": {"items": [{"id": "a1", "name": "Radiohead", "images": []}]},
            "albums": {"items": [{"id": "b1", "name": "In Rainbows", "album_type": "album", "release_date": "2007-10-10", "images": []}]},
            "playlists": {"items": [null, {"id": "p1", "name": "Mix", "owner": {"display_name": "Kai"}, "tracks": {"total": 12}, "images": []}]}
        });
        let found = parse_search(&v);
        assert_eq!(found.tracks.len(), 1);
        let ids: Vec<&str> = found.cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["spotify-artist:a1", "spotify-album:b1", "spotify-playlist:p1"]);
        assert_eq!(found.cards[1].subtitle, "2007");
        assert_eq!(found.cards[2].subtitle, "Kai · 12 songs");
    }

    #[test]
    fn pkce_follows_rfc_7636() {
        // The worked example from RFC 7636, appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let a = Pkce::new().unwrap();
        let b = Pkce::new().unwrap();
        assert_eq!(a.verifier.len(), 64);
        assert_ne!(a.verifier, b.verifier, "a new secret every sign-in");
        assert_ne!(a.state, b.state);
        let link = authorize_url("abc123", &a);
        let url = url::Url::parse(&link).unwrap();
        let get = |k: &str| url.query_pairs().find(|(key, _)| key == k).map(|(_, v)| v.into_owned()).unwrap();
        assert_eq!(url.host_str(), Some("accounts.spotify.com"));
        assert_eq!(get("code_challenge_method"), "S256");
        assert_eq!(get("code_challenge"), a.challenge);
        assert_eq!(get("redirect_uri"), REDIRECT);
        assert!(get("scope").contains("user-library-read"));
        assert!(!link.contains(&a.verifier), "the secret half never leaves the app");
    }

    #[test]
    fn the_callback_is_read_and_checked() {
        let ok = "GET /callback?code=AQB123&state=s1 HTTP/1.1\r\nHost: 127.0.0.1:8898\r\n\r\n";
        assert_eq!(parse_callback(ok, "s1"), Callback::Code("AQB123".into()));
        assert!(matches!(parse_callback(ok, "other"), Callback::Refused(_)), "a forged state is refused");
        let denied = "GET /callback?error=access_denied&state=s1 HTTP/1.1\r\n";
        assert!(matches!(parse_callback(denied, "s1"), Callback::Refused(why) if why.contains("turned down")));
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1\r\n", "s1"), Callback::Other);
        assert_eq!(parse_callback("", "s1"), Callback::Other);
    }

    /// The real listener on the loopback port: a browser asking for its icon gets a
    /// 404 and the wait goes on; a refusal ends the sign-in before Spotify is asked
    /// anything, and the browser is told why.
    #[test]
    fn the_loopback_listener_answers_the_browser() {
        let login = begin("abc123").expect("the port is free");
        let state = login.pkce.state.clone();
        let browser = std::thread::spawn(move || {
            let ask = |line: String| {
                let mut s = TcpStream::connect(("127.0.0.1", PORT)).unwrap();
                write!(s, "{line}\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
                let mut reply = String::new();
                let _ = s.read_to_string(&mut reply);
                reply
            };
            let icon = ask("GET /favicon.ico HTTP/1.1".into());
            let refused = ask(format!("GET /callback?error=access_denied&state={state} HTTP/1.1"));
            (icon, refused)
        });
        let err = finish(login, &Ticket::detached()).unwrap_err().to_string();
        let (icon, refused) = browser.join().unwrap();
        assert!(icon.starts_with("HTTP/1.1 404"), "{icon}");
        assert!(refused.starts_with("HTTP/1.1 400") && refused.contains("turned down"), "{refused}");
        assert!(err.contains("turned down"), "{err}");
        // The port is let go once the sign-in is over.
        drop(begin("abc123").expect("free again"));
    }

    #[test]
    fn a_client_id_is_checked_and_none_is_shipped() {
        assert!(check_client("").is_err());
        assert!(check_client("has space").is_err());
        assert!(check_client("0123abcdef0123abcdef0123abcdef01").is_ok());
        assert!(begin("").is_err());
    }

    #[test]
    fn the_same_recording_wins_over_a_closer_name() {
        let wanted = track(&sample()).unwrap();
        let same = Track { id: "tidal:1".into(), title: "Weird Fishes / Arpeggi (Remastered)".into(), artist: "Radiohead".into(), isrc: "GBU4B0700012".into(), ..Track::default() };
        let named = Track { id: "tidal:2".into(), title: "Weird Fishes/Arpeggi".into(), artist: "Radiohead".into(), duration: 318., isrc: "OTHER".into(), ..Track::default() };
        let (found, basis) = pick(&wanted, &[named.clone(), same.clone()], 0.6).unwrap();
        assert_eq!((found.id.as_str(), basis), ("tidal:1", Basis::Isrc));
        // Without an ISRC match, the closest name and length win, above the bar.
        let (found, basis) = pick(&wanted, &[named.clone()], 0.6).unwrap();
        assert_eq!(found.id, "tidal:2");
        assert!(matches!(basis, Basis::Score(s) if s > 0.9));
        let cover = Track { id: "yt:3".into(), title: "Weird Fishes (karaoke cover)".into(), artist: "Somebody".into(), ..Track::default() };
        assert!(pick(&wanted, &[cover], 0.6).is_none(), "nothing close enough is nothing");
    }

    #[test]
    fn nothing_is_asked_of_spotify_without_a_sign_in() {
        if let Ok(mut slot) = ACCOUNT.lock() {
            *slot = None;
        }
        let err = search("x", &Ticket::detached()).unwrap_err().to_string();
        assert!(err.contains("Sign in"), "{err}");
    }
}
