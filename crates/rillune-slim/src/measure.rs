//! What the window costs, measured from inside. `RILLUNE_SLIM_MEASURE=<parts>` does things
//! in the window for a few seconds each, says what they cost, and closes it:
//! `RILLUNE_SLIM_MEASURE=frames` (scrolling, pages, words, layers, another size), `idle` (at
//! rest, playing, put away), `decks`, `memory`, or some by name, with commas between them. With
//! `light` among them the window is light.
//!
//! The time is the window thread's own, so what else the computer does hardly counts: with
//! `RILLUNE_SLIM_PACE` a frame that had to wait for another program looked slow.

use crate::{AppWindow, Decks, Lists, Menu, Nav, Page, Player, Prefs, Sleep, Sound};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent as E};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

thread_local! {
    /// Whether anything is counted, the frames so far, when the one being painted began, and
    /// what each took.
    static ON: Cell<bool> = const { Cell::new(false) };
    static FRAMES: Cell<u32> = const { Cell::new(0) };
    /// How often the window was found out of sight while a phase was measured.
    static HIDDEN: Cell<u32> = const { Cell::new(0) };
    static BEGAN: Cell<Option<u64>> = const { Cell::new(None) };
    static TOOK: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    /// What had been spent when the loop last came round, and the most between two such times:
    /// so long the window answered nobody.
    static ROUND: Cell<u64> = const { Cell::new(0) };
    static LONGEST: Cell<u64> = const { Cell::new(0) };
    /// When a letter was last typed into the search, and how long the library's answers took.
    static TYPED: Cell<Option<Instant>> = const { Cell::new(None) };
    static ANSWERS: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// What the library has for the words typed last is in the page.
pub(crate) fn answered() {
    if let Some(at) = TYPED.take() {
        ANSWERS.with(|a| a.borrow_mut().push(at.elapsed().as_secs_f32() * 1000.));
    }
}

/// The loop has come round.
fn round() {
    let now = spent().0;
    LONGEST.set(LONGEST.get().max(now - ROUND.replace(now)));
    ended();
}

/// The window is about to be painted.
pub(crate) fn painting() {
    if ON.get() {
        ended();
        FRAMES.set(FRAMES.get() + 1);
        BEGAN.set(Some(spent().0));
    }
}
/// The loop has come round since: whatever was being painted is done.
fn ended() {
    if let Some(from) = BEGAN.take() {
        TOOK.with(|t| t.borrow_mut().push(spent().0 - from));
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn GetCurrentProcess() -> *mut c_void;
        fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
        fn QueryProcessCycleTime(process: *mut c_void, cycles: *mut u64) -> i32;
        fn GetProcessTimes(process: *mut c_void, made: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn GetSystemTimePreciseAsFileTime(now: *mut u64);
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut Counters, size: u32) -> i32;
    }
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak: usize,
        working: usize,
        pools: [usize; 4],
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    /// The processor's cycles this thread and this process have had.
    pub fn spent() -> (u64, u64) {
        let (mut thread, mut process) = (0, 0);
        // SAFETY: the handles stand for the caller itself, and each call writes one number.
        unsafe {
            QueryThreadCycleTime(GetCurrentThread(), &mut thread);
            QueryProcessCycleTime(GetCurrentProcess(), &mut process);
        }
        (thread, process)
    }
    /// Milliseconds since this program was started.
    pub fn age() -> f32 {
        let (mut made, mut ended, mut kernel, mut user, mut now) = (0, 0, 0, 0, 0);
        // SAFETY: every pointer is to a number of this function, as large as a FILETIME.
        unsafe {
            GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user);
            GetSystemTimePreciseAsFileTime(&mut now);
        }
        now.saturating_sub(made) as f32 / 10_000.
    }
    /// What the program has for itself, and what of it is in memory, in bytes.
    pub fn memory() -> (usize, usize) {
        let mut c = Counters { size: size_of::<Counters>() as u32, ..Counters::default() };
        // SAFETY: it writes no more than the size it is told.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size_of::<Counters>() as u32) };
        (c.private, c.working)
    }
}
#[cfg(target_os = "linux")]
mod system {
    #[repr(C)]
    #[derive(Default)]
    struct Time {
        seconds: std::ffi::c_long,
        nanos: std::ffi::c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(which: i32, to: *mut Time) -> i32;
    }
    const PROCESS: i32 = 2;
    const THREAD: i32 = 3;
    const SINCE_BOOT: i32 = 7;
    fn clock(which: i32) -> u64 {
        let mut t = Time::default();
        // SAFETY: it writes one timespec.
        unsafe { clock_gettime(which, &mut t) };
        t.seconds as u64 * 1_000_000_000 + t.nanos as u64
    }
    /// The nanoseconds of a processor this thread and this process have had.
    pub fn spent() -> (u64, u64) {
        (clock(THREAD), clock(PROCESS))
    }
    /// Milliseconds since this program was started, to the hundredth of a second the system keeps.
    pub fn age() -> f32 {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        // After the name, which may have anything in it, the start is the twentieth.
        let made = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(19)?.parse::<u64>().ok()).unwrap_or(0);
        (clock(SINCE_BOOT) / 1_000_000).saturating_sub(made * 10) as f32
    }
    /// What the program has for itself, and what of it is in memory, in bytes.
    pub fn memory() -> (usize, usize) {
        let all = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
        let of = |name: &str| all.lines().find_map(|l| l.strip_prefix(name)?.trim().strip_suffix(" kB")?.parse::<usize>().ok()).unwrap_or(0) * 1024;
        (of("Private_Dirty:"), of("Rss:"))
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    use std::{sync::LazyLock, time::Instant};
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    pub fn spent() -> (u64, u64) {
        let ns = START.elapsed().as_nanos() as u64;
        (ns, ns)
    }
    pub fn age() -> f32 {
        START.elapsed().as_secs_f32() * 1000.
    }
    pub fn memory() -> (usize, usize) {
        (0, 0)
    }
}
use system::spent;

