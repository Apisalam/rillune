//! The menus: of a song wherever it is, of a playlist, of an album or an artist. Each is a
//! list of entries made here; the window only draws them.

use crate::{App, AppWindow, Lists, Menu, MenuEntry, Nav, Page, import::free_name, list, load_sidebar, plural, saving, shared, show};
use rillune_core::{audio::Command, model::Track, playlist};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc, time::Instant};

/// What the menu that is open is of.
#[derive(Clone, Debug, Default, PartialEq)]
enum Of {
    #[default]
    Nothing,
    Song(String, usize),
    Songs(String, Vec<usize>),
    Tile(String, String),
}

#[derive(Default)]
pub(crate) struct Menus {
    of: Of,
    /// A playlist as it was before the last change, for as long as it can come back.
    gone: Option<(Instant, i64, String, String)>,
    /// The playlist whose name is being written.
    naming: Option<i64>,
}

fn entry(icon: &str, text: &str, what: &str) -> MenuEntry {
    MenuEntry { icon: shared(icon), text: shared(text), what: shared(what), ..MenuEntry::default() }
}
/// A line before this one: another kind of thing begins.
fn after(e: MenuEntry) -> MenuEntry {
    MenuEntry { line: true, ..e }
}

/// What can be done with a song, by where it was pressed.
fn song_entries(track: &Track, list: &str, liked: bool, in_playlist: bool, in_mix: bool) -> Vec<MenuEntry> {
    let queued = list == "up-next";
    let mut out = vec![entry("play", "Play", "play")];
    if !queued {
        out.push(entry("next", "Play next", "next"));
        out.push(entry("queue", "Add to queue", "queue"));
    }
    out.push(entry(if liked { "liked" } else { "like" }, if liked { "Remove from Liked Songs" } else { "Save to Liked Songs" }, "like"));
    out.push(entry("add", "Add to a playlist", "playlists"));
    let mut leads = Vec::new();
    if !track.artist.trim().is_empty() {
        leads.push(entry("artist", "Go to the artist", "artist"));
    }
    if !track.album.trim().is_empty() {
        leads.push(entry("album", "Go to the album", "album"));
    }
    // The whole song plays in TIDAL's own app or site, with the listener's plan.
    if rillune_core::source::tidal::is_tidal(track) && track.location.starts_with("https://tidal.com/") {
        leads.push(entry("tidal", "Open in TIDAL", "open-tidal"));
    }
    if track.location.starts_with("https://") {
        leads.push(entry("link", "Copy link", "link"));
    }
    if rillune_core::render::may(track).is_ok() {
        leads.push(entry("down-arrow", "Download", "download"));
    }
    out.extend(leads.into_iter().enumerate().map(|(i, e)| if i == 0 { after(e) } else { e }));
    if queued {
        out.push(after(entry("close", "Remove from queue", "remove")));
    } else if in_playlist {
        out.push(after(entry("up", "Move to the top", "top")));
        out.push(entry("down", "Move to the end", "end"));
        out.push(after(entry("close", "Remove from this playlist", "leave")));
    } else {
        if in_mix {
            out.push(after(entry("close", "Not for me", "refuse")));
        }
        out.push(after(entry("block", if track.blocked { "Show this song again" } else { "Hide this song" }, "block")));
    }
    out
}

/// What can be done with several songs at once.
fn many_entries(in_playlist: bool) -> Vec<MenuEntry> {
    let mut out = vec![
        entry("play", "Play", "play"),
        entry("next", "Play next", "next"),
        entry("queue", "Add to queue", "queue"),
        entry("like", "Save to Liked Songs", "like"),
        entry("add", "Add to a playlist", "playlists"),
        entry("down-arrow", "Download", "download"),
    ];
    if in_playlist {
        out.push(after(entry("close", "Remove from this playlist", "leave")));
    }
    out
}

fn sort_entries() -> Vec<MenuEntry> {
    vec![
        entry("back", "Back", "back"),
        after(entry("sort", "By title", "sort:title")),
        entry("sort", "By artist", "sort:artist"),
        entry("sort", "By album", "sort:album"),
        entry("sort", "Turn round", "sort:turn"),
    ]
}

