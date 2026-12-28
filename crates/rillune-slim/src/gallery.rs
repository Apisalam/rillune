//! The window without a window: every page, menu and layer drawn into a picture with invented
//! songs, under a clock of the test's own. What a listener does with the pointer and the
//! keyboard is done here too, so that what answers it can be seen and checked.
//!
//! `RILLUNE_GALLERY=<folder>` with `cargo test -p rillune-slim --release gallery -- --ignored`
//! saves the pictures. `RILLUNE_GALLERY_ONLY=home,menu` keeps to some of them,
//! `RILLUNE_GALLERY_LOOKS=dark,light` to some looks and `RILLUNE_GALLERY_SIZE=960x600` is
//! another size than 1440x900.

use super::{Head, LIST_QUICK, SONG_QUICK, put_with, song_entries, tile_entries};
use crate::{
    About, AboutWork, AppWindow, ArtistLink, Choice, DeviceRow, Devices, HomeShelf, ImportSong, Importing, Line, Lists, Menu, Nav, Page, Pair, Player, PresetCard, Prefs, QualityRow, SaveFormat, SaveItem, Saving,
    Sleep, Song, Sound, SourceRow, Sources, Stats, Swatch, Theme, Tile, Tip, UpdateLine, Updater, Welcome, draw, look, shared,
};
use rillune_core::model::{Settings, Track, built_in_themes};
use slint::{
    ComponentHandle, Image, LogicalPosition, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel,
    platform::{
        Key, Platform, PointerEventButton, WindowAdapter, WindowEvent as E,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

struct Still {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<u64>>,
}
impl Platform for Still {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(self.clock.get())
    }
}

/// The window, what it is drawn into, and the time it believes it is.
struct Rig {
    ui: AppWindow,
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<u64>>,
    paper: SharedPixelBuffer<Rgb8Pixel>,
}

const ARTISTS: [&str; 10] = [
    "The Velvet Harbours", "Mira Solenne", "Copper Kite", "Juno Fathom", "Halden & Rue", "Night Orchard", "Orrin Vale", "Saffron Transit", "Little Meridian", "Tomas Wrenfield",
];
const ALBUMS: [&str; 10] = [
    "Low Tide Letters", "Paper Moons", "Kestrel Season", "Deep Field Radio", "Rooms Without Clocks", "Fig and Thunder", "A Slow Cartography", "Platform Nine Sleepers", "Postcards to the Equator", "Winter Allotment",
];
const TITLES: [&str; 14] = [
    "Amber Harbour", "Quiet Lanterns", "The Long Way Round the Lighthouse and Back Again Before the Weather Turns (Extended Evening Version)", "Paper Satellite", "Hollow Garden", "Silver Engines", "Distant Morning",
    "Velvet Staircase", "Northern Signals (Live at the Boathouse)", "Slow Orchard", "Electric Coastline", "Second Letters", "Painted Parade", "Restless Shoreline",
];

fn list<T: Clone + 'static>(all: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(all))
}

/// A picture nobody made: bands and a disc in two colours of its own.
fn cover(n: usize, side: u32) -> Image {
    let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(side, side);
    let hue = |t: f32| {
        let c = |shift: f32| (0.5 + 0.42 * ((t + shift) * std::f32::consts::TAU).cos()) * 255.;
        [c(0.), c(0.33), c(0.67)]
    };
    let (a, b) = (hue(n as f32 * 0.137), hue(n as f32 * 0.137 + 0.38));
    let s = side as f32;
    for (i, p) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % side) as f32 / s, (i as u32 / side) as f32 / s);
        let disc = ((0.27 - ((x - 0.5).powi(2) + (y - 0.42).powi(2)).sqrt()) * s).clamp(0., 1.);
        let band = if n.is_multiple_of(2) && (y * 9. + x * 1.5) as i32 % 2 == 0 { 0.16 } else { 0. };
        let mixed = |k: usize| {
            let ground = a[k] * (0.35 + 0.55 * y) * (1. - band);
            (ground + (b[k] - ground) * disc) as u8
        };
        *p = Rgb8Pixel { r: mixed(0), g: mixed(1), b: mixed(2) };
    }
    Image::from_rgb8(out)
}

fn song(i: usize) -> Song {
    let who = (i * 3 + 1) % ARTISTS.len();
    Song {
        title: TITLES[i % TITLES.len()].into(),
        artist: ARTISTS[who].into(),
        artist_id: shared(&format!("UC{who}")),
        known: i != 9,
        // Every third song has a guest.
        artists: if i % 3 == 2 { list([who, (who + 4) % 10].map(|w| ArtistLink { name: ARTISTS[w].into(), id: shared(&format!("UC{w}")) }).to_vec()) } else { ModelRc::default() },
        album: ALBUMS[who].into(),
        length: shared(&format!("{}:{:02}", 2 + i % 4, (i * 17 + 9) % 60)),
        cover: cover(who, 44),
        has_cover: i % 7 != 5,
        playing: i == 1,
        liked: i % 4 == 1,
        plays: shared(&format!("{},{:03}", 9 + i * 7 % 80, i * 131 % 1000)),
        share: 1. / (1. + i as f32 * 0.2),
        count: shared(&format!("{} plays", 60usize.saturating_sub(i * 3))),
        ..Song::default()
    }
}
fn songs(n: usize) -> ModelRc<Song> {
    list((0..n).map(song).collect())
}
fn tile(i: usize, kind: &str, side: u32) -> Tile {
    let who = (i * 3 + 1) % ARTISTS.len();
    let artist = kind == "artist";
    Tile {
        title: match kind {
            "artist" => ARTISTS[who].into(),
            "playlist" => ["Kitchen, Sunday", "Long drives after dark", "Focus", "For the garden", "Rain on the skylight"][i % 5].into(),
            "mix" => ["Night Orchard mix", "Slow mornings", "Found this week", "Copper Kite mix", "Deep cuts"][i % 5].into(),
            _ => ALBUMS[who].into(),
        },
        subtitle: match kind {
            "artist" => "Artist".into(),
            "playlist" => shared(&format!("Playlist · {} songs", 9 + i * 5)),
            "mix" => "The Velvet Harbours, Mira Solenne, Juno Fathom and more".into(),
            _ => shared(&format!("{} · {}", ARTISTS[who], 2009 + i)),
        },
        cover: cover(who + i, side),
        has_cover: i % 6 != 4,
        kind: kind.into(),
        key: shared(&format!("{kind}-{i}")),
        round: artist,
        ..Tile::default()
    }
}
fn tiles(n: usize, kind: &str, side: u32) -> ModelRc<Tile> {
    list((0..n).map(|i| tile(i, kind, side)).collect())
}
fn shelf(title: &str, kind: &str, note: &str) -> HomeShelf {
    HomeShelf { key: if kind == "artist" { "artists".into() } else { "x".into() }, title: title.into(), note: note.into(), tiles: tiles(9, kind, 192), ..HomeShelf::default() }
}

fn looks() -> Vec<(String, Settings, bool)> {
    let of = |mode: &str| Settings { color_mode: mode.into(), ..Settings::default() };
    let mut all = vec![
        ("dark".to_owned(), of("Dark"), true),
        ("light".into(), of("Light"), true),
        ("dark-plain".into(), of("Dark"), false),
        ("light-plain".into(), of("Light"), false),
    ];
    for mode in ["Dark", "Light"] {
        for (corner, density) in [("Sharp", "Compact"), ("Round", "Spacious")] {
            all.push((format!("{}-{}", mode.to_lowercase(), corner.to_lowercase()), Settings { corner_style: corner.into(), density: density.into(), ..of(mode) }, true));
        }
    }
    for t in built_in_themes() {
        let s = Settings {
            color_mode: t.color_mode.clone(),
            accent: t.accent.clone(),
            palette_style: t.palette_style.clone(),
            theme_intensity: t.intensity,
            theme_brightness: t.brightness,
            custom_background: t.background.clone(),
            custom_surface: t.surface.clone(),
            custom_text: t.text.clone(),
            ..Settings::default()
        };
        all.push((format!("theme-{}", t.name.to_lowercase().replace(' ', "-")), s, true));
    }
    all
}

