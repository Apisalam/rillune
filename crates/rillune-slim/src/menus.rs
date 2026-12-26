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
    /// Made by `smart`, which is told what was picked.
    Smart,
    /// The same for `decks`.
    Decks,
}

#[derive(Default)]
pub(crate) struct Menus {
    of: Of,
    /// A playlist as it was before the last change, for as long as it can come back.
    gone: Option<(Instant, i64, String, String)>,
    /// The playlist whose name is being written.
    naming: Option<i64>,
    /// The TIDAL song that was refused last, which "Open in TIDAL" beside the words opens,
    /// whatever plays by then.
    pub(crate) refused: String,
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
    out.push(entry("decks", "Put on a deck", "deck"));
    let mut leads = Vec::new();
    if !track.artist.trim().is_empty() {
        leads.push(entry("artist", "Go to the artist", "artist"));
    }
    if !track.album.trim().is_empty() {
        leads.push(entry("album", "Go to the album", "album"));
    }
    // The whole song plays in TIDAL's own app or site, with the listener's plan.
    if rillune_core::source::tidal::is_tidal(track) && track.location.starts_with("https://tidal.com/") {
        leads.push(entry("note", "Go to the song", "song"));
        leads.push(entry("tidal", IN_TIDAL, "open-tidal"));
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
        _ if !empty => {
            out.push(after(entry("add", "Save as a playlist", "save")));
            if kind == "mix" {
                out.push(entry("decks", "On two decks", "decks"));
            }
        }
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

/// What a menu is for, over its entries: a cover, a line under the title, the service it
/// is from, and which entries stand as tiles at the top.
#[derive(Default)]
struct Head {
    sub: String,
    cover: Option<slint::Image>,
    icon: &'static str,
    mark: &'static str,
    quick: &'static [&'static str],
}

/// What is pressed most, as tiles: the same four wherever the menu is of a song.
const SONG_QUICK: &[&str] = &["next", "queue", "like", "download"];
const LIST_QUICK: &[&str] = &["play", "shuffle", "queue", "download"];

/// A tile's word: one or two, under its icon.
fn short(what: &str, liked: bool) -> &'static str {
    match what {
        "next" => "Play next",
        "queue" => "Queue",
        "like" if liked => "Liked",
        "like" => "Like",
        "download" => "Download",
        "play" => "Play",
        "shuffle" => "Shuffle",
        _ => "",
    }
}

/// The entries that stand as tiles, taken out of the list, when at least three of them are
/// there; and the list without them.
fn tiles(mut entries: Vec<MenuEntry>, quick: &[&str]) -> (Vec<MenuEntry>, Vec<MenuEntry>) {
    let found: Vec<&str> = quick.iter().copied().filter(|w| entries.iter().any(|e| e.what == *w)).collect();
    if found.len() < 3 {
        return (Vec::new(), entries);
    }
    let mut out = Vec::new();
    for w in found {
        if let Some(i) = entries.iter().position(|e| e.what == w) {
            let e = entries.remove(i);
            let liked = e.icon == "liked";
            out.push(MenuEntry { text: shared(short(w, liked)), accent: liked, line: false, ..e });
        }
    }
    (out, entries)
}

/// How tall a menu is: its rows, and what stands over them.
fn height(entries: &[MenuEntry], head: bool, back: bool, finding: bool, quick: bool) -> (f32, f32) {
    let rows: f32 = entries.iter().map(|e| if e.line { 51. } else { 39. }).sum();
    let over = 16. + if head { 62. } else { 0. } + if back { 40. } else { 0. } + if finding { 46. } else { 0. } + if quick { 64. } else { 0. };
    (over + rows, rows)
}

fn put(ui: &AppWindow, title: &str, entries: Vec<MenuEntry>) {
    put_with(ui, title, entries, None, false);
}

