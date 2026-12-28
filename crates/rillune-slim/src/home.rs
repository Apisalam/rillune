//! Home: what the listener was in, the playlists made for them today, their artists and
//! what is new by them, and a few shelves of the service. And the pages these lead to.

use crate::{App, AppWindow, artists, HomeShelf, Lists, Nav, Page, Tile, View, covers, go, group_cover, import::free_name, load_sidebar, named, plural, shared, show, tile, tiles};
use rillune_core::{
    audio::{Command, State},
    mixes::{self, Kept, Library, Listener, Mix, Online},
    model::Track,
    source::{self, Kind, Shelf, ytm},
    theme::contrast,
    work::Ticket,
};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

/// Something the listener was in, and how far they got.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Back {
    pub kind: String,
    pub key: String,
    pub title: String,
    /// The song they stopped at, which one of how many it was, and where in it.
    pub song: String,
    pub at: usize,
    pub of: usize,
    pub seconds: f64,
    pub long: f64,
}

pub(crate) struct Home {
    pub kept: Kept,
    making: bool,
    tried: Option<Instant>,
    /// The service's own shelves, and when they were asked for.
    shelves: Vec<Shelf>,
    asked: Option<Instant>,
    /// The listener's own TIDAL, when signed in, and when it was asked for.
    tidal: Vec<Shelf>,
    tidal_asked: Option<Instant>,
    /// What is played from: a list, and the songs in it.
    from: Option<(String, String, Vec<String>)>,
    /// Pages of the service that were opened lately.
    pages: Vec<(String, source::Page)>,
    /// A page whose play button was pressed before its songs were here: it plays when they come.
    play_when: Option<String>,
    failed: HashMap<String, String>,
    art: HashMap<(String, u32, u32), Image>,
    noted: i64,
}
impl Home {
    pub(crate) fn new(data: &std::path::Path) -> Self {
        Self { kept: Kept::load(data), making: false, tried: None, shelves: Vec::new(), asked: None, tidal: Vec::new(), tidal_asked: None, from: None, pages: Vec::new(), play_when: None, failed: HashMap::new(), art: HashMap::new(), noted: 0 }
    }
    pub(crate) fn page(&self, id: &str) -> Option<&source::Page> {
        self.pages.iter().find(|(i, _)| i == id).map(|(_, p)| p)
    }
    pub(crate) fn page_mut(&mut self, id: &str) -> Option<&mut source::Page> {
        self.pages.iter_mut().find(|(i, _)| i == id).map(|(_, p)| p)
    }
    /// Make them again as soon as may be.
    pub(crate) fn again(&mut self) {
        self.tried = None;
        crate::wake();
    }
    pub(crate) fn forget_art(&mut self) {
        self.art.clear();
    }
    /// Signed in to TIDAL or out of it: what Home kept of the last account is let go of, and the
    /// listener's TIDAL is asked for again at once, not an hour later.
    pub(crate) fn tidal_changed(&mut self) {
        self.tidal.clear();
        self.tidal_asked = None;
        self.pages.retain(|(id, _)| !id.starts_with("tidal:"));
        crate::wake();
    }
}

fn offset() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}
fn local() -> i64 {
    rillune_core::integrations::unix_now() + offset()
}

/// Now and then: today's playlists if they are still to be made, and the service's shelves.
pub(crate) fn step(app: &mut App) {
    let online = !app.settings.offline;
    let wait = app.home.tried.is_some_and(|t| t.elapsed() < Duration::from_secs(600));
    if !app.home.making && !wait && app.home.kept.due(local(), online) {
        (app.home.making, app.home.tried) = (true, Some(Instant::now()));
        let (kept, data, blocked, library) = (app.home.kept.clone(), app.data.clone(), app.settings.blocked_artists.clone(), app.store.path());
        app.prefs.away(move || {
            // Everything heard is read there too: thousands of songs, just after the start.
            let store = library.and_then(|path| rillune_core::store::Store::to_read(&path).ok());
            let listener = store.as_ref().map(|store| Listener::read(store, &data, &blocked, offset())).unwrap_or_default();
            let pool = store.and_then(|store| store.radio_pool(1500).ok()).unwrap_or_default();
            let mut made = if online { mixes::build(&listener, &kept, &Online) } else { mixes::build(&listener, &kept, &Library(pool.clone())) };
            // The services did not answer: the library does, and they are asked again later.
            if online && made.mixes.iter().all(|m| m.fresh == 0) && !listener.heard.is_empty() {
                made = mixes::build(&listener, &kept, &Library(pool));
            }
            Box::new(move |ui, app| {
                app.home.making = false;
                // What was refused while they were made stays refused.
                made.not_songs.clone_from(&app.home.kept.not_songs);
                made.not_artists.clone_from(&app.home.kept.not_artists);
                made.picked.clone_from(&app.home.kept.picked);
                made.followed.clone_from(&app.home.kept.followed);
                made.save(&data);
                app.home.kept = made;
                app.home.forget_art();
                if app.view.page == Page::Home {
                    load(ui, app);
                }
            })
        });
    }
    if online && rillune_core::source::tidal::signed_in() && app.home.tidal_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
        app.home.tidal_asked = Some(Instant::now());
        app.prefs.away(|| {
            let shelves = rillune_core::source::tidal::catalogue().yours(&rillune_core::store::data_dir()).unwrap_or_default();
            Box::new(move |ui, app| {
                // Signed out while it was asked: nothing of that account is shown.
                if !rillune_core::source::tidal::signed_in() {
                    return;
                }
                if shelves.is_empty() {
                    app.home.tidal_asked = Instant::now().checked_sub(Duration::from_secs(3600 - 600));
                }
                app.home.tidal = shelves;
                // What TIDAL gives is known now: the pill and the picker say it.
                crate::prefs::sources(ui, app);
                if app.view.page == Page::Home {
                    load(ui, app);
                }
            })
        });
    }
    if online && app.home.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(6 * 3600)) {
        app.home.asked = Some(Instant::now());
        app.prefs.away(|| {
            let shelves = ytm::home(&Ticket::detached()).unwrap_or_default();
            Box::new(move |ui, app| {
                if shelves.is_empty() {
                    // Asked again in ten minutes rather than in six hours.
                    app.home.asked = Instant::now().checked_sub(Duration::from_secs(6 * 3600 - 600));
                    return;
                }
                app.home.shelves = shelves.into_iter().filter(|s| s.cards.len() >= 4).take(4).collect();
                for s in &mut app.home.shelves {
                    s.cards.truncate(14);
                }
                if app.view.page == Page::Home {
                    load(ui, app);
                }
            })
        });
    }
}

