//! A playlist's own page: finding in it and for it, what would suit it, choosing several
//! songs and moving them; and the Stats page.

use crate::{App, AppWindow, Lists, Nav, Page, Stats, menus::{self, open_playlist}, named, covers, plural, shared, tile_at, tiles, wake};
use rillune_core::{
    library::kept_thumbnail,
    model::Track,
    playlist,
    seek::{Found, Seek},
    stats,
    work::Ticket,
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

pub(crate) struct List {
    id: Option<i64>,
    name: String,
    /// Its songs, each with its place in what is kept.
    all: Vec<(usize, Track)>,
    /// Which of them the search leaves, by their place in `all`.
    left: Vec<usize>,
    words: String,
    typed: u64,
    find: Seek,
    /// What is suggested, beside the search's answers, and what has been.
    ideas: Vec<Track>,
    shown: HashMap<i64, HashSet<String>>,
    asked: u64,
    /// Where a choice of several songs started.
    anchor: usize,
}

impl List {
    pub(crate) fn new() -> Self {
        Self {
            id: None,
            name: String::new(),
            all: Vec::new(),
            left: Vec::new(),
            words: String::new(),
            typed: 0,
            find: Seek::new(wake),
            ideas: Vec::new(),
            shown: HashMap::new(),
            asked: 0,
            anchor: 0,
        }
    }
    pub(crate) fn kept(&self) -> usize {
        self.find.kept() + self.shown.values().map(HashSet::len).sum::<usize>()
    }
    /// The places, in what is kept, of these rows.
    pub(crate) fn places(&self, rows: &[usize]) -> Vec<usize> {
        rows.iter().filter_map(|r| self.left.get(*r)).filter_map(|i| self.all.get(*i)).map(|(place, _)| *place).collect()
    }
}

/// Show a playlist. The songs the page lists are those its search leaves.
pub(crate) fn load(ui: &AppWindow, app: &mut App, id: i64, name: &str) -> Vec<Track> {
    let other = app.list.id != Some(id);
    app.list.all = app.store.placed_playlist(id).unwrap_or_default();
    app.list.name = name.to_owned();
    if other {
        app.list.id = Some(id);
        app.list.words.clear();
        app.list.ideas.clear();
        app.list.find.cancel();
        app.ideas.set(Vec::new());
        let lists = ui.global::<Lists>();
        lists.set_find(shared(""));
        lists.set_drag_from(-1);
        // Once the page is up: the songs come first.
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(40), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Lists>().invoke_more_ideas();
            }
        });
    }
    heading(ui, app);
    app.list.all.iter().map(|(_, t)| t.clone()).collect()
}

/// Put the songs the search leaves into the page.
pub(crate) fn fill(app: &mut App) {
    let all: Vec<Track> = app.list.all.iter().map(|(_, t)| t.clone()).collect();
    app.list.left = if app.list.words.is_empty() { (0..all.len()).collect() } else { playlist::find(&all, &app.list.words) };
    let left = app.list.left.iter().map(|i| all[*i].clone()).collect();
    app.songs.set(left);
}

fn heading(ui: &AppWindow, app: &App) {
    let lists = ui.global::<Lists>();
    let (title, note) = match (app.list.words.is_empty(), app.list.all.is_empty()) {
        (false, _) => (format!("From {}", app.settings.music_source), String::new()),
        (_, true) => ("Recommended".into(), "This playlist is empty. These are based on its name and what you listen to.".into()),
        _ => ("Recommended".into(), "Based on what is in this playlist".into()),
    };
    lists.set_ideas_title(shared(&title));
    lists.set_ideas_note(shared(&note));
}

fn put_ideas(app: &mut App, tracks: Vec<Track>) {
    let dir = app.data.join("covers");
    let tracks: Vec<Track> = tracks
        .into_iter()
        .map(|mut t| {
            if !t.cover.as_ref().is_some_and(|c| c.is_file()) {
                t.cover = kept_thumbnail(&t, &dir);
            }
            t
        })
        .collect();
    app.ideas.set(tracks);
    app.ideas.set_playing(&app.last_track);
    let shown = app.ideas.tracks();
    app.want_art(shown.iter());
}

