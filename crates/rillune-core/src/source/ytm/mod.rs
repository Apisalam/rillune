//! YouTube Music, read through the same API its own web app uses.
//!
//! Catalogue calls (search, Home, artists, records, playlists, radio, lyrics) go to
//! `music.youtube.com/youtubei/v1` as the `WEB_REMIX` client and need no sign-in.
//! The address of the audio comes from the `player` call made as one of the clients
//! that YouTube still answers with direct, unciphered addresses, after a visit to
//! the YouTube front page has handed out a visitor token. If every client is
//! refused, the caller falls back to yt-dlp.

pub mod parse;

use super::{Card, Filter, Found, More, Page, Quality, Rest, Shelf, Stream, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const API: &str = "https://music.youtube.com/youtubei/v1";
/// Where the service is: the tests put one of their own in its place.
fn api() -> String {
    #[cfg(test)]
    if let Some(base) = stand_in::base() {
        return base;
    }
    API.into()
}
/// The web app's version. The service accepts versions for a long time after they
/// ship, and the session refresh below picks up the current one when it can.
const REMIX_VERSION: &str = "1.20251117.01.00";
const ANSWER_LIMIT: usize = 12 * 1024 * 1024;

/// Search chips map onto the service's own filter parameters.
fn params(filter: Filter) -> Option<&'static str> {
    Some(match filter {
        Filter::All => return None,
        Filter::Songs => "EgWKAQIIAWoMEA4QChADEAQQCRAF",
        Filter::Videos => "EgWKAQIQAWoMEA4QChADEAQQCRAF",
        Filter::Albums => "EgWKAQIYAWoMEA4QChADEAQQCRAF",
        Filter::Artists => "EgWKAQIgAWoMEA4QChADEAQQCRAF",
        Filter::Playlists => "EgeKAQQoAEABagwQDhAKEAMQBBAJEAU%3D",
    })
}

/// The language and region every request asks for.
#[derive(Clone, Debug)]
pub struct Locale {
    pub hl: String,
    pub gl: String,
}
impl Default for Locale {
    fn default() -> Self {
        Self {
            hl: "en".into(),
            gl: "US".into(),
        }
    }
}

static LOCALE: Mutex<Option<Locale>> = Mutex::new(None);

/// Sets the language and region for every later request.
pub fn set_locale(hl: &str, gl: &str) {
    let clean = |s: &str, n: usize| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphabetic() || *c == '-')
            .take(n)
            .collect()
    };
    let locale = Locale {
        hl: Some(clean(hl, 8)).filter(|s| !s.is_empty()).unwrap_or_else(|| "en".into()),
        gl: Some(clean(gl, 2).to_ascii_uppercase())
            .filter(|s| s.len() == 2)
            .unwrap_or_else(|| "US".into()),
    };
    if let Ok(mut slot) = LOCALE.lock() {
        *slot = Some(locale);
    }
}
fn locale() -> Locale {
    LOCALE
        .lock()
        .ok()
        .and_then(|l| l.clone())
        .unwrap_or_default()
}

fn remix_context() -> Value {
    let l = locale();
    json!({"client": {"clientName": "WEB_REMIX", "clientVersion": REMIX_VERSION, "hl": l.hl, "gl": l.gl}})
}

/// A search that is not answered by then has failed. What answers at all answers in under a
/// second; what refuses takes up to ten.
const PATIENCE: Duration = Duration::from_secs(12);
/// How long searching rests after a refusal. Twice as long each time it is refused again.
const REST: Duration = Duration::from_secs(60);
const LONGEST_REST: Duration = Duration::from_secs(10 * 60);

/// YouTube takes this network for a robot's, and answers no search from it for a while. It
/// says so slowly, and asking more only makes it last longer.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused;
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("YouTube Music is turning down searches from this network right now. That usually passes by itself: try again in a few minutes.")
    }
}
impl std::error::Error for Refused {}
/// It answered, but not with anything that can be read: another way in may still work.
#[derive(Debug)]
pub struct Unreadable;
impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("YouTube Music answered with something unreadable")
    }
}
impl std::error::Error for Unreadable {}

