//! The Columns design looked at, measured and used by itself, on an invented library:
//!
//! - `RILLUNE_COLUMNS_SHOTS=<folder>` writes a picture of each part, dark and light.
//! - `RILLUNE_COLUMNS_PACE=1` scrolls the table for a few seconds and says what each frame took.
//! - `RILLUNE_COLUMNS_CHECK=1` presses, drags and types in the window as a listener would,
//!   and says what did not do what it should.
//!
//! `RILLUNE_SLIM_SIZE=WxH` sets the window's size for all three.

use crate::{AppWindow, Columns as Global, Lists, Nav, Page, columns::with};
use slint::{
    ComponentHandle, LogicalPosition, Model, SharedString,
    platform::{Key, PointerEventButton as Button, WindowEvent as E},
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

thread_local! {
    static RUNNING: RefCell<Vec<slint::Timer>> = const { RefCell::new(Vec::new()) };
    static BEGAN: Cell<Option<Instant>> = const { Cell::new(None) };
}
fn asked(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name)
}

/// Started with the window, if one of them was asked for.
pub(crate) fn begin(ui: &AppWindow) {
    BEGAN.set(Some(Instant::now()));
    let timers = if let Some(dir) = asked("RILLUNE_COLUMNS_SHOTS") {
        vec![pictures(ui, dir.into())]
    } else if asked("RILLUNE_COLUMNS_PACE").is_some() {
        pace(ui)
    } else if asked("RILLUNE_COLUMNS_CHECK").is_some() {
        vec![check(ui)]
    } else {
        return;
    };
    RUNNING.with(|r| r.borrow_mut().extend(timers));
}
/// A long list has come.
pub(crate) fn listed() {
    if asked("RILLUNE_COLUMNS_PACE").is_some()
        && let Some(began) = BEGAN.get()
    {
        println!("columns: listed after {} ms", began.elapsed().as_millis());
    }
}

