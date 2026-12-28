//! What the service has beside songs: the shelves under an artist, and the artists, records
//! and playlists a search finds.

use crate::{
    App, AppWindow, HomeShelf, Lists, SEARCH_SETTLE, Tile, View, artists,
    growing::{self, Grown},
    home, renew, shared, tile, tiles, wake,
};
use rillune_core::{
    model::Track,
    provider,
    source::{Card, Filter, Kind, Page, Shelf, ytm},
    work::Ticket,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// How many cards a shelf has in its row, and of each kind a search shows; the rest is a press
/// on "Show all" away.
const SHOWN: usize = 20;

#[derive(Default)]
pub(crate) struct Found {
    /// The search the cards are of, and the cards. The number is the last question's: whoever
    /// still works on another stops.
    query: String,
    asked: Arc<AtomicU64>,
    cards: Vec<Card>,
    /// How far the lists of the pages that were opened lately are shown.
    open: Vec<(String, Open)>,
    /// Whose shelves the window has.
    drawn: String,
}
/// How far a page of the service is opened: its songs, and those of its shelves that are.
struct Open {
    songs: Grown,
    shelves: Vec<Option<Grown>>,
}
impl Open {
    fn list(&mut self, shelf: Option<usize>) -> Option<&mut Grown> {
        match shelf {
            None => Some(&mut self.songs),
            Some(i) => self.shelves.get_mut(i)?.as_mut(),
        }
    }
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
    if let Some(t) = c.track.as_ref().filter(|_| c.kind.plays()) {
        artists::under(&mut x, t, &c.subtitle);
    }
    x
}
/// The shelves of a page that hold something, as they are counted everywhere.
fn filled(p: &Page) -> impl Iterator<Item = &Shelf> {
    p.shelves.iter().filter(|s| !s.cards.is_empty())
}
/// A page of the service as Rillune shows it: an artist's shelves in one order.
pub(crate) fn arrange(p: &mut Page) {
    if p.kind != Kind::Artist {
        return;
    }
    p.shelves.sort_by_key(|s| growing::rank(&s.title));
    for s in p.shelves.iter_mut().filter(|s| s.title.eq_ignore_ascii_case("Fans might also like")) {
        s.title = "Artists like this".into();
    }
}
fn shelf(app: &mut App, s: &Shelf, i: usize, open: Option<&Grown>) -> HomeShelf {
    let n = open.map_or(SHOWN, |g| g.shown);
    let list = s.cards.iter().take(n).enumerate().map(|(j, c)| card(app, c, &format!("{i}:{j}"))).collect();
    // TIDAL's lists have pages of their own.
    let page = if s.rest.is_empty() && s.more.starts_with("tidal:") { s.more.as_str() } else { "" };
    HomeShelf {
        key: shared(page),
        title: shared(&s.title),
        tiles: tiles(list),
        open: open.is_some(),
        more: !s.rest.is_empty() || s.cards.len() > SHOWN,
        button: open.map_or("", |g| g.button(s.cards.len(), s.rest.is_empty())).into(),
        busy: open.is_some_and(|g| g.busy),
        failed: open.map_or("", |g| &g.failed).into(),
        ..HomeShelf::default()
    }
}
/// How far the page that is open is shown, made new for one that was not open lately.
fn opened<'a>(app: &'a mut App, key: &str) -> Option<&'a mut Open> {
    let n = filled(app.home.page(key)?).count();
    let (home, all) = (&app.home, &mut app.found.open);
    all.retain(|(k, _)| home.page(k).is_some());
    let at = all.iter().position(|(k, _)| k == key).unwrap_or_else(|| {
        all.push((key.to_owned(), Open { songs: Grown::new(growing::FIRST), shelves: vec![None; n] }));
        all.len() - 1
    });
    // A page that was fetched again may have other shelves.
    all[at].1.shelves.resize(n, None);
    Some(&mut all[at].1)
}
/// The key of the page of the service that is open.
fn here(app: &App) -> Option<String> {
    app.view.collection.as_ref().filter(|(kind, _)| kind == "remote" && app.view.page == crate::Page::Collection).map(|(_, key)| key.clone())
}
/// The shelves of the page that is open, if it is one of the service, and its buttons.
pub(crate) fn fill(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Lists>();
    let page = here(app).and_then(|key| app.home.page(&key).cloned().map(|p| (key, p)));
    let Some((key, page)) = page else {
        g.set_page_shelves(ModelRc::default());
        g.set_page_about(SharedString::default());
        return;
    };
    let Some(open) = opened(app, &key) else { return };
    let (songs, shelves) = (open.songs.clone(), open.shelves.clone());
    let list: Vec<HomeShelf> = filled(&page).enumerate().map(|(i, s)| shelf(app, s, i, shelves[i].as_ref())).collect();
    let old = g.get_page_shelves();
    if app.found.drawn == key && old.row_count() == list.len() && old.iter().zip(&list).all(|(a, b)| a.title == b.title && a.key == b.key) {
        // Cards that are shown stay, with how far their row was scrolled.
        for (i, new) in list.into_iter().enumerate() {
            let Some(was) = old.row_data(i) else { continue };
            let mut now = HomeShelf { tiles: was.tiles.clone(), ..new.clone() };
            renew(&was.tiles, new.tiles.iter().collect(), true, |m| now.tiles = m);
            if now != was {
                old.set_row_data(i, now);
            }
        }
    } else {
        g.set_page_shelves(ModelRc::new(VecModel::from(list)));
        app.found.drawn = key;
    }
    g.set_page_about(shared(page.description.trim()));
    let (have, whole, artist) = (page.tracks.len(), page.rest.is_empty(), page.kind == Kind::Artist);
    let button = songs.button(have, whole || !artist);
    g.set_page_songs(songs.shown.min(have) as i32);
    g.set_songs_button(if artist || button.is_empty() { button.into() } else { shared(&format!("Show all {have}")) });
    g.set_songs_busy(songs.busy);
    g.set_songs_failed(shared(&songs.failed));
    g.set_songs_fewer(songs.shown.min(have) > growing::FIRST);
}
/// More of the songs of the page that is open, or of one of its shelves: what is here at once,
/// and the rest as soon as it is.
fn more(ui: &AppWindow, app: &mut App, shelf: Option<usize>) {
    let Some(key) = here(app) else { return };
    let Some(page) = app.home.page(&key).cloned() else { return };
    let (have, way, known): (usize, _, _) = match shelf {
        None => (page.tracks.len(), page.rest.clone(), page.tracks.iter().map(|t| t.id.clone()).collect()),
        Some(i) => {
            let Some(s) = filled(&page).nth(i) else { return };
            (s.cards.len(), s.rest.clone(), s.cards.iter().map(|c| c.id.clone()).collect())
        }
    };
    let artist = page.kind == Kind::Artist;
    let step = if shelf.is_some() { growing::CARDS } else if artist { growing::SONGS } else { have };
    let Some(list) = opened(app, &key).and_then(|o| o.list(shelf)) else { return };
    let fetch = list.more(step, have, way.is_empty() || (shelf.is_none() && !artist));
    let (turn, need) = (list.turn, list.missing(have));
    if fetch && app.settings.offline {
        if let Some(list) = opened(app, &key).and_then(|o| o.list(shelf)) {
            list.settle(have, "You are offline.".into());
        }
    } else if fetch {
        app.prefs.away(move || {
            let ticket = Ticket::detached();
            let (rest, failed) = growing::gather(way, need, known, |m| ytm::rest(m, &ticket));
            let failed = failed.map(|e| provider::explain(&e.to_string())).unwrap_or_default();
            Box::new(move |ui, app| came(ui, app, &key, shelf, turn, rest, failed))
        });
    } else if shelf.is_none() {
        art(app, &key, have);
    }
    fill(ui, app);
}
/// The rest of a list has come, or a part of it, or why not.
fn came(ui: &AppWindow, app: &mut App, key: &str, shelf: Option<usize>, turn: u64, rest: rillune_core::source::Rest, failed: String) {
    let shown = here(app).as_deref() == Some(key);
    let Some(list) = opened(app, key).and_then(|o| o.list(shelf)).filter(|l| l.busy && l.turn == turn) else { return };
    if !shown {
        // The page was left: it is asked for again when it is wanted again.
        let have = list.shown;
        list.settle(have, String::new());
        return;
    }
    let Some(page) = app.home.page_mut(key) else { return };
    let have = match shelf {
        None => {
            page.tracks.extend(rest.tracks);
            page.rest = rest.more;
            page.tracks.len()
        }
        Some(i) => {
            let Some(s) = page.shelves.iter_mut().filter(|s| !s.cards.is_empty()).nth(i) else { return };
            s.rest = rest.more.clone();
            let kind = s.cards[0].kind;
            s.cards.extend(growing::as_cards(rest, kind));
            s.cards.len()
        }
    };
    if let Some(list) = opened(app, key).and_then(|o| o.list(shelf)) {
        list.settle(have, failed);
    }
    if shelf.is_none() {
        let tracks = app.home.page(key).map(|p| p.tracks.clone()).unwrap_or_default();
        app.songs.set(tracks);
        app.songs.set_playing(&app.last_track);
        art(app, key, have);
    }
    fill(ui, app);
}
/// Ask for the covers of the songs that a press has shown.
fn art(app: &mut App, key: &str, have: usize) {
    let shown = opened(app, key).map_or(0, |o| o.songs.shown).min(have);
    let songs: Vec<Track> = app.home.page(key).map(|p| p.tracks[..shown].iter().rev().take(growing::SONGS).rev().cloned().collect()).unwrap_or_default();
    app.want_art(songs.iter());
}
fn open_page(app: &App) -> Option<&Page> {
    let (kind, key) = app.view.collection.as_ref()?;
    (kind == "remote").then(|| app.home.page(key)).flatten()
}
/// The songs of the shelf a card stands in, and which of them it is.
pub(crate) fn song(app: &App, key: &str) -> Option<(Vec<Track>, usize)> {
    let (i, j) = key.split_once(':')?;
    let (i, j): (usize, usize) = (i.parse().ok()?, j.parse().ok()?);
    let s = filled(open_page(app)?).nth(i)?;
    let wanted = s.cards.get(j)?.track.clone()?;
    let songs: Vec<Track> = s.cards.iter().filter_map(|c| c.track.clone()).collect();
    let at = songs.iter().position(|t| t.id == wanted.id)?;
    Some((songs, at))
}