/// Whether Home is the listener's TIDAL: TIDAL is chosen beside the search, and signed in.
/// TIDAL is never shown beside another service (TIDAL's design guidelines), so Home
/// is either TIDAL's or the other services', whichever is chosen.
pub(crate) fn of_tidal(app: &App) -> bool {
    app.searched() == rillune_core::source::tidal::SOURCE && rillune_core::source::tidal::signed_in()
}

/// The service's shelves as Home shows them: the listener's TIDAL, or the other service's.
fn service(app: &App) -> Vec<Shelf> {
    if of_tidal(app) { app.home.tidal.clone() } else { app.home.shelves.clone() }
}

/// The songs behind something that can be opened or played.
pub(crate) fn songs(app: &App, kind: &str, key: &str) -> Vec<Track> {
    match kind {
        "album" => app.store.group_songs("Album", key).unwrap_or_default(),
        "artist" => app.store.group_songs("Artist", key).unwrap_or_default(),
        "liked" => app.store.page("", "Liked", "Added (newest)", 0, 2000).unwrap_or_default(),
        "playlist" => app.store.playlist(key.parse().unwrap_or_default()).unwrap_or_default(),
        "mix" => app.home.kept.mix(key).map(|m| m.tracks.clone()).unwrap_or_default(),
        "remote" => app.home.pages.iter().find(|(id, _)| id == key).map(|(_, p)| p.tracks.clone()).unwrap_or_default(),
        _ => Vec::new(),
    }
}
pub(crate) fn title_of(app: &App, kind: &str, key: &str) -> String {
    match kind {
        "liked" => "Liked Songs".into(),
        "playlist" => app.store.playlists().unwrap_or_default().into_iter().find(|(i, _)| i.to_string() == key).map(|(_, n)| n).unwrap_or_default(),
        "mix" => app.home.kept.mix(key).map(|m| m.title.clone()).unwrap_or_default(),
        "smart" => app.smart.name(key).unwrap_or_default(),
        "remote" => app.home.pages.iter().find(|(id, _)| id == key).map(|(_, p)| p.title.clone()).unwrap_or_default(),
        _ => key.to_owned(),
    }
}

/// Plays a page of the service as soon as its songs are here: its play button was pressed
/// before it had been opened.
pub(crate) fn play_when_here(app: &mut App, key: &str) {
    app.home.play_when = Some(key.to_owned());
}

/// Play songs, and remember what they are played from.
pub(crate) fn start(app: &mut App, kind: &str, key: &str, tracks: Vec<Track>, at: usize) {
    app.home.from = (!kind.is_empty()).then(|| (kind.to_owned(), key.to_owned(), tracks.iter().map(|t| t.id.clone()).collect()));
    let _ = app.engine.send(Command::Choose(tracks, at));
}
/// The list that is open, if a play from it is one to come back to.
pub(crate) fn here(app: &App) -> (String, String) {
    match (&app.view.page, &app.view.collection) {
        (Page::Collection, Some((kind, key))) => (kind.clone(), key.clone()),
        (Page::Liked, _) => ("liked".into(), String::new()),
        _ => Default::default(),
    }
}

/// Whether what plays was begun from the list that is open.
pub(crate) fn from_here(app: &App) -> bool {
    let (kind, key) = here(app);
    app.home.from.as_ref().is_some_and(|(k, i, _)| *k == kind && *i == key)
}

