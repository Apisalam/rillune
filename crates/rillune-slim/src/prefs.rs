//! Settings: the five pages of the full app, described as rows. The window draws whatever
//! rows it is given, so a setting is written down once, here, and searching them all is
//! looking through the list.

use crate::updating::{self, Update};
use crate::{App, AppWindow, Choice, Lists, Nav, Pref, PrefGroup, Prefs, Swatch, ThemeCard, desk, look, shared};
use rillune_core::{
    audio::{self, Command},
    integrations::hotkeys,
    lyrics,
    model::{SavedTheme, Settings, built_in_themes},
    plugin::{self, State},
    provider, source, storage, theme, tools,
    work::Ticket,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(crate) const PAGES: [&str; 5] = ["Look", "Sound", "Music and services", "Shortcuts", "About"];

const KEYS: [(&str, &str); 24] = [
    ("Space", "Play or pause"),
    ("Ctrl + Right", "Next song"),
    ("Ctrl + Left", "Previous song"),
    ("Shift + Right", "Jump 5 seconds ahead"),
    ("Shift + Left", "Jump 5 seconds back"),
    ("Ctrl + Up", "Louder"),
    ("Ctrl + Down", "Quieter"),
    ("M", "Mute or unmute"),
    ("H", "Shuffle"),
    ("R", "Repeat off, all or one"),
    ("F or Ctrl + L", "Full-screen lyrics"),
    ("L", "The panel at the right"),
    ("P", "Mini player"),
    ("/ or Ctrl + K", "Search"),
    ("Shift + F10", "A song's menu"),
    ("Ctrl + B", "Fold or open Your Library"),
    ("Alt + Left", "Go back"),
    ("Alt + Right", "Go forward"),
    ("Ctrl + ,", "Settings"),
    ("Escape", "Close what is in front"),
    ("D", "Two decks"),
    ("Q or E", "On the decks: left or right, play or pause"),
    ("X", "On the decks: mix it for me"),
    ("0", "On a knob or the fader: to the middle"),
];

/// A key as it is called on this computer.
fn here(key: &str) -> String {
    if cfg!(target_os = "macos") { key.replace("Ctrl", "Cmd").replace("Alt", "Option") } else { key.to_owned() }
}

/// What a thread did while the window went on: told to it when it next looks.
pub(crate) type Done = Box<dyn FnOnce(&AppWindow, &mut App) + Send>;

pub(crate) struct Panel {
    pub shown: bool,
    tab: usize,
    more: bool,
    filter: String,
    devices: Vec<String>,
    devices_open: bool,
    server_busy: bool,
    server_note: String,
    tidal_busy: bool,
    tidal_note: String,
    /// Which TIDAL sign-in the window is waiting on. A sign-in started over answers for both,
    /// so what an earlier wait brings back is dropped instead of undoing the new one.
    tidal_try: u64,
    /// What is the matter with the TIDAL sign-in, as it was last looked at.
    tidal_trouble: Option<source::tidal::Trouble>,
    /// Why the client ID typed last was not taken.
    tidal_client_note: &'static str,
    pub update: Update,
    said: HashMap<&'static str, String>,
    waits: HashMap<&'static str, Arc<AtomicU64>>,
    used: Option<(Instant, Vec<(storage::Kind, u64)>)>,
    setup: tools::Shared,
    groups: Rc<VecModel<PrefGroup>>,
    pub sender: mpsc::Sender<Done>,
    pub done: mpsc::Receiver<Done>,
}
impl Default for Panel {
    fn default() -> Self {
        let (sender, done) = mpsc::channel();
        Self {
            shown: false,
            tab: 0,
            more: false,
            filter: String::new(),
            devices: Vec::new(),
            devices_open: false,
            server_busy: false,
            server_note: String::new(),
            tidal_busy: false,
            tidal_note: String::new(),
            tidal_try: 0,
            tidal_trouble: None,
            tidal_client_note: "",
            update: Update::default(),
            said: HashMap::new(),
            waits: HashMap::new(),
            used: None,
            setup: tools::shared(),
            groups: Rc::default(),
            sender,
            done,
        }
    }
}
impl Panel {
    /// Whether something in Settings moves by itself just now.
    pub fn moving(&self) -> bool {
        self.update.moving() || self.server_busy || self.tidal_busy || !self.waits.is_empty()
    }
    /// A line for the window, from something that is over.
    pub fn done_say(&self, ui: &AppWindow, text: &str) {
        say(ui, text);
    }
    /// Run `work` on a thread of its own; what it returns is done here afterwards.
    pub fn away(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let sender = self.sender.clone();
        let _ = std::thread::Builder::new().name("slim-away".into()).spawn(move || {
            let _ = sender.send(work());
            crate::wake();
        });
    }
}

// ------------------------------------------------------------------ rows

fn row(kind: &str, key: &str, label: &str, note: impl AsRef<str>) -> Pref {
    Pref { kind: shared(kind), key: shared(key), label: shared(label), note: shared(note.as_ref()), ..Pref::default() }
}
fn switch(key: &str, label: &str, note: impl AsRef<str>, on: bool) -> Pref {
    Pref { on, ..row("switch", key, label, note) }
}
fn pick(key: &str, label: &str, note: impl AsRef<str>, options: &[(&str, &str)], value: &str) -> Pref {
    let options: Vec<Choice> = options.iter().map(|(l, v)| Choice { label: shared(l), value: shared(v) }).collect();
    Pref { options: ModelRc::new(VecModel::from(options)), value: shared(value), ..row("pick", key, label, note) }
}
fn button(key: &str, label: &str, note: impl AsRef<str>, action: &str, primary: bool) -> Pref {
    Pref { action: shared(action), primary, ..row("button", key, label, note) }
}
fn field(key: &str, label: &str, note: impl AsRef<str>, placeholder: &str, value: &str, secret: bool) -> Pref {
    Pref { placeholder: shared(placeholder), value: shared(value), secret, ..row("field", key, label, note) }
}
fn slider(key: &str, label: &str, value: i32, low: i32, high: i32) -> Pref {
    Pref { number: value as f32, low: low as f32, high: high as f32, value: shared(&format!("{value}%")), ..row("slider", key, label, "") }
}
fn group(title: &str, rows: Vec<Pref>) -> (String, Vec<Pref>) {
    (title.to_owned(), rows)
}

type Groups = Vec<(String, Vec<Pref>)>;

fn look_page(s: &Settings, slim: &crate::SlimState, more: bool) -> Groups {
    let mut out = vec![group("Design", vec![row("designs", "design", "Design", "")]), group("Theme", vec![row("themes", "theme", "Theme", "")])];
    out.push(group(
        "",
        vec![
            pick(
                "color_mode",
                "Colour mode",
                "",
                &[("Light", "Light"), ("Dark", "Dark"), ("System", "System")],
                match s.color_mode.as_str() {
                    "Light" | "System" => s.color_mode.as_str(),
                    _ => "Dark",
                },
            ),
            Pref { value: shared(&look::accent_key(theme::accent(&s.accent))), ..row("accents", "accent", "Accent", "") },
            pick("corner_style", "Corners", "", &[("Sharp", "Sharp"), ("Soft", "Soft"), ("Round", "Round")], match s.corner_style.as_str() {
                "Sharp" | "Round" => s.corner_style.as_str(),
                _ => "Soft",
            }),
            pick("text_size", "Size of everything", "", &[("Small", "90"), ("As it is", "100"), ("Large", "110"), ("Larger", "125")], match slim.text_size {
                0..=94 => "90",
                95..=104 => "100",
                105..=117 => "110",
                _ => "125",
            }),
            pick("density", "Rows", "", &[("Compact", "Compact"), ("Comfortable", "Comfortable"), ("Spacious", "Spacious")], match s.density.as_str() {
                "Compact" | "Spacious" => s.density.as_str(),
                _ => "Comfortable",
            }),
        ],
    ));
    out.push(group(
        "Details",
        vec![
            switch("follow_song", "Songs may change the accent", "The song that plays colours the whole window. Off, your accent always stays.", slim.follow_song),
            switch("plain", "Performance mode", "Turns off the shadows, the washes, the light round the cover and what moves. Uses the least memory and processor.", slim.plain),
        ],
    ));
    if more {
        out.push(group(
            "Palette",
            vec![
                field("accent_hex", "Custom accent", "", "#5247D1", &s.accent, false),
                pick(
                    "palette_style",
                    "Palette style",
                    "How far the tones drift from the accent you picked.",
                    &[("Classic", "classic"), ("Tonal spot", "tonal-spot"), ("Expressive", "expressive"), ("Vibrant", "vibrant"), ("Neutral", "neutral")],
                    rillune_core::palette::Style::parse(&s.palette_style).key(),
                ),
                slider("theme_intensity", "Intensity", s.theme_intensity, 0, 100),
                slider("theme_brightness", "Brightness", s.theme_brightness, 0, 100),
                switch("tint_background", "Apply intensity to background", "Tints the surfaces with the accent.", s.tint_background),
            ],
        ));
        let mut own = vec![button("theme_save", "Your themes", "Keeps the colours, corners and rows as they are now.", "Save this look", false)];
        if !s.saved_themes.is_empty() {
            own.push(row("own-themes", "theme", "", ""));
        }
        out.push(group("Your themes", own));
        out.push(group(
            "Your own colours",
            vec![
                field("custom_background", "Background", "Behind everything. Empty for the palette's own.", "#101418", &s.custom_background, false),
                field("custom_surface", "Surfaces", "Cards, the sidebar and the panel.", "#1A1B1E", &s.custom_surface, false),
                field("custom_text", "Text", "Words and icons.", "#E6E6E8", &s.custom_text, false),
            ],
        ));
        out.push(group(
            "Home",
            [("jump", "Jump back in"), ("today", "Made for you today"), ("out", "New from your artists"), ("artists", "Your artists"), ("service", "Shelves of the service")]
                .iter()
                .map(|(key, name)| switch(&format!("home-{key}"), name, "", !slim.home_hidden.iter().any(|h| h == key)))
                .collect(),
        ));
        out.push(group(
            "Window and motion",
            vec![
                switch("sidebar", "Expanded sidebar", "", s.sidebar_expanded),
                switch("reduced_motion", "Reduced motion", "Stops the fades and the lyrics' glide.", s.reduced_motion),
            ],
        ));
    }
    out
}

fn sound_page(app: &App) -> Groups {
    let s = &app.settings;
    let p = &app.prefs;
    let now = app.engine.state().device.clone();
    let (title, from) = if s.device.is_empty() {
        let (t, f) = audio::output_name(&now);
        ("System default".to_owned(), if f.is_empty() { t } else { format!("{t}, {f}") })
    } else {
        audio::output_name(&s.device)
    };
    let mut playing = vec![Pref { value: shared(&title), placeholder: shared(&from), on: p.devices_open, ..row("output", "devices", "Output device", "Where the sound comes out.") }];
    if p.devices_open {
        let mut found: Vec<(String, (String, String))> = p.devices.iter().map(|d| (d.clone(), audio::output_name(d))).collect();
        found.sort_by(|a, b| (a.1.1.to_lowercase(), &a.1.0).cmp(&(b.1.1.to_lowercase(), &b.1.0)));
        found.insert(0, (String::new(), ("System default".into(), "Follows what the system uses".into())));
        playing.extend(found.into_iter().map(|(id, (title, from))| Pref {
            on: id == s.device,
            value: shared(&id),
            ..row("device", "device", &title, &from)
        }));
    }
    playing.extend(exclusive(app));
    let reach = crate::steer::address(app).map(|a| format!(" An iPhone reaches it at {a}.")).unwrap_or_default();
    playing.push(switch("remote_host", "Your phone may steer this computer", format!("Rillune on a phone on the same Wi-Fi plays, skips and picks songs here, after you allow it once with a code this computer shows.{reach}"), s.remote_host));
    let source = lyrics::Provider::from_key(&s.lyrics_source).map_or(lyrics::AUTO, lyrics::Provider::key);
    vec![
        group(
            "From song to song",
            vec![
                switch("automix", "Automix", "Songs run into each other on the beat, where two fit. Records stay as they were made.", s.automix),
                Pref { number: s.crossfade, low: 0., high: 12., value: shared(&if s.crossfade < 0.5 { "Off".to_owned() } else { format!("{:.0} s", s.crossfade) }), ..row("slider", "crossfade", "Crossfade", "Songs run into each other. Off, they follow without a gap.") },
                switch("normalize", "Even loudness", "Brings every song to a similar level.", s.normalize),
                button("decks", "Decks", "Mix two songs by hand.", "Open", false),
            ],
        ),
        group("Playing", playing),
        group(
            "What comes next",
            vec![
                switch("offline", "Work offline", "Only your own files and what is already here.", s.offline),
                switch("autoplay", "Keep playing similar songs", "When the queue runs out.", s.autoplay),
                pick("recommendation", "Recommendations", "", &[("Familiar", "Familiar"), ("Balanced", "Balanced"), ("Discovery", "Discovery")], &s.recommendation),
            ],
        ),
        group(
            "Lyrics",
            vec![
                pick("lyrics_source", "Lyrics source", "Auto asks all of them together and takes the best answer.", &lyrics::SOURCES, source),
                pick("words_font", "Typeface", "Of the lyrics, in the panel and over the whole window.", &[("Sans", "Sans"), ("Serif", "Serif"), ("Mono", "Mono")], &app.slim.words_font),
                switch("auto_translate", "Translate automatically", "", s.auto_translate),
                pick("translate_to", "Translate into", "", &lyrics::translate::LANGUAGES, &s.translate_to),
                field(
                    "deepl_key",
                    "DeepL key",
                    if s.deepl_key.trim().is_empty() {
                        "Without a key, Google Translate does the translating."
                    } else {
                        "DeepL translates, and Google Translate steps in if DeepL refuses the key."
                    },
                    "Key",
                    &s.deepl_key,
                    true,
                ),
            ],
        ),
    ]
}

fn music_page(app: &App, more: bool) -> Groups {
    let s = &app.settings;
    let p = &app.prefs;
    let mut place = vec![Pref {
        action: shared("Add a folder"),
        action2: shared(if s.watched.is_empty() { "" } else { "Stop watching" }),
        ..row(
            "button",
            "folder",
            "This computer",
            match s.watched.len() {
                0 => "Songs and folders, in any format. New songs in a folder you add come in by themselves.".to_owned(),
                1 => format!("Watching {} for new songs.", s.watched[0]),
                n => format!("Watching {n} folders for new songs."),
            },
        )
    }];
    place.push(match source::subsonic::account() {
        Some(a) => button("server_out", "Your music server", format!("{} on {}", a.user, a.server), "Disconnect", false),
        None => Pref {
            action: shared(if p.server_busy { "Connecting" } else { "Connect" }),
            on: p.server_busy,
            ..row("server", "server", "Your music server", if p.server_note.is_empty() { "From Navidrome, Jellyfin or any Subsonic server." } else { &p.server_note })
        },
    });
    let tidal_in = source::tidal::signed_in();
    let attached = plugin::manager().sources();
    let mut sources: Vec<(&str, &str)> = vec![(provider::MUSIC, provider::MUSIC)];
    if source::subsonic::signed_in() {
        sources.push((source::subsonic::SOURCE, source::subsonic::SOURCE));
    }
    if tidal_in {
        sources.push((source::tidal::SOURCE, source::tidal::SOURCE));
    }
    sources.extend([(source::archive::SOURCE, source::archive::SOURCE), ("SoundCloud", "SoundCloud")]);
    sources.extend(attached.iter().filter(|i| i.id != "local").map(|i| (i.name, i.name)));
    place.push(pick("music_source", "Search first on", "", &sources, &s.music_source));
    place.push(switch("best_copy", "Play the best copy", "A song from a service plays from your own files or your server when the same recording is there.", s.best_copy));
    place.push(switch("look_up", "Fill in what files leave out", "Artist, album and cover of your own files that have none, from MusicBrainz. Nothing is written into the files.", s.look_up));
    place.push(pick(
        "quality",
        "Streaming quality",
        "For YouTube Music. Higher needs more of your connection.",
        &[("Low", "Low"), ("Medium", "Medium"), ("High", "High"), ("Max", "Max")],
        match s.quality.as_str() {
            "Low" | "High" | "Max" => s.quality.as_str(),
            _ => "Medium",
        },
    ));
    // Whoever sets how good the sound that comes in is, looks for how it goes out there too.
    place.extend(exclusive(app));
    let mut out = vec![group("Where your music is", place)];
    if source::tidal::OFFERED {
        out.push(group("TIDAL", tidal_rows(app)));
    }
    let rows: Vec<Pref> = attached
        .iter()
        .filter(|i| i.id != "local")
        .map(|i| {
            let (note, action) = match &i.state {
                State::NotStarted => ("Not started".to_owned(), "Start"),
                State::SignedOut => ("Signed out".to_owned(), "Sign in"),
                State::SigningIn => (p.said.get(i.id).cloned().unwrap_or_else(|| "Finish signing in on the page that opened.".into()), "Cancel"),
                State::Ready => ("Ready to search and play".to_owned(), "Sign out"),
                State::Failed(why) => (why.clone(), "Try again"),
            };
            Pref { value: shared(i.id), ..button("source", i.name, note, action, matches!(i.state, State::SignedOut)) }
        })
        .collect();
    if !rows.is_empty() {
        out.push(group("Sources you attached", rows));
    }
    out.push(group("Bring things over", vec![button("import", "Import", "A link, a file, or another app.", "Import", true)]));
    let last = match () {
        _ if !app.desk.note().is_empty() => app.desk.note().to_owned(),
        _ => match app.desk.user() {
            Some(name) => format!("Connected as {name}."),
            None => "Not connected. It uses your own API account.".into(),
        },
    };
    out.push(group(
        "Share what plays",
        vec![
            switch("discord", "Discord", crate::discord_note(app), s.discord_presence),
            button("lastfm_connect", "Last.fm", last, if app.desk.user().is_some() { "Disconnect" } else { "Connect" }, false),
        ],
    ));
    let used = p.used.as_ref().map(|(_, u)| u.clone()).unwrap_or_default();
    let whole: u64 = used.iter().map(|(_, n)| n).sum();
    let mut kept = vec![button("clear", "Everything that can be cleared", format!("{}. {}", storage::size(whole), storage::limits(s.cache_mib)), "Clear all", true)];
    kept.extend(used.iter().map(|(k, n)| Pref { value: shared(k.name()), ..button("clear", k.name(), storage::size(*n), "Clear", false) }));
    out.push(group("Storage", kept));
    if more {
        let t = app.tools();
        out.push(group(
            "Downloads and tools",
            vec![
                pick(
                    "cookies",
                    "Browser sign-in",
                    "For songs a service only plays to someone signed in.",
                    &[("None", ""), ("Chrome", "chrome"), ("Firefox", "firefox"), ("Edge", "edge"), ("Brave", "brave"), ("Safari", "safari")],
                    &s.cookies,
                ),
                button("tools", "Required tools", tools_note(app), if t.available() { "Check again" } else { "Download" }, !t.available()),
                Pref {
                    action: shared("Choose FFmpeg"),
                    action2: shared("Choose yt-dlp"),
                    ..row("button", "tool", "Tool locations", format!("yt-dlp: {}  |  FFmpeg: {}", whereabouts(&t.yt_dlp), whereabouts(&t.ffmpeg)))
                },
                button("downloads", "Downloads", rillune_core::download::folder_words(&rillune_core::download::folder(&s.downloads)), "Choose folder", false),
                pick(
                    "cache",
                    "Keep at most",
                    "How much of the music you stream is kept on the disk.",
                    &[("128 MB", "128"), ("256 MB", "256"), ("512 MB", "512"), ("1 GB", "1024")],
                    &s.cache_mib.to_string(),
                ),
            ],
        ));
        out.push(group(
            "Accounts",
            vec![
                switch("discord_show_artist", "Show the artist on Discord", "", s.discord_show_artist),
                field("lastfm_key", "Last.fm API key", "From last.fm/api/account/create.", "API key", &s.lastfm_key, false),
                field("lastfm_secret", "Last.fm shared secret", "", "Shared secret", &s.lastfm_secret, true),
                switch("lastfm_scrobble", "Scrobble to Last.fm", "", s.lastfm_scrobble),
            ],
        ));
    }
    out
}

/// How it stands with TIDAL, in a line: signed in or not, and what is the matter.
fn tidal_stands(app: &App) -> String {
    use source::tidal::Trouble;
    let (p, trouble) = (&app.prefs, source::tidal::trouble());
    if p.tidal_busy {
        // The countdown, and the way out of a page that cannot be found, are said while the
        // browser works. What the listener pasted and TIDAL refused goes in front of that,
        // so they see both what went wrong and what to do next.
        let waiting = match source::tidal::sign_in_waited() {
            Some(waited) => format!(
                "Waiting for TIDAL, {} left. Its page very often ends on one that cannot be found, which is nothing wrong: copy the whole address from the browser's bar and paste it in the box.",
                time_left(waited)
            ),
            None => "Waiting for TIDAL's page in your browser.".to_owned(),
        };
        return if p.tidal_note.is_empty() { waiting } else { format!("{} {}", p.tidal_note, waiting) };
    }
    if source::tidal::signed_in() {
        return match trouble {
            Some(Trouble::NotRenewed(why)) => format!("Signed in, but the sign-in could not be renewed just now. {why}"),
            _ => format!("Signed in. {}", source::tidal::ABOUT),
        };
    }
    match () {
        _ if !p.tidal_note.is_empty() => p.tidal_note.clone(),
        _ if trouble == Some(Trouble::Ended) => "Not signed in: TIDAL ended your sign-in. Sign in again to go on.".to_owned(),
        _ if source::tidal::client_id(&app.settings.tidal_client).is_none() => "Not signed in. Rillune needs a client ID first, below.".to_owned(),
        _ => "Not signed in. You sign in on TIDAL's own page, and Rillune never sees your password.".to_owned(),
    }
}

/// TIDAL: signing in and how it stands, the client ID, and which one is in use.
fn tidal_rows(app: &App) -> Vec<Pref> {
    use source::tidal::{self, Origin};
    let (p, s) = (&app.prefs, &app.settings);
    let signed_in = tidal::signed_in();
    // Something kept from before IDs were checked is not used, and is said to be wrong.
    let wrong = match p.tidal_client_note {
        // Said only where there is that button.
        tidal::EMPTY if !s.tidal_client.is_empty() => "Type a client ID, or press Restore default.",
        "" if !s.tidal_client.is_empty() => tidal::checked(&s.tidal_client).err().unwrap_or_default(),
        said => said,
    };
    vec![
        Pref {
            // The window sends these back untouched: `value` is what the main button means,
            // `action` is what it says, `action2` what the box's button says.
            on: p.tidal_busy,
            value: shared(if p.tidal_busy { "again" } else if signed_in { "out" } else { "in" }),
            action: shared(if p.tidal_busy { "Start again" } else if signed_in { "Sign out" } else { "Sign in" }),
            action2: shared("Finish signing in"),
            placeholder: shared("Paste the address from the browser"),
            primary: !p.tidal_busy && !signed_in,
            ..row("tidal", "tidal", "Connection", tidal_stands(app))
        },
        Pref {
            on: !wrong.is_empty(),
            value: shared(&s.tidal_client),
            action: shared("Save"),
            action2: shared(if s.tidal_client.is_empty() { "" } else { "Restore default" }),
            placeholder: shared("Client ID"),
            ..row(
                "client",
                "tidal_client",
                "Client ID",
                if wrong.is_empty() { "Your own, from developer.tidal.com. It is not a secret, and Rillune asks for none. Another one signs you out of TIDAL." } else { wrong },
            )
        },
        row(
            "said",
            "tidal_active",
            "Client ID in use",
            match tidal::active_client(&s.tidal_client) {
                Some(a) if a.origin == Origin::Configured => format!("{} · set by you, above", a.id),
                Some(a) => format!("{} · the default of this build", a.id),
                None => "None yet. This build has no client ID of its own: set yours above.".to_owned(),
            },
        ),
    ]
}

fn keys_page(app: &App) -> Groups {
    let any = switch(
        "global_shortcuts",
        "From any app",
        match () {
            _ if hotkeys::wayland() => hotkeys::WAYLAND_NOTE,
            _ if !app.desk.hotkey_note().is_empty() => app.desk.hotkey_note(),
            _ => "Ctrl+Shift with Space and the arrows: play or pause, previous, next and volume.",
        },
        app.settings.global_shortcuts && !hotkeys::wayland(),
    );
    let caps = KEYS
        .chunks(2)
        .map(|two| Pref {
            value: shared(&here(two[0].0)),
            placeholder: shared(&here(two.get(1).map_or("", |k| k.0))),
            ..row("caps", "", two[0].1, two.get(1).map_or("", |k| k.1))
        })
        .collect();
    vec![group("", vec![any]), group("In Rillune", caps)]
}

fn about_page(app: &App) -> Groups {
    let s = &app.settings;
    let (note, action) = app.prefs.update.row(s.auto_update);
    vec![
        group(
            "",
            vec![
                row("note", "", &format!("Rillune {}", env!("CARGO_PKG_VERSION")), "A music player by apisalam. Built with Slint, rodio and Symphonia. The typeface is Inter."),
                Pref { action: shared(action), primary: action == "Update", ..row("button", "update", "Updates", note) },
                button("welcome", "The first screens", "Look, feel, music and the artists your mixes begin with.", "Show them", false),
                switch("auto_update", "Update by itself", "", s.auto_update),
                if crate::frame::DOCK {
                    switch("keep_in_tray", "Keep playing in the Dock", "Closing the window hides Rillune, and its icon in the Dock brings it back. Off, closing ends it.", s.keep_in_tray)
                } else {
                    switch("keep_in_tray", "Keep playing in the tray", "Closing the window leaves Rillune in the tray. Off, closing ends it.", s.keep_in_tray)
                },
                row(
                    "note",
                    "",
                    "Your library",
                    format!("{} on this computer", crate::plural(app.store.count().unwrap_or(0), "song")),
                ),
            ],
        ),
        group("Made with", vec![row("slint", "", "Slint", "")]),
        group("Open-source notices", vec![row("text", "", "", include_str!("../../../packaging/third-party.txt"))]),
    ]
}

/// Where a program was found, without whose folder it is in.
fn whereabouts(tool: &std::path::Path) -> String {
    if !tool.is_file() {
        return "not found".into();
    }
    if tool.starts_with(tools::bin_dir()) {
        return "Rillune's own".into();
    }
    let with_rillune = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.to_owned())).is_some_and(|d| tool.starts_with(d.join("Helpers")) || tool.starts_with(d.join("lib/rillune")));
    if with_rillune { "came with Rillune".into() } else { tool.parent().map(rillune_core::download::folder_words).filter(|f| !f.is_empty()).unwrap_or_else(|| "found".into()) }
}

