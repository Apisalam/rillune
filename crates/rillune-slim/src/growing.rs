//! Lists of a page of the service that are shown a part at a time: an artist's songs, and the
//! shelves that are opened. What is asked for is shown as far as it is here, and the rest of
//! it is fetched.

use rillune_core::source::{Card, Kind, More, Rest};
use std::collections::HashSet;

/// How many songs an artist's page begins with, and how many each press adds.
pub(crate) const FIRST: usize = 5;
pub(crate) const SONGS: usize = 50;
/// The same for the cards of a shelf that is opened.
pub(crate) const CARDS: usize = 48;
/// One press fetches no more parts than this, whatever they hold.
const PARTS: usize = 6;

/// How far one list is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Grown {
    pub shown: usize,
    /// How many were asked for, which may be more than there are yet.
    want: usize,
    pub busy: bool,
    pub failed: String,
    /// An answer to another press than the last is not one.
    pub turn: u64,
}

impl Grown {
    pub(crate) fn new(first: usize) -> Self {
        Self { shown: first, want: first, ..Self::default() }
    }
    /// Show `step` more of the `have` that are here. True if the rest has to be fetched for it;
    /// `whole` says that there is none. After a failure it is the same ones again.
    pub(crate) fn more(&mut self, step: usize, have: usize, whole: bool) -> bool {
        if self.busy {
            return false;
        }
        if self.failed.is_empty() {
            self.want = self.shown.min(have).saturating_add(step);
        }
        self.failed.clear();
        self.shown = self.want.min(have);
        self.busy = self.want > have && !whole;
        self.turn += u64::from(self.busy);
        self.busy
    }
    /// How many are missing of what was asked for.
    pub(crate) fn missing(&self, have: usize) -> usize {
        self.want.saturating_sub(have)
    }
    pub(crate) fn less(&mut self, first: usize) {
        *self = Self { turn: self.turn + 1, ..Self::new(first) };
    }
    /// They came, or did not: there are `have` now.
    pub(crate) fn settle(&mut self, have: usize, failed: String) {
        self.busy = false;
        self.failed = failed;
        self.shown = self.want.min(have);
    }
    /// What the button under the list says, and nothing when all of it is shown.
    pub(crate) fn button(&self, have: usize, whole: bool) -> &'static str {
        if self.busy {
            "Loading\u{2026}"
        } else if !self.failed.is_empty() {
            "Try again"
        } else if self.shown < have || !whole {
            "Show more"
        } else {
            ""
        }
    }
}

/// Fetch parts until there are `need` that are not `known`, or no more of them. What came
/// before a part failed is kept, and `more` is where to go on.
pub(crate) fn gather(more: More, need: usize, mut known: HashSet<String>, mut part: impl FnMut(&More) -> anyhow::Result<Rest>) -> (Rest, Option<anyhow::Error>) {
    let mut all = Rest { more, ..Rest::default() };
    for _ in 0..PARTS {
        if all.more.is_empty() || all.tracks.len() + all.cards.len() >= need {
            break;
        }
        match part(&all.more) {
            Ok(new) => {
                all.tracks.extend(new.tracks.into_iter().filter(|t| known.insert(t.id.clone())));
                all.cards.extend(new.cards.into_iter().filter(|c| known.insert(c.id.clone())));
                // The way on that leads back here is none.
                all.more = if new.more == all.more { More::default() } else { new.more };
            }
            Err(e) => return (all, Some(e)),
        }
    }
    (all, None)
}

/// What came for a shelf, as cards: the rest of an artist's videos is a list of songs.
pub(crate) fn as_cards(rest: Rest, kind: Kind) -> Vec<Card> {
    let kind = if kind.plays() { kind } else { Kind::Song };
    let songs = rest.tracks.into_iter().map(|t| Card { kind, id: t.id.clone(), title: t.title.clone(), subtitle: t.artist.clone(), thumbnail: t.thumbnail.clone(), track: Some(t) });
    rest.cards.into_iter().chain(songs).collect()
}

