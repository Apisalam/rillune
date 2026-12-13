//! A tour of every page in Dark and Light, saved as PNGs, for comparing performance
//! mode with the GPUI window side by side. Set `RILLUNE_SLIM_SHOTS=<folder>` (with
//! `RILLUNE_DATA_DIR` pointing at a copy of the library: the tour changes the colour
//! mode and the library tab as it goes). The window renders each page itself through
//! `Window::take_snapshot`, so nothing has to drive the mouse or keyboard.

use crate::{AppWindow, Lists, Nav, Page, Importing, Player, Prefs, Menu, Sleep, Sound};
use slint::{ComponentHandle, Model, SharedString};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

type Step = (&'static str, Box<dyn Fn(&AppWindow)>);

fn go(page: Page) -> Box<dyn Fn(&AppWindow)> {
    Box::new(move |ui| ui.global::<Nav>().invoke_navigate(page))
}

fn first_key(ui: &AppWindow, artists: bool) -> Option<SharedString> {
    let nav = ui.global::<Nav>();
    nav.invoke_set_filter(if artists { "artists" } else { "albums" }.into());
    let key = nav.get_items().row_data(0).map(|t| t.key);
    nav.invoke_set_filter("playlists".into());
    key
}

fn steps() -> Vec<Step> {
    let query = std::env::var("RILLUNE_SLIM_QUERY").unwrap_or_else(|_| "love".into());
    let mut all: Vec<Step> = Vec::new();
    for mode in ["Dark", "Light"] {
        let m = mode;
        all.push(("mode", Box::new(move |ui| ui.global::<Prefs>().invoke_set("color_mode".into(), m.into()))));
        all.push(("home", go(Page::Home)));
        for (n, name) in ["welcome-start", "welcome-look", "welcome-feel", "welcome-music", "welcome-taste"].into_iter().enumerate() {
            all.push((
                name,
                Box::new(move |ui| {
                    if n == 0 {
                        ui.global::<Prefs>().invoke_set("welcome".into(), "".into());
                    }
                    ui.global::<crate::Welcome>().invoke_go(n as i32);
                }),
            ));
        }
        all.push(("unrail", Box::new(|_| {})));
        all.push(("welcome-taste", Box::new(|_| {})));
        all.push((
            "news",
            Box::new(|ui| {
                ui.global::<crate::Welcome>().invoke_skip();
                ui.global::<crate::Welcome>().set_news(true);
            }),
        ));
        all.push(("unrail", Box::new(|ui| ui.global::<crate::Welcome>().set_news(false))));
        for (n, name) in ["update-offered", "update-coming", "update-placed", "update-opening", "update-failed"].into_iter().enumerate() {
            all.push((name, Box::new(move |ui| ui.global::<Prefs>().invoke_set("update-picture".into(), n.to_string().into()))));
        }
        all.push(("unrail", Box::new(|ui| ui.global::<crate::Updater>().set_shown(false))));
        // What is shown while there is nothing to show.
        all.push(("state-liked", go(Page::Liked)));
        all.push((
            "unrail",
            Box::new(|ui| {
                ui.global::<Prefs>().invoke_set("offline".into(), "true".into());
                ui.global::<Nav>().invoke_navigate(Page::Home);
            }),
        ));
        all.push(("state-offline", Box::new(|_| {})));
        all.push(("state-offline-page", Box::new(|ui| ui.global::<Nav>().invoke_open("remote".into(), "UCnothing".into()))));
        all.push(("state-loading", Box::new(|ui| ui.global::<Lists>().invoke_mend("online".into()))));
        all.push(("unrail", Box::new(|_| {})));
        all.push(("unrail", Box::new(|_| {})));
        all.push(("state-failed", Box::new(|_| {})));
        all.push(("unrail", go(Page::Home)));
        for (name, there) in [("devices", false), ("devices-there", true)] {
            all.push((
                name,
                Box::new(move |ui| {
                    let app = crate::WEAR.with(|w| w.borrow().as_ref().and_then(|w| w.upgrade()));
                    if let Some(app) = app {
                        crate::devices::pretend(ui, &mut app.borrow_mut(), there);
                    }
                }),
            ));
        }
        all.push(("unrail", Box::new(|ui| ui.global::<crate::Devices>().set_shown(false))));
        all.push(("mix", Box::new(|ui| ui.global::<Nav>().invoke_open("mix".into(), "mix-1".into()))));
        all.push(("unrail", go(Page::Home)));
        all.push(("plain", Box::new(|ui| ui.global::<Prefs>().invoke_set("plain".into(), "true".into()))));
        all.push(("unrail", Box::new(|ui| ui.global::<Prefs>().invoke_set("plain".into(), "false".into()))));
        all.push(("cover-accent", Box::new(|ui| ui.global::<Prefs>().invoke_set("follow_song".into(), "true".into()))));
        all.push(("unrail", Box::new(|ui| ui.global::<Prefs>().invoke_set("follow_song".into(), "false".into()))));
        all.push(("panel-sync", Box::new(|ui| ui.global::<Player>().set_sync_open(true))));
        all.push((
            "panel-moved",
            Box::new(|ui| {
                ui.global::<Player>().invoke_lyrics_offset(0.);
                ui.global::<Player>().invoke_lyrics_offset(0.1);
                ui.global::<Nav>().set_panel_wide(520.);
            }),
        ));
        all.push((
            "unrail",
            Box::new(|ui| {
                ui.global::<Player>().invoke_lyrics_offset(0.);
                ui.global::<Player>().set_sync_open(false);
                ui.global::<Nav>().set_panel_wide(340.);
            }),
        ));
        let q = query.clone();
        all.push((
            "search",
            Box::new(move |ui| {
                let lists = ui.global::<Lists>();
                lists.set_query(q.as_str().into());
                lists.invoke_search(q.as_str().into());
                ui.global::<Nav>().invoke_navigate(Page::Search);
            }),
        ));
        for _ in 0..3 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("search-cards", Box::new(|_| {})));
        // The button beside the search field, there and back.
        all.push(("unrail", Box::new(|ui| ui.global::<Lists>().invoke_swap_source())));
        for _ in 0..3 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("search-cloud", Box::new(|_| {})));
        all.push(("unrail", Box::new(|ui| ui.global::<Lists>().invoke_swap_source())));
        for _ in 0..3 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("search-back", Box::new(|_| {})));
        // The picker of services and quality, open under its pill.
        all.push((
            "unrail",
            Box::new(|ui| {
                let s = ui.global::<crate::Sources>();
                // Where the pill is, beside the search in the middle of the top bar.
                let middle = ui.window().size().to_logical(ui.window().scale_factor()).width / 2.;
                s.set_x(middle + 378.);
                s.set_right(middle + 448.);
                s.set_y(86.);
                s.set_shown(true);
            }),
        ));
        all.push(("sources", Box::new(|_| {})));
        all.push(("unrail", Box::new(|ui| ui.global::<crate::Sources>().set_shown(false))));
        all.push(("search-rail", Box::new(|ui| ui.global::<Nav>().invoke_toggle_sidebar())));
        all.push(("recent-rail", go(Page::Recent)));
        all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_toggle_sidebar())));
        all.push(("unrail", go(Page::Search)));
        all.push((
            "unrail",
            Box::new(|ui| {
                let cards = ui.global::<Lists>().get_found_cards();
                let first = cards.row_data(0).and_then(|s| s.tiles.row_data(0)).map(|t| t.key).unwrap_or_default();
                ui.global::<Nav>().invoke_open("remote".into(), first);
            }),
        ));
        for _ in 0..4 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("service", Box::new(|_| {})));
        all.push((
            "unrail",
            Box::new(|ui| {
                let shelves = ui.global::<Lists>().get_page_shelves();
                let first = shelves.row_data(0).and_then(|s| s.tiles.row_data(0)).map(|t| t.key).unwrap_or_default();
                ui.global::<Nav>().invoke_open("remote".into(), first);
            }),
        ));
        for _ in 0..4 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("service-album", Box::new(|_| {})));
        for (name, tab) in [("library-songs", 0), ("library-albums", 1), ("library-artists", 2)] {
            all.push((
                name,
                Box::new(move |ui| {
                    ui.global::<Nav>().invoke_navigate(Page::Library);
                    ui.global::<Lists>().invoke_set_library_tab(tab);
                }),
            ));
        }
        all.push((
            "album",
            Box::new(|ui| {
                ui.global::<Nav>().invoke_navigate(Page::Home);
                if let Some(key) = first_key(ui, false) {
                    ui.global::<Nav>().invoke_open("album".into(), key);
                }
            }),
        ));
        all.push((
            "artist",
            Box::new(|ui| {
                if let Some(key) = first_key(ui, true) {
                    ui.global::<Nav>().invoke_open("artist".into(), key);
                }
            }),
        ));
        all.push(("liked", go(Page::Liked)));
        all.push(("recent", go(Page::Recent)));
        all.push(("save-quick", Box::new(|ui| ui.global::<crate::Saving>().invoke_open())));
        all.push(("unrail", Box::new(|ui| ui.global::<crate::Saving>().invoke_more())));
        for _ in 0..3 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push((
            "save-sheet",
            Box::new(|ui| {
                let g = ui.global::<crate::Saving>();
                g.invoke_cut_at(true, 0.15);
                g.invoke_cut_at(false, 0.8);
                g.invoke_set("sound".into(), "true".into());
            }),
        ));
        all.push(("unrail", Box::new(|ui| ui.global::<crate::Saving>().invoke_closed())));
        all.push(("downloads", go(Page::Downloads)));
        all.push(("stats", go(Page::Stats)));
        all.push(("stats-all", Box::new(|ui| ui.global::<crate::Stats>().invoke_pick(2))));
        let first = |ui: &AppWindow| {
            ui.global::<Nav>().invoke_set_filter("playlists".into());
            ui.global::<Nav>().get_items().iter().find(|t| t.kind == "playlist").map(|t| t.key).unwrap_or_default()
        };
        all.push((
            "playlist",
            Box::new(move |ui| {
                ui.global::<crate::Stats>().invoke_pick(0);
                let key = first(ui);
                ui.global::<Nav>().invoke_open("playlist".into(), key);
            }),
        ));
        // The services are asked what would suit it; that takes a moment.
        for _ in 0..5 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("playlist-ideas", Box::new(|_| {})));
        all.push((
            "playlist-chosen",
            Box::new(|ui| {
                ui.global::<Lists>().invoke_choose("songs".into(), 0, false, false);
                ui.global::<Lists>().invoke_choose("songs".into(), 2, false, true);
            }),
        ));
        all.push((
            "playlist-menu",
            Box::new(move |ui| {
                ui.global::<Lists>().invoke_with_chosen("none".into());
                let key = first(ui);
                ui.global::<Menu>().set_x(300.);
                ui.global::<Menu>().set_y(200.);
                ui.global::<Menu>().invoke_tile("playlist".into(), key);
            }),
        ));
        all.push(("playlist-rename", Box::new(|ui| ui.global::<Menu>().invoke_pick("rename".into()))));
        all.push((
            "unrail",
            Box::new(|ui| {
                ui.global::<Menu>().set_naming(false);
                ui.global::<Nav>().invoke_open("playlist".into(), "3".into());
            }),
        ));
        for _ in 0..5 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("playlist-empty", Box::new(|_| {})));
        all.push((
            "unrail",
            Box::new(|ui| {
                ui.global::<Nav>().invoke_open("playlist".into(), "1".into());
                ui.global::<Lists>().set_find("sweater".into());
                ui.global::<Lists>().invoke_find_in("sweater".into());
            }),
        ));
        for _ in 0..3 {
            all.push(("unrail", Box::new(|_| {})));
        }
        all.push(("playlist-find", Box::new(|_| {})));
        all.push(("unrail", go(Page::Recent)));
        all.push((
            "menu",
            Box::new(|ui| {
                let menu = ui.global::<Menu>();
                menu.set_x(700.);
                menu.set_y(420.);
                ui.global::<Lists>().invoke_menu("songs".into(), 0);
            }),
        ));
        all.push((
            "sound",
            Box::new(|ui| {
                ui.global::<Menu>().set_shown(false);
                ui.global::<Sound>().set_shown(true);
            }),
        ));
        all.push((
            "sound-range",
            Box::new(|ui| {
                let g = ui.global::<Sound>();
                g.invoke_set("distortion".into(), 0.4);
                g.invoke_set_range(2, 20., 250.);
                g.invoke_set("eq2".into(), 5.);
                g.invoke_set("eq7".into(), -4.);
                g.invoke_set("speed".into(), 1.16);
                g.set_lit(2);
                g.set_lit_low(20.);
                g.set_lit_high(250.);
            }),
        ));
        all.push((
            "sleep",
            Box::new(|ui| {
                ui.global::<Sound>().invoke_reset();
                ui.global::<Sound>().set_shown(false);
                ui.global::<Sleep>().set_shown(true);
                ui.global::<Sleep>().invoke_set("45".into());
            }),
        ));
        all.push((
            "unrail",
            Box::new(|ui| {
                ui.global::<Sleep>().invoke_set("off".into());
                ui.global::<Sleep>().set_shown(false);
            }),
        ));
        for (way, name) in ["import-link", "import-account", "import-computer", "import-file"].into_iter().enumerate() {
            all.push((
                name,
                Box::new(move |ui| {
                    if way == 0 {
                        ui.global::<Nav>().invoke_import();
                    }
                    ui.global::<Importing>().invoke_turn(way as i32);
                }),
            ));
        }
        all.push(("unrail", Box::new(|ui| ui.global::<Importing>().set_shown(false))));
        all.push(("queue", go(Page::Queue)));
        // Out of the whole screen and out of the mini player, Home is there as it was.
        all.push(("unrail", go(Page::Home)));
        all.push(("lyrics", go(Page::Lyrics)));
        all.push(("home-after-lyrics", go(Page::Home)));
        // The listener's own TIDAL, where the tour is signed in to it.
        if rillune_core::source::tidal::signed_in() {
            // Home is TIDAL's when TIDAL is chosen beside the search, and only then.
            all.push(("unrail", Box::new(|ui| ui.global::<crate::Sources>().invoke_pick_source(rillune_core::source::tidal::SOURCE.into()))));
            for _ in 0..4 {
                all.push(("unrail", Box::new(|_| {})));
            }
            all.push(("tidal-home", go(Page::Home)));
            all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_open("remote".into(), "tidal:collection".into()))));
            for _ in 0..4 {
                all.push(("unrail", Box::new(|_| {})));
            }
            all.push(("tidal-collection", Box::new(|_| {})));
            // A search on TIDAL: its songs, and its artists, records and playlists below.
            let q = query.clone();
            all.push((
                "unrail",
                Box::new(move |ui| {
                    ui.global::<crate::Sources>().invoke_pick_source(rillune_core::source::tidal::SOURCE.into());
                    let lists = ui.global::<Lists>();
                    lists.set_query(q.as_str().into());
                    lists.invoke_search(q.as_str().into());
                    ui.global::<Nav>().invoke_navigate(Page::Search);
                }),
            ));
            for _ in 0..5 {
                all.push(("unrail", Box::new(|_| {})));
            }
            all.push(("tidal-search", Box::new(|_| {})));
            // An artist as TIDAL has them.
            all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_open("remote".into(), "tidal:artist:5048458".into()))));
            for _ in 0..4 {
                all.push(("unrail", Box::new(|_| {})));
            }
            all.push(("tidal-artist", Box::new(|_| {})));
            all.push(("unrail", Box::new(|ui| ui.global::<crate::Sources>().invoke_pick_source(rillune_core::provider::MUSIC.into()))));
        }
        all.push((
            "mini",
            Box::new(|ui| {
                ui.global::<Nav>().invoke_navigate(Page::Search);
                ui.global::<Nav>().invoke_navigate(Page::Home);
                ui.global::<Nav>().invoke_mini_player();
            }),
        ));
        all.push(("home-after-mini", Box::new(|ui| ui.global::<Nav>().invoke_mini_player())));
        for (tab, name) in ["settings-look", "settings-sound", "settings-music", "settings-keys", "settings-about"].into_iter().enumerate() {
            all.push((
                name,
                Box::new(move |ui| {
                    ui.global::<Nav>().invoke_show_settings(true);
                    ui.global::<Prefs>().invoke_turn(tab as i32);
                }),
            ));
        }
        all.push((
            "settings-more",
            Box::new(|ui| {
                ui.global::<Prefs>().invoke_turn(2);
                ui.global::<Prefs>().invoke_set("more".into(), "".into());
            }),
        ));
        all.push((
            "settings-search",
            Box::new(|ui| {
                ui.global::<Prefs>().set_filter("lyrics".into());
                ui.global::<Prefs>().invoke_search("lyrics".into());
            }),
        ));
        all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_show_settings(false))));
        all.push((
            "rail",
            Box::new(|ui| {
                ui.global::<Nav>().invoke_navigate(Page::Home);
                ui.global::<Nav>().invoke_toggle_sidebar();
            }),
        ));
        all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_toggle_sidebar())));
    }
    // A part of it: from one step of each mode to another.
    let edge = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if let (Some(from), Some(to)) = (edge("RILLUNE_SLIM_FROM"), edge("RILLUNE_SLIM_TO")) {
        let mut on = false;
        all.retain(|(name, _)| {
            on |= *name == from;
            let keep = on || *name == "mode";
            on &= *name != to;
            keep
        });
    }
    all
}