fn tile_entries(kind: &str, pinned: bool, empty: bool, pictured: bool, doubles: usize) -> Vec<MenuEntry> {
    let mut out = Vec::new();
    if !empty {
        out.extend([entry("play", "Play", "play"), entry("shuffle", "Shuffle", "shuffle"), entry("queue", "Add to queue", "queue"), entry("down-arrow", "Download", "download")]);
    }
    match kind {
        "playlist" => {
            out.push(after(entry("rename", "Rename", "rename")));
            out.push(entry("pin", if pinned { "Unpin" } else { "Pin to the top" }, "pin"));
            out.push(entry("picture", "Choose a picture", "picture"));
            if pictured {
                out.push(entry("close", "Take the picture away", "bare"));
            }
            out.push(entry("duplicate", "Duplicate", "duplicate"));
            if !empty {
                out.push(entry("sort", "Sort", "sort"));
            }
            if doubles > 0 {
                out.push(entry("close", &format!("Remove {}", plural(doubles, "duplicate")), "doubles"));
            }
            if !empty {
                out.push(after(entry("link", "Copy the songs as text", "text")));
                out.push(entry("share", "Save as a file", "export"));
            }
            out.push(after(MenuEntry { danger: true, ..entry("trash", "Delete", "delete") }));
        }
        _ if !empty => out.push(after(entry("add", "Save as a playlist", "save"))),
        _ => {}
    }
    if let Some(first) = out.first_mut() {
        first.line = false;
    }
    out
}

use crate::home::{songs, title_of as name_of};
/// The playlist that is open, if one is.
pub(crate) fn open_playlist(app: &App) -> Option<i64> {
    match (&app.view.page, &app.view.collection) {
        (Page::Collection, Some((kind, key))) if kind == "playlist" => key.parse().ok(),
        _ => None,
    }
}

fn put(ui: &AppWindow, title: &str, entries: Vec<MenuEntry>) {
    let m = ui.global::<Menu>();
    let tall: f32 = entries.iter().map(|e| if e.line { 49. } else { 37. }).sum::<f32>() + 12.;
    m.set_title(shared(title));
    m.set_tall(tall.min(640.));
    m.set_whole(tall);
    m.set_entries(ModelRc::new(VecModel::from(entries)));
    m.set_shown(true);
}

fn say(ui: &AppWindow, text: impl AsRef<str>) {
    ui.global::<Nav>().invoke_say(shared(text.as_ref()));
}
fn copy(ui: &AppWindow, text: &str) {
    if crate::outside::quiet() {
        return;
    }
    ui.global::<Menu>().set_copying(shared(text));
    ui.global::<Menu>().set_copies(ui.global::<Menu>().get_copies() + 1);
}

/// Show what is open once more: something in it changed.
pub(crate) fn again(ui: &AppWindow, app: &mut App) {
    load_sidebar(ui, app);
    let view = app.view.clone();
    show(ui, app, view);
}

/// Say what was done to a playlist, with a way back for ten seconds.
pub(crate) fn undoable(ui: &AppWindow, app: &mut App, id: i64, kept: Option<(String, String)>, words: &str) {
    say(ui, words);
    if let Some((name, tracks)) = kept {
        app.menus.gone = Some((Instant::now(), id, name, tracks));
        ui.global::<Nav>().set_toast_action(shared("Undo"));
    }
}

fn playlists_menu(ui: &AppWindow, app: &App, title: &str) {
    let mut entries = vec![entry("back", "Back", "back"), after(entry("add", "New playlist", "new"))];
    let here = open_playlist(app);
    let picks = app.store.playlists().unwrap_or_default().into_iter().filter(|(id, _)| Some(*id) != here);
    entries.extend(picks.enumerate().map(|(n, (id, name))| {
        let e = entry("playlists", &name, &format!("into:{id}"));
        if n == 0 { after(e) } else { e }
    }));
    put(ui, title, entries);
}

