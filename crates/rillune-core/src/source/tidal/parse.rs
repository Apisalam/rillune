//! Readers for TIDAL's answers: pure functions, tested without a network.

use super::{Delivery, DeviceCode, SOURCE};
use crate::{
    model::Track,
    source::{Card, Found, Kind, Page, Shelf, Stream},
};
use base64::Engine;
use serde_json::Value;

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().chars().take(300).collect()
}

/// A cover id (`4f2b…-…`) as an image address at panel size.
pub fn cover(id: &Value, size: u32) -> String {
    match id.as_str() {
        Some(id)
            if !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') =>
        {
            format!(
                "https://resources.tidal.com/images/{}/{size}x{size}.jpg",
                id.replace('-', "/")
            )
        }
        _ => String::new(),
    }
}

fn artists(v: &Value) -> (String, String) {
    let names: Vec<String> = v["artists"]
        .as_array()
        .map(|a| a.iter().map(|x| text(&x["name"])).filter(|n| !n.is_empty()).collect())
        .unwrap_or_default();
    let names = if names.is_empty() {
        vec![text(&v["artist"]["name"])]
    } else {
        names
    };
    let id = v["artists"][0]["id"]
        .as_u64()
        .or_else(|| v["artist"]["id"].as_u64())
        .map(|i| format!("tidal-artist:{i}"))
        .unwrap_or_default();
    (names.join(", "), id)
}

/// The best quality TIDAL lists a recording in.
fn quality(v: &Value) -> String {
    let tags: Vec<&str> = v["mediaMetadata"]["tags"]
        .as_array()
        .map(|t| t.iter().filter_map(|t| t.as_str()).collect())
        .unwrap_or_default();
    if tags.contains(&"HIRES_LOSSLESS") {
        "HI_RES_LOSSLESS".into()
    } else if tags.contains(&"LOSSLESS") {
        "LOSSLESS".into()
    } else {
        text(&v["audioQuality"])
    }
}

/// One TIDAL track as a Rillune song.
pub fn track(v: &Value) -> Option<Track> {
    let id = v["id"].as_u64()?;
    if v["streamReady"].as_bool() == Some(false) || v["allowStreaming"].as_bool() == Some(false) {
        return None;
    }
    let mut title = text(&v["title"]);
    if title.is_empty() {
        return None;
    }
    if let Some(version) = v["version"].as_str().filter(|s| !s.is_empty()) {
        title = format!("{title} ({version})");
    }
    let (artist, artist_id) = artists(v);
    let quality = quality(v);
    Some(Track {
        id: format!("tidal:{id}"),
        title,
        artist,
        album: text(&v["album"]["title"]),
        source: SOURCE.into(),
        location: format!("https://tidal.com/browse/track/{id}"),
        thumbnail: cover(&v["album"]["cover"], 640),
        duration: v["duration"].as_f64().unwrap_or_default(),
        source_id: id.to_string(),
        artist_id,
        album_id: v["album"]["id"]
            .as_u64()
            .map(|i| format!("tidal-album:{i}"))
            .unwrap_or_default(),
        isrc: text(&v["isrc"]),
        explicit: v["explicit"].as_bool().unwrap_or_default(),
        codec: if quality.contains("LOSSLESS") { "FLAC".into() } else { String::new() },
        quality,
        ..Track::default()
    })
}

/// The tracks of a list answer, whose items are either tracks or `{item: track}`.
pub fn items(list: &Value) -> Vec<Track> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            if i["item"].is_object() {
                if i["type"].as_str().is_some_and(|t| t != "track") {
                    return None;
                }
                track(&i["item"])
            } else {
                track(i)
            }
        })
        .collect()
}

fn album_card(v: &Value) -> Option<Card> {
    let id = v["id"].as_u64()?;
    let title = text(&v["title"]);
    if title.is_empty() {
        return None;
    }
    let single = matches!(v["type"].as_str(), Some("SINGLE") | Some("EP"));
    let year = text(&v["releaseDate"]).chars().take(4).collect::<String>();
    let (artist, _) = artists(v);
    Some(Card {
        kind: if single { Kind::Single } else { Kind::Album },
        id: format!("tidal-album:{id}"),
        title,
        subtitle: [artist, year].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{2022} "),
        thumbnail: cover(&v["cover"], 640),
        track: None,
    })
}