/// A long stay: songs changed, pages opened, searches made and songs saved, spread over
/// as many hours as `RILLUNE_SLIM_SOAK` says, and then rest. What it costs is measured
/// from outside.
pub fn soak(ui: &AppWindow) -> Option<slint::Timer> {
    let hours: f64 = std::env::var("RILLUNE_SLIM_SOAK").ok()?.parse().ok()?;
    const WORDS: [&str; 12] = ["love", "night", "blue", "run", "gold", "rain", "home", "fire", "dance", "summer", "ghost", "river"];
    let songs: u64 = std::env::var("RILLUNE_SLIM_SONGS").ok().and_then(|s| s.parse().ok()).unwrap_or(1000);
    let every = Duration::from_secs_f64((hours * 3600. / songs as f64).max(0.5));
    let n = Rc::new(Cell::new(0u64));
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, every / 2, move || {
        let Some(ui) = weak.upgrade() else { return };
        let i = n.get();
        n.set(i + 1);
        if i >= songs * 2 {
            return;
        }
        let (nav, lists) = (ui.global::<Nav>(), ui.global::<Lists>());
        if i.is_multiple_of(2) {
            ui.global::<Player>().invoke_next();
        }
        if i % 4 == 1 {
            match i / 4 % 10 {
                0 => nav.invoke_navigate(Page::Home),
                1 => nav.invoke_open("playlist".into(), "2".into()),
                2 => nav.invoke_navigate(Page::Stats),
                3 => nav.invoke_navigate(Page::Library),
                4 => nav.invoke_navigate(Page::Recent),
                5 => nav.invoke_navigate(Page::Queue),
                6 => nav.invoke_navigate(Page::Downloads),
                7 => {
                    let shelf = lists.get_found_cards().row_data((i / 40 % 3) as usize);
                    if let Some(t) = shelf.and_then(|s| s.tiles.row_data((i / 7 % 5) as usize)) {
                        nav.invoke_open("remote".into(), t.key);
                    }
                }
                8 => nav.invoke_open("mix".into(), lists.get_shelves().row_data(0).and_then(|s| s.tiles.row_data((i / 40 % 4) as usize)).map(|t| t.key).unwrap_or_default()),
                _ => nav.invoke_show_settings(i / 40 % 2 == 0),
            }
        }
        if i % 10 == 3 {
            nav.invoke_navigate(Page::Search);
            let words = SharedString::from(WORDS[(i / 10) as usize % WORDS.len()]);
            lists.set_query(words.clone());
            lists.invoke_search(words);
        }
        if i % 40 == 9 {
            ui.global::<crate::Saving>().invoke_open();
            ui.global::<crate::Saving>().invoke_start();
        }
    });
    Some(timer)
}

