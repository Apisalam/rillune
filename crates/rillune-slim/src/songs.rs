//! A song list for Slint that builds its rows only when they are drawn.
//!
//! `ListView` asks for the rows on screen and a few around them, so a library of
//! thousands of songs costs the covers of a screenful. The tracks themselves stay
//! plain `Track`s here; a row becomes a `Song`, cover and all, on request.

use crate::{Song, covers::Covers};
use rillune_core::model::Track;
use slint::{Model, ModelNotify, ModelTracker, SharedString};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

/// How TIDAL has a song, in TIDAL's own words, for the badge on a TIDAL row.
fn tidal_badge(quality: &str) -> &'static str {
    let tags = quality.to_ascii_uppercase();
    if tags.contains("HIRES") || tags.contains("ATMOS") || tags.contains("MAX") {
        "HI-RES"
    } else if tags.contains("LOSSLESS") {
        "LOSSLESS"
    } else if tags.contains("HIGH") {
        "HIGH"
    } else {
        ""
    }
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub struct SongModel {
    tracks: RefCell<Vec<Track>>,
    playing: RefCell<String>,
    /// The rows chosen, and the most plays any of them has.
    chosen: RefCell<BTreeSet<usize>>,
    top: Cell<u32>,
    covers: Rc<RefCell<Covers>>,
    size: u32,
    /// Whether a TIDAL song is already in the library, worked out once per song.
    have: RefCell<HashMap<String, SharedString>>,
    notify: ModelNotify,
}

impl SongModel {
    /// `size` is how wide the rows draw their covers.
    pub fn new(covers: Rc<RefCell<Covers>>, size: u32) -> Rc<Self> {
        Rc::new(Self {
            tracks: RefCell::new(Vec::new()),
            playing: RefCell::new(String::new()),
            chosen: RefCell::default(),
            top: Cell::new(0),
            covers,
            size,
            have: RefCell::default(),
            notify: ModelNotify::default(),
        })
    }

    pub fn set(&self, tracks: Vec<Track>) {
        // The same songs again (a cover has come) keep what is chosen of them, and only the rows
        // that are different are made again.
        let same = {
            let old = self.tracks.borrow();
            old.len() == tracks.len() && old.iter().zip(&tracks).all(|(a, b)| a.id == b.id)
        };
        let top = tracks.iter().map(|t| t.plays).max().unwrap_or(0);
        let shares = self.top.replace(top) != top;
        let old = self.tracks.replace(tracks);
        let had = !std::mem::take(&mut *self.have.borrow_mut()).is_empty();
        if !same {
            self.chosen.borrow_mut().clear();
            self.notify.reset();
            return;
        }
        // A song without a cover may have one by now, which it does not say itself.
        let other: Vec<usize> = self.tracks.borrow().iter().zip(&old).enumerate().filter(|(_, (new, old))| shares || had || new.cover.is_none() || new != old).map(|(i, _)| i).collect();
        for row in other {
            self.notify.row_changed(row);
        }
    }

    pub fn chosen(&self) -> Vec<usize> {
        self.chosen.borrow().iter().copied().collect()
    }

    /// Choose these rows and no others.
    pub fn choose(&self, rows: &[usize]) {
        let n = self.tracks.borrow().len();
        let new: BTreeSet<usize> = rows.iter().copied().filter(|r| *r < n).collect();
        let old = self.chosen.replace(new.clone());
        for row in old.symmetric_difference(&new) {
            if *row < n {
                self.notify.row_changed(*row);
            }
        }
    }

    /// Which songs, in which order, as one number.
    pub fn stamp(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut all = DefaultHasher::new();
        self.tracks.borrow().iter().for_each(|t| t.id.hash(&mut all));
        all.finish()
    }

    pub fn tracks(&self) -> Vec<Track> {
        self.tracks.borrow().clone()
    }

    pub fn get(&self, row: usize) -> Option<Track> {
        self.tracks.borrow().get(row).cloned()
    }

