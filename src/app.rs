mod anim;
mod catalog;
mod columns;
mod desktop;
mod dialogs;
mod sidebar;
mod square;
mod stats;
mod stats_view;
mod imagecache;
mod lyricslayer;
mod hero;
mod home;
mod karaoke;
pub(crate) mod keys;
mod library_view;
mod mini;
mod overlays;
mod progress;
mod remote;
mod row_menu;
mod search;
mod settings_view;
mod shell;
mod skins;
mod vizlayer;
mod system;
mod updates;
mod visualizer;
use crate::{
    audio::{Command, Engine, State},
    download, library,
    lyrics::{self, Lyrics},
    model::{Settings, Track},
    provider::{self, Tools},
    store::{self, Store},
    work::Worker,
};
use gpui::{prelude::*, *};
use gpui_component::{
    Disableable, Icon, IconName, Root, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

type TracksResult = Result<Vec<Track>, String>;
#[derive(Clone)]
enum Fetch {
    Search(String, String),
    Playlist(String),
    /// Songs for Home: a radio from the last thing played, or the service's own picks.
    Home(Option<Track>, String, String),
    /// More songs like this one, for autoplay, in the given recommendation mode.
    Radio(Track, String, String),
    /// Autoplay's next songs: what the engine knows of the listener, the library
    /// to fall back on, and the source a plain search would use.
    Autoplay(Box<crate::recommend::Listening>, Vec<Track>, String),
}

/// Home's songs: what YouTube Music would play after the listener's last song, or,
/// for a listener with no history yet, the songs of its own featured playlist.
fn home_songs(
    tools: &Tools,
    seed: Option<Track>,
    mode: &str,
    source: &str,
    ticket: &crate::work::Ticket,
) -> Result<Vec<Track>, String> {
    use crate::source::ytm;
    if source == provider::MUSIC {
        if let Some(seed) = seed.as_ref().filter(|t| ytm::parse_video(&t.id).is_some())
            && let Ok(songs) = radio_songs(seed, mode, ticket)
            && !songs.is_empty()
        {
            return Ok(songs);
        }
        if let Ok(shelves) = ytm::home(ticket) {
            for card in shelves.iter().flat_map(|s| &s.cards) {
                if ticket.canceled() {
                    break;
                }
                if card.kind == crate::source::Kind::Playlist
                    && let Ok(page) = ytm::page(&card.id, ticket)
                    && page.tracks.len() >= 5
                {
                    return Ok(page.tracks.into_iter().take(50).collect());
                }
            }
        }
    }
    let query = seed
        .filter(|t| !t.artist.is_empty())
        .map(|t| {
            if mode == "Discovery" {
                format!("{} similar artists new releases", t.artist)
            } else {
                format!("{} music", t.artist)
            }
        })
        .unwrap_or_else(|| "new music official audio".into());
    provider::search(tools, &query, source, ticket).map_err(|e| e.to_string())
}

/// Songs to carry on with after `seed`. Balanced is the service's own radio;
/// Familiar keeps to the same artist; Discovery is the radio with that artist left out.
fn radio_songs(
    seed: &Track,
    mode: &str,
    ticket: &crate::work::Ticket,
) -> anyhow::Result<Vec<Track>> {
    crate::recommend::service_radio(seed, mode, ticket)
}
#[derive(Clone, PartialEq, Debug)]
enum Page {
    Home,
    Search,
    Library,
    Liked,
    History,
    Queue,
    Playlist(i64),
    Artists,
    Albums,
    /// What the listener played most.
    Stats,
    /// The songs of one artist or one record, opened from those pages.
    Group {
        kind: &'static str,
        name: String,
    },
    /// An artist, a record or a playlist from a music service, by its id there.
    Remote(String),
}
/// The value carried by the drag that resizes the now playing panel.
#[derive(Clone, Copy)]
struct PanelEdge;
/// The sidebar's edge, pulled to widen it or pushed to fold it into its rail.
struct SidebarEdge;

/// GPUI needs something to render as the thing being dragged; the panel edge
/// drags an invisible pixel so nothing follows the cursor.
struct DragPixel;
impl Render for DragPixel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.))
    }
}

/// What an import pass answers with: which pass it was, and how many songs,
/// albums and artists it found.
type ScanReport = (u64, Result<(usize, usize, usize), String>);
/// What a lyric lookup answers with: which song asked, and the words.
type LyricReport = (u64, Result<Lyrics, String>);
type TranslationReport = (u64, Result<lyrics::translate::Translation, String>);

/// When the process got going, set once in `main` so the startup probe can read
/// it from anywhere.
pub(crate) static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[derive(Clone, Debug)]
enum Modal {
    None,
    Playlist(Option<i64>),
    Import,
    Sound,
    Mode(String),
    Welcome,
    Track(Track),
    AddToPlaylist(Track),
    Download(Track),
    About,
    Tools,
    Keys,
    /// TIDAL sign-in: the client fields, then the code to confirm in a browser.
    Tidal,
    /// Asked before a playlist is deleted: its id and name.
    ConfirmDelete(i64, String),
}

/// The TIDAL sign-in runs in two steps: ask for a code, then wait for the listener
/// to confirm it.
enum TidalJob {
    Start(String),
    Wait(String, String, crate::source::tidal::DeviceCode),
}
enum TidalDone {
    Code(crate::source::tidal::DeviceCode),
    Account(crate::source::tidal::Account),
}

