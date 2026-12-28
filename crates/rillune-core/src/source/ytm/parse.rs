//! Readers for YouTube Music's answers. Every function here is pure — a JSON value
//! in, Rillune's own types out — so they are tested against saved answers without a
//! network, and a change in the service's layout shows up as a failing test rather
//! than as an empty page.
//!
//! The service describes everything as nested "renderers". Rather than following
//! exact paths, which move every few months, the readers look for the renderers
//! that carry content wherever they are, and read each one by the fields that have
//! stayed put for years: runs of text, navigation endpoints and thumbnails.

use super::super::{Card, Kind, More, Page, Rest, Shelf};
use crate::model::{Credit, Track};
use serde_json::Value;

pub const MUSIC: &str = "YouTube Music";
const DOT: char = '\u{2022}';

/// The text of a `runs` or `simpleText` value.
pub fn runs(v: &Value) -> String {
    if let Some(s) = v["simpleText"].as_str() {
        return s.to_owned();
    }
    v["runs"]
        .as_array()
        .map(|runs| runs.iter().filter_map(|r| r["text"].as_str()).collect())
        .unwrap_or_default()
}

/// The largest thumbnail, asked for at the size Rillune shows a cover.
pub fn thumbnail(v: &Value) -> String {
    let list = [
        &v["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &v["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &v["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &v["thumbnail"]["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &v["thumbnails"],
        &v["thumbnail"]["thumbnails"],
    ]
    .into_iter()
    .find_map(|t| t.as_array().filter(|a| !a.is_empty()));
    list.and_then(|a| a.last())
        .and_then(|t| t["url"].as_str())
        .map(sized)
        .unwrap_or_default()
}

/// Google's image addresses carry their size in the address (`=w120-h120-…`), so a
/// small one can be asked for again at 544, which is what a cover panel needs.
pub fn sized(url: &str) -> String {
    let url = if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url.to_owned()
    };
    if url.contains("googleusercontent.com") || url.contains("ggpht.com") {
        if let Some(i) = url.rfind("=w") {
            return format!("{}=w544-h544-l90-rj", &url[..i]);
        }
    }
    url
}

/// "6:56" or "1:02:03" as seconds.
pub fn duration(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let mut total = 0f64;
    for p in &parts {
        if !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 3 {
            return None;
        }
        total = total * 60. + p.parse::<f64>().ok()?;
    }
    Some(total)
}

fn page_kind(endpoint: &Value) -> Option<Kind> {
    let kind = endpoint["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()?;
    Some(match kind {
        "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL" => Kind::Artist,
        "MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK" => Kind::Album,
        "MUSIC_PAGE_TYPE_PLAYLIST" => Kind::Playlist,
        _ => return None,
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

/// The pieces of a subtitle line: who made it, which record it is on, how long it
/// lasts, and the type label the service put first.
#[derive(Default, Debug)]
struct Byline {
    artists: Vec<Credit>,
    album: String,
    album_id: String,
    duration: f64,
    label: Option<Kind>,
}

fn label(text: &str) -> Option<Kind> {
    Some(match text.trim() {
        "Song" => Kind::Song,
        "Video" => Kind::Video,
        "Album" => Kind::Album,
        "Single" | "EP" => Kind::Single,
        "Artist" => Kind::Artist,
        "Playlist" => Kind::Playlist,
        _ => return None,
    })
}

/// Labels for things a music player has no use for: podcast episodes, podcasts and
/// listener profiles.
fn unwanted(text: &str) -> bool {
    matches!(text.trim(), "Episode" | "Podcast" | "Profile")
}

/// "Artist • 65.4M monthly audience" without the type label in front.
fn strip_label(subtitle: &str) -> String {
    let trimmed = subtitle.trim();
    for word in ["Song", "Video", "Album", "Single", "EP", "Artist", "Playlist"] {
        if let Some(rest) = trimmed.strip_prefix(word) {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix(DOT) {
                return rest.trim().to_owned();
            }
            if rest.is_empty() {
                return String::new();
            }
        }
    }
    trimmed.to_owned()
}

/// Who the names in a byline are. The service links those who have a page; one who has none
/// stands beside them as plain text, between the same two dots.
fn byline(columns: &[&Value]) -> Byline {
    let mut b = Byline::default();
    // Every name and plain word, with the part of the line it stands in.
    let mut names: Vec<(usize, Credit)> = Vec::new();
    let mut part = 0;
    for (column, value) in columns.iter().enumerate() {
        let Some(runs) = value["runs"].as_array() else {
            continue;
        };
        part += 1;
        for (i, run) in runs.iter().enumerate() {
            let text = run["text"].as_str().unwrap_or_default();
            let trimmed = text.trim();
            if trimmed == DOT.to_string() {
                part += 1;
                continue;
            }
            if trimmed.is_empty() || trimmed == "&" || trimmed == "," {
                continue;
            }
            let browse = &run["navigationEndpoint"]["browseEndpoint"];
            match page_kind(browse) {
                Some(Kind::Artist) => {
                    let id = browse["browseId"].as_str().filter(|id| valid_id(id)).unwrap_or_default();
                    names.push((part, Credit { name: trimmed.to_owned(), id: id.into() }));
                }
                Some(Kind::Album) => {
                    b.album = trimmed.to_owned();
                    b.album_id = browse["browseId"].as_str().unwrap_or_default().into();
                }
                _ => {
                    if let Some(d) = duration(trimmed) {
                        b.duration = d;
                    } else if column == 0 && i == 0 && b.label.is_none() && label(trimmed).is_some() {
                        b.label = label(trimmed);
                    } else if !is_count(trimmed) {
                        names.push((part, Credit { name: trimmed.to_owned(), id: String::new() }));
                    }
                }
            }
        }
    }
    // The part with a linked name is who made it; without one, the first that is words.
    let who = names.iter().find(|(_, c)| !c.id.is_empty()).or(names.first()).map(|(p, _)| *p);
    b.artists = names.into_iter().filter(|(p, _)| Some(*p) == who).map(|(_, c)| c).collect();
    b
}

/// Words that describe a count rather than name a person: "1.4M plays", "2019".
fn is_count(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.ends_with("plays")
        || lower.ends_with("views")
        || lower.ends_with("listeners")
        || lower.ends_with("subscribers")
        || lower.ends_with("songs")
        || lower.ends_with("song")
        || lower.ends_with("monthly audience")
        || (text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit()))
}

/// A song as Rillune stores it, from what a renderer said about it.
#[allow(clippy::too_many_arguments)]
pub fn song(
    video: &str,
    title: &str,
    artists: &[Credit],
    album: &str,
    album_id: &str,
    duration: f64,
    thumbnail: String,
    _is_video: bool,
) -> Track {
    let names: Vec<&str> = artists.iter().map(|c| c.name.as_str()).collect();
    Track {
        id: format!("ytmusic:{video}"),
        title: crate::model::plain(title).chars().take(300).collect(),
        artist: crate::model::plain(&names.join(", ")).chars().take(180).collect(),
        album: album.chars().take(300).collect(),
        source: MUSIC.into(),
        location: format!("https://music.youtube.com/watch?v={video}"),
        thumbnail,
        duration,
        source_id: video.into(),
        artist_id: artists.first().map(|c| c.id.clone()).unwrap_or_default(),
        album_id: album_id.into(),
        credits: if artists.len() > 1 {
            artists.iter().take(12).map(|c| Credit { name: crate::model::plain(&c.name).chars().take(180).collect(), id: c.id.clone() }).collect()
        } else {
            Vec::new()
        },
        // Whether it is a music video is not a codec; the codec is learned when the
        // audio is fetched.
        explicit: false,
        ..Track::default()
    }
}

fn video_kind(watch: &Value) -> Kind {
    match watch["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"]
        .as_str()
    {
        Some("MUSIC_VIDEO_TYPE_ATV") | None => Kind::Song,
        _ => Kind::Video,
    }
}

/// A row in a list: a song in search, an album's track, an artist in search.
pub fn list_item(r: &Value) -> Option<Card> {
    let columns: Vec<&Value> = r["flexColumns"]
        .as_array()
        .map(|c| {
            c.iter()
                .map(|c| &c["musicResponsiveListItemFlexColumnRenderer"]["text"])
                .collect()
        })
        .unwrap_or_default();
    let title = columns.first().map(|c| runs(c)).unwrap_or_default();
    let play = &r["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]
        ["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"];
    let first = columns
        .first()
        .map(|c| &c["runs"][0]["navigationEndpoint"]["watchEndpoint"]);
    let video = r["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| first.and_then(|w| w["videoId"].as_str()))
        .or_else(|| play["videoId"].as_str())
        .unwrap_or_default();
    let watch = first
        .filter(|w| w["videoId"].is_string())
        .unwrap_or(play);
    let mut b = byline(&columns[columns.len().min(1)..]);
    if b.duration == 0. {
        if let Some(fixed) = r["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]
            ["text"]
            .as_object()
        {
            let text = runs(&Value::Object(fixed.clone()));
            b.duration = duration(&text).unwrap_or_default();
        }
    }
    let thumb = thumbnail(&r["thumbnail"]);
    let first_label = columns
        .get(1)
        .and_then(|c| c["runs"][0]["text"].as_str())
        .unwrap_or_default();
    if unwanted(first_label) {
        return None;
    }
    if valid_id(video) {
        if title.is_empty() {
            return None;
        }
        let kind = match b.label {
            Some(Kind::Video) => Kind::Video,
            Some(Kind::Song) => Kind::Song,
            _ => video_kind(watch),
        };
        let artists = b.artists.clone();
        let mut track = song(
            video,
            &title,
            &artists,
            &b.album,
            &b.album_id,
            b.duration,
            thumb.clone(),
            kind == Kind::Video,
        );
        track.grey = r["musicItemRendererDisplayPolicy"].as_str().is_some_and(|p| p.ends_with("GREY_OUT"));
        return Some(Card {
            kind,
            id: video.into(),
            subtitle: track.artist.clone(),
            title,
            thumbnail: thumb,
            track: Some(track),
        });
    }
    let browse = &r["navigationEndpoint"]["browseEndpoint"];
    let id = browse["browseId"].as_str().unwrap_or_default();
    let mut kind = page_kind(browse)?;
    if kind == Kind::Album && b.label == Some(Kind::Single) {
        kind = Kind::Single;
    }
    if !valid_id(id) || title.is_empty() {
        return None;
    }
    let subtitle = strip_label(&columns.get(1).map(|c| runs(c)).unwrap_or_default());
    Some(Card {
        kind,
        id: id.into(),
        title,
        subtitle,
        thumbnail: thumb,
        track: None,
    })
}

/// A tile on a carousel: a record, a playlist, an artist, or a song with its cover.
pub fn two_row(r: &Value) -> Option<Card> {
    let title = runs(&r["title"]);
    let subtitle = strip_label(&runs(&r["subtitle"]));
    let thumb = thumbnail(&r["thumbnailRenderer"]);
    let nav = &r["navigationEndpoint"];
    let b = byline(&[&r["subtitle"]]);
    if title.is_empty() {
        return None;
    }
    if let Some(video) = nav["watchEndpoint"]["videoId"].as_str().filter(|v| valid_id(v)) {
        let kind = match b.label {
            Some(Kind::Video) => Kind::Video,
            Some(Kind::Song) => Kind::Song,
            _ => video_kind(&nav["watchEndpoint"]),
        };
        let artists = b.artists.clone();
        let track = song(
            video,
            &title,
            &artists,
            &b.album,
            &b.album_id,
            b.duration,
            thumb.clone(),
            kind == Kind::Video,
        );
        return Some(Card {
            kind,
            id: video.into(),
            title,
            subtitle: track.artist.clone(),
            thumbnail: thumb,
            track: Some(track),
        });
    }
    if let Some(list) = nav["watchPlaylistEndpoint"]["playlistId"].as_str().filter(|v| valid_id(v)) {
        return Some(Card {
            kind: Kind::Playlist,
            id: format!("VL{list}"),
            title,
            subtitle,
            thumbnail: thumb,
            track: None,
        });
    }
    let browse = &nav["browseEndpoint"];
    let id = browse["browseId"].as_str().filter(|v| valid_id(v))?;
    let mut kind = page_kind(browse)?;
    if kind == Kind::Album && b.label == Some(Kind::Single) {
        kind = Kind::Single;
    }
    Some(Card {
        kind,
        id: id.into(),
        title,
        subtitle,
        thumbnail: thumb,
        track: None,
    })
}

/// The cards inside one shelf's `contents` or `items`.
fn cards(list: &Value) -> Vec<Card> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            if let Some(r) = item.get("musicResponsiveListItemRenderer") {
                list_item(r)
            } else if let Some(r) = item.get("musicTwoRowItemRenderer") {
                two_row(r)
            } else if let Some(r) = item.get("musicMultiRowListItemRenderer") {
                two_row(r)
            } else {
                None
            }
        })
        .collect()
}

fn more(header: &Value) -> String {
    header["moreContentButton"]["buttonRenderer"]["navigationEndpoint"]["browseEndpoint"]
        ["browseId"]
        .as_str()
        .or_else(|| header["title"]["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Where the whole of a shelf is, with what its page has to be asked for with.
fn rest_of(endpoint: &Value) -> More {
    let browse = &endpoint["browseEndpoint"];
    let id = browse["browseId"].as_str().filter(|id| valid_id(id)).unwrap_or_default();
    let params = browse["params"].as_str().filter(|_| !id.is_empty()).unwrap_or_default();
    More { id: id.into(), params: params.into(), token: String::new() }
}
fn header_rest(header: &Value) -> More {
    let button = rest_of(&header["moreContentButton"]["buttonRenderer"]["navigationEndpoint"]);
    if button.is_empty() { rest_of(&header["title"]["runs"][0]["navigationEndpoint"]) } else { button }
}

/// Whether a shelf holds a list of songs (a record's tracks, an artist's top songs)
/// rather than a row of tiles.
#[derive(Debug)]
pub struct Found {
    pub shelf: Shelf,
    pub list: bool,
}

/// Every shelf in an answer, in order, wherever it sits.
pub fn shelves(v: &Value) -> Vec<Found> {
    let mut out = Vec::new();
    walk(v, &mut out, 0);
    out
}

fn walk(v: &Value, out: &mut Vec<Found>, depth: usize) {
    if depth > 40 {
        return;
    }
    match v {
        Value::Object(map) => {
            for (key, value) in map {
                match key.as_str() {
                    "musicCarouselShelfRenderer" => {
                        let header = &value["header"]["musicCarouselShelfBasicHeaderRenderer"];
                        let header = if header.is_null() {
                            &value["header"]["musicImmersiveCarouselShelfBasicHeaderRenderer"]
                        } else {
                            header
                        };
                        out.push(Found {
                            shelf: Shelf {
                                title: runs(&header["title"]),
                                cards: cards(&value["contents"]),
                                more: more(header),
                                rest: header_rest(header),
                            },
                            list: false,
                        });
                    }
                    "musicShelfRenderer" | "musicPlaylistShelfRenderer" | "musicShelfContinuation"
                    | "musicPlaylistShelfContinuation" => {
                        out.push(Found {
                            shelf: Shelf {
                                title: runs(&value["title"]),
                                cards: cards(&value["contents"]),
                                more: value["bottomEndpoint"]["browseEndpoint"]["browseId"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .into(),
                                rest: rest_of(&value["bottomEndpoint"]),
                            },
                            list: true,
                        });
                    }
                    // The newer search layout puts each result in its own section
                    // instead of grouping them under a titled shelf.
                    "itemSectionRenderer" => {
                        let found = cards(&value["contents"]);
                        if found.is_empty() {
                            walk(value, out, depth + 1);
                        } else {
                            out.push(Found {
                                shelf: Shelf {
                                    title: String::new(),
                                    cards: found,
                                    more: String::new(),
                                    ..Shelf::default()
                                },
                                list: true,
                            });
                        }
                    }
                    // What follows in a long list comes bare, without a shelf around it. A page of
                    // shelves goes on the same way, and those are read as themselves.
                    "continuationItems" => {
                        let found = cards(value);
                        if found.is_empty() {
                            walk(value, out, depth + 1);
                        } else {
                            out.push(Found { shelf: Shelf { cards: found, ..Shelf::default() }, list: true });
                        }
                    }
                    "gridRenderer" | "gridContinuation" => {
                        out.push(Found {
                            shelf: Shelf {
                                title: runs(&value["header"]["gridHeaderRenderer"]["title"]),
                                cards: cards(&value["items"]),
                                more: String::new(),
                                ..Shelf::default()
                            },
                            list: false,
                        });
                    }
                    "musicCardShelfRenderer" => {
                        // The "Top result" card in an unfiltered search.
                        let mut found = Vec::new();
                        let title = runs(&value["title"]);
                        let nav = &value["title"]["runs"][0]["navigationEndpoint"];
                        let thumb = thumbnail(&value["thumbnail"]);
                        if let Some(video) = nav["watchEndpoint"]["videoId"].as_str().filter(|v| valid_id(v)) {
                            let b = byline(&[&value["subtitle"]]);
                            let track = song(
                                video,
                                &title,
                                &b.artists,
                                                    &b.album,
                                &b.album_id,
                                b.duration,
                                thumb.clone(),
                                video_kind(&nav["watchEndpoint"]) == Kind::Video,
                            );
                            found.push(Card {
                                kind: Kind::Song,
                                id: video.into(),
                                title: title.clone(),
                                subtitle: track.artist.clone(),
                                thumbnail: thumb,
                                track: Some(track),
                            });
                        } else if let Some(kind) = page_kind(&nav["browseEndpoint"]) {
                            if let Some(id) = nav["browseEndpoint"]["browseId"].as_str().filter(|v| valid_id(v)) {
                                found.push(Card {
                                    kind,
                                    id: id.into(),
                                    title: title.clone(),
                                    subtitle: strip_label(&runs(&value["subtitle"])),
                                    thumbnail: thumb,
                                    track: None,
                                });
                            }
                        }
                        found.extend(cards(&value["contents"]));
                        out.push(Found {
                            shelf: Shelf {
                                title: runs(&value["header"]["musicCardShelfHeaderBasicRenderer"]["title"]),
                                cards: found,
                                more: String::new(),
                                ..Shelf::default()
                            },
                            list: false,
                        });
                    }
                    // A header is read on its own; its buttons hold nothing to list.
                    "musicResponsiveHeaderRenderer"
                    | "musicImmersiveHeaderRenderer"
                    | "musicVisualHeaderRenderer"
                    | "musicDetailHeaderRenderer"
                    | "menu"
                    | "frameworkUpdates" => {}
                    _ => walk(value, out, depth + 1),
                }
            }
        }
        Value::Array(list) => {
            for item in list {
                walk(item, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// The token that asks for the next part of a list or a page of shelves.
pub fn continuation(v: &Value) -> Option<String> {
    fn find(v: &Value, depth: usize) -> Option<String> {
        if depth > 40 {
            return None;
        }
        match v {
            Value::Object(map) => {
                if let Some(token) = map
                    .get("nextContinuationData")
                    .and_then(|c| c["continuation"].as_str())
                {
                    return Some(token.to_owned());
                }
                if let Some(token) = map
                    .get("continuationCommand")
                    .and_then(|c| c["token"].as_str())
                {
                    return Some(token.to_owned());
                }
                map.iter()
                    .filter(|(k, _)| k.as_str() != "frameworkUpdates")
                    .find_map(|(_, v)| find(v, depth + 1))
            }
            Value::Array(list) => list.iter().rev().find_map(|v| find(v, depth + 1)),
            _ => None,
        }
    }
    find(v, 0)
}

/// Songs and other matches, from a search answer.
pub fn search(v: &Value) -> super::super::Found {
    let mut found = super::super::Found::default();
    let mut seen = std::collections::HashSet::new();
    for f in shelves(v) {
        for card in f.shelf.cards {
            if let Some(track) = card.track.clone() {
                if seen.insert(track.id.clone()) {
                    found.tracks.push(track);
                }
            } else if seen.insert(card.id.clone()) {
                found.cards.push(card);
            }
        }
    }
    found
}

/// One part of a list that goes on: its songs, its cards and where the next part is.
pub fn rest(v: &Value) -> Rest {
    let found = search(v);
    Rest {
        tracks: found.tracks,
        cards: found.cards,
        more: More { token: continuation(v).unwrap_or_default(), ..More::default() },
    }
}

/// Home, as titled shelves. Empty shelves are left out.
pub fn home(v: &Value) -> Vec<Shelf> {
    shelves(v)
        .into_iter()
        .map(|f| f.shelf)
        .filter(|s| !s.cards.is_empty())
        .collect()
}

/// The queue the service would play after a song: its radio.
pub fn radio(v: &Value) -> Vec<Track> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    fn walk(v: &Value, out: &mut Vec<Track>, seen: &mut std::collections::HashSet<String>, depth: usize) {
        if depth > 40 {
            return;
        }
        match v {
            Value::Object(map) => {
                for (key, value) in map {
                    match key.as_str() {
                        "playlistPanelVideoRenderer" => {
                            if let Some(t) = panel_video(value)
                                && seen.insert(t.id.clone())
                            {
                                out.push(t);
                            }
                        }
                        // Both the song and its music video are offered; the song is
                        // the primary one.
                        "playlistPanelVideoWrapperRenderer" => {
                            walk(&value["primaryRenderer"], out, seen, depth + 1)
                        }
                        "frameworkUpdates" => {}
                        _ => walk(value, out, seen, depth + 1),
                    }
                }
            }
            Value::Array(list) => {
                for item in list {
                    walk(item, out, seen, depth + 1);
                }
            }
            _ => {}
        }
    }
    walk(v, &mut out, &mut seen, 0);
    out
}

fn panel_video(r: &Value) -> Option<Track> {
    let video = r["videoId"]
        .as_str()
        .or_else(|| r["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        .filter(|v| valid_id(v))?;
    let title = runs(&r["title"]);
    // In a radio there is always another one.
    if title.is_empty() || r["unplayableText"].is_object() {
        return None;
    }
    let b = byline(&[&r["longBylineText"]]);
    let artists = b.artists.clone();
    Some(song(
        video,
        &title,
        &artists,
        &b.album,
        &b.album_id,
        duration(&runs(&r["lengthText"])).unwrap_or(b.duration),
        thumbnail(&r["thumbnail"]),
        video_kind(&r["navigationEndpoint"]["watchEndpoint"]) == Kind::Video,
    ))
}

/// The browse id of a song's lyrics, which the radio answer carries in its second tab.
pub fn lyrics_id(v: &Value) -> Option<String> {
    v["contents"]["singleColumnMusicWatchNextResultsRenderer"]["tabbedRenderer"]
        ["watchNextTabbedResultsRenderer"]["tabs"]
        .as_array()?
        .iter()
        .find_map(|tab| {
            tab["tabRenderer"]["endpoint"]["browseEndpoint"]["browseId"]
                .as_str()
                .filter(|id| id.starts_with("MPLY"))
                .map(str::to_owned)
        })
}

/// Plain lyrics text and its credit line, from a lyrics browse answer.
pub fn lyrics(v: &Value) -> Option<(String, String)> {
    fn find<'a>(v: &'a Value, depth: usize) -> Option<&'a Value> {
        if depth > 30 {
            return None;
        }
        match v {
            Value::Object(map) => map
                .get("musicDescriptionShelfRenderer")
                .or_else(|| map.values().find_map(|v| find(v, depth + 1))),
            Value::Array(list) => list.iter().find_map(|v| find(v, depth + 1)),
            _ => None,
        }
    }
    let shelf = find(v, 0)?;
    let text = runs(&shelf["description"]);
    (!text.trim().is_empty()).then(|| (text, runs(&shelf["footer"])))
}

/// An artist, a record or a playlist page.
pub fn page(v: &Value, id: &str) -> Page {
    let mut page = Page {
        id: id.into(),
        kind: if id.starts_with("MPRE") {
            Kind::Album
        } else if id.starts_with("UC") {
            Kind::Artist
        } else {
            Kind::Playlist
        },
        ..Page::default()
    };
    let header = find_header(v);
    if let Some((name, h)) = header {
        page.title = runs(&h["title"]);
        page.thumbnail = thumbnail(&h["thumbnail"]);
        if page.thumbnail.is_empty() {
            page.thumbnail = thumbnail(&h["foregroundThumbnail"]);
        }
        page.description = runs(&h["description"]["musicDescriptionShelfRenderer"]["description"]);
        if page.description.is_empty() {
            page.description = runs(&h["description"]);
        }
        match name {
            "musicImmersiveHeaderRenderer" | "musicVisualHeaderRenderer" => {
                page.kind = Kind::Artist;
                page.detail = runs(
                    &h["subscriptionButton"]["subscribeButtonRenderer"]["subscriberCountText"],
                );
                if !page.detail.is_empty() {
                    page.detail = format!("{} subscribers", page.detail);
                }
                let monthly = runs(&h["monthlyListenerCount"]);
                if !monthly.is_empty() {
                    page.detail = monthly;
                }
            }
            _ => {
                page.subtitle = runs(&h["straplineTextOne"]);
                if page.subtitle.is_empty() {
                    page.subtitle = runs(&h["subtitle"]);
                }
                let sub = runs(&h["subtitle"]);
                let second = runs(&h["secondSubtitle"]);
                page.detail = [sub, second]
                    .into_iter()
                    .filter(|s| !s.is_empty() && *s != page.subtitle)
                    .collect::<Vec<_>>()
                    .join(&format!(" {DOT} "));
                if page.detail.starts_with("Single") || page.detail.starts_with("EP") {
                    page.kind = Kind::Single;
                }
            }
        }
    }
    let artist_id = header
        .and_then(|(_, h)| {
            h["straplineTextOne"]["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"]
                .as_str()
        })
        .unwrap_or_default()
        .to_owned();
    for found in shelves(v) {
        if page.description.is_empty() {
            // An artist's biography sits in its own shelf below the songs.
        }
        if found.list && found.shelf.cards.iter().any(|c| c.track.is_some()) {
            let tracks: Vec<Track> = found
                .shelf
                .cards
                .iter()
                .filter_map(|c| c.track.clone())
                .collect();
            if page.tracks.is_empty() {
                page.tracks = tracks;
                page.rest = found.shelf.rest;
            } else {
                page.shelves.push(found.shelf);
            }
        } else if !found.shelf.cards.is_empty() {
            page.shelves.push(found.shelf);
        }
    }
    if page.description.is_empty() {
        if let Some((text, _)) = lyrics(v) {
            page.description = text;
        }
    }
    if matches!(page.kind, Kind::Album | Kind::Single) {
        let artist = page.subtitle.clone();
        for t in &mut page.tracks {
            if t.album.is_empty() {
                t.album = page.title.clone();
                t.album_id = id.into();
            }
            if t.thumbnail.is_empty() {
                t.thumbnail = page.thumbnail.clone();
            }
            if t.artist.is_empty() {
                t.artist = artist.clone();
                t.artist_id = artist_id.clone();
            }
        }
    } else {
        for t in &mut page.tracks {
            if t.thumbnail.is_empty() {
                t.thumbnail = page.thumbnail.clone();
            }
            if t.artist.is_empty() && page.kind == Kind::Artist {
                t.artist = page.title.clone();
                t.artist_id = id.into();
            }
        }
    }
    page
}

fn find_header(v: &Value) -> Option<(&'static str, &Value)> {
    const NAMES: [&str; 5] = [
        "musicResponsiveHeaderRenderer",
        "musicImmersiveHeaderRenderer",
        "musicVisualHeaderRenderer",
        "musicDetailHeaderRenderer",
        "musicEditablePlaylistDetailHeaderRenderer",
    ];
    fn find<'a>(v: &'a Value, depth: usize) -> Option<(&'static str, &'a Value)> {
        if depth > 30 {
            return None;
        }
        match v {
            Value::Object(map) => {
                for name in NAMES {
                    if let Some(h) = map.get(name) {
                        if name == "musicEditablePlaylistDetailHeaderRenderer" {
                            return find(&h["header"], depth + 1);
                        }
                        return Some((name, h));
                    }
                }
                map.iter()
                    .filter(|(k, _)| k.as_str() != "frameworkUpdates")
                    .find_map(|(_, v)| find(v, depth + 1))
            }
            Value::Array(list) => list.iter().find_map(|v| find(v, depth + 1)),
            _ => None,
        }
    }
    find(v, 0)
}

/// What a player answer offers: playable audio formats with direct addresses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Format {
    pub itag: u32,
    pub url: String,
    pub mime: String,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub length: u64,
    pub loudness_db: Option<f32>,
}

pub fn formats(v: &Value) -> Result<(Vec<Format>, u64), String> {
    let status = v["playabilityStatus"]["status"].as_str().unwrap_or_default();
    if status != "OK" {
        let reason = v["playabilityStatus"]["reason"]
            .as_str()
            .unwrap_or("This recording cannot be played.");
        return Err(match status {
            "LOGIN_REQUIRED" => format!("YouTube wants a signed-in listener for this one: {reason}"),
            "UNPLAYABLE" | "ERROR" => format!("YouTube will not play this here: {reason}"),
            _ => reason.to_owned(),
        });
    }
    let loudness = v["playerConfig"]["audioConfig"]["loudnessDb"]
        .as_f64()
        .map(|l| l as f32);
    let list = v["streamingData"]["adaptiveFormats"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/")))
                .filter_map(|f| {
                    let url = f["url"].as_str()?;
                    (url.starts_with("https://")).then(|| Format {
                        itag: f["itag"].as_u64().unwrap_or_default() as u32,
                        url: url.to_owned(),
                        mime: f["mimeType"].as_str().unwrap_or_default().to_owned(),
                        bitrate: f["averageBitrate"]
                            .as_u64()
                            .or_else(|| f["bitrate"].as_u64())
                            .unwrap_or_default() as u32,
                        sample_rate: f["audioSampleRate"]
                            .as_str()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or_default(),
                        length: f["contentLength"]
                            .as_str()
                            .and_then(|s| s.parse().ok())
                            .unwrap_or_default(),
                        loudness_db: loudness,
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let expires = v["streamingData"]["expiresInSeconds"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(21_600);
    if list.is_empty() {
        return Err("YouTube offered no audio that Rillune can read for this recording.".into());
    }
    Ok((list, expires))
}

/// The format a quality setting asks for. AAC-LC (itag 140) decodes natively and is
/// the cheapest to play; Opus needs FFmpeg but is the better sound per bit.
pub fn choose(formats: &[Format], quality: super::super::Quality) -> Option<&Format> {
    use super::super::Quality;
    let by = |itags: &[u32]| {
        itags
            .iter()
            .find_map(|i| formats.iter().find(|f| f.itag == *i))
    };
    match quality {
        Quality::Low => by(&[249, 250, 140, 251]),
        Quality::Medium => by(&[140, 251, 250, 249]),
        Quality::High => by(&[251, 140, 250]),
        Quality::Max => formats
            .iter()
            .filter(|f| f.itag != 139)
            .max_by_key(|f| f.bitrate),
    }
    .or_else(|| formats.iter().filter(|f| f.itag != 139).max_by_key(|f| f.bitrate))
    .or_else(|| formats.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
            .join("tests/fixtures/ytm")
            .join(name);
        serde_json::from_slice(&std::fs::read(path).expect("fixture")).expect("json")
    }

    #[test]
    fn durations_read_the_way_the_service_writes_them() {
        assert_eq!(duration("6:56"), Some(416.));
        assert_eq!(duration("1:02:03"), Some(3723.));
        assert_eq!(duration("2019"), None);
        assert_eq!(duration("1.4M plays"), None);
        assert_eq!(duration(":30"), None);
    }

    #[test]
    fn a_small_cover_is_asked_for_at_panel_size() {
        assert_eq!(
            sized("https://yt3.googleusercontent.com/abc=w60-h60-l90-rj"),
            "https://yt3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
        assert_eq!(sized("https://i.ytimg.com/vi/x/hq.jpg"), "https://i.ytimg.com/vi/x/hq.jpg");
    }

    #[test]
    fn a_songs_search_lists_songs_with_their_artist_record_and_length() {
        let found = search(&fixture("search_songs.json"));
        assert!(found.tracks.len() >= 15, "{}", found.tracks.len());
        let first = &found.tracks[0];
        assert!(first.id.starts_with("ytmusic:"));
        assert!(!first.title.is_empty());
        assert!(!first.artist.is_empty(), "{first:?}");
        assert!(first.duration > 60., "{first:?}");
        assert!(first.location.starts_with("https://music.youtube.com/watch?v="));
        assert!(first.thumbnail.contains("w544-h544"), "{}", first.thumbnail);
        let with_album = found.tracks.iter().filter(|t| !t.album.is_empty()).count();
        assert!(with_album * 2 >= found.tracks.len(), "most songs name their record");
        assert!(found.tracks.iter().all(|t| !t.artist.contains('\u{2022}')));
    }

    #[test]
    fn an_unfiltered_search_also_finds_artists_and_records() {
        let found = search(&fixture("search_all.json"));
        assert!(!found.tracks.is_empty());
        assert!(found.cards.iter().any(|c| c.kind == Kind::Artist), "{:?}", found.cards);
        assert!(
            found.cards.iter().any(|c| matches!(c.kind, Kind::Album | Kind::Single)),
            "{:?}",
            found.cards
        );
        assert!(found.cards.iter().all(|c| !c.id.is_empty() && !c.title.is_empty()));
        assert!(found.cards.iter().all(|c| !c.id.starts_with("MPSP")), "no podcasts");
        let artist = found.cards.iter().find(|c| c.kind == Kind::Artist).unwrap();
        assert!(!artist.subtitle.starts_with("Artist"), "{}", artist.subtitle);
        assert!(found.tracks.len() >= 8, "{}", found.tracks.len());
    }

    #[test]
    fn home_is_a_set_of_titled_shelves() {
        let shelves = home(&fixture("home.json"));
        assert!(shelves.len() >= 3, "{}", shelves.len());
        assert!(shelves.iter().all(|s| !s.title.is_empty()));
        assert!(shelves.iter().all(|s| !s.cards.is_empty()));
        assert!(continuation(&fixture("home.json")).is_some());
    }

    #[test]
    fn a_radio_lists_the_songs_that_follow() {
        let v = fixture("next.json");
        let list = radio(&v);
        assert!(list.len() >= 20, "{}", list.len());
        assert!(list.iter().all(|t| !t.title.is_empty() && !t.artist.is_empty()));
        assert!(list.iter().filter(|t| t.duration > 0.).count() >= list.len() - 2);
        let ids: std::collections::HashSet<_> = list.iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), list.len(), "no song twice");
        assert!(lyrics_id(&v).is_some());
    }

    #[test]
    fn a_record_opens_as_its_tracks_with_its_cover_and_artist() {
        let page = page(&fixture("album.json"), "MPREb_ZPoXVFnedOB");
        assert!(matches!(page.kind, Kind::Album | Kind::Single));
        assert!(!page.title.is_empty());
        assert!(!page.subtitle.is_empty(), "the artist is named");
        assert!(page.tracks.len() >= 5, "{}", page.tracks.len());
        assert!(page.tracks.iter().all(|t| t.album == page.title));
        assert!(page.tracks.iter().all(|t| !t.thumbnail.is_empty()));
        assert!(page.tracks.iter().all(|t| t.duration > 0.), "{:?}", page.tracks);
    }

    /// What the service greys out is known as that, and left out of what is listed.
    #[test]
    fn a_song_that_is_greyed_out_is_not_offered() {
        let row = |id: &str, grey: bool| {
            let mut r = serde_json::json!({"flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Low Tide", "navigationEndpoint": {"watchEndpoint": {"videoId": id}}}]}}}], "playlistItemData": {"videoId": id}});
            if grey {
                r["musicItemRendererDisplayPolicy"] = "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT".into();
            }
            serde_json::json!({"musicResponsiveListItemRenderer": r})
        };
        let v = serde_json::json!({"contents": [{"musicPlaylistShelfRenderer": {"contents": [row("aaaaaaaaaaa", true), row("bbbbbbbbbbb", false), row("ccccccccccc", true)]}}]});
        let all = page(&v, "VLPL1");
        assert_eq!(all.tracks.iter().map(|t| t.grey).collect::<Vec<_>>(), [true, false, true]);
        let some = super::super::playable(all);
        assert_eq!((some.tracks.len(), some.gone, some.tracks[0].source_id.as_str()), (1, 2, "bbbbbbbbbbb"));
    }

    #[test]
    fn an_artist_opens_with_songs_and_shelves_of_records() {
        let page = page(&fixture("artist_a.json"), "UC9ouIc5bVUPVzZ0X_JETPEA");
        assert_eq!(page.kind, Kind::Artist);
        assert!(!page.title.is_empty());
        assert!(!page.tracks.is_empty());
        assert!(page.shelves.len() >= 2, "{:?}", page.shelves.iter().map(|s| &s.title).collect::<Vec<_>>());
        assert!(
            page.shelves
                .iter()
                .flat_map(|s| &s.cards)
                .any(|c| matches!(c.kind, Kind::Album | Kind::Single))
        );
    }

    #[test]
    fn an_artists_page_says_where_the_rest_is() {
        let page = page(&fixture("artist_a.json"), "UC9ouIc5bVUPVzZ0X_JETPEA");
        assert!(page.rest.id.starts_with("VL"), "{:?}", page.rest);
        let records = page.shelves.iter().find(|s| s.cards.iter().any(|c| matches!(c.kind, Kind::Album | Kind::Single)) && !s.rest.is_empty()).expect("a shelf of records with more");
        assert!(!records.rest.params.is_empty(), "a list of records is nothing without its params: {:?}", records.rest);
    }

    #[test]
    fn everybody_a_song_is_by_is_known_with_their_page() {
        let who = |name: &str, id: &str| if id.is_empty() { serde_json::json!({"text": name}) } else {
            serde_json::json!({"text": name, "navigationEndpoint": {"browseEndpoint": {"browseId": id, "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}})
        };
        let of = |runs: Vec<Value>| {
            let v = serde_json::json!({"playlistItemData": {"videoId": "aaaaaaaaaaa"}, "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Low Tide"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": runs}}}]});
            list_item(&v).unwrap().track.unwrap()
        };
        let names = |t: &Track| t.credited().into_iter().map(|c| format!("{}={}", c.name, c.id)).collect::<Vec<_>>().join("|");
        let t = of(vec![who("Song", ""), who(" \u{2022} ", ""), who("Ada", "UCa"), who(", ", ""), who("Bo", ""), who(" & ", ""), who("Cy", "UCc"), who(" \u{2022} ", ""), who("3M plays", ""), who(" \u{2022} ", ""), who("3:20", "")]);
        assert_eq!((t.artist.as_str(), t.artist_id.as_str(), names(&t).as_str(), t.duration), ("Ada, Bo, Cy", "UCa", "Ada=UCa|Bo=|Cy=UCc", 200.));
        // One name with a comma in it stays one, and needs no list of its own.
        let t = of(vec![who("Tyler, The Creator", "UCt")]);
        assert_eq!((names(&t).as_str(), t.credits.len()), ("Tyler, The Creator=UCt", 0));
        // Nobody has a page: the words before the first dot.
        let t = of(vec![who("Somebody", ""), who(" \u{2022} ", ""), who("1.2M views", "")]);
        assert_eq!((names(&t).as_str(), t.artist_id.as_str()), ("Somebody=", ""));
        assert!(Track::default().credited().is_empty());
        // It is kept with the song.
        let t = of(vec![who("Ada", "UCa"), who(" & ", ""), who("Cy", "UCc")]);
        assert_eq!(serde_json::from_str::<Track>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn a_player_answer_offers_formats_and_a_refusal_says_why() {
        let ok = serde_json::json!({
            "playabilityStatus": {"status": "OK"},
            "playerConfig": {"audioConfig": {"loudnessDb": -3.5}},
            "streamingData": {"expiresInSeconds": "21540", "adaptiveFormats": [
                {"itag": 137, "mimeType": "video/mp4", "url": "https://x/v"},
                {"itag": 140, "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 131302,
                 "audioSampleRate": "44100", "contentLength": "6732617", "url": "https://x/140"},
                {"itag": 251, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 190241,
                 "audioSampleRate": "48000", "url": "https://x/251"},
                {"itag": 250, "mimeType": "audio/webm; codecs=\"opus\"", "signatureCipher": "s=..."}
            ]}
        });
        let (list, expires) = formats(&ok).unwrap();
        assert_eq!(list.len(), 2, "video and ciphered formats are passed over");
        assert_eq!(expires, 21540);
        assert_eq!(list[0].loudness_db, Some(-3.5));
        use super::super::super::Quality;
        assert_eq!(choose(&list, Quality::Medium).unwrap().itag, 140);
        assert_eq!(choose(&list, Quality::High).unwrap().itag, 251);
        assert_eq!(choose(&list, Quality::Max).unwrap().itag, 251);
        let refused = serde_json::json!({"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Sign in"}});
        assert!(formats(&refused).unwrap_err().contains("signed-in"));
    }

    /// Every answer, with something in it exchanged for something else, and broken as text.
    #[test]
    fn a_broken_answer_is_read_as_far_as_it_goes() {
        let read = |v: &Value| {
            let songs = [search(v).tracks, radio(v), page(v, "MPREb_x").tracks].concat();
            assert!(songs.iter().all(|t| crate::outside::seconds(t.duration) == t.duration));
            drop((home(v), shelves(v), continuation(v), lyrics(v), lyrics_id(v), formats(v)));
        };
        let whole: Vec<Value> = ["album.json", "next.json", "search_songs.json", "home.json"].map(fixture).into();
        fn places(v: &mut Value, n: &mut usize, with: &Value) -> bool {
            if *n == 0 {
                *v = with.clone();
                return true;
            }
            *n -= 1;
            match v {
                Value::Array(a) => a.iter_mut().any(|x| places(x, n, with)),
                Value::Object(o) => o.values_mut().any(|x| places(x, n, with)),
                _ => false,
            }
        }
        let odd = [Value::Null, serde_json::json!([]), serde_json::json!({}), serde_json::json!(-1), serde_json::json!(1e300), serde_json::json!("999:999:999:999:999"), serde_json::json!("\u{130}=w\u{1F3B5}-h")];
        let mut rng = fastrand::Rng::with_seed(5);
        for i in 0..60 {
            let mut v = whole[i % whole.len()].clone();
            for _ in 0..12 {
                let mut n = rng.usize(..6000);
                places(&mut v, &mut n, &odd[rng.usize(..odd.len())]);
            }
            read(&v);
        }
        let player = br#"{"playabilityStatus":{"status":"OK"},"streamingData":{"expiresInSeconds":"21540","adaptiveFormats":[{"itag":140,"url":"https://x/a","mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":130000,"contentLength":"3400000","audioSampleRate":"44100","approxDurationMs":"212091"}]}}"#;
        crate::outside::broken::all("youtube", 6000, &[player], |b| {
            if let Ok(v) = serde_json::from_slice::<Value>(b) {
                read(&v);
                if let Ok((all, _)) = formats(&v) {
                    choose(&all, crate::source::Quality::High);
                }
            }
        });
        for text in ["\u{130}\u{130}=w544", "=w", "=s", "\u{1F3B5}=w1-h1"] {
            let _ = (sized(text), duration(text));
        }
    }

    #[test]
    fn a_damaged_answer_gives_nothing_rather_than_failing() {
        let junk = serde_json::json!({"contents": {"x": [1, 2, {"musicShelfRenderer": {"contents": [{"musicResponsiveListItemRenderer": {}}]}}]}});
        assert!(search(&junk).tracks.is_empty());
        assert!(radio(&junk).is_empty());
        assert!(page(&junk, "MPREb_x").tracks.is_empty());
        assert!(home(&Value::Null).is_empty());
    }
}
