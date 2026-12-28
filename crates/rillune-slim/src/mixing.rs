//! A list as one set: how fast each of its songs is, how one goes over into the next, and what
//! comes next while it plays. What is known of the songs is asked of `rillune_core::mix` on a
//! thread of its own: it reads the library, and looks for the files there are.

use crate::{App, AppWindow, MixRow, Mixing, Nav, Page, clock, covers, draw, home, prefs, shared};
use rillune_core::{
    audio::{Command, State},
    mix::{
        Analysis, Ask, Live, Row, Style, Transition,
        decks::{Can, Decks},
        gather::Gather,
        live,
    },
    model::Track,
    source::tidal::is_tidal,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

/// While songs are being heard the list is looked at again this often, at most.
const AGAIN: Duration = Duration::from_millis(700);
/// The height of the line of energies, as `EnergyLine` has it.
const LINE: f32 = 92.;
/// What comes next is said beside every page when it is this near.
const SOON: f32 = 90.;

/// What is known of a song of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    Known,
    /// Its file is here: it will be heard, or is being heard.
    Coming,
    /// There is no file of it yet.
    Away,
    /// Its file is here and could not be made anything of.
    Never,
    Tidal,
}

pub(crate) struct Mixer {
    /// Which songs, set how, are shown; nothing while no list is.
    shown: Option<u64>,
    version: u64,
    asked: Option<Instant>,
    busy: bool,
    /// Counted up with every list, so that an answer for another one is let go of.
    turn: u64,
    hearing: usize,
    energies: Vec<Option<f32>>,
    ids: Vec<String>,
    /// What the line was last drawn for: how wide, and the song that plays.
    line: (u32, Option<usize>),
    wide: Rc<Cell<f32>>,
    fan: Vec<PathBuf>,
    /// The two songs whose outlines are drawn, and how they meet.
    waves: Option<(String, String, Transition)>,
    /// Songs of the list that can be loaded onto this computer, and those on their way. They go
    /// on when another list is opened: they were asked for.
    missing: Vec<Track>,
    gather: Option<Gather>,
    gathered: usize,
}
impl Mixer {
    pub(crate) fn new() -> Self {
        Self { shown: None, version: 0, asked: None, busy: false, turn: 0, hearing: 0, energies: Vec::new(), ids: Vec::new(), line: (0, None), wide: Rc::default(), fan: Vec::new(), waves: None, missing: Vec::new(), gather: None, gathered: 0 }
    }
}

/// Whether the list that is open can be mixed: a playlist, one that fills itself, or what is liked.
fn offered(app: &App) -> bool {
    match (&app.view.page, &app.view.collection) {
        (Page::Liked, _) => true,
        (Page::Collection, Some((kind, _))) => matches!(kind.as_str(), "playlist" | "smart"),
        _ => false,
    }
}

/// Look after the list that is open and what comes next, as often as the clock is.
pub(crate) fn step(ui: &AppWindow, app: &mut App, st: &State) {
    let g = ui.global::<Mixing>();
    let on = app.settings.automix;
    if g.get_on() != on {
        g.set_on(on);
    }
    next(ui, app, st);
    getting(ui, app);
    if !on || !offered(app) {
        if app.mixing.shown.take().is_some() {
            app.mixing.turn += 1;
            (app.mixing.busy, app.mixing.hearing) = (false, 0);
            app.mixing.energies.clear();
            app.mixing.ids.clear();
            app.mixing.fan.clear();
            app.mixing.missing.clear();
            g.set_missing(0);
            g.set_rows(ModelRc::default());
            g.set_note(Default::default());
            g.set_hearing(0);
            g.set_has_fan(false);
            g.set_drawn(false);
            app.mixing.line = (0, None);
        }
        return;
    }
    let stamp = app.songs.stamp() ^ u64::from(app.settings.crossfade.to_bits()).rotate_left(17) ^ u64::from(app.settings.normalize);
    if app.mixing.shown != Some(stamp) {
        app.mixing.turn += 1;
        (app.mixing.shown, app.mixing.busy) = (Some(stamp), false);
        ask(app, true);
    } else if !app.mixing.busy && app.mixing.asked.is_none_or(|t| t.elapsed() >= AGAIN) && (app.mixing.hearing > 0 || app.engine.notes().version() != app.mixing.version) {
        ask(app, false);
    }
    let plays = home::from_here(app) && st.queue.current.is_some();
    if g.get_plays() != plays {
        g.set_plays(plays);
    }
    line(ui, app, st);
}