/// yt-dlp and FFmpeg, fetched into Rillune's own folder: when asked, and by itself at the
/// start when one is missing. `asked`: the press of the button, which is told what happened.
pub(crate) fn fetch_tools(app: &mut App, asked: bool) {
    let (shared, tools) = (app.prefs.setup.clone(), app.tools());
    tools::restart(&shared, true, true);
    app.prefs.away(move || {
        tools::update_if_managed(&tools);
        let answer = tools::ensure(&shared, &tools).map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            let _ = app.engine.send(Command::Settings(app.settings.clone()));
            match answer {
                Err(e) => say(ui, format!("yt-dlp or FFmpeg could not be fetched: {e}")),
                Ok(()) if asked => say(ui, "yt-dlp and FFmpeg are ready."),
                Ok(()) => {}
            }
        })
    });
}

fn tools_note(app: &App) -> String {
    let setup = app.prefs.setup.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if app.tools().available() {
        "yt-dlp and FFmpeg are ready.".into()
    } else if setup.status == tools::Status::Error {
        "The download failed. Try again.".into()
    } else if setup.status == tools::Status::Idle {
        "yt-dlp or FFmpeg is missing. Streaming needs both.".into()
    } else {
        format!("Downloading {} {}%", if setup.tool.is_empty() { "tools" } else { &setup.tool }, setup.percent)
    }
}

