//! Rillune's performance mode: the same player as the full app, drawn by Slint's
//! software renderer in the GPUI window's design.
//!
//! The UI lives in `ui/*.slint` and is compiled by `build.rs`. This file is the
//! controller: it reads the library and the engine, fills the globals the pages
//! read, and answers their callbacks. Work that can wait on the network (lyrics,
//! online search, cover downloads) runs on worker threads and is collected by the
//! one timer, whose pace follows what is on screen: twenty times a second while a
//! lyric line is being swept, four while playing, once a second while paused.

slint::include_modules!();

mod covers;
mod desk;
mod frame;
mod look;
mod shots;
mod songs;

use covers::Covers;
use rillune_core::{
    audio::{Command, Engine, State},
    integrations::discord::{self, Discord},
    lyrics::Lyrics,
    model::{Queue, Settings, Track},
    provider::{self, Tools},
    store::{self, Store},
    work::{Ticket, Worker},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use songs::{SongModel, clock};
use std::{
    cell::RefCell,
    collections::HashSet,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// What performance mode remembers of its own, beside the shared `Settings`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct SlimState {
    panel: bool,
    panel_tab: String,
    /// How wide the open sidebar was pulled, in pixels.
    drawer: f32,
}
impl Default for SlimState {
    fn default() -> Self {
        Self { panel: true, panel_tab: "lyrics".into(), drawer: 320. }
    }
}

/// One place in the window's history: a page, and the collection it showed.
#[derive(Clone, Debug, PartialEq)]
struct View {
    page: Page,
    collection: Option<(String, String)>,
}

/// Cards per page in the library's album, artist and playlist grids.
const GRID_PAGE: usize = 48;
/// Songs per page in the library's song list (Riff's `PAGE_ROWS`).
const SONG_PAGE: usize = rillune_core::theme::PAGE_ROWS;
/// How long the search field waits for typing to settle before asking online.
const SEARCH_SETTLE: Duration = Duration::from_millis(rillune_core::theme::SEARCH_SETTLE_MS);

struct App {
    engine: Engine,
    store: Store,
    settings: Settings,
    slim: SlimState,
    data: PathBuf,
    covers: Rc<RefCell<Covers>>,
    /// The song list of the open page.
    songs: Rc<SongModel>,
    jump_back: Rc<SongModel>,
    found_local: Rc<SongModel>,
    found_online: Rc<SongModel>,
    up_next: Rc<SongModel>,
    /// The tracks behind the Made for you shelf, in card order.
    mix: Vec<Track>,
    view: View,
    back: Vec<View>,
    forward: Vec<View>,
    library_offset: usize,
    lyrics: Lyrics,
    lyric_for: String,
    lyric_shown: Option<Option<usize>>,
    lyric_worker: Worker<(Track, String)>,
    lyric_results: mpsc::Receiver<(u64, (String, Lyrics, String))>,
    search_worker: Worker<(String, String)>,
    search_results: mpsc::Receiver<(u64, (String, Result<Vec<Track>, String>))>,
    search_pending: Option<(String, Instant)>,
    searching: bool,
    art_worker: Worker<Vec<Track>>,
    art_results: mpsc::Receiver<(u64, Vec<(String, PathBuf)>)>,
    /// Songs on screen whose cover has to be downloaded first, and the ones asked for.
    art_wanted: Vec<Track>,
    art_asked: HashSet<String>,
    art_busy: bool,
    /// Covers arrived for cards on the open page; it is refilled at the next tick.
    tiles_stale: bool,
    desk: desk::Desk,
    discord: Discord,
    discord_status: discord::Status,
    last_track: String,
    /// The song already counted as played, and this session's plays and skips, newest
    /// first, which autoplay leans on hardest.
    played: String,
    session: Vec<(Track, bool)>,
    /// The song autoplay was last asked about, and its answer on the way.
    radio_for: String,
    radio: Option<mpsc::Receiver<Vec<Track>>>,
    last_queue: Option<Arc<Queue>>,
    system_dark: bool,
    /// The colour of the cover on show, for the lyrics wash.
    cover_rgb: Option<u32>,
    unmuted: f32,
    /// Set by "Open Rillune" in Settings: hand the queue to the full player on exit.
    open_full: bool,
    /// Home's chips: 0 all, 1 music from the services, 2 lossless.
    home_filter: i32,
    /// A folder import running on its own thread, and what it found.
    imports: Option<mpsc::Receiver<Result<(usize, usize, usize), String>>>,
}

impl App {
    fn model(&self, list: &str) -> Rc<SongModel> {
        match list {
            "jump-back" => self.jump_back.clone(),
            "found-local" => self.found_local.clone(),
            "found-online" => self.found_online.clone(),
            "up-next" => self.up_next.clone(),
            _ => self.songs.clone(),
        }
    }

    fn every_model(&self) -> [&Rc<SongModel>; 5] {
        [&self.songs, &self.jump_back, &self.found_local, &self.found_online, &self.up_next]
    }

    fn tools(&self) -> Tools {
        Tools::discover(&self.settings.yt_dlp, &self.settings.ffmpeg).with_cookies(&self.settings.cookies)
    }

    fn save(&self) {
        let _ = self.store.save_state("settings", &self.settings);
        let _ = self.store.save_state("slim", &self.slim);
    }

    fn liked(&self, track: &Track) -> bool {
        self.store.get(&track.id).ok().flatten().map_or(track.liked, |t| t.liked)
    }

    /// Ask for the covers these songs are missing, if the service has a picture.
    fn want_art<'a>(&mut self, tracks: impl IntoIterator<Item = &'a Track>) {
        if self.settings.offline {
            return;
        }
        for t in tracks {
            if t.thumbnail.is_empty() || t.cover.as_ref().is_some_and(|c| c.is_file()) || !self.art_asked.insert(t.id.clone()) {
                continue;
            }
            self.art_wanted.push(t.clone());
        }
    }

    /// A queue remembers its songs as they were when it was made, often before their
    /// covers had arrived; the library has them by now.
    fn with_cover(&self, mut track: Track) -> Track {
        if !track.cover.as_ref().is_some_and(|c| c.is_file())
            && let Ok(Some(kept)) = self.store.get(&track.id)
            && kept.cover.as_ref().is_some_and(|c| c.is_file())
        {
            track.cover = kept.cover;
        }
        track
    }

    /// A song was played or skipped: the history keeps it, and so does this session.
    fn heard(&mut self, track: &Track, skipped: bool) {
        let _ = self.store.heard(track, skipped);
        if !skipped {
            let log = rillune_core::stats::log_path(&rillune_core::store::data_dir());
            rillune_core::stats::log_play(&log, &track.id, rillune_core::integrations::unix_now());
        }
        self.session.insert(0, (track.clone(), skipped));
        self.session.truncate(60);
    }

    /// The music keeps going past the end of the list, through the same engine as the
    /// other windows: asked once per song, when only a few are left.
    fn autoplay(&mut self, st: &State) {
        if let Some(rx) = &self.radio {
            match rx.try_recv() {
                Ok(list) => {
                    self.radio = None;
                    let have: HashSet<&str> = st.queue.tracks.iter().map(|t| t.id.as_str()).collect();
                    let add: Vec<Track> =
                        list.into_iter().filter(|t| !have.contains(t.id.as_str())).take(20).collect();
                    if !add.is_empty() {
                        let _ = self.store.ingest_all(&add);
                        let _ = self.engine.send(Command::Append(add));
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.radio = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some(track) = st.queue.current().cloned() else { return };
        if st.position >= 1. && self.played != track.id {
            self.played = track.id.clone();
            self.heard(&track, false);
            let picks = rillune_core::recommend::smart_picks(&st.queue, &self.store, &self.settings);
            if !picks.is_empty() {
                let _ = self.engine.send(Command::Suggest(picks));
            }
            self.tiles_stale = true;
        }
        let left = st.queue.tracks.len().saturating_sub(st.queue.current.unwrap_or(0) + 1);
        if !self.settings.autoplay
            || st.queue.repeat != 0
            || left > rillune_core::recommend::REFILL_AT
            || self.radio_for == track.id
            || self.radio.is_some()
        {
            return;
        }
        self.radio_for = track.id.clone();
        let listening = rillune_core::recommend::Listening::from_store(&self.store, &st.queue, &self.session, &self.settings);
        let pool = self.store.radio_pool(300).unwrap_or_default();
        let online = !self.settings.offline;
        let (tx, rx) = mpsc::channel();
        self.radio = Some(rx);
        std::thread::spawn(move || {
            let ticket = Ticket::detached();
            let _ = tx.send(rillune_core::recommend::autoplay(&listening, &pool, online, &ticket));
        });
    }

    /// Flip a song's heart in the library and in every list that shows it.
    fn toggle_like(&mut self, mut track: Track) -> bool {
        track.liked = !self.liked(&track);
        let _ = self.store.upsert(&track);
        let liked = track.liked;
        for model in self.every_model() {
            model.update(&track.id, |t| t.liked = liked);
        }
        liked
    }
}

fn shared(s: &str) -> SharedString {
    SharedString::from(s)
}

/// `1234567` as `1,234,567`.
pub(crate) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Whether a group has a name worth showing: what a service could not say is not one.
fn named(name: &str) -> bool {
    !matches!(name.trim().to_lowercase().as_str(), "" | "unknown" | "unknown album" | "unknown artist")
}

fn plural(n: usize, one: &str) -> String {
    format!("{} {one}{}", grouped(n), if n == 1 { "" } else { "s" })
}

/// Good morning, afternoon or evening, by the clock on this computer.
fn greeting() -> &'static str {
    use chrono::Timelike;
    match chrono::Local::now().hour() {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

/// Whether a song is stored without loss: FLAC, ALAC, WAV, AIFF, or a service's lossless tier.
fn lossless(t: &Track) -> bool {
    matches!(t.codec.to_ascii_lowercase().as_str(), "flac" | "alac" | "wav" | "aiff" | "aif" | "ape" | "wv")
        || t.quality.contains("LOSSLESS")
}

/// The badge beside a lossless song: `FLAC 24/96`, or just the codec when the file
/// does not say more.
fn quality_badge(t: &Track) -> String {
    if !lossless(t) {
        return String::new();
    }
    let codec = if t.codec.is_empty() { "Lossless".to_owned() } else { t.codec.to_ascii_uppercase() };
    match (t.bit_depth, t.sample_rate) {
        (0, _) | (_, 0) => codec,
        (bits, rate) => {
            let khz = f64::from(rate) / 1000.;
            let khz = if (khz - khz.round()).abs() < 0.05 { format!("{}", khz.round()) } else { format!("{khz:.1}") };
            format!("{codec} {bits}/{khz}")
        }
    }
}

fn minutes(tracks: &[Track]) -> String {
    let total: f64 = tracks.iter().map(|t| t.duration.max(0.)).sum();
    let m = (total / 60.).round() as u64;
    if m >= 60 { format!("{} hr {} min", m / 60, m % 60) } else { format!("{m} min") }
}

fn tile(app: &App, title: &str, subtitle: &str, cover: Option<&std::path::Path>, kind: &str, key: &str) -> Tile {
    let image = app.covers.borrow_mut().get(cover, covers::CARD);
    Tile {
        title: shared(title),
        subtitle: shared(subtitle),
        has_cover: image.is_some(),
        cover: image.unwrap_or_default(),
        kind: shared(kind),
        key: shared(key),
        current: false,
    }
}

fn tiles(list: Vec<Tile>) -> ModelRc<Tile> {
    ModelRc::new(VecModel::from(list))
}

/// The first cover among an artist's or a record's songs, and otherwise the first
/// song whose cover can be downloaded.
fn group_art(store: &Store, kind: &str, name: &str) -> (Option<PathBuf>, Option<Track>) {
    let songs = store.group_page(kind, name, "Title", 0, 24).unwrap_or_default();
    if let Some(cover) = songs.iter().find_map(|t| t.cover.clone().filter(|c| c.is_file())) {
        return (Some(cover), None);
    }
    (None, songs.into_iter().find(|t| !t.thumbnail.is_empty()))
}

fn group_cover(app: &mut App, kind: &str, name: &str) -> Option<PathBuf> {
    let (cover, fetch) = group_art(&app.store, kind, name);
    if let Some(t) = fetch {
        app.want_art([&t]);
    }
    cover
}

// ---------------------------------------------------------------------- pages

fn load_home(ui: &AppWindow, app: &mut App) {
    let history = app.store.history().unwrap_or_default();
    let filter = app.home_filter;
    let keep = |t: &Track| match filter {
        1 => t.source != "Local",
        2 => lossless(t),
        _ => true,
    };
    let mut seen = HashSet::new();
    let recent: Vec<Track> =
        history.iter().filter(|t| !t.blocked && keep(t) && seen.insert(t.id.clone())).take(8).cloned().collect();
    app.want_art(recent.iter());
    app.jump_back.set(recent);
    // Made for you: a mix from what the library leans towards, covers first so the
    // shelf reads as a shelf.
    let mut mix = app.store.radio_pool(if filter == 0 { 40 } else { 400 }).unwrap_or_default();
    mix.retain(|t| !t.blocked && keep(t) && !seen.contains(&t.id));
    mix.sort_by_key(|t| t.cover.as_ref().is_none_or(|c| !c.is_file()));
    mix.truncate(8);
    let wanted = mix.clone();
    app.want_art(wanted.iter());
    let made: Vec<Tile> =
        mix.iter().map(|t| tile(app, &t.title, &t.artist, t.cover.as_deref(), "song", &t.id)).collect();
    app.mix = mix;
    let mut artists = app.store.groups("Artist", 0, 500).unwrap_or_default();
    artists.retain(|(name, _)| named(name));
    artists.sort_by(|a, b| b.1.cmp(&a.1));
    let artist_tiles: Vec<Tile> = artists
        .iter()
        .take(16)
        .map(|(name, n)| {
            let cover = group_cover(app, "Artist", name);
            tile(app, name, &plural(*n, "song"), cover.as_deref(), "artist", name)
        })
        .collect();
    let mut albums = app.store.groups("Album", 0, 500).unwrap_or_default();
    albums.retain(|(name, n)| named(name) && *n > 1);
    albums.sort_by(|a, b| b.1.cmp(&a.1));
    let album_tiles: Vec<Tile> = albums
        .iter()
        .take(40)
        .filter_map(|(name, n)| {
            // A record with a cover, or one whose cover can still be fetched.
            let (cover, fetch) = group_art(&app.store, "Album", name);
            if cover.is_none() {
                app.want_art([&fetch?]);
            }
            Some(tile(app, name, &plural(*n, "song"), cover.as_deref(), "album", name))
        })
        .take(16)
        .collect();
    let lists = ui.global::<Lists>();
    lists.set_greeting(shared(greeting()));
    lists.set_greeting_note(shared(if history.is_empty() {
        "Find something you love. Your Home learns from what you play."
    } else {
        "Inspired by your listening"
    }));
    lists.set_made_for_you(tiles(made));
    lists.set_artists(tiles(artist_tiles));
    lists.set_albums(tiles(album_tiles));
}

/// Your Library: Liked Songs' count, the three songs heard last, and the playlists,
/// artists, albums or local songs the chips choose, each marked when it holds the
/// song playing now.
fn load_sidebar(ui: &AppWindow, app: &mut App) {
    let nav = ui.global::<Nav>();
    let current = app.engine.state().queue.current().cloned();
    let now_id = current.as_ref().map(|t| t.id.clone()).unwrap_or_default();
    nav.set_liked_count(shared(&plural(app.store.count_kind("", "Liked").unwrap_or(0), "song")));
    let history = app.store.history().unwrap_or_default();
    let mut seen = HashSet::new();
    let recent: Vec<Tile> = history
        .iter()
        .filter(|t| !t.blocked && seen.insert(t.id.clone()))
        .take(3)
        .map(|t| {
            let image = app.covers.borrow_mut().get(t.cover.as_deref(), covers::ROW);
            Tile {
                title: shared(&t.title),
                subtitle: shared(&t.artist),
                has_cover: image.is_some(),
                cover: image.unwrap_or_default(),
                kind: shared("song"),
                key: shared(&t.id),
                current: t.id == now_id,
            }
        })
        .collect();
    nav.set_recent(tiles(recent));
    let small = |app: &App, cover: Option<&std::path::Path>| app.covers.borrow_mut().get(cover, covers::ROW);
    let items: Vec<Tile> = match nav.get_library_filter().as_str() {
        "artists" | "albums" => {
            let (kind, column) = if nav.get_library_filter() == "artists" { ("Artist", "artist") } else { ("Album", "album") };
            let mut groups = app.store.groups(kind, 0, 500).unwrap_or_default();
            groups.retain(|(name, _)| named(name));
            groups.sort_by(|a, b| b.1.cmp(&a.1));
            groups
                .into_iter()
                .take(30)
                .map(|(name, n)| {
                    let cover = group_cover(app, kind, &name);
                    let image = small(app, cover.as_deref());
                    let holds = current.as_ref().is_some_and(|t| if column == "artist" { t.artist == name } else { t.album == name });
                    Tile {
                        title: shared(&name),
                        subtitle: shared(&if column == "artist" { "Artist".to_owned() } else { format!("Album · {}", plural(n, "song")) }),
                        has_cover: image.is_some(),
                        cover: image.unwrap_or_default(),
                        kind: shared(column),
                        key: shared(&name),
                        current: holds,
                    }
                })
                .collect()
        }
        "local" => app
            .store
            .page("", "Local", "Added (newest)", 0, 30)
            .unwrap_or_default()
            .into_iter()
            .map(|t| {
                let image = small(app, t.cover.as_deref());
                Tile {
                    title: shared(&t.title),
                    subtitle: shared(&format!("Local file · {}", if t.artist.is_empty() { "Unknown artist" } else { &t.artist })),
                    has_cover: image.is_some(),
                    cover: image.unwrap_or_default(),
                    kind: shared("local"),
                    key: shared(&t.id),
                    current: t.id == now_id,
                }
            })
            .collect(),
        _ => app
            .store
            .playlist_picks()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, name, count)| {
                let cover = app.store.playlist_page(id, 0, 8).unwrap_or_default().into_iter().find_map(|t| t.cover);
                let image = small(app, cover.as_deref());
                Tile {
                    title: shared(&name),
                    subtitle: shared(&format!("Playlist · {}", plural(count, "song"))),
                    has_cover: image.is_some(),
                    cover: image.unwrap_or_default(),
                    kind: shared("playlist"),
                    key: shared(&id.to_string()),
                    current: !now_id.is_empty() && app.store.playlist_holds(id, &now_id).unwrap_or(false),
                }
            })
            .collect(),
    };
    nav.set_items(tiles(items));
}

fn load_library(ui: &AppWindow, app: &mut App) {
    let lists = ui.global::<Lists>();
    let tab = lists.get_library_tab();
    let offset = app.library_offset;
    match tab {
        1 | 2 => {
            let kind = if tab == 1 { "Album" } else { "Artist" };
            let total = app.store.count_groups(kind).unwrap_or(0);
            let groups = app.store.groups(kind, offset, GRID_PAGE).unwrap_or_default();
            let grid: Vec<Tile> = groups
                .iter()
                .map(|(name, n)| {
                    let cover = group_cover(app, kind, name);
                    let title = if name.trim().is_empty() { "Unknown" } else { name.as_str() };
                    tile(app, title, &plural(*n, "song"), cover.as_deref(), &kind.to_lowercase(), name)
                })
                .collect();
            lists.set_grid(tiles(grid));
            lists.set_count_note(shared(&plural(total, if tab == 1 { "album" } else { "artist" })));
            lists.set_more_before(offset > 0);
            lists.set_more_after(offset + GRID_PAGE < total);
        }
        3 => {
            let picks = app.store.playlist_picks().unwrap_or_default();
            let grid: Vec<Tile> = picks
                .iter()
                .map(|(id, name, n)| {
                    let cover = app.store.playlist_page(*id, 0, 8).unwrap_or_default().into_iter().find_map(|t| t.cover);
                    tile(app, name, &plural(*n, "song"), cover.as_deref(), "playlist", &id.to_string())
                })
                .collect();
            lists.set_count_note(shared(&plural(picks.len(), "playlist")));
            lists.set_grid(tiles(grid));
            lists.set_more_before(false);
            lists.set_more_after(false);
        }
        _ => {
            let total = app.store.count_kind("", "").unwrap_or(0);
            let rows = app.store.page("", "", &app.settings.sort, offset, SONG_PAGE).unwrap_or_default();
            lists.set_count_note(shared(&if total > SONG_PAGE {
                format!("{}–{} of {}", offset + 1, offset + rows.len(), plural(total, "song"))
            } else {
                plural(total, "song")
            }));
            app.songs.set(rows);
            lists.set_more_before(offset > 0);
            lists.set_more_after(offset + SONG_PAGE < total);
            lists.set_sort(shared(rillune_core::theme::sort_label(&app.settings.sort, true)));
        }
    }
}

fn load_collection(ui: &AppWindow, app: &mut App, kind: &str, key: &str) {
    let lists = ui.global::<Lists>();
    let (label, title, songs) = match kind {
        "album" => ("Album", key.to_owned(), app.store.group_songs("Album", key).unwrap_or_default()),
        "artist" => ("Artist", key.to_owned(), app.store.group_songs("Artist", key).unwrap_or_default()),
        _ => {
            let id: i64 = key.parse().unwrap_or_default();
            let name = app
                .store
                .playlists()
                .unwrap_or_default()
                .into_iter()
                .find(|(i, _)| *i == id)
                .map_or_else(|| "Playlist".to_owned(), |(_, n)| n);
            ("Playlist", name, app.store.playlist(id).unwrap_or_default())
        }
    };
    let cover = songs.iter().find_map(|t| t.cover.clone().filter(|c| c.is_file()));
    app.want_art(songs.iter().take(40));
    let image = app.covers.borrow_mut().get(cover.as_deref(), covers::HEADER);
    let by = match kind {
        "album" => songs.iter().map(|t| t.artist.clone()).find(|a| !a.is_empty()),
        _ => None,
    }
    .unwrap_or_default();
    let tint = cover.as_deref().and_then(rillune_core::library::cover_colour);
    lists.set_header_tint(look::header_tint(&app.settings, app.system_dark, tint));
    let badge = if !songs.is_empty() && songs.iter().all(lossless) { quality_badge(&songs[0]) } else { String::new() };
    lists.set_header_quality(shared(&badge));
    lists.set_header_artist(shared(&by));
    lists.set_header_kind(shared(label));
    lists.set_header_title(shared(if title.trim().is_empty() { "Unknown" } else { &title }));
    let detail = format!("{}, {}", plural(songs.len(), "song"), minutes(&songs));
    lists.set_header_detail(shared(&if by.is_empty() { detail.clone() } else { format!("· {detail}") }));
    lists.set_header_subtitle(shared(&detail));
    lists.set_header_has_cover(image.is_some());
    lists.set_header_cover(image.unwrap_or_default());
    app.songs.set(songs);
}

/// Fill the page a view shows and remember it as the open one.
fn show(ui: &AppWindow, app: &mut App, view: View) {
    let lists = ui.global::<Lists>();
    let nav = ui.global::<Nav>();
    match view.page {
        Page::Home => load_home(ui, app),
        Page::Library => load_library(ui, app),
        Page::Liked => {
            let rows = app.store.page("", "Liked", "Added (newest)", 0, SONG_PAGE).unwrap_or_default();
            lists.set_count_note(shared(&format!("{} · {}", plural(rows.len(), "song"), minutes(&rows))));
            app.songs.set(rows);
        }
        Page::Recent => {
            let rows = app.store.history().unwrap_or_default();
            lists.set_count_note(shared(&plural(rows.len(), "song")));
            app.songs.set(rows);
        }
        Page::Stats => {
            let report = rillune_core::stats::report(&rillune_core::store::data_dir(), "6 months", rillune_core::integrations::unix_now());
            let listened = (report.seconds / 60.).round() as usize;
            lists.set_count_note(shared(&format!(
                "{}, {} by {} in the last six months",
                plural(report.plays as usize, "play"),
                plural(listened, "minute"),
                plural(report.distinct_artists, "artist"),
            )));
            let rows: Vec<Track> = report
                .songs
                .into_iter()
                .map(|(mut t, n)| {
                    t.plays = n;
                    t
                })
                .collect();
            app.want_art(rows.iter().take(40));
            app.songs.set(rows);
        }
        Page::Collection => {
            if let Some((kind, key)) = &view.collection {
                load_collection(ui, app, kind, key);
            }
        }
        _ => {}
    }
    nav.set_selected_playlist(shared(&match (&view.page, &view.collection) {
        (Page::Liked, _) => "liked:liked".to_owned(),
        (Page::Collection, Some((kind, key))) => format!("{kind}:{key}"),
        _ => String::new(),
    }));
    let current = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
    for model in app.every_model() {
        model.set_playing(&current);
    }
    nav.set_page(view.page);
    app.view = view;
    let full = match app.engine.state().queue.current().cloned() {
        Some(track) if app.view.page == Page::Lyrics => {
            let cover = app.with_cover(track).cover;
            app.covers.borrow_mut().get(cover.as_deref(), covers::FULL)
        }
        _ => None,
    };
    ui.global::<Player>().set_art_full(full.unwrap_or_default());
    nav.set_can_back(!app.back.is_empty());
    nav.set_can_forward(!app.forward.is_empty());
}

fn go(ui: &AppWindow, app: &mut App, view: View) {
    if view == app.view && view.page != Page::Library {
        return;
    }
    let previous = app.view.clone();
    if previous != view {
        app.back.push(previous);
        if app.back.len() > 50 {
            app.back.remove(0);
        }
        app.forward.clear();
    }
    show(ui, app, view);
}

// ------------------------------------------------------------------ playback

fn now_playing(ui: &AppWindow, app: &mut App, st: &State) {
    let player = ui.global::<Player>();
    let Some(track) = st.queue.current().cloned() else {
        player.set_has_track(false);
        player.set_title(shared("Nothing playing"));
        player.set_artist(shared("Pick a song to start"));
        player.set_has_cover(false);
        return;
    };
    let track = app.with_cover(track);
    app.want_art([&track]);
    let (small, large) = {
        let cover = track.cover.as_deref();
        let mut held = app.covers.borrow_mut();
        // The lyrics page's picture is only decoded while that page is open.
        let full = if app.view.page == Page::Lyrics { held.get(cover, covers::FULL) } else { None };
        player.set_art_full(full.unwrap_or_default());
        (held.get(cover, covers::TILE), held.get(cover, covers::PANEL))
    };
    player.set_has_track(true);
    player.set_title(shared(&track.title));
    player.set_artist(shared(&track.artist));
    player.set_has_cover(small.is_some());
    player.set_cover(small.unwrap_or_default());
    player.set_art(large.unwrap_or_default());
    player.set_liked(app.liked(&track));
    app.cover_rgb = track.cover.as_deref().and_then(rillune_core::library::cover_colour);
    player.set_tint(look::cover_tint(&app.settings, app.system_dark, app.cover_rgb));
    player.set_tint_deep(look::deep_tint(&app.settings, app.cover_rgb));
    player.set_album(shared(&track.album));
    player.set_quality(shared(&quality_badge(&track)));
    player.set_technical(shared(&rillune_core::theme::technical(
        &track.codec,
        track.bitrate,
        track.sample_rate,
        track.bit_depth,
    )));
    for model in app.every_model() {
        model.set_playing(&track.id);
    }
    load_sidebar(ui, app);
    if app.lyric_for != track.id {
        app.lyric_for = track.id.clone();
        app.lyrics = Lyrics::default();
        app.lyric_shown = None;
        player.set_lines(ModelRc::default());
        player.set_card_now(SharedString::default());
        player.set_card_next(SharedString::default());
        player.set_lyrics_note(shared("Looking for lyrics…"));
        app.lyric_worker.submit((track, app.settings.lyrics_source.clone()));
    }
}

fn queue_changed(ui: &AppWindow, app: &mut App, st: &State) {
    let start = st.queue.current.map_or(0, |i| i + 1);
    let next: Vec<Track> =
        st.queue.tracks.iter().skip(start).take(200).enumerate().map(|(i, t)| if i < 24 { app.with_cover(t.clone()) } else { t.clone() }).collect();
    app.want_art(next.iter().take(8));
    app.up_next.set(next);
    let player = ui.global::<Player>();
    player.set_shuffle(i32::from(st.queue.shuffle) + i32::from(st.queue.shuffle && st.queue.smart));
    player.set_repeat(i32::from(st.queue.repeat));
}

fn show_lines(ui: &AppWindow, app: &App, active: Option<usize>) {
    let first = active.unwrap_or(0).saturating_sub(2);
    let lines: Vec<Line> = app
        .lyrics
        .lines
        .iter()
        .enumerate()
        .skip(first)
        .take(12)
        .map(|(i, (_, text))| Line {
            text: shared(text.trim()),
            index: i as i32,
            state: match active {
                Some(a) if i == a => 2,
                Some(a) if i < a => 1,
                _ => 0,
            },
        })
        .collect();
    let player = ui.global::<Player>();
    player.set_lines(ModelRc::new(VecModel::from(lines)));
    // The panel's card: the line being sung and the next one; before the first
    // line, only what is coming.
    let text = |i: usize| app.lyrics.lines.get(i).map(|(_, t)| t.trim().to_owned()).unwrap_or_default();
    let (now, next) = match active {
        Some(a) => (text(a), text(a + 1)),
        None => (String::new(), text(0)),
    };
    player.set_card_now(shared(&now));
    player.set_card_next(shared(&next));
}

/// The clock, the sweep, and everything the workers have finished. Returns whether
/// the lyric sweep is on screen and moving, which sets the timer's pace.
fn tick(ui: &AppWindow, app: &mut App) -> bool {
    let st = app.engine.state();
    let player = ui.global::<Player>();
    // Discord gets the song and the clock; it only talks when something changed.
    let song = st.queue.current().map(|t| {
        let mut song = rillune_core::integrations::NowPlaying::from_track(t, f64::from(st.position), st.playing);
        if st.duration > 0. {
            song.duration = f64::from(st.duration);
        }
        song
    });
    app.discord.update(song.as_ref());
    desk::step(ui, app, &st, song.as_ref());
    let status = app.discord.status();
    if status != app.discord_status {
        app.discord_status = status;
        ui.global::<Prefs>().set_discord_status(shared(&discord_note(app)));
    }
    if player.get_playing() != st.playing {
        player.set_playing(st.playing);
    }
    player.set_elapsed(shared(&clock(f64::from(st.position))));
    player.set_total(shared(&clock(f64::from(st.duration))));
    player.set_progress(if st.duration > 0. { (st.position / st.duration).clamp(0., 1.) } else { 0. });
    if !app.last_queue.as_ref().is_some_and(|q| Arc::ptr_eq(q, &st.queue)) {
        app.last_queue = Some(st.queue.clone());
        queue_changed(ui, app, &st);
    }
    let id = st.queue.current().map(|t| t.id.clone()).unwrap_or_default();
    if id != app.last_track {
        app.last_track = id;
        now_playing(ui, app, &st);
    }
    // A window moved to a screen of another density decodes its covers again.
    let rescaled = app.covers.borrow_mut().set_scale(ui.window().scale_factor());
    if rescaled {
        for model in app.every_model() {
            model.refresh();
        }
        app.last_track.clear();
        app.tiles_stale = true;
    }
    app.autoplay(&st);
    collect_workers(ui, app);
    if let Some((query, since)) = &app.search_pending
        && since.elapsed() >= SEARCH_SETTLE
    {
        let query = query.clone();
        app.search_pending = None;
        if app.settings.offline {
            ui.global::<Lists>().set_search_note(shared("Offline: only your library is searched."));
        } else {
            app.searching = true;
            ui.global::<Lists>().set_searching(true);
            app.search_worker.submit((query, app.settings.music_source.clone()));
        }
    }
    // The lyric line being sung.
    let now = f64::from(st.position) + app.settings.offset_for(st.queue.current().map_or("", |t| t.id.as_str()));
    let active = app.lyrics.active(now);
    if app.lyric_shown != Some(active) {
        app.lyric_shown = Some(active);
        show_lines(ui, app, active);
    }
    let sweep = active
        .and_then(|a| {
            let start = app.lyrics.lines[a].0;
            let end = app.lyrics.lines.get(a + 1).map_or(start + 4., |l| l.0).min(start + 6.);
            (end > start).then(|| ((now - start) / (end - start)).clamp(0., 1.) as f32)
        })
        .unwrap_or(0.);
    if (player.get_sweep() - sweep).abs() > 0.001 {
        player.set_sweep(sweep);
    }
    let nav = ui.global::<Nav>();
    let lyrics_visible = nav.get_page() == Page::Lyrics || (nav.get_panel_shown() && app.slim.panel && ui.get_roomy());
    st.playing && active.is_some() && lyrics_visible
}

fn collect_workers(ui: &AppWindow, app: &mut App) {
    let player = ui.global::<Player>();
    while let Ok((_, (id, lyrics, note))) = app.lyric_results.try_recv() {
        if id != app.lyric_for {
            continue;
        }
        app.lyrics = lyrics;
        app.lyric_shown = None;
        player.set_lyrics_note(shared(&note));
        if app.lyrics.lines.is_empty() {
            player.set_lines(ModelRc::default());
        }
    }
    while let Ok((_, (query, found))) = app.search_results.try_recv() {
        let lists = ui.global::<Lists>();
        if query != lists.get_query().as_str() {
            continue;
        }
        app.searching = false;
        lists.set_searching(false);
        match found {
            Ok(tracks) => {
                lists.set_search_note(shared(if tracks.is_empty() { "Nothing found there." } else { "" }));
                app.found_online.set(tracks);
                app.found_online.set_playing(&app.last_track);
                let shown = app.found_online.tracks();
                app.want_art(shown.iter().take(16));
            }
            Err(e) => {
                app.found_online.set(Vec::new());
                lists.set_search_note(shared(&provider::explain(&e)));
            }
        }
    }
    if let Some(rx) = &app.imports
        && let Ok(result) = rx.try_recv()
    {
        app.imports = None;
        let note = match result {
            Ok((added, _, _)) => format!("Added {}.", plural(added, "song")),
            Err(e) => format!("The import stopped: {e}"),
        };
        ui.global::<Prefs>().set_library_note(shared(&note));
        app.tiles_stale = true;
        if app.view.page == Page::Library {
            load_library(ui, app);
        }
    }
    while let Ok((_, arrived)) = app.art_results.try_recv() {
        app.art_busy = false;
        for (id, path) in arrived {
            app.covers.borrow_mut().arrived(&path);
            for model in app.every_model() {
                model.update(&id, |t| t.cover = Some(path.clone()));
            }
            for t in app.mix.iter_mut().filter(|t| t.id == id) {
                t.cover = Some(path.clone());
            }
            // Kept in the library, as the full player does, so it is fetched once.
            if let Ok(Some(mut t)) = app.store.get(&id) {
                t.cover = Some(path.clone());
                let _ = app.store.upsert(&t);
            }
            if id == app.last_track {
                app.last_track.clear();
            }
            app.tiles_stale = true;
        }
    }
    if !app.art_busy && !app.art_wanted.is_empty() {
        let batch: Vec<Track> = app.art_wanted.drain(..app.art_wanted.len().min(24)).collect();
        app.art_busy = true;
        app.art_worker.submit(batch);
    }
    if app.tiles_stale && !app.art_busy {
        app.tiles_stale = false;
        match app.view.page {
            Page::Home => load_home(ui, app),
            Page::Library if ui.global::<Lists>().get_library_tab() != 0 => load_library(ui, app),
            _ => {}
        }
        load_sidebar(ui, app);
    }
}

fn discord_note(app: &App) -> String {
    match &app.discord_status {
        _ if !app.settings.discord_presence => "Off.".into(),
        _ if !discord::valid_id(&app.settings.discord_app_id) => "Needs your application ID below.".into(),
        discord::Status::Off | discord::Status::Waiting => "Waiting for Discord to open.".into(),
        discord::Status::Connected => "Connected: Discord shows what plays.".into(),
        discord::Status::Refused(why) => format!("Discord turned the ID down: {why}"),
    }
}

fn configure_discord(app: &mut App) {
    app.discord.configure(discord::Config {
        enabled: app.settings.discord_presence,
        app_id: app.settings.discord_app_id.clone(),
        show_artist: app.settings.discord_show_artist,
    });
}

// ------------------------------------------------------------------ settings

fn fill_prefs(ui: &AppWindow, app: &App) {
    let prefs = ui.global::<Prefs>();
    let s = &app.settings;
    prefs.set_color_mode(shared(match s.color_mode.as_str() {
        "Light" | "System" => s.color_mode.as_str(),
        _ => "Dark",
    }));
    prefs.set_accent(shared(&look::accent_key(rillune_core::theme::accent(&s.accent))));
    let swatches: Vec<Swatch> = look::swatches()
        .into_iter()
        .map(|(name, rgb)| Swatch { label: shared(name), value: shared(&look::accent_key(rgb)), swatch: look::color(rgb) })
        .collect();
    prefs.set_accents(ModelRc::new(VecModel::from(swatches)));
    prefs.set_corner_style(shared(match s.corner_style.as_str() {
        "Sharp" | "Round" => s.corner_style.as_str(),
        _ => "Soft",
    }));
    prefs.set_density(shared(match s.density.as_str() {
        "Compact" | "Spacious" => s.density.as_str(),
        _ => "Comfortable",
    }));
    prefs.set_reduced_motion(s.reduced_motion);
    prefs.set_panel(app.slim.panel);
    prefs.set_discord(s.discord_presence);
    prefs.set_discord_app_id(shared(&s.discord_app_id));
    prefs.set_discord_show_artist(s.discord_show_artist);
    prefs.set_discord_status(shared(&discord_note(app)));
    prefs.set_music_source(shared(&s.music_source));
    let sources: Vec<Choice> = [provider::MUSIC, rillune_core::source::archive::SOURCE, "SoundCloud"]
        .iter()
        .map(|s| Choice { label: shared(if *s == provider::MUSIC { "YouTube Music" } else { s }), value: shared(s) })
        .collect();
    prefs.set_sources(ModelRc::new(VecModel::from(sources)));
    prefs.set_offline(s.offline);
    prefs.set_lyrics_source(shared(&s.lyrics_source));
    let lyric_sources: Vec<Choice> = rillune_core::lyrics::SOURCES
        .iter()
        .take(4)
        .map(|(label, value)| Choice { label: shared(label), value: shared(value) })
        .collect();
    prefs.set_lyrics_sources(ModelRc::new(VecModel::from(lyric_sources)));
    prefs.set_autoplay(s.autoplay);
    prefs.set_normalize(s.normalize);
    prefs.set_custom_background(shared(&s.custom_background));
    prefs.set_custom_surface(shared(&s.custom_surface));
    prefs.set_custom_text(shared(&s.custom_text));
    desk::note(ui, app);
    prefs.set_version(shared(env!("CARGO_PKG_VERSION")));
    let tools = app.tools();
    prefs.set_tools_note(shared(if tools.available() {
        "yt-dlp and ffmpeg are ready for streaming and downloads."
    } else {
        "yt-dlp or ffmpeg is missing. Open the full player once and it fetches them."
    }));
    prefs.set_library_note(shared(&format!(
        "{} in {}",
        plural(app.store.count().unwrap_or(0), "song"),
        app.data.display()
    )));
    ui.global::<Lists>().set_source(shared(if s.music_source == provider::MUSIC { "YouTube Music" } else { &s.music_source }));
}

fn set_pref(ui: &AppWindow, app: &mut App, key: &str, value: &str) {
    let on = value == "true";
    let s = &mut app.settings;
    let mut restyle = false;
    let mut engine = false;
    match key {
        "color_mode" => {
            s.color_mode = value.into();
            restyle = true;
        }
        "accent" => {
            s.accent = value.into();
            restyle = true;
        }
        "corner_style" => {
            s.corner_style = value.into();
            restyle = true;
        }
        "density" => {
            s.density = value.into();
            restyle = true;
        }
        "custom_background" | "custom_surface" | "custom_text" => {
            let v = value.trim();
            let v = if v.is_empty() || rillune_core::theme::hex(v).is_some() {
                v.to_owned()
            } else if rillune_core::theme::hex(&format!("#{v}")).is_some() {
                format!("#{v}")
            } else {
                return fill_prefs(ui, app);
            };
            match key {
                "custom_background" => s.custom_background = v,
                "custom_surface" => s.custom_surface = v,
                _ => s.custom_text = v,
            }
            restyle = true;
        }
        "reduced_motion" => {
            s.reduced_motion = on;
            restyle = true;
        }
        "panel" => {
            app.slim.panel = on;
            ui.global::<Nav>().set_panel_shown(on);
        }
        "autoplay" => {
            s.autoplay = on;
            engine = true;
        }
        "normalize" => {
            s.normalize = on;
            engine = true;
        }
        "music_source" => s.music_source = value.into(),
        "offline" => {
            s.offline = on;
            engine = true;
        }
        "lyrics_source" => {
            s.lyrics_source = value.into();
            app.lyric_for.clear();
            app.last_track.clear();
        }
        "discord" | "discord_app_id" | "discord_show_artist" => {
            match key {
                "discord" => s.discord_presence = on,
                "discord_app_id" => s.discord_app_id = value.trim().into(),
                _ => s.discord_show_artist = on,
            }
            configure_discord(app);
        }
        "global_shortcuts" => {
            s.global_shortcuts = on;
            desk::apply_hotkeys(app);
        }
        "keep_in_tray" => s.keep_in_tray = on,
        "lastfm_scrobble" => s.lastfm_scrobble = on,
        "lastfm_key" | "lastfm_secret" => {
            *(if key == "lastfm_key" { &mut s.lastfm_key } else { &mut s.lastfm_secret }) = value.trim().into();
            desk::account(app);
        }
        "lastfm_connect" => return desk::lastfm_press(ui, app),
        "open_full" => {
            app.open_full = true;
            let _ = slint::quit_event_loop();
        }
        _ => return,
    }
    if restyle {
        look::apply(ui, &app.settings, app.system_dark);
        ui.global::<Player>().set_tint(look::cover_tint(&app.settings, app.system_dark, app.cover_rgb));
    }
    if engine {
        let _ = app.engine.send(Command::Settings(app.settings.clone()));
    }
    app.save();
    fill_prefs(ui, app);
}

// ---------------------------------------------------------------- workers

fn lyric_job(data: PathBuf) -> impl Fn((Track, String), &Ticket) -> (String, Lyrics, String) + Send + 'static {
    move |(track, source), ticket| {
        let found = rillune_core::lyrics::fetch(&track, &data.join("lyrics"), &source, ticket);
        match found {
            Ok(mut lyrics) if !lyrics.lines.is_empty() => {
                lyrics.estimate_words(track.duration);
                (track.id, lyrics, String::new())
            }
            Ok(_) => (track.id, Lyrics::default(), "Lyrics are not available for this song.".into()),
            Err(e) => (track.id, Lyrics::default(), format!("No lyrics found. {e}")),
        }
    }
}

// ---------------------------------------------------------------- wiring

/// How performance mode ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Closed,
    /// "Open Rillune" was chosen in Settings; the full player has been started.
    FullPlayer,
}

/// Run performance mode until its window closes.
pub fn run() -> anyhow::Result<()> {
    if run_until_exit()? == Exit::FullPlayer {
        // The full player takes over where this window left off. `--resume` makes it
        // wait for this process's single-instance lock to go.
        let exe = std::env::current_exe()?;
        std::process::Command::new(exe).arg("--resume").spawn()?;
    }
    Ok(())
}

fn run_until_exit() -> anyhow::Result<Exit> {
    let data = store::data_dir();
    std::fs::create_dir_all(&data)?;
    rillune_core::source::subsonic::load(&data);
    let store = Store::open(&data.join("library.sqlite"))?;
    let settings: Settings = store.state("settings").unwrap_or_default();
    let slim: SlimState = store.state("slim").unwrap_or_default();
    let mut queue: Queue = store.state("queue").unwrap_or_default();
    queue.tracks.truncate(5000);
    queue.current = queue.current.filter(|i| *i < queue.tracks.len());
    let resume = std::mem::take(&mut queue.resume_playing);
    let engine = Engine::new(settings.clone(), queue, data.join("audio-cache"));

    frame::backend()?;
    let ui = AppWindow::new()?;
    ui.set_frameless(frame::FRAMELESS);
    let held = Rc::new(RefCell::new(Covers::default()));
    held.borrow_mut().set_scale(ui.window().scale_factor());
    let (lyric_worker, lyric_results) = Worker::new("slim-lyrics", lyric_job(data.clone()));
    let search_tools = Tools::discover(&settings.yt_dlp, &settings.ffmpeg).with_cookies(&settings.cookies);
    let (search_worker, search_results) =
        Worker::new("slim-search", move |(query, source): (String, String), ticket: &Ticket| {
            let found = provider::search(&search_tools, &query, &source, ticket).map_err(|e| e.to_string());
            (query, found)
        });
    let art_dir = data.join("covers");
    let (art_worker, art_results) = Worker::new("slim-art", move |tracks: Vec<Track>, ticket: &Ticket| {
        tracks
            .into_iter()
            .filter_map(|t| {
                if ticket.canceled() {
                    return None;
                }
                let path = rillune_core::library::thumbnail(&t, &art_dir, ticket).ok().flatten()?;
                Some((t.id, path))
            })
            .collect::<Vec<_>>()
    });
    let mut discord = Discord::new();
    discord.configure(discord::Config {
        enabled: settings.discord_presence,
        app_id: settings.discord_app_id.clone(),
        show_artist: settings.discord_show_artist,
    });
    let app = Rc::new(RefCell::new(App {
        engine,
        store,
        unmuted: if settings.volume > 0. { settings.volume } else { 0.65 },
        songs: SongModel::new(held.clone(), covers::ROW),
        jump_back: SongModel::new(held.clone(), covers::TILE),
        found_local: SongModel::new(held.clone(), covers::ROW),
        found_online: SongModel::new(held.clone(), covers::ROW),
        up_next: SongModel::new(held.clone(), covers::ROW),
        covers: held,
        mix: Vec::new(),
        view: View { page: Page::Home, collection: None },
        back: Vec::new(),
        forward: Vec::new(),
        library_offset: 0,
        lyrics: Lyrics::default(),
        lyric_for: String::new(),
        lyric_shown: None,
        lyric_worker,
        lyric_results,
        search_worker,
        search_results,
        search_pending: None,
        searching: false,
        art_worker,
        art_results,
        art_wanted: Vec::new(),
        art_asked: HashSet::new(),
        art_busy: false,
        tiles_stale: false,
        desk: desk::Desk::new(&data, &settings),
        discord,
        discord_status: discord::Status::Off,
        last_track: String::new(),
        played: String::new(),
        session: Vec::new(),
        radio_for: String::new(),
        radio: None,
        last_queue: None,
        system_dark: ui.get_system_dark(),
        cover_rgb: None,
        open_full: false,
        home_filter: 0,
        imports: None,
        settings,
        slim,
        data,
    }));

    {
        let mut a = app.borrow_mut();
        let lists = ui.global::<Lists>();
        lists.set_songs(ModelRc::from(a.songs.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_jump_back(ModelRc::from(a.jump_back.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_found_local(ModelRc::from(a.found_local.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_found_online(ModelRc::from(a.found_online.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_up_next(ModelRc::from(a.up_next.clone() as Rc<dyn Model<Data = Song>>));
        let nav = ui.global::<Nav>();
        nav.set_sidebar_expanded(a.settings.sidebar_expanded);
        nav.set_panel_shown(a.slim.panel);
        nav.set_drawer(a.slim.drawer.clamp(260., 480.));
        ui.global::<Player>().set_volume(a.settings.volume);
        look::apply(&ui, &a.settings, a.system_dark);
        fill_prefs(&ui, &a);
        fill_sound(&ui, &a);
        load_sidebar(&ui, &mut a);
        show(&ui, &mut a, View { page: Page::Home, collection: None });
        let st = a.engine.state();
        queue_changed(&ui, &mut a, &st);
        a.last_queue = Some(st.queue.clone());
        now_playing(&ui, &mut a, &st);
        a.last_track = st.queue.current().map(|t| t.id.clone()).unwrap_or_default();
        if std::env::var_os("RILLUNE_MUTE").is_some() {
            let _ = a.engine.send(Command::Volume(0.));
        }
        if resume || std::env::var_os("RILLUNE_PLAY").is_some() {
            let _ = a.engine.send(Command::Play);
        }
    }

    wire(&ui, &app);

    // One timer, paced by what is on screen (see the module comment).
    let timer = Rc::new(slint::Timer::default());
    let a = app.clone();
    let weak = ui.as_weak();
    let pacer = Rc::downgrade(&timer);
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let sweeping = tick(&ui, &mut app);
        let busy = app.search_pending.is_some() || app.searching || app.art_busy || !app.art_wanted.is_empty() || app.imports.is_some();
        let pace = if sweeping {
            50
        } else if busy {
            100
        } else if app.engine.state().playing {
            250
        } else {
            1000
        };
        if let Some(t) = pacer.upgrade()
            && t.interval() != Duration::from_millis(pace)
        {
            t.set_interval(Duration::from_millis(pace));
        }
    });

    let _tour = std::env::var_os("RILLUNE_SLIM_SHOTS").map(|dir| shots::tour(&ui, PathBuf::from(dir)));

    ui.show()?;
    // The window's own handle exists once the loop has it on screen.
    let a = app.clone();
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(300), move || {
        if let Some(ui) = weak.upgrade() {
            desk::start(&ui, &mut a.borrow_mut());
        }
    });
    // The tray, the taskbar and the global shortcuts all speak through one channel.
    let actions = rillune_core::integrations::actions();
    let a = app.clone();
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        while let Ok(action) = actions.recv().await {
            let Some(ui) = weak.upgrade() else { break };
            desk::act(&ui, &a, action);
        }
    });
    frame::listen(&ui);
    slint::run_event_loop_until_quit()?;
    let _ = ui.hide();

    let mut app = app.borrow_mut();
    app.slim.panel = ui.global::<Nav>().get_panel_shown();
    let st = app.engine.state();
    let mut q = st.queue.as_ref().clone();
    q.position = st.position;
    q.resume_playing = app.open_full && st.playing;
    let _ = app.store.save_state("queue", &q);
    let _ = app.store.save_state("settings", &app.settings);
    let _ = app.store.save_state("slim", &app.slim);
    Ok(if app.open_full { Exit::FullPlayer } else { Exit::Closed })
}

fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let player = ui.global::<Player>();
    let a = app.clone();
    player.on_toggle(move || {
        let _ = a.borrow().engine.send(Command::Toggle);
    });
    let a = app.clone();
    player.on_next(move || {
        let mut app = a.borrow_mut();
        if let Some(track) = app.engine.state().queue.current().cloned() {
            app.heard(&track, true);
        }
        let _ = app.engine.send(Command::Next);
    });
    let a = app.clone();
    player.on_previous(move || {
        let _ = a.borrow().engine.send(Command::Previous);
    });
    let a = app.clone();
    player.on_seek(move |f| {
        let app = a.borrow();
        let d = app.engine.state().duration;
        let _ = app.engine.send(Command::Seek(f * d));
    });
    let a = app.clone();
    let weak = ui.as_weak();
    player.on_set_volume(move |v| {
        let mut app = a.borrow_mut();
        app.settings.volume = v;
        if v > 0. {
            app.unmuted = v;
        }
        let _ = app.engine.send(Command::Volume(v * app.desk.scale()));
        if let Some(ui) = weak.upgrade() {
            ui.global::<Player>().set_volume(v);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    player.on_mute(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let v = if app.settings.volume > 0. { 0. } else { app.unmuted };
        app.settings.volume = v;
        let _ = app.engine.send(Command::Volume(v));
        ui.global::<Player>().set_volume(v);
    });
    let a = app.clone();
    player.on_cycle_shuffle(move || {
        let app = a.borrow();
        let mut q = app.engine.state().queue.as_ref().clone();
        q.cycle_shuffle();
        rillune_core::recommend::fill_smart(&mut q, &app.store, &app.settings);
        let _ = app.engine.send(Command::Queue(q));
    });
    let a = app.clone();
    player.on_cycle_repeat(move || {
        let app = a.borrow();
        let mut q = app.engine.state().queue.as_ref().clone();
        q.repeat = (q.repeat + 1) % 3;
        let _ = app.engine.send(Command::Queue(q));
    });
    let a = app.clone();
    let weak = ui.as_weak();
    player.on_like_current(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let Some(track) = app.engine.state().queue.current().cloned() else { return };
        let liked = app.toggle_like(track);
        ui.global::<Player>().set_liked(liked);
        load_sidebar(&ui, &mut app);
    });
    let a = app.clone();
    player.on_seek_line(move |line| {
        let app = a.borrow();
        let Some(start) = app.lyrics.lines.get(line.max(0) as usize).map(|l| l.0) else { return };
        let id = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
        let to = (start - app.settings.offset_for(&id)).max(0.) as f32;
        let _ = app.engine.send(Command::Seek(to));
        if !app.engine.state().playing {
            let _ = app.engine.send(Command::Play);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    player.on_lyrics_offset(move |d| {
        let mut app = a.borrow_mut();
        let id = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
        app.settings.nudge_lyrics(&id, f64::from(d));
        app.lyric_shown = None;
        app.save();
        if let Some(ui) = weak.upgrade() {
            tick(&ui, &mut app);
        }
    });

    let nav = ui.global::<Nav>();
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_navigate(move |page| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if page == Page::Library {
            app.library_offset = 0;
        }
        go(&ui, &mut app, View { page, collection: None });
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if let Some(view) = app.back.pop() {
            let here = app.view.clone();
            app.forward.push(here);
            show(&ui, &mut app, view);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_forward(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if let Some(view) = app.forward.pop() {
            let here = app.view.clone();
            app.back.push(here);
            show(&ui, &mut app, view);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_pulled(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let nav = ui.global::<Nav>();
        app.settings.sidebar_expanded = nav.get_sidebar_expanded();
        app.slim.drawer = nav.get_drawer();
        app.save();
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_toggle_sidebar(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.settings.sidebar_expanded = !app.settings.sidebar_expanded;
        ui.global::<Nav>().set_sidebar_expanded(app.settings.sidebar_expanded);
        app.save();
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_new_playlist(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let n = app.store.playlists().map(|p| p.len()).unwrap_or(0) + 1;
        if let Ok(id) = app.store.save_playlist(None, &format!("My playlist #{n}"), &[]) {
            load_sidebar(&ui, &mut app);
            go(&ui, &mut app, View { page: Page::Collection, collection: Some(("playlist".into(), id.to_string())) });
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_set_filter(move |filter| {
        let Some(ui) = weak.upgrade() else { return };
        ui.global::<Nav>().set_library_filter(filter);
        load_sidebar(&ui, &mut a.borrow_mut());
    });
    let a = app.clone();
    nav.on_import(move || {
        let mut app = a.borrow_mut();
        if app.imports.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let database = app.data.join("library.sqlite");
        let covers = app.data.join("covers");
        // The folder dialog and the scan both run off the window's thread.
        std::thread::spawn(move || {
            let Some(folder) = rfd::FileDialog::new().set_title("Import a music folder").pick_folder() else {
                let _ = tx.send(Ok((0, 0, 0)));
                return;
            };
            let scan = rillune_core::library::Scan { paths: vec![folder], database, covers };
            let _ = tx.send(rillune_core::library::scan(scan, &Ticket::detached()).map_err(|e| e.to_string()));
        });
        app.imports = Some(rx);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_open(move |kind, key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        open(&ui, &mut app, kind.as_str(), key.as_str());
    });

    let lists = ui.global::<Lists>();
    let a = app.clone();
    lists.on_play(move |list, i| {
        let app = a.borrow();
        let i = i.max(0) as usize;
        if list == "up-next" {
            let st = app.engine.state();
            let index = st.queue.current.map_or(0, |c| c + 1) + i;
            let _ = app.engine.send(Command::Select(index));
            return;
        }
        let tracks = app.model(list.as_str()).tracks();
        if i < tracks.len() {
            let _ = app.engine.send(Command::Choose(tracks, i));
        }
    });
    let a = app.clone();
    lists.on_play_all(move |shuffled| {
        let app = a.borrow();
        let tracks = app.songs.tracks();
        if tracks.is_empty() {
            return;
        }
        let mut q = app.engine.state().queue.as_ref().clone();
        if q.shuffle != shuffled {
            q.shuffle = shuffled;
            let _ = app.engine.send(Command::Queue(q));
        }
        let start = if shuffled { fastrand::usize(..tracks.len()) } else { 0 };
        let _ = app.engine.send(Command::Choose(tracks, start));
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_like(move |list, i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let Some(track) = app.model(list.as_str()).get(i.max(0) as usize) else { return };
        let id = track.id.clone();
        let liked = app.toggle_like(track);
        if app.last_track == id {
            ui.global::<Player>().set_liked(liked);
        }
        load_sidebar(&ui, &mut app);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_menu(move |list, i| {
        let Some(ui) = weak.upgrade() else { return };
        let app = a.borrow();
        let Some(track) = app.model(list.as_str()).get(i.max(0) as usize) else { return };
        let menu = ui.global::<SongMenu>();
        menu.set_list(list);
        menu.set_index(i);
        menu.set_title(shared(&track.title));
        menu.set_liked(app.liked(&track));
        menu.set_has_artist(!track.artist.trim().is_empty());
        menu.set_has_album(!track.album.trim().is_empty());
        let playlists: Vec<Choice> = app
            .store
            .playlists()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, name)| Choice { label: shared(&name), value: shared(&id.to_string()) })
            .collect();
        menu.set_playlists(ModelRc::new(VecModel::from(playlists)));
        menu.set_choosing(false);
        menu.set_shown(true);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.global::<SongMenu>().on_pick(move |what, key| {
        let Some(ui) = weak.upgrade() else { return };
        let menu = ui.global::<SongMenu>();
        menu.set_shown(false);
        let (list, i) = (menu.get_list(), menu.get_index());
        pick(&ui, &a, list.as_str(), i.max(0) as usize, what.as_str(), key.as_str());
    });
    wire_sound(ui, app);
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_search(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        search_local(&ui, &mut app, text.as_str());
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_set_library_tab(move |tab| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        ui.global::<Lists>().set_library_tab(tab);
        app.library_offset = 0;
        if app.view.page == Page::Library {
            load_library(&ui, &mut app);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_set_home_filter(move |filter| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.home_filter = filter;
        ui.global::<Lists>().set_home_filter(filter);
        load_home(&ui, &mut app);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_cycle_sort(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.settings.sort = rillune_core::theme::next_sort(&app.settings.sort).into();
        app.library_offset = 0;
        app.save();
        load_library(&ui, &mut app);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_page_step(move |step| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let size = if ui.global::<Lists>().get_library_tab() == 0 { SONG_PAGE } else { GRID_PAGE };
        app.library_offset = if step < 0 { app.library_offset.saturating_sub(size) } else { app.library_offset + size };
        load_library(&ui, &mut app);
    });

    let a = app.clone();
    let weak = ui.as_weak();
    ui.global::<Prefs>().on_set(move |key, value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        set_pref(&ui, &mut app, key.as_str(), value.as_str());
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.on_system_scheme_changed(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.system_dark = ui.get_system_dark();
        look::apply(&ui, &app.settings, app.system_dark);
        ui.global::<Player>().set_tint(look::cover_tint(&app.settings, app.system_dark, app.cover_rgb));
    });
    // Closing ends the app, unless it was asked to wait in the tray.
    let a = app.clone();
    ui.window().on_close_requested(move || {
        let app = a.borrow();
        if !(app.settings.keep_in_tray && app.desk.tray.is_some()) {
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_window(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        match what.as_str() {
            "minimize" => ui.window().set_minimized(true),
            "maximize" => frame::toggle_maximized(&ui),
            _ => {
                let app = a.borrow();
                if app.settings.keep_in_tray && app.desk.tray.is_some() {
                    let _ = ui.hide();
                } else {
                    let _ = slint::quit_event_loop();
                }
            }
        }
    });
    let weak = ui.as_weak();
    ui.global::<Nav>().on_say(move |text| {
        if let Some(ui) = weak.upgrade() {
            let nav = ui.global::<Nav>();
            nav.set_toast(text);
            nav.set_toast_seen(false);
        }
    });
}

/// A song menu entry was pressed.
fn pick(ui: &AppWindow, app: &Rc<RefCell<App>>, list: &str, i: usize, what: &str, key: &str) {
    let Some(track) = app.borrow().model(list).get(i) else { return };
    let nav = ui.global::<Nav>();
    match what {
        "play" => ui.global::<Lists>().invoke_play(list.into(), i as i32),
        "like" => ui.global::<Lists>().invoke_like(list.into(), i as i32),
        "next" => {
            let app = app.borrow();
            let mut q = app.engine.state().queue.as_ref().clone();
            q.push_next(track.clone());
            let _ = app.engine.send(Command::Queue(q));
            nav.invoke_say(shared(&format!("{} plays next.", track.title)));
        }
        "queue" => {
            let _ = app.borrow().engine.send(Command::Append(vec![track.clone()]));
            nav.invoke_say(shared(&format!("Added {} to the queue.", track.title)));
        }
        "remove" => {
            let app = app.borrow();
            let st = app.engine.state();
            let mut q = st.queue.as_ref().clone();
            if q.remove(st.queue.current.map_or(0, |c| c + 1) + i) {
                let _ = app.engine.send(Command::Queue(q));
            }
        }
        "artist" | "album" => {
            let name = if what == "artist" { &track.artist } else { &track.album };
            nav.invoke_open(what.into(), shared(name));
        }
        "playlist" => {
            let mut app = app.borrow_mut();
            let said = match app.store.add_to_playlist(key.parse().unwrap_or_default(), &track) {
                Ok(true) => format!("Added {}.", track.title),
                Ok(false) => format!("{} is in that playlist already.", track.title),
                Err(e) => e.to_string(),
            };
            load_sidebar(ui, &mut app);
            nav.invoke_say(shared(&said));
        }
        _ => {}
    }
}

/// What the Sound menu shows.
fn fill_sound(ui: &AppWindow, app: &App) {
    let sound = ui.global::<Sound>();
    let s = &app.settings;
    let presets = rillune_core::model::built_in_presets();
    let on = presets.iter().chain(&s.presets).position(|p| {
        p.speed == s.speed
            && p.reverb == s.reverb
            && p.echo == s.echo
            && p.distortion == s.distortion
            && p.eq == s.eq
            && (p.pitch == s.pitch || s.link_pitch)
    });
    // As many chips to a row as its width holds, at the chips' own type size.
    let mut rows: Vec<(usize, Vec<SharedString>)> = Vec::new();
    let mut used = f32::MAX;
    for (i, p) in presets.iter().chain(&s.presets).enumerate() {
        let wide = p.name.chars().count() as f32 * 6.7 + 30.;
        if used + wide > 404. {
            rows.push((i, Vec::new()));
            used = 0.;
        }
        used += wide;
        if let Some((_, names)) = rows.last_mut() {
            names.push(shared(&p.name));
        }
    }
    if sound.get_presets().row_count() != rows.len()
        || sound.get_presets().iter().map(|r| r.names.row_count()).sum::<usize>() != presets.len() + s.presets.len()
    {
        let rows: Vec<ChipRow> = rows
            .into_iter()
            .map(|(first, names)| ChipRow { first: first as i32, names: ModelRc::new(VecModel::from(names)) })
            .collect();
        sound.set_presets(ModelRc::new(VecModel::from(rows)));
    }
    sound.set_preset(on.map_or(-1, |i| i as i32));
    let eq = sound.get_eq();
    if eq.row_count() == s.eq.len() {
        for (i, gain) in s.eq.iter().enumerate() {
            eq.set_row_data(i, *gain);
        }
    } else {
        sound.set_eq(ModelRc::new(VecModel::from(s.eq.to_vec())));
    }
    sound.set_speed(s.speed);
    sound.set_pitch(s.pitch);
    sound.set_link(s.link_pitch);
    sound.set_reverb(s.reverb);
    sound.set_echo(s.echo);
    sound.set_distortion(s.distortion);
    sound.set_crossfade(s.crossfade);
}

/// Speed and pitch held together are one control seen two ways.
fn set_sound(s: &mut Settings, key: &str, value: f32) {
    match key {
        "speed" => {
            s.speed = value.clamp(0.5, 1.75);
            if s.link_pitch {
                s.pitch = 12. * s.speed.log2();
            }
        }
        "pitch" if s.link_pitch => {
            s.speed = 2f32.powf(value / 12.).clamp(0.5, 1.75);
            s.pitch = 12. * s.speed.log2();
        }
        "pitch" => s.pitch = value.clamp(-12., 12.),
        "link" => {
            s.link_pitch = value > 0.5;
            if s.link_pitch {
                s.pitch = 12. * s.speed.log2();
            } else {
                s.pitch = 0.;
            }
        }
        "reverb" => s.reverb = value.clamp(0., 1.),
        "echo" => s.echo = value.clamp(0., 1.),
        "distortion" => s.distortion = value.clamp(0., 1.),
        "crossfade" => s.crossfade = value.clamp(0., 12.).round(),
        _ => {
            if let Some(gain) = key.strip_prefix("eq").and_then(|i| i.parse::<usize>().ok()).and_then(|i| s.eq.get_mut(i)) {
                *gain = value.clamp(-12., 12.).round();
            }
        }
    }
}

fn wire_sound(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let sound = ui.global::<Sound>();
    let a = app.clone();
    let weak = ui.as_weak();
    sound.on_set(move |key, value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        set_sound(&mut app.settings, key.as_str(), value);
        let _ = app.engine.send(Command::Settings(app.settings.clone()));
        fill_sound(&ui, &app);
    });
    let a = app.clone();
    sound.on_keep(move || a.borrow().save());
    let a = app.clone();
    let weak = ui.as_weak();
    sound.on_use_preset(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let all: Vec<_> = rillune_core::model::built_in_presets().into_iter().chain(app.settings.presets.clone()).collect();
        let Some(p) = all.get(i.max(0) as usize) else { return };
        let s = &mut app.settings;
        (s.speed, s.pitch, s.reverb, s.echo, s.distortion, s.eq) = (p.speed, p.pitch, p.reverb, p.echo, p.distortion, p.eq);
        s.link_pitch = false;
        let _ = app.engine.send(Command::Settings(app.settings.clone()));
        app.save();
        fill_sound(&ui, &app);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    sound.on_set_sleep(move |choice| {
        let Some(ui) = weak.upgrade() else { return };
        desk::set_sleep(&ui, &mut a.borrow_mut(), choice.as_str());
    });
}

fn open(ui: &AppWindow, app: &mut App, kind: &str, key: &str) {
    if let Some(what) = kind.strip_prefix("play-") {
        let (tracks, start) = match what {
            "song" => {
                let index = app.mix.iter().position(|t| t.id == key).unwrap_or(0);
                (app.mix.clone(), index)
            }
            "album" => (app.store.group_songs("Album", key).unwrap_or_default(), 0),
            "artist" => (app.store.group_songs("Artist", key).unwrap_or_default(), 0),
            "liked" => (app.store.page("", "Liked", "Added (newest)", 0, SONG_PAGE).unwrap_or_default(), 0),
            _ => (app.store.playlist(key.parse().unwrap_or_default()).unwrap_or_default(), 0),
        };
        if !tracks.is_empty() {
            let _ = app.engine.send(Command::Choose(tracks, start));
        }
        return;
    }
    match kind {
        "song" => open(ui, app, "play-song", key),
        "local" => {
            let local = app.store.page("", "Local", "Added (newest)", 0, SONG_PAGE).unwrap_or_default();
            let start = local.iter().position(|t| t.id == key).unwrap_or(0);
            if !local.is_empty() {
                let _ = app.engine.send(Command::Choose(local, start));
            }
        }
        "liked" => go(ui, app, View { page: Page::Liked, collection: None }),
        _ => go(ui, app, View { page: Page::Collection, collection: Some((kind.to_owned(), key.to_owned())) }),
    }
}

fn search_local(ui: &AppWindow, app: &mut App, query: &str) {
    let lists = ui.global::<Lists>();
    let query = query.trim();
    if query.is_empty() {
        app.found_local.set(Vec::new());
        app.found_online.set(Vec::new());
        lists.set_found_artists(ModelRc::default());
        lists.set_search_note(SharedString::default());
        app.search_pending = None;
        app.searching = false;
        lists.set_searching(false);
        return;
    }
    let found = app.store.page(query, "", "Title", 0, 60).unwrap_or_default();
    let lower = query.to_lowercase();
    let mut names: Vec<String> = Vec::new();
    for t in &found {
        if t.artist.to_lowercase().contains(&lower) && !names.iter().any(|n| n.eq_ignore_ascii_case(&t.artist)) {
            names.push(t.artist.clone());
        }
    }
    let artists: Vec<Tile> = names
        .iter()
        .take(5)
        .map(|name| {
            let n = app.store.count_group("Artist", name).unwrap_or(0);
            let cover = group_cover(app, "Artist", name);
            tile(app, name, &format!("Artist · {}", plural(n, "song")), cover.as_deref(), "artist", name)
        })
        .collect();
    lists.set_found_artists(tiles(artists));
    app.found_local.set(found.into_iter().take(8).collect());
    app.found_local.set_playing(&app.last_track);
    lists.set_search_note(SharedString::default());
    app.search_pending = Some((query.to_owned(), Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_together_speed_and_pitch_move_as_one() {
        let mut s = Settings { link_pitch: true, ..Settings::default() };
        set_sound(&mut s, "speed", 1.5);
        assert!((s.pitch - 7.02).abs() < 0.01);
        set_sound(&mut s, "pitch", -12.);
        assert!((s.speed - 0.5).abs() < 1e-4);
        set_sound(&mut s, "link", 0.);
        assert_eq!(s.pitch, 0.);
        set_sound(&mut s, "speed", 1.2);
        assert_eq!(s.pitch, 0., "let go, the speed leaves the pitch alone");
        set_sound(&mut s, "eq9", 30.);
        assert_eq!(s.eq[9], 12.);
        set_sound(&mut s, "eq10", 5.);
    }
}
