//! Two decks: the page where the listener mixes by hand. What sounds is `rillune_core`'s
//! `mix::decks`; here is what is shown of it, what is pressed, and what goes well with it.
//!
//! The page has a clock of its own, which runs only while something on it moves and the window
//! can be seen: thirty times a second for the beat, ten without effects.

use crate::{
    App, AppWindow, DeckKnob, DeckMark, DeckSide, DeckSong, Decks as Page2, MenuEntry, Nav, Page, Theme, View, clock,
    covers::{self, Covers},
    draw, frame, menus, shared,
};
use rillune_core::{
    audio::{Command, State as Playing},
    mix::decks::{Band, Deck, Decks, Do, Side, State},
    model::Track,
    store::Store,
};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, platform::Key};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The lines round a disc.
const LINES: usize = 96;
/// So many songs are suggested, and so many shown of those that were found.
const MOST: usize = 30;
const FOUND: usize = 60;
const BANDS: [Band; 3] = [Band::High, Band::Middle, Band::Bass];
const SIDES: [Side; 2] = [Side::Left, Side::Right];
const NAMES: [&str; 2] = ["left", "right"];
/// The seven knobs, the fader, and the tempo of either side.
const AIMS: usize = 10;
const EAR: usize = 6;
const FADER: usize = 7;
const TEMPO: usize = 8;
/// Whether the decks are open, for what does not run in the window's thread.
static OPEN: AtomicBool = AtomicBool::new(false);

/// What was last drawn of a side, to draw only what is new.
#[derive(Default)]
struct Drawn {
    id: String,
    ring: Option<Arc<[f32]>>,
    marks: Vec<(String, u32, bool)>,
    size: (u32, u32),
    side: DeckSide,
    lit: Option<(usize, u32)>,
}
/// A ring that is held: where it is pulled to, and where the pointer was.
struct Pull {
    side: usize,
    share: f32,
    last: f32,
}
/// What the list below was made for.
#[derive(Clone, Default, PartialEq)]
struct Asked {
    heard: String,
    known: bool,
    other: String,
    query: String,
}
/// A song below, and why it is there or may not be loaded.
struct Row {
    track: Track,
    why: String,
    bpm: f32,
    key: String,
    may: bool,
}

pub(crate) struct Table {
    /// Whether the page is shown; what sounds may still be on its way, or not have come.
    on: bool,
    decks: Option<Decks>,
    opening: bool,
    trouble: String,
    /// Held while the outputs are opened or given back, which one waits for the other with.
    gate: Arc<Mutex<()>>,
    clock: slint::Timer,
    pace: u64,
    /// Something was just pressed: it is looked at often until then.
    until: Option<Instant>,
    sides: Rc<VecModel<DeckSide>>,
    lit: Rc<VecModel<Image>>,
    beat: Rc<VecModel<f32>>,
    knobs: Rc<VecModel<DeckKnob>>,
    drawn: [Drawn; 2],
    /// How large a disc and a knob are, in the window's own measure.
    disc: u32,
    knob: u32,
    pull: Option<Pull>,
    /// The songs that lay on the decks when they were left, and where they were.
    kept: [Option<(Track, f32)>; 2],
    set: ([[f32; 3]; 2], f32),
    /// Where a song that is being loaded goes on.
    waiting: [Option<f32>; 2],
    said: Option<String>,
    volume: f32,
    /// How loud what is heard ahead began, which is where its knob goes back to.
    ear: Option<f32>,
    /// What was asked for last of each thing that is turned by steps, and when: many steps can
    /// come before the first has been done.
    aims: [Option<(f32, Instant)>; AIMS],
    /// The list they were opened from: what fits is looked for there first.
    among: Vec<Track>,
    rows: Rc<Vec<Row>>,
    asked: Option<Asked>,
    turn: u64,
    /// What the open menu is of.
    menu: Option<(Track, Option<(String, usize)>)>,
    outs: Vec<String>,
    /// For pictures and checks: outputs nobody owns, from `RILLUNE_DECKS_OUTPUTS`, and the one
    /// chosen of them. It is only shown, and no sound card is asked for it.
    invented: Option<(Vec<String>, Option<String>)>,
}
impl Table {
    pub(crate) fn new() -> Self {
        Self {
            on: false,
            decks: None,
            opening: false,
            trouble: String::new(),
            gate: Arc::default(),
            clock: slint::Timer::default(),
            pace: 0,
            until: None,
            sides: Rc::new(VecModel::from(vec![DeckSide::default(); 2])),
            lit: Rc::new(VecModel::from(vec![Image::default(); 2])),
            beat: Rc::new(VecModel::from(vec![0.; 2])),
            knobs: Rc::new(VecModel::from(vec![DeckKnob::default(); 7])),
            drawn: Default::default(),
            disc: 338,
            knob: 52,
            pull: None,
            kept: [None, None],
            set: Default::default(),
            waiting: [None, None],
            said: None,
            volume: -1.,
            ear: None,
            aims: [None; AIMS],
            among: Vec::new(),
            rows: Rc::default(),
            asked: None,
            turn: 0,
            menu: None,
            outs: Vec::new(),
            invented: std::env::var("RILLUNE_DECKS_OUTPUTS").ok().map(|n| (n.split(';').filter(|n| !n.is_empty()).map(str::to_owned).collect(), None)),
        }
    }
    /// Whether the page is there: then nothing of the ordinary player is started by a key.
    pub(crate) fn open(&self) -> bool {
        self.on
    }
    /// What the page shows. Until the decks are open these are the songs they are opened for.
    fn seen(&self) -> State {
        self.state().unwrap_or_else(|| {
            let mut decks = self.kept.each_ref().map(|k| match k {
                Some((t, _)) => Deck { track: Some(t.clone()), loading: self.opening, length: t.duration as f32, ..Deck::default() },
                None => Deck::default(),
            });
            for (d, bands) in decks.iter_mut().zip(self.set.0) {
                d.bands = bands;
            }
            State { decks, fade: self.set.1, ..State::default() }
        })
    }
    fn state(&self) -> Option<State> {
        let mut st = self.decks.as_ref().map(Decks::state)?;
        if let Some((_, chosen)) = &self.invented {
            st.ahead.clone_from(chosen);
        }
        Some(st)
    }
    /// Where a thing is turned from: where it is, or where it was last asked to go.
    fn from(&self, what: usize, seen: f32) -> f32 {
        self.aims[what].filter(|(_, at)| at.elapsed() < Duration::from_millis(250)).map_or(seen, |(v, _)| v)
    }
    fn aim(&mut self, what: usize, v: f32) -> f32 {
        self.aims[what] = Some((v, Instant::now()));
        v
    }
    fn send(&mut self, what: Do) {
        if let (Do::Ahead(to), Some((_, chosen))) = (&what, &mut self.invented) {
            chosen.clone_from(to);
            return;
        }
        if let Some(d) = &self.decks {
            d.send(what);
            self.until = Some(Instant::now() + Duration::from_millis(500));
        }
    }
}

