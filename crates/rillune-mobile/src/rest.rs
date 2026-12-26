//! A player that has been paused for a while lets its output go. Android keeps the phone awake
//! for as long as an output is open, whether or not anything is heard from it, so a song paused
//! in the evening cost the battery all night.
//!
//! The engine has no word for this: it is stopped, and its list is put back at the same place,
//! as when the app is opened again. Until it plays there is no song in it that could be moved,
//! so what moves the place then moves the one in the list.

use crate::player::Inner;
use rillune_core::audio::{Command, State};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

/// Long enough that whoever pauses to say something comes back to a player that is ready.
const PAUSED: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Rest {
    going: AtomicBool,
    /// How many times the music began or stopped, so that a rest belongs to one pause.
    turns: AtomicU64,
    /// Something has been in the engine since it was started or let go.
    open: AtomicBool,
}

impl Inner {
    /// Looks whether the music has begun or stopped since the last time, and says so when it
    /// has stopped.
    pub(crate) fn turned(self: &Arc<Self>, st: &State) -> bool {
        let going = st.playing || st.loading;
        if self.rest.going.swap(going, Ordering::AcqRel) == going {
            return false;
        }
        let turn = self.rest.turns.fetch_add(1, Ordering::AcqRel) + 1;
        if going {
            self.rest.open.store(true, Ordering::Release);
            return false;
        }
        // An iPhone puts a paused app to sleep by itself, and wakes it for the listener's Play: a
        // rest that came due meanwhile would come at that very moment, and stop it again.
        if cfg!(target_os = "ios") {
            return true;
        }
        let p = self.clone();
        let _ = std::thread::Builder::new().name("rillune-rest".into()).spawn(move || {
            std::thread::sleep(PAUSED);
            p.let_go(turn);
        });
        true
    }
    /// The output goes, unless the music has begun again since, or sounds somewhere else.
    pub(crate) fn let_go(&self, turn: u64) {
        let st = self.engine.state();
        if self.rest.turns.load(Ordering::Acquire) != turn || st.playing || st.loading || st.elsewhere.is_some() {
            return;
        }
        if self.engine.send(Command::Stop).is_ok() {
            self.rest.open.store(false, Ordering::Release);
            self.put_at(st.position);
        }
    }
    /// The place in the list is this one, and the engine says so.
    fn put_at(&self, to: f32) {
        self.queue_change(|q| q.position = to);
        let _ = self.engine.send(Command::Snapshot(mpsc::sync_channel(1).0));
    }
    /// Whether there is no song in the engine, only a list with a place in it.
    fn resting(&self, st: &State) -> bool {
        !self.rest.open.load(Ordering::Acquire) && !st.playing && !st.loading && st.elsewhere.is_none() && st.queue.current.is_some()
    }
    /// A song that is not in the engine is moved in the list.
    pub(crate) fn moved_to(&self, to: f32) {
        let st = self.engine.state();
        if self.resting(&st) {
            let long = if st.duration > 0. { st.duration } else { st.queue.current().map_or(0., |t| t.duration as f32) };
            self.put_at(if long > 0. { to.min(long) } else { to });
        }
    }
    /// Back, well into a song, is its beginning. Whether that is done with this.
    pub(crate) fn moved_back(&self) -> bool {
        let st = self.engine.state();
        let back = self.resting(&st) && st.position > 3.;
        if back {
            self.put_at(0.);
        }
        back
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{Player, hold};
    use rillune_core::model::{Queue, Track};
    use serde_json::{Value, json};

    /// A player with three songs of the phone's own, 42 seconds into the second.
    fn paused(name: &str) -> Player {
        let dir = std::env::temp_dir().join(format!("rillune-rest-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Player::bare(dir).unwrap();
        p.call(&json!({"do": "set", "values": {"offline": true, "autoplay": false}})).unwrap();
        let tracks = (0..3).map(|i| Track { id: format!("/none/{i}.flac"), location: format!("/none/{i}.flac"), source: "Local".into(), title: format!("Song {i}"), duration: 200., ..Track::default() }).collect();
        let _ = p.0.engine.send(Command::Queue(Queue { tracks, current: Some(1), position: 42., ..Queue::default() }));
        let _ = p.0.engine.send(Command::Snapshot(mpsc::sync_channel(1).0));
        assert!(stands(&p, 1, 42.));
        p
    }
    /// Whether it comes to stand there; the engine answers from a thread of its own.
    fn stands(p: &Player, index: usize, at: f32) -> bool {
        (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            let st = p.0.engine.state();
            st.queue.current == Some(index) && st.position == at && st.queue.position == at && !st.playing
        })
    }

    #[test]
    fn a_rest_changes_neither_the_song_nor_the_place() {
        let p = paused("place");
        p.0.rest.open.store(true, Ordering::Release);
        p.0.let_go(p.0.rest.turns.load(Ordering::Acquire));
        assert!(!p.0.rest.open.load(Ordering::Acquire), "it was let go");
        std::thread::sleep(Duration::from_millis(100));
        assert!(stands(&p, 1, 42.));
        assert_eq!(p.0.engine.state().queue.tracks.len(), 3);
    }
    #[test]
    fn a_rest_belongs_to_its_own_pause() {
        let p = paused("turn");
        p.0.rest.open.store(true, Ordering::Release);
        let turn = p.0.rest.turns.fetch_add(1, Ordering::AcqRel);
        p.0.let_go(turn);
        assert!(p.0.rest.open.load(Ordering::Acquire), "the music began again since");
    }
    #[test]
    fn a_song_at_rest_can_still_be_moved() {
        let p = paused("moved");
        let ask = |v: Value| p.call(&v).unwrap();
        ask(json!({"do": "seek", "to": 90}));
        assert!(stands(&p, 1, 90.));
        ask(json!({"do": "seek", "to": 900}));
        assert!(stands(&p, 1, 200.), "no further than its end");
        ask(json!({"do": "previous"}));
        assert!(stands(&p, 1, 0.), "back is its beginning first");
    }
    #[test]
    fn the_place_is_kept_when_the_music_stops() {
        let p = paused("kept");
        let mut st = p.0.engine.state();
        st.playing = true;
        assert!(!p.0.turned(&st));
        st.playing = false;
        assert!(p.0.turned(&st));
        assert!(!p.0.turned(&st), "once");
        p.0.save_queue(&st);
        assert_eq!(hold(&p.0.store).state::<Value>("queue_at").unwrap()["position"], 42.);
    }
}