/// Ask for ten songs that would suit the playlist.
fn suggest(ui: &AppWindow, app: &mut App) {
    let Some(id) = app.list.id else { return };
    app.list.asked += 1;
    let asked = app.list.asked;
    ui.global::<Lists>().set_ideas_busy(true);
    let tracks: Vec<Track> = app.list.all.iter().map(|(_, t)| t.clone()).collect();
    let mut seeds = playlist::seeds(&tracks, &mut fastrand::Rng::new());
    if tracks.is_empty() {
        seeds = app.store.history().unwrap_or_default().into_iter().filter(|t| !t.blocked).take(4).collect();
    }
    let pool = app.store.radio_pool(300).unwrap_or_default();
    let (name, online, blocked) = (app.list.name.clone(), !app.settings.offline, app.settings.blocked_artists.clone());
    let shown = app.list.shown.get(&id).cloned().unwrap_or_default();
    app.prefs.away(move || {
        let lists = playlist::gather(tracks.is_empty().then_some(name.as_str()), &seeds, &pool, online, &Ticket::detached());
        let mut round = playlist::pick(lists.clone(), &tracks, &shown, &blocked, playlist::IDEAS);
        // Everything has been shown: begin again rather than show nothing.
        let again = round.is_empty() && !shown.is_empty();
        if again {
            round = playlist::pick(lists, &tracks, &HashSet::new(), &blocked, playlist::IDEAS);
        }
        Box::new(move |ui, app| {
            if app.list.asked != asked || app.list.id != Some(id) {
                return;
            }
            // What was suggested for the playlists of this evening, not of the year.
            if app.list.shown.len() > 12 && !app.list.shown.contains_key(&id) {
                app.list.shown.clear();
            }
            let shown = app.list.shown.entry(id).or_default();
            if again {
                shown.clear();
            }
            shown.extend(round.iter().map(playlist::mark));
            app.list.ideas = round;
            ui.global::<Lists>().set_ideas_busy(false);
            if app.list.words.is_empty() {
                let ideas = app.list.ideas.clone();
                put_ideas(app, ideas);
                heading(ui, app);
            }
        })
    });
}

/// What the search of a playlist has found on the service.
pub(crate) fn found(ui: &AppWindow, app: &mut App) {
    while let Some(Found { query, tracks, more }) = app.list.find.next() {
        if query != app.list.words {
            continue;
        }
        let lists = ui.global::<Lists>();
        lists.set_ideas_busy(more);
        match tracks {
            Ok(tracks) => {
                let inside: Vec<Track> = app.list.all.iter().map(|(_, t)| t.clone()).collect();
                let have: HashSet<String> = inside.iter().map(playlist::mark).collect();
                let new: Vec<Track> = tracks.into_iter().filter(|t| !t.blocked && !have.contains(&playlist::mark(t))).take(20).collect();
                lists.set_ideas_note(shared(if new.is_empty() && !more { "Nothing more found there." } else { "" }));
                put_ideas(app, new);
            }
            Err(e) => lists.set_ideas_note(shared(&rillune_core::provider::explain(&e))),
        }
    }
}

pub(crate) fn unchoose(ui: &AppWindow, app: &App) {
    app.songs.choose(&[]);
    app.up_next.choose(&[]);
    ui.global::<Lists>().set_chosen(0);
}

/// Take songs out of the playlist that is open, for as long as Undo stands there.
pub(crate) fn leave(ui: &AppWindow, app: &mut App, rows: &[usize]) {
    if app.view.page == Page::Queue {
        let start = app.engine.state().queue.current.map_or(0, |c| c + 1);
        let mut q = app.engine.state().queue.as_ref().clone();
        for r in rows.iter().rev() {
            q.remove(start + r);
        }
        unchoose(ui, app);
        ui.global::<Nav>().invoke_say(shared(&format!("{} out of the queue.", plural(rows.len(), "song"))));
        let _ = app.engine.send(rillune_core::audio::Command::Queue(q));
        return;
    }
    let Some(id) = open_playlist(app) else { return };
    let places = app.list.places(rows);
    if places.is_empty() {
        return;
    }
    let kept = app.store.kept_playlist(id).ok();
    match app.store.drop_from_playlist(id, &places) {
        Ok(()) => {
            let words = match (places.len(), app.songs.get(rows[0])) {
                (1, Some(t)) => format!("{} is out of the playlist.", t.title),
                (n, _) => format!("{} are out of the playlist.", plural(n, "song")),
            };
            unchoose(ui, app);
            menus::again(ui, app);
            menus::undoable(ui, app, id, kept, &words);
        }
        Err(e) => ui.global::<Nav>().invoke_say(shared(&crate::unsaved(e))),
    }
}