/// How many cycles a millisecond has: the most of a few short spins, since a spin that was
/// interrupted counts too few.
fn cycles() -> f64 {
    (0..12)
        .map(|_| {
            let (from, at) = (spent().0, Instant::now());
            while at.elapsed() < Duration::from_millis(3) {}
            (spent().0 - from) as f64 / (at.elapsed().as_secs_f64() * 1000.)
        })
        .fold(1., f64::max)
}

/// How far the start has come.
pub(crate) fn mark(what: &str) {
    if std::env::var_os("RILLUNE_SLIM_MEASURE").is_some() {
        println!("start  {:>5.0} ms {what}", system::age());
    }
}

type Act = Box<dyn Fn(&AppWindow, u32)>;
struct Phase {
    name: &'static str,
    /// Milliseconds between its steps, and how many there are.
    every: u64,
    steps: u32,
    act: Act,
    /// Nothing is done in it but wait, and nothing of this file's runs.
    still: bool,
}

fn wheel(ui: &AppWindow, across: f32, n: u32) {
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    let at = LogicalPosition::new(size.width * across, size.height * 0.6);
    let _ = ui.window().dispatch_event_with_result(E::PointerMoved { position: at });
    let down = n / 40 % 2 == 0;
    let _ = ui.window().dispatch_event_with_result(E::PointerScrolled { position: at, delta_x: 0., delta_y: if down { -60. } else { 60. } });
}
fn app(then: impl FnOnce(&mut crate::App)) {
    let app = crate::WEAR.with(|w| w.borrow().as_ref().and_then(std::rc::Weak::upgrade));
    if let Some(app) = app {
        then(&mut app.borrow_mut());
    }
}
fn play(on: bool) {
    app(|a| drop(a.engine.send(if on { rillune_core::audio::Command::Play } else { rillune_core::audio::Command::Pause })));
}