/// Another song has come on: it is what the listener is in, or the list it is from is.
pub(crate) fn came(app: &mut App, track: &Track) {
    let from = app.home.from.as_ref().and_then(|(kind, key, ids)| ids.iter().position(|i| *i == track.id).map(|at| (kind.clone(), key.clone(), at, ids.len())));
    let new = match from {
        Some((kind, key, at, of)) => Back { title: title_of(app, &kind, &key), kind, key, song: track.id.clone(), at, of, ..Back::default() },
        None => {
            app.home.from = None;
            Back { kind: "song".into(), key: track.id.clone(), title: track.title.clone(), song: track.id.clone(), long: track.duration, ..Back::default() }
        }
    };
    let back = &mut app.slim.back_in;
    back.retain(|b| (&b.kind, &b.key) != (&new.kind, &new.key) && !(b.kind == "song" && b.key == new.song));
    back.insert(0, new);
    back.truncate(24);
}
/// How far the song is, every few seconds.
pub(crate) fn note(app: &mut App, st: &State) {
    let second = st.position as i64 / 5;
    if second == app.home.noted {
        return;
    }
    app.home.noted = second;
    if let (Some(b), Some(t)) = (app.slim.back_in.first_mut(), st.queue.current())
        && b.song == t.id
    {
        (b.seconds, b.long) = (f64::from(st.position), f64::from(st.duration));
    }
}

/// Go on where it was left: the song at its place, the list at its song.
fn resume(app: &mut App, b: &Back) {
    if b.kind == "song" {
        let Ok(Some(track)) = app.store.get(&b.key) else { return };
        let near_end = b.long > 0. && b.seconds > b.long - 20.;
        start(app, "", "", vec![track], 0);
        if b.seconds > 10. && !near_end {
            let _ = app.engine.send(Command::Seek(b.seconds as f32));
        }
        return;
    }
    if b.kind == "smart" {
        crate::smart::resume(app, &b.key, &b.song, b.seconds, b.long);
        return;
    }
    let tracks = songs(app, &b.kind, &b.key);
    if tracks.is_empty() {
        return;
    }
    let at = tracks.iter().position(|t| t.id == b.song).unwrap_or(0);
    start(app, &b.kind, &b.key, tracks, at);
    if b.seconds > 10. && b.long > 0. && b.seconds < b.long - 20. {
        let _ = app.engine.send(Command::Seek(b.seconds as f32));
    }
}

// ---------------------------------------------------------------------- pictures

/// A mix's picture: two covers of it as moons on the accent, dark enough below for its name.
fn paint(ground: u32, big: Option<image::RgbaImage>, small: Option<image::RgbaImage>, size: u32) -> Image {
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let s = size as f32;
    let [r, g, b] = [(ground >> 16) as u8, (ground >> 8) as u8, ground as u8].map(f32::from);
    // Where they are, how large, and the ring of ground round the nearer one.
    let moons = [(s * 0.84, s * 0.5, s * 0.34, &big, 0.), (s * 0.5, s * 0.14, s * 0.21, &small, s * 0.022)];
    for (i, px) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % size) as f32 + 0.5, (i as u32 / size) as f32 + 0.5);
        let mut c = [r, g, b];
        for (cx, cy, radius, picture, ring) in &moons {
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            let edge = |r: f32| (r - d + 0.5).clamp(0., 1.);
            if *ring > 0. {
                let a = edge(radius + ring);
                c = [r, g, b].iter().zip(c).map(|(g, c)| c + (g - c) * a).collect::<Vec<_>>().try_into().unwrap_or(c);
            }
            let a = edge(*radius);
            if a > 0.
                && let Some(p) = picture
            {
                let at = |v: f32, mid: f32| (((v - mid + radius) / (2. * radius)) * p.width() as f32).clamp(0., p.width() as f32 - 1.) as u32;
                let q = p.get_pixel(at(x, *cx), at(y, *cy)).0;
                for k in 0..3 {
                    c[k] += (f32::from(q[k]) - c[k]) * a;
                }
            }
        }
        // Towards its foot it is the ground again, so the name can be read.
        let foot = ((y / s - 0.46) / 0.3).clamp(0., 1.);
        let ground = [r, g, b];
        for k in 0..3 {
            c[k] += (ground[k] - c[k]) * foot * 0.94;
        }
        *px = Rgba8Pixel { r: c[0] as u8, g: c[1] as u8, b: c[2] as u8, a: 255 };
    }
    Image::from_rgba8(out)
}
fn square(path: &std::path::Path, size: u32) -> Option<image::RgbaImage> {
    let img = image::open(path).ok()?;
    let side = img.width().min(img.height()).max(1);
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    Some(img.resize_exact(size, size, image::imageops::FilterType::CatmullRom).to_rgba8())
}
/// What a mix looks like before its covers are here, for the gallery.
#[cfg(test)]
pub(crate) fn bare_art(key: &str, accent: u32, size: u32) -> Image {
    paint(ground(key, accent), None, None, size)
}
/// The ground of a mix's picture. A kind of music has a colour of its own, as light as the
/// theme's, so that the name on it is read as well.
fn ground(key: &str, accent: u32) -> u32 {
    let Some(kind) = key.strip_prefix("genre-") else { return accent };
    // The number it begins with is the one that keeps the kinds there are furthest apart.
    let hue = (kind.bytes().fold(47146u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619)) % 360) as f32 / 60.;
    let of = |light: f32| {
        let most = (1. - (2. * light - 1.).abs()) * 0.45;
        [0., 4., 2.].iter().fold(0u32, |all, turn| {
            let part = (((hue + turn) % 6. - 3.).abs() - 1.).clamp(0., 1.);
            all << 8 | ((light + most * (part - 0.5)).clamp(0., 1.) * 255.).round() as u32
        })
    };
    let wanted = contrast(accent, 0);
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..12 {
        let mid = (low + high) / 2.;
        if contrast(of(mid), 0) < wanted { low = mid } else { high = mid }
    }
    of((low + high) / 2.)
}
/// The picture of a mix, at a size.
pub(crate) fn mix_art(app: &mut App, key: &str, size: u32) -> Image {
    let p = crate::look::palette(&app.dressed(), crate::look::light(&app.settings, app.system_dark));
    let px = (size as f32 * app.covers.borrow().scale()).round() as u32;
    let id = (key.to_owned(), px, p.accent_container);
    if let Some(i) = app.home.art.get(&id) {
        return i.clone();
    }
    let tracks = app.home.kept.mix(key).map(|m| m.tracks.clone()).unwrap_or_default();
    let mut covers: Vec<PathBuf> = Vec::new();
    let mut by: Vec<String> = Vec::new();
    for t in tracks.iter().take(20) {
        if let Some(c) = app.cover_of(t).filter(|c| !covers.contains(c))
            && !by.contains(&t.artist)
        {
            covers.push(c);
            by.push(t.artist.clone());
        }
        if covers.len() == 2 {
            break;
        }
    }
    let image = paint(ground(key, p.accent_container), covers.first().and_then(|c| square(c, (px as f32 * 0.68) as u32)), covers.get(1).and_then(|c| square(c, (px as f32 * 0.42) as u32)), px);
    // Half a picture is drawn again when the other cover has come.
    if covers.len() == 2 {
        if app.home.art.len() > 40 {
            app.home.art.clear();
        }
        app.home.art.insert(id, image.clone());
    }
    image
}
/// A card of the service as a song, so that its picture is fetched as a cover is.
pub(crate) fn card_track(id: &str, thumbnail: &str) -> Track {
    Track { id: format!("card:{id}"), thumbnail: thumbnail.to_owned(), ..Track::default() }
}

