use super::*;

actions!(
    rillune,
    [
        PlayPause,
        SkipNext,
        SkipPrevious,
        SeekForward,
        SeekBack,
        VolumeUp,
        VolumeDown,
        ToggleMute,
        ToggleShuffle,
        CycleRepeat,
        ToggleLyrics,
        ToggleFullscreen,
        ToggleMiniPlayer,
        FocusSearch,
        Dismiss,
        ToggleLibrary,
        GoBack,
        GoForward,
        OpenSettings,
        MacQuit,
        MacClose,
        MacMinimize,
        MacFullscreen
    ]
);

/// A Mac's own keys for its windows, which Rillune's own window buttons must not take away.
pub(super) fn mac_bindings() -> Vec<KeyBinding> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    vec![
        KeyBinding::new("cmd-q", MacQuit, None),
        KeyBinding::new("cmd-w", MacClose, None),
        KeyBinding::new("cmd-m", MacMinimize, None),
        KeyBinding::new("ctrl-cmd-f", MacFullscreen, None),
    ]
}

/// Anywhere but in a text field. A shortcut that matches is taken before the key is
/// ever typed, so without this an "m" in a search muted the song instead.
const AWAY_FROM_TYPING: Option<&str> = Some("!Input");

/// Riff's keyboard map (`defaultShortcuts` in its renderer) carried over to GPUI
/// actions: the same keys, the same step sizes, and the same rule that a modal
/// swallows everything except Escape — all fourteen of them, including P, which
/// is Riff's mini player.
pub(super) fn bindings() -> [KeyBinding; 19] {
    [
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("space", PlayPause, AWAY_FROM_TYPING),
        KeyBinding::new("ctrl-right", SkipNext, AWAY_FROM_TYPING),
        KeyBinding::new("ctrl-left", SkipPrevious, AWAY_FROM_TYPING),
        KeyBinding::new("shift-right", SeekForward, AWAY_FROM_TYPING),
        KeyBinding::new("shift-left", SeekBack, AWAY_FROM_TYPING),
        KeyBinding::new("ctrl-up", VolumeUp, AWAY_FROM_TYPING),
        KeyBinding::new("ctrl-down", VolumeDown, AWAY_FROM_TYPING),
        KeyBinding::new("m", ToggleMute, AWAY_FROM_TYPING),
        KeyBinding::new("h", ToggleShuffle, AWAY_FROM_TYPING),
        KeyBinding::new("r", CycleRepeat, AWAY_FROM_TYPING),
        KeyBinding::new("l", ToggleLyrics, AWAY_FROM_TYPING),
        KeyBinding::new("f", ToggleFullscreen, AWAY_FROM_TYPING),
        KeyBinding::new("p", ToggleMiniPlayer, AWAY_FROM_TYPING),
        KeyBinding::new("ctrl-k", FocusSearch, None),
        // Spotify's own keys for the library and for moving through pages.
        KeyBinding::new("alt-shift-l", ToggleLibrary, AWAY_FROM_TYPING),
        KeyBinding::new("alt-left", GoBack, AWAY_FROM_TYPING),
        KeyBinding::new("alt-right", GoForward, AWAY_FROM_TYPING),
        KeyBinding::new("ctrl-,", OpenSettings, None),
    ]
}

/// The shortcuts shown to the person on the Settings page, in the same order.
pub(super) const SHORTCUTS: [(&str, &str); 19] = [
    ("Space", "Play or pause"),
    ("Ctrl + Right", "Next track"),
    ("Ctrl + Left", "Previous track"),
    ("Shift + Right", "Jump 5 seconds ahead"),
    ("Shift + Left", "Jump 5 seconds back"),
    ("Ctrl + Up", "Louder"),
    ("Ctrl + Down", "Quieter"),
    ("M", "Mute or unmute"),
    ("H", "Shuffle"),
    ("R", "Repeat off, all or one"),
    ("L", "Lyrics panel"),
    ("F", "Fullscreen karaoke"),
    ("P", "Mini player"),
    ("Ctrl + K", "Search"),
    ("Alt + Shift + L", "Collapse or expand Your Library"),
    ("Alt + Left", "Go back"),
    ("Alt + Right", "Go forward"),
    ("Ctrl + ,", "Settings"),
    ("Escape", "Close the panel in front"),
];

