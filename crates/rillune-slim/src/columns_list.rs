//! The list of the Columns design, without anything that draws it: the songs in as little
//! memory as they need, the order they stand in, the headers over records, the tree of
//! facets, what is chosen, and which lines are on screen.
//!
//! A library of 50,000 songs is kept as short rows whose artist, record, codec and source are
//! shared between them; the whole `Track` is read from the library when one is played.

use crate::songs::clock;
use rillune_core::model::{Credit, Track};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

/// How tall a song's line and a record's header are.
pub(crate) const ROW: i32 = 24;
pub(crate) const HEADER: i32 = 54;
/// The genre a song is filed under when its file names none.
pub(crate) const NO_GENRE: &str = "(no genre)";

/// One song as the list knows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub id: Box<str>,
    pub title: Box<str>,
    pub artist: Arc<str>,
    /// The service's id of the artist, and everybody the song is credited to when there are
    /// several, for the links their names are.
    pub artist_id: Arc<str>,
    pub credits: Option<Arc<[Credit]>>,
    pub album: Arc<str>,
    pub codec: Arc<str>,
    pub source: Arc<str>,
    /// Read from the file's tags when the Genre facet is opened.
    pub genre: Option<Arc<str>>,
    pub duration: f32,
    pub kbps: u32,
    pub rate: u32,
    pub plays: u32,
    pub added: u64,
}

/// Words that many songs share are kept once, and so are those who made a record together.
#[derive(Default)]
pub(crate) struct Shared {
    words: HashSet<Arc<str>>,
    credits: HashMap<String, Arc<[Credit]>>,
}
impl Shared {
    pub fn of(&mut self, text: &str) -> Arc<str> {
        if let Some(known) = self.words.get(text) {
            return known.clone();
        }
        let new: Arc<str> = text.into();
        self.words.insert(new.clone());
        new
    }
    fn all(&mut self, credits: &[Credit]) -> Option<Arc<[Credit]>> {
        if credits.is_empty() {
            return None;
        }
        let key = credits.iter().map(|c| format!("{}\u{1}{}", c.name, c.id)).collect::<Vec<_>>().join("\u{2}");
        Some(self.credits.entry(key).or_insert_with(|| credits.into()).clone())
    }
}

impl Row {
    pub fn new(t: &Track, plays: u32, words: &mut Shared) -> Self {
        Self {
            id: t.id.as_str().into(),
            title: t.title.as_str().into(),
            artist: words.of(t.artist.trim()),
            artist_id: words.of(&t.artist_id),
            credits: words.all(&t.credits),
            album: words.of(t.album.trim()),
            codec: words.of(&t.codec.to_uppercase()),
            source: words.of(&t.source),
            genre: None,
            duration: t.duration.max(0.) as f32,
            kbps: kbps(t.bitrate),
            rate: t.sample_rate,
            plays,
            added: t.modified,
        }
    }
    /// Whether it is by an artist: by them alone, or by them among others.
    fn by(&self, artist: &str) -> bool {
        *self.artist == *artist || self.credits.iter().flat_map(|all| all.iter()).any(|c| c.name.trim() == artist)
    }
    /// Those who made it, as a song has them.
    pub fn makers(&self) -> Track {
        Track { artist: self.artist.to_string(), artist_id: self.artist_id.to_string(), credits: self.credits.as_deref().unwrap_or_default().to_vec(), ..Track::default() }
    }
    fn genre(&self) -> &str {
        self.genre.as_deref().unwrap_or(NO_GENRE)
    }
}
pub(crate) fn rows(tracks: &[Track], plays: &HashMap<String, u32>) -> Vec<Row> {
    let mut words = Shared::default();
    tracks.iter().map(|t| Row::new(t, plays.get(&t.id).copied().unwrap_or(t.plays), &mut words)).collect()
}

/// A bitrate in kbps whether the service gave bits or kilobits.
pub(crate) fn kbps(bitrate: u32) -> u32 {
    if bitrate >= 10_000 { bitrate / 1000 } else { bitrate }
}

/// A length in words: "3 min 20 sec", "2 hr 5 min".
pub(crate) fn length(seconds: f64) -> String {
    let total = seconds.max(0.).round() as u64;
    let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
    match (hours, minutes) {
        (0, 0) => format!("{secs} sec"),
        (0, m) => format!("{m} min {secs} sec"),
        (h, m) => format!("{h} hr {m} min"),
    }
}