impl Rig {
    fn new(size: (u32, u32), all: bool) -> Self {
        let window = MinimalSoftwareWindow::new(if all { RepaintBufferType::NewBuffer } else { RepaintBufferType::ReusedBuffer });
        let clock = Rc::new(Cell::new(1000));
        slint::platform::set_platform(Box::new(Still { window: window.clone(), clock: clock.clone() })).expect("a thread of its own");
        let ui = AppWindow::new().expect("the window");
        window.set_size(slint::PhysicalSize::new(size.0, size.1));
        ui.show().expect("shown");
        let rig = Self { ui, window, clock, paper: SharedPixelBuffer::new(size.0, size.1) };
        rig.wire();
        rig.fill();
        rig
    }
    /// What the program would do when it is asked, as far as a picture needs it.
    fn wire(&self) {
        let nav = self.ui.global::<Nav>();
        let weak = self.ui.as_weak();
        nav.on_navigate(move |p| weak.unwrap().global::<Nav>().set_page(p));
    }
    fn wear(&self, s: &Settings, rich: bool) {
        look::apply(&self.ui, s, true);
        look::washes(&self.ui, s, true, rich);
        let p = self.ui.global::<Player>();
        let (deep, ink) = look::deep_tint(s, true);
        p.set_tint_deep(deep);
        p.set_ink(ink);
        self.pictures(s);
    }
    fn pictures(&self, s: &Settings) {
        let t = self.ui.global::<Theme>();
        let g = self.ui.global::<Sound>();
        let eq = [4., 5., 2., 0., -2., -3., 0., 2., 3.5, 1.];
        g.set_curve(draw::curve(&eq, t.get_lit()));
        g.set_dial(draw::dial(1.12, t.get_lit(), t.get_border(), t.get_raised(), t.get_border()));
        let cards = ["Default", "Sped up", "Slowed + reverb", "Bass boost", "Vocal clarity", "Late night", "My sound 1"];
        g.set_cards(list(
            cards
                .iter()
                .enumerate()
                .map(|(i, n)| PresetCard {
                    name: (*n).into(),
                    curve: draw::small_curve(&eq.map(|g| g * (i as f32 - 2.) / 2.), 1., if i == 3 { t.get_on_accent_container() } else { t.get_muted() }),
                    on: i == 3,
                    own: i == 6,
                })
                .collect(),
        ));
        self.ui.global::<Sleep>().set_ring(draw::ring(0.62, t.get_accent(), t.get_highest()));
        let p = self.ui.global::<Prefs>();
        p.set_color_mode(shared(&s.color_mode));
        p.set_corners(shared(&s.corner_style));
        p.set_density(shared(&s.density));
        p.set_accents(list(look::swatches().iter().map(|(n, c)| Swatch { label: (*n).into(), value: shared(&look::accent_key(*c)), swatch: look::color(*c) }).collect()));
        p.set_accent(shared(&look::accent_key(rillune_core::theme::accent(&s.accent))));
    }
    fn fill(&self) {
        let ui = &self.ui;
        ui.set_frameless(true);
        let p = ui.global::<Player>();
        p.set_title("Distant Morning (Live at the Boathouse)".into());
        p.set_artist("Mira Solenne, Orrin Vale".into());
        p.set_known(true);
        p.set_artists(list(["Mira Solenne", "Orrin Vale"].map(|n| ArtistLink { name: n.into(), id: "UC1".into() }).to_vec()));
        p.set_album("Paper Moons".into());
        p.set_quality("FLAC 24/96".into());
        p.set_cover(cover(1, 52));
        p.set_art(cover(1, 300));
        p.set_art_before(cover(1, 300));
        p.set_art_full(cover(1, 380));
        p.set_has_cover(true);
        p.set_has_track(true);
        p.set_progress(0.37);
        p.set_elapsed("1:24".into());
        p.set_total("3:48".into());
        p.set_timed(true);
        let words = [
            "Paper boats along the gutter line", "You folded every one from yesterday", "The street lamps hum a borrowed tune", "And nobody is hurrying away", "Oh, leave the porch light on for me",
            "I'm walking slow, I'm walking slow", "There is a harbour in your voice", "And that is where the evenings go",
        ];
        p.set_lines(list(words.iter().enumerate().map(|(i, t)| Line { text: (*t).into(), index: i as i32, ..Line::default() }).collect()));
        p.set_line(2);
        p.set_bars(list((0..28).map(|i| 0.2 + 0.6 * ((i * 7 % 11) as f32 / 11.)).collect()));
        let nav = ui.global::<Nav>();
        nav.set_items(tiles(5, "playlist", 44));
        nav.set_recent(tiles(3, "album", 44));
        nav.set_liked_count("23 songs".into());
        nav.set_can_back(true);
        let l = ui.global::<Lists>();
        l.set_greeting("Good evening".into());
        let mut jump: Vec<Tile> = (0..8).map(|i| tile(i, ["playlist", "album", "song", "artist"][i % 4], 60)).collect();
        jump[0].kind = "liked".into();
        jump[0].title = "Liked Songs".into();
        jump[1].current = true;
        for (i, t) in jump.iter_mut().enumerate() {
            t.progress = i as f32 * 0.12;
        }
        l.set_jump(list(jump));
        l.set_shelves(list(vec![shelf("Made for you", "mix", ""), shelf("Your artists", "artist", "Show all"), shelf("Albums you come back to", "album", "")]));
        l.set_songs(songs(14));
        l.set_up_next(songs(12));
        l.set_ideas(songs(6));
        l.set_ideas_note("From what is in this playlist".into());
        l.set_grid(tiles(18, "album", 192));
        l.set_count_note("125 songs · 8 h 12 min".into());
        self.header("Playlist", "playlist", "Long drives after dark", "", "38 songs · 2 h 31 min");
        let st = ui.global::<Stats>();
        st.set_plays("412".into());
        st.set_listening("26 h".into());
        st.set_songs("118".into());
        st.set_artists("10".into());
        st.set_note("Counted on this computer, from what was played to the end.".into());
        st.set_top(tiles(6, "artist", 128));
        let src = ui.global::<Sources>();
        let source = |name: &str, note: &str, chip: &str, chosen| SourceRow { name: name.into(), note: note.into(), chip: chip.into(), chosen };
        src.set_rows(list(vec![source("YouTube Music", "Everything, in good quality", "OPUS", true), source("TIDAL", "Previews of thirty seconds", "PREVIEW", false), source("SoundCloud", "Uploads by the artists", "AAC", false)]));
        let step = |name: &str, note: &str, level, chosen| QualityRow { key: name.into(), name: name.into(), note: note.into(), level, chosen };
        src.set_qualities(list(vec![step("Low", "64 kbit/s", 1, false), step("Medium", "128 kbit/s", 2, false), step("High", "160 kbit/s", 3, true), step("Max", "The best there is", 4, false)]));
        src.set_step(2);
        src.set_badge("High".into());
        src.set_now("OPUS 160".into());
        src.set_detail("About 70 MB an hour.".into());
        let snd = ui.global::<Sound>();
        snd.set_eq(list(vec![4., 5., 2., 0., -2., -3., 0., 2., 3.5, 1.]));
        snd.set_bars(list((0..48).map(|i| 0.15 + 0.6 * ((i * 13 % 17) as f32 / 17.)).collect()));
        snd.set_speed(1.12);
        snd.set_speed_note("+2.0 semitones".into());
        snd.set_reverb(0.3);
        snd.set_ranges(list(vec![20., 20000., 250., 4000., 20., 250.]));
        let sl = ui.global::<Sleep>();
        sl.set_on(true);
        sl.set_choice("30".into());
        sl.set_big("18:36".into());
        sl.set_small("until it fades out".into());
        self.saving();
        self.others();
    }
    fn header(&self, kind: &str, page: &str, title: &str, artist: &str, detail: &str) {
        let l = self.ui.global::<Lists>();
        l.set_page_kind(page.into());
        l.set_page_key("2".into());
        l.set_header_kind(kind.into());
        l.set_header_title(title.into());
        l.set_header_artist(artist.into());
        l.set_header_known(!artist.is_empty());
        l.set_header_detail(detail.into());
        l.set_header_cover(cover(3, 232));
        l.set_header_has_cover(true);
    }
    fn saving(&self) {
        let g = self.ui.global::<Saving>();
        let f = |key: &str, name: &str, note: &str, size: &str, on| SaveFormat { key: key.into(), name: name.into(), note: note.into(), size: size.into(), on };
        g.set_formats(list(vec![f("same", "As it is", "FLAC, untouched", "24 MB", true), f("mp3-320", "MP3", "Plays anywhere", "9 MB", false), f("m4a", "AAC", "Small and good", "7 MB", false), f("flac", "FLAC", "Every bit of it", "24 MB", false), f("wav", "WAV", "For editing", "40 MB", false)]));
        g.set_title("Distant Morning".into());
        g.set_subtitle("Mira Solenne · Paper Moons".into());
        g.set_cover(cover(1, 72));
        g.set_has_cover(true);
        g.set_one(true);
        g.set_may(true);
        g.set_peaks(list((0..110).map(|i| 0.25 + 0.7 * ((i * 29 % 31) as f32 / 31.)).collect()));
        g.set_from(0.12);
        g.set_to(0.8);
        g.set_from_text("0:27".into());
        g.set_to_text("3:02".into());
        g.set_fade_in("0 s".into());
        g.set_fade_out("2 s".into());
        g.set_long("2:35 of 3:48".into());
        g.set_cut(true);
        g.set_name("Mira Solenne - Distant Morning".into());
        g.set_folder("Music\\Rillune".into());
        g.set_estimate("About 16 MB".into());
        g.set_hint("One file, with its cover and tags".into());
        g.set_tags(true);
        g.set_with_cover(true);
        g.set_shapes(list(vec![Choice { label: "What plays now".into(), value: "now".into() }, Choice { label: "Bass boost".into(), value: "bass".into() }, Choice { label: "Late night".into(), value: "late".into() }]));
        g.set_shape_words("Speed 1.12, reverb 30%".into());
        let item = |i: usize, stage, done, note: &str| {
            let s = song(i);
            SaveItem { id: shared(&i.to_string()), title: s.title, artist: s.artist, artist_id: s.artist_id, known: s.known, artists: s.artists, cover: s.cover, has_cover: s.has_cover, stage, done, note: note.into(), here: true }
        };
        g.set_items(list(vec![item(0, 0, 0.62, "62% · 4 s left"), item(1, 1, 0., "Waiting"), item(2, 2, 0.3, "Paused at 30%"), item(3, 3, 0., "The service did not answer. Try again in a while."), item(4, 4, 1., "FLAC · 24 MB"), item(6, 4, 1., "MP3 320 · 9 MB")]));
        g.set_running(1);
        g.set_waiting(2);
        g.set_failed(1);
        g.set_finished(2);
        g.set_total("33 MB in 2 songs".into());
    }
    fn others(&self) {
        let ui = &self.ui;
        let d = |section: &str, name: &str, note: &str, tag: &str, icon, on, tick| DeviceRow { key: name.into(), section: section.into(), name: name.into(), note: note.into(), tag: tag.into(), icon, on, tick, ..DeviceRow::default() };
        let g = ui.global::<Devices>();
        g.set_words("Playing on this computer".into());
        g.set_rows(list(vec![
            d("This computer", "Headphones", "Focusrite USB", "", 2, false, true),
            d("", "Speakers", "Realtek Audio", "", 1, false, false),
            d("On this network", "Kitchen", "Plays here now", "Cast", 1, true, false),
            d("", "Living room TV", "", "DLNA", 3, false, false),
            DeviceRow { toggle: true, ..d("How it plays", "Only Rillune", "The sound card to itself, at the song's own rate", "", 0, false, true) },
        ]));
        g.set_why("Kitchen is gone".into());
        g.set_place("1:24".into());
        let i = ui.global::<Importing>();
        i.set_name("Rain on the skylight".into());
        i.set_found_note("48 songs from a link, 2 could not be found".into());
        i.set_count(48);
        i.set_songs(list((0..14).map(|n| song(n)).map(|s| ImportSong { title: s.title, artist: s.artist, source: "YouTube Music".into() }).collect()));
        let w = ui.global::<Welcome>();
        w.set_artists(list((0..10).map(|n| Tile { current: n == 2 || n == 5, ..tile(n, "artist", 128) }).collect()));
        let u = ui.global::<Updater>();
        u.set_version("0.7".into());
        u.set_now("0.6".into());
        u.set_part(0.44);
        u.set_words("44% of 21 MB".into());
        let line = |kind, text: &str| UpdateLine { kind, text: text.into() };
        u.set_story(list(vec![line(1, "Search"), line(2, "What the service found comes first."), line(2, "Slowed and sped up versions keep to their kind."), line(1, "Sound"), line(2, "Every effect has the frequencies it works on."), line(0, "And a good number of small mends.")]));
        ui.global::<Prefs>().set_version("0.6".into());
        ui.global::<Pair>().set_phone("A phone".into());
        ui.global::<Pair>().set_code("482 915".into());
        let a = ui.global::<About>();
        a.set_facts("Duo from a harbour town, since 2009".into());
        a.set_members("Mira Solenne and Orrin Vale".into());
        a.set_text("They began with a borrowed tape machine and the back room of a chandlery. Four records later the room is the same and the machine has been mended twice.".into());
        a.set_article("https://example.org".into());
        a.set_licence("https://example.org".into());
        a.set_licence_name("CC BY-SA 4.0".into());
        a.set_source("https://example.org".into());
        let work = |title: &str, year: &str, form: &str, first| AboutWork { title: title.into(), year: year.into(), form: form.into(), album: form == "Album", year_start: first, id: title.into() };
        a.set_works(list(vec![work("Low Tide Letters", "2009", "Album", true), work("Salt", "2011", "EP", true), work("Lanterns", "2011", "Single", false), work("Salt & Lanterns", "2014", "Album", true), work("Harbour Songs", "2019", "Album", true)]));
    }

