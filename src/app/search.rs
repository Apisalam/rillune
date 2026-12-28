use crate::model::Track;

/// One card on a search shelf: what it is called, the line under it, and which
/// result its artwork comes from.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Card {
    pub name: String,
    pub sub: String,
    pub index: usize,
    pub count: usize,
}

/// Riff's search page is not one flat list of songs. The same hits are folded
/// into artists and albums above the song rows, and the chips over the page
/// choose which of those shelves are shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shelves {
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
}

/// A shelf is a horizontal row in Riff, so it is capped rather than allowed to
/// run for screens.
const ARTIST_LIMIT: usize = 6;
const ALBUM_LIMIT: usize = 8;

/// Fold results into first-seen buckets under one name, ignoring the ones that
/// carry no name at all.
fn buckets(results: &[Track], name: impl Fn(&Track) -> &str, limit: usize) -> Vec<Card> {
    let mut found: Vec<Card> = Vec::new();
    for (index, track) in results.iter().enumerate() {
        let label = name(track).trim();
        if label.is_empty() {
            continue;
        }
        let key = label.to_lowercase();
        if let Some(card) = found
            .iter_mut()
            .find(|card| card.name.to_lowercase() == key)
        {
            card.count += 1;
            continue;
        }
        if found.len() >= limit {
            continue;
        }
        found.push(Card {
            name: label.to_string(),
            sub: String::new(),
            index,
            count: 1,
        });
    }
    found
}

pub(super) fn shelves(results: &[Track]) -> Shelves {
    let mut out = Shelves {
        artists: buckets(results, |track| &track.artist, ARTIST_LIMIT),
        albums: buckets(results, |track| &track.album, ALBUM_LIMIT),
    };
    for card in &mut out.artists {
        card.sub = plural(card.count, "song");
    }
    for card in &mut out.albums {
        // The line under an album card is the artist, the same as Riff's
        // `.search-album-sub`, and the count rides along behind it.
        card.sub = match results.get(card.index) {
            Some(track) if !track.artist.trim().is_empty() => {
                format!("{} · {}", track.artist.trim(), plural(card.count, "song"))
            }
            _ => plural(card.count, "song"),
        };
    }
    out
}

/// One half of a search: the songs, or the artists, records and playlists. They are asked for
/// apart, so either can be there while the other is late or fails.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Half<'a> {
    pub busy: bool,
    pub error: &'a str,
    /// How many of it are on show.
    pub found: usize,
}
/// What the search page says over what it found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Note {
    /// Nothing was typed yet.
    Ask,
    Busy(&'static str),
    Nothing,
    /// What did not work, and why. It is said with a way to try again.
    Failed(&'static str, String),
}
pub(super) fn note(query: &str, songs: Half, cards: Half) -> Option<Note> {
    if query.trim().is_empty() {
        return Some(Note::Ask);
    }
    match (songs.error.is_empty(), cards.error.is_empty()) {
        (false, false) => return Some(Note::Failed("The search did not work", songs.error.into())),
        (false, true) => return Some(Note::Failed("The songs could not be found", songs.error.into())),
        (true, false) if !songs.busy => return Some(Note::Failed("Artists, albums and playlists could not be found", cards.error.into())),
        _ => {}
    }
    if songs.busy {
        Some(Note::Busy(if cards.found > 0 { "Looking for songs\u{2026}" } else { "Searching\u{2026}" }))
    } else if cards.busy {
        Some(Note::Busy(if songs.found > 0 { "Looking for artists, albums and playlists\u{2026}" } else { "Searching\u{2026}" }))
    } else if songs.found + cards.found == 0 {
        Some(Note::Nothing)
    } else {
        None
    }
}

impl super::PlayerApp {
    /// The songs' half of the search, with as many as are on show.
    pub(super) fn songs_half(&self, found: usize) -> Half<'_> {
        Half { busy: self.searching, error: &self.search_error, found }
    }
    pub(super) fn cards_half(&self, found: usize) -> Half<'_> {
        Half { busy: self.cards_busy, error: &self.cards_error, found }
    }
}

fn plural(count: usize, thing: &str) -> String {
    if count == 1 {
        format!("1 {thing}")
    } else {
        format!("{count} {thing}s")
    }
}