fn page(app: &App, tab: usize, more: bool) -> Groups {
    match tab {
        0 => match crate::columns::mode(app) {
            Some(mode) => look_page(&Settings { color_mode: mode.into(), ..app.settings.clone() }, &app.slim, more),
            None => look_page(&app.settings, &app.slim, more),
        },
        1 => sound_page(app),
        2 => music_page(app, more),
        3 => keys_page(app),
        _ => about_page(app),
    }
}

/// Only Windows has it: macOS and Linux give no program an output to itself this way.
fn exclusive(app: &App) -> Option<Pref> {
    if !cfg!(windows) {
        return None;
    }
    let on = app.settings.exclusive;
    let note = match app.engine.state().exclusive {
        Some(Ok(how)) if on => format!("Held for Rillune alone, at {how}. Other programs are quiet."),
        Some(Err(why)) if on => why,
        _ => "Rillune holds the device at each song's own rate. Other programs go quiet meanwhile.".into(),
    };
    Some(switch("exclusive", "Exclusive mode", note, on))
}
/// What else a setting is looked for by.
fn also(key: &str) -> &'static str {
    match key {
        "automix" | "crossfade" => "automix mix dj crossfade fade transition blend beat",
        "decks" => "automix mix dj turntable transition blend beat",
        _ => "",
    }
}
/// The rows of every page that hold all the words looked for.
fn found(app: &App, words: &str) -> Groups {
    let words: Vec<String> = words.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut out = Groups::new();
    for (tab, name) in PAGES.iter().enumerate() {
        let mut rows = Vec::new();
        for (title, group) in page(app, tab, true) {
            for r in group {
                let text = format!("{title} {} {} {} {name}", r.label, also(&r.key), if r.kind == "text" { "" } else { r.note.as_str() }).to_lowercase();
                let twice = r.key == "exclusive" && tab > 0 && out.iter().any(|(_, g)| g.iter().any(|o| o.key == r.key));
                if !twice && !matches!(r.kind.as_str(), "device" | "own-themes") && words.iter().all(|w| text.contains(w)) {
                    rows.push(r);
                }
            }
        }
        if !rows.is_empty() {
            out.push(group(name, rows));
        }
    }
    out
}