// ---------------------------------------------------------------------- the page

fn mix_tile(app: &mut App, m: &Mix) -> Tile {
    let cover = mix_art(app, &m.key, covers::CARD);
    Tile { title: shared(&m.title), subtitle: shared(&m.note), has_cover: true, cover, kind: shared("mix"), key: shared(&m.key), ..Tile::default() }
}

fn back_tile(app: &mut App, b: &Back, now: &str) -> Option<Tile> {
    let (image, subtitle, share) = match b.kind.as_str() {
        "song" => {
            let t = app.store.get(&b.key).ok().flatten().filter(|t| !t.blocked)?;
            app.want_art([&t]);
            let image = app.covers.borrow_mut().of(&t, covers::TILE);
            let through = b.long > 0. && b.seconds > b.long - 20.;
            let share = if b.long > 0. && b.seconds > 10. && !through { b.seconds / b.long } else { 0. };
            (image, if t.artist.is_empty() { "Song".into() } else { t.artist.clone() }, share)
        }
        "liked" => (None, plural(b.of, "song"), 0.),
        kind => {
            let what = match kind {
                "album" => "Album",
                "artist" => "Artist",
                "mix" => "Made for you",
                "playlist" => "Playlist",
                "smart" => "Fills itself",
                _ => "From the service",
            };
            let image = match kind {
                "mix" => {
                    app.home.kept.mix(&b.key)?;
                    Some(mix_art(app, &b.key, covers::TILE))
                }
                "playlist" => {
                    let id = b.key.parse().ok()?;
                    app.store.kept_playlist(id).ok()?;
                    let cover = crate::playlist_cover(app, id);
                    app.covers.borrow_mut().get(cover.as_deref(), covers::TILE)
                }
                "album" | "artist" => {
                    let cover = group_cover(app, if kind == "album" { "Album" } else { "Artist" }, &b.key);
                    app.covers.borrow_mut().get(cover.as_deref(), covers::TILE)
                }
                _ => {
                    let song = app.store.get(&b.song).ok().flatten()?;
                    app.covers.borrow_mut().of(&song, covers::TILE)
                }
            };
            let share = if b.of > 1 { b.at as f64 / b.of as f64 } else { 0. };
            (image, if b.of > 1 && b.at > 0 { format!("{what}, song {} of {}", b.at + 1, b.of) } else { what.into() }, share)
        }
    };
    let title = if matches!(b.kind.as_str(), "playlist" | "smart") { title_of(app, &b.kind, &b.key) } else { b.title.clone() };
    if title.trim().is_empty() {
        return None;
    }
    Some(Tile {
        title: shared(&title),
        subtitle: shared(&subtitle),
        has_cover: image.is_some(),
        cover: image.unwrap_or_default(),
        kind: shared(&b.kind),
        key: shared(&b.key),
        current: b.song == now && !now.is_empty(),
        progress: share as f32,
        ..Tile::default()
    })
}

