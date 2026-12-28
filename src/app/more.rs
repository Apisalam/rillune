//! Lists of a service that begin short: an artist's first five songs and the first cards of a
//! shelf, and the rest of them once the listener asks.

use super::*;
use crate::source::{Card, Kind, More, Rest, Shelf};

/// How many songs an artist's page begins with, how many another page shows at once, and how
/// many more each press brings.
pub(super) const FIRST: usize = 5;
const MANY: usize = 500;
const STEP: usize = 50;
/// A whole shelf comes in parts. This many are fetched for one press.
const PARTS: usize = 8;

/// Which list an answer belongs to: the songs of the page, or a shelf by its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum List {
    Songs,
    Shelf(String),
}
/// What came of a list, how it went on, and what went wrong on the way.
pub(super) struct Part {
    pub list: List,
    pub rest: Rest,
    pub error: Option<String>,
}

/// The songs of the page on show.
#[derive(Clone, Debug, Default)]
pub(super) struct Songs {
    pub shown: usize,
    pub busy: bool,
    pub error: String,
}
impl Songs {
    pub fn of(kind: Kind) -> Self {
        Self { shown: least(kind), ..Self::default() }
    }
    /// The words on the button under the songs, or nothing when all of them are there.
    pub fn button(&self, known: usize, rest: &More) -> Option<&'static str> {
        if self.busy {
            Some("Loading\u{2026}")
        } else if !self.error.is_empty() {
            Some("Try again")
        } else if self.shown < known || !rest.is_empty() {
            Some("Show more")
        } else {
            None
        }
    }
    /// Fifty more, or what failed once again. True when the service has to be asked for them.
    pub fn press(&mut self, known: usize, rest: &More) -> bool {
        if self.busy {
            return false;
        }
        if self.error.is_empty() {
            self.shown = self.shown.min(known) + STEP;
        }
        self.error.clear();
        self.busy = self.shown > known && !rest.is_empty();
        self.busy
    }
    /// A part has come. True when it was not enough and the service has to be asked again.
    pub fn came(&mut self, known: usize, rest: &More) -> bool {
        self.busy = self.shown > known && !rest.is_empty();
        self.busy
    }
}
/// How many songs of a page are always on show.
pub(super) fn least(kind: Kind) -> usize {
    if kind == Kind::Artist { FIRST } else { MANY }
}

/// The rest of one shelf.
#[derive(Clone, Debug, Default)]
pub(super) struct Whole {
    pub cards: Vec<Card>,
    pub more: More,
    pub busy: bool,
    pub error: String,
    /// The cards the shelf had to begin with, which its own page shows once more.
    first: HashSet<String>,
}

/// What "Show all" of a shelf does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum All {
    /// Opens the shelf out, with the rest of it fetched where there is one.
    Out,
    /// Opens a page of its own: a playlist, a record, another artist.
    Page(String),
}
/// `own` is for the shelves of an artist's page, which are opened out where they stand.
pub(super) fn all_of(shelf: &Shelf, own: bool) -> All {
    let id = shelf.rest.id.as_str();
    let page = id.starts_with("UC") || !own && (id.starts_with("VL") || id.starts_with("MPRE"));
    if page {
        All::Page(id.to_owned())
    } else if shelf.rest.is_empty() && !shelf.more.is_empty() {
        All::Page(shelf.more.clone())
    } else {
        All::Out
    }
}

/// Adds what is not in the list yet, and says how many that were.
pub(super) fn join<T>(list: &mut Vec<T>, part: Vec<T>, id: impl Fn(&T) -> &str) -> usize {
    let mut seen: HashSet<String> = list.iter().map(|t| id(t).to_owned()).collect();
    let before = list.len();
    list.extend(part.into_iter().filter(|t| seen.insert(id(t).to_owned())));
    list.len() - before
}