/// Put the rows in the window. Those that are there already are changed in place, so a
/// field keeps what is typed in it and a switch slides rather than jumps.
pub(crate) fn fill(ui: &AppWindow, app: &mut App) {
    updating::fill(ui, app);
    if !app.prefs.shown {
        return;
    }
    if app.prefs.used.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(10)) {
        app.prefs.used = Some((Instant::now(), storage::used(&rillune_core::store::data_dir())));
    }
    let p = &app.prefs;
    let groups = if p.filter.trim().is_empty() { page(app, p.tab, p.more) } else { found(app, &p.filter) };
    let g = ui.global::<Prefs>();
    let same = |a: &Pref, b: &Pref| a.kind == b.kind && a.key == b.key && a.label == b.label;
    let model = &p.groups;
    let fits = model.row_count() == groups.len()
        && groups.iter().enumerate().all(|(i, (title, rows))| {
            model.row_data(i).is_some_and(|old| {
                old.title == title.as_str() && old.rows.row_count() == rows.len() && rows.iter().enumerate().all(|(n, r)| old.rows.row_data(n).is_some_and(|o| same(&o, r)))
            })
        });
    if fits {
        for (i, (_, rows)) in groups.into_iter().enumerate() {
            let Some(old) = model.row_data(i) else { continue };
            for (n, mut r) in rows.into_iter().enumerate() {
                let Some(was) = old.rows.row_data(n) else { continue };
                if was.options.iter().eq(r.options.iter()) {
                    r.options = was.options.clone();
                }
                if was != r {
                    old.rows.set_row_data(n, r);
                }
            }
        }
    } else {
        model.set_vec(
            groups
                .into_iter()
                .map(|(title, rows)| PrefGroup { title: shared(&title), rows: ModelRc::new(VecModel::from(rows)) })
                .collect::<Vec<_>>(),
        );
    }
    g.set_groups(ModelRc::from(model.clone() as Rc<dyn Model<Data = PrefGroup>>));
    g.set_tab(p.tab as i32);
    g.set_more(p.more);
    g.set_can_more(p.filter.trim().is_empty() && matches!(p.tab, 0 | 2));
    g.set_filtered(!p.filter.trim().is_empty());
    let card = |t: &SavedTheme, current: &SavedTheme| {
        let light = t.color_mode == "Light";
        let mut s = Settings::default();
        t.apply(&mut s);
        let p = look::palette(&s, light);
        ThemeCard {
            label: shared(&t.name),
            ground: look::color(p.background),
            raised: look::color(p.raised),
            accent: look::color(p.accent),
            ink: look::color(p.foreground),
            on: SavedTheme { name: String::new(), ..t.clone() } == *current,
        }
    };
    let current = SavedTheme::from_settings("", &app.settings);
    let cards: Vec<ThemeCard> = built_in_themes().iter().map(|t| card(t, &current)).collect();
    g.set_themes(ModelRc::new(VecModel::from(cards)));
    let own: Vec<ThemeCard> = app.settings.saved_themes.iter().map(|t| card(t, &current)).collect();
    g.set_own_themes(ModelRc::new(VecModel::from(own)));
}