pub(crate) fn load(ui: &AppWindow, app: &mut App) {
    let filter = app.home_filter;
    let now = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
    // Before anything was remembered there is the history.
    if app.slim.back_in.is_empty() {
        app.slim.back_in = app.store.history().unwrap_or_default().into_iter().filter(|t| !t.blocked).take(8).map(|t| Back { kind: "song".into(), title: t.title.clone(), song: t.id.clone(), key: t.id, ..Back::default() }).collect();
    }
    let hidden = app.slim.home_hidden.clone();
    let wants = |key: &str| !hidden.iter().any(|h| h == key);
    let tidal = of_tidal(app);
    // Where you were: on TIDAL's Home only TIDAL, elsewhere nothing of TIDAL.
    let back: Vec<Tile> = if wants("jump") && filter != 2 {
        app.slim.back_in.clone().iter().filter(|b| b.key.starts_with("tidal:") == tidal).filter_map(|b| back_tile(app, b, &now)).take(8).collect()
    } else {
        Vec::new()
    };
    let mut shelves: Vec<HomeShelf> = Vec::new();
    let mut add = |key: &str, title: &str, note: &str, list: Vec<Tile>| {
        if !list.is_empty() {
            shelves.push(HomeShelf { key: shared(key), title: shared(title), note: shared(note), tiles: tiles(list), ..HomeShelf::default() });
        }
    };
    if rillune_core::dj::ON && wants("dj") && filter != 2 && !tidal {
        // Your DJ: sets out of the mixes and the history, with a few spoken lines between songs.
        let heard = app.store.listening(3000).unwrap_or_default();
        app.dj_sets = rillune_core::dj::sets(&app.home.kept, &heard, rillune_core::integrations::unix_now());
        let sets = app.dj_sets.clone();
        let list: Vec<Tile> = sets
            .iter()
            .map(|s| {
                let cover = mix_art(app, &s.key, covers::CARD);
                Tile { title: shared(&s.title), subtitle: shared(&s.note), has_cover: true, cover, kind: shared("dj"), key: shared(&s.key), ..Tile::default() }
            })
            .collect();
        add("dj", "Your DJ", "Spoken in this computer's own voice", list);
    }
    if wants("today") && !tidal {
        let mixes: Vec<Mix> = app.home.kept.shown(local()).into_iter().cloned().collect();
        for m in &mixes {
            let first: Vec<Track> = m.tracks.iter().take(6).cloned().collect();
            app.want_art(first.iter());
        }
        // One kind of music stands among the others, two and more have a shelf.
        let kind = |m: &Mix| m.key.starts_with("genre-");
        let apart = mixes.iter().filter(|m| kind(m)).count() > 1;
        let list: Vec<Tile> = mixes.iter().filter(|m| !apart || !kind(m)).map(|m| mix_tile(app, m)).collect();
        add("today", "Made for you today", "Renewed at 4:00", list);
        let list: Vec<Tile> = mixes.iter().filter(|m| apart && kind(m)).map(|m| mix_tile(app, m)).collect();
        add("genres", "By genre", "", list);
    }
    if filter != 2 {
        // New records: on TIDAL's Home those of the TIDAL artists followed, elsewhere the rest.
        if wants("out") {
            let out: Vec<_> = app.home.kept.out.iter().filter(|r| r.id.starts_with("tidal:") == tidal).cloned().collect();
            let list = out
                .iter()
                .take(14)
                .map(|r| {
                    let t = card_track(&r.id, &r.thumbnail);
                    app.want_art([&t]);
                    let by = if r.opened { r.artist.clone() } else { format!("New · {}", r.artist) };
                    tile(app, &r.title, &by, app.cover_of(&t).as_deref(), "remote", &r.id)
                })
                .collect();
            let followed = out.iter().any(|r| r.followed);
            add("out", if followed { "New from who you follow" } else { "New from your artists" }, "", list);
        }
        if wants("artists") && !tidal {
            let all = app.store.all_groups("Artist").unwrap_or_default();
            let list = most(&all, 14)
                .into_iter()
                .map(|(name, n)| {
                    let cover = group_cover(app, "Artist", name);
                    tile(app, name, &plural(*n, "song"), cover.as_deref(), "artist", name)
                })
                .collect();
            add("artists", "Your artists", "Show all", list);
        }
        if wants("service") {
            for (i, s) in service(app).iter().enumerate() {
                let list = s
                    .cards
                    .iter()
                    .enumerate()
                    .map(|(j, c)| {
                        let t = c.track.clone().filter(|t| !t.thumbnail.is_empty()).unwrap_or_else(|| card_track(&c.id, &c.thumbnail));
                        app.want_art([&t]);
                        let (kind, key) = if c.kind == Kind::Song { ("service", format!("{i}:{j}")) } else { ("remote", c.id.clone()) };
                        let mut x = tile(app, &c.title, &c.subtitle, app.cover_of(&t).as_deref(), kind, &key);
                        if let Some(t) = c.track.as_ref().filter(|_| c.kind == Kind::Song) {
                            artists::under(&mut x, t, &c.subtitle);
                        }
                        x
                    })
                    .collect();
                let key = if tidal { "tidal".into() } else { format!("service-{i}") };
                add(&key, &s.title, "", list);
            }
        }
    }
    // The listener's own TIDAL comes right after the mixes of the day.
    let mine: Vec<HomeShelf> = shelves.iter().filter(|s| s.key == "tidal").cloned().collect();
    shelves.retain(|s| s.key != "tidal");
    let at = shelves.iter().position(|s| s.key == "today").map_or(0, |p| p + 1);
    shelves.splice(at..at, mine);
    let lists = ui.global::<Lists>();
    lists.set_greeting(shared(crate::greeting()));
    let back_empty = back.is_empty();
    crate::renew(&lists.get_jump(), back, true, |m| lists.set_jump(m));
    shelve(&lists.get_shelves(), shelves, |m| lists.set_shelves(m));
    lists.set_offline(app.settings.offline);
    lists.set_home_empty(if tidal { back_empty && app.home.tidal.is_empty() } else { app.slim.back_in.is_empty() && app.home.kept.mixes.is_empty() && app.home.shelves.is_empty() });
    lists.set_home_making(app.home.making);
}

