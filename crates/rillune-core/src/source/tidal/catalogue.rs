//! What there is on TIDAL, as Rillune's own songs, cards and pages: search, the listener's
//! collection, artists, records, playlists and songs. Nothing here plays anything.

use super::api::ask;
use super::auth::Account;
use super::resolve::learn_access;
use super::{SOURCE, auth};
use crate::model::Track;
use crate::source::{Card, Page, Shelf};
use anyhow::{Result, bail};
use serde_json::Value;
use std::path::Path;

/// The catalogue as the windows, the phone, mixes and search know it. `data` is the folder the
/// listener's sign-in is kept in; it is renewed on the way when it has to be.
pub trait Catalogue: Send + Sync {
    /// Songs for a search.
    fn search(&self, data: &Path, query: &str) -> Result<Vec<Track>>;
    /// The artists, records and playlists for a search.
    fn cards(&self, data: &Path, query: &str) -> Result<Vec<Card>>;
    /// The listener's own collection, as shelves for Home.
    fn yours(&self, data: &Path) -> Result<Vec<Shelf>>;
    /// A page: `tidal:collection`, `tidal:favourites`, or `tidal:` and `playlist`, `album`,
    /// `artist` or `track` with an id.
    fn page(&self, data: &Path, key: &str) -> Result<Page>;
}

/// TIDAL's official interface.
struct Official;
impl Catalogue for Official {
    fn search(&self, data: &Path, query: &str) -> Result<Vec<Track>> {
        search(&auth::fresh(data)?, query)
    }
    fn cards(&self, data: &Path, query: &str) -> Result<Vec<Card>> {
        search_cards(&auth::fresh(data)?, query)
    }
    fn yours(&self, data: &Path) -> Result<Vec<Shelf>> {
        Ok(yours(&auth::fresh(data)?))
    }
    fn page(&self, data: &Path, key: &str) -> Result<Page> {
        page(&auth::fresh(data)?, key)
    }
}

static CATALOGUE: std::sync::OnceLock<&'static dyn Catalogue> = std::sync::OnceLock::new();

/// The catalogue in use.
pub fn catalogue() -> &'static dyn Catalogue {
    *CATALOGUE.get_or_init(|| &Official)
}

/// Puts another one in, before the first is asked anything: a stand-in, for looking at the
/// windows without TIDAL. False when one is in use already.
pub fn use_catalogue(c: &'static dyn Catalogue) -> bool {
    CATALOGUE.set(c).is_ok()
}

/// One question to the catalogue, for this account.
fn get(account: &Account, path: &str, query: &[(&str, &str)]) -> Result<Value> {
    ask(account, path, query, true)
}

/// "PT3M45S" as seconds.
pub fn seconds(iso: &str) -> f64 {
    let rest = iso.trim_start_matches("PT");
    let (mut total, mut number) = (0., String::new());
    for c in rest.chars() {
        match c {
            'H' => total += number.parse::<f64>().unwrap_or(0.) * 3600.,
            'M' => total += number.parse::<f64>().unwrap_or(0.) * 60.,
            'S' => total += number.parse::<f64>().unwrap_or(0.),
            _ => {
                number.push(c);
                continue;
            }
        }
        number.clear();
    }
    crate::outside::seconds(total)
}