/// Do something with several songs at once.
pub(crate) fn many(ui: &AppWindow, app: &mut App, list: &str, rows: &[usize], what: &str) {
    let model = app.model(list);
    let tracks: Vec<Track> = rows.iter().filter_map(|r| model.get(*r)).collect();
    if tracks.is_empty() {
        return;
    }
    match what {
        "play" => {
            let _ = app.engine.send(Command::Choose(tracks, 0));
        }
        "next" => {
            let mut q = app.engine.state().queue.as_ref().clone();
            for t in tracks.iter().rev() {
                q.push_next(t.clone());
            }
            let _ = app.engine.send(Command::Queue(q));
            say(ui, format!("{} play next.", plural(tracks.len(), "song")));
        }
        "queue" => {
            say(ui, format!("Added {} to the queue.", plural(tracks.len(), "song")));
            let _ = app.engine.send(Command::Append(tracks));
        }
        "like" => {
            for t in tracks {
                if !app.liked(&t) {
                    app.toggle_like(t);
                }
            }
            say(ui, "Saved to Liked Songs.");
            load_sidebar(ui, app);
        }
        "playlists" => {
            app.menus.of = Of::Songs(list.to_owned(), rows.to_vec());
            playlists_menu(ui, app, &plural(tracks.len(), "song"));
        }
        "back" => many_menu(ui, app, list, rows),
        "download" => saving::sheet(ui, app, tracks),
        "leave" => list::leave(ui, app, rows),
        "new" => {
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let name = free_name(&taken, &format!("My playlist #{}", taken.len() + 1));
            match app.store.save_playlist(None, &name, &tracks) {
                Ok(_) => say(ui, format!("Added {} to {name}.", plural(tracks.len(), "song"))),
                Err(e) => say(ui, e.to_string()),
            }
            load_sidebar(ui, app);
        }
        _ => {
            let Some(id) = what.strip_prefix("into:").and_then(|i| i.parse().ok()) else { return };
            let mut new = 0;
            for t in &tracks {
                match app.store.add_to_playlist(id, t) {
                    Ok(added) => new += usize::from(added),
                    Err(e) => {
                        say(ui, e.to_string());
                        load_sidebar(ui, app);
                        return;
                    }
                }
            }
            let there = tracks.len() - new;
            say(ui, match (new, there) {
                (0, _) => "They are in that playlist already.".to_owned(),
                (_, 0) => format!("Added {}.", plural(new, "song")),
                _ => format!("Added {}. {} in it already.", plural(new, "song"), if there == 1 { "1 was".to_owned() } else { format!("{there} were") }),
            });
            load_sidebar(ui, app);
        }
    }
}

fn many_menu(ui: &AppWindow, app: &mut App, list: &str, rows: &[usize]) {
    app.menus.of = Of::Songs(list.to_owned(), rows.to_vec());
    put(ui, &plural(rows.len(), "song"), many_entries(open_playlist(app).is_some()));
}

fn pick_song(ui: &AppWindow, app: &mut App, list: &str, i: usize, what: &str) {
    let Some(track) = app.model(list).get(i) else { return };
    match what {
        "play" => later(ui, list, i, |ui, list, i| ui.global::<Lists>().invoke_play(list.into(), i as i32)),
        "like" => later(ui, list, i, |ui, list, i| ui.global::<Lists>().invoke_like(list.into(), i as i32)),
        "next" => {
            let mut q = app.engine.state().queue.as_ref().clone();
            q.push_next(track.clone());
            let _ = app.engine.send(Command::Queue(q));
            say(ui, format!("{} plays next.", track.title));
        }
        "queue" => {
            let _ = app.engine.send(Command::Append(vec![track.clone()]));
            say(ui, format!("Added {} to the queue.", track.title));
        }
        "playlists" => playlists_menu(ui, app, &track.title),
        "download" => saving::sheet(ui, app, vec![track]),
        "back" => song_menu(ui, app, list, i),
        "new" => {
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let name = free_name(&taken, &format!("My playlist #{}", taken.len() + 1));
            match app.store.save_playlist(None, &name, std::slice::from_ref(&track)) {
                Ok(_) => say(ui, format!("Added {} to {name}.", track.title)),
                Err(e) => say(ui, e.to_string()),
            }
            load_sidebar(ui, app);
        }
        "artist" | "album" => {
            if what == "artist" {
                crate::pages::artist(ui, app, &track);
            } else {
                crate::pages::album(ui, app, &track);
            }
        }
        "open-tidal" => crate::outside::open(&track.location),
        "link" => {
            copy(ui, &track.location);
            say(ui, "Link copied.");
        }
        "remove" => {
            let st = app.engine.state();
            let mut q = st.queue.as_ref().clone();
            if q.remove(st.queue.current.map_or(0, |c| c + 1) + i) {
                let _ = app.engine.send(Command::Stop);
            }
            let _ = app.engine.send(Command::Queue(q));
        }
        "leave" => list::leave(ui, app, &[i]),
        "top" => list::shift(ui, app, &[i], 0),
        "end" => list::shift(ui, app, &[i], usize::MAX),
        "refuse" => crate::home::refuse(ui, app, &track),
        "block" => {
            let mut t = track.clone();
            t.blocked = !t.blocked;
            match app.store.upsert(&t) {
                Ok(()) => say(ui, if t.blocked { format!("{} is hidden from searches and suggestions.", t.title) } else { format!("{} is back.", t.title) }),
                Err(e) => say(ui, e.to_string()),
            }
            app.model(list).update(&t.id, |x| x.blocked = t.blocked);
        }
        _ => {
            if let Some(id) = what.strip_prefix("into:").and_then(|i| i.parse().ok()) {
                match app.store.add_to_playlist(id, &track) {
                    Ok(true) => say(ui, format!("Added {}.", track.title)),
                    Ok(false) => say(ui, format!("{} is in that playlist already.", track.title)),
                    Err(e) => say(ui, e.to_string()),
                }
                load_sidebar(ui, app);
            }
        }
    }
}