/// Where a shelf stands on an artist's page: their records, their videos, what others made of
/// them, and who is like them. Of one kind the service's own order is kept.
pub(crate) fn rank(title: &str) -> u8 {
    let title = title.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| title.contains(w));
    let single = title.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "single" | "singles" | "ep" | "eps"));
    if has(&["fans might", "similar", "artists like"]) {
        6
    } else if has(&["featured on"]) {
        5
    } else if has(&["playlist"]) {
        4
    } else if single {
        1
    } else if has(&["album"]) {
        0
    } else if has(&["video"]) {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rillune_core::model::Track;

    fn songs(ids: std::ops::Range<usize>) -> Vec<Track> {
        ids.map(|i| Track { id: i.to_string(), ..Track::default() }).collect()
    }
    fn at(token: &str) -> More {
        More { token: token.into(), ..More::default() }
    }

    #[test]
    fn a_press_adds_fifty_and_fetches_only_what_is_not_here() {
        let mut g = Grown::new(FIRST);
        assert_eq!(g.button(5, false), "Show more");
        assert!(g.more(SONGS, 5, false), "five are here, fifty-five are wanted");
        assert_eq!((g.shown, g.missing(5), g.button(5, false)), (5, 50, "Loading\u{2026}"));
        assert!(!g.more(SONGS, 5, false), "a second press while they come is none");
        g.settle(100, String::new());
        assert_eq!((g.shown, g.button(100, false)), (55, "Show more"));
        assert!(!g.more(SONGS, 105, false), "these are here already");
        assert_eq!(g.shown, 105);
        g.less(FIRST);
        assert_eq!((g.shown, g.button(105, true)), (5, "Show more"));
        assert!(!g.more(SONGS, 20, true));
        assert_eq!((g.shown, g.button(20, true)), (20, ""), "all of it is shown: no button");
    }

    #[test]
    fn what_failed_can_be_pressed_again_for_the_same_songs() {
        let mut g = Grown::new(FIRST);
        g.more(SONGS, 5, false);
        g.settle(25, "No answer.".into());
        assert_eq!((g.shown, g.button(25, false)), (25, "Try again"), "what did come is shown");
        assert!(g.more(SONGS, 25, false));
        g.settle(80, String::new());
        assert_eq!(g.shown, 55, "fifty more than before the first press, not than after the failure");
    }

    #[test]
    fn a_few_songs_need_no_button() {
        assert_eq!(Grown::new(FIRST).button(3, true), "");
        assert_eq!(Grown::new(FIRST).button(5, true), "");
    }

    #[test]
    fn parts_are_put_together_without_what_is_there() {
        let mut asked = Vec::new();
        let known = (0..5).map(|i| i.to_string()).collect();
        let (all, failed) = gather(More { id: "VL1".into(), ..More::default() }, 50, known, |m| {
            asked.push(if m.token.is_empty() { m.id.clone() } else { m.token.clone() });
            Ok(match m.token.as_str() {
                "" => Rest { tracks: songs(0..30), more: at("two"), ..Rest::default() },
                _ => Rest { tracks: songs(25..90), more: at("three"), ..Rest::default() },
            })
        });
        assert!(failed.is_none());
        assert_eq!(asked, ["VL1", "two"], "as many parts as it takes and no more");
        assert_eq!(all.tracks.iter().map(|t| t.id.parse::<usize>().unwrap()).collect::<Vec<_>>(), (5..90).collect::<Vec<_>>());
        assert_eq!(all.more, at("three"));
    }

    #[test]
    fn an_empty_part_is_the_end_and_a_failed_one_is_asked_for_again() {
        let (all, failed) = gather(at("x"), 50, HashSet::new(), |_| Ok(Rest::default()));
        assert!(failed.is_none() && all.more.is_empty() && all.tracks.is_empty());
        let (all, _) = gather(at("x"), 50, HashSet::new(), |_| Ok(Rest { more: at("x"), ..Rest::default() }));
        assert!(all.more.is_empty(), "a way on that leads back here is none");
        let (all, failed) = gather(at("one"), 50, HashSet::new(), |m| if m.token == "one" { Ok(Rest { tracks: songs(0..10), more: at("two"), ..Rest::default() }) } else { anyhow::bail!("No answer.") });
        assert_eq!((all.tracks.len(), all.more, failed.is_some()), (10, at("two"), true));
    }

    #[test]
    fn songs_that_come_for_a_shelf_of_videos_are_cards_that_play() {
        let cards = as_cards(Rest { tracks: songs(0..2), ..Rest::default() }, Kind::Video);
        assert!(cards.len() == 2 && cards.iter().all(|c| c.kind == Kind::Video && c.track.is_some()));
    }

    #[test]
    fn an_artists_shelves_stand_in_one_order() {
        let mut titles = ["Fans might also like", "Featured on", "Playlists by Ada", "Live performances", "Videos", "Singles & EPs", "Albums"];
        titles.sort_by_key(|t| rank(t));
        assert_eq!(titles, ["Albums", "Singles & EPs", "Videos", "Live performances", "Playlists by Ada", "Featured on", "Fans might also like"]);
        assert_eq!((rank("Latest episodes"), rank("Deep cuts"), rank("Singles")), (3, 3, 1));
    }
}