    /// Mark the song now playing, redrawing only the rows that change.
    pub fn set_playing(&self, id: &str) {
        let old = self.playing.replace(id.to_owned());
        if old == id {
            return;
        }
        let rows: Vec<usize> = self
            .tracks
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.id == old || t.id == id)
            .map(|(i, _)| i)
            .collect();
        for row in rows {
            self.notify.row_changed(row);
        }
    }

    /// Draw every row again.
    pub fn refresh(&self) {
        self.notify.reset();
    }

    /// Change every copy of one song in the list (a like, a cover that arrived).
    pub fn update(&self, id: &str, change: impl Fn(&mut Track)) {
        let mut rows = Vec::new();
        for (i, t) in self.tracks.borrow_mut().iter_mut().enumerate() {
            if t.id == id {
                change(t);
                rows.push(i);
            }
        }
        for row in rows {
            self.notify.row_changed(row);
        }
    }

    /// Whether this TIDAL song is already in the library, and how its copy compares; blank
    /// for anything that is not a TIDAL song. Worked out once, then kept.
    fn have_of(&self, t: &Track) -> SharedString {
        if !rillune_core::source::tidal::is_tidal(t) {
            return SharedString::default();
        }
        if let Some(v) = self.have.borrow().get(&t.id) {
            return v.clone();
        }
        let v: SharedString = match rillune_core::better::have(t) {
            rillune_core::better::Have::Yes => "yes".into(),
            rillune_core::better::Have::Lesser => "better".into(),
            rillune_core::better::Have::No => SharedString::default(),
        };
        self.have.borrow_mut().insert(t.id.clone(), v.clone());
        v
    }

    fn song(&self, row: usize, t: &Track) -> Song {
        let cover = self.covers.borrow_mut().of(t, self.size);
        let by = crate::artists::names(t);
        Song {
            title: SharedString::from(t.title.as_str()),
            artist: by.artist,
            artist_id: by.id,
            known: by.known,
            artists: by.artists,
            album: SharedString::from(t.album.as_str()),
            length: if t.duration > 0. { clock(t.duration).into() } else { SharedString::default() },
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
            playing: *self.playing.borrow() == t.id,
            liked: t.liked,
            chosen: self.chosen.borrow().contains(&row),
            share: if self.top.get() > 0 { t.plays as f32 / self.top.get() as f32 } else { 0. },
            count: crate::shared(&crate::plural(t.plays as usize, "play")),
            plays: if t.plays > 0 { crate::grouped(t.plays as usize).into() } else { SharedString::default() },
            badge: if rillune_core::source::tidal::is_tidal(t) { tidal_badge(&t.quality).into() } else { SharedString::default() },
            have: self.have_of(t),
        }
    }
}

impl Model for SongModel {
    type Data = Song;

