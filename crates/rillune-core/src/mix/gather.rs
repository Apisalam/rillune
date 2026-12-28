//! Several songs brought onto this computer, or this phone, one after the other, and heard once
//! they are here: then their tempo and key are known, and they can go on a deck or be mixed.
//! Only when the listener asks for these songs, and in the way the player fetches them.

use super::{
    decks::{Can, Decks, Fetch},
    keep::Notes,
};
use crate::model::Track;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

/// After so many in a row that did not come, the rest is not asked for: a service that says no
/// is not asked a hundred times.
const ENOUGH: usize = 3;

/// How far it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gathering {
    pub all: usize,
    /// Of them, those that are here now, and those that did not come.
    pub done: usize,
    pub failed: usize,
    /// The song that is on its way, and how much of it has come, 0 to 1.
    pub now: Option<(String, f32)>,
    /// Why the last one that did not come did not.
    pub why: String,
    pub over: bool,
}
impl Gathering {
    /// In words, for a line under the button.
    pub fn says(&self) -> String {
        let songs = |n: usize| if n == 1 { "1 song".to_owned() } else { format!("{n} songs") };
        match (self.over, self.failed) {
            (false, _) => format!("Loading {} of {}", (self.done + self.failed + 1).min(self.all), self.all),
            (true, 0) => format!("{} loaded", songs(self.done)),
            (true, _) => format!("{} loaded, {} did not come. {}", songs(self.done), songs(self.all - self.done), self.why).trim_end().to_owned(),
        }
    }
}

/// It goes on for as long as this is held.
pub struct Gather {
    state: Arc<Mutex<Gathering>>,
    stop: Arc<AtomicBool>,
}
impl Gather {
    /// Those that can never go on a deck, and those that are here already, are not asked for.
    pub fn start(notes: Arc<Notes>, fetch: Fetch, tracks: Vec<Track>) -> Self {
        let state = Arc::new(Mutex::new(Gathering { all: tracks.len(), ..Gathering::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (shown, over) = (state.clone(), stop.clone());
        let begun = std::thread::Builder::new().name("rillune-gather".into()).spawn(move || {
            let tell = |change: &dyn Fn(&mut Gathering)| change(&mut shown.lock().unwrap_or_else(|p| p.into_inner()));
            let wanted: Vec<Track> = tracks.into_iter().filter(|t| Decks::can(t, &notes) == Can::Fetched).collect();
            tell(&|s| s.all = wanted.len());
            let mut missed = 0;
            for t in &wanted {
                if over.load(Relaxed) {
                    break;
                }
                tell(&|s| s.now = Some((t.id.clone(), 0.)));
                let came = crate::outside::guarded("The song could not be read.", || {
                    let path = fetch(t, &|| over.load(Relaxed), &mut |have, all| {
                        let share = if all > 0 { (have as f32 / all as f32).min(0.99) } else { 0. };
                        tell(&|s| s.now = Some((t.id.clone(), share)));
                    })?;
                    // Not being able to tell its tempo is no reason not to have it.
                    let _ = notes.hear_while(&t.id, &path, &|| over.load(Relaxed));
                    Ok(())
                });
                if over.load(Relaxed) {
                    break;
                }
                match came {
                    Ok(()) => {
                        missed = 0;
                        tell(&|s| s.done += 1);
                    }
                    Err(e) => {
                        missed += 1;
                        let why = crate::outside::said(&e);
                        tell(&|s| (s.failed, s.why) = (s.failed + 1, why.clone()));
                    }
                }
                if missed == ENOUGH {
                    break;
                }
            }
            tell(&|s| (s.now, s.over) = (None, true));
        });
        if let Err(e) = begun {
            let mut s = state.lock().unwrap_or_else(|p| p.into_inner());
            (s.over, s.why) = (true, e.to_string());
        }
        Self { state, stop }
    }
    pub fn state(&self) -> Gathering {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}
impl Drop for Gather {
    /// The song that is on its way is let go of; those that are here stay.
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}
