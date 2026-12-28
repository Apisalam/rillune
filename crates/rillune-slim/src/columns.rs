//! The Columns design in this window: what its panels list, where its table is scrolled to,
//! and everything its toolbar, tabs, tree, headings and layout answer with.
//!
//! The window only has the lines that are on screen, each in a slot of its own; `paint` gives
//! a slot another line when the table is scrolled, and leaves the rest as they are. Nothing
//! is set that did not change, so a song that plays repaints its place in the bar, the clock
//! once a second, and the small analyser while that is on.

use crate::{
    App, AppWindow, Columns as Global, ColumnsBar, ColumnsFacet, ColumnsGroup, ColumnsHead, ColumnsKind, ColumnsNext, ColumnsPanel, ColumnsRow, ColumnsTab, Lists, Nav, Page, View, WEAR,
    artists::{Names, names},
    columns_layout::{self as kept, ColumnsLayout, Editor, Laid, Node, PANELS, presets},
    columns_list::{self as list, Branches, Built, Entry, Facet, FacetRow, HEADER, ROW, Row, Selection, Step},
    columns_menu as menu, columns_shots as shots, go, look, shared,
    songs::clock,
};
use rillune_core::{
    audio::{Command, State},
    model::{Queue, Track},
    spectrum::{self, BINS},
    store::Store,
};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The heading's height, and a line of the tree.
const HEAD: f32 = 26.;
/// The line under the list, while there is something to say or to press there.
const FOOT: i32 = 36;
const LEAF: i32 = 22;
/// What the tree's own parts leave its list: the modes, the filter and the two buttons.
fn room_of_tree(height: f32) -> i32 {
    (height - 72. - 37.).max(0.) as i32
}
/// A list this long is read on a thread of its own.
const LONG: usize = 300;
/// The most songs a press puts in the queue: the same as a queue keeps between two runs.
const QUEUE: usize = 5000;

/// The list that is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Place {
    #[default]
    Library,
    Liked,
    History,
    Playlist(i64),
    Queue,
    Search,
    /// The songs of a page of the service: an artist, a record or a playlist there.
    Page,
    /// The songs saved to this computer, the newest first.
    Downloads,
}
fn place_of(view: &View) -> Place {
    match (&view.page, &view.collection) {
        (Page::Liked, _) => Place::Liked,
        (Page::Recent, _) => Place::History,
        (Page::Queue, _) => Place::Queue,
        (Page::Search, _) => Place::Search,
        (Page::Downloads, _) => Place::Downloads,
        (Page::Collection, Some((kind, key))) if kind == "playlist" => key.parse().map_or(Place::Library, Place::Playlist),
        (Page::Collection, Some((kind, _))) if kind == "remote" => Place::Page,
        _ => Place::Library,
    }
}

/// What a slot of the table shows, to tell whether it has to be made again.
#[derive(Clone, Copy, PartialEq)]
struct Slot {
    made: u64,
    place: u32,
    chosen: bool,
    cursor: bool,
    playing: bool,
}

#[derive(Default)]
struct Models {
    tabs: Rc<VecModel<ColumnsTab>>,
    heads: Rc<VecModel<ColumnsHead>>,
    rows: Rc<VecModel<ColumnsRow>>,
    groups: Rc<VecModel<ColumnsGroup>>,
    facets: Rc<VecModel<ColumnsFacet>>,
    panels: Rc<VecModel<ColumnsPanel>>,
    bars: Rc<VecModel<ColumnsBar>>,
}

#[derive(Default)]
pub(crate) struct Columns {
    pub on: bool,
    pub layout: ColumnsLayout,
    editor: Editor,
    place: Place,
    /// Which page of the service is listed.
    page: String,
    rows: Rc<Vec<Row>>,
    seconds: f64,
    loading: bool,
    /// The whole library, kept while another tab is open, and how many songs it had.
    catalogue: Option<Rc<Vec<Row>>>,
    count: usize,
    counted: Option<Instant>,
    /// The list last asked for: an answer for an earlier one is dropped.
    asked: u64,
    pub built: Built,
    facet: Facet,
    branches: Branches,
    open: HashSet<String>,
    tree: Vec<FacetRow>,
    pub chosen: Selection,
    scroll: i32,
    /// The height the panel leaves the lines, and what of it the line under them takes.
    high: i32,
    room: i32,
    foot: Foot,
    tree_scroll: i32,
    tree_room: i32,
    /// The room for the layout, and the layout in it.
    size: (f32, f32),
    laid: Laid,
    /// The heading and the panel something is held over.
    onto_head: Option<usize>,
    onto_panel: Option<usize>,
    models: Models,
    /// Every list, facet, order or set of columns is another making.
    made: u64,
    slots: Vec<Option<Slot>>,
    group_slots: Vec<Option<(u64, u32)>>,
    /// Records on screen whose cover has still to be read.
    bare: Vec<usize>,
    covers: Option<slint::Timer>,
    playing: (String, Option<usize>),
    queue: Option<Arc<Queue>>,
    plays: HashMap<String, u32>,
    genres: HashMap<Box<str>, Arc<str>>,
    genres_asked: bool,
    /// The song a menu or the details are open for, its place, and the list it is in.
    pub pressed: Option<(Track, usize, Place)>,
    /// The playlist whose tab was right clicked, and whether it is being named anew.
    pub tab: Option<i64>,
    /// The downloads that are listed.
    saved: Vec<rillune_core::transfers::Item>,
    clicked: Option<(usize, Instant)>,
    found: (usize, String, String),
    stamp: PageStamp,
    analyser: Analyser,
    dropped: Vec<PathBuf>,
    said_of: String,
}

impl Columns {
    pub fn plays_of(&self, track: &Track) -> u32 {
        self.plays.get(&track.id).copied().unwrap_or(track.plays)
    }
    /// Whether the words of a song are on show here, which sets the pace of the clock.
    pub fn sings(&self) -> bool {
        self.layout.tree.holds("lyrics") && !self.editor.editing
    }
}

/// Read what the design keeps. The window opens with it when it is the design in Settings.
pub(crate) fn load(store: &Store, on: bool) -> Columns {
    Columns { on, layout: kept::load(store), ..Columns::default() }
}
fn save(app: &App) {
    kept::save(&app.store, &app.columns.layout);
}
/// The colour mode the whole window has while it is Columns.
pub(crate) fn mode(app: &App) -> Option<&'static str> {
    app.columns.on.then_some(if app.columns.layout.dark { "Dark" } else { "Light" })
}

/// Light or dark was chosen in Settings while this design is on: it is the design's now.
pub(crate) fn recolour(store: &Store, c: &mut Columns, value: &str, system_dark: bool) {
    if c.on {
        c.layout.dark = match value {
            "Light" => false,
            "System" => system_dark,
            _ => true,
        };
        kept::save(store, &c.layout);
    }
}

/// Its own greys, the same in every accent.
pub(crate) fn palette(ui: &AppWindow, app: &App) {
    if !app.columns.on {
        return;
    }
    let dark = app.columns.layout.dark;
    let [bg, panel, lowest, raised, border, grid, fg, muted, alt, head] = if dark {
        [0x15181d, 0x1a1e24, 0x101216, 0x262a31, 0x2a2f38, 0x191c21, 0xdfe2e8, 0x9aa1ab, 0x13161a, 0x1a1e24]
    } else {
        [0xeef0f3, 0xe6e9ed, 0xffffff, 0xdde3eb, 0xc9ced6, 0xedf0f3, 0x16191d, 0x5d6570, 0xf7f8fa, 0xf3f5f7]
    }
    .map(look::color);
    let g = ui.global::<Global>();
    g.set_dark(dark);
    g.set_bg(bg);
    g.set_panel(panel);
    g.set_lowest(lowest);
    g.set_raised(raised);
    g.set_border(border);
    g.set_grid(grid);
    g.set_fg(fg);
    g.set_muted(muted);
    g.set_alt(alt);
    g.set_head(head);
}

/// Turn the design on or off in the window that is open.
pub(crate) fn turn(ui: &AppWindow, app: &mut App, on: bool) {
    app.columns.on = on;
    app.settings.theme = if on { "Columns" } else { "Rillune" }.into();
    app.save();
    ui.global::<Global>().set_on(on);
    crate::dress(ui, app);
    if on {
        tabs(app);
        arrange(ui, app);
    } else {
        // What only this design needs goes with it.
        let layout = std::mem::take(&mut app.columns.layout);
        app.columns = Columns { layout, size: app.columns.size, asked: app.columns.asked + 1, models: std::mem::take(&mut app.columns.models), ..Columns::default() };
        let m = &app.columns.models;
        m.rows.set_vec(Vec::new());
        m.groups.set_vec(Vec::new());
        m.facets.set_vec(Vec::new());
    }
    let page = if on { Page::Library } else { Page::Home };
    crate::show(ui, app, View { page, collection: None });
}

// ------------------------------------------------------------------ what is listed

/// Another page is open.
pub(crate) fn shown(ui: &AppWindow, app: &mut App) {
    if !app.columns.on {
        return;
    }
    // What the library has by an artist, or of a record, is the library narrowed to it.
    if app.view.page == Page::Collection
        && let Some((kind, key)) = app.view.collection.clone()
        && let Some(facet) = narrowed(&kind, &key)
    {
        app.view = View { page: Page::Library, collection: None };
        ui.global::<Nav>().set_page(Page::Library);
        app.columns.facet = facet;
        app.columns.chosen.clear();
        app.columns.scroll = 0;
        ui.global::<Global>().set_details(false);
    }
    let place = place_of(&app.view);
    let page = app.view.collection.as_ref().filter(|_| place == Place::Page).map(|(_, key)| key.clone()).unwrap_or_default();
    if place != app.columns.place || page != app.columns.page {
        if place == Place::Page {
            app.columns.facet = Facet::default();
        }
        app.columns.place = place;
        app.columns.page = page;
        ui.global::<Global>().set_details(false);
        app.columns.scroll = 0;
        app.columns.chosen.clear();
        // A list being read for the page before is not for this one.
        app.columns.rows = Rc::default();
    }
    tabs(app);
    list_anew(ui, app);
}

