//! The listener's own music server: Navidrome, Jellyfin's Subsonic plugin, Airsonic,
//! Gonic or anything else that speaks the Subsonic API. Songs come as the files the
//! server holds (`format=raw`), so what is lossless there is lossless here.
//!
//! The password is never kept: the API signs in with a salted digest of it, and the
//! salt and the digest are what is saved. Addresses that carry them are made when
//! they are needed and never stored with a song.

use super::{Stream, http};
use crate::{model::Track, work::Ticket};
use anyhow::{Context, Result};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const SOURCE: &str = "Music server";
const LIMIT: usize = 8 * 1024 * 1024;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub server: String,
    pub user: String,
    salt: String,
    token: String,
}

static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
static ACCOUNT: Mutex<Option<Account>> = Mutex::new(None);

/// Reads the saved sign-in from the data folder, if one is there.
pub fn load(data: &Path) {
    let path = data.join("music-server.json");
    let account = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Account>(&b).ok()).filter(|a| !a.token.is_empty());
    if let (Ok(mut file), Ok(mut slot)) = (FILE.lock(), ACCOUNT.lock()) {
        *file = Some(path);
        *slot = account;
    }
}
pub fn account() -> Option<Account> {
    ACCOUNT.lock().ok().and_then(|a| a.clone())
}
pub fn signed_in() -> bool {
    account().is_some()
}
pub fn sign_out() {
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = None;
    }
    if let Some(path) = FILE.lock().ok().and_then(|f| f.clone()) {
        let _ = std::fs::remove_file(path);
    }
}

/// What a listener types: "music.home:4533" and "https://music.example.com/" both work.
fn address(text: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    anyhow::ensure!(!text.is_empty(), "Enter the server's address");
    let full = if text.contains("://") { text.to_owned() } else { format!("http://{text}") };
    let url = url::Url::parse(&full).context("That is not a server address")?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some() && url.username().is_empty(),
        "That is not a server address"
    );
    Ok(full)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Account {
    fn new(server: &str, user: &str, password: &str) -> Result<Self> {
        let mut salt = [0u8; 12];
        getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("{e}"))?;
        let salt = hex(&salt);
        let token = hex(&Md5::digest(format!("{password}{salt}").as_bytes()));
        Ok(Self { server: address(server)?, user: user.trim().into(), salt, token })
    }
    fn url(&self, call: &str, with: &[(&str, &str)]) -> Result<url::Url> {
        let mut url = url::Url::parse(&format!("{}/rest/{call}.view", self.server))?;
        url.query_pairs_mut()
            .extend_pairs([("u", self.user.as_str()), ("t", &self.token), ("s", &self.salt), ("v", "1.16.1"), ("c", "Rillune"), ("f", "json")])
            .extend_pairs(with);
        Ok(url)
    }
    fn call(&self, call: &str, with: &[(&str, &str)]) -> Result<Value> {
        let answer = http::client()
            .get(self.url(call, with)?)
            .send()
            .and_then(|r| r.error_for_status())
            // The error's own words would carry the address, and with it the token.
            .map_err(|e| anyhow::anyhow!(http::explain(&e.without_url())))?;
        let v: Value = serde_json::from_slice(&http::body(answer, LIMIT)?).context("That address did not answer like a music server")?;
        check(v)
    }
}

fn check(v: Value) -> Result<Value> {
    let v = v["subsonic-response"].clone();
    match v["status"].as_str() {
        Some("ok") => Ok(v),
        Some(_) => match v["error"]["code"].as_i64() {
            Some(40) => anyhow::bail!("The server does not know that name and password."),
            Some(41) => anyhow::bail!("This server cannot sign in this way. Turn on token sign-in there."),
            _ => anyhow::bail!("{}", v["error"]["message"].as_str().unwrap_or("The server refused.")),
        },
        None => anyhow::bail!("That address did not answer like a music server"),
    }
}

/// Try a sign-in, and keep it when the server takes it.
pub fn sign_in(server: &str, user: &str, password: &str) -> Result<Account> {
    let account = Account::new(server, user, password)?;
    account.call("ping", &[])?;
    let path = FILE.lock().ok().and_then(|f| f.clone()).context("Rillune has nowhere to keep the sign-in")?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&account)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &path)?;
    if let Ok(mut slot) = ACCOUNT.lock() {
        *slot = Some(account.clone());
    }
    Ok(account)
}

fn current() -> Result<Account> {
    account().context("Connect your music server in Settings first.")
}

fn song(v: &Value) -> Option<Track> {
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let number = |k: &str| v[k].as_u64().unwrap_or_default() as u32;
    let id = v["id"].as_str()?;
    if v["isDir"] == true || v["isVideo"] == true {
        return None;
    }
    let suffix = text("suffix").to_ascii_lowercase();
    Some(Track {
        id: format!("subsonic:{id}"),
        title: text("title"),
        artist: text("artist"),
        album: text("album"),
        duration: v["duration"].as_f64().unwrap_or_default(),
        source: SOURCE.into(),
        source_id: id.to_owned(),
        codec: match suffix.as_str() {
            "flac" => "FLAC".into(),
            "mp3" => "MP3".into(),
            "m4a" | "aac" => "AAC".into(),
            "opus" => "OPUS".into(),
            "ogg" => "VORBIS".into(),
            "wav" => "WAV".into(),
            other => other.to_ascii_uppercase(),
        },
        bitrate: number("bitRate"),
        sample_rate: number("samplingRate"),
        bit_depth: number("bitDepth") as u8,
        // Not the address itself: that would keep the sign-in in the library.
        thumbnail: v["coverArt"].as_str().map(|c| format!("subsonic:{c}")).unwrap_or_default(),
        ..Track::default()
    })
}

