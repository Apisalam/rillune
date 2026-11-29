//! A tour of every page in Dark and Light, saved as PNGs, for comparing performance
//! mode with the GPUI window side by side. Set `RILLUNE_SLIM_SHOTS=<folder>` (with
//! `RILLUNE_DATA_DIR` pointing at a copy of the library: the tour changes the colour
//! mode and the library tab as it goes). The window renders each page itself through
//! `Window::take_snapshot`, so nothing has to drive the mouse or keyboard.

use crate::{AppWindow, Lists, Nav, Page, Prefs, SongMenu, Sound};
use slint::{ComponentHandle, Model, SharedString};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

type Step = (&'static str, Box<dyn Fn(&AppWindow)>);

fn go(page: Page) -> Box<dyn Fn(&AppWindow)> {
    Box::new(move |ui| ui.global::<Nav>().invoke_navigate(page))
}

fn first_key(ui: &AppWindow, artists: bool) -> Option<SharedString> {
    let lists = ui.global::<Lists>();
    let model = if artists { lists.get_artists() } else { lists.get_albums() };
    model.row_data(0).map(|t| t.key)
}

fn steps() -> Vec<Step> {
    let query = std::env::var("RILLUNE_SLIM_QUERY").unwrap_or_else(|_| "love".into());
    let mut all: Vec<Step> = Vec::new();
    for mode in ["Dark", "Light"] {
        let m = mode;
        all.push(("mode", Box::new(move |ui| ui.global::<Prefs>().invoke_set("color_mode".into(), m.into()))));
        all.push(("home", go(Page::Home)));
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
        all.push(("stats", go(Page::Stats)));
        all.push((
            "menu",
            Box::new(|ui| {
                let menu = ui.global::<SongMenu>();
                menu.set_x(700.);
                menu.set_y(420.);
                ui.global::<Lists>().invoke_menu("songs".into(), 0);
            }),
        ));
        all.push((
            "sound",
            Box::new(|ui| {
                ui.global::<SongMenu>().set_shown(false);
                ui.global::<Sound>().set_shown(true);
            }),
        ));
        all.push(("unrail", Box::new(|ui| ui.global::<Sound>().set_shown(false))));
        all.push(("queue", go(Page::Queue)));
        all.push(("lyrics", go(Page::Lyrics)));
        all.push(("settings", go(Page::Settings)));
        all.push((
            "rail",
            Box::new(|ui| {
                ui.global::<Nav>().invoke_navigate(Page::Home);
                ui.global::<Nav>().invoke_toggle_sidebar();
            }),
        ));
        all.push(("unrail", Box::new(|ui| ui.global::<Nav>().invoke_toggle_sidebar())));
    }
    all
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
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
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