/// The facet that is the page of an artist or a record of the library.
fn narrowed(kind: &str, key: &str) -> Option<Facet> {
    let name = Some(key.trim().to_owned());
    match kind {
        "artist" => Some(Facet { artist: name, ..Facet::default() }),
        "album" => Some(Facet { album: name, ..Facet::default() }),
        _ => None,
    }
}

/// Read the list that is open once more.
pub(crate) fn list_anew(ui: &AppWindow, app: &mut App) {
    app.columns.asked += 1;
    let asked = app.columns.asked;
    let place = app.columns.place;
    app.columns.loading = false;
    let long = match place {
        Place::Queue => {
            let queue = app.engine.state().queue.clone();
            let rows = list::rows(&queue.tracks, &app.columns.plays);
            app.columns.queue = Some(queue);
            return put(ui, app, Rc::new(rows));
        }
        Place::Search => {
            let tracks = found(app).tracks();
            app.columns.found = found_stamp(app);
            let rows = list::rows(&tracks, &app.columns.plays);
            return put(ui, app, Rc::new(rows));
        }
        Place::Page => {
            let tracks = on_page(ui, app);
            app.columns.stamp = page_stamp(ui, app);
            let rows = list::rows(&tracks, &app.columns.plays);
            return put(ui, app, Rc::new(rows));
        }
        Place::Downloads => {
            app.columns.saved = saved(app);
            let tracks: Vec<Track> = app.columns.saved.iter().map(|i| i.track.clone()).collect();
            let rows = list::rows(&tracks, &app.columns.plays);
            return put(ui, app, Rc::new(rows));
        }
        Place::Library => {
            let count = app.store.count().unwrap_or(0);
            app.columns.counted = Some(Instant::now());
            if let Some(rows) = app.columns.catalogue.clone().filter(|_| app.columns.count == count) {
                return put(ui, app, rows);
            }
            app.columns.count = count;
            count > LONG
        }
        Place::Playlist(id) => app.store.count_playlist(id) > LONG,
        Place::Liked => app.store.count_kind("", "Liked").unwrap_or(0) > LONG,
        Place::History => false,
    };
    let database = app.library();
    if !long {
        if let Some((rows, plays)) = read(&app.store, &database, place) {
            app.columns.plays = plays;
            let rows = Rc::new(rows);
            keep(app, place, &rows);
            put(ui, app, rows);
        }
        return;
    }
    // What was there stays until the new list has come, unless it was another one.
    app.columns.loading = true;
    if app.columns.rows.is_empty() {
        put(ui, app, Rc::default());
    }
    app.prefs.away(move || {
        let answer = Store::open(&database).ok().and_then(|store| read(&store, &database, place));
        // What reading it took goes back to the system.
        rillune_core::memory::give_back();
        Box::new(move |ui, app| {
            let Some((rows, plays)) = answer else { return };
            if app.columns.on && app.columns.asked == asked {
                app.columns.loading = false;
                app.columns.plays = plays;
                let rows = Rc::new(rows);
                keep(app, place, &rows);
                put(ui, app, rows);
                shots::listed();
            }
        })
    });
}
fn keep(app: &mut App, place: Place, rows: &Rc<Vec<Row>>) {
    if place == Place::Library {
        app.columns.catalogue = Some(rows.clone());
    }
}
type Read = (Vec<Row>, HashMap<String, u32>);
fn read(store: &Store, database: &std::path::Path, place: Place) -> Option<Read> {
    let tracks = match place {
        Place::Library => {
            let mut all = rillune_core::recommend::unique(store.radio_pool(1_000_000).ok()?);
            all.sort_by_cached_key(|t| t.title.to_ascii_lowercase());
            all
        }
        Place::Liked => store.liked(100_000).ok()?,
        Place::History => store.history().ok()?,
        Place::Playlist(id) => store.playlist(id).ok()?,
        Place::Queue | Place::Search | Place::Page | Place::Downloads => return None,
    };
    let plays: HashMap<String, u32> = rillune_core::stats::history(database).into_iter().map(|(id, h)| (id, h.count)).collect();
    Some((list::rows(&tracks, &plays), plays))
}
/// The downloads that are done and still there, each song once.
fn saved(app: &App) -> Vec<rillune_core::transfers::Item> {
    let mut seen = std::collections::HashSet::new();
    let done = |i: &rillune_core::transfers::Item| i.stage == rillune_core::transfers::Stage::Done && i.files.iter().any(|f| f.is_file());
    app.transfers.list().into_iter().filter(|i| done(i) && seen.insert(i.track.id.clone())).collect()
}
/// Where a download is, in the computer's own window.
pub(crate) fn show_file(app: &App, index: usize) {
    if let Some(file) = app.columns.saved.get(index).and_then(|i| i.files.iter().find(|f| f.is_file())) {
        crate::saving::reveal(file);
    }
}
/// What a search found: the service's songs, or the library's while there are none.
fn found(app: &App) -> &Rc<crate::songs::SongModel> {
    if app.found_online.row_count() > 0 { &app.found_online } else { &app.found_local }
}
fn found_stamp(app: &App) -> (usize, String, String) {
    let list = found(app);
    let id = |i: usize| list.get(i).map(|t| t.id).unwrap_or_default();
    let count = list.row_count();
    (count, id(0), if count > 0 { id(count - 1) } else { String::new() })
}
/// The songs of the page of the service that is open, as many of them as are shown.
fn on_page(ui: &AppWindow, app: &App) -> Vec<Track> {
    let mut tracks = app.songs.tracks();
    tracks.truncate(ui.global::<Lists>().get_page_songs().max(0) as usize);
    tracks
}
type PageStamp = (usize, i32, bool, SharedString, SharedString, SharedString);
/// Whether the page that is open is another now: it came, or more of its songs did, or not.
fn page_stamp(ui: &AppWindow, app: &App) -> PageStamp {
    let g = ui.global::<Lists>();
    (app.songs.row_count(), g.get_page_songs(), g.get_page_loading(), g.get_page_failed(), g.get_songs_button(), g.get_songs_failed())
}

/// What stands where the lines would, or under them, and the button beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Foot {
    words: String,
    button: String,
    /// What the button does: "search", "page", "online" or "songs".
    does: &'static str,
    /// The button is only its words while what it asked for is on its way.
    busy: bool,
    fewer: bool,
}
impl Foot {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
/// How far a search has come.
#[derive(Default)]
struct Looked<'a> {
    query: &'a str,
    busy: bool,
    failed: bool,
    note: &'a str,
    source: &'a str,
    offline: bool,
    /// How many songs the service found, and how many are listed.
    found: usize,
    listed: usize,
}
fn of_search(s: &Looked) -> Foot {
    let words = |words: String| Foot { words, ..Foot::default() };
    match () {
        _ if s.query.trim().is_empty() => Foot::default(),
        _ if s.busy && s.listed == 0 => words("Loading\u{2026}".into()),
        _ if s.busy => words(format!("Searching {}\u{2026}", s.source)),
        _ if s.failed => {
            let own = if s.listed > 0 && s.found == 0 { " These songs are from your library." } else { "" };
            Foot { words: format!("{}{own}", s.note), button: "Try again".into(), does: "search", ..Foot::default() }
        }
        _ if s.offline && s.listed > 0 => words("Offline: only your library is searched.".into()),
        _ if s.offline => words("Your library has nothing like that, and Rillune is offline.".into()),
        _ if s.listed == 0 => words("Nothing was found. Try other words, or another source.".into()),
        _ if s.found == 0 => words(format!("{} found nothing; these songs are from your library.", s.source)),
        _ => Foot::default(),
    }
}
/// What is said of the list that is open: of a search, and of a page of the service.
fn foot(ui: &AppWindow, app: &App) -> Foot {
    let g = ui.global::<Lists>();
    let c = &app.columns;
    match c.place {
        Place::Search => {
            let (query, note, source) = (g.get_query(), g.get_search_note(), g.get_source());
            let busy = !app.settings.offline && (g.get_searching() || app.search_pending.is_some());
            let (failed, offline) = (g.get_search_failed(), app.settings.offline);
            of_search(&Looked { query: &query, busy, failed, note: &note, source: &source, offline, found: app.found_online.row_count(), listed: c.rows.len() })
        }
        Place::Page if g.get_page_loading() => Foot { words: "Loading\u{2026}".into(), ..Foot::default() },
        Place::Page if !g.get_page_failed().is_empty() => {
            if app.settings.offline {
                Foot { words: "You are offline. This page needs the internet.".into(), button: "Go online".into(), does: "online", ..Foot::default() }
            } else {
                Foot { words: g.get_page_failed().into(), button: "Try again".into(), does: "page", ..Foot::default() }
            }
        }
        Place::Page if c.rows.is_empty() => Foot { words: "There are no songs on this page.".into(), ..Foot::default() },
        Place::Page => {
            let button: String = g.get_songs_button().into();
            Foot { words: g.get_songs_failed().into(), does: if button.is_empty() { "" } else { "songs" }, button, busy: g.get_songs_busy(), fewer: g.get_songs_fewer() }
        }
        _ => Foot::default(),
    }
}

