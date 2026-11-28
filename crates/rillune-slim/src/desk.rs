//! Performance mode's place in the desktop: the tray, the global shortcuts, the
//! taskbar buttons, the media keys, Last.fm and the sleep timer. All of it is the
//! core's, shared with the full player; this only says when.

use crate::{App, AppWindow, Nav, Player, Prefs, Sound};
use rillune_core::{
    audio::{Command, State},
    integrations::{Action, NowPlaying, hotkeys, lastfm, media, sleep, taskbar, tray, unix_now},
    model::Settings,
};
use slint::{ComponentHandle, SharedString};
use std::{path::Path, time::Instant};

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
        app.desk.media = media::Controls::new(hwnd, app.engine.command_sender()).ok();
        apply_hotkeys(app);
    }
    note(ui, app);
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

/// What the settings page says under the switches.
pub(crate) fn note(ui: &AppWindow, app: &App) {
    let prefs = ui.global::<Prefs>();
    prefs.set_global_shortcuts(app.settings.global_shortcuts && !hotkeys::wayland());
    prefs.set_shortcuts_note(SharedString::from(if hotkeys::wayland() {
        hotkeys::WAYLAND_NOTE.to_owned()
    } else if app.desk.hotkey_note.is_empty() {
        "Ctrl+Shift with Space and the arrows: play or pause, previous, next and volume, from any app.".into()
    } else {
        app.desk.hotkey_note.clone()
    }));
    prefs.set_keep_in_tray(app.settings.keep_in_tray);
    prefs.set_lastfm_key(SharedString::from(&app.settings.lastfm_key));
    prefs.set_lastfm_secret(SharedString::from(&app.settings.lastfm_secret));
    prefs.set_lastfm_scrobble(app.settings.lastfm_scrobble);
    prefs.set_lastfm_connected(app.desk.lastfm_user.is_some());
    prefs.set_lastfm_note(SharedString::from(match &app.desk.lastfm_user {
        _ if !app.desk.lastfm_note.is_empty() => app.desk.lastfm_note.clone(),
        Some(name) => format!("Connected as {name}."),
        None => "Not connected. Your own API account, from last.fm/api/account/create.".into(),
    }));
}

/// The Connect or Disconnect button.
pub(crate) fn lastfm_press(ui: &AppWindow, app: &mut App) {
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
    note(ui, app);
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
        media.update(st);
    }
    let mut told = false;
    while let Ok(report) = app.desk.lastfm.reports.try_recv() {
        told = true;
        app.desk.lastfm_note = match report {
            lastfm::Report::Approve(link) => {
                let _ = open::that_detached(&link);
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
        note(ui, app);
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
        "plus" => app.desk.sleep.add_five(now),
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

fn show_sleep(ui: &AppWindow, app: &App) {
    let sound = ui.global::<Sound>();
    let sleep = &app.desk.sleep;
    sound.set_sleep_on(sleep.is_set());
    sound.set_sleep_label(SharedString::from(if sleep.is_set() {
        sleep.label(Instant::now())
    } else {
        "Off".into()
    }));
    sound.set_sleep_choice(SharedString::from(if sleep.at_end_of_track() {
        "end".into()
    } else {
        sleep.minutes().map(|m| m.to_string()).unwrap_or_default()
    }));
}

fn sleep_step(ui: &AppWindow, app: &mut App, st: &State) {
    if !app.desk.sleep.is_set() {
        return;
    }
    if !st.playing {
        // Time ran out while the music was paused: there is nothing left to stop.
        if app.desk.sleep.remaining(Instant::now()).is_some_and(|left| left.is_zero()) {
            app.desk.sleep.cancel();
            show_sleep(ui, app);
        }
        return;
    }
    let (id, length) = st.queue.current().map(|t| (t.id.clone(), t.duration)).unwrap_or_default();
    let length = if st.duration > 0. { f64::from(st.duration) } else { length };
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
