//! Performance mode's place in the desktop: the tray, the global shortcuts, the
//! taskbar buttons, the media keys, Last.fm and the sleep timer. All of it is the
//! core's, shared with the full player; this only says when.

use crate::{App, AppWindow, Nav, Player, Sleep, frame};
use rillune_core::{
    audio::{Command, State},
    integrations::{Action, NowPlaying, hotkeys, lastfm, media, sleep, taskbar, tray, unix_now},
    model::{Settings, Track, supported},
};
use slint::{ComponentHandle, SharedString};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

pub(crate) struct Desk {
    pub tray: Option<tray::Tray>,
    taskbar: bool,
    hotkeys: Option<hotkeys::Hotkeys>,
    hotkey_note: String,
    media: Option<media::Controls>,
    lastfm: lastfm::Lastfm,
    lastfm_user: Option<String>,
    lastfm_note: String,
    clock: lastfm::Clock,
    clock_seen: Option<Instant>,
    pub sleep: sleep::SleepTimer,
    sleep_scale: f32,
    playing: bool,
}

impl Desk {
    pub fn new(data: &Path, settings: &Settings) -> Self {
        Self {
            tray: None,
            taskbar: false,
            hotkeys: None,
            hotkey_note: String::new(),
            media: None,
            lastfm: lastfm::Lastfm::start(data.to_path_buf(), &settings.lastfm_key, &settings.lastfm_secret),
            lastfm_user: lastfm::saved_session(data).map(|s| s.name),
            lastfm_note: String::new(),
            clock: lastfm::Clock::default(),
            clock_seen: None,
            sleep: sleep::SleepTimer::default(),
            sleep_scale: 1.,
            playing: false,
        }
    }

    /// Who is signed in to Last.fm, what it said last, and why a shortcut does not work.
    pub fn user(&self) -> Option<&str> {
        self.lastfm_user.as_deref()
    }
    pub fn note(&self) -> &str {
        &self.lastfm_note
    }
    pub fn hotkey_note(&self) -> &str {
        &self.hotkey_note
    }
    /// How much of the listener's volume the sleep fade leaves.
    pub fn scale(&self) -> f32 {
        self.sleep_scale
    }
}

fn hwnd(ui: &AppWindow) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    match handle.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Once the window exists. `RILLUNE_NO_SYSTEM` leaves the desktop alone, for tests.
pub(crate) fn start(ui: &AppWindow, app: &mut App) {
    if std::env::var_os("RILLUNE_NO_SYSTEM").is_none() {
        let hwnd = hwnd(ui);
        app.desk.tray = tray::Tray::start();
        app.desk.taskbar = taskbar::install(hwnd);
        app.desk.media = media::Controls::new(hwnd, crate::decks::media_keys(app.engine.command_sender())).ok();
        apply_hotkeys(app);
    }
}

pub(crate) fn apply_hotkeys(app: &mut App) {
    if !app.settings.global_shortcuts || hotkeys::wayland() {
        app.desk.hotkeys = None;
        app.desk.hotkey_note.clear();
    } else if app.desk.hotkeys.is_none() {
        match hotkeys::Hotkeys::start() {
            Ok(keys) => {
                app.desk.hotkey_note = if keys.taken.is_empty() {
                    String::new()
                } else {
                    format!("Another program already uses {}.", keys.taken.join(", "))
                };
                app.desk.hotkeys = Some(keys);
            }
            Err(e) => app.desk.hotkey_note = e.to_string(),
        }
    }
}

/// The Connect or Disconnect button.
pub(crate) fn lastfm_press(app: &mut App) {
    if app.desk.lastfm_user.take().is_some() {
        app.desk.lastfm.send(lastfm::Job::Disconnect);
        app.desk.lastfm_note = "Disconnected. Nothing more is scrobbled.".into();
    } else if app.settings.lastfm_key.is_empty() || app.settings.lastfm_secret.is_empty() {
        app.desk.lastfm_note = "Add the API key and shared secret first.".into();
    } else {
        account(app);
        app.desk.lastfm.send(lastfm::Job::Connect);
        app.desk.lastfm_note = "Asking Last.fm for a sign-in page…".into();
    }
}

pub(crate) fn account(app: &App) {
    app.desk.lastfm.send(lastfm::Job::Account {
        key: app.settings.lastfm_key.clone(),
        secret: app.settings.lastfm_secret.clone(),
    });
}

