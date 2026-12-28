//! Who a song is by, as its row shows it: every name leads to that artist's page.

use crate::{App, AppWindow, ArtistLink, Lists, Tile, named, shared};
use rillune_core::model::{Credit, Track};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// What `ArtistLinks` draws for a song.
#[derive(Clone, Default)]
pub(crate) struct Names {
    /// The names as one line.
    pub artist: SharedString,
    /// The page of the only one.
    pub id: SharedString,
    /// Whether the names lead anywhere.
    pub known: bool,
    /// Each by themselves, only where there are several: a row by one artist makes no model.
    pub artists: ModelRc<ArtistLink>,
}

pub(crate) fn names(t: &Track) -> Names {
    // Nearly every song, and nothing of it is copied but the name.
    if t.credits.is_empty() {
        return one(&t.artist, &t.artist_id);
    }
    let all: Vec<_> = t.credited().into_iter().filter(|c| named(&c.name)).collect();
    match all.as_slice() {
        [] => one(&t.artist, &t.artist_id),
        [c] => one(&c.name, &c.id),
        _ => Names {
            artist: shared(&all.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")),
            id: SharedString::default(),
            known: true,
            artists: ModelRc::new(VecModel::from(all.iter().map(|c| ArtistLink { name: shared(&c.name), id: shared(&c.id) }).collect::<Vec<_>>())),
        },
    }
}
fn one(name: &str, id: &str) -> Names {
    let known = named(name);
    Names { artist: shared(if name.trim().is_empty() { "Unknown artist" } else { name }), id: shared(if known { id } else { "" }), known, artists: ModelRc::default() }
}

/// Whose record it is that is open: every name of its line that one of its songs is credited
/// to, if they are all of the line, and else the line itself.
pub(crate) fn of_record(line: &str, tracks: &[Track]) -> Names {
    let mut all: Vec<Credit> = Vec::new();
    for c in tracks.iter().flat_map(Track::credited) {
        if named(&c.name) && !all.iter().any(|a| a.name == c.name) {
            all.push(c);
        }
    }
    if let Some(c) = all.iter().find(|c| c.name.eq_ignore_ascii_case(line.trim())) {
        return one(line, &c.id);
    }
    let mut parts: Vec<(usize, Credit)> = all.iter().filter_map(|c| line.find(&c.name).map(|at| (at, c.clone()))).collect();
    parts.sort_by_key(|(at, _)| *at);
    // What stands between the names is commas and the like, or a name is missing.
    let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    if parts.len() > 1 && parts.iter().map(|(_, c)| letters(&c.name)).sum::<usize>() == letters(line) {
        return names(&Track { artist: line.into(), credits: parts.into_iter().map(|(_, c)| c).collect(), ..Track::default() });
    }
    one(line, tracks.first().filter(|t| t.credits.is_empty()).map_or("", |t| &t.artist_id))
}
/// Who the head of the page that is open names.
pub(crate) fn head(ui: &AppWindow, by: Names) {
    let lists = ui.global::<Lists>();
    lists.set_header_artist(if by.known { by.artist } else { SharedString::default() });
    lists.set_header_artist_id(by.id);
    lists.set_header_known(by.known);
    lists.set_header_artists(by.artists);
}

/// The line under a song's card: who it is by, as links, and what the service says after that.
pub(crate) fn under(tile: &mut Tile, t: &Track, line: &str) {
    let by = names(t);
    let Some(tail) = after(line, &t.artist, &by.artist) else { return };
    if by.known {
        (tile.artist, tile.artist_id, tile.artists, tile.known, tile.tail) = (by.artist, by.id, by.artists, true, shared(tail));
    }
}
/// What a card's line says after the names, or nothing where it does not name them.
fn after<'a>(line: &'a str, artist: &str, names: &str) -> Option<&'a str> {
    if line.trim().is_empty() {
        return Some("");
    }
    [artist, names].into_iter().filter(|n| !n.is_empty()).find_map(|n| line.find(n).map(|at| &line[at + n.len()..]))
}

/// Which page an artist opens, as the kind and key of a collection: theirs of the service
/// where it can be had, else what the library has by that name. Nobody has no page.
pub(crate) fn way(name: &str, id: &str, reachable: bool) -> Option<(&'static str, String)> {
    if !id.is_empty() && reachable {
        return Some(("remote", id.to_owned()));
    }
    named(name).then(|| ("artist", name.trim().to_owned()))
}