fn artist_card(v: &Value) -> Option<Card> {
    let id = v["id"].as_u64()?;
    let name = text(&v["name"]);
    (!name.is_empty()).then(|| Card {
        kind: Kind::Artist,
        id: format!("tidal-artist:{id}"),
        title: name,
        subtitle: "Artist".into(),
        thumbnail: cover(&v["picture"], 750),
        track: None,
    })
}

pub fn playlist_card(v: &Value) -> Option<Card> {
    let id = v["uuid"].as_str().filter(|u| !u.is_empty())?;
    let title = text(&v["title"]);
    (!title.is_empty()).then(|| Card {
        kind: Kind::Playlist,
        id: format!("tidal-playlist:{id}"),
        title,
        subtitle: v["numberOfTracks"]
            .as_u64()
            .map(|n| format!("{n} songs"))
            .unwrap_or_default(),
        thumbnail: cover(&v["squareImage"], 640),
        track: None,
    })
}

pub fn search(v: &Value) -> Found {
    let mut found = Found {
        tracks: items(&v["tracks"]["items"]),
        cards: Vec::new(),
    };
    found
        .cards
        .extend(v["artists"]["items"].as_array().into_iter().flatten().filter_map(artist_card));
    found
        .cards
        .extend(v["albums"]["items"].as_array().into_iter().flatten().filter_map(album_card));
    found
        .cards
        .extend(v["playlists"]["items"].as_array().into_iter().flatten().filter_map(playlist_card));
    found
}

pub fn album_page(album: &Value, tracks: &Value) -> Page {
    let (artist, _) = artists(album);
    let mut list = items(&tracks["items"]);
    let thumb = cover(&album["cover"], 640);
    for t in &mut list {
        if t.thumbnail.is_empty() {
            t.thumbnail = thumb.clone();
        }
    }
    let year = text(&album["releaseDate"]).chars().take(4).collect::<String>();
    Page {
        kind: if matches!(album["type"].as_str(), Some("SINGLE") | Some("EP")) {
            Kind::Single
        } else {
            Kind::Album
        },
        title: text(&album["title"]),
        subtitle: artist,
        detail: [
            year,
            album["numberOfTracks"].as_u64().map(|n| format!("{n} songs")).unwrap_or_default(),
            match quality(album).as_str() {
                "HI_RES_LOSSLESS" => "Hi-Res".into(),
                "LOSSLESS" => "Lossless".into(),
                _ => String::new(),
            },
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{2022} "),
        thumbnail: thumb,
        tracks: list,
        ..Page::default()
    }
}

pub fn playlist_page(list: &Value, tracks: &Value) -> Page {
    Page {
        kind: Kind::Playlist,
        title: text(&list["title"]),
        subtitle: text(&list["creator"]["name"]),
        description: text(&list["description"]),
        detail: list["numberOfTracks"]
            .as_u64()
            .map(|n| format!("{n} songs"))
            .unwrap_or_default(),
        thumbnail: cover(&list["squareImage"], 640),
        tracks: items(&tracks["items"]),
        ..Page::default()
    }
}

pub fn artist_page(artist: &Value, top: &Value, albums: &Value, singles: &Value, similar: &Value) -> Page {
    let shelf = |title: &str, v: &Value, f: fn(&Value) -> Option<Card>| Shelf {
        title: title.into(),
        cards: v["items"].as_array().into_iter().flatten().filter_map(f).collect(),
        more: String::new(),
    };
    Page {
        kind: Kind::Artist,
        title: text(&artist["name"]),
        thumbnail: cover(&artist["picture"], 750),
        tracks: items(&top["items"]),
        shelves: [
            shelf("Albums", albums, album_card),
            shelf("Singles & EPs", singles, album_card),
            shelf("Fans also like", similar, artist_card),
        ]
        .into_iter()
        .filter(|s| !s.cards.is_empty())
        .collect(),
        ..Page::default()
    }
}

pub fn device_code(v: &Value) -> Option<DeviceCode> {
    let device_code = v["deviceCode"].as_str().or(v["device_code"].as_str())?.to_owned();
    let user_code = v["userCode"].as_str().or(v["user_code"].as_str())?.to_owned();
    let link = v["verificationUriComplete"]
        .as_str()
        .or(v["verification_uri_complete"].as_str())
        .map(|l| if l.starts_with("http") { l.to_owned() } else { format!("https://{l}") })
        .unwrap_or_else(|| format!("https://link.tidal.com/{user_code}"));
    Some(DeviceCode {
        device_code,
        user_code,
        link,
        expires_in: v["expiresIn"].as_u64().or(v["expires_in"].as_u64()).unwrap_or(300),
        interval: v["interval"].as_u64().unwrap_or(2),
    })
}

/// The value of `name="…"` inside one XML tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!(" {name}=");
    let i = tag.find(&needle)? + needle.len();
    let quote = tag[i..].chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &tag[i + 1..];
    let end = rest.find(quote)?;
    Some(rest[..end].replace("&amp;", "&"))
}