pub struct PlayerApp {
    data: PathBuf,
    store: Store,
    settings: Settings,
    engine: Engine,
    state: State,
    page: Page,
    /// Bumped on every view change so the entrance animation replays even when
    /// the person returns to a page they had already opened.
    visit: usize,
    back: Vec<Page>,
    forward: Vec<Page>,
    modal: Modal,
    search: Entity<InputState>,
    name: Entity<InputState>,
    link: Entity<InputState>,
    accent_input: Entity<InputState>,
    /// The custom background, surface and text colour fields in Settings.
    colour_inputs: [Entity<InputState>; 3],
    /// The desktop is in light mode, for the System colour mode.
    system_light: bool,
    /// Riff's Intensity and Brightness sliders, so the palette moves while a
    /// person drags them.
    intensity_slider: Entity<SliderState>,
    brightness_slider: Entity<SliderState>,
    viz_opacity_slider: Entity<SliderState>,
    viz_sens_slider: Entity<SliderState>,
    viz_smooth_slider: Entity<SliderState>,
    /// Settings is a page over the app, as it is in Riff: a scrim with a card,
    /// kept out of the page stack so the library stays behind it.
    settings_open: bool,
    settings_tab: usize,
    /// Whether the page's seldom needed options are open.
    settings_more: bool,
    /// Riff's search chips: All, Songs, Artists, Albums, Playlists.
    search_filter: String,
    /// Kept up to date so the now playing panel can clamp itself the way Riff
    /// clamps it to `100vw − 300px`.
    viewport_width: f32,
    /// The window's own rectangle, kept so the app can remember where it was put.
    window_seen: [f32; 4],
    /// Whether a save has already been armed for the current rectangle.
    remembering: bool,
    viewport_height: f32,
    /// True while the now playing edge is being dragged, which is the only time
    /// the edge bar is painted.
    panel_drag: bool,
    toasts: Vec<Toast>,
    scroll_home: ScrollHandle,
    /// The songs list of the page on show, so a check can ask whether it is actually
    /// scrollable rather than merely tall.
    scroll_rows: UniformListScrollHandle,
    scroll_group: ScrollHandle,
    scroll_up_next: ScrollHandle,
    scroll_lyrics: ScrollHandle,
    scroll_search: ScrollHandle,
    scroll_sidebar: ScrollHandle,
    toast_ids: u64,
    settings_filter: Entity<InputState>,
    searcher: Worker<(Tools, Fetch)>,
    search_results: mpsc::Receiver<(u64, TracksResult)>,
    search_version: u64,
    home_worker: Worker<(Tools, Fetch)>,
    home_results: mpsc::Receiver<(u64, TracksResult)>,
    home_version: u64,
    /// Autoplay has its own worker, so a Home page loading never throws away the
    /// songs that keep the music going, and those songs never land on Home.
    radio_worker: Worker<(Tools, Fetch)>,
    radio_results: mpsc::Receiver<(u64, TracksResult)>,
    radio_version: u64,
    radio_loading: bool,
    /// The lyric line and word last drawn in the panel, so the window redraws when
    /// the highlight moves rather than on every report from the engine.
    lyric_mark: (usize, usize),
    /// Where the keyboard rests when no field is being typed in. GPUI hands a key
    /// only to what holds focus, so without this the shortcuts go quiet as soon as
    /// the search box lets go.
    pub(super) key_focus: FocusHandle,
    /// Every picture the window draws goes through this cache, which lets go of
    /// pictures nobody is looking at once they pass a budget.
    cover_images: Entity<imagecache::CoverImages>,
    /// Device pixels per window pixel, so a cover is decoded no larger than shown.
    scale: f32,
    /// Home was not fetched because a bare classic window shows none of it.
    home_deferred: bool,
    /// Handing over to the classic window: whether the song was playing, saved
    /// with the queue on the way out so the classic window plays on.
    handing_over: Option<bool>,
    /// What the lyrics layer draws, and the layer itself.
    lyrics_feed: lyricslayer::SharedFeed,
    lyrics_layer: Option<Entity<lyricslayer::LyricsLayer>>,
    /// The lyrics as the layer holds them, rebuilt only when they change.
    lyrics_snapshot: std::cell::RefCell<(String, std::rc::Rc<Lyrics>)>,
    /// When the engine's state was last taken, for the lyrics clock.
    state_at: Instant,
    importer: Worker<library::Scan>,
    import_results: mpsc::Receiver<ScanReport>,
    lyric_worker: Worker<(Track, PathBuf, String)>,
    lyric_results: mpsc::Receiver<LyricReport>,
    lyric_version: u64,
    /// Lines to translate, the language to put them in and the DeepL key.
    translate_worker: Worker<(Vec<String>, String, String)>,
    translate_results: mpsc::Receiver<TranslationReport>,
    translate_version: u64,
    /// The current lyrics in the chosen language, one line for each lyric line.
    translation: Option<lyrics::translate::Translation>,
    translating: bool,
    /// Whether the lyrics panel shows the translation under each line.
    translation_shown: bool,
    deepl_input: Entity<InputState>,
    art_worker: Worker<(Vec<Track>, PathBuf)>,
    art_results: mpsc::Receiver<(u64, Vec<Track>)>,
    art_version: u64,
    tools_setup: crate::tools::Shared,
    tool_worker: Worker<Tools>,
    tool_results: mpsc::Receiver<(u64, Result<(), String>)>,
    tool_version: u64,
    /// The classic skin's own switches: the equaliser strip, the playlist editor, the
    /// media library pane, and whether the clock counts down.
    amp_eq: bool,
    amp_pl: bool,
    amp_lib: bool,
    amp_remaining: bool,
    /// The row picked in the playlist editor or the column view.
    amp_selected: Option<usize>,
    amp_scroll: UniformListScrollHandle,
    /// The service page on show, once it has arrived, and the id it was asked for.
    remote: Option<crate::source::Page>,
    remote_for: String,
    remote_loading: bool,
    remote_error: String,
    remote_version: u64,
    browse_worker: Worker<String>,
    browse_results: mpsc::Receiver<(u64, Result<crate::source::Page, String>)>,
    /// Pictures for cards that are not songs, by card id.
    card_art: HashMap<String, PathBuf>,
    /// Card pictures are fetched one after another on their own thread and handed
    /// back one at a time, so a shelf fills in as they arrive.
    card_art_asked: mpsc::Sender<(String, String)>,
    card_art_results: mpsc::Receiver<(String, Option<PathBuf>)>,
    card_art_pending: HashSet<String>,
    /// Artists, records and playlists a search matched on the service.
    cards: Vec<crate::source::Card>,
    card_worker: Worker<(String, String)>,
    card_results: mpsc::Receiver<(u64, Result<Vec<crate::source::Card>, String>)>,
    card_version: u64,
    /// The service's own Home shelves.
    home_shelves: Vec<crate::source::Shelf>,
    shelf_worker: Worker<String>,
    shelf_results: mpsc::Receiver<(u64, Result<Vec<crate::source::Shelf>, String>)>,
    shelf_version: u64,
    tidal_id: Entity<InputState>,
    tidal_secret: Entity<InputState>,
    tidal_worker: Worker<TidalJob>,
    tidal_results: mpsc::Receiver<(u64, Result<TidalDone, String>)>,
    tidal_version: u64,
    /// The code the listener is asked to confirm, while a sign-in is under way.
    tidal_code: Option<crate::source::tidal::DeviceCode>,
    tidal_busy: bool,
    tidal_message: String,
    /// Spotify: the listener's own client ID, and the sign-in waiting on the browser.
    pub(super) spotify_input: Entity<InputState>,
    pub(super) spotify_worker: Worker<crate::source::spotify::Login>,
    spotify_results: mpsc::Receiver<(u64, Result<crate::source::spotify::Account, String>)>,
    pub(super) spotify_version: u64,
    pub(super) spotify_busy: bool,
    download_asked: mpsc::Sender<download::Job>,
    download_results: mpsc::Receiver<download::Report>,
    download_keys: HashSet<String>,
    download_stops: HashMap<String, Arc<AtomicBool>>,
    download_format: String,
    download_quality: String,
    tools_ready: bool,
    tool_percent: u8,
    tool_name: String,
    welcome_pending: bool,
    rows: Vec<Track>,
    results: Vec<Track>,
    home: Vec<Track>,
    recent: Vec<Track>,
    playlists: Vec<(i64, String)>,
    source: String,
    sort: String,
    offset: usize,
    count: usize,
    /// How many songs the list on screen holds in total, which is what the page
    /// controls count against.
    total: usize,
    /// The artists or records on show, with how many songs each holds.
    groups: Vec<(String, usize)>,
    suggestions: bool,
    // The moment a blurred search box may close its suggestions. It waits a beat,
    // because clicking a suggestion blurs the field first and the popup must still be
    // there for the click to land on.
    suggestions_until: Option<Instant>,
    search_deadline: Option<Instant>,
    searching: bool,
    home_loading: bool,
    importing: bool,
    importing_playlist: bool,
    lyric_loading: bool,
    art_loading: bool,
    status: String,
    lyrics: Lyrics,
    lyric_track: String,
    indexed_track: String,
    played: String,
    radio_for: String,
    /// This session's songs, newest first, each with whether it was skipped.
    session: Vec<(Track, bool)>,
    /// The song Smart Shuffle last topped up its picks for, so one song asks once.
    smart_for: String,
    // The song the library radio was last stretched for, so one song gets one run of
    // suggestions rather than a new one every frame.
    radio_local_for: Option<String>,
    right_panel: bool,
    lyrics_panel: bool,
    /// Riff's mini player: the same window shrunk to a card, with the size it
    /// had before, kept so leaving mini puts the window back.
    /// The karaoke bars, in the shape the last reading left them in.
    viz: [f32; crate::theme::VIZ_BARS],
    panel_viz: [f32; crate::theme::PANEL_VIZ_BARS],
    viz_windows: u64,
    viz_running: bool,
    /// Frames since the analyser last had something new to say, which is how a
    /// paused song knows how far into its decay it is.
    viz_stall: u32,
    /// The karaoke strip's opacity, which fades with that decay.
    viz_alpha: f32,
    viz_task: Option<Task<()>>,
    first_frame: bool,
    /// Set by a smoke run so the first frame goes through the same P key a person
    /// presses, resize and all.
    mini_pending: bool,
    /// A song the listener was filing when they chose "New playlist". Riff drops it
    /// there; Rillune keeps it and files it into the playlist as soon as it exists.
    pick_pending: Option<Track>,
    /// When the window was last put back to Riff's working floor.
    floor_hold: Option<std::time::Instant>,
    /// Files the command line opened this session with, waiting for the first frame
    /// so the player starts them the same way the P key does.
    opening: bool,
    frames: u32,
    // Set by a smoke run: the window is minimised once it has been drawn, which is how
    // the minimise button's own call is checked.
    minimize_pending: bool,
    // Which frame answers a smoke probe, and whether it waits for the search box to
    // settle. Read once, at the start: the frame loop should not be asking the
    // environment anything.
    probe_frame: u32,
    /// A probe answers at the frame it was given, or once it has waited long enough —
    /// whichever comes first. Waiting for a frame number alone is unreliable, because an
    //  app with nothing to draw stops drawing frames, and a page that settles early may
    /// never reach the number a smoke run named.
    probe_started: Instant,
    probe_after: u64,
    /// How many times the app asked the window system to minimise itself. Whether the
    /// desktop then hid the window is something a listener sees, not a headless run.
    minimise_requests: usize,
    /// Escape presses a smoke run owes, spent one per frame once the window is drawn.
    escape_presses: usize,
    /// Whether the list of audio outputs is unfolded on the settings page. The name of the
    /// output that is in use stays on show; the rest of them are behind a press.
    devices_open: bool,
    probe_settled: bool,
    mini: bool,
    mini_lyrics: bool,
    pre_mini: Option<(f32, f32)>,
    /// Riff's customise panel, hung inside its karaoke surface.
    karaoke_customise: bool,
    fullscreen: bool,
    /// Volume put back when the Mute key turns sound on again.
    volume_memory: f32,
    ticking: bool,
    audio_pending: bool,
    /// One entry per draggable control: the seek bar, the volume, and the three
    /// karaoke sliders in the customise panel.
    progress_bounds: [std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>; 6],
    effects: Vec<Entity<SliderState>>,
    _subscriptions: Vec<Subscription>,
    devices: Vec<String>,
    writable: bool,
    window_active: bool,
    media: Option<rillune_core::integrations::media::Controls>,
    /// The palette for the current theme settings, worked out once rather than for
    /// every colour every frame asks for.
    palette_cache: std::cell::RefCell<Option<(String, crate::theme::Palette)>>,
    /// A save waiting for a slider drag to settle. A drag sends dozens of changes a
    /// second, and each one used to write the settings to SQLite.
    save_task: Option<Task<()>>,
    /// How far each shelf has been paged, by shelf key.
    shelf_offset: HashMap<String, usize>,
    /// The shelves opened out into a grid by "Show all".
    shelf_open: std::collections::HashSet<String>,
    /// The last status words and engine message already turned into a toast.
    status_said: String,
    engine_said: String,
    /// Where the bar layer should draw, filled in while the player draws.
    viz_target: vizlayer::SharedTarget,
    viz_layer: Option<Entity<vizlayer::VizLayer>>,
    /// The colour of the cover on show, by song id, worked out off the main thread.
    cover_tint: Option<(String, u32)>,
    cover_tint_for: String,
    /// Where the update from GitHub Releases stands.
    update: updates::UpdateState,
    /// Which cover each song id resolves to, read from the library once per refresh
    /// rather than once per row per frame.
    cover_cache: std::cell::RefCell<HashMap<String, Option<PathBuf>>>,
    /// Tray, hotkeys, taskbar buttons, Discord, Last.fm and the sleep timer.
    system: system::System,
    /// What only the desktop window keeps: library, play bar, type and columns.
    desktop: desktop::Desktop,
    /// The sidebar's "Your Library".
    library: sidebar::LibraryPane,
    /// The settings pane's scroll, kept so a smoke run can look further down it.
    scroll_settings: ScrollHandle,
    /// The Columns skin's list, selection, facets and caches.
    columns: columns::ColumnsState,
    /// The Stats page's report for the range on show.
    stats_report: Option<stats::Report>,
    /// Square copies of covers, cut once so round and rounded frames draw true.
    squares: square::Squares,
}
impl PlayerApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, opened: Vec<Track>) -> Self {
        let data = store::data_dir();
        // A catalogue that cannot be opened at all used to end the program with a
        // panic and no explanation. Now it is reported on the status strip and the
        // player keeps going on a new one beside the wreck.
        let (store, damaged) =
            Store::open_resilient(&data.join("library.sqlite")).expect("open Rillune library");
        let restored = store.restore();
        let writable = restored.is_ok() && damaged.is_none();
        let notice = damaged
            .or_else(|| {
                restored
                    .as_ref()
                    .err()
                    .map(|e| format!("Saved data could not be read. {e}"))
            })
            .unwrap_or_default();
        let (mut settings, mut queue) = restored.unwrap_or_default();
        let desktop_prefs = store
            .state::<desktop::Desktop>(desktop::KEY)
            .unwrap_or_default()
            .repaired();
        desktop::set_scale(desktop_prefs.scale());
        // A measuring run plays with the output silent, so a check of what playback
        // costs does not sound through the speakers.
        if std::env::var_os("RILLUNE_MUTE").is_some() {
            settings.volume = 0.;
        }
        // The list opens in the order the listener left it.
        let opening_order = settings.sort.clone();
        // A smoke run can ask for a visualizer shape, so both are drawn for real.
        if let Ok(style) = std::env::var("RILLUNE_VIZ_STYLE") {
            settings.viz_style = style;
        }
        Theme::change(
            if crate::theme::skin(&settings.theme) == crate::theme::Skin::Columns
                || light_mode(
                    &settings,
                    matches!(window.appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight),
                )
            {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            Some(window),
            cx,
        );
        queue.tracks.truncate(5000);
        queue.current = queue.current.filter(|i| *i < queue.tracks.len());
        // A file manager that was told to open a song with Rillune hands over paths.
        // They go to the front of the queue, and the player starts them.
        let opening = !opened.is_empty();
        if opening {
            queue.tracks = opened.into_iter().take(5000).collect();
            queue.current = Some(0);
            queue.position = 0.;
        }
        let engine = Engine::new(settings.clone(), queue, data.join("audio-cache"));
        if !settings.offline {
            crate::source::ytm::warm();
        }
        let media = rillune_core::integrations::media::Controls::new(
            crate::integrations::window::Native::of(window).0,
            engine.command_sender(),
        )
        .ok();
        let audio_updates = engine.updates.clone();
        cx.spawn(async move |this, cx| {
            while audio_updates.recv().await.is_ok() {
                if this
                    .update(cx, |app, cx| {
                        app.poll(cx);
                        app.wake(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let state = engine.state();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search songs, artists or albums"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Playlist name"));
        let link = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste a Spotify, YouTube or SoundCloud playlist link")
        });
        let accent_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("#b9a5ee")
                .default_value(settings.accent.clone())
        });
        let settings_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let colour_inputs = [
            settings.custom_background.clone(),
            settings.custom_surface.clone(),
            settings.custom_text.clone(),
        ]
        .map(|value| cx.new(|cx| InputState::new(window, cx).placeholder("Auto").default_value(value)));
        let system_light = matches!(
            window.appearance(),
            WindowAppearance::Light | WindowAppearance::VibrantLight
        );
        let deepl_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("DeepL API key")
                .masked(true)
                .default_value(settings.deepl_key.clone())
        });
        crate::source::tidal::load(&data);
        crate::source::subsonic::load(&data);
        crate::source::spotify::load(&data);
        let spotify_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Spotify client ID")
                .default_value(settings.spotify_client.clone())
        });
        let (spotify_worker, spotify_results) = Worker::new(
            "rillune-spotify",
            |login: crate::source::spotify::Login, ticket| {
                crate::source::spotify::finish(login, ticket).map_err(|e| e.to_string())
            },
        );
        let (browse_worker, browse_results) = Worker::new(
            "rillune-browse",
            |id: String, ticket| -> Result<crate::source::Page, String> {
                if id.starts_with("tidal-") {
                    crate::source::tidal::page(&id, ticket)
                } else if id.starts_with("spotify-") {
                    crate::source::spotify::page(&id, ticket)
                } else {
                    crate::source::ytm::page(&id, ticket)
                }
                .map_err(|e| e.to_string())
            },
        );
        let (card_art_asked, card_art_inbox) = mpsc::channel::<(String, String)>();
        let (card_art_send, card_art_results) = mpsc::channel();
        let covers = data.join("covers");
        let _ = std::thread::Builder::new()
            .name("rillune-card-art".into())
            .spawn(move || {
                let ticket = crate::work::Ticket::detached();
                while let Ok((id, url)) = card_art_inbox.recv() {
                    let probe = Track {
                        id: format!("card:{id}"),
                        thumbnail: url,
                        ..Track::default()
                    };
                    let path = library::thumbnail(&probe, &covers, &ticket).ok().flatten();
                    if card_art_send.send((id, path)).is_err() {
                        break;
                    }
                }
            });
        let (card_worker, card_results) = Worker::new(
            "rillune-cards",
            |(query, source): (String, String), ticket| -> Result<Vec<crate::source::Card>, String> {
                if source == crate::source::tidal::SOURCE {
                    crate::source::tidal::search(&query, ticket).map(|f| f.cards)
                } else if source == crate::source::spotify::SOURCE {
                    crate::source::spotify::search(&query, ticket).map(|f| f.cards)
                } else {
                    crate::source::ytm::search(&query, crate::source::Filter::All, ticket)
                        .map(|f| f.cards)
                }
                .map_err(|e| e.to_string())
            },
        );
        let (shelf_worker, shelf_results) = Worker::new(
            "rillune-shelves",
            |_: String, ticket| -> Result<Vec<crate::source::Shelf>, String> {
                crate::source::ytm::home(ticket).map_err(|e| e.to_string())
            },
        );
        crate::source::tidal::set_quality(&settings.tidal_quality);
        let tidal_id = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("TIDAL client ID")
                .default_value(settings.tidal_client.clone())
        });
        let tidal_secret = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Client secret (if the client has one)")
                .masked(true)
                .default_value(settings.tidal_secret.clone())
        });
        let (tidal_worker, tidal_results) = Worker::new(
            "rillune-tidal",
            |job: TidalJob, ticket| -> Result<TidalDone, String> {
                use crate::source::tidal;
                match job {
                    TidalJob::Start(id) => tidal::start_login(&id)
                        .map(TidalDone::Code)
                        .map_err(|e| e.to_string()),
                    TidalJob::Wait(id, secret, code) => {
                        let started = Instant::now();
                        loop {
                            if ticket.canceled() {
                                return Err("Sign-in canceled.".into());
                            }
                            if started.elapsed().as_secs() > code.expires_in {
                                return Err("The sign-in code expired. Start again.".into());
                            }
                            match tidal::poll_login(&id, &secret, &code.device_code) {
                                Ok(Some(account)) => return Ok(TidalDone::Account(account)),
                                Ok(None) => {}
                                Err(e) => return Err(e.to_string()),
                            }
                            let pause = tidal::poll_interval(&code);
                            let until = Instant::now() + pause;
                            while Instant::now() < until {
                                if ticket.canceled() {
                                    return Err("Sign-in canceled.".into());
                                }
                                std::thread::sleep(std::time::Duration::from_millis(100));
                            }
                        }
                    }
                }
            },
        );
        let (searcher, search_results) = Worker::new(
            "rillune-search",
            |(tools, request): (Tools, Fetch), ticket| match request {
                Fetch::Search(q, s) => {
                    provider::search(&tools, &q, &s, ticket).map_err(|e| e.to_string())
                }
                Fetch::Playlist(link) => {
                    provider::playlist(&tools, &link, ticket).map_err(|e| e.to_string())
                }
                Fetch::Home(seed, mode, source) => {
                    home_songs(&tools, seed, &mode, &source, ticket)
                }
                Fetch::Radio(seed, mode, _) => {
                    radio_songs(&seed, &mode, ticket).map_err(|e| e.to_string())
                }
                Fetch::Autoplay(..) => Ok(Vec::new()),
            },
        );
        let (home_worker, home_results) = Worker::new(
            "rillune-home",
            |(tools, request): (Tools, Fetch), ticket| match request {
                Fetch::Search(q, s) => {
                    provider::search(&tools, &q, &s, ticket).map_err(|e| e.to_string())
                }
                Fetch::Home(seed, mode, source) => {
                    home_songs(&tools, seed, &mode, &source, ticket)
                }
                Fetch::Radio(..) | Fetch::Playlist(_) | Fetch::Autoplay(..) => Ok(Vec::new()),
            },
        );
        let (radio_worker, radio_results) = Worker::new(
            "rillune-radio",
            |(tools, request): (Tools, Fetch), ticket| match request {
                Fetch::Autoplay(listening, pool, source) => {
                    // The recommendation engine: the services' radio for the last
                    // few songs, related artists, history and likes, scored against
                    // this session's taste.
                    let picks = crate::recommend::autoplay(&listening, &pool, true, ticket);
                    if !picks.is_empty() {
                        return Ok(picks);
                    }
                    // A source with no radio of its own still keeps the music going.
                    let Some(seed) = listening.seeds().into_iter().next() else {
                        return Ok(Vec::new());
                    };
                    let query = if seed.artist.is_empty() {
                        seed.title.clone()
                    } else {
                        format!("{} music mix", seed.artist)
                    };
                    provider::search(&tools, &query, &source, ticket)
                        .map(|list| list.into_iter().filter(|t| t.id != seed.id).collect())
                        .map_err(|e| e.to_string())
                }
                _ => Ok(Vec::new()),
            },
        );
        let (importer, import_results) = Worker::new("rillune-import", |input, ticket| {
            library::scan(input, ticket).map_err(|e| e.to_string())
        });
        let (lyric_worker, lyric_results) = Worker::new(
            "rillune-lyrics",
            |(track, path, source): (Track, PathBuf, String), ticket| {
                lyrics::fetch(&track, &path, &source, ticket).map_err(|e| e.to_string())
            },
        );
        let (translate_worker, translate_results) = Worker::new(
            "rillune-translate",
            |(lines, to, key): (Vec<String>, String, String), ticket| {
                lyrics::translate::translate(&lines, &to, &key, ticket).map_err(|e| e.to_string())
            },
        );
        let (art_worker, art_results) = Worker::new(
            "rillune-artwork",
            |(tracks, path): (Vec<Track>, PathBuf), ticket| {
                tracks
                    .into_iter()
                    .take(20)
                    .map(|mut track| {
                        if !ticket.canceled()
                            && let Ok(Some(p)) = library::thumbnail(&track, &path, ticket)
                        {
                            track.cover = Some(p)
                        }
                        track
                    })
                    .collect()
            },
        );
        let tools_setup = crate::tools::shared();
        let tool_sink = tools_setup.clone();
        let (tool_worker, tool_results) =
            Worker::new("rillune-tools", move |tools: Tools, ticket| {
                if ticket.canceled() {
                    return Err("Tool download cancelled".into());
                }
                crate::tools::update_if_managed(&tools);
                crate::tools::ensure(&tool_sink, &tools).map_err(|e| e.to_string())
            });
        let (download_asked, download_results) = download::queue();
        let specs = [
            (0.5, 1.75, 0.01, settings.speed),
            (-12., 12., 0.1, settings.pitch),
            (0., 1., 0.01, settings.reverb),
            (0., 1., 0.01, settings.echo),
            (0., 1., 0.01, settings.distortion),
            (0., 12., 0.5, settings.crossfade),
        ];
        let intensity_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(settings.theme_intensity as f32)
        });
        let brightness_slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(settings.theme_brightness as f32)
        });
        let viz_opacity_slider = cx.new(|_| {
            SliderState::new()
                .min(crate::theme::PANEL_VIZ_OPACITY_MIN as f32)
                .max(crate::theme::PANEL_VIZ_OPACITY_MAX as f32)
                .step(1.)
                .default_value(settings.panel_viz_opacity as f32)
        });
        let viz_sens_slider = cx.new(|_| {
            SliderState::new()
                .min(crate::theme::PANEL_VIZ_SENS_MIN as f32)
                .max(crate::theme::PANEL_VIZ_SENS_MAX as f32)
                .step(5.)
                .default_value(settings.panel_viz_sens as f32)
        });
        let viz_smooth_slider = cx.new(|_| {
            SliderState::new()
                .min(crate::theme::PANEL_VIZ_SMOOTH_MIN as f32)
                .max(crate::theme::PANEL_VIZ_SMOOTH_MAX as f32)
                .step(5.)
                .default_value(settings.panel_viz_smooth as f32)
        });
        let mut effects: Vec<_> = specs
            .into_iter()
            .map(|(min, max, step, value)| {
                cx.new(|_| {
                    SliderState::new()
                        .min(min)
                        .max(max)
                        .step(step)
                        .default_value(value)
                })
            })
            .collect();
        for gain in settings.eq {
            effects.push(cx.new(|_| {
                SliderState::new()
                    .min(-12.)
                    .max(12.)
                    .step(1.)
                    .default_value(gain)
            }));
        }
        let mut subscriptions = vec![
            cx.observe_window_activation(window, |this, window, cx| {
                this.window_active = window.is_window_active();
                if this.window_active {
                    if this.state.playing {
                        this.wake_viz(cx);
                        if this.fullscreen && !this.viz_running {
                            this.start_visualizer(cx);
                        }
                    }
                    this.wake(cx);
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |this, input, event, cx| match event {
                InputEvent::Change => {
                    let q = input.read(cx).value();
                    this.suggestions = !q.is_empty();
                    this.suggestions_until = None;
                    this.search_deadline = Some(
                        Instant::now() + Duration::from_millis(crate::theme::SEARCH_SETTLE_MS),
                    );
                    this.searcher.cancel();
                    this.search_version = 0;
                    this.results.clear();
                    this.searching = !q.is_empty();
                    // The classic and column skins have no suggestion list under the
                    // field: their results go straight to the search page.
                    if !q.is_empty()
                        && crate::theme::skin(&this.settings.theme) != crate::theme::Skin::Rillune
                        && this.page != Page::Search
                    {
                        this.suggestions = false;
                        this.navigate(Page::Search, cx);
                    }
                    this.wake(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.navigate(Page::Search, cx);
                }
                InputEvent::Blur => {
                    // Clicking away closes the suggestions, a beat late so a click on
                    // one of them still arrives.
                    this.suggestions_until = Some(
                        Instant::now() + Duration::from_millis(crate::theme::SUGGESTIONS_LINGER_MS),
                    );
                    this.wake(cx);
                    cx.notify();
                }
                InputEvent::Focus => {
                    this.suggestions = !input.read(cx).value().is_empty();
                    cx.notify();
                }
            }),
        ];
        subscriptions.push(cx.observe(&settings_filter, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(&intensity_slider, |this, _, event, cx| {
            let SliderEvent::Change(value) = event;
            this.settings.theme_intensity = value.start().clamp(0., 100.) as i32;
            this.save_soon(cx);
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(&brightness_slider, |this, _, event, cx| {
            let SliderEvent::Change(value) = event;
            this.settings.theme_brightness = value.start().clamp(0., 100.) as i32;
            this.save_soon(cx);
            cx.notify();
        }));
        for (slider, field) in [
            (&viz_opacity_slider, 0),
            (&viz_sens_slider, 1),
            (&viz_smooth_slider, 2),
        ] {
            subscriptions.push(cx.subscribe(slider, move |this, _, event, cx| {
                let SliderEvent::Change(value) = event;
                let value = value.start().round() as i32;
                match field {
                    0 => this.settings.panel_viz_opacity = value,
                    1 => this.settings.panel_viz_sens = value,
                    _ => this.settings.panel_viz_smooth = value,
                }
                this.save_soon(cx);
                cx.notify();
            }));
        }
        for (i, slider) in effects.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(slider, window, move |this, _, event, window, cx| {
                let SliderEvent::Change(value) = event;
                let value = value.start();
                match i {
                    // Linked, the two are one control seen two ways.
                    0 => {
                        this.settings.speed = value;
                        if this.settings.link_pitch {
                            this.settings.pitch = 12. * value.log2();
                            let pitch = this.settings.pitch;
                            this.effects[1].update(cx, |s, cx| s.set_value(pitch, window, cx));
                        }
                    }
                    1 if this.settings.link_pitch => {
                        this.settings.speed = 2f32.powf(value / 12.).clamp(0.5, 1.75);
                        this.settings.pitch = 12. * this.settings.speed.log2();
                        let (speed, pitch) = (this.settings.speed, this.settings.pitch);
                        this.effects[0].update(cx, |s, cx| s.set_value(speed, window, cx));
                        this.effects[1].update(cx, |s, cx| s.set_value(pitch, window, cx));
                    }
                    1 => this.settings.pitch = value,
                    2 => this.settings.reverb = value,
                    3 => this.settings.echo = value,
                    4 => this.settings.distortion = value,
                    5 => this.settings.crossfade = value,
                    _ => this.settings.eq[i - 6] = value,
                }
                this.apply_audio_live(cx);
            }));
        }
        // A search starts on the shelf the user chose, or on Riff's Music
        // shelf when the stored value is not one Rillune knows.
        let shelf = {
            let stored = crate::provider::current_source(&settings.music_source).to_owned();
            if stored == crate::provider::MUSIC
                || stored == "SoundCloud"
                || stored == "Local"
                || stored == crate::source::archive::SOURCE
                || (stored == crate::source::subsonic::SOURCE && crate::source::subsonic::signed_in())
            {
                stored
            } else {
                crate::provider::MUSIC.into()
            }
        };
        let system = system::System::new(&data, &settings, window, cx);
        let welcome = settings.first_run;
        let classic = settings.mode == "Classic";
        let library = sidebar::LibraryPane::new(window, cx);
        let columns_state = columns::ColumnsState::new(window, cx);
        let squares = square::Squares::new(&data);
        let mut app = Self {
            squares,
            stats_report: None,
            columns: columns_state,
            scroll_settings: ScrollHandle::new(),
            desktop: desktop_prefs,
            library,
            data,
            store,
            settings,
            engine,
            state,
            page: if classic { Page::Queue } else { Page::Home },
            visit: 0,
            back: Vec::new(),
            forward: Vec::new(),
            modal: if welcome { Modal::Welcome } else { Modal::None },
            search,
            name,
            link,
            accent_input,
            colour_inputs,
            system_light,
            settings_open: false,
            settings_tab: 0,
            settings_more: false,
            search_filter: "All".into(),
            viewport_width: 1440.,
            window_seen: [0., 0., 0., 0.],
            remembering: false,
            viewport_height: 900.,
            panel_drag: false,
            toasts: Vec::new(),
            scroll_home: ScrollHandle::new(),
            scroll_rows: UniformListScrollHandle::new(),
            scroll_group: ScrollHandle::new(),
            scroll_up_next: ScrollHandle::new(),
            scroll_lyrics: ScrollHandle::new(),
            scroll_search: ScrollHandle::new(),
            scroll_sidebar: ScrollHandle::new(),
            toast_ids: 0,
            settings_filter,
            searcher,
            search_results,
            search_version: 0,
            home_worker,
            home_results,
            home_version: 0,
            radio_worker,
            radio_results,
            radio_version: 0,
            radio_loading: false,
            lyric_mark: (usize::MAX, usize::MAX),
            key_focus: cx.focus_handle(),
            cover_images: imagecache::CoverImages::new(crate::theme::IMAGE_BUDGET, cx),
            scale: 1.,
            home_deferred: false,
            handing_over: None,
            lyrics_feed: Default::default(),
            lyrics_layer: None,
            lyrics_snapshot: Default::default(),
            state_at: Instant::now(),
            importer,
            import_results,
            lyric_worker,
            lyric_results,
            lyric_version: 0,
            translate_worker,
            translate_results,
            translate_version: 0,
            translation: None,
            translating: false,
            translation_shown: false,
            deepl_input,
            art_worker,
            art_results,
            art_version: 0,
            tools_setup,
            tool_worker,
            tool_results,
            tool_version: 0,
            // The classic skin starts as little as it can be: the player and its
            // playlist. The equaliser and the media library are a press away.
            amp_eq: false,
            amp_pl: true,
            amp_lib: false,
            amp_remaining: false,
            amp_selected: None,
            amp_scroll: UniformListScrollHandle::new(),
            remote: None,
            remote_for: String::new(),
            remote_loading: false,
            remote_error: String::new(),
            remote_version: 0,
            browse_worker,
            browse_results,
            card_art: HashMap::new(),
            card_art_asked,
            card_art_results,
            card_art_pending: HashSet::new(),
            cards: Vec::new(),
            card_worker,
            card_results,
            card_version: 0,
            home_shelves: Vec::new(),
            shelf_worker,
            shelf_results,
            shelf_version: 0,
            tidal_id,
            tidal_secret,
            tidal_worker,
            tidal_results,
            tidal_version: 0,
            tidal_code: None,
            tidal_busy: false,
            tidal_message: String::new(),
            spotify_input,
            spotify_worker,
            spotify_results,
            spotify_version: 0,
            spotify_busy: false,
            download_asked,
            download_results,
            download_keys: HashSet::new(),
            download_stops: HashMap::new(),
            download_format: "mp3".into(),
            download_quality: "0".into(),
            tools_ready: true,
            tool_percent: 0,
            tool_name: String::new(),
            welcome_pending: false,
            rows: Vec::new(),
            results: Vec::new(),
            home: Vec::new(),
            recent: Vec::new(),
            playlists: Vec::new(),
            source: shelf,
            sort: if opening_order.is_empty() {
                "Title".into()
            } else {
                opening_order
            },
            offset: 0,
            count: 0,
            total: 0,
            groups: Vec::new(),
            suggestions: false,
            suggestions_until: None,
            search_deadline: None,
            searching: false,
            home_loading: false,
            importing: false,
            importing_playlist: false,
            lyric_loading: false,
            art_loading: false,
            status: String::new(),
            lyrics: Lyrics::default(),
            lyric_track: String::new(),
            indexed_track: String::new(),
            played: String::new(),
            radio_for: String::new(),
            session: Vec::new(),
            smart_for: String::new(),
            radio_local_for: None,
            right_panel: true,
            lyrics_panel: true,
            karaoke_customise: false,
            viz: [crate::theme::VIZ_MIN_HEIGHT; crate::theme::VIZ_BARS],
            panel_viz: [crate::theme::PANEL_VIZ_MIN_HEIGHT; crate::theme::PANEL_VIZ_BARS],
            viz_windows: 0,
            viz_running: false,
            viz_stall: 0,
            viz_alpha: crate::theme::viz_opacity(crate::theme::VIZ_OPACITY_DEFAULT),
            viz_task: None,
            first_frame: false,
            mini_pending: false,
            pick_pending: None,
            floor_hold: None,
            opening,
            frames: 0,
            minimize_pending: false,
            probe_started: Instant::now(),
            probe_after: std::env::var("RILLUNE_PROBE_AFTER_MS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(1200),
            minimise_requests: 0,
            escape_presses: 0,
            devices_open: false,
            probe_frame: std::env::var("RILLUNE_PROBE_FRAME")
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(3),
            probe_settled: std::env::var_os("RILLUNE_PROBE_SETTLED").is_some(),
            mini: false,
            mini_lyrics: false,
            pre_mini: None,
            fullscreen: false,
            volume_memory: 0.,
            ticking: false,
            audio_pending: false,
            progress_bounds: std::array::from_fn(|_| {
                std::rc::Rc::new(std::cell::Cell::new(Bounds::default()))
            }),
            intensity_slider,
            brightness_slider,
            viz_opacity_slider,
            viz_sens_slider,
            viz_smooth_slider,
            effects,
            _subscriptions: subscriptions,
            devices: crate::audio::devices(),
            writable,
            window_active: true,
            media,
            palette_cache: std::cell::RefCell::new(None),
            save_task: None,
            shelf_offset: HashMap::new(),
            shelf_open: Default::default(),
            status_said: String::new(),
            engine_said: String::new(),
            viz_target: std::rc::Rc::new(std::cell::RefCell::new(vizlayer::VizTarget::default())),
            viz_layer: None,
            cover_tint: None,
            cover_tint_for: String::new(),
            update: Default::default(),
            cover_cache: std::cell::RefCell::new(HashMap::new()),
            system,
        };
        app.start_system(window, cx);
        app.status = notice;
        app.refresh();
        app.wake(cx);
        if std::env::var_os("RILLUNE_OFFLINE").is_some() {
            // A run that keeps to what is on this machine. Home fills itself from the
            // network, and a check that counts a seeded catalogue cannot have the
            // ground moving underneath it, so this is asked for before anything is
            // fetched.
            app.settings.offline = true;
        }
        if app.classic_bare() {
            app.home_deferred = true;
        } else {
            app.load_home(cx);
        }
        app.check_tools(cx);
        // A smoke run opens the search page with a query already in the box, so
        // a headless pass exercises the result shelves rather than an empty one.
        if let Ok(asked) = std::env::var("RILLUNE_SEEK") {
            let asked = asked.trim().to_string();
            if !asked.is_empty() {
                app.search
                    .update(cx, |field, cx| field.set_value(asked.clone(), window, cx));
                app.navigate(Page::Search, cx);
            }
        }
        // A capture run can ask what the text system actually resolved for the
        // shipped family. It is the only way to know the weights arrive as real
        // weights rather than one face drawn bold.
        if let Ok(report) = std::env::var("RILLUNE_FONTS") {
            let probe = |family: SharedString, weight: u16| -> f32 {
                let style = TextStyle {
                    font_family: family,
                    font_weight: FontWeight(f32::from(weight)),
                    font_size: px(16.).into(),
                    ..Default::default()
                };
                window
                    .text_system()
                    .layout_line(
                        "Rillune music player",
                        px(16.),
                        &[TextRun {
                            len: 20,
                            font: style.font(),
                            color: black(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                    .width
                    .into()
            };
            let found = serde_json::json!({
                "family": crate::fonts::FAMILY,
                "byWeight": {
                    "regular": probe(crate::fonts::FAMILY.into(), 400),
                    "medium": probe(crate::fonts::FAMILY.into(), 500),
                    "semibold": probe(crate::fonts::FAMILY.into(), 600),
                    "bold": probe(crate::fonts::FAMILY.into(), 700),
                },
                "byNamedFamily": {
                    "medium": probe("Inter Medium".into(), 500),
                    "semibold": probe("Inter SemiBold".into(), 600),
                    "bold": probe("Inter Bold".into(), 700),
                },
            });
            let _ = std::fs::write(report, found.to_string());
        }
        // A smoke run can also open Sound Lab, so the sliders and the ten bands
        // get rendered on a headless pass.
        if std::env::var("RILLUNE_SOUND").is_ok() {
            app.modal = Modal::Sound;
        }
        // A smoke run can also raise a message, so the droplet is drawn and its
        // own clock runs without anyone having to drop a file.
        // …and Settings, so both the wide and the stacked navigation get drawn.
        if std::env::var("RILLUNE_SETTINGS").is_ok() {
            app.settings_open = true;
        }
        // …and the keyboard sheet, so the keycaps are drawn and measured.
        // A smoke run can press one of these buttons a set number of times, which is how
        // a check sees that the button which opens a panel also closes it. The panels are
        // where the app keeps its own state, so the count is all that matters.
        if let Some(count) = std::env::var("RILLUNE_TOGGLE_SETTINGS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
        {
            for _ in 0..count {
                app.toggle_settings();
            }
        }
        if let Some(count) = std::env::var("RILLUNE_TOGGLE_LYRICS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
        {
            for _ in 0..count {
                app.toggle_now_playing("np-lyrics");
            }
        }
        // …and can press Escape a set number of times, which is how a check sees that
        // Escape really does put away what is in front of the listener.
        if let Some(count) = std::env::var("RILLUNE_ESCAPE")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
        {
            // Pressed on the frames after the window is up, not here: a listener presses
            // Escape once the page in front of them exists, and a check that presses
            // before the window is built is measuring the order of the hooks instead.
            app.escape_presses = count;
        }
        // …and can ask for the window to be minimised, which is how the minimise button
        // is checked against what the compositor actually does to the window.
        if std::env::var_os("RILLUNE_MINIMIZE").is_some() {
            app.minimize_pending = true;
        }
        if std::env::var("RILLUNE_KEYS").is_ok() {
            app.modal = Modal::Keys;
        }
        // …and Riff's karaoke. Smoke runs also fill in timed words so the part
        // of the surface that follows the song is drawn, not just its frame.
        // A smoke run can also move the theme sliders, so the palette is painted
        // from a non-default intensity and brightness without anyone dragging.
        if let Ok(value) = std::env::var("RILLUNE_THEME") {
            let (intensity, brightness) = value.split_once(':').unwrap_or(("0", "100"));
            app.settings.theme_intensity = intensity.parse().unwrap_or(85);
            app.settings.theme_brightness = brightness.parse().unwrap_or(20);
        }
        if let Ok(query) = std::env::var("RILLUNE_QUERY") {
            // A run that starts with words already typed, so a check can see what the
            // listener would be offered while typing.
            app.search
                .update(cx, |input, cx| input.set_value(query.clone(), window, cx));
            app.suggestions = !query.is_empty();
            // The field is filled without a keystroke, so the look that a keystroke
            // would start has to be started here as well.
            app.search_deadline =
                Some(Instant::now() + Duration::from_millis(crate::theme::SEARCH_SETTLE_MS));
            app.searching = !query.is_empty();
            app.wake(cx);
        }
        // A smoke run can work a control the way the settings page does, through the same
        // handler a click goes to. This is how a check finds out whether a control changes
        // something rather than only drawing itself.
        const CHOSEN: [(&str, &[&str]); 10] = [
            (
                "theme",
                &["Rillune", "Amp", "Columns", "Detailed", "Minimal", "Dark", "Light"],
            ),
            (
                "palette",
                &["Classic", "Tonal spot", "Expressive", "Vibrant", "Neutral"],
            ),
            ("vizstyle", &["Bars", "Wave"]),
            (
                "panel",
                &["340", "420", "520", "Comfortable", "Roomy", "Wide"],
            ),
            ("recommendation", &["Familiar", "Balanced", "Discovery"]),
            (
                "lyricssource",
                &["auto", "lrclib", "ytmusic", "tidal", "netease", "kugou", "musixmatch"],
            ),
            ("translateto", &["en", "es", "fr", "de", "pt", "ru", "ja", "ar"]),
            ("source", &[crate::provider::MUSIC, "SoundCloud"]),
            (
                "cookies",
                &["None", "Chrome", "Firefox", "Edge", "Brave", "Safari"],
            ),
            ("cache", &["128", "256", "512", "1024"]),
        ];
        const SWITCHED: [&str; 7] = [
            "autoplay",
            "motion",
            "offline",
            "sidebar",
            "tint",
            "devices",
            "autotranslate",
        ];
        for pair in std::env::var("RILLUNE_CHOOSE")
            .unwrap_or_default()
            .split(';')
        {
            let Some((group, wanted)) = pair.split_once(':') else {
                continue;
            };
            for (name, values) in CHOSEN {
                if name != group {
                    continue;
                }
                for choice in values {
                    if *choice == wanted {
                        app.choose_setting(name, choice, window, cx);
                        break;
                    }
                }
            }
        }
        for pair in std::env::var("RILLUNE_TOGGLE")
            .unwrap_or_default()
            .split(';')
        {
            let Some((name, state)) = pair.split_once(':') else {
                continue;
            };
            for id in SWITCHED {
                if id == name {
                    app.set_toggle(id, state == "1", cx);
                }
            }
        }
        // A smoke run can open the sound card and move its sliders, so a check can see
        // that the card reaches the settings the audio engine is told about.
        if std::env::var("RILLUNE_SOUND").is_ok() {
            app.modal = Modal::Sound;
        }
        for pair in std::env::var("RILLUNE_EFFECTS")
            .unwrap_or_default()
            .split(';')
        {
            let Some((name, asked)) = pair.split_once('=') else {
                continue;
            };
            let Ok(value) = asked.parse::<f32>() else {
                continue;
            };
            let slot = match name {
                "speed" => Some(0),
                "pitch" => Some(1),
                "reverb" => Some(2),
                "echo" => Some(3),
                "distortion" => Some(4),
                "crossfade" => Some(5),
                _ => name
                    .strip_prefix("eq")
                    .and_then(|band| band.parse::<usize>().ok())
                    .filter(|band| *band < 10)
                    .map(|band| band + 6),
            };
            let Some(slot) = slot else { continue };
            match slot {
                0 => app.settings.speed = value,
                1 => app.settings.pitch = value,
                2 => app.settings.reverb = value,
                3 => app.settings.echo = value,
                4 => app.settings.distortion = value,
                5 => app.settings.crossfade = value,
                band => app.settings.eq[band - 6] = value,
            }
            app.effects[slot].update(cx, |slider, cx| {
                slider.set_value(value, window, cx);
            });
            app.apply_audio(cx);
        }
        // A probe answers from the frame loop, and a window with nothing to draw stops
        // drawing frames — a page that settles early may never be asked to draw again. So a
        // probe run is woken until it has answered; a listener's window is left alone.
        if std::env::var_os("RILLUNE_STATE").is_some() {
            let owner = cx.entity().clone();
            let every = app.probe_after.max(200);
            cx.spawn(async move |_, cx| {
                loop {
                    gpui::Timer::after(Duration::from_millis(every)).await;
                    let Ok(_) = owner.update(cx, |_, cx| {
                        cx.notify();
                    }) else {
                        break;
                    };
                }
            })
            .detach();
        }
        // A smoke run can ask how many frames the app drew while it sat idle. The answer
        // comes from a timer rather than from the frame loop, precisely because an idle
        // app stops drawing frames and a frame hook would never get to answer.
        if let Ok(report) = std::env::var("RILLUNE_WATCH") {
            let ms = std::env::var("RILLUNE_WATCH_MS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(5000);
            let started = app.frames;
            let owner = cx.entity().clone();
            cx.spawn(async move |_, cx| {
                gpui::Timer::after(Duration::from_millis(ms)).await;
                let _ = owner.update(cx, |this, _| {
                    let seconds = ms as f64 / 1000.;
                    let drawn = this.frames - started;
                    let _ = std::fs::write(
                        &report,
                        serde_json::json!({
                            "frames": drawn,
                            "seconds": seconds,
                            "framesPerSecond": drawn as f64 / seconds,
                        })
                        .to_string(),
                    );
                    std::process::exit(0);
                });
            })
            .detach();
        }
        if let Ok(asked) = std::env::var("RILLUNE_DESKTOP") {
            // A smoke run can set any of the desktop's own preferences, as JSON, for
            // the session; nothing it sets is saved unless a control saves it later.
            if let (Ok(serde_json::Value::Object(over)), Ok(serde_json::Value::Object(mut base))) = (
                serde_json::from_str::<serde_json::Value>(&asked),
                serde_json::to_value(&app.desktop),
            ) {
                base.extend(over);
                if let Ok(merged) = serde_json::from_value::<desktop::Desktop>(serde_json::Value::Object(base)) {
                    app.desktop = merged.repaired();
                    desktop::set_scale(app.desktop.scale());
                }
            }
        }
        if let Some(down) = std::env::var("RILLUNE_SETTINGS_SCROLL")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
        {
            // A smoke run can look further down the settings page than the first screen.
            app.scroll_settings.set_offset(point(px(0.), px(-down)));
        }
        if let Some(tab) = std::env::var("RILLUNE_SETTINGS_TAB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
        {
            app.settings_tab = tab;
        }
        if let Ok(name) = std::env::var("RILLUNE_LOOK") {
            // Which of the three looks a smoke run should be drawn in.
            app.settings.theme = name;
        }
        if std::env::var("RILLUNE_MINI").is_ok() {
            // Go through the key, so a smoke run resizes the window the way a
            // person pressing P does instead of only pretending to be small.
            app.mini_pending = true;
            app.mini_lyrics = std::env::var("RILLUNE_MINI_LYRICS").is_ok();
        }
        // The three panel-visualizer sliders can be moved for a smoke run, so the
        // bars can be seen at their faintest, their loudest and their most glassy.
        if let Ok(value) = std::env::var("RILLUNE_VIZ") {
            let parts: Vec<i32> = value.split(':').filter_map(|p| p.parse().ok()).collect();
            if parts.len() == 3 {
                app.settings.panel_viz_opacity = parts[0];
                app.settings.panel_viz_sens = parts[1];
                app.settings.panel_viz_smooth = parts[2];
                for (slider, value) in [
                    (&app.viz_opacity_slider, parts[0]),
                    (&app.viz_sens_slider, parts[1]),
                    (&app.viz_smooth_slider, parts[2]),
                ] {
                    slider.update(cx, |state, cx| {
                        state.set_value(value as f32, window, cx);
                    });
                }
            }
        }
        if std::env::var("RILLUNE_PICK").is_ok() {
            // A smoke run opens the add-to-playlist dialog over a real song, so the
            // dialog is drawn and clicked the way a listener meets it.
            let mut song = app.rows.first().cloned().unwrap_or_default();
            if song.title.is_empty() {
                song.id = "smoke-song".into();
                song.title = "Sample song".into();
                song.artist = "Rillune".into();
            }
            app.modal = Modal::AddToPlaylist(song);
        }
        if std::env::var("RILLUNE_KARAOKE").is_ok() {
            app.fullscreen = true;
            // The three switches on the karaoke surface can be moved for a smoke
            // run, so the bars can be seen to step out from behind the words.
            if std::env::var("RILLUNE_KARAOKE_VIZ").is_ok_and(|value| value == "off") {
                app.settings.karaoke_visualizer = false;
            }
            if std::env::var("RILLUNE_KARAOKE_VIZ_WORDS").is_ok_and(|value| value == "off") {
                app.settings.karaoke_visualizer_lyrics = false;
            }
            if let Ok(value) = std::env::var("RILLUNE_KARAOKE_VIZ_OPACITY") {
                app.settings.karaoke_visualizer_opacity =
                    value.parse().unwrap_or(crate::theme::VIZ_OPACITY_DEFAULT);
            }
            if std::env::var("RILLUNE_KARAOKE_PANEL").is_ok() {
                app.karaoke_customise = true;
            }
            app.lyrics = Lyrics {
                lines: (0..7)
                    .map(|i| (f64::from(i) * 4.0, format!("Line {} of the song", i + 1)))
                    .collect(),
                synchronized: true,
                credit: "Smoke".into(),
                words: (0..7)
                    .map(|line| {
                        (0..4)
                            .map(|word| {
                                (
                                    f64::from(line) * 4.0 + f64::from(word),
                                    format!("word{}{}", line + 1, word + 1),
                                )
                            })
                            .collect()
                    })
                    .collect(),
                instrumental: false,
            };
        }
        // A queue to look at, and the page to look at it from, so the playback
        // queue and its drag rows can be opened from a cold start in a smoke run.
        if let Ok(rows) = std::env::var("RILLUNE_QUEUE") {
            let count: usize = rows.parse().unwrap_or(6);
            let queue = Arc::make_mut(&mut app.state.queue);
            queue.tracks = (0..count)
                .map(|index| Track {
                    id: format!("smoke-{index}"),
                    title: format!("Queued song {}", index + 1),
                    artist: "Rillune".into(),
                    duration: 180. + f64::from(index as u32) * 7.,
                    ..Track::default()
                })
                .collect();
            queue.current = count.checked_sub(2);
        }
        // A smoke run can name one song (`id|title|artist|seconds`) and have its lyrics
        // looked up the way starting it would, so the chain of lyrics services is seen
        // working inside the app rather than only in tests.
        if let Ok(song) = std::env::var("RILLUNE_LYRICS_FOR") {
            let parts: Vec<&str> = song.split('|').collect();
            if parts.len() == 4 {
                let track = Track {
                    id: parts[0].into(),
                    title: parts[1].into(),
                    artist: parts[2].into(),
                    duration: parts[3].parse().unwrap_or(0.),
                    source: crate::provider::MUSIC.into(),
                    ..Track::default()
                };
                let queue = Arc::make_mut(&mut app.state.queue);
                queue.tracks = vec![track.clone()];
                queue.current = Some(0);
                app.load_lyrics(&track);
            }
        }
        if let Ok(page) = std::env::var("RILLUNE_PAGE") {
            app.page = match page.as_str() {
                "queue" => Page::Queue,
                "search" => Page::Search,
                "library" => Page::Library,
                "liked" => Page::Liked,
                "history" => Page::History,
                "stats" => Page::Stats,
                "artists" => Page::Artists,
                name if name.starts_with("playlist=") => {
                    Page::Playlist(name["playlist=".len()..].parse().unwrap_or(0))
                }
                "albums" => Page::Albums,
                name if name.starts_with("artist:") => Page::Group {
                    kind: "Artist",
                    name: name["artist=".len()..].to_string(),
                },
                name if name.starts_with("album:") => Page::Group {
                    kind: "Album",
                    name: name["album=".len()..].to_string(),
                },
                _ => Page::Home,
            };
        }
        if let Ok(rows) = std::env::var("RILLUNE_OFFSET") {
            // A smoke run can start partway into a long list, which is how the page
            // after the first is checked without a pointer.
            app.offset = rows.parse().unwrap_or(0);
        }
        if std::env::var_os("RILLUNE_PAGE").is_some()
            || std::env::var_os("RILLUNE_OFFSET").is_some()
        {
            // A page asked for by name has to be filled before the first frame: the
            // list is read when the page is entered, and these hooks set it directly.
            app.visit += 1;
            app.refresh();
        }
        // A smoke run can ask the player to start. The local radio acts while music is
        // moving, so this is how its behaviour is checked over a queue that is really
        // playing rather than one imagined.
        // Coming back from the classic window, or asked to by a smoke run.
        let resumed = std::env::args().any(|a| a == "--resume") && app.state.queue.resume_playing;
        if std::env::var_os("RILLUNE_PLAY").is_some() || resumed {
            app.command(Command::Play, cx);
        }
        // The song left in the player at the last quit has its words found now,
        // rather than only after the next song starts.
        if app.wants_lyrics() {
            app.reload_lyrics();
        }
        app.wake(cx);
        if let Ok(message) = std::env::var("RILLUNE_TOAST") {
            app.say(message, ToastKind::Info, cx);
        }
        app
    }
    fn tools(&self) -> Tools {
        Tools::discover(&self.settings.yt_dlp, &self.settings.ffmpeg)
            .with_cookies(&self.settings.cookies)
    }
    /// Riff's `checkToolsStatus` on startup: when a tool is missing the download
    /// begins straight away and its progress modal takes over the window.
    fn check_tools(&mut self, cx: &mut Context<Self>) {
        let tools = self.tools();
        let setup = crate::tools::fresh(
            &self.tools_setup,
            tools.yt_dlp.is_file(),
            tools.ffmpeg.is_file(),
        );
        self.tools_ready = setup.ready();
        if self.tools_ready {
            return;
        }
        self.welcome_pending = matches!(self.modal, Modal::Welcome);
        self.modal = Modal::Tools;
        self.start_tools(cx);
    }
    fn start_tools(&mut self, cx: &mut Context<Self>) {
        let tools = self.tools();
        crate::tools::restart(
            &self.tools_setup,
            tools.yt_dlp.is_file(),
            tools.ffmpeg.is_file(),
        );
        self.tool_version = self.tool_worker.submit(tools);
        self.wake(cx);
        cx.notify();
    }
    fn tool_status_text(&self) -> String {
        let setup = self
            .tools_setup
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if setup.ready() {
            "Installed".into()
        } else if setup.status == crate::tools::Status::Error {
            "Download failed".into()
        } else {
            format!(
                "downloading {} {}%",
                if setup.tool.is_empty() {
                    "tools"
                } else {
                    &setup.tool
                },
                setup.percent
            )
        }
    }
    /// The folder Riff would call its download directory: the picker's choice when
    /// one is saved, the user's Downloads folder otherwise.
    fn download_folder(&self) -> PathBuf {
        download::folder(&self.settings.downloads)
    }
    fn download_text(&self) -> String {
        match self.download_keys.len() {
            0 => "Nothing downloading".into(),
            1 => "1 download running".into(),
            n => format!("{n} downloads running"),
        }
    }
    /// Riff's `/api/download`: hand the track to the download thread. The file it
    /// writes joins the library when the report comes back.
    fn start_download(&mut self, track: Track, cx: &mut Context<Self>) {
        let Some(request) =
            download::request_for(&track, &self.download_format, &self.download_quality)
        else {
            self.status = "Only streamed tracks can be downloaded.".into();
            cx.notify();
            return;
        };
        let key = request.key();
        if self.download_keys.contains(&key) {
            self.status = "That track is already downloading.".into();
            cx.notify();
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.download_keys.insert(key.clone());
        self.download_stops.insert(key.clone(), stop.clone());
        let job = download::Job {
            tools: self.tools(),
            request,
            downloads: self.download_folder(),
            database: self.data.join("library.sqlite"),
            covers: self.data.join("covers"),
            cancel: stop,
        };
        if self.download_asked.send(job).is_err() {
            self.download_keys.remove(&key);
            self.download_stops.remove(&key);
            self.status = "The download thread stopped. Restart Rillune.".into();
        } else {
            self.status = format!(
                "Downloading {}. Files go to {}.",
                track.title,
                self.download_folder().display()
            );
        }
        self.wake(cx);
        cx.notify();
    }
    fn cancel_download(&mut self, track: &Track, cx: &mut Context<Self>) {
        if let Some(request) =
            download::request_for(track, &self.download_format, &self.download_quality)
            && let Some(stop) = self.download_stops.get(&request.key())
        {
            stop.store(true, Ordering::Relaxed);
            self.status = "Cancelling that download.".into();
        }
        cx.notify();
    }
    /// A player that opens where it was left feels like an app rather than a
    /// program. The rectangle is noted every frame and written half a second after
    /// it last changed, so dragging or maximising does not hammer the store, and so
    /// a window that is merely sitting there costs nothing. A maximised or full
    /// screen window gives up the size it would go back to, which is the size worth
    /// keeping.
    fn remember_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The mini card and fullscreen lyrics borrow the window; the size worth
        // opening at next time is the one the listener chose.
        if self.mini || self.fullscreen {
            return;
        }
        let bounds = window.window_bounds().get_bounds();
        let seen = [
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        ];
        self.window_seen = seen;
        if seen == self.settings.window || self.remembering {
            return;
        }
        self.remembering = true;
        let owner = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            gpui::Timer::after(Duration::from_millis(500)).await;
            let _ = owner.update(cx, |this, _| {
                if this.window_seen != this.settings.window {
                    this.settings.window = this.window_seen;
                    this.save();
                }
                this.remembering = false;
            });
        })
        .detach();
    }
    fn save(&self) {
        if !self.writable {
            return;
        }
        if let Err(e) = self
            .store
            .save_state("settings", &self.settings)
            .and_then(|_| self.store.save_state("queue", self.state.queue.as_ref()))
        {
            eprintln!("Rillune persistence: {e}");
        }
    }
    fn apply_audio(&mut self, cx: &mut Context<Self>) {
        let _ = self.engine.send(Command::Settings(self.settings.clone()));
        self.save();
        self.wake(cx);
        cx.notify();
    }
    /// Brings in an M3U or JSON playlist file as a new playlist.
    fn import_playlist_file(&mut self, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new().add_filter("Playlists", &["m3u", "m3u8", "json"]);
        self.ask_file(dialog, cx, |app, path, cx| app.read_playlist_file(path, cx));
    }
    fn read_playlist_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let read = if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            crate::imports::json(&path)
        } else {
            crate::imports::m3u(&path)
        };
        match read.and_then(|(name, tracks)| {
            let mut name = name;
            let mut n = 2;
            while self.playlists.iter().any(|(_, existing)| existing.eq_ignore_ascii_case(&name)) {
                name = format!("{} ({n})", name.trim_end_matches(|c: char| c == ')' || c.is_ascii_digit() || c == '(' || c == ' '));
                n += 1;
            }
            let count = tracks.len();
            self.store.save_playlist(None, &name, &tracks).map(|id| (id, name, count))
        }) {
            Ok((id, name, count)) => {
                self.modal = Modal::None;
                self.say(format!("Imported {name}: {count} songs."), ToastKind::Success, cx);
                self.refresh();
                self.navigate(Page::Playlist(id), cx);
            }
            Err(e) => self.say(e.to_string(), ToastKind::Error, cx),
        }
        cx.notify();
    }
    /// Saves a playlist as an M3U or JSON file, whichever ending the listener chose.
    fn export_playlist(&mut self, id: i64, cx: &mut Context<Self>) {
        let name = self
            .playlists
            .iter()
            .find(|(stored, _)| *stored == id)
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| "Playlist".into());
        let dialog = rfd::AsyncFileDialog::new()
            .set_file_name(format!("{name}.m3u8"))
            .add_filter("M3U playlist", &["m3u8", "m3u"])
            .add_filter("JSON playlist", &["json"]);
        self.ask(async move { dialog.save_file().await }, cx, move |app, file, cx| {
            app.write_playlist_file(id, &name, file.path(), cx)
        });
    }
    fn write_playlist_file(&mut self, id: i64, name: &str, path: &std::path::Path, cx: &mut Context<Self>) {
        let tracks = self.store.playlist(id).unwrap_or_default();
        let written = if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
            crate::imports::write_json(path, name, &tracks)
        } else {
            crate::imports::write_m3u(path, &tracks)
        };
        match written {
            Ok(()) => self.say(format!("Saved {} songs to {}.", tracks.len(), path.display()), ToastKind::Success, cx),
            Err(e) => self.say(e.to_string(), ToastKind::Error, cx),
        }
        cx.notify();
    }
    /// Works out the current cover's colour once per song, on a background thread.
    fn request_cover_tint(&mut self, cx: &mut Context<Self>) {
        // Only the Rillune skin colours itself from the cover.
        if crate::theme::skin(&self.settings.theme) != crate::theme::Skin::Rillune {
            return;
        }
        let Some(track) = self.state.queue.current().cloned() else { return };
        if self.cover_tint_for == track.id {
            return;
        }
        let Some(path) = track.cover.clone().or_else(|| self.stored_cover(&track.id)) else {
            return;
        };
        self.cover_tint_for = track.id.clone();
        let id = track.id.clone();
        cx.spawn(async move |this, cx| {
            let colour = cx
                .background_executor()
                .spawn(async move { crate::library::cover_colour(&path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(colour) = colour {
                    app.cover_tint = Some((id, colour));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    /// The current cover's colour, if it has been worked out for the song on show.
    pub(super) fn cover_colour(&self) -> Option<Hsla> {
        let current = self.state.queue.current()?;
        // On a light page the cover's colour is lifted toward white, so the panel
        // and the play bar take a pastel of it rather than a muddy wash.
        let light = self.light();
        self.cover_tint
            .as_ref()
            .filter(|(id, _)| *id == current.id)
            .map(|(_, c)| {
                let c = if light { crate::theme::blend(*c, 0xFFFFFF, 0.6) } else { *c };
                rgb(c).into()
            })
    }
    /// Sets every effect and band from a preset, sliders included.
    fn apply_preset(&mut self, preset: crate::model::Preset, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.speed = preset.speed.clamp(0.5, 1.75);
        self.settings.pitch = preset.pitch.clamp(-12., 12.);
        self.settings.link_pitch = false;
        self.settings.reverb = preset.reverb.clamp(0., 1.);
        self.settings.echo = preset.echo.clamp(0., 1.);
        self.settings.distortion = preset.distortion.clamp(0., 1.);
        for (i, band) in preset.eq.iter().enumerate() {
            self.settings.eq[i] = band.clamp(-12., 12.);
        }
        let values = [
            self.settings.speed,
            self.settings.pitch,
            self.settings.reverb,
            self.settings.echo,
            self.settings.distortion,
            self.settings.crossfade,
        ];
        for (i, slider) in self.effects.clone().iter().enumerate() {
            let value = if i < 6 { values[i] } else { self.settings.eq[i - 6] };
            slider.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        self.status = format!("{} preset.", preset.name);
        self.apply_audio(cx);
    }
    /// What a slider does while it is dragged: the sound changes at once, the
    /// settings are written once the hand has stopped.
    fn apply_audio_live(&mut self, cx: &mut Context<Self>) {
        let _ = self.engine.send(Command::Settings(self.settings.clone()));
        self.save_soon(cx);
        self.wake(cx);
        cx.notify();
    }
    /// Writes the settings a moment from now, folding every change in between into
    /// one write.
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        if self.save_task.is_some() {
            return;
        }
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |app, _| {
                app.save_task = None;
                app.save();
            });
        }));
    }
    fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        match self.engine.send(command) {
            Ok(()) => {
                self.audio_pending = true;
                self.wake(cx)
            }
            Err(e) => self.status = e.to_string(),
        }
        cx.notify();
    }
    fn wake(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                gpui::Timer::after(Duration::from_millis(100)).await;
                let active = this
                    .update(cx, |app, cx| {
                        let active = app.poll(cx);
                        if !active {
                            app.ticking = false;
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
    }
    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        if self
            .suggestions_until
            .is_some_and(|at| Instant::now() >= at)
        {
            self.suggestions_until = None;
            self.suggestions = false;
            changed = true;
        }
        if self.search_deadline.is_some_and(|at| Instant::now() >= at) {
            self.search_deadline = None;
            let query = self.search.read(cx).value().to_string();
            if query.is_empty() {
                self.results.clear();
                self.cards.clear();
                self.searching = false;
            } else {
                self.results = self
                    .store
                    .page(&query, "", "Title", 0, 80)
                    .unwrap_or_default();
                if !self.settings.offline && self.source != "Local" {
                    self.cards.clear();
                    if self.source == provider::MUSIC || self.source == crate::source::tidal::SOURCE {
                        self.card_version = self
                            .card_worker
                            .submit((query.clone(), self.source.clone()));
                    }
                    self.search_version = self
                        .searcher
                        .submit((self.tools(), Fetch::Search(query, self.source.clone())));
                    self.searching = true;
                } else {
                    self.searching = false;
                    self.refresh();
                }
            }
            changed = true;
        }
        while let Ok((v, result)) = self.browse_results.try_recv() {
            if v != self.remote_version {
                continue;
            }
            self.remote_loading = false;
            match result {
                Ok(page) => {
                    let mut cards: Vec<crate::source::Card> =
                        page.shelves.iter().flat_map(|s| s.cards.clone()).collect();
                    cards.push(crate::source::Card {
                        kind: page.kind,
                        id: page.id.clone(),
                        title: page.title.clone(),
                        subtitle: String::new(),
                        thumbnail: page.thumbnail.clone(),
                        track: None,
                    });
                    let tracks = page.tracks.clone();
                    self.remote = Some(page);
                    self.request_card_art(&cards);
                    self.request_art(tracks);
                    self.refresh();
                }
                Err(e) => {
                    self.remote_error = e;
                    self.remote_for.clear();
                }
            }
            changed = true;
        }
        while let Ok((id, path)) = self.card_art_results.try_recv() {
            self.card_art_pending.remove(&id);
            if let Some(path) = path {
                self.card_art.insert(id, path);
                changed = true;
            }
        }
        while let Ok((v, result)) = self.card_results.try_recv() {
            if v != self.card_version {
                continue;
            }
            if let Ok(cards) = result {
                self.request_card_art(&cards);
                self.cards = cards;
            }
            changed = true;
        }
        while let Ok((v, result)) = self.shelf_results.try_recv() {
            if v != self.shelf_version {
                continue;
            }
            if let Ok(shelves) = result {
                let cards: Vec<crate::source::Card> =
                    shelves.iter().flat_map(|s| s.cards.clone()).collect();
                self.request_card_art(&cards);
                self.home_shelves = shelves;
            }
            changed = true;
        }
        while let Ok((version, result)) = self.search_results.try_recv() {
            if version != self.search_version {
                continue;
            }
            self.searching = false;
            match result {
                Ok(tracks) => {
                    if self.importing_playlist {
                        let name = self.name.read(cx).value().to_string();
                        match self.store.save_playlist(
                            None,
                            if name.trim().is_empty() {
                                "Imported playlist"
                            } else {
                                &name
                            },
                            &tracks,
                        ) {
                            Ok(_) => {
                                self.status = if tracks.iter().any(|t| crate::imports::imported(&t.source))
                                {
                                    format!(
                                        "Imported {} public titles. Playback uses matched YouTube recordings.",
                                        tracks.len()
                                    )
                                } else {
                                    format!("Imported {} songs", tracks.len())
                                };
                                self.modal = Modal::None;
                                self.refresh();
                            }
                            Err(e) => self.status = e.to_string(),
                        }
                        self.importing_playlist = false;
                    } else {
                        let mut ids: HashSet<_> =
                            self.results.iter().map(|t| t.id.clone()).collect();
                        let fresh: Vec<Track> = tracks
                            .into_iter()
                            .filter(|t| ids.insert(t.id.clone()))
                            .collect();
                        for saved in self.store.ingest_all(&fresh).unwrap_or_default() {
                            if !saved.blocked {
                                self.results.push(saved)
                            }
                        }
                        self.request_art(self.results.iter().take(12).cloned().collect());
                        if self.page == Page::Search {
                            self.rows = self.results.clone();
                        }
                    }
                }
                Err(e) => {
                    self.status = e;
                    self.importing_playlist = false;
                }
            }
            changed = true;
        }
        while let Ok((version, result)) = self.home_results.try_recv() {
            if version != self.home_version {
                continue;
            }
            self.home_loading = false;
            match result {
                Ok(tracks) => {
                    self.home = tracks
                        .into_iter()
                        .filter(|t| {
                            !self
                                .settings
                                .blocked_artists
                                .iter()
                                .any(|a| a.eq_ignore_ascii_case(&t.artist))
                        })
                        .collect();
                    self.home = self.store.ingest_all(&self.home).unwrap_or_default();
                    self.home.retain(|t| !t.blocked);
                    self.request_art(self.home.iter().take(12).cloned().collect());
                    // The rest of the Made for you shelf fetches its pictures the way
                    // other cards do, one at a time as they arrive.
                    let cards: Vec<crate::source::Card> = self
                        .home
                        .iter()
                        .skip(12)
                        .take(28)
                        .map(|t| crate::source::Card {
                            kind: crate::source::Kind::Song,
                            id: t.id.clone(),
                            thumbnail: t.thumbnail.clone(),
                            ..Default::default()
                        })
                        .collect();
                    self.request_card_art(&cards);
                    if self.page == Page::Home {
                        self.rows = self.home.clone();
                    }
                }
                Err(e) => self.status = e,
            }
            changed = true;
        }
        while let Ok((version, result)) = self.radio_results.try_recv() {
            if version != self.radio_version {
                continue;
            }
            self.radio_loading = false;
            if let Ok(tracks) = result {
                let added = self.append_radio(tracks);
                if added > 0 {
                    self.audio_pending = true;
                }
            }
            changed = true;
        }
        while let Ok((_, result)) = self.import_results.try_recv() {
            self.importing = false;
            self.status = match result {
                Ok((visited, added, failed)) => format!(
                    "Imported {added} updated songs · {visited} files checked · {failed} unreadable"
                ),
                Err(e) => e,
            };
            self.refresh();
            changed = true;
        }
        while let Ok((version, result)) = self.lyric_results.try_recv() {
            if version != self.lyric_version {
                continue;
            }
            self.lyric_loading = false;
            match result {
                Ok(l) => {
                    self.lyrics = l;
                    // Lines timed without words still light word by word.
                    let length = self.state.duration as f64;
                    self.lyrics.estimate_words(length);
                    if self.settings.auto_translate && !self.lyrics.lines.is_empty() {
                        self.translation_shown = true;
                        self.request_translation();
                    }
                }
                Err(e) => {
                    self.lyrics = Lyrics::default();
                    if self.lyrics_panel {
                        self.status = e
                    }
                }
            }
            changed = true;
        }
        while let Ok((version, result)) = self.translate_results.try_recv() {
            if version != self.translate_version {
                continue;
            }
            self.translating = false;
            match result {
                Ok(t) if t.same_language(&self.settings.translate_to) => {
                    self.translation_shown = false;
                    self.status = format!(
                        "These lyrics are already in {}.",
                        lyrics::translate::language_name(&self.settings.translate_to)
                    );
                }
                Ok(t) => {
                    if !t.note.is_empty() {
                        self.status = t.note.clone();
                    }
                    self.translation = Some(t);
                }
                Err(e) => {
                    self.translation_shown = false;
                    if self.lyrics_panel {
                        self.status = e
                    }
                }
            }
            changed = true;
        }
        while let Ok((version, tracks)) = self.art_results.try_recv() {
            if version != self.art_version {
                continue;
            }
            self.art_loading = false;
            for t in self.store.ingest_all(&tracks).unwrap_or_default() {
                for list in [
                    &mut self.rows,
                    &mut self.results,
                    &mut self.home,
                    &mut self.recent,
                ] {
                    if let Some(entry) = list.iter_mut().find(|e| e.id == t.id) {
                        entry.cover = t.cover.clone();
                    }
                }
            }
            changed = true;
        }
        while let Ok((v, result)) = self.spotify_results.try_recv() {
            if v != self.spotify_version {
                continue;
            }
            self.spotify_busy = false;
            match result {
                Ok(account) => {
                    let who = if account.name.is_empty() { "your account".to_string() } else { account.name.clone() };
                    self.say(format!("Signed in to Spotify as {who}."), ToastKind::Success, cx);
                }
                Err(error) => self.say(error, ToastKind::Error, cx),
            }
            changed = true;
        }
        while let Ok((v, result)) = self.tidal_results.try_recv() {
            if v != self.tidal_version {
                continue;
            }
            match result {
                Ok(TidalDone::Code(code)) => {
                    self.tidal_message = format!(
                        "Confirm the code {} in your browser. Rillune is waiting for TIDAL.",
                        code.user_code
                    );
                    cx.open_url(&code.link);
                    let id = self.settings.tidal_client.clone();
                    let secret = self.settings.tidal_secret.clone();
                    self.tidal_code = Some(code.clone());
                    self.tidal_version = self.tidal_worker.submit(TidalJob::Wait(id, secret, code));
                }
                Ok(TidalDone::Account(account)) => {
                    self.tidal_busy = false;
                    self.tidal_code = None;
                    self.tidal_message.clear();
                    let who = if account.name.is_empty() {
                        "your account".to_string()
                    } else {
                        account.name.clone()
                    };
                    self.say(format!("Signed in to TIDAL as {who}."), ToastKind::Success, cx);
                    if matches!(self.modal, Modal::Tidal) {
                        self.modal = Modal::None;
                    }
                    self.apply_audio(cx);
                }
                Err(error) => {
                    self.tidal_busy = false;
                    self.tidal_code = None;
                    self.tidal_message = error.clone();
                    self.say(error, ToastKind::Error, cx);
                }
            }
            changed = true;
        }
        while let Ok((_, result)) = self.tool_results.try_recv() {
            let setup = self
                .tools_setup
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            self.tools_ready = setup.ready();
            if self.tools_ready {
                self.status = "Tools ready. Streaming and downloads are unlocked.".into();
                if matches!(self.modal, Modal::Tools) {
                    self.modal = if self.welcome_pending {
                        self.welcome_pending = false;
                        Modal::Welcome
                    } else {
                        Modal::None
                    };
                }
            } else if let Err(error) = result {
                self.status = format!("Download failed. {error}");
                self.say(format!("Download failed. {error}"), ToastKind::Error, cx);
            }
            self.tool_percent = setup.percent;
            self.tool_name = setup.tool.clone();
            changed = true;
        }
        while let Ok(report) = self.download_results.try_recv() {
            self.download_keys.remove(&report.key);
            self.download_stops.remove(&report.key);
            // Riff answers a finished download with a droplet as well as a line
            // in the notice strip: green when the file is on disk, red when it
            // is not, and plain news when the song was already there.
            let (message, kind) = match report.result {
                Ok(outcome) => {
                    if outcome.already {
                        (
                            format!("{} was already downloaded.", report.label),
                            ToastKind::Info,
                        )
                    } else {
                        (
                            format!("Saved {} to {}.", report.label, outcome.path.display()),
                            ToastKind::Success,
                        )
                    }
                }
                Err(error) => (format!("Download failed. {error}"), ToastKind::Error),
            };
            self.status = message.clone();
            self.say(message, kind, cx);
            self.refresh();
            changed = true;
        }
        let setup = self
            .tools_setup
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if setup.status == crate::tools::Status::Downloading {
            changed = true;
            if setup.percent != self.tool_percent || setup.tool != self.tool_name {
                self.tool_percent = setup.percent;
                self.tool_name = setup.tool.clone();
                cx.notify();
            }
        }
        let state = self.engine.state();
        if state.revision != self.state.revision {
            let old = self.state.queue.current().map(|t| t.id.clone());
            // While a song plays the engine reports about five times a second, and
            // most reports only move the clock. The window is redrawn when something
            // a listener can see has changed: a new second on the clock, playing or
            // paused, loading, a message, or the queue itself.
            let visible = state.playing != self.state.playing
                || state.loading != self.state.loading
                || state.status != self.state.status
                || state.crossfading != self.state.crossfading
                || state.device != self.state.device
                || (state.duration - self.state.duration).abs() > 0.5
                || state.position.floor() != self.state.position.floor()
                || !Arc::ptr_eq(&state.queue, &self.state.queue)
                // Timed lyrics light whole words. The lyrics layer draws its own
                // frames; only the mini player's lyrics, or lyrics drawn by the window
                // while something covers the layer, redraw the window per word.
                || (self.lyrics.synchronized
                    && (self.mini_lyrics
                        || (!self.lyrics_feed.borrow().active
                            && (self.fullscreen || (self.right_panel && self.lyrics_panel))))
                    && self.lyric_mark_at(state.position) != self.lyric_mark);
            if visible {
                self.lyric_mark = self.lyric_mark_at(state.position);
            }
            self.state = state;
            self.state_at = Instant::now();
            self.feed_clock(cx);
            self.audio_pending = false;
            if let Some(media) = &mut self.media {
                media.update(&self.state);
            }
            self.request_cover_tint(cx);
            // The bars only move while there is music to show and a window to show
            // it in; the loop stops by itself once the song is paused.
            if self.state.playing && self.window_active {
                self.wake_viz(cx);
                if self.fullscreen && !self.viz_running {
                    self.start_visualizer(cx);
                }
            }
            self.system_update(cx);
            if let Some(mut track) = self.state.queue.current().cloned() {
                let metadata = format!(
                    "{}:{}:{}:{}",
                    track.id, track.codec, track.bitrate, track.sample_rate
                );
                if metadata != self.indexed_track {
                    let _ = self.store.ingest(&track);
                    self.indexed_track = metadata;
                }
                if let Ok(Some(saved)) = self.store.get(&track.id) {
                    // The queue's own copy may be older than the library's: a like made
                    // on another page, or before the queue was saved.
                    if track.liked != saved.liked {
                        for t in &mut Arc::make_mut(&mut self.state.queue).tracks {
                            if t.id == track.id {
                                t.liked = saved.liked;
                            }
                        }
                        self.queue_change(cx);
                    }
                    track.liked = saved.liked;
                    track.cover = saved.cover;
                }
                if track.id != self.lyric_track && self.wants_lyrics() {
                    self.load_lyrics(&track);
                }
                if self.state.position >= 1. && self.played != track.id {
                    self.played = track.id.clone();
                    self.heard(&track, false);
                    // The time of each play, for the Stats page's four weeks and six months.
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    stats::log_play(&stats::log_path(&self.data), &track.id, now);
                    self.recent = self.store.history().unwrap_or_default();
                }
                if old.as_deref() != Some(&track.id) {
                    let cover = track
                        .cover
                        .clone()
                        .filter(|c| c.is_file())
                        .or_else(|| self.card_art.get(&track.id).cloned());
                    match cover {
                        Some(cover) => crate::library::touch_cover(&cover),
                        // The song on show has lost its picture from the cache; fetch
                        // it again rather than leave the panel blank.
                        None if !track.thumbnail.is_empty() => {
                            self.request_card_art(&[crate::source::Card {
                                id: track.id.clone(),
                                thumbnail: track.thumbnail.clone(),
                                ..Default::default()
                            }]);
                        }
                        None => {}
                    }
                    self.save();
                    if self.page == Page::Queue {
                        self.refresh();
                    }
                }
                // A queue with five songs left asks for more. When the music comes
                // from files rather than a service, the library itself decides what
                // comes next, through the same engine, so a listener who pressed play
                // on one song gets a night rather than silence.
                let left = self
                    .state
                    .queue
                    .tracks
                    .len()
                    .saturating_sub(self.state.queue.current.unwrap_or(0) + 1);
                if self.settings.autoplay
                    && self.state.queue.repeat == 0
                    && (self.settings.offline || self.source == "Local")
                    && left <= crate::recommend::REFILL_AT
                    && self.radio_local_for.as_deref() != Some(track.id.as_str())
                {
                    self.radio_local_for = Some(track.id.clone());
                    let pool = self.store.radio_pool(300).unwrap_or_default();
                    let listening = self.listening();
                    let extra = crate::recommend::autoplay(
                        &listening,
                        &pool,
                        false,
                        &crate::work::Ticket::detached(),
                    );
                    if self.append_radio(extra) > 0 {
                        self.audio_pending = true;
                    }
                }
                // Smart Shuffle keeps a pick coming every few songs as the list plays.
                if self.state.queue.smart
                    && self.smart_for != track.id
                    && self.state.queue.smart_room() > 0
                {
                    self.smart_for = track.id.clone();
                    let picks = self.smart_picks();
                    if !picks.is_empty() {
                        let _ = self.engine.send(Command::Suggest(picks));
                    }
                }
                // Online, the service's own radio for the song playing keeps the queue
                // going: asked for once per song when three or fewer remain, and not at
                // all while repeat is on, since the listener asked for the list again.
                if self.settings.autoplay
                    && !self.settings.offline
                    && self.source != "Local"
                    && self.state.queue.repeat == 0
                    && left <= crate::recommend::REFILL_AT
                    && self.radio_for != track.id
                    && !self.radio_loading
                {
                    self.start_radio(track.clone());
                }
            }
            changed |= visible;
        }
        changed |= self.library_arrived();
        changed |= self.genres_arrived();
        changed |= self.squares.arrived();
        if changed && self.window_active {
            cx.notify();
        }
        self.search_deadline.is_some()
            || self.library.building
            || self.squares.pending()
            // A suggestions list waiting to close keeps the loop alive until it has.
            || self.suggestions_until.is_some()
            || self.tidal_busy
            || self.spotify_busy
            || self.remote_loading
            || !self.card_art_pending.is_empty()
            || self.searching
            || self.home_loading
            || self.radio_loading
            || self.importing
            || self.lyric_loading
            || self.translating
            || self.art_loading
    }
    /// Starts looking for a song's lyrics from the source chosen in Settings, and
    /// drops the translation of the song before it.
    fn load_lyrics(&mut self, track: &Track) {
        self.lyric_track = track.id.clone();
        self.lyrics = Lyrics::default();
        self.lyric_worker.cancel();
        self.translate_worker.cancel();
        self.translation = None;
        self.translating = false;
        self.lyric_loading = false;
        if !self.settings.offline {
            self.lyric_version = self.lyric_worker.submit((
                track.clone(),
                self.data.join("lyrics"),
                self.settings.lyrics_source.clone(),
            ));
            self.lyric_loading = true;
        } else if track.is_local() {
            self.lyrics = Lyrics::local(&PathBuf::from(&track.location).with_extension("lrc"))
                .unwrap_or_default();
            self.lyrics.estimate_words(track.duration);
        }
    }
    /// Looks again for the song playing now, after the lyrics source changed.
    pub(super) fn reload_lyrics(&mut self) {
        if let Some(track) = self.state.queue.current().cloned() {
            self.load_lyrics(&track);
        }
    }
    /// Asks for the current lyrics in the language chosen in Settings.
    pub(super) fn request_translation(&mut self) {
        if self.lyrics.lines.is_empty() {
            return;
        }
        if self.settings.offline {
            self.translation_shown = false;
            self.status = "Translation needs the internet, and offline mode is on.".into();
            return;
        }
        self.translation = None;
        self.translating = true;
        let lines = self.lyrics.lines.iter().map(|(_, l)| l.clone()).collect();
        self.translate_version = self.translate_worker.submit((
            lines,
            self.settings.translate_to.clone(),
            self.settings.deepl_key.clone(),
        ));
    }
    /// The Translate button in the lyrics panel: shows the translation, asking for it
    /// the first time, or hides it again.
    pub(super) fn toggle_translation(&mut self) {
        self.translation_shown = !self.translation_shown;
        if self.translation_shown && self.translation.is_none() && !self.translating {
            self.request_translation();
        }
    }
    fn request_art(&mut self, tracks: Vec<Track>) {
        if self.settings.offline {
            return;
        }
        self.art_version = self.art_worker.submit((tracks, self.data.join("covers")));
        self.art_loading = true;
    }
    fn load_home(&mut self, cx: &mut Context<Self>) {
        self.recent = self.store.history().unwrap_or_default();
        let missing: Vec<crate::source::Card> = self
            .recent
            .iter()
            .take(12)
            .filter(|t| !t.thumbnail.is_empty() && !t.cover.as_ref().is_some_and(|c| c.is_file()))
            .map(|t| crate::source::Card {
                id: t.id.clone(),
                thumbnail: t.thumbnail.clone(),
                ..Default::default()
            })
            .collect();
        self.request_card_art(&missing);
        if self.settings.offline {
            self.home = self
                .store
                .page("", "Local", "Title", 0, 40)
                .unwrap_or_default();
            self.refresh();
            return;
        }
        if self.settings.recommendation == "Familiar" && !self.recent.is_empty() {
            self.home = self.recent.iter().filter(|t| !t.blocked).cloned().collect();
            self.refresh();
            return;
        }
        if self.source == provider::MUSIC && self.home_shelves.is_empty() {
            self.shelf_version = self.shelf_worker.submit(String::new());
        }
        let seed = self.recent.iter().find(|t| !t.artist.is_empty()).cloned();
        self.home_version = self.home_worker.submit((
            self.tools(),
            Fetch::Home(
                seed,
                self.settings.recommendation.clone(),
                self.source.clone(),
            ),
        ));
        self.home_loading = true;
        self.wake(cx);
    }
    fn refresh(&mut self) {
        self.cover_cache.borrow_mut().clear();
        self.playlists = self.store.playlists().unwrap_or_default();
        self.count = self.store.count().unwrap_or_default();
        self.rows = match self.page {
            Page::Home => self.home.clone(),
            Page::Search => self.results.clone(),
            Page::History => self.store.history().unwrap_or_default(),
            Page::Queue => self.state.queue.tracks.clone(),
            Page::Playlist(id) => self
                .store
                .playlist_page(id, self.offset, crate::theme::PAGE_ROWS)
                .unwrap_or_default(),
            // The group pages list artists and records rather than songs, so there is
            // no reason to read songs at all.
            Page::Artists | Page::Albums => Vec::new(),
            Page::Remote(_) => {
                self.request_remote();
                self.remote
                    .as_ref()
                    .filter(|p| matches!(&self.page, Page::Remote(id) if *id == p.id))
                    .map(|p| p.tracks.clone())
                    .unwrap_or_default()
            }
            Page::Group { kind, ref name } => self
                .store
                .group_page(kind, name, &self.sort, self.offset, crate::theme::PAGE_ROWS)
                .unwrap_or_default(),
            Page::Liked => self
                .store
                .page(
                    "",
                    "Liked",
                    &self.sort,
                    self.offset,
                    crate::theme::PAGE_ROWS,
                )
                .unwrap_or_default(),
            _ => self
                .store
                .page(
                    "",
                    "Local",
                    &self.sort,
                    self.offset,
                    crate::theme::PAGE_ROWS,
                )
                .unwrap_or_default(),
        };
        // Artists and records are grouped by the database over the whole collection.
        // Grouping the page of songs that happens to be in memory would hide every
        // artist whose songs come later, and would only ever let the songs on screen be
        // played, not an artist.
        self.groups = match &self.page {
            Page::Artists => self
                .store
                .groups("Artist", self.offset, crate::theme::PAGE_GROUPS)
                .unwrap_or_default(),
            Page::Albums => self
                .store
                .groups("Album", self.offset, crate::theme::PAGE_GROUPS)
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        // What the list on screen is a page of, which is not what the whole index
        // holds: the favourites list is a page of the favourites, and an artist page
        // counts artists rather than songs.
        self.total = match self.page {
            Page::Library => self
                .store
                .count_kind("", "Local")
                .unwrap_or(self.rows.len()),
            Page::Liked => self
                .store
                .count_kind("", "Liked")
                .unwrap_or(self.rows.len()),
            Page::Artists => self
                .store
                .count_groups("Artist")
                .unwrap_or(self.groups.len()),
            Page::Albums => self
                .store
                .count_groups("Album")
                .unwrap_or(self.groups.len()),
            Page::Playlist(id) => self.store.count_playlist(id),
            Page::Group { kind, ref name } => self
                .store
                .count_group(kind, name)
                .unwrap_or(self.rows.len()),
            _ => self.rows.len(),
        };
        self.library_changed();
        self.request_group_art();
        if self.page == Page::Stats {
            self.refresh_stats();
        }
    }
    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        if page != self.page {
            self.back.push(self.page.clone());
            self.forward.clear();
        }
        self.page = page;
        self.visit += 1;
        self.offset = 0;
        self.suggestions = false;
        self.refresh();
        self.wake(cx);
        cx.notify();
    }
    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.back.pop() {
            self.forward.push(self.page.clone());
            self.page = previous;
            self.visit += 1;
            self.offset = 0;
            self.suggestions = false;
            self.refresh();
            self.wake(cx);
            cx.notify();
        }
    }
    fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.forward.pop() {
            self.back.push(self.page.clone());
            self.page = next;
            self.visit += 1;
            self.offset = 0;
            self.suggestions = false;
            self.refresh();
            self.wake(cx);
            cx.notify();
        }
    }
    /// Files dropped anywhere on the window start playing at once, in the order
    /// they arrived. The notice line says what was taken so a folder or a
    /// picture dropped by mistake is not silently swallowed.
    fn play_dropped(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let tracks = dropped_tracks(&paths);
        if tracks.is_empty() {
            self.say(
                "Rillune plays audio files, and none of those was one.",
                ToastKind::Warning,
                cx,
            );
            return;
        }
        let named = tracks[0].title.clone();
        let more = tracks.len() - 1;
        self.page = Page::Library;
        self.command(Command::Choose(tracks, 0), cx);
        self.say(
            if more == 0 {
                format!("Playing {named}, dropped from disk.")
            } else {
                format!("Playing {named} and {more} more, dropped from disk.")
            },
            ToastKind::Success,
            cx,
        );
    }
    /// Riff answers a one-off event with a droplet hung from the top edge of the
    /// window. Saying the same thing twice raises a count on the line already
    /// there instead of stacking another, and every line leaves on its own.
    /// The bar Riff shows in a gutter: 5 pixels wide, fully rounded, `on-surface`
    /// at 28%, as tall as the viewport is to the content it holds. GPUI reserves a
    /// gutter but paints nothing in it, so this is drawn from the scroll handle,
    /// and a region that already fits shows nothing at all.
    /// Put a scroll region and its bar in one box. The bar is painted over the
    /// gutter GPUI reserves but never draws in, and the region flexes exactly as
    /// it did before.
    fn scrolled<E: IntoElement>(&self, region: E, handle: &ScrollHandle) -> AnyElement {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(region)
            .child(self.gutter(handle))
            .into_any_element()
    }

    fn gutter(&self, handle: &ScrollHandle) -> AnyElement {
        let viewport = f32::from(handle.bounds().size.height);
        let travel = f32::from(handle.max_offset().height);
        let Some((top, height)) =
            crate::theme::thumb(viewport, viewport + travel, f32::from(handle.offset().y))
        else {
            return div().into_any_element();
        };
        div()
            .absolute()
            .right_0()
            .top(px(top))
            .w(px(crate::theme::SCROLLBAR))
            .h(px(height))
            .rounded_full()
            .bg(self.foreground().opacity(crate::theme::SCROLLBAR_ALPHA))
            .into_any_element()
    }

    fn say(&mut self, message: impl Into<String>, kind: ToastKind, cx: &mut Context<Self>) {
        let message = message.into();
        if message.is_empty() {
            return;
        }
        let toast = push_toast(
            &mut self.toasts,
            &message,
            kind,
            Instant::now(),
            &mut self.toast_ids,
        );
        cx.notify();
        let owner = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(toast.kind.lifetime()).await;
            let _ = owner.update(cx, |this, cx| {
                // Only the copy that was still on screen when this timer was
                // armed may leave; a newer one keeps its own clock.
                if this
                    .toasts
                    .iter()
                    .any(|live| live.id == toast.id && live.expires == toast.expires)
                {
                    this.toasts.retain(|live| live.id != toast.id);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    /// The songs a page stands for. On an artist or an album that is everything that
    /// artist has, not only the part of them on screen, which is what pressing Play on
    /// an artist should mean.
    fn page_songs(&self) -> Vec<Track> {
        if self.page == Page::Search {
            return self.results.clone();
        }
        if let Page::Group { kind, ref name } = self.page {
            return self
                .store
                .group_songs(kind, name)
                .unwrap_or_else(|_| self.rows.clone());
        }
        self.rows.clone()
    }
    fn play(&mut self, index: usize, cx: &mut Context<Self>) {
        self.suggestions = false;
        let tracks = self.page_songs();
        self.command(Command::Choose(tracks, index), cx);
    }
    /// Open the playlist dialog with the name it should start with: blank for a new
    /// playlist, the name it has when renaming. One field serves both, so it has to be
    /// set rather than left holding what was typed last time.
    fn open_playlist_modal(
        &mut self,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let starting = id
            .and_then(|wanted| {
                self.playlists
                    .iter()
                    .find(|(stored, _)| *stored == wanted)
                    .map(|(_, name)| name.clone())
            })
            .unwrap_or_default();
        self.name
            .update(cx, |input, cx| input.set_value(starting, window, cx));
        self.modal = Modal::Playlist(id);
        cx.notify();
    }
    /// Take a playlist out of the library. The songs it named stay in the collection;
    /// only the list goes.
    fn delete_playlist(&mut self, id: i64, cx: &mut Context<Self>) {
        let name = self
            .playlists
            .iter()
            .find(|(stored, _)| *stored == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        match self.store.delete_playlist(id) {
            Ok(()) => {
                self.status = format!("Deleted {name}");
                if self.page == Page::Playlist(id) {
                    self.navigate(Page::Library, cx);
                }
            }
            Err(error) => self.status = error.to_string(),
        }
        self.refresh();
        cx.notify();
    }
    fn play_search(&mut self, index: usize, cx: &mut Context<Self>) {
        self.suggestions = false;
        self.command(Command::Choose(self.results.clone(), index), cx);
    }
    fn like(&mut self, mut track: Track, cx: &mut Context<Self>) {
        track.liked = !self
            .store
            .get(&track.id)
            .ok()
            .flatten()
            .map_or(track.liked, |t| t.liked);
        if let Err(e) = self.store.upsert(&track) {
            self.status = e.to_string()
        }
        // The queue holds its own copy of the song, and the hearts in the play bar and
        // the panel are drawn from it.
        let held = self.state.queue.tracks.iter().any(|t| t.id == track.id);
        if held {
            for t in &mut Arc::make_mut(&mut self.state.queue).tracks {
                if t.id == track.id {
                    t.liked = track.liked;
                }
            }
            self.queue_change(cx);
        }
        self.refresh();
        cx.notify();
    }
    fn import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.importer.submit(library::Scan {
            paths,
            database: self.data.join("library.sqlite"),
            covers: self.data.join("covers"),
        });
        self.importing = true;
        self.wake(cx);
        cx.notify();
    }
    /// The accent the palette is built around: the listener's own, or the colour of
    /// the cover on show when they asked for that.
    fn accent_source(&self) -> String {
        if self.desktop.accent_from_cover
            && let Some(current) = self.state.queue.current()
            && let Some((id, colour)) = &self.cover_tint
            && *id == current.id
        {
            return format!("#{colour:06X}");
        }
        self.settings.accent.clone()
    }
    fn tint(&self) -> crate::theme::Palette {
        let light = self.light();
        let accent = self.accent_source();
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.settings.theme,
            accent,
            self.settings.palette_style,
            self.settings.theme_intensity,
            self.settings.theme_brightness,
            self.settings.tint_background,
            light,
            self.settings.custom_background,
            self.settings.custom_surface,
            self.settings.custom_text,
        );
        if let Some((cached, palette)) = self.palette_cache.borrow().as_ref()
            && *cached == key
        {
            return *palette;
        }
        // The Rillune skin's light mode is the palette engine's light ladder; the other
        // skins keep their own fixed colours.
        let rillune = crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Rillune;
        let palette = crate::theme::live(
            if rillune && light { "Light" } else { &self.settings.theme },
            &accent,
            &self.settings.palette_style,
            self.settings.theme_intensity,
            self.settings.theme_brightness,
            self.settings.tint_background,
        );
        let palette = if rillune {
            crate::theme::customise(
                palette,
                &self.settings.custom_background,
                &self.settings.custom_surface,
                &self.settings.custom_text,
            )
        } else {
            palette
        };
        *self.palette_cache.borrow_mut() = Some((key, palette));
        palette
    }
    /// The cover a song resolves to, from the library, remembered until the next
    /// refresh.
    fn stored_cover(&self, id: &str) -> Option<PathBuf> {
        if let Some(hit) = self.cover_cache.borrow().get(id) {
            return hit.clone();
        }
        let found = self.store.get(id).ok().flatten().and_then(|t| t.cover);
        let mut cache = self.cover_cache.borrow_mut();
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert(id.to_owned(), found.clone());
        found
    }
    fn accent(&self) -> Hsla {
        rgb(self.tint().accent).into()
    }
    fn on_accent(&self) -> Hsla {
        rgb(self.tint().on_accent).into()
    }
    fn accent_container(&self) -> Hsla {
        rgb(self.tint().accent_container).into()
    }
    fn on_accent_container(&self) -> Hsla {
        rgb(self.tint().on_accent_container).into()
    }
    fn background(&self) -> Hsla {
        rgb(self.tint().background).into()
    }
    fn low(&self) -> Hsla {
        rgb(self.tint().low).into()
    }
    fn lowest(&self) -> Hsla {
        rgb(self.tint().lowest).into()
    }
    fn secondary_container(&self) -> Hsla {
        rgb(self.tint().secondary_container).into()
    }
    fn on_secondary_container(&self) -> Hsla {
        rgb(self.tint().on_secondary_container).into()
    }
    /// The window a mini player asks for. Riff's P key sizes it at 380 × 160, and
    /// when the words are showing it lifts the floor to 320 × 240 and the height to
    /// 360, so the lyrics get room.
    pub(super) fn mini_size(&self) -> (f32, f32) {
        (
            crate::theme::MINI_WINDOW_WIDTH,
            if self.mini_lyrics {
                crate::theme::MINI_LYRICS_HEIGHT
            } else {
                crate::theme::MINI_WINDOW_HEIGHT
            },
        )
    }

    fn panel(&self) -> Hsla {
        rgb(self.tint().panel).into()
    }
    fn raised(&self) -> Hsla {
        rgb(self.tint().raised).into()
    }
    fn highest(&self) -> Hsla {
        rgb(self.tint().highest).into()
    }
    fn foreground(&self) -> Hsla {
        rgb(self.tint().foreground).into()
    }
    fn muted(&self) -> Hsla {
        rgb(self.tint().muted).into()
    }
    fn outline(&self) -> Hsla {
        rgb(self.tint().outline).into()
    }
    /// The look the listener chose. Colour is half of what a look is; the other half is
    /// how much room a row takes, how square its corners are, and whether a long list
    /// keeps hairlines between its rows.
    fn look(&self) -> crate::theme::Look {
        let mut look = crate::theme::look(&self.settings.theme);
        if look.name == "Rillune" {
            let (radius, padding) =
                crate::theme::shape(&self.settings.corner_style, &self.settings.density);
            look.radius *= radius;
            look.row_padding *= padding;
        }
        look
    }
    /// Whether the Rillune skin is drawn light right now.
    pub(super) fn light(&self) -> bool {
        light_mode(&self.settings, self.system_light)
    }
    /// The widget kit follows the same mode as the palette.
    pub(super) fn apply_component_theme(&self, window: &mut Window, cx: &mut App) {
        let light = (crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Columns
            && !self.desktop.columns.dark)
            || (crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Rillune && self.light());
        Theme::change(if light { ThemeMode::Light } else { ThemeMode::Dark }, Some(window), cx);
    }
    /// A corner under the chosen look: rounded in the main look, nearly square in the
    /// detailed one, square in the minimal one.
    fn radius(&self, base: f32) -> f32 {
        base * self.look().radius
    }
    /// The size of the second line of a row, which follows the look rather than a fixed
    /// token so a dense look stays dense.
    fn row_second_line(&self) -> f32 {
        let look = self.look();
        if look.name == "Rillune" {
            crate::theme::ROW_ARTIST
        } else {
            look.list_text - 2.
        }
    }
    fn hairline(&self) -> Hsla {
        rgb(self.tint().border).into()
    }
    fn danger(&self) -> Hsla {
        rgb(self.tint().danger).into()
    }
    fn close_modal(&mut self, cx: &mut Context<Self>) {
        // A failed tool download must not trap the listener in the dialog: the
        // warning moves to the status line and the app stays usable.
        if matches!(self.modal, Modal::Tools) && !self.tools_ready {
            self.status = "Rillune still needs yt-dlp and ffmpeg before it can play music.".into();
        }
        // A song waiting to be filed belongs to the dialog that was open, so it
        // goes when the dialog goes — cancelling must not file it later by accident.
        self.pick_pending = None;
        // Closing the sign-in stops the wait for TIDAL as well.
        if matches!(self.modal, Modal::Tidal) && self.tidal_busy {
            self.tidal_worker.cancel();
            self.tidal_busy = false;
            self.tidal_code = None;
        }
        self.modal = Modal::None;
        cx.notify();
    }
    /// The button that opens the settings should also be the way out of them: pressing
    /// it a second time closes the page again rather than leaving the listener hunting
    /// for an X.
    /// What is standing in front of the app, in words a check can read.
    fn modal_name(&self) -> &'static str {
        match self.modal {
            Modal::None => "none",
            Modal::Playlist(..) => "playlist",
            Modal::Import => "import",
            Modal::Sound => "sound",
            Modal::Mode(..) => "mode",
            Modal::Welcome => "welcome",
            Modal::Track(..) => "track",
            Modal::AddToPlaylist(..) => "add to playlist",
            Modal::Download(..) => "download",
            Modal::About => "about",
            Modal::Tools => "tools",
            Modal::Keys => "keys",
            Modal::Tidal => "tidal",
            Modal::ConfirmDelete(..) => "confirm delete",
        }
    }
    fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
    }
    /// The same for the now playing panel: the button that brought up the lyrics takes
    /// them away again, while a button for the other half of the panel switches to it.
    fn toggle_now_playing(&mut self, which: &str) {
        match which {
            "np-lyrics" => {
                if self.right_panel && self.lyrics_panel {
                    self.right_panel = false;
                } else {
                    self.right_panel = true;
                    self.lyrics_panel = true;
                }
            }
            "np-queue" => {
                self.right_panel = true;
                self.lyrics_panel = false;
            }
            _ => self.right_panel = false,
        }
    }
    /// Which lyric line and which word in it are lit at a moment of the song.
    fn lyric_mark_at(&self, position: f32) -> (usize, usize) {
        let now = position as f64 + self.settings.lyrics_offset;
        let Some(line) = self.lyrics.active(now) else {
            return (usize::MAX, usize::MAX);
        };
        let word = self
            .lyrics
            .words
            .get(line)
            .and_then(|w| w.iter().rposition(|(at, _)| *at <= now))
            .unwrap_or(usize::MAX);
        (line, word)
    }
    /// What the recommendation engine needs to know: history, likes, this session
    /// and the queue as it stands.
    fn listening(&self) -> crate::recommend::Listening {
        crate::recommend::Listening::from_store(&self.store, &self.state.queue, &self.session, &self.settings)
    }
    /// A song was played through or skipped: the history keeps it, and so does this
    /// session's taste, which autoplay leans on hardest.
    pub(super) fn heard(&mut self, track: &Track, skipped: bool) {
        let _ = self.store.heard(track, skipped);
        self.session.insert(0, (track.clone(), skipped));
        self.session.truncate(60);
    }
    /// Ask the recommendation engine for the songs that follow `seed`.
    pub(super) fn start_radio(&mut self, seed: Track) {
        self.radio_for = seed.id.clone();
        let pool = self.store.radio_pool(300).unwrap_or_default();
        self.radio_version = self.radio_worker.submit((
            self.tools(),
            Fetch::Autoplay(Box::new(self.listening()), pool, self.source.clone()),
        ));
        self.radio_loading = true;
    }
    /// Add the songs a radio found to the end of the queue: none twice, none the
    /// listener blocked, none by an artist they hid. Returns how many went in.
    fn append_radio(&mut self, tracks: Vec<Track>) -> usize {
        let existing: HashSet<&str> = self.state.queue.tracks.iter().map(|t| t.id.as_str()).collect();
        let mut seen = HashSet::new();
        let add: Vec<Track> = tracks
            .into_iter()
            .filter(|t| {
                !existing.contains(t.id.as_str())
                    && seen.insert(t.id.clone())
                    && !self
                        .settings
                        .blocked_artists
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(&t.artist))
            })
            .take(crate::model::RADIO_RUN.max(20))
            .collect();
        let add = self.store.ingest_all(&add).unwrap_or(add);
        let add: Vec<Track> = add.into_iter().filter(|t| !t.blocked).collect();
        let count = add.len();
        if count > 0 {
            Arc::make_mut(&mut self.state.queue).tracks.extend(add.iter().cloned());
            let _ = self.engine.send(Command::Append(add));
            if self.page == Page::Queue {
                self.refresh();
            }
        }
        count
    }
    /// Smart Shuffle's picks for the songs still to come, from the listener's own
    /// library: as many as there is room for, none already in the queue, none by an
    /// artist the listener hid.
    pub(super) fn smart_picks(&self) -> Vec<Track> {
        let room = self.state.queue.smart_room();
        if room == 0 {
            return Vec::new();
        }
        let start = self.state.queue.current.map_or(0, |i| i + 1);
        let pool = self.store.radio_pool(300).unwrap_or_default();
        let list: Vec<Track> = self.state.queue.tracks.iter().skip(start).cloned().collect();
        let mut rng = fastrand::Rng::new();
        crate::model::smart_picks(&list, &pool, room, &self.settings.recommendation, &mut rng)
            .into_iter()
            .filter(|t| !self.state.queue.tracks.iter().any(|q| q.id == t.id))
            .filter(|t| !self.settings.blocked_artists.iter().any(|a| a.eq_ignore_ascii_case(&t.artist)))
            .collect()
    }
    /// Put Smart Shuffle's picks into the queue here; the caller sends the queue on.
    pub(super) fn fill_smart(&mut self) {
        let picks = self.smart_picks();
        if !picks.is_empty() {
            Arc::make_mut(&mut self.state.queue).add_suggestions(picks, &mut fastrand::Rng::new());
        }
    }
    fn queue_change(&mut self, cx: &mut Context<Self>) {
        self.command(Command::Queue(self.state.queue.as_ref().clone()), cx);
        self.save();
        self.refresh();
    }
    fn add_next(&mut self, track: Track, cx: &mut Context<Self>) {
        Arc::make_mut(&mut self.state.queue).push_next(track);
        self.queue_change(cx);
    }
}

impl Render for PlayerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.viewport_width = f32::from(window.viewport_size().width);
        self.viewport_height = f32::from(window.viewport_size().height);
        self.scale = window.scale_factor();
        // The desktop switched between light and dark: a System theme follows it.
        let system_light = matches!(
            window.appearance(),
            WindowAppearance::Light | WindowAppearance::VibrantLight
        );
        if system_light != self.system_light {
            self.system_light = system_light;
            if self.settings.color_mode == "System" {
                self.apply_component_theme(window, cx);
            }
        }
        self.frames += 1;
        vizlayer::APP_FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Cheap when the colour for this song is already known or asked for.
        self.request_cover_tint(cx);
        {
            let mut target = self.viz_target.borrow_mut();
            target.active = false;
            target.mark = None;
            target.meter = None;
        }
        self.lyrics_feed.borrow_mut().active = false;
        if self.escape_presses > 0 {
            self.escape_presses -= 1;
            self.key_dismiss(window, cx);
        }
        self.remember_window(window, cx);
        if self.mini_pending {
            self.mini_pending = false;
            self.key_mini(window, cx);
        }
        // GPUI fixes a window's minimum when it is created, and that floor has to
        // leave room for the mini player, so Riff's working floor of 800 × 540 is
        // held here: once a drag has left the window smaller, the window is put
        // back. The pause keeps this from arguing with a drag that is still going.
        if !self.mini
            && (self.viewport_width < crate::theme::WINDOW_MIN_WIDTH
                || self.viewport_height < crate::theme::WINDOW_MIN_HEIGHT)
            && self
                .floor_hold
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(400))
        {
            self.floor_hold = Some(Instant::now());
            window.resize(size(
                px(self.viewport_width.max(crate::theme::WINDOW_MIN_WIDTH)),
                px(self.viewport_height.max(crate::theme::WINDOW_MIN_HEIGHT)),
            ));
        }
        let accent = self.accent();
        let fg = self.foreground();
        let panel = self.panel();
        {
            let theme = Theme::global_mut(cx);
            theme.colors.primary = accent;
            theme.colors.primary_foreground = self.on_accent();
            theme.colors.background = self.background();
            theme.colors.foreground = fg;
            theme.colors.border = self.hairline();
            theme.colors.secondary = panel;
            theme.colors.input = panel;
            // The toolkit's ghost buttons, menus and fields take their words and their
            // hover from these; left at the toolkit's own, a light window drew pale grey
            // labels on pale grey.
            theme.colors.secondary_foreground = fg;
            theme.colors.secondary_hover = self.raised();
            theme.colors.secondary_active = self.highest();
            theme.colors.muted_foreground = self.muted();
            theme.colors.popover = self.raised();
            theme.colors.popover_foreground = fg;
            theme.colors.accent = self.highest();
            theme.colors.accent_foreground = fg;
            theme.colors.ring = accent;
            // The column skin wears its own light or dark colours, toolkit and all.
            if crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Columns {
                let p = self.col_pal();
                theme.colors.primary = p.accent;
                theme.colors.primary_foreground = p.on_accent;
                theme.colors.background = p.lowest;
                theme.colors.foreground = p.fg;
                theme.colors.border = p.border;
                theme.colors.secondary = p.panel;
                theme.colors.input = p.border;
                theme.colors.secondary_foreground = p.fg;
                theme.colors.secondary_hover = p.raised;
                theme.colors.secondary_active = p.border;
                theme.colors.muted_foreground = p.muted;
                theme.colors.popover = p.lowest;
                theme.colors.popover_foreground = p.fg;
                theme.colors.accent = p.select;
                theme.colors.accent_foreground = p.select_fg;
                theme.colors.ring = p.accent;
            }
            theme.font_family = crate::fonts::FAMILY.into();
            // The toolkit's own widgets — buttons, fields, menus — follow the look as
            // well, so a minimal window is square everywhere and a dense one is dense
            // everywhere rather than only in the list.
            let look = self.look();
            theme.font_size = desktop::fs(if look.name == "Rillune" {
                16.
            } else {
                look.list_text + 1.
            });
            theme.radius = px(self.radius(crate::theme::RADIUS_MEDIUM));
        }
        let width = self.viewport_width;
        let mut root = div()
            .image_cache(self.cover_images.clone())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(self.background())
            .text_color(fg)
            .font_family(crate::fonts::FAMILY)
            .text_size(desktop::fs(14.))
            .on_drag_move::<PanelEdge>({
                let dragged = cx.entity().clone();
                move |event, _, cx| {
                    let x = f32::from(event.event.position.x);
                    dragged.update(cx, |this, cx| {
                        let next = crate::theme::panel_width_from_edge(width, x);
                        if (next - this.settings.right_panel_width).abs() > 0.5 {
                            this.settings.right_panel_width = next;
                            this.panel_drag = true;
                            cx.notify();
                        }
                    });
                }
            })
            .on_drag_move::<SidebarEdge>({
                let dragged = cx.entity().clone();
                move |event, _, cx| {
                    let x = f32::from(event.event.position.x);
                    dragged.update(cx, |this, cx| this.pull_sidebar(width, x, cx));
                }
            })
            .on_drop::<SidebarEdge>({
                let dragged = cx.entity().clone();
                move |_, _, cx| {
                    dragged.update(cx, |this, _| {
                        this.save();
                        this.save_desktop();
                    });
                }
            })
            .on_drop::<PanelEdge>({
                let dragged = cx.entity().clone();
                move |_, _, cx| {
                    dragged.update(cx, |this, cx| {
                        if this.panel_drag {
                            this.panel_drag = false;
                            this.save();
                            cx.notify();
                        }
                    });
                }
            })
            // A file dragged in from the desktop arrives as a drop of the
            // platform's own paths, and lands in the queue.
            .can_drop(|value, _, _| {
                // The panel's own handle is dragged through the same element, so
                // the gate lets both the platform's files and that handle pass.
                value
                    .downcast_ref::<ExternalPaths>()
                    .is_some_and(|paths| !paths.paths().is_empty())
                    || value.downcast_ref::<PanelEdge>().is_some()
                    || value.downcast_ref::<SidebarEdge>().is_some()
            })
            .on_drop::<ExternalPaths>({
                let window_owner = cx.entity().clone();
                move |paths, _, cx| {
                    let paths = paths.paths().to_vec();
                    window_owner.update(cx, |this, cx| this.play_dropped(paths, cx));
                }
            });
        let skin = crate::theme::skin(&self.settings.theme);
        match skin {
            crate::theme::Skin::Amp => root = root.child(self.amp_shell(cx)),
            crate::theme::Skin::Columns => root = root.child(self.columns_shell(cx)),
            crate::theme::Skin::Rillune => {}
        }
        if skin == crate::theme::Skin::Rillune {
        root = root.child(self.header(cx));
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap(px(crate::theme::LAYOUT_GAP))
            .px(px(crate::theme::LAYOUT_PADDING))
            .pb(px(crate::theme::PLAYBAR_INSET))
            .when(!self.desktop.sidebar_right(), |body| body.child(self.sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    // A page that is taller than the window has to be scrollable, and a
                    // scroll container is only bounded when the box around it is a
                    // column that hands out the height. Without this the page simply
                    // grew and its lower half was cut off.
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(self.radius(crate::theme::MAIN_RADIUS)))
                    .bg(self.low())
                    .pt(px(crate::theme::MAIN_PADDING_TOP))
                    .px(px(crate::theme::MAIN_PADDING_X))
                    .pb(px(crate::theme::MAIN_PADDING_BOTTOM))
                    .child(self.main_content(cx)),
            );
        if crate::theme::panel_shown(
            f32::from(window.viewport_size().width),
            self.right_panel,
            self.settings.mode == "Classic",
        ) {
            body = body.child(self.now_playing(cx));
        }
        if self.settings.mode == "Studio" && !self.right_panel {
            let track = self.state.queue.current().cloned().unwrap_or_default();
            body = body.child(
                div()
                    .w(px(270.))
                    .bg(self.panel())
                    .rounded_xl()
                    .p_4()
                    .child(section("Inspector", &track.description())),
            );
        }
        if self.desktop.sidebar_right() {
            body = body.child(self.sidebar(cx));
        }
        root = root.child(body);
        }
        // The frame handles go on last so they sit above the content at the very edge of
        // the window, which is where a pointer aims when it wants to change the size.
        if !self.mini {
            root = root.child(self.resize_handles());
        }
        // There is no standing status line: news is a message that comes and goes,
        // a failure is a message in the error colour, and what a button already shows
        // (shuffle, repeat, volume) is not said twice.
        if self.status != self.status_said {
            self.status_said = self.status.clone();
            if !self.status.is_empty() && !routine_status(&self.status) {
                self.say(self.status.clone(), ToastKind::Info, cx);
            }
        }
        if self.state.status != self.engine_said {
            self.engine_said = self.state.status.clone();
            if !self.state.status.is_empty() && !self.state.status.starts_with("Preparing") {
                self.say(self.state.status.clone(), ToastKind::Error, cx);
            }
        }
        if self.importing {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(crate::theme::LAYOUT_PADDING))
                    .pb(px(8.))
                    .child("Scanning your music…")
                    .child(
                        Button::new("cancel-import")
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.importer.cancel();
                                this.importing = false;
                                this.refresh();
                                cx.notify();
                            })),
                    ),
            );
        }
        // `.playbar-center` is `clamp(340px, 40vw, 580px)`, and the theme holds it
        // back by whatever the artwork column and the control column leave, so the
        // three never stand on each other.
        let center = crate::theme::playbar_center(
            f32::from(window.viewport_size().width),
            self.settings.mode == "Classic",
        );
        // Karaoke replaces the whole window, and its own progress control
        // carries the same identity as the play bar's, so the bar stands down
        // rather than putting two of them in the same frame.
        if !self.fullscreen && skin == crate::theme::Skin::Rillune {
            root = root.child(self.transport(center, cx));
        }
        // Settings is a page over the app, exactly where Riff puts it.
        if self.settings_open {
            root = root.child(self.settings_scrim(cx));
        }
        let mut view = root.child(self.overlay(cx));
        // Riff's karaoke covers the whole window, under the message droplet and
        // above everything else in the app.
        if self.fullscreen {
            view = view.child(self.karaoke(cx));
        }
        // …and Riff's mini card, which covers the window the same way.
        if self.mini {
            view = view.child(self.mini_player(cx));
        }
        // The droplet: centred on the top edge, at least 220 wide and at most
        // 480, rounded only along its bottom, on surface-container-highest.
        // GPUI has no keyframes, so it arrives and leaves at full size rather
        // than springing in; everything else is Riff's own geometry.
        let now = Instant::now();
        let live = self
            .toasts
            .iter()
            // The mini card is the whole window; a message on top of it would hide
            // the song it is there to show.
            .filter(|toast| toast.expires > now && !self.mini)
            .cloned()
            .collect::<Vec<Toast>>();
        if !live.is_empty() {
            let mut card = div()
                .flex()
                .flex_col()
                .min_w(px(crate::theme::TOAST_MIN_WIDTH))
                .max_w(px(crate::theme::TOAST_MAX_WIDTH))
                .pt(px(crate::theme::TOAST_PADDING_TOP))
                .px(px(crate::theme::TOAST_PADDING_X))
                .pb(px(crate::theme::TOAST_PADDING_BOTTOM))
                .rounded_b(px(crate::theme::TOAST_RADIUS))
                .bg(self.highest());
            for (index, toast) in live.iter().enumerate() {
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap(px(crate::theme::TOAST_ROW_GAP))
                    .py(px(crate::theme::TOAST_ROW_PADDING_Y))
                    .px(px(crate::theme::TOAST_ROW_PADDING_X))
                    .min_h(px(crate::theme::TOAST_ROW_HEIGHT))
                    .when(index > 0, |line| {
                        line.border_t_1().border_color(self.hairline())
                    })
                    .child(
                        icon(toast.kind.glyph())
                            .size(px(crate::theme::TOAST_ICON))
                            .text_color(toast.kind.color(self)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(desktop::fs(crate::theme::TOAST_TYPE))
                            .font_weight(FontWeight(crate::theme::TOAST_TYPE_WEIGHT))
                            .text_color(self.foreground())
                            .child(toast.message.clone()),
                    );
                if toast.count > 1 {
                    row = row.child(
                        div()
                            .text_size(desktop::fs(crate::theme::TOAST_BADGE))
                            .font_weight(FontWeight::BOLD)
                            .py(px(1.))
                            .px(px(crate::theme::TOAST_BADGE_PADDING_X))
                            .ml(px(6.))
                            .rounded_full()
                            .bg(self.foreground().opacity(0.16))
                            .text_color(self.foreground())
                            .child(format!("x{}", toast.count)),
                    );
                }
                card = card.child(row);
            }
            view = view.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(crate::theme::TOAST_GROUP_GAP))
                    .occlude()
                    .child(if self.motion() {
                        // Each new message slides down from the edge; the key follows
                        // the newest message so the slide plays once per message.
                        let key = format!("toast-{}", live.last().map(|t| t.id).unwrap_or(0));
                        card.relative()
                            .with_animation(
                                SharedString::from(key),
                                Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                                |c, t| c.opacity(t).top(px(-12. * (1. - t))),
                            )
                            .into_any_element()
                    } else {
                        card.into_any_element()
                    }),
            );
        }
        if self.minimize_pending && self.frames == 2 {
            self.minimize_pending = false;
            self.minimise_requests += 1;
            window.minimize_window();
        }
        if self.frames == 1 {
            // A smoke run can ask the app to change the size of its own window. That
            // is how a check shows the window is resizable rather than fixed, and that
            // the new size is what gets remembered for the next start.
            if let Ok(asked) = std::env::var("RILLUNE_RESIZE") {
                let (width, height) = asked.split_once('x').unwrap_or_default();
                let width: f32 = width.parse().unwrap_or(1200.);
                let height: f32 = height.parse().unwrap_or(800.);
                window.resize(size(px(width), px(height)));
            }
        }
        // Which frame answers a probe. The default is the third, and a run that has to
        // wait for something to finish — a search settling, for instance — asks for a
        // later one.
        // Or, when asked, the first frame after the search box has finished looking.
        // Frames are not drawn when nothing needs them, so a run that waits for a
        // search cannot name a frame number.
        let reached = self.frames >= self.probe_frame;
        let waited = self.probe_started.elapsed().as_millis() as u64 >= self.probe_after;
        let quiet = self.search_deadline.is_none() && !self.searching;
        let settled = self.probe_settled && self.frames >= 1 && quiet && (reached || waited);
        // Frames are only drawn when something needs one, so an app that settles early
        // may never reach a numbered frame at all. The probe answers at the first frame
        // that is at or past the number it was given.
        if (!self.probe_settled && self.frames >= 1 && (reached || waited)) || settled {
            // A smoke run can ask what the window ended up being, which is how the
            // mini player's size is checked against the floor the window was
            // created with.
            if let Ok(report) = std::env::var("RILLUNE_STATE") {
                let payload = serde_json::json!({
                    "playing": self.state.playing,
                    "loading": self.state.loading,
                    "queued": self.state.queue.tracks.len(),
                    "current": self
                        .state
                        .queue
                        .current
                        .map(|at| self.state.queue.tracks[at].title.clone()),
                    "sources": self
                        .state
                        .queue
                        .tracks
                        .iter()
                        .map(|track| track.source.clone())
                        .collect::<Vec<_>>(),
                    "status": self.status,
                    "sort": self.sort.clone(),
                    "page": match self.page {
                        Page::Library => "library",
                        Page::Liked => "liked",
                        Page::Queue => "queue",
                        Page::Search => "search",
                        Page::History => "history",
                        Page::Stats => "stats",
                        Page::Home => "home",
                        Page::Artists => "artists",
                        Page::Albums => "albums",
                        Page::Playlist(_) => "playlist",
                        Page::Group { .. } => "group",
                        Page::Remote(_) => "remote",
                    },
                    "offset": self.offset,
                    "groups": self.groups.len(),
                    "groupKind": match &self.page {
                        Page::Group { kind, .. } => Some(*kind),
                        _ => None,
                    },
                    "groupName": match &self.page {
                        Page::Group { name, .. } => Some(name.clone()),
                        _ => None,
                    },
                    "rows": self.rows.len(),
                    "results": self.results.len(),
                    "frames": self.frames,
                    "autoplay": self.settings.autoplay,
                    "recommendation": self.settings.recommendation.clone(),
                    "queueLength": self.state.queue.tracks.len(),
                    "radioPlan": self
                        .state
                        .queue
                        .current()
                        .map(|current| {
                            let pool = self.store.radio_pool(300).unwrap_or_default();
                            let queued: Vec<String> = self
                                .state
                                .queue
                                .tracks
                                .iter()
                                .map(|track| track.id.clone())
                                .collect();
                            crate::model::similar(
                                current,
                                &pool,
                                &queued,
                                crate::model::RADIO_RUN,
                                &self.settings.recommendation,
                            )
                            .iter()
                            .map(|track| {
                                serde_json::json!({ "id": track.id, "artist": track.artist })
                            })
                            .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    "memory": crate::app::memory_report(),
                    "total": self.total,
                    // How far the page on show can be scrolled, which is how a check
                    // tells a scrollable page from one that is simply too tall and has
                    // its lower half cut off.
                    // What the chosen look actually is at runtime, so a check can see
                    // that a look was applied rather than merely stored.
                    "look": self.look().name,
                    // Everything the settings hold, so a check can see what a control
                    // actually changed instead of trusting what the control looks like.
                    "settings": serde_json::to_value(&self.settings).unwrap_or_default(),
                    // How many sliders the sound card holds, asked of the app rather than
                    // counted in its source.
                    "soundControls": self.effects.len(),
                    "lookPadding": self.look().row_padding,
                    "lookRadius": self.look().radius,
                    "lookText": self.look().list_text,
                    "lookHairline": self.look().hairline,
                    "lookColumns": self.look().columns,
                    // Whether the sidebar's playlist list has anywhere to go, how many
                    // playlists it is carrying, and whether the search box has words in
                    // it (which is when its clear button appears).
                    "sidebarScroll": f32::from(self.scroll_sidebar.max_offset().height) > 0.,
                    "playlists": self.playlists.len(),
                    "searchClear": !self.search.read(cx).value().is_empty(),
                    "suggestionsShown": self.suggestions,
                    "lyricsPanel": self.lyrics_panel,
                    "lyrics": {
                        "lines": self.lyrics.lines.len(),
                        "synchronized": self.lyrics.synchronized,
                        "linesWithWords": self.lyrics.words.iter().filter(|w| !w.is_empty()).count(),
                        "instrumental": self.lyrics.instrumental,
                        "credit": self.lyrics.credit,
                        "loading": self.lyric_loading,
                        "first": self.lyrics.lines.iter().take(3).map(|(at, l)| format!("{at:.2} {l}")).collect::<Vec<_>>(),
                        "translated": self.translation.as_ref().map_or(0, |t| t.lines.iter().filter(|l| !l.is_empty()).count()),
                        "translationShown": self.translation_shown,
                    },
                    "settingsOpen": self.settings_open,
                    "rightPanel": self.right_panel,
                    "modal": self.modal_name(),
                    "lyricsShown": self.right_panel && self.lyrics_panel,
                    // Asked of the window rather than read from the field the app keeps
                    // for its own drawing, so a check sees what the compositor is doing
                    // to the window right now.
                    "windowActive": window.is_window_active(),
                    "windowSize": [self.viewport_width, self.viewport_height],
                    "minimiseRequests": self.minimise_requests,
                    "devicesOpen": self.devices_open,
                    // What the top bar needs at this width, so a check can see that the
                    // window buttons still have room.
                    "navNeeded": crate::theme::top_nav_minimum(self.viewport_width),
                    "windowWidth": self.viewport_width,
                    "scrollMaxY": match self.page {
                        Page::Home => f32::from(self.scroll_home.max_offset().height) > 0.,
                        Page::Artists | Page::Albums => {
                            f32::from(self.scroll_group.max_offset().height) > 0.
                        }
                        _ => self.scroll_rows.is_scrollable(),
                    },
                });
                let _ = std::fs::write(report, payload.to_string());
                std::process::exit(0);
            }
            if let Ok(report) = std::env::var("RILLUNE_BOUNDS") {
                let payload = serde_json::json!({
                    "width": self.viewport_width,
                    "height": self.viewport_height,
                    "mini": self.mini,
                    "karaoke": self.fullscreen,
                    "build": if cfg!(debug_assertions) { "debug" } else { "release" },
                });
                let _ = std::fs::write(report, payload.to_string());
                std::process::exit(0);
            }
        }
        if !self.first_frame {
            self.first_frame = true;
            if self.opening {
                self.opening = false;
                self.command(Command::Play, cx);
            }
            // A cold start probe: write how long the process took to build its
            // first frame, then leave. This is how the release build is measured
            // against the debug one.
            if let Ok(report) = std::env::var("RILLUNE_STARTUP") {
                let started = START.get().copied().unwrap_or_else(std::time::Instant::now);
                let payload = serde_json::json!({
                    "startupMs": started.elapsed().as_secs_f64() * 1000.,
                    "build": if cfg!(debug_assertions) { "debug" } else { "release" },
                });
                let _ = std::fs::write(report, payload.to_string());
                // Leaving from inside a frame draw is not honoured by the
                // platform until the next event poll, and this probe wants the
                // shortest honest measurement of a cold start.
                std::process::exit(0);
            }
        }
        // Square covers asked for while drawing are picked up by the poll loop.
        if self.squares.pending() {
            self.wake(cx);
        }
        // The shortcuts hang on the window's outermost element, the frame around
        // this view, so a key with nothing focused still reaches them.
        let _ = window;
        view
    }
}
impl Drop for PlayerApp {
    fn drop(&mut self) {
        self.state = self.engine.flush();
        Arc::make_mut(&mut self.state.queue).resume_playing = self.handing_over.unwrap_or(false);
        self.save();
    }
}
fn icon(name: &str) -> Icon {
    Icon::default().path(format!("rillune/{name}.svg"))
}
fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, icon: IconName) -> Button {
    Button::new(id).ghost().icon(icon).tooltip(label).small()
}
/// `.track-row-actions button` is a 32 pixel button holding an 18 pixel glyph
/// from Riff's own icon set, drawn in the caller's colour — `on-surface-variant`
/// at rest, `primary` when the row's state is already on. The label survives as
/// a tooltip.
fn glyph_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    glyph: &'static str,
    colour: Hsla,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .p_0()
        .flex_shrink_0()
        .w(px(crate::theme::ROW_ACTION))
        .h(px(crate::theme::ROW_ACTION))
        .justify_center()
        .text_color(colour)
        .tooltip(label)
        .child(icon(glyph).size(px(crate::theme::CONTROL_GLYPH)))
}
fn section(title: &str, subtitle: &str) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(desktop::fs(20.))
                .font_weight(FontWeight::BOLD)
                .child(title.to_owned()),
        )
        .child(div().text_size(desktop::fs(14.)).opacity(0.7).child(subtitle.to_owned()))
        .into_any_element()
}
/// Status words that only repeat what a control already shows.
fn routine_status(text: &str) -> bool {
    ["Shuffle ", "Repeat ", "Volume ", "Muted", "Sound on", "Tools ready", "Radio added"]
        .iter()
        .any(|p| text.starts_with(p))
}