/// What the window needs of the settings whether they are open or not.
pub(crate) fn basics(ui: &AppWindow, app: &App) {
    let g = ui.global::<Prefs>();
    let s = &app.settings;
    let swatches: Vec<Swatch> = look::swatches()
        .into_iter()
        .map(|(name, rgb)| {
            // The default is another one in light mode, and is shown as what it is there.
            let peach = rgb == theme::DEFAULT_ACCENT && ui.global::<crate::Theme>().get_dark().eq(&false);
            let (name, shown) = if peach { ("Peach", theme::LIGHT_ACCENT) } else { (name, rgb) };
            Swatch { label: shared(name), value: shared(&look::accent_key(rgb)), swatch: look::color(shown) }
        })
        .collect();
    g.set_accents(ModelRc::new(VecModel::from(swatches)));
    g.set_version(shared(env!("CARGO_PKG_VERSION")));
    g.set_quiet(crate::outside::quiet());
    g.set_panel(app.slim.panel);
    // Columns has a mode of its own.
    g.set_color_mode(shared(match crate::columns::mode(app).unwrap_or(&s.color_mode) {
        mode @ ("Light" | "System") => mode,
        _ => "Dark",
    }));
    g.set_accent(shared(&look::accent_key(theme::accent(&s.accent))));
    g.set_corners(shared(if matches!(s.corner_style.as_str(), "Sharp" | "Round") { s.corner_style.as_str() } else { "Soft" }));
    g.set_density(shared(if matches!(s.density.as_str(), "Compact" | "Spacious") { s.density.as_str() } else { "Comfortable" }));
    sources(ui, app);
}
/// What is searched, beside the search field and over what it finds.
pub(crate) fn sources(ui: &AppWindow, app: &App) {
    let lists = ui.global::<Lists>();
    lists.set_primary(shared(&app.settings.music_source));
    let searched = app.searched();
    lists.set_source(shared(&searched));
    lists.set_other(shared(if app.swapped { &app.settings.music_source } else { app.other() }));
    // The picker beside the search: the services there are, and the quality as the one
    // searched calls it.
    let tidal = source::tidal::SOURCE;
    let mut names: Vec<&str> = vec![provider::MUSIC, source::soundcloud::SOURCE];
    if source::tidal::signed_in() {
        names.push(tidal);
    }
    let rows: Vec<crate::SourceRow> = names
        .iter()
        .map(|&name| crate::SourceRow {
            name: name.into(),
            note: match name {
                n if n == tidal => "What there is on TIDAL, and yours",
                n if n == source::soundcloud::SOURCE => "What artists put up themselves",
                _ => "Every song there is",
            }
            .into(),
            chip: match name {
                n if n == tidal && source::tidal::plays_previews() => "30-second previews",
                n if n == tidal => "Lossless · HiRes",
                n if n == source::soundcloud::SOURCE => "MP3 · AAC",
                _ => "Opus · AAC",
            }
            .into(),
            chosen: name == searched,
        })
        .collect();
    let chosen = source::Quality::from_setting(&app.settings.quality);
    let steps = [source::Quality::Low, source::Quality::Medium, source::Quality::High, source::Quality::Max];
    let named = |q: source::Quality| -> (&'static str, &'static str, &'static str) {
        if searched == tidal {
            let (name, note) = source::tidal::quality_names(q);
            let badge = match q {
                source::Quality::Max => "HiRes",
                source::Quality::High => "Lossless",
                source::Quality::Medium => "AAC 320",
                source::Quality::Low => "AAC 96",
            };
            (name, note, badge)
        } else if searched == source::soundcloud::SOURCE {
            match q {
                source::Quality::Low => ("Low", "The smallest stream", "Low"),
                _ => ("Best", "The best SoundCloud sends", "Best"),
            }
        } else {
            match q {
                source::Quality::Low => ("Low", "Opus 50 kbps", "Opus 50"),
                source::Quality::Medium => ("Normal", "AAC 128 kbps", "AAC 128"),
                source::Quality::High => ("High", "Opus 160 kbps", "Opus 160"),
                source::Quality::Max => ("Max", "The best there is", "Max"),
            }
        }
    };
    // SoundCloud has two steps: the rest of them are its best.
    let cloud = searched == source::soundcloud::SOURCE;
    let qualities: Vec<crate::QualityRow> = steps
        .iter()
        .enumerate()
        .filter(|&(_, &q)| !cloud || matches!(q, source::Quality::Low | source::Quality::High))
        .map(|(i, &q)| {
            let (name, note, _) = named(q);
            let is = if cloud { (q == source::Quality::Low) == (chosen == source::Quality::Low) } else { q == chosen };
            let level = if cloud && q != source::Quality::Low { 4 } else { i as i32 + 1 };
            crate::QualityRow { key: format!("{q:?}").into(), name: name.into(), note: note.into(), level, chosen: is }
        })
        .collect();
    let step = qualities.iter().position(|q| q.chosen).unwrap_or(0);
    let (now, detail) = qualities.get(step).map(|q| (q.note.to_string(), detail(&searched, &q.name, &q.note))).unwrap_or_default();
    let picker = ui.global::<crate::Sources>();
    picker.set_rows(ModelRc::new(VecModel::from(rows)));
    picker.set_qualities(ModelRc::new(VecModel::from(qualities)));
    picker.set_step(step as i32);
    picker.set_now(shared(&now));
    picker.set_detail(shared(&detail));
    let previews = searched == tidal && source::tidal::plays_previews();
    picker.set_badge(shared(if previews { "Preview" } else { named(chosen).2 }));
    picker.set_about(shared(match () {
        _ if previews => "Rillune plays TIDAL's 30-second previews, whatever your plan. Whole songs need TIDAL's authorization, which Rillune does not have: open them in TIDAL. A preview is never kept.",
        _ if searched == tidal => source::tidal::ABOUT,
        _ => "",
    }));
}

/// What a step of sound quality plays, said in one line under the steps.
fn detail(service: &str, name: &str, note: &str) -> String {
    match (service, name) {
        (s, "Max") if s == source::tidal::SOURCE => "Max: up to FLAC 24-bit/192 kHz, as TIDAL has it.".to_owned(),
        (s, _) if s == source::tidal::SOURCE => format!("{name}: {note}."),
        (s, "Low") if s == source::soundcloud::SOURCE => "Low: the smallest stream SoundCloud sends, for little data.".to_owned(),
        (s, _) if s == source::soundcloud::SOURCE => "Best: the best stream SoundCloud sends for each song.".to_owned(),
        (_, "Max") => "Max: the best YouTube Music has for each song, Opus 160 kbps for most.".to_owned(),
        (_, "Low") => "Low: Opus 50 kbps, for little data.".to_owned(),
        _ => format!("{name}: {note}."),
    }
}

