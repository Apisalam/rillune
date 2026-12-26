//! Playlists that fill themselves: the window they are made in, their place in Your Library
//! and their own page. What they hold is worked out by `rillune_core::smart`, always on a
//! thread of its own: a large library takes a moment to be looked through.

use crate::{App, AppWindow, Fills, Lists, MenuEntry, Nav, Page, RuleRow, Song, Tile, View, covers, menus, plural, saving, shared, songs::SongModel};
use rillune_core::{
    audio::Command,
    model::Track,
    recap::Zone,
    smart::{self, Field, Filled, Gone, Here, Kept, Op, Rule, Smart, Sort},
    source::tidal::is_tidal,
    store::Store,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// What one held when it was last looked into, for its line in Your Library: how many songs,
/// and the first cover of them.
type Seen = HashMap<String, (usize, Option<PathBuf>)>;
const SEEN: &str = "slim-smart";
/// How long typing rests before the library is asked.
const SETTLE: Duration = Duration::from_millis(180);
const LIMITS: [(u32, u32); 11] = [(0, 0), (25, 0), (50, 0), (100, 0), (200, 0), (500, 0), (0, 30), (0, 60), (0, 120), (0, 180), (0, 300)];

pub(crate) struct Smarts {
    kept: Vec<Kept>,
    seen: Seen,
    /// The one whose page is open, with its songs, and the last time it was asked for.
    open: Option<(String, Filled)>,
    asked: u64,
    /// The one being made or changed, and what stands in its boxes.
    draft: Smart,
    rows: Rc<VecModel<RuleRow>>,
    /// The songs it would have now.
    songs: Rc<SongModel>,
    /// Counted up with every change, so that only the last one is looked up.
    turn: Arc<AtomicU64>,
    /// Genres and years are being read from the files, or have been since Rillune started.
    reading: bool,
    read: bool,
    genres: Vec<String>,
    /// The last one deleted, for as long as it can come back.
    gone: Option<(Instant, Gone)>,
}
impl Smarts {
    pub(crate) fn new(covers: Rc<RefCell<covers::Covers>>) -> Self {
        Self {
            kept: Vec::new(),
            seen: Seen::new(),
            open: None,
            asked: 0,
            draft: Smart::default(),
            rows: Rc::default(),
            songs: SongModel::new(covers, covers::ROW),
            turn: Arc::default(),
            reading: false,
            read: false,
            genres: Vec::new(),
            gone: None,
        }
    }
    fn find(&self, id: &str) -> Option<&Smart> {
        self.kept.iter().find_map(|k| match k {
            Kept::Known(s) if s.id == id => Some(s),
            _ => None,
        })
    }
    pub(crate) fn name(&self, id: &str) -> Option<String> {
        self.kept.iter().find_map(|k| match k {
            Kept::Known(s) if s.id == id => Some(s.name.clone()),
            Kept::Unknown { id: i, name } if i == id => Some(name.clone()),
            _ => None,
        })
    }
}

// ------------------------------------------------------------------ away from the window

/// What the library is asked with, gathered here and used on another thread.
#[derive(Clone)]
struct Asker {
    data: PathBuf,
    downloads: String,
    blocked: Vec<String>,
}
impl Asker {
    fn of(app: &App) -> Self {
        Self { data: app.data.clone(), downloads: app.settings.downloads.clone(), blocked: app.settings.blocked_artists.clone() }
    }
    fn here(self) -> Here {
        use chrono::{Local, Offset, TimeZone};
        let now = rillune_core::integrations::unix_now();
        let east = |at: i64| Local.timestamp_opt(at, 0).single().map_or(0, |t| i64::from(t.offset().fix().local_minus_utc()));
        Here { zone: Zone::ask(now - 20 * 366 * 86_400, now + 86_400, east), now, data: self.data, downloads: rillune_core::download::folder(&self.downloads), blocked: self.blocked }
    }
}
fn library(data: &Path) -> anyhow::Result<Store> {
    Store::open(&data.join("library.sqlite"))
}
/// Songs whose cover the library does not name have the one that was kept for them.
fn dressed(mut f: Filled, data: &Path) -> Filled {
    let dir = data.join("covers");
    for t in f.tracks.iter_mut().take(60) {
        if !t.cover.as_ref().is_some_and(|c| c.is_file()) {
            t.cover = rillune_core::library::kept_thumbnail(t, &dir);
        }
    }
    f
}
fn first_cover(f: &Filled) -> Option<PathBuf> {
    f.tracks.iter().take(60).find_map(|t| t.cover.clone())
}
/// Look one up and come back with its songs.
fn songs_of(app: &App, id: &str, then: impl FnOnce(&AppWindow, &mut App, anyhow::Result<Filled>) + Send + 'static) {
    let Some(s) = app.smart.find(id).cloned() else { return };
    let ask = Asker::of(app);
    app.prefs.away(move || {
        let data = ask.data.clone();
        let found = library(&data).and_then(|store| smart::songs(&store, &s, &ask.here())).map(|f| dressed(f, &data));
        Box::new(move |ui, app| then(ui, app, found))
    });
}
fn note_seen(app: &mut App, id: &str, f: &Filled) {
    let now = (f.tracks.len(), first_cover(f));
    if app.smart.seen.get(id) != Some(&now) {
        app.smart.seen.insert(id.to_owned(), now);
        let _ = app.store.save_state(SEEN, &app.smart.seen);
        app.tiles_stale = true;
    }
}

/// At the start: which there are, and what they held last.
pub(crate) fn load(app: &App) {
    let data = app.data.clone();
    app.prefs.away(move || {
        let found = library(&data).map(|s| (smart::kept(&s).unwrap_or_default(), s.state::<Seen>(SEEN).unwrap_or_default()));
        Box::new(move |_, app| {
            if let Ok((kept, seen)) = found
                && !kept.is_empty()
            {
                (app.smart.kept, app.smart.seen) = (kept, seen);
                app.tiles_stale = true;
            }
        })
    });
}

// ------------------------------------------------------------------ in Your Library

fn note_of(app: &App, id: &str) -> String {
    match app.smart.seen.get(id) {
        Some((n, _)) => format!("Fills itself · {}", plural(*n, "song")),
        None => "Fills itself".into(),
    }
}
fn lines(app: &App, find: &str) -> Vec<(String, String)> {
    let line = |k: &Kept| match k {
        Kept::Known(s) => (s.id.clone(), s.name.clone()),
        Kept::Unknown { id, name } => (id.clone(), name.clone()),
    };
    app.smart.kept.iter().rev().map(line).filter(|(_, name)| crate::holds_words(name, find)).collect()
}
/// Put them among the playlists of the sidebar: after the pinned ones, or by name.
pub(crate) fn among(app: &App, find: &str, all: &mut Vec<Tile>) {
    let pinned = all.iter().take_while(|t| t.key.parse().is_ok_and(|id| app.slim.pinned.contains(&id))).count();
    let mut at = pinned;
    for (id, name) in lines(app, find) {
        let image = app.covers.borrow_mut().get(app.smart.seen.get(&id).and_then(|s| s.1.as_deref()), covers::ROW);
        let tile = Tile {
            title: shared(&name),
            subtitle: shared(&note_of(app, &id)),
            has_cover: image.is_some(),
            cover: image.unwrap_or_default(),
            kind: shared("smart"),
            key: shared(&id),
            ..Tile::default()
        };
        if app.slim.library_sort == "Name" {
            let low = name.to_lowercase();
            at = pinned + all[pinned..].iter().take_while(|t| t.title.to_lowercase() < low).count();
        }
        all.insert(at, tile);
        at += 1;
    }
}
/// And the cards of the library's own page.
pub(crate) fn cards(app: &App) -> Vec<Tile> {
    lines(app, "")
        .into_iter()
        .map(|(id, name)| {
            let cover = app.smart.seen.get(&id).and_then(|s| s.1.clone());
            crate::tile(app, &name, &note_of(app, &id), cover.as_deref(), "smart", &id)
        })
        .collect()
}

// ------------------------------------------------------------------ its page

/// Show one, if that is what is asked for. What it held last stands there until the library
/// has been looked through again, which happens each time it is come to.
pub(crate) fn open_page(ui: &AppWindow, app: &mut App, kind: &str, key: &str) -> bool {
    if kind != "smart" {
        return false;
    }
    let lists = ui.global::<Lists>();
    let known = app.smart.find(key).cloned();
    let come = app.view.page != Page::Collection || app.view.collection.as_ref().is_none_or(|(k, i)| k != "smart" || i != key);
    let have = app.smart.open.as_ref().filter(|(id, _)| id == key).map(|(_, f)| f.clone());
    lists.set_header_kind(shared("Playlist that fills itself"));
    lists.set_header_title(shared(&app.smart.name(key).unwrap_or_else(|| "Playlist".into())));
    lists.set_header_artist(SharedString::default());
    lists.set_header_quality(SharedString::default());
    lists.set_header_note(shared(&known.as_ref().map_or_else(
        || "This one was made with a newer Rillune. It is kept as it is.".to_owned(),
        |s| format!("{} {}", smart::describe(s), smart::describe_order(s)),
    )));
    lists.set_page_loading(known.is_some() && have.is_none());
    let filled = have.clone().unwrap_or_default();
    lists.set_header_detail(shared(&if known.is_some() { format!("{}, {}", filled.count(), crate::minutes(&filled.tracks)) } else { String::new() }));
    app.head = first_cover(&filled);
    let size = app.sizes.head;
    let image = app.covers.borrow_mut().get(app.head.as_deref(), size);
    lists.set_header_has_cover(image.is_some());
    lists.set_header_cover(image.unwrap_or_default());
    let fills = ui.global::<Fills>();
    fills.set_why_name(shared(known.as_ref().map_or("", smart::why_of)));
    fills.set_whys(strings(&filled.why));
    app.want_art(filled.tracks.iter().take(40));
    app.songs.set(filled.tracks);
    if come || have.is_none() {
        refill(app, key);
    }
    true
}
fn strings(list: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.iter().map(|s| shared(s)).collect::<Vec<_>>()))
}
/// Look the open one up again and show what it has now.
fn refill(app: &mut App, id: &str) {
    app.smart.asked += 1;
    let (asked, key) = (app.smart.asked, id.to_owned());
    songs_of(app, id, move |ui, app, found| {
        if app.smart.asked != asked {
            return;
        }
        let shown = app.view.page == Page::Collection && app.view.collection.as_ref().is_some_and(|(k, i)| k == "smart" && *i == key);
        match found {
            Ok(f) => {
                note_seen(app, &key, &f);
                let same = app.smart.open.as_ref().is_some_and(|(i, o)| *i == key && o.why == f.why && o.tracks == f.tracks);
                app.smart.open = Some((key, f));
                if shown && !same {
                    let view = app.view.clone();
                    crate::show(ui, app, view);
                }
            }
            Err(e) if shown => {
                eprintln!("a playlist that fills itself: {e:#}");
                let lists = ui.global::<Lists>();
                lists.set_page_loading(false);
                lists.set_page_failed(shared("The library could not be read just now."));
            }
            Err(e) => eprintln!("a playlist that fills itself: {e:#}"),
        }
    });
}