/// The list is these songs now. What was chosen stays if it stands where it stood.
fn put(ui: &AppWindow, app: &mut App, rows: Rc<Vec<Row>>) {
    let c = &mut app.columns;
    let mut rows = rows;
    if c.genres_asked && !c.genres.is_empty() {
        for row in Rc::make_mut(&mut rows) {
            row.genre = c.genres.get(&row.id).cloned();
        }
    }
    let same = c.chosen.all_of(|i| match (c.rows.get(i), rows.get(i)) {
        (Some(a), Some(b)) => a.id == b.id,
        _ => false,
    });
    if !same {
        c.chosen.clear();
    }
    c.seconds = rows.iter().map(|r| f64::from(r.duration)).sum();
    c.rows = rows;
    branches(app);
    if app.columns.layout.facet == "Genre" {
        ask_genres(app);
    }
    build(ui, app);
}
fn branches(app: &mut App) {
    let c = &mut app.columns;
    c.branches = if c.layout.tree.holds("tree") { list::branches(&c.rows, &c.layout.facet) } else { Branches::default() };
}
/// The table and the tree are made from the list again: it, a facet or the order changed.
fn build(ui: &AppWindow, app: &mut App) {
    let said = foot(ui, app);
    let c = &mut app.columns;
    c.built = list::build(&c.rows, &c.facet, &c.layout.sort, c.layout.descending, c.layout.grouped);
    c.made += 1;
    let none = c.built.entries.is_empty();
    // With nothing listed it stands in the middle, else under the lines.
    c.room = c.high - if none || said.is_empty() { 0 } else { FOOT };
    c.scroll = list::hold(c.scroll, c.built.tall(), c.room);
    let empty = match () {
        _ if !none => "",
        _ if c.loading => "Loading\u{2026}",
        _ if c.rows.is_empty() && !said.words.is_empty() => said.words.as_str(),
        _ if !c.facet.is_empty() => "Nothing here matches the facet. Pick All to see everything.",
        _ if c.place == Place::Downloads => "No downloads yet. Right-click a song and pick Download.",
        _ => "Nothing to list here. Add files, or search from the box at the top.",
    };
    let g = ui.global::<Global>();
    g.set_empty(shared(empty));
    let (words, button) = if !none || c.rows.is_empty() { (said.words.as_str(), said.button.as_str()) } else { ("", "") };
    g.set_foot(shared(if none { "" } else { words }));
    g.set_foot_button(button.into());
    g.set_foot_does(said.does.into());
    g.set_foot_busy(said.busy);
    g.set_foot_fewer(!none && said.fewer);
    c.foot = said;
    g.set_grouped(app.columns.layout.grouped);
    tree(ui, app);
    paint(ui, app);
    totals(ui, app);
    facts(ui, app);
}
fn tree(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Global>();
    let c = &mut app.columns;
    c.tree = if c.layout.tree.holds("tree") { list::facet_tree(&c.branches, &g.get_filter(), &c.open) } else { Vec::new() };
    c.tree_scroll = list::hold(c.tree_scroll, c.tree.len() as i32 * LEAF, c.tree_room);
    g.set_mode(shared(&c.layout.facet));
    leaves(ui, app);
}

/// Genres are not in the library, so a local file's tag is read when the Genre facet is
/// first opened, one file after another on a thread of its own.
fn ask_genres(app: &mut App) {
    if app.columns.genres_asked {
        return;
    }
    app.columns.genres_asked = true;
    let database = app.library();
    app.prefs.away(move || {
        use lofty::{file::TaggedFileExt, tag::Accessor};
        let mut words = list::Shared::default();
        let mut genres: HashMap<Box<str>, Arc<str>> = HashMap::new();
        let songs = Store::open(&database).ok().and_then(|s| s.radio_pool(1_000_000).ok()).unwrap_or_default();
        for t in songs.into_iter().filter(|t| t.is_local() && !t.location.is_empty()) {
            let genre = lofty::read_from_path(&t.location)
                .ok()
                .and_then(|f| f.primary_tag().or_else(|| f.first_tag()).and_then(|t| t.genre().map(|g| g.trim().to_string())))
                .filter(|g| !g.is_empty());
            if let Some(genre) = genre {
                genres.insert(t.id.as_str().into(), words.of(&genre));
            }
        }
        Box::new(move |ui, app| {
            app.columns.genres = genres;
            app.columns.catalogue = None;
            app.columns.count = 0;
            let rows = app.columns.rows.clone();
            put(ui, app, rows);
        })
    });
}

/// The song in this place of the list, whole.
fn track(app: &App, index: usize) -> Option<Track> {
    let c = &app.columns;
    match c.place {
        Place::Queue => c.queue.as_ref()?.tracks.get(index).cloned(),
        Place::Search => found(app).get(index),
        Place::Page => app.songs.get(index),
        Place::Downloads => c.saved.get(index).map(|i| i.track.clone()),
        _ => app.store.get(&c.rows.get(index)?.id).ok().flatten(),
    }
}

// ------------------------------------------------------------------ what is drawn

/// Fill the slots of the table that show something else now.
fn paint(ui: &AppWindow, app: &mut App) {
    let playing_id = app.columns.playing.0.clone();
    let c = &mut app.columns;
    let g = ui.global::<Global>();
    let slots = (c.room / ROW + 2).max(0) as usize;
    let groups = (c.room / (HEADER + 2 * ROW) + 2).max(0) as usize;
    if c.slots.len() < slots {
        c.slots = vec![None; slots];
        c.models.rows.set_vec(vec![ColumnsRow::default(); slots]);
    }
    if c.group_slots.len() < groups {
        c.group_slots = vec![None; groups];
        c.models.groups.set_vec(vec![ColumnsGroup::default(); groups]);
    }
    let (slots, groups) = (c.slots.len(), c.group_slots.len());
    let mut filled = vec![false; slots];
    let mut headed = vec![false; groups];
    let mut at = c.built.at(c.scroll).unwrap_or(0);
    let mut bare = Vec::new();
    while let Some(entry) = c.built.entries.get(at) {
        let top = c.built.top(at);
        if top >= c.scroll + c.room {
            break;
        }
        match *entry {
            Entry::Song(index) => {
                let place = c.built.place_of(index).unwrap_or(0);
                let slot = place % slots.max(1);
                let row = &c.rows[index as usize];
                let playing = !playing_id.is_empty() && *row.id == *playing_id && (c.place != Place::Queue || c.playing.1 == Some(index as usize));
                let now = Slot { made: c.made, place: place as u32, chosen: c.chosen.holds(index), cursor: c.chosen.cursor == Some(index), playing };
                filled[slot] = true;
                if c.slots[slot] != Some(now) {
                    let before = c.slots[slot].replace(now);
                    // The words are the same when only its colours change.
                    let was = before.filter(|b| b.made == now.made && b.place == now.place && b.playing == playing).and_then(|_| c.models.rows.row_data(slot));
                    let line = was.unwrap_or_else(|| {
                        let by = by(row);
                        ColumnsRow { cells: cells(&c.layout, row, place + 1, playing), artist: by.artist, artist_id: by.id, known: by.known, artists: by.artists, ..ColumnsRow::default() }
                    });
                    c.models.rows.set_row_data(slot, ColumnsRow { shown: true, top, place: place as i32, odd: place % 2 == 1, chosen: now.chosen, cursor: now.cursor, playing, ..line });
                }
            }
            Entry::Header(n) => {
                let slot = n as usize % groups.max(1);
                headed[slot] = true;
                if c.group_slots[slot] != Some((c.made, n)) {
                    c.group_slots[slot] = Some((c.made, n));
                    let group = c.built.groups[n as usize];
                    let first = &c.rows[group.first as usize];
                    let by = names(&first.makers());
                    c.models.groups.set_row_data(slot, ColumnsGroup {
                        shown: true,
                        top,
                        album: shared(if first.album.is_empty() { "(no album)" } else { &first.album }),
                        artist: by.artist,
                        artist_id: by.id,
                        known: by.known,
                        artists: by.artists,
                        note: shared(&format!("{} {} \u{b7} {}", group.count, if group.count == 1 { "track" } else { "tracks" }, list::length(group.seconds))),
                        ..ColumnsGroup::default()
                    });
                    bare.push(slot);
                }
            }
        }
        at += 1;
    }
    for slot in 0..slots {
        if !filled[slot] && c.slots[slot].take().is_some() {
            c.models.rows.set_row_data(slot, ColumnsRow::default());
        }
    }
    for slot in 0..groups {
        if !headed[slot] && c.group_slots[slot].take().is_some() {
            c.models.groups.set_row_data(slot, ColumnsGroup::default());
        }
    }
    c.bare.retain(|s| headed[*s] && !bare.contains(s));
    c.bare.extend(bare);
    g.set_tall(c.built.tall());
    g.set_room(c.room);
    g.set_scroll(c.scroll);
    if !app.columns.bare.is_empty() && app.columns.covers.is_none() {
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(12), || with(|ui, app| dress_records(ui, app)));
        app.columns.covers = Some(timer);
    }
}
/// One cover at a time, between the frames, so that reading them never holds up the scroll.
fn dress_records(_: &AppWindow, app: &mut App) {
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(4) {
        let Some(slot) = app.columns.bare.pop() else {
            app.columns.covers = None;
            return;
        };
        let Some((_, n)) = app.columns.group_slots.get(slot).copied().flatten() else { continue };
        let Some(group) = app.columns.built.groups.get(n as usize).copied() else { continue };
        let Some(song) = track(app, group.first as usize) else { continue };
        let art = app.covers.borrow_mut().of(&song, menu::RECORD);
        if art.is_none() {
            app.want_art([&song]);
        }
        let models = &app.columns.models.groups;
        if let (Some(art), Some(mut group)) = (art, models.row_data(slot)) {
            group.has_cover = true;
            group.cover = art;
            models.set_row_data(slot, group);
        }
    }
}
/// Who a line's song is by. A song without an artist leaves its cell empty.
fn by(row: &Row) -> Names {
    if row.artist.is_empty() { Names::default() } else { names(&row.makers()) }
}
/// The words of a line, for the columns that are shown. The artists are links, which the line
/// draws by themselves.
fn cells(layout: &ColumnsLayout, row: &Row, number: usize, playing: bool) -> ModelRc<SharedString> {
    let words: Vec<SharedString> = layout
        .columns
        .iter()
        .filter(|c| c.shown)
        .map(|c| match c.key.as_str() {
            "artist" => SharedString::default(),
            "index" if playing => shared("\u{25b6}"),
            key => shared(&list::cell(key, row, number)),
        })
        .collect();
    ModelRc::new(VecModel::from(words))
}
/// The lines of the tree that are on screen.
fn leaves(ui: &AppWindow, app: &mut App) {
    let c = &mut app.columns;
    let slots = (c.tree_room / LEAF + 2).max(0) as usize;
    let models = &c.models.facets;
    if models.row_count() < slots {
        models.set_vec(vec![ColumnsFacet::default(); slots]);
    }
    let slots = models.row_count();
    let first = (c.tree_scroll / LEAF).max(0) as usize;
    let mut lines = vec![ColumnsFacet::default(); slots];
    for (slot, at) in list::slots(first, c.tree.len(), slots) {
        let row = &c.tree[at];
        let all = row.depth == 0 && row.facet.is_empty();
        lines[slot] = ColumnsFacet {
            shown: true,
            top: at as i32 * LEAF,
            place: at as i32,
            label: if all { shared(&format!("All ({})", row.count)) } else { shared(&row.label) },
            count: if all { SharedString::default() } else { shared(&row.count.to_string()) },
            depth: i32::from(row.depth),
            twist: if row.branch.is_none() { 0 } else if row.open { 2 } else { 1 },
            on: row.facet == c.facet,
        };
    }
    for (slot, line) in lines.into_iter().enumerate() {
        if models.row_data(slot).as_ref() != Some(&line) {
            models.set_row_data(slot, line);
        }
    }
    let g = ui.global::<Global>();
    g.set_facets_tall(c.tree.len() as i32 * LEAF);
    g.set_facets_room(c.tree_room);
    g.set_facets_scroll(c.tree_scroll);
}
/// The headings: where each stands, and the one the list is sorted by.
fn heads(app: &App) {
    let c = &app.columns;
    let mut x = 0.;
    let mut out = Vec::new();
    for (i, column) in c.layout.columns.iter().enumerate().filter(|(_, c)| c.shown) {
        out.push(ColumnsHead {
            key: shared(&column.key),
            label: shared(kept::heading(&column.key)),
            x,
            width: column.width,
            right: kept::at_the_right(&column.key),
            quiet: kept::quiet(&column.key),
            order: if c.layout.sort != column.key { 0 } else if c.layout.descending { 2 } else { 1 },
            onto: c.onto_head == Some(i),
        });
        x += column.width;
    }
    let artist = out.iter().find(|h| h.key == "artist").map_or((0., 0.), |h| (h.x, h.width));
    if let Some(ui) = WINDOW.with(|w| w.borrow().as_ref().and_then(|w| w.upgrade())) {
        ui.global::<Global>().set_artist_x(artist.0);
        ui.global::<Global>().set_artist_wide(artist.1);
    }
    renew(&c.models.heads, out);
}
/// Set what is another now, and keep the parts drawn for the rest.
fn renew<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    if model.row_count() != new.len() {
        return model.set_vec(new);
    }
    for (i, item) in new.into_iter().enumerate() {
        if model.row_data(i).as_ref() != Some(&item) {
            model.set_row_data(i, item);
        }
    }
}
/// Other columns are shown, or in another order: the headings and every line with them.
pub(crate) fn relaid(ui: &AppWindow, app: &mut App) {
    heads(app);
    app.columns.made += 1;
    paint(ui, app);
    save(app);
}
pub(crate) fn group(ui: &AppWindow, app: &mut App) {
    app.columns.layout.grouped = !app.columns.layout.grouped;
    app.columns.chosen.clear();
    save(app);
    build(ui, app);
}

