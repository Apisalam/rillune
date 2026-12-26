//! Bringing playlists in from elsewhere: other services' public links, and playlist
//! files. An imported song carries its name, artist and length; the player matches it
//! to a recording it can stream the first time it is played (see `provider::direct`).

use crate::{model::Track, model::digest, outside, source::http, work::Ticket};
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::Path;

/// The label imported songs carry until they are matched to a recording.
pub fn label(service: &str) -> String {
    format!("{service} import")
}

/// Whether a song came from an import and still needs matching.
pub fn imported(source: &str) -> bool {
    source.ends_with(" import")
}

fn song(service: &str, key: &str, title: &str, artist: &str, album: &str, seconds: f64, cover: &str) -> Option<Track> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let artist = artist.trim();
    Some(Track {
        id: format!(
            "{}:{}",
            service.to_ascii_lowercase().replace(' ', ""),
            if key.is_empty() {
                digest(format!("{title} {artist}").as_bytes())
            } else {
                key.to_owned()
            }
        ),
        title: title.chars().take(300).collect(),
        artist: artist.chars().take(180).collect(),
        album: album.chars().take(300).collect(),
        source: label(service),
        location: format!("ytsearch1:{artist} {title}"),
        duration: outside::seconds(seconds),
        thumbnail: if cover.starts_with("https://") { cover.to_owned() } else { String::new() },
        ..Track::default()
    })
}

fn get_json(url: &str, ticket: &Ticket) -> Result<Value> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let response = http::client()
        .get(url)
        .send()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?
        .error_for_status()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    Ok(serde_json::from_slice(&http::body(response, 16 * 1024 * 1024)?)?)
}

fn id_after(url: &url::Url, word: &str) -> Option<String> {
    let parts: Vec<_> = url.path_segments()?.collect();
    let i = parts.iter().position(|p| *p == word)?;
    parts
        .get(i + 1)
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)))
}

/// A public Deezer playlist or album, every page of it.
pub fn deezer(url: &url::Url, ticket: &Ticket) -> Result<(String, Vec<Track>)> {
    let (kind, id) = if let Some(id) = id_after(url, "playlist") {
        ("playlist", id)
    } else if let Some(id) = id_after(url, "album") {
        ("album", id)
    } else {
        anyhow::bail!("Use a Deezer playlist or album link");
    };
    anyhow::ensure!(id.bytes().all(|b| b.is_ascii_digit()), "That Deezer id is not valid");
    let head = get_json(&format!("https://api.deezer.com/{kind}/{id}"), ticket)?;
    anyhow::ensure!(head["error"].is_null(), "Deezer does not share that {kind}");
    let name = head["title"].as_str().unwrap_or("Deezer import").to_owned();
    let mut tracks = Vec::new();
    let mut next = Some(format!("https://api.deezer.com/{kind}/{id}/tracks?limit=100"));
    let mut pages = 0;
    while let Some(page) = next.take() {
        if pages >= 100 || tracks.len() >= 5000 {
            break;
        }
        pages += 1;
        let v = get_json(&page, ticket)?;
        for t in v["data"].as_array().into_iter().flatten() {
            if let Some(s) = song(
                "Deezer",
                &t["id"].as_u64().map(|i| i.to_string()).unwrap_or_default(),
                t["title"].as_str().unwrap_or_default(),
                t["artist"]["name"].as_str().unwrap_or_default(),
                t["album"]["title"].as_str().or(head["title"].as_str()).unwrap_or_default(),
                t["duration"].as_f64().unwrap_or_default(),
                t["album"]["cover_big"].as_str().or(head["cover_big"].as_str()).unwrap_or_default(),
            ) {
                tracks.push(s);
            }
        }
        next = v["next"]
            .as_str()
            .filter(|n| n.starts_with("https://api.deezer.com/"))
            .map(str::to_owned);
    }
    anyhow::ensure!(!tracks.is_empty(), "That Deezer {kind} has no songs it shares");
    Ok((name, tracks))
}

/// A public Apple Music album (through the iTunes lookup) or playlist (from the
/// structured data the page carries).
pub fn apple(url: &url::Url, ticket: &Ticket) -> Result<(String, Vec<Track>)> {
    let parts: Vec<_> = url.path_segments().into_iter().flatten().collect();
    if parts.contains(&"album") {
        // An album link ends in the album's number: /album/name/1440806041.
        let id = parts
            .last()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .context("Use an Apple Music album link")?;
        let v = get_json(&format!("https://itunes.apple.com/lookup?id={id}&entity=song&limit=200"), ticket)?;
        let results = v["results"].as_array().context("Apple Music does not share that album")?;
        let name = results
            .iter()
            .find(|r| r["wrapperType"] == "collection")
            .and_then(|r| r["collectionName"].as_str())
            .unwrap_or("Apple Music import")
            .to_owned();
        let tracks: Vec<Track> = results
            .iter()
            .filter(|r| r["wrapperType"] == "track")
            .filter_map(|r| {
                song(
                    "Apple Music",
                    &r["trackId"].as_u64().map(|i| i.to_string()).unwrap_or_default(),
                    r["trackName"].as_str().unwrap_or_default(),
                    r["artistName"].as_str().unwrap_or_default(),
                    r["collectionName"].as_str().unwrap_or_default(),
                    r["trackTimeMillis"].as_f64().unwrap_or_default() / 1000.,
                    &r["artworkUrl100"].as_str().unwrap_or_default().replace("100x100", "600x600"),
                )
            })
            .collect();
        anyhow::ensure!(!tracks.is_empty(), "That Apple Music album has no songs it shares");
        return Ok((name, tracks));
    }
    anyhow::ensure!(parts.contains(&"playlist"), "Use an Apple Music album or playlist link");
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let page = http::client()
        .get(url.as_str())
        .send()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?
        .error_for_status()
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    let html = String::from_utf8_lossy(&http::body(page, 8 * 1024 * 1024)?).into_owned();
    let (name, tracks) = apple_playlist_page(&html);
    anyhow::ensure!(!tracks.is_empty(), "Apple Music did not expose the songs of that playlist");
    Ok((name, tracks))
}