fn phases() -> Vec<Phase> {
    let scroll = |name, begin: fn(&AppWindow)| Phase {
        name,
        every: 24,
        steps: 161,
        act: Box::new(move |ui, n| if n == 0 { begin(ui) } else { wheel(ui, 0.45, n - 1) }),
        still: false,
    };
    let layer = |name, turn: fn(&AppWindow, bool)| Phase { name, every: 350, steps: 12, act: Box::new(move |ui, n| turn(ui, n % 2 == 0)), still: false };
    let still = |name, seconds: u32, begin: fn(&AppWindow)| Phase { name, every: 1000, steps: seconds, act: Box::new(move |ui, n| if n == 0 { begin(ui) }), still: true };
    let to = |ui: &AppWindow, page| ui.global::<Nav>().invoke_navigate(page);
    vec![
        scroll("home", |ui| ui.global::<Nav>().invoke_navigate(Page::Home)),
        scroll("list", |ui| ui.global::<Nav>().invoke_open("playlist".into(), "1".into())),
        scroll("songs", |ui| {
            ui.global::<Nav>().invoke_navigate(Page::Library);
            ui.global::<Lists>().invoke_set_library_tab(0);
        }),
        scroll("grid", |ui| {
            ui.global::<Nav>().invoke_navigate(Page::Library);
            ui.global::<Lists>().invoke_set_library_tab(1);
        }),
        scroll("search", |ui| {
            let lists = ui.global::<Lists>();
            lists.set_query("the".into());
            lists.invoke_search("the".into());
            ui.global::<Nav>().invoke_navigate(Page::Search);
            // As much as a service would find.
            app(|a| {
                let found = a.store.page("", "", "Title", 0, 60).unwrap_or_default();
                a.found_online.set(found[..found.len().min(40)].to_vec());
                a.found_cloud.set(found.into_iter().skip(40).collect());
            });
        }),
        // Letter by letter: what there is much of, what has accents, and what there is none of.
        Phase {
            name: "typing",
            every: 150,
            steps: 41,
            act: Box::new(|ui, n| {
                const WORDS: [&str; 5] = ["amber an", "the elec", "qxzjvkpw", "\u{e1}mb\u{e9}r \u{f6}", "zzyzx ro"];
                if n == 0 {
                    ui.global::<Nav>().invoke_navigate(Page::Search);
                    return;
                }
                let (word, letters) = (WORDS[(n - 1) as usize / 8 % 5], (n as usize - 1) % 8 + 1);
                let typed: String = word.chars().take(letters).collect();
                ui.global::<Lists>().set_query(typed.as_str().into());
                TYPED.set(Some(Instant::now()));
                ui.global::<Lists>().invoke_search(typed.into());
            }),
            still: false,
        },
        scroll("artist", |ui| {
            let mut name = None;
            app(|a| name = a.store.groups("Artist", 0, 1).ok().and_then(|g| g.into_iter().next()));
            if let Some((name, _)) = name {
                ui.global::<Nav>().invoke_open("artist".into(), name.into());
            }
        }),
        scroll("queue", |ui| ui.global::<Nav>().invoke_navigate(Page::Queue)),
        Phase {
            name: "words",
            every: 600,
            steps: 8,
            act: Box::new(move |ui, n| if n == 0 { to(ui, Page::Lyrics) } else { ui.global::<Player>().set_line(n as i32) }),
            still: false,
        },
        Phase {
            name: "panel",
            every: 600,
            steps: 8,
            act: Box::new(move |ui, n| if n == 0 { to(ui, Page::Home) } else { ui.global::<Player>().set_line(8 + n as i32) }),
            still: false,
        },
        Phase {
            name: "pages",
            every: 300,
            steps: 16,
            act: Box::new(move |ui, n| to(ui, [Page::Library, Page::Liked, Page::Recent, Page::Stats, Page::Queue, Page::Search, Page::Lyrics, Page::Home][n as usize % 8])),
            still: false,
        },
        Phase {
            name: "next",
            every: 1200,
            steps: 8,
            act: Box::new(|ui, n| match n {
                0 => {
                    ui.global::<Nav>().invoke_navigate(Page::Home);
                    play(true);
                }
                7 => play(false),
                _ => ui.global::<Player>().invoke_next(),
            }),
            still: false,
        },
        layer("settings", |ui, on| ui.global::<Nav>().invoke_show_settings(on)),
        layer("sound", |ui, on| ui.global::<Sound>().set_shown(on)),
        layer("sleep", |ui, on| ui.global::<Sleep>().set_shown(on)),
        layer("menu", |ui, on| {
            if on {
                ui.global::<Menu>().set_x(700.);
                ui.global::<Menu>().set_y(300.);
                ui.global::<Lists>().invoke_menu("jump-back".into(), 0);
                ui.global::<Lists>().invoke_menu("up-next".into(), 0);
            } else {
                ui.global::<Menu>().set_shown(false);
            }
        }),
        Phase {
            name: "resize",
            every: 60,
            steps: 40,
            act: Box::new(|ui, n| {
                thread_local!(static WAS: Cell<Option<slint::PhysicalSize>> = const { Cell::new(None) });
                let was = WAS.get().unwrap_or(ui.window().size());
                WAS.set(Some(was));
                let less = [0, 40, 80, 120, 80, 40][n as usize % 6] * u32::from(n < 39);
                ui.window().set_size(slint::PhysicalSize::new(was.width - less, was.height - less / 2));
            }),
            still: false,
        },
        still("rest", 8, |ui| {
            play(false);
            ui.global::<Nav>().invoke_navigate(Page::Home);
        }),
        still("play-home", 10, |ui| {
            play(true);
            ui.global::<Nav>().invoke_navigate(Page::Home);
        }),
        still("play-list", 10, |ui| ui.global::<Nav>().invoke_open("playlist".into(), "1".into())),
        still("play-shut", 10, |ui| {
            if ui.global::<Nav>().get_panel_shown() {
                ui.global::<Nav>().invoke_turn_panel();
            }
        }),
        still("play-words", 10, |ui| {
            if !ui.global::<Nav>().get_panel_shown() {
                ui.global::<Nav>().invoke_turn_panel();
            }
            ui.global::<Nav>().invoke_navigate(Page::Lyrics);
        }),
        still("away-words", 10, |ui| ui.window().set_minimized(true)),
        still("away-home", 10, |ui| ui.global::<Nav>().invoke_navigate(Page::Home)),
        still("away-rest", 8, |_| play(false)),
        still("back", 2, |ui| ui.window().set_minimized(false)),
        // The two decks, with the first two songs of the playlist numbered 6; and before them the
        // first of these as it plays otherwise, in its list and with its words.
        still("song-list", 10, |ui| {
            ui.global::<Nav>().invoke_open("playlist".into(), "6".into());
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(600), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Lists>().invoke_play("songs".into(), 0);
                }
            });
        }),
        still("song-words", 10, |ui| ui.global::<Nav>().invoke_navigate(Page::Lyrics)),
        still("decks-rest", 8, |ui| {
            play(false);
            ui.global::<Nav>().invoke_open("playlist".into(), "6".into());
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(600), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Decks>().invoke_both("songs".into(), 0);
                }
            });
        }),
        still("decks-one", 10, |ui| ui.global::<Decks>().invoke_play(0)),
        still("decks-two", 10, |ui| ui.global::<Decks>().invoke_play(1)),
        still("decks-away", 8, |ui| ui.window().set_minimized(true)),
        still("decks-left", 8, |ui| {
            ui.window().set_minimized(false);
            ui.global::<Decks>().invoke_go();
        }),
    ]
}

