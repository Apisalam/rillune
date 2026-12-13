//! TIDAL, as TIDAL approved it for Rillune:
//! the listener signs in on TIDAL's own page (authorization code with PKCE, Rillune's own
//! client ID, no secret anywhere), and plays with their own subscription through TIDAL's
//! official interface (`openapi.tidal.com/v2`, its `trackManifests` for the audio).
//!
//! What the approval forbids is refused here, not only in the windows: an encrypted stream is
//! not played until TIDAL has given its licence and method for it; nothing of TIDAL's is kept
//! on the disk but song details and covers; a preview is not passed off as the song; and
//! nothing of it goes to another device or into a download (see `render` and `devices`).
use crate::model::Track;
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const SOURCE: &str = "TIDAL";
const LOGIN: &str = "https://login.tidal.com/authorize";
const TOKEN: &str = "https://auth.tidal.com/v1/oauth2/token";
const API: &str = "https://openapi.tidal.com/v2";
/// What Rillune asks to be allowed: playing, the listener's own library and playlists, search.
const SCOPES: &str = "user.read playback search.read collection.read playlists.read entitlements.read";

/// Whether this build offers TIDAL at all: only one built with Rillune's client ID. TIDAL's
/// approval asks to see a build and its source before Rillune is released with it, so a public
/// build without the ID shows nothing of TIDAL, also not to someone signed in before.
pub const OFFERED: bool = option_env!("RILLUNE_TIDAL_CLIENT_ID").is_some();

/// Rillune's own client ID, from TIDAL's developer portal: put in when Rillune is built, or set
/// in Settings for a build of one's own. A client ID of a public app is not a secret; there is
/// no secret at all.
pub fn client_id(settings: &str) -> Option<String> {
    if !OFFERED {
        return None;
    }
    let set = settings.trim();
    if !set.is_empty() {
        return Some(set.to_owned());
    }
    option_env!("RILLUNE_TIDAL_CLIENT_ID").map(str::to_owned).filter(|s| !s.is_empty())
}

/// The two halves of PKCE: a random verifier kept here, and the challenge sent to TIDAL.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}
fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}
fn random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let _ = getrandom::fill(&mut b);
    b
}
pub fn challenge_of(verifier: &str) -> String {
    b64(&Sha256::digest(verifier.as_bytes()))
}
impl Pkce {
    pub fn new() -> Self {
        let verifier = b64(&random(48));
        Self { challenge: challenge_of(&verifier), verifier, state: b64(&random(16)) }
    }
}
impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

/// The address of TIDAL's own sign-in page, opened in the listener's browser.
pub fn sign_in_url(client: &str, redirect: &str, pkce: &Pkce) -> String {
    let mut u = url::Url::parse(LOGIN).expect("a fixed address");
    u.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("state", &pkce.state);
    u.into()
}