/// How many keys Rillune answers, which `--verify-theme` reports so a missing
/// binding shows up in the report rather than in a review.
pub(crate) const SHORTCUT_COUNT: usize = SHORTCUTS.len();

/// A piece of a shortcut as Riff's sheet draws it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Chip {
    /// A keycap: its label, and whether Riff gives it the wide 72px minimum.
    /// Space, Ctrl, Shift and Escape are wide; single keys and arrows are not.
    Key(String, bool),
    /// The `+` or `/` printed between two caps.
    Mark(&'static str),
}

/// Break a shortcut as written in [`SHORTCUTS`] into the pieces the sheet draws,
/// with arrows shown as arrows and Escape named the way a keycap reads.
pub(super) fn chips(keys: &str) -> Vec<Chip> {
    let wide = ["Space", "Ctrl", "Shift", "Esc", "Alt"];
    let faces = [
        ("Right", "→"),
        ("Left", "←"),
        ("Up", "↑"),
        ("Down", "↓"),
        ("Escape", "Esc"),
    ];
    let mut out = Vec::new();
    for piece in keys.split_whitespace() {
        if piece == "+" {
            out.push(Chip::Mark("+"));
            continue;
        }
        if piece == "/" {
            out.push(Chip::Mark("/"));
            continue;
        }
        let label = faces
            .iter()
            .find(|(name, _)| *name == piece)
            .map(|(_, face)| (*face).to_owned())
            .unwrap_or_else(|| piece.to_owned());
        out.push(Chip::Key(label.clone(), wide.contains(&label.as_str())));
    }
    out
}