/// Whether settings ask for the light palette: Light, or System on a light desktop.
fn light_mode(settings: &Settings, system_light: bool) -> bool {
    match settings.color_mode.as_str() {
        "Light" => true,
        "System" => system_light,
        _ => settings.theme == "Light",
    }
}

fn clock(seconds: f64) -> String {
    let n = seconds.max(0.) as u64;
    format!("{}:{:02}", n / 60, n % 60)
}

pub fn run() -> anyhow::Result<()> {
    Application::new()
        .with_assets(crate::icons::Assets)
        .run(|cx| {
            gpui_component::init(cx);
            // The faces Rillune ships with have to be in the text system before
            // the first window asks for one.
            if let Err(e) = crate::fonts::register(cx) {
                eprintln!("Rillune could not register its own fonts: {e}");
            }
            cx.bind_keys(keys::bindings());
            Theme::change(ThemeMode::Dark, None, cx);
            let saved = Store::open(&store::data_dir().join("library.sqlite"))
                .and_then(|s| s.state::<Settings>("settings"))
                .unwrap_or_default();
            let classic = saved.mode == "Classic";
            // A capture run asks for an exact window so two pictures can be
            // lined up pixel for pixel.
            let asked = std::env::var("RILLUNE_WINDOW").ok();
            let exact = asked
                .as_deref()
                .and_then(|spec| spec.split_once('x'))
                .and_then(|(w, h)| {
                    let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>()) else {
                        return None;
                    };
                    Some(size(px(w.max(640.)), px(h.max(420.))))
                });
            // Where the window was last time, folded back into what is possible on
            // the screen it is being put on this time.
            let screen = cx
                .primary_display()
                .map(|display| display.bounds())
                .map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height)));
            let remembered = crate::theme::remembered_window(saved.window, screen);
            let opening = exact.unwrap_or_else(|| match remembered {
                Some((_, _, width, height)) => size(px(width), px(height)),
                None if classic => size(px(900.), px(540.)),
                None => size(px(1440.), px(920.)),
            });
            // A compositor that reports no position at all — Wayland does this — gets
            // the window centred rather than pinned to the top left corner.
            let bounds = match remembered {
                Some((x, y, _, _)) if exact.is_none() && (x != 0. || y != 0.) => Bounds {
                    origin: point(px(x), px(y)),
                    size: opening,
                },
                _ => Bounds::centered(None, opening, cx),
            };
            let (opened, dropped) = opened_files(&std::env::args().skip(1).collect::<Vec<_>>());
            let notice = if dropped == 0 {
                String::new()
            } else {
                format!(
                    "{} {} could not be opened.",
                    dropped,
                    if dropped == 1 { "file" } else { "files" }
                )
            };
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Rillune".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    // Riff sets its own floor at 800 × 540, and that floor is
                    // what keeps its chrome from ever colliding. Rillune used to
                    // ask for more, which hid the fact that its own narrow-window
                    // rules could never be reached. GPUI fixes the floor when the
                    // window is created and cannot change it afterwards, so the
                    // window is created at the mini player's floor and Riff's
                    // working floor is held by the app itself.
                    window_min_size: Some(size(
                        px(crate::theme::WINDOW_CREATE_MIN_WIDTH),
                        px(crate::theme::WINDOW_CREATE_MIN_HEIGHT),
                    )),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_min_size(size(
                        px(crate::theme::WINDOW_MIN_WIDTH),
                        px(crate::theme::WINDOW_MIN_HEIGHT),
                    ));
                    let app = cx.new(|cx| {
                        let mut app = PlayerApp::new(window, cx, opened.clone());
                        if !notice.is_empty() && app.status.is_empty() {
                            app.status = notice.clone();
                        }
                        app
                    });
                    // The bars draw in a layer beside the player so their thirty readings
                    // a second do not redraw the whole window.
                    let levels = app.read(cx).engine.levels_handle();
                    let target = app.read(cx).viz_target.clone();
                    let viz = cx.new(|_| vizlayer::VizLayer::new(target, levels));
                    app.update(cx, |app, _| app.viz_layer = Some(viz.clone()));
                    let focus = app.read(cx).key_focus.clone();
                    focus.focus(window);
                    let feed = app.read(cx).lyrics_feed.clone();
                    let weak = app.downgrade();
                    let lyrics = cx.new(|_| lyricslayer::LyricsLayer::new(feed, weak));
                    app.update(cx, |app, _| app.lyrics_layer = Some(lyrics.clone()));
                    let frame = cx.new(|_| vizlayer::Frame { app, viz, lyrics, focus });
                    vizlayer::start_frame_log();
                    cx.new(|cx| Root::new(frame, window, cx))
                },
            )
            .expect("open native window");
            cx.activate(true);
        });
    Ok(())
}