/// The playlist the page describes in its `schema:music-playlist` structured data.
pub fn apple_playlist_page(html: &str) -> (String, Vec<Track>) {
    let mut name = String::from("Apple Music import");
    let mut tracks = Vec::new();
    let mut from = 0;
    while let Some(i) = html[from..].find("<script") {
        let start = from + i;
        let Some(open_end) = html[start..].find('>') else { break };
        let body_start = start + open_end + 1;
        let Some(close) = html[body_start..].find("</script>") else { break };
        let tag = &html[start..body_start];
        let body = &html[body_start..body_start + close];
        from = body_start + close;
        if !(tag.contains("schema:music-playlist") || tag.contains("application/ld+json")) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(body.trim()) else { continue };
        if v["@type"] != "MusicPlaylist" {
            continue;
        }
        if let Some(n) = v["name"].as_str() {
            name = n.to_owned();
        }
        for t in v["track"].as_array().into_iter().flatten() {
            let seconds = t["duration"].as_str().map(iso_seconds).unwrap_or_default();
            let artist = t["byArtist"][0]["name"]
                .as_str()
                .or(t["byArtist"]["name"].as_str())
                .unwrap_or_default();
            if let Some(s) = song(
                "Apple Music",
                "",
                t["name"].as_str().unwrap_or_default(),
                artist,
                t["inAlbum"]["name"].as_str().unwrap_or_default(),
                seconds,
                "",
            ) {
                tracks.push(s);
            }
        }
    }
    // The description for search engines names no artists; the page's own data does.
    let full = apple_page_data(html);
    (name, if full.len() >= tracks.len() && !full.is_empty() { full } else { tracks })
}

