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
mod about;
mod artists;
mod columns;
mod columns_layout;
mod columns_list;
mod columns_menu;
mod columns_shots;
mod decks;
mod desk;
mod devices;
mod draw;
mod frame;
mod growing;
mod finder;
mod home;
mod import;
mod list;
mod look;
mod measure;
mod outside;
mod pages;
mod menus;
mod meet;
mod mixing;
mod prefs;
mod saving;
mod new_shots;
mod shots;
mod smart;
mod songs;
mod updating;
mod welcome;
mod words;
mod sound;
mod steer;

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
    /// And the panel at the right.
    wide: f32,
    /// Playlists kept at the top of the library, by id.
    pinned: Vec<i64>,
    /// Pictures of the listener's own for playlists.
    pictures: std::collections::HashMap<i64, PathBuf>,
    /// Performance mode: none of the details that cost memory or work.
    plain: bool,
    /// The song that plays may change the accent, of the whole window at once.
    follow_song: bool,
    /// What the listener was in, the last first, and the parts of Home they hid.
    back_in: Vec<home::Back>,
    /// The version whose news the listener has been told.
    seen: String,
    /// The version whose update window has come by itself.
    update_told: String,
    home_hidden: Vec<String>,
    /// How the sidebar is sorted.
    library_sort: String,
    /// The typeface of the lyrics, and how large everything is drawn, in percent.
    words_font: String,
    text_size: u32,
    /// How songs are saved, as the listener last kept it.
    save: rillune_core::render::Options,
    save_sound: bool,
    /// The time the Stats page speaks of.
    stats: String,
    /// How loud what is heard ahead on the decks is, once the listener has set it.
    ahead: Option<f32>,
}
impl Default for SlimState {
    fn default() -> Self {
        Self { panel: true, panel_tab: "lyrics".into(), drawer: 320., wide: 340., pinned: Vec::new(), pictures: Default::default(), plain: false, follow_song: false, back_in: Vec::new(), seen: String::new(), update_told: String::new(), home_hidden: Vec::new(), library_sort: "Recent".into(), words_font: "Sans".into(), text_size: 100, save: Default::default(), save_sound: false, stats: "4 weeks".into(), ahead: None }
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
const SEARCH_SETTLE: Duration = rillune_core::seek::SETTLE;

thread_local! {
    /// The app, for what goes on by itself in this window.
    static WEAR: RefCell<Option<std::rc::Weak<RefCell<App>>>> = const { RefCell::new(None) };
    /// What looks at everything once; set when the window opens, on its thread.
    /// Told whether it was asked for, rather than come round to.
    static LOOK: RefCell<Option<Box<dyn Fn(bool)>>> = const { RefCell::new(None) };
    /// The engine's last word and when it came, to carry the song's place on from.
    static HEARD: std::cell::Cell<(u64, f32, Option<Instant>)> = const { std::cell::Cell::new((0, 0., None)) };
}
/// Look now, from any thread, instead of when the timer comes round. Many asked for at
/// once are one look.
pub(crate) fn wake() {
    static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ASKED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let sent = slint::invoke_from_event_loop(|| {
        slint::Timer::single_shot(Duration::from_millis(8), || {
            ASKED.store(false, std::sync::atomic::Ordering::Release);
            LOOK.with(|l| {
                if let Some(look) = l.borrow().as_ref() {
                    look(true);
                }
            });
        });
    });
    if sent.is_err() {
        ASKED.store(false, std::sync::atomic::Ordering::Release);
    }
}

struct App {
    /// Shared with the thread that opens the decks, which may wait long for an output.
    engine: std::sync::Arc<Engine>,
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
    found_cloud: Rc<SongModel>,
    /// The row that was clicked last, and when.
    pressed: Option<(String, usize, Instant)>,
    up_next: Rc<SongModel>,
    /// What would suit the playlist that is open, or what a search for it found.
    ideas: Rc<SongModel>,
    list: list::List,
    /// Playlists that fill themselves.
    smart: smart::Smarts,
    mixing: mixing::Mixer,
    meet: meet::Meeting,
    decks: decks::Table,
    /// The tracks behind the Made for you shelf, in card order.
    mix: Vec<Track>,
    view: View,
    back: Vec<View>,
    forward: Vec<View>,
    /// How far down each of them was left.
    scrolled: Vec<(View, f32)>,
    library_offset: usize,
    lyrics: Lyrics,
    lyric_for: String,
    lyric_shown: Option<Option<usize>>,
    lyric_worker: Worker<(Track, String)>,
    lyric_results: mpsc::Receiver<(u64, (String, Lyrics, String))>,
    seek: rillune_core::seek::Seek,
    /// SoundCloud, asked beside the source that is searched first.
    cloud: rillune_core::seek::Seek,
    search_pending: Option<(String, Instant)>,
    /// The words the search page stands for; none when what they found was let go of.
    asked: String,
    finder: finder::Finder,
    /// The button beside the search field: the other source is searched, until Rillune ends.
    swapped: bool,
    searching: bool,
    art: rillune_core::art::Art,
    /// Covers arrived for cards on the open page; it is refilled at the next tick.
    tiles_stale: bool,
    /// How many songs were filled in when the pages were last made.
    filled: u64,
    desk: desk::Desk,
    discord: Discord,
    discord_status: discord::Status,
    last_track: String,
    last_made: (String, u32, u32, u8, String),
    /// The song already counted as played, and this session's plays and skips, newest
    /// first, which autoplay leans on hardest.
    played: String,
    session: Vec<(Track, bool)>,
    /// The song autoplay was last asked about, and its answer on the way.
    /// Autoplay: what plays after the list, as in every edition.
    refill: rillune_core::recommend::Refill,
    /// Phones that steer this computer.
    steer: steer::Steer,
    /// The DJ's sets for today, and the one that plays.
    dj_sets: Vec<rillune_core::dj::Set>,
    dj: rillune_core::dj::Playing,
    last_queue: Option<Arc<Queue>>,
    system_dark: bool,
    /// The colour of the cover on show, for the lyrics wash.
    cover_rgb: Option<u32>,
    /// The accent the song lends the window, and the way to it.
    worn: Option<u32>,
    wearing: Option<slint::Timer>,
    /// What was going on when the window last came to rest, since when, and whether what
    /// could go has gone.
    resting: ((usize, Page, usize), Instant, bool),
    /// Whether what was freed since has gone back to the system.
    given: bool,
    sizes: covers::Sizes,
    /// The picture at the head of the list that is open.
    head: Option<PathBuf>,
    /// The cover its glow was made from.
    art_of: Option<PathBuf>,
    unmuted: f32,
    /// Set by "Open Rillune" in Settings: hand the queue to the full player on exit.
    open_full: bool,
    /// The same for the Classic window.
    open_classic: bool,
    sound: sound::Lab,
    import: import::Import,
    menus: menus::Menus,
    transfers: rillune_core::transfers::Transfers,
    saving: saving::Sheet,
    play: devices::Play,
    home: home::Home,
    welcome: welcome::Welcome,
    found: pages::Found,
    /// Since when a song is on its way, and what the engine said last.
    waiting: Option<Instant>,
    said: String,
    words: words::Words,
    /// Settings, and what is under way in them.
    prefs: prefs::Panel,
    /// Home's chips: 0 all, 1 music from the services.
    home_filter: i32,
    /// A folder import running on its own thread, and what it found.
    imports: Option<mpsc::Receiver<Result<(usize, usize, usize), String>>>,
    /// The Columns design, while it is on.
    columns: columns::Columns,
}

impl App {
    /// The library that is open, for threads that open it for themselves.
    fn library(&self) -> PathBuf {
        self.store.path().unwrap_or_else(|| self.data.join("library.sqlite"))
    }
    fn model(&self, list: &str) -> Rc<SongModel> {
        match list {
            "jump-back" => self.jump_back.clone(),
            "found-local" => self.found_local.clone(),
            "found-online" => self.found_online.clone(),
            "found-cloud" => self.found_cloud.clone(),
            "up-next" => self.up_next.clone(),
            "ideas" => self.ideas.clone(),
            _ => self.songs.clone(),
        }
    }

    /// The source the button beside the search field changes to.
    fn other(&self) -> &'static str {
        use rillune_core::source::soundcloud;
        if self.settings.music_source == soundcloud::SOURCE { rillune_core::provider::MUSIC } else { soundcloud::SOURCE }
    }
    /// What is searched: the source that was set, or the other one while that is on.
    fn searched(&self) -> String {
        if self.swapped { self.other().into() } else { self.settings.music_source.clone() }
    }
    fn every_model(&self) -> [&Rc<SongModel>; 7] {
        [&self.songs, &self.jump_back, &self.found_local, &self.found_online, &self.found_cloud, &self.up_next, &self.ideas]
    }

    fn tools(&self) -> Tools {
        Tools::discover(&self.settings.yt_dlp, &self.settings.ffmpeg).with_cookies(&self.settings.cookies)
    }

    /// The settings as the window wears them: the accent may be the song's.
    fn dressed(&self) -> Settings {
        let mut s = self.settings.clone();
        if let Some(rgb) = self.worn {
            s.accent = format!("#{rgb:06X}");
        }
        if let Some(mode) = columns::mode(self) {
            s.color_mode = mode.into();
        }
        s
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
        // A cover that is on the disk, though the library does not know: it does from here on.
        let dir = self.data.join("covers");
        let mut missing = Vec::new();
        for t in tracks {
            if t.cover.as_ref().is_some_and(|c| c.is_file()) {
                continue;
            }
            match rillune_core::library::kept_thumbnail(t, &dir) {
                Some(path) => {
                    if let Ok(Some(mut known)) = self.store.get(&t.id)
                        && known.cover.as_ref() != Some(&path)
                    {
                        known.cover = Some(path);
                        let _ = self.store.upsert(&known);
                    }
                }
                None => missing.push(t.clone()),
            }
        }
        if !self.settings.offline {
            self.art.want(missing);
        }
    }

    /// The cover a song names, or the one kept for it.
    fn cover_of(&self, track: &Track) -> Option<PathBuf> {
        track
            .cover
            .clone()
            .filter(|c| c.is_file())
            .or_else(|| rillune_core::library::kept_thumbnail(track, &self.data.join("covers")))
    }

    /// A queue remembers its songs as they were when it was made, often before their
    /// covers had arrived; the library has them by now.
    fn with_cover(&self, mut track: Track) -> Track {
        if !track.cover.as_ref().is_some_and(|c| c.is_file()) {
            let known = self.store.get(&track.id).ok().flatten().and_then(|t| t.cover).filter(|c| c.is_file());
            if let Some(cover) = known.or_else(|| self.cover_of(&track)) {
                track.cover = Some(cover);
            }
        }
        track
    }

    /// A song was played or skipped: the history keeps it, and so does this session.
    fn heard(&mut self, track: &Track, skipped: bool) {
        let _ = self.store.heard(track, skipped);
        self.store.learn_length(&track.id, f64::from(self.engine.state().duration));
        if !skipped {
            let log = rillune_core::stats::log_path(&rillune_core::store::data_dir());
            rillune_core::stats::log_play_soon(log, self.store.path(), track.id.clone(), rillune_core::integrations::unix_now());
        }
        self.session.insert(0, (track.clone(), skipped));
        self.session.truncate(60);
    }

    /// The music keeps going past the end of the list, through the same engine as the
    /// other windows: asked once per song, when only a few are left.
    fn autoplay(&mut self, st: &State) {
        if let Some(add) = self.refill.step(st, &self.store, &self.session, &self.settings, self.desk.sleep.at_end_of_queue()) {
            let _ = self.engine.send(Command::Continue(add));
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

/// Whether a song is stored without loss: FLAC, ALAC, WAV or AIFF.
fn lossless(t: &Track) -> bool {
    matches!(t.codec.to_ascii_lowercase().as_str(), "flac" | "alac" | "wav" | "aiff" | "aif" | "ape" | "wv")
}

/// The source to search changed: what the other one found is not its answer.
fn searched_anew(ui: &AppWindow, app: &mut App) -> String {
    prefs::sources(ui, app);
    let source = app.searched();
    app.asked.clear();
    let query = ui.global::<Lists>().get_query().to_string();
    search_local(ui, app, &query);
    slint::Timer::single_shot(SEARCH_SETTLE + Duration::from_millis(2), wake);
    if !app.settings.offline {
        app.seek.warm(&source);
    }
    query
}

/// The badge beside a lossless song: `FLAC 24/96`, or just the codec when the file
/// does not say more. A TIDAL song not yet played says what TIDAL has it in.
fn quality_badge(t: &Track) -> String {
    if t.codec.is_empty() && rillune_core::source::tidal::is_tidal(t) {
        let tags = t.quality.to_ascii_uppercase();
        return if tags.contains("HIRES") { "HiRes".into() } else if tags.contains("LOSSLESS") { "Lossless".into() } else { String::new() };
    }
    if !lossless(t) {
        return String::new();
    }
    let codec = t.codec.to_ascii_uppercase();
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
    tile_at(app, title, subtitle, cover, kind, key, covers::CARD)
}

/// A card whose cover is drawn `size` wide: scaled on screen it would come out in blocks.
fn tile_at(app: &App, title: &str, subtitle: &str, cover: Option<&std::path::Path>, kind: &str, key: &str, size: u32) -> Tile {
    let image = app.covers.borrow_mut().get(cover, size);
    Tile {
        title: shared(title),
        subtitle: shared(subtitle),
        has_cover: image.is_some(),
        cover: image.unwrap_or_default(),
        kind: shared(kind),
        key: shared(key),
        current: false,
        badge: key.starts_with("tidal:"),
        ..Tile::default()
    }
}

fn tiles(list: Vec<Tile>) -> ModelRc<Tile> {
    ModelRc::new(VecModel::from(list))
}

/// Cards or rows that are shown already take what is new in them and keep the rest: a list
/// made anew is taken apart, built and painted again whole. With `other` they may also be of
/// other things than before.
fn renew(shown: &ModelRc<Tile>, list: Vec<Tile>, other: bool, set: impl FnOnce(ModelRc<Tile>)) {
    let old = shown.as_any().downcast_ref::<VecModel<Tile>>();
    let Some(old) = old.filter(|old| old.row_count() > 0 && (other || old.row_count() == list.len() && old.iter().zip(&list).all(|(a, b)| a.kind == b.kind && a.key == b.key))) else {
        set(tiles(list));
        return;
    };
    while old.row_count() > list.len() {
        old.remove(old.row_count() - 1);
    }
    for (i, t) in list.into_iter().enumerate() {
        match old.row_data(i) {
            Some(was) if was == t => {}
            Some(_) => old.set_row_data(i, t),
            None => old.push(t),
        }
    }
}

/// The first cover among an artist's or a record's songs, and otherwise the first
/// song whose cover can be downloaded.
fn group_art(store: &Store, kind: &str, name: &str) -> (Option<PathBuf>, Option<Track>) {
    let songs = store.group_page(kind, name, "Title", 0, 24).unwrap_or_default();
    if let Some(cover) = songs.iter().find_map(|t| t.cover.clone().filter(|c| c.is_file())) {
        return (Some(cover), None);
    }
    let dir = rillune_core::store::data_dir().join("covers");
    if let Some(cover) = songs.iter().take(8).find_map(|t| rillune_core::library::kept_thumbnail(t, &dir)) {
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

/// Your Library: Liked Songs' count, the three songs heard last, and the playlists,
/// artists, albums or local songs the chips choose, each marked when it holds the
/// song playing now.
/// The playlists, with those kept at the top first, in the order they were put there.
fn pinned_first(app: &App) -> Vec<(i64, String, usize)> {
    let mut picks = app.store.playlist_picks().unwrap_or_default();
    picks.sort_by_key(|(id, _, _)| app.slim.pinned.iter().position(|p| p == id).unwrap_or(usize::MAX));
    picks
}

/// What a listener reads when the library could not be written. Why is for whoever started
/// Rillune from a console.
pub(crate) fn unsaved(why: impl std::fmt::Display) -> String {
    eprintln!("the library was not written: {why}");
    "Rillune could not save that. Try again.".into()
}

/// Whether every word of a search is in a name.
fn holds_words(name: &str, find: &str) -> bool {
    let name = name.to_lowercase();
    find.split_whitespace().all(|w| name.contains(w))
}
/// The playlists as the sidebar is sorted, the pinned ones first whichever way that is.
fn playlists_sorted(app: &App) -> Vec<(i64, String, usize)> {
    let mut all = pinned_first(app);
    let pinned = |id: &i64| !app.slim.pinned.contains(id);
    match app.slim.library_sort.as_str() {
        "Name" => all.sort_by_cached_key(|(id, name, _)| (pinned(id), name.to_lowercase())),
        "Most songs" => all.sort_by_key(|(id, _, n)| (pinned(id), std::cmp::Reverse(*n))),
        _ => {}
    }
    all
}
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
            let image = app.covers.borrow_mut().of(t, covers::ROW);
            Tile {
                title: shared(&t.title),
                subtitle: shared(&t.artist),
                has_cover: image.is_some(),
                cover: image.unwrap_or_default(),
                kind: shared("song"),
                key: shared(&t.id),
                current: t.id == now_id,
                ..Tile::default()
            }
        })
        .collect();
    renew(&nav.get_recent(), recent, true, |m| nav.set_recent(m));
    let find = nav.get_library_find().trim().to_lowercase();
    nav.set_library_sort(shared(&app.slim.library_sort));
    let small = |app: &App, cover: Option<&std::path::Path>| app.covers.borrow_mut().get(cover, covers::ROW);
    let items: Vec<Tile> = match nav.get_library_filter().as_str() {
        "artists" | "albums" => {
            let (kind, column) = if nav.get_library_filter() == "artists" { ("Artist", "artist") } else { ("Album", "album") };
            let mut groups = app.store.groups(kind, 0, 20_000).unwrap_or_default();
            groups.retain(|(name, _)| named(name));
            groups.retain(|(name, _)| holds_words(name, &find));
            if app.slim.library_sort == "Name" {
                groups.sort_by_cached_key(|(name, _)| name.to_lowercase());
            } else {
                groups.sort_by(|a, b| b.1.cmp(&a.1));
            }
            groups
                .into_iter()
                .take(60)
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
                        ..Tile::default()
                    }
                })
                .collect()
        }
        "local" => app
            .store
            .page(&find, "Local", if app.slim.library_sort == "Name" { "Title" } else { "Added (newest)" }, 0, 60)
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
                    ..Tile::default()
                }
            })
            .collect(),
        _ => {
            let mut all: Vec<Tile> = playlists_sorted(app)
            .into_iter()
            .filter(|(_, name, _)| holds_words(name, &find))
            .map(|(id, name, count)| {
                let cover = playlist_cover(app, id);
                let image = small(app, cover.as_deref());
                Tile {
                    title: shared(&name),
                    subtitle: shared(&format!("{} · {}", if app.slim.pinned.contains(&id) { "Pinned" } else { "Playlist" }, plural(count, "song"))),
                    has_cover: image.is_some(),
                    cover: image.unwrap_or_default(),
                    kind: shared("playlist"),
                    key: shared(&id.to_string()),
                    current: !now_id.is_empty() && app.store.playlist_holds(id, &now_id).unwrap_or(false),
                    ..Tile::default()
                }
            })
            .collect();
            smart::among(app, &find, &mut all);
            all
        }
    };
    renew(&nav.get_items(), items, true, |m| nav.set_items(m));
    columns::tabs(app);
}

