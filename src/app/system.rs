//! Where the app meets the system integrations in `crate::integrations`: the tray,
//! the global hotkeys, the taskbar buttons, Discord, Last.fm and the sleep timer.
//!
//! Everything here is driven by something happening: the audio owner publishing a
//! change, a press in the tray or the taskbar, a hotkey, a report from the Last.fm
//! thread. Nothing here keeps a timer of its own except the one-shot that ends a
//! sleep timer which ran out while the music was paused.

use super::*;
use crate::integrations::{
    Action, NowPlaying, discord, hotkeys, lastfm, sleep, taskbar, tray, unix_now, window::Native,
};

pub(super) struct System {
    pub native: Native,
    pub tray: Option<tray::Tray>,
    pub taskbar: bool,
    pub hotkeys: Option<hotkeys::Hotkeys>,
    /// Why the hotkeys are not all working, when they are not.
    pub hotkey_note: String,
    pub discord: discord::Discord,
    pub discord_id: Entity<InputState>,
    pub lastfm: lastfm::Lastfm,
    pub lastfm_key: Entity<InputState>,
    pub lastfm_secret: Entity<InputState>,
    pub lastfm_user: Option<String>,
    pub lastfm_note: String,
    pub lastfm_waiting: bool,
    pub server_url: Entity<InputState>,
    pub server_user: Entity<InputState>,
    pub server_password: Entity<InputState>,
    pub server_note: String,
    pub server_busy: bool,
    pub clock: lastfm::Clock,
    pub clock_seen: Option<Instant>,
    pub sleep: sleep::SleepTimer,
    /// The share of the listener's volume the sleep fade has the sound at.
    pub sleep_scale: f32,
    pub sleep_wake: Option<Task<()>>,
    /// What the tray and the taskbar were last told.
    pub playing: bool,
}

impl System {
    pub fn new(
        data: &std::path::Path,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<PlayerApp>,
    ) -> Self {
        let discord_id = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Discord application ID")
                .default_value(settings.discord_app_id.clone())
        });
        let lastfm_key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("API key")
                .default_value(settings.lastfm_key.clone())
        });
        let lastfm_secret = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Shared secret")
                .masked(true)
                .default_value(settings.lastfm_secret.clone())
        });
        Self {
            native: Native::default(),
            tray: None,
            taskbar: false,
            hotkeys: None,
            hotkey_note: String::new(),
            discord: discord::Discord::new(),
            discord_id,
            lastfm: lastfm::Lastfm::start(
                data.to_path_buf(),
                &settings.lastfm_key,
                &settings.lastfm_secret,
            ),
            lastfm_key,
            lastfm_secret,
            lastfm_user: lastfm::saved_session(data).map(|session| session.name),
            lastfm_note: String::new(),
            lastfm_waiting: false,
            server_url: cx.new(|cx| InputState::new(window, cx).placeholder("Address")),
            server_user: cx.new(|cx| InputState::new(window, cx).placeholder("Name")),
            server_password: cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true)),
            server_note: String::new(),
            server_busy: false,
            clock: lastfm::Clock::default(),
            clock_seen: None,
            sleep: sleep::SleepTimer::default(),
            sleep_scale: 1.,
            sleep_wake: None,
            playing: false,
        }
    }
}

impl PlayerApp {
    /// Put the integrations in place once the window exists. Called at the end of
    /// `PlayerApp::new`.
    pub(super) fn start_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A headless check run has no desktop to put icons on.
        let headless = std::env::var_os("RILLUNE_PROBE_FRAME").is_some()
            || std::env::var_os("RILLUNE_NO_SYSTEM").is_some();
        self.system.native = Native::of(window);
        if !headless {
            self.system.tray = tray::Tray::start();
            self.system.taskbar = taskbar::install(self.system.native.0);
            if cfg!(windows) && !self.system.taskbar {
                eprintln!("Rillune: the taskbar buttons could not be added.");
            }
        }
        self.apply_hotkeys();
        self.apply_discord();
        self.check_updates_soon(cx);
        self.watch_folders(cx);