/// Ask what is known of the songs of the list; `learn` has those heard that are not known.
fn ask(app: &mut App, learn: bool) {
    let notes = app.engine.notes();
    let tracks = app.songs.tracks();
    let (fade, even, turn) = (app.settings.crossfade * app.settings.speed, app.settings.normalize, app.mixing.turn);
    (app.mixing.busy, app.mixing.asked, app.mixing.version) = (true, Some(Instant::now()), notes.version());
    app.prefs.away(move || {
        if learn {
            notes.learn(&tracks);
        }
        let rows = live::rows(&notes, &tracks, fade, even, true);
        let waiting = notes.waiting();
        let heard: Vec<Heard> = tracks
            .iter()
            .zip(&rows)
            .map(|(t, r)| match r.about.known {
                true => Heard::Known,
                _ if is_tidal(t) => Heard::Tidal,
                _ if notes.file(t).is_none() => Heard::Away,
                _ if waiting > 0 => Heard::Coming,
                _ => Heard::Never,
            })
            .collect();
        let mut seen = HashSet::new();
        let missing: Vec<Track> = tracks.iter().zip(&heard).filter(|(t, h)| **h == Heard::Away && seen.insert(t.id.as_str()) && Decks::can(t, &notes) == Can::Fetched).map(|(t, _)| t.clone()).collect();
        Box::new(move |ui, app| {
            if app.mixing.turn == turn {
                show(ui, app, &tracks, &rows, &heard);
                ui.global::<Mixing>().set_missing(if app.settings.offline { 0 } else { missing.len() as i32 });
                app.mixing.missing = missing;
            }
        })
    });
}

fn show(ui: &AppWindow, app: &mut App, tracks: &[Track], rows: &[Row], heard: &[Heard]) {
    let g = ui.global::<Mixing>();
    app.mixing.busy = false;
    app.mixing.hearing = heard.iter().filter(|h| **h == Heard::Coming).count();
    app.mixing.energies = rows.iter().map(|r| r.about.known.then_some(r.about.energy)).collect();
    app.mixing.ids = tracks.iter().map(|t| t.id.clone()).collect();
    app.mixing.line = (0, None);
    let shown: Vec<MixRow> = (0..rows.len()).map(|i| row(&rows[i], heard[i], heard.get(i + 1).copied())).collect();
    let old = g.get_rows();
    // The rows that say the same stay as they are.
    match slint::Model::as_any(&old).downcast_ref::<VecModel<MixRow>>() {
        Some(old) if slint::Model::row_count(old) == shown.len() => {
            for (i, new) in shown.into_iter().enumerate() {
                if slint::Model::row_data(old, i).as_ref() != Some(&new) {
                    slint::Model::set_row_data(old, i, new);
                }
            }
        }
        _ => g.set_rows(ModelRc::new(VecModel::from(shown))),
    }
    g.set_hearing(app.mixing.hearing as i32);
    g.set_note(shared(&note(heard)));
    let fan: Vec<PathBuf> = tracks.iter().take(60).filter_map(|t| app.cover_of(t)).fold(Vec::new(), |mut all, c| {
        if all.len() < 3 && !all.contains(&c) {
            all.push(c);
        }
        all
    });
    if fan != app.mixing.fan {
        let scale = app.covers.borrow().scale();
        let picture = (fan.len() == 3).then(|| covers::fan(&fan, scale)).flatten();
        g.set_has_fan(picture.is_some());
        g.set_fan(picture.unwrap_or_default());
        app.mixing.fan = fan;
    }
}

/// What stands beside the number of songs.
fn note(heard: &[Heard]) -> String {
    let count = |h| heard.iter().filter(|x| **x == h).count();
    match (count(Heard::Coming), count(Heard::Known)) {
        (n @ 1.., _) => format!("{n} still being heard"),
        (0, 0) if count(Heard::Tidal) == heard.len() => "TIDAL songs are not mixed".into(),
        (0, 0) => "nothing known of these songs yet".into(),
        _ => "mixed into one set".into(),
    }
}
fn row(r: &Row, this: Heard, next: Option<Heard>) -> MixRow {
    let mut out = MixRow {
        bpm: r.about.bpm.map(|b| shared(&format!("{b:.0}"))).unwrap_or_default(),
        key: r.about.key.as_deref().map(shared).unwrap_or_default(),
        word: shared(match this {
            Heard::Tidal => "Not mixed",
            Heard::Known if r.about.bpm.is_none() => "No steady beat",
            _ => "",
        }),
        ..MixRow::default()
    };
    if let Some(j) = &r.join {
        (out.kind, out.join, out.hand) = (if j.clean || j.style == Style::Cut { 2 } else { 1 }, shared(&j.words), j.by_hand);
    } else if let Some(next) = next {
        let either = |h| this == h || next == h;
        out.join = shared(if either(Heard::Tidal) {
            "TIDAL songs play as they are, one after the other"
        } else if either(Heard::Never) {
            "Rillune could not hear one of them"
        } else if either(Heard::Away) {
            "Known once both are on this computer"
        } else {
            "Being heard"
        });
    }
    out
}