fn put_with(ui: &AppWindow, title: &str, mut entries: Vec<MenuEntry>, head: Option<Head>, finding: bool) {
    let m = ui.global::<Menu>();
    // A step further in: Back stands at the top, beside where it is.
    let back = entries.first().is_some_and(|e| e.what == "back");
    if back {
        entries.remove(0);
    }
    let (quick, mut entries) = tiles(entries, head.as_ref().map_or(&[][..], |h| h.quick));
    for e in &mut entries {
        e.more = matches!(e.what.as_str(), "playlists" | "sort" | "new:smart" | "deck");
    }
    if let Some(first) = entries.first_mut() {
        first.line = false;
    }
    let (tall, whole) = height(&entries, head.is_some(), back, finding, !quick.is_empty());
    let h = head.unwrap_or_default();
    m.set_title(shared(title));
    m.set_head(!back && (h.cover.is_some() || !h.sub.is_empty() || !h.icon.is_empty()));
    m.set_sub(shared(&h.sub));
    m.set_has_cover(h.cover.is_some());
    m.set_cover(h.cover.unwrap_or_default());
    m.set_icon(shared(h.icon));
    m.set_mark(shared(h.mark));
    m.set_back(back);
    m.set_finding(finding);
    m.set_quick(ModelRc::new(VecModel::from(quick)));
    m.set_tall(tall.min(640.));
    m.set_whole(whole);
    m.set_entries(ModelRc::new(VecModel::from(entries)));
    m.set_shown(true);
}

/// A menu whose entries `smart` made, and answers.
pub(crate) fn own(ui: &AppWindow, app: &mut App, title: &str, entries: Vec<MenuEntry>) {
    app.menus.of = Of::Smart;
    put(ui, title, entries);
}
pub(crate) fn own_deck(ui: &AppWindow, app: &mut App, title: &str, entries: Vec<MenuEntry>) {
    app.menus.of = Of::Decks;
    put(ui, title, entries);
}
/// What was deleted last cannot come back any more: something else was.
pub(crate) fn forget(app: &mut App) {
    app.menus.gone = None;
}

/// The service a song is from, as its mark is named.
fn mark_of(track: &Track) -> &'static str {
    if rillune_core::source::tidal::is_tidal(track) {
        rillune_core::source::tidal::SOURCE
    } else if track.source == rillune_core::source::soundcloud::SOURCE {
        rillune_core::source::soundcloud::SOURCE
    } else if rillune_core::provider::is_youtube(&track.source) {
        rillune_core::provider::MUSIC
    } else {
        ""
    }
}

fn song_head(app: &App, track: &Track) -> Head {
    let sub = [track.artist.trim(), track.album.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let cover = app.covers.borrow_mut().of(track, crate::covers::ROW);
    Head { sub, cover, icon: "note", mark: mark_of(track), quick: SONG_QUICK }
}

/// Where a song or a page of TIDAL's opens on TIDAL itself.
pub(crate) const IN_TIDAL: &str = "Open in TIDAL";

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
        crate::smart::forget(app);
        app.menus.gone = Some((Instant::now(), id, name, tracks));
        ui.global::<Nav>().set_toast_action(shared("Undo"));
    }
}