        let fields = [
            (self.system.discord_id.clone(), 0),
            (self.system.lastfm_key.clone(), 1),
            (self.system.lastfm_secret.clone(), 2),
        ];
        for (input, field) in fields {
            self._subscriptions
                .push(cx.subscribe(&input, move |this, input, event, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let value = input.read(cx).value().trim().to_string();
                    match field {
                        0 => {
                            this.settings.discord_app_id = value;
                            this.apply_discord();
                        }
                        1 => {
                            this.settings.lastfm_key = value;
                            this.send_lastfm_account();
                        }
                        _ => {
                            this.settings.lastfm_secret = value;
                            this.send_lastfm_account();
                        }
                    }
                    this.save();
                    cx.notify();
                }));
        }

        // The tray, the hotkeys and the taskbar buttons all speak through one channel.
        let actions = crate::integrations::actions();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(action) = actions.recv().await {
                if this
                    .update_in(cx, |app, window, cx| app.on_action(action, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let reports = self.system.lastfm.reports.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(report) = reports.recv().await {
                if this
                    .update(cx, |app, cx| app.lastfm_report(report, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // Alt+F4 and the taskbar's own Close come here; the title bar's close button
        // calls `close_requested` directly.
        let entity = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            entity
                .update(cx, |app, cx| app.close_requested(window, cx))
                .unwrap_or(true)
        });
    }

    /// The window was asked to close. With "minimize to tray on close" on and a tray
    /// to come back from, it hides instead. Returns whether it may really close.
    pub(super) fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings.keep_in_tray && self.system.tray.is_some() {
            self.system.native.hide(window);
            cx.notify();
            return false;
        }
        self.save();
        true
    }

    fn on_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::ToggleWindow => {
                if self.system.native.shown(window) {
                    self.system.native.hide(window);
                } else {
                    self.system.native.show(window);
                }
            }
            Action::PlayPause => self.key_play_pause(cx),
            Action::Next => self.key_next(cx),
            Action::Previous => self.command(Command::Previous, cx),
            Action::Seek(step) => self.key_seek(step, cx),
            Action::Volume(step) => self.key_volume(step, cx),
            Action::Quit => {
                self.save();
                cx.quit();
            }
        }
        cx.notify();
    }

    /// Called whenever the audio owner publishes a new state.
    pub(super) fn system_update(&mut self, cx: &mut Context<Self>) {
        let playing = self.state.playing;
        if playing != self.system.playing {
            self.system.playing = playing;
            if let Some(tray) = &self.system.tray {
                tray.set_playing(playing);
            }
            if self.system.taskbar {
                taskbar::set_playing(playing);
            }
        }
        let position = f64::from(self.state.position);
        let mut song = self
            .state
            .queue
            .current()
            .map(|track| NowPlaying::from_track(track, position, playing));
        if let Some(song) = &mut song
            && self.state.duration > 0.
        {
            song.duration = f64::from(self.state.duration);
        }
        self.system.discord.update(song.as_ref());
        self.scrobble_step(song.as_ref());
        self.sleep_step(cx);
    }

    // ---- Discord ----

    pub(super) fn apply_discord(&mut self) {
        self.system.discord.configure(discord::Config {
            enabled: self.settings.discord_presence,
            app_id: self.settings.discord_app_id.clone(),
            show_artist: self.settings.discord_show_artist,
        });
    }
    pub(super) fn discord_hint(&self) -> String {
        let id = self.settings.discord_app_id.trim();
        if id.is_empty() {
            "Make an application at discord.com/developers and paste its ID. Empty means off."
                .into()
        } else if !discord::valid_id(id) {
            "That is not an application ID: it is a long number.".into()
        } else if self.system.discord.running() {
            match self.system.discord.status() {
                discord::Status::Connected => "Connected: Discord shows what plays.".into(),
                discord::Status::Refused(reason) => format!(
                    "Discord turned this ID down ({reason}). Check it is the Application ID from discord.com/developers."
                ),
                _ => "Waiting for Discord. It is looked for every 15 seconds while music plays.".into(),
            }
        } else {
            "Saved. Switch Rich Presence on to use it.".into()
        }
    }

    // ---- Last.fm ----

    fn send_lastfm_account(&self) {
        self.system.lastfm.send(lastfm::Job::Account {
            key: self.settings.lastfm_key.clone(),
            secret: self.settings.lastfm_secret.clone(),
        });
    }
    pub(super) fn lastfm_connect(&mut self, cx: &mut Context<Self>) {
        if self.settings.lastfm_key.is_empty() || self.settings.lastfm_secret.is_empty() {
            self.system.lastfm_note =
                "Add the API key and shared secret from last.fm/api/account/create first.".into();
        } else {
            self.send_lastfm_account();
            self.system.lastfm.send(lastfm::Job::Connect);
            self.system.lastfm_waiting = true;
            self.system.lastfm_note = "Asking Last.fm for a sign-in page…".into();
        }
        cx.notify();
    }
    pub(super) fn lastfm_cancel(&mut self, cx: &mut Context<Self>) {
        self.system.lastfm.send(lastfm::Job::Cancel);
        self.system.lastfm_waiting = false;
        cx.notify();
    }
    pub(super) fn lastfm_disconnect(&mut self, cx: &mut Context<Self>) {
        self.system.lastfm.send(lastfm::Job::Disconnect);
        self.system.lastfm_user = None;
        cx.notify();
    }
    fn lastfm_report(&mut self, report: lastfm::Report, cx: &mut Context<Self>) {
        match report {
            lastfm::Report::Approve(link) => {
                cx.open_url(&link);
                self.system.lastfm_waiting = true;
                self.system.lastfm_note =
                    "Allow Rillune on the Last.fm page that just opened. This finishes by itself."
                        .into();
            }
            lastfm::Report::Connected(name) => {
                self.system.lastfm_waiting = false;
                self.system.lastfm_note = format!("Connected as {name}.");
                self.system.lastfm_user = Some(name);
            }
            lastfm::Report::Disconnected => {
                self.system.lastfm_user = None;
                self.system.lastfm_note = "Disconnected. Nothing more is scrobbled.".into();
            }
            lastfm::Report::Note(note) => {
                self.system.lastfm_waiting = false;
                self.system.lastfm_note = note;
            }
        }
        cx.notify();
    }
    pub(super) fn lastfm_hint(&self) -> String {
        match (&self.system.lastfm_user, self.system.lastfm_note.is_empty()) {
            (_, false) => self.system.lastfm_note.clone(),
            (Some(name), true) => format!("Connected as {name}."),
            (None, true) => "Not connected. Your own API account, so nothing is shared with Riff's."
                .into(),
        }
    }
    fn scrobble_step(&mut self, song: Option<&NowPlaying>) {
        let Some(song) = song else {
            self.system.clock_seen = None;
            return;
        };
        if !self.settings.lastfm_scrobble || self.system.lastfm_user.is_none() {
            return;
        }
        let now = Instant::now();
        let unix = unix_now();
        self.system.clock.track(&song.id, unix);
        let elapsed = match (song.playing, self.system.clock_seen) {
            (true, Some(seen)) => now.duration_since(seen).as_secs_f64(),
            _ => 0.,
        };
        self.system.clock_seen = song.playing.then_some(now);
        let due = self
            .system
            .clock
            .advance(elapsed, song.playing, song.position, song.duration, unix);
        let tidy = || lastfm::Song::tidy(&song.title, &song.artist, &song.album, song.duration);
        match due {
            Some(lastfm::Due::NowPlaying) => {
                self.system.lastfm.send(lastfm::Job::NowPlaying(tidy()));
            }
            Some(lastfm::Due::Scrobble(started)) => {
                self.system.lastfm.send(lastfm::Job::Scrobble(tidy(), started));
            }
            None => {}
        }
    }

    // ---- Global hotkeys ----

    pub(super) fn apply_hotkeys(&mut self) {
        if !self.settings.global_shortcuts || hotkeys::wayland() {
            self.system.hotkeys = None;
            self.system.hotkey_note.clear();
            return;
        }
        if self.system.hotkeys.is_some() {
            return;
        }
        match hotkeys::Hotkeys::start() {
            Ok(keys) => {
                self.system.hotkey_note = if keys.taken.is_empty() {
                    String::new()
                } else {
                    format!("Another program already uses {}.", keys.taken.join(", "))
                };
                self.system.hotkeys = Some(keys);
            }
            Err(error) => self.system.hotkey_note = error.to_string(),
        }
    }
    pub(super) fn hotkey_hint(&self) -> String {
        if hotkeys::wayland() {
            return hotkeys::WAYLAND_NOTE.into();
        }
        let keys = hotkeys::KEYS
            .iter()
            .map(|(_, name, _)| *name)
            .collect::<Vec<_>>()
            .join(" · ");
        if self.system.hotkey_note.is_empty() {
            format!("{keys}: play or pause, previous, next, volume up and down, from any app.")
        } else {
            format!("{keys}. {}", self.system.hotkey_note)
        }
    }

    // ---- Tray ----

    pub(super) fn tray_hint(&self) -> String {
        if self.system.tray.is_none() {
            "No tray to hide in on this desktop, so closing the window quits.".into()
        } else if self.system.native.can_hide() {
            "Closing the window leaves Rillune playing in the tray. Quit from the tray menu.".into()
        } else {
            "Closing the window minimises it and leaves Rillune playing. Quit from the tray menu."
                .into()
        }
    }

    // ---- Sleep timer ----

    /// `off`, a number of minutes, `end` for the end of the song, or `plus` for
    /// another five minutes.
    pub(super) fn set_sleep(&mut self, choice: &str, cx: &mut Context<Self>) {
        let now = Instant::now();
        match choice {
            "off" => self.system.sleep.cancel(),
            "end" => {
                let id = self
                    .state
                    .queue
                    .current()
                    .map(|track| track.id.clone())
                    .unwrap_or_default();
                self.system.sleep.end_of_track(&id);
            }
            "plus" => self.system.sleep.add_five(now),
            minutes => self
                .system
                .sleep
                .set_minutes(minutes.parse().unwrap_or(0), now),
        }
        // A new choice starts from the listener's own volume; the next step fades again
        // if it is already inside the last ten seconds.
        self.restore_sleep_volume();
        self.status = if self.system.sleep.is_set() {
            format!("Sleep timer: {}.", self.system.sleep.label(now))
        } else {
            "Sleep timer off.".into()
        };
        self.arm_sleep_wake(cx);
        cx.notify();
    }
    /// The value the settings control marks.
    pub(super) fn sleep_choice(&self) -> String {
        if self.system.sleep.at_end_of_track() {
            "end".into()
        } else {
            self.system
                .sleep
                .minutes()
                .map_or("off".into(), |minutes| minutes.to_string())
        }
    }
    pub(super) fn sleep_label(&self) -> String {
        self.system.sleep.label(Instant::now())
    }
    fn restore_sleep_volume(&mut self) {
        if self.system.sleep_scale < 1. {
            self.system.sleep_scale = 1.;
            let _ = self.engine.send(Command::Volume(self.settings.volume));
        }
    }
    /// Music that is paused publishes nothing, so a countdown that runs out during a
    /// pause would otherwise wait for the next press of play and stop it at once.
    fn arm_sleep_wake(&mut self, cx: &mut Context<Self>) {
        self.system.sleep_wake = self.system.sleep.remaining(Instant::now()).map(|left| {
            cx.spawn(async move |this, cx| {
                gpui::Timer::after(left).await;
                let _ = this.update(cx, |app, cx| {
                    if !app.state.playing && app.system.sleep.remaining(Instant::now()) == Some(Duration::ZERO) {
                        app.system.sleep.cancel();
                        app.restore_sleep_volume();
                        app.status = "Sleep timer ran out while paused.".into();
                        cx.notify();
                    }
                });
            })
        });
    }
    fn sleep_step(&mut self, cx: &mut Context<Self>) {
        if !self.system.sleep.is_set() || !self.state.playing {
            return;
        }
        let (id, duration) = self
            .state
            .queue
            .current()
            .map(|track| {
                let duration = if self.state.duration > 0. {
                    f64::from(self.state.duration)
                } else {
                    track.duration
                };
                (track.id.clone(), duration)
            })
            .unwrap_or_default();
        let step = self.system.sleep.step(
            Instant::now(),
            &id,
            f64::from(self.state.position),
            duration,
        );
        if step.pause {
            self.system.sleep_wake = None;
            let _ = self.engine.send(Command::Pause);
            // The fade left the engine at a fraction of the volume; it goes back for
            // whoever presses play next.
            self.system.sleep_scale = 1.;
            let _ = self.engine.send(Command::Volume(self.settings.volume));
            self.status = "Sleep timer: paused. Good night.".into();
            self.audio_pending = true;
            self.wake(cx);
            return;
        }
        if (step.scale - self.system.sleep_scale).abs() >= 0.01
            || (step.scale == 1. && self.system.sleep_scale != 1.)
        {
            self.system.sleep_scale = step.scale;
            let _ = self
                .engine
                .send(Command::Volume(self.settings.volume * step.scale));
        }
    }
    /// The menu by the volume control.
    pub(super) fn sleep_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        use gpui_component::menu::{DropdownMenu, PopupMenuItem};
        let owner = cx.entity();
        let choice = self.sleep_choice();
        let set = self.system.sleep.is_set();
        let label = self.sleep_label();
        Button::new("sleep-timer")
            .ghost()
            .small()
            .icon(icon("timer"))
            .tooltip(if set {
                format!("Sleep timer: {label}")
            } else {
                "Sleep timer".into()
            })
            .selected(set)
            .dropdown_menu_with_anchor(Corner::BottomRight, move |menu, _, _| {
                let mut menu = menu.label(format!("Sleep timer · {label}"));
                let pick = |menu: gpui_component::menu::PopupMenu, text: String, value: &'static str, checked: bool| {
                    let owner = owner.clone();
                    menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| owner.update(cx, |this, cx| this.set_sleep(value, cx)),
                    ))
                };
                for (minutes, value) in sleep::MINUTES.iter().zip(["15", "30", "45", "60"]) {
                    menu = pick(menu, format!("{minutes} minutes"), value, choice == value);
                }
                menu = pick(menu, "End of track".into(), "end", choice == "end");
                menu = menu.separator();
                menu = pick(menu, "+5 minutes".into(), "plus", false);
                if set {
                    menu = pick(menu, "Turn off".into(), "off", false);
                }
                menu
            })
            .into_any_element()
    }
}