/// The words in one cell.
pub(crate) fn cell(key: &str, row: &Row, number: usize) -> String {
    match key {
        "index" => number.to_string(),
        "title" => row.title.to_string(),
        "artist" => row.artist.to_string(),
        "album" => row.album.to_string(),
        "duration" if row.duration > 0. => clock(f64::from(row.duration)),
        "codec" => row.codec.to_string(),
        "bitrate" if row.kbps > 0 => format!("{} kbps", row.kbps),
        "rate" if row.rate > 0 => format!("{:.1} kHz", f64::from(row.rate) / 1000.),
        "plays" if row.plays > 0 => row.plays.to_string(),
        "added" => rillune_core::stats::date(row.added),
        "source" => row.source.to_string(),
        _ => String::new(),
    }
}

/// What narrows the list: any of a genre, an artist and a record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facet {
    pub genre: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}
impl Facet {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    fn takes(&self, row: &Row) -> bool {
        self.genre.as_ref().is_none_or(|g| row.genre() == g)
            && self.artist.as_ref().is_none_or(|a| row.by(a))
            && self.album.as_ref().is_none_or(|a| *row.album == **a)
    }
}

/// One line of the list: the header of a record, or a song by its place in the source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Entry {
    Header(u32),
    Song(u32),
}
/// A record of two songs or more that stand together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Group {
    pub first: u32,
    pub count: u32,
    pub seconds: f64,
}

/// The list as it is drawn, with the songs in the order they are read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Built {
    pub entries: Vec<Entry>,
    pub groups: Vec<Group>,
    /// Songs by their place in the source, in the order they are shown.
    pub order: Vec<u32>,
    /// Where each song of the source stands in that order; `NOWHERE` when it is not shown.
    place: Vec<u32>,
    /// How far down each line begins, and where the last one ends.
    tops: Vec<i32>,
}
const NOWHERE: u32 = u32::MAX;

/// Build the list: narrow it by the facet, sort it by the column asked for, and put songs of
/// one record that follow each other under a header.
pub(crate) fn build(rows: &[Row], facet: &Facet, sort: &str, descending: bool, grouped: bool) -> Built {
    let mut order: Vec<u32> = (0..rows.len() as u32).filter(|&i| facet.takes(&rows[i as usize])).collect();
    // Within one artist or record the songs keep their own order.
    let text = |order: &mut Vec<u32>, of: &dyn Fn(&Row) -> String| {
        let mut keyed: Vec<(String, u32)> = order.iter().map(|&i| (of(&rows[i as usize]), i)).collect();
        keyed.sort_unstable();
        *order = keyed.into_iter().map(|(_, i)| i).collect();
    };
    let number = |order: &mut Vec<u32>, of: &dyn Fn(&Row) -> f64| {
        order.sort_unstable_by(|&a, &b| of(&rows[a as usize]).total_cmp(&of(&rows[b as usize])).then(a.cmp(&b)));
    };
    let sorted = match sort {
        "title" => { text(&mut order, &|r| r.title.to_lowercase()); true }
        "artist" => { text(&mut order, &|r| r.artist.to_lowercase()); true }
        "album" => { text(&mut order, &|r| r.album.to_lowercase()); true }
        "codec" => { text(&mut order, &|r| r.codec.to_lowercase()); true }
        "source" => { text(&mut order, &|r| r.source.to_lowercase()); true }
        "duration" => { number(&mut order, &|r| f64::from(r.duration)); true }
        "bitrate" => { number(&mut order, &|r| f64::from(r.kbps)); true }
        "rate" => { number(&mut order, &|r| f64::from(r.rate)); true }
        "plays" => { number(&mut order, &|r| f64::from(r.plays)); true }
        "added" => { number(&mut order, &|r| r.added as f64); true }
        _ => false,
    };
    if sorted && descending {
        order.reverse();
    }
    let mut built = Built { place: vec![NOWHERE; rows.len()], entries: Vec::with_capacity(order.len()), tops: Vec::with_capacity(order.len() + 1), ..Built::default() };
    let mut top = 0;
    let mut at = 0;
    while at < order.len() {
        let first = &rows[order[at] as usize];
        let mut end = at + 1;
        if grouped {
            while end < order.len() {
                let next = &rows[order[end] as usize];
                if next.album != first.album || next.artist != first.artist {
                    break;
                }
                end += 1;
            }
        }
        // A record of one song gets no header: in a streamed library nearly every song is
        // its own "record", and a header over each would bury the list.
        if grouped && end - at >= 2 {
            built.entries.push(Entry::Header(built.groups.len() as u32));
            built.tops.push(top);
            top += HEADER;
            built.groups.push(Group {
                first: order[at],
                count: (end - at) as u32,
                seconds: order[at..end].iter().map(|&i| f64::from(rows[i as usize].duration)).sum(),
            });
        }
        for (n, &index) in order[at..end].iter().enumerate() {
            built.place[index as usize] = (at + n) as u32;
            built.entries.push(Entry::Song(index));
            built.tops.push(top);
            top += ROW;
        }
        at = end;
    }
    built.tops.push(top);
    built.order = order;
    built
}