/// Until when no search is sent, and how often in a row one was refused.
static RESTING: Mutex<(Option<Instant>, u32)> = Mutex::new((None, 0));
fn resting() -> std::sync::MutexGuard<'static, (Option<Instant>, u32)> {
    RESTING.lock().unwrap_or_else(|p| p.into_inner())
}
fn refused() -> anyhow::Error {
    let mut r = resting();
    let rest = (REST * 2u32.pow(r.1.min(4))).min(LONGEST_REST);
    // Several searches refused at once are one refusal.
    if r.0.is_none_or(|until| until <= Instant::now()) {
        *r = (Some(Instant::now() + rest), r.1 + 1);
    }
    Refused.into()
}
/// The listener asks again after a refusal: the pause it began is over.
pub fn ask_again() {
    resting().0 = None;
}

/// `search` is the one call the service refuses to a network it does not trust; the others
/// go on being answered.
fn post(endpoint: &str, body: Value, ticket: &Ticket) -> Result<Value> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let search = endpoint.starts_with("search");
    if search && resting().0.is_some_and(|until| until > Instant::now()) {
        return Err(Refused.into());
    }
    let mut request = http::client()
        .post(format!("{}/{endpoint}{}prettyPrint=false", api(), if endpoint.contains('?') { '&' } else { '?' }))
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-Youtube-Client-Name", "67")
        .header("X-Youtube-Client-Version", REMIX_VERSION)
        .json(&body);
    if search {
        request = request.timeout(PATIENCE);
    }
    let response = request.send().map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    if search && matches!(response.status().as_u16(), 403 | 429) {
        return Err(refused());
    }
    let response = response.error_for_status().map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let bytes = http::body(response, ANSWER_LIMIT)?;
    let answer = serde_json::from_slice(&bytes).map_err(|_| Unreadable)?;
    if search {
        *resting() = (None, 0);
    }
    Ok(answer)
}

fn clean_query(query: &str) -> String {
    query
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect()
}

/// What a search was answered with: the first page, and the token of the next.
#[derive(Clone)]
struct Answer {
    found: Found,
    next: Option<String>,
}
type Answers = VecDeque<(String, Instant, Answer)>;
/// The last searches, whoever asked: the words of a song are looked for by the window, by
/// autoplay and by the mixes, and the service counts every one.
static ANSWERS: Mutex<Answers> = Mutex::new(VecDeque::new());
const KEPT: usize = 60;
const FRESH: Duration = Duration::from_secs(15 * 60);
fn answers() -> std::sync::MutexGuard<'static, Answers> {
    ANSWERS.lock().unwrap_or_else(|p| p.into_inner())
}
/// Let go of the answers of earlier searches.
pub fn forget_searches() {
    let mut kept = answers();
    kept.clear();
    kept.shrink_to_fit();
}

fn first_answer(query: &str, filter: Filter, ticket: &Ticket) -> Result<Answer> {
    let query = clean_query(query);
    if query.is_empty() {
        return Ok(Answer { found: Found::default(), next: None });
    }
    let l = locale();
    let key = format!("{filter:?} {} {} {}", l.hl, l.gl, query.to_lowercase());
    {
        let mut kept = answers();
        kept.retain(|(_, at, _)| at.elapsed() < FRESH);
        if let Some((_, _, a)) = kept.iter().find(|(k, _, _)| *k == key) {
            return Ok(a.clone());
        }
    }
    let mut body = json!({"context": remix_context(), "query": query});
    if let Some(p) = params(filter) {
        body["params"] = json!(p.replace("%3D", "="));
    }
    let v = post("search", body, ticket)?;
    let mut found = parse::search(&v);
    found.tracks.retain(|t| !t.grey);
    let answer = Answer { found, next: parse::continuation(&v) };
    if !answer.found.tracks.is_empty() || !answer.found.cards.is_empty() {
        let mut kept = answers();
        kept.push_front((key, Instant::now(), answer.clone()));
        kept.truncate(KEPT);
    }
    // It is kept even for a search that is no longer wanted: the words may be typed again.
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    Ok(answer)
}