/// Move songs of the playlist that is open before the row at `to`.
pub(crate) fn shift(ui: &AppWindow, app: &mut App, rows: &[usize], to: usize) {
    let Some(id) = open_playlist(app) else { return };
    if !app.list.words.is_empty() {
        return;
    }
    let places = app.list.places(rows);
    let before = app.list.all.get(to).map_or_else(|| app.list.all.last().map_or(0, |(p, _)| p + 1), |(p, _)| *p);
    if let Err(e) = app.store.move_in_playlist(id, &places, before) {
        ui.global::<Nav>().invoke_say(shared(&crate::unsaved(e)));
    }
    unchoose(ui, app);
    menus::again(ui, app);
}

/// Move songs of the queue, counted from the one that comes next, before the row at `to`.
fn queue_move(ui: &AppWindow, app: &mut App, rows: &[usize], to: usize) {
    let mut q = app.engine.state().queue.as_ref().clone();
    let start = q.current.map_or(0, |c| c + 1);
    reorder(&mut q.tracks, start, rows, to);
    unchoose(ui, app);
    let _ = app.engine.send(rillune_core::audio::Command::Queue(q));
}
/// The rows counted from `start`, put together before the one at `to`.
fn reorder<T>(all: &mut Vec<T>, start: usize, rows: &[usize], to: usize) {
    let wanted: Vec<usize> = rows.iter().map(|r| start + r).filter(|r| *r < all.len()).collect();
    let before = wanted.iter().filter(|r| **r < start + to).count();
    let moved: Vec<T> = wanted.iter().rev().map(|r| all.remove(*r)).collect();
    let at = (start + to).saturating_sub(before).min(all.len());
    for t in moved {
        all.insert(at, t);
    }
}

// ---------------------------------------------------------------------- stats

pub(crate) fn load_stats(ui: &AppWindow, app: &mut App) {
    let range = stats::RANGES.iter().position(|(name, _)| *name == app.slim.stats).unwrap_or(0);
    let report = stats::report(&app.data, stats::RANGES[range].0, rillune_core::integrations::unix_now());
    let s = ui.global::<Stats>();
    s.set_range(range as i32);
    s.set_plays(shared(&crate::grouped(report.plays as usize)));
    let hours = report.seconds / 3600.;
    s.set_listening(shared(&if hours >= 1. { format!("{hours:.1} h") } else { format!("{} min", (report.seconds / 60.).round() as u64) }));
    s.set_songs(shared(&crate::grouped(report.distinct_songs)));
    s.set_artists(shared(&crate::grouped(report.distinct_artists)));
    let ranged = stats::RANGES[range].1.is_some();
    s.set_note(shared(&match report.logged_from {
        Some(from) if ranged => format!(
            "Counted play by play since {}. Before that, a song counts here if you last played it in this time.",
            in_words(&stats::date(from.max(0) as u64))
        ),
        None if ranged => "Counted play by play from today on. Until then, a song counts here if you last played it in this time.".into(),
        _ => "Every play the library has counted.".into(),
    }));
    let artists: Vec<_> = report
        .artists
        .into_iter()
        .filter(|(name, _, _)| named(name))
        .take(12)
        .enumerate()
        .map(|(i, (name, n, cover))| {
            let cover = cover.or_else(|| crate::group_cover(app, "Artist", &name));
            tile_at(app, &format!("{}. {name}", i + 1), &plural(n as usize, "play"), cover.as_deref(), "artist", &name, covers::STATS)
        })
        .collect();
    s.set_top(tiles(artists));
    let rows: Vec<Track> = report
        .songs
        .into_iter()
        .map(|(mut t, n)| {
            t.plays = n;
            t
        })
        .collect();
    app.want_art(rows.iter());
    app.songs.set(rows);
}