/// A signed-in listener: kept beside the library, and never written anywhere else.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub access: String,
    pub refresh: String,
    /// Unix second when `access` ends.
    pub until: i64,
    pub user: String,
    pub country: String,
    /// The client ID it was signed in with, for renewing it.
    pub client: String,
}
fn account_file(data: &Path) -> PathBuf {
    data.join("tidal.json")
}
impl Account {
    pub fn load(data: &Path) -> Option<Self> {
        std::fs::read(account_file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(|a: &Account| !a.refresh.is_empty())
    }
    pub fn save(&self, data: &Path) -> Result<()> {
        std::fs::write(account_file(data), serde_json::to_vec(self)?)?;
        SIGNED_IN.store(2, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
    pub fn forget(data: &Path) {
        let _ = std::fs::remove_file(account_file(data));
        // Plays not yet reported are never sent under someone else's name.
        super::tidal_log::forget(data);
        super::tidal_kept::forget(data);
        SIGNED_IN.store(1, std::sync::atomic::Ordering::Relaxed);
        // Another account may be given something else.
        ACCESS.store(0, std::sync::atomic::Ordering::Relaxed);
    }
}

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

fn read_token(v: &Value, old: Option<&Account>) -> Result<Account> {
    let access = v["access_token"].as_str().context("TIDAL gave no sign-in")?.to_owned();
    Ok(Account {
        access,
        refresh: v["refresh_token"].as_str().map(str::to_owned).or_else(|| old.map(|o| o.refresh.clone())).unwrap_or_default(),
        until: crate::integrations::unix_now() + v["expires_in"].as_i64().unwrap_or(3600) - 60,
        user: v["user_id"].as_i64().map(|u| u.to_string()).or_else(|| v["user_id"].as_str().map(str::to_owned)).or_else(|| old.map(|o| o.user.clone())).unwrap_or_default(),
        country: v["user"]["countryCode"].as_str().map(str::to_owned).or_else(|| old.map(|o| o.country.clone())).unwrap_or_default(),
        client: old.map(|o| o.client.clone()).unwrap_or_default(),
    })
}

/// The code TIDAL's page sent back, for a sign-in.
/// The listener's country, which the catalogue asks for: the sign-in's answer does not say it.
fn with_country(mut account: Account) -> Account {
    if account.country.is_empty()
        && let Ok(v) = get(&account, "/users/me", &[])
        && let Some(c) = v["data"]["attributes"]["country"].as_str()
    {
        account.country = c.to_owned();
    }
    account
}

pub fn finish_sign_in(client: &str, redirect: &str, code: &str, pkce: &Pkce) -> Result<Account> {
    let answer = crate::source::http::client()
        .post(TOKEN)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form(&[("grant_type", "authorization_code"), ("client_id", client), ("code", code), ("redirect_uri", redirect), ("code_verifier", pkce.verifier.as_str())]))
        .send()?;
    let ok = answer.status().is_success();
    let v: Value = answer.json().unwrap_or_default();
    if !ok {
        bail!("TIDAL did not sign you in: {}", v["error_description"].as_str().or_else(|| v["error"].as_str()).unwrap_or("no reason given"));
    }
    let mut account = read_token(&v, None)?;
    account.client = client.to_owned();
    Ok(with_country(account))
}

/// Where TIDAL's page sends a computer's listener back to: registered with Rillune's app at
/// TIDAL. Only this computer can reach it, and only while a sign-in waits.
pub const DESKTOP_REDIRECT: &str = "http://127.0.0.1:47812/tidal";
/// Where it sends a phone's listener back: the app opens for it.
pub const PHONE_REDIRECT: &str = "rillune://tidal";

/// The code and state in the address TIDAL sent the listener back to.
pub fn returned(target: &str) -> Option<(String, String)> {
    let u = url::Url::parse(&format!("http://127.0.0.1{}", target.trim())).or_else(|_| url::Url::parse(target.trim())).ok()?;
    let get = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    Some((get("code")?, get("state")?))
}

/// Signs in on a computer: TIDAL's page opens in the listener's browser (`open`), and the
/// answer comes back to this computer alone. Waits five minutes at most.
pub fn sign_in_here(client: &str, data: &Path, open: impl FnOnce(&str)) -> Result<Account> {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:47812").context("Another program is using the address TIDAL sends you back to.")?;
    listener.set_nonblocking(true)?;
    let pkce = Pkce::new();
    open(&sign_in_url(client, DESKTOP_REDIRECT, &pkce));
    let began = std::time::Instant::now();
    loop {
        anyhow::ensure!(began.elapsed() < std::time::Duration::from_secs(300), "The TIDAL sign-in was not finished.");
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line)?;
        let target = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
        let answer = |stream: &mut std::net::TcpStream, words: &str| {
            let page = format!("<!doctype html><meta charset=utf-8><title>Rillune</title><body style=\"font:16px system-ui;margin:4em;text-align:center\"><p>{words}</p>");
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        };
        if !target.starts_with("/tidal") {
            answer(&mut stream, "");
            continue;
        }
        if target.contains("error=") {
            answer(&mut stream, "TIDAL did not sign you in. You may close this page.");
            bail!("TIDAL did not sign you in.");
        }
        let Some((code, state)) = returned(&target) else { continue };
        if state != pkce.state {
            answer(&mut stream, "This answer was not for Rillune.");
            continue;
        }
        let account = finish_sign_in(client, DESKTOP_REDIRECT, &code, &pkce);
        answer(&mut stream, if account.is_ok() { "You are signed in to TIDAL. You may close this page and go back to Rillune." } else { "TIDAL did not sign you in. You may close this page." });
        let account = account?;
        account.save(data)?;
        return Ok(account);
    }
}

/// A sign-in that is still good, renewed when it is nearly over.
pub fn fresh(data: &Path) -> Result<Account> {
    let old = Account::load(data).context("Sign in to TIDAL first.")?;
    if crate::integrations::unix_now() < old.until {
        return Ok(old);
    }
    renew(data, &old)
}

/// A new access token now. What TIDAL gives the app (previews or whole songs) is written in
/// the token, so a token from before TIDAL raised it keeps giving previews until it is renewed.
pub fn renew(data: &Path, old: &Account) -> Result<Account> {
    let client = old.client.as_str();
    let answer = crate::source::http::client().post(TOKEN).header("Content-Type", "application/x-www-form-urlencoded").body(form(&[("grant_type", "refresh_token"), ("client_id", client), ("refresh_token", old.refresh.as_str())])).send()?;
    if answer.status().as_u16() == 400 || answer.status().as_u16() == 401 {
        Account::forget(data);
        bail!("TIDAL asks you to sign in again.");
    }
    let v: Value = answer.error_for_status()?.json()?;
    let new = with_country(read_token(&v, Some(old))?);
    new.save(data)?;
    Ok(new)
}

fn get(account: &Account, path: &str, query: &[(&str, &str)]) -> Result<Value> {
    get_with(account, path, query, &[])
}

fn get_with(account: &Account, path: &str, query: &[(&str, &str)], headers: &[(&str, &str)]) -> Result<Value> {
    let mut u = url::Url::parse(&format!("{API}{path}"))?;
    {
        let mut q = u.query_pairs_mut();
        // An empty value is left out: TIDAL reads "include=" as asking for nothing by name.
        for (k, v) in query.iter().filter(|(_, v)| !v.is_empty()) {
            q.append_pair(k, v);
        }
        // The address of a next page already says the country.
        if !account.country.is_empty() && !path.contains("countryCode=") {
            q.append_pair("countryCode", &account.country);
        }
    }
    let mut tries = 0;
    let answer = loop {
        let mut ask = crate::source::http::client().get(u.clone()).bearer_auth(&account.access).header("Accept", "application/vnd.api+json");
        for (k, v) in headers {
            ask = ask.header(*k, *v);
        }
        let answer = ask.send()?;
        // TIDAL counts how often an app asks: wait as long as it says, a few times.
        if answer.status().as_u16() == 429 && tries < 4 {
            tries += 1;
            let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<f64>().ok()).unwrap_or(f64::from(tries)).clamp(0.5, 8.);
            std::thread::sleep(std::time::Duration::from_secs_f64(wait));
            continue;
        }
        break answer;
    };
    match answer.status().as_u16() {
        401 => bail!("TIDAL asks you to sign in again."),
        403 => bail!("Your TIDAL plan does not include this."),
        404 => bail!("TIDAL does not have that here."),
        429 => bail!("TIDAL asks Rillune to wait a moment."),
        _ => {}
    }
    Ok(answer.error_for_status()?.json()?)
}

/// "PT3M45S" as seconds.
pub fn seconds(iso: &str) -> f64 {
    let rest = iso.trim_start_matches("PT");
    let (mut total, mut number) = (0., String::new());
    for c in rest.chars() {
        match c {
            'H' => total += number.parse::<f64>().unwrap_or(0.) * 3600.,
            'M' => total += number.parse::<f64>().unwrap_or(0.) * 60.,
            'S' => total += number.parse::<f64>().unwrap_or(0.),
            _ => {
                number.push(c);
                continue;
            }
        }
        number.clear();
    }
    total
}