/// Library playlists whose name contains the query, which is what Riff's
/// playlist shelf shows for a search.
pub(super) fn matching_playlists(playlists: &[(i64, String)], query: &str) -> Vec<(i64, String)> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    playlists
        .iter()
        .filter(|(_, name)| name.to_lowercase().contains(&needle))
        .take(ALBUM_LIMIT)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_says_where_it_stands() {
        let busy = Half { busy: true, ..Half::default() };
        let there = |found| Half { found, ..Half::default() };
        let failed = |error| Half { error, ..Half::default() };
        assert_eq!(note(" ", busy, busy), Some(Note::Ask));
        assert_eq!(note("kai", busy, busy), Some(Note::Busy("Searching\u{2026}")));
        assert_eq!(note("kai", busy, there(3)), Some(Note::Busy("Looking for songs\u{2026}")));
        assert!(matches!(note("kai", there(3), busy), Some(Note::Busy(words)) if words.contains("artists")));
        assert_eq!(note("kai", there(0), there(0)), Some(Note::Nothing));
        assert_eq!(note("kai", there(1), there(0)), None);
        assert_eq!(note("kai", there(0), there(1)), None, "an artist is something, though no song was found");
        // One half fails, and the other is shown all the same.
        assert_eq!(note("kai", failed("No connection"), there(2)), Some(Note::Failed("The songs could not be found", "No connection".into())));
        assert!(matches!(note("kai", there(9), failed("No connection")), Some(Note::Failed(what, _)) if what.starts_with("Artists")));
        assert_eq!(note("kai", failed("Refused"), failed("Refused")), Some(Note::Failed("The search did not work", "Refused".into())), "it is said once");
        assert_eq!(note("kai", busy, failed("Refused")), Some(Note::Busy("Searching\u{2026}")), "the songs may still come");
    }

    fn track(title: &str, artist: &str, album: &str) -> Track {
        Track {
            id: title.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            ..Default::default()
        }
    }

    #[test]
    fn one_artist_or_album_is_a_single_card_whatever_the_spelling() {
        let shelves = shelves(&[
            track("one", "Nova Reyes", "Halcyon"),
            track("two", "nova REYES", "Halcyon"),
            track("three", "Nova Reyes", "Other"),
        ]);
        assert_eq!(shelves.artists.len(), 1);
        assert_eq!(shelves.artists[0].count, 3);
        assert_eq!(shelves.artists[0].sub, "3 songs");
        assert_eq!(shelves.albums.len(), 2);
        assert_eq!(shelves.albums[0].sub, "Nova Reyes · 2 songs");
    }

    #[test]
    fn cards_keep_the_order_the_results_arrived_in() {
        let shelves = shelves(&[
            track("a", "Zeta", "Nine"),
            track("b", "Alpha", "One"),
            track("c", "Zeta", "Nine"),
        ]);
        assert_eq!(
            shelves
                .artists
                .iter()
                .map(|card| card.name.as_str())
                .collect::<Vec<_>>(),
            ["Zeta", "Alpha"]
        );
        assert_eq!(shelves.artists[0].index, 0);
        assert_eq!(shelves.artists[1].index, 1);
    }

    #[test]
    fn a_result_without_a_name_never_becomes_a_card() {
        let shelves = shelves(&[track("a", "  ", ""), track("b", "", "  ")]);
        assert!(shelves.artists.is_empty());
        assert!(shelves.albums.is_empty());
    }

    #[test]
    fn a_shelf_is_capped_at_a_row_of_cards() {
        let many: Vec<Track> = (0..20)
            .map(|i| {
                track(
                    &format!("t{i}"),
                    &format!("artist {i}"),
                    &format!("album {i}"),
                )
            })
            .collect();
        let shelves = shelves(&many);
        assert_eq!(shelves.artists.len(), ARTIST_LIMIT);
        assert_eq!(shelves.albums.len(), ALBUM_LIMIT);
    }

    #[test]
    fn playlists_match_the_query_without_regard_to_case() {
        let found = matching_playlists(
            &[
                (1, "Late Drive".into()),
                (2, "LATE NIGHT".into()),
                (3, "Chores".into()),
            ],
            " late ",
        );
        assert_eq!(
            found,
            vec![(1, "Late Drive".into()), (2, "LATE NIGHT".into())]
        );
        assert!(matching_playlists(&[(1, "Late".into())], "").is_empty());
    }
}