/// The songs below. A cover is decoded when its row comes into view.
struct Rows {
    rows: Rc<Vec<Row>>,
    covers: Rc<RefCell<Covers>>,
}
impl Model for Rows {
    type Data = DeckSong;
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn row_data(&self, i: usize) -> Option<DeckSong> {
        let r = self.rows.get(i)?;
        let cover = self.covers.borrow_mut().of(&r.track, covers::ROW);
        Some(DeckSong {
            title: shared(&r.track.title),
            artist: shared(&r.track.artist),
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
            why: shared(&r.why),
            bpm: if r.bpm > 0. { shared(&format!("{:.0} BPM", r.bpm)) } else { Default::default() },
            key: shared(&r.key),
            may: r.may,
        })
    }
    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        &()
    }
}

// ------------------------------------------------------------------ what follows from a state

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
fn into(st: &State) -> String {
    match free(st) {
        Some(i) => format!("Load on the {} deck", NAMES[i]),
        None => "Both decks are playing. Pause one of them first.".into(),
    }
}
/// The line under "Mix it for me", and whether it can be pressed.
fn plan(st: &State) -> (String, bool) {
    if st.mixing.is_some() {
        return (st.plan.clone(), true);
    }
    if st.decks.iter().any(|d| d.track.is_none()) {
        return ("It wants a song on each deck".into(), false);
    }
    if st.decks.iter().any(|d| d.loading) {
        return ("One moment".into(), false);
    }
    if !st.decks.iter().any(|d| d.playing) {
        return ("Play one of them first".into(), false);
    }
    (st.plan.clone(), true)
}
fn number(bpm: f32) -> String {
    let words = format!("{bpm:.1}");
    words.strip_suffix(".0").map(str::to_owned).unwrap_or(words)
}
fn knob_says(v: f32) -> String {
    match v {
        v if v.abs() < 0.01 => "As it is".into(),
        v if v > 0. => format!("+{:.1} dB", v * 6.),
        v if v <= -0.995 => "Silent".into(),
        v => format!("Down {:.0} %", -v * 100.),
    }
}
fn fade_says(v: f32) -> String {
    match v {
        v if v.abs() < 0.01 => "Both alike".into(),
        v if v.abs() > 0.995 => format!("Only the {} deck", NAMES[usize::from(v > 0.)]),
        v => format!("{:.0} % to the {}", v.abs() * 100., NAMES[usize::from(v > 0.)]),
    }
}
/// How many lines of the ring are lit.
fn lines(share: f32) -> usize {
    ((share.clamp(0., 1.) * LINES as f32) as usize + usize::from(share > 0.)).min(LINES)
}
/// How strongly the beat is lit: all at once, then less and less, in a few steps, each of which
/// is a small picture.
fn glow(beat: f32) -> f32 {
    ((1. - beat.clamp(0., 1.)).powi(2) * 6.).round() / 6.
}
/// How far round a disc a place is, from the top and the way a clock goes.
fn round(dx: f32, dy: f32) -> f32 {
    (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.)
}
impl Pull {
    /// The pointer has gone on. Over the top it does not go from the end to the beginning.
    fn to(&mut self, at: f32) {
        let by = (at - self.last + 0.5).rem_euclid(1.) - 0.5;
        (self.share, self.last) = ((self.share + by).clamp(0., 1.), at);
    }
}
/// The tempo so many tenths of a beat a minute on, as a share of the song's own.
fn faster(d: &Deck, from: f32, tenths: f32) -> Option<f32> {
    (d.own_bpm > 0.).then(|| (((from * 10.).round() + tenths) / 10. / d.own_bpm).clamp(0.92, 1.08))
}
/// A bar, or two seconds of a song without one.
fn bar(d: &Deck) -> f32 {
    if d.own_bpm > 0. { 240. / d.own_bpm } else { 2. }
}
fn stepped(v: f32, by: f32) -> f32 {
    (((v * 10.).round() + by) / 10.).clamp(-1., 1.)
}
/// A volume so many twentieths on.
fn louder(v: f32, by: f32) -> f32 {
    (((v * 20.).round() + by) / 20.).clamp(0., 1.)
}
/// Near its middle it is in its middle: a hand would not find it otherwise.
fn caught(v: f32) -> f32 {
    if v.abs() < 0.04 { 0. } else { v.clamp(-1., 1.) }
}

// ------------------------------------------------------------------ what is shown

/// Show what is new, and say in how many milliseconds to look again; never, when nothing moves.
fn look(ui: &AppWindow, app: &mut App) -> u64 {
    let st = app.decks.seen();
    let volume = app.settings.volume * app.desk.scale();
    if app.decks.decks.is_some() && volume != app.decks.volume {
        app.decks.volume = volume;
        app.decks.decks.as_ref().inspect(|d| d.send(Do::Volume(volume)));
    }
    for i in 0..2 {
        if ready(&st.decks[i])
            && let Some(at) = app.decks.waiting[i].take()
        {
            app.decks.send(Do::Seek(SIDES[i], at));
        }
    }
    // It begins as loud as the player was; then it is as the listener had it last.
    if app.decks.ear.is_none() && app.decks.decks.is_some() && st.ahead_volume > 0. {
        app.decks.ear = Some(st.ahead_volume);
        if let Some(v) = app.slim.ahead {
            app.decks.send(Do::AheadVolume(v.clamp(0., 1.)));
        }
    }
    if st.said != app.decks.said {
        app.decks.said.clone_from(&st.said);
        if let Some(words) = &st.said {
            say(ui, words);
        }
    }
    let theme = ui.global::<Theme>();
    let rich = theme.get_rich() && !theme.get_reduced_motion();
    for i in 0..2 {
        side(app, &st, i);
        let glows = if rich && st.decks[i].playing && st.decks[i].own_bpm > 0. { glow(st.decks[i].beat) } else { 0. };
        if app.decks.beat.row_data(i) != Some(glows) {
            app.decks.beat.set_row_data(i, glows);
        }
    }
    knobs(app, &st);
    let g = ui.global::<Page2>();
    if g.get_fade() != st.fade {
        g.set_fade(st.fade);
        g.set_fade_says(shared(&fade_says(st.fade)));
    }
    let (words, can) = if app.decks.decks.is_some() {
        plan(&st)
    } else {
        (if app.decks.opening { "Waiting for the sound output" } else { "" }.to_owned(), false)
    };
    g.set_opening(app.decks.opening);
    if g.get_trouble() != app.decks.trouble.as_str() {
        g.set_trouble(shared(&app.decks.trouble));
    }
    if g.get_plan() != words.as_str() {
        g.set_plan(shared(&words));
    }
    g.set_can_mix(can);
    g.set_mixing(st.mixing.is_some());
    let ahead = st.ahead.as_deref().unwrap_or_default();
    if g.get_ahead() != ahead {
        g.set_ahead(shared(ahead));
    }
    let to = into(&st);
    if g.get_into() != to.as_str() {
        g.set_into(shared(&to));
    }
    ask(ui, app, &st);
    // While the output is waited for, whoever waits for it says when it has come.
    let moves = app.decks.decks.is_some() && (st.mixing.is_some() || st.decks.iter().any(|d| d.playing || d.loading));
    let pressed = app.decks.until.is_some_and(|u| Instant::now() < u);
    match (moves || pressed, rich || pressed || st.mixing.is_some()) {
        (false, _) => 0,
        (_, true) => 33,
        _ => 100,
    }
}