// ------------------------------------------------------------------ its menu

/// Its songs, handed to what plays them.
pub(crate) fn play(app: &App, id: &str, shuffled: bool) {
    let key = id.to_owned();
    songs_of(app, id, move |ui, app, found| {
        let Some(f) = there(ui, found) else { return };
        note_seen(app, &key, &f);
        let mut q = app.engine.state().queue.as_ref().clone();
        if shuffled && !q.shuffle {
            q.cycle_shuffle();
            let _ = app.engine.send(Command::Queue(q));
        }
        let first = if shuffled { fastrand::usize(..f.tracks.len()) } else { 0 };
        crate::home::start(app, "smart", &key, f.tracks, first);
    });
}
/// Where it was left: at that song if it is still in it.
pub(crate) fn resume(app: &App, id: &str, song: &str, seconds: f64, long: f64) {
    let (key, song) = (id.to_owned(), song.to_owned());
    songs_of(app, id, move |ui, app, found| {
        let Some(f) = there(ui, found) else { return };
        let at = f.tracks.iter().position(|t| t.id == song);
        crate::home::start(app, "smart", &key, f.tracks, at.unwrap_or(0));
        if at.is_some() && seconds > 10. && long > 0. && seconds < long - 20. {
            let _ = app.engine.send(Command::Seek(seconds as f32));
        }
    });
}
fn there(ui: &AppWindow, found: anyhow::Result<Filled>) -> Option<Filled> {
    let words = match found {
        Ok(f) if !f.tracks.is_empty() => return Some(f),
        Ok(_) => "No song fits its rules now.",
        Err(e) => {
            eprintln!("a playlist that fills itself: {e:#}");
            "The library could not be read just now."
        }
    };
    ui.global::<Nav>().invoke_say(shared(words));
    None
}
fn entry(icon: &str, text: &str, what: &str) -> MenuEntry {
    MenuEntry { icon: shared(icon), text: shared(text), what: shared(what), ..MenuEntry::default() }
}
pub(crate) fn entries(app: &App, id: &str) -> Vec<MenuEntry> {
    let mut out = Vec::new();
    if app.smart.find(id).is_some() {
        out.extend([entry("play", "Play", "play"), entry("shuffle", "Shuffle", "shuffle"), entry("queue", "Add to queue", "queue"), entry("down-arrow", "Download", "download")]);
        out.push(entry("rename", "Change the rules", "rules"));
        out.push(entry("duplicate", "Save as an ordinary playlist", "save"));
    }
    out.push(MenuEntry { line: true, danger: true, ..entry("trash", "Delete", "delete") });
    out
}
/// The line under its name in the menu, and its cover.
pub(crate) fn head(app: &App, id: &str) -> (String, Option<PathBuf>) {
    (note_of(app, id), app.smart.seen.get(id).and_then(|s| s.1.clone()))
}
pub(crate) fn pick(ui: &AppWindow, app: &mut App, id: &str, what: &str) {
    let name = app.smart.name(id).unwrap_or_default();
    let say = |ui: &AppWindow, words: &str| ui.global::<Nav>().invoke_say(shared(words));
    match what {
        "play" => play(app, id, false),
        "shuffle" => play(app, id, true),
        "queue" => songs_of(app, id, move |ui, app, found| {
            let Some(f) = there(ui, found) else { return };
            say(ui, &format!("Added {} to the queue.", plural(f.tracks.len(), "song")));
            let _ = app.engine.send(Command::Append(f.tracks));
        }),
        "download" => songs_of(app, id, |ui, app, found| {
            if let Some(f) = there(ui, found) {
                saving::sheet(ui, app, f.tracks);
            }
        }),
        // As it is now, and no longer filling itself.
        "save" => songs_of(app, id, move |ui, app, found| {
            let Some(f) = there(ui, found) else { return };
            let tracks: Vec<Track> = f.tracks.into_iter().filter(|t| !is_tidal(t)).collect();
            let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
            let name = crate::import::free_name(&taken, &name);
            match app.store.save_playlist(None, &name, &tracks) {
                Ok(_) => say(ui, &format!("{name} is in your library as it is now.")),
                Err(e) => say(ui, &crate::unsaved(e)),
            }
            crate::load_sidebar(ui, app);
        }),
        "rules" => {
            if let Some(s) = app.smart.find(id).cloned() {
                begin(ui, app, s);
            }
        }
        "delete" => match smart::take(&app.store, id) {
            Ok(gone) => {
                app.smart.kept = smart::kept(&app.store).unwrap_or_default();
                let was_open = app.view.collection.as_ref().is_some_and(|(k, i)| k == "smart" && i == id) && app.view.page == Page::Collection;
                app.back.retain(|v| v.collection.as_ref().is_none_or(|(k, i)| k != "smart" || i != id));
                crate::load_sidebar(ui, app);
                if was_open {
                    crate::show(ui, app, View { page: Page::Home, collection: None });
                } else if app.view.page == Page::Library {
                    menus::again(ui, app);
                }
                say(ui, &format!("Deleted {name}. Its songs stay where they are."));
                if let Some(gone) = gone {
                    menus::forget(app);
                    app.smart.gone = Some((Instant::now(), gone));
                    ui.global::<Nav>().set_toast_action(shared("Undo"));
                }
            }
            Err(e) => say(ui, &crate::unsaved(e)),
        },
        _ => {}
    }
}
pub(crate) fn forget(app: &mut App) {
    app.smart.gone = None;
}
/// The way back after a delete. False when there is none of these to bring back.
pub(crate) fn undo(ui: &AppWindow, app: &mut App) -> bool {
    let Some((at, gone)) = app.smart.gone.take() else { return false };
    if at.elapsed().as_secs() >= 15 {
        return false;
    }
    match smart::give_back(&app.store, &gone) {
        Ok(()) => {
            app.smart.kept = smart::kept(&app.store).unwrap_or_default();
            menus::again(ui, app);
            ui.global::<Nav>().invoke_say(shared(&format!("{} is as it was.", gone.name())));
        }
        Err(e) => ui.global::<Nav>().invoke_say(shared(&crate::unsaved(e))),
    }
    true
}