/// The songs in a JSON:API answer, with their artists, record and cover from `included`.
fn ids(r: &Value) -> Vec<String> {
    r["data"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// The picture of an album or a playlist, the one nearest 640 pixels: sharp in a panel,
/// not more than it needs.
fn artwork(included: &[Value], item: &Value) -> String {
    picture(included, item, "coverArt")
}
/// The picture an item has under a relationship (`coverArt`, or `profileArt` for an artist).
fn picture(included: &[Value], item: &Value, relation: &str) -> String {
    ids(&item["relationships"][relation])
        .first()
        .and_then(|a| included.iter().find(|i| i["type"] == "artworks" && i["id"] == a.as_str()))
        .and_then(|art| {
            let files = art["attributes"]["files"].as_array()?;
            files.iter().min_by_key(|f| (f["meta"]["width"].as_i64().unwrap_or(0) - 640).abs()).and_then(|f| f["href"].as_str().map(str::to_owned))
        })
        .unwrap_or_default()
}

/// The names of an item's artists, as one line.
fn artists_of(included: &[Value], item: &Value) -> String {
    ids(&item["relationships"]["artists"])
        .iter()
        .filter_map(|x| included.iter().find(|i| i["type"] == "artists" && i["id"] == x.as_str()))
        .filter_map(|x| x["attributes"]["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The same names, each with their page, when there is more than one.
fn credits(included: &[Value], item: &Value) -> Vec<crate::model::Credit> {
    let list: Vec<crate::model::Credit> = ids(&item["relationships"]["artists"])
        .iter()
        .filter_map(|x| included.iter().find(|i| i["type"] == "artists" && i["id"] == x.as_str()))
        .filter_map(|x| Some(crate::model::Credit { name: x["attributes"]["name"].as_str()?.to_owned(), id: format!("tidal:artist:{}", x["id"].as_str()?) }))
        .collect();
    if list.len() > 1 { list } else { Vec::new() }
}

pub fn tracks_of(v: &Value) -> Vec<Track> {
    let included = v["included"].as_array().cloned().unwrap_or_default();
    let find = |kind: &str, id: &str| included.iter().find(|i| i["type"] == kind && i["id"] == id).cloned();
    let cover = |album: &Value| artwork(&included, album);
    included
        .iter()
        .filter(|i| i["type"] == "tracks")
        .map(|t| {
            let id = t["id"].as_str().unwrap_or_default();
            let a = &t["attributes"];
            let album = ids(&t["relationships"]["albums"]).first().and_then(|x| find("albums", x));
            Track {
                id: format!("tidal:{id}"),
                source_id: id.to_owned(),
                title: a["title"].as_str().unwrap_or_default().to_owned(),
                artist: artists_of(&included, t),
                album: album.as_ref().and_then(|x| x["attributes"]["title"].as_str()).unwrap_or_default().to_owned(),
                // Pages of TIDAL's own, so that the record and the artist open on TIDAL.
                album_id: album.as_ref().and_then(|x| x["id"].as_str()).map(|x| format!("tidal:album:{x}")).unwrap_or_default(),
                artist_id: ids(&t["relationships"]["artists"]).first().map(|x| format!("tidal:artist:{x}")).unwrap_or_default(),
                credits: credits(&included, t),
                duration: seconds(a["duration"].as_str().unwrap_or_default()),
                isrc: a["isrc"].as_str().unwrap_or_default().to_owned(),
                explicit: a["explicit"].as_bool().unwrap_or(false),
                quality: a["mediaTags"].as_array().map(|m| m.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
                thumbnail: album.as_ref().map(cover).unwrap_or_default(),
                source: SOURCE.into(),
                location: format!("https://tidal.com/browse/track/{id}"),
                ..Track::default()
            }
        })
        .filter(|t| !t.title.is_empty())
        .collect()
}

/// An answer's songs in the order of its `data`, as a collection or a playlist lists them: one
/// that is listed twice is there twice, however often what is included has it.
pub fn tracks_in_order(v: &Value) -> Vec<Track> {
    let found = tracks_of(v);
    let Some(order) = v["data"].as_array() else { return found };
    let by_id: std::collections::HashMap<&str, &Track> = found.iter().map(|t| (t.source_id.as_str(), t)).collect();
    // A playlist holds videos too, whose ids are counted apart from the songs'.
    let songs = order.iter().filter(|d| d["type"].as_str().is_none_or(|kind| kind == "tracks"));
    songs.filter_map(|d| by_id.get(d["id"].as_str()?).map(|t| (*t).clone())).collect()
}

/// A list of TIDAL's with every page of it, up to `most` entries: TIDAL gives twenty at a time.
fn pages(account: &Account, path: &str, include: &str, most: usize) -> Result<Value> {
    more(account, get(account, path, &[("include", include)])?, include, most, false)
}
/// The same for the songs of a page that is opened, which come whole or not at all: a playlist
/// is never shown with songs missing and not a word about it.
fn every(account: &Account, path: &str) -> Result<Value> {
    more(account, get(account, path, &[("include", SONGS)])?, SONGS, 1000, true)
}

/// The pages that follow an answer's first, up to `most` entries. A page that does not come
/// leaves what came before it, as a search or a shelf cut short is better than none; with
/// `whole` it is what went wrong instead.
fn more(account: &Account, mut v: Value, include: &str, most: usize, whole: bool) -> Result<Value> {
    let mut asked = std::collections::HashSet::new();
    while let Some(next) = v["links"]["next"].as_str().map(str::to_owned) {
        // The same page again would never end.
        if v["data"].as_array().map_or(0, Vec::len) >= most || !asked.insert(next.clone()) {
            break;
        }
        // The address of a next page does not always say what else to bring with it.
        let include = if next.contains("include=") { "" } else { include };
        let page = match get(account, &next, &[("include", include)]) {
            Ok(page) => page,
            Err(e) if whole => return Err(e),
            Err(_) => break,
        };
        for key in ["data", "included"] {
            if let Some(new) = page[key].as_array() {
                match v[key].as_array_mut() {
                    Some(all) => all.extend(new.iter().cloned()),
                    None => v[key] = new.clone().into(),
                }
            }
        }
        v["links"] = page["links"].clone();
    }
    Ok(v)
}

/// One kind of what a search found, in TIDAL's own order and with the pages that follow: the
/// list the answer names under `relation`, as if it had been asked for by itself.
fn found(account: &Account, answer: &Value, relation: &str, include: &str, most: usize) -> Result<Value> {
    // The answer is one result, given as a list of one.
    let result = if answer["data"].is_array() { &answer["data"][0] } else { &answer["data"] };
    let first = &result["relationships"][relation];
    let list = serde_json::json!({"data": first["data"], "links": first["links"], "included": answer["included"]});
    more(account, list, include, most, false)
}

/// What comes with songs: who they are by, the record they are on, and its cover.
const TRACKS: &str = "tracks,tracks.artists,tracks.albums,tracks.albums.coverArt";
const SONGS: &str = "items,items.artists,items.albums,items.albums.coverArt";

/// The most playlists, and the most albums, of the listener's that are shown.
const SHELF: usize = 100;

/// The cards of the listener's playlists or albums on TIDAL, in TIDAL's own order.
fn listed(account: &Account, path: &str, include: &str, kind: crate::source::Kind, kind_name: &str) -> Vec<Card> {
    let Ok(v) = pages(account, path, include, SHELF) else { return Vec::new() };
    let included = v["included"].as_array().cloned().unwrap_or_default();
    cards(&included, &ids(&v), kind, kind_name)
}

/// Cards of TIDAL's albums, playlists or artists, in the order given, each once: a record
/// TIDAL has in several versions under one title is shown once, the first.
fn cards(included: &[Value], order: &[String], kind: crate::source::Kind, kind_name: &str) -> Vec<Card> {
    use crate::source::Kind;
    let mut seen = std::collections::HashSet::new();
    order
        .iter()
        .filter_map(|id| included.iter().find(|i| i["type"] == kind_name && i["id"] == id.as_str()))
        .map(|item| {
            let a = &item["attributes"];
            let id = item["id"].as_str().unwrap_or_default();
            let by = artists_of(included, item);
            let (thumbnail, subtitle) = match kind {
                Kind::Artist => (picture(included, item, "profileArt"), "Artist".to_owned()),
                Kind::Playlist => (artwork(included, item), if by.is_empty() { "Playlist".into() } else { by }),
                _ => {
                    let year = a["releaseDate"].as_str().and_then(|d| d.get(..4)).unwrap_or_default();
                    let line = [by.as_str(), year].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                    (artwork(included, item), line)
                }
            };
            Card {
                kind,
                id: format!("tidal:{}:{id}", kind.label().to_lowercase()),
                title: a["title"].as_str().or(a["name"].as_str()).unwrap_or_default().trim().to_owned(),
                subtitle,
                thumbnail,
                track: None,
            }
        })
        .filter(|c| !c.title.is_empty() && seen.insert((c.title.to_lowercase(), c.subtitle.to_lowercase())))
        .collect()
}

/// How many follow an artist on TIDAL, in words: "8,412 followers", "1.2M followers".
pub(super) fn followers(n: u64) -> String {
    match n {
        0 => String::new(),
        1 => "1 follower".into(),
        n if n >= 1_000_000 => format!("{:.1}M followers", n as f64 / 1e6).replace(".0M", "M"),
        n if n >= 10_000 => format!("{}K followers", n / 1000),
        n => format!("{},{:03} followers", n / 1000, n % 1000).trim_start_matches("0,").to_owned(),
    }
}

/// The most of each kind a search shows as cards.
const CARDS: usize = 12;

/// The artists, records and playlists TIDAL finds for a search.
pub fn search_cards(account: &Account, query: &str) -> Result<Vec<Card>> {
    use crate::source::Kind;
    let v = get(
        account,
        "/searchResults",
        &[("filter[query]", query), ("include", "artists,artists.profileArt,albums,albums.artists,albums.coverArt,playlists,playlists.coverArt")],
    )?;
    let mut all = Vec::new();
    for (relation, kind, include) in [
        ("artists", Kind::Artist, "artists,artists.profileArt"),
        ("albums", Kind::Album, "albums,albums.artists,albums.coverArt"),
        ("playlists", Kind::Playlist, "playlists,playlists.coverArt"),
    ] {
        let list = found(account, &v, relation, include, CARDS)?;
        let included = list["included"].as_array().cloned().unwrap_or_default();
        let order: Vec<_> = ids(&list).into_iter().take(CARDS).collect();
        all.extend(cards(&included, &order, kind, relation));
    }
    Ok(all)
}

fn playlists(account: &Account) -> Vec<Card> {
    listed(account, "/userCollectionPlaylists/me/relationships/items", "items,items.coverArt", crate::source::Kind::Playlist, "playlists")
}

fn albums(account: &Account) -> Vec<Card> {
    listed(account, "/userCollectionAlbums/me/relationships/items", "items,items.artists,items.coverArt", crate::source::Kind::Album, "albums")
}

/// The most favourites counted for the card: past it, the card says "100+ songs".
const COUNTED: usize = 100;

/// "40 songs", or "40+ songs" when there are more than were counted.
pub(super) fn favourites_count(n: usize, more: bool) -> String {
    match n {
        1 if !more => "1 song".into(),
        _ if more => format!("{n}+ songs"),
        _ => format!("{n} songs"),
    }
}

/// The listener's own TIDAL, as one row: Favourites first, as one card, then their
/// playlists and albums. Nothing at all when they have none.
pub fn yours(account: &Account) -> Vec<Shelf> {
    use crate::source::Kind;
    let mut cards = Vec::new();
    // Only the songs' ids, to count them: the songs themselves come when it is opened.
    if let Ok(v) = pages(account, "/userCollectionTracks/me/relationships/items", "", COUNTED) {
        let songs = ids(&v);
        if let Some(first) = songs.first() {
            learn_access(account, first);
            // A page still to come: past the most that are counted, or one that did not come.
            let more = songs.len() > COUNTED || v["links"]["next"].is_string();
            cards.push(Card { kind: Kind::Playlist, id: "tidal:favourites".into(), title: "Favourites".into(), subtitle: favourites_count(songs.len().min(COUNTED), more), thumbnail: String::new(), track: None });
        }
    }
    cards.extend(playlists(account));
    cards.extend(albums(account));
    if cards.is_empty() {
        return Vec::new();
    }
    vec![Shelf { title: "Your collection".into(), cards, more: "tidal:collection".into(), ..Shelf::default() }]
}

/// A page of TIDAL's, opened: `tidal:collection`, `tidal:favourites`, `tidal:playlist:<id>`,
/// `tidal:album:<id>`, `tidal:artist:<id>` or `tidal:track:<id>`.
pub fn page(account: &Account, key: &str) -> Result<Page> {
    use crate::source::Kind;
    let mut parts = key.splitn(3, ':').skip(1);
    let (what, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    // An id goes into the address as it is: only what an id is made of.
    anyhow::ensure!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "TIDAL does not have that here.");
    let mut p = Page { id: key.to_owned(), ..Page::default() };
    match what {
        "favourites" => {
            p.kind = Kind::Playlist;
            p.title = "Favourites".into();
            p.subtitle = "Songs you added to your collection on TIDAL".into();
            p.tracks = tracks_in_order(&every(account, "/userCollectionTracks/me/relationships/items")?);
        }
        // Everything of theirs on one page: the songs, and their playlists and albums below.
        "collection" => {
            p.kind = Kind::Playlist;
            p.title = "Your collection".into();
            p.subtitle = "Your favourites, playlists and albums on TIDAL".into();
            p.tracks = tracks_in_order(&every(account, "/userCollectionTracks/me/relationships/items")?);
            for (title, cards) in [("Playlists", playlists(account)), ("Albums", albums(account))] {
                if !cards.is_empty() {
                    p.shelves.push(Shelf { title: title.into(), cards, more: String::new(), ..Shelf::default() });
                }
            }
        }
        // An artist as TIDAL has them: their most played songs, their records, and who is like them.
        "artist" => {
            let head = get(account, &format!("/artists/{id}"), &[("include", "profileArt")])?;
            let included = head["included"].as_array().cloned().unwrap_or_default();
            p.kind = Kind::Artist;
            p.title = head["data"]["attributes"]["name"].as_str().unwrap_or_default().trim().to_owned();
            p.subtitle = followers(head["data"]["attributes"]["numberOfFollowers"].as_u64().unwrap_or(0));
            p.thumbnail = picture(&included, &head["data"], "profileArt");
            let songs = get(account, &format!("/artists/{id}/relationships/tracks"), &[("collapseBy", "FINGERPRINT"), ("include", TRACKS)])?;
            p.tracks = tracks_in_order(&more(account, songs, TRACKS, 50, false)?);
            for (title, relation, kind, kind_name, include) in [
                ("Albums", "albums", Kind::Album, "albums", "albums,albums.coverArt,albums.artists"),
                ("Fans also like", "similarArtists", Kind::Artist, "artists", "similarArtists,similarArtists.profileArt"),
            ] {
                let Ok(v) = pages(account, &format!("/artists/{id}/relationships/{relation}"), include, 60) else { continue };
                let included = v["included"].as_array().cloned().unwrap_or_default();
                let cards = cards(&included, &ids(&v), kind, kind_name);
                if !cards.is_empty() {
                    p.shelves.push(Shelf { title: title.into(), cards, more: String::new(), ..Shelf::default() });
                }
            }
        }
        "playlist" | "album" => {
            let plural = if what == "album" { "albums" } else { "playlists" };
            let head = get(account, &format!("/{plural}/{id}"), &[("include", if what == "album" { "coverArt,artists" } else { "coverArt" })])?;
            let included = head["included"].as_array().cloned().unwrap_or_default();
            let a = &head["data"]["attributes"];
            p.kind = if what == "album" { Kind::Album } else { Kind::Playlist };
            p.title = a["title"].as_str().or(a["name"].as_str()).unwrap_or_default().trim().to_owned();
            p.subtitle = if what == "album" { artists_of(&included, &head["data"]) } else { a["description"].as_str().unwrap_or_default().to_owned() };
            p.detail = a["releaseDate"].as_str().unwrap_or_default().to_owned();
            p.thumbnail = artwork(&included, &head["data"]);
            p.tracks = tracks_in_order(&every(account, &format!("/{plural}/{id}/relationships/items"))?);
        }
        // One song: itself, the record it is on, and songs like it.
        "track" if !id.is_empty() => {
            let v = get(account, &format!("/tracks/{id}"), &[("include", "artists,albums,albums.artists,albums.coverArt")])?;
            let included = v["included"].as_array().cloned().unwrap_or_default();
            let with: Vec<_> = std::iter::once(&v["data"]).chain(&included).collect();
            let own = serde_json::json!({"data": [v["data"]], "included": with});
            let song = tracks_in_order(&own).into_iter().next().ok_or_else(|| anyhow::anyhow!("TIDAL does not have that here."))?;
            p.kind = Kind::Song;
            (p.title, p.subtitle, p.thumbnail) = (song.title.clone(), song.artist.clone(), song.thumbnail.clone());
            p.tracks = vec![song];
            let record = cards(&included, &ids(&v["data"]["relationships"]["albums"]), Kind::Album, "albums");
            if !record.is_empty() {
                p.shelves.push(Shelf { title: "From the album".into(), cards: record, more: String::new(), ..Shelf::default() });
            }
            // A song TIDAL knows nothing like is still a song.
            let like = "similarTracks,similarTracks.artists,similarTracks.albums,similarTracks.albums.coverArt";
            if let Ok(v) = get(account, &format!("/tracks/{id}/relationships/similarTracks"), &[("include", like)]) {
                let songs: Vec<_> = tracks_in_order(&v).into_iter().map(|t| Card { kind: Kind::Song, id: t.id.clone(), title: t.title.clone(), subtitle: t.artist.clone(), thumbnail: t.thumbnail.clone(), track: Some(t) }).collect();
                if !songs.is_empty() {
                    p.shelves.push(Shelf { title: "Songs like this".into(), cards: songs, more: String::new(), ..Shelf::default() });
                }
            }
        }
        _ => bail!("TIDAL does not have that here."),
    }
    Ok(p)
}

/// The most songs a search brings: TIDAL gives twenty at a time.
const FOUND: usize = 60;

/// Songs for a search, as the listener's own TIDAL finds them, best first.
pub fn search(account: &Account, query: &str) -> Result<Vec<Track>> {
    let v = get(account, "/searchResults", &[("filter[query]", query), ("include", TRACKS)])?;
    Ok(tracks_in_order(&found(account, &v, "tracks", TRACKS, FOUND)?))
}

#[cfg(test)]
mod tests {
    use super::super::api::fake::{self, Tidal};
    use super::*;
    use crate::source::Kind;
    use serde_json::json;

    fn listener() -> Account {
        Account { access: "a".into(), refresh: "r".into(), country: "NL".into(), until: i64::MAX, ..Account::default() }
    }
    fn song(n: usize) -> Value {
        json!({"type": "tracks", "id": n.to_string(), "attributes": {"title": format!("Song {n}"), "duration": "PT3M"},
               "relationships": {"artists": {"data": [{"type": "artists", "id": "5"}]}, "albums": {"data": [{"type": "albums", "id": "9"}]}}})
    }
    fn with() -> [Value; 3] {
        [
            json!({"type": "artists", "id": "5", "attributes": {"name": "The Low Suns"}}),
            json!({"type": "albums", "id": "9", "attributes": {"title": "Late Trains", "releaseDate": "2024-05-01"}, "relationships": {"artists": {"data": [{"type": "artists", "id": "5"}]}, "coverArt": {"data": [{"type": "artworks", "id": "c"}]}}}),
            json!({"type": "artworks", "id": "c", "attributes": {"files": [{"href": "https://resources.tidal.com/c.jpg", "meta": {"width": 640}}]}}),
        ]
    }
    fn refs(range: std::ops::Range<usize>) -> Vec<Value> {
        range.map(|n| json!({"type": "tracks", "id": n.to_string()})).collect()
    }
    /// Songs `range` as one page of a list, with what comes with them.
    fn list(range: std::ops::Range<usize>, next: Option<&str>) -> Value {
        // As TIDAL may: what is included is in an order of its own.
        let included: Vec<Value> = range.clone().rev().map(song).chain(with()).collect();
        json!({"data": refs(range), "included": included, "links": {"next": next}})
    }
    fn titles(songs: &[Track]) -> Vec<String> {
        songs.iter().map(|t| t.title.clone()).collect()
    }

    /// A search brings every page of its songs, in TIDAL's order, asking each next page for
    /// the artists and covers too.
    #[test]
    fn a_search_goes_on_past_its_first_page() {
        let tidal = Tidal::new(|asked, _| {
            fake::json(200, if asked.starts_with("GET /searchResults?") {
                let first = list(1..4, None);
                json!({"data": [{"type": "searchResults", "id": "q", "relationships": {"tracks": {"data": first["data"], "links": {"next": "/searchResults/q/relationships/tracks?page%5Bcursor%5D=two"}}}}], "included": first["included"]})
            } else {
                list(4..6, None)
            })
        });
        let songs = search(&listener(), "low suns").unwrap();
        assert_eq!(titles(&songs), ["Song 1", "Song 2", "Song 3", "Song 4", "Song 5"]);
        assert!(songs.iter().all(|t| t.artist == "The Low Suns" && t.thumbnail == "https://resources.tidal.com/c.jpg"));
        let asked = tidal.asked();
        assert_eq!(asked.len(), 2);
        let next = asked[1].lines().next().unwrap().to_owned();
        assert!(next.contains("cursor%5D=two") && next.contains("include=tracks%2Ctracks.artists"), "{next}");
    }

    /// A list ends where TIDAL says it does, at the most that is shown, when a page does not
    /// come, or when the same page comes round again; and never follows an address elsewhere.
    #[test]
    fn paging_always_ends() {
        let endless = Tidal::new(|_, n| fake::json(200, list(n * 20..(n + 1) * 20, Some(&format!("/more?page={n}")))));
        assert_eq!(titles(&tracks_in_order(&pages(&listener(), "/list", "items", 50).unwrap())).len(), 60);
        assert_eq!(endless.asked().len(), 3);
        drop(endless);
        let round = Tidal::new(|_, _| fake::json(200, list(1..3, Some("/list?page=same"))));
        pages(&listener(), "/list", "items", 1000).unwrap();
        assert_eq!(round.asked().len(), 2);
        drop(round);
        let broken = Tidal::new(|_, n| if n == 0 { fake::json(200, list(1..3, Some("/more"))) } else { fake::json(500, json!({})) });
        assert_eq!(tracks_in_order(&pages(&listener(), "/list", "items", 1000).unwrap()).len(), 2);
        assert_eq!(broken.asked().len(), 2);
        drop(broken);
        let elsewhere = Tidal::new(|_, _| fake::json(200, list(1..3, Some("https://example.com/steal"))));
        assert_eq!(tracks_in_order(&pages(&listener(), "/list", "items", 1000).unwrap()).len(), 2);
        assert_eq!(elsewhere.asked().len(), 1, "the token goes to TIDAL's interface and nowhere else");
    }

    /// A song that is in a playlist twice is in it twice, each time at its place, also when the
    /// two are on different pages.
    #[test]
    fn a_song_that_is_in_a_playlist_twice_is_shown_twice() {
        let page = |order: &[usize], next: Option<&str>| {
            let mut seen = std::collections::BTreeSet::new();
            let included: Vec<Value> = order.iter().filter(|n| seen.insert(**n)).map(|n| song(*n)).chain(with()).collect();
            json!({"data": order.iter().map(|n| json!({"type": "tracks", "id": n.to_string()})).collect::<Vec<_>>(), "included": included, "links": {"next": next}})
        };
        let _tidal = Tidal::new(move |asked, _| {
            fake::json(200, if asked.starts_with("GET /more") {
                page(&[3, 1], None)
            } else if asked.contains("/relationships/items") {
                page(&[1, 2, 1], Some("/more"))
            } else {
                json!({"data": {"id": "p1", "attributes": {"name": "Evening"}}})
            })
        });
        assert_eq!(titles(&super::page(&listener(), "tidal:playlist:p1").unwrap().tracks), ["Song 1", "Song 2", "Song 1", "Song 3", "Song 1"]);
    }

    /// The favourites' card never says fewer songs than there are: when counting them breaks
    /// off, it says that there are more.
    #[test]
    fn favourites_that_could_not_all_be_counted_say_there_are_more() {
        let _tidal = Tidal::new(|asked, _| {
            if asked.starts_with("GET /userCollectionTracks") {
                fake::json(200, list(1..21, Some("/more")))
            } else {
                fake::json(500, json!({}))
            }
        });
        assert_eq!(yours(&listener())[0].cards[0].subtitle, "20+ songs");
    }

    /// A playlist, a record or the favourites open whole or say that they did not: never with
    /// songs missing and not a word about it.
    #[test]
    fn a_page_that_did_not_come_whole_says_so() {
        for key in ["tidal:playlist:p1", "tidal:album:9", "tidal:favourites", "tidal:collection"] {
            let _tidal = Tidal::new(|asked, _| {
                if asked.starts_with("GET /more") {
                    fake::json(500, json!({}))
                } else if asked.contains("/relationships/items") {
                    fake::json(200, list(1..3, Some("/more")))
                } else {
                    fake::json(200, json!({"data": {"id": "9", "attributes": {"title": "Late Trains"}}}))
                }
            });
            let said = page(&listener(), key).map(|p| p.tracks.len()).map_err(|e| e.to_string());
            assert_eq!(said, Err("TIDAL is having trouble just now. Try again in a moment.".to_owned()), "{key}");
        }
    }

    #[test]
    fn an_album_page_has_its_songs_and_its_cover() {
        let _tidal = Tidal::new(|asked, _| {
            fake::json(200, if asked.starts_with("GET /albums/9/relationships/items") { list(1..3, None) } else {
                let [artist, album, art] = with();
                json!({"data": album, "included": [artist, art]})
            })
        });
        let p = page(&listener(), "tidal:album:9").unwrap();
        assert_eq!((p.kind, p.title.as_str(), p.subtitle.as_str(), p.thumbnail.as_str()), (Kind::Album, "Late Trains", "The Low Suns", "https://resources.tidal.com/c.jpg"));
        assert_eq!(titles(&p.tracks), ["Song 1", "Song 2"]);
    }

    /// A song's own page: the song, the record it is on, and songs like it; without the last
    /// when TIDAL knows none.
    #[test]
    fn a_track_page_has_the_song_its_record_and_songs_like_it() {
        let tidal = |likes: bool| {
            Tidal::new(move |asked, _| match asked {
                a if a.starts_with("GET /tracks/1/relationships/similarTracks") => if likes { fake::json(200, list(2..4, None)) } else { fake::json(404, json!({})) },
                a if a.starts_with("GET /tracks/1?") => fake::json(200, json!({"data": song(1), "included": with()})),
                _ => fake::json(404, json!({})),
            })
        };
        let t = tidal(true);
        let p = page(&listener(), "tidal:track:1").unwrap();
        assert_eq!((p.kind, p.title.as_str(), p.subtitle.as_str()), (Kind::Song, "Song 1", "The Low Suns"));
        assert_eq!(p.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["tidal:1"]);
        assert_eq!(p.shelves.iter().map(|s| (s.title.as_str(), s.cards.len())).collect::<Vec<_>>(), [("From the album", 1), ("Songs like this", 2)]);
        assert_eq!(p.shelves[0].cards[0].id, "tidal:album:9");
        assert!(p.shelves[1].cards.iter().all(|c| c.track.is_some()), "they play when pressed");
        drop(t);
        let _t = tidal(false);
        assert_eq!(page(&listener(), "tidal:track:1").unwrap().shelves.len(), 1);
        assert!(page(&listener(), "tidal:track:404").is_err());
        for odd in ["tidal:track:", "tidal:album:9/../../users/me", "tidal:nothing:1"] {
            assert!(page(&listener(), odd).is_err(), "{odd}");
        }
    }
}
