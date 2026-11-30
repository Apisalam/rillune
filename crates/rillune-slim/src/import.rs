//! The import window: a link, an account, this computer or a playlist file; what was found
//! under the name it will be saved with. Nothing is saved before the listener has seen it.

use crate::{App, AppWindow, Choice, ImportSong, Importing, Nav, load_sidebar, plural, shared};
use rillune_core::{imports, model::Track, provider, work::Ticket};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

/// A playlist an account has, before its songs are read.
#[derive(Clone)]
struct Listed {
    service: &'static str,
    id: String,
    name: String,
    note: String,
}

#[derive(Default)]
pub(crate) struct Import {
    found: Vec<Track>,
    lists: Vec<Listed>,
    /// Counts what was asked for, so an answer to an earlier question is dropped.
    asked: usize,
    /// When the watched folders are read again.
    again: Option<std::time::Instant>,
}

/// Soon after the start and every few minutes, the folders the listener added are read
/// again, quietly: only files that are new or changed cost anything.
pub(crate) fn step(app: &mut App) {
    let now = std::time::Instant::now();
    let next = *app.import.again.get_or_insert(now + std::time::Duration::from_secs(6));
    if now < next || app.imports.is_some() {
        return;
    }
    app.import.again = Some(now + std::time::Duration::from_secs(5 * 60));
    let paths = app.settings.watched_now();
    if paths.is_empty() {
        return;
    }
    let (database, covers) = (app.data.join("library.sqlite"), app.data.join("covers"));
    app.prefs.away(move || {
        let found = rillune_core::library::scan(rillune_core::library::Scan { paths, database, covers }, &Ticket::detached()).map_or(0, |(_, new, _)| new);
        Box::new(move |ui, app| {
            if found > 0 {
                rillune_core::better::forget();
                app.tiles_stale = true;
                if app.view.page == crate::Page::Library {
                    crate::load_library(ui, app);
                }
                ui.global::<Nav>().invoke_say(shared(&format!("{} in your folders.", plural(found, "new song"))));
            }
        })
    });
}

/// Every playlist the signed-in accounts hold. One that does not answer is left out, with
/// the reason said.
fn account_lists() -> (Vec<Listed>, String) {
    use rillune_core::source::subsonic;
    let (mut lists, mut notes) = (Vec::new(), Vec::new());
    if subsonic::signed_in() {
        match subsonic::playlists() {
            Ok(all) => lists.extend(all.into_iter().map(|(id, name, count)| Listed {
                service: subsonic::SOURCE,
                id,
                name,
                note: format!("{count} songs on your music server"),
            })),
            Err(e) => notes.push(format!("Music server: {e}")),
        }
    }
    if lists.is_empty() && notes.is_empty() {
        notes.push("Connect your music server in Settings, and its playlists are here.".into());
    }
    (lists, notes.join("  "))
}

fn account_list(list: &Listed) -> anyhow::Result<Vec<Track>> {
    use rillune_core::source::subsonic;
    subsonic::playlist(&list.id)
}

/// A name no playlist has yet.
pub(crate) fn free_name(taken: &[String], wanted: &str) -> String {
    let base = match wanted.trim() {
        "" => "Imported playlist",
        w => w,
    };
    let mut name = base.to_owned();
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
        name = format!("{base} ({n})");
        n += 1;
    }
    name
}

/// Read a playlist away from the window and show what it holds.
fn read(ui: &AppWindow, app: &mut App, from: String, name: String, read: impl FnOnce() -> anyhow::Result<(String, Vec<Track>)> + Send + 'static) {
    let g = ui.global::<Importing>();
    g.set_busy(true);
    g.set_note(SharedString::default());
    app.import.asked += 1;
    let asked = app.import.asked;
    app.prefs.away(move || {
        let answer = read().map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            if app.import.asked != asked {
                return;
            }
            let g = ui.global::<Importing>();
            g.set_busy(false);
            match answer {
                Ok((_, tracks)) if tracks.is_empty() => g.set_note(shared("There are no songs in it.")),
                Ok((own, tracks)) => found(ui, app, from, if own.is_empty() { name } else { own }, tracks),
                Err(e) => g.set_note(shared(&e)),
            }
        })
    });
}

fn found(ui: &AppWindow, app: &mut App, from: String, name: String, tracks: Vec<Track>) {
    let g = ui.global::<Importing>();
    let rows: Vec<ImportSong> = tracks
        .iter()
        .take(200)
        .map(|t| ImportSong {
            title: shared(&t.title),
            artist: shared(&t.artist),
            source: shared(match () {
                _ if t.is_local() => "This computer",
                _ if imports::imported(&t.source) => "Found when it plays",
                _ => provider::current_source(&t.source),
            }),
        })
        .collect();
    g.set_name(shared(&name));
    g.set_count(tracks.len() as i32);
    g.set_found_note(shared(&format!("{} from {from}", plural(tracks.len(), "song"))));
    g.set_songs(ModelRc::new(VecModel::from(rows)));
    g.set_found(true);
    app.import.found = tracks;
}