fn side(app: &mut App, st: &State, i: usize) {
    let (d, other) = (&st.decks[i], &st.decks[1 - i]);
    let id = d.track.as_ref().map(|t| t.id.clone()).unwrap_or_default();
    let scale = app.covers.borrow().scale();
    let px = (app.decks.disc as f32 * scale).round() as u32;
    let cover = cover_size(app.decks.disc);
    let new = id != app.decks.drawn[i].id;
    let resized = app.decks.drawn[i].size != (px, cover);
    let mut side = app.decks.drawn[i].side.clone();
    if new || resized {
        let picture = d.track.clone().and_then(|t| {
            let t = app.with_cover(t);
            app.covers.borrow_mut().of(&t, cover)
        });
        side.has_cover = picture.is_some();
        side.cover = picture.unwrap_or_default();
    }
    let was = &mut app.decks.drawn[i];
    let flat = [0.; LINES];
    let ring: &[f32] = if d.ring.is_empty() { &flat } else { &d.ring };
    let other_ring = !was.ring.as_ref().is_some_and(|r| Arc::ptr_eq(r, &d.ring));
    if other_ring || resized {
        side.ring = draw::disc(ring, 0..ring.len(), px);
        was.ring = Some(d.ring.clone());
        was.lit = None;
    }
    let marks: Vec<(String, u32, bool)> = d.marks.iter().map(|m| (m.name.clone(), (m.at * 100.) as u32, m.own)).collect();
    if marks != was.marks || new {
        let all: Vec<DeckMark> = d.marks.iter().map(|m| DeckMark { name: shared(&m.name), time: shared(&clock(f64::from(m.at))), own: m.own }).collect();
        side.marks = ModelRc::new(VecModel::from(all));
        was.marks = marks;
    }
    (was.id, was.size) = (id, (px, cover));
    let track = d.track.as_ref();
    let steady = d.bpm > 0. && other.bpm > 0.;
    let set = |to: &mut slint::SharedString, words: &str| {
        if to != words {
            *to = shared(words);
        }
    };
    (side.on, side.loading, side.playing, side.step) = (track.is_some(), d.loading, d.playing, d.in_step);
    side.can_step = d.in_step || (ready(d) && ready(other) && steady);
    set(&mut side.title, track.map_or("", |t| t.title.trim()));
    set(&mut side.artist, track.map_or("", |t| t.artist.trim()));
    set(&mut side.bpm, &if d.bpm > 0. { format!("{:.1}", d.bpm) } else { String::new() });
    set(&mut side.own, &if d.own_bpm > 0. { format!("BPM, own {}", number(d.own_bpm)) } else { String::new() });
    set(&mut side.key, &d.key);
    let pulled = app.decks.pull.as_ref().filter(|p| p.side == i).map(|p| p.share);
    let share = pulled.unwrap_or(if d.length > 0. { d.position / d.length } else { 0. });
    set(&mut side.place, &if ready(d) { format!("{} of {}", clock(f64::from(share * d.length)), clock(f64::from(d.length))) } else { String::new() });
    set(&mut side.why_step, match () {
        () if d.in_step => "In step with the other deck",
        () if !ready(d) || !ready(other) => "It wants a song on each deck",
        () if !steady => "Both songs need a steady beat for this",
        () => "Take the tempo and the beat of the other deck",
    });
    if side != was.side {
        was.side = side.clone();
        app.decks.sides.set_row_data(i, side);
    }
    let lit = if ready(d) { lines(share) } else { 0 };
    if was.lit != Some((lit, px)) {
        was.lit = Some((lit, px));
        app.decks.lit.set_row_data(i, draw::disc(ring, 0..lit, px));
    }
}
fn cover_size(disc: u32) -> u32 {
    (disc as f32 * 0.71).round() as u32
}

fn knobs(app: &mut App, st: &State) {
    let scale = app.covers.borrow().scale();
    for at in 0..=EAR {
        let (v, size) = if at == EAR { (st.ahead_volume, 40) } else { (st.decks[at / 3].bands[at % 3], app.decks.knob) };
        let px = (size as f32 * scale).round() as u32;
        let was = app.decks.knobs.row_data(at).unwrap_or_default();
        // A step nobody can see is not a picture.
        if (was.value - v).abs() < 0.004 && (v != 0. || was.value == 0.) && was.hand.size().width == px {
            continue;
        }
        let knob = if at == EAR {
            DeckKnob { value: v, hand: draw::level(v, px), says: shared(&format!("{:.0} %", v * 100.)) }
        } else {
            DeckKnob { value: v, hand: draw::hand(v, px), says: shared(&knob_says(v)) }
        };
        app.decks.knobs.set_row_data(at, knob);
    }
}
/// Turn a knob to there. What is heard ahead is remembered as it was set.
fn turn(app: &mut App, at: usize, v: f32) {
    if app.decks.decks.is_none() {
        return;
    }
    let v = app.decks.aim(at, v);
    if at == EAR {
        app.slim.ahead = Some(v);
        app.decks.send(Do::AheadVolume(v));
    } else {
        app.decks.send(Do::Band(SIDES[at / 3], BANDS[at % 3], v));
    }
}

// ------------------------------------------------------------------ what goes well with it

