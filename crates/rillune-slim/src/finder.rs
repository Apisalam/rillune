//! The library's own songs for what is typed in the search box. They are looked up on a thread
//! that keeps the library open, so a letter shows at once however large the library is. Of
//! letters typed faster than it answers only the last is asked for, and an answer to anything
//! but what stands in the box is dropped.

use crate::{App, measure, prefs::Done};
use rillune_core::{model::Track, store::Store};
use std::{path::PathBuf, sync::mpsc};

/// The library is shown only when the service finds nothing, as a few songs to play.
const FEW: usize = 10;

#[derive(Default)]
pub(crate) struct Finder {
    ask: Option<mpsc::Sender<(u64, String)>>,
    /// The number of the last question, and whether it is still open.
    asked: u64,
    open: bool,
}

impl Finder {
    /// Whether an answer is on its way.
    pub(crate) fn busy(&self) -> bool {
        self.open
    }
    /// Nothing is asked for any more.
    pub(crate) fn forget(&mut self) {
        self.asked += 1;
        self.open = false;
    }
}

/// The songs a search finds, the same here and on the thread.
fn found(store: &Store, query: &str) -> Vec<Track> {
    store.page(query, "", "Title", 0, FEW).unwrap_or_default()
}

/// The last of the questions that wait: the others were typed over.
fn latest(first: (u64, String), more: &mpsc::Receiver<(u64, String)>) -> (u64, String) {
    more.try_iter().last().unwrap_or(first)
}

pub(crate) fn ask(app: &mut App, query: &str) {
    app.finder.asked += 1;
    let n = app.finder.asked;
    let Some(path) = app.store.path() else {
        let songs = found(&app.store, query);
        return show(app, songs);
    };
    app.finder.open = true;
    let mut question = (n, query.to_owned());
    if let Some(ask) = &app.finder.ask {
        match ask.send(question) {
            Ok(()) => return,
            // The thread is gone: another takes its place.
            Err(back) => question = back.0,
        }
    }
    let (ask, questions) = mpsc::channel();
    let _ = ask.send(question);
    app.finder.ask = Some(ask);
    let done = app.prefs.sender.clone();
    let _ = std::thread::Builder::new().name("slim-finder".into()).spawn(move || look(&path, &questions, &done));
}

fn look(path: &PathBuf, questions: &mpsc::Receiver<(u64, String)>, done: &mpsc::Sender<Done>) {
    let mut store = None;
    while let Ok(first) = questions.recv() {
        let (n, query) = latest(first, questions);
        if store.is_none() {
            store = Store::to_read(path).ok();
        }
        let songs = store.as_ref().map(|s| found(s, &query)).unwrap_or_default();
        let answer: Done = Box::new(move |_, app| {
            if n == app.finder.asked {
                app.finder.open = false;
                show(app, songs);
            }
        });
        if done.send(answer).is_err() {
            return;
        }
        crate::wake();
    }
}

fn show(app: &mut App, songs: Vec<Track>) {
    app.want_art(songs.iter().take(8));
    app.found_local.set(songs);
    app.found_local.set_playing(&app.last_track);
    measure::answered();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eleven milliseconds for each letter at fifty thousand songs, and several times that on a
    /// slow computer: none of it may be on the window's thread, and only the last letter counts.
    #[test]
    fn the_box_never_waits_for_the_library() {
        let (ask, questions) = mpsc::channel();
        for (n, word) in ["l", "la", "lan"].into_iter().enumerate() {
            ask.send((n as u64, word.to_owned())).unwrap();
        }
        let first = questions.recv().unwrap();
        assert_eq!(latest(first, &questions), (2, "lan".to_owned()));
        assert_eq!(latest((3, "lant".to_owned()), &questions), (3, "lant".to_owned()));
        let window = include_str!("lib.rs");
        let search = window.split("fn search_local(").nth(1).and_then(|t| t.split("\n}").next()).unwrap();
        assert!(search.contains("finder::ask(") && !search.contains("app.store."));
    }
}