    /// Let time pass, a frame at a time, as the window would.
    fn pass(&mut self, ms: u64) {
        let until = self.clock.get() + ms;
        while self.clock.get() < until {
            self.clock.set((self.clock.get() + 16).min(until));
            slint::platform::update_timers_and_animations();
            self.draw();
        }
    }
    /// The same time, drawn once at its end: for what is pressed and not looked at.
    fn skip(&mut self, ms: u64) {
        let until = self.clock.get() + ms;
        while self.clock.get() < until {
            self.clock.set((self.clock.get() + 16).min(until));
            slint::platform::update_timers_and_animations();
        }
        self.draw();
    }
    fn draw(&mut self) -> (f64, u32) {
        let wide = self.paper.width() as usize;
        let paper = self.paper.make_mut_slice();
        let mut out = (0., 0);
        self.window.draw_if_needed(|r| {
            let t = std::time::Instant::now();
            let painted = r.render(paper, wide);
            let size = painted.bounding_box_size();
            out = (t.elapsed().as_secs_f64() * 1000., size.width * size.height);
        });
        out
    }
    fn send(&self, e: E) {
        self.ui.window().try_dispatch_event(e).expect("taken");
    }
    fn point(&self, x: f32, y: f32) {
        self.send(E::PointerMoved { position: LogicalPosition::new(x, y) });
    }
    fn press(&self, x: f32, y: f32) {
        self.send(E::PointerPressed { position: LogicalPosition::new(x, y), button: PointerEventButton::Left });
    }
    fn let_go(&self, x: f32, y: f32) {
        self.send(E::PointerReleased { position: LogicalPosition::new(x, y), button: PointerEventButton::Left });
    }
    fn click(&self, x: f32, y: f32) {
        self.point(x, y);
        self.press(x, y);
        self.let_go(x, y);
    }
    fn wheel(&self, x: f32, y: f32, by: f32) {
        self.point(x, y);
        self.send(E::PointerScrolled { position: LogicalPosition::new(x, y), delta_x: 0., delta_y: by });
    }
    fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.send(E::KeyPressed { text: text.clone() });
        self.send(E::KeyReleased { text });
    }
    fn save(&self, path: &std::path::Path) {
        let bytes: Vec<u8> = self.paper.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        image::RgbImage::from_raw(self.paper.width(), self.paper.height(), bytes).expect("a picture").save(path).expect("saved");
    }
    /// Nothing over the page.
    fn close(&self) {
        let ui = &self.ui;
        ui.global::<Menu>().set_shown(false);
        ui.global::<Menu>().set_naming(false);
        ui.global::<Sources>().set_shown(false);
        ui.global::<Sound>().set_shown(false);
        ui.global::<Sound>().set_naming("".into());
        ui.global::<Sleep>().set_shown(false);
        ui.global::<Saving>().set_quick(false);
        ui.global::<Saving>().set_sheet(false);
        ui.global::<Importing>().set_shown(false);
        ui.global::<Importing>().set_found(false);
        ui.global::<Devices>().set_shown(false);
        ui.global::<Devices>().set_lost(false);
        ui.global::<Welcome>().set_shown(false);
        ui.global::<Welcome>().set_news(false);
        ui.global::<Pair>().set_shown(false);
        ui.global::<Updater>().set_shown(false);
        ui.global::<Tip>().set_text("".into());
        ui.global::<Nav>().set_mini(false);
        ui.global::<Nav>().set_toast("".into());
        ui.global::<Nav>().set_toast_seen(true);
        ui.global::<Nav>().set_page(Page::Home);
    }
    /// Nothing over the page, the pointer nowhere, and Home as it was.
    fn clear(&self) {
        let ui = &self.ui;
        self.close();
        self.send(E::PointerExited);
        self.fill();
        let l = ui.global::<Lists>();
        l.set_query("".into());
        l.set_found_online(songs(0));
        l.set_found_local(songs(0));
        l.set_found_cloud(songs(0));
        l.set_found_cards(list(vec![]));
        l.set_page_shelves(list(vec![]));
        l.set_searching(false);
        l.set_search_note("".into());
        l.set_search_failed(false);
        l.set_cards_busy(false);
        l.set_cards_failed("".into());
        l.set_cloud_busy(false);
        l.set_page_songs(5);
        l.set_songs_button("".into());
        l.set_songs_busy(false);
        l.set_songs_failed("".into());
        l.set_songs_fewer(false);
        l.set_offline(false);
        self.ui.global::<crate::Mixing>().set_on(false);
        l.set_home_empty(false);
        l.set_home_making(false);
        l.set_page_loading(false);
        l.set_page_failed("".into());
        l.set_library_tab(0);
        l.set_can_follow(false);
        l.set_chosen(0);
        ui.global::<About>().set_shown(false);
    }
}