/// The songs in the data Apple's page draws itself from.
fn apple_page_data(html: &str) -> Vec<Track> {
    fn walk(v: &Value, found: &mut Vec<Track>) {
        match v {
            Value::Object(o) => {
                let text = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or_default();
                if !text("artistName").is_empty() && !text("title").is_empty() && o.contains_key("duration") {
                    let album = v["tertiaryLinks"][0]["title"].as_str().unwrap_or_default();
                    let art = v["artwork"]["dictionary"]["url"].as_str().unwrap_or_default();
                    let art = art.replace("{w}", "600").replace("{h}", "600").replace("{c}", "bb").replace("{f}", "jpg");
                    let seconds = v["duration"].as_f64().unwrap_or_default() / 1000.;
                    found.extend(song("Apple Music", "", text("title"), text("artistName"), album, seconds, &art));
                    return;
                }
                o.values().for_each(|v| walk(v, found));
            }
            Value::Array(list) => list.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let data = html
        .split_once("id=\"serialized-server-data\"")
        .and_then(|(_, rest)| rest.split_once('>'))
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .and_then(|(data, _)| serde_json::from_str::<Value>(data.trim()).ok());
    if let Some(data) = data {
        walk(&data, &mut found);
    }
    found
}

/// `PT3M45S` as seconds.
pub fn iso_seconds(text: &str) -> f64 {
    let mut total = 0.;
    let mut number = String::new();
    for c in text.trim_start_matches("PT").chars() {
        match c {
            '0'..='9' | '.' => number.push(c),
            'H' => {
                total += number.parse::<f64>().unwrap_or(0.) * 3600.;
                number.clear();
            }
            'M' => {
                total += number.parse::<f64>().unwrap_or(0.) * 60.;
                number.clear();
            }
            'S' => {
                total += number.parse::<f64>().unwrap_or(0.);
                number.clear();
            }
            _ => number.clear(),
        }
    }
    total
}

/// Every song of a public Spotify playlist, through the same anonymous access the
/// embed player uses, a hundred at a time.
pub fn spotify_full(playlist: &str, token: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    const HASH: &str = "8964e8eafb21aa992a7d951d256d83285c04be2105d209262901de70cb97584a";
    let mut tracks = Vec::new();
    let mut offset = 0usize;
    let mut total = usize::MAX;
    let mut guard = 0;
    while offset < total && guard < 100 {
        guard += 1;
        anyhow::ensure!(!ticket.canceled(), "Canceled");
        let body = serde_json::json!({
            "variables": {"uri": format!("spotify:playlist:{playlist}"), "offset": offset, "limit": 100, "enableWatchFeedEntrypoint": true},
            "operationName": "fetchPlaylist",
            "extensions": {"persistedQuery": {"version": 1, "sha256Hash": HASH}},
        });
        let response = http::client()
            .post("https://api-partner.spotify.com/pathfinder/v1/query")
            .bearer_auth(token)
            .header("Referer", "https://open.spotify.com/")
            .json(&body)
            .send()
            .map_err(|e| anyhow::anyhow!(http::explain(&e)))?
            .error_for_status()
            .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
        let v: Value = serde_json::from_slice(&http::body(response, 16 * 1024 * 1024)?)?;
        let (page, count) = spotify_page(&v);
        // Entries without a name count as well, or the next page begins too early.
        let entries = spotify_entries(&v);
        if total == usize::MAX {
            total = count.unwrap_or(entries);
        }
        if entries == 0 {
            break;
        }
        offset += entries;
        tracks.extend(page);
    }
    anyhow::ensure!(!tracks.is_empty(), "Spotify did not list that playlist's songs");
    Ok(tracks)
}

fn spotify_entries(v: &Value) -> usize {
    v["data"]["playlistV2"]["content"]["items"].as_array().map_or(0, Vec::len)
}

/// One page of a Pathfinder playlist answer, and the playlist's total.
pub fn spotify_page(v: &Value) -> (Vec<Track>, Option<usize>) {
    let content = &v["data"]["playlistV2"]["content"];
    let total = content["totalCount"].as_u64().map(|n| n as usize);
    let tracks = content["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let t = if item["itemV2"]["data"].is_object() {
                &item["itemV2"]["data"]
            } else {
                &item["item"]["data"]
            };
            let artists: Vec<&str> = t["artists"]["items"]
                .as_array()
                .or(t["albumOfTrack"]["artists"]["items"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|a| a["profile"]["name"].as_str())
                .collect();
            let ms = t["trackDuration"]["totalMilliseconds"]
                .as_f64()
                .or(t["duration"]["totalMilliseconds"].as_f64())
                .unwrap_or_default();
            let cover = t["albumOfTrack"]["coverArt"]["sources"]
                .as_array()
                .and_then(|s| s.last())
                .and_then(|s| s["url"].as_str())
                .unwrap_or_default();
            let key = t["uri"].as_str().unwrap_or_default().rsplit(':').next().unwrap_or_default();
            song(
                "Spotify",
                key,
                t["name"].as_str().unwrap_or_default(),
                &artists.join(", "),
                t["albumOfTrack"]["name"].as_str().unwrap_or_default(),
                ms / 1000.,
                cover,
            )
        })
        .collect();
    (tracks, total)
}

/// Songs from an M3U playlist file: local paths become library songs; lines with
/// an `#EXTINF` title and no readable file become imports matched by name.
pub fn m3u(path: &Path) -> Result<(String, Vec<Track>)> {
    m3u_text(path, &text_of(path)?)
}
fn m3u_text(path: &Path, text: &str) -> Result<(String, Vec<Track>)> {
    let mut pending: Option<(String, f64)> = None;
    let mut tracks = Vec::new();
    let mut looked = 0;
    let near = Near::new(path);
    // Old Macs end a line with a return alone.
    for line in text.split(['\n', '\r']).map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let (seconds, name) = info.split_once(',').unwrap_or(("0", info));
            // Players of radio lists write more behind the seconds.
            let seconds = seconds.split_whitespace().next().unwrap_or_default();
            pending = Some((name.trim().to_owned(), seconds.parse().unwrap_or(0.)));
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(t) = near.found(line) {
            tracks.push(t);
        } else if let Some((name, seconds)) = pending.take() {
            let (artist, title) = name.split_once(" - ").unwrap_or(("", name.as_str()));
            if let Some(s) = song("Playlist", "", title, artist, "", seconds, "") {
                tracks.push(s);
            }
        }
        pending = None;
        looked += 1;
        if tracks.len() >= MOST || looked >= LOOKED {
            break;
        }
    }
    anyhow::ensure!(!tracks.is_empty(), "That playlist file names no songs Rillune can find");
    Ok((stem(path), tracks))
}

/// The most songs of one list, and the most entries of it that are looked for on the disk.
const MOST: usize = 5000;
const LOOKED: usize = 20_000;

/// A playlist file of any kind Rillune knows, told apart by its ending.
pub fn playlist_file(path: &Path) -> Result<(String, Vec<Track>)> {
    playlist_text(path, &text_of(path)?)
}
fn playlist_text(path: &Path, text: &str) -> Result<(String, Vec<Track>)> {
    match path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase().as_str() {
        "json" => json_text(path, text),
        "pls" => pls(path, text),
        "xspf" => xspf(path, text),
        "csv" => csv(path, text),
        _ => m3u_text(path, text),
    }
}