/// Look for the songs below, when they are to be others than those that are there.
fn ask(ui: &AppWindow, app: &mut App, st: &State) {
    let at = heard(st);
    let (one, two) = (&st.decks[at], &st.decks[1 - at]);
    // What fits is known once the song itself is.
    if one.loading && !app.decks.opening {
        return;
    }
    let id = |d: &Deck| d.track.as_ref().map(|t| t.id.clone()).unwrap_or_default();
    let now = Asked { heard: id(one), known: one.own_bpm > 0., other: id(two), query: ui.global::<Page2>().get_query().trim().to_owned() };
    if app.decks.asked.as_ref() == Some(&now) {
        return;
    }
    app.decks.asked = Some(now.clone());
    app.decks.turn += 1;
    let (turn, notes, data, among, song) = (app.decks.turn, app.engine.notes(), app.data.clone(), app.decks.among.clone(), one.track.clone());
    app.prefs.away(move || {
        let store = Store::to_read(&data.join("library.sqlite")).ok();
        let on = [now.heard.as_str(), now.other.as_str()];
        let known = |t: &Track| notes.get(&t.id).map(|a| (if a.kind == rillune_core::mix::Kind::Beat { a.bpm } else { 0. }, a.key.map(|k| k.code()).unwrap_or_default())).unwrap_or_default();
        let fits = |song: &Track, from: &[Track], most: usize| -> Vec<Row> { Decks::fits(&notes, song, from, most).into_iter().map(|f| Row { track: f.track, why: f.why, bpm: f.bpm, key: f.key, may: true }).collect() };
        let all = || store.as_ref().and_then(|s| s.radio_pool(100_000).ok()).unwrap_or_default();
        let rows: Vec<Row> = if !now.query.is_empty() {
            let found = store.as_ref().and_then(|s| s.page(&now.query, "", "Title", 0, FOUND).ok()).unwrap_or_default();
            let mut good = song.as_ref().map(|s| fits(s, &found, FOUND)).unwrap_or_default();
            found
                .into_iter()
                .map(|t| {
                    if let Some(i) = good.iter().position(|g| g.track.id == t.id) {
                        return good.swap_remove(i);
                    }
                    let (bpm, key) = known(&t);
                    let may = Decks::may(&t, &notes);
                    Row { why: may.clone().err().unwrap_or_default(), may: may.is_ok(), track: t, bpm, key }
                })
                .collect()
        } else if let Some(song) = &song {
            let mut rows = fits(song, &among, MOST);
            if rows.len() < MOST {
                for r in fits(song, &all(), MOST + 2) {
                    if !rows.iter().any(|x| x.track.id == r.track.id) {
                        rows.push(r);
                    }
                }
            }
            rows.retain(|r| !on.contains(&r.track.id.as_str()));
            rows.truncate(MOST);
            rows
        } else {
            let mut from = among;
            from.extend(all());
            let mut rows: Vec<Row> = Vec::new();
            for t in from {
                if rows.len() < MOST && !rows.iter().any(|r| r.track.id == t.id) && Decks::may(&t, &notes).is_ok() {
                    let (bpm, key) = known(&t);
                    rows.push(Row { track: t, why: String::new(), bpm, key, may: true });
                }
            }
            rows
        };
        Box::new(move |ui, app| {
            if app.decks.turn != turn || !app.decks.open() {
                return;
            }
            let g = ui.global::<Page2>();
            let title = song.map(|t| t.title).unwrap_or_default();
            g.set_heading(shared(heading(&now)));
            g.set_note(shared(&note(&now, &title)));
            app.decks.rows = Rc::new(rows);
            g.set_songs(ModelRc::new(Rows { rows: app.decks.rows.clone(), covers: app.covers.clone() }));
            g.set_fresh(g.get_fresh() + 1);
        })
    });
}
fn heading(a: &Asked) -> &'static str {
    match (a.query.is_empty(), a.heard.is_empty()) {
        (false, _) => "Found in your library",
        (_, true) => "Songs to begin with",
        _ => "What fits next",
    }
}
/// What stands there when there is no song to show.
fn note(a: &Asked, title: &str) -> String {
    if !a.query.is_empty() {
        "No song in your library is called that.".into()
    } else if a.heard.is_empty() {
        "No song of yours is on this computer yet. Add a folder or download one, then it can go on a deck.".into()
    } else if !a.known {
        format!("{title} has no steady beat, so nothing can be suggested. Find another song at the right.")
    } else {
        format!("Nothing else here goes well with {title}. Find another song at the right.")
    }
}

// ------------------------------------------------------------------ coming and going

fn say(ui: &AppWindow, words: &str) {
    ui.global::<Nav>().invoke_say(shared(words));
}

/// The page that is shown is or is not this one now.
pub(crate) fn shown(ui: &AppWindow, app: &mut App) {
    if app.view.page != Page::Decks {
        close(ui, app);
        return;
    }
    if app.decks.on {
        return;
    }
    let t = &mut app.decks;
    t.on = true;
    OPEN.store(true, Ordering::Relaxed);
    (t.asked, t.said, t.volume, t.pull, t.ear, t.aims) = (None, None, -1., None, None, [None; AIMS]);
    let g = ui.global::<Page2>();
    g.set_query(Default::default());
    g.set_heading(Default::default());
    g.set_note(Default::default());
    g.set_songs(ModelRc::default());
    open(app);
    run(ui, app);
}
/// Have the decks opened, away from the window's thread: an output that does not answer is
/// waited for up to a quarter of a minute. The page is there meanwhile, and can be left.
fn open(app: &mut App) {
    let t = &mut app.decks;
    t.trouble.clear();
    // One that was begun before the page was left is used for this time too.
    if t.opening || t.decks.is_some() {
        return;
    }
    t.opening = true;
    // Whatever is heard stops at once, not only when the output has been found.
    let _ = app.engine.send(Command::Pause);
    let (engine, gate) = (app.engine.clone(), t.gate.clone());
    app.prefs.away(move || {
        let _gate = gate.lock().unwrap_or_else(|e| e.into_inner());
        // For pictures and checks: an output that takes so many milliseconds, or never answers.
        let decks = match std::env::var("RILLUNE_DECKS_SLOW").as_deref() {
            Ok("never") => Err(anyhow::anyhow!("The output does not answer. Choose another one in Settings.")),
            slow => {
                std::thread::sleep(Duration::from_millis(slow.ok().and_then(|ms| ms.parse().ok()).unwrap_or(0)));
                Decks::open(engine.notes(), &engine)
            }
        };
        Box::new(move |ui, app| {
            app.decks.opening = false;
            match decks {
                Ok(decks) if app.decks.on => begin(app, decks),
                Ok(decks) => let_go(app, decks),
                Err(e) => app.decks.trouble = e.to_string(),
            }
            run(ui, app);
        })
    });
}
/// They are open: everything is as it was when they were left, or as it was asked for.
fn begin(app: &mut App, decks: Decks) {
    let t = &mut app.decks;
    t.decks = Some(decks);
    let (bands, fade) = t.set;
    for i in 0..2 {
        for (k, band) in BANDS.into_iter().enumerate() {
            if bands[i][k] != 0. {
                t.send(Do::Band(SIDES[i], band, bands[i][k]));
            }
        }
        if let Some((track, at)) = t.kept[i].take() {
            t.waiting[i] = (at > 0.).then_some(at);
            t.send(Do::Load(SIDES[i], Box::new(track)));
        }
    }
    if fade != 0. {
        t.send(Do::Fade(fade));
    }
}
/// Give the outputs back, which is waited for elsewhere too.
fn let_go(app: &App, decks: Decks) {
    let gate = app.decks.gate.clone();
    app.prefs.away(move || {
        let _gate = gate.lock().unwrap_or_else(|e| e.into_inner());
        drop(decks);
        Box::new(|_, _| {})
    });
}
fn close(ui: &AppWindow, app: &mut App) {
    ui.global::<Page2>().set_asking(false);
    if !std::mem::take(&mut app.decks.on) {
        return;
    }
    let st = app.decks.state();
    let t = &mut app.decks;
    OPEN.store(false, Ordering::Relaxed);
    t.clock.stop();
    t.pace = 0;
    t.turn += 1;
    t.until = None;
    t.rows = Rc::default();
    t.trouble.clear();
    let waiting = std::mem::take(&mut t.waiting);
    ui.global::<Page2>().set_songs(ModelRc::default());
    let (Some(st), Some(decks)) = (st, t.decks.take()) else { return };
    t.set = (st.decks.each_ref().map(|d| d.bands), st.fade);
    let mut sides = st.decks.into_iter();
    t.kept = waiting.map(|w| {
        let d = sides.next()?;
        Some((d.track?, w.unwrap_or(d.position)))
    });
    // Silent at once; the outputs close as fast as they can, and the ordinary player is as it
    // was, paused.
    for side in SIDES {
        decks.send(Do::Pause(side));
    }
    let_go(app, decks);
}