/// The songs in a JSON:API answer, with their artists, record and cover from `included`.
fn ids(r: &Value) -> Vec<String> {
    r["data"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// The picture of an album or a playlist, the one nearest 640 pixels: sharp in a panel,
/// not more than it needs.
fn artwork(included: &[Value], item: &Value) -> String {
    picture(included, item, "coverArt")
}
/// The picture an item has under a relationship (`coverArt`, or `profileArt` for an artist).
fn picture(included: &[Value], item: &Value, relation: &str) -> String {
    ids(&item["relationships"][relation])
        .first()
        .and_then(|a| included.iter().find(|i| i["type"] == "artworks" && i["id"] == a.as_str()))
        .and_then(|art| {
            let files = art["attributes"]["files"].as_array()?;
            files.iter().min_by_key(|f| (f["meta"]["width"].as_i64().unwrap_or(0) - 640).abs()).and_then(|f| f["href"].as_str().map(str::to_owned))
        })
        .unwrap_or_default()
}

/// The names of an item's artists, as one line.
fn artists_of(included: &[Value], item: &Value) -> String {
    ids(&item["relationships"]["artists"])
        .iter()
        .filter_map(|x| included.iter().find(|i| i["type"] == "artists" && i["id"] == x.as_str()))
        .filter_map(|x| x["attributes"]["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn tracks_of(v: &Value) -> Vec<Track> {
    let included = v["included"].as_array().cloned().unwrap_or_default();
    let find = |kind: &str, id: &str| included.iter().find(|i| i["type"] == kind && i["id"] == id).cloned();
    let cover = |album: &Value| artwork(&included, album);
    included
        .iter()
        .filter(|i| i["type"] == "tracks")
        .map(|t| {
            let id = t["id"].as_str().unwrap_or_default();
            let a = &t["attributes"];
            let album = ids(&t["relationships"]["albums"]).first().and_then(|x| find("albums", x));
            Track {
                id: format!("tidal:{id}"),
                source_id: id.to_owned(),
                title: a["title"].as_str().unwrap_or_default().to_owned(),
                artist: artists_of(&included, t),
                album: album.as_ref().and_then(|x| x["attributes"]["title"].as_str()).unwrap_or_default().to_owned(),
                // Pages of TIDAL's own, so that the record and the artist open on TIDAL.
                album_id: album.as_ref().and_then(|x| x["id"].as_str()).map(|x| format!("tidal:album:{x}")).unwrap_or_default(),
                artist_id: ids(&t["relationships"]["artists"]).first().map(|x| format!("tidal:artist:{x}")).unwrap_or_default(),
                duration: seconds(a["duration"].as_str().unwrap_or_default()),
                isrc: a["isrc"].as_str().unwrap_or_default().to_owned(),
                explicit: a["explicit"].as_bool().unwrap_or(false),
                quality: a["mediaTags"].as_array().map(|m| m.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
                thumbnail: album.as_ref().map(cover).unwrap_or_default(),
                source: SOURCE.into(),
                location: format!("https://tidal.com/browse/track/{id}"),
                ..Track::default()
            }
        })
        .filter(|t| !t.title.is_empty())
        .collect()
}

/// An answer's songs in the order of its `data`, as a collection or a playlist lists them.
pub fn tracks_in_order(v: &Value) -> Vec<Track> {
    let mut found = tracks_of(v);
    if let Some(order) = v["data"].as_array() {
        let at = |id: &str| order.iter().position(|d| d["id"] == id).unwrap_or(usize::MAX);
        found.sort_by_key(|t| at(&t.source_id));
    }
    found
}

/// A list of TIDAL's with every page of it, up to `most` entries: TIDAL gives twenty at a time.
fn pages(account: &Account, path: &str, include: &str, most: usize) -> Result<Value> {
    let mut v = get(account, path, &[("include", include)])?;
    let mut next = v["links"]["next"].as_str().map(str::to_owned);
    while let Some(n) = next.take() {
        if v["data"].as_array().map_or(0, Vec::len) >= most {
            break;
        }
        let more = get(account, &n, &[])?;
        for key in ["data", "included"] {
            if let (Some(all), Some(new)) = (v[key].as_array_mut(), more[key].as_array()) {
                all.extend(new.iter().cloned());
            }
        }
        next = more["links"]["next"].as_str().map(str::to_owned);
    }
    Ok(v)
}

const SONGS: &str = "items,items.artists,items.albums,items.albums.coverArt";

/// The cards of the listener's playlists or albums on TIDAL, in TIDAL's own order.
fn listed(account: &Account, path: &str, include: &str, kind: crate::source::Kind, kind_name: &str) -> Vec<crate::source::Card> {
    let Ok(v) = get(account, path, &[("include", include)]) else { return Vec::new() };
    let included = v["included"].as_array().cloned().unwrap_or_default();
    cards(&included, &ids(&v), kind, kind_name)
}

/// Cards of TIDAL's albums, playlists or artists, in the order given, each once: a record
/// TIDAL has in several versions under one title is shown once, the first.
fn cards(included: &[Value], order: &[String], kind: crate::source::Kind, kind_name: &str) -> Vec<crate::source::Card> {
    use crate::source::Kind;
    let mut seen = std::collections::HashSet::new();
    order
        .iter()
        .filter_map(|id| included.iter().find(|i| i["type"] == kind_name && i["id"] == id.as_str()))
        .map(|item| {
            let a = &item["attributes"];
            let id = item["id"].as_str().unwrap_or_default();
            let by = artists_of(included, item);
            let (thumbnail, subtitle) = match kind {
                Kind::Artist => (picture(included, item, "profileArt"), "Artist".to_owned()),
                Kind::Playlist => (artwork(included, item), if by.is_empty() { "Playlist".into() } else { by }),
                _ => {
                    let year = a["releaseDate"].as_str().and_then(|d| d.get(..4)).unwrap_or_default();
                    let line = [by.as_str(), year].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                    (artwork(included, item), line)
                }
            };
            crate::source::Card {
                kind,
                id: format!("tidal:{}:{id}", kind.label().to_lowercase()),
                title: a["title"].as_str().or(a["name"].as_str()).unwrap_or_default().trim().to_owned(),
                subtitle,
                thumbnail,
                track: None,
            }
        })
        .filter(|c| !c.title.is_empty() && seen.insert((c.title.to_lowercase(), c.subtitle.to_lowercase())))
        .collect()
}

/// How many follow an artist on TIDAL, in words: "8,412 followers", "1.2M followers".
fn followers(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => "1 follower".into(),
        n if n >= 1_000_000 => format!("{:.1}M followers", n as f64 / 1e6).replace(".0M", "M"),
        n if n >= 10_000 => format!("{}K followers", n / 1000),
        n => format!("{},{:03} followers", n / 1000, n % 1000).trim_start_matches("0,").to_owned(),
    }
}

/// The artists, records and playlists TIDAL finds for a search.
pub fn search_cards(account: &Account, query: &str) -> Result<Vec<crate::source::Card>> {
    use crate::source::Kind;
    let v = get(
        account,
        "/searchResults",
        &[("filter[query]", query), ("include", "artists,artists.profileArt,albums,albums.artists,albums.coverArt,playlists,playlists.coverArt")],
    )?;
    let included = v["included"].as_array().cloned().unwrap_or_default();
    // The answer is one result, given as a list of one.
    let result = if v["data"].is_array() { &v["data"][0] } else { &v["data"] };
    let rel = |name: &str| ids(&result["relationships"][name]).into_iter().take(12).collect::<Vec<_>>();
    let mut all = cards(&included, &rel("artists"), Kind::Artist, "artists");
    all.extend(cards(&included, &rel("albums"), Kind::Album, "albums"));
    all.extend(cards(&included, &rel("playlists"), Kind::Playlist, "playlists"));
    Ok(all)
}

fn playlists(account: &Account) -> Vec<crate::source::Card> {
    listed(account, "/userCollectionPlaylists/me/relationships/items", "items,items.coverArt", crate::source::Kind::Playlist, "playlists")
}

fn albums(account: &Account) -> Vec<crate::source::Card> {
    listed(account, "/userCollectionAlbums/me/relationships/items", "items,items.artists,items.coverArt", crate::source::Kind::Album, "albums")
}

/// The most favourites counted for the card: past it, the card says "100+ songs".
const COUNTED: usize = 100;

/// "40 songs", or "100+ songs" when there are more than are counted.
fn favourites_count(n: usize, more: bool) -> String {
    match n {
        1 => "1 song".into(),
        _ if more => format!("{n}+ songs"),
        _ => format!("{n} songs"),
    }
}

/// The listener's own TIDAL, as one row: Favourites first, as one card, then their
/// playlists and albums. Nothing at all when they have none.
pub fn yours(account: &Account) -> Vec<crate::source::Shelf> {
    use crate::source::{Card, Kind, Shelf};
    let mut cards = Vec::new();
    // Only the songs' ids, to count them: the songs themselves come when it is opened.
    if let Ok(v) = pages(account, "/userCollectionTracks/me/relationships/items", "", COUNTED) {
        let songs = ids(&v);
        if let Some(first) = songs.first() {
            learn_access(account, first);
            let more = songs.len() >= COUNTED && v["links"]["next"].is_string();
            cards.push(Card { kind: Kind::Playlist, id: "tidal:favourites".into(), title: "Favourites".into(), subtitle: favourites_count(songs.len().min(COUNTED), more), thumbnail: String::new(), track: None });
        }
    }
    cards.extend(playlists(account));
    cards.extend(albums(account));
    if cards.is_empty() {
        return Vec::new();
    }
    vec![Shelf { title: "Your collection".into(), cards, more: "tidal:collection".into() }]
}

/// A page of TIDAL's, opened: `tidal:collection`, `tidal:favourites`, `tidal:playlist:<id>`,
/// `tidal:album:<id>` or `tidal:artist:<id>`.
pub fn page(account: &Account, key: &str) -> Result<crate::source::Page> {
    use crate::source::{Kind, Page};
    let mut parts = key.splitn(3, ':').skip(1);
    let (what, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let mut p = Page { id: key.to_owned(), ..Page::default() };
    match what {
        "favourites" => {
            p.kind = Kind::Playlist;
            p.title = "Favourites".into();
            p.subtitle = "Songs you added to your collection on TIDAL".into();
            p.tracks = tracks_in_order(&pages(account, "/userCollectionTracks/me/relationships/items", SONGS, 1000)?);
        }
        // Everything of theirs on one page: the songs, and their playlists and albums below.
        "collection" => {
            p.kind = Kind::Playlist;
            p.title = "Your collection".into();
            p.subtitle = "Your favourites, playlists and albums on TIDAL".into();
            p.tracks = tracks_in_order(&pages(account, "/userCollectionTracks/me/relationships/items", SONGS, 1000)?);
            for (title, cards) in [("Playlists", playlists(account)), ("Albums", albums(account))] {
                if !cards.is_empty() {
                    p.shelves.push(crate::source::Shelf { title: title.into(), cards, more: String::new() });
                }
            }
        }
        // An artist as TIDAL has them: their most played songs, their records, and who is like them.
        "artist" => {
            let head = get(account, &format!("/artists/{id}"), &[("include", "profileArt")])?;
            let included = head["included"].as_array().cloned().unwrap_or_default();
            p.kind = Kind::Artist;
            p.title = head["data"]["attributes"]["name"].as_str().unwrap_or_default().trim().to_owned();
            p.subtitle = followers(head["data"]["attributes"]["numberOfFollowers"].as_u64().unwrap_or(0));
            p.thumbnail = picture(&included, &head["data"], "profileArt");
            let songs = get(
                account,
                &format!("/artists/{id}/relationships/tracks"),
                &[("collapseBy", "FINGERPRINT"), ("include", "tracks,tracks.artists,tracks.albums,tracks.albums.coverArt")],
            )?;
            p.tracks = tracks_in_order(&songs);
            for (title, relation, kind, kind_name, include) in [
                ("Albums", "albums", Kind::Album, "albums", "albums,albums.coverArt,albums.artists"),
                ("Fans also like", "similarArtists", Kind::Artist, "artists", "similarArtists,similarArtists.profileArt"),
            ] {
                let Ok(v) = get(account, &format!("/artists/{id}/relationships/{relation}"), &[("include", include)]) else { continue };
                let included = v["included"].as_array().cloned().unwrap_or_default();
                let cards = cards(&included, &ids(&v), kind, kind_name);
                if !cards.is_empty() {
                    p.shelves.push(crate::source::Shelf { title: title.into(), cards, more: String::new() });
                }
            }
        }
        "playlist" | "album" => {
            let plural = if what == "album" { "albums" } else { "playlists" };
            let head = get(account, &format!("/{plural}/{id}"), &[("include", if what == "album" { "coverArt,artists" } else { "coverArt" })])?;
            let included = head["included"].as_array().cloned().unwrap_or_default();
            let a = &head["data"]["attributes"];
            p.kind = if what == "album" { Kind::Album } else { Kind::Playlist };
            p.title = a["title"].as_str().or(a["name"].as_str()).unwrap_or_default().trim().to_owned();
            p.subtitle = if what == "album" { artists_of(&included, &head["data"]) } else { a["description"].as_str().unwrap_or_default().to_owned() };
            p.detail = a["releaseDate"].as_str().unwrap_or_default().to_owned();
            p.thumbnail = artwork(&included, &head["data"]);
            p.tracks = tracks_in_order(&pages(account, &format!("/{plural}/{id}/relationships/items"), SONGS, 1000)?);
        }
        _ => bail!("TIDAL does not have that here."),
    }
    Ok(p)
}

/// Songs for a search, as the listener's own TIDAL finds them.
pub fn search(account: &Account, query: &str) -> Result<Vec<Track>> {
    let v = get(account, "/searchResults", &[("filter[query]", query), ("include", "tracks,tracks.artists,tracks.albums,tracks.albums.coverArt")])?;
    Ok(tracks_of(&v))
}

/// How a song is to be played, as TIDAL's interface says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub uri: String,
    pub formats: Vec<String>,
    /// A licence is needed to play it: only with the one TIDAL provides.
    pub encrypted: bool,
    /// A short preview instead of the song: the listener's plan does not include it.
    pub preview: Option<String>,
    pub replay_gain: Option<f32>,
    /// The manifest itself, when TIDAL sent it in the answer (`uriScheme=DATA`).
    pub mpd: String,
    /// The playback session it was asked in: sent again with every piece of the song, and
    /// named in its play log.
    pub session: String,
}

/// What a DASH manifest says of its sound: seconds, sample rate, bits and kilobits a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sound {
    pub seconds: f64,
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub kbps: u32,
}

pub fn sound_of(mpd: &str) -> Sound {
    let value = |name: &str| -> Option<&str> {
        let key = format!("{name}=\"");
        let at = mpd.find(&key)? + key.len();
        Some(&mpd[at..at + mpd[at..].find('"')?])
    };
    // TIDAL names a representation "FLAC,44100,16".
    let bits = value("Representation id").and_then(|id| id.split(',').nth(2)?.parse().ok()).unwrap_or(0);
    Sound {
        seconds: value("mediaPresentationDuration").map(seconds).unwrap_or(0.),
        sample_rate: value("audioSamplingRate").and_then(|r| r.parse().ok()).unwrap_or(0),
        bit_depth: bits,
        kbps: value("bandwidth").and_then(|b| b.parse::<u32>().ok()).map_or(0, |b| b / 1000),
    }
}

/// What TIDAL gives Rillune's app: not known yet (0), 30-second previews (1), whole songs (2).
/// TIDAL decides it for the app, not for the listener: a new app gets previews until TIDAL
/// raises its access, and then whole songs play with no change here.
static ACCESS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub fn previews_only() -> bool {
    ACCESS.load(std::sync::atomic::Ordering::Relaxed) == 1
}

/// Asks TIDAL once what it gives the app, with one song's manifest, so that the window can
/// say it before anything is played. Nothing of the song is fetched.
pub fn learn_access(account: &Account, id: &str) {
    if ACCESS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        let _ = manifest(account, id, crate::source::Quality::Low, true);
    }
}

/// A new playback session's id, as TIDAL's own Player sends with every manifest it asks for.
fn session_id() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub fn manifest_of(v: &Value) -> Manifest {
    let a = &v["data"]["attributes"];
    Manifest {
        uri: a["uri"].as_str().unwrap_or_default().to_owned(),
        formats: a["formats"].as_array().map(|f| f.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default(),
        encrypted: a["drmData"].is_object() && !a["drmData"]["drmSystem"].as_str().unwrap_or_default().is_empty(),
        preview: (a["trackPresentation"] == "PREVIEW").then(|| a["previewReason"].as_str().unwrap_or("PREVIEW").to_owned()),
        replay_gain: a["trackAudioNormalizationData"]["replayGain"].as_f64().map(|g| g as f32),
        mpd: a["uri"]
            .as_str()
            .and_then(|u| u.strip_prefix("data:"))
            .and_then(|u| u.split_once(";base64,"))
            .and_then(|(_, data)| base64::engine::general_purpose::STANDARD.decode(data.trim()).ok())
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default(),
        session: String::new(),
    }
}

/// The song's manifest, in the best quality the listener's plan has: TIDAL leaves out of
/// `formats` what the account may not play, so asking for all of them is asking for theirs.
/// What each quality asks TIDAL for, best first; TIDAL answers with the best of them the
/// listener's plan allows.
pub fn formats(quality: crate::source::Quality) -> &'static str {
    use crate::source::Quality;
    match quality {
        Quality::Max => "FLAC_HIRES,FLAC,AACLC,HEAACV1",
        Quality::High => "FLAC,AACLC,HEAACV1",
        Quality::Medium => "AACLC,HEAACV1",
        Quality::Low => "HEAACV1",
    }
}

/// How each quality is called and what it is, as the picker at the top says it.
pub fn quality_names(quality: crate::source::Quality) -> (&'static str, &'static str) {
    use crate::source::Quality;
    match quality {
        Quality::Max => ("Max", "FLAC up to 24-bit/192 kHz"),
        Quality::High => ("Lossless", "FLAC 16-bit/44.1 kHz"),
        Quality::Medium => ("High", "AAC 320 kbps"),
        Quality::Low => ("Low", "AAC 96 kbps"),
    }
}

/// The song's manifest. A preview is given only when `preview` allows it: a song asked for
/// from TIDAL may play as one, marked as such; a song from elsewhere never turns into one.
pub fn manifest(account: &Account, id: &str, quality: crate::source::Quality, preview: bool) -> Result<Manifest> {
    let formats = formats(quality);
    let session = session_id();
    let query = [("manifestType", "MPEG_DASH"), ("formats", formats), ("uriScheme", "DATA"), ("usage", "PLAYBACK"), ("adaptive", "false")];
    let v = get_with(account, &format!("/trackManifests/{id}"), &query, &[("x-playback-session-id", &session)]).map_err(|e| {
        if e.to_string().contains("500") {
            PLAYS.store(false, std::sync::atomic::Ordering::Relaxed);
            anyhow::anyhow!("TIDAL could not give this song just now.")
        } else {
            e
        }
    })?;
    let mut m = manifest_of(&v);
    m.session = session;
    use std::sync::atomic::Ordering::Relaxed;
    match m.preview.as_deref() {
        None => ACCESS.store(2, Relaxed),
        Some("FULL_REQUIRES_HIGHER_ACCESS_TIER") => ACCESS.store(1, Relaxed),
        Some(_) => {}
    }
    if let Some(why) = &m.preview
        && !preview
    {
        bail!(match why.as_str() {
            "FULL_REQUIRES_SUBSCRIPTION" => "TIDAL plays only a preview of this without a subscription.",
            "FULL_REQUIRES_HIGHER_ACCESS_TIER" => "TIDAL gives Rillune 30-second previews for now.",
            _ => "TIDAL offers only a preview of this.",
        });
    }
    if m.encrypted {
        // Approved: decrypted only with the licence and method TIDAL provides, which Rillune
        // does not have yet. Never in any other way.
        bail!("TIDAL sends this song encrypted, and Rillune does not have TIDAL's licence for it yet.");
    }
    anyhow::ensure!(!m.uri.is_empty(), "TIDAL gave no address for this song.");
    Ok(m)
}

/// The boxes of an MP4 piece at one level: their kind and what is inside them.
fn boxes(mut b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    while b.len() >= 8 {
        let mut size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64;
        let mut head = 8;
        if size == 1 && b.len() >= 16 {
            size = u64::from_be_bytes(b[8..16].try_into().unwrap_or_default());
            head = 16;
        } else if size == 0 {
            size = b.len() as u64;
        }
        if size < head as u64 || size > b.len() as u64 {
            break;
        }
        out.push((&b[4..8], &b[head..size as usize]));
        b = &b[size as usize..];
    }
    out
}

/// TIDAL's FLAC comes in MP4 pieces; what is kept is the FLAC inside them, an ordinary FLAC
/// stream that is read and sought like any other. The first piece holds the FLAC's own
/// header (in its `dfLa` box), every other the frames themselves (in `mdat`).
pub fn flac_of_piece(index: usize, bytes: Vec<u8>) -> Result<Vec<u8>> {
    if index == 0 {
        let at = bytes.windows(4).position(|w| w == b"dfLa").context("TIDAL's FLAC has no header")?;
        anyhow::ensure!(at >= 4, "TIDAL's FLAC has no header");
        let size = u32::from_be_bytes(bytes[at - 4..at].try_into()?) as usize;
        // The box's own header, then a version and flags, then the FLAC metadata blocks.
        let blocks = bytes.get(at + 8..at - 4 + size).context("TIDAL's FLAC header is cut short")?;
        let mut out = b"fLaC".to_vec();
        out.extend_from_slice(blocks);
        return Ok(out);
    }
    let mut out = Vec::with_capacity(bytes.len());
    for (kind, inside) in boxes(&bytes) {
        if kind == b"mdat" {
            out.extend_from_slice(inside);
        }
    }
    anyhow::ensure!(!out.is_empty(), "A piece of the song came without sound");
    Ok(out)
}

/// The addresses of a DASH manifest's pieces, in order: the start, then each part. Only the
/// plain kinds TIDAL uses for audio: a `SegmentTemplate` with `$Number$` and a timeline.
pub fn segments(mpd: &str, base: &str) -> Result<Vec<String>> {
    let attr = |tag: &str, name: &str| -> Option<String> {
        let start = mpd.find(&format!("<{tag}"))?;
        let end = mpd[start..].find('>')? + start;
        let head = &mpd[start..end];
        let key = format!("{name}=\"");
        let at = head.find(&key)? + key.len();
        Some(head[at..at + head[at..].find('"')?].replace("&amp;", "&"))
    };
    let init = attr("SegmentTemplate", "initialization").context("The manifest has no start")?;
    let media = attr("SegmentTemplate", "media").context("The manifest has no parts")?;
    let first: u64 = attr("SegmentTemplate", "startNumber").and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut count = 0u64;
    let mut rest = mpd;
    while let Some(at) = rest.find("<S ") {
        let end = rest[at..].find("/>").map_or(rest.len(), |e| at + e);
        let s = &rest[at..end];
        let repeat = s.find("r=\"").and_then(|i| s[i + 3..].split('"').next()?.parse::<u64>().ok()).unwrap_or(0);
        count += 1 + repeat;
        rest = &rest[end..];
    }
    anyhow::ensure!(count > 0 && count < 20_000, "The manifest has no parts");
    let absolute = |u: &str| if u.starts_with("https://") { u.to_owned() } else { format!("{}/{u}", base.trim_end_matches('/')) };
    let mut out = vec![absolute(&init)];
    out.extend((first..first + count).map(|n| absolute(&media.replace("$Number$", &n.to_string()))));
    Ok(out)
}

/// Not looked at yet (0), no (1), yes (2): asked while windows draw, so the file is read once.
static SIGNED_IN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether a listener is signed in to TIDAL on this device.
pub fn signed_in() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if !OFFERED {
        return false;
    }
    match SIGNED_IN.load(Relaxed) {
        0 => {
            let yes = Account::load(&crate::store::data_dir()).is_some();
            SIGNED_IN.store(if yes { 2 } else { 1 }, Relaxed);
            yes
        }
        n => n == 2,
    }
}

/// Said wherever TIDAL plays, as TIDAL's approval asks: its songs are its service, and what
/// is kept of it is kept for a subscriber.
pub const ABOUT: &str = "A TIDAL service, played with your own subscription: not a local copy. Songs you keep play here while your plan lasts, and are never sold or shared.";

/// Said when a song would be kept and TIDAL gives only a preview of it.
pub const NOT_KEPT: &str = "TIDAL gives only a preview of this song just now, and a preview is never kept.";

/// Whether TIDAL gave this app a song this session: once it has said it does not, the
/// listener's songs are not sent there again and again only to come back.
static PLAYS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub fn plays() -> bool {
    PLAYS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where a TIDAL song or page is on TIDAL itself, for its own app or site: the whole song
/// plays there with the listener's plan while Rillune is given previews.
pub fn web(key: &str) -> Option<String> {
    let mut parts = key.strip_prefix("tidal:")?.splitn(2, ':');
    let (what, id) = (parts.next()?, parts.next()?);
    matches!(what, "album" | "playlist" | "artist" | "track").then(|| format!("https://tidal.com/browse/{what}/{id}"))
}

/// Whether a song is TIDAL's own, as it streams: kept only through `provider::keep_tidal`,
/// never sent elsewhere.
pub fn is_tidal(t: &Track) -> bool {
    t.source == SOURCE || t.id.starts_with("tidal:")
}

/// Which side of the line a song is on: TIDAL (true), another service (false), or the
/// listener's own file (None), which goes with either.
pub fn side(t: &Track) -> Option<bool> {
    (!t.is_local()).then(|| is_tidal(t))
}

/// TIDAL's songs share a list only with the listener's own files, never with another
/// service's songs: its approval allows a queue of TIDAL and one's own files, and its design
/// guidelines forbid TIDAL beside similar services. The side of the song at `at` (or, for one
/// of the listener's files, the first song of a service) stays. The list, where the song at
/// `at` is now, and how many songs left.
pub fn apart(mut tracks: Vec<Track>, at: usize) -> (Vec<Track>, usize, usize) {
    let keep = tracks.get(at).and_then(side).or_else(|| tracks.iter().find_map(side));
    let Some(keep) = keep else { return (tracks, at, 0) };
    let (before, mut index, mut i) = (tracks.len(), at, 0);
    tracks.retain(|t| {
        let stays = side(t).is_none_or(|s| s == keep);
        if !stays && i < at {
            index -= 1;
        }
        i += 1;
        stays
    });
    let (gone, last) = (before - tracks.len(), tracks.len().saturating_sub(1));
    (tracks, index.min(last), gone)
}

/// Said when songs were left out of a list for it.
pub const APART: &str = "TIDAL plays apart from other services, so their songs were left out of this queue.";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pkce_is_as_the_standard_says() {
        // RFC 7636, appendix B.
        assert_eq!(challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let p = Pkce::new();
        assert!(p.verifier.len() >= 43 && p.verifier.len() <= 128 && challenge_of(&p.verifier) == p.challenge);
        assert_ne!(Pkce::new().verifier, p.verifier);
        let u = sign_in_url("abc", "http://127.0.0.1:47812/tidal", &p);
        assert!(u.starts_with("https://login.tidal.com/authorize?") && u.contains("code_challenge_method=S256") && u.contains("client_id=abc") && !u.contains("secret"));
    }

    #[test]
    fn the_answer_of_tidals_page_is_read() {
        assert_eq!(returned("/tidal?code=abc&state=xyz"), Some(("abc".into(), "xyz".into())));
        assert_eq!(returned("rillune://tidal?code=a%2Bb&state=s"), Some(("a+b".into(), "s".into())));
        assert_eq!(returned("/tidal?error=access_denied"), None);
    }

    #[test]
    fn a_search_answer_becomes_songs() {
        let v = json!({
            "data": {"id": "q", "type": "searchResults"},
            "included": [
                {"id": "77", "type": "tracks", "attributes": {"title": "Late Trains", "duration": "PT3M48S", "isrc": "XX123", "explicit": false, "mediaTags": ["LOSSLESS", "HIRES_LOSSLESS"]},
                 "relationships": {"artists": {"data": [{"id": "5", "type": "artists"}]}, "albums": {"data": [{"id": "9", "type": "albums"}]}}},
                {"id": "5", "type": "artists", "attributes": {"name": "The Low Suns"}},
                {"id": "9", "type": "albums", "attributes": {"title": "Late Trains"}, "relationships": {"coverArt": {"data": [{"id": "a1", "type": "artworks"}]}}},
                {"id": "a1", "type": "artworks", "attributes": {"files": [{"href": "https://resources.tidal.com/x/160.jpg", "meta": {"width": 160}}, {"href": "https://resources.tidal.com/x/640.jpg", "meta": {"width": 640}}, {"href": "https://resources.tidal.com/x/1280.jpg", "meta": {"width": 1280}}]}}
            ]
        });
        let t = &tracks_of(&v)[0];
        assert_eq!((t.id.as_str(), t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("tidal:77", "Late Trains", "The Low Suns", "Late Trains"));
        assert_eq!((t.duration, t.isrc.as_str(), t.thumbnail.as_str()), (228., "XX123", "https://resources.tidal.com/x/640.jpg"));
        assert!(is_tidal(t) && t.quality.contains("HIRES"));
        assert_eq!(seconds("PT1H2M3S"), 3723.);
    }

    #[test]
    fn a_preview_or_an_encrypted_song_is_not_passed_off_as_the_song() {
        let full = manifest_of(&json!({"data": {"attributes": {"uri": "https://x/m.mpd", "formats": ["FLAC"], "trackPresentation": "FULL", "trackAudioNormalizationData": {"replayGain": -7.5}}}}));
        assert_eq!((full.preview.is_none(), full.encrypted, full.replay_gain), (true, false, Some(-7.5)));
        let preview = manifest_of(&json!({"data": {"attributes": {"uri": "https://x/m.mpd", "trackPresentation": "PREVIEW", "previewReason": "FULL_REQUIRES_SUBSCRIPTION"}}}));
        assert_eq!(preview.preview.as_deref(), Some("FULL_REQUIRES_SUBSCRIPTION"));
        let locked = manifest_of(&json!({"data": {"attributes": {"uri": "https://x/m.mpd", "drmData": {"drmSystem": "WIDEVINE", "licenseUrl": "https://x/l"}}}}));
        assert!(locked.encrypted);
    }

    #[test]
    fn a_dash_manifest_gives_its_pieces_in_order() {
        let mpd = r#"<MPD><Period><AdaptationSet><Representation id="FLAC"><SegmentTemplate timescale="44100" initialization="https://sp/0.mp4?token=a&amp;b=1" media="https://sp/$Number$.mp4?token=a" startNumber="1"><SegmentTimeline><S d="176128" r="2"/><S d="90000"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        let s = segments(mpd, "https://sp").unwrap();
        assert_eq!(s, ["https://sp/0.mp4?token=a&b=1", "https://sp/1.mp4?token=a", "https://sp/2.mp4?token=a", "https://sp/3.mp4?token=a", "https://sp/4.mp4?token=a"]);
        assert!(segments("<MPD/>", "").is_err());
    }

    #[test]
    fn a_collection_keeps_its_own_order_and_pictures() {
        let art = |id: &str, w: i64| json!({"type": "artworks", "id": id, "attributes": {"files": [{"href": format!("https://resources.tidal.com/{id}/{w}"), "meta": {"width": w}}, {"href": format!("https://resources.tidal.com/{id}/80"), "meta": {"width": 80}}]}});
        let track = |id: &str, title: &str| json!({"type": "tracks", "id": id, "attributes": {"title": title, "duration": "PT3M"}, "relationships": {"artists": {"data": [{"id": "a1"}]}, "albums": {"data": [{"id": "al1"}]}}});
        let v = json!({
            "data": [{"id": "2", "type": "tracks"}, {"id": "1", "type": "tracks"}],
            "included": [track("1", "Older"), track("2", "Newer"), {"type": "artists", "id": "a1", "attributes": {"name": "Somebody"}},
                {"type": "albums", "id": "al1", "attributes": {"title": "Record"}, "relationships": {"coverArt": {"data": [{"id": "c1"}]}}}, art("c1", 640)]
        });
        let songs = tracks_in_order(&v);
        assert_eq!(songs.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Newer", "Older"]);
        assert_eq!((songs[0].artist.as_str(), songs[0].album.as_str(), songs[0].thumbnail.as_str()), ("Somebody", "Record", "https://resources.tidal.com/c1/640"));
    }

    #[test]
    #[ignore = "reaches TIDAL with the account signed in on this computer"]
    fn live_your_tidal_is_read() {
        let account = fresh(&crate::store::data_dir()).unwrap();
        let shelves = yours(&account);
        for s in &shelves {
            println!("{}: {} ({})", s.title, s.cards.len(), s.cards.iter().filter(|c| !c.thumbnail.is_empty()).count());
        }
        assert_eq!(shelves.len(), 1, "one row");
        let row = &shelves[0];
        assert_eq!((row.title.as_str(), row.cards[0].id.as_str(), row.more.as_str()), ("Your collection", "tidal:favourites", "tidal:collection"));
        println!("  first: {} ({})", row.cards[0].title, row.cards[0].subtitle);
        let keys = [row.more.clone(), row.cards[0].id.clone(), row.cards[1].id.clone(), row.cards.last().unwrap().id.clone()];
        for key in keys {
            let p = page(&account, &key).unwrap();
            println!("  {key}: {} by {}, {} songs, {} shelves, picture {}", p.title, p.subtitle, p.tracks.len(), p.shelves.len(), !p.thumbnail.is_empty());
            assert!(!p.tracks.is_empty() && !p.title.is_empty());
        }
    }

    #[test]
    #[ignore = "reaches TIDAL with the account signed in on this computer"]
    fn live_a_search_opens_artists_and_records() {
        let account = fresh(&crate::store::data_dir()).unwrap();
        let found = search_cards(&account, "hozier").unwrap();
        for k in [crate::source::Kind::Artist, crate::source::Kind::Album, crate::source::Kind::Playlist] {
            let of: Vec<_> = found.iter().filter(|c| c.kind == k).collect();
            println!("{}: {} ({} with pictures) {:?}", k.label(), of.len(), of.iter().filter(|c| !c.thumbnail.is_empty()).count(), of.iter().take(3).map(|c| (&c.title, &c.subtitle)).collect::<Vec<_>>());
            assert!(!of.is_empty(), "{}", k.label());
        }
        let artist = found.iter().find(|c| c.kind == crate::source::Kind::Artist).unwrap();
        let p = page(&account, &artist.id).unwrap();
        println!("{}: {} | {} songs | {:?}", p.title, p.subtitle, p.tracks.len(), p.shelves.iter().map(|s| (&s.title, s.cards.len())).collect::<Vec<_>>());
        assert!(!p.tracks.is_empty() && p.shelves.len() == 2 && !p.thumbnail.is_empty());
        // A song of theirs leads on to its record and its artist, on TIDAL.
        let song = &p.tracks[0];
        assert!(song.album_id.starts_with("tidal:album:") && song.artist_id.starts_with("tidal:artist:"), "{song:?}");
        let record = page(&account, &song.album_id).unwrap();
        println!("{} -> {} ({} songs)", song.title, record.title, record.tracks.len());
        assert!(!record.tracks.is_empty());
    }

    /// A build without Rillune's client ID shows nothing of TIDAL, whatever is set or stored.
    #[test]
    fn a_build_without_the_client_id_has_no_tidal() {
        if !OFFERED {
            assert_eq!(client_id("typed-in-settings"), None);
            assert!(!signed_in());
        } else {
            assert!(client_id("").is_some());
        }
    }

    #[test]
    fn pages_open_on_tidal_itself() {
        assert_eq!(web("tidal:album:12").as_deref(), Some("https://tidal.com/browse/album/12"));
        assert_eq!(web("tidal:artist:5048458").as_deref(), Some("https://tidal.com/browse/artist/5048458"));
        assert_eq!(web("tidal:playlist:ab-cd").as_deref(), Some("https://tidal.com/browse/playlist/ab-cd"));
        assert_eq!(web("tidal:favourites"), None);
        assert_eq!(web("tidal:collection"), None);
        assert_eq!(web("MPREb_x"), None);
    }

    #[test]
    fn tidal_shares_a_queue_with_own_files_only() {
        let song = |id: &str, source: &str| Track { id: id.into(), source: source.into(), ..Track::default() };
        let list = vec![song("yt1", "YouTube Music"), song("f1", "Local"), song("tidal:1", "TIDAL"), song("sc1", "SoundCloud"), song("tidal:2", "TIDAL")];
        // Starting on a TIDAL song: other services leave, the listener's file stays.
        let (kept, at, gone) = apart(list.clone(), 2);
        assert_eq!(kept.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["f1", "tidal:1", "tidal:2"]);
        assert_eq!((kept[at].id.as_str(), gone), ("tidal:1", 2));
        // Starting on another service: TIDAL leaves.
        let (kept, at, gone) = apart(list.clone(), 3);
        assert_eq!(kept.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["yt1", "f1", "sc1"]);
        assert_eq!((kept[at].id.as_str(), gone), ("sc1", 2));
        // On one's own file, the first service in the list decides.
        let (kept, _, _) = apart(list, 1);
        assert!(kept.iter().all(|t| !is_tidal(t)));
        // Nothing to part: nothing changes.
        let own = vec![song("f1", "Local"), song("f2", "Local")];
        assert_eq!(apart(own, 1).2, 0);
        // A queue keeps the playing song's side, and where it is.
        let mut q = crate::model::Queue { tracks: vec![song("yt1", "YouTube Music"), song("tidal:1", "TIDAL"), song("f1", "Local"), song("yt2", "YouTube Music")], current: Some(1), ..Default::default() };
        assert_eq!(q.keep_apart(), 2);
        assert_eq!(q.current().map(|t| t.id.as_str()), Some("tidal:1"));
    }

    #[test]
    fn it_says_what_tidal_asked_for() {
        // TIDAL's approval: the app says that playing is a TIDAL service, not a local copy.
        assert!(ABOUT.contains("TIDAL service") && ABOUT.contains("not a local copy"), "{ABOUT}");
    }

    #[test]
    fn followers_are_said_in_words() {
        assert_eq!(followers(0), "");
        assert_eq!(followers(1), "1 follower");
        assert_eq!(followers(412), "412 followers");
        assert_eq!(followers(8_412), "8,412 followers");
        assert_eq!(followers(84_120), "84K followers");
        assert_eq!(followers(1_000_000), "1M followers");
        assert_eq!(followers(1_240_000), "1.2M followers");
    }

    #[test]
    fn favourites_are_counted_in_words() {
        assert_eq!([favourites_count(1, false), favourites_count(40, false), favourites_count(100, true)], ["1 song", "40 songs", "100+ songs"]);
    }

    #[test]
    #[ignore = "reaches TIDAL with the account signed in on this computer"]
    fn live_whole_tracks_and_their_quality() {
        let data = crate::store::data_dir();
        let account = renew(&data, &fresh(&data).unwrap()).unwrap();
        let t = search(&account, "sweater weather the neighbourhood").unwrap().into_iter().next().unwrap();
        let id = t.id.trim_start_matches("tidal:");
        for q in [crate::source::Quality::Max, crate::source::Quality::High] {
            let m = manifest(&account, id, q, true).unwrap();
            println!("{:?}: {} (track {id}) presented {:?}, formats {:?}, encrypted {}, {:?}", q, t.title, m.preview.as_deref().unwrap_or("FULL"), m.formats, m.encrypted, sound_of(&m.mpd));
        }
    }

    /// TIDAL's older playback address, the one its own apps ask, with Rillune's own sign-in:
    /// whether it gives the whole song where trackManifests gives a preview.
    #[test]
    #[ignore = "asks TIDAL"]
    fn live_older_playback_address() {
        let data = crate::store::data_dir();
        let account = renew(&data, &fresh(&data).unwrap()).unwrap();
        for quality in ["LOSSLESS", "HI_RES_LOSSLESS", "HIGH"] {
            let u = format!("https://api.tidal.com/v1/tracks/164866043/playbackinfopostpaywall?audioquality={quality}&playbackmode=STREAM&assetpresentation=FULL&countryCode={}", account.country);
            let a = crate::source::http::client().get(&u).bearer_auth(&account.access).header("x-playback-session-id", session_id()).send().unwrap();
            let status = a.status();
            let body: Value = a.json().unwrap_or_default();
            println!("{quality}: {status} presentation {} quality {} mime {} error {}", body["assetPresentation"], body["audioQuality"], body["manifestMimeType"], body["userMessage"]);
        }
    }

    #[test]
    fn flac_is_taken_out_of_its_mp4_pieces() {
        let b = |kind: &[u8], inside: &[u8]| -> Vec<u8> { [&((inside.len() + 8) as u32).to_be_bytes()[..], kind, inside].concat() };
        let info = [&[0x80u8, 0, 0, 3][..], b"abc"].concat();
        let dfla = b(b"dfLa", &[&[0u8; 4][..], &info].concat());
        let init = [b(b"ftyp", b"iso6"), b(b"moov", &b(b"fLaC", &[&[0u8; 28][..], &dfla].concat()))].concat();
        assert_eq!(flac_of_piece(0, init).unwrap(), [&b"fLaC"[..], &info].concat());
        let media = [b(b"styp", b"msdh"), b(b"moof", b"x"), b(b"mdat", b"FRAMES")].concat();
        assert_eq!(flac_of_piece(1, media).unwrap(), b"FRAMES");
        assert!(flac_of_piece(2, b(b"moof", b"x")).is_err());
    }

    #[test]
    fn a_manifest_sent_in_the_answer_is_read_with_its_sound() {
        let mpd = r#"<MPD mediaPresentationDuration="PT29.907S"><Period><AdaptationSet><Representation id="FLAC,44100,16" codecs="flac" bandwidth="899149" audioSamplingRate="44100"><SegmentTemplate initialization="https://sp/0.mp4" media="https://sp/$Number$.mp4"><SegmentTimeline><S d="1"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        let uri = format!("data:application/dash+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(mpd));
        let m = manifest_of(&json!({"data": {"attributes": {"uri": uri, "trackPresentation": "PREVIEW", "previewReason": "FULL_REQUIRES_HIGHER_ACCESS_TIER"}}}));
        assert_eq!(m.mpd, mpd);
        assert_eq!(sound_of(&m.mpd), Sound { seconds: 29.907, sample_rate: 44100, bit_depth: 16, kbps: 899 });
        assert_eq!(segments(&m.mpd, "").unwrap().len(), 2);
        let id = session_id();
        assert_eq!((id.len(), &id[14..15]), (36, "4"));
    }
}