/// The `n` artists with the most songs, those of as many in the order they are listed. The names
/// are looked at only where there are enough songs: for thousands of artists it is the names
/// that take long.
fn most(all: &[(String, usize)], n: usize) -> Vec<&(String, usize)> {
    let mut best: Vec<&(String, usize)> = Vec::with_capacity(n + 1);
    for one in all {
        if best.len() == n && best.last().is_some_and(|last| last.1 >= one.1) || !named(&one.0) {
            continue;
        }
        best.insert(best.partition_point(|b| b.1 >= one.1), one);
        best.truncate(n);
    }
    best
}

/// The shelves that are shown already keep their cards but for those that are different: with
/// every song that starts Home is made again, and mostly one card of it is another.
pub(crate) fn shelve(shown: &ModelRc<HomeShelf>, list: Vec<HomeShelf>, set: impl FnOnce(ModelRc<HomeShelf>)) {
    let same = shown.row_count() == list.len() && shown.iter().zip(&list).all(|(a, b)| a.key == b.key && a.title == b.title && a.note == b.note);
    if !same || list.is_empty() {
        set(ModelRc::new(VecModel::from(list)));
        return;
    }
    for (i, (old, new)) in shown.iter().zip(list).enumerate() {
        crate::renew(&old.tiles, new.tiles.iter().collect(), true, |m| shown.set_row_data(i, HomeShelf { tiles: m, ..new.clone() }));
    }
}