/// What the command line asked to be opened. A file manager tells the desktop "open
/// this with Rillune" by appending the file, sometimes as a path and sometimes as a
/// `file://` link, so both are taken; anything that is not a readable audio file is
/// counted and named on the status strip rather than passed over in silence.
fn opened_files(arguments: &[String]) -> (Vec<Track>, usize) {
    let paths: Vec<PathBuf> = arguments
        .iter()
        .filter(|argument| !argument.starts_with('-'))
        .map(|argument| {
            PathBuf::from(
                argument
                    .strip_prefix("file://")
                    .map(decode_link)
                    .unwrap_or_else(|| argument.clone()),
            )
        })
        .collect();
    let tracks = dropped_tracks(&paths);
    let dropped = paths.len().saturating_sub(tracks.len());
    (tracks, dropped)
}
/// What this process is holding, in kilobytes, read from the kernel rather than
/// guessed at: current resident memory and the high-water mark it has reached. A
/// program chosen to be light has to be able to say how light it is.
pub fn memory_report() -> serde_json::Value {
    let read = |key: &str| -> u64 {
        let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix(key)
                && let Some(value) = rest.split(':').nth(1).map(|value| {
                    value
                        .trim()
                        .trim_end_matches(" kB")
                        .parse::<u64>()
                        .unwrap_or(0)
                })
            {
                return value;
            }
        }
        0
    };
    serde_json::json!({
        "residentKb": read("VmRSS"),
        "peakKb": read("VmHWM"),
        "mappedKb": read("VmSize"),
    })
}