const FRAMES_OF: [&str; 17] = ["home", "list", "songs", "grid", "search", "typing", "artist", "queue", "words", "panel", "pages", "next", "settings", "sound", "sleep", "menu", "resize"];
const DECKS: [&str; 7] = ["song-list", "song-words", "decks-rest", "decks-one", "decks-two", "decks-away", "decks-left"];
const IDLE: [&str; 9] = ["rest", "play-home", "play-list", "play-shut", "play-words", "away-words", "away-home", "away-rest", "back"];

fn remember(what: &str) {
    let (private, working) = system::memory();
    let (used, taken) = rillune_core::memory::heap();
    let mut kept = (0, 0);
    app(|a| kept = a.covers.borrow().kept());
    let mb = |n: usize| n as f32 / 1_048_576.;
    println!("memory {what:>10}: private {:5.1} MB, in memory {:5.1} MB, heap {:5.1} of {:5.1} MB, {} covers {:4.1} MB", mb(private), mb(working), mb(used), mb(taken), kept.0, mb(kept.1));
}

/// Memory at rest, after every page and a few hundred covers, and once the window has been
/// left alone.
fn memory(ui: &AppWindow) -> slint::Timer {
    let (weak, n) = (ui.as_weak(), Cell::new(0u32));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let Some(ui) = weak.upgrade() else { return };
        let i = n.get();
        n.set(i + 1);
        let (nav, lists) = (ui.global::<Nav>(), ui.global::<Lists>());
        match i {
            80 => remember("at rest"),
            // The records, page after page, each scrolled down.
            81 => {
                nav.invoke_navigate(Page::Library);
                lists.invoke_set_library_tab(1);
            }
            82..200 if i % 20 == 0 => lists.invoke_page_step(1),
            82..200 => (0..4).for_each(|_| wheel(&ui, 0.45, 0)),
            200 => nav.invoke_open("playlist".into(), "1".into()),
            201..300 => (0..6).for_each(|_| wheel(&ui, 0.45, 0)),
            300 => remember("browsed"),
            301 => nav.invoke_navigate(Page::Lyrics),
            320 => nav.invoke_navigate(Page::Home),
            340 => remember("home again"),
            // What can go goes after twenty seconds, or forty in front.
            800 => {
                remember("left alone");
                let _ = slint::quit_event_loop();
            }
            _ => {}
        }
    });
    timer
}