/// A part of a shelf as cards. The videos of an artist are a playlist, which has songs.
fn as_cards(rest: Rest) -> Vec<Card> {
    let mut cards = rest.cards;
    let songs = rest
        .tracks
        .into_iter()
        .map(|t| Card {
            kind: Kind::Song,
            id: t.id.clone(),
            title: t.title.clone(),
            subtitle: t.artist.clone(),
            thumbnail: t.thumbnail.clone(),
            track: Some(t),
        })
        .collect();
    join(&mut cards, songs, |c| &c.id);
    cards
}

/// All of a shelf, part after part. What there is when one of them fails is kept, with where
/// to go on from.
fn all_parts(from: More, ask: impl Fn(&More) -> Result<Rest, String>) -> (Rest, Option<String>) {
    let mut whole = Rest { more: from, ..Rest::default() };
    for _ in 0..PARTS {
        match ask(&whole.more) {
            Ok(mut part) => {
                whole.more = std::mem::take(&mut part.more);
                let added = join(&mut whole.cards, as_cards(part), |c| &c.id);
                // A service that only says the same again has nothing more.
                if added == 0 {
                    whole.more = More::default();
                }
            }
            Err(e) => return (whole, Some(e)),
        }
        if whole.more.is_empty() {
            break;
        }
    }
    (whole, None)
}

impl PlayerApp {
    /// Another page is asked for: what was on its way for the one before is let go of.
    pub(super) fn forget_rest(&mut self) {
        self.rest_asked.cancel();
        self.remote_songs = Songs::default();
        self.wholes.retain(|key, _| !key.starts_with("remote-"));
        self.shelf_open.retain(|key| !key.starts_with("remote-"));
        self.shelf_offset.retain(|key, _| !key.starts_with("remote-"));
        for whole in self.wholes.values_mut().filter(|w| w.busy) {
            whole.busy = false;
            whole.error = "It was not finished.".into();
        }
    }

    pub(super) fn more_songs(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.remote else { return };
        if self.settings.offline && self.remote_songs.shown >= page.tracks.len() {
            self.remote_songs.error = "Rillune is offline.".into();
            return cx.notify();
        }
        if self.remote_songs.press(page.tracks.len(), &page.rest) {
            self.ask_songs();
        }
        self.shown_songs_art();
        self.wake(cx);
        cx.notify();
    }
    fn ask_songs(&mut self) {
        let Some(from) = self.remote.as_ref().map(|p| p.rest.clone()) else { return };
        self.rest_asked.ask_too("rillune-rest", move |ticket| match crate::source::ytm::rest(&from, ticket) {
            Ok(rest) => Part { list: List::Songs, rest, error: None },
            Err(e) => Part { list: List::Songs, rest: Rest { more: from, ..Rest::default() }, error: Some(e.to_string()) },
        });
    }
    pub(super) fn fewer_songs(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = &self.remote {
            self.remote_songs.shown = least(page.kind);
            self.remote_songs.error.clear();
        }
        cx.notify();
    }
    /// The covers of the songs on show; a page fetches only those of its first songs.
    fn shown_songs_art(&mut self) {
        let cards: Vec<Card> = self
            .remote
            .iter()
            .flat_map(|p| p.tracks.iter().take(self.remote_songs.shown))
            .filter(|t| t.cover.is_none())
            .map(|t| Card { id: t.id.clone(), thumbnail: t.thumbnail.clone(), ..Default::default() })
            .collect();
        for some in cards.chunks(80) {
            self.request_card_art(some);
        }
    }

