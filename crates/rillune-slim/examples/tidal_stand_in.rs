//! Performance mode with a stand-in for TIDAL: an invented listener and an invented catalogue,
//! for looking at the TIDAL pages and the Settings without an account, a client ID or a word to
//! TIDAL. Only a build that offers TIDAL shows any of it, with an ID that is made up too:
//!
//! ```powershell
//! $env:RILLUNE_TIDAL_CLIENT_ID = "TESTCLIENTID00000"
//! $env:RILLUNE_DATA_DIR = "$env:TEMP\rillune-stand-in"
//! cargo run -p rillune-slim --example tidal_stand_in
//! ```
//!
//! With `RILLUNE_SLIM_HUNT=<folder>` it checks itself and closes. Nothing leaves the computer,
//! and nothing sounds: every song here says that the whole of it needs TIDAL's authorization.

use rillune_core::model::Track;
use rillune_core::source::tidal::{self, Account, Catalogue, PlaybackResolver, ResolvedStream, Unresolved};
use rillune_core::source::{Card, Kind, Page, Quality, Shelf};
use std::path::Path;

struct StandIn;

fn song(n: usize) -> Track {
    let titles = ["Late Trains", "Paper Harbour", "Slow Lamp", "Northern Line", "Salt and Static", "The Long Way Down"];
    Track {
        id: format!("tidal:{}", 100 + n),
        source_id: format!("{}", 100 + n),
        source: tidal::SOURCE.into(),
        title: titles[n % titles.len()].into(),
        artist: "The Low Suns".into(),
        album: "Late Trains".into(),
        album_id: "tidal:album:9".into(),
        artist_id: "tidal:artist:5".into(),
        duration: 180. + 11. * n as f64,
        quality: "LOSSLESS HIRES_LOSSLESS".into(),
        location: format!("https://tidal.com/browse/track/{}", 100 + n),
        ..Track::default()
    }
}
fn songs() -> Vec<Track> {
    (0..6).map(song).collect()
}
fn card(kind: Kind, id: &str, title: &str, subtitle: &str) -> Card {
    Card { kind, id: id.into(), title: title.into(), subtitle: subtitle.into(), thumbnail: String::new(), track: None }
}
fn records() -> Vec<Card> {
    vec![card(Kind::Album, "tidal:album:9", "Late Trains", "The Low Suns · 2024"), card(Kind::Album, "tidal:album:10", "Paper Harbour", "The Low Suns · 2021")]
}

impl Catalogue for StandIn {
    fn search(&self, _: &Path, _: &str) -> anyhow::Result<Vec<Track>> {
        Ok(songs())
    }
    fn cards(&self, _: &Path, _: &str) -> anyhow::Result<Vec<Card>> {
        let mut all = vec![card(Kind::Artist, "tidal:artist:5", "The Low Suns", "Artist")];
        all.extend(records());
        all.push(card(Kind::Playlist, "tidal:playlist:evening", "Evening", "Playlist"));
        Ok(all)
    }
    fn yours(&self, _: &Path) -> anyhow::Result<Vec<Shelf>> {
        let mut cards = vec![card(Kind::Playlist, "tidal:favourites", "Favourites", "6 songs"), card(Kind::Playlist, "tidal:playlist:evening", "Evening", "Playlist")];
        cards.extend(records());
        Ok(vec![Shelf { title: "Your collection".into(), cards, more: "tidal:collection".into(), ..Shelf::default() }])
    }
    fn page(&self, _: &Path, key: &str) -> anyhow::Result<Page> {
        let shelf = |title: &str, cards| Shelf { title: title.into(), cards, more: String::new(), ..Shelf::default() };
        let page = |kind, title: &str, subtitle: &str| Page { kind, id: key.into(), title: title.into(), subtitle: subtitle.into(), tracks: songs(), ..Page::default() };
        Ok(match key.split(':').nth(1).unwrap_or_default() {
            "track" => {
                let like = songs().into_iter().skip(1).map(|t| Card { kind: Kind::Song, id: t.id.clone(), title: t.title.clone(), subtitle: t.artist.clone(), thumbnail: String::new(), track: Some(t) }).collect();
                Page { tracks: vec![song(0)], shelves: vec![shelf("From the album", records()[..1].to_vec()), shelf("Songs like this", like)], ..page(Kind::Song, "Late Trains", "The Low Suns") }
            }
            "album" => page(Kind::Album, "Late Trains", "The Low Suns"),
            "artist" => Page { shelves: vec![shelf("Albums", records())], ..page(Kind::Artist, "The Low Suns", "8,412 followers") },
            "favourites" => page(Kind::Playlist, "Favourites", "Songs you added to your collection on TIDAL"),
            "collection" => page(Kind::Playlist, "Your collection", "Your favourites, playlists and albums on TIDAL"),
            _ => page(Kind::Playlist, "Evening", ""),
        })
    }
}
impl PlaybackResolver for StandIn {
    fn resolve(&self, _: &Path, _: &str, _: Quality) -> Result<ResolvedStream, Unresolved> {
        Err(Unresolved::NeedsAuthorization)
    }
    fn whole_tracks(&self) -> bool {
        false
    }
}

fn main() -> anyhow::Result<()> {
    anyhow::ensure!(std::env::var_os("RILLUNE_DATA_DIR").is_some(), "Set RILLUNE_DATA_DIR to an empty folder: this writes an invented sign-in into it.");
    anyhow::ensure!(tidal::OFFERED, "Build it with RILLUNE_TIDAL_CLIENT_ID=TESTCLIENTID00000, or TIDAL is not in it.");
    // The invented sign-in is never shown to TIDAL: nothing listens there.
    // SAFETY: no other thread runs yet.
    unsafe {
        std::env::set_var("HTTPS_PROXY", "http://127.0.0.1:9");
        std::env::set_var("HTTP_PROXY", "http://127.0.0.1:9");
    }
    let data = rillune_core::store::data_dir();
    std::fs::create_dir_all(&data)?;
    if Account::load(&data).is_none_or(|a| a.user != "stand-in") {
        anyhow::ensure!(Account::load(&data).is_none(), "Somebody is signed in to TIDAL in this folder. Choose an empty one.");
        Account { access: "invented".into(), refresh: "invented".into(), until: i64::MAX, user: "stand-in".into(), country: "NL".into(), client: "TESTCLIENTID00000".into(), ..Account::default() }.save(&data)?;
    }
    anyhow::ensure!(tidal::use_catalogue(&StandIn) && tidal::use_resolver(&StandIn), "TIDAL was asked before the stand-in was there.");
    rillune_slim::run()
}