/// Everything asked for, one after the other.
pub(crate) fn begin(ui: &AppWindow) -> Option<Vec<Rc<slint::Timer>>> {
    let asked = std::env::var("RILLUNE_SLIM_MEASURE").ok()?;
    let asked: Vec<&str> = asked.split(',').map(str::trim).collect();
    let has = |name: &str| asked.contains(&name);
    ON.set(true);
    let dress = if has("light") { "Light" } else { "Dark" };
    ui.global::<Prefs>().invoke_set("color_mode".into(), dress.into());
    // The first picture, and the first turn of the loop with nothing left to do before it.
    mark("the window is made");
    let first = Rc::new(slint::Timer::default());
    first.start(slint::TimerMode::Repeated, Duration::from_millis(1), {
        let seen = Cell::new(0u32);
        let me = Rc::downgrade(&first);
        move || {
            if FRAMES.get() == 0 {
                return;
            }
            ended();
            mark(["the first picture", "it answers"][seen.get() as usize]);
            seen.set(seen.get() + 1);
            // Nothing of this runs on while the window is measured at rest.
            if let Some(me) = me.upgrade()
                && seen.get() > 1
            {
                me.stop();
            }
        }
    });
    if has("start") {
        slint::Timer::single_shot(Duration::from_millis(1500), || drop(slint::quit_event_loop()));
        return Some(vec![first]);
    }
    if has("memory") {
        return Some(vec![first, Rc::new(memory(ui))]);
    }
    let all: Vec<Phase> = phases().into_iter().filter(|p| has(p.name) || has("frames") && FRAMES_OF.contains(&p.name) || has("idle") && IDLE.contains(&p.name) || has("decks") && DECKS.contains(&p.name)).collect();
    let probe = slint::Timer::default();
    let per = Cell::new(1.);
    // The phase, its next step, when it began, and what had been spent by then.
    let at = Cell::new((0usize, 0u32, Instant::now(), (0u64, 0u64)));
    let weak = ui.as_weak();
    let driver = Rc::new(slint::Timer::default());
    let again = Rc::downgrade(&driver);
    // What the start leaves to do is done by then.
    slint::Timer::single_shot(Duration::from_millis(2500), {
        let driver = again.clone();
        move || {
            per.set(cycles());
            let me = again;
            let Some(driver) = driver.upgrade() else { return };
            driver.start(slint::TimerMode::Repeated, Duration::from_millis(4), move || {
                let Some(ui) = weak.upgrade() else { return };
                let (i, step, began, from) = at.get();
                let Some(phase) = all.get(i) else {
                    let _ = slint::quit_event_loop();
                    return;
                };
                let due = began + Duration::from_millis(phase.every * u64::from(step));
                if step > 0 && Instant::now() < due {
                    return;
                }
                // The first step is where it is shown; what that costs is not counted.
                let count = || {
                    FRAMES.set(0);
                    BEGAN.set(None);
                    TOOK.with(|t| t.borrow_mut().clear());
                    ROUND.set(spent().0);
                    LONGEST.set(0);
                    spent()
                };
                if step == 0 {
                    (phase.act)(&ui, 0);
                    let settle = Duration::from_millis(if phase.still { 2500 } else { 700 });
                    if phase.still {
                        probe.stop();
                    } else {
                        probe.start(slint::TimerMode::Repeated, Duration::from_millis(1), round);
                    }
                    at.set((i, 1, Instant::now() + settle, from));
                    if let Some(me) = me.upgrade() {
                        me.set_interval(Duration::from_millis(if phase.still { 500 } else { 4 }));
                    }
                    return;
                }
                if step == 1 {
                    at.set((i, 2, Instant::now() - Duration::from_millis(phase.every), count()));
                    if !phase.still {
                        (phase.act)(&ui, 1);
                    }
                    return;
                }
                if step < phase.steps {
                    at.set((i, step + 1, began, from));
                    if phase.still && crate::frame::seen(&ui) != crate::frame::Seen::Yes {
                        HIDDEN.set(HIDDEN.get() + 1);
                    }
                    if !phase.still {
                        (phase.act)(&ui, step);
                    }
                    return;
                }
                let now = spent();
                let ms = |cycles: u64| cycles as f64 / per.get();
                let (thread, process) = (ms(now.0 - from.0), ms(now.1 - from.1));
                let frames = FRAMES.get();
                let long = began.elapsed().as_secs_f64() - phase.every as f64 / 1000.;
                if phase.still {
                    println!("idle   {:>10}: {:5.1} frames/s, window thread {:6.2} ms/s, program {:6.2} ms/s, out of sight {} of {} times", phase.name, f64::from(frames) / long, thread / long, process / long, HIDDEN.take(), phase.steps - 2);
                } else {
                    let mut took = TOOK.with(|t| std::mem::take(&mut *t.borrow_mut()));
                    took.sort_unstable();
                    let q = |q: f64| took.get((took.len() as f64 * q) as usize).map_or(0., |c| ms(*c));
                    println!(
                        "frames {:>10}: {frames:>4} frames, p50 {:5.2} ms, p95 {:5.2} ms, all {:6.1} ms; window thread {:5.2} ms a step, longest turn {:5.1} ms",
                        phase.name,
                        q(0.5),
                        q(0.95),
                        ms(took.iter().sum()),
                        thread / f64::from(phase.steps - 1),
                        ms(LONGEST.get())
                    );
                }
                let mut answers = ANSWERS.take();
                if !answers.is_empty() {
                    answers.sort_unstable_by(f32::total_cmp);
                    println!("answer {:>10}: p50 {:5.1} ms, longest {:5.1} ms, {} answers", phase.name, answers[answers.len() / 2], answers[answers.len() - 1], answers.len());
                }
                at.set((i + 1, 0, Instant::now(), now));
            });
        }
    });
    Some(vec![first, driver])
}