impl Built {
    /// How tall all of it is.
    pub fn tall(&self) -> i32 {
        self.tops.last().copied().unwrap_or(0)
    }
    pub fn top(&self, entry: usize) -> i32 {
        self.tops.get(entry).copied().unwrap_or(0)
    }
    /// Where a song of the source stands among those shown.
    pub fn place_of(&self, index: u32) -> Option<usize> {
        self.place.get(index as usize).copied().filter(|p| *p != NOWHERE).map(|p| p as usize)
    }
    /// The line `y` below the top of the list falls on.
    pub fn at(&self, y: i32) -> Option<usize> {
        if y < 0 || y >= self.tall() {
            return None;
        }
        Some(self.tops.partition_point(|t| *t <= y) - 1)
    }
    pub fn entry_of(&self, index: u32) -> Option<usize> {
        // Lines stand in the order of the songs, with headers between them.
        let place = self.place_of(index)?;
        let mut at = place;
        let mut headers = self.groups_before(at);
        while at != place + headers {
            at = place + headers;
            headers = self.groups_before(at);
        }
        // A header may stand right on it.
        while matches!(self.entries.get(at), Some(Entry::Header(_))) {
            at += 1;
        }
        (self.entries.get(at) == Some(&Entry::Song(index))).then_some(at)
    }
    /// How many headers stand before a line.
    fn groups_before(&self, entry: usize) -> usize {
        // tops tell: every line before it is a song's height but for the headers.
        ((self.top(entry.min(self.entries.len())) - entry.min(self.entries.len()) as i32 * ROW) / (HEADER - ROW)) as usize
    }
}

// ------------------------------------------------------------------ the tree

/// One row of the facets tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FacetRow {
    pub depth: u8,
    pub label: String,
    pub count: usize,
    pub facet: Facet,
    /// The key that opens and closes it, when it has children.
    pub branch: Option<String>,
    pub open: bool,
}

