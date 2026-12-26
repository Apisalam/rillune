//! The Internet Archive: lossless recordings anyone may listen to.
//!
//! Only the collections whose recordings are there with permission or out of
//! copyright are read: concerts from bands that allow taping (`etree`), netlabel
//! releases under open licences, and the 78 rpm discs. A song is a FLAC file with an
//! ordinary address, so it streams like any other.

use super::{Stream, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use serde_json::Value;

pub const SOURCE: &str = "Internet Archive";
const COLLECTIONS: &str = "collection:(etree OR netlabels OR georgeblood) AND mediatype:(audio OR etree) AND format:(Flac OR \"24bit Flac\")";
/// How many recordings a search opens to list their songs.
const OPENED: usize = 5;
const LIMIT: usize = 4 * 1024 * 1024;

fn get(url: url::Url) -> Result<Value> {
    let answer = http::client()
        .get(url)
        .header("User-Agent", "Rillune")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| anyhow::anyhow!(http::explain(&e)))?;
    Ok(serde_json::from_slice(&http::body(answer, LIMIT)?)?)
}

/// A search asks for the words themselves: anything else is the query language's.
fn words(query: &str) -> String {
    query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "AND" | "OR" | "NOT" | "TO"))
        .take(12)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn search(query: &str, ticket: &Ticket) -> Result<Vec<Track>> {
    let words = words(query);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let url = url::Url::parse_with_params(
        "https://archive.org/advancedsearch.php",
        &[
            ("q", format!("({words}) AND {COLLECTIONS}").as_str()),
            ("fl[]", "identifier"),
            ("sort[]", "downloads desc"),
            ("rows", "12"),
            ("output", "json"),
        ],
    )?;
    let found = get(url)?;
    let ids: Vec<String> = found["response"]["docs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["identifier"].as_str().map(str::to_owned))
        .take(OPENED)
        .collect();
    // Each recording is read on a thread of its own, and kept in the order found.
    let lists: Vec<Vec<Track>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = ids
            .iter()
            .map(|id| scope.spawn(move || if ticket.canceled() { Vec::new() } else { item(id).unwrap_or_default() }))
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    });
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let mut tracks: Vec<Track> = lists.into_iter().flatten().collect();
    // Songs whose own name was asked for come before the rest of their concert.
    let wanted: Vec<String> = words.to_lowercase().split(' ').map(str::to_owned).collect();
    tracks.sort_by_key(|t| {
        let title = t.title.to_lowercase();
        std::cmp::Reverse(wanted.iter().filter(|w| title.contains(w.as_str())).count())
    });
    tracks.truncate(60);
    Ok(tracks)
}

/// The songs of one recording.
fn item(id: &str) -> Result<Vec<Track>> {
    let mut url = url::Url::parse("https://archive.org/metadata/")?;
    url.path_segments_mut().map_err(|_| anyhow::anyhow!("Bad address"))?.pop_if_empty().push(id);
    Ok(parse(id, &get(url)?))
}

/// "3:52", "1:02:10" and "232.4" are all lengths here.
fn seconds(text: &str) -> f64 {
    text.split(':').try_fold(0., |total, part| part.trim().parse::<f64>().map(|n| total * 60. + n)).map_or(0., crate::outside::seconds)
}

fn parse(id: &str, v: &Value) -> Vec<Track> {
    let one = |v: &Value| match v {
        Value::Array(list) => list.first().and_then(Value::as_str).unwrap_or_default().trim().to_owned(),
        other => other.as_str().unwrap_or_default().trim().to_owned(),
    };
    let meta = &v["metadata"];
    let (album, artist) = (one(&meta["title"]), one(&meta["creator"]));
    v["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| matches!(f["format"].as_str(), Some("Flac" | "24bit Flac")))
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let mut location = url::Url::parse("https://archive.org/download/").ok()?;
            location.path_segments_mut().ok()?.pop_if_empty().push(id).extend(name.split('/'));
            let title = one(&f["title"]);
            let file = name.rsplit('/').next().unwrap_or(name).trim_end_matches(".flac");
            let by = one(&f["creator"]);
            Some(Track {
                id: format!("archive:{id}/{name}"),
                title: if title.is_empty() { file.replace('_', " ") } else { title },
                artist: if by.is_empty() { artist.clone() } else { by },
                album: album.clone(),
                duration: f["length"].as_str().map(seconds).unwrap_or_default(),
                source: SOURCE.into(),
                source_id: id.to_owned(),
                location: location.into(),
                thumbnail: format!("https://archive.org/services/img/{id}"),
                codec: "FLAC".into(),
                bit_depth: if f["format"] == "24bit Flac" { 24 } else { 16 },
                ..Track::default()
            })
        })
        .collect()
}

