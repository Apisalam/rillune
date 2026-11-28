use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
pub struct Ticket {
    version: u64,
    latest: Arc<AtomicU64>,
}
impl Ticket {
    pub fn canceled(&self) -> bool {
        self.latest.load(Ordering::Relaxed) != self.version
    }
    /// A ticket nothing can cancel, for work that is not owned by a worker.
    pub fn detached() -> Self {
        Self {
            version: 0,
            latest: Arc::new(AtomicU64::new(0)),
        }
    }
    /// A ticket that reports cancellation when the given flag is raised.
    pub fn from_flag(flag: Arc<AtomicU64>, version: u64) -> Self {
        Self {
            version,
            latest: flag,
        }
    }
}
pub struct Worker<T> {
    sender: mpsc::SyncSender<()>,
    pending: Arc<Mutex<Option<(u64, T)>>>,
    latest: Arc<AtomicU64>,
    /// The thread is started by the first job rather than at launch: a worker
    /// that is never asked for (translation, imports, sign-ins) costs nothing.
    start: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}
impl<T: Send + 'static> Worker<T> {
    pub fn new<R: Send + 'static>(
        name: &str,
        run: impl Fn(T, &Ticket) -> R + Send + 'static,
    ) -> (Self, mpsc::Receiver<(u64, R)>) {
        let (sender, receive) = mpsc::sync_channel::<()>(1);
        let pending = Arc::new(Mutex::new(None::<(u64, T)>));
        let inbox = pending.clone();
        let (out, results) = mpsc::sync_channel(4);
        let latest = Arc::new(AtomicU64::new(0));
        let state = latest.clone();
        let name = name.to_owned();
        let start = move || {
        std::thread::Builder::new()
            .name(name)
            .spawn(move || {
                // The tick only wakes the thread: the job itself lives in the
                // shared slot, and a burst of submissions overwrites it. Reading
                // the slot before waiting again is what keeps a request from
                // being lost when several arrive while one is running.
                loop {
                    let job = inbox
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .take();
                    let Some((version, input)) = job else {
                        if receive.recv().is_err() {
                            break;
                        }
                        continue;
                    };
                    let ticket = Ticket {
                        version,
                        latest: state.clone(),
                    };
                    if ticket.canceled() {
                        if receive.try_recv().is_err() {
                            // Nothing woke us: wait for the next submission, but
                            // never miss a job that landed in the slot already.
                            if inbox
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .is_some()
                            {
                                continue;
                            }
                            if receive.recv().is_err() {
                                break;
                            }
                        }
                        continue;
                    }
                    let result = run(input, &ticket);
                    if !ticket.canceled() {
                        let _ = out.send((version, result));
                    }
                }
            })
            .expect("start bounded worker");
        };
        (
            Self {
                sender,
                pending,
                latest,
                start: Mutex::new(Some(Box::new(start))),
            },
            results,
        )
    }
    pub fn submit(&self, value: T) -> u64 {
        if let Some(start) = self
            .start
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            start();
        }
        let version = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        *self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((version, value));
        let _ = self.sender.try_send(());
        version
    }
    pub fn cancel(&self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rapid_replacement_delivers_the_last_request() {
        let (worker, receive) = Worker::new("latest-test", |n: u32, ticket| {
            if n == 0 {
                // A job that never finishes on its own: it has to be dropped
                // the moment a newer request supersedes it.
                while !ticket.canceled() {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
            n
        });
        worker.submit(0);
        for n in 1..100 {
            worker.submit(n);
        }
        // The promise is "the newest request arrives", not how fast: the budget
        // is generous so a loaded machine cannot turn this into a false alarm.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(std::time::Instant::now());
            assert!(!left.is_zero(), "the newest request never arrived");
            let (_, n) = receive.recv_timeout(left).expect("a delivered request");
            if n == 99 {
                break;
            }
        }
    }

    #[test]
    fn a_burst_while_a_job_runs_never_loses_the_newest_request() {
        // Fifty rounds of the same race: one job in flight, twenty requests
        // landing on top of it, and the last one still has to come back.
        for round in 0..50u32 {
            let (worker, receive) = Worker::new("burst-test", |n: u32, _| {
                std::thread::sleep(std::time::Duration::from_millis(1));
                n
            });
            for n in 1..=20 {
                worker.submit(n);
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                assert!(
                    !left.is_zero(),
                    "round {round} never delivered the newest job"
                );
                let (_, n) = receive.recv_timeout(left).expect("a delivered job");
                if n == 20 {
                    break;
                }
            }
        }
    }
}
