//! Searching as it is typed: a new question never waits for an old one to be answered,
//! the first songs are shown while the rest are on their way, and what was asked before
//! is answered at once.

use crate::{
    model::Track,
    provider::{self, Tools},
    source::{Filter, http, ytm},
    work::Ticket,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// How long typing has to rest before the services are asked.
pub const SETTLE: Duration = Duration::from_millis(120);
/// How many answers are kept, and for how long.
const KEPT: usize = 40;
const FRESH: Duration = Duration::from_secs(15 * 60);

/// One answer, or the first part of one.
pub struct Found {
    pub query: String,
    pub tracks: Result<Vec<Track>, String>,
    /// Whether more is on its way.
    pub more: bool,
}

type Kept = VecDeque<(String, Instant, Vec<Track>)>;

pub struct Seek {
    latest: Arc<AtomicU64>,
    sender: mpsc::Sender<(u64, Found)>,
    answers: mpsc::Receiver<(u64, Found)>,
    kept: Arc<Mutex<Kept>>,
    /// Told when there is something to read.
    wake: fn(),
    warmed: Option<Instant>,
}

impl Seek {
    pub fn new(wake: fn()) -> Self {
        let (sender, answers) = mpsc::channel();
        Self { latest: Arc::default(), sender, answers, kept: Arc::default(), wake, warmed: None }
    }
    /// Open the connection before it is needed: the listener is about to type.
    pub fn warm(&mut self, source: &str) {
        if source != provider::MUSIC || self.warmed.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        self.warmed = Some(Instant::now());
        let _ = std::thread::Builder::new().name("rillune-warm".into()).spawn(|| {
            let _ = http::client().get("https://music.youtube.com/generate_204").timeout(Duration::from_secs(5)).send();
        });
    }
    /// Stop waiting for whatever was asked.
    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
    pub fn ask(&self, tools: Tools, query: &str, source: &str) {
        let version = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        let key = format!("{source}\n{}", query.trim().to_lowercase());
        let known = {
            let mut kept = self.kept.lock().unwrap_or_else(|p| p.into_inner());
            kept.retain(|(_, at, _)| at.elapsed() < FRESH);
            kept.iter().find(|(k, _, _)| *k == key).map(|(_, _, t)| t.clone())
        };
        let query = query.to_owned();
        if let Some(tracks) = known {
            let _ = self.sender.send((version, Found { query, tracks: Ok(tracks), more: false }));
            (self.wake)();
            return;
        }
        let (source, sender, kept, wake) = (source.to_owned(), self.sender.clone(), self.kept.clone(), self.wake);
        let ticket = Ticket::from_flag(self.latest.clone(), version);
        let _ = std::thread::Builder::new().name("rillune-seek".into()).spawn(move || {
            let say = |tracks: Result<Vec<Track>, String>, more: bool| {
                if !ticket.canceled() {
                    let _ = sender.send((version, Found { query: query.clone(), tracks, more }));
                    wake();
                }
            };
            let answer = match first_page(&query, &source, &ticket) {
                Some((first, token)) => {
                    say(Ok(first.clone()), token.is_some());
                    let mut all = first;
                    if let Some(token) = token
                        && !ticket.canceled()
                        && let Ok(rest) = ytm::search_more(&token, &ticket)
                    {
                        all.extend(rest);
                    }
                    Ok(crate::recommend::unique_ids(all))
                }
                None => provider::search(&tools, &query, &source, &ticket).map_err(|e| e.to_string()),
            };
            if let Ok(tracks) = &answer
                && !tracks.is_empty()
            {
                let mut kept = kept.lock().unwrap_or_else(|p| p.into_inner());
                kept.push_front((key, Instant::now(), tracks.clone()));
                kept.truncate(KEPT);
            }
            say(answer, false);
        });
    }
    /// The next answer to the last question, if one has come.
    /// Let go of earlier searches.
    pub fn forget(&self) {
        let mut kept = self.kept.lock().unwrap_or_else(|p| p.into_inner());
        kept.clear();
        kept.shrink_to_fit();
    }
    /// How many songs of earlier searches are kept.
    pub fn kept(&self) -> usize {
        self.kept.lock().unwrap_or_else(|p| p.into_inner()).iter().map(|(_, _, t)| t.len()).sum()
    }
    pub fn next(&self) -> Option<Found> {
        while let Ok((version, found)) = self.answers.try_recv() {
            if version == self.latest.load(Ordering::Relaxed) {
                return Some(found);
            }
        }
        None
    }
}

/// What YouTube Music answers first, and the way to the rest. Nothing for other sources
/// and when it has nothing: those go the long way.
fn first_page(query: &str, source: &str, ticket: &Ticket) -> Option<(Vec<Track>, Option<String>)> {
    if source != provider::MUSIC {
        return None;
    }
    ytm::search_first(query, Filter::Songs, ticket).ok().filter(|(tracks, _)| !tracks.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_question_is_answered_and_a_known_one_at_once() {
        let seek = Seek::new(|| {});
        let song = Track { id: "a".into(), title: "A".into(), ..Track::default() };
        seek.kept.lock().unwrap().push_front(("Local\nsong".into(), Instant::now(), vec![song]));
        seek.ask(Tools::discover("", ""), " SONG ", "Local");
        let found = seek.next().expect("it is there without a thread");
        assert_eq!((found.tracks.unwrap().len(), found.more), (1, false));
        let version = seek.latest.load(Ordering::Relaxed);
        seek.sender.send((version, Found { query: "x".into(), tracks: Ok(Vec::new()), more: false })).unwrap();
        seek.cancel();
        assert!(seek.next().is_none(), "an answer to what is no longer asked is dropped");
    }

    #[test]
    #[ignore = "reaches music.youtube.com"]
    fn live_the_first_songs_come_before_the_rest() {
        let mut seek = Seek::new(|| {});
        seek.warm(provider::MUSIC);
        std::thread::sleep(Duration::from_millis(600));
        for query in ["sweater weather", "gorillaz feel good", "billie eilish", "sweater weather"] {
            let began = Instant::now();
            seek.ask(Tools::discover("", ""), query, provider::MUSIC);
            let mut first = None;
            loop {
                if let Some(found) = seek.next() {
                    let n = found.tracks.as_ref().map_or(0, Vec::len);
                    first.get_or_insert((began.elapsed(), n));
                    if !found.more {
                        println!("{query}: first {first:?}, all {:?} {n}", began.elapsed());
                        assert!(n > 5);
                        break;
                    }
                }
                assert!(began.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