/// The songs that are on their way: how far they are, and when one has come the list is looked
/// at again.
fn getting(ui: &AppWindow, app: &mut App) {
    let Some(st) = app.mixing.gather.as_ref().map(Gather::state) else { return };
    let g = ui.global::<Mixing>();
    if st.done != app.mixing.gathered {
        app.mixing.gathered = st.done;
        app.mixing.version = u64::MAX;
    }
    let words = st.says();
    if st.over {
        app.mixing.gather = None;
        g.set_getting(Default::default());
        ui.global::<Nav>().invoke_say(shared(&words));
    } else if g.get_getting() != words.as_str() {
        g.set_getting(shared(&words));
    }
}
/// Load what is missing, or stop doing so.
fn get_missing(ui: &AppWindow, app: &mut App) {
    if app.mixing.gather.take().is_some() {
        ui.global::<Mixing>().set_getting(Default::default());
        return ui.global::<Nav>().invoke_say("Stopped. What was loaded stays.".into());
    }
    let Some(fetch) = crate::decks::fetch(app).filter(|_| !app.mixing.missing.is_empty()) else { return };
    app.mixing.gathered = 0;
    app.mixing.gather = Some(Gather::start(app.engine.notes(), fetch, app.mixing.missing.clone()));
    getting(ui, app);
}

/// The line over the list, when it is another one, or another song plays.
fn line(ui: &AppWindow, app: &mut App, st: &State) {
    let wide = app.mixing.wide.get().round() as u32;
    let at = st.queue.current().and_then(|t| app.mixing.ids.iter().position(|i| *i == t.id));
    if wide < 40 || app.mixing.line == (wide, at) {
        return;
    }
    app.mixing.line = (wide, at);
    let g = ui.global::<Mixing>();
    let drawn = draw::energies(&app.mixing.energies, at, wide as f32, LINE);
    g.set_drawn(drawn.is_some());
    let (all, lit) = drawn.unwrap_or_default();
    g.set_line(all);
    g.set_line_lit(lit);
}

