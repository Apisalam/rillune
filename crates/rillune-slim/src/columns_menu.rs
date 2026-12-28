//! The menus of the Columns design: what a song offers where it was right clicked, which
//! columns are shown, and the facts of a song.

use crate::{
    App, AppWindow, ColumnsEntry, ColumnsFact, Columns as Global,
    columns::{self, Place},
    columns_layout::{ColumnsLayout, heading},
    columns_list::{Facet, NO_GENRE, kbps},
    import, menus, saving, shared,
    songs::clock,
};
use rillune_core::{audio::Command, model::Track, source::tidal};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The sizes a cover is drawn at here: over a record, among the facts, and in the details.
pub(crate) const RECORD: u32 = 40;
pub(crate) const FACTS: u32 = 180;
pub(crate) const DETAILS: u32 = 84;

/// What a song's menu can do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Like,
    Next,
    Queue,
    Playlist,
    Deck,
    Leave,
    Artist,
    Album,
    Tidal,
    Download,
    Folder,
    Link,
    Block,
    Details,
}
use Action::*;

/// The items for a place, in the order they are listed, in groups with a line between them:
/// what can be done with the song, where it leads, and what takes it away.
pub(crate) fn actions(place: Place) -> Vec<Vec<Action>> {
    let leads = vec![Artist, Album, Tidal, Download, Link];
    match place {
        Place::Queue => vec![vec![Like, Playlist, Deck], leads, vec![Leave, Details]],
        Place::Downloads => vec![vec![Next, Queue, Like, Playlist, Deck], vec![Artist, Album, Tidal, Folder, Link], vec![Details]],
        Place::Playlist(_) => vec![vec![Next, Queue, Like, Playlist, Deck], leads, vec![Leave, Block, Details]],
        _ => vec![vec![Next, Queue, Like, Playlist, Deck], leads, vec![Block, Details]],
    }
}
/// Whether the song has what the item needs: an artist to go to, a file to save.
pub(crate) fn offers(action: Action, track: &Track) -> bool {
    match action {
        Artist => !track.artist.trim().is_empty(),
        Album => !track.album.trim().is_empty(),
        Tidal => tidal::is_tidal(track) && track.location.starts_with("https://tidal.com/"),
        // A song from an attached source is played from it, and not copied.
        Download => !track.is_local() && rillune_core::plugin::manager().named(&track.source).is_none() && rillune_core::render::may(track).is_ok(),
        Link => track.location.starts_with("https://"),
        _ => true,
    }
}
fn icon(action: Action, liked: bool) -> &'static str {
    match action {
        Like if liked => "liked",
        Like => "like",
        Next => "play-solid",
        Queue => "queue",
        Playlist => "add",
        Deck => "decks",
        Leave => "close",
        Artist => "headphones",
        Album => "albums",
        Tidal => "play-solid",
        Download => "download",
        Folder => "files",
        Link => "share",
        Block => "volume-off",
        Details => "more",
    }
}
pub(crate) fn label(action: Action, liked: bool, blocked: bool) -> &'static str {
    match action {
        Like if liked => "Unlike",
        Like => "Like",
        Next => "Play next",
        Queue => "Add to queue",
        Playlist => "Add to a playlist",
        Deck => "Put on a deck",
        Artist => "Go to the artist",
        Album => "Go to the album",
        Tidal => "Open in TIDAL",
        Download => "Download",
        Folder => "Show in folder",
        Link => "Copy link",
        Leave => "Remove from here",
        Block if blocked => "Show this song again",
        Block => "Hide this song",
        Details => "Song details",
    }
}
/// The menu of a song: only what can be done with it there.
pub(crate) fn song_entries(track: &Track, place: Place, liked: bool) -> Vec<ColumnsEntry> {
    let mut out = Vec::new();
    for group in actions(place) {
        for (i, action) in group.into_iter().filter(|a| offers(*a, track)).enumerate() {
            out.push(ColumnsEntry {
                key: shared(&format!("{action:?}")),
                label: shared(label(action, liked, track.blocked)),
                icon: shared(icon(action, liked)),
                line: i == 0 && !out.is_empty(),
                more: matches!(action, Playlist | Deck),
                ..ColumnsEntry::default()
            });
        }
    }
    out
}
/// The menu of the headings: every column but the title, the records, and how songs meet.
pub(crate) fn heading_entries(layout: &ColumnsLayout, automix: bool) -> Vec<ColumnsEntry> {
    let check = |key: String, label: &str, checked: bool, line: bool| ColumnsEntry { key: shared(&key), label: shared(label), check: true, checked, line, ..ColumnsEntry::default() };
    let mut out: Vec<ColumnsEntry> =
        layout.columns.iter().filter(|c| c.key != "title").map(|c| check(format!("column:{}", c.key), if c.key == "index" { "Number" } else { heading(&c.key) }, c.shown, false)).collect();
    out.push(check("grouped".into(), "Group by album", layout.grouped, true));
    out.push(check("automix".into(), "Automix", automix, false));
    out
}
fn playlist_entries(app: &App) -> Vec<ColumnsEntry> {
    let entry = |key: String, label: &str, icon: &str, line: bool| ColumnsEntry { key: shared(&key), label: shared(label), icon: shared(icon), line, ..ColumnsEntry::default() };
    let mut out = vec![entry("back".into(), "Back", "back", false), entry("new".into(), "New playlist", "add", true)];
    out.extend(app.store.playlists().unwrap_or_default().into_iter().enumerate().map(|(i, (id, name))| entry(format!("into:{id}"), &name, "playlists", i == 0)));
    out
}
fn deck_entries() -> Vec<ColumnsEntry> {
    let entry = |key: &str, label: &str, icon: &str, line: bool| ColumnsEntry { key: shared(key), label: shared(label), icon: shared(icon), line, ..ColumnsEntry::default() };
    vec![entry("back", "Back", "back", false), entry("deck:0", "On the left deck", "decks", true), entry("deck:1", "On the right deck", "decks", false)]
}
fn put(ui: &AppWindow, entries: Vec<ColumnsEntry>) {
    let g = ui.global::<Global>();
    let tall = 12 + entries.iter().map(|e| if e.line { 35 } else { 26 }).sum::<i32>();
    g.set_menu_tall(tall as f32);
    g.set_menu(ModelRc::new(VecModel::from(entries)));
    g.set_menu_shown(true);
}
pub(crate) fn song_menu(ui: &AppWindow, app: &App) {
    let Some((track, _, place)) = &app.columns.pressed else { return };
    put(ui, song_entries(track, *place, app.liked(track)));
}
/// The menu of a playlist's tab.
pub(crate) fn tab_entries() -> Vec<ColumnsEntry> {
    let entry = |key: &str, label: &str, icon: &str, line: bool| ColumnsEntry { key: shared(key), label: shared(label), icon: shared(icon), line, ..ColumnsEntry::default() };
    vec![entry("tab:play", "Play", "play-solid", false), entry("tab:queue", "Add to queue", "queue", false), entry("tab:decks", "On two decks", "decks", false), entry("tab:rename", "Rename", "rename", true), entry("tab:delete", "Delete", "trash", false)]
}
pub(crate) fn tab_menu(ui: &AppWindow) {
    put(ui, tab_entries());
}
pub(crate) fn heading_menu(ui: &AppWindow, app: &App) {
    put(ui, heading_entries(&app.columns.layout, app.settings.automix));
}