/// The tabs at the top: the library's lists, a search while it is open, and the playlists.
pub(crate) fn tabs(app: &App) {
    if !app.columns.on {
        return;
    }
    let here = place_of(&app.view);
    // Until it has come the page has no name.
    let title = app.home.page(&app.columns.page).map_or("Page", |p| p.title.as_str());
    let tab = |key: String, label: &str, place: Place| ColumnsTab { key: shared(&key), label: shared(label), on: here == place };
    let mut out = vec![
        tab("library".into(), "Library", Place::Library),
        tab("liked".into(), "Liked", Place::Liked),
        tab("queue".into(), "Queue", Place::Queue),
        tab("history".into(), "History", Place::History),
        tab("downloads".into(), "Downloads", Place::Downloads),
        ColumnsTab { key: "decks".into(), label: "Decks".into(), on: false },
    ];
    if here == Place::Search {
        out.push(tab("search".into(), "Search", Place::Search));
    }
    if here == Place::Page {
        out.push(tab("page".into(), title, Place::Page));
    }
    out.extend(app.store.playlists().unwrap_or_default().into_iter().map(|(id, name)| tab(id.to_string(), &name, Place::Playlist(id))));
    renew(&app.columns.models.tabs, out);
}
/// How much is chosen and listed, at the right of the bar at the foot.
fn totals(ui: &AppWindow, app: &App) {
    let c = &app.columns;
    let mut text = String::new();
    if c.chosen.len() > 0 {
        let seconds: f64 = c.chosen.songs(&c.built).into_iter().map(|i| f64::from(c.rows[i as usize].duration)).sum();
        text = format!("{} selected \u{b7} {}     ", c.chosen.len(), list::length(seconds));
    }
    text += &format!("{} {} \u{b7} {}", c.rows.len(), if c.rows.len() == 1 { "item" } else { "items" }, list::length(c.seconds));
    ui.global::<Global>().set_totals(shared(&text));
}
/// The properties of the song the cursor is on, or of the one that plays.
pub(crate) fn facts(ui: &AppWindow, app: &mut App) {
    if !app.columns.layout.tree.holds("properties") {
        return;
    }
    let of = app.columns.chosen.cursor.and_then(|i| track(app, i as usize)).or_else(|| app.engine.state().queue.current().cloned()).unwrap_or_default();
    let of = app.with_cover(of);
    let g = ui.global::<Global>();
    let c = &app.columns;
    let facts = menu::properties(&of, c.plays_of(&of), c.genres.get(of.id.as_str()).map(|g| &**g), app.liked(&of), app.settings.normalize);
    let by = names(&of);
    g.set_fact_artist(by.artist);
    g.set_fact_artist_id(by.id);
    g.set_fact_known(by.known);
    g.set_fact_artists(by.artists);
    let art = app.covers.borrow_mut().of(&of, menu::FACTS);
    g.set_fact_has_cover(art.is_some());
    g.set_fact_cover(art.unwrap_or_default());
    g.set_facts(ModelRc::new(VecModel::from(facts)));
}
/// The hundred songs that come next.
fn coming(ui: &AppWindow, app: &App, queue: &Queue) {
    let songs: Vec<ColumnsNext> = if app.columns.layout.tree.holds("next") {
        let start = queue.current.map_or(0, |i| i + 1);
        let line = |(i, t): (usize, &Track)| {
            let by = names(t);
            ColumnsNext { index: i as i32, title: shared(&t.title), time: shared(&clock(t.duration)), artist: by.artist, artist_id: by.id, known: by.known, artists: by.artists }
        };
        queue.tracks.iter().enumerate().skip(start).take(100).map(line).collect()
    } else {
        Vec::new()
    };
    ui.global::<Global>().set_next(ModelRc::new(VecModel::from(songs)));
}