fn load_library(ui: &AppWindow, app: &mut App) {
    let lists = ui.global::<Lists>();
    let tab = lists.get_library_tab();
    let offset = app.library_offset;
    match tab {
        1 | 2 => {
            let kind = if tab == 1 { "Album" } else { "Artist" };
            let mut groups = app.store.groups(kind, 0, 20_000).unwrap_or_default();
            groups.retain(|(name, _)| named(name));
            let total = groups.len();
            let grid: Vec<Tile> = groups
                .iter()
                .skip(offset)
                .take(GRID_PAGE)
                .map(|(name, n)| {
                    let cover = group_cover(app, kind, name);
                    tile(app, name, &plural(*n, "song"), cover.as_deref(), &kind.to_lowercase(), name)
                })
                .collect();
            renew(&lists.get_grid(), grid, false, |m| lists.set_grid(m));
            lists.set_count_note(shared(&plural(total, if tab == 1 { "album" } else { "artist" })));
            lists.set_more_before(offset > 0);
            lists.set_more_after(offset + GRID_PAGE < total);
        }
        3 => {
            let picks = pinned_first(app);
            let mut grid: Vec<Tile> = picks
                .iter()
                .map(|(id, name, n)| {
                    let cover = playlist_cover(app, *id);
                    tile(app, name, &plural(*n, "song"), cover.as_deref(), "playlist", &id.to_string())
                })
                .collect();
            grid.extend(smart::cards(app));
            lists.set_count_note(shared(&plural(grid.len(), "playlist")));
            renew(&lists.get_grid(), grid, false, |m| lists.set_grid(m));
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

/// The listener's own picture for a playlist, while the file is there.
fn own_picture(app: &App, id: i64) -> Option<PathBuf> {
    app.slim.pictures.get(&id).filter(|p| p.is_file()).cloned()
}
fn playlist_cover(app: &App, id: i64) -> Option<PathBuf> {
    own_picture(app, id).or_else(|| app.store.playlist_page(id, 0, 8).unwrap_or_default().iter().find_map(|t| app.cover_of(t)))
}

fn load_collection(ui: &AppWindow, app: &mut App, kind: &str, key: &str) {
    ui.global::<Lists>().set_offline(app.settings.offline);
    if home::open_page(ui, app, kind, key) || smart::open_page(ui, app, kind, key) {
        return;
    }
    ui.global::<Lists>().set_header_note(SharedString::default());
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
            let songs = list::load(ui, app, id, &name);
            ("Playlist", name, songs)
        }
    };
    let own = if kind == "playlist" { own_picture(app, key.parse().unwrap_or_default()) } else { None };
    let cover = own.or_else(|| songs.iter().take(60).find_map(|t| app.cover_of(t)));
    app.want_art(songs.iter().take(40));
    app.head.clone_from(&cover);
    let size = app.sizes.head;
    let image = app.covers.borrow_mut().get(cover.as_deref(), size);
    let by = match kind {
        "album" => songs.iter().map(|t| t.artist.clone()).find(|a| !a.is_empty()),
        _ => None,
    }
    .unwrap_or_default();
    let badge = if !songs.is_empty() && songs.iter().all(lossless) { quality_badge(&songs[0]) } else { String::new() };
    lists.set_header_quality(shared(&badge));
    artists::head(ui, artists::of_record(&by, &songs));
    lists.set_header_kind(shared(label));
    lists.set_header_title(shared(if title.trim().is_empty() { "Unknown" } else { &title }));
    let detail = format!("{}, {}", plural(songs.len(), "song"), minutes(&songs));
    lists.set_header_detail(shared(&if by.is_empty() { detail.clone() } else { format!("· {detail}") }));
    lists.set_header_subtitle(shared(&detail));
    lists.set_header_has_cover(image.is_some());
    lists.set_header_cover(image.unwrap_or_default());
    if kind == "playlist" {
        list::fill(app);
    } else {
        app.songs.set(songs);
    }
}

/// Fill the page a view shows and remember it as the open one.
fn show(ui: &AppWindow, app: &mut App, view: View) {
    let lists = ui.global::<Lists>();
    let nav = ui.global::<Nav>();
    lists.set_page_loading(false);
    lists.set_page_failed(SharedString::default());
    match view.page {
        Page::Home => home::load(ui, app),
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
        Page::Stats => list::load_stats(ui, app),
        Page::Downloads => app.saving.fresh(),
        Page::Search => pages::shown(ui, app),
        Page::Collection => {
            if let Some((kind, key)) = &view.collection {
                load_collection(ui, app, kind, key);
            }
        }
        _ => {}
    }
    let (kind, key) = match (&view.page, &view.collection) {
        (Page::Liked, _) => ("liked".to_owned(), String::new()),
        (Page::Collection, Some((kind, key))) => (kind.clone(), key.clone()),
        _ => Default::default(),
    };
    lists.set_page_kind(shared(&kind));
    lists.set_page_key(shared(&key));
    lists.set_page_tidal(key.starts_with("tidal:"));
    lists.set_tidal_about(rillune_core::source::tidal::ABOUT.into());
    // An artist of the library by name, one of the service by its id.
    let (can, id, name) = match kind.as_str() {
        "artist" => (true, String::new(), key.clone()),
        "remote" if key.starts_with("UC") || key.starts_with("tidal:artist:") => (true, key.clone(), String::new()),
        _ => (false, String::new(), String::new()),
    };
    // A new record that is opened is no longer new.
    if kind == "remote" && app.home.kept.out.iter().any(|r| r.id == key && !r.opened) {
        app.home.kept.opened(&key);
        app.home.kept.save(&app.data);
        app.tiles_stale = true;
    }
    lists.set_can_follow(can);
    lists.set_following(can && app.home.kept.follows(&id, &name));
    lists.set_chosen(app.songs.chosen().len() as i32);
    nav.set_selected_playlist(shared(&match (&view.page, &view.collection) {
        (Page::Liked, _) => "liked:liked".to_owned(),
        (Page::Collection, Some((kind, key))) => format!("{kind}:{key}"),
        _ => String::new(),
    }));
    let current = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
    for model in app.every_model() {
        model.set_playing(&current);
    }
    // The full lyrics have the whole screen, and give it back.
    let full = view.page == Page::Lyrics;
    if full != (nav.get_page() == Page::Lyrics) {
        frame::whole_screen(ui, full);
    }
    nav.set_page(view.page);
    app.view = view;
    if app.view.collection.as_ref().is_some_and(|(k, _)| k == "remote") && app.view.page == Page::Collection {
        pages::fill(ui, app);
    } else {
        lists.set_page_shelves(ModelRc::default());
    }
    // A few words about the artist, and their work year by year; filled in after the page.
    about::load(ui, app);
    let full = match app.engine.state().queue.current().cloned() {
        Some(track) if app.view.page == Page::Lyrics => {
            let cover = app.with_cover(track).cover;
            let size = app.sizes.full;
            app.covers.borrow_mut().get(cover.as_deref(), size)
        }
        _ => None,
    };
    ui.global::<Player>().set_art_full(full.unwrap_or_default());
    nav.set_can_back(!app.back.is_empty());
    nav.set_can_forward(!app.forward.is_empty());
    columns::shown(ui, app);
    decks::shown(ui, app);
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
        left(ui, app);
        start_at(ui, 0.);
    }
    show(ui, app, view);
}
/// The page is left: how far down it was is kept for the way back.
fn left(ui: &AppWindow, app: &mut App) {
    let scrolled = ui.global::<Scrolled>();
    app.scrolled.retain(|(v, _)| *v != app.view);
    app.scrolled.push((app.view.clone(), scrolled.get_now()));
    if app.scrolled.len() > 50 {
        app.scrolled.remove(0);
    }
    scrolled.set_now(0.);
}
/// The page that comes starts this far down, and no further than it goes once it is laid out.
fn start_at(ui: &AppWindow, y: f32) {
    let scrolled = ui.global::<Scrolled>();
    scrolled.set_to(y);
    scrolled.set_turns(scrolled.get_turns() + 1);
    if y != 0. {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(30), move || {
            if let Some(ui) = weak.upgrade() {
                let scrolled = ui.global::<Scrolled>();
                scrolled.set_settles(scrolled.get_settles() + 1);
            }
        });
    }
}
/// Back or forward: the page as it was left.
fn again_at(ui: &AppWindow, app: &mut App, view: View) {
    left(ui, app);
    start_at(ui, app.scrolled.iter().find(|(v, _)| *v == view).map_or(0., |(_, y)| *y));
    show(ui, app, view);
}

