//! Rillune's lightweight classic window.
//!
//! The same player as the full app — the same engine, library, queue and settings
//! from `rillune-core` — drawn by a few hundred lines of CPU painting into one
//! framebuffer. No GPU renderer, no glyph atlas, no layout engine: the window wakes
//! when the music or the listener does something and otherwise sleeps.

mod paint;
mod skin;

use paint::{Fonts, Painter, Rect};
use rillune_core::{
    audio::{Command, Engine, State},
    model::{Queue, Settings, Track},
    integrations::sleep::SleepTimer,
    lyrics::Lyrics,
    store::{self, Store},
};
use skin::{BARS, Hit, ROW, Units, View};
use std::{
    num::NonZeroU32,
    path::PathBuf,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::{Icon, Window, WindowId},
};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.ttf");
/// The two ways the classic window ends: closed, or handing over to the full player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    Closed,
    FullPlayer,
}

struct Lite {
    engine: Engine,
    store: Store,
    settings: Settings,
    state: State,
    resume: bool,
    window: Option<Rc<Window>>,
    context: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    fonts: Fonts,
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
    radio_for: String,
    radio: Option<mpsc::Receiver<Vec<Track>>>,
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
    exit: Exit,
}

impl Lite {
    fn new(resume: bool) -> anyhow::Result<Self> {
        let data = store::data_dir();
        std::fs::create_dir_all(&data)?;
        let store = Store::open(&data.join("library.sqlite"))?;
        let settings: Settings = store.state("settings").unwrap_or_default();
        let mut queue: Queue = store.state("queue").unwrap_or_default();
        queue.tracks.truncate(5000);
        queue.current = queue.current.filter(|i| *i < queue.tracks.len());
        let engine = Engine::new(settings.clone(), queue, data.join("audio-cache"));
        if !settings.offline {
            rillune_core::source::ytm::warm();
        }
        let state = engine.state();
        let mut discord = rillune_core::integrations::discord::Discord::new();
        discord.configure(rillune_core::integrations::discord::Config {
            enabled: settings.discord_presence,
            app_id: settings.discord_app_id.clone(),
            show_artist: settings.discord_show_artist,
        });
        let saved_units: [bool; 4] = store.state::<Option<[bool; 4]>>("lite-units").ok().flatten().unwrap_or([true, true, true, false]);
        Ok(Self {
            engine,
            store,
            settings,
            state,
            resume,
            window: None,
            context: None,
            surface: None,
            fonts: Fonts::new(FONT),
            hits: Vec::new(),
            cursor: (0., 0.),
            held: None,
            units: {
                let [eq, list, words, shade] = saved_units;
                Units { eq, list, words, shade }
            },
            data,
            lyrics: Lyrics::default(),
            lyrics_for: String::new(),
            lyrics_rx: None,
            sleep: SleepTimer::default(),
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
            radio_for: String::new(),
            radio: None,
            session: Vec::new(),
            played: String::new(),
            saved_queue: 0,
            discord,
            next_frame: Instant::now(),
            exit: Exit::Closed,
        })
    }

