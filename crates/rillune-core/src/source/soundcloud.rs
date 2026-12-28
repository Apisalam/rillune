//! SoundCloud, read without a helper program.
//!
//! Only what it gives everybody without a sign-in: songs in full, in AAC, as plain
//! pieces that are joined into one file. A song it encrypts, or of which it gives thirty
//! seconds, is not shown. Like its own page, every request names the page it comes from,
//! which is read there anew and never kept on disk.

use super::{Quality, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use serde_json::Value;
use std::sync::Mutex;

pub const SOURCE: &str = "SoundCloud";
const LIMIT: usize = 8 * 1024 * 1024;
/// How many songs of a playlist are brought in.
const MOST: usize = 500;

static PAGE: Mutex<String> = Mutex::new(String::new());

fn send(url: url::Url) -> Result<Vec<u8>> {
    let answer = http::client().get(url).send().and_then(|r| r.error_for_status());
    // The address carries what names the page: it is in no message.
    let answer = answer.map_err(reqwest::Error::without_url)?;
    http::body(answer, LIMIT)
}

/// What names the page in every request, read from the page itself. `old` is one that
/// is no longer taken.
fn name(old: Option<&str>) -> Result<String> {
    let known = || PAGE.lock().unwrap_or_else(|e| e.into_inner());
    // Let go of again before the page is asked for: nobody else waits for this answer.
    let now = known().clone();
    if !now.is_empty() && old != Some(now.as_str()) {
        return Ok(now);
    }
    let page = send(url::Url::parse("https://m.soundcloud.com/")?)
        .map_err(|_| anyhow::anyhow!("SoundCloud does not answer. Check the connection and try again."))?;
    let new = named(&String::from_utf8_lossy(&page)).context("SoundCloud answered in a way Rillune does not know yet.")?;
    known().clone_from(&new);
    Ok(new)
}
fn named(page: &str) -> Option<String> {
    page.split("\"clientId\":\"").skip(1).find_map(|rest| {
        let id = rest.split('"').next()?;
        ((16..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_owned())
    })
}

/// Asks, and once more with a new name when the one that was known is no longer taken.
fn ask(address: &str, with: &[(&str, &str)]) -> Result<Value> {
    let url = url::Url::parse(address)?;
    anyhow::ensure!(
        url.scheme() == "https" && url.host_str() == Some("api-v2.soundcloud.com"),
        "SoundCloud named an address that is not its own."
    );
    // The tests put a service of their own in its place, and it has no page to read.
    #[cfg(test)]
    if let Some(base) = super::ytm::stand_in::base() {
        let mut there = url::Url::parse(&format!("{base}/soundcloud{}", url.path()))?;
        there.query_pairs_mut().extend_pairs(url.query_pairs()).extend_pairs(with);
        return Ok(serde_json::from_slice(&send(there)?)?);
    }
    let mut id = name(None)?;
    let mut again = true;
    loop {
        let mut url = url.clone();
        url.query_pairs_mut().extend_pairs(with).append_pair("client_id", &id);
        let error = match send(url) {
            Ok(bytes) => return Ok(serde_json::from_slice(&bytes)?),
            Err(e) => e,
        };
        let Some(http_error) = error.downcast_ref::<reqwest::Error>() else { return Err(error) };
        let refused = http_error.status().is_some_and(|s| matches!(s.as_u16(), 401 | 403));
        anyhow::ensure!(refused && again, "{}", http::explain(http_error));
        again = false;
        id = name(Some(&id))?;
    }
}

/// The kinds a song comes in that anyone may play: in full, and not encrypted.
fn open(v: &Value) -> impl Iterator<Item = &Value> {
    v["media"]["transcodings"].as_array().into_iter().flatten().filter(|t| {
        t["snipped"].as_bool() != Some(true)
            && matches!(t["format"]["protocol"].as_str(), Some("hls" | "progressive"))
            && t["url"].is_string()
    })
}

/// A song that plays in full, or nothing.
fn track(v: &Value) -> Option<Track> {
    let id = v["id"].as_u64()?;
    let location = v["permalink_url"].as_str().and_then(|u| url::Url::parse(u).ok())?;
    if location.scheme() != "https" || !location.host_str().is_some_and(|h| h == "soundcloud.com" || h.ends_with(".soundcloud.com")) {
        return None;
    }
    // A snippet of one that only subscribers may hear, or one that is kept from this country.
    if matches!(v["policy"].as_str(), Some("SNIP" | "BLOCK")) || open(v).next().is_none() {
        return None;
    }
    let who = v["publisher_metadata"]["artist"]
        .as_str()
        .filter(|a| !a.trim().is_empty())
        .or_else(|| v["user"]["username"].as_str())
        .unwrap_or_default();
    let (artist, title) = crate::provider::credit(crate::model::plain(v["title"].as_str()?).trim(), crate::model::plain(who).trim());
    let cover = v["artwork_url"].as_str().or_else(|| v["user"]["avatar_url"].as_str()).unwrap_or_default();
    Some(Track {
        id: format!("soundcloud:{id}"),
        title,
        artist: artist.chars().take(180).collect(),
        album: v["publisher_metadata"]["album_title"].as_str().unwrap_or_default().to_owned(),
        source: SOURCE.into(),
        source_id: id.to_string(),
        location: location.into(),
        thumbnail: if cover.starts_with("https://") { cover.replace("-large.", "-t500x500.") } else { String::new() },
        duration: crate::outside::seconds(v["full_duration"].as_f64().or_else(|| v["duration"].as_f64()).unwrap_or_default() / 1000.),
        ..Track::default()
    })
}

pub fn search(query: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let found = ask("https://api-v2.soundcloud.com/search/tracks", &[("q", query), ("limit", "40")])?;
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    Ok(found["collection"].as_array().into_iter().flatten().filter_map(track).collect())
}

/// The number SoundCloud knows a song by.
fn number(t: &Track) -> Result<String> {
    let id = t.id.strip_prefix("soundcloud:").unwrap_or(&t.source_id);
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(id.to_owned());
    }
    let song = ask("https://api-v2.soundcloud.com/resolve", &[("url", &t.location)])?;
    Ok(song["id"].as_u64().context("SoundCloud does not know that song.")?.to_string())
}
/// The genre its uploader gave a song.
pub fn genre(t: &Track) -> Result<String> {
    let song = ask(&format!("https://api-v2.soundcloud.com/tracks/{}", number(t)?), &[])?;
    Ok(song["genre"].as_str().unwrap_or_default().trim().to_owned())
}
pub fn is_soundcloud(t: &Track) -> bool {
    t.source == SOURCE || t.id.starts_with("soundcloud:")
}
/// What SoundCloud itself plays after a song.
pub fn related(seed: &Track, ticket: &Ticket) -> Result<Vec<Track>> {
    let found = ask(&format!("https://api-v2.soundcloud.com/tracks/{}/related", number(seed)?), &[("limit", "50")])?;
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    Ok(found["collection"].as_array().into_iter().flatten().filter_map(track).filter(|t| t.id != seed.id).collect())
}

/// A playlist, an album or one song, by its link.
pub fn playlist(link: &url::Url, ticket: &Ticket) -> Result<Vec<Track>> {
    let mut link = link.clone();
    link.set_query(None);
    match link.host_str() {
        // What its app shares: a short address that leads to the long one.
        Some("on.soundcloud.com") => {
            let there = http::client().get(link).send().map_err(|e| anyhow::anyhow!(http::explain(&e)))?.url().clone();
            anyhow::ensure!(matches!(there.host_str(), Some("soundcloud.com" | "m.soundcloud.com")), "That link leads away from SoundCloud.");
            link = there;
            link.set_query(None);
        }
        _ => link.set_host(Some("soundcloud.com"))?,
    }
    let found = ask("https://api-v2.soundcloud.com/resolve", &[("url", link.as_str())])?;
    if found["kind"] == "track" {
        return Ok(vec![track(&found).context("SoundCloud does not give that song to everybody.")?]);
    }
    let all = found["tracks"].as_array().context("Use a link to a public SoundCloud playlist, album or song.")?;
    // Only the first few are told of in full; the others by their number.
    let mut list: Vec<Value> = all.iter().take(MOST).cloned().collect();
    let missing: Vec<String> = list.iter().filter(|v| v["title"].is_null()).filter_map(|v| v["id"].as_u64()).map(|n| n.to_string()).collect();
    for some in missing.chunks(50) {
        anyhow::ensure!(!ticket.canceled(), "Canceled");
        let more = ask("https://api-v2.soundcloud.com/tracks", &[("ids", &some.join(","))])?;
        for v in more.as_array().into_iter().flatten() {
            if let Some(at) = list.iter_mut().find(|o| o["id"] == v["id"]) {
                *at = v.clone();
            }
        }
    }
    Ok(list.iter().filter_map(track).collect())
}

/// The pieces a song is made of, one after the other.
pub struct Pieces {
    pub urls: Vec<String>,
    pub mime: String,
    pub codec: &'static str,
    /// Thousands of bits a second.
    pub bitrate: u32,
}

pub fn stream(t: &Track, quality: Quality, canceled: &dyn Fn() -> bool) -> Result<Pieces> {
    let id = t.id.strip_prefix("soundcloud:").unwrap_or(&t.source_id);
    let song = if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        ask(&format!("https://api-v2.soundcloud.com/tracks/{id}"), &[])?
    } else {
        ask("https://api-v2.soundcloud.com/resolve", &[("url", &t.location)])?
    };
    anyhow::ensure!(!canceled(), "Canceled");
    let rate = |v: &Value| -> u32 {
        let preset = v["preset"].as_str().unwrap_or_default();
        let told = preset.split('_').find_map(|p| p.strip_suffix('k').and_then(|n| n.parse().ok()));
        told.unwrap_or(if preset.starts_with("mp3") { 128 } else { 64 })
    };
    let is = |v: &Value, what: &str| v["format"]["mime_type"].as_str().is_some_and(|m| m.contains(what));
    // "abr" is a list of the others, for a player that changes between them.
    let mut kinds: Vec<&Value> = open(&song)
        .filter(|v| (is(v, "mp4a") || is(v, "mpeg")) && !v["preset"].as_str().is_some_and(|p| p.starts_with("abr")))
        .collect();
    kinds.sort_by_key(|v| rate(v));
    let kind = if quality == Quality::Low { kinds.first() } else { kinds.last() };
    let kind = *kind.context("SoundCloud does not give that song to everybody.")?;
    let given = ask(
        kind["url"].as_str().unwrap_or_default(),
        &[("track_authorization", song["track_authorization"].as_str().unwrap_or_default())],
    )?;
    let address = secure(given["url"].as_str().unwrap_or_default())?;
    anyhow::ensure!(!canceled(), "Canceled");
    let urls = if kind["format"]["protocol"] == "progressive" {
        vec![address.into()]
    } else {
        let list = send(address.clone()).map_err(|_| anyhow::anyhow!("SoundCloud did not give the song. Try again."))?;
        pieces(&address, &String::from_utf8_lossy(&list))?
    };
    let (mime, codec) = if is(kind, "mp4a") { ("audio/mp4; codecs=\"mp4a.40.2\"", "AAC") } else { ("audio/mpeg", "MP3") };
    Ok(Pieces { urls, mime: mime.into(), codec, bitrate: rate(kind) })
}

