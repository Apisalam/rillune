//! Questions to a service that are each answered on a thread of their own. A `Worker` takes one
//! after another, so a new one would wait for as long as an old one takes; here the old one is
//! let go of at once, and whatever it still says is dropped.

use crate::work::Ticket;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

pub(super) struct Asked<R> {
    latest: Arc<AtomicU64>,
    sender: mpsc::Sender<(u64, R)>,
    answers: mpsc::Receiver<(u64, R)>,
}

impl<R: Send + 'static> Asked<R> {
    pub fn new() -> Self {
        let (sender, answers) = mpsc::channel();
        Self { latest: Arc::default(), sender, answers }
    }
    /// Asks, and forgets what was asked before.
    pub fn ask(&self, name: &str, question: impl FnOnce(&Ticket) -> R + Send + 'static) {
        let version = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        self.along(name, version, question);
    }
    /// Asks beside what is asked already, until the next `ask` or `cancel`.
    pub fn ask_too(&self, name: &str, question: impl FnOnce(&Ticket) -> R + Send + 'static) {
        self.along(name, self.latest.load(Ordering::Relaxed), question);
    }
    fn along(&self, name: &str, version: u64, question: impl FnOnce(&Ticket) -> R + Send + 'static) {
        let ticket = Ticket::from_flag(self.latest.clone(), version);
        let sender = self.sender.clone();
        let _ = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
            let answer = question(&ticket);
            if !ticket.canceled() {
                let _ = sender.send((version, answer));
            }
        });
    }
    /// Stop waiting for whatever was asked.
    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
    /// The next answer to what is still asked, if one has come.
    pub fn next(&self) -> Option<R> {
        while let Ok((version, answer)) = self.answers.try_recv() {
            if version == self.latest.load(Ordering::Relaxed) {
                return Some(answer);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Asked;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    fn wait<R: Send + 'static>(asked: &Asked<R>) -> R {
        let began = Instant::now();
        loop {
            if let Some(answer) = asked.next() {
                return answer;
            }
            assert!(began.elapsed() < Duration::from_secs(10), "no answer came");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_new_question_does_not_wait_for_a_slow_old_one() {
        let asked = Asked::new();
        let (go, held) = mpsc::channel::<()>();
        let (done, over) = mpsc::channel();
        asked.ask("old", move |ticket| {
            let _ = held.recv();
            let _ = done.send(ticket.canceled());
            "old"
        });
        asked.ask("new", |_| "new");
        assert_eq!(wait(&asked), "new", "the old one still holds its thread");
        go.send(()).unwrap();
        assert!(over.recv().unwrap(), "the old one is told that nobody waits");
        std::thread::sleep(Duration::from_millis(20));
        assert!(asked.next().is_none(), "and what it says is dropped");
    }

    #[test]
    fn questions_asked_beside_each_other_are_all_answered_until_they_are_let_go() {
        let asked = Asked::new();
        asked.ask_too("one", |_| 1);
        asked.ask_too("two", |_| 2);
        let mut both = [wait(&asked), wait(&asked)];
        both.sort_unstable();
        assert_eq!(both, [1, 2]);
        asked.ask_too("three", |_| 3);
        asked.cancel();
        std::thread::sleep(Duration::from_millis(20));
        assert!(asked.next().is_none());
    }
}