    /// Opens a shelf out, or closes it again.
    pub(super) fn toggle_shelf(&mut self, key: &str, shelf: &Shelf, cx: &mut Context<Self>) {
        if !self.shelf_open.remove(key) {
            self.shelf_open.insert(key.to_owned());
            if !shelf.rest.is_empty() && !self.wholes.contains_key(key) {
                let first = shelf.cards.iter().map(|c| c.id.clone()).collect();
                self.wholes.insert(key.to_owned(), Whole { more: shelf.rest.clone(), first, ..Whole::default() });
                self.more_of_shelf(key, cx);
            }
        }
        cx.notify();
    }
    pub(super) fn more_of_shelf(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(whole) = self.wholes.get_mut(key).filter(|w| !w.busy && !w.more.is_empty()) else { return };
        whole.error.clear();
        if self.settings.offline {
            whole.error = "Rillune is offline.".into();
            return cx.notify();
        }
        whole.busy = true;
        let (list, from) = (List::Shelf(key.to_owned()), whole.more.clone());
        self.rest_asked.ask_too("rillune-rest", move |ticket| {
            let (rest, error) = all_parts(from, |more| crate::source::ytm::rest(more, ticket).map_err(|e| e.to_string()));
            Part { list, rest, error }
        });
        self.wake(cx);
        cx.notify();
    }

    /// Takes what came. True when something on screen is different.
    pub(super) fn rest_arrived(&mut self) -> bool {
        let mut changed = false;
        while let Some(part) = self.rest_asked.next() {
            changed = true;
            match part.list {
                List::Songs => {
                    let Some(page) = self.remote.as_mut() else { continue };
                    if let Some(error) = part.error {
                        self.remote_songs.busy = false;
                        self.remote_songs.error = error;
                        continue;
                    }
                    // The first part holds what was there already; a later one that brings
                    // nothing new is the end.
                    let first = page.rest.token.is_empty();
                    let added = join(&mut page.tracks, part.rest.tracks, |t| &t.id);
                    page.rest = if added == 0 && !first { More::default() } else { part.rest.more };
                    let again = self.remote_songs.came(page.tracks.len(), &page.rest);
                    if again {
                        self.ask_songs();
                    }
                    self.refresh();
                    self.shown_songs_art();
                }
                List::Shelf(key) => {
                    let Some(whole) = self.wholes.get_mut(&key) else { continue };
                    whole.busy = false;
                    whole.more = part.rest.more;
                    whole.error = part.error.unwrap_or_default();
                    let fresh: Vec<Card> = part.rest.cards.into_iter().filter(|c| !whole.first.contains(&c.id)).collect();
                    join(&mut whole.cards, fresh.clone(), |c| &c.id);
                    for some in fresh.chunks(80) {
                        self.request_card_art(some);
                    }
                }
            }
        }
        changed
    }
    /// Whether something of a list is still on its way.
    pub(super) fn rest_pending(&self) -> bool {
        self.remote_songs.busy || self.wholes.values().any(|w| w.busy)
    }
}

#[cfg(test)]
mod tests {
    use super::{All, FIRST, Songs, all_of, all_parts, join, least};
    use crate::model::Track;
    use crate::source::{Card, Kind, More, Rest, Shelf};
    use std::cell::RefCell;

    fn token(t: &str) -> More {
        More { token: t.into(), ..More::default() }
    }
    fn page(id: &str) -> More {
        More { id: id.into(), ..More::default() }
    }
    fn card(id: &str) -> Card {
        Card { id: id.into(), ..Card::default() }
    }

    #[test]
    fn an_artist_begins_with_five_songs_and_goes_on_by_fifty() {
        let mut songs = Songs::of(Kind::Artist);
        let rest = page("VLsongs");
        assert_eq!((songs.shown, songs.button(5, &rest)), (FIRST, Some("Show more")));
        assert!(songs.press(5, &rest), "five are known, so the service is asked");
        assert_eq!((songs.shown, songs.button(5, &rest)), (55, Some("Loading\u{2026}")));
        assert!(!songs.press(5, &rest), "a second press while it loads does nothing");
        assert_eq!(songs.shown, 55);
        assert!(!songs.came(100, &token("next")), "a hundred came, which is enough for now");
        assert!(songs.press(100, &token("next")), "five of the next fifty are not here yet");
        assert_eq!(songs.shown, 105);
        assert!(!songs.came(200, &token("next")));
        assert!(!songs.press(200, &token("next")), "the fifty after them are");
        assert_eq!(songs.shown, 155);
    }