// ------------------------------------------------------------------ playback

/// What the song that plays colours: the panel, the bar, and the lyrics' ground.
fn song_look(ui: &AppWindow, app: &App) {
    let player = ui.global::<Player>();
    let settings = app.dressed();
    if player.get_has_glow()
        && let Some(cover) = app.art_of.as_deref()
        && player.get_glow_dark() == look::light(&settings, app.system_dark)
    {
        let dark = !player.get_glow_dark();
        player.set_glow(look::glow(cover, 240, 0.13, dark).unwrap_or_default());
        player.set_glow_dark(dark);
    }
    look::washes(ui, &settings, app.system_dark, !app.slim.plain);
    let (ground, ink) = look::deep_tint(&settings, app.system_dark);
    player.set_tint_deep(ground);
    player.set_ink(ink);
}
/// Whether the accent is the song's.
fn follows(app: &App) -> bool {
    app.slim.follow_song && !app.slim.plain && app.cover_rgb.is_some()
}
/// The accent the window should have now, gone over to rather than jumped to.
fn wear(ui: &AppWindow, app: &mut App) {
    let to = if follows(app) { app.cover_rgb } else { None };
    let own = rillune_core::theme::accent(&app.settings.accent);
    let (from, until) = (app.worn.unwrap_or(own), to.unwrap_or(own));
    if from == until || app.slim.plain || app.settings.reduced_motion || app.last_track.is_empty() {
        app.worn = to;
        dress(ui, app);
        return;
    }
    const STEPS: i32 = 6;
    let (weak, step) = (ui.as_weak(), Rc::new(std::cell::Cell::new(0)));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(ui) = weak.upgrade() else { return };
        step.set(step.get() + 1);
        WEAR.with(|w| {
            let Some(app) = w.borrow().as_ref().and_then(std::rc::Weak::upgrade) else { return };
            let Ok(mut app) = app.try_borrow_mut() else { return };
            let done = step.get() >= STEPS;
            app.worn = if done { to } else { Some(rillune_core::theme::blend(from, until, step.get() as f32 / STEPS as f32)) };
            dress(&ui, &app);
            if done && let Some(t) = app.wearing.take() {
                t.stop();
            }
        });
    });
    app.wearing = Some(timer);
}

/// The whole window in its colours, and the song's on top.
fn dress(ui: &AppWindow, app: &App) {
    look::apply(ui, &app.dressed(), app.system_dark);
    song_look(ui, app);
    columns::palette(ui, app);
}

/// The pictures that fill what room there is, at the size they have now.
fn redraw_art(ui: &AppWindow, app: &mut App) {
    let player = ui.global::<Player>();
    let sizes = app.sizes;
    if let Some(track) = app.engine.state().queue.current().cloned() {
        let cover = app.with_cover(track).cover;
        let mut held = app.covers.borrow_mut();
        if let Some(art) = held.get(cover.as_deref(), sizes.panel) {
            player.set_art(art);
        }
        if app.view.page == Page::Lyrics
            && let Some(art) = held.get(cover.as_deref(), sizes.full)
        {
            player.set_art_full(art);
        }
    }
    if let Some((kind, key)) = app.view.collection.clone().filter(|(k, _)| app.view.page == Page::Collection && k == "mix") {
        let _ = kind;
        let image = home::mix_art(app, &key, sizes.head);
        ui.global::<Lists>().set_header_cover(image);
        return;
    }
    if app.view.page == Page::Collection
        && let Some(path) = app.head.clone()
        && let Some(image) = app.covers.borrow_mut().get(Some(&path), sizes.head)
    {
        ui.global::<Lists>().set_header_cover(image);
    }
}

/// Where the song that plays comes from, and how good it is.
fn quality(ui: &AppWindow, track: &Track) {
    let player = ui.global::<Player>();
    player.set_quality(shared(&quality_badge(track)));
    player.set_sound(shared(&rillune_core::model::sound_badge(track)));
    let from = if track.plays_from.is_empty() { &track.source } else { &track.plays_from };
    player.set_from(shared(match () {
        _ if track.title.is_empty() => "",
        _ if track.is_local() => "Your files",
        _ if track.quality == "PREVIEW" => "TIDAL · 30-second preview",
        _ => rillune_core::provider::current_source(from),
    }));
    player.set_technical(shared(&rillune_core::theme::technical(
        &track.codec,
        track.bitrate,
        track.sample_rate,
        track.bit_depth,
    )));
}

