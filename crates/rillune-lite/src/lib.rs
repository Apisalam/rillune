//! Rillune's lightweight classic window.
//!
//! The same player as the full app — the same engine, library, queue and settings
//! from `rillune-core` — drawn by a few hundred lines of CPU painting into one
//! framebuffer. No GPU renderer, no glyph atlas, no layout engine: the window wakes
//! when the music or the listener does something and otherwise sleeps.

mod paint;

use paint::{Fonts, Painter, Rect};
use rillune_core::{
    audio::{Command, Engine, State},
    model::{Queue, Settings, Track},
    store::{self, Store},
    theme::AMP,
};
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
const ROW: f32 = 15.;
const BARS: usize = 19;

/// What a press on the window does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Drag,
    Minimise,
    Close,
    Previous,
    Play,
    Pause,
    Stop,
    Next,
    Open,
    Shuffle,
    Repeat,
    Autoplay,
    Full,
    Seek,
    Volume,
    Analyzer,
    Row(usize),
    Add,
    Clear,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Seek(f32),
    Volume,
}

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
    drag: Option<Drag>,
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
            drag: None,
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
        let Some(w) = &self.window else { return (360., 420.) };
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
            let current = self.state.queue.current();
            let view = View {
                state: &self.state,
                settings: &self.settings,
                title: current.map(|t| {
                    if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) }
                }),
                codec: current.map(|t| (t.bitrate, t.sample_rate)).unwrap_or_default(),
                bars: &self.bars,
                marquee: self.marquee,
                scroll: self.scroll,
                selected: self.selected,
                drag: self.drag,
                cursor: self.cursor,
            };
            {
                let mut p = Painter { buf: &mut buffer, w: size.width as usize, h: size.height as usize, scale };
                draw(&mut p, &mut self.fonts, &mut hits, w, h, view);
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
                if let Some(w) = &self.window {
                    let _ = w.drag_window();
                }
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
            Hit::Open | Hit::Add => self.open_files(),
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
            Hit::Seek => {
                self.drag = Some(Drag::Seek(self.seek_fraction()));
            }
            Hit::Volume => {
                self.drag = Some(Drag::Volume);
                self.set_volume_from_cursor();
            }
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
        }
        self.redraw();
    }

    fn seek_fraction(&self) -> f32 {
        let (w, _) = self.logical_size();
        ((self.cursor.0 - 8.) / (w - 16.)).clamp(0., 1.)
    }

    fn set_volume_from_cursor(&mut self) {
        let (w, _) = self.logical_size();
        let r = volume_rect(w);
        let v = ((self.cursor.0 - r.x) / r.w).clamp(0., 1.);
        let v = if v < 0.02 { 0. } else { v };
        self.settings.volume = v;
        self.command(Command::Volume(v));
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

/// What a frame shows.
struct View<'a> {
    state: &'a State,
    settings: &'a Settings,
    title: Option<String>,
    codec: (u32, u32),
    bars: &'a [f32; BARS],
    marquee: f32,
    scroll: usize,
    selected: Option<usize>,
    drag: Option<Drag>,
    cursor: (f32, f32),
}

fn volume_rect(w: f32) -> Rect {
    Rect::new(132., 66., (w - 140.).min(110.), 6.)
}