fn track() -> Track {
    Track { title: "Distant Morning".into(), artist: "Mira Solenne".into(), album: "Paper Moons".into(), ..Track::default() }
}
fn song_menu(r: &Rig) {
    let m = r.ui.global::<Menu>();
    m.set_x(560.);
    m.set_y(180.);
    put_with(&r.ui, "Distant Morning", song_entries(&track(), "songs", true, true, false), Some(Head { sub: "Mira Solenne · Paper Moons".into(), cover: Some(cover(1, 44)), icon: "note", mark: "TIDAL", quick: SONG_QUICK }), false);
}

fn searched(r: &mut Rig) {
    let l = r.ui.global::<Lists>();
    l.set_query("harbour".into());
    l.set_found_online(songs(12));
    l.set_found_cloud(songs(4));
    l.set_found_cards(list(vec![shelf("Artists", "artist", ""), shelf("Albums", "album", "")]));
    r.ui.global::<Nav>().set_page(Page::Search);
}
/// The service says no, to the songs and to the cards.
fn refused(r: &Rig) {
    let l = r.ui.global::<Lists>();
    l.set_found_online(songs(0));
    l.set_found_cards(list(vec![]));
    l.set_search_failed(true);
    l.set_search_note("YouTube Music is not answering searches from this network right now.".into());
    l.set_cards_failed("YouTube Music is not answering searches from this network right now.".into());
}
/// An artist's page of the service, with `n` of its 240 songs shown.
fn service(r: &mut Rig, n: i32) {
    r.header("Artist", "remote", "Night Orchard", "", "1.2 million listeners a month");
    let l = r.ui.global::<Lists>();
    l.set_songs(songs(240));
    l.set_page_songs(n);
    l.set_songs_button("Show more".into());
    l.set_songs_fewer(n > 5);
    let video = |i| Tile { artist: "Night Orchard".into(), artist_id: "UC5".into(), known: true, tail: " • 3M views".into(), kind: "shelf-song".into(), ..tile(i, "song", 192) };
    l.set_page_shelves(list(vec![
        HomeShelf { more: true, key: "".into(), ..shelf("Albums", "album", "") },
        HomeShelf { title: "Videos".into(), tiles: list((0..4).map(video).collect()), ..HomeShelf::default() },
        HomeShelf { key: "".into(), ..shelf("Artists like this", "artist", "") },
    ]));
    r.ui.global::<Nav>().set_page(Page::Collection);
}
/// The first shelf of an artist, opened.
fn unfolded(r: &mut Rig, button: &str, busy: bool) {
    service(r, 5);
    let l = r.ui.global::<Lists>();
    let shelves = l.get_page_shelves();
    let first = slint::Model::row_data(&shelves, 0).expect("a shelf");
    slint::Model::set_row_data(&shelves, 0, HomeShelf { open: true, tiles: tiles(48, "album", 192), button: button.into(), busy, ..first });
}