fn now_playing(ui: &AppWindow, app: &mut App, st: &State) {
    let player = ui.global::<Player>();
    let Some(track) = st.queue.current().cloned() else {
        player.set_has_track(false);
        player.set_title(shared("Nothing playing"));
        player.set_artist(shared("Pick a song to start"));
        player.set_known(false);
        player.set_artists(ModelRc::default());
        player.set_has_cover(false);
        return;
    };
    // The first preview TIDAL gives says so on the pill beside the search too.
    if track.quality == "PREVIEW" && ui.global::<Sources>().get_badge() != "Preview" && app.searched() == rillune_core::source::tidal::SOURCE {
        prefs::sources(ui, app);
    }
    let track = app.with_cover(track);
    app.want_art([&track]);
    let (small, large) = {
        let cover = track.cover.as_deref();
        let mut held = app.covers.borrow_mut();
        // The lyrics page's picture is only decoded while that page is open.
        let full = if app.view.page == Page::Lyrics { held.get(cover, app.sizes.full) } else { None };
        let large = held.get(cover, app.sizes.panel);
        player.set_art_full(full.or_else(|| large.clone()).unwrap_or_default());
        (held.get(cover, covers::BAR), large)
    };
    player.set_has_track(true);
    player.set_title(shared(&track.title));
    let by = artists::names(&track);
    player.set_artist(by.artist);
    player.set_artist_id(by.id);
    player.set_known(by.known);
    player.set_artists(by.artists);
    player.set_has_cover(small.is_some());
    // One cover fades into the next; what was there is let go of after.
    let rich = !app.slim.plain;
    let other = app.art_of != track.cover;
    if other && rich && !app.settings.reduced_motion {
        player.set_art_before(player.get_art());
        player.set_art_turn(!player.get_art_turn());
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(700), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Player>().set_art_before(Default::default());
            }
        });
    }
    player.set_cover(small.unwrap_or_default());
    player.set_art(large.unwrap_or_default());
    if other || player.get_has_glow() != rich {
        app.art_of = track.cover.clone();
        let glow = track.cover.as_deref().filter(|_| rich).and_then(|c| look::glow(c, 240, 0.13, !look::light(&app.settings, app.system_dark)));
        player.set_has_glow(glow.is_some());
        player.set_glow_dark(!look::light(&app.settings, app.system_dark));
        player.set_glow(glow.unwrap_or_default());
    }
    player.set_liked(app.liked(&track));
    let before = app.cover_rgb;
    app.cover_rgb = track
        .cover
        .as_deref()
        .and_then(|c| rillune_core::library::cover_vivid(c).or_else(|| rillune_core::library::cover_colour(c)));
    if app.cover_rgb != before || app.worn.is_some() != follows(app) {
        wear(ui, app);
    } else {
        song_look(ui, app);
    }
    player.set_album(shared(&track.album));
    quality(ui, &track);
    for model in app.every_model() {
        model.set_playing(&track.id);
    }
    load_sidebar(ui, app);
    if app.lyric_for != track.id {
        home::came(app, &track);
        app.lyric_for = track.id.clone();
        app.lyrics = Lyrics::default();
        app.lyric_shown = None;
        player.set_lines(ModelRc::default());
        player.set_lyrics_note(shared("Looking for lyrics…"));
        words::fresh(ui, app);
        app.lyric_worker.submit((track, app.settings.lyrics_source.clone()));
        if !app.settings.offline
            && let Some(next) = st.queue.next(true).and_then(|i| st.queue.tracks.get(i))
        {
            rillune_core::lyrics::prefetch(next, &rillune_core::store::data_dir().join("lyrics"), &app.settings.lyrics_source);
        }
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

/// How much of a line with a time for each word is sung: by its letters, the word being
/// sung counted in part.
fn swept(words: &[(f64, String)], end: f64, now: f64) -> f32 {
    let long = |w: &str| w.trim().chars().count() as f64 + 1.;
    let whole: f64 = words.iter().map(|(_, w)| long(w)).sum();
    let mut sung = 0.;
    for (i, (at, word)) in words.iter().enumerate() {
        if now < *at {
            break;
        }
        let until = words.get(i + 1).map_or(end, |w| w.0);
        sung += long(word) * if until > *at { ((now - at) / (until - at)).min(1.) } else { 1. };
    }
    (sung / whole) as f32
}

fn show_lines(ui: &AppWindow, app: &App, active: Option<usize>, fresh: bool) {
    let player = ui.global::<Player>();
    if fresh {
        // The whole song once; after that only the place in it moves.
        player.set_lines(words::lines(app, None));
        player.set_timed(app.lyrics.synchronized);
    }
    player.set_line(active.map_or(-1, |a| a as i32));
}

/// What is done about all that moves with the music: the bar, the words, what dances.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Moves {
    Now,
    /// The timer comes round for it in a moment.
    Later,
    /// The window is put away or behind another: only the clock goes on.
    No,
}

/// How far along the bar is, in steps of about half a pixel of the longest bar there is:
/// moving it by less paints it again for nothing.
fn along(position: f32, duration: f32) -> f32 {
    const STEPS: f32 = 1400.;
    if duration > 0. { ((position / duration).clamp(0., 1.) * STEPS).round() / STEPS } else { 0. }
}

/// The clock, the sweep, and everything the workers have finished. Returns whether
/// the lyric sweep is on screen and moving, which sets the timer's pace.
fn tick(ui: &AppWindow, app: &mut App, moves: Moves) -> bool {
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
        prefs::fill(ui, app);
    }
    if player.get_playing() != st.playing {
        player.set_playing(st.playing);
    }
    // Waiting is shown once it is long enough to be noticed.
    app.waiting = if st.loading { app.waiting.or(Some(Instant::now())) } else { None };
    let loading = app.waiting.is_some_and(|w| w.elapsed() > Duration::from_millis(350));
    if player.get_loading() != loading {
        player.set_loading(loading);
    }
    // What went wrong with a song or an output is said, once.
    // The next one TIDAL alone plays is said again, in the same words, and has its own way there.
    let refused = st.queue.current().filter(|_| rillune_core::source::tidal::plays_in_tidal(&st.status)).map(|t| t.source_id.clone());
    if app.said != st.status || refused.as_ref().is_some_and(|r| *r != app.menus.refused) {
        app.said.clone_from(&st.status);
        if !st.status.is_empty() && !st.status.starts_with("Preparing audio") && !matches!(&st.elsewhere, Some(e) if matches!(e.stage, rillune_core::devices::Stage::Lost(_))) {
            ui.global::<Nav>().invoke_say(shared(&provider::explain(&st.status)));
            // Only TIDAL itself plays this one: the way there, beside the words, and the song's
            // place in the bar says it as long as the song is there.
            if let Some(id) = refused {
                app.menus.refused = id;
                ui.global::<Nav>().set_toast_action(shared(menus::IN_TIDAL));
                player.set_from(shared("TIDAL · plays only in TIDAL's own app"));
            }
        }
    }
    let elapsed = clock(f64::from(st.position));
    let other = player.get_elapsed() != elapsed.as_str();
    if other {
        player.set_elapsed(shared(&elapsed));
    }
    player.set_total(shared(&clock(f64::from(st.duration))));
    if moves == Moves::Now || other {
        player.set_progress(along(st.position, st.duration));
    }
    if !app.last_queue.as_ref().is_some_and(|q| Arc::ptr_eq(q, &st.queue)) {
        app.last_queue = Some(st.queue.clone());
        queue_changed(ui, app, &st);
    }
    let id = st.queue.current().map(|t| t.id.clone()).unwrap_or_default();
    // How it was made is known a moment after it begins, and may change with its source.
    let made = st.queue.current().map(|t| (t.codec.clone(), t.bitrate, t.sample_rate, t.bit_depth, t.plays_from.clone())).unwrap_or_default();
    if id != app.last_track {
        app.last_track = id;
        app.last_made = made;
        now_playing(ui, app, &st);
    } else if made != app.last_made {
        app.last_made = made;
        if let Some(track) = st.queue.current() {
            quality(ui, track);
        }
    }
    // A window moved to a screen of another density decodes its covers again.
    zoom(ui, app.slim.text_size);
    let rescaled = app.covers.borrow_mut().set_scale(ui.window().scale_factor());
    if rescaled {
        for model in app.every_model() {
            model.refresh();
        }
        app.last_track.clear();
        app.tiles_stale = true;
    }
    home::note(app, &st);
    app.autoplay(&st);
    collect_workers(ui, app, moves == Moves::Now);
    steer::step(ui, app, &st);
    dj_step(app, &st);
    mixing::step(ui, app, &st);
    meet::step(ui, app);
    decks::step(ui, app, &st);
    if let Some((query, since)) = &app.search_pending
        && since.elapsed() >= SEARCH_SETTLE
        && !app.finder.busy()
    {
        let query = query.clone();
        app.search_pending = None;
        if app.settings.offline {
            ui.global::<Lists>().set_search_note(shared("Offline: only your library is searched."));
        } else {
            app.searching = true;
            ui.global::<Lists>().set_searching(true);
            let source = app.searched();
            app.seek.ask(app.tools(), &query, &source);
            pages::search(ui, app, &query, false);
            // TIDAL is never shown beside another service: a search on TIDAL asks SoundCloud nothing.
            if source == rillune_core::source::tidal::SOURCE {
                app.cloud.cancel();
                app.found_cloud.set(Vec::new());
                ui.global::<Lists>().set_cloud_busy(false);
            } else {
                app.cloud.ask(app.tools(), &query, rillune_core::source::soundcloud::SOURCE);
            }
        }
    }
    // The lyric line being sung.
    // The engine says where it is five times a second; in between the clock carries on.
    let place = HEARD.with(|h| {
        let (revision, position, at) = h.get();
        if revision != st.revision || at.is_none() {
            h.set((st.revision, st.position, Some(Instant::now())));
            return st.position;
        }
        let gone = at.map_or(0., |a| a.elapsed().as_secs_f32()).min(1.);
        if st.playing && !st.loading { position + gone * app.settings.speed } else { position }
    });
    let now = f64::from(place) + app.settings.offset_for(st.queue.current().map_or("", |t| t.id.as_str()));
    let active = app.lyrics.active(now);
    // A new line begins with its own sweep. Going over to it is many pictures, which behind
    // another window nobody sees: there it waits until the window can be seen again.
    let line = app.lyric_shown != Some(active) && (app.lyric_shown.is_none() || frame::seen(ui) != frame::Seen::Covered);
    if line {
        let fresh = app.lyric_shown.is_none();
        app.lyric_shown = Some(active);
        show_lines(ui, app, active, fresh);
        if fresh {
            words::ask(ui, app);
        }
    }
    let sweep = active
        .and_then(|a| {
            let start = app.lyrics.lines[a].0;
            let end = app.lyrics.lines.get(a + 1).map_or(start + 4., |l| l.0).min(start + 6.);
            match app.lyrics.words.get(a) {
                Some(words) if words.len() > 1 => Some(swept(words, end, now)),
                _ => (end > start).then(|| ((now - start) / (end - start)).clamp(0., 1.) as f32),
            }
        })
        .unwrap_or(0.);
    if (moves == Moves::Now || line) && (player.get_sweep() - sweep).abs() > 0.001 {
        player.set_sweep(sweep);
    }
    columns::step(ui, app, &st, moves);
    let nav = ui.global::<Nav>();
    let lyrics_visible = nav.get_page() == Page::Lyrics || if app.columns.on { app.columns.sings() } else { nav.get_panel_visible() };
    st.playing && active.is_some() && lyrics_visible && moves != Moves::No
}