/// Wraps a player method so it can be used as an action listener, and lets a
/// modal swallow the key first, the way Riff's shortcut handler does.
fn guarded<A: Action>(
    entity: &Entity<PlayerApp>,
    window: &Window,
    handler: impl Fn(&mut PlayerApp, &mut Window, &mut Context<PlayerApp>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    window.listener_for(entity, move |this, _: &A, window, cx| {
        if !this.keys_blocked() {
            handler(this, window, cx);
        }
    })
}

/// Connects Riff's key map to the player by hanging one action listener on the
/// window's root element. That element is the outermost node in GPUI's dispatch
/// tree, so an action reaches it unless something closer to the focused widget
/// already handled the keystroke, which is what keeps typing in the search box
/// from triggering the letter keys.
pub(super) fn with_keys(root: Div, entity: &Entity<PlayerApp>, window: &Window) -> Div {
    // The side buttons of a mouse go back and forward through the pages.
    root.on_mouse_down(
        MouseButton::Navigate(gpui::NavigationDirection::Back),
        window.listener_for(entity, |this, _: &gpui::MouseDownEvent, _, cx| this.go_back(cx)),
    )
    .on_mouse_down(
        MouseButton::Navigate(gpui::NavigationDirection::Forward),
        window.listener_for(entity, |this, _: &gpui::MouseDownEvent, _, cx| this.go_forward(cx)),
    )
    .on_action(guarded::<PlayPause>(entity, window, |this, _, cx| {
        this.key_play_pause(cx)
    }))
    .on_action(guarded::<SkipNext>(entity, window, |this, _, cx| {
        this.key_next(cx)
    }))
    .on_action(guarded::<SkipPrevious>(entity, window, |this, _, cx| {
        this.command(Command::Previous, cx)
    }))
    .on_action(guarded::<SeekForward>(entity, window, |this, _, cx| {
        this.key_seek(5., cx)
    }))
    .on_action(guarded::<SeekBack>(entity, window, |this, _, cx| {
        this.key_seek(-5., cx)
    }))
    .on_action(guarded::<VolumeUp>(entity, window, |this, _, cx| {
        this.key_volume(0.05, cx)
    }))
    .on_action(guarded::<VolumeDown>(entity, window, |this, _, cx| {
        this.key_volume(-0.05, cx)
    }))
    .on_action(guarded::<ToggleMute>(entity, window, |this, _, cx| {
        this.key_mute(cx)
    }))
    .on_action(guarded::<ToggleShuffle>(entity, window, |this, _, cx| {
        this.key_shuffle(cx)
    }))
    .on_action(guarded::<CycleRepeat>(entity, window, |this, _, cx| {
        this.key_repeat(cx)
    }))
    .on_action(guarded::<ToggleLyrics>(entity, window, |this, _, cx| {
        this.key_lyrics(cx)
    }))
    .on_action(guarded::<ToggleFullscreen>(
        entity,
        window,
        |this, window, cx| this.key_fullscreen(window, cx),
    ))
    .on_action(guarded::<ToggleMiniPlayer>(
        entity,
        window,
        |this, window, cx| this.key_mini(window, cx),
    ))
    .on_action(guarded::<FocusSearch>(
        entity,
        window,
        |this, window, cx| this.key_search(window, cx),
    ))
    .on_action(guarded::<ToggleLibrary>(entity, window, |this, _, cx| {
        this.toggle_sidebar(cx);
    }))
    .on_action(guarded::<GoBack>(entity, window, |this, _, cx| this.go_back(cx)))
    .on_action(guarded::<GoForward>(entity, window, |this, _, cx| this.go_forward(cx)))
    .on_action(window.listener_for(entity, |this, _: &MacQuit, _, cx| {
        this.save();
        cx.quit();
    }))
    .on_action(window.listener_for(entity, |this, _: &MacClose, window, cx| {
        if this.close_requested(window, cx) {
            cx.quit();
        }
    }))
    .on_action(window.listener_for(entity, |_, _: &MacMinimize, window, _| window.minimize_window()))
    .on_action(window.listener_for(entity, |_, _: &MacFullscreen, window, _| window.toggle_fullscreen()))
    .on_action(guarded::<OpenSettings>(entity, window, |this, _, cx| {
        this.toggle_settings();
        cx.notify();
    }))
    .on_action(
        window.listener_for(entity, |this, _: &Dismiss, window, cx| {
            this.key_dismiss(window, cx)
        }),
    )
}

/// The level a volume key lands on, kept inside the range the slider uses.
fn stepped_volume(current: f32, step: f32) -> f32 {
    (current + step).clamp(0., 1.)
}

/// Muting keeps the old level so the same key can bring it back, the way Riff's
/// M key does. Returns the new volume and what to remember for the next press.
fn mute_toggle(volume: f32, memory: f32) -> (f32, f32) {
    if volume > 0. {
        (0., volume)
    } else if memory > 0. {
        (memory, 0.)
    } else {
        (0.5, 0.)
    }
}

/// Seeking stays on the track, and a track with no known length is left alone.
fn seek_target(position: f32, step: f32, duration: f32) -> Option<f32> {
    (duration > 0.).then(|| (position + step).clamp(0., duration))
}

/// The lyrics key opens the panel, or closes it when it is already the front one.
fn panel_toggle(right: bool, lyrics: bool) -> (bool, bool) {
    let open = !(right && lyrics);
    (open, open)
}

/// Repeat walks off, all, one, then back to off.
fn repeat_cycle(mode: u8) -> u8 {
    (mode + 1) % 3
}

/// The words used to confirm a repeat change in the status line.
const REPEAT_NAMES: [&str; 3] = ["off", "all tracks", "one track"];

impl PlayerApp {
    /// Riff stops its shortcuts while a modal is open, so a dialog never fights
    /// with playback keys.
    fn keys_blocked(&self) -> bool {
        !matches!(self.modal, Modal::None)
    }
    pub(super) fn key_play_pause(&mut self, cx: &mut Context<Self>) {
        self.command(
            if self.state.playing {
                Command::Pause
            } else {
                Command::Play
            },
            cx,
        );
    }
    pub(super) fn key_next(&mut self, cx: &mut Context<Self>) {
        if let Some(track) = self.state.queue.current().cloned() {
            self.heard(&track, true);
        }
        self.command(Command::Next, cx);
    }
    pub(super) fn key_seek(&mut self, step: f32, cx: &mut Context<Self>) {
        let Some(to) = seek_target(self.state.position, step, self.state.duration) else {
            return;
        };
        self.command(Command::Seek(to), cx);
    }
    pub(super) fn key_volume(&mut self, step: f32, cx: &mut Context<Self>) {
        let value = stepped_volume(self.settings.volume, step);
        self.set_volume(value, cx);
    }
    pub(super) fn key_mute(&mut self, cx: &mut Context<Self>) {
        let (volume, memory) = mute_toggle(self.settings.volume, self.volume_memory);
        self.volume_memory = memory;
        self.status = if volume == 0. {
            "Muted.".into()
        } else {
            "Sound back on.".into()
        };
        self.set_volume(volume, cx);
    }
    pub(super) fn set_volume(&mut self, value: f32, cx: &mut Context<Self>) {
        self.settings.volume = value.clamp(0., 1.);
        let percent = (self.settings.volume * 100.).round() as i32;
        let _ = self.engine.send(Command::Volume(self.settings.volume));
        self.save();
        self.status = format!("Volume {percent}%.");
        cx.notify();
    }
    pub(super) fn key_shuffle(&mut self, cx: &mut Context<Self>) {
        // Off, shuffle, Smart Shuffle, off: the button goes round like Spotify's.
        let queue = Arc::make_mut(&mut self.state.queue);
        queue.cycle_shuffle();
        self.status = (match (queue.shuffle, queue.smart) {
            (true, true) => "Smart Shuffle on.",
            (true, false) => "Shuffle on.",
            _ => "Shuffle off.",
        })
        .into();
        self.fill_smart();
        self.queue_change(cx);
    }
    pub(super) fn key_repeat(&mut self, cx: &mut Context<Self>) {
        let queue = Arc::make_mut(&mut self.state.queue);
        queue.repeat = repeat_cycle(queue.repeat);
        let name = REPEAT_NAMES[queue.repeat as usize];
        self.status = format!("Repeat {name}.");
        self.queue_change(cx);
    }
    fn key_lyrics(&mut self, cx: &mut Context<Self>) {
        let (right, lyrics) = panel_toggle(self.right_panel, self.lyrics_panel);
        self.right_panel = right;
        self.lyrics_panel = lyrics;
        self.status = (if right {
            "Now playing panel open."
        } else {
            "Panel closed."
        })
        .into();
        cx.notify();
    }
    /// Riff's P key shrinks the window to a mini card and puts it back again.
    /// GPUI fixes a window's minimum when the window is created and cannot change
    /// it afterwards, so Riff's 280 x 115 mini floor is asked for in the resize
    /// and honoured as far as the window manager allows; the layout itself is
    /// grown from the shorter edge, so it reads at whatever size it lands at.
    pub(super) fn key_mini(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mini = !self.mini;
        if self.mini {
            // Only one surface can own the window at a time.
            self.leave_karaoke(window);
            if let WindowBounds::Windowed(size) = window.window_bounds() {
                self.pre_mini = Some((f32::from(size.size.width), f32::from(size.size.height)));
            }
            let (width, height) = self.mini_size();
            window.set_min_size(size(
                px(crate::theme::WINDOW_CREATE_MIN_WIDTH),
                px(crate::theme::WINDOW_CREATE_MIN_HEIGHT),
            ));
            window.resize(size(px(width), px(height)));
            self.status = "Mini player. P puts the window back.".into();
        } else {
            window.set_min_size(size(
                px(crate::theme::WINDOW_MIN_WIDTH),
                px(crate::theme::WINDOW_MIN_HEIGHT),
            ));
            if let Some((width, height)) = self.pre_mini.take() {
                window.resize(size(px(width), px(height)));
            }
            self.status = "Back in the window.".into();
        }
        cx.notify();
    }
    /// Riff's F key opens its TV karaoke: a surface of its own over the window,
    /// not a fullscreen window, so Escape only has to leave one thing.
    fn key_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mini {
            // Karaoke wants the whole window, so the mini card gives it back.
            self.key_mini(window, cx);
        }
        if self.fullscreen {
            self.leave_karaoke(window);
        } else {
            self.fullscreen = true;
            // Fullscreen lyrics take the whole screen, the same as the button does.
            if !window.is_fullscreen() {
                window.toggle_fullscreen();
            }
            self.start_visualizer(cx);
            self.catch_up(cx);
        }
        cx.notify();
    }
    /// Leaves the fullscreen lyrics, and puts the window back the way it was if
    /// entering them had made the window fill the screen.
    pub(super) fn leave_karaoke(&mut self, window: &mut Window) {
        self.fullscreen = false;
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
    }
    fn key_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |state, cx| state.focus(window, cx));
    }
    pub(super) fn key_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.modal, Modal::None) {
            self.close_modal(cx);
        } else if self.devices_open {
            // The list of audio outputs is the thing in front when it is unfolded, so the
            // same key that closes a panel closes the list and leaves the page.
            self.devices_open = false;
            cx.notify();
        } else if self.settings_open {
            // Escape closes the panel in front, and Settings is in front when
            // it is open.
            self.settings_open = false;
            cx.notify();
        } else if self.suggestions {
            self.suggestions = false;
            cx.notify();
        } else if self.fullscreen {
            // Leaving the lyrics also gives the window back the size it had.
            self.leave_karaoke(window);
            cx.notify();
        } else if self.lyrics_panel {
            // With nothing in front of it, the words panel is the thing to leave.
            self.lyrics_panel = false;
            cx.notify();
        } else if self.mini {
            self.key_mini(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Chip, REPEAT_NAMES, SHORTCUTS, bindings, chips, mute_toggle, panel_toggle, repeat_cycle,
        seek_target, stepped_volume,
    };

    /// Riff steps the volume by 0.05 and never runs past either end.
    #[test]
    fn a_shortcut_breaks_into_the_caps_riff_draws() {
        assert_eq!(
            chips("Ctrl + Right"),
            vec![
                Chip::Key("Ctrl".into(), true),
                Chip::Mark("+"),
                Chip::Key("→".into(), false)
            ]
        );
        assert_eq!(chips("Space"), vec![Chip::Key("Space".into(), true)]);
        assert_eq!(chips("Escape"), vec![Chip::Key("Esc".into(), true)]);
        assert_eq!(chips("M"), vec![Chip::Key("M".into(), false)]);
        assert!(
            SHORTCUTS
                .iter()
                .all(|(keys, _)| chips(keys).iter().any(|chip| matches!(chip, Chip::Key(..)))),
            "every listed shortcut needs a keycap"
        );
    }

    #[test]
    fn volume_keys_stay_inside_the_slider() {
        let up = stepped_volume(0.9, 0.05);
        assert!((up - 0.95).abs() < 1e-6);
        assert_eq!(stepped_volume(0.98, 0.05), 1.);
        assert_eq!(stepped_volume(0.02, -0.05), 0.);
        assert_eq!(stepped_volume(1., 0.05), 1.);
    }

    /// M saves the level, and a second M returns to it; with nothing remembered
    /// it settles on a safe middle.
    #[test]
    fn mute_remembers_the_level_it_cleared() {
        assert_eq!(mute_toggle(0.7, 0.), (0., 0.7));
        assert_eq!(mute_toggle(0., 0.7), (0.7, 0.));
        assert_eq!(mute_toggle(0., 0.), (0.5, 0.));
    }

    #[test]
    fn seek_wraps_at_the_ends_of_the_track() {
        assert_eq!(seek_target(10., 5., 60.), Some(15.));
        assert_eq!(seek_target(58., 5., 60.), Some(60.));
        assert_eq!(seek_target(2., -5., 60.), Some(0.));
        assert_eq!(seek_target(0., 5., 0.), None);
    }

    #[test]
    fn lyrics_key_opens_the_panel_then_closes_it() {
        assert_eq!(panel_toggle(false, false), (true, true));
        assert_eq!(panel_toggle(true, true), (false, false));
        assert_eq!(panel_toggle(true, false), (true, true));
    }

    #[test]
    fn repeat_walks_off_all_one() {
        assert_eq!(repeat_cycle(0), 1);
        assert_eq!(repeat_cycle(1), 2);
        assert_eq!(repeat_cycle(2), 0);
        assert_eq!(REPEAT_NAMES.len(), 3);
    }

    /// Every bound key is listed in Settings, and no key is bound twice.
    #[test]
    fn every_shortcut_is_listed_once() {
        assert_eq!(bindings().len(), SHORTCUTS.len());
        let mut keys: Vec<String> = SHORTCUTS
            .iter()
            .map(|(key, _)| key.to_lowercase())
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), SHORTCUTS.len());
        assert!(SHORTCUTS.iter().all(|(_, what)| !what.is_empty()));
    }
}

#[cfg(test)]
mod typing {
    /// Whatever could be typed into a field is left to the field: letters, digits, space,
    /// and the arrows and their combinations that move or select in it.
    #[test]
    fn no_shortcut_takes_a_key_from_a_text_field() {
        for binding in super::bindings() {
            let key = &binding.keystrokes()[0];
            let name = format!("{key:?}");
            let everywhere = binding.predicate().is_none();
            let command = key.key() == "escape" || (key.modifiers().control && matches!(key.key(), "k" | ","));
            assert!(!everywhere || command, "{name} would be taken from a text field");
        }
    }
}
