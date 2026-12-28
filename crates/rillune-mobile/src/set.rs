//! The set Automix plays: the song that is on and those that follow it, which of them are on
//! this phone, loading those that are not, and those the listener put aside for now.

use crate::player::{Inner, hold, text, tracks};
use anyhow::{Result, bail};
use rillune_core::{
    audio::Command,
    mix::{
        decks::{self, Can, Decks},
        gather::{Gather, Gathering},
        keep::{Notes, may},
        live::{Ask, rows},
    },
    model::{Queue, Track},
    render,
    source::Quality,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// So much of a queue is shown as the set, and so many songs are loaded at one time: all of
/// them have to find room beside each other.
const SHOWN: usize = 300;
const LOADED: usize = 100;

/// A song that was put aside: what it stood behind, and where that was.
struct Aside {
    track: Track,
    behind: Option<String>,
    at: usize,
}
/// Songs on their way onto this phone. It goes on when the screen is closed.
struct Loading {
    /// Gone once it was stopped; what came until then stays told.
    gather: Option<Gather>,
    told: Gathering,
    wanted: Vec<String>,
    stopped: bool,
}
impl Loading {
    fn state(&self) -> Gathering {
        self.gather.as_ref().map_or_else(|| self.told.clone(), Gather::state)
    }
    fn stop(&mut self, why: &str) {
        self.told = self.state();
        if self.told.over {
            return;
        }
        (self.told.over, self.told.now, self.stopped, self.told.why) = (true, None, true, why.into());
        self.gather = None;
    }
    fn says(&self) -> String {
        let s = self.state();
        if !self.stopped {
            return s.says();
        }
        let came = if s.done == 0 { "Stopped before a song was loaded.".into() } else { format!("Stopped. {} of {} songs loaded.", s.done, s.all) };
        format!("{came} {}", s.why).trim_end().to_owned()
    }
}
#[derive(Default)]
pub(crate) struct Set {
    aside: Vec<Aside>,
    loading: Option<Loading>,
    /// The listener asked for an order that mixes well: what is known since is put in it too.
    ordered: bool,
}

/// Whether a song can be mixed at once, once it is loaded, or never, and in few words why not.
pub(crate) fn can(t: &Track, notes: &Notes) -> (&'static str, &'static str) {
    if !may(t) {
        return ("never", "TIDAL\u{2019}s, played as it is");
    }
    match Decks::can(t, notes) {
        Can::Now => ("here", ""),
        Can::Fetched => ("load", ""),
        // Too long for a deck is not too long for Automix.
        Can::Not(_) if notes.file(t).is_some() => ("here", ""),
        Can::Not(_) if t.is_local() => ("never", "its file is gone"),
        Can::Not(_) if render::may(t).is_ok() => ("never", "over 20 minutes, loaded when it plays"),
        Can::Not(_) => ("never", "only played, never loaded"),
    }
}
/// Put back where it was: behind the song it followed or, where that was put aside as well,
/// behind what that one followed. Never before the song that is on.
fn put_back(q: &mut Queue, aside: &mut Vec<Aside>, i: usize) {
    let gone = aside.remove(i);
    // What was put aside later from behind the same song stood behind this one.
    for later in aside.iter_mut().skip(i).filter(|a| a.behind == gone.behind) {
        later.behind = Some(gone.track.id.clone());
    }
    let first = q.current.map_or(0, |c| c + 1).min(q.tracks.len());
    let (mut behind, mut seen) = (gone.behind.as_deref(), HashSet::new());
    let at = loop {
        let Some(id) = behind.filter(|id| seen.insert(*id)) else { break gone.at };
        if let Some(there) = q.tracks.iter().rposition(|t| t.id == id) {
            break there + 1;
        }
        behind = aside.iter().find(|a| a.track.id == id).and_then(|a| a.behind.as_deref());
    };
    q.tracks.insert(at.clamp(first, q.tracks.len()), gone.track);
}

impl Inner {
    pub(crate) fn set_asked(&self, v: &Value) -> Result<Value> {
        match text(v, "do") {
            "dj_set" => {
                let st = self.engine.state();
                if v["fresh"].as_bool() == Some(true) {
                    self.engine.notes().learn(&coming(&st.queue)[..coming(&st.queue).len().min(LOADED)]);
                }
                self.order_again();
                Ok(self.set_of(&hold(&self.more.set), &st.queue))
            }
            "dj_mix_get" => self.load(tracks(&v["tracks"])?),
            "dj_mix_stop" => {
                {
                    let mut set = hold(&self.more.set);
                    // What came of it has been read: it is not told again.
                    if v["read"].as_bool() == Some(true) && set.loading.as_ref().is_some_and(|l| l.state().over) {
                        set.loading = None;
                    } else if let Some(l) = &mut set.loading {
                        l.stop("");
                    }
                }
                Ok(self.loading())
            }
            "dj_mix_getting" => Ok(self.loading()),
            what => {
                let ids: HashSet<String> = serde_json::from_value(v["ids"].clone())?;
                let mut set = hold(&self.more.set);
                let was = self.engine.state();
                let mut q = was.queue.as_ref().clone();
                if what == "dj_set_out" {
                    // The song that is on goes on.
                    let first = q.current.map_or(0, |c| c + 1);
                    let gone: Vec<usize> = (first..q.tracks.len()).filter(|i| ids.contains(&q.tracks[*i].id)).collect();
                    let behind: Vec<Option<String>> = gone.iter().map(|i| i.checked_sub(1).map(|b| q.tracks[b].id.clone())).collect();
                    for (at, behind) in gone.iter().zip(behind) {
                        set.aside.push(Aside { track: q.tracks[*at].clone(), behind, at: *at });
                    }
                    gone.iter().rev().for_each(|i| {
                        q.remove(*i);
                    });
                } else {
                    while let Some(i) = set.aside.iter().rposition(|a| ids.contains(&a.track.id)) {
                        put_back(&mut q, &mut set.aside, i);
                    }
                }
                self.engine.send(Command::Queue(q.clone()))?;
                // The next to ask finds the queue as it is now, and not as it was.
                let begun = Instant::now();
                while self.engine.state().queue.chosen == was.queue.chosen && begun.elapsed() < Duration::from_millis(400) {
                    std::thread::sleep(Duration::from_millis(4));
                }
                Ok(self.set_of(&set, &q))
            }
        }
    }
    /// What the screen of the set shows.
    fn set_of(&self, set: &Set, q: &Queue) -> Value {
        let (first, all) = (q.current.unwrap_or(0), coming(q));
        let list = &all[..all.len().min(SHOWN)];
        let s = hold(&self.settings).clone();
        let notes = self.engine.notes();
        let told = rows(&notes, list, s.crossfade, s.normalize, !q.shuffle);
        let songs: Vec<Value> = self
            .known(list.to_vec())
            .into_iter()
            .zip(told)
            .map(|(t, r)| {
                let (can, why) = can(&t, &notes);
                json!({"can": can, "why": why, "facts": crate::made::facts(&r.about), "known": r.about.known, "track": t})
            })
            .collect();
        let aside = self.known(set.aside.iter().map(|a| a.track.clone()).collect());
        json!({"on": s.automix, "playing": q.current.is_some(), "first": first, "songs": songs, "more": all.len() - list.len(), "aside": aside, "from": self.played_list(q), "held": self.may_not_load(), "version": notes.version()})
    }
    /// Why nothing may be loaded just now, for the listener.
    pub(crate) fn may_not_load(&self) -> Option<&'static str> {
        if hold(&self.settings).offline {
            return Some("Rillune is offline, so nothing can be loaded.");
        }
        self.held_back().then_some("Only over Wi-Fi is on, so songs wait until this phone is on Wi-Fi. It is in Settings, under Downloads and storage.")
    }
    pub(crate) fn fetch(&self) -> decks::Fetch {
        #[cfg(test)]
        if let Some(f) = hold(&self.more.brought).clone() {
            return f;
        }
        let quality = Quality::from_setting(&hold(&self.settings).quality);
        decks::fetch(self.tools(), self.data.join("audio-cache"), quality)
    }
    fn load(&self, mut list: Vec<Track>) -> Result<Value> {
        if let Some(why) = self.may_not_load() {
            bail!("{why}");
        }
        {
            let mut set = hold(&self.more.set);
            if set.loading.as_ref().is_some_and(|l| !l.state().over) {
                bail!("Songs are being loaded already. One moment.");
            }
            let notes = self.engine.notes();
            list.retain(|t| can(t, &notes).0 == "load");
            list.truncate(LOADED);
            if list.is_empty() {
                bail!("All of these songs are here already, or can't be loaded.");
            }
            let wanted = list.iter().map(|t| t.id.clone()).collect();
            set.loading = Some(Loading { gather: Some(Gather::start(notes, self.fetch(), list)), told: Gathering::default(), wanted, stopped: false });
        }
        Ok(self.loading())
    }
    /// How far the songs on their way are, and whether anything new is known of any song. It is
    /// asked several times a second.
    fn loading(&self) -> Value {
        let notes = self.engine.notes();
        let set = hold(&self.more.set);
        let mut told = json!({"version": notes.version(), "hearing": notes.waiting(), "on": false});
        if let Some(l) = &set.loading {
            let s = l.state();
            told["on"] = json!(!s.over);
            told["says"] = json!(l.says());
            (told["all"], told["done"]) = (json!(s.all), json!(s.done));
            // Those that did not come or were not asked for any more can be asked for again.
            told["left"] = json!(if s.over { s.all.saturating_sub(s.done) } else { 0 });
            if s.over {
                told["wanted"] = json!(l.wanted);
            }
            told["now"] = s.now.map_or(Value::Null, |(id, share)| json!([id, share]));
        }
        told
    }
    /// The listener has gone offline, or away from their Wi-Fi.
    pub(crate) fn still_loads(&self) {
        // Nothing is on its way nearly always.
        if hold(&self.more.set).loading.as_ref().is_none_or(|l| l.gather.is_none()) {
            return;
        }
        if let Some(why) = self.may_not_load()
            && let Some(l) = &mut hold(&self.more.set).loading
        {
            l.stop(why);
        }
    }
    /// Another list is played: what was put aside was of the last one. Songs on their way go on.
    pub(crate) fn another_set(&self) {
        let mut set = hold(&self.more.set);
        set.aside.clear();
        set.ordered = false;
    }
    pub(crate) fn set_ordered(&self) {
        hold(&self.more.set).ordered = true;
    }
    /// Songs that came since the listener asked for the order take their places in it.
    fn order_again(&self) {
        let mut set = hold(&self.more.set);
        let ordered = set.ordered;
        if let Some(l) = &mut set.loading
            && l.gather.as_ref().is_some_and(|g| g.state().over)
        {
            l.told = l.state();
            l.gather = None;
            if ordered && l.told.done > 0 {
                let _ = self.engine.send(Command::Mix(Ask::Order));
            }
        }
    }
}
/// The song that is on and those after it.
fn coming(q: &Queue) -> &[Track] {
    &q.tracks[q.current.unwrap_or(0).min(q.tracks.len())..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;

    fn song(id: &str, source: &str) -> Track {
        Track { id: id.into(), title: format!("Song {id}"), artist: "Ada".into(), source: source.into(), duration: 200., ..Track::default() }
    }
    fn player(name: &str) -> (Player, Vec<Track>) {
        let dir = std::env::temp_dir().join(format!("rillune-set-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Player::bare(dir).unwrap();
        p.call(&json!({"do": "set", "values": {"offline": true, "autoplay": false}})).unwrap();
        let list = vec![song("yt:a", "YouTube"), song("yt:b", "YouTube"), song("yt:c", "YouTube"), song("tidal:4", "TIDAL"), song("yt:e", "YouTube")];
        (p, list)
    }
    fn ask(p: &Player, v: Value) -> Value {
        p.call(&v).unwrap()
    }
    fn why(p: &Player, v: Value) -> String {
        p.call(&v).unwrap_err().to_string()
    }
    /// Waits until the songs on their way are here, or not.
    fn over(p: &Player) -> Value {
        for _ in 0..500 {
            let now = ask(p, json!({"do": "dj_mix_getting"}));
            if now["on"] == false {
                return now;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it does not end");
    }
    fn free(p: &Player) {
        ask(p, json!({"do": "set", "values": {"offline": false}}));
        ask(p, json!({"do": "network", "wifi": true}));
    }

    #[test]
    fn a_song_is_here_can_be_loaded_or_never() {
        let (p, list) = player("can");
        let notes = p.0.engine.notes();
        let cache = p.0.data.join("audio-cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join(format!("{}.audio", rillune_core::model::digest(b"yt:a"))), b"x").unwrap();
        assert_eq!((can(&list[0], &notes).0, can(&list[1], &notes).0), ("here", "load"));
        assert_eq!(can(&list[3], &notes), ("never", "TIDAL\u{2019}s, played as it is"));
        let long = |t: &Track| Track { duration: 4000., ..t.clone() };
        assert_eq!((can(&long(&list[0]), &notes).0, can(&long(&list[1]), &notes)), ("here", ("never", "over 20 minutes, loaded when it plays")));
        assert_eq!(can(&Track { location: "/not/there.mp3".into(), ..song("l", "Local") }, &notes), ("never", "its file is gone"));
        assert_eq!(can(&song("s", "Spotify"), &notes).0, "never");
        let rows = ask(&p, json!({"do": "dj_mix_rows", "tracks": list}));
        assert_eq!(rows.as_array().unwrap().iter().map(|r| r["can"].as_str().unwrap()).collect::<Vec<_>>(), ["here", "load", "load", "never", "load"]);
    }

    #[test]
    fn nothing_is_loaded_offline_or_away_from_wifi() {
        let (p, list) = player("held");
        let get = json!({"do": "dj_mix_get", "tracks": list});
        assert_eq!(why(&p, get.clone()), "Rillune is offline, so nothing can be loaded.");
        ask(&p, json!({"do": "set", "values": {"offline": false}}));
        ask(&p, json!({"do": "network", "wifi": false}));
        assert!(why(&p, get.clone()).starts_with("Only over Wi-Fi is on"));
        // Songs on their way are let go of once the phone leaves its Wi-Fi.
        ask(&p, json!({"do": "network", "wifi": true}));
        *hold(&p.0.more.brought) = Some(Arc::new(|_, canceled, _| {
            while !canceled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            bail!("let go")
        }));
        assert_eq!(ask(&p, get.clone())["on"], true);
        assert_eq!(why(&p, get), "Songs are being loaded already. One moment.");
        ask(&p, json!({"do": "network", "wifi": false}));
        let now = ask(&p, json!({"do": "dj_mix_getting"}));
        assert_eq!((now["on"].as_bool(), now["left"].as_u64()), (Some(false), Some(4)));
        assert!(now["says"].as_str().unwrap().starts_with("Stopped before a song was loaded. Only over Wi-Fi is on"), "{now}");
    }

    #[test]
    fn songs_come_and_those_that_did_not_are_asked_for_again() {
        let (p, list) = player("come");
        free(&p);
        let cache = p.0.data.join("audio-cache");
        let bad = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let fails = bad.clone();
        *hold(&p.0.more.brought) = Some(Arc::new(move |t, _, told| {
            told(1, 2);
            if t.id == "yt:c" && fails.load(std::sync::atomic::Ordering::Relaxed) {
                bail!("The service said no.");
            }
            std::fs::create_dir_all(&cache)?;
            let path = cache.join(format!("{}.audio", rillune_core::model::digest(t.id.as_bytes())));
            std::fs::write(&path, b"not a song")?;
            Ok(path)
        }));
        ask(&p, json!({"do": "dj_mix_get", "tracks": list}));
        let now = over(&p);
        assert_eq!(now["says"], "3 songs loaded, 1 song did not come. The service said no.");
        assert_eq!((now["left"].as_u64(), now["wanted"].as_array().unwrap().len()), (Some(1), 4), "TIDAL's was not asked for");
        // Again, with all of them: only the one that is missing is.
        bad.store(false, std::sync::atomic::Ordering::Relaxed);
        ask(&p, json!({"do": "dj_mix_get", "tracks": list}));
        assert_eq!(over(&p)["says"], "1 song loaded");
        assert_eq!(why(&p, json!({"do": "dj_mix_get", "tracks": list})), "All of these songs are here already, or can't be loaded.");
    }

    #[test]
    fn what_is_put_aside_comes_back_where_it_was() {
        let (p, mut list) = player("aside");
        // TIDAL's never stand in one queue with others: the core keeps them apart.
        list[3] = song("yt:d", "YouTube");
        ask(&p, json!({"do": "queue_add", "tracks": list}));
        let ids = |v: &Value| v["songs"].as_array().unwrap().iter().map(|s| s["track"]["id"].as_str().unwrap().trim_start_matches("yt:").to_owned()).collect::<Vec<_>>();
        for _ in 0..100 {
            if ids(&ask(&p, json!({"do": "dj_set"}))).len() == 5 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let out = |i: Value| ask(&p, json!({"do": "dj_set_out", "ids": i}));
        let back = |i: Value| ask(&p, json!({"do": "dj_set_back", "ids": i}));
        let s = out(json!(["yt:b"]));
        assert_eq!((ids(&s), s["aside"][0]["id"].as_str()), (vec!["a".into(), "c".into(), "d".into(), "e".into()], Some("yt:b")));
        // At once after it, another: the first does not come back by that.
        assert_eq!(ids(&out(json!(["yt:c", "yt:d"]))), ["a", "e"]);
        assert_eq!(ids(&back(json!(["yt:b"]))), ["a", "b", "e"]);
        assert_eq!(ids(&back(json!(["yt:d"]))), ["a", "b", "d", "e"]);
        let s = back(json!(["yt:c"]));
        assert_eq!((ids(&s), s["aside"].as_array().unwrap().len()), (vec!["a".into(), "b".into(), "c".into(), "d".into(), "e".into()], 0));
        out(json!(["yt:b", "yt:e"]));
        assert_eq!(ids(&back(json!(["yt:b", "yt:e"]))), ["a", "b", "c", "d", "e"]);
        // Another list has nothing put aside.
        out(json!(["yt:b"]));
        p.0.played_from(&json!({}), &list);
        assert_eq!(ask(&p, json!({"do": "dj_set"}))["aside"], json!([]));
    }
}
