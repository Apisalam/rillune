//! The About section of an artist page: a few calm words about the artist and their whole
//! work on one line by year. The facts come from MusicBrainz and the words from Wikipedia,
//! through `rillune_core::about`. It is filled in away from the window and shown when it
//! comes, so the page never waits on it; nothing is drawn when nothing was found.

use crate::{About, AboutWork, App, AppWindow, Nav, shared};
use rillune_core::{
    about::{self, Ask, Form},
    source::{Filter, Kind, tidal, ytm},
    store,
    work::Ticket,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};

/// Answers the section's buttons: a link opens in the browser, a release opens its page.
pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let about = ui.global::<About>();
    about.on_link(|url| {
        // Only the http(s) addresses the core itself put there, never anything else.
        if url.starts_with("https://") || url.starts_with("http://") {
            crate::outside::open(url.as_str());
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    about.on_work(move |title| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        work(&ui, &mut app, title.as_str());
    });
}

/// Where what is found is kept, apart from the covers and lyrics.
fn dir(app: &App) -> std::path::PathBuf {
    app.data.join("about")
}

/// Letters and digits alone, so two ways to write a title compare as one.
fn plain(text: &str) -> String {
    let base = text.split(['(', '[']).next().unwrap_or(text);
    let base = if base.trim().is_empty() { text } else { base };
    base.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// What the open artist page can be asked about, with the name to show and whether it is a
/// TIDAL page; nothing when the open page is not an artist page.
fn ask(app: &App) -> Option<(Ask, String, bool)> {
    let (kind, key) = app.view.collection.as_ref()?;
    let tidal = key.starts_with("tidal:");
    // The artist's songs, as the page lists them, give titles to tell two of a name apart.
    let songs = app.songs.tracks();
    let mut known: Vec<String> = Vec::new();
    for t in songs.iter().take(60) {
        known.push(t.title.clone());
        if !t.album.trim().is_empty() {
            known.push(t.album.clone());
        }
    }
    let (name, service) = match kind.as_str() {
        // An artist of the library, by name; a service id of theirs helps where a song carries one.
        "artist" => {
            let id = songs.iter().map(|t| t.artist_id.clone()).find(|id| id.starts_with("UC") || id.starts_with("tidal:artist:")).unwrap_or_default();
            (key.clone(), id)
        }
        // A page of the service, by its id; its name is the page's title.
        "remote" if key.starts_with("UC") || key.starts_with("tidal:artist:") => {
            let name = app.home.page(key).map(|p| p.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| key.clone());
            // The records under the page add their names to what tells artists apart.
            if let Some(p) = app.home.page(key) {
                for s in &p.shelves {
                    known.extend(s.cards.iter().filter(|c| matches!(c.kind, Kind::Album | Kind::Single)).map(|c| c.title.clone()).take(20));
                }
            }
            (name, key.clone())
        }
        _ => return None,
    };
    if name.trim().is_empty() {
        return None;
    }
    known.sort();
    known.dedup();
    // Rillune's words are English; Wikipedia's are its own where there is one in the language.
    Some((Ask { name, service, known, language: String::new() }, kind.clone(), tidal))
}

/// Whether the page that was open when the asking began is still open.
fn here(app: &App, kind: &str, key: &str) -> bool {
    app.view.collection.as_ref().is_some_and(|(k, i)| k == kind && i == key)
}

/// Shows what was found, or draws no section when there is nothing.
fn apply(ui: &AppWindow, found: Option<&about::About>, tidal: bool) {
    let g = ui.global::<About>();
    let Some(a) = found.filter(|a| a.found()) else {
        g.set_shown(false);
        g.set_works(ModelRc::default());
        return;
    };
    g.set_facts(shared(&a.facts()));
    g.set_members(shared(&a.members_line()));
    g.set_source(shared(&a.source()));
    g.set_text(shared(&a.text));
    g.set_brief(shared(&a.short()));
    g.set_article(shared(&a.article));
    g.set_licence(shared(if a.text.is_empty() { "" } else { about::LICENCE }));
    g.set_licence_name(shared(if a.text.is_empty() { "" } else { about::LICENCE_NAME }));
    g.set_tidal(tidal);
    let mut last = 0u16;
    let works: Vec<AboutWork> = a
        .works
        .iter()
        .map(|w| {
            let start = w.year != last;
            last = w.year;
            AboutWork {
                title: shared(&w.title),
                year: shared(&w.year.to_string()),
                form: shared(w.form.label()),
                album: w.form == Form::Album,
                year_start: start,
                id: shared(&w.id),
            }
        })
        .collect();
    g.set_works(ModelRc::new(VecModel::from(works)));
    g.set_shown(true);
}

/// Begins to fill the About section for the page that is open. Shown fresh each time, so an
/// old artist's words never linger under a new one.
pub(crate) fn load(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<About>();
    g.set_more(false);
    g.set_shown(false);
    g.set_works(ModelRc::default());
    let Some((ask, kind, tidal)) = ask(app) else { return };
    let (dir, offline) = (dir(app), app.settings.offline);
    let key = app.view.collection.as_ref().map(|(_, k)| k.clone()).unwrap_or_default();
    app.prefs.away(move || {
        let found = about::look(&dir, &ask, offline);
        Box::new(move |ui, app| {
            if here(app, &kind, &key) {
                apply(ui, found.as_ref(), tidal);
            }
        })
    });
}

/// Opens a release of the line of time the way the page's albums open: the one of the
/// library if it is there, otherwise the service's own page for it.
pub(crate) fn work(ui: &AppWindow, app: &mut App, title: &str) {
    let title = title.trim().to_owned();
    if title.is_empty() {
        return;
    }
    if app.store.count_group("Album", &title).unwrap_or(0) > 0 {
        crate::pages::open(ui, app, "album", &title);
        return;
    }
    if app.settings.offline {
        ui.global::<Nav>().invoke_say(shared(&format!("\u{201c}{title}\u{201d} is not here, and you are offline.")));
        return;
    }
    // Look for the record on the service, by its name and the artist's, and open its page.
    let artist = app.view.collection.as_ref().map(|(_, k)| k.clone()).unwrap_or_default();
    let on_tidal = app.view.collection.as_ref().is_some_and(|(_, k)| k.starts_with("tidal:"));
    let query = format!("{title} {}", app.home.page(&artist).map(|p| p.title.clone()).unwrap_or_default());
    let want = plain(&title);
    app.prefs.away(move || {
        let id = if on_tidal {
            tidal::catalogue()
                .cards(&store::data_dir(), query.trim())
                .ok()
                .and_then(|cards| cards.into_iter().find(|c| matches!(c.kind, Kind::Album | Kind::Single) && plain(&c.title) == want).map(|c| c.id))
        } else {
            ytm::search(query.trim(), Filter::Albums, &Ticket::detached())
                .ok()
                .and_then(|f| f.cards.into_iter().find(|c| matches!(c.kind, Kind::Album | Kind::Single) && plain(&c.title) == want).map(|c| c.id))
        };
        Box::new(move |ui, app| match id {
            Some(id) => crate::pages::open(ui, app, "remote", &id),
            None => ui.global::<Nav>().invoke_say(shared(&format!("The service did not have \u{201c}{title}\u{201d}."))),
        })
    });
}