// ---------------------------------------------------------------------- wiring

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let lists = ui.global::<Lists>();
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_choose(move |list, i, ctrl, range| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if list != "songs" && list != "up-next" {
            return;
        }
        let model = app.model(list.as_str());
        let i = i.max(0) as usize;
        let mut now = model.chosen();
        if range {
            let (from, to) = (app.list.anchor.min(i), app.list.anchor.max(i));
            now = if ctrl { now.into_iter().chain(from..=to).collect() } else { (from..=to).collect() };
        } else if ctrl {
            match now.iter().position(|x| *x == i) {
                Some(at) => {
                    now.remove(at);
                }
                None => now.push(i),
            }
            app.list.anchor = i;
        } else {
            now = vec![i];
            app.list.anchor = i;
        }
        model.choose(&now);
        ui.global::<Lists>().set_chosen(model.chosen().len() as i32);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_choose_all(move || {
        let Some(ui) = weak.upgrade() else { return };
        let app = a.borrow();
        if matches!(app.view.page, Page::Collection | Page::Liked | Page::Recent) {
            let n = app.songs.tracks().len();
            app.songs.choose(&(0..n).collect::<Vec<_>>());
            ui.global::<Lists>().set_chosen(n as i32);
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_with_chosen(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let list = if app.view.page == Page::Queue { "up-next" } else { "songs" };
        let rows = app.model(list).chosen();
        match what.as_str() {
            "none" => unchoose(&ui, &app),
            "leave" => leave(&ui, &mut app, &rows),
            what => menus::many(&ui, &mut app, list, &rows, what),
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_shift(move |from, to| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let (from, to) = (from.max(0) as usize, to.max(0) as usize);
        if app.view.page == Page::Queue {
            let chosen = app.up_next.chosen();
            let rows = if chosen.contains(&from) { chosen } else { vec![from] };
            queue_move(&ui, &mut app, &rows, to);
            return;
        }
        let chosen = app.songs.chosen();
        let rows = if chosen.contains(&from) { chosen } else { vec![from] };
        shift(&ui, &mut app, &rows, to);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_drop_on(move |list, i, key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let i = i.max(0) as usize;
        let chosen = app.model(list.as_str()).chosen();
        let rows = if chosen.contains(&i) { chosen } else { vec![i] };
        let what = if key == "liked" { "like".to_owned() } else { format!("into:{key}") };
        menus::many(&ui, &mut app, list.as_str(), &rows, &what);
        // Where it went is said too: it was let go of over a name.
        let nav = ui.global::<Nav>();
        let name = app.store.playlists().unwrap_or_default().into_iter().find(|(id, _)| id.to_string() == key.as_str()).map(|(_, n)| n);
        if let (Some(name), Some(said)) = (name, nav.get_toast().strip_suffix('.'))
            && said.starts_with("Added")
            && !said.contains(". ")
        {
            nav.invoke_say(shared(&format!("{said} to {name}.")));
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_queue(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let mut q = app.engine.state().queue.as_ref().clone();
        if what == "clear" {
            q.tracks.truncate(q.current.map_or(0, |c| c + 1));
            let _ = app.engine.send(rillune_core::audio::Command::Queue(q));
            ui.global::<Nav>().invoke_say(shared("Nothing comes after this song."));
            return;
        }
        let name = crate::import::free_name(&app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect::<Vec<_>>(), "From the queue");
        match app.store.save_playlist(None, &name, &q.tracks) {
            Ok(_) => ui.global::<Nav>().invoke_say(shared(&format!("Saved as {name}."))),
            Err(e) => ui.global::<Nav>().invoke_say(shared(&crate::unsaved(e))),
        }
        crate::load_sidebar(&ui, &mut app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_mend(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let nav = ui.global::<Nav>();
        match what.as_str() {
            "search" => {
                nav.invoke_navigate(Page::Search);
                let lists = ui.global::<Lists>();
                lists.set_focus_search(lists.get_focus_search() + 1);
            }
            // An artist the library has nothing by.
            "find" => {
                let lists = ui.global::<Lists>();
                lists.set_query(lists.get_header_title());
                lists.invoke_search_now(lists.get_query());
                nav.invoke_navigate(Page::Search);
            }
            "import" => nav.invoke_import(),
            "playlist" => nav.invoke_new_playlist(),
            "taste" => {
                let mut app = a.borrow_mut();
                crate::welcome::open(&ui, &mut app);
                drop(app);
                ui.global::<crate::Welcome>().invoke_go(4);
            }
            "online" => {
                let mut app = a.borrow_mut();
                app.settings.offline = false;
                app.save();
                let _ = app.engine.send(rillune_core::audio::Command::Settings(app.settings.clone()));
                let view = app.view.clone();
                crate::show(&ui, &mut app, view);
                nav.invoke_say(shared("Online again."));
            }
            "again" => {
                let mut app = a.borrow_mut();
                let view = app.view.clone();
                crate::show(&ui, &mut app, view);
            }
            _ => {}
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    {
        let a = app.clone();
        let weak = ui.as_weak();
        lists.on_follow(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = a.borrow_mut();
            let lists = ui.global::<Lists>();
            let (kind, key) = (lists.get_page_kind().to_string(), lists.get_page_key().to_string());
            let (id, name) = if kind == "remote" { (key, lists.get_header_title().to_string()) } else { (String::new(), key) };
            let on = !app.home.kept.follows(&id, &name);
            let artist = rillune_core::mixes::Followed { id, name: name.clone(), since: rillune_core::integrations::unix_now(), ..Default::default() };
            app.home.kept.follow(artist, on);
            app.home.kept.save(&app.data);
            lists.set_following(on);
            ui.global::<crate::Nav>().invoke_say(crate::shared(&if on { format!("Following {name}. Their new songs come first.") } else { format!("No longer following {name}.") }));
        });
    }
    lists.on_everything(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if let Some((kind, name)) = app.view.collection.clone()
            && kind == "artist"
        {
            crate::pages::everything(&ui, &mut app, &name);
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<Nav>().on_find_library(move |_| {
        let Some(ui) = weak.upgrade() else { return };
        crate::load_sidebar(&ui, &mut a.borrow_mut());
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<Nav>().on_sort_library(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.slim.library_sort = match app.slim.library_sort.as_str() {
            "Name" => "Most songs",
            "Most songs" => "Recent",
            _ => "Name",
        }
        .into();
        app.save();
        crate::load_sidebar(&ui, &mut app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_find_in(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let words = text.trim().to_owned();
        if words == app.list.words {
            return;
        }
        app.list.words = words.clone();
        app.list.typed += 1;
        fill(&mut app);
        let playing = app.last_track.clone();
        app.songs.set_playing(&playing);
        unchoose(&ui, &app);
        heading(&ui, &app);
        app.list.find.cancel();
        if words.is_empty() {
            let ideas = app.list.ideas.clone();
            put_ideas(&mut app, ideas);
            ui.global::<Lists>().set_ideas_busy(false);
            return;
        }
        app.ideas.set(Vec::new());
        if app.settings.offline {
            ui.global::<Lists>().set_ideas_note(shared("Offline: only this playlist is searched."));
            return;
        }
        ui.global::<Lists>().set_ideas_busy(true);
        let typed = app.list.typed;
        drop(app);
        let a = a.clone();
        slint::Timer::single_shot(rillune_core::seek::SETTLE, move || {
            let app = a.borrow();
            if app.list.typed == typed {
                app.list.find.ask(app.tools(), &words, &app.settings.music_source);
            }
        });
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_more_ideas(move || {
        let Some(ui) = weak.upgrade() else { return };
        suggest(&ui, &mut a.borrow_mut());
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_add_idea(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let Some(id) = open_playlist(&app) else { return };
        let Some(track) = app.ideas.get(i.max(0) as usize) else { return };
        match app.store.add_to_playlist(id, &track) {
            Ok(_) => {
                ui.global::<Nav>().invoke_say(shared(&format!("Added {}.", track.title)));
                app.list.ideas.retain(|t| t.id != track.id);
                let mut rest = app.ideas.tracks();
                rest.retain(|t| t.id != track.id);
                let few = rest.len() < 4 && app.list.words.is_empty();
                app.ideas.set(rest);
                menus::again(&ui, &mut app);
                if few {
                    suggest(&ui, &mut app);
                }
            }
            Err(e) => ui.global::<Nav>().invoke_say(shared(&crate::unsaved(e))),
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<Stats>().on_pick(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.slim.stats = stats::RANGES[(i.max(0) as usize).min(stats::RANGES.len() - 1)].0.into();
        app.save();
        load_stats(&ui, &mut app);
        let playing = app.last_track.clone();
        app.songs.set_playing(&playing);
    });
}

/// A day as it is said: "2026-11-28" is 28 November 2026.
fn in_words(date: &str) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let mut parts = date.splitn(3, '-').filter_map(|p| p.parse::<usize>().ok());
    match (parts.next(), parts.next().and_then(|m| MONTHS.get(m.wrapping_sub(1))), parts.next()) {
        (Some(year), Some(month), Some(day)) => format!("{day} {month} {year}"),
        _ => date.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_day_is_said_in_words() {
        assert_eq!(super::in_words("2026-11-28"), "28 November 2026");
        assert_eq!(super::in_words("soon"), "soon");
    }

    #[test]
    fn songs_of_the_queue_are_put_where_they_were_let_go() {
        let go = |rows: &[usize], to: usize| {
            let mut all: Vec<char> = "xABCDE".chars().collect();
            super::reorder(&mut all, 1, rows, to);
            all.into_iter().collect::<String>()
        };
        assert_eq!(go(&[0], 5), "xBCDEA");
        assert_eq!(go(&[4], 0), "xEABCD");
        assert_eq!(go(&[1], 1), "xABCDE");
        assert_eq!(go(&[1], 2), "xABCDE");
        assert_eq!(go(&[0, 2], 4), "xBDACE");
        assert_eq!(go(&[1, 3, 9], 0), "xBDACE");
    }
}