fn text_of(path: &Path) -> Result<String> {
    const LARGEST: u64 = 32 * 1024 * 1024;
    let size = path.metadata().context("That playlist file could not be read")?.len();
    anyhow::ensure!(size <= LARGEST, "That playlist file is too large");
    Ok(outside::text(&outside::read(path, LARGEST).context("That playlist file could not be read")?))
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported playlist".into())
}

/// Where a list lies, and what its songs are looked for from.
struct Near<'a> {
    list: &'a Path,
    /// Shares that did not answer. Each time they are asked takes seconds, and a list may name
    /// thousands of songs on them.
    silent: std::cell::RefCell<Vec<std::path::PathBuf>>,
}
impl<'a> Near<'a> {
    fn new(list: &'a Path) -> Self {
        Self { list, silent: Default::default() }
    }
    /// The song on the disk that the list means.
    fn found(&self, location: &str) -> Option<Track> {
        let base = self.list.parent().unwrap_or(Path::new("."));
        let file = match url::Url::parse(location) {
            // "file:///C:" names no file, and the reader of addresses trips over the like.
            Ok(u) if u.scheme() == "file" && cfg!(windows) && !u.path().trim_start_matches('/').contains('/') => return None,
            Ok(u) if u.scheme() == "file" => outside::guarded("That is no file.", || u.to_file_path().map_err(|()| anyhow::anyhow!("no file"))).ok()?,
            _ if location.is_empty() || location.starts_with("http") => return None,
            // A list written on Windows and read elsewhere.
            _ if !cfg!(windows) && location.contains('\\') && !base.join(location).exists() => base.join(location.replace('\\', "/")),
            // `join` keeps a whole path as it is.
            _ => base.join(location),
        };
        if !outside::may_open(&file, self.list) {
            return None;
        }
        if let Some(share) = outside::share(&file) {
            // The tests ask nobody on the network they run in.
            if cfg!(test) || self.silent.borrow().contains(&share) {
                return None;
            }
            if !share.is_dir() {
                self.silent.borrow_mut().push(share);
                return None;
            }
        }
        outside::guarded("That file could not be read.", || Track::local(&file)).ok()
    }
}

/// A song a file points at when it is there, or one to be found by its name.
fn pointed(near: &Near, location: &str, title: &str, artist: &str, album: &str, seconds: f64) -> Option<Track> {
    if let Some(t) = near.found(location) {
        return Some(t);
    }
    let (by, name) = match title.split_once(" - ") {
        Some((by, name)) if artist.is_empty() => (by, name),
        _ => (artist, title),
    };
    song("Playlist", "", name, by, album, seconds, "")
}

/// Winamp's and Shoutcast's list: `File1=`, `Title1=`, `Length1=`.
fn pls(path: &Path, text: &str) -> Result<(String, Vec<Track>)> {
    let mut rows: std::collections::BTreeMap<usize, [String; 3]> = Default::default();
    for (key, value) in text.split(['\n', '\r']).filter_map(|l| l.split_once('=')) {
        let key = key.trim().to_ascii_lowercase();
        for (at, word) in ["file", "title", "length"].into_iter().enumerate() {
            if let Some(n) = key.strip_prefix(word).and_then(|n| n.parse().ok())
                && (rows.len() < LOOKED || rows.contains_key(&n))
            {
                rows.entry(n).or_default()[at] = value.trim().to_owned();
            }
        }
    }
    let near = Near::new(path);
    let tracks: Vec<Track> = rows
        .into_values()
        .take(MOST)
        .filter_map(|[file, title, length]| pointed(&near, &file, &title, "", "", length.parse().unwrap_or(0.)))
        .collect();
    anyhow::ensure!(!tracks.is_empty(), "That playlist file names no songs Rillune can find");
    Ok((stem(path), tracks))
}