fn collect_workers(ui: &AppWindow, app: &mut App, moves: bool) {
    let player = ui.global::<Player>();
    let mut told = false;
    while let Ok(done) = app.prefs.done.try_recv() {
        done(ui, app);
        told = true;
    }
    sound::follow(ui, app);
    if moves && app.words.dancing && ui.global::<Nav>().get_page() == Page::Lyrics {
        // The renderer keeps three places apart that are to be painted, and paints all that is
        // between any more. The bars are many, so they do not go with the words and the clock.
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(20), move || {
            WEAR.with(|w| {
                if let Some(app) = w.borrow().as_ref().and_then(std::rc::Weak::upgrade)
                    && let Ok(mut app) = app.try_borrow_mut()
                    && let Some(ui) = weak.upgrade()
                {
                    words::follow(&ui, &mut app);
                }
            });
        });
    } else if moves {
        words::follow(ui, app);
    }
    if told || app.prefs.moving() {
        prefs::fill(ui, app);
    }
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
    list::found(ui, app);
    saving::look(ui, app);
    let st = app.engine.state();
    devices::look(ui, app, &st);
    prefs::tidal_gone(ui, app);
    home::step(app);
    import::step(app);
    while let Some(rillune_core::seek::Found { query, tracks: found, .. }) = app.cloud.next() {
        let lists = ui.global::<Lists>();
        if query != app.asked {
            continue;
        }
        lists.set_cloud_busy(false);
        lists.set_cloud_failed(found.is_err());
        let dir = app.data.join("covers");
        let note = match &found {
            Ok(tracks) if tracks.is_empty() => "Nothing found there.".to_owned(),
            Ok(_) => String::new(),
            Err(e) => provider::explain(e),
        };
        // Where SoundCloud has nothing, the other catalogue's answer is there already.
        let tracks: Vec<Track> = found
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t.source == rillune_core::source::soundcloud::SOURCE)
            .map(|mut t| {
                if t.cover.is_none() {
                    t.cover = rillune_core::library::kept_thumbnail(&t, &dir);
                }
                t
            })
            .collect();
        lists.set_cloud_note(shared(if tracks.is_empty() && note.is_empty() { "Nothing found there." } else { &note }));
        app.found_cloud.set(tracks);
        app.found_cloud.set_playing(&app.last_track);
        let shown = app.found_cloud.tracks();
        app.want_art(shown.iter().take(16));
    }
    while let Some(rillune_core::seek::Found { query, tracks: found, more }) = app.seek.next() {
        let lists = ui.global::<Lists>();
        if query != app.asked {
            continue;
        }
        app.searching = false;
        lists.set_searching(false);
        lists.set_search_failed(found.is_err());
        match found {
            Ok(tracks) => {
                lists.set_search_note(shared(if tracks.is_empty() && !more { "Nothing found there." } else { "" }));
                // A cover that is here already is shown with the song.
                let dir = app.data.join("covers");
                let tracks = tracks
                    .into_iter()
                    .map(|mut t| {
                        if t.cover.is_none() {
                            t.cover = rillune_core::library::kept_thumbnail(&t, &dir);
                        }
                        t
                    })
                    .collect();
                app.found_online.set(tracks);
                app.found_online.set_playing(&app.last_track);
                let shown = app.found_online.tracks();
                app.want_art(shown.iter().take(24));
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
            Ok((_, added, _)) => format!("Added {}.", plural(added, "song")),
            Err(e) => format!("The import stopped: {e}"),
        };
        app.prefs.done_say(ui, &note);
        app.tiles_stale = true;
        columns::imported(app);
        if app.view.page == Page::Library {
            load_library(ui, app);
        }
    }
    while let Some((id, path)) = app.art.next() {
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
    if app.filled != rillune_core::musicbrainz::filled() {
        app.filled = rillune_core::musicbrainz::filled();
        app.tiles_stale = true;
    }
    if app.tiles_stale && !app.art.busy() {
        app.tiles_stale = false;
        match app.view.page {
            Page::Home => home::load(ui, app),
            Page::Library if ui.global::<Lists>().get_library_tab() != 0 => load_library(ui, app),
            Page::Collection if app.view.collection.as_ref().is_some_and(|(k, _)| k == "remote") => {
                pages::fill(ui, app);
                home::head(ui, app);
            }
            Page::Search => pages::refresh(ui, app),
            _ => {}
        }
        welcome::refresh(ui, app);
        load_sidebar(ui, app);
    }
}

/// The typeface lyrics are set in. Ours is bundled; the others are what every desktop of
/// that kind carries.
fn words_font(name: &str) -> &'static str {
    let (serif, mono) = if cfg!(windows) {
        ("Georgia", "Consolas")
    } else if cfg!(target_os = "macos") {
        ("Georgia", "Menlo")
    } else {
        ("DejaVu Serif", "DejaVu Sans Mono")
    };
    match name {
        #[cfg(target_os = "linux")]
        "Serif" => system_font("serif", serif),
        #[cfg(target_os = "linux")]
        "Mono" => system_font("monospace", mono),
        "Serif" => serif,
        "Mono" => mono,
        _ => "Inter",
    }
}
/// The typeface this Linux has for a kind of them: which ones are there differs with every one.
#[cfg(target_os = "linux")]
fn system_font(kind: &'static str, otherwise: &'static str) -> &'static str {
    static FOUND: std::sync::Mutex<Vec<(&str, &str)>> = std::sync::Mutex::new(Vec::new());
    let mut found = FOUND.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((_, font)) = found.iter().find(|(k, _)| *k == kind) {
        return font;
    }
    let said = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", kind]).output().ok();
    let name = said.filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).filter(|n| !n.trim().is_empty());
    let font = name.map_or(otherwise, |n| &*n.trim().to_owned().leak());
    found.push((kind, font));
    font
}
/// Everything larger or smaller than the system draws it, as it was asked for.
fn zoom(ui: &AppWindow, percent: u32) {
    use slint::{platform::WindowEvent, winit_030::WinitWindowAccessor};
    let window = ui.window();
    // A scale asked for by SLINT_SCALE_FACTOR (as the measurements do) stands for the screen's.
    let asked = std::env::var("SLINT_SCALE_FACTOR").ok().and_then(|s| s.parse::<f32>().ok()).filter(|s| *s > 0.);
    let Some(system) = asked.or_else(|| window.with_winit_window(|w| w.scale_factor() as f32)) else { return };
    let wanted = system * percent.clamp(80, 140) as f32 / 100.;
    if (window.scale_factor() - wanted).abs() > 0.004 {
        let size = window.size();
        let _ = window.try_dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: wanted });
        let _ = window.try_dispatch_event(WindowEvent::Resized { size: size.to_logical(wanted) });
        window.request_redraw();
    }
}

/// Nobody is looking, or nothing has been asked for in a while: what can be had again is
/// let go of, and what is free goes back to the system.
fn rest(ui: &AppWindow, app: &mut App) {
    use slint::winit_030::WinitWindowAccessor;
    const AFTER: Duration = Duration::from_secs(20);
    const SOON: Duration = Duration::from_secs(5);
    let (n, _) = app.covers.borrow().kept();
    let seen = ui.window().with_winit_window(|w| w.has_focus() && !w.is_minimized().unwrap_or(false)).unwrap_or(true);
    let stirred = (n, app.view.page, app.last_track.len());
    if app.resting.0 != stirred {
        app.resting = (stirred, Instant::now(), false);
        app.given = false;
    }
    // Loading a page or a search leaves much behind that is free. Soon after it goes back.
    if !app.given && app.resting.1.elapsed() >= SOON {
        app.given = true;
        rillune_core::memory::give_back();
    }
    let wait = if seen { AFTER * 2 } else { AFTER };
    if app.resting.2 || app.resting.1.elapsed() < wait {
        return;
    }
    app.covers.borrow_mut().shrink(if seen { 4 * 1024 * 1024 } else { 1024 * 1024 });
    if app.view.page != Page::Search {
        app.found_online.set(Vec::new());
        app.found_cloud.set(Vec::new());
        app.cloud.forget();
        app.found_local.set(Vec::new());
        app.seek.forget();
        // Nothing of it is left to show: coming back to it looks again.
        app.asked.clear();
        // The cards of a search hold their covers; they are made again when it is shown.
        ui.global::<Lists>().set_found_cards(ModelRc::default());
    }
    // So do the artists and albums of the library.
    if app.view.page != Page::Library {
        ui.global::<Lists>().set_grid(ModelRc::default());
    }
    // So do Home's shelves, and Home is made again whenever it is shown.
    if app.view.page != Page::Home {
        let lists = ui.global::<Lists>();
        lists.set_shelves(ModelRc::default());
        lists.set_jump(ModelRc::default());
    }
    rillune_core::memory::give_back();
    let (n, _) = app.covers.borrow().kept();
    app.resting = ((n, app.view.page, app.last_track.len()), app.resting.1, true);
}

/// Every ten seconds: the heap, and what is kept where.
fn told(app: &App) {
    thread_local! {
        static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    if LAST.get().is_some_and(|l| l.elapsed().as_secs() < 10) {
        return;
    }
    LAST.set(Some(Instant::now()));
    let (used, taken) = rillune_core::memory::heap();
    let (n, bytes) = app.covers.borrow().kept();
    let rows: usize = app.every_model().iter().map(|m| m.tracks().len()).sum();
    eprintln!(
        "memory: heap {:.1} of {:.1} MB, {n} covers {:.1} MB, {rows} rows, queue {}, back {}, seek {} + {}, art {}, lyrics {}, {:?}",
        used as f64 / 1048576.,
        taken as f64 / 1048576.,
        bytes as f64 / 1048576.,
        app.engine.state().queue.tracks.len(),
        app.back.len(),
        app.seek.kept(),
        app.list.kept(),
        app.art.kept(),
        app.lyrics.lines.len(),
        rillune_core::memory::kept(),
    );
}

fn discord_note(app: &App) -> String {
    match &app.discord_status {
        _ if !app.settings.discord_presence => "Off.".into(),
        discord::Status::Off | discord::Status::Waiting => "Waiting for Discord to open.".into(),
        discord::Status::Connected => "Connected: Discord shows what plays.".into(),
        discord::Status::Refused(why) => format!("Discord turned the ID down: {why}"),
    }
}

fn configure_discord(app: &mut App) {
    app.discord.configure(discord::Config {
        enabled: app.settings.discord_presence,
        app_id: rillune_core::integrations::discord::APP_ID.into(),
        show_artist: app.settings.discord_show_artist,
    });
}

// ------------------------------------------------------------------ settings

// ---------------------------------------------------------------- workers

fn lyric_job(data: PathBuf) -> impl Fn((Track, String), &Ticket) -> (String, Lyrics, String) + Send + 'static {
    move |(track, source), ticket| {
        let found = rillune_core::lyrics::fetch(&track, &data.join("lyrics"), &source, ticket);
        wake();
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
    /// Closed by picking the Classic design.
    Classic,
}

/// Run performance mode until its window closes.
pub fn run() -> anyhow::Result<()> {
    let exit = run_until_exit()?;
    if exit != Exit::Closed {
        // The other window takes over where this one left off. `--resume` makes it wait
        // for this process's single-instance lock to go.
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command.arg(if exit == Exit::Classic { "--lite" } else { "--full" });
        command.arg("--resume").spawn()?;
    }
    Ok(())
}

/// What the old window kept of its own, as far as it means something in this one.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Old {
    pinned: Vec<i64>,
    playlist_covers: std::collections::HashMap<i64, String>,
    lyrics_font: String,
    font_size: String,
}
/// What somebody who comes from the old window had set there.
fn moved_in(old: Old) -> SlimState {
    SlimState {
        pinned: old.pinned,
        pictures: old.playlist_covers.into_iter().map(|(id, path)| (id, PathBuf::from(path))).collect(),
        words_font: if matches!(old.lyrics_font.as_str(), "Serif" | "Mono") { old.lyrics_font } else { "Sans".into() },
        text_size: match old.font_size.as_str() {
            "Small" => 90,
            "Large" => 110,
            "Larger" => 125,
            _ => 100,
        },
        ..SlimState::default()
    }
}

