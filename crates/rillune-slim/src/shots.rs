//! A tour of every page in Dark and Light, saved as PNGs, for comparing performance
//! mode with the GPUI window side by side. Set `RILLUNE_SLIM_SHOTS=<folder>` (with
//! `RILLUNE_DATA_DIR` pointing at a copy of the library: the tour changes the colour
//! mode and the library tab as it goes). The window renders each page itself through
//! `Window::take_snapshot`, so nothing has to drive the mouse or keyboard.

use crate::{AppWindow, Lists, Nav, Page, Importing, Player, Prefs, Menu, Sleep, Sound};
use rillune_core::source::tidal;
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
    if crate::new_shots::only() {
        for mode in ["Dark", "Light"] {
            all.push(("mode", Box::new(move |ui| ui.global::<Prefs>().invoke_set("color_mode".into(), mode.into()))));
            crate::new_shots::steps(&mut all);
        }
    }
    for mode in if crate::new_shots::only() { [].as_slice() } else { &["Dark", "Light"] } {
        let m = *mode;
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
            // A song's own page.
            all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_open("remote".into(), "tidal:track:100".into()))));
            for _ in 0..4 {
                all.push(("unrail", Box::new(|_| {})));
            }
            all.push(("tidal-song", Box::new(|_| {})));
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