/// Do what an item says.
pub(crate) fn pick(ui: &AppWindow, app: &mut App, what: &str) {
    let g = ui.global::<Global>();
    // The headings' menu stays, so several columns can be turned on one after another.
    if let Some(key) = what.strip_prefix("column:") {
        app.columns.layout.turn(key);
        columns::relaid(ui, app);
        return heading_menu(ui, app);
    }
    if what == "grouped" {
        columns::group(ui, app);
        return heading_menu(ui, app);
    }
    if what == "automix" {
        let on = !app.settings.automix;
        crate::prefs::set(ui, app, "automix", if on { "true" } else { "false" });
        ui.global::<crate::Mixing>().set_on(on);
        return heading_menu(ui, app);
    }
    if let Some(what) = what.strip_prefix("tab:") {
        g.set_menu_shown(false);
        let Some(id) = app.columns.tab else { return };
        if what != "rename" {
            return menus::pick_tile(ui, app, "playlist", &id.to_string(), what);
        }
        let name = app.store.playlists().unwrap_or_default().into_iter().find(|(i, _)| *i == id).map(|(_, n)| n);
        if let Some(name) = name {
            g.set_name_was(shared(&name));
            g.set_naming(true);
        }
        return;
    }
    let say = |text: String| ui.global::<crate::Nav>().invoke_say(shared(&text));
    let Some((track, index, place)) = app.columns.pressed.clone() else { return };
    match what {
        "Playlist" => return put(ui, playlist_entries(app)),
        "Deck" => return put(ui, deck_entries()),
        "back" => return song_menu(ui, app),
        _ => g.set_menu_shown(false),
    }
    match what {
        "Like" => {
            let liked = app.toggle_like(track.clone());
            if app.last_track == track.id {
                ui.global::<crate::Player>().set_liked(liked);
            }
            crate::load_sidebar(ui, app);
            if place == Place::Liked { columns::list_anew(ui, app) } else { columns::facts(ui, app) }
        }
        "Next" => {
            let mut q = app.engine.state().queue.as_ref().clone();
            q.push_next(track.clone());
            let _ = app.engine.send(Command::Queue(q));
            say(format!("{} plays next.", track.title));
        }
        "deck:0" | "deck:1" => crate::decks::put(app, track, usize::from(what == "deck:1")),
        "Queue" => {
            let _ = app.engine.send(Command::Append(vec![track.clone()]));
            say(format!("{} joins the end of the queue.", track.title));
        }
        "Leave" => match place {
            Place::Queue => {
                let mut q = app.engine.state().queue.as_ref().clone();
                // The queue may have moved on since the menu opened.
                if q.tracks.get(index).is_none_or(|t| t.id != track.id) {
                    return;
                }
                let active = q.remove(index);
                if active {
                    let _ = app.engine.send(Command::Stop);
                }
                let _ = app.engine.send(Command::Queue(q));
            }
            Place::Playlist(id) => match app.store.remove_from_playlist(id, &track.id) {
                Ok(true) => {
                    say("Taken out of the playlist".into());
                    columns::list_anew(ui, app);
                }
                Ok(false) => {}
                Err(e) => say(crate::unsaved(e)),
            },
            _ => {}
        },
        // The same way as a press on the name.
        "Artist" => crate::pages::artist(ui, app, &track),
        "Album" => columns::go_library(ui, app, Facet { album: Some(track.album.trim().to_owned()), ..Facet::default() }),
        "Tidal" => crate::outside::open(&track.location),
        "Download" => saving::sheet(ui, app, vec![track]),
        "Folder" => columns::show_file(app, index),
        "Link" => {
            copy(ui, &track.location);
            say("Link copied.".into());
        }
        "Block" => {
            let mut saved = track.clone();
            saved.blocked = !saved.blocked;
            block(ui, app, &saved);
        }
        "Details" => details(ui, app, &track),
        "less" => {
            g.set_details(false);
            let mut saved = track.clone();
            saved.blocked = true;
            block(ui, app, &saved);
        }
        "block-artist" => {
            g.set_details(false);
            let artist = track.artist.trim().to_owned();
            if !artist.is_empty() && !app.settings.blocked_artists.contains(&artist) {
                app.settings.blocked_artists.push(artist.clone());
                app.save();
            }
            say(format!("{artist} is left out of searches and suggestions."));
        }
        "new" => {
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let name = import::free_name(&taken, &format!("My playlist #{}", taken.len() + 1));
            match app.store.save_playlist(None, &name, std::slice::from_ref(&track)) {
                Ok(_) => say(format!("Added {} to {name}.", track.title)),
                Err(e) => say(crate::unsaved(e)),
            }
            crate::load_sidebar(ui, app);
        }
        _ => {
            if let Some(id) = what.strip_prefix("into:").and_then(|i| i.parse().ok()) {
                match app.store.add_to_playlist(id, &track) {
                    Ok(true) => say(format!("Added {}.", track.title)),
                    Ok(false) => say(format!("{} is in that playlist already.", track.title)),
                    Err(e) => say(crate::unsaved(e)),
                }
                if place == Place::Playlist(id) {
                    columns::list_anew(ui, app);
                }
            }
        }
    }
}
/// Copied through the field that may write to the clipboard; a test copies nothing.
pub(crate) fn copy(ui: &AppWindow, text: &str) {
    if crate::outside::quiet() {
        return;
    }
    let menu = ui.global::<crate::Menu>();
    menu.set_copying(shared(text));
    menu.set_copies(menu.get_copies() + 1);
}
fn block(ui: &AppWindow, app: &mut App, saved: &Track) {
    let text = match app.store.upsert(saved) {
        Ok(()) if saved.blocked => format!("{} is hidden from searches. Unblock it from its menu.", saved.title),
        Ok(()) => format!("{} is back in searches.", saved.title),
        Err(e) => e.to_string(),
    };
    for model in app.every_model() {
        model.update(&saved.id, |t| t.blocked = saved.blocked);
    }
    menus::again(ui, app);
    ui.global::<crate::Nav>().invoke_say(shared(&text));
}