/// The head of a mix's page, or of a page of the service.
pub(crate) fn open_page(ui: &AppWindow, app: &mut App, kind: &str, key: &str) -> bool {
    let lists = ui.global::<Lists>();
    if kind == "mix" {
        let Some(m) = app.home.kept.mix(key).cloned() else { return false };
        let size = app.sizes.head;
        let image = mix_art(app, key, size);
        app.head = None;
        lists.set_header_kind(shared("Made for you today"));
        lists.set_header_title(shared(&m.title));
        artists::head(ui, Default::default());
        lists.set_header_note(shared(&m.why));
        let fresh = if m.fresh > 0 && m.fresh < m.tracks.len() { format!(", {} new to you", m.fresh) } else { String::new() };
        lists.set_header_detail(shared(&format!("{}, {}{fresh}", plural(m.tracks.len(), "song"), crate::minutes(&m.tracks))));
        lists.set_header_quality(shared(""));
        lists.set_header_has_cover(true);
        lists.set_header_cover(image);
        app.want_art(m.tracks.iter());
        app.songs.set(m.tracks);
        return true;
    }
    if kind != "remote" {
        return false;
    }
    artists::head(ui, Default::default());
    lists.set_header_quality(shared(""));
    let Some((_, p)) = app.home.pages.iter().find(|(id, _)| id == key).cloned() else {
        let failed = if app.settings.offline { Some(String::new()) } else { app.home.failed.remove(key) };
        lists.set_page_loading(failed.is_none());
        lists.set_page_failed(shared(match &failed {
            Some(why) if why.is_empty() => "Offline",
            Some(why) => why,
            None => "",
        }));
        lists.set_header_kind(shared(""));
        lists.set_header_title(shared(if failed.is_some() { "That did not open" } else { "Opening" }));
        lists.set_header_detail(shared(""));
        lists.set_header_note(shared(""));
        lists.set_header_has_cover(false);
        lists.set_header_cover(Image::default());
        app.songs.set(Vec::new());
        if failed.is_none() {
            let id = key.to_owned();
            app.prefs.away(move || {
                let page = if id.starts_with("tidal:") {
                    rillune_core::source::tidal::catalogue().page(&rillune_core::store::data_dir(), &id)
                } else {
                    ytm::page(&id, &Ticket::detached())
                };
                Box::new(move |ui, app| {
                    match page {
                        Ok(mut p) => {
                            crate::pages::arrange(&mut p);
                            let songs = p.tracks.clone();
                            app.home.pages.push((id.clone(), p));
                            if app.home.pages.len() > 8 {
                                app.home.pages.remove(0);
                            }
                            if app.home.play_when.as_deref() == Some(id.as_str()) {
                                app.home.play_when = None;
                                if !songs.is_empty() {
                                    start(app, "remote", &id, songs, 0);
                                }
                            }
                        }
                        Err(e) => {
                            if app.home.play_when.as_deref() == Some(id.as_str()) {
                                app.home.play_when = None;
                            }
                            app.home.failed.insert(id.clone(), rillune_core::provider::explain(&e.to_string()));
                        }
                    }
                    if app.view.collection.as_ref().is_some_and(|(k, i)| k == "remote" && *i == id) {
                        let view = app.view.clone();
                        show(ui, app, view);
                        // Come back to further down, before there was anything to scroll.
                        let y = ui.global::<crate::Scrolled>().get_to();
                        if y != 0. {
                            crate::start_at(ui, y);
                        }
                    }
                })
            });
        }
        return true;
    };
    picture(ui, app, key, &p);
    let tidal = key.starts_with("tidal:");
    lists.set_header_kind(shared(match p.kind {
        _ if !tidal => p.kind.label(),
        _ if key == "tidal:favourites" || key == "tidal:collection" => "TIDAL",
        Kind::Album => "TIDAL album",
        Kind::Artist => "TIDAL artist",
        Kind::Song => "TIDAL song",
        _ => "TIDAL playlist",
    }));
    lists.set_header_title(shared(&p.title));
    let record = matches!(p.kind, Kind::Album | Kind::Single);
    artists::head(ui, if record { artists::of_record(&p.subtitle, &p.tracks) } else { Default::default() });
    lists.set_header_note(shared(if record { "" } else { &p.subtitle }));
    let year = p.detail.split(|c: char| !c.is_ascii_digit()).find(|w| w.len() == 4).map(|y| format!("{y}, ")).unwrap_or_default();
    let gone = if p.gone > 0 { format!(", {} not available here", p.gone) } else { String::new() };
    let length = format!("{}, {}{gone}", plural(p.tracks.len(), "song"), crate::minutes(&p.tracks));
    lists.set_header_detail(shared(&match p.kind {
        _ if p.tracks.is_empty() && p.gone > 0 => "None of its songs are available where you are.".into(),
        _ if p.tracks.is_empty() => p.detail.clone(),
        // How many listen to them, where the service says so: five songs are not all of them.
        Kind::Artist => p.detail.clone(),
        _ if record => format!("· {year}{length}"),
        _ => length,
    }));
    app.want_art(p.tracks.iter().take(40));
    app.songs.set(p.tracks);
    true
}
/// The picture at the head of a page of the service.
fn picture(ui: &AppWindow, app: &mut App, key: &str, p: &source::Page) {
    let t = card_track(key, &p.thumbnail);
    app.want_art([&t]);
    let cover = app.cover_of(&t).or_else(|| p.tracks.iter().find_map(|t| app.cover_of(t)));
    let size = app.sizes.head;
    let image = app.covers.borrow_mut().get(cover.as_deref(), size);
    app.head = cover;
    let lists = ui.global::<Lists>();
    lists.set_header_has_cover(image.is_some());
    lists.set_header_cover(image.unwrap_or_default());
}
/// The same, when pictures have come.
pub(crate) fn head(ui: &AppWindow, app: &mut App) {
    let Some((_, key)) = app.view.collection.clone() else { return };
    if let Some(p) = app.home.page(&key).cloned() {
        picture(ui, app, &key, &p);
    }
}

/// Open something of Home that is not of the library. True if it was.
pub(crate) fn open(ui: &AppWindow, app: &mut App, kind: &str, key: &str) -> bool {
    match kind {
        "mix" | "remote" => go(ui, app, View { page: Page::Collection, collection: Some((kind.to_owned(), key.to_owned())) }),
        "service" => {
            let at = key.split_once(':').and_then(|(i, j)| Some((i.parse::<usize>().ok()?, j.parse::<usize>().ok()?)));
            let shelves = service(app);
            let songs: Vec<Track> = at.and_then(|(i, _)| shelves.get(i)).map(|s| s.cards.iter().filter_map(|c| c.track.clone()).collect()).unwrap_or_default();
            let wanted = at.and_then(|(i, j)| shelves.get(i)?.cards.get(j)?.track.clone());
            if let Some(t) = wanted {
                let first = songs.iter().position(|x| x.id == t.id).unwrap_or(0);
                start(app, "", "", songs, first);
            }
        }
        _ => return false,
    }
    true
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let lists = ui.global::<Lists>();
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_resume(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let now = String::new();
        let shown: Vec<Back> = app.slim.back_in.clone().into_iter().filter(|b| back_tile(&mut app, b, &now).is_some()).take(8).collect();
        if let Some(b) = shown.get(i.max(0) as usize) {
            resume(&mut app, b);
        }
        let _ = ui;
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    lists.on_mix(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let (kind, key) = here(&app);
        let tracks = songs(&app, &kind, &key);
        match what.as_str() {
            "save" => {
                let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
                let title = title_of(&app, &kind, &key);
                let name = if kind == "mix" { format!("{title}, {}", chrono::Local::now().format("%-d %B")) } else { title };
                let name = free_name(&taken, &name);
                let said = match app.store.save_playlist(None, &name, &tracks) {
                    Ok(_) => format!("{name} is in your library. It stays as it is."),
                    Err(e) => e.to_string(),
                };
                ui.global::<Nav>().invoke_say(shared(&said));
                load_sidebar(&ui, &mut app);
            }
            "download" => crate::saving::sheet(&ui, &mut app, tracks),
            "refuse" => {
                app.home.kept.refuse_mix(&key);
                let data = app.data.clone();
                app.home.kept.save(&data);
                ui.global::<Nav>().invoke_say(shared("It is gone, and tomorrow's will be others."));
                show(&ui, &mut app, View { page: Page::Home, collection: None });
            }
            _ => {}
        }
    });
}