/// The window painted without a screen, each pixel counting how often it was painted: what is
/// hidden under something else costs as much as what is seen.
#[cfg(test)]
pub(crate) mod painted {
    use crate::{AppWindow, HomeShelf, Line, Lists, Nav, Player, Song, Tile, look};
    use rillune_core::model::Settings;
    use slint::{
        ComponentHandle, Image, ModelRc, PhysicalSize, Rgb8Pixel, SharedPixelBuffer, VecModel,
        platform::{
            Platform, PlatformError, WindowAdapter,
            software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel},
        },
    };
    use std::{cell::Cell, rc::Rc, time::Duration};

    /// A pixel, and how often it was filled and how often something was mixed into it.
    #[derive(Clone, Copy, Default, PartialEq, Debug)]
    pub struct Pixel {
        pub rgb: [u8; 3],
        pub filled: u8,
        pub mixed: u8,
    }
    thread_local! {
        static FILLED: Cell<u64> = const { Cell::new(0) };
        static MIXED: Cell<u64> = const { Cell::new(0) };
        static NOW: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }
    impl TargetPixel for Pixel {
        fn blend(&mut self, c: PremultipliedRgbaColor) {
            let a = u16::from(u8::MAX - c.alpha);
            for (to, from) in self.rgb.iter_mut().zip([c.red, c.green, c.blue]) {
                *to = (u16::from(*to) * a / 255) as u8 + from;
            }
            self.mixed = self.mixed.saturating_add(1);
            MIXED.set(MIXED.get() + 1);
        }
        fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
            FILLED.set(FILLED.get() + 1);
            Self { rgb: [red, green, blue], filled: 1, mixed: 0 }
        }
        fn blend_slice(slice: &mut [Self], c: PremultipliedRgbaColor) {
            if c.alpha == u8::MAX {
                FILLED.set(FILLED.get() + slice.len() as u64);
                slice.iter_mut().for_each(|p| *p = Self { rgb: [c.red, c.green, c.blue], filled: 1, mixed: 0 });
            } else {
                slice.iter_mut().for_each(|p| p.blend(c));
            }
        }
    }

    struct Nowhere(Rc<MinimalSoftwareWindow>);
    impl Platform for Nowhere {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> Duration {
            NOW.get()
        }
    }

    /// What one frame painted: how much of the window, and how often each pixel of it.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Frame {
        pub area: u64,
        pub filled: u64,
        pub mixed: u64,
        /// Of this thread, in cycles.
        pub took: u64,
    }
    pub struct Canvas {
        pub ui: AppWindow,
        window: Rc<MinimalSoftwareWindow>,
        pub pixels: Vec<Pixel>,
        wide: usize,
        /// Every frame is kept here if `RILLUNE_FRAMES` names a folder, by the time it was
        /// painted at, to be compared with those of another build.
        kept: Option<std::path::PathBuf>,
    }
    impl Canvas {
        /// The window with a library of invented songs in it. One for each thread.
        pub fn new(width: u32, height: u32, light: bool) -> Self {
            let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
            slint::platform::set_platform(Box::new(Nowhere(window.clone()))).unwrap();
            let ui = AppWindow::new().unwrap();
            window.set_size(PhysicalSize::new(width, height));
            let settings = Settings { color_mode: if light { "Light" } else { "Dark" }.into(), ..Settings::default() };
            look::apply(&ui, &settings, true);
            look::washes(&ui, &settings, true, true);
            fill(&ui);
            ui.show().unwrap();
            let mut it = Self { ui, window, pixels: vec![Pixel::default(); (width * height) as usize], wide: width as usize, kept: std::env::var_os("RILLUNE_FRAMES").map(Into::into) };
            it.pass(1500);
            it
        }
        /// Time goes by; what was painted in it, frame by frame.
        pub fn pass(&mut self, ms: u64) -> Vec<Frame> {
            let mut frames = Vec::new();
            for _ in 0..ms.div_ceil(16) {
                NOW.set(NOW.get() + Duration::from_millis(16));
                slint::platform::update_timers_and_animations();
                if self.ui.window().has_active_animations() {
                    self.window.request_redraw();
                }
                let (pixels, wide) = (&mut self.pixels, self.wide);
                let mut area = 0;
                let from = super::spent().0;
                FILLED.set(0);
                MIXED.set(0);
                let drawn = self.window.draw_if_needed(|r| {
                    area = r.render(pixels, wide).iter().map(|(_, s)| u64::from(s.width) * u64::from(s.height)).sum();
                });
                if drawn && area > 0 {
                    frames.push(Frame { area, filled: FILLED.get(), mixed: MIXED.get(), took: super::spent().0 - from });
                    if let Some(dir) = &self.kept {
                        self.save(&dir.join(format!("{:07}.png", NOW.get().as_millis())));
                    }
                }
            }
            frames
        }
        pub fn save(&self, path: &std::path::Path) {
            let bytes: Vec<u8> = self.pixels.iter().flat_map(|p| p.rgb).collect();
            image::RgbImage::from_raw(self.wide as u32, (self.pixels.len() / self.wide) as u32, bytes).unwrap().save(path).unwrap();
        }
    }

    pub fn picture(n: u32, side: u32) -> Image {
        let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(side, side);
        for (i, p) in out.make_mut_slice().iter_mut().enumerate() {
            let (x, y) = (i as u32 % side * 200 / side, i as u32 / side * 200 / side);
            *p = Rgb8Pixel::new((x + n * 31) as u8, (y + n * 57) as u8, (x + y + n * 91) as u8);
        }
        Image::from_rgb8(out)
    }
    fn tiles(n: u32, side: u32) -> ModelRc<Tile> {
        let all: Vec<Tile> = (0..n).map(|i| Tile { title: format!("A record {i}").into(), subtitle: "Somebody".into(), has_cover: true, cover: picture(i, side), kind: "album".into(), key: i.to_string().into(), ..Tile::default() }).collect();
        ModelRc::new(VecModel::from(all))
    }
    fn fill(ui: &AppWindow) {
        let songs = |n: u32| {
            let all: Vec<Song> = (0..n).map(|i| Song { title: format!("A song {i}").into(), artist: "Somebody".into(), album: "A record".into(), length: "3:21".into(), has_cover: true, cover: picture(i, 44), liked: i % 5 == 0, playing: i == 2, ..Song::default() }).collect();
            ModelRc::new(VecModel::from(all))
        };
        let nav = ui.global::<Nav>();
        nav.set_items(tiles(20, 44));
        nav.set_recent(tiles(3, 44));
        nav.set_liked_count("12 songs".into());
        let lists = ui.global::<Lists>();
        lists.set_songs(songs(300));
        lists.set_up_next(songs(100));
        lists.set_jump(tiles(8, 60));
        lists.set_grid(tiles(48, 192));
        let shelves: Vec<HomeShelf> = (0..5).map(|i| HomeShelf { key: i.to_string().into(), title: "A shelf".into(), tiles: tiles(14, 192), ..HomeShelf::default() }).collect();
        lists.set_shelves(ModelRc::new(VecModel::from(shelves)));
        lists.set_header_kind("Album".into());
        lists.set_header_title("A record".into());
        lists.set_header_has_cover(true);
        lists.set_header_cover(picture(3, 232));
        let p = ui.global::<Player>();
        p.set_title("A song 2".into());
        p.set_artist("Somebody".into());
        p.set_from("Your files".into());
        p.set_has_track(true);
        p.set_has_cover(true);
        p.set_cover(picture(2, 52));
        p.set_art(picture(2, 300));
        p.set_art_full(picture(2, 380));
        p.set_timed(true);
        p.set_lines(ModelRc::new(VecModel::from((0..60).map(|i| Line { text: format!("The words of line {i}, sung").into(), index: i, ..Line::default() }).collect::<Vec<_>>())));
        p.set_line(4);
    }
}