    #[test]
    fn the_last_songs_end_the_button_and_a_failure_is_pressed_again() {
        let mut songs = Songs::of(Kind::Artist);
        let rest = page("VLsongs");
        songs.press(5, &rest);
        (songs.busy, songs.error) = (false, "No connection".into());
        assert_eq!(songs.button(5, &rest), Some("Try again"));
        assert!(songs.press(5, &rest));
        assert_eq!((songs.shown, songs.error.as_str()), (55, ""), "the same fifty, not fifty more");
        assert!(!songs.came(40, &More::default()));
        assert_eq!(songs.button(40, &More::default()), None, "that is all of them");
        // An artist with five songs or fewer has no button at all.
        assert_eq!(Songs::of(Kind::Artist).button(5, &More::default()), None);
        assert_eq!(Songs::of(Kind::Album).button(30, &More::default()), None);
        assert!(least(Kind::Playlist) > FIRST);
    }

    #[test]
    fn a_short_part_is_followed_by_the_next() {
        let mut songs = Songs::of(Kind::Artist);
        songs.press(5, &page("VLsongs"));
        assert!(songs.came(20, &token("next")), "twenty of fifty-five");
        assert!(!songs.came(60, &token("more")));
    }

    #[test]
    fn what_is_there_already_is_not_added_again() {
        let mut list = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(join(&mut list, vec!["b".into(), "c".into(), "c".into()], |t| t), 1);
        assert_eq!(list, ["a", "b", "c"]);
    }

    #[test]
    fn a_whole_shelf_is_put_together_from_its_parts() {
        let asked = RefCell::new(Vec::new());
        let (whole, error) = all_parts(page("discography"), |more| {
            asked.borrow_mut().push(more.clone());
            Ok(match more.token.as_str() {
                "" => Rest { cards: vec![card("1"), card("2")], more: token("t"), ..Rest::default() },
                _ => Rest { cards: vec![card("2")], tracks: vec![Track { id: "v".into(), ..Track::default() }], more: More::default() },
            })
        });
        assert!(error.is_none() && whole.more.is_empty());
        assert_eq!(whole.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["1", "2", "v"]);
        assert!(whole.cards[2].track.is_some(), "a song of a shelf can be played");
        assert_eq!(*asked.borrow(), [page("discography"), token("t")]);
    }

    #[test]
    fn a_shelf_that_fails_half_way_keeps_what_came() {
        let (whole, error) = all_parts(page("discography"), |more| {
            if more.token.is_empty() { Ok(Rest { cards: vec![card("1")], more: token("t"), ..Rest::default() }) } else { Err("No connection".into()) }
        });
        assert_eq!((whole.cards.len(), whole.more, error.as_deref()), (1, token("t"), Some("No connection")));
        // A service that says the same for ever is not asked for ever.
        let (whole, _) = all_parts(token("t"), |_| Ok(Rest { cards: vec![card("1")], more: token("t"), ..Rest::default() }));
        assert!(whole.more.is_empty() && whole.cards.len() == 1);
    }

    #[test]
    fn show_all_opens_out_or_goes_to_a_page() {
        let shelf = |rest: More, more: &str| Shelf { rest, more: more.into(), ..Shelf::default() };
        assert_eq!(all_of(&shelf(page("MPADUC1"), "MPADUC1"), true), All::Out);
        assert_eq!(all_of(&shelf(page("VLvideos"), "VLvideos"), true), All::Out);
        assert_eq!(all_of(&shelf(page("VLcharts"), "VLcharts"), false), All::Page("VLcharts".into()));
        assert_eq!(all_of(&shelf(page("UC1"), "UC1"), true), All::Page("UC1".into()));
        assert_eq!(all_of(&shelf(More::default(), "tidal:collection"), false), All::Page("tidal:collection".into()));
        assert_eq!(all_of(&shelf(More::default(), ""), true), All::Out);
    }
}
