//! YouTube Music, read through the same API its own web app uses.
//!
//! Catalogue calls (search, Home, artists, records, playlists, radio, lyrics) go to
//! `music.youtube.com/youtubei/v1` as the `WEB_REMIX` client and need no sign-in.
//! The address of the audio comes from the `player` call made as one of the clients
//! that YouTube still answers with direct, unciphered addresses, after a visit to
//! the YouTube front page has handed out a visitor token. If every client is
//! refused, the caller falls back to yt-dlp.

pub mod parse;

use super::{Card, Filter, Found, Page, Quality, Shelf, Stream, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const API: &str = "https://music.youtube.com/youtubei/v1";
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

fn post(endpoint: &str, body: Value, ticket: &Ticket) -> Result<Value> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let response = http::client()
        .post(format!("{API}/{endpoint}?prettyPrint=false"))
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-Youtube-Client-Name", "67")
        .header("X-Youtube-Client-Version", REMIX_VERSION)
        .json(&body)
        .send()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?
        .error_for_status()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let bytes = http::body(response, ANSWER_LIMIT)?;
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    serde_json::from_slice(&bytes).context("YouTube Music answered with something unreadable")
}

fn clean_query(query: &str) -> String {
    query
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect()
}

/// One page of search results. `next` continues from a previous page's token.
pub fn search(query: &str, filter: Filter, ticket: &Ticket) -> Result<Found> {
    let query = clean_query(query);
    if query.is_empty() {
        return Ok(Found::default());
    }
    let mut body = json!({"context": remix_context(), "query": query});
    if let Some(p) = params(filter) {
        body["params"] = json!(p.replace("%3D", "="));
    }
    let answer = post("search", body, ticket)?;
    let mut found = parse::search(&answer);
    found.tracks.retain(|t| !t.grey);
    // A songs search answers twenty at a time; one more page gives the list some
    // depth without making the first answer wait on the second.
    if filter == Filter::Songs
        && found.tracks.len() < 40
        && let Some(token) = parse::continuation(&answer)
        && !ticket.canceled()
        && let Ok(more) = continue_search(&token, ticket)
    {
        let seen: std::collections::HashSet<String> =
            found.tracks.iter().map(|t| t.id.clone()).collect();
        found
            .tracks
            .extend(more.tracks.into_iter().filter(|t| !t.grey && !seen.contains(&t.id)));
    }
    Ok(found)
}

/// The first page of songs alone, and the token of the next.
pub fn search_first(query: &str, filter: Filter, ticket: &Ticket) -> Result<(Vec<crate::model::Track>, Option<String>)> {
    let query = clean_query(query);
    let mut body = json!({"context": remix_context(), "query": query});
    if let Some(p) = params(filter) {
        body["params"] = json!(p.replace("%3D", "="));
    }
    let answer = post("search", body, ticket)?;
    let mut tracks = parse::search(&answer).tracks;
    tracks.retain(|t| !t.grey);
    Ok((tracks, parse::continuation(&answer)))
}
/// The page after it.
pub fn search_more(token: &str, ticket: &Ticket) -> Result<Vec<crate::model::Track>> {
    continue_search(token, ticket).map(|f| f.tracks.into_iter().filter(|t| !t.grey).collect())
}

fn continue_search(token: &str, ticket: &Ticket) -> Result<Found> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let response = http::client()
        .post(format!(
            "{API}/search?prettyPrint=false&ctoken={t}&continuation={t}&type=next",
            t = urlencode(token)
        ))
        .header("Origin", "https://music.youtube.com")
        .json(&json!({"context": remix_context()}))
        .send()?
        .error_for_status()?;
    let v: Value = serde_json::from_slice(&http::body(response, ANSWER_LIMIT)?)?;
    Ok(parse::search(&v))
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