// ------------------------------------------------------------------ the window it is made in

fn begin(ui: &AppWindow, app: &mut App, s: Smart) {
    let f = ui.global::<Fills>();
    f.set_editing(!s.id.is_empty());
    f.set_name(shared(&s.name));
    f.set_count(SharedString::default());
    f.set_has_cover(false);
    f.set_trouble(SharedString::default());
    f.set_saving(false);
    app.smart.songs.set(Vec::new());
    f.set_reasons(ModelRc::default());
    app.smart.rows.set_vec(s.rules.iter().map(row).collect::<Vec<_>>());
    app.smart.draft = s;
    if app.smart.draft.rules.iter().any(tagged) {
        read_tags(app);
    }
    f.set_rules(ModelRc::from(app.smart.rows.clone() as Rc<dyn Model<Data = RuleRow>>));
    f.set_songs(ModelRc::from(app.smart.songs.clone() as Rc<dyn Model<Data = Song>>));
    f.set_shown(true);
    changed(ui, app);
}
fn tagged(r: &Rule) -> bool {
    matches!(r.field, Field::Genre | Field::Year)
}
/// How a number is written in a box: 8, 3.5, and a length as minutes or 3:30.
fn number(n: f64) -> String {
    if n == n.trunc() { format!("{n:.0}") } else { format!("{n}") }
}
fn length(seconds: f64) -> String {
    let s = seconds.max(0.).round() as u64;
    if s % 60 == 0 { (s / 60).to_string() } else { format!("{}:{:02}", s / 60, s % 60) }
}
/// "8", "3.5", "3,5" and "3:30" are lengths; anything else is none, which a rule refuses.
fn read_length(text: &str) -> f64 {
    let t = text.trim().replace(',', ".");
    match t.split_once(':') {
        Some((m, s)) => match (m.trim().parse::<u32>(), s.trim().parse::<u32>()) {
            (Ok(m), Ok(s)) if s < 60 => f64::from(m) * 60. + f64::from(s),
            _ => f64::NAN,
        },
        None => t.parse::<f64>().map_or(f64::NAN, |m| (m * 60.).round()),
    }
}
fn takes(field: Field) -> &'static str {
    smart::offers().into_iter().find(|o| o.field == field).map_or("text", |o| o.takes)
}
fn row(r: &Rule) -> RuleRow {
    let [field, op, _] = r.row();
    let kind = match (takes(r.field), r.op) {
        (_, Op::Never) => "none",
        (_, Op::This) => "choice",
        ("yes", _) => "yes",
        ("number", _) => "number",
        ("seconds", _) => "length",
        ("ago", _) => "ago",
        _ if matches!(r.field, Field::Source | Field::Format) => "choice",
        _ => "text",
    };
    let put = |n: f64| if kind == "length" { length(n) } else { number(n) };
    let value = match kind {
        "number" | "length" | "ago" => put(r.number),
        "choice" if r.field == Field::Source => source_name(&r.text).into(),
        _ => r.text.clone(),
    };
    RuleRow {
        field: shared(&field),
        op: shared(&op),
        kind: shared(kind),
        value: shared(&value),
        two: r.op == Op::Between,
        to: shared(&if r.op == Op::Between { put(r.to) } else { String::new() }),
        unit: shared(match (kind, r.unit.as_str()) {
            ("ago", "weeks") => "weeks",
            ("ago", "months") => "months",
            ("ago", "years") => "years",
            ("ago", _) => "days",
            _ => "",
        }),
        wrong: false,
    }
}
fn source_name(text: &str) -> &str {
    if text.eq_ignore_ascii_case("local") { "this computer" } else { text }
}
/// A rule to begin with: one that says something at once wherever that can be.
fn fresh(field: Field) -> Rule {
    match takes(field) {
        "yes" => Rule::yes(field, true),
        "seconds" => Rule::number(field, Op::Less, 300.),
        "ago" if field == Field::Added => Rule::ago(field, Op::Less, 1., "months"),
        "ago" => Rule::ago(field, Op::More, 6., "months"),
        _ if field == Field::Year => Rule::number(field, Op::More, 2000.),
        _ if field == Field::Skips => Rule::number(field, Op::Less, 3.),
        "number" => Rule::number(field, Op::More, 10.),
        _ if field == Field::Source => Rule::text(field, Op::Is, "Local"),
        _ if field == Field::Format => Rule::text(field, Op::Is, "FLAC"),
        _ => Rule::text(field, Op::Contains, ""),
    }
}
/// Another comparison for the same field keeps the value where it still means something.
fn turned(r: &Rule, op: Op) -> Rule {
    let mut out = Rule { op, ..r.clone() };
    match op {
        Op::This => {
            out.text = "month".into();
            (out.number, out.unit) = (0., String::new());
        }
        Op::Never => (out.text, out.number, out.unit) = (String::new(), 0., String::new()),
        _ if takes(r.field) == "ago" && matches!(r.op, Op::This | Op::Never) => out = Rule { op, ..fresh(r.field) },
        Op::Between if r.op != Op::Between => out.to = if r.number > 0. { r.number * 2. } else { 10. },
        _ => {}
    }
    if op != Op::Between {
        out.to = 0.;
    }
    out
}

