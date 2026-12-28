//! The player behind Classic's window: the engine, the library, what every control does, and
//! the picture of it all at one dot a pixel. It knows nothing of the window it is in.

use crate::{
    Exit,
    skin::{self, BARS, Hit, Rect, Units, View},
    sprites::{Sheet, Skin},
};
use rillune_core::{
    audio::{Command, Engine, State},
    integrations::sleep::SleepTimer,
    lyrics::Lyrics,
    model::{Queue, Settings, Track},
    store::{self, Store},
};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

/// The window Classic is in, as far as the player needs one. It has only what a player asks
/// of a window, so that everything else is the same in each of them, and can be tested in none.
pub(crate) trait Pane {
    /// How many of the screen's pixels a pixel is.
    fn scale(&self) -> f64;
    /// How tall the screen is that it is on.
    fn screen(&self) -> Option<u32>;
    /// As large as so many dots, each of them so many of the screen's pixels.
    fn resize(&self, dot: u32, high: i32);
    /// Where it is and how large, for the next time.
    fn place(&self) -> Option<[f64; 4]>;
    /// The pointer that pressed it takes it along.
    fn drag(&self);
    fn minimise(&self);
}

/// A key that means something here.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stroke {
    Space,
    Left,
    Right,
    Up,
    Down,
    Enter,
    Escape,
    Backspace,
    Delete,
    Text(String),
}

pub(crate) struct Lite {
    pub engine: Engine,
    store: Store,
    settings: Settings,
    state: State,
    resume: bool,
    pub pane: Option<Rc<dyn Pane>>,
    skin: Skin,
    /// What was drawn last, at one dot a pixel.
    pub canvas: Sheet,
    /// How many pixels a dot is, before the display's own scale.
    zoom: u32,
    peaks: [f32; BARS],
    falls: [f32; BARS],
    remaining: bool,
    down: Option<Hit>,
    focused: bool,
    /// Something besides the display may have changed since the last frame.
    changed: Cell<bool>,
    /// What is on the screen is not what it should be: the window has to draw.
    stale: Cell<bool>,
    /// Put away, or behind other windows as far as the system tells: nothing is drawn.
    hidden: bool,
    second: u32,
    /// Where the list's corner was taken hold of.
    grown: Option<(f32, i32)>,
    hits: Vec<(Rect, Hit)>,
    cursor: (f32, f32),
    /// The slider being held and how far along it is.
    held: Option<(Hit, f32)>,
    units: Units,
    data: PathBuf,
    lyrics: Lyrics,
    lyrics_for: String,
    lyrics_rx: Option<mpsc::Receiver<(String, Lyrics)>>,
    sleep: SleepTimer,
    sleep_scale: f32,
    /// What is being looked for in the list, while it is.
    find: Option<String>,
    liked: bool,
    last_title_press: Option<Instant>,
    scroll: usize,
    selected: Option<usize>,
    last_click: Option<(Instant, usize)>,
    bars: [f32; BARS],
    windows: u64,
    marquee: f32,
    marquee_at: Instant,
    /// Autoplay: what plays after the list, as in every edition.
    refill: rillune_core::recommend::Refill,
    /// This session's songs, newest first, each with whether it was skipped, for
    /// the recommendation engine; and the song last written to the history.
    session: Vec<(Track, bool)>,
    played: String,
    saved_queue: u64,
    /// Discord Rich Presence, the same as the full player's.
    discord: rillune_core::integrations::discord::Discord,
    /// When the next animation frame is due. Frames are stepped and drawn only
    /// then; a redraw asked for on every wake would wake the loop again at once.
    next_frame: Instant,
    pub exit: Exit,
    /// The window is to close; everything is saved.
    pub leaving: bool,
}

impl Lite {
    pub fn new(resume: bool) -> anyhow::Result<Self> {
        Self::at(store::data_dir(), resume)
    }