type Scene = (&'static str, fn(&mut Rig));
const SCENES: &[Scene] = &[
    ("home", |_| {}),
    ("home-hover", |r| { r.pass(400); r.point(560., 560.) }),
    ("home-genres", |r| {
        let t = r.ui.global::<Theme>().get_accent_container();
        let ground = u32::from(t.red()) << 16 | u32::from(t.green()) << 8 | u32::from(t.blue());
        let kinds = [("hip-hop", "Hip-hop mix"), ("house", "House mix"), ("pop", "Pop mix"), ("rock", "Rock mix"), ("r-and-b", "R&B mix"), ("drum-and-bass", "Drum and bass mix")];
        let genres = kinds.iter().map(|(k, name)| Tile { title: (*name).into(), cover: crate::home::bare_art(&format!("genre-{k}"), ground, 192), has_cover: true, ..tile(1, "mix", 192) }).collect();
        r.ui.global::<Lists>().set_shelves(list(vec![HomeShelf { title: "By genre".into(), key: "genres".into(), tiles: list(genres), ..HomeShelf::default() }, shelf("Made for you", "mix", "")]));
    }),
    ("home-offline", |r| r.ui.global::<Lists>().set_offline(true)),
    ("home-making", |r| { r.ui.global::<Lists>().set_shelves(list(vec![])); r.ui.global::<Lists>().set_home_making(true) }),
    ("home-empty", |r| { r.ui.global::<Lists>().set_shelves(list(vec![])); r.ui.global::<Lists>().set_jump(list(vec![])); r.ui.global::<Lists>().set_home_empty(true) }),
    ("browse", |r| r.ui.global::<Nav>().set_page(Page::Search)),
    ("search", searched),
    ("search-busy", |r| { r.ui.global::<Lists>().set_query("harbour".into()); r.ui.global::<Lists>().set_searching(true); r.ui.global::<Lists>().set_cards_busy(true); r.ui.global::<Nav>().set_page(Page::Search) }),
    ("search-half", |r| { searched(r); r.ui.global::<Lists>().set_found_cards(list(vec![])); r.ui.global::<Lists>().set_cards_busy(true) }),
    ("search-cards-failed", |r| { searched(r); r.ui.global::<Lists>().set_found_cards(list(vec![])); r.ui.global::<Lists>().set_cards_failed("YouTube Music did not answer in time.".into()) }),
    ("search-failed", |r| {
        searched(r);
        refused(r);
        r.ui.global::<Lists>().set_found_local(songs(3));
    }),
    ("search-refused", |r| { searched(r); refused(r); r.ui.global::<Lists>().set_found_cloud(songs(0)) }),
    ("search-none", |r| {
        let l = r.ui.global::<Lists>();
        l.set_query("harbuor".into());
        l.set_search_note("Nothing found for \"harbuor\".".into());
        r.ui.global::<Nav>().set_page(Page::Search);
    }),
    ("library", |r| r.ui.global::<Nav>().set_page(Page::Library)),
    ("library-albums", |r| { r.ui.global::<Lists>().set_library_tab(1); r.ui.global::<Nav>().set_page(Page::Library) }),
    ("library-empty", |r| { r.ui.global::<Lists>().set_library_tab(3); r.ui.global::<Lists>().set_grid(list(vec![])); r.ui.global::<Nav>().set_page(Page::Library) }),
    ("library-bare", |r| { r.ui.global::<Lists>().set_songs(songs(0)); r.ui.global::<Lists>().set_count_note("0 songs".into()); r.ui.global::<Nav>().set_page(Page::Library) }),
    ("playlist", |r| r.ui.global::<Nav>().set_page(Page::Collection)),
    ("playlist-mixed", |r| { r.ui.global::<crate::Mixing>().set_on(true); r.ui.global::<Nav>().set_page(Page::Collection) }),
    ("playlist-chosen", |r| { r.ui.global::<Lists>().set_chosen(3); r.ui.global::<Nav>().set_page(Page::Collection) }),
    ("album", |r| { r.header("Album", "album", "Paper Moons", "Mira Solenne", "2016 · 11 songs · 41 min"); r.ui.global::<Lists>().set_header_quality("FLAC 24/96".into()); r.ui.global::<Nav>().set_page(Page::Collection) }),
    ("artist", |r| {
        r.header("Artist", "artist", "The Velvet Harbours", "", "14 songs in your library");
        r.ui.global::<Lists>().set_songs(songs(4));
        r.ui.global::<Lists>().set_can_follow(true);
        r.ui.global::<About>().set_shown(true);
        r.ui.global::<Nav>().set_page(Page::Collection);
    }),
    ("artist-nothing", |r| {
        r.header("Artist", "artist", "Copper Kite", "", "0 songs");
        r.ui.global::<Lists>().set_songs(songs(0));
        r.ui.global::<Lists>().set_can_follow(true);
        r.ui.global::<Nav>().set_page(Page::Collection);
    }),
    ("service", |r| service(r, 5)),
    ("service-foot", |r| { service(r, 5); r.pass(400); r.wheel(700., 600., -560.) }),
    ("service-busy", |r| { service(r, 5); r.ui.global::<Lists>().set_songs_busy(true); r.ui.global::<Lists>().set_songs_button("Loading\u{2026}".into()) }),
    ("service-failed", |r| { service(r, 5); r.ui.global::<Lists>().set_songs_failed("YouTube Music did not answer in time.".into()); r.ui.global::<Lists>().set_songs_button("Try again".into()) }),
    ("service-more", |r| { service(r, 55); r.pass(400); r.wheel(700., 600., -1500.) }),
    ("service-more-foot", |r| { service(r, 55); r.pass(400); r.wheel(700., 600., -3000.) }),
    ("service-all", |r| { service(r, 240); r.ui.global::<Lists>().set_songs_button("".into()); r.pass(400); r.wheel(700., 600., -13350.) }),
    ("service-shelf", |r| { unfolded(r, "Show more", false); r.pass(400); r.wheel(700., 600., -640.) }),
    ("service-shelf-foot", |r| { unfolded(r, "Loading\u{2026}", true); r.pass(400); r.wheel(700., 600., -4200.) }),
    ("mini", |r| { r.ui.window().set_size(slint::PhysicalSize::new(400, 156)); r.ui.global::<Nav>().set_mini(true) }),
    ("page-loading", |r| { r.header("Album", "remote", "", "", ""); r.ui.global::<Lists>().set_page_loading(true); r.ui.global::<Nav>().set_page(Page::Collection) }),
    ("page-failed", |r| { r.header("Album", "remote", "", "", ""); r.ui.global::<Lists>().set_page_failed("The service did not answer.".into()); r.ui.global::<Nav>().set_page(Page::Collection) }),
    ("liked-empty", |r| { r.ui.global::<Lists>().set_songs(songs(0)); r.ui.global::<Nav>().set_page(Page::Liked) }),
    ("recent", |r| r.ui.global::<Nav>().set_page(Page::Recent)),
    ("stats", |r| r.ui.global::<Nav>().set_page(Page::Stats)),
    ("stats-empty", |r| { r.ui.global::<Stats>().set_top(list(vec![])); r.ui.global::<Lists>().set_songs(songs(0)); r.ui.global::<Nav>().set_page(Page::Stats) }),
    ("queue", |r| r.ui.global::<Nav>().set_page(Page::Queue)),
    ("queue-mixed", |r| { r.ui.global::<crate::Mixing>().set_on(true); r.ui.global::<Nav>().set_page(Page::Queue) }),
    ("queue-empty", |r| { r.ui.global::<Lists>().set_up_next(songs(0)); r.ui.global::<Nav>().set_page(Page::Queue) }),
    ("downloads", |r| r.ui.global::<Nav>().set_page(Page::Downloads)),
    ("downloads-empty", |r| { r.ui.global::<Saving>().set_items(list(vec![])); r.ui.global::<Nav>().set_page(Page::Downloads) }),
    ("lyrics", |r| r.ui.global::<Nav>().set_page(Page::Lyrics)),
    ("lyrics-words", |r| { r.ui.global::<Nav>().set_page(Page::Lyrics); r.pass(300); let w = r.ui.window().size().width as f32; r.click(w - 224., 32.) }),
    ("menu-song", |r| song_menu(r)),
    ("menu-song-hover", |r| { song_menu(r); r.pass(400); r.point(640., 345.) }),
    ("menu-song-key", |r| { song_menu(r); r.pass(400); for _ in 0..2 { r.key(Key::Tab) } }),
    ("menu-list", |r| {
        r.ui.global::<Menu>().set_x(560.);
        r.ui.global::<Menu>().set_y(180.);
        put_with(&r.ui, "Long drives after dark", tile_entries("playlist", false, false, true, 2), Some(Head { sub: "38 songs".into(), cover: Some(cover(3, 44)), icon: "playlists", mark: "", quick: LIST_QUICK }), false);
    }),
    ("naming", |r| { r.ui.global::<Menu>().set_name("Long drives after dark".into()); r.ui.global::<Menu>().set_naming(true) }),
    ("sources", |r| { let s = r.ui.global::<Sources>(); s.set_x(1098.); s.set_right(1168.); s.set_y(86.); s.set_shown(true) }),
    ("sound", |r| r.ui.global::<Sound>().set_shown(true)),
    ("sound-naming", |r| { r.ui.global::<Sound>().set_shown(true); r.ui.global::<Sound>().set_naming("My sound 1".into()) }),
    ("sleep", |r| r.ui.global::<Sleep>().set_shown(true)),
    ("save-quick", |r| r.ui.global::<Saving>().set_quick(true)),
    ("save-sheet", |r| r.ui.global::<Saving>().set_sheet(true)),
    ("save-sound", |r| { r.ui.global::<Saving>().set_with_sound(true); r.ui.global::<Saving>().set_sheet(true) }),
    ("import", |r| { r.ui.global::<Importing>().set_way(0); r.ui.global::<Importing>().set_shown(true) }),
    ("import-account", |r| { r.ui.global::<Importing>().set_way(1); r.ui.global::<Importing>().set_shown(true) }),
    ("import-found", |r| { r.ui.global::<Importing>().set_found(true); r.ui.global::<Importing>().set_shown(true) }),
    ("devices", |r| r.ui.global::<Devices>().set_shown(true)),
    ("devices-lost", |r| r.ui.global::<Devices>().set_lost(true)),
    ("welcome-start", |r| { r.ui.global::<Welcome>().set_step(0); r.ui.global::<Welcome>().set_shown(true) }),
    ("welcome-look", |r| { r.ui.global::<Welcome>().set_step(1); r.ui.global::<Welcome>().set_shown(true) }),
    ("welcome-feel", |r| { r.ui.global::<Welcome>().set_step(2); r.ui.global::<Welcome>().set_shown(true) }),
    ("welcome-music", |r| { r.ui.global::<Welcome>().set_step(3); r.ui.global::<Welcome>().set_shown(true) }),
    ("welcome-taste", |r| { r.ui.global::<Welcome>().set_step(4); r.ui.global::<Welcome>().set_shown(true) }),
    ("news", |r| r.ui.global::<Welcome>().set_news(true)),
    ("pair", |r| r.ui.global::<Pair>().set_shown(true)),
    ("update", |r| { r.ui.global::<Updater>().set_stage(0); r.ui.global::<Updater>().set_shown(true) }),
    ("update-coming", |r| { r.ui.global::<Updater>().set_stage(1); r.ui.global::<Updater>().set_shown(true) }),
    ("toast", |r| { let n = r.ui.global::<Nav>(); n.set_toast("Removed from Long drives after dark.".into()); n.set_toast_action("Undo".into()); n.set_toast_seen(false) }),
];

fn asked(name: &str) -> Option<Vec<String>> {
    std::env::var(name).ok().filter(|v| !v.is_empty()).map(|v| v.split(',').map(str::to_owned).collect())
}
fn size() -> (u32, u32) {
    std::env::var("RILLUNE_GALLERY_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((1440, 900))
}

#[test]
#[ignore = "saves pictures"]
fn the_gallery_is_drawn() {
    let Some(dir) = std::env::var_os("RILLUNE_GALLERY").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).expect("a folder");
    let (only, wanted) = (asked("RILLUNE_GALLERY_ONLY"), asked("RILLUNE_GALLERY_LOOKS").unwrap_or_else(|| vec!["dark".into(), "light".into()]));
    let mut rig = Rig::new(size(), false);
    for (name, settings, rich) in looks().into_iter().filter(|(n, ..)| wanted.contains(n)) {
        rig.wear(&settings, rich);
        for (scene, act) in SCENES.iter().filter(|(s, _)| only.as_ref().is_none_or(|o| o.iter().any(|o| s.starts_with(o.as_str())))) {
            rig.clear();
            rig.pass(500);
            act(&mut rig);
            rig.pass(900);
            rig.save(&dir.join(format!("{scene}--{name}.png")));
        }
    }
}

/// The colours a page is written in, against what they are written on, in every look there is:
/// 4.5 to 1 for words, 3 to 1 for what is only a mark.
#[test]
#[ignore = "needs a thread of its own; prints the measured contrasts"]
fn every_look_can_be_read() {
    let rig = Rig::new((1440, 900), false);
    let mut weak = Vec::new();
    for (name, settings, rich) in looks() {
        rig.wear(&settings, rich);
        let t = rig.ui.global::<Theme>();
        let hex = |c: slint::Color| u32::from_be_bytes([0, c.red(), c.green(), c.blue()]);
        let over = |top: slint::Color, a: f32, under: slint::Color| {
            let m = |x: u8, y: u8| (f32::from(x) * a + f32::from(y) * (1. - a)).round() as u8;
            slint::Color::from_rgb_u8(m(top.red(), under.red()), m(top.green(), under.green()), m(top.blue(), under.blue()))
        };
        let grounds = [("background", t.get_background()), ("lowest", t.get_lowest()), ("low", t.get_low()), ("panel", t.get_panel()), ("raised", t.get_raised()), ("wash", t.get_wash())];
        let mut line = String::new();
        let mut say = |what: String, a: slint::Color, b: slint::Color, least: f32| {
            let c = rillune_core::theme::contrast(hex(a), hex(b));
            if c < least {
                weak.push(format!("{name}: {what} {c:.2} (wants {least})"));
            }
            line += &format!(" {what}={c:.1}");
        };
        for (g, under) in grounds {
            say(format!("words/{g}"), t.get_foreground(), under, 4.5);
            say(format!("muted/{g}"), t.get_muted(), under, 4.5);
            say(format!("lit/{g}"), t.get_lit(), under, 4.5);
            say(format!("danger/{g}"), t.get_danger(), under, 4.5);
        }
        say("muted/highest".into(), t.get_muted(), t.get_highest(), 4.5);
        say("on-container".into(), t.get_on_accent_container(), t.get_accent_container(), 4.5);
        say("on-accent".into(), t.get_on_accent(), t.get_accent(), 4.5);
        say("lit/accent tile".into(), t.get_lit(), over(t.get_accent(), 0.18, t.get_panel()), 4.5);
        say("lit/playing row".into(), t.get_lit(), over(t.get_accent(), 0.14, t.get_background()), 4.5);
        say("muted/playing row".into(), t.get_muted(), over(t.get_accent(), 0.14, t.get_background()), 4.5);
        say("accent mark/panel".into(), t.get_accent(), t.get_panel(), 3.);
        say("accent mark/lowest".into(), t.get_accent(), t.get_lowest(), 3.);
        say("outline mark/panel".into(), t.get_outline(), t.get_panel(), 3.);
        println!("{name}:{line}");
    }
    println!("\nTOO WEAK ({}):\n{}", weak.len(), weak.join("\n"));
}

/// What opening a thing costs, frame by frame, and whether anything is still painted once it is
/// there. Prints one line a scene: the median of the runs.
#[test]
#[ignore = "a measurement"]
fn what_a_frame_costs() {
    let mut rig = Rig::new(size(), false);
    let only = asked("RILLUNE_GALLERY_ONLY");
    let looks: Vec<_> = looks().into_iter().filter(|(n, ..)| asked("RILLUNE_GALLERY_LOOKS").map_or(n == "dark" || n == "dark-plain", |w| w.contains(n))).collect();
    for (name, settings, rich) in looks {
        rig.wear(&settings, rich);
        for (scene, act) in SCENES.iter().filter(|(s, _)| only.as_ref().is_none_or(|o| o.iter().any(|o| *s == o.as_str()))) {
            let (mut all, mut worst, mut frames, mut still) = (Vec::new(), Vec::new(), 0, 0);
            for _ in 0..9 {
                rig.clear();
                rig.pass(700);
                act(&mut rig);
                let (mut sum, mut most) = (0f64, 0f64);
                frames = 0;
                for step in 0..90 {
                    rig.clock.set(rig.clock.get() + 16);
                    slint::platform::update_timers_and_animations();
                    let (ms, px) = rig.draw();
                    if px > 0 {
                        frames += 1;
                        still = if step == 0 { 0 } else { still };
                        if step > 60 {
                            still += 1;
                        }
                    }
                    sum += ms;
                    most = most.max(ms);
                }
                all.push(sum);
                worst.push(most);
            }
            all.sort_by(f64::total_cmp);
            worst.sort_by(f64::total_cmp);
            println!("COST {name} {scene}: {:.1} ms in {frames} frames, worst {:.1} ms, {still} painted after a second", all[4], worst[4]);
        }
    }
}

/// Everything asked of the program, in the order it was asked.
fn heard(rig: &Rig) -> Rc<std::cell::RefCell<Vec<String>>> {
    let all = Rc::new(std::cell::RefCell::new(Vec::new()));
    macro_rules! hear {
        ($global:ty, $on:ident, |$($a:ident),*|, $say:expr) => {{
            let all = all.clone();
            rig.ui.global::<$global>().$on(move |$($a),*| all.borrow_mut().push($say));
        }};
    }
    hear!(Nav, on_navigate, |p| , format!("navigate {p:?}"));
    hear!(crate::Mixing, on_turn, | |, "automix".to_owned());
    hear!(Nav, on_artist, |name, id|, format!("artist {name} {id}"));
    hear!(Lists, on_more_songs, | |, "more songs".to_owned());
    hear!(Lists, on_fewer_songs, | |, "fewer songs".to_owned());
    hear!(Lists, on_unfold, |i|, format!("unfold {i}"));
    hear!(Lists, on_search_again, | |, "again".to_owned());
    hear!(Nav, on_open, |k, key|, format!("open {k} {key}"));
    hear!(Lists, on_play, |l, i|, format!("play {l} {i}"));
    hear!(Lists, on_menu, |l, i|, format!("menu {l} {i}"));
    hear!(Menu, on_pick, |w|, format!("pick {w}"));
    hear!(Sound, on_use_preset, |i|, format!("preset {i}"));
    hear!(Sound, on_set_range, |w, a, b|, format!("range {w} {a} {b}"));
    hear!(Sound, on_save_preset, | |, "keep preset".to_owned());
    hear!(Sound, on_set, |k, v|, format!("sound {k} {v}"));
    hear!(Sleep, on_set, |w|, format!("sleep {w}"));
    hear!(Sleep, on_set_fade, |s|, format!("fade {s}"));
    hear!(Saving, on_set, |k, v|, format!("save {k} {v}"));
    hear!(Importing, on_turn, |i|, format!("way {i}"));
    hear!(Welcome, on_pick, |i|, format!("artist {i}"));
    hear!(Prefs, on_set, |k, v|, format!("prefs {k} {v}"));
    hear!(Player, on_toggle, | |, "toggle".to_owned());
    all
}

/// A menu answers the arrows and Enter: its tiles, then its rows, round and round.
#[test]
fn a_menu_is_driven_with_the_keyboard() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let heard = heard(&rig);
    song_menu(&rig);
    rig.pass(400);
    let ui = rig.ui.clone_strong();
    let m = ui.global::<Menu>();
    let wanted: Vec<String> = slint::Model::iter(&m.get_quick()).chain(slint::Model::iter(&m.get_entries())).map(|e| format!("pick {}", e.what)).collect();
    assert!(wanted.len() > 6);
    rig.key("\n");
    assert!(heard.borrow().is_empty(), "nothing is pressed before the keyboard is on something");
    for _ in 0..=wanted.len() {
        rig.key(Key::Tab);
        rig.pass(32);
        rig.key("\n");
        rig.pass(32);
    }
    let got = std::mem::take(&mut *heard.borrow_mut());
    assert_eq!(got[..wanted.len()], wanted[..], "each in its turn");
    assert_eq!(got[wanted.len()], wanted[0], "and round again");
    // Down leads out of the tiles to the first row, and up back into them.
    rig.key(Key::DownArrow);
    rig.key("\n");
    rig.key(Key::UpArrow);
    rig.key("\n");
    let tiles = slint::Model::row_count(&m.get_quick());
    assert_eq!(*heard.borrow(), [wanted[tiles].clone(), wanted[0].clone()]);
    rig.key(Key::Escape);
    assert!(!m.get_shown());
}