/// The playlists a song can go into, each with its cover. With more than six there is a
/// field to find one by its name.
fn playlists_menu(ui: &AppWindow, app: &App) {
    let find = ui.global::<Menu>().get_find_text().trim().to_lowercase();
    let mut entries = vec![entry("back", "Back", "back"), MenuEntry { accent: true, ..entry("add", "New playlist", "new") }];
    let here = open_playlist(app);
    let all: Vec<(i64, String)> = app.store.playlists().unwrap_or_default().into_iter().filter(|(id, _)| Some(*id) != here).collect();
    let finding = all.len() > 6;
    entries.extend(all.into_iter().filter(|(_, name)| find.is_empty() || name.to_lowercase().contains(&find)).map(|(id, name)| {
        let cover = crate::playlist_cover(app, id).and_then(|p| app.covers.borrow_mut().get(Some(&p), crate::covers::ROW));
        MenuEntry { has_cover: cover.is_some(), cover: cover.unwrap_or_default(), ..entry("playlists", &name, &format!("into:{id}")) }
    }));
    put_with(ui, "Add to a playlist", entries, None, finding);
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
            ui.global::<Menu>().set_find_text(Default::default());
            playlists_menu(ui, app);
        }
        "back" => many_menu(ui, app, list, rows),
        "download" => saving::sheet(ui, app, tracks),
        "leave" => list::leave(ui, app, rows),
        "new" => {
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let name = free_name(&taken, &format!("My playlist #{}", taken.len() + 1));
            match app.store.save_playlist(None, &name, &tracks) {
                Ok(_) => say(ui, format!("Added {} to {name}.", plural(tracks.len(), "song"))),
                Err(e) => say(ui, crate::unsaved(e)),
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
                        say(ui, crate::unsaved(e));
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
    let first = rows.first().and_then(|r| app.model(list).get(*r));
    let cover = first.and_then(|t| app.covers.borrow_mut().of(&t, crate::covers::ROW));
    let head = Head { sub: "Chosen together".into(), cover, icon: "note", quick: SONG_QUICK, ..Head::default() };
    put_with(ui, &plural(rows.len(), "song"), many_entries(open_playlist(app).is_some()), Some(head), false);
}

fn pick_song(ui: &AppWindow, app: &mut App, list: &str, i: usize, what: &str) {
    let Some(track) = app.model(list).get(i) else { return };
    match what {
        "play" => later(ui, list, i, |ui, list, i| ui.global::<Lists>().invoke_play(list.into(), i as i32)),
        "like" => later(ui, list, i, |ui, list, i| ui.global::<Lists>().invoke_like(list.into(), i as i32)),
        "meet" => later(ui, list, i, |ui, _, i| ui.global::<crate::Mixing>().invoke_meet(i as i32)),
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
        "playlists" => {
            ui.global::<Menu>().set_find_text(Default::default());
            playlists_menu(ui, app);
        }
        "download" => saving::sheet(ui, app, vec![track]),
        "back" => song_menu(ui, app, list, i),
        "deck" => crate::decks::sides_menu(ui, app, track, Some((list.to_owned(), i))),
        "new" => {
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let name = free_name(&taken, &format!("My playlist #{}", taken.len() + 1));
            match app.store.save_playlist(None, &name, std::slice::from_ref(&track)) {
                Ok(_) => say(ui, format!("Added {} to {name}.", track.title)),
                Err(e) => say(ui, crate::unsaved(e)),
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
        "song" => crate::pages::open(ui, app, "remote", &format!("tidal:track:{}", track.source_id)),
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
                Err(e) => say(ui, crate::unsaved(e)),
            }
            app.model(list).update(&t.id, |x| x.blocked = t.blocked);
        }
        _ => {
            if let Some(id) = what.strip_prefix("into:").and_then(|i| i.parse().ok()) {
                match app.store.add_to_playlist(id, &track) {
                    Ok(true) => say(ui, format!("Added {}.", track.title)),
                    Ok(false) => say(ui, format!("{} is in that playlist already.", track.title)),
                    Err(e) => say(ui, crate::unsaved(e)),
                }
                load_sidebar(ui, app);
            }
        }
    }
}

pub(crate) fn pick_tile(ui: &AppWindow, app: &mut App, kind: &str, key: &str, what: &str) {
    if kind == "smart" {
        crate::smart::pick(ui, app, key, what);
        return;
    }
    let tracks = songs(app, kind, key);
    let name = name_of(app, kind, key);
    let id: i64 = key.parse().unwrap_or_default();
    let taken = |app: &App| -> Vec<String> { app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect() };
    match what {
        "play" => {
            crate::home::start(app, kind, key, tracks, 0);
        }
        "decks" => crate::decks::with(app, tracks, None),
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
                Err(e) => say(ui, crate::unsaved(e)),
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
                Err(e) => say(ui, crate::unsaved(e)),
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
                Err(e) => say(ui, crate::unsaved(e)),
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
                    std::fs::write(&path, playlist::as_file(&kind, &name, &tracks)).map_err(|e| crate::unsaved(e))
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
                say(ui, crate::unsaved(e));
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
    if kind == "smart" {
        app.menus.of = Of::Tile(kind.to_owned(), key.to_owned());
        let (sub, picture) = crate::smart::head(app, key);
        let cover = picture.and_then(|p| app.covers.borrow_mut().get(Some(&p), crate::covers::ROW));
        put_with(ui, &name_of(app, kind, key), crate::smart::entries(app, key), Some(Head { sub, cover, icon: "smart", quick: LIST_QUICK, ..Head::default() }), false);
        return;
    }
    if !matches!(kind, "playlist" | "album" | "artist" | "liked" | "mix" | "remote") {
        return;
    }
    let tracks = songs(app, kind, key);
    let id: i64 = if kind == "playlist" { key.parse().unwrap_or_default() } else { 0 };
    let doubles = if kind == "playlist" { playlist::doubles(&tracks).len() } else { 0 };
    let mut entries = tile_entries(kind, app.slim.pinned.contains(&id), tracks.is_empty(), app.slim.pictures.contains_key(&id), doubles);
    // A TIDAL album, playlist or artist is never saved as a playlist of Rillune's, and never
    // downloaded.
    if key.starts_with("tidal:") {
        use rillune_core::source::tidal;
        entries.retain(|e| e.what != "save" && e.what != "download");
        if tidal::web(key).is_some() {
            entries.push(after(entry("tidal", IN_TIDAL, "open-tidal")));
        }
    }
    if entries.is_empty() {
        return;
    }
    app.menus.of = Of::Tile(kind.to_owned(), key.to_owned());
    let what = match kind {
        "playlist" if key.starts_with("tidal:") => "TIDAL playlist".to_owned(),
        "playlist" => "Your playlist".to_owned(),
        "album" => "Album".to_owned(),
        "artist" => "Artist".to_owned(),
        "liked" => "Your liked songs".to_owned(),
        "mix" => "Made for you today".to_owned(),
        _ if key.starts_with("tidal:") => "From your TIDAL".to_owned(),
        _ => String::new(),
    };
    let sub = match tracks.len() {
        0 => what,
        n if what.is_empty() => plural(n, "song"),
        n => format!("{what} · {}", plural(n, "song")),
    };
    let picture = if kind == "playlist" && id != 0 { crate::playlist_cover(app, id) } else { tracks.iter().find_map(|t| app.cover_of(t)) };
    let cover = picture.and_then(|p| app.covers.borrow_mut().get(Some(&p), crate::covers::ROW));
    let icon = match kind {
        "artist" => "artist",
        "album" => "album",
        "liked" => "liked",
        _ => "playlists",
    };
    let mark = if key.starts_with("tidal:") { rillune_core::source::tidal::SOURCE } else { "" };
    put_with(ui, &name_of(app, kind, key), entries, Some(Head { sub, cover, icon, mark, quick: LIST_QUICK }), false);
}

pub(crate) fn song_menu(ui: &AppWindow, app: &mut App, list: &str, i: usize) {
    let Some(track) = app.model(list).get(i) else { return };
    let in_playlist = list == "songs" && open_playlist(app).is_some();
    let in_mix = list == "songs" && crate::home::here(app).0 == "mix";
    let mut entries = song_entries(&track, list, app.liked(&track), in_playlist, in_mix);
    if list == "songs" && crate::mixing::meets(ui, i) {
        let at = entries.iter().position(|e| e.what == "queue").map_or(0, |p| p + 1);
        entries.insert(at, entry("mix", "How it meets the next one", "meet"));
    }
    app.menus.of = Of::Song(list.to_owned(), i);
    let head = song_head(app, &track);
    put_with(ui, &track.title, entries, Some(head), false);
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
            Of::Smart => crate::smart::picked(&ui, &mut app, what.as_str()),
            Of::Decks => crate::decks::picked(&ui, &mut app, what.as_str()),
            Of::Nothing => {}
        }
    });
    // A playlist looked for by its name, as it is written.
    let (a, weak) = (app.clone(), ui.as_weak());
    m.on_find(move |_| {
        let Some(ui) = weak.upgrade() else { return };
        let app = a.borrow();
        playlists_menu(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    m.on_rename(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        ui.global::<Menu>().set_naming(false);
        let name: String = name.trim().chars().take(120).collect();
        let Some(id) = app.menus.naming.take().filter(|_| !name.is_empty()) else { return };
        if let Err(e) = app.store.rename_playlist(id, &name) {
            say(&ui, crate::unsaved(e));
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
        if nav.get_toast_action() == IN_TIDAL {
            if let Some(url) = rillune_core::source::tidal::web(&format!("tidal:track:{}", app.menus.refused)) {
                crate::outside::open(url);
            }
            return;
        }
        if nav.get_toast_action() == crate::mixing::UP_NEXT {
            crate::go(&ui, &mut app, crate::View { page: Page::Queue, collection: None });
            return;
        }
        if crate::smart::undo(&ui, &mut app) {
            return;
        }
        let Some((at, id, name, tracks)) = app.menus.gone.take() else { return };
        if at.elapsed().as_secs() < 15 {
            match app.store.put_playlist(id, &name, &tracks) {
                Ok(()) => say(&ui, format!("{name} is as it was.")),
                Err(e) => say(&ui, crate::unsaved(e)),
            }
            again(&ui, &mut app);
        }
    });
}

// Every page, menu and layer as pictures, with invented songs.
#[cfg(test)]
#[path = "gallery.rs"]
mod gallery;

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