pub(crate) fn open(ui: &AppWindow, app: &mut App, shown: bool) {
    app.prefs.shown = shown;
    app.prefs.filter.clear();
    app.prefs.devices_open = false;
    app.prefs.tidal_client_note = "";
    ui.global::<Prefs>().set_tidal_client(shared(&app.settings.tidal_client));
    ui.global::<Prefs>().set_filter(SharedString::default());
    ui.global::<Nav>().set_settings_shown(shown);
    fill(ui, app);
}

pub(crate) fn turn(ui: &AppWindow, app: &mut App, tab: i32) {
    app.prefs.tab = tab.clamp(0, PAGES.len() as i32 - 1) as usize;
    app.prefs.more = false;
    app.prefs.devices_open = false;
    app.prefs.filter.clear();
    ui.global::<Prefs>().set_filter(SharedString::default());
    fill(ui, app);
}

pub(crate) fn search(ui: &AppWindow, app: &mut App, words: &str) {
    app.prefs.filter = words.to_owned();
    fill(ui, app);
}

/// Once whatever has the app now has let go of it.
fn later(ui: &AppWindow, then: fn(&AppWindow)) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(1), move || {
        if let Some(ui) = weak.upgrade() {
            then(&ui);
        }
    });
}
fn say(ui: &AppWindow, text: impl AsRef<str>) {
    ui.global::<Nav>().invoke_say(shared(text.as_ref()));
}

// ------------------------------------------------------------------ changes

pub(crate) fn set(ui: &AppWindow, app: &mut App, key: &str, value: &str) {
    let on = value == "true";
    let number: f32 = value.parse().unwrap_or(0.);
    let s = &mut app.settings;
    let mut restyle = false;
    let mut engine = false;
    match key {
        "more" => app.prefs.more = !app.prefs.more,
        // ---- Look
        "color_mode" => {
            s.color_mode = value.into();
            crate::columns::recolour(&app.store, &mut app.columns, value, app.system_dark);
            restyle = true;
        }
        "accent" => {
            s.accent = value.into();
            restyle = true;
        }
        "accent_hex" => {
            if theme::hex(value.trim()).is_none() {
                say(ui, "Use a colour such as #5247D1.");
            } else {
                s.accent = value.trim().into();
                restyle = true;
            }
        }
        "corner_style" => {
            s.corner_style = value.into();
            restyle = true;
        }
        "text_size" => {
            app.slim.text_size = value.parse().unwrap_or(100);
            crate::zoom(ui, app.slim.text_size);
        }
        "words_font" => {
            app.slim.words_font = value.into();
            ui.global::<crate::Player>().set_words_font(shared(crate::words_font(value)));
        }
        "density" => {
            s.density = value.into();
            restyle = true;
        }
        "palette_style" => {
            s.palette_style = value.into();
            restyle = true;
        }
        "theme_intensity" => {
            s.theme_intensity = number.round().clamp(0., 100.) as i32;
            restyle = true;
        }
        "theme_brightness" => {
            s.theme_brightness = number.round().clamp(0., 100.) as i32;
            restyle = true;
        }
        "tint_background" => {
            s.tint_background = on;
            restyle = true;
        }
        "custom_background" | "custom_surface" | "custom_text" => {
            let v = value.trim();
            let v = match () {
                _ if v.is_empty() || theme::hex(v).is_some() => v.to_owned(),
                _ if theme::hex(&format!("#{v}")).is_some() => format!("#{v}"),
                _ => {
                    say(ui, "Use a colour such as #101418.");
                    return;
                }
            };
            match key {
                "custom_background" => s.custom_background = v,
                "custom_surface" => s.custom_surface = v,
                _ => s.custom_text = v,
            }
            restyle = true;
        }
        "theme" => {
            if let Some(t) = value.parse::<usize>().ok().and_then(|i| built_in_themes().into_iter().nth(i)) {
                t.apply(s);
                crate::columns::recolour(&app.store, &mut app.columns, &s.color_mode, app.system_dark);
                restyle = true;
            }
        }
        "own_theme" => {
            if let Some(t) = value.parse::<usize>().ok().and_then(|i| s.saved_themes.get(i).cloned()) {
                t.apply(s);
                crate::columns::recolour(&app.store, &mut app.columns, &s.color_mode, app.system_dark);
                restyle = true;
            }
        }
        "own_theme_remove" => {
            if let Ok(i) = value.parse::<usize>()
                && i < s.saved_themes.len()
            {
                let gone = s.saved_themes.remove(i);
                say(ui, format!("Removed {}.", gone.name));
            }
        }
        "theme_save" => {
            let name = format!("Look {}", s.saved_themes.len() + 1);
            let t = SavedTheme::from_settings(&name, s);
            s.saved_themes.push(t);
            say(ui, format!("Saved as {name}."));
        }
        "design" => {
            match value {
                "Performance" => return,
                "Rillune" | "Columns" => return crate::columns::turn(ui, app, value == "Columns"),
                _ if crate::outside::quiet() => return,
                "Amp" => app.open_classic = true,
                _ => app.open_full = true,
            }
            s.theme = value.into();
            let _ = slint::quit_event_loop();
        }
        "sidebar" => {
            s.sidebar_expanded = on;
            ui.global::<Nav>().set_sidebar_expanded(on);
        }
        "reduced_motion" => {
            s.reduced_motion = on;
            restyle = true;
        }
        "plain" => {
            app.slim.plain = on;
            app.worn = if crate::follows(app) { app.cover_rgb } else { None };
            app.art_of = None;
            restyle = true;
            app.last_track.clear();
        }
        key if key.starts_with("home-") => {
            let part = &key[5..];
            app.slim.home_hidden.retain(|h| h != part);
            if !on {
                app.slim.home_hidden.push(part.to_owned());
            }
            app.tiles_stale = true;
        }
        "welcome" => {
            open(ui, app, false);
            crate::welcome::open(ui, app);
            return;
        }
        "follow_song" => {
            app.slim.follow_song = on;
            app.worn = if crate::follows(app) { app.cover_rgb } else { None };
            restyle = true;
        }
        "panel" => {
            app.slim.panel = on;
            ui.global::<Nav>().set_panel_shown(on);
        }
        // ---- Sound
        "devices" => {
            app.prefs.devices_open = !app.prefs.devices_open;
            if app.prefs.devices_open {
                app.prefs.devices = audio::devices();
            }
        }
        "device" => {
            s.device = value.into();
            app.prefs.devices_open = false;
            engine = true;
        }
        "remote_host" => s.remote_host = on,
        "exclusive" => {
            s.exclusive = on;
            engine = true;
        }
        "crossfade" => {
            s.crossfade = if number < 0.5 { 0. } else { number.round().clamp(0., 12.) };
            engine = true;
        }
        "autoplay" => s.autoplay = on,
        "automix" => {
            s.automix = on;
            engine = true;
        }
        "normalize" => {
            s.normalize = on;
            engine = true;
        }
        "offline" => {
            s.offline = on;
            engine = true;
        }
        "recommendation" => s.recommendation = value.into(),
        "auto_translate" => {
            s.auto_translate = on;
            app.words.translated = on;
            app.lyric_shown = None;
        }
        "translate_to" => {
            s.translate_to = value.into();
            app.lyric_shown = None;
        }
        "deepl_key" => s.deepl_key = value.trim().into(),
        "lyrics_source" => {
            s.lyrics_source = value.into();
            app.lyric_for.clear();
            app.last_track.clear();
        }
        // ---- Music and services
        "folder" if value == "2" => s.watched.clear(),
        "folder" => later(ui, |ui| ui.global::<Nav>().invoke_import()),
        "server_out" => {
            source::subsonic::sign_out();
            if s.music_source == source::subsonic::SOURCE {
                s.music_source = provider::MUSIC.into();
            }
        }
        "music_source" => {
            s.music_source = value.into();
            app.swapped = false;
            // Picking a source starts it.
            if let Some(info) = plugin::manager().named(value) {
                source_job(app, info.id, false);
            }
        }
        "source" => {
            if let Some(info) = plugin::manager().sources().into_iter().find(|i| i.id == value) {
                match info.state {
                    State::SigningIn => {
                        if let Some(flag) = app.prefs.waits.get(info.id) {
                            flag.store(1, Ordering::Relaxed);
                        }
                    }
                    State::Ready => {
                        if let Err(e) = plugin::manager().logout(info.id) {
                            say(ui, e.to_string());
                        }
                    }
                    State::NotStarted => source_job(app, info.id, false),
                    State::SignedOut | State::Failed(_) => source_job(app, info.id, true),
                }
            }
        }
        "look_up" => {
            s.look_up = on;
        }
        "best_copy" => {
            s.best_copy = on;
            engine = true;
        }
        "quality" => {
            s.quality = value.into();
            engine = true;
        }
        "import" => {
            open(ui, app, false);
            later(ui, |ui| ui.global::<Nav>().invoke_import());
            return;
        }
        "discord" | "discord_show_artist" => {
            if key == "discord" {
                s.discord_presence = on;
            } else {
                s.discord_show_artist = on;
            }
            crate::configure_discord(app);
        }
        "lastfm_connect" => desk::lastfm_press(app),
        "tidal" => {
            tidal(ui, app, if value.is_empty() { "in" } else { value });
            return;
        }
        // Something else is being typed: what was wrong with the last one is not wrong with this.
        "tidal_client_typed" => {
            app.prefs.tidal_client_note = "";
            fill(ui, app);
            return;
        }
        "tidal_client" | "tidal_client_default" => {
            tidal_client(ui, app, (key == "tidal_client").then_some(value));
            return;
        }
        "lastfm_scrobble" => s.lastfm_scrobble = on,
        "lastfm_key" | "lastfm_secret" => {
            *(if key == "lastfm_key" { &mut s.lastfm_key } else { &mut s.lastfm_secret }) = value.trim().into();
            desk::account(app);
        }
        "clear" => {
            let q = app.engine.state().queue;
            let keep: Vec<String> = q.tracks.iter().skip(q.current.unwrap_or(0)).take(3).map(|t| t.id.clone()).collect();
            let freed = storage::clear(&rillune_core::store::data_dir(), storage::Kind::from_name(value), &keep);
            app.prefs.used = None;
            say(ui, format!("{} cleared.", storage::size(freed)));
        }
        "cookies" => {
            s.cookies = value.into();
            engine = true;
        }
        "cache" => {
            s.cache_mib = value.parse().unwrap_or(512);
            engine = true;
        }
        "decks" => {
            crate::go(ui, app, crate::View { page: crate::Page::Decks, collection: None });
            return;
        }
        "downloads" => ask(app, "Where downloads go", true, |app, path| app.settings.downloads = path),
        "tool" if value == "2" => ask(app, "yt-dlp", false, |app, path| app.settings.yt_dlp = path),
        "tool" => ask(app, "FFmpeg", false, |app, path| app.settings.ffmpeg = path),
        "tools" => fetch_tools(app, true),
        // ---- Shortcuts and About
        "global_shortcuts" => {
            s.global_shortcuts = on;
            desk::apply_hotkeys(app);
        }
        "keep_in_tray" => s.keep_in_tray = on,
        "auto_update" => s.auto_update = on,
        "update" => match &app.prefs.update {
            Update::Checking => {}
            Update::Idle | Update::Latest | Update::Soon(_) | Update::Failed(_, None) => updating::check(app, true),
            _ => updating::open(ui, app),
        },
        // For the pictures alone.
        "update-picture" if std::env::var_os("RILLUNE_SLIM_SHOTS").is_some() => updating::pictured(ui, app, number as i32),
        _ => return,
    }
    app.transfers.configure(crate::saving::place(app));
    basics(ui, app);
    if restyle {
        crate::dress(ui, app);
        // The mixes' covers are drawn in the accent.
        app.home.forget_art();
        if app.view.page == crate::Page::Home {
            crate::home::load(ui, app);
        }
    }
    if key == "remote_host" {
        // The way for phones opens or closes with it.
        crate::steer::apply(ui, app);
    }
    if engine {
        rillune_core::better::set(app.settings.best_copy);
        let _ = app.engine.send(Command::Settings(app.settings.clone()));
    }
    app.save();
    basics(ui, app);
    fill(ui, app);
}