/// Text of an XML file, with the letters that are written as `&amp;`, `&#39;` or `&#x27;`.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // No name of a letter is longer.
        let end = rest.bytes().take(12).position(|b| b == b';');
        let letter = end.and_then(|end| match &rest[1..end] {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "amp" => Some('&'),
            n => {
                let n = n.strip_prefix('#')?;
                match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                }
                .and_then(char::from_u32)
            }
        });
        match (letter, end) {
            (Some(letter), Some(end)) => {
                out.push(letter);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What stands in an XML element, and what comes behind it. Only what a list needs: the first
/// element of that name, whatever else is written into its tag.
fn element<'a>(text: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let open = format!("<{name}");
    let mut from = 0;
    loop {
        let behind = from + text[from..].find(&open)? + open.len();
        // `<track` also begins `<trackList>`.
        if text[behind..].starts_with(|c: char| c == '>' || c == '/' || c.is_ascii_whitespace()) {
            let end = behind + text[behind..].find('>')?;
            if text[..end].ends_with('/') {
                return Some(("", &text[end + 1..]));
            }
            return text[end + 1..].split_once(&format!("</{name}>"));
        }
        from = behind;
    }
}

/// The XML list VLC and Audacious write.
fn xspf(path: &Path, text: &str) -> Result<(String, Vec<Track>)> {
    let tag = |part: &str, name: &str| {
        let value = element(part, name).map_or("", |(value, _)| value.trim());
        match value.strip_prefix("<![CDATA[").and_then(|v| v.strip_suffix("]]>")) {
            Some(as_it_is) => as_it_is.trim().to_owned(),
            None => unescaped(value),
        }
    };
    let (head, mut rest) = text.split_once("<trackList").unwrap_or((text, text));
    let name = tag(head, "title");
    let (mut tracks, near) = (Vec::new(), Near::new(path));
    for _ in 0..MOST {
        let Some((p, behind)) = element(rest, "track") else { break };
        rest = behind;
        let seconds = tag(p, "duration").parse::<f64>().unwrap_or(0.) / 1000.;
        tracks.extend(pointed(&near, &tag(p, "location"), &tag(p, "title"), &tag(p, "creator"), &tag(p, "album"), seconds));
    }
    anyhow::ensure!(!tracks.is_empty(), "That playlist file names no songs Rillune can find");
    Ok((if name.is_empty() { stem(path) } else { name }, tracks))
}

/// The rows of a CSV file, quotes and all, no more of them than are looked at.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    /// No table of songs has more columns, and no cell of one more letters.
    const WIDE: usize = 200;
    const LONG: usize = 4000;
    let first = text.lines().next().unwrap_or_default();
    let mark = [',', ';', '\t'].into_iter().max_by_key(|m| first.matches(*m).count()).unwrap_or(',');
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            // A quote opens a cell at its beginning; behind that it means inches.
            '"' if cell.is_empty() => quoted = true,
            c if c == mark && !quoted => {
                let cell = std::mem::take(&mut cell);
                if row.len() < WIDE {
                    row.push(cell);
                }
            }
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                if rows.len() > MOST {
                    return rows;
                }
            }
            '\r' if !quoted => {}
            c if cell.len() < LONG => cell.push(c),
            _ => {}
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// A table with headings, the way Exportify, TuneMyMusic and Soundiiz write one.
fn csv(path: &Path, text: &str) -> Result<(String, Vec<Track>)> {
    let mut rows = csv_rows(text).into_iter();
    let head: Vec<String> = rows.next().unwrap_or_default().iter().map(|h| h.trim().to_lowercase()).collect();
    let find = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let title = find(&["track name", "title", "name", "song", "track"]).context("That table has no column with song titles")?;
    let artist = find(&["artist name(s)", "artist name", "artist", "artists"]);
    let album = find(&["album name", "album"]);
    let millis = find(&["duration (ms)", "track duration (ms)", "duration_ms"]);
    let isrc = find(&["isrc"]);
    let tracks: Vec<Track> = rows
        .take(MOST)
        .filter_map(|row| {
            let cell = |at: Option<usize>| at.and_then(|i| row.get(i)).map(|c| c.trim()).unwrap_or_default();
            let seconds = cell(millis).parse::<f64>().unwrap_or(0.) / 1000.;
            let mut t = song("Playlist", "", cell(Some(title)), cell(artist), cell(album), seconds, "")?;
            t.isrc = outside::line(cell(isrc), 40);
            Some(t)
        })
        .collect();
    anyhow::ensure!(!tracks.is_empty(), "That playlist file names no songs");
    Ok((stem(path), tracks))
}

#[cfg(test)]
mod file_tests {
    use super::*;