/// Lay the panels out in the room there is, and give each list its height.
fn arrange(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Global>();
    let c = &mut app.columns;
    c.laid = c.layout.tree.laid(c.size.0, c.size.1);
    let of = |kind: &str| c.laid.panels.iter().filter(|(_, name, _)| name == kind).map(|(_, _, a)| a.h).fold(0., f32::max);
    let (room, tree_room) = (((of("playlist") - HEAD).max(0.)) as i32, room_of_tree(of("tree")));
    c.high = room;
    c.room = room - if c.built.entries.is_empty() || c.foot.is_empty() { 0 } else { FOOT };
    c.tree_room = tree_room;
    let panels: Vec<ColumnsPanel> = c
        .laid
        .panels
        .iter()
        .enumerate()
        .map(|(i, (path, name, a))| ColumnsPanel {
            kind: shared(name),
            label: shared(PANELS.iter().find(|(n, ..)| n == name).map_or("Panel", |(_, l, _)| l)),
            x: a.x,
            y: a.y,
            w: a.w,
            h: a.h,
            chosen: *path == c.editor.chosen,
            onto: c.onto_panel == Some(i),
        })
        .collect();
    renew(&c.models.panels, panels);
    renew(&c.models.bars, c.laid.bars.iter().map(|(_, down, a, _)| ColumnsBar { x: a.x, y: a.y, w: a.w, h: a.h, down: *down }).collect());
    g.set_has_spectrum(c.layout.tree.holds("spectrum"));
    g.set_editing(c.editor.editing);
    if c.editor.editing {
        let here = match c.layout.tree.get(&c.editor.chosen) {
            Some(Node::Panel(name)) => name.clone(),
            _ => String::new(),
        };
        let kinds = PANELS.iter().map(|(name, label, icon)| ColumnsKind { key: shared(name), label: shared(label), icon: shared(icon), on: *name == here });
        g.set_kinds(ModelRc::new(VecModel::from_iter(kinds)));
        let starts = presets().into_iter().map(|(name, node)| ColumnsKind { key: shared(name), label: shared(name), on: node == c.layout.tree, ..ColumnsKind::default() });
        g.set_presets(ModelRc::new(VecModel::from_iter(starts)));
        g.set_can_undo(c.editor.can_undo());
    }
    c.scroll = list::hold(c.scroll, c.built.tall(), c.room);
    c.tree_scroll = list::hold(c.tree_scroll, c.tree.len() as i32 * LEAF, c.tree_room);
    paint(ui, app);
    leaves(ui, app);
}
/// The layout is another: what its panels show may not have been made yet.
fn replanned(ui: &AppWindow, app: &mut App) {
    save(app);
    arrange(ui, app);
    if app.columns.layout.tree.holds("tree") && app.columns.tree.is_empty() {
        branches(app);
        tree(ui, app);
    }
    facts(ui, app);
    let queue = app.engine.state().queue.clone();
    coming(ui, app, &queue);
    app.columns.analyser.wake();
}

// ------------------------------------------------------------------ as time goes by

/// With every look at the engine: the clock, the song that plays, and lists that changed.
/// Behind another window only the clock goes on, and the place with it.
pub(crate) fn step(ui: &AppWindow, app: &mut App, st: &State, moves: crate::Moves) {
    if !app.columns.on {
        return;
    }
    let g = ui.global::<Global>();
    let current = st.queue.current();
    let time = format!("{} / {}", clock(f64::from(st.position)), clock(f64::from(st.duration)));
    let other = g.get_clock() != time.as_str();
    if other {
        g.set_clock(shared(&time));
    }
    // The place moves when it moves by a pixel.
    if moves == crate::Moves::Now || other {
        let wide = (g.get_seek_wide() * ui.window().scale_factor()).max(1.);
        g.set_place(if st.duration > 0. { ((st.position / st.duration).clamp(0., 1.) * wide).round() / wide } else { 0. });
    }
    g.set_order(shared(match (st.queue.shuffle, st.queue.repeat) {
        (true, _) => "Shuffle",
        (_, 1) => "Repeat playlist",
        (_, 2) => "Repeat track",
        _ => "Default",
    }));
    let none = Track::default();
    let t = current.unwrap_or(&none);
    let mut parts = vec![(if st.loading { "Loading" } else if t.title.is_empty() { "Stopped" } else if st.playing { "Playing" } else { "Paused" }).to_owned()];
    if !t.codec.is_empty() {
        parts.push(t.codec.to_uppercase());
    }
    if t.bitrate > 0 {
        parts.push(format!("{} kbps", list::kbps(t.bitrate)));
    }
    if t.sample_rate > 0 {
        parts.push(format!("{} Hz", t.sample_rate));
    }
    if t.bit_depth > 0 {
        parts.push(format!("{}-bit", t.bit_depth));
    }
    let of = format!("{}{}", t.id, parts[1..].join(" "));
    if !t.title.is_empty() {
        parts.push(time);
    }
    g.set_status(shared(&parts.join("  \u{2502}  ")));
    g.set_meters(app.settings.amp_analyzer);
    app.columns.analyser.wants(st.playing && app.settings.amp_analyzer && !app.slim.plain && moves != crate::Moves::No);
    // The song that plays is another, or known better.
    let playing = (current.map(|t| t.id.clone()).unwrap_or_default(), st.queue.current);
    if playing != app.columns.playing {
        app.columns.playing = playing;
        paint(ui, app);
    }
    if of != app.columns.said_of {
        app.columns.said_of = of;
        if app.columns.chosen.cursor.is_none() {
            facts(ui, app);
        }
    }
    if !app.columns.queue.as_ref().is_some_and(|q| Arc::ptr_eq(q, &st.queue)) {
        app.columns.queue = Some(st.queue.clone());
        coming(ui, app, &st.queue);
        if app.columns.place == Place::Queue {
            list_anew(ui, app);
        }
    }
    match app.columns.place {
        Place::Search => {
            if found_stamp(app) != app.columns.found || foot(ui, app) != app.columns.foot {
                list_anew(ui, app);
            }
        }
        Place::Page => {
            if page_stamp(ui, app) != app.columns.stamp || foot(ui, app) != app.columns.foot {
                tabs(app);
                list_anew(ui, app);
            }
        }
        // A download that is done joins the list, and one taken away leaves it.
        Place::Downloads if app.columns.counted.is_none_or(|at| at.elapsed() > Duration::from_secs(2)) => {
            app.columns.counted = Some(Instant::now());
            let ids = |all: &[rillune_core::transfers::Item]| all.iter().map(|i| i.id).collect::<Vec<_>>();
            if ids(&saved(app)) != ids(&app.columns.saved) {
                list_anew(ui, app);
            }
        }
        // Songs come into the library from an import, a search that is played, another window.
        Place::Library if !app.columns.loading && app.columns.counted.is_none_or(|at| at.elapsed() > Duration::from_secs(5)) => {
            app.columns.counted = Some(Instant::now());
            if app.store.count().is_ok_and(|n| n != app.columns.count) {
                list_anew(ui, app);
            }
        }
        _ => {}
    }
}
/// A folder was read into the library: it is listed anew at once.
pub(crate) fn imported(app: &mut App) {
    app.columns.catalogue = None;
    app.columns.counted = None;
    app.columns.count = usize::MAX;
}

/// The bars of the analyser: 19 of them, twelve cells each, and the peak meter.
#[derive(Default)]
struct Analyser {
    bars: Vec<f32>,
    windows: u64,
    held: f32,
    on: bool,
    timer: Option<slint::Timer>,
    /// The cells that are lit and the lengths of the meter, as last drawn.
    drawn: (Vec<u8>, [u32; 3], (u32, u32)),
}
const BARS: usize = 19;
const CELLS: usize = 12;
impl Analyser {
    fn wants(&mut self, on: bool) {
        self.on = on;
        if on || self.drawn.0.is_empty() {
            self.wake();
        }
    }
    fn wake(&mut self) {
        if self.timer.is_none() {
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::Repeated, Duration::from_millis(66), || with(beat));
            self.timer = Some(timer);
        }
    }
    /// One reading of the sound: low notes at the left, the treble lifted a little.
    fn read(&mut self, levels: &spectrum::Levels, on: bool, sens: f32, smooth: f32) {
        self.bars.resize(BARS, 0.);
        if on && levels.windows != self.windows {
            self.windows = levels.windows;
            const FIRST: usize = 1;
            const BYTES_PER_DB: f32 = 255. / 70.;
            let last = (BINS * 7 / 10).max(FIRST + BARS);
            let span = (last - FIRST) as f32;
            for (i, bar) in self.bars.iter_mut().enumerate() {
                let edge = |i: usize| FIRST + ((i as f32 / BARS as f32).powf(1.6) * span) as usize;
                let (from, to) = (edge(i).min(BINS - 1), edge(i + 1).max(edge(i) + 1).min(BINS));
                let peak = f32::from(levels.bins[from..to].iter().copied().max().unwrap_or(0));
                let tilt = if peak > 0. { 9. * BYTES_PER_DB * (i as f32 / BARS as f32) } else { 0. };
                let aimed = (((peak + tilt) / 255.).min(1.) * sens.max(0.2)).clamp(0., 1.);
                let keep = smooth.clamp(0., 0.9);
                *bar = *bar * keep + aimed * (1. - keep);
            }
        } else {
            self.bars.iter_mut().for_each(|b| *b *= 0.82);
        }
    }
    fn resting(&self) -> bool {
        self.bars.iter().all(|b| *b < 0.01)
    }
}
/// A reading, and its pictures if any cell of them is another now.
fn beat(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Global>();
    let scale = ui.window().scale_factor();
    let a = &mut app.columns.analyser;
    let on = a.on && app.columns.on && !ui.window().is_minimized();
    if on {
        spectrum::watch();
    }
    a.read(&app.engine.levels(), on, app.settings.panel_viz_sens as f32 / 100., app.settings.panel_viz_smooth as f32 / 100.);
    let peak = a.bars.iter().copied().fold(0., f32::max).clamp(0., 1.);
    let mean = (a.bars.iter().sum::<f32>() / BARS as f32).clamp(0., 1.);
    a.held = if peak >= a.held { peak } else { (a.held - 0.012).max(peak) };
    let px = |l: f32| (l * scale).round().max(0.) as u32;
    let cells: Vec<u8> = a.bars.iter().map(|b| (b * CELLS as f32).round() as u8).collect();
    let meter = [peak, mean, a.held].map(|v| px(70. * v));
    let large = if app.columns.layout.tree.holds("spectrum") { (px(g.get_spectrum_w()), px(g.get_spectrum_h())) } else { (0, 0) };
    let other = cells != a.drawn.0 || large != a.drawn.2;
    if other {
        if large.0 > 0 && large.1 > 0 {
            g.set_spectrum_large(segments(&cells, large.0, large.1, scale));
        } else {
            g.set_spectrum(segments(&cells, px(96.), px(22.), scale));
        }
    }
    if meter != a.drawn.1 || a.drawn.0.is_empty() {
        let ink = ui.global::<Global>().get_fg();
        g.set_meter(meters(peak, mean, a.held, px(70.), px(22.), scale, [ink.red(), ink.green(), ink.blue()]));
    }
    a.drawn = (cells, meter, large);
    if !on && a.resting() {
        a.timer = None;
    }
}
const GREEN: [u8; 3] = [0x00, 0xd8, 0x2a];
const YELLOW: [u8; 3] = [0xff, 0xd6, 0x0a];
const RED: [u8; 3] = [0xff, 0x3b, 0x30];
struct Canvas {
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    w: u32,
    h: u32,
}
impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Self { pixels: SharedPixelBuffer::new(w, h), w, h }
    }
    fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, [r, g, b]: [u8; 3], alpha: f32) {
        let a = (alpha.clamp(0., 1.) * 255.).round() as u8;
        let wide = self.w as usize;
        let (right, foot) = ((x + w).min(self.w) as usize, (y + h).min(self.h) as usize);
        let all = self.pixels.make_mut_slice();
        for line in y as usize..foot {
            for p in &mut all[line * wide + (x as usize).min(right)..line * wide + right] {
                *p = Rgba8Pixel { r, g, b, a };
            }
        }
    }
}
fn segments(cells: &[u8], w: u32, h: u32, scale: f32) -> Image {
    let mut out = Canvas::new(w, h);
    let gap = scale.round().max(1.);
    let (bar, cell) = ((w as f32 - gap * (BARS as f32 - 1.)) / BARS as f32, (h as f32 - gap * (CELLS as f32 - 1.)) / CELLS as f32);
    if bar < 1. || h < CELLS as u32 {
        return Image::from_rgba8(out.pixels);
    }
    for (i, lit) in cells.iter().enumerate() {
        let (x, right) = ((i as f32 * (bar + gap)).round(), (i as f32 * (bar + gap) + bar).round());
        for n in 0..CELLS {
            let (top, foot) = (h as f32 - n as f32 * (cell + gap) - cell, h as f32 - n as f32 * (cell + gap));
            let colour = if n >= 10 { RED } else if n >= 7 { YELLOW } else { GREEN };
            out.fill(x as u32, top.round() as u32, (right - x) as u32, (foot.round() - top.round()).max(1.) as u32, colour, if n < usize::from(*lit) { 1. } else { 0.06 });
        }
    }
    Image::from_rgba8(out.pixels)
}
fn meters(peak: f32, mean: f32, held: f32, w: u32, h: u32, scale: f32, ink: [u8; 3]) -> Image {
    let mut out = Canvas::new(w, h);
    let tall = (6. * scale).round() as u32;
    let gap = (4. * scale).round() as u32;
    let top = h.saturating_sub(2 * tall + gap) / 2;
    for (y, level, mark) in [(top, peak, Some(held)), (top + tall + gap, mean, None)] {
        out.fill(0, y, w, tall, ink, 0.15);
        let colour = if level > 0.9 { RED } else if level > 0.7 { YELLOW } else { GREEN };
        out.fill(0, y, (w as f32 * level).round() as u32, tall, colour, 1.);
        if let Some(mark) = mark {
            let two = (2. * scale).round() as u32;
            out.fill(((w as f32 * mark) as u32).saturating_sub(two), y, two, tall, ink, 0.85);
        }
    }
    Image::from_rgba8(out.pixels)
}