/// What comes next, in the panel and on the bar of the song.
fn next(ui: &AppWindow, app: &mut App, st: &State) {
    let g = ui.global::<Mixing>();
    let here = offered(app) && home::from_here(app);
    let Some(m) = st.mix.as_ref().filter(|m| app.settings.automix && (here || m.running || m.starts_in < SOON)) else {
        if g.get_comes() {
            g.set_comes(false);
            app.mixing.waves = None;
        }
        return;
    };
    let (when, length) = words(m);
    if g.get_when() != when.as_str() {
        g.set_when(shared(&when));
    }
    if g.get_length() != length.as_str() {
        g.set_length(shared(&length));
    }
    if g.get_running() != m.running {
        g.set_running(m.running);
    }
    g.set_clean(m.plan.join);
    let duration = st.duration.max(0.01);
    let (from, to) = if m.running || m.plan.join { (0., 0.) } else { (m.plan.leave / duration, ((m.plan.leave + both(&m.plan).max(0.5) * m.plan.old_rate) / duration).min(1.)) };
    if (g.get_from(), g.get_to()) != (from, to) {
        g.set_from(from);
        g.set_to(to);
    }
    let same = app.mixing.waves.as_ref().is_some_and(|(a, b, plan)| *a == m.old.id && *b == m.new.id && *plan == m.plan);
    if !same {
        let new = app.with_cover(m.new.clone());
        app.want_art([&new]);
        let cover = app.covers.borrow_mut().get(new.cover.as_deref(), covers::ROW);
        g.set_next_title(shared(&new.title));
        let by = crate::artists::names(&new);
        g.set_next_artist(by.artist);
        g.set_next_artist_id(by.id);
        g.set_next_known(by.known);
        g.set_next_artists(by.artists);
        g.set_next_has_cover(cover.is_some());
        g.set_next_cover(cover.unwrap_or_default());
        g.set_waves(!m.plan.join);
        if !m.plan.join {
            let (old, new) = outlines(m);
            g.set_wave_old(draw::bars(&old, 4., 34.));
            g.set_wave_new(draw::bars(&new, 4., 34.));
        }
        app.mixing.waves = Some((m.old.id.clone(), m.new.id.clone(), m.plan));
    }
    if m.running {
        g.set_wave_at((lead(&m.plan) + m.done * both(&m.plan)) / (2. * lead(&m.plan) + both(&m.plan)));
    }
    if !g.get_comes() {
        g.set_comes(true);
    }
}
fn words(m: &Live) -> (String, String) {
    let when = if m.running {
        "Mixing now".into()
    } else {
        format!("{} {}", if m.plan.join { "Next in" } else { "Mixes in" }, clock(f64::from(m.starts_in)))
    };
    let length = match (m.running, m.plan.join) {
        (true, _) if m.plan.beats > 0 => format!("{} {} left", m.beats_left, if m.beats_left == 1 { "beat" } else { "beats" }),
        (true, _) => String::new(),
        (false, true) => "One after the other".into(),
        _ if m.plan.style == Style::Cut => "Cut on the beat".into(),
        _ if m.plan.beats > 0 => format!("{} beats", m.plan.beats),
        _ => format!("{:.0} seconds", m.plan.seconds.max(1.)),
    };
    (when, length)
}
/// How long both are heard: a cut is over at once, however long it is said to be.
pub(crate) fn both(plan: &Transition) -> f32 {
    if plan.style == Style::Cut { 0. } else { plan.seconds }
}
/// So much of each song is shown before and after both are heard.
fn lead(plan: &Transition) -> f32 {
    (both(plan) * 1.2).max(2.)
}
/// The outlines of the two songs around where they meet, on one piece of time.
fn outlines(m: &Live) -> (Vec<Option<f32>>, Vec<Option<f32>>) {
    const BARS: usize = 68;
    let (lead, both) = (lead(&m.plan), both(&m.plan));
    let step = (2. * lead + both) / BARS as f32;
    let at = |k: usize| k as f32 * step;
    let old = (0..BARS).map(|k| (at(k) < lead + both).then(|| loudest(&m.songs[0], m.plan.leave - lead + at(k), step))).collect();
    let new = (0..BARS).map(|k| (at(k) >= lead).then(|| loudest(&m.songs[1], m.plan.enter + at(k) - lead, step))).collect();
    (level(old), level(new))
}
/// As tall as the picture allows: a quiet song has a shape too.
pub(crate) fn level(mut bars: Vec<Option<f32>>) -> Vec<Option<f32>> {
    let top = bars.iter().flatten().fold(0.05f32, |a, b| a.max(*b));
    bars.iter_mut().flatten().for_each(|v| *v /= top);
    bars
}
/// The loudest moment of a stretch of a song, 0 to 1.
pub(crate) fn loudest(a: &Analysis, from: f32, seconds: f32) -> f32 {
    let i = |t: f32| ((t.max(0.) * 10.) as usize).min(a.outline.len());
    let (from, to) = (i(from), i(from + seconds));
    a.outline.get(from..to.max(from + 1).min(a.outline.len()).max(from)).and_then(|s| s.iter().max()).map_or(0., |v| f32::from(*v) / 255.)
}

/// Whether it is known how a song of the list that is open meets the one below it.
pub(crate) fn meets(ui: &AppWindow, i: usize) -> bool {
    let g = ui.global::<Mixing>();
    g.get_on() && g.get_offered() && slint::Model::row_data(&g.get_rows(), i).is_some_and(|r| r.kind > 0)
}