#[cfg(test)]
mod tests {
    use super::painted::{Canvas, Frame};
    use crate::{Lists, Nav, Page, Player, Prefs, Sleep, Sound};
    use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel, platform::WindowEvent as E};

    fn turn(c: &mut Canvas, y: f32) {
        let at = LogicalPosition::new(700., 600.);
        let _ = c.ui.window().dispatch_event_with_result(E::PointerMoved { position: at });
        let _ = c.ui.window().dispatch_event_with_result(E::PointerScrolled { position: at, delta_x: 0., delta_y: y });
    }

    /// The renderer paints what is hidden too. A layer at rest leaves out the middle of its own
    /// shadow: with it, 2.5 colours were mixed into each pixel of the sound page as it scrolled.
    #[test]
    fn a_layer_does_not_paint_the_shadow_it_hides() {
        let mut c = Canvas::new(1600, 950, false);
        c.ui.global::<Sound>().set_shown(true);
        c.pass(1000);
        turn(&mut c, -60.);
        c.pass(1000);
        turn(&mut c, -60.);
        let frames = c.pass(16);
        let [f] = frames[..] else { panic!("one step of the wheel is one frame, not {}", frames.len()) };
        assert!(f.area > 200_000, "it scrolled");
        let mixed = f.mixed as f64 / f.area as f64;
        assert!(mixed < 2., "{mixed:.2} colours mixed into each pixel");
    }

    /// With the music, only the bar and the words are painted, not what lies between them, and
    /// nothing at all is when nothing is different.
    #[test]
    fn what_moves_with_the_music_is_all_that_is_painted() {
        let mut c = Canvas::new(1600, 950, false);
        let whole = 1600 * 950;
        fn p(c: &Canvas) -> Player<'_> {
            c.ui.global::<Player>()
        }
        p(&c).set_sweep(0.5);
        p(&c).set_progress(crate::along(60., 200.));
        c.pass(1000);
        assert_eq!(c.pass(500).len(), 0, "at rest nothing is painted");
        p(&c).set_sweep(0.52);
        p(&c).set_progress(crate::along(61., 200.));
        let frames = c.pass(16);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].area < whole / 50, "{} pixels", frames[0].area);
        // Less than the bar can show is nothing.
        p(&c).set_progress(crate::along(61.01, 200.));
        assert_eq!(c.pass(100).len(), 0);
    }

    /// What everything costs in pixels, to look at: `cargo test -p rillune-slim --release -- --ignored --nocapture pixels`.
    #[test]
    #[ignore = "prints a table"]
    fn pixels() {
        let (w, h) = (1600, 950);
        let mut c = Canvas::new(w, h, std::env::var_os("RILLUNE_LIGHT").is_some());
        let whole = f64::from(w * h);
        let per = super::cycles();
        let tell = |name: &str, frames: &[Frame]| {
            let n = frames.len().max(1) as f64;
            let sum = |f: fn(&Frame) -> u64| frames.iter().map(f).sum::<u64>() as f64 / n;
            let area = sum(|f| f.area);
            println!("{name:>14}: {:>3} frames, {:5.1}% of the window, filled {:4.2} and mixed {:4.2} times a pixel, {:5.2} ms", frames.len(), area / whole * 100., sum(|f| f.filled) / area.max(1.), sum(|f| f.mixed) / area.max(1.), sum(|f| f.took) / per);
        };
        let out = std::env::var_os("RILLUNE_PIXELS").map(std::path::PathBuf::from);
        for (name, page) in [("home", Page::Home), ("album", Page::Collection), ("library", Page::Library), ("queue", Page::Queue), ("lyrics", Page::Lyrics)] {
            c.ui.global::<Nav>().set_page(page);
            tell(&format!("{name} comes"), &c.pass(1000));
            // Over the words the wheel holds them still.
            if page != Page::Lyrics {
                turn(&mut c, -60.);
                tell(&format!("{name} hover"), &c.pass(1000));
                turn(&mut c, -60.);
                tell(&format!("{name} scroll"), &c.pass(16));
                c.pass(1000);
            }
            if let Some(out) = &out {
                c.save(&out.join(format!("{name}.png")));
            }
            let p = c.ui.global::<Player>();
            p.set_line(p.get_line() + 1);
            tell("next line", &c.pass(600));
            c.ui.global::<Player>().set_sweep(0.5);
            tell("sweep", &c.pass(16));
            c.ui.global::<Player>().set_progress(0.31);
            tell("progress", &c.pass(16));
            c.ui.global::<Player>().set_elapsed("0:02".into());
            tell("clock", &c.pass(16));
            c.ui.global::<Player>().set_sweep(0.52);
            c.ui.global::<Player>().set_progress(0.32);
            tell("both", &c.pass(16));
            let bars = ModelRc::new(VecModel::from(vec![0.3f32; 28]));
            c.ui.global::<Player>().set_bars(bars.clone());
            c.ui.global::<Player>().set_viz(true);
            c.ui.global::<Player>().set_viz_words(true);
            c.ui.global::<Player>().set_playing(true);
            c.pass(200);
            (0..28).for_each(|i| bars.set_row_data(i, 0.3 + i as f32 * 0.01));
            tell("bars", &c.pass(16));
            (0..28).for_each(|i| bars.set_row_data(i, 0.4 + i as f32 * 0.01));
            c.ui.global::<Player>().set_sweep(0.6);
            c.ui.global::<Player>().set_progress(0.33);
            tell("all three", &c.pass(16));
            c.ui.global::<Player>().set_sweep(0.);
            c.pass(100);
        }
        c.ui.global::<Nav>().set_page(Page::Home);
        c.pass(1000);
        c.ui.global::<Sound>().set_shown(true);
        tell("sound opens", &c.pass(600));
        turn(&mut c, -60.);
        tell("sound scrolls", &c.pass(16));
        c.pass(300);
        c.ui.global::<Sound>().set_shown(false);
        tell("sound shuts", &c.pass(600));
        c.ui.global::<Sleep>().set_shown(true);
        tell("sleep opens", &c.pass(600));
        c.ui.global::<Sleep>().set_shown(false);
        c.pass(600);
        c.ui.global::<Nav>().set_settings_shown(true);
        tell("settings opens", &c.pass(600));
        let _ = (c.ui.global::<Prefs>(), c.ui.global::<Lists>());
    }
}