/// The draft is another one: what it says, what is wrong with it, and its songs.
fn changed(ui: &AppWindow, app: &mut App) {
    let f = ui.global::<Fills>();
    let draft = &app.smart.draft;
    if !smart::problems(draft, true).iter().any(|p| p.stops && p.rule.is_some()) {
        f.set_says(shared(&if draft.rules.is_empty() { "Every song you have, until there is a rule.".to_owned() } else { smart::describe(draft) }));
    }
    f.set_genres(!app.smart.genres.is_empty());
    f.set_all(draft.all);
    f.set_order(shared(smart::describe_order(&Smart { songs: 0, minutes: 0, ..draft.clone() }).trim_end_matches('.')));
    f.set_limit(shared(&limit_words(draft.songs, draft.minutes)));
    f.set_life(shared(smart::describe_life(draft)));
    let found = smart::problems(draft, true);
    // The name is asked for where it is written, once everything else is right.
    let first = found.iter().find(|p| p.stops && p.rule.is_some()).or_else(|| found.iter().find(|p| p.stops)).or(found.first());
    f.set_trouble(shared(&match first {
        Some(p) => match p.rule {
            Some(i) if draft.rules.len() > 1 => format!("Rule {}: {}", i + 1, p.text),
            _ => p.text.clone(),
        },
        None if app.smart.reading && draft.rules.iter().any(tagged) => "Reading genres and years from your files.".into(),
        None => String::new(),
    }));
    f.set_ready(!found.iter().any(|p| p.stops));
    for i in 0..app.smart.rows.row_count() {
        let wrong = found.iter().any(|p| p.rule == Some(i));
        if let Some(r) = app.smart.rows.row_data(i).filter(|r| r.wrong != wrong) {
            app.smart.rows.set_row_data(i, RuleRow { wrong, ..r });
        }
    }
    let turn = app.smart.turn.fetch_add(1, Ordering::Relaxed) + 1;
    if found.iter().any(|p| p.stops && (p.rule.is_some() || !draft.name.trim().is_empty())) {
        return;
    }
    let (draft, ask, turns) = (Smart { name: "x".into(), live: true, ..draft.clone() }, Asker::of(app), app.smart.turn.clone());
    app.prefs.away(move || {
        std::thread::sleep(SETTLE);
        if turns.load(Ordering::Relaxed) != turn {
            return Box::new(|_, _| {});
        }
        let data = ask.data.clone();
        let found = smart::fill(&draft, &ask.here()).map(|f| dressed(f, &data));
        Box::new(move |ui, app| {
            if app.smart.turn.load(Ordering::Relaxed) == turn {
                shown(ui, app, found);
            }
        })
    });
}
fn shown(ui: &AppWindow, app: &mut App, found: anyhow::Result<Filled>) {
    let f = ui.global::<Fills>();
    match found {
        Ok(filled) => {
            f.set_count(shared(&if filled.matched == 0 { "No song fits yet".to_owned() } else { filled.count() }));
            let image = app.covers.borrow_mut().get(first_cover(&filled).as_deref(), covers::TILE);
            f.set_has_cover(image.is_some());
            f.set_cover(image.unwrap_or_default());
            f.set_reasons(strings(&filled.why));
            app.smart.songs.set(filled.tracks);
        }
        Err(e) => {
            eprintln!("a playlist that fills itself: {e:#}");
            f.set_trouble(shared("The library could not be read just now."));
        }
    }
}
fn limit_words(songs: u32, minutes: u32) -> String {
    let time = |m: u32| if m % 60 == 0 { plural(m as usize / 60, "hour") } else { plural(m as usize, "minute") };
    match (songs, minutes) {
        (0, 0) => "No limit".into(),
        (n, 0) => format!("At most {}", plural(n as usize, "song")),
        (0, m) => format!("At most {}", time(m)),
        (n, m) => format!("At most {} and {}", plural(n as usize, "song"), time(m)),
    }
}