/// Tab comes to every control of a layer, stays in the layer, and Enter presses what it is on.
/// Every layer is a test of its own, so that they run beside each other.
fn layer_is_driven_with_the_keyboard(scene: &str, tabs: usize, wanted: &[&str]) {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let heard = heard(&rig);
    let act = SCENES.iter().find(|(s, _)| *s == scene).expect("a scene").1;
    // Opened anew for each: one of them is the button that closes it.
    for n in 1..=tabs {
        rig.close();
        rig.skip(32);
        act(&mut rig);
        rig.skip(48);
        for _ in 0..n {
            rig.key(Key::Tab);
        }
        rig.key("\n");
    }
    let got = heard.borrow();
    for w in wanted {
        assert!(got.iter().any(|g| g == w), "{scene}: \"{w}\" is out of reach; reached {got:?}");
    }
    assert!(!got.iter().any(|g| g.starts_with("open ") || g.starts_with("play ") || g.starts_with("navigate ")), "{scene}: the page behind answered: {got:?}");
}
#[test]
fn the_sound_lab_is_driven_with_the_keyboard() {
    layer_is_driven_with_the_keyboard("sound", 70, &["preset 0", "preset 6", "keep preset", "range 1 20 250", "range 0 4000 20000", "range 2 250 4000"]);
}
#[test]
fn the_sleep_timer_is_driven_with_the_keyboard() {
    layer_is_driven_with_the_keyboard("sleep", 40, &["sleep 15", "sleep 90", "sleep plus", "sleep end", "sleep off", "fade 60"]);
}
#[test]
fn a_quick_download_is_driven_with_the_keyboard() {
    layer_is_driven_with_the_keyboard("save-quick", 24, &["save format mp3-320", "save format m4a"]);
}
#[test]
fn the_download_sheet_is_driven_with_the_keyboard() {
    layer_is_driven_with_the_keyboard("save-sheet", 60, &["save format same", "save format wav", "save whole "]);
}
#[test]
fn import_is_driven_with_the_keyboard() {
    layer_is_driven_with_the_keyboard("import", 20, &["way 0", "way 1", "way 2", "way 3"]);
}
#[test]
fn the_welcome_is_driven_with_the_keyboard() {
    layer_is_driven_with_the_keyboard("welcome-look", 40, &["prefs color_mode Light", "prefs color_mode System", "prefs corner_style Round", "prefs density Compact"]);
}