/// Look now, and have the clock come round as often as there is something to see.
fn run(ui: &AppWindow, app: &mut App) {
    let pace = if app.decks.open() && frame::seen(ui) == frame::Seen::Yes { look(ui, app) } else { 0 };
    if pace == app.decks.pace {
        return;
    }
    app.decks.pace = pace;
    if pace == 0 {
        app.decks.clock.stop();
        return;
    }
    let weak = ui.as_weak();
    app.decks.clock.start(slint::TimerMode::Repeated, Duration::from_millis(pace), move || {
        crate::WEAR.with(|w| {
            if let Some(app) = w.borrow().as_ref().and_then(std::rc::Weak::upgrade)
                && let Ok(mut app) = app.try_borrow_mut()
                && let Some(ui) = weak.upgrade()
            {
                run(&ui, &mut app);
            }
        });
    });
}

/// With the window's own clock: the two players are never heard together, whoever started the
/// other one, and what is on the page is looked after again once the window can be seen.
pub(crate) fn step(ui: &AppWindow, app: &mut App, st: &Playing) {
    if !app.decks.open() {
        return;
    }
    if st.playing {
        let _ = app.engine.send(Command::Pause);
    }
    run(ui, app);
}

fn stop(app: &mut App) {
    for side in SIDES {
        app.decks.send(Do::Pause(side));
    }
}
pub(crate) fn plays(app: &App) -> bool {
    app.decks.state().is_some_and(|st| st.decks.iter().any(|d| d.playing))
}
/// The sleep timer has run out while the decks played.
pub(crate) fn sleep(app: &mut App) -> bool {
    let played = plays(app);
    if played {
        stop(app);
    }
    played
}

/// Play or pause: a side, or the one that is heard.
fn play(app: &mut App, side: Option<usize>) {
    let Some(st) = app.decks.state() else { return };
    let i = side.unwrap_or_else(|| heard(&st));
    // The key that stops everything stops both.
    if side.is_none() && st.decks.iter().all(|d| d.playing) {
        return stop(app);
    }
    if ready(&st.decks[i]) {
        app.decks.send(if st.decks[i].playing { Do::Pause(SIDES[i]) } else { Do::Play(SIDES[i]) });
    }
}
/// The keys on the keyboard and beside it that are for the music: the decks' while they are open.
pub(crate) fn toggled(app: &mut App) -> bool {
    if !app.decks.open() {
        return false;
    }
    play(app, None);
    crate::wake();
    true
}

/// Where the media keys go: to the ordinary player, or to the decks while these are open. The
/// system tells them on a thread of its own, and they are passed on from one that only waits.
pub(crate) fn media_keys(player: mpsc::SyncSender<Command>) -> mpsc::SyncSender<Command> {
    let (to, from) = mpsc::sync_channel::<Command>(16);
    let own = player.clone();
    let passes = std::thread::Builder::new().name("media-keys".into()).spawn(move || {
        while let Ok(command) = from.recv() {
            if !OPEN.load(Ordering::Relaxed) {
                let _ = player.try_send(command);
                continue;
            }
            let plays = match command {
                Command::Play => Some(true),
                Command::Pause | Command::Stop => Some(false),
                Command::Toggle => None,
                // There is no next song here, and what the queue holds waits.
                _ => continue,
            };
            let _ = slint::invoke_from_event_loop(move || {
                crate::WEAR.with(|w| {
                    if let Some(app) = w.borrow().as_ref().and_then(std::rc::Weak::upgrade)
                        && let Ok(mut app) = app.try_borrow_mut()
                        && plays.is_none_or(|p| p != self::plays(&app))
                    {
                        toggled(&mut app);
                    }
                });
            });
        }
    });
    if passes.is_ok() { to } else { own }
}