    fn row_count(&self) -> usize {
        self.tracks.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<Song> {
        let track = self.tracks.borrow().get(row).cloned()?;
        Some(self.song(row, &track))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track { id: id.into(), title: format!("Song {id}"), artist: "Someone".into(), duration: 125., ..Track::default() }
    }

    #[test]
    fn rows_are_built_on_request_and_mark_the_song_playing() {
        let model = SongModel::new(Rc::new(RefCell::new(Covers::default())), crate::covers::ROW);
        model.set(vec![track("a"), track("b"), track("c")]);
        assert_eq!(model.row_count(), 3);
        model.set_playing("b");
        let row = model.row_data(1).unwrap();
        assert!(row.playing && !row.has_cover);
        assert_eq!(row.length.as_str(), "2:05");
        assert!(!model.row_data(0).unwrap().playing);
        model.update("c", |t| t.liked = true);
        assert!(model.row_data(2).unwrap().liked);
        assert!(model.row_data(3).is_none());
    }

    #[test]
    fn a_tidal_row_wears_its_quality_badge_and_only_a_tidal_row() {
        assert_eq!(tidal_badge("LOSSLESS HIRES_LOSSLESS"), "HI-RES");
        assert_eq!(tidal_badge("LOSSLESS"), "LOSSLESS");
        assert_eq!(tidal_badge("HIGH"), "HIGH");
        assert_eq!(tidal_badge(""), "");
        let model = SongModel::new(Rc::new(RefCell::new(Covers::default())), crate::covers::ROW);
        let mine = Track { id: "y".into(), source: "YouTube Music".into(), quality: "HIRES".into(), ..track("own") };
        let theirs = Track { id: "t".into(), source: rillune_core::source::tidal::SOURCE.into(), quality: "LOSSLESS".into(), ..track("tid") };
        model.set(vec![mine, theirs]);
        assert_eq!(model.row_data(0).unwrap().badge.as_str(), "", "a YouTube row wears no TIDAL badge");
        assert_eq!(model.row_data(1).unwrap().badge.as_str(), "LOSSLESS");
    }

    #[test]
    fn what_is_chosen_stays_chosen_until_the_songs_are_others() {
        let model = SongModel::new(Rc::new(RefCell::new(Covers::default())), crate::covers::ROW);
        model.set(vec![track("a"), track("b"), track("c")]);
        model.choose(&[2, 0, 9]);
        assert_eq!(model.chosen(), [0, 2]);
        model.set(vec![track("a"), track("b"), track("c")]);
        assert!(model.row_data(2).unwrap().chosen);
        model.set(vec![track("b"), track("a"), track("c")]);
        assert!(model.chosen().is_empty());
    }

    /// What a list is told while it is on screen.
    #[derive(Default)]
    struct Told {
        rows: RefCell<Vec<usize>>,
        whole: Cell<u32>,
    }
    impl slint::private_unstable_api::re_exports::ModelChangeListener for Told {
        fn row_changed(self: std::pin::Pin<&Self>, row: usize) {
            self.rows.borrow_mut().push(row);
        }
        fn row_added(self: std::pin::Pin<&Self>, _: usize, _: usize) {}
        fn row_removed(self: std::pin::Pin<&Self>, _: usize, _: usize) {}
        fn reset(self: std::pin::Pin<&Self>) {
            self.whole.set(self.whole.get() + 1);
        }
    }

    #[test]
    fn the_same_songs_again_make_only_what_is_different_again() {
        use slint::private_unstable_api::re_exports::ModelChangeListenerContainer;
        let model = SongModel::new(Rc::new(RefCell::new(Covers::default())), crate::covers::ROW);
        let with = |id: &str| Track { cover: Some("there.jpg".into()), ..track(id) };
        let told = Box::pin(ModelChangeListenerContainer::<Told>::default());
        model.model_tracker().attach_peer(told.as_ref().model_peer());
        model.set(vec![with("a"), with("b"), with("c")]);
        assert_eq!((told.whole.get(), told.rows.borrow().len()), (1, 0), "other songs are a new list");
        model.set(vec![with("a"), Track { liked: true, ..with("b") }, with("c")]);
        assert_eq!((told.whole.get(), told.rows.take()), (1, vec![1]), "a like is one row");
        model.set(vec![with("a"), Track { liked: true, ..with("b") }, with("c")]);
        assert_eq!((told.whole.get(), told.rows.take()), (1, vec![]), "the same is nothing");
        model.set(vec![with("b"), with("a"), with("c")]);
        assert_eq!(told.whole.get(), 2, "another order is a new list");
    }

    #[test]
    fn a_song_without_an_artist_still_says_who() {
        let model = SongModel::new(Rc::new(RefCell::new(Covers::default())), crate::covers::ROW);
        model.set(vec![Track { id: "x".into(), title: "Untitled".into(), ..Track::default() }]);
        let row = model.row_data(0).unwrap();
        assert_eq!(row.artist.as_str(), "Unknown artist");
        assert_eq!(row.length.as_str(), "", "an unknown length is left blank, not 0:00");
    }
}