/// One page of search results, from one request.
pub fn search(query: &str, filter: Filter, ticket: &Ticket) -> Result<Found> {
    first_answer(query, filter, ticket).map(|a| a.found)
}

/// Two pages of songs, for what picks from many.
pub fn search_long(query: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let (mut tracks, next) = search_first(query, Filter::Songs, ticket)?;
    if let Some(token) = next
        && !ticket.canceled()
        && let Ok((more, _)) = search_more(&token, ticket)
    {
        let seen: std::collections::HashSet<String> = tracks.iter().map(|t| t.id.clone()).collect();
        tracks.extend(more.into_iter().filter(|t| !seen.contains(&t.id)));
    }
    Ok(tracks)
}

/// The artists, records and playlists some words match, from one request: what a search shows
/// beside the songs.
pub fn overview(query: &str, ticket: &Ticket) -> Result<Vec<Card>> {
    search(query, Filter::All, ticket).map(|f| f.cards)
}

/// The first page of songs alone, and the token of the next.
pub fn search_first(query: &str, filter: Filter, ticket: &Ticket) -> Result<(Vec<Track>, Option<String>)> {
    first_answer(query, filter, ticket).map(|a| (a.found.tracks, a.next))
}
/// The page after it, and the token of the one after that.
pub fn search_more(token: &str, ticket: &Ticket) -> Result<(Vec<Track>, Option<String>)> {
    let v = post(
        &format!("search?ctoken={t}&continuation={t}&type=next", t = urlencode(token)),
        json!({"context": remix_context()}),
        ticket,
    )?;
    // The same token again would go round for ever.
    let next = parse::continuation(&v).filter(|t| t != token);
    Ok((parse::search(&v).tracks.into_iter().filter(|t| !t.grey).collect(), next))
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Home: the service's own shelves, two pages deep.
pub fn home(ticket: &Ticket) -> Result<Vec<Shelf>> {
    let answer = post(
        "browse",
        json!({"context": remix_context(), "browseId": "FEmusic_home"}),
        ticket,
    )?;
    let mut shelves = parse::home(&answer);
    let mut token = parse::continuation(&answer);
    for _ in 0..2 {
        let Some(t) = token.take() else { break };
        if ticket.canceled() {
            break;
        }
        let Ok(v) = post(
            &format!("browse?ctoken={t}&continuation={t}&type=next", t = urlencode(&t)),
            json!({"context": remix_context()}),
            ticket,
        )
        .or_else(|_| {
            post(
                "browse",
                json!({"context": remix_context(), "continuation": t}),
                ticket,
            )
        }) else {
            break;
        };
        shelves.extend(parse::home(&v));
        token = parse::continuation(&v);
    }
    Ok(shelves)
}

/// The charts for a country (`ZZ` for the world).
pub fn charts(country: &str, ticket: &Ticket) -> Result<Vec<Shelf>> {
    let mut body = json!({"context": remix_context(), "browseId": "FEmusic_charts"});
    if !country.is_empty() {
        body["formData"] = json!({"selectedValues": [country]});
    }
    Ok(parse::home(&post("browse", body, ticket)?))
}

/// Moods and genres, as shelves of playlists.
pub fn moods(ticket: &Ticket) -> Result<Vec<Shelf>> {
    Ok(parse::home(&post(
        "browse",
        json!({"context": remix_context(), "browseId": "FEmusic_moods_and_genres"}),
        ticket,
    )?))
}

/// An artist (`UC…`), a record (`MPRE…`) or a playlist (`VL…`).
/// Without the songs that cannot be played where the listener is, and with their number:
/// pressing one would only fail.
pub fn page(id: &str, ticket: &Ticket) -> Result<Page> {
    Ok(playable(whole(id, ticket)?))
}

fn playable(mut page: Page) -> Page {
    let all = page.tracks.len();
    page.tracks.retain(|t| !t.grey);
    for shelf in &mut page.shelves {
        shelf.cards.retain(|c| c.track.as_ref().is_none_or(|t| !t.grey));
    }
    page.shelves.retain(|s| !s.cards.is_empty());
    page.gone = all - page.tracks.len();
    page
}

/// A page with everything that is on it, for an import: a song that cannot be played here
/// may be found elsewhere.
pub fn whole(id: &str, ticket: &Ticket) -> Result<Page> {
    anyhow::ensure!(
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
        "That page id is not valid"
    );
    let id = if id.starts_with("PL") || id.starts_with("RDCLAK") || id.starts_with("OLAK") {
        format!("VL{id}")
    } else {
        id.to_owned()
    };
    let answer = post(
        "browse",
        json!({"context": remix_context(), "browseId": id}),
        ticket,
    )?;
    let mut page = parse::page(&answer, &id);
    // A long playlist arrives a hundred songs at a time.
    if page.kind == super::Kind::Playlist {
        let mut token = parse::continuation(&answer);
        let mut pages = 0;
        while let Some(t) = token.take() {
            if ticket.canceled() || pages >= 9 || page.tracks.len() >= 1000 {
                break;
            }
            pages += 1;
            let Ok(v) = post(
                "browse",
                json!({"context": remix_context(), "continuation": t}),
                ticket,
            ) else {
                break;
            };
            let more = parse::search(&v).tracks;
            if more.is_empty() {
                break;
            }
            page.tracks.extend(more);
            token = parse::continuation(&v);
        }
    }
    anyhow::ensure!(
        !page.title.is_empty() || !page.tracks.is_empty(),
        "YouTube Music has nothing at that address"
    );
    Ok(page)
}

/// The next part of a list that `Page::rest` or `Shelf::rest` points to.
pub fn rest(more: &More, ticket: &Ticket) -> Result<Rest> {
    anyhow::ensure!(!more.is_empty(), "That is all of it.");
    let body = if more.token.is_empty() {
        let mut body = json!({"context": remix_context(), "browseId": more.id});
        if !more.params.is_empty() {
            body["params"] = json!(more.params.replace("%3D", "="));
        }
        body
    } else {
        json!({"context": remix_context(), "continuation": more.token})
    };
    let answer = post("browse", body, ticket)?;
    let mut rest = parse::rest(&answer);
    rest.tracks.retain(|t| !t.grey);
    rest.cards.retain(|c| c.track.as_ref().is_none_or(|t| !t.grey));
    Ok(rest)
}

/// The songs YouTube Music would play after this one.
pub fn radio(video: &str, ticket: &Ticket) -> Result<(Vec<Track>, Option<String>)> {
    anyhow::ensure!(parse_video(video).is_some(), "That song id is not valid");
    let answer = post(
        "next",
        json!({
            "context": remix_context(),
            "videoId": video,
            "playlistId": format!("RDAMVM{video}"),
            "isAudioOnly": true,
            "enablePersistentPlaylistPanel": true,
            "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
        }),
        ticket,
    )?;
    let lyrics = parse::lyrics_id(&answer);
    let list = parse::radio(&answer)
        .into_iter()
        .filter(|t| t.source_id != video)
        .collect();
    Ok((list, lyrics))
}

/// The plain lyrics YouTube Music shows for a song, with their credit line.
pub fn lyrics(video: &str, ticket: &Ticket) -> Result<Option<(String, String)>> {
    let (_, id) = radio(video, ticket)?;
    let Some(id) = id else { return Ok(None) };
    let answer = post(
        "browse",
        json!({"context": remix_context(), "browseId": id}),
        ticket,
    )?;
    Ok(parse::lyrics(&answer))
}

/// The video id inside a Rillune id or a watch link.
pub fn parse_video(text: &str) -> Option<String> {
    let id = if let Some(rest) = text.strip_prefix("ytmusic:").or_else(|| text.strip_prefix("youtube:")) {
        rest.to_owned()
    } else if let Ok(url) = url::Url::parse(text) {
        let host = url.host_str().unwrap_or_default();
        if host == "youtu.be" {
            url.path().trim_start_matches('/').to_owned()
        } else if host.ends_with("youtube.com") {
            url.query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())?
        } else {
            return None;
        }
    } else {
        text.to_owned()
    };
    (id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
    .then_some(id)
}

/// A visitor token from the YouTube front page, kept for an hour. The player call
/// only hands out working media addresses to a visitor the site has seen.
#[derive(Clone)]
struct Session {
    visitor: String,
    made: Instant,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn session(fresh: bool) -> Result<Session> {
    if !fresh
        && let Ok(slot) = SESSION.lock()
        && let Some(s) = slot.as_ref()
        && s.made.elapsed() < Duration::from_secs(3600)
    {
        return Ok(s.clone());
    }
    let response = http::client()
        .get("https://www.youtube.com/?hl=en")
        .header("Cookie", "PREF=hl=en&tz=UTC; SOCS=CAI")
        .header("Accept-Language", "en-us,en;q=0.5")
        .send()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?
        .error_for_status()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let page = String::from_utf8_lossy(&http::body(response, 8 * 1024 * 1024)?).into_owned();
    let visitor = between(&page, "\"VISITOR_DATA\":\"", "\"")
        .context("YouTube did not hand out a visitor token")?;
    let s = Session {
        visitor,
        made: Instant::now(),
    };
    if let Ok(mut slot) = SESSION.lock() {
        *slot = Some(s.clone());
    }
    Ok(s)
}

/// Lets the visitor token go: the next song is asked for with a new one.
pub fn forget() {
    if let Ok(mut slot) = SESSION.lock() {
        *slot = None;
    }
}

/// Fetches the visitor token in the background, so the first song a listener
/// presses does not wait for it.
pub fn warm() {
    let _ = std::thread::Builder::new()
        .name("rillune-ytm-warm".into())
        .spawn(|| {
            let _ = session(false);
        });
}

fn between(text: &str, start: &str, end: &str) -> Option<String> {
    let i = text.find(start)? + start.len();
    let j = text[i..].find(end)? + i;
    let found = &text[i..j];
    (!found.is_empty() && found.len() < 4096).then(|| found.to_owned())
}

/// The clients asked for audio, in order. Each is a device YouTube still serves
/// direct addresses to; their names and versions are what those devices send.
struct Client {
    name: &'static str,
    number: &'static str,
    version: &'static str,
    agent: &'static str,
    extra: fn() -> Value,
}
const CLIENTS: [Client; 2] = [
    Client {
        name: "VISIONOS",
        number: "101",
        version: "1.02",
        agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        extra: || json!({"deviceMake": "Apple", "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471"}),
    },
    Client {
        name: "ANDROID_VR",
        number: "28",
        version: "1.65.10",
        agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        extra: || json!({"deviceMake": "Oculus", "deviceModel": "Quest 3", "androidSdkVersion": 32, "osName": "Android", "osVersion": "12L"}),
    },
];

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// The address of a song's audio, checked to answer before it is handed back.
pub fn stream(video: &str, quality: Quality, canceled: &dyn Fn() -> bool) -> Result<Stream> {
    let video = parse_video(video).context("That song id is not valid")?;
    let mut last = String::from("YouTube offered no audio for this recording.");
    for attempt in 0..2 {
        let s = session(attempt > 0)?;
        for client in &CLIENTS {
            anyhow::ensure!(!canceled(), "Canceled");
            let mut c = json!({
                "clientName": client.name,
                "clientVersion": client.version,
                "userAgent": client.agent,
                "hl": "en",
                "timeZone": "UTC",
                "utcOffsetMinutes": 0,
            });
            if let (Some(map), Value::Object(extra)) = (c.as_object_mut(), (client.extra)()) {
                map.extend(extra);
            }
            let body = json!({
                "context": {"client": c},
                "videoId": video,
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            let answer = http::client()
                .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
                .header("User-Agent", client.agent)
                .header("X-Youtube-Client-Name", client.number)
                .header("X-Youtube-Client-Version", client.version)
                .header("X-Goog-Visitor-Id", &s.visitor)
                .header("Origin", "https://www.youtube.com")
                .header("Cookie", "PREF=hl=en&tz=UTC; SOCS=CAI")
                .json(&body)
                .send()
                .and_then(|r| r.error_for_status());
            let v: Value = match answer {
                Ok(r) => match http::body(r, 4 * 1024 * 1024)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                {
                    Some(v) => v,
                    None => continue,
                },
                Err(e) => {
                    last = http::explain(&e);
                    continue;
                }
            };
            let (list, expires) = match parse::formats(&v) {
                Ok(f) => f,
                Err(reason) => {
                    last = reason;
                    continue;
                }
            };
            let Some(f) = parse::choose(&list, quality) else {
                continue;
            };
            // One byte proves the address answers this client; a refused address is
            // otherwise only found out when playback has already been promised.
            let probe = http::media()
                .get(&f.url)
                .header("User-Agent", client.agent)
                .header("Range", "bytes=0-0")
                .timeout(Duration::from_secs(8))
                .send();
            match probe {
                Ok(r) if r.status().is_success() => {
                    return Ok(Stream {
                        url: f.url.clone(),
                        agent: client.agent.into(),
                        mime: f.mime.clone(),
                        bitrate: f.bitrate,
                        sample_rate: f.sample_rate,
                        length: f.length,
                        expires: now() + expires.saturating_sub(300),
                        loudness_db: f.loudness_db,
                    });
                }
                Ok(r) => last = format!("YouTube refused the audio address ({}).", r.status().as_u16()),
                Err(e) => last = http::explain(&e),
            }
        }
    }
    anyhow::bail!(last)
}

/// A song's details for an id that arrived without them, such as a pasted link.
pub fn details(video: &str, ticket: &Ticket) -> Result<Track> {
    let (list, _) = radio(video, ticket)?;
    // The radio answer begins with the song it was started from, but that entry is
    // filtered out above, so ask search for its card instead.
    let found = search(video, Filter::Songs, ticket)?;
    found
        .tracks
        .into_iter()
        .chain(list)
        .find(|t| t.source_id == video)
        .context("YouTube Music has no details for that song")
}

/// Cards and songs from a list of shelves, flattened: what a search chip shows.
pub fn flatten(shelves: &[Shelf]) -> (Vec<Track>, Vec<Card>) {
    let mut tracks = Vec::new();
    let mut cards = Vec::new();
    for shelf in shelves {
        for card in &shelf.cards {
            match &card.track {
                Some(t) => tracks.push(t.clone()),
                None => cards.push(card.clone()),
            }
        }
    }
    (tracks, cards)
}

/// A YouTube Music on this computer, for tests: it answers as it is told to, as slowly as it
/// is told to, and remembers what it was asked.
#[cfg(test)]
pub(crate) mod stand_in {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex, MutexGuard},
        time::{Duration, Instant},
    };

    static BASE: Mutex<Option<String>> = Mutex::new(None);
    static ONE: Mutex<()> = Mutex::new(());
    pub fn base() -> Option<String> {
        BASE.lock().unwrap().clone()
    }
    /// What Google sends to a network it takes for a robot's.
    pub const SORRY: &str = "<html><head><title>Sorry...</title></head><body><h1>We're sorry...</h1><p>... but your computer or network may be sending automated queries.</p></body></html>";
    pub struct Service {
        pub asked: Arc<Mutex<Vec<(Instant, String)>>>,
        _one: MutexGuard<'static, ()>,
    }
    impl Service {
        /// Which searches came, as "query" or "query|params".
        pub fn count(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }
    impl Drop for Service {
        fn drop(&mut self) {
            *BASE.lock().unwrap() = None;
            *super::resting() = (None, 0);
            super::forget_searches();
        }
    }
    /// `answer` is given the path and the body, and gives a status, a body and how long it takes.
    pub fn start(answer: impl Fn(&str, &str) -> (u16, String, Duration) + Send + Sync + 'static) -> Service {
        let one = ONE.lock().unwrap_or_else(|p| p.into_inner());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<(Instant, String)>>> = Arc::default();
        let (answer, log) = (Arc::new(answer), asked.clone());
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let (answer, log) = (answer.clone(), log.clone());
                std::thread::spawn(move || {
                    let mut socket = socket;
                    let mut lines = BufReader::new(socket.try_clone().unwrap());
                    let (mut path, mut line, mut length) = (String::new(), String::new(), 0);
                    while lines.read_line(&mut line).is_ok_and(|n| n > 2) {
                        if path.is_empty() {
                            path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                        }
                        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap();
                        }
                        line.clear();
                    }
                    let mut body = vec![0; length];
                    let _ = lines.read_exact(&mut body);
                    let body = String::from_utf8_lossy(&body).into_owned();
                    log.lock().unwrap().push((Instant::now(), format!("{path} {body}")));
                    let (status, text, wait) = answer(&path, &body);
                    std::thread::sleep(wait);
                    let _ = write!(socket, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                });
            }
        });
        *BASE.lock().unwrap() = Some(base);
        *super::resting() = (None, 0);
        super::forget_searches();
        Service { asked, _one: one }
    }
    /// A saved answer of the service.
    pub fn saved(name: &str) -> String {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ytm").join(name)).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_id_is_found_in_every_shape_it_arrives_in() {
        assert_eq!(parse_video("ytmusic:_glQWax1Anw").as_deref(), Some("_glQWax1Anw"));
        assert_eq!(
            parse_video("https://music.youtube.com/watch?v=_glQWax1Anw&list=RD").as_deref(),
            Some("_glQWax1Anw")
        );
        assert_eq!(parse_video("https://youtu.be/_glQWax1Anw").as_deref(), Some("_glQWax1Anw"));
        assert_eq!(parse_video("https://example.com/watch?v=_glQWax1Anw"), None);
        assert_eq!(parse_video("short"), None);
        assert_eq!(parse_video("ytmusic:../../etc/pass"), None);
    }

    #[test]
    fn a_locale_is_cleaned_before_it_is_sent() {
        set_locale("en\"}", "us; drop");
        let l = locale();
        assert_eq!(l.hl, "en");
        assert_eq!(l.gl, "US");
        set_locale("", "");
        assert_eq!(locale().gl, "US");
    }

    #[test]
    fn the_visitor_token_is_read_out_of_the_page() {
        let page = r#"x ytcfg.set({"VISITOR_DATA":"Cgt0b2tlbg%3D%3D","X":1})"#;
        assert_eq!(between(page, "\"VISITOR_DATA\":\"", "\"").as_deref(), Some("Cgt0b2tlbg%3D%3D"));
        assert_eq!(between("nothing", "\"VISITOR_DATA\":\"", "\""), None);
    }

    #[test]
    fn the_same_words_are_asked_for_once_whoever_asks() {
        let service = stand_in::start(|_, _| (200, stand_in::saved("search_songs.json"), Duration::ZERO));
        let ticket = Ticket::detached();
        let first = search("Low Tide", Filter::Songs, &ticket).unwrap();
        assert!(!first.tracks.is_empty());
        assert_eq!(search(" low tide ", Filter::Songs, &ticket).unwrap(), first);
        assert_eq!(service.count(), 1);
        search("low tide", Filter::Albums, &ticket).unwrap();
        assert_eq!(service.count(), 2, "another filter is another question");
        forget_searches();
        search("low tide", Filter::Songs, &ticket).unwrap();
        assert_eq!(service.count(), 3);
    }

    #[test]
    fn a_rest_after_a_refusal_grows_and_ends() {
        let _service = stand_in::start(|_, _| (403, stand_in::SORRY.into(), Duration::ZERO));
        let left = || resting().0.map_or(Duration::ZERO, |until| until.saturating_duration_since(Instant::now()));
        let ticket = Ticket::detached();
        let mut before = Duration::ZERO;
        for _ in 0..3 {
            assert!(search("a", Filter::Songs, &ticket).unwrap_err().is::<Refused>());
            assert!(left() > before && left() <= LONGEST_REST, "{:?}", left());
            before = left();
            ask_again();
        }
        // An artist's page is another matter, and is not held up by it.
        search("a", Filter::Songs, &ticket).unwrap_err();
        assert!(!page("UC9ouIc5bVUPVzZ0X_JETPEA", &ticket).unwrap_err().is::<Refused>());
    }

    #[test]
    fn a_long_list_is_followed_part_by_part_to_its_end() {
        let row = |n: usize| json!({"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": format!("video{n:06}")}, "flexColumns": [
            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": format!("Song {n}")}]}}}]}});
        let service = stand_in::start(move |path, body| {
            assert!(path.starts_with("/browse"));
            let v: Value = serde_json::from_str(body).unwrap();
            let part = match v["continuation"].as_str() {
                None => {
                    assert_eq!((v["browseId"].as_str(), v["params"].as_str()), (Some("VLOLAK5uy_all"), Some("ggMCCAI=")), "asked for as the page said");
                    0
                }
                Some(token) => token.strip_prefix("part").unwrap().parse::<usize>().unwrap(),
            };
            let mut rows: Vec<Value> = (part * 100..part * 100 + 100).map(row).collect();
            if part < 2 {
                rows.push(json!({"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": format!("part{}", part + 1)}}}}));
            }
            let list = if part == 0 { json!({"contents": [{"musicPlaylistShelfRenderer": {"contents": rows}}]}) } else { json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": rows}}]}) };
            (200, list.to_string(), Duration::ZERO)
        });
        let ticket = Ticket::detached();
        let mut more = More { id: "VLOLAK5uy_all".into(), params: "ggMCCAI%3D".into(), token: String::new() };
        let mut all = Vec::new();
        while !more.is_empty() {
            let part = rest(&more, &ticket).unwrap();
            assert_eq!(part.tracks.len(), 100);
            all.extend(part.tracks);
            more = part.more;
        }
        assert_eq!((all.len(), service.count()), (300, 3));
        assert_eq!(all[299].title, "Song 299");
        assert!(rest(&more, &ticket).is_err(), "there is nothing after the end");
    }

    #[test]
    #[ignore = "reaches music.youtube.com"]
    fn live_an_artist_has_all_their_songs_and_records() {
        let ticket = Ticket::detached();
        let artist = page("UC_kRDKYrUlrbtrSiyu5Tflg", &ticket).unwrap();
        println!("{}: {} songs, more: {:?}", artist.title, artist.tracks.len(), artist.rest);
        let began = Instant::now();
        let first = rest(&artist.rest, &ticket).unwrap();
        println!("  the songs: {} in {:?}, more: {}", first.tracks.len(), began.elapsed(), !first.more.is_empty());
        assert!(first.tracks.len() > artist.tracks.len());
        assert!(first.tracks.iter().any(|t| t.credits.len() > 1));
        if !first.more.is_empty() {
            let second = rest(&first.more, &ticket).unwrap();
            println!("  after them: {}, more: {}", second.tracks.len(), !second.more.is_empty());
            assert!(!second.tracks.is_empty());
        }
        for s in &artist.shelves {
            let all = if s.rest.is_empty() { None } else { rest(&s.rest, &ticket).ok().map(|r| (r.cards.len(), r.tracks.len(), !r.more.is_empty())) };
            println!("  {}: {} shown, all: {all:?}", s.title, s.cards.len());
        }
        let albums = artist.shelves.iter().find(|s| s.title == "Albums").unwrap();
        assert!(rest(&albums.rest, &ticket).unwrap().cards.len() >= albums.cards.len());
    }

    /// Runs against the live service; `cargo test -- --ignored` to include it.
    #[test]
    #[ignore]
    fn live_search_home_radio_and_stream() {
        let ticket = crate::work::Ticket::detached();
        let found = search("daft punk", Filter::Songs, &ticket).unwrap();
        assert!(found.tracks.len() >= 20);
        assert!(!home(&ticket).unwrap().is_empty());
        let video = &found.tracks[0].source_id;
        assert!(!radio(video, &ticket).unwrap().0.is_empty());
        let s = stream(video, Quality::Medium, &|| false).unwrap();
        assert!(s.url.starts_with("https://"));
    }
}