/// Somebody who presses everything: the pointer anywhere, clicks, right clicks, drags, the
/// wheel and keys, for as many seconds as `RILLUNE_SLIM_MONKEY` says. The same seed does the
/// same things. Closing the window is the one thing it does not do.
pub fn monkey(ui: &AppWindow) -> Option<slint::Timer> {
    use slint::{LogicalPosition, platform::{Key, PointerEventButton as Button, WindowEvent as E}};
    let seconds: f64 = std::env::var("RILLUNE_SLIM_MONKEY").ok()?.parse().ok()?;
    let seed: u64 = std::env::var("RILLUNE_SLIM_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let rng = Rc::new(std::cell::RefCell::new(fastrand::Rng::with_seed(seed)));
    let began = std::time::Instant::now();
    let (n, weak) = (Cell::new(0u64), ui.as_weak());
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(40), move || {
        let Some(ui) = weak.upgrade() else { return };
        if began.elapsed().as_secs_f64() > seconds {
            println!("monkey: {} things done", n.get());
            let _ = slint::quit_event_loop();
            return;
        }
        n.set(n.get() + 1);
        let mut r = rng.borrow_mut();
        let size = ui.window().size().to_logical(ui.window().scale_factor());
        let (x, y) = (r.f32() * size.width, r.f32() * size.height);
        // The corner with the window's own buttons is left alone.
        if x > size.width - 150. && y < 66. {
            return;
        }
        let at = LogicalPosition::new(x, y);
        let w = ui.window();
        let send = |e: E| {
            let _ = w.try_dispatch_event(e);
        };
        send(E::PointerMoved { position: at });
        match r.u32(..20) {
            0..=9 => {
                send(E::PointerPressed { position: at, button: Button::Left });
                send(E::PointerReleased { position: at, button: Button::Left });
            }
            10 | 11 => {
                send(E::PointerPressed { position: at, button: Button::Right });
                send(E::PointerReleased { position: at, button: Button::Right });
            }
            12 | 13 => {
                let to = LogicalPosition::new(r.f32() * size.width, r.f32() * size.height);
                send(E::PointerPressed { position: at, button: Button::Left });
                for k in 1..=6 {
                    let t = k as f32 / 6.;
                    send(E::PointerMoved { position: LogicalPosition::new(at.x + (to.x - at.x) * t, at.y + (to.y - at.y) * t) });
                }
                send(E::PointerReleased { position: to, button: Button::Left });
            }
            14..=16 => send(E::PointerScrolled { position: at, delta_x: 0., delta_y: if r.bool() { 120. } else { -240. } }),
            17 => {
                for _ in 0..2 {
                    send(E::PointerPressed { position: at, button: Button::Left });
                    send(E::PointerReleased { position: at, button: Button::Left });
                }
            }
            18 => {
                let keys: [SharedString; 10] = [Key::Escape.into(), Key::Tab.into(), Key::Return.into(), Key::Delete.into(), Key::DownArrow.into(), "a".into(), "m".into(), "l".into(), "p".into(), " ".into()];
                let text = keys[r.usize(..keys.len())].clone();
                send(E::KeyPressed { text: text.clone() });
                send(E::KeyReleased { text });
            }
            _ => {
                // Out of whatever was opened, so that the rest is reached too.
                let text: SharedString = Key::Escape.into();
                send(E::KeyPressed { text: text.clone() });
                send(E::KeyReleased { text });
            }
        }
    });
    Some(timer)
}