/// Put a song on a side, from wherever it was pressed. Whether it may is found out first, away
/// from the thread that draws: its file is looked for.
pub(crate) fn put(app: &mut App, track: Track, side: usize) {
    let notes = app.engine.notes();
    app.prefs.away(move || {
        let may = Decks::may(&track, &notes);
        Box::new(move |ui, app| {
            if let Err(why) = may {
                return say(ui, &why);
            }
            app.decks.among.clear();
            lay(ui, app, track, side, 0.);
        })
    });
}
fn lay(ui: &AppWindow, app: &mut App, track: Track, side: usize, at: f32) {
    if app.decks.decks.is_some() {
        app.decks.waiting[side] = (at > 0.).then_some(at);
        app.decks.send(Do::Load(SIDES[side], Box::new(track)));
        return run(ui, app);
    }
    // It is loaded as soon as they are open.
    app.decks.kept[side] = Some((track, at));
    if app.decks.on {
        open(app);
        run(ui, app);
    } else {
        crate::go(ui, app, View { page: Page::Decks, collection: None });
    }
}
/// Open with two songs of a list: this one and the one below it, or the one that plays and what
/// comes after it, or the first two that may.
pub(crate) fn with(app: &mut App, tracks: Vec<Track>, at: Option<usize>) {
    let st = app.engine.state();
    let playing = st.queue.current().and_then(|t| tracks.iter().position(|x| x.id == t.id)).filter(|_| crate::home::from_here(app));
    let from = at.or(playing).unwrap_or(0);
    let place = if at.is_none() && playing.is_some() { st.position } else { 0. };
    let notes = app.engine.notes();
    app.prefs.away(move || {
        let mut why = None;
        let two: Vec<usize> = (from..tracks.len()).filter(|i| Decks::may(&tracks[*i], &notes).map_err(|e| why.get_or_insert(e).clone()).is_ok()).take(2).collect();
        Box::new(move |ui, app| {
            let Some(first) = two.first() else {
                return say(ui, &why.unwrap_or_else(|| "There is no song here to put on a deck.".into()));
            };
            app.decks.kept = [Some((tracks[*first].clone(), if *first == from { place } else { 0. })), two.get(1).map(|i| (tracks[*i].clone(), 0.))];
            app.decks.set = Default::default();
            // The left one is heard, the other comes in.
            app.decks.set.1 = -1.;
            app.decks.among = tracks;
            crate::go(ui, app, View { page: Page::Decks, collection: None });
        })
    });
}

// ------------------------------------------------------------------ menus

fn entry(icon: &str, text: &str, what: &str) -> MenuEntry {
    MenuEntry { icon: shared(icon), text: shared(text), what: shared(what), ..MenuEntry::default() }
}
/// Left or right, for a song of a list or of the page itself.
pub(crate) fn sides_menu(ui: &AppWindow, app: &mut App, track: Track, from: Option<(String, usize)>) {
    let mut entries = vec![entry("decks", "On the left deck", "side:0"), entry("decks", "On the right deck", "side:1")];
    if from.is_some() {
        entries.insert(0, entry("back", "Back", "back"));
    }
    let title = if from.is_some() { "Put on a deck".to_owned() } else { track.title.clone() };
    app.decks.menu = Some((track, from));
    menus::own_deck(ui, app, &title, entries);
}
/// Something of a menu made here was pressed.
pub(crate) fn picked(ui: &AppWindow, app: &mut App, what: &str) {
    if let Some(i) = what.strip_prefix("ahead:").and_then(|i| i.parse::<usize>().ok()) {
        let to = app.decks.outs.get(i).cloned();
        app.decks.send(Do::Ahead(to));
        return run(ui, app);
    }
    match (what, app.decks.menu.take()) {
        ("ahead-off", _) => {
            app.decks.send(Do::Ahead(None));
            run(ui, app);
        }
        ("back", Some((_, Some((list, i))))) => menus::song_menu(ui, app, &list, i),
        ("side:0" | "side:1", Some((track, _))) => put(app, track, usize::from(what == "side:1")),
        _ => {}
    }
}
/// The sound cards there are for listening ahead. They are looked for away from here.
fn listen(app: &mut App) {
    // The one everybody hears is no second one.
    let main = app.engine.state().device.clone();
    let invented = app.decks.invented.as_ref().map(|i| i.0.clone());
    app.prefs.away(move || {
        let mut outs = invented.unwrap_or_else(Decks::outputs);
        outs.retain(|o| *o != main);
        outs.dedup();
        Box::new(move |ui, app| {
            let Some(st) = app.decks.state() else { return };
            if outs.len() < if main.is_empty() { 2 } else { 1 } && st.ahead.is_none() {
                return say(ui, "Listening ahead needs a second sound card, such as USB headphones. There is only one here.");
            }
            let mut entries: Vec<MenuEntry> = outs.iter().enumerate().map(|(i, name)| entry(if st.ahead.as_ref() == Some(name) { "check" } else { "headphones" }, name, &format!("ahead:{i}"))).collect();
            if st.ahead.is_some() {
                entries.push(MenuEntry { line: true, ..entry("close", "Do not listen ahead", "ahead-off") });
            }
            app.decks.outs = outs;
            menus::own_deck(ui, app, "Listen ahead on", entries);
        })
    });
}

// ------------------------------------------------------------------ keys