type Act = Box<dyn Fn(&AppWindow)>;
fn act(f: impl Fn(&AppWindow) + 'static) -> Act {
    Box::new(f)
}
fn event(ui: &AppWindow, e: E) {
    let _ = ui.window().try_dispatch_event(e);
}
fn at(x: f32, y: f32) -> LogicalPosition {
    LogicalPosition::new(x, y)
}
fn move_to(ui: &AppWindow, x: f32, y: f32) {
    event(ui, E::PointerMoved { position: at(x, y) });
}
fn press(ui: &AppWindow, x: f32, y: f32, button: Button) {
    move_to(ui, x, y);
    event(ui, E::PointerPressed { position: at(x, y), button });
}
fn release(ui: &AppWindow, x: f32, y: f32, button: Button) {
    event(ui, E::PointerReleased { position: at(x, y), button });
}
fn click(ui: &AppWindow, x: f32, y: f32) {
    press(ui, x, y, Button::Left);
    release(ui, x, y, Button::Left);
}
fn drag(ui: &AppWindow, from: (f32, f32), to: (f32, f32)) {
    press(ui, from.0, from.1, Button::Left);
    for n in 1..=8 {
        let t = n as f32 / 8.;
        move_to(ui, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
    }
    release(ui, to.0, to.1, Button::Left);
}
fn key(ui: &AppWindow, text: impl Into<SharedString>) {
    let text = text.into();
    event(ui, E::KeyPressed { text: text.clone() });
    event(ui, E::KeyReleased { text });
}
fn held(ui: &AppWindow, k: Key, f: impl FnOnce()) {
    event(ui, E::KeyPressed { text: k.into() });
    f();
    event(ui, E::KeyReleased { text: k.into() });
}
/// A panel of this kind in the window: its left, top, width and height.
fn panel(ui: &AppWindow, kind: &str) -> (f32, f32, f32, f32) {
    let all = ui.global::<Global>().get_panels();
    all.iter().find(|p| p.kind == kind).map_or((0., 0., 0., 0.), |p| (p.x, p.y + 72., p.w, p.h))
}
/// The title in the line a song stands in, by its place in the list: the artist beside it is
/// a link, which does something else.
fn line(ui: &AppWindow, place: usize) -> (f32, f32) {
    let (mut y, mut left) = (0., 0.);
    with(|_, app| {
        left = app.columns.layout.columns.iter().filter(|c| c.shown).take_while(|c| c.key != "title").map(|c| c.width).sum();
        let built = &app.columns.built;
        if let Some(e) = built.order.get(place).and_then(|i| built.entry_of(*i)) {
            y = built.top(e) as f32;
        }
    });
    let (x, top, ..) = panel(ui, "playlist");
    (x + left + 60., top + 26. + y + 12. - ui.global::<Global>().get_scroll() as f32)
}
fn save(ui: &AppWindow, path: &Path) {
    match ui.window().take_snapshot() {
        Ok(shot) => {
            if let Some(img) = image::RgbaImage::from_raw(shot.width(), shot.height(), shot.as_bytes().to_vec()) {
                let _ = img.save(path);
            }
        }
        Err(e) => eprintln!("Rillune: snapshot failed: {e}"),
    }
}
fn edit(ui: &AppWindow, what: &str) {
    ui.global::<Global>().invoke_edit(what.into());
}

/// Choose the panel of a kind, in the editor.
fn choose(ui: &AppWindow, kind: &str) {
    let at = ui.global::<Global>().get_panels().iter().position(|p| p.kind == kind);
    ui.global::<Global>().invoke_choose(at.map_or(-1, |i| i as i32));
}

fn pictures(ui: &AppWindow, dir: PathBuf) -> slint::Timer {
    let _ = std::fs::create_dir_all(&dir);
    let steps: Vec<(&str, Act)> = vec![
        ("library", act(|ui| ui.global::<Global>().invoke_tab("library".into()))),
        (
            "chosen",
            act(|ui| {
                let (a, b, c) = (line(ui, 1), line(ui, 4), line(ui, 6));
                held(ui, Key::Control, || click(ui, a.0, a.1));
                held(ui, Key::Shift, || click(ui, b.0, b.1));
                held(ui, Key::Control, || click(ui, c.0, c.1));
            }),
        ),
        (
            "menu",
            act(|ui| {
                let (x, y) = line(ui, 3);
                press(ui, x, y, Button::Right);
                release(ui, x, y, Button::Right);
                move_to(ui, x + 60., y + 44.);
            }),
        ),
        (
            "headings",
            act(|ui| {
                key(ui, Key::Escape);
                let (x, y, ..) = panel(ui, "playlist");
                press(ui, x + 120., y + 12., Button::Right);
                release(ui, x + 120., y + 12., Button::Right);
            }),
        ),
        (
            "tree",
            act(|ui| {
                key(ui, Key::Escape);
                ui.global::<Global>().invoke_twist(1);
                ui.global::<Global>().invoke_twist(5);
                ui.global::<Global>().invoke_facet(2);
            }),
        ),
        (
            "sorted",
            act(|ui| {
                ui.global::<Global>().invoke_tab("library".into());
                ui.global::<Global>().invoke_heading("artist".into());
                ui.global::<Global>().invoke_heading("artist".into());
            }),
        ),
        (
            "nothing",
            act(|ui| {
                ui.global::<Global>().invoke_heading("artist".into());
                ui.global::<Global>().invoke_tab("history".into());
            }),
        ),
        ("queue", act(|ui| ui.global::<Global>().invoke_tab("queue".into()))),
        (
            "details",
            act(|ui| {
                ui.global::<Global>().invoke_tab("library".into());
                let (x, y) = line(ui, 3);
                ui.global::<Global>().invoke_menu_of(3, x, y);
                ui.global::<Global>().invoke_pick("Details".into());
            }),
        ),
        (
            "editing",
            act(|ui| {
                ui.global::<Global>().set_details(false);
                ui.global::<Global>().invoke_do("edit".into());
            }),
        ),
        ("listening", act(|ui| edit(ui, "preset:Listening"))),
        (
            "facts",
            act(|ui| {
                edit(ui, "preset:Album list");
                ui.global::<Global>().invoke_choose(1);
                edit(ui, "right");
                choose(ui, "art");
                edit(ui, "kind:properties");
                edit(ui, "down");
                choose(ui, "art");
                edit(ui, "kind:next");
                ui.global::<Global>().invoke_do("edit".into());
            }),
        ),
        ("minimal", act(|ui| edit(ui, "preset:Minimal"))),
        ("settings", act(|ui| ui.global::<Nav>().invoke_show_settings(true))),
        (
            "end",
            act(|ui| {
                ui.global::<Nav>().invoke_show_settings(false);
                edit(ui, "preset:Studio");
                ui.global::<Global>().invoke_do("dark".into());
            }),
        ),
    ];
    let (weak, n) = (ui.as_weak(), Cell::new(0usize));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(900), move || {
        let Some(ui) = weak.upgrade() else { return };
        let i = n.replace(n.get() + 1);
        if i < 2 {
            return;
        }
        let i = i - 2;
        // Each step is photographed just before the next.
        if i > 0 {
            let (name, _) = &steps[(i - 1) % steps.len()];
            if *name != "end" {
                save(&ui, &dir.join(format!("{}-{name}.png", if i <= steps.len() { "first" } else { "second" })));
            }
        }
        if i >= steps.len() * 2 {
            let _ = slint::quit_event_loop();
            return;
        }
        (steps[i % steps.len()].1)(&ui);
    });
    timer
}