/// With every tick: what plays goes to the tray, the taskbar, the media card and
/// Last.fm, and the sleep timer moves on.
pub(crate) fn step(ui: &AppWindow, app: &mut App, st: &State, song: Option<&NowPlaying>) {
    if app.desk.playing != st.playing {
        app.desk.playing = st.playing;
        if let Some(tray) = &app.desk.tray {
            tray.set_playing(st.playing);
        }
        if app.desk.taskbar {
            taskbar::set_playing(st.playing);
        }
    }
    if let Some(media) = &mut app.desk.media {
        media.volume(app.settings.volume);
        media.update(st);
    }
    let mut told = false;
    while let Ok(report) = app.desk.lastfm.reports.try_recv() {
        told = true;
        app.desk.lastfm_note = match report {
            lastfm::Report::Approve(link) => {
                crate::outside::open(&link);
                "Allow Rillune on the Last.fm page that just opened. This finishes by itself.".into()
            }
            lastfm::Report::Connected(name) => {
                let note = format!("Connected as {name}.");
                app.desk.lastfm_user = Some(name);
                note
            }
            lastfm::Report::Disconnected => {
                app.desk.lastfm_user = None;
                "Disconnected. Nothing more is scrobbled.".into()
            }
            lastfm::Report::Note(text) => text,
        };
    }
    if told {
        crate::prefs::fill(ui, app);
    }
    scrobble(app, song);
    sleep_step(ui, app, st);
}

fn scrobble(app: &mut App, song: Option<&NowPlaying>) {
    let Some(song) = song else {
        app.desk.clock_seen = None;
        return;
    };
    if !app.settings.lastfm_scrobble || app.desk.lastfm_user.is_none() {
        return;
    }
    let now = Instant::now();
    let unix = unix_now();
    let desk = &mut app.desk;
    desk.clock.track(&song.id, unix);
    let elapsed = match (song.playing, desk.clock_seen) {
        (true, Some(seen)) => now.duration_since(seen).as_secs_f64(),
        _ => 0.,
    };
    desk.clock_seen = song.playing.then_some(now);
    let tidy = || lastfm::Song::tidy(&song.title, &song.artist, &song.album, song.duration);
    match desk.clock.advance(elapsed, song.playing, song.position, song.duration, unix) {
        Some(lastfm::Due::NowPlaying) => desk.lastfm.send(lastfm::Job::NowPlaying(tidy())),
        Some(lastfm::Due::Scrobble(started)) => desk.lastfm.send(lastfm::Job::Scrobble(tidy(), started)),
        None => {}
    }
}

/// Set the sleep timer from its menu: minutes, "end", "plus" or "off".
pub(crate) fn set_sleep(ui: &AppWindow, app: &mut App, choice: &str) {
    let now = Instant::now();
    match choice {
        "end" => {
            let id = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
            app.desk.sleep.end_of_track(&id);
        }
        "queue" => app.desk.sleep.end_of_queue(),
        "plus" => app.desk.sleep.add_five(now),
        "minus" => {
            let m = app.desk.sleep.remaining(now).map_or(0, |d| (d.as_secs() / 60) as u32);
            app.desk.sleep.set_minutes(m.saturating_sub(5).max(5), now);
        }
        minutes => match minutes.parse() {
            Ok(m) => app.desk.sleep.set_minutes(m, now),
            Err(_) => app.desk.sleep.cancel(),
        },
    }
    if !app.desk.sleep.is_set() {
        app.desk.sleep_scale = 1.;
        let _ = app.engine.send(Command::Volume(app.settings.volume));
    }
    show_sleep(ui, app);
}