/// Every opening tag with this name, as its text.
fn tags<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = xml[from..].find(&open) {
        let start = from + i;
        let after = xml[start + open.len()..].chars().next();
        if !matches!(after, Some(' ') | Some('>') | Some('/') | Some('\n') | Some('\t') | Some('\r')) {
            from = start + open.len();
            continue;
        }
        match xml[start..].find('>') {
            Some(end) => {
                out.push(&xml[start..start + end + 1]);
                from = start + end + 1;
            }
            None => break,
        }
    }
    out
}

/// The segments of a DASH manifest. TIDAL's manifests are sometimes not quite
/// standard (an AdaptationSet with `group="main"`, for one), so this reads the few
/// attributes it needs instead of validating the whole document.
pub fn dash(xml: &str) -> Result<(Vec<String>, String, u32), String> {
    if xml.contains("<ContentProtection") {
        return Err("This track is protected and can't be played here.".into());
    }
    let template = tags(xml, "SegmentTemplate")
        .into_iter()
        .next()
        .ok_or("The stream description had no segments")?;
    let init = attr(template, "initialization").ok_or("The stream description had no start")?;
    let media = attr(template, "media").ok_or("The stream description had no media")?;
    let start: u64 = attr(template, "startNumber")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let mut count: u64 = 0;
    for s in tags(xml, "S") {
        let repeat: i64 = attr(s, "r").and_then(|r| r.parse().ok()).unwrap_or(0);
        count += 1 + repeat.max(0) as u64;
    }
    if count == 0 || count > 20_000 {
        return Err("The stream description listed no usable segments".into());
    }
    let representation = tags(xml, "Representation").into_iter().next().unwrap_or("");
    let codecs = attr(representation, "codecs").unwrap_or_default().to_ascii_lowercase();
    let rate = attr(representation, "audioSamplingRate")
        .and_then(|r| r.parse().ok())
        .unwrap_or(44_100);
    let mut urls = vec![init];
    for n in start..start + count {
        urls.push(media.replace("$Number$", &n.to_string()));
    }
    if urls.iter().any(|u| !u.starts_with("https://")) {
        return Err("The stream description pointed somewhere unsafe".into());
    }
    let mime = if codecs.contains("flac") {
        "audio/mp4; codecs=\"flac\"".to_owned()
    } else if codecs.contains("mp4a") {
        format!("audio/mp4; codecs=\"{codecs}\"")
    } else {
        format!("audio/mp4; codecs=\"{codecs}\"")
    };
    Ok((urls, mime, rate))
}