/// Scroll the table by the wheel, sixty times a second, and measure the turns of the window.
fn pace(ui: &AppWindow) -> Vec<slint::Timer> {
    const PHASES: [(&str, i32, u64); 4] = [("rest", 0, 3000), ("wheel", -120, 5000), ("fast", -1200, 5000), ("back", 1200, 3000)];
    let gaps = Rc::new(RefCell::new((Instant::now(), Vec::<f32>::new())));
    let probe = slint::Timer::default();
    probe.start(slint::TimerMode::Repeated, Duration::from_millis(1), {
        let gaps = gaps.clone();
        move || {
            let mut g = gaps.borrow_mut();
            let gap = g.0.elapsed().as_secs_f32() * 1000.;
            g.0 = Instant::now();
            g.1.push(gap);
        }
    });
    let weak = ui.as_weak();
    let state = Cell::new((0usize, None::<Instant>, 0u32));
    let driver = slint::Timer::default();
    driver.start(slint::TimerMode::Repeated, Duration::from_millis(4), move || {
        let Some(ui) = weak.upgrade() else { return };
        let (phase, since, done) = state.get();
        let Some(since) = since else {
            // The list has to be there first.
            if ui.global::<Global>().get_tall() > 0 && BEGAN.get().is_some_and(|b| b.elapsed() > Duration::from_secs(6)) {
                gaps.borrow_mut().1.clear();
                state.set((0, Some(Instant::now()), 0));
            }
            return;
        };
        let (name, by, long) = PHASES[phase];
        if since.elapsed() >= Duration::from_millis(long) {
            let mut all = std::mem::take(&mut gaps.borrow_mut().1);
            all.retain(|g| *g > 2.5);
            all.sort_by(f32::total_cmp);
            let q = |q: f32| all.get(((all.len() as f32 * q) as usize).min(all.len().saturating_sub(1))).copied().unwrap_or(0.);
            println!("columns {name:>5}: {} frames for {done} steps, p50 {:.1} ms, p95 {:.1} ms, worst {:.1} ms, scrolled to {}", all.len(), q(0.5), q(0.95), q(1.), ui.global::<Global>().get_scroll());
            if phase + 1 == PHASES.len() {
                let (used, taken) = rillune_core::memory::heap();
                println!("columns heap {:.1} of {:.1} MB", used as f64 / 1048576., taken as f64 / 1048576.);
                if asked("RILLUNE_COLUMNS_PACE").is_some_and(|v| v == "stay") {
                    state.set((PHASES.len() - 1, Some(Instant::now() + Duration::from_secs(86_400)), 0));
                } else {
                    let _ = slint::quit_event_loop();
                }
                return;
            }
            state.set((phase + 1, Some(Instant::now()), 0));
            return;
        }
        if by != 0 && since.elapsed() >= Duration::from_millis(16 * u64::from(done)) {
            let (x, y) = {
                let (x, y, w, h) = panel(&ui, "playlist");
                (x + w * 0.5, y + h * 0.5)
            };
            move_to(&ui, x, y);
            event(&ui, E::PointerScrolled { position: at(x, y), delta_x: 0., delta_y: by as f32 });
            state.set((phase, Some(since), done + 1));
        }
    });
    vec![probe, driver]
}