fn secure(address: &str) -> Result<url::Url> {
    let url = url::Url::parse(address).context("SoundCloud gave no address for that song.")?;
    let its_own = |h: &str| {
        ["soundcloud.com", "soundcloud.cloud", "sndcdn.com"].iter().any(|d| h == *d || h.strip_suffix(d).is_some_and(|s| s.ends_with('.')))
    };
    anyhow::ensure!(url.scheme() == "https" && url.host_str().is_some_and(its_own), "SoundCloud named an address that is not its own.");
    Ok(url)
}

/// What a list of pieces names, its beginning first.
fn pieces(from: &url::Url, list: &str) -> Result<Vec<String>> {
    const ODD: &str = "SoundCloud answered in a way Rillune does not know yet.";
    const NONE: &str = "SoundCloud did not give the song. Try again.";
    anyhow::ensure!(list.starts_with("#EXTM3U"), NONE);
    let mut urls = Vec::new();
    for line in list.lines().map(str::trim) {
        if let Some(how) = line.strip_prefix("#EXT-X-KEY:") {
            anyhow::ensure!(how.contains("METHOD=NONE"), "SoundCloud gives that song encrypted, and Rillune does not open what is.");
        } else if let Some(start) = line.strip_prefix("#EXT-X-MAP:") {
            anyhow::ensure!(!start.contains("BYTERANGE"), ODD);
            let uri = start.split("URI=\"").nth(1).and_then(|u| u.split('"').next()).context(NONE)?;
            urls.push(secure(from.join(uri)?.as_str())?.into());
        } else if line.starts_with("#EXT-X-BYTERANGE") || line.starts_with("#EXT-X-STREAM-INF") {
            anyhow::bail!(ODD);
        } else if !line.is_empty() && !line.starts_with('#') {
            urls.push(secure(from.join(line)?.as_str())?.into());
        }
    }
    anyhow::ensure!(!urls.is_empty() && urls.len() <= 4000, NONE);
    Ok(urls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song(protocol: &str, policy: &str) -> Value {
        json!({"id": 7, "title": "Salt Lamps", "permalink_url": "https://soundcloud.com/a/salt-lamps", "policy": policy, "full_duration": 61_500,
            "artwork_url": "https://i1.sndcdn.com/artworks-1-large.jpg", "user": {"username": "June Harbor"},
            "media": {"transcodings": [{"url": "https://api-v2.soundcloud.com/media/7", "preset": "aac_160k", "snipped": false,
                "format": {"protocol": protocol, "mime_type": "audio/mp4; codecs=\"mp4a.40.2\""}}]}})
    }
    #[test]
    fn only_songs_that_play_in_full_and_are_not_encrypted_are_shown() {
        let t = track(&song("hls", "ALLOW")).unwrap();
        assert_eq!((t.id.as_str(), t.artist.as_str(), t.duration), ("soundcloud:7", "June Harbor", 61.5));
        assert_eq!(t.thumbnail, "https://i1.sndcdn.com/artworks-1-t500x500.jpg");
        assert!(track(&song("hls", "SNIP")).is_none());
        assert!(track(&song("hls", "BLOCK")).is_none());
        assert!(track(&song("ctr-encrypted-hls", "ALLOW")).is_none());
        assert!(track(&song("cbc-encrypted-hls", "ALLOW")).is_none());
        let mut elsewhere = song("hls", "ALLOW");
        elsewhere["permalink_url"] = json!("https://soundcloud.com.example/a");
        assert!(track(&elsewhere).is_none());
    }
    #[test]
    fn the_page_names_itself() {
        let id = "a1".repeat(16);
        assert_eq!(named(&format!("{{\"a\":1,\"clientId\":\"{id}\",\"b\":2}}")), Some(id));
        assert_eq!(named("{\"clientId\":\"a b\"}"), None);
    }
    #[test]
    fn a_list_of_pieces_is_read_and_an_encrypted_one_refused() {
        let at = url::Url::parse("https://playback.media-streaming.soundcloud.cloud/x/list.m3u8").unwrap();
        let list = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4?a=1\"\n#EXTINF:10,\ndata0.m4s\n#EXTINF:10,\nhttps://cf-hls-media.sndcdn.com/data1.m4s\n#EXT-X-ENDLIST\n";
        assert_eq!(
            pieces(&at, list).unwrap(),
            [
                "https://playback.media-streaming.soundcloud.cloud/x/init.mp4?a=1",
                "https://playback.media-streaming.soundcloud.cloud/x/data0.m4s",
                "https://cf-hls-media.sndcdn.com/data1.m4s"
            ]
        );
        assert!(pieces(&at, &list.replace("#EXTINF:10,\ndata0", "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://a\"\ndata0")).is_err());
        assert!(pieces(&at, &list.replace("cf-hls-media.sndcdn.com", "example.com")).is_err());
        assert!(pieces(&at, "<html>").is_err());
    }
    #[test]
    fn a_broken_answer_is_no_more_than_that() {
        let at = url::Url::parse("https://playback.media-streaming.soundcloud.cloud/x/list.m3u8").unwrap();
        let list = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4?a=1\"\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:10,\ndata0.m4s\nhttps://cf-hls-media.sndcdn.com/data1.m4s\n";
        let good = song("hls", "ALLOW").to_string();
        let page = format!("{{\"clientId\":\"{}\"}}", "a1".repeat(16));
        crate::outside::broken::all("soundcloud", 8000, &[good.as_bytes(), list.as_bytes(), page.as_bytes()], |b| {
            let text = String::from_utf8_lossy(b);
            named(&text);
            if let Ok(urls) = pieces(&at, &text) {
                assert!(urls.iter().all(|u| secure(u).is_ok()));
            }
            if let Ok(v) = serde_json::from_slice(b) {
                assert!(track(&v).is_none_or(|t| t.duration.is_finite()));
            }
        });
    }
    #[test]
    #[ignore = "reaches soundcloud.com"]
    fn live_songs_are_found_and_come_in_pieces() {
        let found = search("Kevin MacLeod", &Ticket::detached()).unwrap();
        assert!(found.len() > 5);
        for t in found.iter().take(3) {
            let p = stream(t, Quality::High, &|| false).unwrap();
            println!("{} - {}: {} {} kbit/s, {} pieces", t.artist, t.title, p.codec, p.bitrate, p.urls.len());
            assert!(p.urls.len() > 2);
        }
        let one = playlist(&url::Url::parse("https://soundcloud.com/kevin-9-1/carefree").unwrap(), &Ticket::detached()).unwrap();
        assert_eq!(one[0].title, "Carefree");
        // A list of more songs than are told of at once.
        let lists = ask("https://api-v2.soundcloud.com/search/playlists", &[("q", "kevin macleod"), ("limit", "10")]).unwrap();
        let list = lists["collection"].as_array().unwrap().iter().find(|l| l["track_count"].as_u64().is_some_and(|n| n > 20)).unwrap();
        let songs = playlist(&url::Url::parse(list["permalink_url"].as_str().unwrap()).unwrap(), &Ticket::detached()).unwrap();
        println!("{} of {} songs of a playlist", songs.len(), list["track_count"]);
        assert!(songs.len() > 10);
    }
}