fn clock(seconds: f32) -> String {
    let s = seconds.max(0.) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn draw(p: &mut Painter, f: &mut Fonts, hits: &mut Vec<(Rect, Hit)>, w: f32, h: f32, v: View) {
    let c = AMP;
    p.clear(c.background);
    // Title bar.
    let bar = Rect::new(0., 0., w, 16.);
    p.bevel(bar, c.raised, c.bright, c.border, false);
    p.text(f, "RILLUNE", 6., 11.5, 8.5, c.muted, w - 40.);
    hits.push((bar, Hit::Drag));
    for (i, (label, hit)) in [("_", Hit::Minimise), ("x", Hit::Close)].into_iter().enumerate() {
        let r = Rect::new(w - 30. + i as f32 * 14., 3., 11., 10.);
        p.bevel(r, c.panel, c.bright, c.border, false);
        p.text(f, label, r.x + 3., r.y + 8., 8., c.foreground, r.x + r.w);
        hits.push((r, hit));
    }

    // Main panel.
    let main = Rect::new(4., 19., w - 8., 100.);
    p.bevel(main, c.panel, c.bright, c.border, false);
    let lcd = Rect::new(9., 24., 118., 58.);
    p.bevel(lcd, c.lowest, c.border, c.bright, true);
    let green = c.accent;
    let unlit = 0x0b2a10;
    // Play state mark.
    if v.state.playing {
        for k in 0..6 {
            let k = k as f32;
            p.fill(Rect::new(14. + k * 0.0, 30. + k, 1. + k * 0.9, 12. - 2. * k), green);
        }
    } else if v.state.position > 0. {
        p.fill(Rect::new(14., 30., 2.5, 10.), green);
        p.fill(Rect::new(18.5, 30., 2.5, 10.), green);
    } else {
        p.fill(Rect::new(14., 30., 8., 8.), green);
    }
    // Seven-segment clock.
    let t = v.state.position.max(0.) as u32;
    let (m, s) = ((t / 60).min(99), t % 60);
    let digits = [(m / 10) as u8, (m % 10) as u8, (s / 10) as u8, (s % 10) as u8];
    let mut x = 40.;
    for (i, d) in digits.iter().enumerate() {
        if i == 2 {
            p.fill(Rect::new(x, 33., 2., 2.), green);
            p.fill(Rect::new(x, 41., 2., 2.), green);
            x += 5.;
        }
        if i == 0 && *d == 0 {
            p.digit(8, x, 29., 10., 18., unlit, unlit);
        } else {
            p.digit(*d, x, 29., 10., 18., green, unlit);
        }
        x += 14.;
    }
    // Spectrum.
    let spec = Rect::new(13., 56., 110., 22.);
    hits.push((spec, Hit::Analyzer));
    if v.settings.amp_analyzer {
        let bw = (spec.w - (BARS as f32 - 1.)) / BARS as f32;
        for (i, level) in v.bars.iter().enumerate() {
            let cells = (level * 8.).round() as usize;
            for cell in 0..8 {
                let colour = if cell >= 7 { 0xff3b30 } else if cell >= 5 { 0xffd60a } else { green };
                let r = Rect::new(spec.x + i as f32 * (bw + 1.), spec.y + spec.h - (cell as f32 + 1.) * 2.75, bw, 2.);
                p.fill(r, if cell < cells { colour } else { 0x07150a });
            }
        }
    }

    // Marquee and stream facts.
    let mq = Rect::new(132., 24., w - 140., 14.);
    p.bevel(mq, c.lowest, c.border, c.bright, true);
    let title = v.title.clone().unwrap_or_else(|| "Rillune".into());
    let tw = f.width(&title, 9. * p.scale) / p.scale;
    let shift = if tw > mq.w - 8. { v.marquee % (tw + 30.) } else { 0. };
    p.text(f, &title, mq.x + 4. - shift, mq.y + 10.5, 9., green, mq.x + mq.w - 3.);
    if shift > 0. {
        p.text(f, &title, mq.x + 4. - shift + tw + 30., mq.y + 10.5, 9., green, mq.x + mq.w - 3.);
    }
    let (kbps, rate) = v.codec;
    for (i, (value, unit)) in [
        (if kbps > 0 { kbps.to_string() } else { "--".into() }, "kbps"),
        (if rate > 0 { (rate / 1000).to_string() } else { "--".into() }, "kHz"),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::new(132. + i as f32 * 58., 43., 24., 11.);
        p.bevel(r, c.lowest, c.border, c.bright, true);
        p.text(f, &value, r.x + 2., r.y + 8.5, 8., green, r.x + r.w);
        p.text(f, unit, r.x + 27., r.y + 8.5, 7.5, c.muted, r.x + 56.);
    }
    // Volume.
    let vol = volume_rect(w);
    p.bevel(vol, c.lowest, c.border, c.bright, true);
    let level = v.settings.volume.clamp(0., 1.);
    p.fill(Rect::new(vol.x, vol.y, vol.w * level, vol.h), 0x2a7a35);
    p.bevel(Rect::new(vol.x + vol.w * level - 3., vol.y - 2., 6., vol.h + 4.), c.raised, c.bright, c.border, false);
    p.text(f, if level <= 0.001 { "MUTE" } else { "VOL" }, vol.x + vol.w + 6., vol.y + 6., 7.5, c.muted, w - 6.);
    hits.push((Rect::new(vol.x - 4., vol.y - 4., vol.w + 8., vol.h + 8.), Hit::Volume));

    // Seek bar.
    let seek = Rect::new(8., 88., w - 16., 7.);
    p.bevel(seek, c.lowest, c.border, c.bright, true);
    let progress = match v.drag {
        Some(Drag::Seek(_)) => ((v.cursor.0 - seek.x) / seek.w).clamp(0., 1.),
        _ if v.state.duration > 0. => (v.state.position / v.state.duration).clamp(0., 1.),
        _ => 0.,
    };
    p.bevel(Rect::new(seek.x + (seek.w - 14.) * progress, seek.y - 1., 14., seek.h + 2.), c.raised, c.bright, c.border, false);
    hits.push((Rect::new(seek.x, seek.y - 3., seek.w, seek.h + 6.), Hit::Seek));

    // Transport.
    let glyphs = [("|<", Hit::Previous), (">", Hit::Play), ("||", Hit::Pause), ("[]", Hit::Stop), (">|", Hit::Next), ("^", Hit::Open)];
    for (i, (label, hit)) in glyphs.into_iter().enumerate() {
        let r = Rect::new(8. + i as f32 * 23. + if i == 5 { 6. } else { 0. }, 99., 21., 15.);
        p.bevel(r, c.raised, c.bright, c.border, false);
        let lw = f.width(label, 8. * p.scale) / p.scale;
        p.text(f, label, r.x + (r.w - lw) / 2., r.y + 11., 8., c.foreground, r.x + r.w);
        hits.push((r, hit));
    }
    let q = &v.state.queue;
    let toggles = [
        ("SHUF", q.shuffle, Hit::Shuffle),
        (match q.repeat { 1 => "REP", 2 => "REP1", _ => "REP" }, q.repeat != 0, Hit::Repeat),
        ("AUTO", v.settings.autoplay, Hit::Autoplay),
    ];
    let mut tx = 152.;
    for (label, on, hit) in toggles {
        let r = Rect::new(tx, 101., 28., 11.);
        if r.x + r.w > w - 40. {
            break;
        }
        p.bevel(r, c.panel, c.bright, c.border, false);
        p.text(f, label, r.x + 3., r.y + 8.5, 7., if on { green } else { c.muted }, r.x + r.w);
        hits.push((r, hit));
        tx += 31.;
    }
    let full = Rect::new(w - 37., 101., 29., 11.);
    p.bevel(full, c.panel, c.bright, c.border, false);
    p.text(f, "FULL", full.x + 4., full.y + 8.5, 7., c.foreground, full.x + full.w);
    hits.push((full, Hit::Full));

    // Playlist editor.
    let list = Rect::new(4., 123., w - 8., (h - 123. - 22.).max(ROW));
    p.bevel(list, c.lowest, c.border, c.bright, true);
    let shown = ((list.h - 4.) / ROW).floor().max(1.) as usize;
    let start = v.scroll.min(q.tracks.len().saturating_sub(1));
    for (n, (i, t)) in q.tracks.iter().enumerate().skip(start).take(shown).enumerate() {
        let y = list.y + 2. + n as f32 * ROW;
        let row = Rect::new(list.x + 2., y, list.w - 4., ROW);
        if v.selected == Some(i) {
            p.fill(row, c.secondary_container);
        }
        let playing = q.current == Some(i);
        let colour = if playing { 0xffffff } else { green };
        let name = if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) };
        let len = clock(t.duration as f32);
        let lw = f.width(&len, 8.5 * p.scale) / p.scale;
        p.text(f, &format!("{}. {}", i + 1, name), row.x + 4., y + 11., 8.5, colour, row.x + row.w - lw - 10.);
        p.text(f, &len, row.x + row.w - lw - 4., y + 11., 8.5, colour, row.x + row.w);
        hits.push((row, Hit::Row(i)));
    }
    // Footer.
    let foot = Rect::new(4., h - 19., w - 8., 15.);
    p.fill(foot, c.background);
    for (i, (label, hit)) in [("ADD", Hit::Add), ("CLR", Hit::Clear)].into_iter().enumerate() {
        let r = Rect::new(6. + i as f32 * 30., foot.y + 1., 27., 12.);
        p.bevel(r, c.panel, c.bright, c.border, false);
        p.text(f, label, r.x + 5., r.y + 9., 7.5, c.foreground, r.x + r.w);
        hits.push((r, hit));
    }
    let total: f64 = q.tracks.iter().map(|t| t.duration).sum();
    let summary = format!("{} / {} ({} songs)", clock(v.state.position), clock(total as f32), q.tracks.len());
    let sw = f.width(&summary, 7.5 * p.scale) / p.scale;
    p.text(f, &summary, w - sw - 8., foot.y + 10., 7.5, green, w - 4.);
}