/// Open the page of an artist.
pub(crate) fn open(ui: &AppWindow, app: &mut App, name: &str, id: &str) {
    // Offline, a page that was opened before is still here.
    let reachable = !app.settings.offline || app.home.page(id).is_some();
    if let Some((kind, key)) = way(name, id, reachable) {
        crate::pages::open(ui, app, kind, &key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    fn credit(name: &str, id: &str) -> Credit {
        Credit { name: name.into(), id: id.into() }
    }

    #[test]
    fn one_artist_is_a_name_and_several_are_a_name_each() {
        let one = names(&Track { artist: "Tyler, The Creator".into(), artist_id: "UC1".into(), ..Track::default() });
        assert_eq!((one.artist.as_str(), one.id.as_str(), one.known, one.artists.row_count()), ("Tyler, The Creator", "UC1", true, 0));
        let two = names(&Track { artist: "Ada & Bo".into(), credits: vec![credit("Ada", "UC1"), credit("Bo", "")], ..Track::default() });
        assert_eq!((two.artist.as_str(), two.known), ("Ada, Bo", true));
        let each: Vec<_> = two.artists.iter().map(|a| (a.name.to_string(), a.id.to_string())).collect();
        assert_eq!(each, [("Ada".to_owned(), "UC1".to_owned()), ("Bo".into(), String::new())]);
        let alone = names(&Track { artist: "Ada".into(), credits: vec![credit("Ada", "UC1"), credit(" ", "")], ..Track::default() });
        assert_eq!((alone.id.as_str(), alone.artists.row_count()), ("UC1", 0), "a credit without a name is nobody");
    }

    #[test]
    fn nobody_is_no_link() {
        for artist in ["", "  ", "Unknown artist"] {
            let none = names(&Track { artist: artist.into(), artist_id: "UC1".into(), ..Track::default() });
            assert_eq!((none.artist.as_str(), none.known, none.id.as_str()), ("Unknown artist", false, ""));
        }
    }

    #[test]
    fn a_record_leads_to_everybody_it_is_by() {
        let song = |credits| Track { artist: "x".into(), credits, ..Track::default() };
        let tracks = [song(vec![credit("Ada", "UC1"), credit("Cy", "UC3")]), song(vec![credit("Bo", "UC2"), credit("Ada", "UC1")])];
        let by = of_record("Ada & Bo", &tracks);
        assert_eq!(by.artists.iter().map(|a| a.id.to_string()).collect::<Vec<_>>(), ["UC1", "UC2"]);
        assert_eq!(of_record("Ada", &tracks).id.as_str(), "UC1", "a guest on its songs does not make it theirs");
        let other = of_record("Various Artists", &tracks);
        assert_eq!((other.artist.as_str(), other.id.as_str(), other.artists.row_count()), ("Various Artists", "", 0), "by name, not to who sings first");
        let plain = [Track { artist: "Ada".into(), artist_id: "UC1".into(), ..Track::default() }];
        assert_eq!(of_record("Ada Quartet", &plain).id.as_str(), "UC1");
        assert!(!of_record("", &[]).known);
    }

    #[test]
    fn a_card_keeps_what_the_service_says_after_the_names() {
        assert_eq!(after("Ada • 3M views", "Ada", "Ada"), Some(" • 3M views"));
        assert_eq!(after("Song • Ada & Bo", "Ada & Bo", "Ada, Bo"), Some(""));
        assert_eq!(after("", "Ada", "Ada"), Some(""));
        assert_eq!(after("3M views", "Ada", "Ada"), None, "a line that says something else stays as it is");
    }

    #[test]
    fn an_artist_opens_at_the_service_or_by_name() {
        assert_eq!(way("Ada", "UC1", true), Some(("remote", "UC1".into())));
        assert_eq!(way("Ada", "", true), Some(("artist", "Ada".into())), "no page there: by name");
        assert_eq!(way("Ada", "UC1", false), Some(("artist", "Ada".into())), "offline: by name");
        assert_eq!(way("", "", true), None);
        assert_eq!(way("Unknown artist", "", true), None);
    }
}