    /// On the library in this folder.
    pub fn at(data: PathBuf, resume: bool) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&data)?;
        let store = Store::open(&data.join("library.sqlite"))?;
        let settings: Settings = store.state("settings").unwrap_or_default();
        let sleep_fade = settings.sleep_fade;
        let mut queue: Queue = store.state("queue").unwrap_or_default();
        queue.tracks.truncate(5000);
        queue.current = queue.current.filter(|i| *i < queue.tracks.len());
        rillune_core::musicbrainz::allow();
        rillune_core::musicbrainz::start(data.join("library.sqlite"));
        let engine = Engine::new(settings.clone(), queue, data.join("audio-cache"));
        if !settings.offline {
            rillune_core::source::ytm::warm();
        }
        let state = engine.state();
        let mut discord = rillune_core::integrations::discord::Discord::new();
        discord.configure(rillune_core::integrations::discord::Config {
            enabled: settings.discord_presence,
            app_id: rillune_core::integrations::discord::APP_ID.into(),
            show_artist: settings.discord_show_artist,
        });
        let saved: Option<[i32; 6]> = store.state("classic-units").ok().flatten();
        let zoom = store.state::<Option<u32>>("classic-zoom").ok().flatten().unwrap_or(2);
        let skin = std::fs::read(data.join("classic-skin.wsz")).ok().and_then(|b| Skin::read(&b).ok()).unwrap_or_else(Skin::own);
        Ok(Self {
            engine,
            store,
            settings,
            state,
            resume,
            pane: None,
            skin,
            canvas: Sheet::default(),
            zoom: zoom.clamp(1, 4),
            peaks: [0.; BARS],
            falls: [0.; BARS],
            remaining: false,
            down: None,
            focused: true,
            changed: Cell::new(true),
            stale: Cell::new(true),
            hidden: false,
            second: 0,
            grown: None,
            hits: Vec::new(),
            cursor: (0., 0.),
            held: None,
            units: saved.map_or_else(Units::default, |[eq, list, lab, words, shade, pieces]| Units {
                eq: eq != 0,
                list: list != 0,
                lab: lab != 0,
                words: words != 0,
                shade: shade != 0,
                pieces: pieces.clamp(1, 20),
            }),
            data,
            lyrics: Lyrics::default(),
            lyrics_for: String::new(),
            lyrics_rx: None,
            sleep: {
                let mut timer = SleepTimer::default();
                timer.set_fade(sleep_fade);
                timer
            },
            sleep_scale: 1.,
            find: None,
            liked: false,
            last_title_press: None,
            scroll: 0,
            selected: None,
            last_click: None,
            bars: [0.; BARS],
            windows: 0,
            marquee: 0.,
            marquee_at: Instant::now(),
            refill: Default::default(),
            session: Vec::new(),
            played: String::new(),
            saved_queue: 0,
            discord,
            next_frame: Instant::now(),
            exit: Exit::Closed,
            leaving: false,
        })
    }

    /// The window is there: it gets its size, and the song goes on where it was.
    pub fn open(&mut self, pane: Rc<dyn Pane>) {
        self.pane = Some(pane);
        // Only a window knows its screen, and how large the dots may be on it.
        self.fit();
        // Coming over from the full player, the song carries on where it was. A
        // measuring run can ask for the same, muted.
        if std::env::var_os("RILLUNE_MUTE").is_some() {
            self.command(Command::Volume(0.));
        }
        if (self.resume && self.state.queue.resume_playing) || std::env::var_os("RILLUNE_PLAY").is_some() {
            self.command(Command::Play);
        }
        self.redraw();
    }

    /// Where the window was the last time, and which of its sizes it had.
    pub fn place(&self) -> Option<(f64, f64)> {
        let saved: [f64; 4] = self.store.state("lite-window").unwrap_or([0., 0., 0., 0.]);
        (saved[2] > 0. && (saved[0] != 0. || saved[1] != 0.)).then_some((saved[0], saved[1]))
    }

    pub fn save(&mut self) {
        let mut queue = self.state.queue.as_ref().clone();
        queue.position = self.state.position;
        queue.resume_playing = self.exit == Exit::FullPlayer && self.state.playing;
        let _ = self.store.save_state("settings", &self.settings);
        let _ = self.store.save_state("queue", &queue);
        let u = self.units;
        let _ = self.store.save_state("classic-units", &[i32::from(u.eq), i32::from(u.list), i32::from(u.lab), i32::from(u.words), i32::from(u.shade), u.pieces]);
        let _ = self.store.save_state("classic-zoom", &self.zoom);
        if let Some(place) = self.pane.as_ref().and_then(|p| p.place()) {
            let _ = self.store.save_state("lite-window", &place);
        }
    }

    /// Save, and close the window.
    pub fn leave(&mut self) {
        self.save();
        self.leaving = true;
    }

    pub fn redraw(&self) {
        self.changed.set(true);
        self.stale.set(true);
    }
    /// Whether the window has something to draw now. Asked once, it is as good as done.
    pub fn stale(&self) -> bool {
        !self.hidden && self.stale.replace(false)
    }
    /// The window was put away or covered, or is there again.
    pub fn hide(&mut self, hidden: bool) {
        if std::mem::replace(&mut self.hidden, hidden) != hidden {
            self.redraw();
        }
    }

    /// How many of the screen's pixels a dot is.
    pub fn scale(&self) -> u32 {
        let (display, screen) = self.pane.as_ref().map_or((1., None), |p| (p.scale(), p.screen()));
        self.scale_on(display, screen)
    }
    /// The same, on a display of this scale and so many pixels tall.
    pub fn scale_on(&self, display: f64, screen: Option<u32>) -> u32 {
        let mut zoom = ((f64::from(self.zoom) * display).round() as u32).max(1);
        // Never taller than the screen: the dots grow smaller instead.
        if let Some(tall) = screen {
            while zoom > 1 && self.units.height() as u32 * zoom > tall.max(400) {
                zoom -= 1;
            }
        }
        zoom
    }
    /// How many dots tall the window is.
    pub fn high(&self) -> i32 {
        self.units.height()
    }

    /// Draw on the canvas what the window shows, at one dot a pixel.
    pub fn draw(&mut self) {
        let high = self.units.height() as usize;
        if self.canvas.h != high {
            self.canvas = Sheet::new(skin::WIDTH as usize, high, 0);
            self.changed.set(true);
        }
        let now = Instant::now();
        let current = self.state.queue.current();
        let kbps = current.map_or(0, |t| if t.bitrate > 10_000 { t.bitrate / 1000 } else { t.bitrate });
        let khz = current.map_or(0, |t| t.sample_rate / 1000);
        let number = |n: u32| if n > 0 { n.to_string() } else { String::new() };
        let at = f64::from(self.state.position) + self.settings.offset_for(current.map_or("", |t| t.id.as_str()));
        let line = self.lyrics.active(at).map_or_else(String::new, |i| self.lyrics.lines[i].1.trim().to_owned());
        let preset = rillune_core::model::built_in_presets()
            .into_iter()
            .chain(self.settings.presets.clone())
            .find(|p| self.settings.sounds_like(p))
            .map_or_else(|| "Your own".into(), |p| p.name);
        let view = View {
            state: &self.state,
            settings: &self.settings,
            units: self.units,
            title: current.map(|t| if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) }),
            kbps: number(kbps),
            khz: number(khz),
            liked: self.liked,
            line,
            sleep: self.sleep.is_set().then(|| self.sleep.label(now)),
            preset,
            bars: &self.bars,
            peaks: &self.peaks,
            marquee: self.marquee,
            remaining: self.remaining,
            scroll: self.scroll,
            selected: self.selected,
            find: self.find.as_deref(),
            held: self.held,
            down: self.down,
            focused: self.focused,
        };
        // While a song plays only the display moves, and only it is drawn again; the rest
        // when something happened, and its clock once a second.
        let all = self.changed.replace(false);
        let mut hits = Vec::with_capacity(if all { 96 } else { 48 });
        skin::draw(&mut skin::Pen { on: &mut self.canvas, skin: &self.skin, hits: &mut hits }, &view, all);
        if all {
            self.hits = hits;
        }
    }

    fn command(&mut self, c: Command) {
        let _ = self.engine.send(c);
    }

    fn press(&mut self, hit: Hit) {
        let st = self.state.clone();
        match hit {
            Hit::Drag => {
                // Pressed twice, the title bar rolls the window up and down again.
                if self.last_title_press.take().is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                    return self.press(Hit::Shade);
                }
                self.last_title_press = Some(Instant::now());
                if let Some(p) = &self.pane {
                    p.drag();
                }
            }
            Hit::Shade => {
                self.units.shade = !self.units.shade;
                self.fit();
            }
            Hit::ShowEq => {
                self.units.eq = !self.units.eq;
                self.fit();
            }
            Hit::ShowLab => {
                self.units.lab = !self.units.lab;
                self.fit();
            }
            Hit::Time => self.remaining = !self.remaining,
            Hit::ShowList => {
                self.units.list = !self.units.list;
                self.fit();
            }
            Hit::Words => self.units.words = !self.units.words,
            Hit::Like => {
                if let Some(mut t) = st.queue.current().cloned() {
                    t.liked = !self.liked;
                    if self.store.upsert(&t).is_ok() {
                        self.liked = t.liked;
                    }
                }
            }
            Hit::Sleep => {
                use rillune_core::integrations::sleep::MINUTES;
                let now = Instant::now();
                let id = st.queue.current().map(|t| t.id.clone()).unwrap_or_default();
                match self.sleep.minutes() {
                    _ if self.sleep.at_end_of_queue() => self.sleep.cancel(),
                    _ if self.sleep.at_end_of_track() => self.sleep.end_of_queue(),
                    None => self.sleep.set_minutes(MINUTES[0], now),
                    Some(m) => match MINUTES.iter().find(|n| **n > m) {
                        Some(next) => self.sleep.set_minutes(*next, now),
                        None => self.sleep.end_of_track(&id),
                    },
                }
                self.unfade();
            }
            Hit::Find => self.find = if self.find.is_some() { None } else { Some(String::new()) },
            Hit::Remove => self.remove_selected(),
            Hit::Preset => {
                let all: Vec<_> =
                    rillune_core::model::built_in_presets().into_iter().chain(self.settings.presets.clone()).collect();
                let s = &mut self.settings;
                let now = all.iter().position(|p| s.sounds_like(p));
                let p = &all[now.map_or(0, |i| (i + 1) % all.len())];
                s.apply_preset(p);
                self.apply();
            }
            Hit::Reset => {
                let s = &mut self.settings;
                s.reset_sound();
                self.apply();
            }
            Hit::Level => {
                self.settings.normalize = !self.settings.normalize;
                self.apply();
            }
            Hit::Link => {
                let s = &mut self.settings;
                s.set_linked(!s.linked());
                self.apply();
            }
            hit if hit.slides() => {
                self.held = Some((hit, 0.));
                self.slide();
            }
            Hit::Minimise => {
                if let Some(p) = &self.pane {
                    p.minimise();
                }
            }
            Hit::Close => {
                self.exit = Exit::Closed;
                self.leave();
            }
            Hit::Full => {
                self.exit = Exit::FullPlayer;
                self.settings.theme = "Rillune".into();
                self.leave();
                self.command(Command::Stop);
            }
            Hit::Previous => self.command(Command::Previous),
            Hit::Play => self.command(Command::Play),
            Hit::Pause => self.command(Command::Toggle),
            Hit::Stop => self.command(Command::Stop),
            Hit::Next => self.skip(),
            Hit::Open => self.open_files(),
            Hit::Clear => {
                self.command(Command::Stop);
                let mut q = st.queue.as_ref().clone();
                q.clear();
                self.command(Command::Queue(q));
            }
            Hit::Shuffle => {
                let mut q = st.queue.as_ref().clone();
                q.cycle_shuffle();
                rillune_core::recommend::fill_smart(&mut q, &self.store, &self.settings);
                self.command(Command::Queue(q));
            }
            Hit::Repeat => {
                let mut q = st.queue.as_ref().clone();
                q.repeat = (q.repeat + 1) % 3;
                self.command(Command::Queue(q));
            }
            Hit::Autoplay => {
                self.settings.autoplay = !self.settings.autoplay;
                self.refill = Default::default();
            }
            Hit::Automix => {
                self.settings.automix = !self.settings.automix;
                self.apply();
            }
            Hit::Analyzer => self.settings.amp_analyzer = !self.settings.amp_analyzer,
            Hit::Row(i) => {
                // One click plays; the second of a double click does nothing more.
                let double = self
                    .last_click
                    .is_some_and(|(at, row)| row == i && at.elapsed() < Duration::from_millis(400));
                self.selected = Some(i);
                self.last_click = Some((Instant::now(), i));
                if !double {
                    self.command(Command::Select(i));
                }
            }
            _ => {}
        }
        self.redraw();
    }

    /// The held slider follows the pointer. Seeking waits for the release.
    fn slide(&mut self) {
        let Some((hit, _)) = self.held else { return };
        if hit == Hit::Grow {
            let (from, pieces) = *self.grown.get_or_insert((self.cursor.1, self.units.pieces));
            let to = (pieces + ((self.cursor.1 - from) / skin::PIECE as f32).round() as i32).clamp(1, 20);
            if to != self.units.pieces {
                self.units.pieces = to;
                self.fit();
            }
            return;
        }
        let Some((r, _)) = self.hits.iter().find(|(_, h)| *h == hit).copied() else { return };
        let handle = hit.handle();
        let at = if hit.upright() {
            (self.cursor.1 - r.y as f32 - handle / 2.) / (r.h as f32 - handle)
        } else {
            (self.cursor.0 - r.x as f32 - handle / 2.) / (r.w as f32 - handle)
        }
        .clamp(0., 1.);
        let mut at = if at.is_finite() { at } else { 0. };
        let s = &mut self.settings;
        match hit {
            Hit::Volume => {
                s.volume = if at < 0.02 { 0. } else { at };
                self.held = Some((hit, at));
                return self.unfade();
            }
            Hit::Balance => {
                if (at - 0.5).abs() < 0.08 {
                    at = 0.5;
                }
                s.balance = (at - 0.5) * 2.;
            }
            Hit::Band(i) => {
                let gain = (12. - at * 24.).round();
                s.eq[i] = if gain.abs() < 1. { 0. } else { gain };
                at = 0.5 - s.eq[i] / 24.;
            }
            Hit::Preamp => {
                s.preamp = (12. - at * 24.).round();
                at = 0.5 - s.preamp / 24.;
            }
            Hit::Speed => {
                s.set_speed(0.5 + at * 1.5);
                at = (s.speed - 0.5) / 1.5;
            }
            Hit::Pitch => {
                s.set_pitch(at * 24. - 12.);
                at = s.pitch / 24. + 0.5;
            }
            Hit::Reverb => s.reverb = (at * 50.).round() / 50.,
            Hit::Echo => s.echo = (at * 50.).round() / 50.,
            Hit::Drive => s.distortion = (at * 50.).round() / 50.,
            Hit::Crossfade => s.crossfade = (at * 24.).round() / 2.,
            Hit::Scroll => {
                let most = self.state.queue.tracks.len().saturating_sub(self.units.rows());
                self.scroll = (at * most as f32).round() as usize;
                self.held = Some((hit, at));
                return;
            }
            _ => {
                self.held = Some((hit, at));
                return;
            }
        }
        self.held = Some((hit, at));
        self.apply();
    }

    /// The sound settings go to the engine as they are now.
    fn apply(&mut self) {
        let settings = self.settings.clone();
        self.command(Command::Settings(settings));
    }

    /// The volume, less what the sleep timer's fade has taken from it.
    fn unfade(&mut self) {
        if !self.sleep.is_set() {
            self.sleep_scale = 1.;
        }
        let volume = self.settings.volume * self.sleep_scale;
        self.command(Command::Volume(volume));
    }

    /// The window is as large as what it shows.
    pub fn fit(&self) {
        if let Some(p) = &self.pane {
            p.resize(self.scale(), self.units.height());
        }
    }
    /// Larger or smaller dots: one, two, three or four pixels.
    fn set_zoom(&mut self, zoom: u32) {
        self.zoom = zoom.clamp(1, 4);
        self.fit();
        self.save();
    }
    /// A skin dropped on the window is worn from now on, and kept beside the library.
    fn wear(&mut self, path: &std::path::Path) -> bool {
        let Some(kind) = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) else { return false };
        if kind != "wsz" && kind != "zip" {
            return false;
        }
        let large = path.metadata().map_or(true, |m| m.len() > 16 << 20);
        let read = if large { Err(anyhow::anyhow!("That skin file is too large.")) } else { std::fs::read(path).map_err(Into::into).and_then(|b| Skin::read(&b).map(|s| (s, b))) };
        match read {
            Ok((skin, bytes)) => {
                self.skin = skin;
                let _ = std::fs::write(self.data.join("classic-skin.wsz"), bytes);
            }
            Err(e) => self.state.status = e.to_string(),
        }
        true
    }
    /// Back to the skin Rillune comes with.
    fn bare(&mut self) {
        self.skin = Skin::own();
        let _ = std::fs::remove_file(self.data.join("classic-skin.wsz"));
    }

    fn remove_selected(&mut self) {
        let Some(i) = self.selected.take() else { return };
        let mut q = self.state.queue.as_ref().clone();
        if q.remove(i) {
            self.command(Command::Stop);
        }
        self.selected = (!q.tracks.is_empty()).then(|| i.min(q.tracks.len().saturating_sub(1)));
        self.command(Command::Queue(q));
    }

    /// A letter was typed while looking for a song: the list goes to the first match.
    fn look(&mut self) {
        let words = self.find.clone().unwrap_or_default().to_lowercase();
        if words.is_empty() {
            return;
        }
        let found = self.state.queue.tracks.iter().position(|t| format!("{} {}", t.artist, t.title).to_lowercase().contains(&words));
        if let Some(i) = found {
            self.selected = Some(i);
            self.scroll = i.saturating_sub(3);
        }
    }

    /// A new song: whether it is liked, and its words from a thread of their own.
    fn follow_song(&mut self) {
        if let Some(rx) = &self.lyrics_rx
            && let Ok((id, lyrics)) = rx.try_recv()
        {
            self.lyrics_rx = None;
            if id == self.lyrics_for {
                self.lyrics = lyrics;
            }
        }
        let Some(track) = self.state.queue.current().cloned() else { return };
        if track.id == self.lyrics_for {
            return;
        }
        self.lyrics_for = track.id.clone();
        self.lyrics = Lyrics::default();
        self.marquee = 0.;
        self.liked = self.store.get(&track.id).ok().flatten().map_or(track.liked, |t| t.liked);
        let (tx, rx) = mpsc::channel();
        self.lyrics_rx = Some(rx);
        let (dir, source) = (self.data.join("lyrics"), self.settings.lyrics_source.clone());
        std::thread::spawn(move || {
            let ticket = rillune_core::work::Ticket::detached();
            let lyrics = rillune_core::lyrics::fetch(&track, &dir, &source, &ticket).unwrap_or_default();
            let _ = tx.send((track.id, lyrics));
        });
    }

    fn sleep_step(&mut self) {
        if !self.sleep.is_set() || !self.state.playing {
            return;
        }
        let id = self.state.queue.current().map(|t| t.id.clone()).unwrap_or_default();
        let step = self.sleep.step(Instant::now(), &id, f64::from(self.state.position), f64::from(self.state.duration));
        if step.pause {
            self.command(Command::Pause);
            self.sleep_scale = 1.;
            self.unfade();
        } else if (step.scale - self.sleep_scale).abs() >= 0.01 {
            self.sleep_scale = step.scale;
            self.unfade();
        }
    }

    #[cfg(target_os = "android")]
    fn open_files(&mut self) {}

    #[cfg(not(target_os = "android"))]
    fn open_files(&mut self) {
        // A test opens nothing outside the window.
        if std::env::var_os("RILLUNE_NO_SYSTEM").is_some() {
            return;
        }
        let Some(paths) = rfd::FileDialog::new()
            .add_filter("Music", &["mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "wma", "aiff"])
            .pick_files()
        else {
            return;
        };
        self.add_paths(paths);
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        let tracks: Vec<Track> = paths.iter().filter_map(|p| Track::local(p).ok()).collect();
        if tracks.is_empty() {
            return;
        }
        let _ = self.store.ingest_all(&tracks);
        if self.state.queue.tracks.is_empty() || self.state.queue.current.is_none() {
            self.command(Command::Choose(tracks, 0));
        } else {
            self.command(Command::Append(tracks));
        }
    }

    /// The next song, with the one left behind counted as skipped.
    fn skip(&mut self) {
        if let Some(track) = self.state.queue.current().cloned() {
            self.heard(&track, true);
        }
        self.command(Command::Next);
    }

    fn heard(&mut self, track: &Track, skipped: bool) {
        let _ = self.store.heard(track, skipped);
        if !skipped {
            let log = rillune_core::stats::log_path(&rillune_core::store::data_dir());
            rillune_core::stats::log_play(&log, &track.id, rillune_core::integrations::unix_now());
        }
        self.played = track.id.clone();
        self.session.insert(0, (track.clone(), skipped));
        self.session.truncate(60);
    }

    /// The music keeps going past the end of the list, through the same
    /// recommendation engine as the full player: asked once per song when five or
    /// fewer remain. Online it asks the services; offline the library answers.
    fn autoplay(&mut self) {
        let ends = false;
        if let Some(add) = self.refill.step(&self.state, &self.store, &self.session, &self.settings, ends) {
            self.command(Command::Continue(add));
        }
        let Some(track) = self.state.queue.current().cloned() else { return };
        if self.state.position >= 1. && self.played != track.id {
            self.heard(&track, false);
        }
    }

    /// Discord shows the song that plays, the same as from the full player.
    fn tell_discord(&mut self) {
        let st = &self.state;
        let song = st.queue.current().map(|t| {
            let mut song = rillune_core::integrations::NowPlaying::from_track(t, f64::from(st.position), st.playing);
            if st.duration > 0. {
                song.duration = f64::from(st.duration);
            }
            song
        });
        self.discord.update(song.as_ref());
    }

    /// One analyser reading into the nineteen bars.
    fn follow_spectrum(&mut self) -> bool {
        let watching = self.state.playing && self.settings.amp_analyzer && !self.hidden;
        if watching {
            rillune_core::spectrum::watch();
        }
        let levels = self.engine.levels();
        if watching && levels.windows != self.windows {
            self.windows = levels.windows;
            let bins = levels.bins;
            let last = (bins.len() * 7 / 10).max(1 + BARS);
            let span = (last - 1) as f32;
            for (i, bar) in self.bars.iter_mut().enumerate() {
                let from = 1 + ((i as f32 / BARS as f32).powf(1.6) * span) as usize;
                let to = (1 + (((i + 1) as f32 / BARS as f32).powf(1.6) * span) as usize).max(from + 1).min(bins.len());
                let peak = bins[from.min(bins.len() - 1)..to].iter().copied().max().unwrap_or(0) as f32;
                let tilt = if peak > 0. { 9. * (255. / 70.) * (i as f32 / BARS as f32) } else { 0. };
                let aimed = ((peak + tilt) / 255.).min(1.);
                *bar = *bar * 0.5 + aimed * 0.5;
                // The peak stays a moment, then falls faster and faster.
                if *bar >= self.peaks[i] {
                    (self.peaks[i], self.falls[i]) = (*bar, -0.02);
                } else {
                    self.falls[i] += 0.006;
                    self.peaks[i] = (self.peaks[i] - self.falls[i].max(0.)).max(0.);
                }
            }
        } else {
            for (bar, peak) in self.bars.iter_mut().zip(&mut self.peaks) {
                *bar *= 0.8;
                *peak *= 0.85;
            }
        }
        watching || self.bars.iter().any(|b| *b > 0.01)
    }

    /// The engine published a change.
    pub fn follow(&mut self) {
        let st = self.engine.state();
        if st.revision == self.state.revision {
            return;
        }
        let news = st.playing != self.state.playing
            || st.loading != self.state.loading
            || st.duration != self.state.duration
            || st.status != self.state.status
            || !std::sync::Arc::ptr_eq(&st.queue, &self.state.queue);
        self.state = st;
        self.autoplay();
        self.follow_song();
        self.sleep_step();
        self.tell_discord();
        if news {
            self.redraw();
        }
    }

    pub fn focus(&mut self, on: bool) {
        self.focused = on;
        self.redraw();
    }

    /// What is under the pointer.
    fn under(&self) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(self.cursor.0, self.cursor.1)).map(|(_, h)| *h)
    }

    /// The pointer moved, to this dot of the window.
    pub fn moved(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
        if self.held.is_some() {
            self.slide();
            self.redraw();
        }
    }

    pub fn pressed(&mut self) {
        let Some(hit) = self.under() else { return };
        self.down = Some(hit);
        // What slides, drags or is a row acts as it is pressed; a button when
        // it is let go of, over itself.
        if hit.slides() || matches!(hit, Hit::Drag | Hit::Row(_)) {
            self.press(hit);
        }
        if hit == Hit::Drag {
            self.down = None;
        }
        self.redraw();
    }

    pub fn released(&mut self) {
        let over = self.under();
        if let Some(hit) = self.down.take()
            && !hit.slides()
            && !matches!(hit, Hit::Drag | Hit::Row(_))
            && over == Some(hit)
        {
            self.press(hit);
        }
        self.grown = None;
        match self.held.take() {
            Some((Hit::Seek, at)) if self.state.duration > 0. => {
                let to = at * self.state.duration;
                self.command(Command::Seek(to));
            }
            Some(_) => self.save(),
            None => {}
        }
        self.redraw();
    }

    /// The pointer was taken away while it held something: a slider stays where it is, and
    /// no button is pressed.
    pub fn lost(&mut self) {
        self.cursor = (-1., -1.);
        self.released();
    }

    /// The wheel was turned by so many rows of the list, downwards.
    pub fn wheel(&mut self, lines: f32) {
        // Over the volume the wheel turns it; over the list it scrolls.
        if self.under() == Some(Hit::Volume) {
            self.settings.volume = (self.settings.volume - lines / 60.).clamp(0., 1.);
            self.unfade();
        } else {
            let len = self.state.queue.tracks.len();
            self.scroll = (self.scroll as f32 + lines).round().clamp(0., len.saturating_sub(self.units.rows()) as f32) as usize;
        }
        self.redraw();
    }

    /// A file was dropped on the window: a skin is worn, a song is added.
    pub fn dropped(&mut self, path: PathBuf) {
        if !self.wear(&path) {
            self.add_paths(vec![path]);
        }
        self.redraw();
    }

    /// A key, and whether a Mac's Command key was held with it.
    pub fn key(&mut self, stroke: Stroke, command: bool) {
        // A Mac's own keys: Command Q and W end it as closing does, Command M puts it away.
        if cfg!(target_os = "macos")
            && command
            && let Stroke::Text(t) = &stroke
        {
            match t.as_str() {
                "q" | "w" => return self.leave(),
                "m" => {
                    if let Some(p) = &self.pane {
                        p.minimise();
                    }
                    return;
                }
                _ => {}
            }
        }
        let pos = self.state.position;
        // While a song is being looked for, the keys spell its name.
        if let Some(words) = &mut self.find {
            match stroke {
                Stroke::Escape => self.find = None,
                Stroke::Backspace => {
                    words.pop();
                    self.look();
                }
                Stroke::Enter => {
                    self.find = None;
                    if let Some(i) = self.selected {
                        self.command(Command::Select(i));
                    }
                }
                Stroke::Space => words.push(' '),
                Stroke::Text(t) => {
                    words.push_str(&t);
                    self.look();
                }
                _ => {}
            }
            return self.redraw();
        }
        match stroke {
            Stroke::Space => self.command(Command::Toggle),
            Stroke::Right => self.command(Command::Seek(pos + 5.)),
            Stroke::Left => self.command(Command::Seek((pos - 5.).max(0.))),
            Stroke::Up => {
                self.settings.volume = (self.settings.volume + 0.05).min(1.);
                self.unfade();
            }
            Stroke::Down => {
                self.settings.volume = (self.settings.volume - 0.05).max(0.);
                self.unfade();
            }
            Stroke::Enter => {
                if let Some(i) = self.selected {
                    self.command(Command::Select(i));
                }
            }
            Stroke::Delete => self.remove_selected(),
            Stroke::Text(t) => match t.to_ascii_lowercase().as_str() {
                "z" => self.command(Command::Previous),
                "x" => self.command(Command::Play),
                "c" => self.command(Command::Toggle),
                "v" => self.command(Command::Stop),
                "b" => self.skip(),
                "l" => self.open_files(),
                "f" | "j" => self.find = Some(String::new()),
                "s" => self.press(Hit::Shuffle),
                "r" => self.press(Hit::Repeat),
                "g" => self.press(Hit::ShowEq),
                "p" => self.press(Hit::ShowList),
                "e" => self.press(Hit::ShowLab),
                "w" => self.press(Hit::Shade),
                "d" => {
                    let next = self.zoom % 4 + 1;
                    self.set_zoom(next);
                }
                "k" => self.bare(),
                _ => {}
            },
            Stroke::Escape | Stroke::Backspace => {}
        }
        self.redraw();
    }

    /// What is done whenever the window is awake, before it sleeps again; and until when it
    /// may, if anything moves.
    pub fn turn(&mut self) -> Option<Instant> {
        self.follow();
        self.follow_song();
        // Keep the saved queue current every so often while it plays.
        if self.state.queue.tracks.len() as u64 != self.saved_queue {
            self.saved_queue = self.state.queue.tracks.len() as u64;
            self.save();
        }
        // Animation steps only when a frame is due: the spectrum at fifteen frames
        // a second while it shows, the clock and the title four times a second.
        let now = Instant::now();
        let spectrum = !self.hidden && (self.state.playing && self.settings.amp_analyzer || self.bars.iter().any(|b| *b > 0.01));
        let interval = if spectrum {
            Duration::from_millis(66)
        } else if self.state.playing || self.refill.busy() {
            Duration::from_millis(250)
        } else {
            self.marquee_at = now;
            return None;
        };
        if now >= self.next_frame {
            self.follow_spectrum();
            if self.state.playing {
                self.marquee += self.marquee_at.elapsed().as_secs_f32() * 22.;
            }
            self.marquee_at = now;
            self.next_frame = now + interval;
            let second = self.state.position.max(0.) as u32;
            if second != self.second {
                self.second = second;
                self.redraw();
            } else {
                self.stale.set(true);
            }
        }
        Some(self.next_frame)
    }
}

/// What the window's own tests look at.
#[cfg(test)]
impl Lite {
    pub fn units(&self) -> Units {
        self.units
    }
    pub fn volume(&self) -> f32 {
        self.settings.volume
    }
    pub fn scrolled(&self) -> usize {
        self.scroll
    }
    pub fn looking(&self) -> (Option<String>, Option<usize>) {
        (self.find.clone(), self.selected)
    }
}