/// The few escapes a file name can carry in a `file://` link. Bytes are kept as
/// bytes so a name in another alphabet survives.
fn decode_link(link: &str) -> String {
    let source = link.as_bytes();
    let mut bytes = Vec::with_capacity(source.len());
    let mut index = 0;
    while index < source.len() {
        if source[index] == b'%' && index + 2 < source.len() {
            let hex = &link[index + 1..index + 3];
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                bytes.push(value);
                index += 3;
                continue;
            }
        }
        bytes.push(source[index]);
        index += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// One line of the message droplet.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    /// Riff tints the mark by kind: the accent for news, its error red for bad
    /// news.
    fn color(self, app: &PlayerApp) -> Hsla {
        match self {
            ToastKind::Info => app.accent(),
            ToastKind::Success => rgb(crate::theme::TOAST_SUCCESS).into(),
            ToastKind::Warning => rgb(crate::theme::TOAST_WARNING).into(),
            ToastKind::Error => app.danger(),
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            ToastKind::Info => "toast-info",
            ToastKind::Success => "toast-success",
            ToastKind::Warning => "toast-warning",
            ToastKind::Error => "toast-error",
        }
    }
    /// Bad news is held on screen longer than news.
    fn lifetime(self) -> Duration {
        Duration::from_millis(match self {
            ToastKind::Info | ToastKind::Success | ToastKind::Warning => {
                crate::theme::TOAST_LIFE_MS
            }
            ToastKind::Error => crate::theme::TOAST_ERROR_MS,
        })
    }
}