fn pick_tile(ui: &AppWindow, app: &mut App, kind: &str, key: &str, what: &str) {
    let tracks = songs(app, kind, key);
    let name = name_of(app, kind, key);
    let id: i64 = key.parse().unwrap_or_default();
    let taken = |app: &App| -> Vec<String> { app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect() };
    match what {
        "play" => {
            crate::home::start(app, kind, key, tracks, 0);
        }
        "open-tidal" => {
            if let Some(url) = rillune_core::source::tidal::web(key) {
                crate::outside::open(url);
            }
        }
        "shuffle" if !tracks.is_empty() => {
            let mut q = app.engine.state().queue.as_ref().clone();
            if !q.shuffle {
                q.cycle_shuffle();
                let _ = app.engine.send(Command::Queue(q));
            }
            let first = fastrand::usize(..tracks.len());
            crate::home::start(app, kind, key, tracks, first);
        }
        "queue" => {
            say(ui, format!("Added {} to the queue.", plural(tracks.len(), "song")));
            let _ = app.engine.send(Command::Append(tracks));
        }
        "rename" => {
            app.menus.naming = Some(id);
            ui.global::<Menu>().set_name(shared(&name));
            ui.global::<Menu>().set_naming(true);
        }
        "pin" => {
            match app.slim.pinned.iter().position(|p| *p == id) {
                Some(at) => {
                    app.slim.pinned.remove(at);
                }
                None => app.slim.pinned.push(id),
            }
            app.save();
            load_sidebar(ui, app);
        }
        "duplicate" | "save" => {
            let name = free_name(&taken(app), &name);
            match app.store.save_playlist(None, &name, &tracks) {
                Ok(_) => say(ui, format!("{name} is in your library.")),
                Err(e) => say(ui, e.to_string()),
            }
            load_sidebar(ui, app);
        }
        "picture" => app.prefs.away(move || {
            let chosen = crate::outside::Dialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "webp"]).pick_file();
            Box::new(move |ui, app| {
                if let Some(path) = chosen {
                    app.slim.pictures.insert(id, path);
                    app.save();
                    again(ui, app);
                }
            })
        }),
        "bare" => {
            app.slim.pictures.remove(&id);
            app.save();
            again(ui, app);
        }
        "sort" => put(ui, &name, sort_entries()),
        "back" => tile_menu(ui, app, kind, key),
        "download" => saving::sheet(ui, app, tracks),
        "doubles" => {
            let placed = app.store.placed_playlist(id).unwrap_or_default();
            let all: Vec<Track> = placed.iter().map(|(_, t)| t.clone()).collect();
            let places: Vec<usize> = playlist::doubles(&all).into_iter().map(|i| placed[i].0).collect();
            let kept = app.store.kept_playlist(id).ok();
            match app.store.drop_from_playlist(id, &places) {
                Ok(()) => {
                    again(ui, app);
                    undoable(ui, app, id, kept, &format!("{} removed.", plural(places.len(), "duplicate")));
                }
                Err(e) => say(ui, e.to_string()),
            }
        }
        how if how.starts_with("sort:") => {
            let mut placed = app.store.placed_playlist(id).unwrap_or_default();
            let low = |s: &str| s.to_lowercase();
            match &how[5..] {
                "title" => placed.sort_by_cached_key(|(_, t)| (low(&t.title), low(&t.artist))),
                "artist" => placed.sort_by_cached_key(|(_, t)| (low(&t.artist), low(&t.album), low(&t.title))),
                "album" => placed.sort_by_cached_key(|(_, t)| (low(&t.album), low(&t.title))),
                _ => placed.reverse(),
            }
            let kept = app.store.kept_playlist(id).ok();
            let order: Vec<usize> = placed.iter().map(|(p, _)| *p).collect();
            match app.store.order_playlist(id, &order) {
                Ok(()) => {
                    again(ui, app);
                    undoable(ui, app, id, kept, "The playlist is in its new order.");
                }
                Err(e) => say(ui, e.to_string()),
            }
        }
        "text" => {
            copy(ui, &playlist::as_text(&name, &tracks));
            say(ui, "The songs are copied. Paste them anywhere.");
        }
        "export" => {
            app.prefs.away(move || {
                let file: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect();
                let chosen = crate::outside::Dialog::new()
                    .set_title("Save the playlist")
                    .set_file_name(format!("{file}.m3u8"))
                    .add_filter("M3U", &["m3u8"])
                    .add_filter("CSV", &["csv"])
                    .add_filter("JSON", &["json"])
                    .save_file();
                let answer = chosen.map(|path| {
                    let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    std::fs::write(&path, playlist::as_file(&kind, &name, &tracks)).map_err(|e| e.to_string())
                });
                Box::new(move |ui, _| match answer {
                    Some(Ok(())) => say(ui, "The playlist is saved."),
                    Some(Err(e)) => say(ui, e),
                    None => {}
                })
            });
        }
        "delete" => {
            let kept = app.store.kept_playlist(id).ok();
            if let Err(e) = app.store.delete_playlist(id) {
                say(ui, e.to_string());
                return;
            }
            let was_open = open_playlist(app) == Some(id);
            load_sidebar(ui, app);
            app.back.retain(|v| v.collection.as_ref().is_none_or(|(k, i)| k != "playlist" || *i != id.to_string()));
            if was_open {
                show(ui, app, crate::View { page: Page::Home, collection: None });
            } else if app.view.page == Page::Library {
                again(ui, app);
            }
            undoable(ui, app, id, kept, &format!("Deleted {name}."));
        }
        _ => {}
    }
}