fn songs(v: &Value) -> Vec<Track> {
    v.as_array().into_iter().flatten().filter_map(song).collect()
}

pub fn search(query: &str, _: &Ticket) -> Result<Vec<Track>> {
    let v = current()?.call("search3", &[("query", query), ("songCount", "60"), ("albumCount", "0"), ("artistCount", "0")])?;
    Ok(songs(&v["searchResult3"]["song"]))
}

/// The server's playlists: their ids, names and how many songs each holds.
pub fn playlists() -> Result<Vec<(String, String, usize)>> {
    let v = current()?.call("getPlaylists", &[])?;
    Ok(v["playlists"]["playlist"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["id"].as_str()?.to_owned(), p["name"].as_str()?.to_owned(), p["songCount"].as_u64().unwrap_or(0) as usize)))
        .collect())
}
pub fn playlist(id: &str) -> Result<Vec<Track>> {
    let v = current()?.call("getPlaylist", &[("id", id)])?;
    Ok(songs(&v["playlist"]["entry"]))
}

/// A cover's bytes, from what a song's `thumbnail` names.
pub fn cover(name: &str) -> Result<Vec<u8>> {
    let id = name.strip_prefix("subsonic:").context("That is not a cover on your server")?;
    let answer = http::client()
        .get(current()?.url("getCoverArt", &[("id", id), ("size", "640")])?)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| anyhow::anyhow!(http::explain(&e.without_url())))?;
    http::body(answer, 4 * 1024 * 1024)
}

pub fn stream(t: &Track) -> Result<Stream> {
    let url = current()?.url("stream", &[("id", &t.source_id), ("format", "raw")])?;
    let mime = match t.codec.as_str() {
        "FLAC" => "audio/flac",
        "MP3" => "audio/mpeg",
        "AAC" => "audio/mp4; codecs=\"mp4a.40.2\"",
        "WAV" => "audio/wav",
        "VORBIS" => "audio/ogg",
        _ => "audio/ogg; codecs=\"opus\"",
    };
    Ok(Stream {
        url: url.into(),
        agent: "Rillune".into(),
        mime: mime.into(),
        bitrate: t.bitrate * 1000,
        sample_rate: t.sample_rate,
        expires: u64::MAX,
        ..Stream::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_is_never_kept_and_the_token_is_the_one_the_api_asks_for() {
        let a = Account::new("music.home:4533/", " me ", "sesame").unwrap();
        assert_eq!((a.server.as_str(), a.user.as_str()), ("http://music.home:4533", "me"));
        assert_eq!(a.token, hex(&Md5::digest(format!("sesame{}", a.salt).as_bytes())));
        assert!(!serde_json::to_string(&a).unwrap().contains("sesame"));
        let url = a.url("search3", &[("query", "a&b")]).unwrap();
        assert!(url.as_str().starts_with("http://music.home:4533/rest/search3.view?u=me&t="));
        assert!(url.as_str().ends_with("query=a%26b"));
        assert!(Account::new("ftp://x", "a", "b").is_err() && Account::new("  ", "a", "b").is_err());
    }

    #[test]
    fn answers_become_songs_and_refusals_become_words() {
        let v = check(serde_json::json!({"subsonic-response": {"status": "ok", "searchResult3": {"song": [
            {"id": "7", "title": "Blue", "artist": "B", "album": "H", "duration": 343, "suffix": "flac", "bitRate": 2890, "samplingRate": 96000, "bitDepth": 24},
            {"id": "8", "isDir": true, "title": "Folder"}
        ]}}}))
        .unwrap();
        let found = songs(&v["searchResult3"]["song"]);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].codec.as_str(), found[0].sample_rate, found[0].bit_depth), ("FLAC", 96000, 24));
        assert!(found[0].location.is_empty(), "no address that carries the token is stored");
        let refused = check(serde_json::json!({"subsonic-response": {"status": "failed", "error": {"code": 40, "message": "x"}}}));
        assert!(refused.unwrap_err().to_string().contains("name and password"));
        assert!(check(serde_json::json!({"hello": 1})).is_err());
    }

    /// Run by hand against a server on this computer: its address, name and password
    /// come from the environment.
    #[test]
    #[ignore = "needs a music server"]
    fn a_server_takes_the_sign_in_and_its_song_decodes() {
        use rodio::Source;
        let env = |k: &str| std::env::var(k).unwrap();
        let dir = std::env::temp_dir().join(format!("rillune-subsonic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        load(&dir);
        let (url, user, password) = (env("RILLUNE_SERVER"), env("RILLUNE_SERVER_USER"), env("RILLUNE_SERVER_PASSWORD"));
        assert!(sign_in(&url, &user, "wrong").err().unwrap().to_string().contains("name and password"));
        assert!(!signed_in());
        sign_in(&url, &user, &password).unwrap();
        let t = search("tone", &Ticket::detached()).unwrap().remove(0);
        let tools = crate::provider::Tools::discover("", "");
        let ready = crate::provider::prepare(&tools, &t, &dir, false, super::super::Quality::Max, &|| false).unwrap();
        let song = rodio::Decoder::try_from(std::fs::File::open(&ready.path).unwrap()).unwrap();
        let (rate, channels) = (song.sample_rate().get(), song.channels().get());
        let heard = song.count();
        println!("{} - {}: {rate} Hz, {channels} channels, {heard} samples", t.artist, t.title);
        assert_eq!(heard as u32, rate * u32::from(channels) * t.duration as u32);
        sign_out();
        assert!(!dir.join("music-server.json").exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