/// What a `playbackinfopostpaywall` answer says about where the audio is.
pub fn playback(v: &Value) -> Result<Delivery, String> {
    if v["assetPresentation"].as_str() == Some("PREVIEW") {
        return Err("TIDAL only offers a preview of this track on this account.".into());
    }
    let manifest = v["manifest"].as_str().ok_or("TIDAL sent no stream description")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(manifest.trim())
        .map_err(|_| "TIDAL's stream description could not be read")?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    let bit_depth = v["bitDepth"].as_u64().unwrap_or(16) as u8;
    let sample_rate = v["sampleRate"].as_u64().unwrap_or(44_100) as u32;
    match v["manifestMimeType"].as_str().unwrap_or_default() {
        "application/vnd.tidal.bts" => {
            let m: Value = serde_json::from_str(&body).map_err(|_| "TIDAL's stream description could not be read")?;
            let encryption = m["encryptionType"].as_str().unwrap_or("NONE");
            if encryption != "NONE" || m["keyId"].as_str().is_some_and(|k| !k.is_empty()) {
                return Err("This track is protected and can't be played here.".into());
            }
            let url = m["urls"][0].as_str().ok_or("TIDAL sent no audio address")?;
            if !url.starts_with("https://") {
                return Err("TIDAL sent an unsafe audio address".into());
            }
            let codecs = m["codecs"].as_str().unwrap_or_default().to_ascii_lowercase();
            let mime = if codecs.contains("flac") {
                "audio/flac".to_owned()
            } else if codecs.contains("mp4a") || codecs.contains("aac") {
                format!("audio/mp4; codecs=\"{codecs}\"")
            } else if codecs.contains("mp3") || codecs.contains("mpeg") {
                "audio/mpeg".to_owned()
            } else {
                m["mimeType"].as_str().unwrap_or("audio/flac").to_owned()
            };
            Ok(Delivery::File(Stream {
                url: url.into(),
                mime,
                sample_rate,
                ..Stream::default()
            }))
        }
        "application/dash+xml" => {
            let (urls, mime, rate) = dash(&body)?;
            Ok(Delivery::Segments {
                urls,
                mime,
                sample_rate: rate,
                bit_depth,
            })
        }
        other => Err(format!(
            "TIDAL sent this track in a form Rillune does not read ({}).",
            if other.is_empty() { "unknown" } else { other }
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    #[test]
    fn a_track_carries_its_record_cover_and_quality() {
        let t = track(&json!({
            "id": 77646168, "title": "Get Lucky", "version": "Radio Edit", "duration": 248,
            "isrc": "USQX91300108", "explicit": false, "streamReady": true,
            "artists": [{"id": 8847, "name": "Daft Punk"}, {"id": 1, "name": "Pharrell"}],
            "album": {"id": 77646164, "title": "Random Access Memories", "cover": "aa-bb-cc"},
            "mediaMetadata": {"tags": ["LOSSLESS", "HIRES_LOSSLESS"]}
        }))
        .unwrap();
        assert_eq!(t.id, "tidal:77646168");
        assert_eq!(t.title, "Get Lucky (Radio Edit)");
        assert_eq!(t.artist, "Daft Punk, Pharrell");
        assert_eq!(t.artist_id, "tidal-artist:8847");
        assert_eq!(t.album_id, "tidal-album:77646164");
        assert_eq!(t.thumbnail, "https://resources.tidal.com/images/aa/bb/cc/640x640.jpg");
        assert_eq!(t.quality, "HI_RES_LOSSLESS");
        assert_eq!(t.isrc, "USQX91300108");
        assert_eq!(t.source, "TIDAL");
        assert!(track(&json!({"id": 1, "title": "x", "streamReady": false})).is_none());
        assert!(track(&json!({"id": 1, "title": "x", "album": {"cover": "../../etc"}})).unwrap().thumbnail.is_empty());
    }

    #[test]
    fn a_search_answer_lists_songs_and_cards() {
        let found = search(&json!({
            "tracks": {"items": [{"id": 1, "title": "One", "artists": [{"id": 2, "name": "A"}], "album": {"id": 3, "title": "R"}}]},
            "artists": {"items": [{"id": 2, "name": "A", "picture": "ab-cd"}]},
            "albums": {"items": [{"id": 3, "title": "R", "type": "ALBUM", "releaseDate": "2013-05-17", "artists": [{"id": 2, "name": "A"}]}]},
            "playlists": {"items": [{"uuid": "u-1", "title": "Mix", "numberOfTracks": 40}]}
        }));
        assert_eq!(found.tracks.len(), 1);
        assert_eq!(found.cards.len(), 3);
        assert_eq!(found.cards[1].subtitle, "A \u{2022} 2013");
        assert_eq!(found.cards[2].id, "tidal-playlist:u-1");
    }

    #[test]
    fn a_single_file_stream_is_read_and_protection_is_refused() {
        let ok = json!({
            "manifestMimeType": "application/vnd.tidal.bts", "bitDepth": 16, "sampleRate": 44100,
            "manifest": b64(r#"{"mimeType":"audio/flac","codecs":"flac","encryptionType":"NONE","urls":["https://sp-pr-fa.audio.tidal.com/x.flac?token=1"]}"#)
        });
        match playback(&ok).unwrap() {
            Delivery::File(s) => {
                assert_eq!(s.mime, "audio/flac");
                assert!(s.native());
                assert!(s.url.starts_with("https://"));
            }
            other => panic!("{other:?}"),
        }
        let locked = json!({
            "manifestMimeType": "application/vnd.tidal.bts",
            "manifest": b64(r#"{"codecs":"flac","encryptionType":"OLD_AES","keyId":"k","urls":["https://x"]}"#)
        });
        assert!(playback(&locked).unwrap_err().contains("protected"));
        let preview = json!({"assetPresentation": "PREVIEW", "manifest": ""});
        assert!(playback(&preview).unwrap_err().contains("preview"));
        let unsafe_url = json!({
            "manifestMimeType": "application/vnd.tidal.bts",
            "manifest": b64(r#"{"codecs":"flac","encryptionType":"NONE","urls":["file:///etc/passwd"]}"#)
        });
        assert!(playback(&unsafe_url).is_err());
    }

    const MPD: &str = r#"<?xml version='1.0' encoding='UTF-8'?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" mediaPresentationDuration="PT3M30.5S" type="static"><Period id="0"><AdaptationSet id="0" contentType="audio" mimeType="audio/mp4" segmentAlignment="true" group="main"><Representation id="FLAC,96000,24" codecs="flac" bandwidth="3000000" audioSamplingRate="96000"><SegmentTemplate timescale="96000" initialization="https://sp-ad-cf.audio.tidal.com/m/0.mp4?token=a&amp;b=1" media="https://sp-ad-cf.audio.tidal.com/m/$Number$.mp4?token=a&amp;b=1" startNumber="1"><SegmentTimeline><S d="393216" r="49"/><S d="120000"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;

    #[test]
    fn a_segmented_stream_lists_every_segment_in_order() {
        let (urls, mime, rate) = dash(MPD).unwrap();
        assert_eq!(urls.len(), 1 + 51, "init plus fifty repeated and one last segment");
        assert!(urls[0].contains("/0.mp4?token=a&b=1"), "{}", urls[0]);
        assert!(urls[1].contains("/1.mp4?"));
        assert!(urls[51].contains("/51.mp4?"));
        assert!(mime.contains("flac"));
        assert_eq!(rate, 96000);
        let v = json!({"manifestMimeType": "application/dash+xml", "bitDepth": 24, "manifest": b64(MPD)});
        match playback(&v).unwrap() {
            Delivery::Segments { urls, bit_depth, .. } => {
                assert_eq!(bit_depth, 24);
                assert_eq!(urls.len(), 52);
            }
            other => panic!("{other:?}"),
        }
        let protected = MPD.replace("<SegmentTemplate", "<ContentProtection schemeIdUri=\"urn:uuid:edef8ba9\"/><SegmentTemplate");
        assert!(dash(&protected).unwrap_err().contains("protected"));
        assert!(dash("<MPD></MPD>").is_err());
    }

    #[test]
    fn a_device_code_is_read_in_either_spelling() {
        let c = device_code(&json!({"deviceCode": "d", "userCode": "ABCDE", "verificationUriComplete": "link.tidal.com/ABCDE", "expiresIn": 300, "interval": 2})).unwrap();
        assert_eq!(c.link, "https://link.tidal.com/ABCDE");
        assert_eq!(c.user_code, "ABCDE");
        let c = device_code(&json!({"device_code": "d", "user_code": "XY"})).unwrap();
        assert_eq!(c.link, "https://link.tidal.com/XY");
        assert!(device_code(&json!({})).is_none());
    }
}