/// What the tree is made from: every value with how many songs it has, and what is in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Branches {
    all: usize,
    mode: String,
    tops: Vec<(String, usize, Vec<(String, usize)>)>,
}
/// The values of a mode: Genre (genres, then their artists), Artist (artists, then their
/// records) or Album (records).
pub(crate) fn branches(rows: &[Row], mode: &str) -> Branches {
    let mut tops: BTreeMap<&str, (usize, BTreeMap<&str, usize>)> = BTreeMap::new();
    for row in rows {
        let (top, child) = match mode {
            "Genre" => (row.genre(), Some(&*row.artist)),
            "Album" => (&*row.album, None),
            _ => (&*row.artist, Some(&*row.album)),
        };
        if top.is_empty() {
            continue;
        }
        let entry = tops.entry(top).or_default();
        entry.0 += 1;
        if let Some(child) = child.filter(|c| !c.is_empty()) {
            *entry.1.entry(child).or_default() += 1;
        }
    }
    let mut tops: Vec<_> = tops
        .into_iter()
        .map(|(top, (count, children))| {
            let mut kids: Vec<(String, usize)> = children.into_iter().map(|(c, n)| (c.to_owned(), n)).collect();
            kids.sort_by_cached_key(|(c, _)| c.to_lowercase());
            (top.to_owned(), count, kids)
        })
        .collect();
    tops.sort_by_cached_key(|(top, ..)| top.to_lowercase());
    Branches { all: rows.len(), mode: mode.to_owned(), tops }
}
/// The rows of the tree. The filter keeps the values whose name holds it, and a branch whose
/// child does.
pub(crate) fn facet_tree(from: &Branches, filter: &str, open: &HashSet<String>) -> Vec<FacetRow> {
    let filter = filter.trim().to_lowercase();
    let mode = from.mode.as_str();
    let mut out = vec![FacetRow { depth: 0, label: "All".into(), count: from.all, facet: Facet::default(), branch: None, open: false }];
    for (top, count, children) in &from.tops {
        let matches_top = filter.is_empty() || top.to_lowercase().contains(&filter);
        let kids: Vec<&(String, usize)> = children.iter().filter(|(child, _)| matches_top || child.to_lowercase().contains(&filter)).collect();
        if !matches_top && kids.is_empty() {
            continue;
        }
        let branch = (!kids.is_empty()).then(|| format!("{mode}\u{1}{top}"));
        let is_open = branch.as_ref().is_some_and(|b| open.contains(b)) || (!filter.is_empty() && !matches_top);
        let value = Some(top.clone());
        let facet = match mode {
            "Genre" => Facet { genre: value, ..Facet::default() },
            "Album" => Facet { album: value, ..Facet::default() },
            _ => Facet { artist: value, ..Facet::default() },
        };
        out.push(FacetRow { depth: 0, label: top.clone(), count: *count, facet: facet.clone(), branch, open: is_open });
        if is_open {
            out.extend(kids.into_iter().map(|(child, n)| {
                let mut nested = facet.clone();
                if mode == "Genre" {
                    nested.artist = Some(child.clone());
                } else {
                    nested.album = Some(child.clone());
                }
                FacetRow { depth: 1, label: child.clone(), count: *n, facet: nested, branch: None, open: false }
            }));
        }
    }
    out
}

// ------------------------------------------------------------------ what is chosen