impl ApplicationHandler<()> for Lite {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let saved: [f64; 4] = self.store.state("lite-window").unwrap_or([0., 0., 380., 460.]);
        let mut attrs = Window::default_attributes()
            .with_title("Rillune")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(saved[2].max(320.), saved[3].max(240.)))
            .with_min_inner_size(LogicalSize::new(300., 200.));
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
                match self.drag {
                    Some(Drag::Volume) => {
                        self.set_volume_from_cursor();
                        self.redraw();
                    }
                    Some(Drag::Seek(_)) => {
                        self.drag = Some(Drag::Seek(self.seek_fraction()));
                        self.redraw();
                    }
                    None => {}
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let hit = self.hits.iter().rev().find(|(r, _)| r.contains(self.cursor.0, self.cursor.1)).map(|(_, h)| *h);
                if let Some(hit) = hit {
                    self.press(hit, event_loop);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if let Some(Drag::Seek(frac)) = self.drag.take() {
                    if self.state.duration > 0. {
                        self.command(Command::Seek(frac * self.state.duration));
                    }
                } else {
                    self.drag = None;
                }
                self.redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / ROW,
                };
                let len = self.state.queue.tracks.len();
                self.scroll = (self.scroll as f32 + lines).round().clamp(0., len.saturating_sub(1) as f32) as usize;
                self.redraw();
            }
            WindowEvent::DroppedFile(path) => {
                self.add_paths(vec![path]);
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let pos = self.state.position;
                match event.logical_key.as_ref() {
                    Key::Named(NamedKey::Space) => self.command(Command::Toggle),
                    Key::Named(NamedKey::ArrowRight) => self.command(Command::Seek(pos + 5.)),
                    Key::Named(NamedKey::ArrowLeft) => self.command(Command::Seek((pos - 5.).max(0.))),
                    Key::Named(NamedKey::ArrowUp) => {
                        self.settings.volume = (self.settings.volume + 0.05).min(1.);
                        self.command(Command::Volume(self.settings.volume));
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        self.settings.volume = (self.settings.volume - 0.05).max(0.);
                        self.command(Command::Volume(self.settings.volume));
                    }
                    Key::Named(NamedKey::Enter) => {
                        if let Some(i) = self.selected {
                            self.command(Command::Select(i));
                        }
                    }
                    Key::Named(NamedKey::Delete) => {
                        if let Some(i) = self.selected {
                            let mut q = self.state.queue.as_ref().clone();
                            if q.remove(i) {
                                self.command(Command::Stop);
                            }
                            self.command(Command::Queue(q));
                            self.selected = None;
                        }
                    }
                    Key::Character(ch) => match ch.to_ascii_lowercase().as_str() {
                        "z" => self.command(Command::Previous),
                        "x" => self.command(Command::Play),
                        "c" => self.command(Command::Toggle),
                        "v" => self.command(Command::Stop),
                        "b" => self.skip(),
                        "l" => self.open_files(),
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
            self.tell_discord();
            self.redraw();
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every control of the classic window gets a place to be pressed at the size it
    /// opens at, and the list gets a row per song that fits.
    #[test]
    fn every_control_can_be_pressed() {
        let (w, h) = (380usize, 460usize);
        let mut buf = vec![0u32; w * h];
        let mut fonts = Fonts::new(FONT);
        let mut hits = Vec::new();
        let mut state = State::default();
        let mut queue = Queue::default();
        queue.tracks = (0..3).map(|i| Track { id: format!("t{i}"), title: format!("Song {i}"), duration: 200., ..Track::default() }).collect();
        queue.current = Some(0);
        state.queue = std::sync::Arc::new(queue);
        let settings = Settings::default();
        let view = View {
            state: &state,
            settings: &settings,
            title: Some("Artist - Song".into()),
            codec: (128, 44100),
            bars: &[0.5; BARS],
            marquee: 0.,
            scroll: 0,
            selected: None,
            drag: None,
            cursor: (0., 0.),
        };
        let mut p = Painter { buf: &mut buf, w, h, scale: 1. };
        draw(&mut p, &mut fonts, &mut hits, w as f32, h as f32, view);
        for wanted in [Hit::Drag, Hit::Close, Hit::Play, Hit::Pause, Hit::Next, Hit::Seek, Hit::Volume, Hit::Full, Hit::Add, Hit::Shuffle] {
            assert!(hits.iter().any(|(_, h)| *h == wanted), "{wanted:?} has nowhere to be pressed");
        }
        assert_eq!(hits.iter().filter(|(_, h)| matches!(h, Hit::Row(_))).count(), 3);
        // Something was drawn: the window is not one flat colour.
        assert!(buf.iter().any(|&c| c != buf[0]));
    }
}