    fn read(name: &str, text: &str) -> Result<(String, Vec<Track>)> {
        let path = std::env::temp_dir().join(format!("rillune-{}-{name}", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let out = playlist_file(&path);
        std::fs::remove_file(path).ok();
        out
    }

    #[test]
    #[ignore = "reaches the services"]
    fn public_playlists_are_read_from_the_services() {
        let tools = crate::provider::Tools::discover("", "");
        for link in [
            "https://www.deezer.com/playlist/3155776842",
            "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
            "https://music.apple.com/us/playlist/todays-hits/pl.f4d106fed2bd41149aaacabb233eb5eb",
            "https://music.youtube.com/playlist?list=RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs",
        ] {
            match crate::provider::playlist(&tools, link, &Ticket::detached()) {
                Ok(t) => println!("{link}: {} songs, first {} - {}", t.len(), t[0].artist, t[0].title),
                Err(e) => println!("{link}: {e}"),
            }
        }
    }

    #[test]
    fn every_kind_of_playlist_file_names_its_songs() {
        let (_, t) = read("a.pls", "[playlist]\nFile2=x.mp3\nTitle2=B - Two\nFile1=y.mp3\nTitle1=A - One\nLength1=61\n").unwrap();
        assert_eq!((t[0].artist.as_str(), t[0].title.as_str(), t[0].duration), ("A", "One", 61.));
        assert_eq!(t[1].title, "Two");
        let (name, t) = read(
            "a.xspf",
            "<playlist><title>Late &amp; loud</title><trackList><track><location>file:///none.flac</location><title>It&apos;s</title><creator>C</creator><duration>90000</duration></track></trackList></playlist>",
        )
        .unwrap();
        assert_eq!((name.as_str(), t[0].title.as_str(), t[0].artist.as_str(), t[0].duration), ("Late & loud", "It's", "C", 90.));
        let (_, t) = read("a.csv", "Track URI,Track Name,Artist Name(s),Album Name,Duration (ms),ISRC\r\nx,\"Hello, \"\"you\"\"\",D,E,200000,USX1\r\n").unwrap();
        assert_eq!((t[0].title.as_str(), t[0].isrc.as_str(), t[0].duration), ("Hello, \"you\"", "USX1", 200.));
        let (_, t) = read("b.csv", "Title;Artist\nOne;A\nTwo;B\n").unwrap();
        assert_eq!((t.len(), t[1].artist.as_str()), (2, "B"));
        let page = r#"<script type="application/json" id="serialized-server-data">{"data":[{"items":[{"title":"One","artistName":"A","duration":61000,"tertiaryLinks":[{"title":"Rec"}]}]}]}</script>"#;
        let (_, t) = apple_playlist_page(page);
        assert_eq!((t[0].artist.as_str(), t[0].album.as_str(), t[0].duration), ("A", "Rec", 61.));
        assert!(read("c.csv", "a,b\n1,2\n").is_err());
        assert!(read("a.txt", "").is_err());
    }

    fn read_bytes(name: &str, bytes: &[u8]) -> Result<(String, Vec<Track>)> {
        let path = std::env::temp_dir().join(format!("rillune-b{}-{:?}-{name}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::write(&path, bytes).unwrap();
        let out = playlist_file(&path);
        std::fs::remove_file(path).ok();
        out
    }

    #[test]
    fn lists_from_older_programs_keep_their_letters() {
        let list = "#EXTM3U\r\n#EXTINF:61,Björk - Jóga\r\nnot-here.mp3\r\n";
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain(list.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        for bytes in [list.as_bytes().to_vec(), ["\u{feff}", list].concat().into_bytes(), wide] {
            let (_, t) = read_bytes("a.m3u", &bytes).unwrap();
            assert_eq!((t[0].artist.as_str(), t[0].title.as_str(), t[0].duration), ("Björk", "Jóga", 61.));
        }
        let (_, t) = read_bytes("old.m3u", b"#EXTINF:61 tvg-id=\"x\",Bj\xF6rk - J\xF3ga\rnot-here.mp3\r#EXTINF:5,A - Two\rtwo.mp3").unwrap();
        assert_eq!(t.len(), 2, "a return alone ends a line as well");
        assert_eq!((t[0].artist.chars().count(), t[0].duration), (5, 61.));
        let json = "\u{feff}[{\"title\":\"One\",\"artist\":\"A\"}]";
        assert_eq!(read_bytes("a.json", json.as_bytes()).unwrap().1[0].title, "One");
    }

    #[test]
    fn a_length_that_is_none_does_not_become_one() {
        for long in ["inf", "NaN", "1e300", "-5"] {
            let (_, t) = read("l.m3u", &format!("#EXTINF:{long},A - One\nnone.mp3\n")).unwrap();
            assert_eq!(t[0].duration, 0., "{long}");
        }
        let (_, t) = read("l.json", r#"[{"id":"x:1","title":"One\u0007","source":"Archive","duration":1e300,"cover":"C:/Windows/win.ini"}]"#).unwrap();
        assert_eq!((t[0].duration, t[0].title.as_str(), &t[0].cover), (0., "One", &None), "a file cannot name a picture elsewhere");
        let (_, t) = read("m.json", r#"[{"id":"y","title":"Two","artist":"B","source":"Local","location":"none.mp3"}]"#).unwrap();
        assert!(imported(&t[0].source), "a file that is not here is looked for by its name");
    }

    #[test]
    fn a_list_in_xml_is_read_with_all_its_ways_of_writing() {
        let text = "<playlist><title>L</title><trackList total=\"2\"><track xml:id=\"a\"><title>It&#39;s &#x201C;so&#x201D; &amp;lt; &nope; &</title><creator><![CDATA[A & <B>]]></creator></track><track/><track\n><title lang=\"en\">Two</title></track></trackList></playlist>";
        let (name, t) = read("w.xspf", text).unwrap();
        assert_eq!((name.as_str(), t.len()), ("L", 2));
        assert_eq!((t[0].title.as_str(), t[0].artist.as_str()), ("It's “so” &lt; &nope; &", "A & <B>"));
        assert_eq!(t[1].title, "Two");
    }

    #[test]
    fn a_quote_inside_a_cell_means_inches() {
        let (_, t) = read("q.csv", "Title,Artist\nLove (12\" mix),A\n\"Say \"\"yes\"\"\",B\n").unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].title.as_str(), t[0].artist.as_str(), t[1].title.as_str()), ("Love (12\" mix)", "A", "Say \"yes\""));
        // Nothing but commas once took fifty times its size.
        let start = std::time::Instant::now();
        assert!(csv_rows(&",".repeat(2_000_000))[0].len() <= 201);
        assert!(csv_rows(&"a\n".repeat(100_000)).len() <= MOST + 1);
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn a_page_with_nameless_entries_does_not_move_the_next_one() {
        // What the loop counts by: all entries, of which one has no name.
        let v = serde_json::json!({"data": {"playlistV2": {"content": {"totalCount": 2, "items": [{"itemV2": {"data": {"name": ""}}}, {"itemV2": {"data": {"name": "B"}}}]}}}});
        assert_eq!(spotify_page(&v).0.len(), 1);
        assert_eq!(spotify_entries(&v), 2);
    }

    #[test]
    fn a_broken_list_is_no_more_than_that() {
        let m3u = "#EXTM3U\r\n#EXTINF:61,B - Ä\r\nx/y.mp3\r\n#EXTINF:-1 a=\"b\",Two\r\nfile:///C:/a%20b.flac\r\nhttp://a.example/x\r\n";
        let pls = "[playlist]\nFile1=a.mp3\nTitle1=A - One\nLength1=61\nFile2=b.mp3\nTitle2=Two\nNumberOfEntries=2\n";
        let xspf = "<?xml version=\"1.0\"?><playlist><title>L &amp; M</title><trackList><track><location>file:///a.flac</location><title>I&#39;m</title><creator><![CDATA[C]]></creator><duration>90000</duration></track><track><title>Two</title></track></trackList></playlist>";
        let csv = "Track Name,Artist Name(s),Album Name,Duration (ms),ISRC\r\n\"Hello, \"\"you\"\"\",D,E,200000,USX1\r\nTwo;,x,\t,1,\r\n";
        let json = r#"{"name":"N","tracks":[{"id":"archive:1","title":"One","artist":"A","source":"Archive","duration":61.5,"location":"https://a.example/1"},{"title":"Two","duration":3},{"id":"l","title":"L","source":"Local","location":"x.mp3"}]}"#;
        for (name, good) in [("m3u", m3u), ("pls", pls), ("xspf", xspf), ("csv", csv), ("json", json)] {
            outside::broken::all(name, 8000, &[good.as_bytes()], move |bytes| {
                let Ok((_, tracks)) = playlist_text(Path::new(&format!("Z:/none/broken.{name}")), &outside::text(bytes)) else { return };
                for t in tracks {
                    assert!(t.duration.is_finite() && t.title.chars().count() <= 300);
                    let _ = outside::duration(t.duration);
                }
            });
        }
    }

    #[test]
    fn a_broken_page_of_a_service_is_no_more_than_that() {
        let apple = r#"<html><script id=schema:music-playlist type="application/ld+json">{"@type":"MusicPlaylist","name":"Chill","track":[{"name":"Night","duration":"PT3M5S","byArtist":[{"name":"Moon"}],"inAlbum":{"name":"Sky"}}]}</script><script type="application/json" id="serialized-server-data">{"data":[{"items":[{"title":"One","artistName":"A","duration":61000,"tertiaryLinks":[{"title":"Rec"}]}]}]}</script></html>"#;
        outside::broken::all("apple", 4000, &[apple.as_bytes()], |b| {
            let _ = apple_playlist_page(&String::from_utf8_lossy(b));
        });
        let spotify = r#"{"data":{"playlistV2":{"content":{"totalCount":230,"items":[{"itemV2":{"data":{"uri":"spotify:track:abc","name":"Song","trackDuration":{"totalMilliseconds":201000},"artists":{"items":[{"profile":{"name":"A"}}]},"albumOfTrack":{"name":"R","coverArt":{"sources":[{"url":"https://i.scdn.co/big"}]}}}}}]}}}}"#;
        outside::broken::all("spotify", 4000, &[spotify.as_bytes()], |b| {
            if let Ok(v) = serde_json::from_slice(b) {
                assert!(spotify_page(&v).0.iter().all(|t| t.duration.is_finite()));
            }
        });
    }
}

/// Writes songs as an extended M3U file. Local songs are written by path, others
/// by their address, each with a title line so another player can match them.
pub fn write_m3u(path: &Path, tracks: &[Track]) -> Result<()> {
    let mut out = String::from("#EXTM3U\n");
    for t in tracks {
        let name = if t.artist.is_empty() {
            t.title.clone()
        } else {
            format!("{} - {}", t.artist, t.title)
        };
        out.push_str(&format!("#EXTINF:{},{}\n", t.duration.round() as i64, name.replace(['\n', '\r'], " ")));
        out.push_str(&t.location.replace(['\n', '\r'], ""));
        out.push('\n');
    }
    written(path, out.as_bytes())
}

fn written(path: &Path, bytes: &[u8]) -> Result<()> {
    outside::write(path, bytes, false).map_err(|e| anyhow::anyhow!("The playlist file could not be written. {}", outside::unwritten(&e)))
}

/// Songs from a JSON playlist: either Rillune's own export (a list of songs) or a
/// list of `{title, artist, duration}` entries from elsewhere.
pub fn json(path: &Path) -> Result<(String, Vec<Track>)> {
    json_text(path, &text_of(path)?)
}
fn json_text(path: &Path, text: &str) -> Result<(String, Vec<Track>)> {
    let v: Value = serde_json::from_str(text).context("That file is not a JSON playlist")?;
    let name = v["name"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "Imported playlist".into());
    let near = Near::new(path);
    let list = v["tracks"].as_array().or(v.as_array()).context("That JSON file holds no list of songs")?;
    let tracks: Vec<Track> = list
        .iter()
        .take(MOST)
        .filter_map(|e| {
            if let Ok(t) = serde_json::from_value::<Track>(e.clone())
                && !t.id.is_empty()
                && !t.title.is_empty()
            {
                return whole(&near, t);
            }
            song(
                "Playlist",
                "",
                e["title"].as_str().or(e["name"].as_str()).unwrap_or_default(),
                e["artist"].as_str().unwrap_or_default(),
                e["album"].as_str().unwrap_or_default(),
                e["duration"].as_f64().unwrap_or_default(),
                e["thumbnail"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    anyhow::ensure!(!tracks.is_empty(), "That playlist file names no songs");
    Ok((name, tracks))
}

/// A song as Rillune wrote it out itself, or as somebody made it look. A file is only taken for
/// one that lies here, and a picture only from where Rillune keeps its own.
fn whole(near: &Near, t: Track) -> Option<Track> {
    if t.is_local() {
        let (liked, title, artist, album, duration) = (t.liked, t.title, t.artist, t.album, t.duration);
        return pointed(near, &t.location, &title, &artist, &album, duration).map(|found| Track { liked, ..found });
    }
    let cover = t.cover.filter(|c| c.starts_with(crate::store::data_dir()) && !c.components().any(|p| p == std::path::Component::ParentDir));
    Some(Track {
        title: outside::line(&t.title, 300),
        artist: outside::line(&t.artist, 180),
        album: outside::line(&t.album, 300),
        duration: outside::seconds(t.duration),
        cover,
        ..t
    })
}

pub fn write_json(path: &Path, name: &str, tracks: &[Track]) -> Result<()> {
    let v = serde_json::json!({"name": name, "tracks": tracks});
    written(path, &serde_json::to_vec_pretty(&v)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_pathfinder_page_lists_songs_with_their_artists_and_lengths() {
        let v = json!({"data": {"playlistV2": {"content": {"totalCount": 230, "items": [
            {"itemV2": {"data": {"uri": "spotify:track:abc", "name": "Song", "trackDuration": {"totalMilliseconds": 201000},
              "artists": {"items": [{"profile": {"name": "A"}}, {"profile": {"name": "B"}}]},
              "albumOfTrack": {"name": "Record", "coverArt": {"sources": [{"url": "https://i.scdn.co/small"}, {"url": "https://i.scdn.co/big"}]}}}}},
            {"itemV2": {"data": {"name": ""}}}
        ]}}}});
        let (page, total) = spotify_page(&v);
        assert_eq!(total, Some(230));
        assert_eq!(page.len(), 1, "a nameless entry is left out");
        let t = &page[0];
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Song", "A, B", "Record"));
        assert_eq!(t.duration, 201.);
        assert_eq!(t.id, "spotify:abc");
        assert!(imported(&t.source));
        assert_eq!(t.thumbnail, "https://i.scdn.co/big");
    }

    #[test]
    fn an_apple_playlist_page_is_read_from_its_structured_data() {
        let html = r#"<html><script id=schema:music-playlist type="application/ld+json">{"@type":"MusicPlaylist","name":"Chill","track":[{"@type":"MusicRecording","name":"Night","duration":"PT3M5S","byArtist":[{"name":"Moon"}],"inAlbum":{"name":"Sky"}}]}</script></html>"#;
        let (name, tracks) = apple_playlist_page(html);
        assert_eq!(name, "Chill");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artist, "Moon");
        assert_eq!(tracks[0].duration, 185.);
        assert_eq!(iso_seconds("PT1H2M3S"), 3723.);
    }

    #[test]
    fn a_playlist_file_round_trips_through_m3u_and_json() {
        let dir = std::env::temp_dir().join(format!("rillune-m3u-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let songs = vec![Track {
            id: "ytmusic:abcdefghijk".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            duration: 200.,
            location: "https://music.youtube.com/watch?v=abcdefghijk".into(),
            source: "YouTube Music".into(),
            ..Track::default()
        }];
        let m3u_path = dir.join("list.m3u8");
        write_m3u(&m3u_path, &songs).unwrap();
        let (name, back) = m3u(&m3u_path).unwrap();
        assert_eq!(name, "list");
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].title.as_str(), back[0].artist.as_str()), ("Song", "Artist"));
        assert!(imported(&back[0].source), "a song with no file is matched by name");
        let json_path = dir.join("list.json");
        write_json(&json_path, "Mine", &songs).unwrap();
        let (name, back) = json(&json_path).unwrap();
        assert_eq!(name, "Mine");
        assert_eq!(back[0], songs[0], "Rillune's own export comes back whole");
        std::fs::remove_dir_all(&dir).ok();
    }
}