/// Once whatever has the app now has let go of it.
fn later(ui: &AppWindow, list: &str, i: usize, then: fn(&AppWindow, &str, usize)) {
    let (weak, list) = (ui.as_weak(), list.to_owned());
    slint::Timer::single_shot(std::time::Duration::from_millis(1), move || {
        if let Some(ui) = weak.upgrade() {
            then(&ui, &list, i);
        }
    });
}

fn tile_menu(ui: &AppWindow, app: &mut App, kind: &str, key: &str) {
    if !matches!(kind, "playlist" | "album" | "artist" | "liked" | "mix" | "remote") {
        return;
    }
    let tracks = songs(app, kind, key);
    let id: i64 = if kind == "playlist" { key.parse().unwrap_or_default() } else { 0 };
    let doubles = if kind == "playlist" { playlist::doubles(&tracks).len() } else { 0 };
    let mut entries = tile_entries(kind, app.slim.pinned.contains(&id), tracks.is_empty(), app.slim.pictures.contains_key(&id), doubles);
    // The listener's TIDAL is played, never saved: not as files, not as a playlist of Rillune's.
    if key.starts_with("tidal:") {
        entries.retain(|e| e.what != "download" && e.what != "save");
        if rillune_core::source::tidal::web(key).is_some() {
            entries.push(after(entry("tidal", "Open in TIDAL", "open-tidal")));
        }
    }
    if entries.is_empty() {
        return;
    }
    app.menus.of = Of::Tile(kind.to_owned(), key.to_owned());
    put(ui, &name_of(app, kind, key), entries);
}