/// Use the window as a listener does, and say what went wrong.
fn check(ui: &AppWindow) -> slint::Timer {
    /// What is chosen, by place in the list, and where the cursor is.
    fn chosen() -> (Vec<usize>, Option<usize>) {
        let mut out = (Vec::new(), None);
        with(|_, app| {
            let c = &app.columns;
            out = (c.chosen.songs(&c.built).into_iter().filter_map(|i| c.built.place_of(i)).collect(), c.chosen.cursor.and_then(|i| c.built.place_of(i)));
        });
        out
    }
    fn width(key: &str) -> f32 {
        let mut w = 0.;
        with(|_, app| w = app.columns.layout.columns.iter().find(|c| c.key == key).map_or(0., |c| c.width));
        w
    }
    /// The first letters of the artist in a song's line.
    fn named(ui: &AppWindow, place: usize) -> (f32, f32) {
        let mut left = 0.;
        with(|_, app| left = app.columns.layout.columns.iter().filter(|c| c.shown).take_while(|c| c.key != "artist").map(|c| c.width).sum());
        (panel(ui, "playlist").0 + left + 14., line(ui, place).1)
    }
    fn order() -> Vec<String> {
        let mut out = Vec::new();
        with(|_, app| out = app.columns.layout.columns.iter().map(|c| c.key.clone()).collect());
        out
    }
    fn tree() -> String {
        let mut out = String::new();
        with(|_, app| out = serde_json::to_string(&app.columns.layout.tree).unwrap_or_default());
        out
    }
    fn listed() -> usize {
        let mut n = 0;
        with(|_, app| n = app.columns.built.order.len());
        n
    }
    fn playing() -> (Option<usize>, usize) {
        let mut out = (None, 0);
        with(|_, app| {
            let q = &app.engine.state().queue;
            out = (q.current, q.tracks.len());
        });
        out
    }
    type Test = Box<dyn Fn(&AppWindow) -> Result<(), String>>;
    fn same<T: PartialEq + std::fmt::Debug>(got: T, want: T) -> Result<(), String> {
        if got == want { Ok(()) } else { Err(format!("{got:?} instead of {want:?}")) }
    }
    let kept = Rc::new(RefCell::new((0f32, Vec::<String>::new(), String::new(), 0usize)));
    let k = || kept.clone();
    // What is done, and what is so a moment later.
    let steps: Vec<(&str, Act, Test)> = vec![
        ("a click with Ctrl chooses and does not play", act(|ui| { let (x, y) = line(ui, 2); held(ui, Key::Control, || click(ui, x, y)); }), Box::new(|_| same(chosen(), (vec![2], Some(2))))),
        ("Shift chooses to there", act(|ui| { let (x, y) = line(ui, 5); held(ui, Key::Shift, || click(ui, x, y)); }), Box::new(|_| same(chosen(), (vec![2, 3, 4, 5], Some(5))))),
        ("Ctrl lets one go", act(|ui| { let (x, y) = line(ui, 3); held(ui, Key::Control, || click(ui, x, y)); }), Box::new(|_| same(chosen(), (vec![2, 4, 5], Some(3))))),
        ("a click chooses one and plays the list from it", act(|ui| { let (x, y) = line(ui, 1); click(ui, x, y); }), Box::new(|_| { same(chosen(), (vec![1], Some(1)))?; let (at, of) = playing(); if at.is_some() && of >= listed().min(300) { Ok(()) } else { Err(format!("{at:?} of {of}")) } })),
        ("the arrow moves down", act(|ui| key(ui, Key::DownArrow)), Box::new(|_| same(chosen(), (vec![2], Some(2))))),
        ("Shift and the arrow choose more", act(|ui| held(ui, Key::Shift, || { key(ui, Key::DownArrow); key(ui, Key::DownArrow); })), Box::new(|_| same(chosen(), (vec![2, 3, 4], Some(4))))),
        ("End goes to the last and shows it", act(|ui| key(ui, Key::End)), Box::new(|ui| { let n = listed(); same(chosen().1, Some(n - 1))?; let (_, y) = line(ui, n - 1); let (_, top, _, h) = panel(ui, "playlist"); if y > top && y < top + h { Ok(()) } else { Err(format!("it is at {y}")) } })),
        ("Page Up goes twenty back", act(|ui| key(ui, Key::PageUp)), Box::new(|_| same(chosen().1, Some(listed() - 21)))),
        ("Home goes to the first, under its record", act(|ui| key(ui, Key::Home)), Box::new(|ui| { same(chosen().1, Some(0))?; same(ui.global::<Global>().get_scroll(), 0) })),
        ("Ctrl and A choose all", act(|ui| held(ui, Key::Control, || key(ui, "a"))), Box::new(|_| same(chosen().0.len(), listed()))),
        ("the wheel scrolls", act(|ui| { let (x, y, w, h) = panel(ui, "playlist"); move_to(ui, x + w / 2., y + h / 2.); event(ui, E::PointerScrolled { position: at(x + w / 2., y + h / 2.), delta_x: 0., delta_y: -240. }); }), Box::new(|ui| same(ui.global::<Global>().get_scroll(), 240))),
        ("the menu of a song opens where it was pressed", act(|ui| { ui.global::<Global>().invoke_scroll_to(0); let (x, y) = line(ui, 3); press(ui, x, y, Button::Right); release(ui, x, y, Button::Right); }), Box::new(|ui| { same(ui.global::<Global>().get_menu_shown(), true)?; same(ui.global::<Global>().get_menu().row_data(0).map(|e| e.label.to_string()), Some("Play next".into())) })),
        ("a click on an item does it and closes the menu", act(|ui| { let g = ui.global::<Global>(); click(ui, g.get_menu_x() + 60., g.get_menu_y() + 5. + 13.); }), Box::new(|ui| same(ui.global::<Global>().get_menu_shown(), false))),
        ("the arrows and Enter do an item of a menu", act(|ui| { let (x, y) = line(ui, 3); press(ui, x, y, Button::Right); release(ui, x, y, Button::Right); }), Box::new(|ui| {
            // The last of them: the facts of the song.
            key(ui, Key::UpArrow);
            key(ui, Key::Return);
            let g = ui.global::<Global>();
            same((g.get_menu_shown(), g.get_details()), (false, true))?;
            g.set_details(false);
            Ok(())
        })),
        ("Esc closes a menu", act(|ui| { let (x, y) = line(ui, 3); press(ui, x, y, Button::Right); release(ui, x, y, Button::Right); }), Box::new(|ui| { key(ui, Key::Escape); same(ui.global::<Global>().get_menu_shown(), false) })),
        ("the edge of a heading is pulled", { let k = k(); act(move |ui| { k.borrow_mut().0 = width("title"); let (x, y, ..) = panel(ui, "playlist"); let edge = x + width("index") + width("title") - 3.; drag(ui, (edge, y + 12.), (edge + 40., y + 12.)); }) }, { let k = k(); Box::new(move |_| same(width("title"), k.borrow().0 + 40.)) }),
        ("a heading is carried to another place", { let k = k(); act(move |ui| { k.borrow_mut().1 = order(); let (x, y, ..) = panel(ui, "playlist"); let artist = x + width("index") + width("title") + 30.; drag(ui, (artist, y + 12.), (x + width("index") + 60., y + 12.)); }) }, { let k = k(); Box::new(move |ui| { let mut want = k.borrow().1.clone(); want.swap(1, 2); same(order(), want)?; same(ui.global::<Global>().get_held().to_string(), String::new()) }) }),
        ("a click on a heading sorts", act(|ui| { let (x, y, ..) = panel(ui, "playlist"); click(ui, x + width("index") + 40., y + 12.); }), Box::new(|ui| { let mut sort = (String::new(), false); with(|_, app| sort = (app.columns.layout.sort.clone(), app.columns.layout.descending)); same(sort, ("artist".into(), false))?; same(chosen().0.len(), 0)?; same(ui.global::<Global>().get_heads().row_data(1).map(|h| h.order), Some(1)) })),
        ("a click in the tree narrows the list", { let k = k(); act(move |ui| { k.borrow_mut().3 = listed(); let (x, y, ..) = panel(ui, "tree"); click(ui, x + 80., y + 72. + 22. + 11.); }) }, { let k = k(); Box::new(move |_| if listed() < k.borrow().3 && listed() > 0 { Ok(()) } else { Err(format!("{} of {}", listed(), k.borrow().3)) }) }),
        ("its arrow opens it", act(|ui| { let (x, y, ..) = panel(ui, "tree"); click(ui, x + 6. + 6. + 7., y + 72. + 22. + 11.); }), Box::new(|ui| same(ui.global::<Global>().get_facets().row_data(1).map(|f| f.twist), Some(2)))),
        ("All shows everything", act(|ui| { let (x, y, ..) = panel(ui, "tree"); click(ui, x + 80., y + 72. + 11.); }), { let k = k(); Box::new(move |_| same(listed(), k.borrow().3)) }),
        ("a press on an artist's name narrows the list to them, and neither plays nor chooses", { let k = k(); act(move |ui| { k.borrow_mut().2 = playing().0.map_or(String::new(), |i| i.to_string()); let (x, y) = named(ui, 0); click(ui, x, y); }) }, { let k = k(); Box::new(move |ui| { same(playing().0.map_or(String::new(), |i| i.to_string()), k.borrow().2.clone())?; same(chosen().0.len(), 0)?; same(ui.global::<Nav>().get_page(), Page::Library)?; if listed() < k.borrow().3 && listed() > 0 { Ok(()) } else { Err(format!("{} of {}", listed(), k.borrow().3)) } }) }),
        ("the menu of a song opens over the name too", act(|ui| { let (x, y) = named(ui, 1); press(ui, x, y, Button::Right); release(ui, x, y, Button::Right); }), Box::new(|ui| { same(ui.global::<Global>().get_menu_shown(), true)?; key(ui, Key::Escape); same(ui.global::<Global>().get_menu_shown(), false) })),
        ("and All shows everything again", act(|ui| { let (x, y, ..) = panel(ui, "tree"); click(ui, x + 80., y + 72. + 11.); }), { let k = k(); Box::new(move |_| same(listed(), k.borrow().3)) }),
        ("typing in the filter narrows the tree and nothing else", act(|ui| { let (x, y, ..) = panel(ui, "tree"); click(ui, x + 60., y + 50.); for c in ["z", "z", "z"] { key(ui, c); } }), { let k = k(); Box::new(move |ui| { same(ui.global::<Global>().get_filter().to_string(), "zzz".into())?; same(ui.global::<Global>().get_facets_tall(), 22)?; same(listed(), k.borrow().3) }) }),
        ("Esc gives the keys back to the table", act(|ui| { ui.global::<Global>().set_filter(Default::default()); ui.global::<Global>().invoke_filtered(Default::default()); key(ui, Key::Escape); }), Box::new(|ui| { key(ui, Key::DownArrow); same(chosen().1, Some(0)) })),
        ("the bar between two panels is pulled", { let k = k(); act(move |ui| { k.borrow_mut().0 = panel(ui, "tree").2; let (x, y, w, h) = panel(ui, "tree"); drag(ui, (x + w + 2., y + h / 2.), (x + w + 62., y + h / 2.)); }) }, { let k = k(); Box::new(move |ui| { let by = panel(ui, "tree").2 - k.borrow().0; if (by - 60.).abs() <= 4. { Ok(()) } else { Err(format!("by {by}")) } }) }),
        ("a panel is carried onto another", { let k = k(); act(move |ui| { k.borrow_mut().2 = tree(); ui.global::<Global>().invoke_do("edit".into()); let (a, b) = (panel(ui, "tree"), panel(ui, "playlist")); drag(ui, (a.0 + 40., a.1 + 200.), (b.0 + 60., b.1 + 200.)); }) }, Box::new(|ui| if panel(ui, "tree").0 > panel(ui, "playlist").0 { Ok(()) } else { Err("they stand where they stood".into()) })),
        ("Undo puts them back", act(|ui| edit(ui, "undo")), { let k = k(); Box::new(move |_| same(tree(), k.borrow().2.clone())) }),
        ("a panel is split, given another kind and taken away", act(|ui| { ui.global::<Global>().invoke_choose(0); edit(ui, "down"); }), Box::new(|ui| {
            let at = |kind: &str| ui.global::<Global>().get_panels().iter().position(|p| p.kind == kind).map_or(-1, |i| i as i32);
            same(at("properties") >= 0, true)?;
            same(ui.global::<Global>().get_panels().iter().find(|p| p.chosen).map(|p| p.kind.to_string()), Some("properties".into()))?;
            edit(ui, "kind:next");
            same((at("properties"), at("next") >= 0), (-1, true))?;
            edit(ui, "remove");
            same(at("next"), -1)
        })),
        ("a layout that is none is not taken", act(|ui| ui.global::<Global>().invoke_paste("nonsense".into())), Box::new(|ui| same(ui.global::<Nav>().get_toast().to_string(), "What was copied is not a layout.".into()))),
        ("Esc ends editing", act(|ui| key(ui, Key::Escape)), Box::new(|ui| same(ui.global::<Global>().get_editing(), false))),
        ("Ctrl and F go to the search, which lists what is found", act(|ui| { held(ui, Key::Control, || key(ui, "f")); }), Box::new(|ui| { key(ui, "a"); same(ui.global::<Lists>().get_query().to_string(), "a".into())?; same(ui.global::<Nav>().get_page(), Page::Search) })),
        ("the search has a tab and songs", act(|ui| key(ui, Key::Escape)), Box::new(|ui| { let tabs: Vec<String> = ui.global::<Global>().get_tabs().iter().filter(|t| t.on).map(|t| t.label.to_string()).collect(); same(tabs, vec!["Search".into()])?; if listed() > 0 { Ok(()) } else { Err("nothing listed".into()) } })),
        ("a new playlist is named and opened", act(|ui| { ui.global::<Global>().set_naming(true); }), Box::new(|ui| { key(ui, "Q"); key(ui, Key::Return); let on = ui.global::<Global>().get_tabs().iter().find(|t| t.on).map(|t| t.label.to_string()); same(on, Some("Q".into())) })),
        ("a right click on its tab offers to name it anew", act(|ui| {
            let g = ui.global::<Global>();
            let key = g.get_tabs().iter().find(|t| t.on).map(|t| t.key).unwrap_or_default();
            g.invoke_tab_menu(key, 200., 50.);
        }), Box::new(|ui| {
            let g = ui.global::<Global>();
            same(g.get_menu_shown(), true)?;
            g.invoke_pick("tab:rename".into());
            same((g.get_menu_shown(), g.get_naming(), g.get_name_was().to_string()), (false, true, "Q".into()))
        })),
        ("the new name is on the tab", act(|ui| { key(ui, "R"); key(ui, Key::Return); }), Box::new(|ui| { let g = ui.global::<Global>(); same(g.get_naming(), false)?; let on = g.get_tabs().iter().find(|t| t.on).map(|t| t.label.to_string()); same(on, Some("R".into())) })),
        ("a deleted playlist takes its tab along, and Undo brings it back", act(|ui| {
            let g = ui.global::<Global>();
            let key = g.get_tabs().iter().find(|t| t.on).map(|t| t.key).unwrap_or_default();
            g.invoke_tab_menu(key, 200., 50.);
            g.invoke_pick("tab:delete".into());
        }), Box::new(|ui| {
            let there = || ui.global::<Global>().get_tabs().iter().any(|t| t.label == "R");
            same(there(), false)?;
            same(ui.global::<Nav>().get_toast_action().to_string(), "Undo".into())?;
            ui.global::<Nav>().invoke_toast_do();
            same(there(), true)
        })),
        ("the downloads have a tab", act(|ui| ui.global::<Global>().invoke_tab("downloads".into())), Box::new(|ui| { let tabs: Vec<String> = ui.global::<Global>().get_tabs().iter().filter(|t| t.on).map(|t| t.label.to_string()).collect(); same(tabs, vec!["Downloads".into()])?; if listed() > 0 || !ui.global::<Global>().get_empty().is_empty() { Ok(()) } else { Err("it says nothing".into()) } })),
        ("the queue lists what plays", act(|ui| ui.global::<Global>().invoke_tab("queue".into())), Box::new(|_| same(listed(), playing().1))),
        ("Automix is turned on in the headings' menu, and off by the word in the toolbar", act(|ui| ui.global::<Global>().invoke_pick("automix".into())), Box::new(|ui| {
            let on = || { let mut on = false; with(|_, app| on = app.settings.automix); on };
            let ticked = ui.global::<Global>().get_menu().iter().any(|e| e.label == "Automix" && e.checked);
            ui.global::<Global>().set_menu_shown(false);
            same((on(), ui.global::<crate::Mixing>().get_on(), ticked), (true, true, true))?;
            // It stands after the first six buttons, and on a Mac after its three lights.
            click(ui, if ui.global::<Nav>().get_apple() { 291. } else { 217. }, 20.);
            same((on(), ui.global::<crate::Mixing>().get_on()), (false, false))
        })),
        ("the mini player comes from here and goes back", act(|ui| key(ui, "p")), Box::new(|ui| {
            same(ui.global::<Nav>().get_mini(), true)?;
            key(ui, Key::Escape);
            same(ui.global::<Nav>().get_mini(), false)
        })),
        ("full lyrics open and come back", act(|ui| key(ui, "f")), Box::new(|ui| { same(ui.global::<Nav>().get_page(), Page::Lyrics)?; key(ui, Key::Escape); same(ui.global::<Nav>().get_page(), Page::Queue) })),
        ("light and dark change in place", act(|ui| { ui.global::<Global>().invoke_do("dark".into()); }), Box::new(|ui| { let dark = ui.global::<Global>().get_dark(); ui.global::<Global>().invoke_do("dark".into()); same(ui.global::<Global>().get_dark(), !dark) })),
        ("the Rillune design comes in the same window", act(|ui| ui.global::<crate::Prefs>().invoke_set("design".into(), "Rillune".into())), Box::new(|ui| { same(ui.global::<Global>().get_on(), false)?; same(ui.global::<Nav>().get_page(), Page::Home) })),
        ("and Columns comes back as it was", act(|ui| ui.global::<crate::Prefs>().invoke_set("design".into(), "Columns".into())), Box::new(|ui| { same(ui.global::<Global>().get_on(), true)?; if listed() > 0 && panel(ui, "playlist").2 > 0. { Ok(()) } else { Err("empty".into()) } })),
    ];
    let (weak, turn, wrong) = (ui.as_weak(), Cell::new(0usize), Cell::new(0));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(300), move || {
        let Some(ui) = weak.upgrade() else { return };
        let i = turn.replace(turn.get() + 1);
        if i < 8 {
            return;
        }
        let (step, second) = ((i - 8) / 2, (i - 8) % 2 == 1);
        let Some((name, act, test)) = steps.get(step) else {
            println!("columns check: {} steps, {} wrong", steps.len(), wrong.get());
            let _ = slint::quit_event_loop();
            return;
        };
        if !second {
            return act(&ui);
        }
        match test(&ui) {
            Ok(()) => println!("ok     {name}"),
            Err(e) => {
                wrong.set(wrong.get() + 1);
                println!("WRONG  {name}: {e}");
            }
        }
    });
    timer
}