    fn save(&mut self) {
        let mut queue = self.state.queue.as_ref().clone();
        queue.position = self.state.position;
        queue.resume_playing = self.exit == Exit::FullPlayer && self.state.playing;
        let _ = self.store.save_state("settings", &self.settings);
        let _ = self.store.save_state("queue", &queue);
        let u = self.units;
        let _ = self.store.save_state("lite-units", &[u.eq, u.list, u.words, u.shade]);
        if let Some(w) = &self.window
            && let Ok(at) = w.outer_position()
        {
            let size = w.inner_size();
            let s = w.scale_factor();
            let _ = self.store.save_state(
                "lite-window",
                &[at.x as f64 / s, at.y as f64 / s, size.width as f64 / s, size.height as f64 / s],
            );
        }
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1., |w| w.scale_factor() as f32)
    }

    fn logical_size(&self) -> (f32, f32) {
        let Some(w) = &self.window else { return (skin::WIDTH, self.units.opens()) };
        let size = w.inner_size();
        let s = self.scale();
        (size.width as f32 / s, size.height as f32 / s)
    }

    /// Draw the whole window and remember where each control is.
    fn paint(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let size = window.inner_size();
        let (Some(pw), Some(ph)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let Some(mut surface) = self.surface.take() else { return };
        if surface.resize(pw, ph).is_ok()
            && let Ok(mut buffer) = surface.buffer_mut()
        {
            let scale = window.scale_factor() as f32;
            let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
            let mut hits = Vec::new();
            let now = Instant::now();
            let current = self.state.queue.current();
            let facts = current.map_or_else(Vec::new, |t| {
                let mut facts = Vec::new();
                if t.bitrate > 0 {
                    facts.push(format!("{} kbps", if t.bitrate > 10_000 { t.bitrate / 1000 } else { t.bitrate }));
                }
                if t.sample_rate > 0 {
                    facts.push(format!("{} kHz", t.sample_rate as f32 / 1000.));
                }
                if !t.codec.is_empty() {
                    facts.push(t.codec.to_uppercase());
                }
                if t.bit_depth > 0 {
                    facts.push(format!("{}-bit", t.bit_depth));
                }
                facts
            });
            let at = f64::from(self.state.position) + self.settings.offset_for(self.state.queue.current().map_or("", |t| t.id.as_str()));
            let line = match self.lyrics.active(at) {
                Some(i) => self.lyrics.lines[i].1.trim().to_owned(),
                None => String::new(),
            };
            let s = &self.settings;
            let preset = rillune_core::model::built_in_presets()
                .into_iter()
                .chain(s.presets.clone())
                .find(|p| p.eq == s.eq && p.speed == s.speed && p.reverb == s.reverb && (p.pitch == s.pitch || s.link_pitch))
                .map_or_else(|| "Your own".into(), |p| p.name);
            let view = View {
                state: &self.state,
                settings: &self.settings,
                units: self.units,
                title: current.map(|t| {
                    if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) }
                }),
                facts,
                liked: self.liked,
                line,
                sleep: self.sleep.is_set().then(|| self.sleep.label(now)),
                preset,
                bars: &self.bars,
                marquee: self.marquee,
                scroll: self.scroll,
                selected: self.selected,
                find: self.find.as_deref(),
                held: self.held,
                over: self.cursor,
            };
            {
                let mut p = Painter::new(&mut buffer, size.width as usize, size.height as usize, scale);
                skin::draw(&mut p, &mut self.fonts, &mut hits, w, h, view);
            }
            self.hits = hits;
            let _ = buffer.present();
        }
        self.surface = Some(surface);
    }

    fn command(&mut self, c: Command) {
        let _ = self.engine.send(c);
    }

    fn press(&mut self, hit: Hit, event_loop: &ActiveEventLoop) {
        let st = self.state.clone();
        match hit {
            Hit::Drag => {
                // Pressed twice, the title bar rolls the window up and down again.
                if self.last_title_press.take().is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                    return self.press(Hit::Shade, event_loop);
                }
                self.last_title_press = Some(Instant::now());
                if let Some(w) = &self.window {
                    let _ = w.drag_window();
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
                    _ if self.sleep.at_end_of_track() => self.sleep.cancel(),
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
                let now = all.iter().position(|p| p.eq == s.eq && p.speed == s.speed && p.reverb == s.reverb);
                let p = &all[now.map_or(0, |i| (i + 1) % all.len())];
                (s.speed, s.pitch, s.reverb, s.echo, s.distortion, s.eq) = (p.speed, p.pitch, p.reverb, p.echo, p.distortion, p.eq);
                s.link_pitch = false;
                self.apply();
            }
            Hit::Reset => {
                let s = &mut self.settings;
                (s.speed, s.pitch, s.reverb, s.echo, s.distortion, s.eq) = (1., 0., 0., 0., 0., [0.; 10]);
                s.link_pitch = false;
                self.apply();
            }
            Hit::Level => {
                self.settings.normalize = !self.settings.normalize;
                self.apply();
            }
            Hit::Link => {
                let s = &mut self.settings;
                s.link_pitch = !s.link_pitch;
                s.pitch = if s.link_pitch { 12. * s.speed.log2() } else { 0. };
                self.apply();
            }
            hit if hit.slides() => {
                self.held = Some((hit, 0.));
                self.slide();
            }
            Hit::Minimise => {
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            Hit::Close => {
                self.exit = Exit::Closed;
                self.save();
                event_loop.exit();
            }
            Hit::Full => {
                self.exit = Exit::FullPlayer;
                self.settings.theme = "Rillune".into();
                self.save();
                self.command(Command::Stop);
                event_loop.exit();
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
                q.toggle_shuffle();
                self.command(Command::Queue(q));
            }
            Hit::Repeat => {
                let mut q = st.queue.as_ref().clone();
                q.repeat = (q.repeat + 1) % 3;
                self.command(Command::Queue(q));
            }
            Hit::Autoplay => {
                self.settings.autoplay = !self.settings.autoplay;
                self.radio_for.clear();
            }
            Hit::Analyzer => self.settings.amp_analyzer = !self.settings.amp_analyzer,
            Hit::Row(i) => {
                let double = self
                    .last_click
                    .is_some_and(|(at, row)| row == i && at.elapsed() < Duration::from_millis(400));
                self.selected = Some(i);
                if double {
                    self.command(Command::Select(i));
                    self.last_click = None;
                } else {
                    self.last_click = Some((Instant::now(), i));
                }
            }
            _ => {}
        }
        self.redraw();
    }

    /// The held slider follows the pointer. Seeking waits for the release.
    fn slide(&mut self) {
        let Some((hit, _)) = self.held else { return };
        let Some((r, _)) = self.hits.iter().find(|(_, h)| *h == hit).copied() else { return };
        let at = match hit {
            Hit::Band(_) => (self.cursor.1 - r.y) / r.h,
            _ => (self.cursor.0 - r.x - 14.) / (r.w - 28.),
        }
        .clamp(0., 1.);
        self.held = Some((hit, at));
        let s = &mut self.settings;
        match hit {
            Hit::Volume => {
                s.volume = if at < 0.02 { 0. } else { at };
                return self.unfade();
            }
            Hit::Band(i) => s.eq[i] = (12. - at * 24.).round(),
            Hit::Speed => {
                s.speed = ((0.5 + at * 1.25) * 20.).round() / 20.;
                if s.link_pitch {
                    s.pitch = 12. * s.speed.log2();
                }
            }
            Hit::Pitch if s.link_pitch => {
                s.speed = 2f32.powf((at * 24. - 12.) / 12.).clamp(0.5, 1.75);
                s.pitch = 12. * s.speed.log2();
            }
            Hit::Pitch => s.pitch = (at * 48. - 24.).round() / 2.,
            Hit::Reverb => s.reverb = (at * 50.).round() / 50.,
            _ => return,
        }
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

    /// The window is as tall as what it shows.
    fn fit(&mut self) {
        let Some(w) = &self.window else { return };
        let wide = self.logical_size().0;
        w.set_min_inner_size(Some(LogicalSize::new(skin::WIDTH, self.units.least())));
        w.set_max_inner_size((!self.units.list || self.units.shade).then(|| LogicalSize::new(f32::MAX.min(4000.), self.units.least())));
        let _ = w.request_inner_size(LogicalSize::new(wide, self.units.opens()));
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
        if let Some(rx) = &self.radio
            && let Ok(list) = rx.try_recv()
        {
            self.radio = None;
            let have: std::collections::HashSet<&str> =
                self.state.queue.tracks.iter().map(|t| t.id.as_str()).collect();
            let add: Vec<Track> = list.into_iter().filter(|t| !have.contains(t.id.as_str())).take(20).collect();
            if !add.is_empty() {
                let _ = self.store.ingest_all(&add);
                self.command(Command::Append(add));
            }
        }
        let Some(track) = self.state.queue.current().cloned() else { return };
        if self.state.position >= 1. && self.played != track.id {
            self.heard(&track, false);
        }
        let q = &self.state.queue;
        let left = q.tracks.len().saturating_sub(q.current.unwrap_or(0) + 1);
        if !self.settings.autoplay
            || q.repeat != 0
            || left > rillune_core::recommend::REFILL_AT
            || self.radio_for == track.id
            || self.radio.is_some()
        {
            return;
        }
        self.radio_for = track.id.clone();
        let listening = rillune_core::recommend::Listening::from_store(&self.store, q, &self.session, &self.settings);
        let pool = self.store.radio_pool(300).unwrap_or_default();
        let online = !self.settings.offline;
        let (tx, rx) = mpsc::channel();
        self.radio = Some(rx);
        std::thread::spawn(move || {
            let ticket = rillune_core::work::Ticket::detached();
            let _ = tx.send(rillune_core::recommend::autoplay(&listening, &pool, online, &ticket));
        });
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
        let watching = self.state.playing && self.settings.amp_analyzer;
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
            }
        } else {
            for bar in self.bars.iter_mut() {
                *bar *= 0.8;
            }
        }
        watching || self.bars.iter().any(|b| *b > 0.01)
    }
}

