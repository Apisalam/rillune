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

/// How long typing has to rest before the services are asked. Shorter than this, every letter
/// of somebody who types slowly is a search of its own, and a service that is asked that
/// often stops answering.
pub const SETTLE: Duration = Duration::from_millis(250);
/// The second page of songs is asked for once the words have stood this long.
const LINGER: Duration = Duration::from_millis(700);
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
    /// Ask once more after it failed, because the listener pressed for it.
    pub fn again(&self, tools: Tools, query: &str, source: &str) {
        ytm::ask_again();
        self.ask(tools, query, source);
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
                Some(Ok((first, token))) => {
                    say(Ok(first.clone()), token.is_some());
                    let mut all = first;
                    if let Some(token) = token {
                        std::thread::sleep(LINGER);
                        if !ticket.canceled()
                            && let Ok((rest, _)) = ytm::search_more(&token, &ticket)
                        {
                            all.extend(rest);
                        }
                    }
                    Ok(crate::recommend::unique_ids(all))
                }
                // It said no, or nothing: asking the same again would only take as long again.
                Some(Err(e)) => Err(e.to_string()),
                None => provider::search(&tools, &query, &source, &ticket).map_err(|e| e.to_string()),
            };
            // Half an answer to words that were typed over is not kept as the whole one.
            if ticket.canceled() {
                return;
            }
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
    /// Let go of earlier searches.
    pub fn forget(&self) {
        let mut kept = self.kept.lock().unwrap_or_else(|p| p.into_inner());
        kept.clear();
        kept.shrink_to_fit();
        ytm::forget_searches();
    }
    /// How many songs of earlier searches are kept.
    pub fn kept(&self) -> usize {
        self.kept.lock().unwrap_or_else(|p| p.into_inner()).iter().map(|(_, _, t)| t.len()).sum()
    }
    /// The next answer to the last question, if one has come.
    pub fn next(&self) -> Option<Found> {
        while let Ok((version, found)) = self.answers.try_recv() {
            if version == self.latest.load(Ordering::Relaxed) {
                return Some(found);
            }
        }
        None
    }
}

/// What YouTube Music answers first, and the way to the rest, or why it does not. Nothing for
/// other sources, and when it has nothing or cannot be read: those go the long way.
fn first_page(query: &str, source: &str, ticket: &Ticket) -> Option<anyhow::Result<(Vec<Track>, Option<String>)>> {
    if source != provider::MUSIC {
        return None;
    }
    match ytm::search_first(query, Filter::Songs, ticket) {
        Ok((tracks, _)) if tracks.is_empty() => None,
        Err(e) if e.is::<ytm::Unreadable>() => None,
        answer => Some(answer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::ytm::stand_in;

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

    /// Asks, and waits for the last part of the answer: how long it took, and what it was.
    fn answered(seek: &Seek, query: &str) -> (Duration, Result<Vec<Track>, String>) {
        let began = Instant::now();
        seek.ask(Tools::discover("/nowhere/yt-dlp", "/nowhere/ffmpeg"), query, provider::MUSIC);
        loop {
            if let Some(found) = seek.next()
                && !found.more
            {
                return (began.elapsed(), found.tracks);
            }
            assert!(began.elapsed() < Duration::from_secs(40), "it never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_refusal_is_said_after_one_request_and_nothing_else_is_asked() {
        let slow = Duration::from_millis(400);
        let service = stand_in::start(move |_, _| (403, stand_in::SORRY.into(), slow));
        let seek = Seek::new(|| {});
        let (took, found) = answered(&seek, "low tide");
        println!("refused after {slow:?}: said after {took:?}, {} requests", service.count());
        assert_eq!(service.count(), 1, "a service that says no is not asked the same again");
        assert!(took < slow * 2, "{took:?}");
        assert!(found.unwrap_err().contains("YouTube Music"));
    }

    #[test]
    fn after_a_refusal_searching_rests_until_the_listener_asks_again() {
        let well = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let now = well.clone();
        let service = stand_in::start(move |_, _| match now.load(Ordering::Relaxed) {
            true => (200, stand_in::saved("search_songs.json"), Duration::ZERO),
            false => (429, stand_in::SORRY.into(), Duration::from_millis(300)),
        });
        let seek = Seek::new(|| {});
        assert!(answered(&seek, "low").1.is_err());
        // Typed on: said at once, and the service is left alone. So is it by everything else.
        for query in ["low t", "low ti", "low tide"] {
            let (took, found) = answered(&seek, query);
            assert!(found.is_err() && took < Duration::from_millis(100), "{query}: {took:?}");
        }
        assert!(ytm::overview("low tide", &Ticket::detached()).unwrap_err().is::<ytm::Refused>());
        assert_eq!(service.count(), 1);
        well.store(true, Ordering::Relaxed);
        seek.again(Tools::discover("", ""), "low tide", provider::MUSIC);
        let found = loop {
            if let Some(found) = seek.next() {
                break found;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(!found.tracks.unwrap().is_empty());
        assert!(service.count() >= 2);
    }

    #[test]
    fn a_new_question_does_not_wait_for_a_slow_old_one_nor_show_its_answer() {
        let service = stand_in::start(|_, body| {
            let wait = if body.contains("old words") { Duration::from_secs(3) } else { Duration::from_millis(50) };
            (200, stand_in::saved("search_songs.json"), wait)
        });
        let seek = Seek::new(|| {});
        let began = Instant::now();
        seek.ask(Tools::discover("", ""), "old words", provider::MUSIC);
        std::thread::sleep(Duration::from_millis(100));
        seek.ask(Tools::discover("", ""), "new words", provider::MUSIC);
        let first = loop {
            if let Some(found) = seek.next() {
                break found;
            }
            assert!(began.elapsed() < Duration::from_secs(2), "it waited for the old one");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(first.query, "new words");
        println!("the first songs {:?} after they were asked for", began.elapsed() - Duration::from_millis(100));
        while seek.next().is_none_or(|f| f.more) {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(service.count() <= 3, "the words that were typed over are not asked for a second page");
    }

    #[test]
    fn a_line_that_is_down_is_said_and_the_helper_is_not_sent_after_it() {
        let service = stand_in::start(|_, _| (503, String::new(), Duration::ZERO));
        let seek = Seek::new(|| {});
        let (took, found) = answered(&seek, "low tide");
        assert!(found.unwrap_err().contains("trouble") && took < Duration::from_secs(1), "{took:?}");
        assert_eq!(service.count(), 1);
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