/// The listener's own music server, asked away from the window.
pub(crate) fn server(ui: &AppWindow, app: &mut App, url: &str, user: &str, password: &str) {
    if app.prefs.server_busy {
        return;
    }
    app.prefs.server_busy = true;
    app.prefs.server_note.clear();
    let (url, user, password) = (url.to_owned(), user.to_owned(), password.to_owned());
    app.prefs.away(move || {
        let answer = source::subsonic::sign_in(&url, &user, &password).map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            app.prefs.server_busy = false;
            match answer {
                Ok(_) => say(ui, "Your music server is connected."),
                Err(e) => app.prefs.server_note = e,
            }
        })
    });
    fill(ui, app);
}

/// What is left of a sign-in that waits, as `9:41`.
fn time_left(waited: std::time::Duration) -> String {
    let left = source::tidal::WAIT.saturating_sub(waited).as_secs();
    format!("{}:{:02}", left / 60, left % 60)
}

/// The client ID typed in its box, or the build's own again (None). A wrong one is said under
/// its name and changes nothing; another one than was in use signs out of TIDAL, whose tokens
/// belong to the ID they were given to, and asks for a new sign-in.
fn tidal_client(ui: &AppWindow, app: &mut App, typed: Option<&str>) {
    let data = rillune_core::store::data_dir();
    let was_in = source::tidal::signed_in();
    let changed = match typed {
        Some(typed) => match source::tidal::configure(&data, &mut app.settings, typed) {
            Ok(changed) => changed,
            Err(why) => {
                app.prefs.tidal_client_note = why;
                fill(ui, app);
                return;
            }
        },
        None => source::tidal::restore_default(&data, &mut app.settings),
    };
    app.prefs.tidal_client_note = "";
    if changed {
        // Whatever sign-in was waiting is of the old ID.
        app.prefs.tidal_try += 1;
        app.prefs.tidal_busy = false;
        app.prefs.tidal_note.clear();
        ui.global::<Prefs>().set_tidal_paste(shared(""));
        tidal_left(ui, app);
    }
    app.save();
    ui.global::<Prefs>().set_tidal_client(shared(&app.settings.tidal_client));
    let done = if typed.is_some() { "Client ID saved." } else { "Back to the default client ID." };
    match () {
        _ if source::tidal::client_id(&app.settings.tidal_client).is_none() => say(ui, "Client ID removed. This build has none of its own."),
        _ if changed && was_in => say(ui, format!("{done} Sign in to TIDAL again.")),
        _ => say(ui, done),
    }
    fill(ui, app);
}

/// Nobody is signed in to TIDAL any more: the search goes back to YouTube Music, with what was
/// typed, TIDAL leaves the picker beside it, and Home shows nothing of theirs.
fn tidal_left(ui: &AppWindow, app: &mut App) {
    if app.settings.music_source == source::tidal::SOURCE {
        app.settings.music_source = provider::MUSIC.into();
        app.save();
        crate::searched_anew(ui, app);
    } else {
        sources(ui, app);
    }
    app.home.tidal_changed();
}