impl ApplicationHandler<()> for Lite {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let saved: [f64; 4] = self.store.state("lite-window").unwrap_or([0., 0., 0., 0.]);
        let high = if self.units.list && !self.units.shade && saved[3] > 0. {
            saved[3].max(f64::from(self.units.least()))
        } else {
            f64::from(self.units.opens())
        };
        let mut attrs = Window::default_attributes()
            .with_title("Rillune")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(saved[2].clamp(f64::from(skin::WIDTH), 900.), high))
            .with_min_inner_size(LogicalSize::new(skin::WIDTH, self.units.least()));
        if saved[2] > 0. && (saved[0] != 0. || saved[1] != 0.) {
            attrs = attrs.with_position(winit::dpi::LogicalPosition::new(saved[0], saved[1]));
        }
        if let Some((_, png)) = rillune_core::pack::ICON_PNGS.iter().find(|(s, _)| *s == 32)
            && let Ok(img) = image::load_from_memory(png)
        {
            let rgba = img.to_rgba8();
            let (iw, ih) = rgba.dimensions();
            if let Ok(icon) = Icon::from_rgba(rgba.into_raw(), iw, ih) {
                attrs = attrs.with_window_icon(Some(icon));
            }
        }
        let Ok(window) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let window = Rc::new(window);
        let Ok(context) = softbuffer::Context::new(window.clone()) else {
            event_loop.exit();
            return;
        };
        let Ok(surface) = softbuffer::Surface::new(&context, window.clone()) else {
            event_loop.exit();
            return;
        };
        self.window = Some(window);
        self.context = Some(context);
        self.surface = Some(surface);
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

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        // The engine published a change.
        let st = self.engine.state();
        if st.revision != self.state.revision {
            self.state = st;
            self.autoplay();
            self.follow_song();
            self.sleep_step();
            self.tell_discord();
            self.redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.save();
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                let s = self.scale();
                self.cursor = (position.x as f32 / s, position.y as f32 / s);
                if self.held.is_some() {
                    self.slide();
                }
                self.redraw();
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let hit = self.hits.iter().rev().find(|(r, _)| r.contains(self.cursor.0, self.cursor.1)).map(|(_, h)| *h);
                if let Some(hit) = hit {
                    self.press(hit, event_loop);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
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
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / ROW,
                };
                // Over the volume the wheel turns it; over the list it scrolls.
                let over = self.hits.iter().rev().find(|(r, _)| r.contains(self.cursor.0, self.cursor.1)).map(|(_, h)| *h);
                if over == Some(Hit::Volume) {
                    self.settings.volume = (self.settings.volume - lines / 60.).clamp(0., 1.);
                    self.unfade();
                } else {
                    let len = self.state.queue.tracks.len();
                    self.scroll = (self.scroll as f32 + lines).round().clamp(0., len.saturating_sub(1) as f32) as usize;
                }
                self.redraw();
            }
            WindowEvent::DroppedFile(path) => {
                self.add_paths(vec![path]);
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let pos = self.state.position;
                // While a song is being looked for, the keys spell its name.
                if let Some(words) = &mut self.find {
                    match event.logical_key.as_ref() {
                        Key::Named(NamedKey::Escape) => self.find = None,
                        Key::Named(NamedKey::Backspace) => {
                            words.pop();
                            self.look();
                        }
                        Key::Named(NamedKey::Enter) => {
                            self.find = None;
                            if let Some(i) = self.selected {
                                self.command(Command::Select(i));
                            }
                        }
                        Key::Named(NamedKey::Space) => words.push(' '),
                        Key::Character(c) => {
                            words.push_str(c);
                            self.look();
                        }
                        _ => {}
                    }
                    return self.redraw();
                }
                match event.logical_key.as_ref() {
                    Key::Named(NamedKey::Space) => self.command(Command::Toggle),
                    Key::Named(NamedKey::ArrowRight) => self.command(Command::Seek(pos + 5.)),
                    Key::Named(NamedKey::ArrowLeft) => self.command(Command::Seek((pos - 5.).max(0.))),
                    Key::Named(NamedKey::ArrowUp) => {
                        self.settings.volume = (self.settings.volume + 0.05).min(1.);
                        self.unfade();
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        self.settings.volume = (self.settings.volume - 0.05).max(0.);
                        self.unfade();
                    }
                    Key::Named(NamedKey::Enter) => {
                        if let Some(i) = self.selected {
                            self.command(Command::Select(i));
                        }
                    }
                    Key::Named(NamedKey::Delete) => self.remove_selected(),
                    Key::Character(ch) => match ch.to_ascii_lowercase().as_str() {
                        "z" => self.command(Command::Previous),
                        "x" => self.command(Command::Play),
                        "c" => self.command(Command::Toggle),
                        "v" => self.command(Command::Stop),
                        "b" => self.skip(),
                        "l" => self.open_files(),
                        "f" => self.find = Some(String::new()),
                        _ => {}
                    },
                    _ => {}
                }
                self.redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let st = self.engine.state();
        if st.revision != self.state.revision {
            self.state = st;
            self.autoplay();
            self.follow_song();
            self.sleep_step();
            self.tell_discord();
            self.redraw();
        }
        self.follow_song();
        // Keep the saved queue current every so often while it plays.
        if self.state.queue.tracks.len() as u64 != self.saved_queue {
            self.saved_queue = self.state.queue.tracks.len() as u64;
            self.save();
        }
        // Animation steps only when a frame is due: the spectrum at fifteen frames
        // a second while it shows, the clock and the title four times a second.
        let now = Instant::now();
        let spectrum = self.state.playing && self.settings.amp_analyzer
            || self.bars.iter().any(|b| *b > 0.01);
        let interval = if spectrum {
            Some(Duration::from_millis(66))
        } else if self.state.playing || self.radio.is_some() {
            Some(Duration::from_millis(250))
        } else {
            None
        };
        if let Some(interval) = interval {
            if now >= self.next_frame {
                self.follow_spectrum();
                if self.state.playing {
                    self.marquee += self.marquee_at.elapsed().as_secs_f32() * 18.;
                }
                self.marquee_at = now;
                self.next_frame = now + interval;
                self.redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        } else {
            self.marquee_at = now;
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

/// Run the classic window until it is closed or hands over to the full player.
/// `resume` is set when the full player just handed over, so the song carries on.
pub fn run(resume: bool) -> anyhow::Result<Exit> {
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let mut lite = Lite::new(resume)?;
    // Wake the window whenever the engine publishes a change.
    let proxy: EventLoopProxy<()> = event_loop.create_proxy();
    let updates = lite.engine.updates.clone();
    std::thread::Builder::new()
        .name("rillune-lite-wake".into())
        .spawn(move || {
            while updates.recv_blocking().is_ok() {
                if proxy.send_event(()).is_err() {
                    break;
                }
            }
        })?;
    event_loop.run_app(&mut lite)?;
    Ok(lite.exit)
}