/// A song the listener does not want in what is made for them.
pub(crate) fn refuse(ui: &AppWindow, app: &mut App, track: &Track) {
    app.home.kept.refuse(track);
    let data = app.data.clone();
    app.home.kept.save(&data);
    ui.global::<Nav>().invoke_say(shared(&format!("{} will not be in your mixes.", track.title)));
    let view = app.view.clone();
    show(ui, app, view);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kinds of music are told apart by their colour, and the name on it is as easy to read as
    /// on any other mix.
    #[test]
    fn a_kind_of_music_has_a_colour_of_its_own() {
        for accent in [0x4A2B1D, 0xFFDBCB, 0x1F3A5F, 0xD6E4FF, 0x303030] {
            assert_eq!(ground("mix-1", accent), accent);
            let kinds = ["pop", "rock", "hip-hop", "electronic", "house", "indie", "r-and-b", "techno"];
            let all: Vec<u32> = kinds.iter().map(|k| ground(&format!("genre-{k}"), accent)).collect();
            for (i, a) in all.iter().enumerate() {
                assert!((contrast(*a, 0) / contrast(accent, 0) - 1.).abs() < 0.06, "{}: {a:06x} is lighter or darker than {accent:06x}", kinds[i]);
                assert!(!all[..i].contains(a), "{} has the colour of another", kinds[i]);
            }
        }
    }

    /// Home made again keeps the shelves and cards that are the same.
    #[test]
    fn a_shelf_that_is_shown_takes_only_what_is_new() {
        let shelf = |key: &str, cards: &[&str]| HomeShelf { key: key.into(), title: key.into(), tiles: tiles(cards.iter().map(|c| Tile { key: (*c).into(), title: (*c).into(), ..Tile::default() }).collect()), ..HomeShelf::default() };
        let shown = ModelRc::new(VecModel::from(vec![shelf("today", &["a", "b"]), shelf("artists", &["x"])]));
        let cards = shown.row_data(0).unwrap().tiles;
        shelve(&shown, vec![shelf("today", &["a", "c", "d"]), shelf("artists", &["x"])], |_| panic!("made anew"));
        assert_eq!(cards.iter().map(|t| t.title.to_string()).collect::<String>(), "acd", "the cards that are shown, not others in their place");
        let mut other = None;
        shelve(&shown, vec![shelf("artists", &["x"])], |m| other = Some(m));
        assert_eq!(other.unwrap().row_count(), 1, "another set of shelves is made anew");
        // One that had nothing gets its cards.
        let bare = ModelRc::new(VecModel::from(vec![shelf("today", &[])]));
        shelve(&bare, vec![shelf("today", &["a"])], |_| panic!("made anew"));
        assert_eq!(bare.row_data(0).unwrap().tiles.row_count(), 1);
    }

    #[test]
    fn the_artists_with_the_most_songs_come_first() {
        let all: Vec<(String, usize)> = [("Ada", 3), ("Unknown artist", 90), ("Bo", 7), ("Cy", 3), ("", 40), ("Di", 7), ("Ed", 1)].map(|(a, n)| (a.to_owned(), n)).into();
        let names = |n| most(&all, n).iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>().join(" ");
        assert_eq!(names(3), "Bo Di Ada");
        assert_eq!(names(20), "Bo Di Ada Cy Ed", "as a sort of them all would have it");
    }

    #[test]
    fn a_mix_has_a_picture_whatever_covers_there_are() {
        let red = image::RgbaImage::from_pixel(64, 64, image::Rgba([220, 20, 20, 255]));
        for (big, small) in [(None, None), (Some(red.clone()), None), (Some(red.clone()), Some(red))] {
            let has = big.is_some();
            let img = paint(0x282366, big, small, 100);
            let px = img.to_rgba8().unwrap();
            let at = |x: usize, y: usize| px.as_slice()[y * 100 + x];
            assert_eq!(px.as_slice().len(), 10_000);
            // Its foot is the accent, where the name stands; its moon is the cover.
            let foot = at(20, 92);
            assert!(foot.r < 70 && foot.b > 80, "{foot:?}");
            assert_eq!(at(80, 40).r > 150, has);
        }
    }
}
