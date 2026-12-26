//! How two songs meet, set by hand: where one goes out and the other comes in, in which way and
//! for how long; heard beforehand, and kept for these two. What fits is worked out by
//! `rillune_core::mix`, the picture and what is pulled in it here.

use crate::{App, AppWindow, Meet, Nav, clock, covers, draw, mixing::{both, level, loudest}, shared};
use rillune_core::{
    audio::{Audition, Command},
    mix::{Analysis, Around, ByHand, Kind, Style, Transition, live, plan::LENGTHS, plan_by_hand},
    model::Track,
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The songs are heard for so long before anything happens to them.
const LEAD: f32 = 4.;
/// Where both begin to be heard in the picture: so much of its width is before it.
const BEFORE: f32 = 0.25;
/// A bar of an outline and the gap after it, in pixels.
const BAR: f32 = 4.;

pub(crate) struct Pair {
    old: Track,
    new: Track,
    heard: [Arc<Analysis>; 2],
    around: Around,
    /// As the listener has it now; nothing while it is Rillune's own choice.
    set: Option<ByHand>,
    /// What was set when a song or an end was taken hold of.
    held: Option<ByHand>,
    /// Kept for these two in the library.
    kept: bool,
    plan: Transition,
}
#[derive(Default)]
pub(crate) struct Meeting {
    pair: Option<Pair>,
    /// Counted up with everything that makes an answer on its way useless.
    turn: u64,
    /// What is listened to, since when, and whether music was stopped for it.
    sound: Option<(Audition, Instant)>,
    stopped: bool,
    /// How large the picture is, as its layer has it.
    size: Rc<Cell<(f32, f32)>>,
}
impl Meeting {
    pub(crate) fn sounds(&self) -> bool {
        self.sound.is_some()
    }
}

impl Pair {
    /// Work out what the two do with what is set.
    fn again(&mut self) {
        self.plan = match &self.set {
            Some(set) => plan_by_hand(&self.heard[0], &self.heard[1], set, &self.around),
            None => rillune_core::mix::plan(&self.heard[0], &self.heard[1], &self.around),
        };
    }
    /// What is set, or would be had the listener set what Rillune chose.
    fn draft(&self) -> ByHand {
        self.set.unwrap_or_else(|| ByHand::from(&self.plan, &self.heard[0], &self.heard[1]))
    }
    /// From beat to beat of the old song and of the new one.
    fn beats(&self) -> [f32; 2] {
        [0, 1].map(|i| if self.heard[i].kind == Kind::Beat && self.heard[i].bpm > 40. { 60. / self.heard[i].bpm } else { 0.5 })
    }
    fn put(&mut self, mut set: ByHand) {
        let [old, new] = [&self.heard[0], &self.heard[1]];
        // Both have to fit into what is left of the old song, and a cut needs only a beat.
        let long = self.beats()[0] * if set.style == Style::Cut { 1. } else { f32::from(set.beats) };
        set.leave = set.leave.min(old.to - long).max(old.from);
        set.enter = set.enter.clamp(new.from.min(new.to), (new.to - 1.).max(new.from.min(new.to)));
        self.set = Some(set);
        self.again();
    }
    fn choose(&mut self, what: &str, i: usize) {
        let mut set = self.draft();
        match what {
            "style" => set.style = Style::ALL[i.min(3)],
            _ => set.beats = LENGTHS[i.min(3)],
        }
        self.put(set);
    }
    /// Move something by beats. What is set lands on a beat, so the next step starts from there.
    fn step(&mut self, what: &str, beats: f32) {
        let (mut set, each) = (self.draft(), self.beats());
        if self.set.is_some() {
            (set.leave, set.enter) = (self.plan.leave, self.plan.enter);
        }
        match what {
            "leave" => set.leave += beats * each[0],
            "enter" => set.enter += beats * each[1],
            _ => {
                let at = LENGTHS.iter().position(|n| *n == set.beats).unwrap_or(2) as i32;
                set.beats = LENGTHS[(at + beats.signum() as i32).clamp(0, 3) as usize];
            }
        }
        self.put(set);
    }
    /// Pull something by a share of the picture's width.
    fn pull(&mut self, what: &str, far: f32, done: bool) {
        let from = *self.held.get_or_insert_with(|| {
            let set = self.set.unwrap_or_else(|| ByHand::from(&self.plan, &self.heard[0], &self.heard[1]));
            if self.set.is_some() { ByHand { leave: self.plan.leave, enter: self.plan.enter, ..set } } else { set }
        });
        if far != 0. {
            let (mut set, seconds) = (from, far * self.wide());
            match what {
                // The song goes with the pointer: pulled on, an earlier part of it comes under the middle.
                "old" => set.leave = from.leave - seconds,
                "new" => set.enter = from.enter - seconds,
                "leave" => set.leave = from.leave + seconds,
                _ => {
                    let wanted = (self.plan.seconds + seconds).max(0.) / self.beats()[0];
                    set.beats = LENGTHS.into_iter().min_by(|a, b| (f32::from(*a) / wanted.max(0.1)).ln().abs().total_cmp(&(f32::from(*b) / wanted.max(0.1)).ln().abs())).unwrap_or(16);
                }
            }
            self.put(set);
        }
        if done {
            self.held = None;
        }
    }
    /// How many seconds the picture shows: as much before and after as in the middle, and
    /// never so little that nothing can be seen of the songs.
    fn wide(&self) -> f32 {
        (self.plan.seconds * 2.).max(self.beats()[0] * 8.)
    }
    /// Where the old song goes out: its own end when the two only follow each other.
    fn leave(&self) -> f32 {
        if self.plan.join { self.heard[0].duration } else { self.plan.leave }
    }
    fn waves(&self, bars: usize) -> [Vec<Option<f32>>; 2] {
        let (step, lead, both) = (self.wide() / bars as f32, self.wide() * BEFORE, both(&self.plan));
        let at = |k: usize| k as f32 * step - lead;
        let [old, new]: [Vec<_>; 2] = [
            (0..bars).map(|k| (at(k) < both && self.leave() + at(k) >= 0.).then(|| loudest(&self.heard[0], self.leave() + at(k), step))).collect(),
            (0..bars).map(|k| (at(k) + step > 0.).then(|| loudest(&self.heard[1], self.plan.enter + at(k), step))).collect(),
        ];
        // How much of each is heard there, after both were brought to one height.
        let heard = |wave: Vec<Option<f32>>, i: usize| level(wave).into_iter().enumerate().map(|(k, v)| v.map(|v| v * self.gain(at(k))[i])).collect();
        [heard(old, 0), heard(new, 1)]
    }
    /// How much of the old song and of the new one is heard so long after they met, by the
    /// curves of the engine: one goes as the other comes, and of an echo less and less is left.
    fn gain(&self, t: f32) -> [f32; 2] {
        let both = both(&self.plan);
        if self.plan.join || both <= 0. || !(0. ..both).contains(&t) {
            return [1.; 2];
        }
        let (x, quarter) = (t / both, std::f32::consts::FRAC_PI_2);
        match self.plan.style {
            Style::EchoOut => [0.6 * (1. - x), 1.],
            _ => [((1. - x) * quarter).sin(), (x * quarter).sin()],
        }
    }
    /// The beats, as shares of the picture's width; every fourth is a strong one.
    fn grid(&self) -> Vec<(f32, bool)> {
        if self.plan.beats == 0 || self.plan.seconds <= 0. {
            return Vec::new();
        }
        let beat = self.plan.beat() / self.wide();
        let first = -(BEFORE / beat) as i32;
        (first..=((1. - BEFORE) / beat) as i32).map(|n| (BEFORE + n as f32 * beat, n % 4 == 0)).collect()
    }
    fn says(&self) -> String {
        let bpm = |i: usize| if self.heard[i].kind == Kind::Beat { self.heard[i].bpm } else { 0. };
        if self.plan.join {
            return format!("{}.", self.plan.words());
        }
        if self.plan.beats == 0 {
            return "The beats of these two cannot be laid over each other: one goes as the other comes.".into();
        }
        let tempo = self.plan.tempo_words((&self.old.title, bpm(0)), (&self.new.title, bpm(1)));
        if tempo.is_empty() { "Both keep their own tempo.".into() } else { tempo }
    }
}

fn say(ui: &AppWindow, words: &str) {
    ui.global::<Nav>().invoke_say(shared(words));
}

fn show(ui: &AppWindow, app: &App) {
    let Some(p) = &app.meet.pair else { return };
    let g = ui.global::<Meet>();
    g.set_old_place(shared(&if p.plan.join { "Plays to its end".into() } else { format!("Goes out at {}", clock(f64::from(p.plan.leave))) }));
    g.set_new_place(shared(&format!("Comes in at {}", clock(f64::from(p.plan.enter)))));
    let (w, h) = app.meet.size.get();
    let (w, h) = if w > 40. && h > 20. { (w, h) } else { (884., 236.) };
    let bars = (w / BAR).round() as usize;
    let [old, new] = p.waves(bars);
    // Exactly as large as they are drawn, or the bars would not be alike.
    g.set_old_wave(draw::bars(&old, w / bars as f32, h * 0.41));
    g.set_new_wave(draw::bars(&new, w / bars as f32, h * 0.41));
    g.set_grid(draw::beats(&p.grid(), w, h));
    g.set_from(BEFORE);
    g.set_to(BEFORE + both(&p.plan) / p.wide());
    let set = p.draft();
    g.set_style(Style::ALL.iter().position(|s| *s == set.style).unwrap_or(0) as i32);
    g.set_length(LENGTHS.iter().position(|n| *n == set.beats).map_or(-1, |i| i as i32));
    g.set_says(shared(&p.says()));
    g.set_by_hand(p.set.is_some() || p.kept);
    g.set_trouble(Default::default());
}

/// Open the window for a song of the list that is open and the one below it.
fn open(ui: &AppWindow, app: &mut App, i: usize) {
    let (Some(old), Some(new)) = (app.songs.get(i), app.songs.get(i + 1)) else { return };
    if !rillune_core::mix::keep::may(&old) || !rillune_core::mix::keep::may(&new) {
        return say(ui, "TIDAL songs play as they are.");
    }
    let notes = app.engine.notes();
    let around = Around { record: live::one_record(&old, &new), fade: app.settings.crossfade * app.settings.speed, even: app.settings.normalize, ..Around::default() };
    app.meet.turn += 1;
    let turn = app.meet.turn;
    app.prefs.away(move || {
        let heard = notes.get(&old.id).zip(notes.get(&new.id));
        let kept = notes.by_hand(&old.id, &new.id);
        Box::new(move |ui, app| {
            if app.meet.turn != turn {
                return;
            }
            let Some((a, b)) = heard else { return say(ui, "Rillune has not heard both of these songs yet.") };
            let mut pair = Pair { plan: Transition::join(rillune_core::mix::plan::Why::Fits), old: app.with_cover(old), new: app.with_cover(new), heard: [a, b], around, set: kept, held: None, kept: kept.is_some() };
            pair.again();
            let g = ui.global::<Meet>();
            let bpm = |a: &Analysis| if a.kind == Kind::Beat { shared(&format!("{:.0} BPM", a.bpm)) } else { Default::default() };
            let key = |a: &Analysis| a.key.map(|k| shared(&k.code())).unwrap_or_default();
            let mut covers = app.covers.borrow_mut();
            let (one, two) = (covers.get(pair.old.cover.as_deref(), covers::ROW), covers.get(pair.new.cover.as_deref(), covers::ROW));
            drop(covers);
            g.set_old_title(shared(&pair.old.title));
            g.set_new_title(shared(&pair.new.title));
            g.set_old_bpm(bpm(&pair.heard[0]));
            g.set_new_bpm(bpm(&pair.heard[1]));
            g.set_old_key(key(&pair.heard[0]));
            g.set_new_key(key(&pair.heard[1]));
            g.set_old_has_cover(one.is_some());
            g.set_new_has_cover(two.is_some());
            g.set_old_cover(one.unwrap_or_default());
            g.set_new_cover(two.unwrap_or_default());
            g.set_busy(false);
            g.set_saving(false);
            app.meet.pair = Some(pair);
            show(ui, app);
            g.set_shown(true);
        })
    });
}

/// Something about it was changed: what is listened to is not that any more.
fn changed(ui: &AppWindow, app: &mut App, what: impl FnOnce(&mut Pair)) {
    let Some(p) = &mut app.meet.pair else { return };
    let before = p.plan;
    what(p);
    if p.plan != before {
        quiet(ui, app);
    }
    show(ui, app);
}
/// Stop what is listened to, and go on with what was stopped for it.
fn quiet(ui: &AppWindow, app: &mut App) {
    app.meet.turn += 1;
    app.meet.sound = None;
    let g = ui.global::<Meet>();
    g.set_busy(false);
    g.set_sounds(false);
    if std::mem::take(&mut app.meet.stopped) {
        let _ = app.engine.send(Command::Play);
    }
}

fn hear(ui: &AppWindow, app: &mut App) {
    if app.meet.sounds() {
        return quiet(ui, app);
    }
    let Some(p) = &app.meet.pair else { return };
    let (old, new, set, around) = (p.old.clone(), p.new.clone(), p.set, p.around);
    let (notes, ffmpeg) = (app.engine.notes(), app.tools().ffmpeg);
    // Rillune's own choice is asked for as such: what was kept for the two is not it.
    let set = set.or_else(|| p.kept.then(|| p.draft()));
    app.meet.turn += 1;
    let turn = app.meet.turn;
    ui.global::<Meet>().set_busy(true);
    ui.global::<Meet>().set_trouble(Default::default());
    app.prefs.away(move || {
        let made = live::preview(&notes, &ffmpeg, &old, &new, set, &around, LEAD);
        Box::new(move |ui, app| {
            if app.meet.turn != turn {
                return;
            }
            let g = ui.global::<Meet>();
            g.set_busy(false);
            if app.engine.state().playing {
                let _ = app.engine.send(Command::Pause);
                app.meet.stopped = true;
            }
            // A window that is only being tested makes no sound.
            let volume = if std::env::var_os("RILLUNE_MUTE").is_some() { 0. } else { app.settings.volume * app.desk.scale() };
            match made.and_then(|(samples, rate, _)| Audition::play(samples, rate, volume)) {
                Ok(sound) => {
                    app.meet.sound = Some((sound, Instant::now()));
                    g.set_at(-1.);
                    g.set_sounds(true);
                }
                Err(e) => {
                    quiet(ui, app);
                    g.set_trouble(shared(&e.to_string()));
                }
            }
        })
    });
}

fn keep(ui: &AppWindow, app: &mut App, free: bool) {
    let Some(p) = &mut app.meet.pair else { return };
    if free && !p.kept {
        // Nothing is written down of it: it was only tried.
        return changed(ui, app, |p| {
            p.set = None;
            p.again();
        });
    }
    // On its beat, as it was shown and heard.
    let set = (!free).then(|| {
        let set = p.draft();
        if p.plan.join { set } else { ByHand { leave: p.plan.leave, enter: p.plan.enter, ..set } }
    });
    let (a, b, notes) = (p.old.id.clone(), p.new.id.clone(), app.engine.notes());
    ui.global::<Meet>().set_saving(true);
    app.prefs.away(move || {
        let done = notes.keep(&a, &b, set);
        Box::new(move |ui, app| {
            let g = ui.global::<Meet>();
            g.set_saving(false);
            if let Err(e) = done {
                return g.set_trouble(shared(&e.to_string()));
            }
            let Some(p) = app.meet.pair.as_mut().filter(|p| p.old.id == a && p.new.id == b) else { return };
            p.kept = set.is_some();
            if free {
                changed(ui, app, |p| {
                    p.set = None;
                    p.again();
                });
                say(ui, "Rillune chooses how these two meet.");
            } else {
                shut(ui, app);
                say(ui, "Kept. These two always meet like this.");
            }
        })
    });
}
fn shut(ui: &AppWindow, app: &mut App) {
    quiet(ui, app);
    ui.global::<Meet>().set_shown(false);
}

/// While something is listened to: where it is, and that it is over.
pub(crate) fn step(ui: &AppWindow, app: &mut App) {
    let Some((sound, since)) = &app.meet.sound else { return };
    if sound.over() {
        return quiet(ui, app);
    }
    let Some(p) = &app.meet.pair else { return };
    let gone = since.elapsed().as_secs_f32();
    // A join is heard from so long before the end of the old song.
    let begun = if p.plan.join { LEAD } else { p.plan.leave - (p.plan.begins() - LEAD).max(0.) };
    ui.global::<Meet>().set_at(BEFORE + (gone - begun) / p.wide());
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<crate::Mixing>().on_meet(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        open(&ui, &mut a.borrow_mut(), i.max(0) as usize);
    });
    let g = ui.global::<Meet>();
    let (a, weak, size) = (app.clone(), ui.as_weak(), app.borrow().meet.size.clone());
    g.on_sized(move |w, h| {
        if size.replace((w, h)) == (w, h) {
            return;
        }
        // It is told while the layer is being made or the window is pulled.
        let (a, weak) = (a.clone(), weak.clone());
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let (Some(ui), Ok(app)) = (weak.upgrade(), a.try_borrow()) {
                show(&ui, &app);
            }
        });
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_choose(move |what, i| {
        let Some(ui) = weak.upgrade() else { return };
        changed(&ui, &mut a.borrow_mut(), |p| p.choose(&what, i.max(0) as usize));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_pull(move |what, far, done| {
        let Some(ui) = weak.upgrade() else { return };
        changed(&ui, &mut a.borrow_mut(), |p| p.pull(&what, far, done));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_step(move |what, beats| {
        let Some(ui) = weak.upgrade() else { return };
        changed(&ui, &mut a.borrow_mut(), |p| p.step(&what, beats));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_hear(move || {
        let Some(ui) = weak.upgrade() else { return };
        hear(&ui, &mut a.borrow_mut());
        // It is looked after as soon as it is there.
        slint::Timer::single_shot(Duration::from_millis(50), crate::wake);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_keep(move || {
        let Some(ui) = weak.upgrade() else { return };
        keep(&ui, &mut a.borrow_mut(), false);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_free(move || {
        let Some(ui) = weak.upgrade() else { return };
        keep(&ui, &mut a.borrow_mut(), true);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_decks(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let two = app.meet.pair.as_ref().map(|p| vec![p.old.clone(), p.new.clone()]);
        shut(&ui, &mut app);
        if let Some(two) = two {
            crate::decks::with(&mut app, two, Some(0));
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_shut(move || {
        let Some(ui) = weak.upgrade() else { return };
        shut(&ui, &mut a.borrow_mut());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rillune_core::mix::analyse::Beat;

    /// A song of a steady beat, a minute and a half long.
    fn song(bpm: f32) -> Arc<Analysis> {
        let beats: Vec<Beat> = (0..).map(|n| Beat { at: 0.5 + n as f32 * 60. / bpm, clear: 0.9 }).take_while(|b| b.at < 89.).collect();
        Arc::new(Analysis { duration: 90., bpm, certain: 0.9, beats, bar_certain: 0.9, loudness: -12., peak: 0.9, energy: vec![180; 180], outline: vec![200; 900], drive: 0.5, from: 0.4, to: 89.5, intro: 0.5, outro: 80., kind: Kind::Beat, ..Analysis::default() })
    }
    fn pair(a: f32, b: f32) -> Pair {
        let mut p = Pair { old: Track { title: "Old".into(), ..Track::default() }, new: Track { title: "New".into(), ..Track::default() }, heard: [song(a), song(b)], around: Around::default(), set: None, held: None, kept: false, plan: Transition::join(rillune_core::mix::plan::Why::Fits) };
        p.again();
        p
    }

    #[test]
    fn what_is_chosen_is_what_happens_and_always_fits() {
        let mut p = pair(120., 122.);
        for (i, style) in Style::ALL.into_iter().enumerate() {
            for (k, beats) in LENGTHS.into_iter().enumerate() {
                p.choose("style", i);
                p.choose("length", k);
                assert_eq!((p.plan.style, p.draft().beats), (style, beats));
                if style != Style::Cut {
                    assert_eq!(p.plan.beats, beats, "{style:?}");
                    assert!(p.plan.leave + p.plan.seconds <= 90.1, "{style:?} {beats}");
                }
                assert!((0. ..=1.).contains(&(BEFORE + p.plan.seconds / p.wide())));
                assert!(p.waves(221).iter().all(|w| w.len() == 221 && w.iter().any(Option::is_some)));
            }
        }
        assert!(p.says().contains("New") || p.says().contains("own tempo"));
    }

    #[test]
    fn a_step_is_a_beat_and_back_again_is_where_it_was() {
        let mut p = pair(120., 120.);
        p.choose("length", 2);
        for _ in 0..12 {
            p.step("leave", -1.);
        }
        let (leave, enter) = (p.plan.leave, p.plan.enter);
        p.step("leave", -1.);
        assert!((leave - p.plan.leave - 0.5).abs() < 0.03, "{leave} {}", p.plan.leave);
        p.step("leave", 1.);
        p.step("enter", 4.);
        assert!((p.plan.leave - leave).abs() < 0.03 && (p.plan.enter - enter - 2.).abs() < 0.03);
        p.step("length", 1.);
        p.step("length", 1.);
        assert_eq!(p.plan.beats, 32);
    }

    #[test]
    fn a_song_that_is_pulled_goes_with_the_pointer() {
        let mut p = pair(120., 120.);
        p.choose("length", 2);
        p.step("leave", -20.);
        p.step("enter", 20.);
        let (leave, enter) = (p.plan.leave, p.plan.enter);
        // Eight seconds are heard of both and sixteen shown: an eighth is two seconds.
        p.pull("new", 0.06, false);
        p.pull("new", 0.125, false);
        assert!((enter - p.plan.enter - 2.).abs() < 0.05, "{enter} {}", p.plan.enter);
        p.pull("new", 0., true);
        p.pull("old", -0.125, false);
        p.pull("old", 0., true);
        assert!((p.plan.leave - leave - 2.).abs() < 0.05);
        // The end of it, half as far: eight beats.
        p.pull("length", -0.25, true);
        assert_eq!((p.plan.beats, p.held.is_none()), (8, true));
    }

    #[test]
    fn two_that_do_not_fit_say_so_and_can_be_made_to() {
        let mut p = pair(96., 130.);
        assert!(p.plan.join && p.says().starts_with("Clean cut") && p.leave() == 90.);
        assert!(p.waves(221)[0].iter().any(Option::is_some) && p.grid().is_empty());
        p.choose("style", 0);
        assert!(!p.plan.join && p.plan.seconds > 1. && p.says().contains("cannot be laid"));
    }

    #[test]
    fn one_goes_as_the_other_comes() {
        let mut p = pair(120., 120.);
        p.choose("length", 2);
        p.choose("style", 0);
        let long = both(&p.plan);
        assert_eq!((p.gain(-1.), p.gain(long + 1.)), ([1.; 2], [1.; 2]));
        let (early, late) = (p.gain(long * 0.1), p.gain(long * 0.9));
        assert!(early[0] > 0.9 && early[1] < 0.2 && late[0] < 0.2 && late[1] > 0.9);
        p.choose("style", 2);
        assert!(p.gain(long * 0.1)[1] == 1. && p.gain(long * 0.9)[0] < 0.1);
        p.choose("style", 3);
        assert_eq!(p.gain(0.1), [1.; 2]);
    }

    #[test]
    fn every_fourth_beat_is_a_strong_one() {
        let mut p = pair(120., 120.);
        p.choose("length", 2);
        let grid = p.grid();
        assert_eq!((grid.len(), grid.iter().filter(|g| g.1).count()), (33, 9));
        assert!(grid.iter().all(|(x, _)| (0. ..=1.001).contains(x)));
        assert!(grid.iter().any(|(x, strong)| *strong && (x - BEFORE).abs() < 0.001));
    }
}