fn way(ui: &AppWindow, app: &mut App, way: i32) {
    let g = ui.global::<Importing>();
    g.set_way(way);
    g.set_found(false);
    g.set_note(SharedString::default());
    g.set_busy(way == 1);
    app.import.found.clear();
    app.import.asked += 1;
    if way != 1 {
        return;
    }
    let asked = app.import.asked;
    app.prefs.away(move || {
        let (lists, note) = account_lists();
        Box::new(move |ui, app| {
            if app.import.asked != asked {
                return;
            }
            let g = ui.global::<Importing>();
            g.set_busy(false);
            g.set_note(shared(&note));
            let rows: Vec<Choice> = lists.iter().map(|l| Choice { label: shared(&l.name), value: shared(&l.note) }).collect();
            g.set_lists(ModelRc::new(VecModel::from(rows)));
            app.import.lists = lists;
        })
    });
}

/// Songs or a folder from this computer, read into the library.
fn scan(app: &mut App, folder: bool) {
    if app.imports.is_some() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (database, covers) = (app.data.join("library.sqlite"), app.data.join("covers"));
    app.imports = Some(rx);
    // The dialog and the scan both run off the window's thread.
    app.prefs.away(move || {
        let dialog = crate::outside::Dialog::new().set_title(if folder { "Import a music folder" } else { "Import songs" });
        let paths: Vec<PathBuf> = if folder { dialog.pick_folder().into_iter().collect() } else { dialog.pick_files().unwrap_or_default() };
        let watched = if folder { paths.first().cloned() } else { None };
        let answer = if paths.is_empty() {
            Ok((0, 0, 0))
        } else {
            rillune_core::library::scan(rillune_core::library::Scan { paths, database, covers }, &Ticket::detached()).map_err(|e| e.to_string())
        };
        let _ = tx.send(answer);
        Box::new(move |_, app| {
            if let Some(folder) = watched {
                app.settings.watch(&folder);
                app.save();
            }
        })
    });
}

fn save(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Importing>();
    let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
    let name = free_name(&taken, g.get_name().as_str());
    let tracks = std::mem::take(&mut app.import.found);
    match app.store.save_playlist(None, &name, &tracks) {
        Ok(id) => {
            g.set_shown(false);
            g.set_found(false);
            load_sidebar(ui, app);
            ui.global::<Nav>().invoke_say(shared(&format!("Imported {name}: {}.", plural(tracks.len(), "song"))));
            let weak = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(1), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Nav>().invoke_open("playlist".into(), shared(&id.to_string()));
                }
            });
        }
        Err(e) => {
            g.set_note(shared(&e.to_string()));
            app.import.found = tracks;
        }
    }
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Importing>();
    let (a, weak) = (app.clone(), ui.as_weak());
    ui.global::<Nav>().on_import(move || {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<Importing>();
        let at = g.get_way();
        way(&ui, &mut a.borrow_mut(), at);
        g.set_shown(true);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_turn(move |to| {
        let Some(ui) = weak.upgrade() else { return };
        way(&ui, &mut a.borrow_mut(), to);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_look(move |link| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let link = link.trim().to_owned();
        if link.is_empty() {
            return;
        }
        // "https://open.spotify.com/…" is from spotify.com.
        let host = link.split("://").nth(1).unwrap_or(&link).split('/').next().unwrap_or_default().to_owned();
        let from = host.trim_start_matches("www.").trim_start_matches("open.").to_owned();
        let tools = app.tools();
        read(&ui, &mut app, from, "Imported playlist".into(), move || provider::playlist(&tools, &link, &Ticket::detached()).map(|t| (String::new(), t)));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_take(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let Some(list) = app.import.lists.get(i.max(0) as usize).cloned() else { return };
        read(&ui, &mut app, list.service.into(), list.name.clone(), move || account_list(&list).map(|t| (list.name.clone(), t)));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_choose(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        match what.as_str() {
            "folder" | "songs" => {
                ui.global::<Importing>().set_shown(false);
                scan(&mut app, what == "folder");
            }
            _ => read(&ui, &mut app, "a file".into(), "Imported playlist".into(), || {
                let path = crate::outside::Dialog::new().set_title("A playlist file").add_filter("Playlists", &["m3u", "m3u8", "pls", "xspf", "csv", "json"]).pick_file();
                let path = path.ok_or_else(|| anyhow::anyhow!("No file was chosen."))?;
                imports::playlist_file(&path)
            }),
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        a.borrow_mut().import.found.clear();
        ui.global::<Importing>().set_found(false);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_save(move || {
        let Some(ui) = weak.upgrade() else { return };
        save(&ui, &mut a.borrow_mut());
    });
}

#[cfg(test)]
mod tests {
    use super::free_name;

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let taken = ["Night".to_owned(), "night (2)".to_owned()];
        assert_eq!(free_name(&taken, " Night "), "Night (3)");
        assert_eq!(free_name(&taken, "Day"), "Day");
        assert_eq!(free_name(&[], "  "), "Imported playlist");
    }
}
