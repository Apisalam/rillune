//! A song list for Slint that builds its rows only when they are drawn.
//!
//! `ListView` asks for the rows on screen and a few around them, so a library of
//! thousands of songs costs the covers of a screenful. The tracks themselves stay
//! plain `Track`s here; a row becomes a `Song`, cover and all, on request.

use crate::{Song, covers::Covers};
use rillune_core::model::Track;
use slint::{Model, ModelNotify, ModelTracker, SharedString};
use std::{cell::RefCell, rc::Rc};

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub struct SongModel {
    tracks: RefCell<Vec<Track>>,
    playing: RefCell<String>,
    covers: Rc<RefCell<Covers>>,
    size: u32,
    notify: ModelNotify,
}

impl SongModel {
    /// `size` is how wide the rows draw their covers.
    pub fn new(covers: Rc<RefCell<Covers>>, size: u32) -> Rc<Self> {
        Rc::new(Self {
            tracks: RefCell::new(Vec::new()),
            playing: RefCell::new(String::new()),
            covers,
            size,
            notify: ModelNotify::default(),
        })
    }

    pub fn set(&self, tracks: Vec<Track>) {
        *self.tracks.borrow_mut() = tracks;
        self.notify.reset();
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

    fn song(&self, t: &Track) -> Song {
        let cover = self.covers.borrow_mut().get(t.cover.as_deref(), self.size);
        Song {
            title: SharedString::from(t.title.as_str()),
            artist: SharedString::from(if t.artist.is_empty() { "Unknown artist" } else { t.artist.as_str() }),
            album: SharedString::from(t.album.as_str()),
            length: if t.duration > 0. { clock(t.duration).into() } else { SharedString::default() },
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
            playing: *self.playing.borrow() == t.id,
            liked: t.liked,
            plays: if t.plays > 0 { crate::grouped(t.plays as usize).into() } else { SharedString::default() },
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
        Some(self.song(&track))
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
    fn a_song_without_an_artist_still_says_who() {
        let model = SongModel::new(Rc::new(RefCell::new(Covers::default())), crate::covers::ROW);
        model.set(vec![Track { id: "x".into(), title: "Untitled".into(), ..Track::default() }]);
        let row = model.row_data(0).unwrap();
        assert_eq!(row.artist.as_str(), "Unknown artist");
        assert_eq!(row.length.as_str(), "", "an unknown length is left blank, not 0:00");
    }
}