/// Genres and years are only in the files. They are read once, when a rule first asks.
fn read_tags(app: &mut App) {
    if app.smart.read || app.smart.reading {
        return;
    }
    app.smart.reading = true;
    let data = app.data.clone();
    app.prefs.away(move || {
        let read = smart::read_tags(&data, &|| false, &mut |_, _| {});
        let genres = smart::genres(&data).into_iter().map(|g| g.0).collect();
        Box::new(move |ui, app| {
            app.smart.reading = false;
            app.smart.read = read.is_ok();
            app.smart.genres = genres;
            if let Err(e) = read {
                eprintln!("genres and years were not read: {e:#}");
            }
            if ui.global::<Fills>().get_shown() && app.smart.draft.rules.iter().any(tagged) {
                changed(ui, app);
            }
        })
    });
}

// ------------------------------------------------------------------ what its boxes offer

fn name_op(op: Op) -> String {
    serde_json::to_value(op).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}
fn read_op(name: &str) -> Option<Op> {
    serde_json::from_value(name.into()).ok()
}
fn choice(text: &str, what: String, on: bool) -> MenuEntry {
    MenuEntry { accent: on, ..entry(if on { "check" } else { "none" }, text, &what) }
}
/// What a box of the window opens, as a menu.
fn offer(app: &App, what: &str, i: usize) -> Vec<MenuEntry> {
    let rule = app.smart.draft.rules.get(i);
    match (what, rule) {
        ("add", _) => smart::offers().into_iter().enumerate().map(|(n, o)| entry("none", o.name, &format!("add:{n}"))).collect(),
        ("field", Some(r)) => smart::offers().into_iter().enumerate().map(|(n, o)| choice(o.name, format!("field:{i}:{n}"), o.field == r.field)).collect(),
        ("op", Some(r)) => {
            let ops = smart::offers().into_iter().find(|o| o.field == r.field).map(|o| o.ops).unwrap_or_default();
            ops.into_iter().map(|(op, word)| choice(word, format!("op:{i}:{}", name_op(op)), op == r.op)).collect()
        }
        ("unit", Some(r)) => ["days", "weeks", "months", "years"].into_iter().map(|u| choice(&format!("{u} ago"), format!("unit:{i}:{u}"), r.unit == u || r.unit.is_empty() && u == "days")).collect(),
        ("value", Some(r)) => {
            let words: Vec<(String, String)> = match (r.op, r.field) {
                (Op::This, _) => ["week", "month", "year"].map(|w| (w.to_owned(), w.to_owned())).into(),
                (_, Field::Source) => ["Local", rillune_core::provider::MUSIC, rillune_core::source::soundcloud::SOURCE].map(|s| (source_name(s).to_owned(), s.to_owned())).into(),
                (_, Field::Format) => ["FLAC", "ALAC", "WAV", "AIFF", "APE", "MP3", "AAC", "OPUS", "VORBIS"].map(|w| (w.to_owned(), w.to_owned())).into(),
                (_, Field::Genre) => app.smart.genres.iter().map(|g| (g.clone(), g.clone())).collect(),
                _ => Vec::new(),
            };
            words.into_iter().map(|(name, value)| choice(&name, format!("value:{i}:{value}"), value.eq_ignore_ascii_case(&r.text))).collect()
        }
        ("order", _) => smart::ORDERS.iter().enumerate().map(|(n, (sort, down, name))| choice(name, format!("order:{n}"), (*sort, *down) == (app.smart.draft.sort, app.smart.draft.down))).collect(),
        ("limit", _) => LIMITS.iter().enumerate().map(|(n, (songs, minutes))| choice(&limit_words(*songs, *minutes), format!("limit:{n}"), (*songs, *minutes) == (app.smart.draft.songs, app.smart.draft.minutes))).collect(),
        _ => Vec::new(),
    }
}
/// What the button for something new offers.
fn new_menu() -> Vec<MenuEntry> {
    vec![entry("add", "New playlist", "new:plain"), entry("smart", "Playlist that fills itself", "new:smart")]
}
fn ready_menu() -> Vec<MenuEntry> {
    let mut out = vec![entry("back", "Back", "back"), entry("add", "With rules of my own", "new:own")];
    out.extend(smart::ready().iter().enumerate().map(|(i, s)| MenuEntry { line: i == 0, ..entry("smart", &s.name, &format!("new:{i}")) }));
    out
}