/// How smooth the window is, measured from inside: a timer that asks to run every
/// millisecond is late by however long the window was busy with something else, painting
/// included. Set `RILLUNE_SLIM_PACE=1` and the window scrolls the library's songs, turns
/// pages, opens the lyrics and changes its size, each for a few seconds, says how late
/// that timer came in each, and closes. `RILLUNE_SLIM_PACE=settings` scrolls the tabs of
/// Settings down and up instead.
pub fn pace(ui: &AppWindow) -> Option<(slint::Timer, slint::Timer)> {
    use slint::{LogicalPosition, platform::WindowEvent as E};
    let asked = std::env::var_os("RILLUNE_SLIM_PACE")?;
    type Act = Box<dyn Fn(&AppWindow, u32)>;
    let pages = [Page::Home, Page::Library, Page::Liked, Page::Recent, Page::Stats, Page::Queue, Page::Downloads, Page::Search];
    let mut phases: Vec<(&'static str, u32, Act)> = vec![
        ("rest", 2000, Box::new(|_, _| {})),
        (
            "scroll",
            16,
            Box::new(|ui, n| {
                if n == 0 {
                    ui.global::<Nav>().invoke_navigate(Page::Library);
                    ui.global::<Lists>().invoke_set_library_tab(0);
                    return;
                }
                let size = ui.window().size().to_logical(ui.window().scale_factor());
                let at = LogicalPosition::new(size.width * 0.45, size.height * 0.6);
                let _ = ui.window().try_dispatch_event(E::PointerMoved { position: at });
                let _ = ui.window().try_dispatch_event(E::PointerScrolled { position: at, delta_x: 0., delta_y: -120. });
            }),
        ),
        (
            "pages",
            250,
            Box::new(move |ui, n| match n % 11 {
                8 | 9 => {
                    let key = first_key(ui, n % 11 == 9);
                    if let Some(key) = key {
                        ui.global::<Nav>().invoke_open(if n % 11 == 9 { "artist" } else { "album" }.into(), key);
                    }
                }
                10 => {
                    ui.global::<Nav>().invoke_navigate(Page::Library);
                    ui.global::<Lists>().invoke_set_library_tab(1);
                }
                i => ui.global::<Nav>().invoke_navigate(pages[i as usize]),
            }),
        ),
        ("lyrics", 400, Box::new(|ui, n| ui.global::<Nav>().invoke_navigate(if n % 2 == 0 { Page::Lyrics } else { Page::Queue }))),
        (
            "resize",
            120,
            Box::new(|ui, n| {
                let sizes = [(1440., 900.), (1100., 720.), (960., 600.), (1280., 800.)];
                let (w, h) = sizes[n as usize % sizes.len()];
                ui.window().set_size(slint::LogicalSize::new(w, h));
            }),
        ),
    ];
    if asked == "settings" {
        phases.truncate(1);
        for (tab, name) in ["look", "sound", "music", "keys", "about"].into_iter().enumerate() {
            phases.push((
                name,
                16,
                Box::new(move |ui, n| {
                    if n == 0 {
                        ui.global::<Nav>().invoke_show_settings(true);
                        ui.global::<Prefs>().invoke_turn(tab as i32);
                        return;
                    }
                    let size = ui.window().size().to_logical(ui.window().scale_factor());
                    let at = LogicalPosition::new(size.width * 0.6, size.height * 0.5);
                    let down = n / 60 % 2 == 0;
                    let _ = ui.window().try_dispatch_event(E::PointerMoved { position: at });
                    let _ = ui.window().try_dispatch_event(E::PointerScrolled { position: at, delta_x: 0., delta_y: if down { -30. } else { 30. } });
                }),
            ));
        }
    }
    const LONG: Duration = Duration::from_millis(4000);
    let began = std::time::Instant::now();
    let state = Rc::new(std::cell::RefCell::new((0usize, began, 0u32, std::time::Instant::now(), Vec::<f32>::new(), 0f32)));
    let probe = slint::Timer::default();
    {
        let state = state.clone();
        probe.start(slint::TimerMode::Repeated, Duration::from_millis(1), move || {
            let mut s = state.borrow_mut();
            let gap = s.3.elapsed().as_secs_f32() * 1000.;
            s.3 = std::time::Instant::now();
            s.4.push(gap);
        });
    }
    let weak = ui.as_weak();
    let driver = slint::Timer::default();
    driver.start(slint::TimerMode::Repeated, Duration::from_millis(4), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = state.borrow_mut();
        let (phase, since, done) = (s.0, s.1, s.2);
        let Some((name, every, act)) = phases.get(phase) else { return };
        let long = if *name == "rest" { Duration::from_millis(3000) } else { LONG };
        if since.elapsed() >= long {
            let mut gaps = std::mem::take(&mut s.4);
            gaps.sort_by(f32::total_cmp);
            let at = |q: f32| gaps.get(((gaps.len() as f32 * q) as usize).min(gaps.len().saturating_sub(1))).copied().unwrap_or(0.);
            // A gap this long is a frame painted, and about as long as the painting took.
            let mut frames: Vec<f32> = gaps.iter().copied().filter(|g| *g > 2.5).collect();
            frames.sort_by(f32::total_cmp);
            let frame = |q: f32| frames.get(((frames.len() as f32 * q) as usize).min(frames.len().saturating_sub(1))).copied().unwrap_or(0.);
            println!("pace {name:>7}: {} frames, p50 {:.1} ms, p95 {:.1} ms", frames.len(), frame(0.5), frame(0.95));
            let busy: f32 = gaps.iter().filter(|g| **g > 2.).sum::<f32>();
            println!(
                "pace {name:>7}: {:>4} turns, late p50 {:5.1} ms, p95 {:5.1} ms, p99 {:5.1} ms, worst {:6.1} ms, over 33 ms {:>3}, over 100 ms {:>3}, busy {:4.0}%, in the step itself {:6.1} ms",
                done,
                at(0.5),
                at(0.95),
                at(0.99),
                gaps.last().copied().unwrap_or(0.),
                gaps.iter().filter(|g| **g > 33.).count(),
                gaps.iter().filter(|g| **g > 100.).count(),
                busy / long.as_millis() as f32 * 100.,
                s.5,
            );
            s.0 += 1;
            s.1 = std::time::Instant::now();
            s.2 = 0;
            s.5 = 0.;
            if s.0 >= phases.len() {
                let (used, taken) = rillune_core::memory::heap();
                println!("pace done in {:.1} s, heap {:.1} of {:.1} MB", began.elapsed().as_secs_f32(), used as f64 / 1048576., taken as f64 / 1048576.);
                let _ = slint::quit_event_loop();
            }
            return;
        }
        if since.elapsed() >= Duration::from_millis(u64::from(*every) * u64::from(done)) {
            s.2 += 1;
            drop(s);
            let t = std::time::Instant::now();
            act(&ui, done);
            let spent = t.elapsed().as_secs_f32() * 1000.;
            if spent > 30. {
                println!("pace {name:>7}: step {done} took {spent:.0} ms");
            }
            state.borrow_mut().5 += spent;
        }
    });
    Some((probe, driver))
}

/// Where a window that is measured or photographed is put, `RILLUNE_SLIM_AT=x,y` in the
/// screen's pixels, so that it can stand on a screen nobody is using.
pub fn place(ui: &AppWindow) {
    let Some((x, y)) = std::env::var("RILLUNE_SLIM_AT").ok().and_then(|t| {
        let (x, y) = t.split_once(',')?;
        Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
    }) else {
        return;
    };
    ui.window().set_position(slint::PhysicalPosition::new(x, y));
    if let Some((w, h)) = size() {
        ui.window().set_size(slint::LogicalSize::new(w, h));
    }
}

