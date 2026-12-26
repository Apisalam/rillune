//! Covers for songs on screen: several at once, the ones asked for last first, each told
//! of as it arrives.

use crate::{model::Track, work::Ticket};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, mpsc},
    time::Duration,
};

const HANDS: usize = 6;
/// How many may wait. The oldest go: they have most likely been scrolled past.
const WAITING: usize = 240;

#[derive(Default)]
struct Work {
    waiting: VecDeque<Track>,
    /// What waits, is being fetched, or could not be had.
    asked: HashSet<String>,
    failed: std::collections::HashMap<String, (std::time::Instant, u32)>,
    hands: usize,
    idle: usize,
}

pub struct Art {
    work: Arc<(Mutex<Work>, Condvar)>,
    dir: PathBuf,
    sender: mpsc::Sender<(String, PathBuf)>,
    arrived: mpsc::Receiver<(String, PathBuf)>,
    wake: fn(),
}

impl Art {
    pub fn new(dir: PathBuf, wake: fn()) -> Self {
        let (sender, arrived) = mpsc::channel();
        Self { work: Arc::default(), dir, sender, arrived, wake }
    }
    /// Ask for the covers of these songs, before anything that waits already.
    pub fn want(&self, tracks: impl IntoIterator<Item = Track>) {
        let mut w = self.work.0.lock().unwrap_or_else(|p| p.into_inner());
        // What has been asked about is remembered, and not for ever: after thousands it
        // starts anew with what still waits.
        if w.asked.len() > 4000 {
            w.asked = w.waiting.iter().map(|t| t.id.clone()).collect();
            w.failed.clear();
        }
        let mut fresh: Vec<Track> = Vec::new();
        for t in tracks {
            if t.thumbnail.is_empty() || t.cover.as_ref().is_some_and(|c| c.is_file()) {
                continue;
            }
            // What could not be had is asked for again, after a little and then a longer while.
            if let Some((at, times)) = w.failed.get(&t.id)
                && at.elapsed() >= Duration::from_secs(u64::from(*times).min(10) * 30)
            {
                w.asked.remove(&t.id);
            }
            if w.asked.insert(t.id.clone()) {
                fresh.push(t);
            } else if let Some(i) = w.waiting.iter().position(|x| x.id == t.id) {
                // Asked for before and still waiting: it is on screen again.
                let t = w.waiting.remove(i).unwrap_or(t);
                fresh.push(t);
            }
        }
        for t in fresh.into_iter().rev() {
            w.waiting.push_front(t);
        }
        while w.waiting.len() > WAITING {
            if let Some(t) = w.waiting.pop_back() {
                w.asked.remove(&t.id);
            }
        }
        let start = w.waiting.len().saturating_sub(w.idle).min(HANDS - w.hands);
        w.hands += start;
        drop(w);
        self.work.1.notify_all();
        for _ in 0..start {
            let (work, dir, sender, wake) = (self.work.clone(), self.dir.clone(), self.sender.clone(), self.wake);
            let spawned = std::thread::Builder::new().name("rillune-art".into()).spawn(move || hand(work, dir, sender, wake));
            if spawned.is_err() {
                self.work.0.lock().unwrap_or_else(|p| p.into_inner()).hands -= 1;
            }
        }
    }
    /// How many songs it remembers having been asked about.
    pub fn kept(&self) -> usize {
        let w = self.work.0.lock().unwrap_or_else(|p| p.into_inner());
        w.asked.len() + w.failed.len()
    }
    /// Whether something is still on its way.
    pub fn busy(&self) -> bool {
        let w = self.work.0.lock().unwrap_or_else(|p| p.into_inner());
        !w.waiting.is_empty() || w.hands > w.idle
    }
    /// Try again what could not be had: the connection may be back.
    pub fn forget(&self) {
        let mut w = self.work.0.lock().unwrap_or_else(|p| p.into_inner());
        let waiting: HashSet<String> = w.waiting.iter().map(|t| t.id.clone()).collect();
        w.asked = waiting;
        w.failed.clear();
    }
    pub fn next(&self) -> Option<(String, PathBuf)> {
        self.arrived.try_recv().ok()
    }
}

/// Fetches until there is nothing to fetch for a while, and goes.
fn hand(work: Arc<(Mutex<Work>, Condvar)>, dir: PathBuf, sender: mpsc::Sender<(String, PathBuf)>, wake: fn()) {
    let ticket = Ticket::detached();
    let mut w = work.0.lock().unwrap_or_else(|p| p.into_inner());
    loop {
        if let Some(track) = w.waiting.pop_front() {
            drop(w);
            let path = crate::library::thumbnail(&track, &dir, &ticket).ok().flatten();
            let had = path.is_some();
            let id = track.id.clone();
            if let Some(path) = path {
                if sender.send((track.id, path)).is_err() {
                    break;
                }
                wake();
            }
            w = work.0.lock().unwrap_or_else(|p| p.into_inner());
            if had {
                w.failed.remove(&id);
            } else {
                let times = w.failed.get(&id).map_or(0, |(_, n)| *n) + 1;
                w.failed.insert(id, (std::time::Instant::now(), times));
            }
            continue;
        }
        w.idle += 1;
        let (back, waited) = work.1.wait_timeout(w, Duration::from_secs(5)).unwrap_or_else(|p| p.into_inner());
        w = back;
        w.idle -= 1;
        if waited.timed_out() && w.waiting.is_empty() {
            w.hands -= 1;
            return;
        }
    }
    work.0.lock().unwrap_or_else(|p| p.into_inner()).hands -= 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_come_one_by_one_and_none_is_asked_for_twice() {
        let dir = std::env::temp_dir().join(format!("rillune-art-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Covers that are on the disk need no network.
        let song = |n: usize| Track { id: format!("s{n}"), thumbnail: "https://i.ytimg.com/x.jpg".into(), ..Track::default() };
        for n in 0..40 {
            std::fs::write(dir.join(format!("{}.jpg", crate::model::digest(format!("s{n}").as_bytes()))), b"x").unwrap();
        }
        let art = Art::new(dir.clone(), || {});
        art.want((0..40).map(song));
        art.want((0..40).map(song));
        let mut seen = HashSet::new();
        for _ in 0..400 {
            while let Some((id, path)) = art.next() {
                assert!(path.is_file() && seen.insert(id), "each one once");
            }
            if seen.len() == 40 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(seen.len(), 40);
        art.want([Track { id: "no picture".into(), ..Track::default() }]);
        for _ in 0..1000 {
            assert!(art.next().is_none());
            if !art.busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!art.busy());
        let _ = std::fs::remove_dir_all(dir);
    }
}
