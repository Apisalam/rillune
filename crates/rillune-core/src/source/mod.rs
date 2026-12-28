//! Music catalogues Rillune reads directly, without a helper program in between.
//!
//! yt-dlp stays the fallback for every YouTube and SoundCloud call (see
//! `provider.rs`), but the catalogue itself — search, Home, artists, records,
//! radio and the address of the audio — comes from the service's own API, which
//! answers in a fraction of a second rather than the two or three a helper process
//! needs just to start.

pub mod archive;
pub mod http;
pub mod soundcloud;
pub mod spotify;
pub mod subsonic;
pub mod tidal;
pub mod tidal_kept;
pub mod ytm;

use crate::model::Track;
use serde::{Deserialize, Serialize};

/// What a card on a shelf opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Song,
    Video,
    Album,
    Single,
    Artist,
    Playlist,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Song => "Song",
            Kind::Video => "Video",
            Kind::Album => "Album",
            Kind::Single => "Single",
            Kind::Artist => "Artist",
            Kind::Playlist => "Playlist",
        }
    }
    /// Whether pressing the card plays something rather than opening a page.
    pub fn plays(self) -> bool {
        matches!(self, Kind::Song | Kind::Video)
    }
}

/// One tile on a shelf or one row of a search result that is not a song: an
/// artist, a record or a playlist. A song carries its `Track` so it can be played
/// straight from the card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub kind: Kind,
    /// A browse id (`UC…`, `MPRE…`, `VL…`) or, for a song, the video id.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail: String,
    pub track: Option<Track>,
}

/// Where the rest of a list is: a page of its own (`id`, with the `params` it is asked for
/// with), or the `token` of the part that follows. Empty when all of it is there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct More {
    pub id: String,
    pub params: String,
    pub token: String,
}
impl More {
    pub fn is_empty(&self) -> bool {
        self.id.is_empty() && self.token.is_empty()
    }
}

/// The next part of a list, as `ytm::rest` brings it, and where the part after it is.
/// The first part from a page of its own holds what was shown already too: whoever adds it
/// leaves out what is there (by `Track::id` and `Card::id`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rest {
    pub tracks: Vec<Track>,
    pub cards: Vec<Card>,
    pub more: More,
}

/// A titled row of cards, the way Home and an artist page are laid out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub title: String,
    pub cards: Vec<Card>,
    /// A browse id that lists the whole shelf, when the service offers one.
    pub more: String,
    /// The rest of the shelf, for `ytm::rest`.
    pub rest: More,
}

/// An artist, a record or a playlist, opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// The artist of a record, or the owner of a playlist.
    pub subtitle: String,
    /// "Album • 2019 • 12 songs", or an artist's audience.
    pub detail: String,
    pub description: String,
    pub thumbnail: String,
    pub tracks: Vec<Track>,
    /// The rest of the songs, for `ytm::rest`: an artist's page begins with five.
    pub rest: More,
    pub shelves: Vec<Shelf>,
    /// How many of its songs were left out, because the service does not play them here.
    pub gone: usize,
}

/// What a search found: songs to list, and the artists, records and playlists it
/// matched, which the search chips show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub tracks: Vec<Track>,
    pub cards: Vec<Card>,
}

/// The search chips, in the order Riff draws them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Songs,
    Videos,
    Albums,
    Artists,
    Playlists,
}
impl Filter {
    pub fn from_chip(chip: &str) -> Self {
        match chip {
            "Songs" => Filter::Songs,
            "Videos" => Filter::Videos,
            "Albums" => Filter::Albums,
            "Artists" => Filter::Artists,
            "Playlists" => Filter::Playlists,
            _ => Filter::All,
        }
    }
}

/// How much of the network a stream may use. Riff's Low / Medium / High / Max.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    Low,
    #[default]
    Medium,
    High,
    Max,
}
impl Quality {
    pub fn from_setting(value: &str) -> Self {
        match value {
            "Low" => Quality::Low,
            "High" => Quality::High,
            "Max" => Quality::Max,
            _ => Quality::Medium,
        }
    }
}