/// How large a window is asked for while it is measured or photographed.
pub fn size() -> Option<(f32, f32)> {
    let text = std::env::var("RILLUNE_SLIM_SIZE").ok()?;
    let (w, h) = text.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn save(ui: &AppWindow, path: &std::path::Path) {
    match ui.window().take_snapshot() {
        Ok(shot) => {
            let (w, h) = (shot.width(), shot.height());
            let bytes = shot.as_bytes().to_vec();
            if let Some(img) = image::RgbaImage::from_raw(w, h, bytes) {
                let _ = img.save(path);
            }
        }
        Err(e) => eprintln!("Rillune: snapshot failed: {e}"),
    }
}

/// Start the tour. The returned timer runs it; keep it alive until the window closes.
pub fn tour(ui: &AppWindow, dir: PathBuf) -> slint::Timer {
    let _ = std::fs::create_dir_all(&dir);
    let (w, h) = size().unwrap_or((1440., 900.));
    ui.window().set_size(slint::LogicalSize::new(w, h));
    let steps = steps();
    let index = Rc::new(Cell::new(0usize));
    let mode = Rc::new(Cell::new("dark"));
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    // Give the library, covers and lyrics a moment, then one step every 1.2 s: long
    // enough for the page's fade and any local work to settle.
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(1200), move || {
        let Some(ui) = weak.upgrade() else { return };
        let i = index.get();
        if i > 0 {
            let (name, _) = &steps[i - 1];
            if !matches!(*name, "mode" | "unrail") {
                save(&ui, &dir.join(format!("slim-{}-{name}.png", mode.get())));
            }
        }
        let Some((name, action)) = steps.get(i) else {
            let _ = slint::quit_event_loop();
            return;
        };
        if *name == "mode" {
            mode.set(if mode.get() == "dark" && i > 0 { "light" } else if i == 0 { "dark" } else { "light" });
        }
        action(&ui);
        index.set(i + 1);
    });
    timer
}