/// Who made a song, from its menu: where the first of its names leads.
pub(crate) fn artist(ui: &AppWindow, app: &mut App, track: &Track) {
    if let Some(by) = track.credited().first() {
        artists::open(ui, app, &by.name, &by.id);
    }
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
    let known = app.store.group_songs("Artist", name).unwrap_or_default().iter().flat_map(Track::credited).find(|c| c.name == name && c.id.starts_with("UC")).map(|c| c.id);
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

/// Look for what is not a song, beside the songs of a search: neither waits for the other, and
/// what goes wrong here is said here. `again` is a press after it did.
pub(crate) fn search(ui: &AppWindow, app: &mut App, query: &str, again: bool) {
    let tidal = app.searched() == rillune_core::source::tidal::SOURCE;
    let lists = ui.global::<Lists>();
    if app.settings.offline || (app.searched() != provider::MUSIC && !tidal) {
        lists.set_cards_busy(false);
        return;
    }
    if app.found.query == query && !again {
        return;
    }
    app.found.query = query.to_owned();
    let asked = app.found.asked.fetch_add(1, Ordering::Relaxed) + 1;
    let (ticket, query) = (Ticket::from_flag(app.found.asked.clone(), asked), query.to_owned());
    lists.set_cards_busy(true);
    lists.set_cards_failed(SharedString::default());
    app.prefs.away(move || {
        let found = if tidal { rillune_core::source::tidal::catalogue().cards(&rillune_core::store::data_dir(), &query) } else { ytm::overview(&query, &ticket) };
        Box::new(move |ui, app| {
            if app.found.asked.load(Ordering::Relaxed) != asked {
                return;
            }
            let lists = ui.global::<Lists>();
            lists.set_cards_busy(false);
            match found {
                Ok(cards) => app.found.cards = cards,
                Err(e) => lists.set_cards_failed(shared(&provider::explain(&e.to_string()))),
            }
            refresh(ui, app);
        })
    });
}
/// Nothing is searched for any more.
pub(crate) fn clear(ui: &AppWindow, app: &mut App) {
    app.found.asked.fetch_add(1, Ordering::Relaxed);
    app.found.query.clear();
    app.found.cards = Vec::new();
    let lists = ui.global::<Lists>();
    lists.set_found_cards(ModelRc::default());
    lists.set_cards_busy(false);
    lists.set_cards_failed(SharedString::default());
}
/// The search is shown again: its cards are made again if they were let go of at rest, and what
/// it found is looked for again.
pub(crate) fn shown(ui: &AppWindow, app: &mut App) {
    let lists = ui.global::<Lists>();
    let query = lists.get_query();
    if app.asked.is_empty() && !query.trim().is_empty() {
        crate::search_local(ui, app, &query);
        slint::Timer::single_shot(SEARCH_SETTLE + Duration::from_millis(2), wake);
    } else if !app.found.cards.is_empty() && lists.get_found_cards().row_count() == 0 {
        refresh(ui, app);
    }
}
/// The listener pressed "Try again": what failed is asked for once more, and only that.
fn search_again(ui: &AppWindow, app: &mut App) {
    let query = app.asked.clone();
    if query.is_empty() || app.settings.offline {
        return;
    }
    let lists = ui.global::<Lists>();
    let songs = lists.get_search_failed();
    if songs {
        lists.set_search_failed(false);
        lists.set_search_note(SharedString::default());
        lists.set_searching(true);
        app.searching = true;
        app.seek.again(app.tools(), &query, &app.searched());
    }
    if !lists.get_cards_failed().is_empty() {
        if !songs {
            ytm::ask_again();
        }
        search(ui, app, &query, true);
    }
    if lists.get_cloud_failed() {
        lists.set_cloud_failed(false);
        lists.set_cloud_note(SharedString::default());
        lists.set_cloud_busy(true);
        app.cloud.ask(app.tools(), &query, rillune_core::source::soundcloud::SOURCE);
    }
}
/// The cards a search found, drawn again as their pictures come.
pub(crate) fn refresh(ui: &AppWindow, app: &mut App) {
    let cards = app.found.cards.clone();
    let mut list = Vec::new();
    for (title, kinds) in [("Artists", &[Kind::Artist][..]), ("Albums", &[Kind::Album, Kind::Single]), ("Playlists", &[Kind::Playlist])] {
        let row: Vec<Tile> = cards.iter().filter(|c| kinds.contains(&c.kind)).take(SHOWN).map(|c| card(app, c, "")).collect();
        if !row.is_empty() {
            list.push(HomeShelf { title: shared(title), tiles: tiles(row), ..HomeShelf::default() });
        }
    }
    let lists = ui.global::<Lists>();
    home::shelve(&lists.get_found_cards(), list, |m| lists.set_found_cards(m));
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let lists = ui.global::<Lists>();
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_more_songs(move || {
        let Some(ui) = weak.upgrade() else { return };
        more(&ui, &mut a.borrow_mut(), None);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_fewer_songs(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if let Some(open) = here(&app).and_then(|key| opened(&mut app, &key)) {
            open.songs.less(growing::FIRST);
        }
        fill(&ui, &mut app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_unfold(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let i = i.max(0) as usize;
        let Some(shelf) = here(&app).and_then(|key| opened(&mut app, &key)).and_then(|o| o.shelves.get_mut(i)) else { return };
        if shelf.take().is_some() {
            fill(&ui, &mut app);
        } else {
            *shelf = Some(Grown::new(0));
            more(&ui, &mut app, Some(i));
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_more_cards(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        more(&ui, &mut a.borrow_mut(), Some(i.max(0) as usize));
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_search_again(move || {
        let Some(ui) = weak.upgrade() else { return };
        search_again(&ui, &mut a.borrow_mut());
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_search_now(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        crate::search_local(&ui, &mut app, &text);
        // Enter: the letters are all there, so nothing is waited for. What failed is tried again.
        if let Some((_, since)) = &mut app.search_pending {
            *since = Instant::now().checked_sub(SEARCH_SETTLE).unwrap_or(*since);
            wake();
        } else {
            search_again(&ui, &mut app);
        }
    });
}