#[derive(Clone)]
struct Toast {
    id: u64,
    message: String,
    kind: ToastKind,
    count: usize,
    expires: Instant,
}

/// Riff's rules for the card: the same thing said twice raises a count on the
/// line already there and restarts its clock, and the card holds at most four
/// lines, the oldest giving way.
fn push_toast(
    toasts: &mut Vec<Toast>,
    message: &str,
    kind: ToastKind,
    now: Instant,
    next_id: &mut u64,
) -> Toast {
    if let Some(existing) = toasts
        .iter_mut()
        .find(|toast| toast.message == message && toast.kind == kind)
    {
        existing.count += 1;
        existing.expires = now + kind.lifetime();
        return existing.clone();
    }
    if toasts.len() >= crate::theme::TOAST_ROWS_MAX {
        toasts.remove(0);
    }
    let toast = Toast {
        id: *next_id,
        message: message.to_owned(),
        kind,
        count: 1,
        expires: now + kind.lifetime(),
    };
    *next_id += 1;
    toasts.push(toast.clone());
    toast
}

/// What a drop hands the queue: every path the library will accept, in the
/// order it arrived, with folders and pictures left where they are.
fn dropped_tracks(paths: &[PathBuf]) -> Vec<Track> {
    paths
        .iter()
        .filter(|path| crate::model::supported(path))
        .filter_map(|path| Track::local(path).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::opened_files;

    /// Files handed over by a file manager become a queue, and what could not be
    /// read is counted rather than hidden.
    #[test]
    fn the_command_line_can_open_a_song() {
        let dir = std::env::temp_dir().join(format!("rillune-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let one = dir.join("First Song.wav");
        let two = dir.join("Second Song.wav");
        crate::verify::wave(&one, 1).unwrap();
        crate::verify::wave(&two, 1).unwrap();
        let mut arguments = vec![one.display().to_string()];
        // A spaced name arrives as a link, and a folder or a missing file is not a song.
        arguments.push(format!(
            "file://{}",
            two.display().to_string().replace(' ', "%20")
        ));
        arguments.push(dir.display().to_string());
        arguments.push("/no/such/song.mp3".into());
        arguments.push("--flag".into());
        let (tracks, dropped) = opened_files(&arguments);
        assert_eq!(tracks.len(), 2, "both songs are taken");
        assert_eq!(
            tracks
                .iter()
                .map(|track| track.title.as_str())
                .collect::<Vec<_>>()
                .join(" / "),
            "First Song / Second Song",
            "with their names, including the one that came as a link"
        );
        assert_eq!(dropped, 2, "the folder and the missing file are counted");
        let (none, skipped) = opened_files(&["--flag".to_string()]);
        assert!(none.is_empty() && skipped == 0, "flags are not files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::library_view::empty_words;
    use super::{Page, Toast, ToastKind, dropped_tracks, push_toast};
    use std::time::{Duration, Instant};

    /// An empty list has to say something, and Riff has a line ready for each
    /// kind of list.
    #[test]
    fn an_empty_list_says_what_riff_says() {
        // Each empty page says what would be here and how it fills; the action
        // button under the words is the step itself.
        let words = [
            (
                Page::Library,
                "Add files or a folder from your computer, or download songs you stream.",
            ),
            (Page::Search, "No matching tracks. Try a different search."),
            (Page::Liked, "Press the heart on any song and it is kept here."),
            (
                Page::Playlist(4),
                "Right-click any song and choose a playlist to file it here.",
            ),
            (
                Page::Queue,
                "Play a song, an album or a playlist and what comes next lines up here.",
            ),
            (Page::History, "What you play shows up here, newest first."),
        ];
        for (page, expected) in words {
            assert_eq!(empty_words(&page), expected);
        }
    }

    /// Riff paints four kinds of mark, each in its own colour and each held on
    /// screen for its own length of time.
    #[test]
    fn every_kind_of_message_has_its_own_mark_and_its_own_clock() {
        assert_eq!(ToastKind::Info.glyph(), "toast-info");
        assert_eq!(ToastKind::Success.glyph(), "toast-success");
        assert_eq!(ToastKind::Warning.glyph(), "toast-warning");
        assert_eq!(ToastKind::Error.glyph(), "toast-error");
        assert_eq!(crate::theme::TOAST_SUCCESS, 0x388e3c);
        assert_eq!(crate::theme::TOAST_WARNING, 0xf9a825);
        assert_eq!(
            ToastKind::Success.lifetime(),
            Duration::from_millis(crate::theme::TOAST_LIFE_MS)
        );
        assert_eq!(
            ToastKind::Warning.lifetime(),
            Duration::from_millis(crate::theme::TOAST_LIFE_MS)
        );
        assert!(ToastKind::Error.lifetime() > ToastKind::Info.lifetime());
    }

    #[test]
    fn saying_the_same_thing_twice_raises_a_count_not_a_second_line() {
        let start = Instant::now();
        let mut toasts: Vec<Toast> = Vec::new();
        let mut ids = 0;
        let first = push_toast(
            &mut toasts,
            "Downloading now",
            ToastKind::Info,
            start,
            &mut ids,
        );
        let again = push_toast(
            &mut toasts,
            "Downloading now",
            ToastKind::Info,
            start + Duration::from_millis(400),
            &mut ids,
        );
        assert_eq!(toasts.len(), 1, "one line for one message");
        assert_eq!(again.count, 2, "the repeat raises a count");
        assert_eq!(again.id, first.id);
        assert!(
            again.expires > first.expires,
            "the repeat restarts the clock"
        );
        assert_eq!(
            push_toast(
                &mut toasts,
                "Lost the connection",
                ToastKind::Error,
                start,
                &mut ids
            )
            .count,
            1,
            "different news gets its own line"
        );
    }

    #[test]
    fn the_card_holds_four_lines_and_bad_news_lingers_longer() {
        let start = Instant::now();
        let mut toasts: Vec<Toast> = Vec::new();
        let mut ids = 0;
        for index in 0..6 {
            push_toast(
                &mut toasts,
                &format!("Line {index}"),
                ToastKind::Info,
                start,
                &mut ids,
            );
        }
        assert_eq!(toasts.len(), crate::theme::TOAST_ROWS_MAX);
        assert_eq!(toasts[0].message, "Line 2", "the oldest line gives way");
        let info = push_toast(&mut toasts, "News", ToastKind::Info, start, &mut ids);
        let bad = push_toast(&mut toasts, "Bad news", ToastKind::Error, start, &mut ids);
        assert_eq!(info.kind.lifetime(), Duration::from_millis(2600));
        assert_eq!(bad.kind.lifetime(), Duration::from_millis(4000));
        assert!(bad.expires > info.expires);
    }

    #[test]
    fn a_drop_hands_the_queue_only_the_files_that_can_play() {
        let tag = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or_default();
        let directory = std::env::temp_dir().join(format!("rillune-drop-{tag}"));
        std::fs::create_dir_all(&directory).unwrap();
        let song = directory.join("Second Wind.mp3");
        std::fs::write(&song, b"no tags here").unwrap();
        let cover = directory.join("art.jpg");
        std::fs::write(&cover, b"not audio").unwrap();
        let folder = directory.join("album.flac");
        std::fs::create_dir_all(&folder).unwrap();
        let paths = [song, cover, directory.join("Gone.flac"), folder];
        let taken = dropped_tracks(&paths);
        assert_eq!(taken.len(), 1, "only the audio file that exists is taken");
        assert_eq!(
            taken[0].title, "Second Wind",
            "a file with no tags plays under its own name"
        );
        std::fs::remove_dir_all(&directory).ok();
    }
}