/// The songs that are chosen, the one the keyboard is on, and where a choice with Shift
/// began. All by place in the source; another list starts with a new one of these.
#[derive(Clone, Debug, Default)]
pub(crate) struct Selection {
    chosen: Vec<bool>,
    count: usize,
    pub cursor: Option<u32>,
    anchor: Option<u32>,
}
impl Selection {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn holds(&self, index: u32) -> bool {
        self.chosen.get(index as usize).copied().unwrap_or(false)
    }
    fn put(&mut self, index: u32, on: bool) {
        let index = index as usize;
        if index >= self.chosen.len() {
            self.chosen.resize(index + 1, false);
        }
        if self.chosen[index] != on {
            self.chosen[index] = on;
            if on { self.count += 1 } else { self.count -= 1 }
        }
    }
    fn none(&mut self) {
        self.chosen.clear();
        self.count = 0;
    }
    /// Choose a song: alone, toggled with Ctrl, or as a range with Shift.
    pub fn choose(&mut self, built: &Built, index: u32, toggle: bool, range: bool) {
        if range && let (Some(a), Some(b)) = (self.anchor.and_then(|a| built.place_of(a)), built.place_of(index)) {
            if !toggle {
                self.none();
            }
            for &i in &built.order[a.min(b)..=a.max(b)] {
                self.put(i, true);
            }
        } else if toggle {
            self.put(index, !self.holds(index));
            self.anchor = Some(index);
        } else {
            self.none();
            self.put(index, true);
            self.anchor = Some(index);
        }
        self.cursor = Some(index);
    }
    pub fn all(&mut self, built: &Built) {
        self.none();
        for &i in &built.order {
            self.put(i, true);
        }
    }
    /// Whether something holds for every song that is chosen, and the one the keys are on.
    pub fn all_of(&self, holds: impl Fn(usize) -> bool) -> bool {
        self.chosen.iter().enumerate().filter(|(_, on)| **on).all(|(i, _)| holds(i)) && self.cursor.is_none_or(|c| holds(c as usize))
    }
    /// The chosen songs in the order they are shown.
    pub fn songs(&self, built: &Built) -> Vec<u32> {
        built.order.iter().copied().filter(|i| self.holds(*i)).collect()
    }
    /// The song a key that moves lands on.
    pub fn step(&self, built: &Built, to: Step) -> Option<u32> {
        const PAGE: usize = 20;
        let last = built.order.len().checked_sub(1)?;
        let at = self.cursor.and_then(|c| built.place_of(c));
        let place = match to {
            Step::Home => 0,
            Step::End => last,
            Step::Down => at.map_or(0, |a| (a + 1).min(last)),
            Step::Up => at.map_or(0, |a| a.saturating_sub(1)),
            Step::PageDown => at.map_or(0, |a| (a + PAGE).min(last)),
            Step::PageUp => at.map_or(0, |a| a.saturating_sub(PAGE)),
        };
        built.order.get(place).copied()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

// ------------------------------------------------------------------ what is on screen

/// How far a list may be scrolled.
pub(crate) fn hold(scroll: i32, tall: i32, room: i32) -> i32 {
    scroll.clamp(0, (tall - room).max(0))
}
/// The scroll that brings a line into view, moving no further than it must.
pub(crate) fn reveal(scroll: i32, top: i32, high: i32, room: i32) -> i32 {
    if top < scroll {
        top
    } else if top + high > scroll + room {
        top + high - room
    } else {
        scroll
    }
}
/// The lines on screen, each with the slot of the window it is drawn in. A line keeps its
/// slot for as long as it is on screen, so scrolling only makes the lines that come in.
pub(crate) fn slots(first: usize, last: usize, slots: usize) -> impl Iterator<Item = (usize, usize)> {
    (first..last.max(first)).take(slots).map(move |entry| (entry % slots.max(1), entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, album: &str, duration: f64) -> Track {
        Track { id: title.into(), title: title.into(), artist: artist.into(), album: album.into(), duration, ..Track::default() }
    }
    fn library() -> Vec<Row> {
        rows(
            &[song("b", "Kai", "First", 100.), song("a", "Kai", "First", 50.), song("c", "Zara", "Second", 30.), song("d", "Kai", "Third", 10.)],
            &HashMap::new(),
        )
    }
    fn plain(rows: &[Row]) -> Built {
        build(rows, &Facet::default(), "", false, false)
    }

    #[test]
    fn consecutive_songs_of_a_record_share_one_header() {
        let tracks = library();
        let built = build(&tracks, &Facet::default(), "", false, true);
        // Records of one song are listed without a header.
        assert_eq!(built.groups, [Group { first: 0, count: 2, seconds: 150. }]);
        assert_eq!(built.entries.len(), 5);
        assert_eq!(built.entry_of(2), Some(3));
        assert_eq!((0..4).map(|i| built.entry_of(i).unwrap()).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn a_column_sorts_both_ways_and_a_facet_narrows() {
        let tracks = library();
        assert_eq!(build(&tracks, &Facet::default(), "title", false, false).order, [1, 0, 2, 3]);
        assert_eq!(build(&tracks, &Facet::default(), "title", true, false).order, [3, 2, 0, 1]);
        assert_eq!(build(&tracks, &Facet::default(), "duration", true, false).order, [0, 1, 2, 3]);
        assert_eq!(build(&tracks, &Facet::default(), "index", true, false).order, [0, 1, 2, 3], "the list's own order");
        let kai = Facet { artist: Some("Kai".into()), ..Facet::default() };
        let only = build(&tracks, &kai, "", false, false);
        assert_eq!(only.order, [0, 1, 3]);
        assert_eq!((only.place_of(2), only.entry_of(2)), (None, None));
    }

    #[test]
    fn a_song_by_several_is_found_by_each_of_them() {
        let credit = |name: &str, id: &str| Credit { name: name.into(), id: id.into() };
        let both = |title: &str| Track { credits: vec![credit("Kai", "UC1"), credit("Zara", "")], ..song(title, "Kai & Zara", "", 60.) };
        let tracks = rows(&[both("a"), both("b"), song("c", "Zara", "", 60.), song("d", "Kais", "", 60.)], &HashMap::new());
        let of = |name: &str| build(&tracks, &Facet { artist: Some(name.into()), ..Facet::default() }, "", false, false).order;
        assert_eq!((of("Kai"), of("Zara"), of("Kai & Zara")), (vec![0, 1], vec![0, 1, 2], vec![0, 1]));
        let (one, two) = (tracks[0].credits.clone().unwrap(), tracks[1].credits.clone().unwrap());
        assert!(Arc::ptr_eq(&one, &two), "the same two are kept once");
        assert_eq!(tracks[0].makers().credited(), [credit("Kai", "UC1"), credit("Zara", "")]);
        assert_eq!(tracks[2].makers().credited(), [credit("Zara", "")]);
    }

    #[test]
    fn the_tree_opens_artists_into_records_and_the_filter_finds_children() {
        let from = branches(&library(), "Artist");
        let labels = |rows: &[FacetRow]| rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>();
        let mut open = HashSet::new();
        assert_eq!(labels(&facet_tree(&from, "", &open)), ["All", "Kai", "Zara"]);
        open.insert("Artist\u{1}Kai".to_string());
        let opened = facet_tree(&from, "", &open);
        assert_eq!(
            opened.iter().map(|r| (r.depth, r.label.as_str())).collect::<Vec<_>>(),
            [(0, "All"), (0, "Kai"), (1, "First"), (1, "Third"), (0, "Zara")]
        );
        assert_eq!(opened[2].facet.album.as_deref(), Some("First"));
        assert_eq!((opened[0].count, opened[1].count, opened[2].count), (4, 3, 2));
        // A filter that only a record matches opens its artist to show it.
        assert_eq!(labels(&facet_tree(&from, "thi", &HashSet::new())), ["All", "Kai", "Third"]);
    }

    #[test]
    fn genres_file_songs_once_they_are_read() {
        let mut tracks = library();
        assert_eq!(facet_tree(&branches(&tracks, "Genre"), "", &HashSet::new())[1].label, NO_GENRE);
        tracks[2].genre = Some("Folk".into());
        let tree = facet_tree(&branches(&tracks, "Genre"), "", &HashSet::new());
        assert_eq!(tree.iter().map(|r| (r.label.as_str(), r.count)).collect::<Vec<_>>(), [("All", 4), (NO_GENRE, 3), ("Folk", 1)]);
        assert_eq!(build(&tracks, &tree[2].facet, "", false, true).order, [2]);
    }

    #[test]
    fn cells_and_dates_read_cleanly() {
        let mut t = song("x", " Kai ", "First", 125.);
        t.bitrate = 320_000;
        t.sample_rate = 44_100;
        t.codec = "flac".into();
        t.modified = 1_795_804_232;
        let row = &rows(&[t], &HashMap::from([("x".to_owned(), 0)]))[0];
        for (key, words) in [("index", "7"), ("artist", "Kai"), ("duration", "2:05"), ("bitrate", "320 kbps"), ("rate", "44.1 kHz"), ("plays", ""), ("codec", "FLAC"), ("added", "2026-11-27")] {
            assert_eq!(cell(key, row, 7), words, "{key}");
        }
        assert_eq!(length(59.6), "1 min 0 sec");
        assert_eq!(length(7500.), "2 hr 5 min");
        assert_eq!(length(9.), "9 sec");
    }

    /// Click, Ctrl and Shift, as a file list has them.
    #[test]
    fn songs_are_chosen_alone_with_ctrl_and_with_shift() {
        let tracks = library();
        let built = build(&tracks, &Facet::default(), "title", false, true); // a b c d = 1 0 2 3
        let mut s = Selection::default();
        s.choose(&built, 0, false, false);
        assert_eq!((s.songs(&built), s.cursor), (vec![0], Some(0)));
        s.choose(&built, 3, false, true);
        assert_eq!(s.songs(&built), [0, 2, 3], "a range follows the order on screen");
        s.choose(&built, 1, false, true);
        assert_eq!(s.songs(&built), [1, 0], "and turns round where it began");
        s.choose(&built, 3, true, false);
        assert_eq!((s.songs(&built), s.len()), (vec![1, 0, 3], 3));
        s.choose(&built, 0, true, false);
        assert_eq!(s.songs(&built), [1, 3], "Ctrl on a chosen one lets it go");
        s.choose(&built, 2, true, true);
        assert_eq!(s.songs(&built), [1, 0, 2, 3], "Ctrl and Shift add a range");
        s.choose(&built, 2, false, false);
        assert_eq!((s.len(), s.holds(2)), (1, true));
        s.all(&built);
        assert_eq!(s.len(), 4);
        s.clear();
        assert_eq!((s.len(), s.cursor), (0, None));
        // Shift with nothing begun is a plain choice.
        s.choose(&built, 2, false, true);
        assert_eq!(s.songs(&built), [2]);
    }

    #[test]
    fn the_keys_move_over_what_is_shown_and_stop_at_its_ends() {
        let tracks: Vec<Track> = (0..50).map(|n| song(&format!("{n:02}"), "A", &format!("{}", n / 5), 60.)).collect();
        let tracks = rows(&tracks, &HashMap::new());
        let built = build(&tracks, &Facet::default(), "title", true, true); // 49 .. 0
        let mut s = Selection::default();
        assert_eq!(s.step(&built, Step::Down), Some(49), "from nowhere a key begins at the top");
        let mut go = |to: Step, range: bool| {
            let to = s.step(&built, to).unwrap();
            s.choose(&built, to, false, range);
            (to, s.len())
        };
        assert_eq!(go(Step::Down, false), (49, 1));
        assert_eq!(go(Step::Down, true), (48, 2));
        assert_eq!(go(Step::PageDown, true), (28, 22));
        assert_eq!(go(Step::PageUp, false), (48, 1));
        assert_eq!(go(Step::End, true), (0, 49));
        assert_eq!(go(Step::Down, false), (0, 1));
        assert_eq!(go(Step::Home, false), (49, 1));
        assert_eq!(go(Step::Up, false), (49, 1));
        assert_eq!(Selection::default().step(&plain(&[]), Step::End), None, "an empty list has nowhere to go");
    }

    #[test]
    fn a_place_on_screen_is_a_line_and_every_song_knows_its_own() {
        let tracks = library();
        let built = build(&tracks, &Facet::default(), "", false, true);
        assert_eq!(built.tall(), HEADER + 4 * ROW);
        assert_eq!((built.at(0), built.at(53), built.at(54), built.at(78), built.at(-1), built.at(built.tall())), (Some(0), Some(0), Some(1), Some(2), None, None));
        for shape in [true, false] {
            for sort in ["", "title", "artist", "duration"] {
                let built = build(&tracks, &Facet::default(), sort, true, shape);
                for (entry, e) in built.entries.iter().enumerate() {
                    if let Entry::Song(i) = e {
                        assert_eq!(built.entry_of(*i), Some(entry), "{sort} {shape}");
                    }
                    assert_eq!(built.at(built.top(entry)), Some(entry));
                }
            }
        }
    }

    #[test]
    fn a_line_keeps_its_slot_while_it_is_on_screen() {
        let before: HashMap<usize, usize> = slots(10, 18, 10).map(|(s, e)| (e, s)).collect();
        for (slot, entry) in slots(13, 21, 10) {
            assert!(slot < 10 && before.get(&entry).is_none_or(|b| *b == slot));
        }
        let mut seen: Vec<usize> = slots(13, 23, 10).map(|(s, _)| s).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..10).collect::<Vec<_>>(), "no two lines share one");
        assert_eq!((hold(-5, 100, 40), hold(500, 100, 40), hold(9, 30, 40)), (0, 60, 0));
        assert_eq!((reveal(50, 20, 24, 100), reveal(0, 90, 24, 100), reveal(10, 40, 24, 100)), (20, 14, 10));
    }

    /// The list of a very large library is made in a moment and finds a line at once.
    #[test]
    fn fifty_thousand_songs_are_sorted_and_found() {
        let tracks: Vec<Track> = (0..50_000)
            .map(|n| song(&format!("Song {}", (n * 7919) % 50_000), &format!("Artist {}", n / 40), &format!("Record {}", n / 10), 200.))
            .collect();
        let tracks = rows(&tracks, &HashMap::new());
        let began = std::time::Instant::now();
        let built = build(&tracks, &Facet::default(), "artist", false, true);
        assert_eq!(built.entries.len(), 55_000);
        assert_eq!(built.tall(), 50_000 * ROW + 5_000 * HEADER);
        for i in (0..50_000).step_by(97) {
            let entry = built.entry_of(i).unwrap();
            assert_eq!(built.entries[entry], Entry::Song(i));
        }
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }
}