/// An address the audio can be read from, as the service handed it over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub url: String,
    /// The `User-Agent` the address is bound to. Google ties a media address to
    /// the client that asked for it, and refuses a different one.
    pub agent: String,
    /// `audio/mp4; codecs="mp4a.40.2"` and so on.
    pub mime: String,
    pub bitrate: u32,
    pub sample_rate: u32,
    /// The whole file's length, when the service said.
    pub length: u64,
    /// Seconds since the Unix epoch after which the address stops working.
    pub expires: u64,
    pub loudness_db: Option<f32>,
}
impl Stream {
    /// A codec symphonia decodes natively. Anything else goes through FFmpeg.
    pub fn native(&self) -> bool {
        let m = self.mime.to_ascii_lowercase();
        m.contains("mp4a.40.2") || m.contains("flac") || m.contains("audio/mpeg")
    }
    pub fn codec(&self) -> String {
        let m = self.mime.to_ascii_lowercase();
        if m.contains("opus") {
            "OPUS"
        } else if m.contains("flac") {
            "FLAC"
        } else if m.contains("mp4a") {
            "AAC"
        } else if m.contains("mpeg") {
            "MP3"
        } else {
            "AUDIO"
        }
        .into()
    }
}

/// An address a provider hands over for FFmpeg to play: plain audio, over http or https.
/// It may carry a sign-in, so it is never saved and never printed.
#[derive(Clone, Default, PartialEq)]
pub struct RemoteStream {
    pub url: String,
    /// Sent with every request, in this order.
    pub headers: Vec<(String, String)>,
    pub agent: String,
    /// Samples a second, when the provider knows. It saves a conversion.
    pub sample_rate: u32,
    /// Seconds since the Unix epoch after which the address stops working; 0 for never.
    pub expires: u64,
    /// Whether the server can start in the middle. Found out by `check`.
    pub seekable: bool,
}
impl std::fmt::Debug for RemoteStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RemoteStream(…)")
    }
}
impl RemoteStream {
    /// Whether the address is one Rillune plays at all.
    pub fn sound(&self) -> anyhow::Result<()> {
        let url = url::Url::parse(&self.url).map_err(|_| anyhow::anyhow!("The source gave an address that is not one."))?;
        anyhow::ensure!(
            matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
            "The source gave an address that is not on the web."
        );
        let plain = |s: &str| !s.chars().any(|c| c.is_control());
        anyhow::ensure!(
            plain(&self.agent) && self.headers.iter().all(|(k, v)| plain(k) && plain(v) && !k.trim().is_empty() && !k.contains(':')),
            "The source gave a header that cannot be sent."
        );
        Ok(())
    }
    /// Ask for its first byte: whether it answers, where it really is, and whether it
    /// can start in the middle.
    pub fn check(mut self) -> anyhow::Result<Self> {
        self.sound()?;
        let mut ask = http::media()
            .get(&self.url)
            .header("Range", "bytes=0-0")
            .header("User-Agent", if self.agent.is_empty() { "Rillune" } else { &self.agent });
        for (k, v) in &self.headers {
            ask = ask.header(k, v);
        }
        let answer = ask.send().and_then(|r| r.error_for_status()).map_err(|e| anyhow::anyhow!(http::explain(&e.without_url())))?;
        self.seekable = answer.status().as_u16() == 206;
        // FFmpeg would send the headers on to wherever it is sent. They are for the
        // server they were given for, so it is told the last address, and not them.
        let asked = url::Url::parse(&self.url)?;
        if answer.url().host_str() != asked.host_str() {
            self.headers.clear();
        }
        self.url = answer.url().to_string();
        Ok(self)
    }
    pub fn expired(&self) -> bool {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.expires > 0 && now + 10 >= self.expires
    }
}

/// Collapses whitespace and lowercases, so two spellings of one name compare equal.
pub fn norm(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
