//! The two decks on a phone: `rillune_core::mix::decks` with what the app asks of it, and with
//! what it keeps when they are closed, the songs and where they were, how everything was set,
//! and what was discarded.
//!
//! While they are open they are what plays: the lock screen, a headset, a call and the sleep
//! timer reach them the way they reach the ordinary player.

use crate::player::{Inner, hold, number, text, tracks};
use anyhow::{Result, bail};
use rillune_core::{
    mix::{
        decks::{Band, Can, Deck, Decks, Do, Side, State},
        keep::Notes,
    },
    model::Track,
    store::Store,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SIDES: [Side; 2] = [Side::Left, Side::Right];
const BANDS: [Band; 3] = [Band::High, Band::Middle, Band::Bass];
/// So many songs are suggested, so many shown of those that were found, and of those on this phone.
const MOST: usize = 30;
const FOUND: usize = 60;
const HERE: usize = 300;
/// An open output keeps the phone awake: after so long without a sound or a touch it goes, and
/// comes back with the next touch.
const QUIET: Duration = Duration::from_secs(180);

/// What is asked for the decks. None of it wakes the app by itself: whoever plays them looks
/// often enough, and what others are to know is told by the look after them.
const ASKED: &[&str] = &["decks_open", "decks_load", "decks_do", "decks_state", "decks_songs", "decks_out", "decks_back", "decks_close"];
pub(crate) fn knows(what: &str) -> bool {
    ASKED.contains(&what)
}

pub(crate) struct Table {
    /// Whether the listener is at the decks; the output may still be on its way, or resting.
    on: bool,
    decks: Option<Decks>,
    opening: bool,
    trouble: String,
    /// Each opening has a look after it of its own.
    turn: u64,
    /// As they were when their output was let go of, which is what is shown until it is back.
    last: State,
    /// The songs that go on the decks once these are open, and where they go on.
    kept: [Option<(Track, f32)>; 2],
    /// Where a song that is being loaded goes on.
    waiting: [Option<f32>; 2],
    /// And how fast it went there, as a share of its own tempo.
    rates: [f32; 2],
    /// The songs that were taken off, and where they were.
    off: [Option<(Track, f32)>; 2],
    /// Songs that were discarded, the last one first.
    out: Vec<Track>,
    /// The list they were opened from: what fits is looked for there first.
    among: Vec<Track>,
    /// What there was to say, and how many times something was said.
    said: (u64, String),
    /// What was sounding when a call or a pause stopped it.
    stopped: [bool; 2],
    touched: Instant,
}
impl Default for Table {
    fn default() -> Self {
        Self {
            on: false,
            decks: None,
            opening: false,
            trouble: String::new(),
            turn: 0,
            last: State::default(),
            kept: [None, None],
            waiting: [None, None],
            rates: [1.; 2],
            off: [None, None],
            out: Vec::new(),
            among: Vec::new(),
            said: Default::default(),
            stopped: [false; 2],
            touched: Instant::now(),
        }
    }
}
/// The decks of the app, and who opens or closes them just now: one waits for the other.
#[derive(Default)]
pub(crate) struct Desk {
    table: Mutex<Table>,
    gate: Mutex<()>,
}
impl Table {
    fn seen(&self) -> State {
        if let Some(d) = &self.decks {
            return d.state();
        }
        let mut st = self.last.clone();
        for (d, k) in st.decks.iter_mut().zip(&self.kept) {
            match k {
                None => *d = Deck { bands: d.bands, ..Deck::default() },
                Some((t, at)) => {
                    if d.track.as_ref().is_none_or(|was| was.id != t.id) {
                        *d = Deck { track: Some(t.clone()), length: t.duration as f32, bands: d.bands, ..Deck::default() };
                    }
                    (d.loading, d.position) = (self.opening, *at);
                }
            }
        }
        st
    }
    fn say(&mut self, words: impl Into<String>) {
        self.said = (self.said.0 + 1, words.into());
    }
    fn send(&self, what: Do) {
        if let Some(d) = &self.decks {
            d.send(what);
        }
    }
    /// Let go of the output; everything is kept as it is.
    fn rest(&mut self) -> Option<Decks> {
        let decks = self.decks.take()?;
        let mut st = decks.state();
        for i in 0..2 {
            decks.send(Do::Pause(SIDES[i]));
            let d = &mut st.decks[i];
            self.kept[i] = d.track.clone().map(|t| (t, self.waiting[i].take().unwrap_or(if d.loading { 0. } else { d.position })));
            if ready(d) {
                self.rates[i] = if d.own_bpm > 0. && d.bpm > 0. { d.bpm / d.own_bpm } else { 1. };
            }
            (d.playing, d.loading, d.fetching, d.in_step) = (false, false, None, false);
        }
        (st.mixing, st.plan, st.said) = (None, String::new(), None);
        self.last = st;
        self.turn += 1;
        Some(decks)
    }
    fn stop(&mut self) {
        let st = self.seen();
        let now = [st.decks[0].playing, st.decks[1].playing];
        if now.contains(&true) {
            self.stopped = now;
        }
        SIDES.into_iter().for_each(|s| self.send(Do::Pause(s)));
    }
}

fn ready(d: &Deck) -> bool {
    d.track.is_some() && !d.loading
}
/// The side that is heard: the one that plays, or of two the one the fader is nearer to.
fn heard(st: &State) -> usize {
    let [a, b] = &st.decks;
    match (a.playing, b.playing) {
        (true, false) => 0,
        (false, true) => 1,
        _ if a.track.is_none() != b.track.is_none() => usize::from(a.track.is_none()),
        _ => usize::from(st.fade > 0.),
    }
}
/// Where the next song goes: an empty side, or one that does not play, the one that is not heard
/// before the other.
fn free(st: &State) -> Option<usize> {
    let other = 1 - heard(st);
    (0..2).find(|i| st.decks[*i].track.is_none()).or_else(|| [other, 1 - other].into_iter().find(|i| !st.decks[*i].playing))
}
/// The line that says how the mix goes, and whether it can be asked for.
fn plan(st: &State) -> (String, bool) {
    let not = |why: &str| (why.to_owned(), false);
    match () {
        () if st.mixing.is_some() => (st.plan.clone(), true),
        () if st.decks.iter().any(|d| d.track.is_none()) => not("It wants a song on each deck"),
        () if st.decks.iter().any(|d| d.loading) => not("One moment"),
        () if !st.decks.iter().any(|d| d.playing) => not("Play one of them first"),
        () => (st.plan.clone(), true),
    }
}
/// What is drawn of a song, once for each time it is loaded.
fn shape(d: &Deck) -> String {
    d.track.as_ref().filter(|_| !d.wave.is_empty()).map(|t| format!("{} {:x}", t.id, d.wave.as_ptr() as usize)).unwrap_or_default()
}
fn drawn(d: &Deck) -> Value {
    let small = |all: &[f32]| all.iter().map(|v| (v.clamp(0., 1.) * 100.).round() as u8).collect::<Vec<_>>();
    let bars: Vec<f64> = d.bars.iter().map(|b| (f64::from(*b) * 1000.).round() / 1000.).collect();
    json!({"ring": small(&d.ring), "wave": small(&d.wave), "bars": bars})
}
fn side_of(v: &Value) -> Option<usize> {
    v["side"].as_u64().map(|s| usize::from(s == 1))
}
/// A row below: a song, why it is there, and whether it can be loaded.
fn row(track: Track, why: String, bpm: f32, key: String, notes: &Notes) -> Value {
    let (can, not) = match Decks::can(&track, notes) {
        Can::Now => ("here", String::new()),
        Can::Fetched => ("load", String::new()),
        Can::Not(not) => ("never", not),
    };
    json!({"track": track, "why": why, "bpm": bpm, "key": key, "can": can, "not": not})
}

impl Inner {
    pub(crate) fn decks_asked(self: &Arc<Self>, v: &Value) -> Result<Value> {
        let desk = &self.more.desk;
        let ok = Ok(json!(true));
        match text(v, "do") {
            "decks_state" => return Ok(self.decks_state(v)),
            "decks_songs" => return self.decks_songs(text(v, "tab"), text(v, "query").trim()),
            "decks_close" => {
                {
                    let mut t = hold(&desk.table);
                    t.on = false;
                    t.stopped = [false; 2];
                    t.trouble.clear();
                }
                self.decks_rest();
                return ok;
            }
            _ => hold(&desk.table).touched = Instant::now(),
        }
        match text(v, "do") {
            "decks_open" => {
                let track: Option<Track> = serde_json::from_value(v["track"].clone()).ok().filter(|t: &Track| !t.id.is_empty());
                if let Some(t) = &track {
                    self.may_lie(t)?;
                }
                let with = if v["with"].as_bool() == Some(true) { self.with()? } else { None };
                let mut t = hold(&desk.table);
                if let Some((kept, among)) = with
                    && t.decks.is_none()
                {
                    t.last = State { fade: -1., ..State::default() };
                    (t.kept, t.among) = (kept, among);
                }
                t.on = true;
                t.trouble.clear();
                drop(t);
                if let Some(t) = track {
                    self.lay(t, side_of(v), 0.)?;
                }
                self.decks_need();
            }
            "decks_load" => {
                let track: Track = serde_json::from_value(v["track"].clone())?;
                self.may_lie(&track)?;
                let side = self.lay(track, side_of(v), 0.)?;
                self.decks_need();
                return Ok(json!({"side": side}));
            }
            "decks_out" => {
                let list = tracks(&v["tracks"])?;
                let mut t = hold(&desk.table);
                t.out.retain(|o| !list.iter().any(|l| l.id == o.id));
                t.out.splice(0..0, list);
            }
            "decks_back" => {
                let ids: HashSet<String> = serde_json::from_value(v["ids"].clone())?;
                hold(&desk.table).out.retain(|o| !ids.contains(&o.id));
            }
            _ => return self.decks_do(v),
        }
        ok
    }
    /// Whether a song can go on a deck: from this phone, or loaded onto it first.
    fn may_lie(&self, track: &Track) -> Result<()> {
        match Decks::can(track, &self.engine.notes()) {
            Can::Not(why) => bail!(why),
            Can::Fetched => self.may_not_load().map_or(Ok(()), |why| bail!("This song isn\u{2019}t on this phone. {why}")),
            Can::Now => Ok(()),
        }
    }
    /// The song that plays, where it is, and the next one that may go beside it.
    #[allow(clippy::type_complexity)]
    fn with(&self) -> Result<Option<([Option<(Track, f32)>; 2], Vec<Track>)>> {
        let st = self.engine.state();
        let Some(now) = st.queue.current().cloned() else { return Ok(None) };
        self.may_lie(&now)?;
        let next = st.queue.tracks.iter().skip(st.queue.current.unwrap_or(0) + 1).take(50).find(|t| t.id != now.id && self.may_lie(t).is_ok()).cloned();
        Ok(Some(([Some((now, st.position)), next.map(|t| (t, 0.))], st.queue.tracks.clone())))
    }
    fn lay(&self, track: Track, side: Option<usize>, at: f32) -> Result<usize> {
        let mut t = hold(&self.more.desk.table);
        let st = t.seen();
        let Some(i) = side.or_else(|| free(&st)) else { bail!("Both decks are playing. Pause one of them first.") };
        if st.decks[i].playing {
            bail!("Pause this side before you load another song on it.");
        }
        (t.stopped[i], t.rates[i]) = (false, 1.);
        if t.decks.is_some() {
            t.waiting[i] = (at > 0.).then_some(at);
            t.send(Do::Load(SIDES[i], Box::new(track)));
        } else {
            t.kept[i] = Some((track, at));
        }
        Ok(i)
    }
    /// The output is opened if it is not there, beside whoever asked: one that does not answer
    /// is waited for up to a quarter of a minute.
    fn decks_need(self: &Arc<Self>) {
        {
            let mut t = hold(&self.more.desk.table);
            if t.decks.is_some() || t.opening || !t.on {
                return;
            }
            t.opening = true;
        }
        let p = self.clone();
        if std::thread::Builder::new().name("rillune-decks-open".into()).spawn(move || p.decks_open()).is_err() {
            hold(&self.more.desk.table).opening = false;
        }
    }
    fn decks_open(self: &Arc<Self>) {
        let _gate = hold(&self.more.desk.gate);
        let opened = Decks::open(self.engine.notes(), &self.engine, Some(self.fetch()));
        let kept = hold(&self.more.desk.table).kept.clone();
        let may = kept.map(|k| k.map(|(t, _)| self.may_lie(&t).map_err(|e| e.to_string())));
        let mut t = hold(&self.more.desk.table);
        t.opening = false;
        let decks = match opened {
            Ok(decks) if t.on => decks,
            Ok(decks) => {
                drop(t);
                return drop(decks);
            }
            Err(e) => {
                t.trouble = e.to_string();
                drop(t);
                return self.raise();
            }
        };
        // Everything is as it was when they were left, or as it was asked for.
        let last = t.last.clone();
        for (i, may) in may.into_iter().enumerate() {
            for (k, band) in BANDS.into_iter().enumerate() {
                if last.decks[i].bands[k] != 0. {
                    decks.send(Do::Band(SIDES[i], band, last.decks[i].bands[k]));
                }
            }
            let Some((track, at)) = t.kept[i].take() else { continue };
            if let Some(Err(why)) = may {
                t.say(why);
                continue;
            }
            t.waiting[i] = (at > 0.).then_some(at);
            decks.send(Do::Load(SIDES[i], Box::new(track)));
        }
        if last.fade != 0. {
            decks.send(Do::Fade(last.fade));
        }
        t.decks = Some(decks);
        t.turn += 1;
        t.touched = Instant::now();
        let (turn, p) = (t.turn, self.clone());
        drop(t);
        let _ = std::thread::Builder::new().name("rillune-decks-look".into()).spawn(move || p.decks_look(turn));
        self.raise();
    }
    /// For as long as they are open: what they say is kept until it is read, the lock screen is
    /// told, the sleep timer runs, and an output nobody uses goes.
    fn decks_look(&self, turn: u64) {
        let (mut said, mut shown, mut scale) = (None, (false, String::new()), 1f32);
        loop {
            let (moves, news, idle, st) = {
                let mut t = hold(&self.more.desk.table);
                if t.turn != turn {
                    return;
                }
                let Some(st) = t.decks.as_ref().map(Decks::state) else { return };
                if st.said != said {
                    said.clone_from(&st.said);
                    if let Some(words) = said.clone() {
                        t.say(words);
                    }
                }
                for (i, d) in st.decks.iter().enumerate() {
                    if !ready(d) {
                        continue;
                    }
                    if let Some(at) = t.waiting[i].take() {
                        t.send(Do::Seek(SIDES[i], at));
                    }
                    let rate = std::mem::replace(&mut t.rates[i], 1.);
                    if rate != 1. {
                        t.send(Do::Tempo(SIDES[i], rate));
                    }
                }
                let moves = st.decks.iter().any(|d| d.playing || d.loading);
                if moves {
                    t.touched = Instant::now();
                }
                let now = (st.decks.iter().any(|d| d.playing), st.decks[heard(&st)].track.as_ref().map(|t| t.id.clone()).unwrap_or_default());
                let news = now != shown;
                shown = now;
                (moves, news, t.touched.elapsed() > QUIET, st)
            };
            if news {
                self.raise();
            }
            if idle {
                self.decks_rest();
                return;
            }
            if shown.0 {
                let d = &st.decks[heard(&st)];
                let step = {
                    let mut sleep = hold(&self.sleep);
                    sleep.is_last(false);
                    sleep.is_set().then(|| sleep.step(Instant::now(), &shown.1, f64::from(d.position), f64::from(d.length)))
                };
                if let Some(step) = step {
                    let mut t = hold(&self.more.desk.table);
                    let to = if step.pause { 1. } else { step.scale };
                    if step.pause {
                        t.stop();
                    }
                    if (to - scale).abs() >= 0.01 {
                        scale = to;
                        t.send(Do::Volume(to));
                    }
                    drop(t);
                    if step.pause {
                        self.raise();
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(if moves { 60 } else { 120 }));
        }
    }
    /// The output goes, and the ordinary player may play again.
    pub(crate) fn decks_rest(&self) {
        let _gate = hold(&self.more.desk.gate);
        let decks = hold(&self.more.desk.table).rest();
        if decks.is_some() {
            // Waited for without the table: the app goes on looking at it.
            drop(decks);
            self.raise();
        }
    }
    /// Offline, or away from the listener's Wi-Fi: a song on its way to a deck is let go of.
    pub(crate) fn decks_still_load(&self) {
        let st = hold(&self.more.desk.table).decks.as_ref().map(Decks::state);
        let Some(st) = st.filter(|s| s.decks.iter().any(|d| d.fetching.is_some())) else { return };
        if let Some(why) = self.may_not_load() {
            let mut t = hold(&self.more.desk.table);
            (0..2).filter(|i| st.decks[*i].fetching.is_some()).for_each(|i| t.send(Do::Off(SIDES[i])));
            t.say(why);
        }
    }

    fn decks_do(self: &Arc<Self>, v: &Value) -> Result<Value> {
        let side = side_of(v).unwrap_or(0);
        let (s, to, n) = (SIDES[side], number(v, "v") as f32, v["n"].as_i64().unwrap_or(0));
        let ask = text(v, "ask");
        let st = hold(&self.more.desk.table).seen();
        let d = &st.decks[side];
        let on = || v["on"].as_bool().unwrap_or(false);
        let mut what = match ask {
            "play" => Do::Play(s),
            "pause" => Do::Pause(s),
            "seek" => Do::Seek(s, to),
            // So many bars on, or two seconds each in a song without one.
            "nudge" => Do::Seek(s, (d.position + n as f32 * if d.own_bpm > 0. { 240. / d.own_bpm } else { 2. }).clamp(0., d.length)),
            "band" => Do::Band(s, BANDS[(n.clamp(0, 2)) as usize], to),
            "fade" => Do::Fade(to),
            "cue" => Do::Cue(s, n.max(0) as usize),
            "mark" => Do::Mark(s),
            "unmark" => Do::Unmark(s, n.max(0) as usize),
            "step" => Do::Step(s, on()),
            "tempo" => Do::Tempo(s, to),
            "mix" => Do::Mix,
            "off" => {
                let mut t = hold(&self.more.desk.table);
                let Some(track) = d.track.clone() else { return Ok(json!(true)) };
                t.off[side] = Some((track, if d.loading { 0. } else { d.position }));
                (t.waiting[side], t.stopped[side]) = (None, false);
                if t.decks.is_none() {
                    t.kept[side] = None;
                    return Ok(json!(true));
                }
                Do::Off(s)
            }
            "back" => {
                let off = hold(&self.more.desk.table).off[side].clone();
                let Some((track, at)) = off else { return Ok(json!(true)) };
                self.may_lie(&track)?;
                self.lay(track, Some(side), at)?;
                self.decks_need();
                return Ok(json!(true));
            }
            other => bail!("There is nothing called {other}"),
        };
        let mut t = hold(&self.more.desk.table);
        if !t.on {
            bail!("The decks are closed.");
        }
        t.stopped = [false; 2];
        if t.decks.is_some() {
            t.send(what);
            return Ok(json!(true));
        }
        // The output was let go of meanwhile: what can be set without it is.
        match &what {
            Do::Seek(_, to) if to.is_finite() => {
                if let Some(k) = &mut t.kept[side] {
                    k.1 = to.max(0.);
                }
                return Ok(json!(true));
            }
            Do::Band(_, _, to) => {
                t.last.decks[side].bands[(n.clamp(0, 2)) as usize] = to.clamp(-1., 1.);
                return Ok(json!(true));
            }
            Do::Fade(to) => {
                t.last.fade = to.clamp(-1., 1.);
                return Ok(json!(true));
            }
            Do::Play(_) => {}
            // It wants songs that are there, which takes a moment.
            _ => what = Do::Pause(s),
        }
        drop(t);
        self.decks_need();
        let p = self.clone();
        std::thread::Builder::new().name("rillune-decks-then".into()).spawn(move || {
            for _ in 0..400 {
                {
                    let t = hold(&p.more.desk.table);
                    if t.decks.is_some() {
                        return t.send(what);
                    }
                    if !t.opening {
                        return;
                    }
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        })?;
        Ok(json!(true))
    }
    fn decks_state(&self, v: &Value) -> Value {
        let t = hold(&self.more.desk.table);
        let st = t.seen();
        let (words, can_mix) = if t.decks.is_some() { plan(&st) } else { (if t.opening { "Waiting for the sound" } else { "" }.to_owned(), false) };
        let steady = st.decks.iter().all(|d| ready(d) && d.own_bpm > 0.);
        let sides: Vec<Value> = st
            .decks
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let shape = shape(d);
                let mut one = json!({
                    "track": d.track, "loading": d.loading, "fetching": d.fetching, "playing": d.playing, "position": d.position, "length": d.length, "bpm": d.bpm, "own": d.own_bpm,
                    "key": d.key, "in_step": d.in_step, "can_step": d.in_step || steady, "bands": d.bands, "shape": shape,
                    "marks": d.marks.iter().map(|m| json!({"name": m.name, "at": m.at, "own": m.own})).collect::<Vec<_>>(),
                    "back": t.off[i].as_ref().filter(|_| d.track.is_none()).map(|o| o.0.title.clone()).unwrap_or_default(),
                });
                // Many thousand values, which are the same for as long as the song lies there.
                if !shape.is_empty() && v["seen"][i].as_str() != Some(&shape) {
                    one["drawn"] = drawn(d);
                }
                one
            })
            .collect();
        json!({
            "on": t.on, "open": t.decks.is_some(), "opening": t.opening, "trouble": t.trouble, "sides": sides, "fade": st.fade, "mixing": st.mixing, "plan": words, "can_mix": can_mix,
            "into": free(&st), "heard": heard(&st), "out": t.out.len(), "said": [t.said.0, t.said.1],
        })
    }
    /// The songs below the decks: what fits the one that is heard, what is on this phone, what was
    /// discarded, or what has these words.
    fn decks_songs(&self, tab: &str, query: &str) -> Result<Value> {
        let (st, out, among) = {
            let t = hold(&self.more.desk.table);
            (t.seen(), t.out.clone(), t.among.clone())
        };
        let notes = self.engine.notes();
        let store = Store::to_read(&self.data.join("library.sqlite"))?;
        let song = st.decks[heard(&st)].track.clone();
        let on: Vec<String> = st.decks.iter().filter_map(|d| d.track.as_ref()).map(|t| t.id.clone()).collect();
        let known = |t: &Track| notes.get(&t.id).map(|a| (if a.kind == rillune_core::mix::Kind::Beat { a.bpm } else { 0. }, a.key.map(|k| k.code()).unwrap_or_default())).unwrap_or_default();
        let plain = |t: Track| {
            let (bpm, key) = known(&t);
            row(t, String::new(), bpm, key, &notes)
        };
        let all = || store.radio_pool(100_000).unwrap_or_default();
        let gone: HashSet<&str> = out.iter().map(|t| t.id.as_str()).collect();
        let away = |t: &Track| gone.contains(t.id.as_str()) || on.contains(&t.id);
        let mut heading = "";
        let note: String;
        let list: Vec<Value> = if !query.is_empty() {
            (heading, note) = ("Found in your library", "No song in your library is called that.".into());
            let found = store.page(query, "", "Title", 0, FOUND).unwrap_or_default();
            let good = song.as_ref().map(|s| Decks::fits(&notes, s, &found, FOUND)).unwrap_or_default();
            found
                .into_iter()
                .map(|t| match good.iter().find(|g| g.track.id == t.id) {
                    Some(g) => row(t, g.why.clone(), g.bpm, g.key.clone(), &notes),
                    None => plain(t),
                })
                .collect()
        } else if tab == "out" {
            note = "Songs you discard wait here until you put them back.".into();
            out.iter().cloned().map(plain).collect()
        } else if tab == "here" {
            note = "No other song is on this phone yet. Load one from What fits, or find one with the search.".into();
            let mut seen = HashSet::new();
            among.into_iter().chain(all()).filter(|t| !away(t) && seen.insert(t.id.clone()) && Decks::can(t, &notes) == Can::Now).take(HERE).map(plain).collect()
        } else if let Some(song) = &song {
            heading = "What fits next";
            note = if notes.get(&song.id).is_none() { format!("Rillune gets to know {} first.", song.title) } else { format!("Nothing here goes well with {}. Find another song with the search.", song.title) };
            let mut found = Decks::fits(&notes, song, &among, MOST + gone.len());
            if found.len() < MOST {
                for f in Decks::fits(&notes, song, &all(), MOST + 2 + gone.len()) {
                    if !found.iter().any(|x| x.track.id == f.track.id) {
                        found.push(f);
                    }
                }
            }
            found.into_iter().filter(|f| !away(&f.track)).take(MOST).map(|f| row(f.track, f.why, f.bpm, f.key, &notes)).collect()
        } else {
            (heading, note) = ("Songs to begin with", "There is no song in your library yet that can go on a deck.".into());
            // What is here already, and behind it what can be loaded.
            let (mut here, mut later, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
            for t in among.into_iter().chain(all()) {
                if here.len() == MOST {
                    break;
                }
                if away(&t) || !seen.insert(t.id.clone()) {
                    continue;
                }
                match Decks::can(&t, &notes) {
                    Can::Now => here.push(t),
                    Can::Fetched if later.len() < MOST => later.push(t),
                    _ => {}
                }
            }
            here.into_iter().chain(later).take(MOST).map(plain).collect()
        };
        Ok(json!({"heading": heading, "note": note, "songs": list, "out": out.len()}))
    }

    /// What reaches the ordinary player from the lock screen, a headset, a call or a car is the
    /// decks' while these are open. Something else that is to be played closes them.
    pub(crate) fn decks_take(self: &Arc<Self>, v: &Value) -> Option<Result<Value>> {
        let what = text(v, "do");
        if !matches!(what, "toggle" | "resume" | "pause" | "stop" | "next" | "previous" | "seek" | "renew" | "play" | "select" | "come_back" | "play_on") {
            return None;
        }
        let mut t = hold(&self.more.desk.table);
        if !t.on {
            return None;
        }
        t.touched = Instant::now();
        let st = t.seen();
        let plays = st.decks.iter().any(|d| d.playing);
        match what {
            "play" | "select" | "come_back" | "play_on" => {
                t.on = false;
                drop(t);
                self.decks_rest();
                return None;
            }
            // The phone took the output away, for a call or with the headphones: another one is
            // opened, and everything is where it was.
            "renew" => {
                drop(t);
                self.decks_rest();
                self.decks_need();
            }
            "pause" | "stop" => t.stop(),
            "toggle" if plays => t.stop(),
            "resume" if plays => {}
            "toggle" | "resume" => {
                let mut sides: Vec<usize> = (0..2).filter(|i| t.stopped[*i] && st.decks[*i].track.is_some()).collect();
                if sides.is_empty() && st.decks[heard(&st)].track.is_some() {
                    sides.push(heard(&st));
                }
                drop(t);
                return Some(sides.into_iter().try_for_each(|i| self.decks_do(&json!({"ask": "play", "side": i})).map(|_| ())).map(|()| json!(true)));
            }
            "seek" => {
                let i = heard(&st);
                drop(t);
                return Some(self.decks_do(&json!({"ask": "seek", "side": i, "v": number(v, "to")})));
            }
            // There is no next song here, and what the queue holds waits.
            _ => {}
        }
        Some(Ok(json!(true)))
    }
    /// What the decks are to the lock screen: the song that is heard. Nothing while they are
    /// closed or empty.
    pub(crate) fn decks_now(&self) -> Option<Value> {
        let t = hold(&self.more.desk.table);
        if !t.on {
            return None;
        }
        let st = t.seen();
        let d = &st.decks[heard(&st)];
        let track = d.track.as_ref()?;
        Some(json!({
            "track": track, "position": d.position, "duration": d.length, "playing": st.decks.iter().any(|d| d.playing), "loading": false,
            "speed": if d.own_bpm > 0. && d.bpm > 0. { d.bpm / d.own_bpm } else { 1. },
        }))
    }
    pub(crate) fn decks_play(&self) -> bool {
        let t = hold(&self.more.desk.table);
        t.on && t.decks.as_ref().is_some_and(|d| d.state().decks.iter().any(|d| d.playing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;

    fn song(id: &str) -> Track {
        Track { id: id.into(), title: format!("Song {id}"), artist: "Ada".into(), source: "YouTube".into(), duration: 200., ..Track::default() }
    }
    fn player(name: &str) -> Player {
        let dir = std::env::temp_dir().join(format!("rillune-decks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Player::bare(dir).unwrap();
        // An output no machine has: nothing sounds, and the decks have to say so.
        p.call(&json!({"do": "set", "values": {"offline": true, "autoplay": false, "device": "Nowhere"}})).unwrap();
        p
    }
    fn ask(p: &Player, v: Value) -> Value {
        p.call(&v).unwrap()
    }
    fn closed(p: &Player) -> Value {
        for _ in 0..1500 {
            let st = ask(p, json!({"do": "decks_state"}));
            if st["opening"] == false {
                return st;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it opens for ever");
    }
    fn deck(playing: bool, loading: bool, there: bool) -> Deck {
        Deck { track: there.then(|| song("x")), playing, loading, ..Deck::default() }
    }

    #[test]
    fn without_an_output_they_say_so_and_the_songs_stay() {
        let p = player("none");
        let cache = p.0.data.join("audio-cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join(format!("{}.audio", rillune_core::model::digest(b"a"))), b"x").unwrap();
        assert_eq!(ask(&p, json!({"do": "decks_state"}))["on"], false);
        assert_eq!(p.call(&json!({"do": "decks_do", "ask": "play"})).unwrap_err().to_string(), "The decks are closed.");
        ask(&p, json!({"do": "decks_open", "track": song("a")}));
        let st = closed(&p);
        assert_eq!((st["on"].as_bool(), st["open"].as_bool()), (Some(true), Some(false)));
        assert!(!st["trouble"].as_str().unwrap().is_empty(), "{st}");
        assert_eq!((st["sides"][0]["track"]["id"].as_str(), st["into"].as_u64()), (Some("a"), Some(1)));
        // What can be set without a sound is, and stays.
        ask(&p, json!({"do": "decks_do", "ask": "fade", "v": -0.5}));
        ask(&p, json!({"do": "decks_do", "ask": "band", "side": 0, "n": 2, "v": -1}));
        ask(&p, json!({"do": "decks_do", "ask": "seek", "side": 0, "v": 42}));
        let st = ask(&p, json!({"do": "decks_state"}));
        assert_eq!((st["fade"].as_f64(), st["sides"][0]["bands"][2].as_f64(), st["sides"][0]["position"].as_f64()), (Some(-0.5), Some(-1.), Some(42.)));
        // The lock screen shows the deck's song, and a press on it is the decks'.
        let now = ask(&p, json!({"do": "state"}));
        assert_eq!((now["track"]["id"].as_str(), now["decks"].as_bool(), now["playing"].as_bool()), (Some("a"), Some(true), Some(false)));
        ask(&p, json!({"do": "pause"}));
        ask(&p, json!({"do": "next"}));
        // Taken off it can be put back.
        ask(&p, json!({"do": "decks_do", "ask": "off", "side": 0}));
        assert_eq!(ask(&p, json!({"do": "decks_state"}))["sides"][0]["back"], "Song a");
        ask(&p, json!({"do": "decks_do", "ask": "back", "side": 0}));
        let st = closed(&p);
        assert_eq!((st["sides"][0]["track"]["id"].as_str(), st["sides"][0]["position"].as_f64()), (Some("a"), Some(42.)));
        // They are left and come back as they were, and something else that plays closes them.
        ask(&p, json!({"do": "decks_close"}));
        assert_eq!(ask(&p, json!({"do": "state"}))["decks"], false);
        ask(&p, json!({"do": "decks_open"}));
        assert_eq!(closed(&p)["sides"][0]["track"]["id"], "a");
        let _ = p.call(&json!({"do": "select", "index": 0}));
        assert_eq!(ask(&p, json!({"do": "decks_state"}))["on"], false);
    }

    #[test]
    fn what_cannot_go_on_a_deck_says_why() {
        let p = player("why");
        let why = |t: Track| p.call(&json!({"do": "decks_load", "track": t})).unwrap_err().to_string();
        assert!(why(song("b")).ends_with("Rillune is offline, so nothing can be loaded."));
        assert!(why(Track { source: "TIDAL".into(), ..song("tidal:1") }).contains("TIDAL"));
        assert!(why(Track { duration: 4000., ..song("c") }).contains("20 minutes"));
        assert!(p.call(&json!({"do": "decks_open", "track": song("b")})).is_err());
        assert_eq!(ask(&p, json!({"do": "decks_state"}))["on"], false, "it is not opened for nothing");
    }

    #[test]
    fn the_songs_below_and_those_put_aside() {
        let p = player("songs");
        for id in ["a", "b", "c"] {
            hold(&p.0.store).upsert(&song(id)).unwrap();
        }
        let songs = |tab: &str, query: &str| ask(&p, json!({"do": "decks_songs", "tab": tab, "query": query}));
        let ids = |v: &Value| {
            let mut all: Vec<String> = v["songs"].as_array().unwrap().iter().map(|r| r["track"]["id"].as_str().unwrap().to_owned()).collect();
            all.sort();
            all
        };
        let first = songs("fits", "");
        assert_eq!((first["heading"].as_str(), ids(&first), first["songs"][0]["can"].as_str()), (Some("Songs to begin with"), vec!["a".into(), "b".into(), "c".into()], Some("load")));
        assert_eq!(ids(&songs("here", "")), Vec::<String>::new());
        ask(&p, json!({"do": "decks_out", "tracks": [song("b")]}));
        assert_eq!((ids(&songs("fits", "")), ids(&songs("out", ""))), (vec!["a".into(), "c".into()], vec!["b".to_owned()]));
        assert_eq!(ids(&songs("fits", "song b")), ["b"], "the search finds it all the same");
        ask(&p, json!({"do": "decks_back", "ids": ["b"]}));
        assert_eq!(ids(&songs("fits", "")).len(), 3);
        assert!(hold(&p.0.store).get("b").unwrap().is_some(), "the library is not touched");
    }

    #[test]
    fn the_next_song_goes_where_nothing_is_heard() {
        let st = |a, b, fade| State { decks: [a, b], fade, ..State::default() };
        let (none, rests, plays) = (deck(false, false, false), deck(false, false, true), deck(true, false, true));
        assert_eq!(free(&st(none.clone(), none.clone(), 0.)), Some(0));
        assert_eq!(free(&st(plays.clone(), none, 0.)), Some(1));
        assert_eq!(free(&st(plays.clone(), rests.clone(), 1.)), Some(1));
        assert_eq!(free(&st(rests.clone(), rests.clone(), 1.)), Some(0));
        assert_eq!(free(&st(plays.clone(), plays.clone(), 0.)), None);
        assert_eq!(plan(&st(rests.clone(), rests, 0.)), ("Play one of them first".into(), false));
        assert!(!plan(&st(plays, deck(false, true, true), 0.)).1);
    }

    #[test]
    fn a_wave_is_sent_once() {
        let mut d = deck(false, false, true);
        assert_eq!(shape(&d), "");
        (d.wave, d.ring, d.bars) = (Arc::from([0., 0.5, 1.]), Arc::from([1.]), Arc::from([0.1234]));
        assert_eq!(drawn(&d), json!({"wave": [0, 50, 100], "ring": [100], "bars": [0.123]}));
        assert_eq!(shape(&d), shape(&d.clone()));
    }
}