/// A list is one stop for Tab, and the arrows go through its songs.
#[test]
fn a_list_is_walked_with_the_arrows() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let heard = heard(&rig);
    for (scene, list, count) in [("library", "songs", 14), ("playlist", "songs", 14), ("album", "songs", 14), ("artist", "songs", 4), ("service", "songs", 5), ("queue", "up-next", 12), ("stats", "songs", 14), ("search", "found-online", 6)] {
        rig.clear();
        rig.pass(300);
        SCENES.iter().find(|(s, _)| *s == scene).expect("a scene").1(&mut rig);
        rig.pass(400);
        // The menu key: only a list answers it, so that looking for one changes nothing.
        let first = format!("menu {list} 0");
        let mut there = false;
        for _ in 0..90 {
            rig.key(Key::Tab);
            rig.pass(16);
            heard.borrow_mut().clear();
            rig.key(Key::Menu);
            rig.pass(16);
            if heard.borrow().contains(&first) {
                there = true;
                break;
            }
        }
        assert!(there, "{scene}: the list is out of reach");
        heard.borrow_mut().clear();
        for key in [Key::DownArrow, Key::End, Key::DownArrow, Key::Home] {
            rig.key(key);
            rig.pass(16);
            rig.key("\n");
        }
        let at = |i| format!("play {list} {i}");
        assert_eq!(*heard.borrow(), [at(1), at(count - 1), at(count - 1), at(0)], "{scene}");
    }
}