/// Something was picked in a menu of this module's.
pub(crate) fn picked(ui: &AppWindow, app: &mut App, what: &str) {
    let mut parts = what.splitn(3, ':');
    let (what, a, b) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let i: usize = a.parse().unwrap_or(usize::MAX);
    match (what, a) {
        // "back" is how a menu's own way back is called.
        ("back", _) => return menus::own(ui, app, "New", new_menu()),
        ("new", "smart") => return menus::own(ui, app, "Playlist that fills itself", ready_menu()),
        ("new", "plain") => {
            // Once what has the app now has let go of it.
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(1), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Nav>().invoke_new_playlist();
                }
            });
            return;
        }
        ("new", "own") => return begin(ui, app, Smart { rules: vec![Rule::yes(Field::Liked, true)], sort: Sort::Artist, ..Smart::default() }),
        ("new", _) => {
            if let Some(mut s) = smart::ready().into_iter().nth(i) {
                // A name that is taken already gets a number, as everywhere.
                let taken: Vec<String> = app.smart.kept.iter().map(|k| match k { Kept::Known(s) => s.name.clone(), Kept::Unknown { name, .. } => name.clone() }).collect();
                s.name = crate::import::free_name(&taken, &s.name);
                begin(ui, app, s);
            }
            return;
        }
        _ => {}
    }
    let offers = smart::offers();
    let draft = &mut app.smart.draft;
    let mut one = None;
    match what {
        "add" => {
            if let Some(o) = offers.get(i) {
                let r = fresh(o.field);
                app.smart.rows.push(row(&r));
                draft.rules.push(r);
                ui.global::<Fills>().set_added(ui.global::<Fills>().get_added() + 1);
            }
        }
        "order" => {
            if let Some(o) = smart::ORDERS.get(i) {
                (draft.sort, draft.down) = (o.0, o.1);
            }
        }
        "limit" => {
            if let Some(l) = LIMITS.get(i) {
                (draft.songs, draft.minutes) = *l;
            }
        }
        "field" => {
            if let (Some(r), Some(o)) = (draft.rules.get_mut(i), b.parse().ok().and_then(|n: usize| offers.get(n)))
                && r.field != o.field
            {
                // Words stay words: an artist typed becomes an album typed.
                let words = |f| takes(f) == "text" && !matches!(f, Field::Source | Field::Format);
                *r = if words(r.field) && words(o.field) { Rule { field: o.field, ..r.clone() } } else { fresh(o.field) };
                one = Some((i, r.clone()));
            }
        }
        "op" => {
            if let (Some(r), Some(op)) = (draft.rules.get_mut(i), read_op(b)) {
                *r = turned(r, op);
                one = Some((i, r.clone()));
            }
        }
        "unit" => {
            if let Some(r) = draft.rules.get_mut(i) {
                r.unit = b.into();
                one = Some((i, r.clone()));
            }
        }
        "value" => {
            if let Some(r) = draft.rules.get_mut(i) {
                r.text = b.into();
                one = Some((i, r.clone()));
            }
        }
        _ => return,
    }
    if let Some((i, r)) = one {
        app.smart.rows.set_row_data(i, row(&r));
    }
    if app.smart.draft.rules.iter().any(tagged) {
        read_tags(app);
    }
    changed(ui, app);
}