/// TIDAL: signing in on TIDAL's own page, signing out, or going on with what the listener
/// carried back from the browser.
///
/// The browser answers to Rillune by itself when TIDAL can reach it, which is the usual case.
/// Very often it cannot: TIDAL sends the browser to an address with no page behind it, and the
/// listener stands in front of a page that cannot be found with the answer still sitting in the
/// address bar. That is why the row keeps a box for the address and waits long enough for the
/// sign-in to be finished by hand — see `tidal_paste`, and the note the row says while waiting.
pub(crate) fn tidal(ui: &AppWindow, app: &mut App, what: &str) {
    let data = rillune_core::store::data_dir();
    if what == "open" {
        // The browser did not come, or came and the listener wants another look at the page.
        if let Some(page) = source::tidal::sign_in_page() {
            crate::outside::open(&page);
            say(ui, "TIDAL's page opened again.");
        }
        return;
    }
    if what == "out" {
        source::tidal::Account::forget(&data);
        app.prefs.tidal_note.clear();
        tidal_left(ui, app);
        say(ui, "Signed out of TIDAL.");
        fill(ui, app);
        return;
    }
    let Some(client) = source::tidal::client_id(&app.settings.tidal_client) else {
        app.prefs.tidal_note = source::tidal::MISSING.into();
        fill(ui, app);
        return;
    };
    if app.prefs.tidal_busy {
        // Started over. TIDAL gives one code per sign-in and it is spent once used or a few
        // minutes gone by, so a fresh sign-in is the only way to a fresh code.
        source::tidal::cancel_sign_in();
    }
    app.prefs.tidal_try += 1;
    let attempt = app.prefs.tidal_try;
    app.prefs.tidal_busy = true;
    app.prefs.tidal_note.clear();
    ui.global::<Prefs>().set_tidal_paste(shared(""));
    // The browser is opened here, on the window's own thread, rather than on the thread that
    // waits: the row can then offer the page again the moment it says it is waiting.
    source::tidal::begin_sign_in(&client, source::tidal::DESKTOP_REDIRECT, |url| crate::outside::open(url));
    app.prefs.away(move || {
        let answer = source::tidal::wait_for_sign_in(&data).map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            if app.prefs.tidal_try != attempt {
                // A sign-in started over, or one finished from the box, answers for this too.
                return;
            }
            app.prefs.tidal_busy = false;
            ui.global::<Prefs>().set_tidal_paste(shared(""));
            match answer {
                Ok(_) => {
                    // What went wrong on the way, with an address that was pasted, is over.
                    app.prefs.tidal_note.clear();
                    app.home.tidal_changed();
                    say(ui, "Signed in to TIDAL.");
                }
                Err(e) => app.prefs.tidal_note = e,
            }
            fill(ui, app);
        })
    });
    fill(ui, app);
}

/// TIDAL signed the listener out by itself (the sign-in was taken back, or a renewal refused):
/// the search goes back to YouTube Music, whichever service it was on it is said, and the row
/// in Settings says why. A sign-in that only could not be renewed just now is said there too.
pub(crate) fn tidal_gone(ui: &AppWindow, app: &mut App) {
    let trouble = source::tidal::trouble();
    let new = trouble != app.prefs.tidal_trouble;
    if new {
        app.prefs.tidal_trouble = trouble;
    }
    if app.prefs.tidal_busy || source::tidal::signed_in() {
        if new {
            fill(ui, app);
        }
        return;
    }
    let ended = new && app.prefs.tidal_trouble == Some(source::tidal::Trouble::Ended);
    if !ended && app.settings.music_source != source::tidal::SOURCE {
        return;
    }
    if ended {
        // Nothing said before is in front of why.
        app.prefs.tidal_note.clear();
    }
    tidal_left(ui, app);
    if source::tidal::OFFERED {
        say(ui, "TIDAL signed you out. Sign in again under Settings, Music and services.");
    }
    fill(ui, app);
}

/// The address the listener copied out of the browser's bar, which finishes the sign-in waiting
/// for it. Exchanged away from the window, because it is TIDAL answering and not the browser.
pub(crate) fn tidal_paste(ui: &AppWindow, app: &mut App, link: &str) {
    if !app.prefs.tidal_busy {
        app.prefs.tidal_note = "No sign-in is waiting. Press Sign in, sign in on TIDAL's page, and paste the address afterwards.".into();
        fill(ui, app);
        return;
    }
    let data = rillune_core::store::data_dir();
    let link = link.trim().to_owned();
    let attempt = app.prefs.tidal_try;
    app.prefs.away(move || {
        let answer = source::tidal::paste_sign_in(&data, &link).map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            if app.prefs.tidal_try != attempt {
                return;
            }
            match answer {
                Ok(_) => {
                    // Emptying the box and moving on from this sign-in: the browser's own page
                    // may still be on its way, and it would say the same thing twice.
                    app.prefs.tidal_try += 1;
                    app.prefs.tidal_busy = false;
                    app.prefs.tidal_note.clear();
                    ui.global::<Prefs>().set_tidal_paste(shared(""));
                    app.home.tidal_changed();
                    say(ui, "Signed in to TIDAL.");
                }
                // Refused: the box keeps what was pasted, and the wait goes on, so a listener
                // can look at the address and try it again.
                Err(e) => app.prefs.tidal_note = e,
            }
            fill(ui, app);
        })
    });
}

/// A file or a folder, asked for away from the window.
fn ask(app: &App, title: &'static str, folder: bool, take: fn(&mut App, String)) {
    app.prefs.away(move || {
        let dialog = crate::outside::Dialog::new().set_title(title);
        let chosen = if folder { dialog.pick_folder() } else { dialog.pick_file() };
        Box::new(move |_, app| {
            if let Some(path) = chosen {
                take(app, path.to_string_lossy().into_owned());
                app.save();
                let _ = app.engine.send(Command::Settings(app.settings.clone()));
            }
        })
    });
}

struct Speaker {
    id: &'static str,
    sender: mpsc::Sender<Done>,
}
impl plugin::LoginHost for Speaker {
    fn open(&self, url: &str) {
        // Only a page: nothing a source says may start a program.
        if url.starts_with("https://") || url.starts_with("http://") {
            crate::outside::open(url);
        }
    }
    fn say(&self, text: &str) {
        let (id, text) = (self.id, text.chars().take(200).collect::<String>());
        let _ = self.sender.send(Box::new(move |_, app: &mut App| {
            app.prefs.said.insert(id, text);
        }));
        crate::wake();
    }
}

fn source_job(app: &mut App, id: &'static str, login: bool) {
    let flag = Arc::new(AtomicU64::new(0));
    app.prefs.waits.insert(id, flag.clone());
    let speaker = Speaker { id, sender: app.prefs.sender.clone() };
    app.prefs.away(move || {
        let sources = plugin::manager();
        let done = if login { sources.login(id, &speaker, &Ticket::from_flag(flag, 0)) } else { sources.select(id) };
        let problem = done.err().map(|e| e.to_string());
        Box::new(move |ui, app| {
            app.prefs.waits.remove(id);
            app.prefs.said.remove(id);
            if let Some(e) = problem {
                say(ui, e);
            }
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_a_kind_the_window_draws_and_a_name() {
        let s = Settings { saved_themes: vec![SavedTheme::default()], ..Settings::default() };
        let kinds = ["switch", "pick", "button", "field", "slider", "accents", "designs", "themes", "own-themes"];
        for (title, rows) in look_page(&s, &Default::default(), true) {
            assert!(!rows.is_empty(), "{title}");
            for r in rows {
                assert!(kinds.contains(&r.kind.as_str()), "{} {}", r.kind, r.label);
                assert!(!r.label.is_empty() || r.kind == "own-themes");
                assert!(!r.key.is_empty());
            }
        }
        assert!(look_page(&s, &Default::default(), false).len() < look_page(&s, &Default::default(), true).len());
    }

    #[test]
    fn mixing_is_found_by_what_people_call_it() {
        for word in ["automix", "mix", "dj", "crossfade", "transition", "blend"] {
            assert!(["automix", "crossfade"].iter().all(|key| also(key).split(' ').any(|w| w == word)), "{word}");
        }
    }

    #[test]
    fn what_is_chosen_is_one_of_the_choices() {
        for mode in ["", "Dark", "Light", "System", "nonsense"] {
            let s = Settings { color_mode: mode.into(), corner_style: mode.into(), density: mode.into(), ..Settings::default() };
            for (_, rows) in look_page(&s, &Default::default(), true) {
                for r in rows.iter().filter(|r| r.kind == "pick") {
                    assert!(r.options.iter().any(|o| o.value == r.value), "{} = {}", r.label, r.value);
                }
            }
        }
    }
}