/// A name under a song leads to its artist: it plays nothing, chooses nothing and pulls
/// nothing, and the row round it answers as ever.
#[test]
fn a_name_under_a_song_leads_to_its_artist() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let heard = heard(&rig);
    for (scene, list) in [("playlist", "songs"), ("library", "songs"), ("service", "songs"), ("queue", "up-next"), ("stats", "songs"), ("search", "found-online")] {
        rig.clear();
        rig.pass(300);
        SCENES.iter().find(|(s, _)| *s == scene).expect("a scene").1(&mut rig);
        rig.pass(500);
        // Its songs are below the artists.
        if scene == "stats" {
            rig.wheel(700., 600., -600.);
            rig.pass(100);
        }
        heard.borrow_mut().clear();
        let mut on = None;
        // Down the page, a little into where the words of a row begin.
        'look: for x in [445., 465., 490.] {
            for y in (250..760).step_by(5) {
                rig.click(x, y as f32);
                rig.pass(16);
                let got = std::mem::take(&mut *heard.borrow_mut());
                assert!(got.len() < 2, "{scene}: one press is one thing: {got:?}");
                if got.first().is_some_and(|g| g.starts_with("artist ")) {
                    on = Some((x, y as f32));
                    break 'look;
                }
            }
        }
        let (x, y) = on.unwrap_or_else(|| panic!("{scene}: no name was found"));
        // Pulled from a name nothing moves, and nothing is pressed.
        rig.press(x, y);
        rig.point(x + 4., y + 60.);
        rig.pass(16);
        assert!(!rig.ui.global::<Lists>().get_dragging(), "{scene}");
        rig.let_go(x + 4., y + 60.);
        assert!(heard.borrow().is_empty(), "{scene}: {:?}", heard.borrow());
        // The right button is the row's.
        rig.point(x, y);
        rig.send(E::PointerPressed { position: LogicalPosition::new(x, y), button: PointerEventButton::Right });
        rig.send(E::PointerReleased { position: LogicalPosition::new(x, y), button: PointerEventButton::Right });
        let got = std::mem::take(&mut *heard.borrow_mut());
        assert!(got.len() == 1 && got[0].starts_with(&format!("menu {list} ")), "{scene}: {got:?}");
    }
}

/// Tab comes to the buttons of an artist's page, to every name of the song that plays, and to
/// Automix.
#[test]
fn names_and_buttons_are_reached_with_the_keyboard() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let heard = heard(&rig);
    rig.clear();
    rig.pass(300);
    SCENES.iter().find(|(s, _)| *s == "service-more").expect("a scene").1(&mut rig);
    rig.pass(400);
    // From the songs on: above them are fields and buttons that open something.
    let mut below = false;
    heard.borrow_mut().clear();
    for _ in 0..90 {
        rig.key(Key::Tab);
        rig.skip(16);
        if !below {
            rig.key(Key::Menu);
            below = heard.borrow().iter().any(|g| g == "menu songs 0");
            continue;
        }
        rig.key("\n");
        rig.skip(16);
        if heard.borrow().iter().any(|g| g == "automix") {
            break;
        }
    }
    for w in ["more songs", "fewer songs", "unfold 0", "artist Mira Solenne UC1", "artist Orrin Vale UC1", "automix"] {
        assert!(heard.borrow().iter().any(|g| g == w), "\"{w}\" is out of reach: {:?}", heard.borrow());
    }
}

/// The switch over the queue, the button over a list and the one in the bar turn Automix, and
/// a search that was refused can be tried again.
#[test]
fn automix_and_another_try_are_a_press_away() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let heard = heard(&rig);
    for (scene, wanted, across, down) in [("queue", "automix", (500, 1060), (80, 140)), ("playlist", "automix", (440, 570), (380, 420)), ("home", "automix", (900, 1060), (850, 860)), ("search-refused", "again", (660, 760), (300, 400))] {
        rig.clear();
        rig.pass(300);
        SCENES.iter().find(|(s, _)| *s == scene).expect("a scene").1(&mut rig);
        rig.pass(400);
        heard.borrow_mut().clear();
        for y in (down.0..down.1).step_by(10) {
            for x in (across.0..across.1).step_by(12) {
                rig.click(x as f32, y as f32);
            }
        }
        assert!(heard.borrow().iter().any(|g| g == wanted), "{scene}: {:?}", heard.borrow());
    }
}

/// Listen ahead is turned off by its menu while its volume has the keyboard. The volume goes,
/// and the keys are still heard, whichever of the two goes first.
#[test]
fn the_keys_outlive_the_volume_of_listen_ahead() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    let esc = Rc::new(Cell::new(0));
    let e = esc.clone();
    rig.ui.global::<crate::Decks>().on_key(move |text, _, _, _| {
        let is = text == SharedString::from(Key::Escape);
        e.set(e.get() + usize::from(is));
        is
    });
    rig.ui.global::<Nav>().set_page(Page::Decks);
    // How long after the menu the sound card is let go of.
    for after in [0, 16, 32, 64, 160, 400] {
        rig.ui.global::<crate::Decks>().set_ahead("USB headphones".into());
        rig.pass(100);
        let came = (0..70).any(|_| {
            rig.key(Key::Tab);
            rig.skip(16);
            rig.ui.global::<crate::Reached>().get_name() == "Volume of Listen ahead"
        });
        assert!(came, "no Tab comes to it");
        rig.ui.global::<Menu>().set_shown(true);
        rig.pass(300);
        rig.ui.global::<Menu>().set_shown(false);
        rig.pass(after);
        rig.ui.global::<crate::Decks>().set_ahead("".into());
        rig.pass(500);
        esc.set(0);
        rig.key(Key::Escape);
        assert_eq!(esc.get(), 1, "let go of {after} ms after the menu");
    }
}

/// A few hundred songs are as many rows as there is room for, and every one of them can be
/// scrolled to.
#[test]
fn a_long_list_of_an_artist_has_only_the_rows_in_sight() {
    let mut rig = Rig::new((1440, 900), false);
    rig.wear(&Settings::default(), true);
    /// Counts which rows are asked for.
    struct Counted(ModelRc<Song>, std::cell::RefCell<std::collections::BTreeSet<usize>>);
    impl slint::Model for Counted {
        type Data = Song;
        fn row_count(&self) -> usize {
            slint::Model::row_count(&self.0)
        }
        fn row_data(&self, row: usize) -> Option<Song> {
            self.1.borrow_mut().insert(row);
            slint::Model::row_data(&self.0, row)
        }
        fn model_tracker(&self) -> &dyn slint::ModelTracker {
            slint::Model::model_tracker(&self.0)
        }
    }
    rig.clear();
    rig.pass(200);
    service(&mut rig, 240);
    let all = Rc::new(Counted(songs(240), Default::default()));
    rig.ui.global::<Lists>().set_songs(all.clone().into());
    rig.pass(400);
    let first = all.1.borrow().len();
    assert!((5..40).contains(&first), "{first} rows were made for one window");
    all.1.borrow_mut().clear();
    rig.wheel(700., 600., -7000.);
    rig.pass(100);
    let seen = all.1.borrow().clone();
    assert!(seen.len() < 40 && seen.iter().any(|r| *r > 110), "{seen:?}");
}