/// Keep what was made, and open it.
fn make(ui: &AppWindow, app: &mut App) {
    let f = ui.global::<Fills>();
    if f.get_saving() || !f.get_ready() {
        return;
    }
    f.set_saving(true);
    let (draft, ask) = (app.smart.draft.clone(), Asker::of(app));
    app.prefs.away(move || {
        let done = library(&ask.data).and_then(|store| {
            let kept = smart::put(&store, draft, &ask.here())?;
            Ok((kept.id, smart::kept(&store)?))
        });
        Box::new(move |ui, app| {
            let f = ui.global::<Fills>();
            f.set_saving(false);
            match done {
                Ok((id, kept)) => {
                    app.smart.kept = kept;
                    app.smart.open = app.smart.open.take().filter(|(i, _)| *i != id);
                    f.set_shown(false);
                    crate::load_sidebar(ui, app);
                    let view = View { page: Page::Collection, collection: Some(("smart".into(), id)) };
                    if app.view == view { crate::show(ui, app, view) } else { crate::go(ui, app, view) }
                }
                // The core says it in words for the listener: a name that is taken, a full list.
                Err(e) if e.is::<String>() || e.is::<&'static str>() => f.set_trouble(shared(&e.to_string())),
                Err(e) => f.set_trouble(shared(&crate::unsaved(e))),
            }
        })
    });
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let f = ui.global::<Fills>();
    macro_rules! on {
        ($set:ident, |$ui:ident, $app:ident $(, $arg:ident)*| $body:expr) => {
            let (a, weak) = (app.clone(), ui.as_weak());
            f.$set(move |$($arg),*| {
                let Some($ui) = weak.upgrade() else { return };
                let mut held = a.borrow_mut();
                let $app: &mut App = &mut held;
                $body
            });
        };
    }
    on!(on_new_menu, |ui, app| menus::own(&ui, app, "New", new_menu()));
    on!(on_offer, |ui, app, what, i| {
        let entries = offer(app, what.as_str(), i.max(0) as usize);
        if !entries.is_empty() {
            menus::own(&ui, app, "", entries);
        }
    });
    on!(on_typed, |ui, app, i, second, text| {
        let i = i.max(0) as usize;
        let Some(r) = app.smart.draft.rules.get_mut(i) else { return };
        let Some(mut shown) = app.smart.rows.row_data(i) else { return };
        if (if second { &shown.to } else { &shown.value }) == &text {
            return;
        }
        let n = |t: &str| t.trim().replace(',', ".").parse::<f64>().unwrap_or(f64::NAN);
        match (shown.kind.as_str(), second) {
            ("length", false) => r.number = read_length(&text),
            ("length", true) => r.to = read_length(&text),
            ("number" | "ago", false) => r.number = n(&text),
            ("number", true) => r.to = n(&text),
            _ => r.text = text.to_string(),
        }
        if second { shown.to = text } else { shown.value = text }
        app.smart.rows.set_row_data(i, shown);
        changed(&ui, app);
    });
    on!(on_flip, |ui, app, i| {
        let i = i.max(0) as usize;
        if let Some(r) = app.smart.draft.rules.get_mut(i) {
            *r = Rule::yes(r.field, r.text == "no");
            app.smart.rows.set_row_data(i, row(r));
            changed(&ui, app);
        }
    });
    on!(on_drop, |ui, app, i| {
        let i = i.max(0) as usize;
        if i < app.smart.draft.rules.len() {
            app.smart.draft.rules.remove(i);
            app.smart.rows.remove(i);
            changed(&ui, app);
        }
    });
    on!(on_every, |ui, app, all| {
        app.smart.draft.all = all;
        changed(&ui, app);
    });
    on!(on_named, |ui, app, name| {
        app.smart.draft.name = name.to_string();
        // Only what is said of it: its songs are the same under any name.
        let found = smart::problems(&app.smart.draft, true);
        let f = ui.global::<Fills>();
        f.set_ready(!found.iter().any(|p| p.stops));
        if found.is_empty() || app.smart.draft.name.trim().is_empty() {
            f.set_trouble(shared(found.iter().find(|p| p.stops).map_or("", |p| &p.text)));
        }
    });
    on!(on_make, |ui, app| make(&ui, app));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_read_as_it_is_written() {
        for (text, seconds) in [("8", 480.), (" 3.5 ", 210.), ("3,5", 210.), ("3:30", 210.), ("0:45", 45.)] {
            assert_eq!(read_length(text), seconds, "{text}");
        }
        for text in ["", "x", "3:75", "3:", "-"] {
            assert!(read_length(text).is_nan(), "{text}");
        }
        assert_eq!((length(480.), length(210.), length(45.)), ("8".into(), "3:30".into(), "0:45".into()));
    }

    #[test]
    fn every_field_begins_with_a_rule_that_only_wants_its_word() {
        for o in smart::offers() {
            for (op, _) in &o.ops {
                let r = turned(&fresh(o.field), *op);
                let s = Smart { name: "x".into(), rules: vec![r.clone()], ..Smart::default() };
                let stops: Vec<String> = smart::problems(&s, true).into_iter().filter(|p| p.stops).map(|p| p.text).collect();
                assert!(stops.is_empty() || (row(&r).kind == "text" && stops == ["Enter some text."]), "{:?} {op:?}: {stops:?}", o.field);
                assert_eq!(read_op(&name_op(*op)), Some(*op));
                // There and back to the first comparison is a rule again, too.
                let back = turned(&r, o.ops[0].0);
                let s = Smart { rules: vec![back], ..s };
                assert!(smart::problems(&s, true).iter().all(|p| !p.stops || p.text == "Enter some text."), "{:?} {op:?} and back", o.field);
            }
        }
    }

    #[test]
    fn a_limit_is_said_in_words() {
        assert_eq!(limit_words(50, 0), "At most 50 songs");
        assert_eq!(limit_words(0, 60), "At most 1 hour");
        assert_eq!(limit_words(0, 90), "At most 90 minutes");
        assert_eq!(limit_words(1, 30), "At most 1 song and 30 minutes");
        assert_eq!(limit_words(0, 0), "No limit");
    }
}