pub fn stream(t: &Track) -> Result<Stream> {
    let url = url::Url::parse(&t.location).context("This recording has no address")?;
    anyhow::ensure!(
        url.scheme() == "https" && url.host_str() == Some("archive.org"),
        "This recording is not on the Internet Archive"
    );
    Ok(Stream { url: url.into(), agent: "Rillune".into(), mime: "audio/flac".into(), expires: u64::MAX, ..Stream::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_flac_files_become_songs_and_their_addresses_are_escaped() {
        let v = serde_json::json!({
            "metadata": {"title": "Live at the Hall", "creator": ["The Band", "Guest"]},
            "files": [
                {"name": "d1 t01.flac", "format": "Flac", "title": "Opener", "length": "3:52"},
                {"name": "cd2/t02.flac", "format": "24bit Flac", "length": "232.4"},
                {"name": "t01.mp3", "format": "VBR MP3", "title": "Opener"},
            ]
        });
        let songs = parse("band-2001", &v);
        assert_eq!(songs.len(), 2);
        assert_eq!((songs[0].title.as_str(), songs[0].artist.as_str()), ("Opener", "The Band"));
        assert_eq!(songs[0].location, "https://archive.org/download/band-2001/d1%20t01.flac");
        assert_eq!((songs[0].duration, songs[0].bit_depth), (232., 16));
        assert_eq!((songs[1].title.as_str(), songs[1].bit_depth), ("t02", 24));
        assert!(songs[1].location.ends_with("/cd2/t02.flac"));
        assert!(stream(&songs[0]).is_ok());
        assert!(stream(&Track { location: "https://example.com/a.flac".into(), ..Track::default() }).is_err());
    }

    #[test]
    fn a_query_cannot_speak_the_search_language() {
        assert_eq!(words("dead) OR collection:(x \"NOT\""), "dead collection x");
        assert_eq!(seconds("1:02:10"), 3730.);
        assert_eq!(seconds("soon"), 0.);
        assert_eq!(["inf", "9e300", "9e300:1", "-3"].map(seconds), [0.; 4]);
    }

    #[test]
    fn a_broken_answer_is_no_more_than_that() {
        let good = r#"{"metadata":{"title":"Live","creator":["The Band","Guest"]},"files":[{"name":"d1/t01.flac","format":"Flac","title":"Opener","length":"3:52"},{"name":"t02.flac","format":"24bit Flac","length":"232.4"}]}"#;
        crate::outside::broken::all("archive", 8000, &[good.as_bytes()], |b| {
            words(&String::from_utf8_lossy(b));
            if let Ok(v) = serde_json::from_slice(b) {
                for t in parse("../band?", &v) {
                    assert!(t.duration.is_finite() && t.location.starts_with("https://archive.org/download/"));
                }
            }
        });
    }

    #[test]
    #[ignore = "reaches archive.org"]
    fn a_live_search_finds_songs_that_answer() {
        let found = search("grateful dead ripple", &Ticket::detached()).unwrap();
        assert!(!found.is_empty());
        let s = stream(&found[0]).unwrap();
        let answer = http::media().get(&s.url).header("User-Agent", "Rillune").header("Range", "bytes=0-3").send().unwrap();
        let bytes = answer.bytes().unwrap();
        println!("{} songs; first: {} - {} ({})", found.len(), found[0].artist, found[0].title, found[0].album);
        assert_eq!(&bytes[..4], b"fLaC");
    }

    #[test]
    #[ignore = "reaches archive.org"]
    fn a_live_song_plays_while_it_arrives() {
        use rodio::Source;
        let dir = std::env::temp_dir().join(format!("rillune-archive-{}", std::process::id()));
        let t = search("grateful dead ripple", &Ticket::detached()).unwrap().remove(0);
        let tools = crate::provider::Tools::discover("", "");
        let ready = crate::provider::prepare(&tools, &t, &dir, false, super::super::Quality::Max, &|| false).unwrap();
        assert!(ready.streaming(), "it starts before the whole file is here");
        let reader = crate::stream::Growing::open(ready.progress.clone().unwrap()).unwrap();
        let mut song = rodio::Decoder::builder().with_data(reader).with_hint("flac").with_seekable(false).build().unwrap();
        let (rate, channels) = (song.sample_rate().get() as usize, song.channels().get() as usize);
        let heard = song.by_ref().take(rate * channels * 5).filter(|s| s.abs() > 0.0001).count();
        println!("{} Hz, {} channels, {} samples with sound in 5 s", rate, channels, heard);
        assert!(heard > rate);
        ready.progress.unwrap().abandon();
        std::thread::sleep(std::time::Duration::from_millis(500));
        std::fs::remove_dir_all(&dir).ok();
    }
}
