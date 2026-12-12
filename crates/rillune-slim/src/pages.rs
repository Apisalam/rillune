//! What the service has beside songs: the shelves under an artist, and the artists, records
//! and playlists a search finds.

use crate::{App, AppWindow, HomeShelf, Lists, Tile, View, home, shared, tile, tiles};
use rillune_core::{
    model::Track,
    provider,
    source::{Card, Filter, Kind, Page, Shelf, ytm},
    work::Ticket,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

/// How many cards a shelf has; the rest is a press on "Show all" away.
const SHOWN: usize = 20;

#[derive(Default)]
pub(crate) struct Found {
    /// The search the cards are of, and the cards.
    query: String,
    asked: u64,
    cards: Vec<Card>,
}

/// A card of the service. What it names is opened, or played if it is a song.
fn card(app: &mut App, c: &Card, place: &str) -> Tile {
    let t = match &c.track {
        Some(t) if !t.thumbnail.is_empty() => t.clone(),
        _ => home::card_track(&c.id, &c.thumbnail),
    };
    app.want_art([&t]);
    let (kind, key) = if c.kind.plays() { ("shelf-song", place.to_owned()) } else { ("remote", c.id.clone()) };
    let mut x = tile(app, &c.title, &c.subtitle, app.cover_of(&t).as_deref(), kind, &key);
    x.round = c.kind == Kind::Artist;
    x
}
fn shelf(app: &mut App, s: &Shelf, i: usize) -> HomeShelf {
    let list = s.cards.iter().take(SHOWN).enumerate().map(|(j, c)| card(app, c, &format!("{i}:{j}"))).collect();
    let more = if s.more.is_empty() { String::new() } else { s.more.clone() };
    HomeShelf { key: shared(&more), title: shared(&s.title), note: shared(if more.is_empty() { "" } else { "Show all" }), tiles: tiles(list) }
}
/// The shelves of the page that is open, if it is one of the service.
pub(crate) fn fill(ui: &AppWindow, app: &mut App) {
    let page = open_page(app).cloned();
    let shelves = page.as_ref().map(|p| p.shelves.clone()).unwrap_or_default();
    let list: Vec<HomeShelf> = shelves.iter().filter(|s| !s.cards.is_empty()).enumerate().map(|(i, s)| shelf(app, s, i)).collect();
    let g = ui.global::<Lists>();
    g.set_page_shelves(ModelRc::new(VecModel::from(list)));
    g.set_page_about(shared(page.as_ref().map_or("", |p| p.description.trim())));
}
fn open_page(app: &App) -> Option<&Page> {
    let (kind, key) = app.view.collection.as_ref()?;
    (kind == "remote").then(|| app.home.page(key)).flatten()
}
/// The songs of the shelf a card stands in, and which of them it is.
pub(crate) fn song(app: &App, key: &str) -> Option<(Vec<Track>, usize)> {
    let (i, j) = key.split_once(':')?;
    let (i, j): (usize, usize) = (i.parse().ok()?, j.parse().ok()?);
    let s = open_page(app)?.shelves.iter().filter(|s| !s.cards.is_empty()).nth(i)?;
    let wanted = s.cards.get(j)?.track.clone()?;
    let songs: Vec<Track> = s.cards.iter().filter_map(|c| c.track.clone()).collect();
    let at = songs.iter().position(|t| t.id == wanted.id)?;
    Some((songs, at))
}

/// Who made a song or a record: their page of the service where there is one, and what is
/// here by them where not.
pub(crate) fn artist(ui: &AppWindow, app: &mut App, track: &Track) {
    let here = app.store.count_group("Artist", &track.artist).unwrap_or(0);
    let remote = !app.settings.offline && !track.artist_id.is_empty() && (here == 0 || !track.is_local());
    let to = if remote { ("remote", track.artist_id.clone()) } else { ("artist", track.artist.clone()) };
    open(ui, app, to.0, &to.1);
}
pub(crate) fn album(ui: &AppWindow, app: &mut App, track: &Track) {
    let here = app.store.count_group("Album", &track.album).unwrap_or(0);
    let remote = !app.settings.offline && !track.album_id.is_empty() && (here < 3 || !track.is_local());
    let to = if remote { ("remote", track.album_id.clone()) } else { ("album", track.album.clone()) };
    open(ui, app, to.0, &to.1);
}
pub(crate) fn open(ui: &AppWindow, app: &mut App, kind: &str, key: &str) {
    if !key.is_empty() {
        crate::go(ui, app, View { page: crate::Page::Collection, collection: Some((kind.to_owned(), key.to_owned())) });
    }
}
/// Everything the service has by an artist of the library: their page there, if it knows them.
pub(crate) fn everything(ui: &AppWindow, app: &mut App, name: &str) {
    let known = app.store.group_songs("Artist", name).unwrap_or_default().into_iter().map(|t| t.artist_id).find(|id| id.starts_with("UC"));
    if let Some(id) = known {
        open(ui, app, "remote", &id);
        return;
    }
    let name = name.to_owned();
    app.prefs.away(move || {
        let found = ytm::search(&name, Filter::Artists, &Ticket::detached());
        Box::new(move |ui, app| {
            let id = found.ok().and_then(|f| f.cards.into_iter().find(|c| c.kind == Kind::Artist && c.title.eq_ignore_ascii_case(&name))).map(|c| c.id);
            match id {
                Some(id) if app.view.collection.as_ref().is_some_and(|(k, n)| k == "artist" && *n == name) => open(ui, app, "remote", &id),
                Some(_) => {}
                None => ui.global::<crate::Nav>().invoke_say(shared(&format!("The service does not know {name}."))),
            }
        })
    });
}

/// Look for what is not a song, once the songs of a search are there.
pub(crate) fn search(ui: &AppWindow, app: &mut App, query: &str) {
    let tidal = app.searched() == rillune_core::source::tidal::SOURCE;
    if app.found.query == query || app.settings.offline || (app.searched() != provider::MUSIC && !tidal) {
        return;
    }
    app.found.query = query.to_owned();
    app.found.asked += 1;
    let (asked, query) = (app.found.asked, query.to_owned());
    let _ = ui;
    if tidal {
        app.prefs.away(move || {
            let cards = rillune_core::source::tidal::fresh(&rillune_core::store::data_dir())
                .and_then(|a| rillune_core::source::tidal::search_cards(&a, &query))
                .unwrap_or_default();
            Box::new(move |ui, app| {
                if app.found.asked == asked {
                    app.found.cards = cards;
                    refresh(ui, app);
                }
            })
        });
        return;
    }
    app.prefs.away(move || {
        let ticket = Ticket::detached();
        let mut cards: Vec<Card> = Vec::new();
        std::thread::scope(|s| {
            let parts: Vec<_> = [Filter::Artists, Filter::Albums, Filter::Playlists]
                .into_iter()
                .map(|f| {
                    let (q, t) = (&query, &ticket);
                    s.spawn(move || ytm::search(q, f, t).map(|f| f.cards).unwrap_or_default())
                })
                .collect();
            for p in parts {
                cards.extend(p.join().unwrap_or_default().into_iter().take(12));
            }
        });
        Box::new(move |ui, app| {
            if app.found.asked == asked {
                app.found.cards = cards;
                refresh(ui, app);
            }
        })
    });
}
/// Nothing is searched for any more.
pub(crate) fn clear(ui: &AppWindow, app: &mut App) {
    app.found.asked += 1;
    app.found.query.clear();
    app.found.cards = Vec::new();
    ui.global::<Lists>().set_found_cards(ModelRc::default());
}
/// The search is shown again: its cards are made again if they were let go of at rest.
pub(crate) fn shown(ui: &AppWindow, app: &mut App) {
    if !app.found.cards.is_empty() && ui.global::<Lists>().get_found_cards().row_count() == 0 {
        refresh(ui, app);
    }
}
/// The cards a search found, drawn again as their pictures come.
pub(crate) fn refresh(ui: &AppWindow, app: &mut App) {
    let cards = app.found.cards.clone();
    let mut list = Vec::new();
    for (title, kinds) in [("Artists", &[Kind::Artist][..]), ("Albums", &[Kind::Album, Kind::Single]), ("Playlists", &[Kind::Playlist])] {
        let row: Vec<Tile> = cards.iter().filter(|c| kinds.contains(&c.kind)).map(|c| card(app, c, "")).collect();
        if !row.is_empty() {
            list.push(HomeShelf { title: shared(title), tiles: tiles(row), ..HomeShelf::default() });
        }
    }
    ui.global::<Lists>().set_found_cards(ModelRc::new(VecModel::from(list)));
}