type TidalCheck = (&'static str, Box<dyn Fn(&AppWindow) -> Option<bool>>);

/// A row of the Settings page that is open, by its key.
fn pref(ui: &AppWindow, key: &str) -> Option<crate::Pref> {
    ui.global::<Prefs>().get_groups().iter().find_map(|g| g.rows.iter().find(|r| r.key == key))
}

/// TIDAL in the window: its pages, a song that may not be played, and its Settings.
fn tidal_checks() -> Vec<TidalCheck> {
    fn open(key: &'static str) -> Box<dyn Fn(&AppWindow) -> Option<bool>> {
        Box::new(move |ui| {
            ui.global::<Nav>().invoke_open("remote".into(), key.into());
            None
        })
    }
    fn shows(title: &'static str, kind: &'static str) -> Box<dyn Fn(&AppWindow) -> Option<bool>> {
        Box::new(move |ui| {
            let l = ui.global::<Lists>();
            Some(l.get_header_title() == title && l.get_header_kind() == kind && l.get_songs().row_count() > 0)
        })
    }
    fn set(key: &'static str, value: &'static str) -> impl Fn(&AppWindow) {
        move |ui| {
            ui.global::<Prefs>().set_tidal_client(value.into());
            ui.global::<Prefs>().invoke_set(key.into(), value.into());
        }
    }
    let said = |ui: &AppWindow| ui.global::<Nav>().get_toast();
    vec![
        ("the first screens are skipped", Box::new(|ui| {
            ui.global::<crate::Welcome>().invoke_skip();
            Some(!ui.global::<crate::Welcome>().get_shown())
        })),
        ("TIDAL chosen beside the search", Box::new(|ui| {
            ui.global::<crate::Sources>().invoke_pick_source(tidal::SOURCE.into());
            None
        })),
        ("the pill says that previews play", Box::new(|ui| Some(ui.global::<crate::Sources>().get_badge() == "Preview" && ui.global::<crate::Sources>().get_about().contains("30-second previews")))),
        ("a search on TIDAL", Box::new(|ui| {
            let lists = ui.global::<Lists>();
            lists.set_query("low suns".into());
            lists.invoke_search("low suns".into());
            ui.global::<Nav>().invoke_navigate(Page::Search);
            None
        })),
        ("it is on its way", Box::new(|_| None)),
        ("it finds songs and cards", Box::new(|ui| Some(ui.global::<Lists>().get_found_online().row_count() > 0 && ui.global::<Lists>().get_found_cards().row_count() > 0))),
        ("a TIDAL album", open("tidal:album:9")),
        ("it shows its songs", shows("Late Trains", "TIDAL album")),
        ("nothing of it is offered to be kept", Box::new(|ui| {
            // Not the record, from its menu, and not a song of it.
            let menu = ui.global::<Menu>();
            let offers = || menu.get_entries().iter().any(|e| e.what == "download" || e.what == "save" || e.text == "Keep" || e.text == "Download");
            menu.invoke_tile("remote".into(), "tidal:album:9".into());
            let record = menu.get_entries().row_count() > 0 && !offers();
            ui.global::<Lists>().invoke_menu("songs".into(), 0);
            let song = menu.get_entries().row_count() > 0 && !offers();
            menu.set_shown(false);
            Some(record && song && ui.global::<Lists>().get_page_tidal())
        })),
        ("a TIDAL artist", open("tidal:artist:5")),
        ("it shows songs and records", shows("The Low Suns", "TIDAL artist")),
        ("a TIDAL playlist", open("tidal:playlist:evening")),
        ("it shows its songs too", shows("Evening", "TIDAL playlist")),
        ("a TIDAL song's own page", open("tidal:track:100")),
        ("it shows the song, its record and songs like it", Box::new(|ui| {
            Some(shows("Late Trains", "TIDAL song")(ui) == Some(true) && ui.global::<Lists>().get_page_shelves().row_count() == 2)
        })),
        ("the player's download button says why it is not kept", Box::new(move |ui| {
            ui.global::<crate::Saving>().invoke_open();
            Some(!ui.global::<crate::Saving>().get_quick() && said(ui) == tidal::NOT_KEPT)
        })),
        ("a song that needs TIDAL's authorization is pressed", Box::new(|ui| {
            ui.global::<Lists>().invoke_play("songs".into(), 0);
            None
        })),
        ("it says so, with the way to TIDAL", Box::new(move |ui| {
            Some(said(ui) == tidal::NEEDS_AUTHORIZATION && ui.global::<Nav>().get_toast_action() == "Open in TIDAL" && ui.global::<Player>().get_from().contains("only in TIDAL") && !ui.global::<Player>().get_playing())
        })),
        ("a song of the listener's own plays after it", Box::new(|ui| {
            ui.global::<Nav>().invoke_navigate(Page::Library);
            ui.global::<Lists>().invoke_set_library_tab(0);
            if ui.global::<Lists>().get_songs().row_count() > 0 {
                ui.global::<Lists>().invoke_play("songs".into(), 0);
            }
            None
        })),
        ("the button still opens the song that was refused", Box::new(|ui| {
            // Offered for ten seconds, whatever plays by then.
            ui.global::<Nav>().invoke_toast_do();
            Some(crate::outside::would_open() == "https://tidal.com/browse/track/100")
        })),
        ("Settings, Music and services", Box::new(|ui| {
            ui.global::<Nav>().invoke_show_settings(true);
            ui.global::<Prefs>().invoke_turn(2);
            ui.global::<Prefs>().set_filter("TIDAL".into());
            ui.global::<Prefs>().invoke_search("TIDAL".into());
            Some(pref(ui, "tidal").is_some_and(|r| r.note.starts_with("Signed in.")) && pref(ui, "tidal_active").is_some_and(|r| r.note.ends_with("the default of this build")))
        })),
        ("a wrong client ID is refused under its name", Box::new(move |ui| {
            set("tidal_client", "not an id!")(ui);
            let kept = ui.global::<Prefs>().get_tidal_client() == "not an id!";
            Some(kept && pref(ui, "tidal_client").is_some_and(|r| r.on && r.note.contains("not a TIDAL client ID") && r.value.is_empty()) && tidal::signed_in())
        })),
        ("and so is an empty one", Box::new(move |ui| {
            set("tidal_client", "  ")(ui);
            Some(pref(ui, "tidal_client").is_some_and(|r| r.on && r.note == "Type a client ID first.") && tidal::signed_in())
        })),
        ("typing another one takes the error away", Box::new(move |ui| {
            ui.global::<Prefs>().set_tidal_client("Inv".into());
            ui.global::<Prefs>().invoke_set("tidal_client_typed".into(), "".into());
            let kept = ui.global::<Prefs>().get_tidal_client() == "Inv";
            Some(kept && pref(ui, "tidal_client").is_some_and(|r| !r.on && r.note.starts_with("Your own")))
        })),
        ("another one is saved, and signs out", Box::new(move |ui| {
            set("tidal_client", " InventedForATest01 ")(ui);
            Some(
                pref(ui, "tidal_client").is_some_and(|r| !r.on && r.value == "InventedForATest01" && r.action2 == "Restore default")
                    && pref(ui, "tidal_active").is_some_and(|r| r.note == "InventedForATest01 · set by you, above")
                    && pref(ui, "tidal").is_some_and(|r| r.note.starts_with("Not signed in.") && r.action == "Sign in")
                    && ui.global::<Prefs>().get_tidal_client() == "InventedForATest01"
                    && said(ui).contains("Sign in to TIDAL again")
                    && !tidal::signed_in()
                    && !rillune_core::store::data_dir().join("tidal.json").exists()
                    && ui.global::<Lists>().get_source() != tidal::SOURCE
                    && ui.global::<crate::Sources>().get_rows().iter().all(|r| r.name != tidal::SOURCE),
            )
        })),
        ("an empty one now says how to go back", Box::new(move |ui| {
            set("tidal_client", "")(ui);
            Some(pref(ui, "tidal_client").is_some_and(|r| r.on && r.note == "Type a client ID, or press Restore default." && r.action2 == "Restore default"))
        })),
        ("Restore default brings back the build's own", Box::new(move |ui| {
            set("tidal_client_default", "")(ui);
            Some(pref(ui, "tidal_client").is_some_and(|r| r.value.is_empty() && r.action2.is_empty()) && pref(ui, "tidal_active").is_some_and(|r| r.note.ends_with("the default of this build")))
        })),
        ("Settings close", Box::new(|ui| {
            ui.global::<Nav>().invoke_show_settings(false);
            Some(!ui.global::<Nav>().get_settings_shown())
        })),
    ]
}

/// Checks that need the window itself, `RILLUNE_SLIM_HUNT=1`: each step does something the
/// way a listener would, and the next says whether the window answered as it should.
pub fn hunt(ui: &AppWindow) -> Option<slint::Timer> {
    use slint::platform::{Key, WindowEvent as E};
    let dir = PathBuf::from(std::env::var_os("RILLUNE_SLIM_HUNT")?);
    let _ = std::fs::create_dir_all(&dir);
    fn key(ui: &AppWindow, text: SharedString) {
        let _ = ui.window().try_dispatch_event(E::KeyPressed { text: text.clone() });
        let _ = ui.window().try_dispatch_event(E::KeyReleased { text });
    }
    fn page(ui: &AppWindow) -> Page {
        ui.global::<Nav>().get_page()
    }
    type Check = (&'static str, Box<dyn Fn(&AppWindow) -> Option<bool>>);
    let volume = Rc::new(Cell::new(0f32));
    let v = volume.clone();
    let w = volume.clone();
    fn pictured(ui: &AppWindow) -> Vec<u8> {
        ui.window().take_snapshot().map(|shot| shot.as_bytes().to_vec()).unwrap_or_default()
    }
    // Over the middle of the window, and over what is seen of the sidebar beside Settings.
    fn places(ui: &AppWindow) -> [slint::LogicalPosition; 2] {
        let size = ui.window().size().to_logical(ui.window().scale_factor());
        [slint::LogicalPosition::new(50., size.height * 0.6), slint::LogicalPosition::new(size.width * 0.5, size.height * 0.6)]
    }
    fn wheel(ui: &AppWindow, turned: f32) {
        for position in places(ui) {
            let _ = ui.window().try_dispatch_event(E::PointerMoved { position });
            let _ = ui.window().try_dispatch_event(E::PointerScrolled { position, delta_x: 0., delta_y: turned });
        }
    }
    let mut checks: Vec<Check> = vec![
        ("library", Box::new(|ui| {
            ui.global::<Nav>().invoke_navigate(Page::Library);
            ui.global::<Lists>().invoke_set_library_tab(0);
            None
        })),
        ("a song's menu opens", Box::new(|ui| {
            ui.global::<Menu>().set_x(500.);
            ui.global::<Menu>().set_y(300.);
            ui.global::<Lists>().invoke_menu("songs".into(), 0);
            Some(ui.global::<Menu>().get_shown())
        })),
        ("Esc closes it", Box::new(move |ui| {
            v.set(ui.global::<Player>().get_volume());
            key(ui, Key::Escape.into());
            Some(!ui.global::<Menu>().get_shown())
        })),
        ("the keys still answer after it: M mutes", Box::new(move |ui| {
            key(ui, "m".into());
            Some(ui.global::<Player>().get_volume() != w.get())
        })),
        ("and M again unmutes", Box::new(|ui| {
            let before = ui.global::<Player>().get_volume();
            key(ui, "m".into());
            Some(ui.global::<Player>().get_volume() != before)
        })),
        ("home", Box::new(|ui| {
            ui.global::<Nav>().invoke_navigate(Page::Home);
            Some(page(ui) == Page::Home)
        })),
        ("an album from the library", Box::new(|ui| {
            ui.global::<Nav>().invoke_navigate(Page::Library);
            ui.global::<Lists>().invoke_set_library_tab(1);
            let key = ui.global::<Lists>().get_grid().row_data(0).map(|t| t.key)?;
            ui.global::<Nav>().invoke_open("album".into(), key);
            Some(page(ui) == Page::Collection)
        })),
        ("back is the library", Box::new(|ui| {
            ui.global::<Nav>().invoke_back();
            Some(page(ui) == Page::Library)
        })),
        ("back again is home", Box::new(|ui| {
            ui.global::<Nav>().invoke_back();
            Some(page(ui) == Page::Home)
        })),
        ("forward twice is the album", Box::new(|ui| {
            ui.global::<Nav>().invoke_forward();
            ui.global::<Nav>().invoke_forward();
            Some(page(ui) == Page::Collection && ui.global::<Lists>().get_header_kind() == "Album")
        })),
        ("the lyrics, and Esc", Box::new(|ui| {
            key(ui, "f".into());
            Some(page(ui) == Page::Lyrics)
        })),
        ("Esc leaves them for the album", Box::new(|ui| {
            key(ui, Key::Escape.into());
            Some(page(ui) == Page::Collection)
        })),
        ("Settings opens with Ctrl+,", Box::new(|ui| {
            ui.global::<Nav>().invoke_show_settings(true);
            Some(ui.global::<Nav>().get_settings_shown())
        })),
        ("Esc closes Settings", Box::new(|ui| {
            key(ui, Key::Escape.into());
            Some(!ui.global::<Nav>().get_settings_shown())
        })),
        ("Browse's Settings opens Settings over the page", Box::new(|ui| {
            let before = page(ui);
            ui.global::<Nav>().invoke_navigate(Page::Settings);
            Some(ui.global::<Nav>().get_settings_shown() && page(ui) == before)
        })),
        ("and Esc closes it again", Box::new(|ui| {
            key(ui, Key::Escape.into());
            Some(!ui.global::<Nav>().get_settings_shown())
        })),
    ];
    // Well inside a song: on the line between two, either of them may be the one pointed at.
    fn over(ui: &AppWindow) -> slint::LogicalPosition {
        slint::LogicalPosition::new(places(ui)[1].x, places(ui)[1].y + 20.)
    }
    // The wheel over Settings: it scrolls what is longer than the card, and never the page behind.
    checks.push(("the songs, with the pointer over them", Box::new(|ui| {
        ui.global::<Nav>().invoke_navigate(Page::Library);
        ui.global::<Lists>().invoke_set_library_tab(0);
        let _ = ui.window().try_dispatch_event(E::PointerMoved { position: over(ui) });
        None
    })));
    let page = Rc::new(std::cell::RefCell::new(Vec::<u8>::new()));
    let card = Rc::new(std::cell::RefCell::new(Vec::<u8>::new()));
    // Shortcuts alone has less than the card has room for, in a window that is not low.
    for (tab, (scrolls, turned, still)) in [
        (true, "the wheel scrolls Look", "and not the page behind Look"),
        (true, "the wheel scrolls Sound", "and not the page behind Sound"),
        (true, "the wheel scrolls Music and services", "and not the page behind Music and services"),
        (false, "the wheel leaves Shortcuts as it is", "and the page behind Shortcuts too"),
        (true, "the wheel scrolls About", "and not the page behind About"),
    ].into_iter().enumerate() {
        let (p, c) = (page.clone(), card.clone());
        checks.push(("a tab of Settings", Box::new(move |ui| {
            p.replace(pictured(ui));
            ui.global::<Nav>().invoke_show_settings(true);
            ui.global::<Prefs>().invoke_turn(tab as i32);
            let _ = ui.window().try_dispatch_event(E::PointerMoved { position: over(ui) });
            None
        })));
        checks.push(("the wheel is turned", Box::new(move |ui| {
            c.replace(pictured(ui));
            wheel(ui, -120.);
            None
        })));
        let c = card.clone();
        checks.push((turned, Box::new(move |ui| {
            let moved = *c.borrow() != pictured(ui);
            // On to its end, and past it in the next step.
            wheel(ui, -9000.);
            let low = ui.window().size().to_logical(ui.window().scale_factor()).height < 800.;
            Some(moved == (scrolls || low))
        })));
        checks.push(("Settings closes", Box::new(|ui| {
            wheel(ui, -240.);
            key(ui, Key::Escape.into());
            Some(!ui.global::<Nav>().get_settings_shown())
        })));
        // The card is still under the pointer while it fades.
        checks.push(("the pointer is over the songs again", Box::new(|ui| {
            let _ = ui.window().try_dispatch_event(E::PointerMoved { position: over(ui) });
            None
        })));
        let p = page.clone();
        checks.push((still, Box::new(move |ui| Some(!p.borrow().is_empty() && *p.borrow() == pictured(ui)))));
    }
    // The heart of a song that is not liked shows under the pointer, and stays to be pressed.
    let heart = |ui: &AppWindow| slint::LogicalPosition::new(ui.window().size().to_logical(ui.window().scale_factor()).width - 112., 224.);
    let liked = |ui: &AppWindow| ui.global::<Lists>().get_songs().row_data(0).is_some_and(|s| s.liked);
    checks.extend::<Vec<Check>>(vec![
        ("the pointer comes to a heart", Box::new(move |ui| {
            let at = heart(ui);
            let _ = ui.window().try_dispatch_event(E::PointerMoved { position: slint::LogicalPosition::new(at.x - 200., at.y) });
            let _ = ui.window().try_dispatch_event(E::PointerMoved { position: at });
            None
        })),
        ("moves on it", Box::new(move |ui| {
            let at = heart(ui);
            let _ = ui.window().try_dispatch_event(E::PointerMoved { position: slint::LogicalPosition::new(at.x + 2., at.y) });
            None
        })),
        ("and presses it: the song is liked", Box::new(move |ui| {
            let (position, button) = (heart(ui), slint::platform::PointerEventButton::Left);
            let before = liked(ui);
            let _ = ui.window().try_dispatch_event(E::PointerPressed { position, button });
            let _ = ui.window().try_dispatch_event(E::PointerReleased { position, button });
            // Where the songs reach to the window's edge, which is where the heart was looked for.
            (!before && ui.window().size().to_logical(ui.window().scale_factor()).width == 1100.).then(|| liked(ui))
        })),
    ]);
    // A page is left halfway down, and come back to.
    let down = Rc::new(Cell::new(0f32));
    let (d, e) = (down.clone(), down);
    checks.extend::<Vec<Check>>(vec![
        ("the songs are scrolled", Box::new(|ui| {
            wheel(ui, -400.);
            None
        })),
        ("another list starts at its top", Box::new(move |ui| {
            d.set(ui.global::<crate::Scrolled>().get_now());
            ui.global::<Nav>().invoke_navigate(Page::Liked);
            Some(d.get() < -100.)
        })),
        ("and Back finds the songs where they were", Box::new(move |ui| {
            let top = ui.global::<crate::Scrolled>().get_now();
            ui.global::<Nav>().invoke_back();
            Some(top == 0.)
        })),
        ("as far down as before", Box::new(move |ui| Some((ui.global::<crate::Scrolled>().get_now() - e.get()).abs() < 1.))),
        // A layer over the page: its keys do nothing to what lies behind, and come back after.
        ("the sound settings open", Box::new(|ui| {
            ui.global::<crate::Sound>().set_shown(true);
            None
        })),
        ("M does not mute under them", Box::new(|ui| {
            let before = ui.global::<Player>().get_volume();
            key(ui, "m".into());
            let same = ui.global::<Player>().get_volume() == before;
            key(ui, Key::Escape.into());
            Some(same && !ui.global::<crate::Sound>().get_shown())
        })),
        ("and mutes once they are closed", Box::new(|ui| {
            let before = ui.global::<Player>().get_volume();
            key(ui, "m".into());
            let muted = ui.global::<Player>().get_volume() != before;
            key(ui, "m".into());
            Some(muted)
        })),
        ("the slash goes to the search", Box::new(|ui| {
            key(ui, "/".into());
            None
        })),
        ("which types and does not mute", Box::new(|ui| {
            let typing = ui.global::<Nav>().get_typing();
            key(ui, Key::Escape.into());
            Some(typing)
        })),
    ]);
    if crate::new_shots::only() {
        checks.clear();
    }
    checks.extend(crate::new_shots::checks());
    // Only with the stand-in for TIDAL (`examples/tidal_stand_in.rs`): they sign out of it, and
    // are never run on a sign-in of the listener's own.
    if tidal::signed_in() && tidal::Account::load(&rillune_core::store::data_dir()).is_some_and(|a| a.user == "stand-in") {
        // Without a library to look at, only these.
        if std::env::var_os("RILLUNE_SLIM_TIDAL").is_some() {
            checks.clear();
        }
        checks.extend(tidal_checks());
    }
    let at = Cell::new(0usize);
    let failed = Cell::new(0usize);
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(700), move || {
        let Some(ui) = weak.upgrade() else { return };
        let i = at.get();
        at.set(i + 1);
        let Some((name, check)) = checks.get(i) else {
            println!("hunt: {} of {} checks failed", failed.get(), checks.len());
            let _ = slint::quit_event_loop();
            return;
        };
        if i > 0 && dir.is_dir() {
            save(&ui, &dir.join(format!("hunt-{i:02}.png")));
        }
        match check(&ui) {
            Some(true) => println!("hunt ok    {name}"),
            Some(false) => {
                failed.set(failed.get() + 1);
                println!("hunt FAILED {name}");
            }
            None => println!("hunt       {name}"),
        }
    });
    Some(timer)
}