fn fact(label: &str, value: impl AsRef<str>) -> ColumnsFact {
    let value = value.as_ref();
    ColumnsFact { label: shared(label), value: shared(if value.is_empty() { "\u{2014}" } else { value }), ..ColumnsFact::default() }
}
/// The four facts of a song's own card.
fn details(ui: &AppWindow, app: &App, track: &Track) {
    let g = ui.global::<Global>();
    let art = app.covers.borrow_mut().of(track, DETAILS);
    g.set_d_title(shared(&track.title));
    let by = crate::artists::names(track);
    g.set_d_artist(by.artist);
    g.set_d_artist_id(by.id);
    g.set_d_known(by.known);
    g.set_d_artists(by.artists);
    g.set_d_album(shared(&track.album));
    g.set_d_has_cover(art.is_some());
    g.set_d_cover(art.unwrap_or_default());
    let facts = vec![
        fact("Format", format_words(track)),
        fact("From", if track.is_local() { "This computer" } else { &track.source }),
        fact("Length", if track.duration > 0. { clock(track.duration) } else { String::new() }),
        fact("Played", match app.columns.plays_of(track) {
            0 => "Not yet".to_owned(),
            1 => "Once".into(),
            n => format!("{n} times"),
        }),
    ];
    g.set_d_facts(ModelRc::new(VecModel::from(facts)));
    g.set_details(true);
}
fn format_words(t: &Track) -> String {
    let codec = t.codec.to_uppercase();
    match () {
        _ if codec.is_empty() => "Known once it plays".into(),
        _ if t.bit_depth > 0 && t.sample_rate > 0 => format!("{codec}, {}-bit {} kHz", t.bit_depth, f64::from(t.sample_rate) / 1000.),
        _ if t.bitrate > 0 => format!("{codec}, {} kbps", kbps(t.bitrate)),
        _ => codec,
    }
}
/// Everything the properties panel says of a song.
pub(crate) fn properties(track: &Track, plays: u32, genre: Option<&str>, liked: bool, normalised: bool) -> Vec<ColumnsFact> {
    let head = |text: &str| ColumnsFact { heading: shared(text), ..ColumnsFact::default() };
    let some = |n: u32, unit: &str| if n > 0 { format!("{n}{unit}") } else { String::new() };
    let mut out = vec![
        head("METADATA"),
        fact("Title", &track.title),
        // The names are links, which the panel has beside the facts.
        if track.artist.trim().is_empty() { fact("Artist", "") } else { ColumnsFact { label: "Artist".into(), by: true, ..ColumnsFact::default() } },
        fact("Album", &track.album),
        fact("Length", if track.duration > 0. { clock(track.duration) } else { String::new() }),
        fact("Plays", some(plays, "")),
        fact("Added", if track.modified > 0 { rillune_core::stats::date(track.modified) } else { String::new() }),
        fact("Liked", if track.title.is_empty() { "" } else if liked { "Yes" } else { "No" }),
        head("TECHNICAL"),
        fact("Codec", track.codec.to_uppercase()),
        fact("Bitrate", some(kbps(track.bitrate), " kbps")),
        fact("Sample rate", some(track.sample_rate, " Hz")),
        fact("Bit depth", some(u32::from(track.bit_depth), "-bit")),
        fact("Quality", track.quality.replace('_', " ").to_lowercase()),
        fact("Loudness", if normalised { "Evened out" } else { "As recorded" }),
        head("WHERE"),
        fact("Source", &track.source),
        fact("Recording code", &track.isrc),
        fact("Location", &track.location),
    ];
    if let Some(genre) = genre.filter(|g| *g != NO_GENRE) {
        out.insert(4, fact("Genre", genre));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu follows the song's state and where it was right clicked, and it never offers
    /// something the app cannot do.
    #[test]
    fn the_menu_knows_where_it_was_called_from() {
        let flat = |place| actions(place).concat();
        assert!(!flat(Place::Library).contains(&Leave), "a library row has nowhere to leave");
        assert!(flat(Place::Playlist(1)).contains(&Leave));
        let queue = flat(Place::Queue);
        assert!(!queue.contains(&Queue) && !queue.contains(&Block), "a queue row is already queued, and blocking it would hide a song still playing");
        let file = Track { source: "Local".into(), artist: "A".into(), ..Default::default() };
        assert!(offers(Artist, &file) && !offers(Album, &file));
        assert!(!offers(Download, &file) && !offers(Link, &file));
        assert!(offers(Link, &Track { location: "https://example.test/x".into(), ..Default::default() }));
        assert_eq!((label(Like, false, false), label(Like, true, false)), ("Like", "Unlike"));
        assert_eq!((label(Block, false, false), label(Block, false, true)), ("Hide this song", "Show this song again"), "the way back is always offered");
        assert_eq!(label(Leave, false, false), "Remove from here", "the words hold for a queue and a playlist alike");
        for place in [Place::Library, Place::Search, Place::Liked, Place::History, Place::Playlist(1), Place::Queue] {
            let all = flat(place);
            assert!(all.contains(&Like));
            assert_eq!(all.last(), Some(&Details), "details last");
            assert!(all.iter().filter(|a| **a == Leave).count() <= 1, "leaving is offered once at most");
        }
    }

    #[test]
    fn a_songs_menu_leaves_out_what_it_has_nothing_for_and_keeps_its_lines() {
        let words = |entries: &[ColumnsEntry]| entries.iter().map(|e| format!("{}{}", if e.line { "| " } else { "" }, e.label)).collect::<Vec<_>>();
        let file = Track { source: "Local".into(), title: "x".into(), artist: "A".into(), album: "B".into(), location: "C:/x.flac".into(), ..Default::default() };
        assert_eq!(
            words(&song_entries(&file, Place::Library, false)),
            ["Play next", "Add to queue", "Like", "Add to a playlist", "Put on a deck", "| Go to the artist", "| Hide this song", "Song details"].iter().flat_map(|w| if *w == "| Go to the artist" { vec![w.to_string(), "Go to the album".into()] } else { vec![w.to_string()] }).collect::<Vec<_>>()
        );
        // Nothing in the middle: still one line, not two.
        let bare = Track { source: "Local".into(), ..Default::default() };
        assert_eq!(words(&song_entries(&bare, Place::Queue, true)), ["Unlike", "Add to a playlist", "Put on a deck", "| Remove from here", "Song details"]);
    }

    #[test]
    fn the_headings_menu_has_every_column_but_the_title() {
        let layout = ColumnsLayout::default();
        let entries = heading_entries(&layout, false);
        assert_eq!(entries.len(), layout.columns.len() + 1);
        assert!(entries.iter().all(|e| e.check && e.key != "column:title" && !e.label.is_empty()));
        assert!(entries.iter().any(|e| e.key == "column:rate" && !e.checked));
        assert!(entries.iter().any(|e| e.key == "grouped" && e.line && e.checked));
        assert!(entries.last().is_some_and(|e| e.label == "Automix" && !e.checked));
        assert!(heading_entries(&layout, true).last().is_some_and(|e| e.label == "Automix" && e.checked));
    }

    #[test]
    fn the_facts_of_a_song_read_cleanly() {
        let t = Track { title: "x".into(), codec: "flac".into(), bitrate: 912_000, sample_rate: 44_100, bit_depth: 16, quality: "HIGH_RES".into(), source: "Local".into(), ..Default::default() };
        assert_eq!(format_words(&t), "FLAC, 16-bit 44.1 kHz");
        assert_eq!(format_words(&Track { codec: "opus".into(), bitrate: 160, ..Default::default() }), "OPUS, 160 kbps");
        assert_eq!(format_words(&Track::default()), "Known once it plays");
        let facts = properties(&t, 0, Some("Folk"), true, false);
        let of = |label: &str| facts.iter().find(|f| f.label == label).unwrap().value.to_string();
        assert_eq!((of("Plays"), of("Bitrate"), of("Quality"), of("Genre"), of("Liked")), ("\u{2014}".into(), "912 kbps".into(), "high res".into(), "Folk".into(), "Yes".into()));
        assert_eq!(of("Loudness"), "As recorded");
        assert_eq!(of("Artist"), "\u{2014}", "nobody is no link");
        let known = properties(&Track { artist: "Kai".into(), ..t.clone() }, 0, None, false, true);
        assert!(known.iter().any(|f| f.by && f.label == "Artist"));
        assert_eq!(facts.iter().filter(|f| !f.heading.is_empty()).count(), 3);
    }
}
