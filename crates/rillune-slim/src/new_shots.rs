//! The pictures and the checks of the screens that came with playlists that fill themselves
//! and with mixing. `shots.rs` runs the first checks with its own; `RILLUNE_SLIM_NEW=smart`, `=mix`
//! or `=decks` runs only those. The ones about mixing and the decks want a playlist numbered 6 with songs that have a beat.

use crate::{AppWindow, DeckSide, DeckSong, Decks, Fills, Lists, Meet, Menu, Mixing, Nav, Page, Player, Reached};
use slint::{ComponentHandle, Model, SharedString, platform::{Key, WindowEvent as E}};

pub(crate) type Step = (&'static str, Box<dyn Fn(&AppWindow)>);
pub(crate) type Check = (&'static str, Box<dyn Fn(&AppWindow) -> Option<bool>>);

pub(crate) fn only() -> bool {
    std::env::var_os("RILLUNE_SLIM_NEW").is_some()
}
fn mixes() -> bool {
    std::env::var("RILLUNE_SLIM_NEW").is_ok_and(|v| v == "mix")
}
fn decks() -> bool {
    std::env::var("RILLUNE_SLIM_NEW").is_ok_and(|v| v == "decks")
}
fn wait(all: &mut Vec<Step>, times: usize) {
    for _ in 0..times {
        all.push(("unrail", Box::new(|_| {})));
    }
}
fn pick(what: &'static str) -> Box<dyn Fn(&AppWindow)> {
    Box::new(move |ui| ui.global::<Menu>().invoke_pick(what.into()))
}

pub(crate) fn steps(all: &mut Vec<Step>) {
    if decks() { deck_steps(all) } else if mixes() { mix_steps(all) } else { smart_steps(all) }
}
pub(crate) fn checks() -> Vec<Check> {
    if decks() { deck_checks() } else if mixes() { mix_checks() } else { smart_checks() }
}

fn set() -> Box<dyn Fn(&AppWindow)> {
    Box::new(|ui| ui.global::<Nav>().invoke_open("playlist".into(), "6".into()))
}
fn turned(ui: &AppWindow, on: bool) {
    if ui.global::<Mixing>().get_on() != on {
        ui.global::<Mixing>().invoke_turn();
    }
}
fn asks(what: &'static str) -> Box<dyn Fn(&AppWindow)> {
    Box::new(move |ui| ui.global::<Mixing>().invoke_ask(what.into()))
}

fn mix_steps(all: &mut Vec<Step>) {
    all.push(("unrail", Box::new(|ui| turned(ui, false))));
    all.push(("mix-off", set()));
    all.push(("mix-hearing", Box::new(|ui| turned(ui, true))));
    wait(all, 6);
    all.push(("unrail", Box::new(|ui| ui.global::<Lists>().invoke_play("songs".into(), 0))));
    wait(all, 2);
    all.push(("mix-page", Box::new(|_| {})));
    all.push(("unrail", Box::new(|ui| ui.global::<Mixing>().invoke_meet(0))));
    all.push(("meet", Box::new(|_| {})));
    all.push(("unrail", Box::new(|ui| ui.global::<Meet>().invoke_choose("style".into(), 0))));
    all.push(("meet-long", Box::new(|ui| {
        ui.global::<Meet>().invoke_choose("length".into(), 3);
        ui.global::<Meet>().invoke_step("leave".into(), -8.);
        ui.global::<Meet>().invoke_step("enter".into(), 8.);
    })));
    all.push(("meet-hear", Box::new(|ui| ui.global::<Meet>().invoke_hear())));
    all.push(("unrail", Box::new(|_| {})));
    all.push(("unrail", Box::new(|_| {})));
    all.push(("meet-heard", Box::new(|_| {})));
    all.push(("meet-cut", Box::new(|ui| ui.global::<Meet>().invoke_choose("style".into(), 3))));
    all.push(("meet-kept", Box::new(|ui| {
        ui.global::<Meet>().invoke_choose("style".into(), 2);
        ui.global::<Meet>().invoke_keep();
    })));
    all.push(("mix-ordered", Box::new(|ui| ui.global::<Mixing>().invoke_order())));
    all.push(("mix-next", Box::new(|ui| ui.global::<Nav>().invoke_toast_do())));
    all.push(("mix-asked", asks("not")));
    all.push(("unrail", Box::new(|ui| ui.global::<Player>().invoke_next())));
    wait(all, 2);
    all.push(("unrail", set()));
    all.push(("mix-now-1", asks("now")));
    for name in ["mix-now-2", "mix-now-3", "mix-now-4", "mix-now-5", "mix-now-6"] {
        all.push((name, Box::new(|_| {})));
    }
}

fn mix_checks() -> Vec<Check> {
    use std::{cell::RefCell, rc::Rc};
    let titles = |ui: &AppWindow| -> Vec<String> { ui.global::<Lists>().get_songs().iter().map(|s| s.title.to_string()).collect() };
    let coming = |ui: &AppWindow| -> Vec<String> { ui.global::<Lists>().get_up_next().iter().map(|s| s.title.to_string()).collect() };
    let rows = |ui: &AppWindow| -> Vec<crate::MixRow> { ui.global::<Mixing>().get_rows().iter().collect() };
    let list = Rc::new(RefCell::new(Vec::<String>::new()));
    let (l1, l2) = (list.clone(), list);
    let playing = Rc::new(RefCell::new(String::new()));
    // What came next before: TIDAL's songs and those of other services never play in one queue.
    let before = Rc::new(RefCell::new(Vec::<String>::new()));
    let (b1, b2) = (before.clone(), before);
    let (p1, p2) = (playing.clone(), playing);
    let mut all: Vec<Check> = vec![
        ("a playlist, with Automix off", Box::new(|ui| {
            turned(ui, false);
            set()(ui);
            None
        })),
        ("offers to be mixed", Box::new(move |ui| {
            let g = ui.global::<Mixing>();
            Some(g.get_offered() && !g.get_on() && rows(ui).is_empty())
        })),
        ("it is turned on", Box::new(move |ui| {
            l1.replace(titles(ui));
            ui.global::<Mixing>().invoke_turn();
            Some(ui.global::<Mixing>().get_on())
        })),
    ];
    for _ in 0..12 {
        all.push(("a moment", Box::new(|_| None)));
    }
    all.extend::<Vec<Check>>(vec![
        ("every song that can be heard has been", Box::new(move |ui| {
            let r = rows(ui);
            Some(ui.global::<Mixing>().get_hearing() == 0 && r.len() == 9 && r.iter().filter(|r| !r.key.is_empty()).count() == 7)
        })),
        ("TIDAL's has no numbers and says so", Box::new(move |ui| {
            let r = rows(ui);
            Some(r[4].word == "Not mixed" && r[4].bpm.is_empty() && r[4].key.is_empty() && r[4].join.starts_with("TIDAL") && r[3].join.starts_with("TIDAL"))
        })),
        ("one that was never played says that", Box::new(move |ui| Some(rows(ui)[7].join == "Known once both have been played"))),
        ("the others say how they meet", Box::new(move |ui| {
            let r = rows(ui);
            Some([0, 1, 2, 5, 6].iter().all(|i| r[*i].kind > 0 && !r[*i].join.is_empty()))
        })),
        ("the order wants the list to play", Box::new(|ui| {
            ui.global::<Mixing>().invoke_order();
            Some(ui.global::<Nav>().get_toast().starts_with("Play this list first"))
        })),
        ("it plays", Box::new(|ui| {
            ui.global::<Lists>().invoke_play("songs".into(), 0);
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("a moment", Box::new(|_| None)),
        ("and what comes next is said", Box::new(|ui| {
            let g = ui.global::<Mixing>();
            Some(g.get_plays() && g.get_comes() && g.get_next_title() == "Lantern Street" && g.get_when().contains(" in ") && g.get_from() < g.get_to())
        })),
        ("put in order", Box::new(move |ui| {
            b1.replace(coming(ui));
            ui.global::<Mixing>().invoke_order();
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("what comes next is another order of the same songs", Box::new(move |ui| {
            let saved = l2.borrow();
            let (mut next, mut rest) = (coming(ui), b2.borrow().clone());
            let other = next != rest;
            next.sort();
            rest.sort();
            Some(other && next == rest && titles(ui) == *saved)
        })),
        ("how the first two meet", Box::new(|ui| {
            ui.global::<Mixing>().invoke_meet(0);
            None
        })),
        ("is a window of its own", Box::new(|ui| {
            let g = ui.global::<Meet>();
            Some(g.get_shown() && g.get_old_title() == "Harbour Glass" && g.get_new_title() == "Lantern Street" && !g.get_by_hand() && g.get_old_place().contains(':'))
        })),
        ("the keys choose another length", Box::new(|ui| {
            // Close, the end of the old song, where the new one comes in, how long, four ways,
            // and the first of the lengths.
            for _ in 0..9 {
                key(ui, Key::Tab);
            }
            key(ui, "\n");
            let g = ui.global::<Meet>();
            Some(g.get_length() == 0 && g.get_by_hand())
        })),
        ("it is listened to", Box::new(|ui| {
            ui.global::<Meet>().invoke_hear();
            Some(ui.global::<Meet>().get_busy())
        })),
        ("a moment", Box::new(|_| None)),
        ("a moment", Box::new(|_| None)),
        ("and the music waits", Box::new(|ui| Some(ui.global::<Meet>().get_sounds() && !ui.global::<Player>().get_playing() && ui.global::<Meet>().get_trouble().is_empty()))),
        ("it is kept", Box::new(|ui| {
            ui.global::<Meet>().invoke_keep();
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("a moment", Box::new(|_| None)),
        ("the window is closed, the row says so and the music goes on", Box::new(move |ui| {
            let r = rows(ui);
            Some(!ui.global::<Meet>().get_shown() && r[0].hand && r[0].join.contains("4 beats") && ui.global::<Player>().get_playing())
        })),
        ("its menu leads there too", Box::new(|ui| {
            ui.global::<Lists>().invoke_menu("songs".into(), 0);
            ui.global::<Menu>().invoke_pick("meet".into());
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("and Rillune chooses again", Box::new(|ui| {
            let g = ui.global::<Meet>();
            let was = g.get_shown() && g.get_by_hand();
            g.invoke_free();
            Some(was)
        })),
        ("a moment", Box::new(|_| None)),
        ("Esc closes it", Box::new(|ui| {
            let g = ui.global::<Meet>();
            let free = !g.get_by_hand();
            key(ui, Key::Escape);
            Some(free && !g.get_shown())
        })),
        ("a moment", Box::new(|_| None)),
        ("the row is Rillune's again", Box::new(move |ui| Some(!rows(ui)[0].hand))),
        ("not this time", Box::new(|ui| {
            ui.global::<Mixing>().invoke_ask("not".into());
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("then one follows the other", Box::new(|ui| Some(ui.global::<Mixing>().get_clean() && ui.global::<Mixing>().get_when().starts_with("Next in")))),
        ("the next song", Box::new(|ui| {
            ui.global::<Player>().invoke_next();
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("a moment", Box::new(|_| None)),
        ("a moment", Box::new(|_| None)),
        ("mix now", Box::new(move |ui| {
            p1.replace(ui.global::<Player>().get_title().to_string());
            ui.global::<Mixing>().invoke_ask("now".into());
            None
        })),
    ]);
    let ran = Rc::new(std::cell::Cell::new(false));
    for _ in 0..14 {
        let ran = ran.clone();
        all.push(("a moment", Box::new(move |ui| {
            if ui.global::<Mixing>().get_running() && !ran.replace(true) {
                ui.global::<Mixing>().invoke_ask("stay".into());
            }
            None
        })));
    }
    all.push(("both were heard, and the song that was asked to stay stayed", Box::new(move |ui| Some(ran.get() && *p2.borrow() == ui.global::<Player>().get_title().as_str()))));
    all.push(("off again, the list is as it was", Box::new(move |ui| {
        ui.global::<Mixing>().invoke_turn();
        Some(!ui.global::<Mixing>().get_on() && rows(ui).is_empty() && !ui.global::<Mixing>().get_comes())
    })));
    all
}

fn deck_steps(all: &mut Vec<Step>) {
    let on = |what: fn(&Decks)| -> Box<dyn Fn(&AppWindow)> { Box::new(move |ui| what(&ui.global::<Decks>())) };
    all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_navigate(Page::Decks))));
    wait(all, 1);
    all.push(("decks-empty", Box::new(|_| {})));
    all.push(("unrail", Box::new(|ui| ui.global::<Decks>().invoke_leave())));
    all.push(("unrail", set()));
    all.push(("unrail", Box::new(|ui| turned(ui, true))));
    wait(all, 7);
    all.push(("decks-way-in", Box::new(|_| {})));
    all.push(("unrail", Box::new(|ui| {
        ui.global::<Menu>().set_x(420.);
        ui.global::<Menu>().set_y(260.);
        ui.global::<Lists>().invoke_menu("songs".into(), 0);
    })));
    all.push(("decks-song-menu", pick("deck")));
    all.push(("decks-loading", Box::new(|ui| {
        ui.global::<Menu>().invoke_pick("".into());
        ui.global::<Decks>().invoke_both("songs".into(), -1);
    })));
    wait(all, 2);
    all.push(("decks-stopped", Box::new(|_| {})));
    // As its board has it.
    all.push(("unrail", on(|d| {
        d.invoke_step(1);
        d.invoke_pull(0, 0., -150., 0);
        d.invoke_pull(0, 150., 0., 1);
        d.invoke_pull(0, 100., 110., 2);
        d.invoke_pull(1, 0., -150., 0);
        d.invoke_pull(1, 100., -100., 2);
        d.invoke_set_knob(2, 0.2);
        d.invoke_set_knob(4, -0.3);
        d.invoke_set_knob(5, -0.9);
        d.invoke_set_fade(-0.35);
        d.invoke_play(0);
    })));
    all.push(("decks", Box::new(|_| {})));
    all.push(("decks-marks", on(|d| {
        d.invoke_set_mark(0);
        d.invoke_nudge(0, 2.);
        d.invoke_set_mark(0);
        d.invoke_set_mark(1);
    })));
    all.push(("decks-ahead", on(|d| d.invoke_listen())));
    all.push(("unrail", pick("ahead:1")));
    all.push(("decks-ahead-on", on(|d| d.invoke_set_knob(6, 0.6))));
    all.push(("decks-mixing", on(|d| d.invoke_mix())));
    all.push(("decks-ask", on(|d| d.invoke_leave())));
    all.push(("decks-found", on(|d| {
        d.set_asking(false);
        d.set_query("lantern".into());
        d.invoke_find("lantern".into());
    })));
    all.push(("decks-not-found", on(|d| {
        d.set_query("zzz".into());
        d.invoke_find("zzz".into());
    })));
    all.push(("unrail", on(|d| {
        d.set_query("".into());
        d.invoke_find("".into());
    })));
    all.push(("decks-chosen", on(|d| {
        d.invoke_choose(0, false);
        d.invoke_choose(2, true);
    })));
    all.push(("unrail", on(|d| d.invoke_discard())));
    all.push(("decks-discarded", on(|d| d.invoke_show_tab(2))));
    all.push(("decks-here", on(|d| d.invoke_show_tab(1))));
    all.push(("unrail", on(|d| {
        d.invoke_show_tab(0);
        d.invoke_off(1);
    })));
    all.push(("decks-taken-off", Box::new(|_| {})));
    all.push(("unrail", on(|d| d.invoke_back(1))));
    all.push(("decks-may-not", on(|d| {
        d.set_query("light".into());
        d.invoke_find("light".into());
    })));
    // The longest name there is, on both sides.
    all.push(("unrail", on(|d| {
        d.invoke_play(-1);
        d.set_query("long way".into());
        d.invoke_find("long way".into());
    })));
    all.push(("unrail", on(|d| {
        d.invoke_mix();
        d.invoke_play(0);
        d.invoke_play(1);
    })));
    all.push(("unrail", on(|d| {
        for i in 0..2 {
            if d.get_sides().row_data(i).is_some_and(|s| s.playing) {
                d.invoke_play(i as i32);
            }
        }
    })));
    all.push(("unrail", on(|d| {
        d.invoke_set_fade(-1.);
        d.invoke_load(0);
    })));
    wait(all, 1);
    all.push(("decks-long", Box::new(|_| {})));
    all.push(("unrail", on(|d| d.invoke_go())));
    all.push(("decks-left", Box::new(|_| {})));
}

/// Tab until the keyboard is on the control that a screen reader calls so.
fn tab_to(ui: &AppWindow, name: &str) {
    for _ in 0..70 {
        key(ui, Key::Tab);
        if ui.global::<Reached>().get_name() == name {
            return;
        }
    }
    println!("hunt       no Tab comes to {name}");
}
/// Press where the first is, go by the others and let go at the last.
fn drag(ui: &AppWindow, way: &[(f32, f32)]) {
    let at = |(x, y): (f32, f32)| slint::LogicalPosition::new(x, y);
    let send = |e| drop(ui.window().dispatch_event_with_result(e));
    let button = slint::platform::PointerEventButton::Left;
    send(E::PointerMoved { position: at(way[0]) });
    send(E::PointerPressed { position: at(way[0]), button });
    for p in &way[1..] {
        send(E::PointerMoved { position: at(*p) });
    }
    send(E::PointerReleased { position: at(way[way.len() - 1]), button });
}

/// What is done, and a moment later what has come of it: the decks have a thread of their own.
fn then(all: &mut Vec<Check>, name: &'static str, act: impl Fn(&AppWindow) + 'static, seen: impl Fn(&AppWindow) -> bool + 'static) {
    all.push((name, Box::new(move |ui| {
        act(ui);
        None
    })));
    all.push(("  so it is", Box::new(move |ui| {
        let good = seen(ui);
        if !good {
            let d = ui.global::<Decks>();
            let sides: Vec<String> = d.get_sides().iter().map(|s| format!("{} {} plays {} loads {} step {} {}", s.title, s.place, s.playing, s.loading, s.step, s.marks.row_count())).collect();
            println!("hunt       not \"{name}\": {:?}, {sides:?}, fade {}, ahead {}, mixing {}, asking {}, query {:?}, {} songs, {:?}, {:?}, toast {:?}", ui.global::<Nav>().get_page(), d.get_fade(), d.get_knobs().row_data(6).unwrap_or_default().value, d.get_mixing(), d.get_asking(), d.get_query(), d.get_songs().row_count(), d.get_note(), d.get_songs().row_data(0).map(|s| s.why), ui.global::<Nav>().get_toast());
        }
        Some(good)
    })));
}
fn moments(all: &mut Vec<Check>, n: usize) {
    (0..n).for_each(|_| all.push(("a moment", Box::new(|_| None))));
}

fn deck_checks() -> Vec<Check> {
    use std::{cell::{Cell, RefCell}, rc::Rc};
    fn d(ui: &AppWindow) -> Decks<'_> {
        ui.global::<Decks>()
    }
    fn side(ui: &AppWindow, i: usize) -> DeckSide {
        d(ui).get_sides().row_data(i).unwrap_or_default()
    }
    fn songs(ui: &AppWindow) -> Vec<DeckSong> {
        d(ui).get_songs().iter().collect()
    }
    fn knob(ui: &AppWindow, i: usize) -> f32 {
        d(ui).get_knobs().row_data(i).unwrap_or_default().value
    }
    fn on_page(ui: &AppWindow) -> bool {
        ui.global::<Nav>().get_page() == Page::Decks
    }
    fn toast(ui: &AppWindow, begins: &str) -> bool {
        ui.global::<Nav>().get_toast().starts_with(begins)
    }
    fn seconds(ui: &AppWindow, i: usize) -> u32 {
        let place = side(ui, i).place;
        let (m, s) = place.split(' ').next().and_then(|p| p.split_once(':')).unwrap_or_default();
        m.parse::<u32>().unwrap_or(0) * 60 + s.parse::<u32>().unwrap_or(0)
    }
    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.02
    }
    fn find(ui: &AppWindow, words: &str) {
        d(ui).set_query(words.into());
        d(ui).invoke_find(words.into());
    }
    let player = |ui: &AppWindow| (ui.global::<Player>().get_title().to_string(), ui.global::<Player>().get_playing());
    let was = Rc::new(RefCell::new((String::new(), 0f32)));
    let mut all: Vec<Check> = Vec::new();
    let t = &mut all;

    // One that does not come at all: the page says so, and nothing on it pretends to work.
    if std::env::var("RILLUNE_DECKS_SLOW").is_ok_and(|s| s == "never") {
        let failed = |ui: &AppWindow| on_page(ui) && !d(ui).get_opening() && d(ui).get_trouble().starts_with("The output does not answer");
        then(t, "a playlist", |ui| set()(ui), |_| true);
        then(t, "the decks are opened with it", |ui| d(ui).invoke_both("songs".into(), 0), move |ui| failed(ui) && side(ui, 0).title == "Harbour Glass");
        then(t, "Q, E and X do nothing", |ui| { key(ui, "q"); key(ui, "e"); key(ui, "x") }, move |ui| failed(ui) && !side(ui, 0).playing && !side(ui, 1).playing && !d(ui).get_mixing());
        then(t, "Tab passes by what cannot be used, to Try again", |ui| tab_to(ui, "Try again"), |ui| ui.global::<Reached>().get_name() == "Try again");
        then(t, "which tries again, and says how it went", |ui| key(ui, "\n"), failed);
        then(t, "Esc leaves without a question", |ui| key(ui, Key::Escape), |ui| !on_page(ui) && !d(ui).get_asking());
        then(t, "and the ordinary player plays", |ui| key(ui, " "), move |ui| player(ui).1);
        then(t, "and is stopped again", |ui| key(ui, " "), move |ui| !player(ui).1);
        return all;
    }
    // An output that takes long to come: the page is there, and can be left.
    if std::env::var_os("RILLUNE_DECKS_SLOW").is_some() {
        then(t, "a playlist", |ui| set()(ui), |_| true);
        then(t, "the decks are opened with it", |ui| d(ui).invoke_both("songs".into(), 0), |_| true);
        then(t, "which waits, and says so", |_| {}, |ui| on_page(ui) && d(ui).get_opening() && d(ui).get_plan() == "Waiting for the sound output" && side(ui, 0).title == "Harbour Glass" && side(ui, 0).loading);
        then(t, "Space and Play start nothing meanwhile", |ui| { key(ui, " "); ui.global::<Player>().invoke_toggle() }, move |ui| !player(ui).1);
        then(t, "a song is put there all the same", |ui| d(ui).set_query("night ferry".into()), |_| true);
        then(t, "Esc empties the search", |ui| key(ui, Key::Escape), on_page);
        then(t, "and leaves at once, without a question", |ui| key(ui, Key::Escape), |ui| !on_page(ui) && !d(ui).get_asking());
        then(t, "back again it still waits, for the same one", |ui| key(ui, "d"), |ui| on_page(ui) && d(ui).get_opening());
        moments(t, 14);
        then(t, "then everything is there", |_| {}, |ui| !d(ui).get_opening() && d(ui).get_trouble().is_empty() && side(ui, 0).title == "Harbour Glass" && !side(ui, 0).loading && side(ui, 1).title == "Lantern Street");
        then(t, "and plays", |ui| key(ui, "q"), |ui| side(ui, 0).playing);
        return all;
    }

    then(t, "a playlist", |ui| set()(ui), |ui| !ui.global::<Lists>().get_songs().iter().next().unwrap_or_default().title.is_empty());
    then(t, "a song of it plays", |ui| { turned(ui, true); ui.global::<Lists>().invoke_play("songs".into(), 0) }, |_| true);
    moments(t, 12);
    let w = was.clone();
    then(t, "D opens the decks", move |ui| {
        w.replace((player(ui).0, ui.global::<Player>().get_progress()));
        key(ui, "d");
    }, move |ui| on_page(ui) && !player(ui).1);
    moments(t, 2);
    then(t, "both are empty, and there are songs to begin with", |_| {}, |ui| {
        !d(ui).get_opening() && d(ui).get_trouble().is_empty() && !side(ui, 0).on && !side(ui, 1).on && d(ui).get_heading() == "Songs to begin with" && !songs(ui).is_empty() && songs(ui).iter().all(|s| s.may) && !d(ui).get_can_mix()
    });
    then(t, "Space does nothing on empty decks", |ui| key(ui, " "), move |ui| !side(ui, 0).playing && !player(ui).1);
    then(t, "a song is loaded", |ui| d(ui).invoke_load(0), |ui| side(ui, 0).on && !side(ui, 1).on);
    moments(t, 3);
    then(t, "on the left, stopped, with its numbers", |_| {}, |ui| {
        let s = side(ui, 0);
        s.on && !s.loading && !s.playing && !s.place.is_empty()
    });
    then(t, "Esc leaves without a question, since nothing plays", |ui| key(ui, Key::Escape), |ui| !on_page(ui) && !d(ui).get_asking());
    let w = was.clone();
    then(t, "the player is paused where it was", |_| {}, move |ui| player(ui) == (w.borrow().0.clone(), false) && (ui.global::<Player>().get_progress() - w.borrow().1).abs() < 0.03);
    then(t, "and plays on when Play is pressed", |ui| ui.global::<Player>().invoke_toggle(), |_| true);
    moments(t, 3);
    let w = was.clone();
    then(t, "the same song", |_| {}, move |ui| player(ui) == (w.borrow().0.clone(), true));
    then(t, "the list's way in, while that plays", |ui| d(ui).invoke_both("songs".into(), 0), on_page);
    moments(t, 5);
    then(t, "puts two songs on them, in the list's order", |_| {}, move |ui| {
        let (a, b) = (side(ui, 0), side(ui, 1));
        !player(ui).1 && a.title == "Harbour Glass" && b.title == "Lantern Street" && !a.loading && !b.loading && !a.bpm.is_empty() && !a.key.is_empty() && a.marks.row_count() > 0 && d(ui).get_can_mix() == false
    });
    then(t, "what fits next has reasons, and neither of the two", |_| {}, |ui| {
        let r = songs(ui);
        d(ui).get_heading() == "What fits next" && !r.is_empty() && r.iter().all(|s| !s.why.is_empty() && s.title != "Harbour Glass" && s.title != "Lantern Street")
    });
    then(t, "Q plays the left one", |ui| key(ui, "q"), |ui| side(ui, 0).playing && !side(ui, 1).playing);
    let from = Rc::new(Cell::new(0));
    let f = from.clone();
    then(t, "its place goes on", move |ui| f.set(seconds(ui, 0)), |_| true);
    moments(t, 2);
    then(t, "by the clock", |_| {}, move |ui| (2..=4).contains(&(seconds(ui, 0) - from.get())));
    then(t, "In step takes the other's tempo", |ui| d(ui).invoke_step(1), |ui| side(ui, 1).step && side(ui, 1).bpm == side(ui, 0).bpm);
    then(t, "a tempo by hand ends it", |ui| d(ui).invoke_tempo(1, 3.), |ui| !side(ui, 1).step && side(ui, 1).bpm != side(ui, 0).bpm);
    then(t, "and back to its own", |ui| d(ui).invoke_own_tempo(1), |ui| {
        let s = side(ui, 1);
        s.own.ends_with(s.bpm.trim_end_matches(".0"))
    });
    then(t, "a knob turns and says how far", |ui| d(ui).invoke_turn(2, -5.), |ui| near(knob(ui, 2), -0.5) && d(ui).get_knobs().row_data(2).is_some_and(|k| k.says == "Down 50 %"));
    then(t, "near its middle it is in its middle", |ui| d(ui).invoke_set_knob(2, 0.03), |ui| knob(ui, 2) == 0.);
    then(t, "the fader goes to the left", |ui| d(ui).invoke_set_fade(-1.), |ui| near(d(ui).get_fade(), -1.) && d(ui).get_fade_says() == "Only the left deck");
    let had = Rc::new(Cell::new(0));
    let (h1, h2, h3, h4) = (had.clone(), had.clone(), had.clone(), had.clone());
    then(t, "a mark is set", move |ui| { h1.set(side(ui, 0).marks.row_count()); d(ui).invoke_nudge(0, 3.); d(ui).invoke_set_mark(0) }, move |ui| side(ui, 0).marks.row_count() == h2.get() + 1);
    then(t, "and taken away again", |ui| {
        if let Some(k) = side(ui, 0).marks.iter().position(|m| m.own) {
            d(ui).invoke_unmark(0, k as i32);
        }
    }, move |ui| side(ui, 0).marks.row_count() == h3.get());
    then(t, "one that was found stays", |ui| d(ui).invoke_unmark(0, 0), move |ui| side(ui, 0).marks.row_count() == h4.get());

    // The keyboard and the pointer, as a hand would. Here one thing follows another until it
    // has worked, so they wait for the decks in between.
    then(t, "Tab comes to the first knob", |ui| tab_to(ui, "High, left deck"), |_| true);
    then(t, "whose arrows turn it", |ui| key(ui, Key::UpArrow), |ui| near(knob(ui, 0), 0.1));
    then(t, "and whose 0 puts it back", |ui| key(ui, "0"), |ui| knob(ui, 0) == 0.);
    let at = |ui: &AppWindow, x: f32, y: f32| {
        let r = ui.global::<Reached>();
        let half = r.get_tall() / 2.;
        (r.get_left() + half + x * half, r.get_top() + half + y * half)
    };
    then(t, "the pointer pulls it up", move |ui| {
        let (x, y) = at(ui, 0., 0.);
        drag(ui, &[(x, y), (x, y - 20.), (x, y - 45.)]);
    }, |ui| near(knob(ui, 0), 0.5));
    then(t, "and a double click puts it back", move |ui| (0..2).for_each(|_| drag(ui, &[at(ui, 0., 0.)])), |ui| knob(ui, 0) == 0.);
    then(t, "the wheel turns it too", move |ui| {
        let (x, y) = at(ui, 0., 0.);
        let _ = ui.window().dispatch_event_with_result(E::PointerScrolled { position: slint::LogicalPosition::new(x, y), delta_x: 0., delta_y: -60. });
    }, |ui| near(knob(ui, 0), -0.1));
    then(t, "the fader by its keys", |ui| { d(ui).invoke_set_knob(0, 0.); tab_to(ui, "Fader"); key(ui, "0") }, |ui| d(ui).get_fade() == 0.);
    then(t, "all to one side", |ui| key(ui, Key::Home), |ui| near(d(ui).get_fade(), -1.));
    then(t, "Tab comes to the right disc, whose End goes near its end", |ui| { tab_to(ui, "Place, right"); key(ui, Key::End) }, |ui| seconds(ui, 1) >= 60);
    then(t, "the pointer pulls its ring from the right to the bottom: half the song", move |ui| drag(ui, &[at(ui, 0.9, 0.), at(ui, 0.63, 0.63), at(ui, 0., 0.9)]), |ui| (35..=39).contains(&seconds(ui, 1)));
    then(t, "a click on the cover does not move it", move |ui| drag(ui, &[at(ui, 0.4, 0.)]), |ui| (35..=39).contains(&seconds(ui, 1)));
    let (h1, h2) = (had.clone(), had);
    then(t, "a mark on the right", move |ui| { h1.set(side(ui, 1).marks.row_count()); d(ui).invoke_set_mark(1) }, move |ui| side(ui, 1).marks.row_count() == h2.get() + 1);
    then(t, "Delete takes it away", |ui| { tab_to(ui, "Mark, right"); key(ui, Key::Delete) }, |ui| !side(ui, 1).marks.iter().any(|m| m.own));
    then(t, "the slash asks for the search", |ui| { d(ui).invoke_end(0, false); key(ui, "/") }, |_| true);
    then(t, "letters typed there are only letters", |ui| ["q", "x", "d", " "].into_iter().for_each(|c| key(ui, c)), |ui| on_page(ui) && d(ui).get_query() == "qxd " && side(ui, 0).playing && !d(ui).get_mixing());
    then(t, "a song that is not there", |_| {}, |ui| songs(ui).is_empty() && d(ui).get_note().starts_with("No song in your library"));
    then(t, "a song of TIDAL is found, and says why it cannot be loaded", |ui| find(ui, "borrowed"), |_| true);
    then(t, "beside it", |ui| d(ui).invoke_load(0), |ui| songs(ui).len() == 1 && !songs(ui)[0].may && songs(ui)[0].why.starts_with("TIDAL songs are played as they are") && toast(ui, "TIDAL songs are played as they are"));
    then(t, "one whose file has gone says that", |ui| find(ui, "lost postcard"), |_| true);
    then(t, "beside it too", |_| {}, |ui| !songs(ui).is_empty() && songs(ui).iter().all(|s| !s.may && s.why.starts_with("The file of this song")));
    then(t, "Esc empties the search first", |ui| key(ui, Key::Escape), |ui| on_page(ui) && d(ui).get_query().is_empty() && !d(ui).get_asking());
    then(t, "the volume keys are heard here too", |ui| ui.global::<Player>().invoke_set_volume(0.4), |ui| near(ui.global::<Player>().get_volume(), 0.4));

    // The outputs are invented ones, or there is none.
    if std::env::var("RILLUNE_DECKS_OUTPUTS").is_ok_and(|v| v.is_empty()) {
        then(t, "Listen ahead without a second sound card", |ui| d(ui).invoke_listen(), |ui| !ui.global::<Menu>().get_shown() && toast(ui, "Listening ahead needs a second sound card") && d(ui).get_ahead().is_empty());
    } else {
        let began = Rc::new(Cell::new(0.));
        let (b1, b2) = (began.clone(), began);
        then(t, "Listen ahead asks for the sound card", |ui| d(ui).invoke_listen(), |ui| ui.global::<Menu>().get_shown());
        then(t, "one is chosen", |ui| ui.global::<Menu>().invoke_pick("ahead:1".into()), |ui| d(ui).get_ahead() == "USB headphones");
        then(t, "Tab comes to its volume, which the arrows turn", move |ui| { b1.set(knob(ui, 6)); tab_to(ui, "Volume of Listen ahead"); key(ui, Key::Home); key(ui, Key::UpArrow); key(ui, Key::UpArrow) }, |ui| near(knob(ui, 6), 0.1) && d(ui).get_knobs().row_data(6).is_some_and(|k| k.says == "10 %"));
        then(t, "the pointer pulls it", move |ui| {
            let (x, y) = at(ui, 0., 0.);
            drag(ui, &[(x, y), (x, y - 5.), (x, y - 10.)]);
        }, |ui| knob(ui, 6) > 0.14 && knob(ui, 6) < 0.17);
        then(t, "0 puts it back to where it began", |ui| key(ui, "0"), move |ui| b2.get() >= 0.3 && near(knob(ui, 6), b2.get()));
        then(t, "a quarter, for the next time", |ui| { key(ui, Key::Home); key(ui, Key::PageUp) }, |ui| near(knob(ui, 6), 0.25));
        then(t, "off again, and its volume goes too", |ui| { d(ui).invoke_listen() }, |ui| ui.global::<Menu>().get_shown());
        then(t, "by its last entry", |ui| ui.global::<Menu>().invoke_pick("ahead-off".into()), |ui| d(ui).get_ahead().is_empty());
    }

    // Rows are chosen, discarded and put back; a song is taken off a deck and put on again.
    let (first, count) = (Rc::new(RefCell::new(String::new())), Rc::new(Cell::new(0)));
    let (f1, f2, f3, f4, c1, c2) = (first.clone(), first.clone(), first.clone(), first, count.clone(), count);
    then(t, "a row is chosen", move |ui| { f1.replace(songs(ui)[0].title.to_string()); c1.set(songs(ui).len()); d(ui).invoke_choose(0, false) }, |ui| d(ui).get_chosen() == 1 && songs(ui)[0].chosen && !songs(ui)[1].chosen);
    then(t, "with Shift all up to another", |ui| d(ui).invoke_choose(2, true), |ui| d(ui).get_chosen() == 3 && songs(ui)[2].chosen);
    then(t, "Esc lets go of them", |ui| key(ui, Key::Escape), |ui| on_page(ui) && d(ui).get_chosen() == 0 && songs(ui).iter().all(|s| !s.chosen));
    then(t, "one is discarded", |ui| { d(ui).invoke_choose(0, false); d(ui).invoke_discard() }, move |ui| d(ui).get_out() == 1 && d(ui).get_chosen() == 0 && !songs(ui).is_empty() && songs(ui).iter().all(|s| s.title != f2.borrow().as_str()));
    then(t, "it waits under Discarded", |ui| d(ui).invoke_show_tab(2), move |ui| songs(ui).len() == 1 && songs(ui)[0].title == f3.borrow().as_str() && songs(ui)[0].act == "Put back" && songs(ui)[0].may);
    then(t, "and is put back", |ui| d(ui).invoke_load(0), |ui| d(ui).get_out() == 0 && songs(ui).is_empty() && d(ui).get_note().starts_with("Songs you discard"));
    then(t, "what is on this computer has a list", |ui| d(ui).invoke_show_tab(1), |ui| !songs(ui).is_empty() && songs(ui).iter().all(|s| s.may && s.act == "Load"));
    then(t, "where it was", |ui| d(ui).invoke_show_tab(0), move |ui| songs(ui).len() == c2.get() && songs(ui)[0].title == f4.borrow().as_str());
    then(t, "the right one is taken off", |ui| d(ui).invoke_off(1), |ui| !side(ui, 1).on && side(ui, 1).back == "Lantern Street" && side(ui, 0).on);
    then(t, "and put on again", |ui| d(ui).invoke_back(1), |ui| side(ui, 1).on && !side(ui, 1).loading && side(ui, 1).title == "Lantern Street");

    // A playing deck is not loaded over: the other one takes it.
    then(t, "another song, while its tempo has the keyboard", |ui| { tab_to(ui, "Tempo, right deck"); d(ui).invoke_load(0) }, |ui| side(ui, 0).title == "Harbour Glass" && !side(ui, 1).title.is_empty() && side(ui, 1).title != "Lantern Street");
    moments(t, 4);
    then(t, "back to the start of the left one, and X mixes", |ui| { d(ui).invoke_end(0, false); d(ui).invoke_step(1); key(ui, "x") }, |ui| d(ui).get_mixing() && side(ui, 0).playing);
    then(t, "again, and it stops where it is", |ui| key(ui, "x"), |ui| !d(ui).get_mixing() && on_page(ui));
    then(t, "it is begun once more", |ui| { d(ui).invoke_set_fade(-1.); key(ui, "x") }, |ui| d(ui).get_mixing() && !d(ui).get_plan().is_empty());
    // As long as it takes: both are heard, the fader goes over, and the old one stops.
    let (over, seen) = (Rc::new(Cell::new(false)), Rc::new(Cell::new((false, false))));
    for _ in 0..70 {
        let (over, seen) = (over.clone(), seen.clone());
        t.push(("a moment", Box::new(move |ui| {
            let mut s = seen.get();
            s.0 |= side(ui, 0).playing && side(ui, 1).playing;
            s.1 |= d(ui).get_fade().abs() < 0.8;
            seen.set(s);
            over.set(over.get() || !d(ui).get_mixing());
            None
        })));
    }
    then(t, "the mix has come to its end by itself", |_| {}, move |ui| over.get() && seen.get() == (true, true) && !side(ui, 0).playing && side(ui, 1).playing && near(d(ui).get_fade(), 1.));
    then(t, "both play: nothing more can be loaded", |ui| { d(ui).invoke_end(0, false); d(ui).invoke_end(1, false); key(ui, "q") }, |ui| side(ui, 0).playing && side(ui, 1).playing);
    then(t, "which is said", |ui| d(ui).invoke_load(0), |ui| toast(ui, "Both decks are playing"));
    then(t, "P and the next song do nothing here", |ui| { key(ui, "p"); ui.global::<Player>().invoke_next() }, |ui| on_page(ui) && !ui.global::<Nav>().get_settings_shown());
    then(t, "Esc asks, since they play", |ui| key(ui, Key::Escape), |ui| on_page(ui) && d(ui).get_asking());
    then(t, "Esc stays", |ui| key(ui, Key::Escape), |ui| on_page(ui) && !d(ui).get_asking() && side(ui, 0).playing);
    then(t, "Space stops both", |ui| key(ui, " "), |ui| !side(ui, 0).playing && !side(ui, 1).playing);
    then(t, "one plays again, and they are left", |ui| { key(ui, "e"); d(ui).invoke_leave() }, |_| true);
    then(t, "by the button of the question", |ui| if d(ui).get_asking() { d(ui).invoke_go() }, |ui| !on_page(ui));
    let w = was.clone();
    then(t, "the queue has not moved", |_| {}, move |ui| player(ui) == (w.borrow().0.clone(), false));
    then(t, "back again", |ui| key(ui, "d"), on_page);
    moments(t, 5);
    if std::env::var("RILLUNE_DECKS_OUTPUTS").is_ok_and(|v| !v.is_empty()) {
        then(t, "how loud Listen ahead was is remembered", |_| {}, |ui| near(knob(ui, 6), 0.25));
    }
    then(t, "they are as they were left", |_| {}, |ui| side(ui, 0).title == "Harbour Glass" && side(ui, 0).on && !side(ui, 0).loading && side(ui, 1).on && !side(ui, 1).playing);
    then(t, "a song's menu has them", |ui| {
        key(ui, "d");
        ui.global::<Lists>().invoke_menu("songs".into(), 2);
        ui.global::<Menu>().invoke_pick("deck".into());
    }, |ui| ui.global::<Menu>().get_shown() && ui.global::<Menu>().get_back());
    then(t, "on the right", |ui| ui.global::<Menu>().invoke_pick("side:1".into()), |_| true);
    moments(t, 5);
    then(t, "it is there, and the left one is still the other", |_| {}, |ui| on_page(ui) && side(ui, 0).title == "Harbour Glass" && side(ui, 1).title == "Night Ferry" && !side(ui, 1).loading);
    then(t, "TIDAL's own says why not", |ui| {
        key(ui, "d");
        ui.global::<Lists>().invoke_menu("songs".into(), 4);
        ui.global::<Menu>().invoke_pick("deck".into());
        ui.global::<Menu>().invoke_pick("side:0".into());
    }, |_| true);
    then(t, "and no page is opened", |_| {}, |ui| !on_page(ui) && toast(ui, "TIDAL songs are played as they are"));
    let w = was;
    then(t, "Play goes on with the ordinary player", |ui| ui.global::<Player>().invoke_toggle(), |_| true);
    moments(t, 3);
    then(t, "with its song", |_| {}, move |ui| player(ui) == (w.borrow().0.clone(), true));
    all
}

fn smart_steps(all: &mut Vec<Step>) {
    all.push((
        "new-menu",
        Box::new(|ui| {
            ui.global::<Nav>().invoke_navigate(Page::Home);
            ui.global::<Menu>().set_x(252.);
            ui.global::<Menu>().set_y(112.);
            ui.global::<Fills>().invoke_new_menu();
        }),
    ));
    all.push(("new-menu-smart", pick("new:smart")));
    // As its board has it.
    all.push(("unrail", pick("new:0")));
    all.push((
        "unrail",
        Box::new(|ui| {
            ui.global::<Fills>().invoke_offer("add".into(), 0);
            ui.global::<Menu>().invoke_pick("add:8".into());
            ui.global::<Fills>().invoke_typed(2, false, "8".into());
        }),
    ));
    all.push(("smart-make", Box::new(|_| {})));
    all.push((
        "smart-order",
        Box::new(|ui| {
            ui.global::<Menu>().set_x(300.);
            ui.global::<Menu>().set_y(300.);
            ui.global::<Fills>().invoke_offer("order".into(), 0);
        }),
    ));
    // Every kind of box, one of them not right yet.
    all.push((
        "unrail",
        Box::new(|ui| {
            ui.global::<Menu>().invoke_pick("order:7".into());
            for (n, what) in ["add:9", "add:0", "add:3", "add:12", "add:5"].into_iter().enumerate() {
                ui.global::<Fills>().invoke_offer("add".into(), 0);
                ui.global::<Menu>().invoke_pick(what.into());
                if n == 0 {
                    ui.global::<Menu>().invoke_pick("op:3:between".into());
                }
            }
            ui.global::<Fills>().invoke_every(false);
        }),
    ));
    all.push(("smart-many", Box::new(|_| {})));
    all.push((
        "unrail",
        Box::new(|ui| {
            let f = ui.global::<Fills>();
            for _ in 0..5 {
                f.invoke_drop(3);
            }
            f.invoke_every(true);
            ui.global::<Menu>().invoke_pick("order:5".into());
        }),
    ));
    all.push(("unrail", Box::new(|ui| ui.global::<Fills>().invoke_make())));
    wait(all, 1);
    all.push(("smart-page", Box::new(|_| {})));
    all.push((
        "smart-page-menu",
        Box::new(|ui| {
            ui.global::<Menu>().set_x(500.);
            ui.global::<Menu>().set_y(300.);
            let key = ui.global::<Lists>().get_page_key();
            ui.global::<Menu>().invoke_tile("smart".into(), key);
        }),
    ));
    all.push(("unrail", pick("delete")));
    all.push(("smart-gone", Box::new(|_| {})));
    all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_navigate(Page::Home))));
}

fn key(ui: &AppWindow, text: impl Into<SharedString>) {
    let text = text.into();
    let _ = ui.window().dispatch_event_with_result(E::KeyPressed { text: text.clone() });
    let _ = ui.window().dispatch_event_with_result(E::KeyReleased { text });
}
fn smart_tiles(ui: &AppWindow) -> usize {
    ui.global::<Nav>().get_items().iter().filter(|t| t.kind == "smart").count()
}

fn smart_checks() -> Vec<Check> {
    let fills = |ui: &AppWindow| ui.global::<Fills>().get_shown();
    vec![
        ("the button for something new opens its menu", Box::new(|ui| {
            ui.global::<Nav>().invoke_navigate(Page::Home);
            ui.global::<Fills>().invoke_new_menu();
            None
        })),
        ("Down, Down, Enter goes a step further in", Box::new(|ui| {
            key(ui, Key::DownArrow);
            key(ui, Key::DownArrow);
            key(ui, "\n");
            Some(ui.global::<Menu>().get_shown() && ui.global::<Menu>().get_back())
        })),
        ("Left goes back", Box::new(|ui| {
            key(ui, Key::LeftArrow);
            Some(ui.global::<Menu>().get_shown() && !ui.global::<Menu>().get_back())
        })),
        ("in again, and the first ready one is taken", Box::new(|ui| {
            key(ui, Key::DownArrow);
            key(ui, Key::DownArrow);
            key(ui, "\n");
            None
        })),
        ("by the keys", Box::new(|ui| {
            key(ui, Key::DownArrow);
            key(ui, Key::DownArrow);
            key(ui, "\n");
            None
        })),
        ("its window is open, with its rules and no menu over it", Box::new(move |ui| {
            Some(fills(ui) && !ui.global::<Menu>().get_shown() && ui.global::<Fills>().get_rules().row_count() == 2 && ui.global::<Fills>().get_name() == "Forgotten favourites")
        })),
        ("its songs are there, each with why", Box::new(|ui| {
            let f = ui.global::<Fills>();
            Some(f.get_songs().row_count() > 0 && f.get_reasons().row_count() == f.get_songs().row_count() && f.get_reasons().iter().all(|r| r.contains("ago")))
        })),
        ("the third Tab is the first rule: Enter opens what it can be", Box::new(|ui| {
            // The name, the two words, the rule's own box.
            for _ in 0..4 {
                key(ui, Key::Tab);
            }
            key(ui, "\n");
            Some(ui.global::<Menu>().get_shown())
        })),
        ("the keys choose another one", Box::new(|ui| {
            key(ui, Key::DownArrow);
            key(ui, "\n");
            None
        })),
        ("which is the artist, and wants a word", Box::new(|ui| {
            let f = ui.global::<Fills>();
            Some(f.get_rules().row_data(0).is_some_and(|r| r.field == "Artist" && r.wrong) && !f.get_ready() && !f.get_trouble().is_empty())
        })),
        ("the keyboard is where it was: two on is the word", Box::new(|ui| {
            key(ui, Key::Tab);
            key(ui, Key::Tab);
            for c in ["n", "i", "g", "h", "t"] {
                key(ui, c);
            }
            Some(ui.global::<Fills>().get_rules().row_data(0).is_some_and(|r| r.value == "night" && !r.wrong) && ui.global::<Player>().get_volume() > 0.)
        })),
        ("a moment", Box::new(|_| None)),
        ("and the songs are other ones", Box::new(|ui| {
            let f = ui.global::<Fills>();
            Some(f.get_ready() && f.get_songs().iter().all(|s| s.artist.to_lowercase().contains("night")))
        })),
        ("a menu over it: Esc closes only the menu", Box::new(move |ui| {
            ui.global::<Fills>().invoke_offer("limit".into(), 0);
            None
        })),
        ("so", Box::new(move |ui| {
            key(ui, Key::Escape);
            Some(fills(ui) && !ui.global::<Menu>().get_shown())
        })),
        ("it is made", Box::new(|ui| {
            let f = ui.global::<Fills>();
            f.set_name("Check of the night".into());
            f.invoke_named("Check of the night".into());
            f.invoke_make();
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("and open, and in Your Library", Box::new(move |ui| {
            let l = ui.global::<Lists>();
            Some(!fills(ui) && l.get_page_kind() == "smart" && l.get_header_title() == "Check of the night" && smart_tiles(ui) > 0)
        })),
        ("the same name again is refused", Box::new(|ui| {
            ui.global::<Menu>().invoke_pick("".into());
            ui.global::<Fills>().invoke_new_menu();
            ui.global::<Menu>().invoke_pick("new:own".into());
            let f = ui.global::<Fills>();
            f.set_name("Check of the night".into());
            f.invoke_named("Check of the night".into());
            f.invoke_make();
            None
        })),
        ("a moment", Box::new(|_| None)),
        ("in words, and nothing is lost", Box::new(move |ui| {
            let said = ui.global::<Fills>().get_trouble();
            let open = fills(ui);
            key(ui, Key::Escape);
            Some(open && said.contains("name already") && !fills(ui))
        })),
        ("deleted from its menu", Box::new(|ui| {
            let key = ui.global::<Lists>().get_page_key();
            ui.global::<Menu>().invoke_tile("smart".into(), key);
            ui.global::<Menu>().invoke_pick("delete".into());
            Some(ui.global::<Nav>().get_page() == Page::Home && ui.global::<Nav>().get_toast_action() == "Undo")
        })),
        ("and brought back", Box::new(|ui| {
            let before = smart_tiles(ui);
            ui.global::<Nav>().invoke_toast_do();
            Some(smart_tiles(ui) == before + 1)
        })),
    ]
}