/// Put what comes next in an order that mixes well. The list itself stays as it is.
fn order(ui: &AppWindow, app: &mut App) {
    let st = app.engine.state();
    let say = |words: &str| ui.global::<Nav>().invoke_say(shared(words));
    if !home::from_here(app) || st.queue.current.is_none() {
        return say("Play this list first. The order is only for what comes next.");
    }
    if app.mixing.energies.iter().flatten().count() < 3 {
        return say("Rillune has not heard enough of these songs yet.");
    }
    if st.queue.current.unwrap_or(0) + 2 >= st.queue.tracks.len() {
        return say("Nothing is left to put in order.");
    }
    if st.queue.shuffle {
        let mut q = st.queue.as_ref().clone();
        q.shuffle = false;
        let _ = app.engine.send(Command::Queue(q));
    }
    let _ = app.engine.send(Command::Mix(Ask::Order));
    say("What comes next mixes well now. The list itself stays as it is.");
    ui.global::<Nav>().set_toast_action(shared(UP_NEXT));
}
/// What the words about the new order lead to.
pub(crate) const UP_NEXT: &str = "Up next";

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Mixing>();
    let wide = app.borrow().mixing.wide.clone();
    g.on_widened(move |w| wide.set(w));
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_turn(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let on = !app.settings.automix;
        prefs::set(&ui, &mut app, "automix", if on { "true" } else { "false" });
        ui.global::<Mixing>().set_on(on);
        let words = if on { "Automix is on, for this list and everything else that plays." } else { "Automix is off." };
        ui.global::<Nav>().invoke_say(shared(words));
        let st = app.engine.state();
        step(&ui, &mut app, &st);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_order(move || {
        let Some(ui) = weak.upgrade() else { return };
        order(&ui, &mut a.borrow_mut());
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_get_missing(move || {
        let Some(ui) = weak.upgrade() else { return };
        get_missing(&ui, &mut a.borrow_mut());
    });
    let a = app.clone();
    g.on_ask(move |what| {
        let ask = match what.as_str() {
            "now" => Ask::Now,
            "not" => Ask::NotThisTime,
            "stay" => Ask::Stay,
            _ => Ask::SkipAhead,
        };
        let _ = a.borrow().engine.send(Command::Mix(ask));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rillune_core::mix::{About, Join};

    fn known(bpm: Option<f32>, join: Option<Join>) -> Row {
        Row { about: About { known: true, bpm, key: Some("8A".into()), energy: 0.5 }, join }
    }

    #[test]
    fn a_row_says_what_is_known_and_why_the_rest_is_not() {
        let join = Join { clean: false, style: Style::BassSwap, beats: Some(32), words: "Bass swap over 32 beats".into(), by_hand: true };
        let r = row(&known(Some(118.4), Some(join.clone())), Heard::Known, Some(Heard::Known));
        assert_eq!((r.bpm.as_str(), r.key.as_str(), r.word.as_str(), r.kind, r.hand), ("118", "8A", "", 1, true));
        let cut = Join { clean: true, style: Style::Cut, ..join };
        assert_eq!(row(&known(Some(96.), Some(cut)), Heard::Known, Some(Heard::Known)).kind, 2);
        assert_eq!(row(&known(None, None), Heard::Known, None).word, "No steady beat");
        // TIDAL's have no numbers and say so, whichever of the two it is.
        let tidal = row(&Row::default(), Heard::Tidal, Some(Heard::Known));
        assert_eq!((tidal.bpm.as_str(), tidal.key.as_str(), tidal.word.as_str(), tidal.kind), ("", "", "Not mixed", 0));
        assert!(tidal.join.starts_with("TIDAL") && row(&known(Some(100.), None), Heard::Known, Some(Heard::Tidal)).join.starts_with("TIDAL"));
        assert_eq!(row(&Row::default(), Heard::Coming, Some(Heard::Known)).join, "Being heard");
        assert_eq!(row(&Row::default(), Heard::Coming, Some(Heard::Away)).join, "Known once both are on this computer");
        assert_eq!(row(&Row::default(), Heard::Coming, None).join, "");
    }

    #[test]
    fn the_note_counts_what_is_still_to_be_heard() {
        assert_eq!(note(&[Heard::Known, Heard::Coming, Heard::Coming]), "2 still being heard");
        assert_eq!(note(&[Heard::Known, Heard::Tidal, Heard::Away]), "mixed into one set");
        assert_eq!(note(&[Heard::Tidal, Heard::Tidal]), "TIDAL songs are not mixed");
        assert_eq!(note(&[Heard::Away, Heard::Tidal]), "nothing known of these songs yet");
    }

    #[test]
    fn the_loudest_of_a_stretch_never_looks_past_the_end() {
        let a = Analysis { outline: vec![0, 51, 255, 102], ..Analysis::default() };
        assert_eq!((loudest(&a, 0., 0.2), loudest(&a, 0.2, 0.1), loudest(&a, 0.3, 9.), loudest(&a, 4., 1.), loudest(&a, -3., 0.1)), (0.2, 1., 0.4, 0., 0.));
        assert_eq!(loudest(&Analysis::default(), 0., 1.), 0.);
    }
}