fn run_until_exit() -> anyhow::Result<Exit> {
    let data = store::data_dir();
    std::fs::create_dir_all(&data)?;
    rillune_core::source::subsonic::load(&data);
    rillune_core::source::spotify::forget_sign_in(&data);
    // One that cannot be read at all stays where it is, and a new one beside it is opened.
    let (store, beside) = Store::open_resilient(&data.join("library.sqlite"))?;
    let library = store.path().unwrap_or_else(|| data.join("library.sqlite"));
    let mut settings: Settings = store.state("settings").unwrap_or_default();
    measure::mark("the library is open");
    // Opened here, it opens here the next time.
    settings.edition = "slim".into();
    // The Columns design is drawn here as well.
    let columns = rillune_core::theme::skin(&settings.theme) == rillune_core::theme::Skin::Columns;
    if !columns && rillune_core::theme::skin(&settings.theme) != rillune_core::theme::Skin::Rillune {
        settings.theme = "Rillune".into();
    }
    if settings.music_source == rillune_core::source::spotify::SOURCE {
        settings.music_source = rillune_core::provider::MUSIC.into();
    }
    let _ = store.save_state("settings", &settings);
    let slim: SlimState = if store.has_state("slim") { store.state("slim").unwrap_or_default() } else { moved_in(store.state("desktop").unwrap_or_default()) };
    let mut queue: Queue = store.state("queue").unwrap_or_default();
    queue.tracks.truncate(5000);
    queue.current = queue.current.filter(|i| *i < queue.tracks.len());
    let resume = std::mem::take(&mut queue.resume_playing);
    let engine = Engine::new(settings.clone(), queue, data.join("audio-cache"));

    rillune_core::memory::thrift();
    measure::mark("the engine runs");
    frame::backend()?;
    let ui = AppWindow::new()?;
    measure::mark("the pages are there, empty");
    // What the start needed and nothing else does.
    slint::Timer::single_shot(Duration::from_secs(15), rillune_core::memory::give_back);
    // What the files leave open is looked up once everything else has settled.
    rillune_core::musicbrainz::allow();
    slint::Timer::single_shot(Duration::from_secs(25), {
        let library = library.clone();
        move || rillune_core::musicbrainz::start(library)
    });
    ui.set_frameless(true);
    ui.global::<Nav>().set_apple(cfg!(target_os = "macos") || std::env::var_os("RILLUNE_LOOK_MAC").is_some());
    let held = Rc::new(RefCell::new(Covers::default()));
    held.borrow_mut().set_scale(ui.window().scale_factor());
    held.borrow_mut().dir = data.join("covers");
    let (lyric_worker, lyric_results) = Worker::new("slim-lyrics", lyric_job(data.clone()));
    let mut discord = Discord::new();
    discord.configure(discord::Config {
        enabled: settings.discord_presence,
        app_id: rillune_core::integrations::discord::APP_ID.into(),
        show_artist: settings.discord_show_artist,
    });
    let transfers = rillune_core::transfers::Transfers::open(
        &data,
        rillune_core::transfers::Place {
            tools: Tools::discover(&settings.yt_dlp, &settings.ffmpeg).with_cookies(&settings.cookies),
            folder: rillune_core::download::folder(&settings.downloads).join("Rillune"),
            cache: data.join("audio-cache"),
            covers: data.join("covers"),
            lyrics: data.join("lyrics"),
            database: library,
            lyrics_source: settings.lyrics_source.clone(),
            quality: rillune_core::source::Quality::from_setting(&settings.quality),
            offline: settings.offline,
        },
        wake,
    );
    let app = Rc::new(RefCell::new(App {
        columns: columns::load(&store, columns),
        engine: std::sync::Arc::new(engine),
        store,
        unmuted: if settings.volume > 0. { settings.volume } else { 0.65 },
        songs: SongModel::new(held.clone(), covers::ROW),
        jump_back: SongModel::new(held.clone(), covers::TILE),
        found_local: SongModel::new(held.clone(), covers::ROW),
        found_online: SongModel::new(held.clone(), covers::ROW),
        found_cloud: SongModel::new(held.clone(), covers::ROW),
        pressed: None,
        up_next: SongModel::new(held.clone(), covers::ROW),
        ideas: SongModel::new(held.clone(), covers::ROW),
        smart: smart::Smarts::new(held.clone()),
        mixing: mixing::Mixer::new(),
        meet: meet::Meeting::default(),
        decks: decks::Table::new(),
        covers: held,
        mix: Vec::new(),
        view: View { page: Page::Home, collection: None },
        back: Vec::new(),
        forward: Vec::new(),
        scrolled: Vec::new(),
        library_offset: 0,
        lyrics: Lyrics::default(),
        lyric_for: String::new(),
        lyric_shown: None,
        lyric_worker,
        lyric_results,
        seek: rillune_core::seek::Seek::new(wake),
        cloud: rillune_core::seek::Seek::new(wake),
        search_pending: None,
        asked: String::new(),
        finder: finder::Finder::default(),
        swapped: false,
        searching: false,
        art: rillune_core::art::Art::new(data.join("covers"), wake),
        filled: 0,
        tiles_stale: false,
        desk: desk::Desk::new(&data, &settings),
        discord,
        discord_status: discord::Status::Off,
        last_track: String::new(),
        last_made: Default::default(),
        played: String::new(),
        session: Vec::new(),
        refill: Default::default(),
        steer: Default::default(),
        dj_sets: Vec::new(),
        dj: Default::default(),
        last_queue: None,
        system_dark: ui.get_system_dark(),
        cover_rgb: None,
        worn: None,
        wearing: None,
        resting: ((0, Page::Home, 0), Instant::now(), false),
        given: false,
        sizes: covers::Sizes::default(),
        head: None,
        art_of: None,
        open_full: false,
        open_classic: false,
        sound: sound::Lab::default(),
        import: import::Import::default(),
        menus: menus::Menus::default(),
        transfers,
        saving: saving::Sheet::default(),
        play: devices::Play::default(),
        home: home::Home::new(&data),
        welcome: welcome::Welcome::default(),
        found: pages::Found::default(),
        waiting: None,
        said: String::new(),
        list: list::List::new(),
        words: words::Words::default(),
        prefs: prefs::Panel::default(),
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
        lists.set_found_cloud(ModelRc::from(a.found_cloud.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_found_online(ModelRc::from(a.found_online.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_ideas(ModelRc::from(a.ideas.clone() as Rc<dyn Model<Data = Song>>));
        lists.set_up_next(ModelRc::from(a.up_next.clone() as Rc<dyn Model<Data = Song>>));
        let nav = ui.global::<Nav>();
        nav.set_sidebar_expanded(a.settings.sidebar_expanded);
        nav.set_panel_shown(a.slim.panel);
        nav.set_drawer(a.slim.drawer.clamp(260., 480.));
        nav.set_panel_wide(a.slim.wide.clamp(260., 720.));
        ui.global::<Player>().set_volume(a.settings.volume);
        measure::mark("the rest is ready");
        dress(&ui, &a);
        measure::mark("its colours");
        prefs::basics(&ui, &a);
        sound::fill(&ui, &a);
        a.words.translated = a.settings.auto_translate;
        words::style(&ui, &a);
        measure::mark("the settings");
        smart::load(&a);
        load_sidebar(&ui, &mut a);
        measure::mark("the sidebar");
        show(&ui, &mut a, View { page: if columns { Page::Library } else { Page::Home }, collection: None });
        measure::mark("Home");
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
        // A library that can only be read, or that a newer Rillune made: the listener is told.
        if let Some(notice) = beside.or_else(|| a.store.notice()) {
            ui.global::<Nav>().invoke_say(shared(&notice));
        }
    }

    measure::mark("the song");
    WEAR.with(|w| *w.borrow_mut() = Some(Rc::downgrade(&app)));
    // How large the pictures are that fill what room there is: decoded again once the
    // window has come to rest at a size.
    {
        let (a, weak) = (app.clone(), ui.as_weak());
        let settle = Rc::new(slint::Timer::default());
        ui.global::<Nav>().on_sized(move |what, px| {
            let px = (px.round() as u32).clamp(60, 900);
            let (a, weak) = (a.clone(), weak.clone());
            // Told of while a page is being made, when the app is in use.
            slint::Timer::single_shot(Duration::ZERO, {
                let settle = settle.clone();
                move || {
                    let Ok(mut now) = a.try_borrow_mut() else { return };
                    let had = now.sizes;
                    match what.as_str() {
                        "head" => now.sizes.head = px,
                        "panel" => now.sizes.panel = px,
                        _ => now.sizes.full = px,
                    }
                    if now.sizes == had {
                        return;
                    }
                    let a = a.clone();
                    settle.start(slint::TimerMode::SingleShot, Duration::from_millis(140), move || {
                        let Some(ui) = weak.upgrade() else { return };
                        let Ok(mut app) = a.try_borrow_mut() else { return };
                        redraw_art(&ui, &mut app);
                    });
                }
            });
        });
    }
    wire(&ui, &app);
    welcome::begin(&ui, &mut app.borrow_mut());

    // One timer, paced by what is on screen (see the module comment).
    let timer = Rc::new(slint::Timer::default());
    let a = app.clone();
    let weak = ui.as_weak();
    let pacer = Rc::downgrade(&timer);
    let look = move |asked: bool| {
        let Some(ui) = weak.upgrade() else { return };
        // Asked for from inside something that has the app: the timer will come round.
        let Ok(mut app) = a.try_borrow_mut() else { return };
        let shown = frame::seen(&ui) == frame::Seen::Yes;
        // While the timer comes round this often anyway, what moves moves with it alone. The
        // engine asks five times a second, and each time would be a picture more.
        let often = pacer.upgrade().is_some_and(|t| t.interval() <= Duration::from_millis(50));
        let sweeping = tick(&ui, &mut app, if !shown { Moves::No } else if asked && often { Moves::Later } else { Moves::Now });
        if rillune_core::memory::asked_for() {
            told(&app);
        }
        rest(&ui, &mut app);
        let busy = app.search_pending.is_some() || app.searching || app.refill.busy() || app.art.busy() || app.imports.is_some() || app.prefs.moving() || app.meet.sounds();
        let pace = if shown && app.sound.open {
            40
        } else if shown && (sweeping || app.words.dancing) {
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
    };
    LOOK.with(|l| *l.borrow_mut() = Some(Box::new(look)));
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), || {
        LOOK.with(|l| {
            if let Some(look) = l.borrow().as_ref() {
                look(false);
            }
        });
    });
    // Whatever the engine has to say wakes the window at once.
    let updates = app.borrow().engine.updates.clone();
    let _ = std::thread::Builder::new().name("slim-wake".into()).spawn(move || {
        while updates.recv_blocking().is_ok() {
            wake();
        }
    });

    updating::check_soon(&mut app.borrow_mut(), true);
    steer::apply(&ui, &mut app.borrow_mut());
    // A phone may ask to steer this computer any time, also when nothing plays.
    let steering = slint::Timer::default();
    {
        let (a, weak) = (app.clone(), ui.as_weak());
        steering.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
            if let (Some(ui), Ok(mut app)) = (weak.upgrade(), a.try_borrow_mut())
                && app.steer.on()
            {
                let st = app.engine.state();
                steer::step(&ui, &mut app, &st);
            }
        });
    }
    // What streams and downloads need, fetched by itself the first time and kept up to date.
    {
        let mut app = app.borrow_mut();
        if !app.settings.offline && std::env::var_os("RILLUNE_NO_SYSTEM").is_none() {
            let tools = app.tools();
            if tools.available() {
                // yt-dlp has to keep up with the services: once a day, quietly.
                app.prefs.away(move || {
                    rillune_core::tools::update_if_managed(&tools);
                    Box::new(|_, _| {})
                });
            } else {
                prefs::fetch_tools(&mut app, false);
            }
        }
    }

    let _soak = shots::soak(&ui).or_else(|| shots::monkey(&ui));
    let _pace = shots::pace(&ui);
    let _hunt = shots::hunt(&ui);
    let _measure = measure::begin(&ui);
    let _tour = std::env::var_os("RILLUNE_SLIM_SHOTS").map(|dir| shots::tour(&ui, PathBuf::from(dir)));

    ui.show()?;
    shots::place(&ui);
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
    let a = app.clone();
    let weak = ui.as_weak();
    frame::at_the_end(move || {
        if let (Some(ui), Ok(mut app)) = (weak.upgrade(), a.try_borrow_mut()) {
            leave(&ui, &mut app);
        }
    });
    slint::run_event_loop_until_quit()?;
    frame::last_words();
    let _ = ui.hide();

    let app = app.borrow();
    Ok(if app.open_classic {
        Exit::Classic
    } else if app.open_full {
        Exit::FullPlayer
    } else {
        Exit::Closed
    })
}

/// What is kept when the program ends: the queue and where its song was, the settings, the window.
fn leave(ui: &AppWindow, app: &mut App) {
    app.slim.panel = ui.global::<Nav>().get_panel_shown();
    let st = app.engine.state();
    let mut q = st.queue.as_ref().clone();
    q.position = st.position;
    q.resume_playing = (app.open_full || app.open_classic) && st.playing;
    let _ = app.store.save_state("queue", &q);
    let _ = app.store.save_state("settings", &app.settings);
    let _ = app.store.save_state("slim", &app.slim);
}

/// Whether closing the window leaves Rillune playing: it was asked to, and there is something
/// to come back by, the tray or a Mac's Dock.
fn stays(app: &App) -> bool {
    app.settings.keep_in_tray && (app.desk.tray.is_some() || frame::DOCK)
}

fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let player = ui.global::<Player>();
    let a = app.clone();
    player.on_toggle(move || {
        let mut app = a.borrow_mut();
        if !decks::toggled(&mut app) {
            let _ = app.engine.send(Command::Toggle);
        }
    });
    let a = app.clone();
    player.on_next(move || {
        let mut app = a.borrow_mut();
        // The decks have no next song: what the queue holds waits.
        if app.decks.open() {
            return;
        }
        if let Some(track) = app.engine.state().queue.current().cloned() {
            app.heard(&track, true);
        }
        let _ = app.engine.send(Command::Next);
    });
    let a = app.clone();
    player.on_previous(move || {
        let app = a.borrow();
        if !app.decks.open() {
            let _ = app.engine.send(Command::Previous);
        }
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
        // The decks sound here, wherever the ordinary player does.
        if !app.decks.open() && devices::volume(&app, v) {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Player>().set_volume(v);
            }
            return;
        }
        app.settings.volume = v;
        if v > 0. {
            app.unmuted = v;
        }
        let _ = app.engine.send(Command::Volume(v * app.desk.scale()));
        wake();
        if let Some(ui) = weak.upgrade() {
            ui.global::<Player>().set_volume(v);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    player.on_mute(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if !app.decks.open()
            && let Some(v) = devices::mute(&mut app)
        {
            ui.global::<Player>().set_volume(v);
            return;
        }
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

    let nav = ui.global::<Nav>();
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_navigate(move |page| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        // Settings is a layer over the page, not a page of its own: as a page it was blank.
        if page == Page::Settings {
            prefs::open(&ui, &mut app, true);
            return;
        }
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
            again_at(&ui, &mut app, view);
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
            again_at(&ui, &mut app, view);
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
        app.slim.wide = nav.get_panel_wide();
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
        let taken: Vec<String> = app.store.playlists().unwrap_or_default().into_iter().map(|(_, n)| n).collect();
        let name = import::free_name(&taken, &format!("My playlist #{}", taken.len() + 1));
        if let Ok(id) = app.store.save_playlist(None, &name, &[]) {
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
    let weak = ui.as_weak();
    nav.on_open(move |kind, key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        open(&ui, &mut app, kind.as_str(), key.as_str());
    });

    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_artist(move |name, id| {
        let Some(ui) = weak.upgrade() else { return };
        // The page is in the whole window, not in the small one.
        if ui.global::<Nav>().get_mini() {
            ui.global::<Nav>().invoke_mini_player();
        }
        artists::open(&ui, &mut a.borrow_mut(), name.as_str(), id.as_str());
    });

    let lists = ui.global::<Lists>();
    let a = app.clone();
    lists.on_play(move |list, i| {
        let mut app = a.borrow_mut();
        let i = i.max(0) as usize;
        if list == "up-next" {
            let st = app.engine.state();
            let index = st.queue.current.map_or(0, |c| c + 1) + i;
            let _ = app.engine.send(Command::Select(index));
            return;
        }
        // The second click of a double click plays nothing again.
        let now = (list.to_string(), i, Instant::now());
        if app.pressed.replace(now.clone()).is_some_and(|(l, n, t)| l == now.0 && n == i && t.elapsed() < Duration::from_millis(450)) {
            return;
        }
        let mut tracks = app.model(list.as_str()).tracks();
        let mut i = i;
        if list.starts_with("found-") {
            (tracks, i) = rillune_core::recommend::found(tracks, i, app.settings.autoplay);
        }
        if i < tracks.len() {
            let (kind, key) = if matches!(list.as_str(), "songs") { home::here(&app) } else { Default::default() };
            home::start(&mut app, &kind, &key, tracks, i);
        }
    });
    let a = app.clone();
    lists.on_play_all(move |shuffled| {
        let mut app = a.borrow_mut();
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
        let (kind, key) = home::here(&app);
        home::start(&mut app, &kind, &key, tracks, start);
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
    menus::wire(ui, app);
    columns::wire(ui, app);
    list::wire(ui, app);
    pages::wire(ui, app);
    smart::wire(ui, app);
    mixing::wire(ui, app);
    meet::wire(ui, app);
    decks::wire(ui, app);
    about::wire(ui, app);
    saving::wire(ui, app);
    devices::wire(ui, app);
    home::wire(ui, app);
    updating::wire(ui, app);
    welcome::wire(ui, app);
    sound::wire(ui, app);
    words::wire(ui, app);
    import::wire(ui, app);
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_search(move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        search_local(&ui, &mut app, text.as_str());
        slint::Timer::single_shot(SEARCH_SETTLE + Duration::from_millis(2), wake);
        let source = app.searched();
        if !app.settings.offline {
            app.seek.warm(&source);
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    lists.on_swap_source(move || {
        let Some(ui) = weak.upgrade() else { return };
        let query = {
            let mut app = a.borrow_mut();
            app.swapped = !app.swapped;
            searched_anew(&ui, &mut app)
        };
        if !query.trim().is_empty() && ui.global::<Nav>().get_page() != Page::Search {
            ui.global::<Nav>().invoke_navigate(Page::Search);
        }
    });
    let picker = ui.global::<Sources>();
    let (a, weak) = (app.clone(), ui.as_weak());
    picker.on_pick_source(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        ui.global::<Sources>().set_shown(false);
        let mut app = a.borrow_mut();
        if app.searched() == name.as_str() {
            return;
        }
        prefs::set(&ui, &mut app, "music_source", &name);
        searched_anew(&ui, &mut app);
        // Home is TIDAL's or the other services', never both: it changes with the choice.
        home::load(&ui, &mut app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    picker.on_pick_quality(move |key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        prefs::set(&ui, &mut app, "quality", &key);
        prefs::sources(&ui, &app);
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
        home::load(&ui, &mut app);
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
        prefs::set(&ui, &mut app, key.as_str(), value.as_str());
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.global::<Prefs>().on_turn(move |tab| {
        let Some(ui) = weak.upgrade() else { return };
        prefs::turn(&ui, &mut a.borrow_mut(), tab);
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.global::<Prefs>().on_search(move |words| {
        let Some(ui) = weak.upgrade() else { return };
        prefs::search(&ui, &mut a.borrow_mut(), words.as_str());
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.global::<Prefs>().on_server(move |url, user, password| {
        let Some(ui) = weak.upgrade() else { return };
        prefs::server(&ui, &mut a.borrow_mut(), url.as_str(), user.as_str(), password.as_str());
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.global::<Prefs>().on_tidal(move |what, link| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if what.as_str() == "paste" {
            // The address the listener copied out of the browser's bar, from the box in the row.
            prefs::tidal_paste(&ui, &mut app, link.as_str());
        } else {
            prefs::tidal(&ui, &mut app, what.as_str());
        }
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_show_settings(move |shown| {
        let Some(ui) = weak.upgrade() else { return };
        prefs::open(&ui, &mut a.borrow_mut(), shown);
    });
    let a = app.clone();
    ui.global::<Player>().on_nudge(move |seconds| {
        let app = a.borrow();
        let st = app.engine.state();
        let _ = app.engine.send(Command::Seek((st.position + seconds).clamp(0., st.duration)));
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.on_system_scheme_changed(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.system_dark = ui.get_system_dark();
        dress(&ui, &app);
    });
    // Closing ends the app, unless it was asked to wait in the tray or the Dock.
    let a = app.clone();
    ui.window().on_close_requested(move || {
        if !stays(&a.borrow()) {
            let _ = slint::quit_event_loop();
        } else if frame::to_dock() {
            // The Dock brings back the whole program, not a window that was closed.
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        slint::CloseRequestResponse::HideWindow
    });
    let a = app.clone();
    let weak = ui.as_weak();
    nav.on_window(move |what| {
        let Some(ui) = weak.upgrade() else { return };
        match what.as_str() {
            "minimize" => frame::minimize(&ui),
            // The mini player and the full screen are left; elsewhere the window fills its screen.
            "maximize" if ui.global::<Nav>().get_mini() => ui.global::<Nav>().invoke_mini_player(),
            "maximize" if ui.global::<Nav>().get_page() == Page::Lyrics => frame::whole_screen(&ui, !ui.window().is_fullscreen()),
            "maximize" => frame::toggle_maximized(&ui),
            "quit" => {
                a.borrow().save();
                let _ = slint::quit_event_loop();
            }
            _ => {
                if !stays(&a.borrow()) {
                    let _ = slint::quit_event_loop();
                } else if !frame::to_dock() {
                    let _ = ui.hide();
                }
            }
        }
    });
    let weak = ui.as_weak();
    let before: Rc<RefCell<Option<(slint::PhysicalSize, slint::PhysicalPosition, bool)>>> = Rc::default();
    ui.global::<Nav>().on_mini_player(move || {
        let Some(ui) = weak.upgrade() else { return };
        let (nav, window) = (ui.global::<Nav>(), ui.window());
        if !nav.get_mini() {
            // From the full-screen lyrics it goes back to the window as it was before them, not
            // to the whole screen's size, which the window still has until the system gives it back.
            let (size, position, large) = frame::placement(&ui);
            if window.is_fullscreen() {
                nav.invoke_back();
            }
            window.set_maximized(false);
            *before.borrow_mut() = Some((size, position, large));
            nav.set_mini(true);
            let small = slint::LogicalSize::new(400., 156.);
            window.set_size(small);
            // Some systems only let it be so small once they have heard that it may be.
            for wait in [60, 250] {
                let weak = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(wait), move || {
                    if let Some(ui) = weak.upgrade()
                        && ui.global::<Nav>().get_mini()
                        && ui.window().size().to_logical(ui.window().scale_factor()).width > small.width * 2.
                    {
                        ui.window().set_size(small);
                    }
                });
            }
        } else {
            nav.set_mini(false);
            if let Some((size, position, large)) = before.borrow_mut().take() {
                window.set_size(size);
                window.set_position(position);
                window.set_maximized(large);
            }
        }
        nav.set_on_bar(false);
    });
    let weak = ui.as_weak();
    ui.global::<Nav>().on_say(move |text| {
        if let Some(ui) = weak.upgrade() {
            let nav = ui.global::<Nav>();
            nav.set_toast(text);
            nav.set_toast_action(SharedString::default());
            nav.set_toast_seen(false);
        }
    });
}

/// A song menu entry was pressed.
/// What the Sound menu shows.
/// The DJ: a line when its song begins, said over the music turned down, and the music back up after.
fn dj_step(app: &mut App, st: &State) {
    if let Some(line) = app.dj.due(&st.queue) {
        if rillune_core::dj::say_aloud(&line).is_ok() {
            let _ = app.engine.send(Command::Volume(app.settings.volume * 0.35));
            app.dj.low_until = Some(Instant::now() + Duration::from_secs_f32(rillune_core::dj::seconds(&line) + 1.));
        }
    }
    if app.dj.low_until.is_some_and(|t| Instant::now() >= t) {
        app.dj.low_until = None;
        let _ = app.engine.send(Command::Volume(app.settings.volume));
    }
}

fn open(ui: &AppWindow, app: &mut App, kind: &str, key: &str) {
    // A DJ set plays at once: its first words come with its first song.
    if kind == "dj" {
        if let Some(set) = app.dj_sets.iter().find(|s| s.key == key).cloned().filter(|s| !s.tracks.is_empty()) {
            let _ = app.store.ingest_all(&set.tracks);
            let _ = app.engine.send(Command::Choose(set.tracks.clone(), 0));
            app.dj.start(set);
        }
        return;
    }
    if let Some(what) = kind.strip_prefix("play-") {
        match what {
            "song" => {
                if let Ok(Some(track)) = app.store.get(key) {
                    home::start(app, "", "", vec![track], 0);
                }
            }
            "service" => {
                home::open(ui, app, what, key);
            }
            "shelf-song" => {
                if let Some((songs, at)) = pages::song(app, key) {
                    home::start(app, "", "", songs, at);
                }
            }
            // Not fetched yet: it opens, and plays as soon as its songs are here.
            "remote" if home::songs(app, what, key).is_empty() => {
                home::play_when_here(app, key);
                home::open(ui, app, what, key);
            }
            "smart" => smart::play(app, key, false),
            _ => {
                let tracks = home::songs(app, what, key);
                if !tracks.is_empty() {
                    home::start(app, what, key, tracks, 0);
                }
            }
        }
        return;
    }
    if home::open(ui, app, kind, key) {
        return;
    }
    match kind {
        "song" => open(ui, app, "play-song", key),
        "shelf-song" => open(ui, app, "play-shelf-song", key),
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
        app.finder.forget();
        app.found_local.set(Vec::new());
        app.found_online.set(Vec::new());
        app.found_cloud.set(Vec::new());
        app.seek.cancel();
        app.cloud.cancel();
        pages::clear(ui, app);
        lists.set_found_artists(ModelRc::default());
        lists.set_search_note(SharedString::default());
        lists.set_search_failed(false);
        lists.set_cloud_busy(false);
        lists.set_cloud_failed(false);
        app.asked.clear();
        app.search_pending = None;
        app.searching = false;
        lists.set_searching(false);
        return;
    }
    // A space after the last word is no other search.
    if app.asked == query {
        return;
    }
    // What the words before found is not what these find: it goes at once, and whoever still
    // looks for it stops.
    app.asked = query.to_owned();
    app.seek.cancel();
    app.cloud.cancel();
    pages::clear(ui, app);
    app.found_online.set(Vec::new());
    app.found_cloud.set(Vec::new());
    lists.set_found_artists(ModelRc::default());
    finder::ask(app, query);
    lists.set_search_note(SharedString::default());
    lists.set_search_failed(false);
    lists.set_cloud_note(SharedString::default());
    lists.set_cloud_failed(false);
    // Their places are held from the first letter, not only once typing has settled.
    let source = app.searched();
    let tidal = source == rillune_core::source::tidal::SOURCE;
    lists.set_offline(app.settings.offline);
    app.searching = !app.settings.offline;
    lists.set_searching(app.searching);
    lists.set_cloud_busy(app.searching && !tidal);
    lists.set_cards_busy(app.searching && (tidal || source == provider::MUSIC));
    app.search_pending = Some((query.to_owned(), Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page the window can be sent to is drawn somewhere; Settings is the one layer among
    /// them, and navigating to it opens the layer (the Browse tile "Settings" left a blank page).
    #[test]
    fn every_page_is_drawn_and_settings_is_a_layer() {
        let state = include_str!("../ui/state.slint");
        let app = include_str!("../ui/app.slint");
        let pages = state.split("export enum Page {").nth(1).and_then(|t| t.split('}').next()).unwrap();
        for page in pages.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if page == "settings" {
                assert!(app.contains("Nav.settings-shown") && !app.contains("Nav.page == Page.settings"));
                continue;
            }
            assert!(app.contains(&format!("Nav.page == Page.{page}")), "nothing draws the {page} page");
        }
        let browse = include_str!("../ui/pages.slint");
        assert!(browse.contains("if (t.page == Page.settings) { Nav.show-settings(true); return; }"));
    }

    /// Every layer that can hold the keyboard gives it back to the window's keys when it
    /// closes: a menu's FocusScope that went took the keys with it, and Esc, the space bar and
    /// every other shortcut stopped answering until something was clicked.
    #[test]
    fn the_keys_come_back_when_a_layer_closes() {
        let app = include_str!("../ui/app.slint");
        let state = include_str!("../ui/state.slint");
        let open = state.split("out property <int> open:").nth(1).and_then(|t| t.split(';').next()).unwrap();
        let mut layers = 0;
        for line in app.lines().map(str::trim).filter(|l| l.starts_with("if ") && (l.contains("Layer {") || l.contains("QuickSave {"))) {
            let when = line.trim_start_matches("if ").split(':').next().unwrap().trim_start_matches('(');
            let shown = when.split([' ', ')']).next().unwrap();
            assert!(open.contains(&format!("({shown} ?")), "{shown} opens a layer the keys do not come back from");
            layers += 1;
        }
        assert_eq!(layers, open.matches('?').count());
        assert!(app.contains("if (root.layers < root.layers-were && !Nav.typing) { root.keys-back(); }"));
        // The keys take the keyboard back a tick later, not in the change the layer closes in,
        // and they hold it from the start so the shortcuts answer before anything is clicked.
        assert!(app.contains("if (Layers.open == 0) { keys.focus(); } else { Layers.tops += 1; }"));
        assert!(app.contains("init => { self.focus(); }"));
    }

    #[test]
    fn what_was_set_in_the_old_window_comes_along() {
        let s = moved_in(Old { pinned: vec![3, 1], playlist_covers: [(3, "C:/a.png".into())].into(), lyrics_font: "Serif".into(), font_size: "Large".into() });
        assert_eq!((s.pinned, s.pictures.len(), s.words_font.as_str(), s.text_size), (vec![3, 1], 1, "Serif", 110));
        assert!(!s.follow_song, "a song may change the accent only where that was set in this window");
        let s = moved_in(Old::default());
        assert_eq!((s.pinned.len(), s.words_font.as_str(), s.text_size), (0, "Sans", 100));
    }

    /// The same cards again are not made again, and one that is different is the only one.
    #[test]
    fn cards_that_are_shown_keep_what_is_the_same() {
        let card = |key: &str, title: &str| Tile { key: key.into(), title: title.into(), ..Tile::default() };
        let shown = tiles(vec![card("a", "A"), card("b", "B"), card("c", "C")]);
        let titles = |m: &ModelRc<Tile>| m.iter().map(|t| t.title.to_string()).collect::<String>();
        renew(&shown, vec![card("a", "A"), card("b", "X"), card("c", "C")], false, |_| panic!("made anew"));
        assert_eq!(titles(&shown), "AXC");
        // Other things are another list, where that matters for how far it is scrolled.
        let mut other = None;
        renew(&shown, vec![card("d", "D")], false, |m| other = Some(m));
        assert_eq!((titles(&shown), titles(&other.unwrap())), ("AXC".into(), "D".into()));
        renew(&shown, vec![card("d", "D")], true, |_| panic!("made anew"));
        assert_eq!(titles(&shown), "D");
        renew(&shown, vec![card("d", "D"), card("e", "E")], true, |_| panic!("made anew"));
        assert_eq!(titles(&shown), "DE");
    }

    #[test]
    fn the_bar_goes_by_steps_that_show() {
        assert_eq!(along(0., 0.), 0.);
        assert_eq!(along(500., 200.), 1.);
        assert_eq!(along(50., 200.), along(50.01, 200.));
        assert!((along(77., 200.) - 0.385).abs() < 0.0004);
    }

    #[test]
    fn a_line_is_swept_by_its_words() {
        let words = vec![(1., "ab".to_owned()), (2., "cdef".to_owned())];
        assert_eq!(swept(&words, 3., 0.5), 0.);
        assert_eq!(swept(&words, 3., 2.), 3. / 8.);
        assert!((swept(&words, 3., 2.5) - 5.5 / 8.).abs() < 1e-6);
        assert_eq!(swept(&words, 3., 9.), 1.);
    }

    #[test]
    fn held_together_speed_and_pitch_move_as_one() {
        let mut s = Settings::default();
        sound::set(&mut s, "speed", 1.5);
        assert!((s.pitch - 7.02).abs() < 0.01);
        sound::set(&mut s, "pitch", -12.);
        assert!((s.speed - 0.5).abs() < 1e-4);
        sound::set(&mut s, "link", 0.);
        assert_eq!(s.pitch, 0.);
        sound::set(&mut s, "speed", 1.2);
        assert_eq!(s.pitch, 0., "let go, the speed leaves the pitch alone");
        sound::set(&mut s, "eq9", 30.);
        assert_eq!(s.eq[9], 12.);
        sound::set(&mut s, "eq10", 5.);
    }
}