fn song_menu(ui: &AppWindow, app: &mut App, list: &str, i: usize) {
    let Some(track) = app.model(list).get(i) else { return };
    let in_playlist = list == "songs" && open_playlist(app).is_some();
    let in_mix = list == "songs" && crate::home::here(app).0 == "mix";
    let entries = song_entries(&track, list, app.liked(&track), in_playlist, in_mix);
    app.menus.of = Of::Song(list.to_owned(), i);
    put(ui, &track.title, entries);
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<Lists>().on_menu(move |list, i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let i = i.max(0) as usize;
        let chosen = app.model(list.as_str()).chosen();
        if chosen.len() > 1 && chosen.contains(&i) {
            many_menu(&ui, &mut app, list.as_str(), &chosen);
        } else {
            song_menu(&ui, &mut app, list.as_str(), i);
        }
    });
    let m = ui.global::<Menu>();
    let (a, weak) = (app.clone(), ui.as_weak());
    m.on_tile(move |kind, key| {
        let Some(ui) = weak.upgrade() else { return };
        tile_menu(&ui, &mut a.borrow_mut(), kind.as_str(), key.as_str());
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    m.on_pick(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        ui.global::<Menu>().set_shown(false);
        match app.menus.of.clone() {
            Of::Song(list, i) => pick_song(&ui, &mut app, &list, i, what.as_str()),
            Of::Songs(list, rows) => many(&ui, &mut app, &list, &rows, what.as_str()),
            Of::Tile(kind, key) => pick_tile(&ui, &mut app, &kind, &key, what.as_str()),
            Of::Nothing => {}
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    m.on_rename(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        ui.global::<Menu>().set_naming(false);
        let name: String = name.trim().chars().take(120).collect();
        let Some(id) = app.menus.naming.take().filter(|_| !name.is_empty()) else { return };
        if let Err(e) = app.store.rename_playlist(id, &name) {
            say(&ui, e.to_string());
        }
        again(&ui, &mut app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<Nav>().on_toast_do(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let nav = ui.global::<Nav>();
        nav.set_toast_seen(true);
        if nav.get_toast_action() == "Update" {
            crate::updating::open(&ui, &app);
            return;
        }
        if nav.get_toast_action() == "Show" {
            crate::go(&ui, &mut app, crate::View { page: Page::Downloads, collection: None });
            return;
        }
        let Some((at, id, name, tracks)) = app.menus.gone.take() else { return };
        if at.elapsed().as_secs() < 15 {
            match app.store.put_playlist(id, &name, &tracks) {
                Ok(()) => say(&ui, format!("{name} is as it was.")),
                Err(e) => say(&ui, e.to_string()),
            }
            again(&ui, &mut app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(entries: &[MenuEntry]) -> Vec<String> {
        entries.iter().map(|e| e.what.to_string()).collect()
    }

    #[test]
    fn a_songs_menu_offers_only_what_can_be_done() {
        let own = Track { title: "A".into(), location: "C:/a.flac".into(), source: "Local".into(), ..Track::default() };
        let here = words(&song_entries(&own, "songs", false, false, false));
        assert!(!here.contains(&"artist".into()) && !here.contains(&"link".into()) && here.contains(&"block".into()));
        let web = Track { artist: "B".into(), album: "C".into(), location: "https://x.y".into(), ..own };
        let queued = words(&song_entries(&web, "up-next", true, false, false));
        assert!(queued.contains(&"remove".into()) && !queued.contains(&"queue".into()) && queued.contains(&"link".into()));
        assert!(words(&song_entries(&web, "songs", false, true, false)).contains(&"leave".into()));
    }

    #[test]
    fn a_playlists_menu_ends_with_delete_and_an_empty_one_is_not_played() {
        let full = tile_entries("playlist", false, false, false, 2);
        assert!(full.last().is_some_and(|e| e.danger && e.what == "delete"));
        assert!(full.iter().any(|e| e.text == "Remove 2 duplicates"));
        let empty = words(&tile_entries("playlist", true, true, true, 0));
        assert!(!empty.contains(&"play".into()) && empty.contains(&"rename".into()) && empty.contains(&"delete".into()));
        assert!(words(&tile_entries("album", false, false, false, 0)).contains(&"save".into()));
        assert!(tile_entries("artist", false, true, false, 0).is_empty());
    }
}