// ------------------------------------------------------------------ what is asked for

/// The window and the app, for what goes on by itself. Skipped while the app is in use.
pub(crate) fn with(work: impl FnOnce(&AppWindow, &mut App)) {
    let Some(app) = WEAR.with(|w| w.borrow().as_ref().and_then(std::rc::Weak::upgrade)) else { return };
    let Some(ui) = WINDOW.with(|w| w.borrow().as_ref().and_then(slint::Weak::upgrade)) else { return };
    if let Ok(mut app) = app.try_borrow_mut() {
        work(&ui, &mut app);
    }
}
thread_local! {
    static WINDOW: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static SIZED: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

fn scroll_to(ui: &AppWindow, app: &mut App, to: i32) {
    let to = list::hold(to, app.columns.built.tall(), app.columns.room);
    if to != app.columns.scroll {
        app.columns.scroll = to;
        paint(ui, app);
    }
}
fn reveal(app: &mut App) {
    let c = &app.columns;
    if let Some(entry) = c.chosen.cursor.and_then(|i| c.built.entry_of(i)) {
        let to = list::reveal(c.scroll, c.built.top(entry), ROW, c.room);
        // The first song of a record is shown with the record.
        let to = if to < c.scroll && entry > 0 && matches!(c.built.entries[entry - 1], Entry::Header(_)) { to - HEADER } else { to };
        app.columns.scroll = list::hold(to, app.columns.built.tall(), app.columns.room);
    }
}
fn chosen(ui: &AppWindow, app: &mut App) {
    paint(ui, app);
    totals(ui, app);
    facts(ui, app);
}
/// A song was clicked: chosen, and played unless a range or another one is being chosen.
fn press(ui: &AppWindow, app: &mut App, place: usize, ctrl: bool, shift: bool) {
    let Some(&index) = app.columns.built.order.get(place) else { return };
    let c = &mut app.columns;
    c.chosen.choose(&c.built, index, ctrl, shift);
    // The second click of a double click plays nothing again.
    let again = c.clicked.replace((place, Instant::now())).is_some_and(|(p, at)| p == place && at.elapsed() < Duration::from_millis(450));
    chosen(ui, app);
    if !ctrl && !shift && !again {
        play(app, index);
    }
}
/// The part of a long list that goes into the queue: around the song pressed.
fn around(of: usize, at: usize) -> std::ops::Range<usize> {
    let from = at.saturating_sub(QUEUE / 10).min(of.saturating_sub(QUEUE));
    from..of.min(from + QUEUE)
}
/// Play a song, and what is listed after it.
fn play(app: &mut App, index: u32) {
    let c = &app.columns;
    match c.place {
        Place::Queue => {
            let _ = app.engine.send(Command::Select(index as usize));
        }
        Place::Page => {
            let all = app.songs.tracks();
            let tracks: Vec<Track> = c.built.order.iter().filter_map(|i| all.get(*i as usize).cloned()).collect();
            let at = c.built.place_of(index).unwrap_or(0);
            let (kind, key) = crate::home::here(app);
            crate::home::start(app, &kind, &key, tracks, at);
        }
        Place::Search => {
            let all = found(app).tracks();
            let tracks: Vec<Track> = c.built.order.iter().filter_map(|i| all.get(*i as usize).cloned()).collect();
            let at = c.built.place_of(index).unwrap_or(0);
            let (tracks, at) = rillune_core::recommend::found(tracks, at, app.settings.autoplay);
            crate::home::start(app, "", "", tracks, at);
        }
        // The files themselves, read away from the window.
        Place::Downloads => {
            let at = c.built.place_of(index).unwrap_or(0);
            let part = around(c.built.order.len(), at);
            let files: Vec<std::path::PathBuf> = c.built.order[part].iter().filter_map(|i| c.saved.get(*i as usize)?.files.iter().find(|f| f.is_file()).cloned()).collect();
            let first = c.saved.get(index as usize).and_then(|i| i.files.iter().find(|f| f.is_file()).cloned());
            app.prefs.away(move || {
                let tracks: Vec<(bool, Track)> = files.into_iter().filter_map(|f| Some((Some(&f) == first.as_ref(), Track::local(&f).ok()?))).collect();
                let at = tracks.iter().position(|(is, _)| *is).unwrap_or(0);
                let tracks: Vec<Track> = tracks.into_iter().map(|(_, t)| t).collect();
                Box::new(move |_, app| {
                    if !tracks.is_empty() {
                        crate::home::start(app, "", "", tracks, at);
                    }
                })
            });
        }
        _ => {
            let at = c.built.place_of(index).unwrap_or(0);
            let part = around(c.built.order.len(), at);
            let ids: Vec<Box<str>> = c.built.order[part].iter().map(|i| c.rows[*i as usize].id.clone()).collect();
            let first = c.rows[index as usize].id.clone();
            let (kind, key) = crate::home::here(app);
            let songs = move |store: &Store| {
                let tracks: Vec<Track> = ids.iter().filter_map(|id| store.get(id).ok().flatten()).collect();
                let at = tracks.iter().position(|t| *t.id == *first).unwrap_or(0);
                (tracks, at)
            };
            if app.columns.built.order.len() <= LONG {
                let (tracks, at) = songs(&app.store);
                return crate::home::start(app, &kind, &key, tracks, at);
            }
            let database = app.library();
            app.prefs.away(move || {
                let found = Store::open(&database).ok().map(|store| songs(&store));
                Box::new(move |_, app| {
                    if let Some((tracks, at)) = found {
                        crate::home::start(app, &kind, &key, tracks, at);
                    }
                })
            });
        }
    }
}
/// The library, narrowed to this.
pub(crate) fn go_library(ui: &AppWindow, app: &mut App, facet: Facet) {
    app.columns.facet = facet;
    app.columns.chosen.clear();
    app.columns.scroll = 0;
    go(ui, app, View { page: Page::Library, collection: None });
}
fn open_tab(ui: &AppWindow, app: &mut App, key: &str) {
    app.columns.facet = Facet::default();
    app.columns.chosen.clear();
    let view = |page| View { page, collection: None };
    let view = match key {
        "library" => view(Page::Library),
        "liked" => view(Page::Liked),
        "queue" => view(Page::Queue),
        "history" => view(Page::Recent),
        "downloads" => view(Page::Downloads),
        // It has the window for itself, so its tab is never the one that is open.
        "decks" => view(Page::Decks),
        "search" => view(Page::Search),
        // It is only there while it is open.
        "page" => return shown(ui, app),
        id => View { page: Page::Collection, collection: Some(("playlist".into(), id.into())) },
    };
    if view == app.view && view.page != Page::Library {
        return shown(ui, app);
    }
    go(ui, app, view);
}

/// The keys the table answers. `false` leaves one to the window.
fn key(ui: &AppWindow, app: &mut App, text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    use slint::platform::Key;
    let g = ui.global::<Global>();
    let is = |k: Key| text == SharedString::from(k).as_str();
    if is(Key::Escape) {
        for (shown, close) in [
            (g.get_menu_shown(), Box::new(|| g.set_menu_shown(false)) as Box<dyn Fn()>),
            (g.get_details(), Box::new(|| g.set_details(false))),
            (g.get_naming(), Box::new(|| g.set_naming(false))),
        ] {
            if shown {
                close();
                return true;
            }
        }
        if app.columns.editor.editing {
            edit(ui, app, false);
            return true;
        }
        return false;
    }
    // What lies over the table has the keys.
    if g.get_menu_shown() || g.get_details() || g.get_naming() {
        return !ctrl && !alt;
    }
    if alt {
        return false;
    }
    if ctrl {
        match text.to_lowercase().as_str() {
            "a" => {
                let c = &mut app.columns;
                c.chosen.all(&c.built);
                chosen(ui, app);
            }
            "f" | "k" => ui.global::<Lists>().set_focus_search(ui.global::<Lists>().get_focus_search() + 1),
            // There is no sidebar to fold.
            "b" => {}
            _ => return false,
        }
        return true;
    }
    let step = match () {
        _ if is(Key::UpArrow) => Step::Up,
        _ if is(Key::DownArrow) => Step::Down,
        _ if is(Key::PageUp) => Step::PageUp,
        _ if is(Key::PageDown) => Step::PageDown,
        _ if is(Key::Home) => Step::Home,
        _ if is(Key::End) => Step::End,
        _ if is(Key::Return) => {
            if let Some(index) = app.columns.chosen.cursor {
                play(app, index);
            }
            return true;
        }
        // Nor a panel at the right to turn off.
        _ => return text.eq_ignore_ascii_case("l"),
    };
    let c = &mut app.columns;
    if let Some(to) = c.chosen.step(&c.built, step) {
        c.chosen.choose(&c.built, to, false, shift);
        reveal(app);
        chosen(ui, app);
    }
    true
}

// ------------------------------------------------------------------ the layout

fn edit(ui: &AppWindow, app: &mut App, on: bool) {
    app.columns.editor.editing = on;
    app.columns.editor.chosen = app.columns.laid.panels.first().map(|(path, ..)| path.clone()).filter(|_| on).unwrap_or_default();
    arrange(ui, app);
}
fn change(ui: &AppWindow, app: &mut App, change: impl FnOnce(&mut Node)) {
    let c = &mut app.columns;
    if c.editor.change(&mut c.layout.tree, change) {
        replanned(ui, app);
    } else {
        arrange(ui, app);
    }
}
fn edited(ui: &AppWindow, app: &mut App, what: &str) {
    let at = app.columns.editor.chosen.clone();
    let say = |text: &str| ui.global::<Nav>().invoke_say(shared(text));
    match what.split_once(':') {
        Some(("kind", name)) => change(ui, app, |tree| tree.set(&at, name)),
        Some(("preset", name)) => {
            if let Some((_, node)) = presets().into_iter().find(|(n, _)| *n == name) {
                app.columns.editor.chosen.clear();
                change(ui, app, |tree| *tree = node);
            }
        }
        _ => match what {
            "right" | "down" => {
                let mut fresh = false;
                change(ui, app, |tree| fresh = tree.cut(&at, what == "down"));
                // The new half is the one to say something of next.
                if fresh {
                    app.columns.editor.chosen = [at.as_slice(), &[true]].concat();
                    arrange(ui, app);
                }
            }
            "remove" => change(ui, app, |tree| {
                tree.remove(&at);
            }),
            "undo" => {
                let c = &mut app.columns;
                if c.editor.undo(&mut c.layout.tree) {
                    replanned(ui, app);
                }
            }
            "copy" => {
                if let Ok(text) = serde_json::to_string(&app.columns.layout.tree) {
                    menu::copy(ui, &text);
                    say("Layout copied.");
                }
            }
            _ => {}
        },
    }
}
fn panel_at(app: &App, x: f32, y: f32) -> Option<usize> {
    app.columns.laid.panels.iter().position(|(_, _, a)| a.holds(x, y))
}

/// Files let go of over the window play at once, in the order they came.
pub(crate) fn dropped(path: PathBuf) {
    with(|_, app| {
        if !app.columns.on {
            return;
        }
        app.columns.dropped.push(path);
        if app.columns.dropped.len() == 1 {
            // Each file is told of by itself; they are one thing.
            slint::Timer::single_shot(Duration::from_millis(80), || {
                with(|ui, app| {
                    let paths = std::mem::take(&mut app.columns.dropped);
                    let tracks: Vec<Track> = paths.iter().filter(|p| p.is_file() && rillune_core::model::supported(p)).filter_map(|p| Track::local(p).ok()).collect();
                    let text = match tracks.as_slice() {
                        [] => "Rillune plays audio files, and none of those was one.".to_owned(),
                        [one] => format!("Playing {}, dropped from disk.", one.title),
                        [one, rest @ ..] => format!("Playing {} and {} more, dropped from disk.", one.title, rest.len()),
                    };
                    if !tracks.is_empty() {
                        crate::home::start(app, "", "", tracks, 0);
                        go_library(ui, app, Facet::default());
                    }
                    ui.global::<Nav>().invoke_say(shared(&text));
                });
            });
        }
    });
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    WINDOW.with(|w| *w.borrow_mut() = Some(ui.as_weak()));
    let g = ui.global::<Global>();
    {
        let app = app.borrow();
        let m = &app.columns.models;
        g.set_tabs(ModelRc::from(m.tabs.clone()));
        g.set_heads(ModelRc::from(m.heads.clone()));
        g.set_rows(ModelRc::from(m.rows.clone()));
        g.set_groups(ModelRc::from(m.groups.clone()));
        g.set_facets(ModelRc::from(m.facets.clone()));
        g.set_panels(ModelRc::from(m.panels.clone()));
        g.set_bars(ModelRc::from(m.bars.clone()));
        heads(&app);
        g.set_on(app.columns.on);
        palette(ui, &app);
    }
    if app.borrow().columns.on {
        shown(ui, &mut app.borrow_mut());
    }
    g.on_sized(|w, h| {
        // Told of while the window is being laid out: answered right after.
        SIZED.with(|s| s.set(Some((w, h))));
        slint::Timer::single_shot(Duration::ZERO, || {
            with(|ui, app| {
                if let Some(size) = SIZED.with(Cell::take).filter(|s| *s != app.columns.size) {
                    app.columns.size = size;
                    arrange(ui, app);
                }
            });
        });
    });
    g.on_do(|what| {
        with(|ui, app| match what.as_str() {
            "stop" => {
                let _ = app.engine.send(Command::Stop);
            }
            "dark" => {
                app.columns.layout.dark = !app.columns.layout.dark;
                save(app);
                crate::dress(ui, app);
                app.columns.analyser.drawn = Default::default();
                app.columns.analyser.wake();
            }
            "meters" => {
                app.settings.amp_analyzer = !app.settings.amp_analyzer;
                app.save();
                ui.global::<Global>().set_meters(app.settings.amp_analyzer);
            }
            "group" => group(ui, app),
            "edit" => {
                let on = !app.columns.editor.editing;
                edit(ui, app, on);
            }
            _ => {}
        });
    });
    g.on_tab(|key| with(|ui, app| open_tab(ui, app, &key)));
    g.on_set_mode(|mode| {
        with(|ui, app| {
            app.columns.layout.facet = mode.into();
            app.columns.facet = Facet::default();
            app.columns.tree_scroll = 0;
            app.columns.chosen.clear();
            save(app);
            if app.columns.layout.facet == "Genre" {
                ask_genres(app);
            }
            branches(app);
            build(ui, app);
        });
    });
    g.on_filtered(|_| with(|ui, app| tree(ui, app)));
    g.on_facet(|place| {
        with(|ui, app| {
            let c = &mut app.columns;
            if let Some(row) = c.tree.get(place.max(0) as usize) {
                c.facet = row.facet.clone();
                c.chosen.clear();
                c.scroll = 0;
                build(ui, app);
            }
        });
    });
    g.on_twist(|place| {
        with(|ui, app| {
            let c = &mut app.columns;
            if let Some(key) = c.tree.get(place.max(0) as usize).and_then(|r| r.branch.clone()) {
                if !c.open.remove(&key) {
                    c.open.insert(key);
                }
                tree(ui, app);
            }
        });
    });
    fn leaf_to(ui: &AppWindow, app: &mut App, to: i32) {
        app.columns.tree_scroll = list::hold(to, app.columns.tree.len() as i32 * LEAF, app.columns.tree_room);
        leaves(ui, app);
    }
    g.on_facets_to(|to| with(|ui, app| leaf_to(ui, app, to)));
    g.on_facets_by(|by| with(|ui, app| leaf_to(ui, app, app.columns.tree_scroll + by.round() as i32)));
    g.on_scroll_to(|to| with(|ui, app| scroll_to(ui, app, to)));
    g.on_scroll_by(|by| with(|ui, app| scroll_to(ui, app, app.columns.scroll + by.round() as i32)));
    g.on_press(|place, ctrl, shift| with(|ui, app| press(ui, app, place.max(0) as usize, ctrl, shift)));
    g.on_menu_of(|place, x, y| {
        with(|ui, app| {
            let Some(&index) = app.columns.built.order.get(place.max(0) as usize) else { return };
            app.columns.pressed = track(app, index as usize).map(|t| (t, index as usize, app.columns.place));
            let g = ui.global::<Global>();
            g.set_menu_x(x);
            g.set_menu_y(y);
            menu::song_menu(ui, app);
        });
    });
    g.on_tab_menu(|key, x, y| {
        with(|ui, app| {
            let Ok(id) = key.parse() else { return };
            app.columns.tab = Some(id);
            let g = ui.global::<Global>();
            g.set_menu_x(x);
            g.set_menu_y(y);
            menu::tab_menu(ui);
        });
    });
    g.on_pick(|what| with(|ui, app| menu::pick(ui, app, &what)));
    g.on_heading(|key| {
        with(|ui, app| {
            app.columns.layout.press_heading(&key);
            app.columns.chosen.clear();
            save(app);
            heads(app);
            build(ui, app);
        });
    });
    g.on_heading_wide(|key, wide| {
        with(|_, app| {
            app.columns.layout.resize(&key, wide.round());
            heads(app);
        });
    });
    g.on_heading_held(|x| {
        with(|_, app| {
            app.columns.onto_head = app.columns.layout.column_at(x);
            heads(app);
        });
    });
    g.on_heading_let_go(|key| {
        with(|ui, app| {
            let onto = app.columns.onto_head.take();
            let from = app.columns.layout.columns.iter().position(|c| *c.key == *key);
            if let (Some(from), Some(to)) = (from, onto) {
                app.columns.layout.move_column(from, to);
            }
            relaid(ui, app);
        });
    });
    g.on_heading_menu(|x, y| {
        with(|ui, app| {
            let g = ui.global::<Global>();
            g.set_menu_x(x);
            g.set_menu_y(y);
            menu::heading_menu(ui, app);
        });
    });
    g.on_pick_next(|i| {
        with(|_, app| {
            let _ = app.engine.send(Command::Select(i.max(0) as usize));
        });
    });
    g.on_pull(|bar, x, y| {
        with(|ui, app| {
            let Some((path, down, _, room)) = app.columns.laid.bars.get(bar.max(0) as usize).cloned() else { return };
            let share = if down { (y - room.y) / room.h.max(1.) } else { (x - room.x) / room.w.max(1.) };
            app.columns.layout.tree.size(&path, share);
            arrange(ui, app);
        });
    });
    g.on_pulled(|| with(|_, app| save(app)));
    g.on_choose(|i| {
        with(|ui, app| {
            if let Some((path, ..)) = app.columns.laid.panels.get(i.max(0) as usize) {
                app.columns.editor.chosen = path.clone();
            }
            arrange(ui, app);
        });
    });
    g.on_carry(|x, y| {
        with(|ui, app| {
            let onto = panel_at(app, x, y);
            if onto != app.columns.onto_panel {
                app.columns.onto_panel = onto;
                arrange(ui, app);
            }
        });
    });
    g.on_drop(|from, kind| {
        with(|ui, app| {
            let onto = app.columns.onto_panel.take().and_then(|i| app.columns.laid.panels.get(i)).map(|(path, ..)| path.clone());
            let from = usize::try_from(from).ok().and_then(|i| app.columns.laid.panels.get(i)).map(|(path, ..)| path.clone());
            let Some(onto) = onto else { return arrange(ui, app) };
            app.columns.editor.chosen = onto.clone();
            match from {
                Some(from) => change(ui, app, |tree| tree.swap(&from, &onto)),
                None => change(ui, app, |tree| tree.set(&onto, &kind)),
            }
        });
    });
    g.on_edit(|what| with(|ui, app| edited(ui, app, &what)));
    g.on_paste(|text| {
        with(|ui, app| match serde_json::from_str::<Node>(&text) {
            Ok(node) => change(ui, app, |tree| *tree = node),
            Err(_) => ui.global::<Nav>().invoke_say(shared("What was copied is not a layout.")),
        });
    });
    g.on_named(|name| {
        with(|ui, app| {
            let g = ui.global::<Global>();
            g.set_naming(false);
            if !g.get_name_was().is_empty() {
                let name: String = name.trim().chars().take(120).collect();
                let Some(id) = app.columns.tab.filter(|_| !name.is_empty()) else { return };
                if app.store.rename_playlist(id, &name).is_err() {
                    ui.global::<Nav>().invoke_say(shared("That playlist could not be renamed. Try again."));
                }
                return crate::menus::again(ui, app);
            }
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let wanted = if name.trim().is_empty() { format!("My playlist #{}", taken.len() + 1) } else { name.trim().to_owned() };
            let name = crate::import::free_name(&taken, &wanted);
            if let Ok(id) = app.store.save_playlist(None, &name, &[]) {
                crate::load_sidebar(ui, app);
                open_tab(ui, app, &id.to_string());
            }
        });
    });
    g.on_key(|text, ctrl, shift, alt| {
        let mut taken = false;
        with(|ui, app| taken = key(ui, app, &text, ctrl, shift, alt));
        taken
    });
    shots::begin(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_queued_around_the_song_pressed() {
        assert_eq!(around(40, 7), 0..40);
        assert_eq!(around(50_000, 0), 0..QUEUE);
        assert_eq!(around(50_000, 20_000), 19_500..24_500);
        assert_eq!(around(50_000, 49_999), 45_000..50_000);
        assert_eq!(around(0, 0), 0..0);
    }

    #[test]
    fn every_page_is_a_list_of_columns() {
        let at = |page, of: Option<(&str, &str)>| place_of(&View { page, collection: of.map(|(k, v)| (k.into(), v.into())) });
        assert_eq!(at(Page::Home, None), Place::Library);
        assert_eq!(at(Page::Queue, None), Place::Queue);
        assert_eq!(at(Page::Downloads, None), Place::Downloads);
        assert_eq!(at(Page::Collection, Some(("playlist", "7"))), Place::Playlist(7));
        assert_eq!(at(Page::Collection, Some(("album", "7"))), Place::Library);
    }

    /// The bars follow the sound and come to rest without it, and the pictures are the size
    /// they are drawn at.
    #[test]
    fn the_analyser_follows_the_sound_and_rests() {
        let mut a = Analyser::default();
        let loud = spectrum::Levels { bins: [230; BINS], windows: 1 };
        for n in 1..12 {
            a.read(&spectrum::Levels { windows: n, ..loud }, true, 1., 0.55);
        }
        assert!(a.bars.len() == BARS && a.bars.iter().all(|b| *b > 0.8));
        for _ in 0..40 {
            a.read(&loud, false, 1., 0.55);
        }
        assert!(a.resting());
        let lit = segments(&[12; BARS], 96, 22, 1.);
        assert_eq!((lit.size().width, lit.size().height), (96, 22));
        let dots = lit.to_rgba8().unwrap();
        let count = |c: [u8; 3]| dots.as_slice().iter().filter(|p| p.a == 255 && [p.r, p.g, p.b] == c).count();
        assert!(count(GREEN) > count(YELLOW) && count(YELLOW) > count(RED) && count(RED) > 0);
        assert_eq!(meters(0.5, 0.2, 0.6, 140, 44, 2., [255; 3]).size().width, 140);
    }

    #[test]
    fn a_page_of_the_service_is_a_list_and_one_of_the_library_a_facet() {
        let of = |kind: &str| place_of(&View { page: Page::Collection, collection: Some((kind.into(), "UC1".into())) });
        assert_eq!((of("remote"), of("mix")), (Place::Page, Place::Library));
        assert_eq!(narrowed("artist", " Kai "), Some(Facet { artist: Some("Kai".into()), ..Facet::default() }));
        assert_eq!(narrowed("album", "First").and_then(|f| f.album).as_deref(), Some("First"));
        assert_eq!((narrowed("remote", "UC1"), narrowed("playlist", "7")), (None, None));
    }

    #[test]
    fn a_search_says_where_it_stands() {
        assert!(of_search(&Looked { busy: true, ..Looked::default() }).is_empty(), "nothing is looked for yet");
        let words = |s: Looked| {
            let said = of_search(&Looked { query: "kai", source: "YouTube Music", ..s });
            (said.words, said.button)
        };
        let again = || "Try again".to_owned();
        assert_eq!(words(Looked { busy: true, ..Looked::default() }), ("Loading\u{2026}".into(), String::new()));
        assert_eq!(words(Looked { busy: true, failed: true, listed: 3, ..Looked::default() }), ("Searching YouTube Music\u{2026}".into(), String::new()));
        assert_eq!(words(Looked { failed: true, note: "No connection.", ..Looked::default() }), ("No connection.".into(), again()));
        assert_eq!(words(Looked { failed: true, note: "No connection.", listed: 3, ..Looked::default() }), ("No connection. These songs are from your library.".into(), again()));
        assert_eq!(words(Looked::default()), ("Nothing was found. Try other words, or another source.".into(), String::new()));
        assert_eq!(words(Looked { listed: 3, ..Looked::default() }).0, "YouTube Music found nothing; these songs are from your library.");
        assert_eq!(words(Looked { offline: true, listed: 3, ..Looked::default() }).0, "Offline: only your library is searched.");
        assert_eq!(words(Looked { found: 9, listed: 9, ..Looked::default() }), Default::default(), "the songs say enough");
    }
}
