//! The first launch: five short screens, each of which can be skipped. And after an
//! update, a card that says what is new, once.

use crate::{App, AppWindow, Nav, Page, Tile, View, covers, shared, show, tile_at, tiles};
use rillune_core::{
    model::Track,
    source::{Card, Filter, Kind, ytm},
    work::Ticket,
};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Default)]
pub(crate) struct Welcome {
    /// Artists on offer, and the names of those picked.
    offered: Vec<Card>,
    picked: Vec<String>,
    asked: u64,
    /// What the listener wanted to do once they are in.
    then: String,
}

/// What opens over the window when it first opens: the welcome for someone new, what is
/// new for someone who was here before this version.
pub(crate) fn begin(ui: &AppWindow, app: &mut App) {
    let version = env!("CARGO_PKG_VERSION");
    ui.global::<crate::Welcome>().set_tidal(rillune_core::source::tidal::OFFERED);
    if std::env::var_os("RILLUNE_SLIM_SHOTS").is_some() || part(&app.slim.seen) == part(version) {
        return;
    }
    let known = app.store.count().unwrap_or(0) > 0 || !app.store.history().unwrap_or_default().is_empty();
    let g = ui.global::<crate::Welcome>();
    if known || !app.settings.first_run {
        g.set_news(true);
    } else {
        open(ui, app);
    }
    app.slim.seen = version.into();
    app.settings.first_run = false;
    app.save();
}

/// The five screens, from the first.
pub(crate) fn open(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<crate::Welcome>();
    g.set_step(0);
    g.set_query(shared(""));
    g.set_shown(true);
    app.welcome.picked.clone_from(&app.home.kept.picked);
    fill(ui, app);
}

fn fill(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<crate::Welcome>();
    let cards = app.welcome.offered.clone();
    let list: Vec<Tile> = cards
        .iter()
        .take(10)
        .map(|c| {
            let t = Track { id: format!("card:{}", c.id), thumbnail: c.thumbnail.clone(), ..Track::default() };
            app.want_art([&t]);
            let mut x = tile_at(app, &c.title, "", app.cover_of(&t).as_deref(), "artist", &c.id, covers::STATS);
            x.current = app.welcome.picked.contains(&c.title);
            x
        })
        .collect();
    g.set_artists(tiles(list));
    g.set_picked(app.welcome.picked.len() as i32);
}
/// A picture of an artist has come.
pub(crate) fn refresh(ui: &AppWindow, app: &mut App) {
    if ui.global::<crate::Welcome>().get_shown() && ui.global::<crate::Welcome>().get_step() == 4 {
        fill(ui, app);
    }
}

/// Artists to pick from: those many listen to, or those a search finds.
fn look(app: &mut App, words: String) {
    app.welcome.asked += 1;
    let asked = app.welcome.asked;
    if app.settings.offline {
        return;
    }
    app.prefs.away(move || {
        let ticket = Ticket::detached();
        let cards: Vec<Card> = if words.trim().is_empty() {
            let artists = |country: &str| -> Vec<Card> {
                let mut all: Vec<Card> = Vec::new();
                for c in ytm::charts(country, &ticket).unwrap_or_default().into_iter().flat_map(|s| s.cards).filter(|c| c.kind == Kind::Artist) {
                    if !all.iter().any(|x| x.id == c.id) {
                        all.push(c);
                    }
                }
                all
            };
            let country = rillune_core::library::country();
            let here = if country.is_empty() { Vec::new() } else { artists(&country) };
            // A country without charts of its own is answered with the world's, which are
            // those of its largest countries and say little to anybody else.
            let of = |a: &[Card]| a.iter().take(8).map(|c| c.id.clone()).collect::<Vec<_>>();
            if here.is_empty() || of(&here) == of(&artists("ZZ")) { artists("US") } else { here }
        } else {
            ytm::search(&words, Filter::Artists, &ticket).map(|f| f.cards.into_iter().filter(|c| c.kind == Kind::Artist).collect()).unwrap_or_default()
        };
        Box::new(move |ui, app| {
            if app.welcome.asked == asked && !cards.is_empty() {
                app.welcome.offered = cards;
                fill(ui, app);
            }
        })
    });
}

fn end(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<crate::Welcome>();
    g.set_shown(false);
    app.welcome.asked += 1;
    if app.home.kept.picked != app.welcome.picked {
        app.home.kept.picked.clone_from(&app.welcome.picked);
        // Today's are made with them, at once.
        app.home.kept.day = 0;
        app.home.again();
        let data = app.data.clone();
        app.home.kept.save(&data);
    }
    app.welcome.offered.clear();
    app.save();
    show(ui, app, View { page: Page::Home, collection: None });
    match std::mem::take(&mut app.welcome.then).as_str() {
        "link" => later(ui, |ui| ui.global::<Nav>().invoke_import()),
        "server" => later(ui, |ui| {
            ui.global::<Nav>().invoke_show_settings(true);
            ui.global::<crate::Prefs>().invoke_turn(2);
        }),
        _ => {}
    }
}
fn later(ui: &AppWindow, then: fn(&AppWindow)) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        if let Some(ui) = weak.upgrade() {
            then(&ui);
        }
    });
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<crate::Welcome>();
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_go(move |step| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let g = ui.global::<crate::Welcome>();
        if step > 4 {
            end(&ui, &mut app);
            return;
        }
        g.set_step(step.max(0));
        if step == 4 && app.welcome.offered.is_empty() {
            look(&mut app, String::new());
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_skip(move || {
        let Some(ui) = weak.upgrade() else { return };
        end(&ui, &mut a.borrow_mut());
    });
    let a = app.clone();
    let typed = Rc::new(slint::Timer::default());
    g.on_search(move |text| {
        let (a, text) = (a.clone(), text.to_string());
        typed.start(slint::TimerMode::SingleShot, Duration::from_millis(300), move || {
            if let Ok(mut app) = a.try_borrow_mut() {
                look(&mut app, text.clone());
            }
        });
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_pick(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let Some(name) = app.welcome.offered.get(i.max(0) as usize).map(|c| c.title.clone()) else { return };
        match app.welcome.picked.iter().position(|p| *p == name) {
            Some(at) => {
                app.welcome.picked.remove(at);
            }
            None => app.welcome.picked.push(name),
        }
        fill(&ui, &mut app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_wants(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<crate::Welcome>();
        let mut app = a.borrow_mut();
        app.welcome.then = if app.welcome.then == what.as_str() { String::new() } else { what.to_string() };
        g.set_then(shared(&app.welcome.then));
    });
}

/// What is new is told of a new version, and not again of one that only mends it: 0.3 of 0.3.1.
fn part(version: &str) -> &str {
    version.rsplit_once('.').map_or(version, |(part, _)| part)
}