/// A key of the page. What belongs to the ordinary player or to pages that are not here is
/// taken and does nothing, so that it does not happen unseen. Whether it was one.
fn key(ui: &AppWindow, app: &Rc<RefCell<App>>, text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    let g = ui.global::<Page2>();
    let is = |k: Key| text == slint::SharedString::from(k).as_str();
    let low = text.to_lowercase();
    if ctrl {
        match low.as_str() {
            "f" | "k" => g.set_finds(g.get_finds() + 1),
            "l" | "b" | "a" => {}
            _ if is(Key::LeftArrow) || is(Key::RightArrow) => {}
            _ => return false,
        }
        return true;
    }
    if alt {
        if is(Key::LeftArrow) {
            g.invoke_leave();
        }
        return is(Key::LeftArrow) || is(Key::RightArrow);
    }
    if shift && (is(Key::LeftArrow) || is(Key::RightArrow)) {
        let mut app = app.borrow_mut();
        if let Some(st) = app.decks.state() {
            let i = heard(&st);
            app.decks.send(Do::Seek(SIDES[i], (st.decks[i].position + if is(Key::RightArrow) { 5. } else { -5. }).clamp(0., st.decks[i].length)));
            run(ui, &mut app);
        }
        return true;
    }
    if is(Key::Escape) {
        // What was looked for goes first, then the page.
        if g.get_query().is_empty() {
            g.invoke_leave();
        } else {
            g.set_query(Default::default());
            g.invoke_find(Default::default());
        }
        return true;
    }
    match low.as_str() {
        " " => g.invoke_play(-1),
        "q" => g.invoke_play(0),
        "e" => g.invoke_play(1),
        "x" => g.invoke_mix(),
        "d" => g.invoke_leave(),
        "/" => g.set_finds(g.get_finds() + 1),
        "p" | "h" | "r" | "l" | "f" => {}
        _ => return false,
    }
    true
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Page2>();
    {
        let t = &app.borrow().decks;
        g.set_sides(ModelRc::from(t.sides.clone() as Rc<dyn Model<Data = DeckSide>>));
        g.set_lit(ModelRc::from(t.lit.clone() as Rc<dyn Model<Data = Image>>));
        g.set_beat(ModelRc::from(t.beat.clone() as Rc<dyn Model<Data = f32>>));
        g.set_knobs(ModelRc::from(t.knobs.clone() as Rc<dyn Model<Data = DeckKnob>>));
        g.set_fade_says(shared(&fade_says(0.)));
    }
    /// Do something with the app that is open, and look at what came of it.
    macro_rules! on {
        ($name:ident, |$ui:ident, $app:ident $(, $arg:ident)*| $body:expr) => {
            let (a, weak) = (app.clone(), ui.as_weak());
            g.$name(move |$($arg),*| {
                let Some($ui) = weak.upgrade() else { return };
                let mut held = a.borrow_mut();
                let $app = &mut *held;
                $body;
                run(&$ui, $app);
            });
        };
    }
    /// The same with what the decks are doing now, and a side that there is.
    macro_rules! with_deck {
        ($name:ident, |$app:ident, $side:ident, $d:ident $(, $arg:ident)*| $body:expr) => {
            on!($name, |ui, $app, at $(, $arg)*| {
                let $side = usize::from(at == 1);
                if let Some(st) = $app.decks.state() {
                    let $d = &st.decks[$side];
                    $body;
                }
            });
        };
    }
    // Told while the page is being made or the window is pulled, when the app is in use.
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_sized(move |what, px| {
        let (a, weak, px) = (a.clone(), weak.clone(), (px.round() as u32).clamp(20, 900));
        slint::Timer::single_shot(Duration::ZERO, move || {
            let (Some(ui), Ok(mut app)) = (weak.upgrade(), a.try_borrow_mut()) else { return };
            if what == "disc" {
                app.decks.disc = px;
                ui.global::<Page2>().set_cover(cover_size(px) as f32);
            } else {
                app.decks.knob = px;
            }
            run(&ui, &mut app);
        });
    });
    on!(on_play, |ui, app, at| play(app, (at >= 0).then_some(usize::from(at == 1))));
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_pull(move |at, dx, dy, phase| {
        let (Some(ui), Ok(mut app)) = (weak.upgrade(), a.try_borrow_mut()) else { return };
        let app = &mut *app;
        let (side, to) = (usize::from(at == 1), round(dx, dy));
        if phase == 0 {
            app.decks.pull = Some(Pull { side, share: to, last: to });
        } else if let Some(p) = &mut app.decks.pull {
            p.to(to);
        }
        let Some(share) = app.decks.pull.as_ref().map(|p| p.share) else { return };
        let g = ui.global::<Page2>();
        if phase >= 2 {
            app.decks.pull = None;
            g.set_pulled(Default::default());
            if phase == 2
                && let Some(st) = app.decks.state()
            {
                app.decks.send(Do::Seek(SIDES[side], share * st.decks[side].length));
            }
        }
        run(&ui, app);
        if phase < 2 {
            g.set_pulled(app.decks.drawn[side].side.place.clone());
        }
    });
    with_deck!(on_nudge, |app, i, d, n| if ready(d) { app.decks.send(Do::Seek(SIDES[i], (d.position + n * bar(d)).clamp(0., d.length))) });
    with_deck!(on_end, |app, i, d, last| if ready(d) { app.decks.send(Do::Seek(SIDES[i], if last { (d.length - 4. * bar(d)).max(0.) } else { 0. })) });
    with_deck!(on_cue, |app, i, d, k| if (k as usize) < d.marks.len() { app.decks.send(Do::Cue(SIDES[i], k as usize)) });
    with_deck!(on_set_mark, |app, i, d| if ready(d) { app.decks.send(Do::Mark(SIDES[i])) });
    with_deck!(on_unmark, |app, i, d, k| if d.marks.get(k as usize).is_some_and(|m| m.own) { app.decks.send(Do::Unmark(SIDES[i], k as usize)) });
    with_deck!(on_step, |app, i, d| app.decks.send(Do::Step(SIDES[i], !d.in_step)));
    with_deck!(on_tempo, |app, i, d, n| if n != 0. && let Some(by) = faster(d, app.decks.from(TEMPO + i, d.bpm), n) {
        app.decks.aim(TEMPO + i, by * d.own_bpm);
        app.decks.send(Do::Tempo(SIDES[i], by));
    });
    with_deck!(on_own_tempo, |app, i, d| if d.own_bpm > 0. {
        app.decks.aim(TEMPO + i, d.own_bpm);
        app.decks.send(Do::Tempo(SIDES[i], 1.));
    });
    on!(on_turn, |ui, app, at, n| {
        let at = at.clamp(0, EAR as i32) as usize;
        if let Some(st) = app.decks.state() {
            let to = if at == EAR {
                louder(app.decks.from(at, st.ahead_volume), n)
            } else {
                stepped(app.decks.from(at, st.decks[at / 3].bands[at % 3]), n)
            };
            turn(app, at, to);
        }
    });
    on!(on_set_knob, |ui, app, at, v| {
        let at = at.clamp(0, EAR as i32) as usize;
        turn(app, at, if at == EAR { v.clamp(0., 1.) } else { caught(v) });
    });
    on!(on_knob_back, |ui, app, at| {
        let at = at.clamp(0, EAR as i32) as usize;
        if at < EAR {
            turn(app, at, 0.);
        } else if let Some(v) = app.decks.ear {
            turn(app, at, v);
            // As if it had never been set.
            app.slim.ahead = None;
        }
    });
    on!(on_slide, |ui, app, n| if let Some(st) = app.decks.state() {
        let to = stepped(app.decks.from(FADER, st.fade), n);
        app.decks.aim(FADER, to);
        app.decks.send(Do::Fade(to));
    });
    on!(on_set_fade, |ui, app, v| {
        let to = app.decks.aim(FADER, caught(v));
        app.decks.send(Do::Fade(to));
    });
    on!(on_mix, |ui, app| if app.decks.state().is_some_and(|st| plan(&st).1) { app.decks.send(Do::Mix) });
    on!(on_again, |ui, app| open(app));
    on!(on_listen, |ui, app| listen(app));
    on!(on_load, |ui, app, i| {
        let rows = app.decks.rows.clone();
        if let Some(r) = rows.get(i.max(0) as usize) {
            let st = app.decks.seen();
            match free(&st) {
                _ if !r.may => say(&ui, &r.why),
                None => say(&ui, &into(&st)),
                Some(side) => lay(&ui, app, r.track.clone(), side, 0.),
            }
        }
    });
    on!(on_more, |ui, app, i| {
        let rows = app.decks.rows.clone();
        if let Some(r) = rows.get(i.max(0) as usize) {
            sides_menu(&ui, app, r.track.clone(), None);
        }
    });
    on!(on_find, |ui, app, _text| {});
    on!(on_both, |ui, app, list, i| {
        let tracks = app.model(&list).tracks();
        with(app, tracks, (i >= 0).then_some(i as usize));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_leave(move || {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<Page2>();
        let plays = plays(&a.borrow());
        if plays { g.set_asking(true) } else { g.invoke_go() }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_go(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.global::<Page2>().set_asking(false);
        let back = !a.borrow().back.is_empty();
        if back { ui.global::<Nav>().invoke_back() } else { ui.global::<Nav>().invoke_navigate(Page::Home) }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_key(move |text, ctrl, shift, alt| weak.upgrade().is_some_and(|ui| key(&ui, &a, &text, ctrl, shift, alt)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(on: bool, playing: bool) -> Deck {
        Deck { track: on.then(Track::default), playing, length: 200., bpm: 120., own_bpm: 120., ..Deck::default() }
    }
    fn state(a: Deck, b: Deck, fade: f32) -> State {
        State { decks: [a, b], fade, plan: "16 beats, bass swap".into(), ..State::default() }
    }

    #[test]
    fn the_side_that_is_heard() {
        assert_eq!(heard(&state(deck(true, true), deck(true, false), 1.)), 0);
        assert_eq!(heard(&state(deck(true, false), deck(true, true), -1.)), 1);
        // Both play, or neither: the fader says it.
        assert_eq!(heard(&state(deck(true, true), deck(true, true), 0.3)), 1);
        assert_eq!(heard(&state(deck(true, false), deck(true, false), 0.)), 0);
        // One is empty.
        assert_eq!(heard(&state(deck(false, false), deck(true, false), -1.)), 1);
    }

    #[test]
    fn a_song_goes_where_nothing_plays() {
        assert_eq!(free(&state(deck(false, false), deck(false, false), 0.)), Some(0));
        assert_eq!(free(&state(deck(true, false), deck(false, false), 0.)), Some(1));
        assert_eq!(free(&state(deck(true, true), deck(true, false), 1.)), Some(1));
        assert_eq!(free(&state(deck(true, false), deck(true, false), 0.5)), Some(0));
        let both = state(deck(true, true), deck(true, true), 0.);
        assert_eq!(free(&both), None);
        assert!(into(&both).starts_with("Both decks are playing"));
    }

    #[test]
    fn mixing_wants_two_songs_and_one_that_plays() {
        assert!(!plan(&state(deck(true, true), deck(false, false), 0.)).1);
        assert!(!plan(&state(deck(true, false), deck(true, false), 0.)).1);
        assert!(!plan(&state(deck(true, true), Deck { loading: true, ..deck(true, false) }, 0.)).1);
        assert_eq!(plan(&state(deck(true, true), deck(true, false), 0.)), ("16 beats, bass swap".to_owned(), true));
        // It can be stopped whatever else is so.
        let st = State { mixing: Some(0.5), ..state(deck(true, false), deck(true, true), 0.) };
        assert!(plan(&st).1);
    }

    #[test]
    fn the_ring_is_pulled_round_and_not_over_its_top() {
        for (at, share) in [((0., -10.), 0.), ((10., 0.), 0.25), ((0., 10.), 0.5), ((-10., 0.), 0.75)] {
            assert!((round(at.0, at.1) - share).abs() < 1e-5, "{at:?}");
        }
        let mut p = Pull { side: 0, share: 0.9, last: 0.9 };
        p.to(0.98);
        assert!((p.share - 0.98).abs() < 1e-5);
        p.to(0.06);
        assert_eq!(p.share, 1.);
        let mut p = Pull { side: 0, share: 0.05, last: 0.05 };
        p.to(0.95);
        assert_eq!(p.share, 0.);
    }

    #[test]
    fn as_many_lines_are_lit_as_have_been_heard() {
        assert_eq!((lines(0.), lines(0.001), lines(0.5), lines(1.), lines(2.)), (0, 1, 49, 96, 96));
    }

    #[test]
    fn the_beat_is_a_few_pictures_and_goes_out() {
        let all: std::collections::BTreeSet<u32> = (0..=100).map(|i| (glow(i as f32 / 100.) * 1000.) as u32).collect();
        assert_eq!((glow(0.), glow(1.)), (1., 0.));
        assert!(all.len() <= 7);
    }

    #[test]
    fn tempo_and_knobs_keep_to_their_ends() {
        let d = deck(true, true);
        assert!((faster(&d, 120., 1.).unwrap() - 120.1 / 120.).abs() < 1e-6);
        assert_eq!((faster(&d, 120., 500.), faster(&d, 120., -500.)), (Some(1.08), Some(0.92)));
        assert_eq!(faster(&Deck::default(), 0., 1.), None);
        assert_eq!((stepped(0.95, 1.), stepped(0.24, 1.), stepped(0., -5.)), (1., 0.3, -0.5));
        assert_eq!((caught(0.03), caught(-0.05), caught(3.)), (0., -0.05, 1.));
        // A volume has no middle to be caught in, and goes by twentieths.
        assert_eq!((louder(0.62, 1.), louder(0.02, -1.), louder(0.9, 5.)), (0.65, 0., 1.));
        let mut t = Table::new();
        assert_eq!(t.from(EAR, 0.4), 0.4);
        t.aim(EAR, 0.6);
        assert_eq!((t.from(EAR, 0.4), t.from(FADER, 0.1)), (0.6, 0.1));
        assert_eq!((bar(&d), bar(&Deck::default())), (2., 2.));
    }

    #[test]
    fn media_keys_reach_the_player_while_the_decks_are_shut() {
        let (player, heard) = mpsc::sync_channel(4);
        let keys = media_keys(player);
        keys.send(Command::Toggle).unwrap();
        assert!(matches!(heard.recv_timeout(Duration::from_secs(5)), Ok(Command::Toggle)));
        OPEN.store(true, Ordering::Relaxed);
        keys.send(Command::Next).unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(200)).is_err());
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn everything_is_said_in_words() {
        assert_eq!([0., 1., -0.25, -1.].map(knob_says), ["As it is", "+6.0 dB", "Down 25 %", "Silent"]);
        assert_eq!([0., -1., 0.5].map(fade_says), ["Both alike", "Only the left deck", "50 % to the right"]);
        assert_eq!((number(118.), number(117.6)), ("118".to_owned(), "117.6".to_owned()));
        let a = |heard: &str, known, query: &str| Asked { heard: heard.into(), known, query: query.into(), ..Asked::default() };
        assert_eq!([heading(&a("", false, "")), heading(&a("x", true, "")), heading(&a("x", true, "y"))], ["Songs to begin with", "What fits next", "Found in your library"]);
        assert!(note(&a("x", false, ""), "Song").contains("no steady beat") && note(&a("x", true, ""), "Song").contains("goes well with Song"));
    }
}