/// The timer in the bar and on its card.
pub(crate) fn show_sleep(ui: &AppWindow, app: &App) {
    let g = ui.global::<Sleep>();
    let (sleep, now) = (&app.desk.sleep, Instant::now());
    let st = app.engine.state();
    let left = sleep.remaining(now).map(|d| d.as_secs_f32());
    let clock = |s: f32| {
        let s = s.max(0.) as u64;
        if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
    };
    let song_left = ((st.duration - st.position) / app.settings.speed.max(0.1)).max(0.);
    let choice = match () {
        _ if sleep.at_end_of_track() => "end".to_owned(),
        _ if sleep.at_end_of_queue() => "queue".to_owned(),
        _ => sleep.minutes().map(|m| m.to_string()).unwrap_or_default(),
    };
    let (share, big, small, label) = match left {
        Some(s) => {
            let whole = sleep.minutes().map_or(1., |m| m as f32 * 60.);
            let stops = chrono::Local::now() + chrono::Duration::seconds(s as i64);
            let small = if st.playing { format!("stops at {}", stops.format("%H:%M")) } else { "music is paused".into() };
            ((s / whole).clamp(0., 1.), clock(s), small, ((s / 60.).ceil() as u32).to_string())
        }
        None if sleep.at_end_of_track() => ((song_left / st.duration.max(1.)).clamp(0., 1.), clock(song_left), "to the end of this song".into(), "end".into()),
        None if sleep.at_end_of_queue() => (1., "\u{221E}".into(), "until the queue has played".into(), "\u{221E}".into()),
        None => (0., "Off".into(), "Choose when to stop".into(), "Off".to_owned()),
    };
    g.set_on(sleep.is_set());
    g.set_choice(SharedString::from(choice));
    g.set_label(SharedString::from(label));
    g.set_fade(app.settings.sleep_fade as f32);
    if g.get_shown() {
        if g.get_big() != big.as_str() {
            let t = ui.global::<crate::Theme>();
            g.set_ring(crate::draw::ring(share, t.get_accent(), t.get_highest()));
        }
        g.set_big(SharedString::from(big));
        g.set_small(SharedString::from(small));
    }
}
fn sleep_step(ui: &AppWindow, app: &mut App, st: &State) {
    if !app.desk.sleep.is_set() {
        return;
    }
    if !st.playing {
        // Time ran out while the music was paused: there is nothing left to stop.
        if app.desk.sleep.remaining(Instant::now()).is_some_and(|left| left.is_zero()) {
            if crate::decks::sleep(app) {
                ui.global::<Nav>().invoke_say("Sleep timer: paused. Good night.".into());
            }
            app.desk.sleep.cancel();
            show_sleep(ui, app);
        }
        return;
    }
    let (id, length) = st.queue.current().map(|t| (t.id.clone(), t.duration)).unwrap_or_default();
    let length = if st.duration > 0. { f64::from(st.duration) } else { length };
    let last = st.queue.current.is_none_or(|i| i + 1 >= st.queue.tracks.len());
    app.desk.sleep.is_last(last);
    let fade = app.settings.sleep_fade;
    app.desk.sleep.set_fade(fade);
    let step = app.desk.sleep.step(Instant::now(), &id, f64::from(st.position), length);
    if step.pause {
        let _ = app.engine.send(Command::Pause);
        // The fade left the volume low; it goes back for whoever presses play next.
        app.desk.sleep_scale = 1.;
        let _ = app.engine.send(Command::Volume(app.settings.volume));
        ui.global::<Nav>().invoke_say("Sleep timer: paused. Good night.".into());
    } else if (step.scale - app.desk.sleep_scale).abs() >= 0.01 || (step.scale == 1. && app.desk.sleep_scale != 1.) {
        app.desk.sleep_scale = step.scale;
        let _ = app.engine.send(Command::Volume(app.settings.volume * step.scale));
    }
    show_sleep(ui, app);
}

/// Songs that a file manager gave the program are played.
fn open(ui: &AppWindow, app: &mut App, files: Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    let tracks: Vec<Track> = files.iter().filter(|p| p.is_file() && supported(p)).filter_map(|p| Track::local(p).ok()).take(5000).collect();
    let left = files.len() - tracks.len();
    if !tracks.is_empty() {
        crate::home::start(app, "", "", tracks, 0);
    }
    if left > 0 {
        ui.global::<Nav>().invoke_say(SharedString::from(match left {
            1 => "One file could not be opened.".to_owned(),
            n => format!("{n} files could not be opened."),
        }));
    }
}

/// A press in the tray, on the taskbar or of a global shortcut.
pub(crate) fn act(ui: &AppWindow, app: &std::rc::Rc<std::cell::RefCell<App>>, action: Action) {
    match action {
        Action::ToggleWindow => {
            let window = ui.window();
            if window.is_visible() && !window.is_minimized() {
                let _ = ui.hide();
            } else {
                let _ = ui.show();
                window.set_minimized(false);
            }
        }
        Action::Show => {
            frame::forward(ui);
            open(ui, &mut app.borrow_mut(), rillune_core::integrations::front::take());
        }
        Action::PlayPause => ui.global::<Player>().invoke_toggle(),
        Action::Next => ui.global::<Player>().invoke_next(),
        Action::Previous => ui.global::<Player>().invoke_previous(),
        Action::Seek(step) => {
            let app = app.borrow();
            let st = app.engine.state();
            let _ = app.engine.send(Command::Seek((st.position + step).clamp(0., st.duration.max(0.))));
        }
        Action::Volume(step) => {
            let volume = (app.borrow().settings.volume + step).clamp(0., 1.);
            ui.global::<Player>().invoke_set_volume(volume);
        }
        Action::Quit => {
            let _ = slint::quit_event_loop();
        }
    }
}
