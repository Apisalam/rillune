use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Somebody a song is credited to, and the service's id of their page. Without an id they
/// have no page there, and are looked up by name.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Credit {
    pub name: String,
    pub id: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
    pub location: String,
    pub cover: Option<PathBuf>,
    pub thumbnail: String,
    pub duration: f64,
    pub codec: String,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub liked: bool,
    pub blocked: bool,
    pub plays: u32,
    pub skips: u32,
    pub modified: u64,
    /// The id the service itself uses: a YouTube video id.
    pub source_id: String,
    /// The service's id for the artist and the record, so their pages can open.
    pub artist_id: String,
    pub album_id: String,
    /// Everybody the song is credited to, in order, when there is more than one of them.
    /// Read it through `credited`, which also knows a song by one artist.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub credits: Vec<Credit>,
    /// The recording's ISRC, when the service names it; the surest way to find the
    /// same recording on another service.
    pub isrc: String,
    pub explicit: bool,
    /// The best quality the service offers this recording in, as it names it
    /// (`LOSSLESS`, `HI_RES_LOSSLESS`).
    pub quality: String,
    /// Where the audio really comes from, when that is not the service the song was
    /// found on: a Spotify song plays from YouTube Music.
    pub plays_from: String,
    /// Where a provider says the audio is, for as long as it is played. Never saved:
    /// the address may carry a sign-in.
    #[serde(skip)]
    pub stream: Option<crate::source::RemoteStream>,
    /// The service lists it and says in the same breath that it cannot be played here.
    #[serde(skip)]
    pub grey: bool,
}
/// Letters that only dress up as others, as uploaders like them ("mathematical" ones, wide
/// ones), as the letters they are: few typefaces have them, and no search finds them.
pub fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            let n = c as u32;
            let as_is = match n {
                0x1D400..=0x1D6A3 => Some(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"[((n - 0x1D400) % 52) as usize] as char),
                0x1D7CE..=0x1D7FF => char::from_digit((n - 0x1D7CE) % 10, 10),
                0xFF01..=0xFF5E => char::from_u32(n - 0xFEE0),
                _ => None,
            };
            as_is.unwrap_or(c)
        })
        .collect()
}
impl Track {
    /// Everybody the song is credited to, each with the page their name leads to. A song
    /// that only has one line of names is not cut at its commas: "Tyler, The Creator" is one.
    pub fn credited(&self) -> Vec<Credit> {
        if !self.credits.is_empty() {
            return self.credits.clone();
        }
        if self.artist.trim().is_empty() {
            return Vec::new();
        }
        vec![Credit { name: self.artist.clone(), id: self.artist_id.clone() }]
    }
    pub fn local(path: &Path) -> anyhow::Result<Self> {
        use lofty::{
            file::{AudioFile, TaggedFileExt},
            tag::Accessor,
        };
        let path = path.canonicalize()?;
        anyhow::ensure!(
            path.is_file() && supported(&path),
            "Unsupported local audio file"
        );
        let file = crate::outside::tags(&path);
        let properties = file.as_ref().map(|f| f.properties());
        let tag = file
            .as_ref()
            .and_then(|f| f.primary_tag().or_else(|| f.first_tag()));
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut track = Self {
            id: digest(path.to_string_lossy().as_bytes()),
            title: tag
                .and_then(|t| t.title())
                .map(|v| v.into_owned())
                .unwrap_or_else(|| name.into_owned()),
            artist: tag
                .and_then(|t| t.artist())
                .map(|v| v.into_owned())
                .unwrap_or_default(),
            album: tag
                .and_then(|t| t.album())
                .map(|v| v.into_owned())
                .unwrap_or_default(),
            source: "Local".into(),
            location: path.to_string_lossy().into_owned(),
            duration: properties.map_or(0., |p| p.duration().as_secs_f64()),
            bitrate: properties
                .and_then(|p| p.audio_bitrate())
                .unwrap_or_default(),
            sample_rate: properties.and_then(|p| p.sample_rate()).unwrap_or_default(),
            bit_depth: properties.and_then(|p| p.bit_depth()).unwrap_or_default(),
            codec: path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase(),
            modified: modified(&path),
            ..Self::default()
        };
        if track.title.trim().is_empty() {
            track.title = "Untitled".into();
        }
        Ok(track)
    }
    pub fn is_local(&self) -> bool {
        self.source == "Local"
    }
    /// The badge for a song found on one service and played from another:
    /// "Spotify · YouTube Music". Empty when the two are the same.
    pub fn provenance(&self) -> String {
        if self.plays_from.is_empty() || self.plays_from == self.source {
            String::new()
        } else {
            format!("{} \u{b7} {}", self.source, self.plays_from)
        }
    }
    pub fn description(&self) -> String {
        let mut parts = vec![self.source.clone()];
        if !self.codec.is_empty() {
            parts.push(self.codec.clone());
        }
        if self.bitrate > 0 {
            parts.push(format!("{} kbps", self.bitrate));
        }
        if self.sample_rate > 0 {
            parts.push(format!("{:.1} kHz", self.sample_rate as f32 / 1000.));
        }
        if self.bit_depth > 0 {
            parts.push(format!("{} bit", self.bit_depth));
        }
        parts.join(" · ")
    }
}
pub fn digest(value: &[u8]) -> String {
    format!("{:x}", Sha256::digest(value))
}
pub fn modified(path: &Path) -> u64 {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |t| t.as_secs())
}
pub fn supported(path: &Path) -> bool {
    path.extension().and_then(|v| v.to_str()).is_some_and(|v| {
        matches!(
            v.to_ascii_lowercase().as_str(),
            "flac"
                | "mp3"
                | "wav"
                | "m4a"
                | "aac"
                | "ogg"
                | "opus"
                | "aiff"
                | "aif"
                | "alac"
                | "mp4"
                | "wma"
        )
    })
}

/// A settings file written before these knobs existed gets Riff's own numbers.
fn riff_intensity() -> i32 {
    85
}
fn riff_brightness() -> i32 {
    20
}
/// Riff leaves its karaoke visualizer switches on and its bars at 85%.
fn shown_by_default() -> bool {
    true
}
fn riff_viz_opacity() -> i32 {
    crate::theme::VIZ_OPACITY_DEFAULT
}
fn riff_bar_viz_opacity() -> i32 {
    crate::theme::PANEL_VIZ_OPACITY_DEFAULT
}
fn riff_viz_sens() -> i32 {
    crate::theme::PANEL_VIZ_SENS_DEFAULT
}
fn riff_viz_smooth() -> i32 {
    crate::theme::PANEL_VIZ_SMOOTH_DEFAULT
}

/// Nothing has been remembered about the window yet.
fn riff_window_bounds() -> [f32; 4] {
    [0., 0., 0., 0.]
}
fn riff_sort() -> String {
    "Title".into()
}
fn riff_viz_style() -> String {
    "bars".into()
}

/// A saved shape for the sound: the effects and the ten bands together.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub speed: f32,
    pub pitch: f32,
    pub reverb: f32,
    pub echo: f32,
    pub distortion: f32,
    pub eq: [f32; 10],
    /// Where the echo, the reverb and the drive work, in hertz.
    #[serde(default = "every_range")]
    pub ranges: [[f32; 2]; 3],
}
fn every_range() -> [[f32; 2]; 3] {
    [crate::dsp::ALL_HZ; 3]
}
impl Preset {
    fn new(name: &str, speed: f32, pitch: f32, reverb: f32, echo: f32, distortion: f32) -> Self {
        Self {
            name: name.into(),
            speed,
            pitch,
            reverb,
            echo,
            distortion,
            eq: [0.; 10],
            ranges: every_range(),
        }
    }
}
/// A whole look in one record: mode, accent, palette, surfaces and shape. Saved,
/// shared as a JSON file, and applied in one press.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTheme {
    pub name: String,
    pub color_mode: String,
    pub accent: String,
    pub palette_style: String,
    pub intensity: i32,
    pub brightness: i32,
    pub tint_background: bool,
    pub background: String,
    pub surface: String,
    pub text: String,
    pub corner_style: String,
    pub density: String,
}
impl Default for SavedTheme {
    fn default() -> Self {
        Self {
            name: "Theme".into(),
            color_mode: "Dark".into(),
            accent: "#5247D1".into(),
            palette_style: "classic".into(),
            intensity: 85,
            brightness: 20,
            tint_background: false,
            background: String::new(),
            surface: String::new(),
            text: String::new(),
            corner_style: "Soft".into(),
            density: "Comfortable".into(),
        }
    }
}
impl SavedTheme {
    /// The look the settings describe right now, under a name.
    pub fn from_settings(name: &str, s: &Settings) -> Self {
        Self {
            name: name.into(),
            color_mode: s.color_mode.clone(),
            accent: s.accent.clone(),
            palette_style: s.palette_style.clone(),
            intensity: s.theme_intensity,
            brightness: s.theme_brightness,
            tint_background: s.tint_background,
            background: s.custom_background.clone(),
            surface: s.custom_surface.clone(),
            text: s.custom_text.clone(),
            corner_style: s.corner_style.clone(),
            density: s.density.clone(),
        }
    }
    /// Put this look into the settings.
    pub fn apply(&self, s: &mut Settings) {
        s.color_mode = self.color_mode.clone();
        s.accent = self.accent.clone();
        s.palette_style = self.palette_style.clone();
        s.theme_intensity = self.intensity.clamp(0, 100);
        s.theme_brightness = self.brightness.clamp(0, 100);
        s.tint_background = self.tint_background;
        s.custom_background = self.background.clone();
        s.custom_surface = self.surface.clone();
        s.custom_text = self.text.clone();
        s.corner_style = self.corner_style.clone();
        s.density = self.density.clone();
    }
}
/// The themes that ship: generated palettes and hand-picked surfaces, dark and light.
pub fn built_in_themes() -> Vec<SavedTheme> {
    #[allow(clippy::too_many_arguments)]
    fn t(name: &str, mode: &str, accent: &str, style: &str, intensity: i32, brightness: i32, bg: &str, surface: &str, text: &str) -> SavedTheme {
        SavedTheme {
            name: name.into(),
            color_mode: mode.into(),
            accent: accent.into(),
            palette_style: style.into(),
            intensity,
            brightness,
            background: bg.into(),
            surface: surface.into(),
            text: text.into(),
            ..SavedTheme::default()
        }
    }
    vec![
        t("Rillune Night", "Dark", "#5247D1", "classic", 85, 20, "", "", ""),
        t("Paper", "Light", "#5247D1", "tonal-spot", 70, 60, "", "", ""),
        t("Pure Black", "Dark", "#8AB4F8", "neutral", 40, 0, "#000000", "#0B0B0D", "#EDEDED"),
        t("Arctic", "Dark", "#88C0D0", "classic", 60, 20, "#2E3440", "#3B4252", "#ECEFF4"),
        t("Dusk Rose", "Dark", "#EBBCBA", "classic", 70, 20, "#191724", "#1F1D2E", "#E0DEF4"),
        t("Forest", "Dark", "#7FB069", "expressive", 85, 25, "", "", ""),
        t("Sunset", "Dark", "#FF8A65", "vibrant", 90, 25, "", "", ""),
        t("Oat Milk", "Light", "#8839EF", "classic", 70, 60, "#EFF1F5", "#E6E9EF", "#4C4F69"),
    ]
}
/// Riff's own presets. Speed and pitch share the playback rate in this engine, so a
/// preset that raises one raises the other, as a record played faster does.
/// The built-in presets, and after them the listener's own.
pub fn all_presets(s: &Settings) -> Vec<Preset> {
    built_in_presets().into_iter().chain(s.presets.iter().cloned()).collect()
}
pub fn built_in_presets() -> Vec<Preset> {
    let mut bass = Preset::new("Bass boost", 1., 0., 0., 0., 0.);
    bass.eq = [6., 5., 3.5, 1.5, 0., 0., 0., 0., 0., 0.];
    let mut vocal = Preset::new("Vocal clarity", 1., 0., 0., 0., 0.);
    vocal.eq = [-2., -1.5, -1., 0., 1.5, 3., 3.5, 2.5, 1., 0.];
    vec![
        Preset::new("Default", 1., 0., 0., 0., 0.),
        // Up with the speed, as a faster record goes: 12 log2(1.25) semitones.
        Preset::new("Speed up", 1.25, 3.86, 0., 0., 0.),
        // Down with the speed, as a slowed record goes: 12 log2(0.85) semitones.
        Preset::new("Slowed + reverb", 0.85, -2.81, 0.45, 0., 0.),
        Preset::new("Nightcore", 1.12, 2., 0., 0., 0.),
        Preset::new("Distortion", 1., 0., 0., 0., 0.45),
        bass,
        vocal,
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The window Rillune opens in: "full" or "slim". Classic is the theme of its own.
    pub edition: String,
    pub theme: String,
    pub accent: String,
    /// Where the window last was: x, y, width, height. All four at zero means
    /// nothing has been remembered, and the window opens centred at its default.
    #[serde(default = "riff_window_bounds")]
    pub window: [f32; 4],
    /// Riff's own sort menu offers manual order, date added in both directions and
    /// title; the order a listener left the library in is worth keeping.
    #[serde(default = "riff_sort")]
    pub sort: String,
    /// `riff_viz_style`. Riff starts on `bars` and moves to `wave` when the older
    /// `riff_viz_connected` flag was left on; `swift` needs a canvas and falls back.
    #[serde(default = "riff_viz_style")]
    pub viz_style: String,
    /// Riff stores the Material palette style under `riff_palette_style` and
    /// its default is `classic`.
    pub palette_style: String,
    /// `riff_theme_intensity`, 0 to 100. It scales the colour of every derived
    /// token, and under 8 the whole palette turns gray.
    #[serde(default = "riff_intensity")]
    pub theme_intensity: i32,
    /// `riff_theme_brightness`, 0 to 100, which lifts or sinks the surface ladder.
    #[serde(default = "riff_brightness")]
    pub theme_brightness: i32,
    /// `riff_adv_intensity_bg`, off by default: tint the surfaces with the accent
    /// at the strength the intensity knob asks for.
    #[serde(default)]
    pub tint_background: bool,
    /// `riff_tvk_visualizer`: the bars behind the karaoke words, on unless a person
    /// switches them off.
    #[serde(default = "shown_by_default")]
    pub karaoke_visualizer: bool,
    /// `riff_tvk_visualizer_lyrics`: the bars stay up while the words are showing.
    #[serde(default = "shown_by_default")]
    pub karaoke_visualizer_lyrics: bool,
    /// `riff_bar_viz_opacity`, 5 to 85 percent; the bars behind the now playing
    /// panel start at 22.
    #[serde(default = "riff_bar_viz_opacity")]
    pub panel_viz_opacity: i32,
    /// `riff_viz_sens`, 20 to 250 percent; 100 leaves a reading as it was measured.
    #[serde(default = "riff_viz_sens")]
    pub panel_viz_sens: i32,
    /// `riff_viz_smooth`, 0 to 90 in fives; 55 is how much of last frame a bar keeps.
    #[serde(default = "riff_viz_smooth")]
    pub panel_viz_smooth: i32,
    /// `riff_tvk_visualizer_opacity`, 10 to 100 percent; Riff starts at 85.
    #[serde(default = "riff_viz_opacity")]
    pub karaoke_visualizer_opacity: i32,
    /// Where a search looks first. Riff links every YouTube song id to
    /// `music.youtube.com`, so Rillune opens on the Music shelf and keeps plain
    /// YouTube, SoundCloud and the local library behind it.
    pub music_source: String,
    pub mode: String,
    /// Riff keeps the sidebar as an 84 pixel icon rail and widens it to 296
    /// pixels when the library is expanded.
    pub sidebar_expanded: bool,
    /// Riff's `--right-panel-width`, in pixels.
    pub right_panel_width: f32,
    pub reduced_motion: bool,
    pub volume: f32,
    pub crossfade: f32,
    /// Songs are mixed into each other as a DJ would, where they fit (`mix`).
    pub automix: bool,
    pub speed: f32,
    /// Speed and pitch move together, as on a turntable.
    pub link_pitch: bool,
    /// The listener has touched the speed or the pitch since they became one control.
    pub pitch_chosen: bool,
    /// Decibels before the equaliser, down or up.
    pub preamp: f32,
    /// From -1, all on the left, to 1, all on the right.
    pub balance: f32,
    /// Seconds the sleep timer takes to fade the music out.
    pub sleep_fade: f64,
    pub pitch: f32,
    pub reverb: f32,
    pub echo: f32,
    pub distortion: f32,
    /// Where the echo, the reverb and the drive work, in hertz.
    pub ranges: [[f32; 2]; 3],
    pub eq: [f32; 10],
    pub quality: String,
    pub device: String,
    pub autoplay: bool,
    /// Rillune on a phone on this network may steer this computer, once allowed with a code.
    pub remote_host: bool,
    pub offline: bool,
    pub recommendation: String,
    pub yt_dlp: String,
    pub ffmpeg: String,
    /// A browser whose saved sign-in the tools may read when a service refuses
    /// anonymous listeners. Empty means no sign-in is offered.
    #[serde(default)]
    pub cookies: String,
    pub soundcloud_client: String,
    pub first_run: bool,
    /// Play a streamed song from the best copy there is: the listener's own file,
    /// their music server.
    pub best_copy: bool,
    /// Looks up on MusicBrainz what the listener's own files do not say about themselves.
    pub look_up: bool,
    pub lyrics_offset: f64,
    /// The words of these songs arrive early or late at the source: seconds to add, per song.
    pub lyrics_offsets: std::collections::BTreeMap<String, f64>,
    /// Riff's `riff_lyrics_source`: `auto` asks every lyrics service in turn and
    /// stops at the first with timed lines; a service's key asks only that one.
    pub lyrics_source: String,
    /// The language the lyrics are translated into, as a code (`en`, `ar`).
    pub translate_to: String,
    /// Translate every song's lyrics as soon as they arrive, not only on request.
    pub auto_translate: bool,
    /// A DeepL API key. Without one, Google Translate's free endpoint is used.
    pub deepl_key: String,
    pub cache_mib: u64,
    /// Folders whose new songs come into the library by themselves.
    pub watched: Vec<String>,
    pub downloads: String,
    pub blocked_artists: Vec<String>,
    /// The knobs Riff keeps on the karaoke surface itself: how large the words
    /// are as a percentage, how heavy, how far apart the lines sit, which way
    /// they are aligned and which animation brings them in.
    pub karaoke_size: f32,
    pub karaoke_weight: f32,
    pub karaoke_gap: f32,
    pub karaoke_align: String,
    pub karaoke_anim: String,
    /// The classic skin's spectrum, which a click turns off.
    pub amp_analyzer: bool,
    /// Sound presets the listener saved, after the built-in ones.
    pub presets: Vec<Preset>,
    /// Dark, Light, or System (follow the desktop).
    pub color_mode: String,
    /// The listener's own surface colours as hex, each empty for the generated one.
    pub custom_background: String,
    pub custom_surface: String,
    pub custom_text: String,
    /// Sharp, Soft or Round corners.
    pub corner_style: String,
    /// Compact, Comfortable or Spacious rows.
    pub density: String,
    /// Themes the listener saved or imported, after the built-in ones.
    pub saved_themes: Vec<SavedTheme>,
    /// Keep songs at an even loudness: Riff's normaliser, towards -17 dB with at
    /// most 9 dB of gain either way and a limiter after it.
    pub normalize: bool,
    /// Discord Rich Presence. Off until the listener switches it on, and nothing is
    /// said to Discord while the application ID below is empty.
    pub discord_presence: bool,
    /// The listener's own Discord application ID. Riff's is Riff's.
    pub discord_app_id: String,
    /// "Listening to <artist>" in the member list rather than "Listening to Rillune".
    #[serde(default = "shown_by_default")]
    pub discord_show_artist: bool,
    /// The listener's own Last.fm API account. The session key it opens is kept in the
    /// data folder, not here.
    pub lastfm_key: String,
    pub lastfm_secret: String,
    /// A client ID of one's own from developer.tidal.com, for a build without Rillune's.
    /// Not a secret: TIDAL's sign-in for apps has none.
    #[serde(default)]
    pub tidal_client: String,
    #[serde(default = "shown_by_default")]
    pub lastfm_scrobble: bool,
    /// Closing the window leaves the player in the tray. Riff does this on Windows.
    /// Off unless asked for, under a key of its own: earlier versions stored it as on
    /// for everyone, so closing the window left a process nobody had asked for.
    pub keep_in_tray: bool,
    /// Ctrl+Shift with Space and the arrows, from anywhere on the desktop.
    pub global_shortcuts: bool,
    /// Look for a new release on GitHub twice a day.
    #[serde(default = "shown_by_default")]
    pub auto_update: bool,
    /// The Unix second of the last look for a release.
    pub update_checked: i64,
    /// The last look at all, and how many in a row have failed since the last one that worked.
    pub update_tried: i64,
    pub update_misses: u32,
    /// A version the listener chose to skip; it is not offered again.
    pub update_skipped: String,
    /// Windows: take the output device for Rillune alone (WASAPI exclusive mode), at
    /// each song's own rate when the device takes it, so nothing resamples or mixes
    /// the sound. Other apps go quiet on that device meanwhile.
    pub exclusive: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            edition: String::new(),
            theme: "Dark".into(),
            accent: "#5247D1".into(),
            window: [0., 0., 0., 0.],
            sort: "Title".into(),
            viz_style: "bars".into(),
            palette_style: "classic".into(),
            theme_intensity: 85,
            theme_brightness: 20,
            tint_background: false,
            panel_viz_opacity: crate::theme::PANEL_VIZ_OPACITY_DEFAULT,
            panel_viz_sens: crate::theme::PANEL_VIZ_SENS_DEFAULT,
            panel_viz_smooth: crate::theme::PANEL_VIZ_SMOOTH_DEFAULT,
            karaoke_visualizer: true,
            karaoke_visualizer_lyrics: true,
            karaoke_visualizer_opacity: crate::theme::VIZ_OPACITY_DEFAULT,
            music_source: crate::provider::MUSIC.into(),
            mode: "Modern".into(),
            sidebar_expanded: true,
            right_panel_width: crate::theme::RIGHT_PANEL,
            reduced_motion: false,
            volume: 0.65,
            crossfade: 3.,
            automix: false,
            speed: 1.,
            link_pitch: true,
            pitch_chosen: false,
            preamp: 0.,
            balance: 0.,
            sleep_fade: 10.,
            pitch: 0.,
            reverb: 0.,
            echo: 0.,
            distortion: 0.,
            ranges: every_range(),
            eq: [0.; 10],
            quality: "Medium".into(),
            device: String::new(),
            autoplay: true,
            remote_host: false,
            offline: false,
            recommendation: "Balanced".into(),
            yt_dlp: String::new(),
            ffmpeg: String::new(),
            cookies: String::new(),
            soundcloud_client: String::new(),
            first_run: true,
            best_copy: true,
            look_up: true,
            lyrics_offset: 0.,
            lyrics_offsets: Default::default(),
            lyrics_source: crate::lyrics::AUTO.into(),
            translate_to: "en".into(),
            auto_translate: false,
            deepl_key: String::new(),
            cache_mib: 512,
            watched: Vec::new(),
            downloads: String::new(),
            blocked_artists: Vec::new(),
            karaoke_size: crate::theme::KARAOKE_SIZE_DEFAULT,
            karaoke_weight: crate::theme::KARAOKE_WEIGHT_DEFAULT,
            karaoke_gap: crate::theme::KARAOKE_LINE_GAP,
            karaoke_align: "Center".into(),
            karaoke_anim: "Slide".into(),
            amp_analyzer: true,
            color_mode: "Dark".into(),
            custom_background: String::new(),
            custom_surface: String::new(),
            custom_text: String::new(),
            corner_style: "Soft".into(),
            density: "Comfortable".into(),
            saved_themes: Vec::new(),
            presets: Vec::new(),
            normalize: false,
            discord_presence: false,
            discord_app_id: String::new(),
            discord_show_artist: true,
            auto_update: true,
            update_checked: 0,
            update_tried: 0,
            update_misses: 0,
            update_skipped: String::new(),
            lastfm_key: String::new(),
            tidal_client: String::new(),
            lastfm_secret: String::new(),
            lastfm_scrobble: true,
            keep_in_tray: false,
            global_shortcuts: false,
            exclusive: false,
        }
    }
}
/// A stretch of songs over which one artist should not repeat.
pub const SPREAD_WINDOW: usize = 5;
/// How many songs by one artist are allowed inside that stretch.
pub const SPREAD_RUN: usize = 2;

//// The key a song is spread by: its artist, or, for a song with none, the song itself,
/// so unnamed songs never count as one crowd.
fn artist_key(track: &Track) -> String {
    let name = track.artist.trim().to_lowercase();
    if name.is_empty() { format!("\u{0}{}", track.id) } else { name }
}
fn album_key(track: &Track) -> String {
    let name = track.album.trim().to_lowercase();
    if name.is_empty() { format!("\u{0}{}", track.id) } else { name }
}

/// The speeds Rillune plays at.
pub const SPEEDS: std::ops::RangeInclusive<f32> = 0.5..=2.0;
/// What a speed does to the pitch when nothing is done about it, in semitones.
pub fn semitones(speed: f32) -> f32 {
    12. * speed.max(0.01).log2()
}

impl Preset {
    /// Its pitch is what its speed makes it, as on a turntable.
    pub fn linked(&self) -> bool {
        (self.pitch - semitones(self.speed)).abs() < 0.1
    }
}

/// Speed and pitch, and everything else the Sound Lab sets: one place for every edition.
impl Settings {
    /// Whether a look for a new version is due now. `starting`: Rillune has just been opened.
    pub fn update_due(&self, now: i64, starting: bool) -> bool {
        crate::update::due(self.update_checked, self.update_tried, self.update_misses, now, starting)
    }
    /// A look was made; `worked`: GitHub answered.
    pub fn update_looked(&mut self, worked: bool, now: i64) {
        self.update_tried = now;
        if worked {
            self.update_checked = now;
            self.update_misses = 0;
        } else {
            self.update_misses = self.update_misses.saturating_add(1);
        }
    }
    /// Whether speed and pitch are one control. They are, for everyone who never parted them.
    pub fn linked(&self) -> bool {
        if self.pitch_chosen { self.link_pitch } else { self.link_pitch || (self.pitch - semitones(self.speed)).abs() < 0.1 }
    }
    fn choose_pitch(&mut self) {
        if !self.pitch_chosen {
            self.link_pitch = self.linked();
            self.pitch_chosen = true;
        }
    }
    /// Higher is faster, and higher in pitch while the two are one.
    pub fn set_speed(&mut self, to: f32) {
        self.choose_pitch();
        let to = if to.is_finite() { to.clamp(*SPEEDS.start(), *SPEEDS.end()) } else { 1. };
        // The middle holds on a little, so normal is easy to find again.
        self.speed = if (to - 1.).abs() < 0.015 { 1. } else { (to * 100.).round() / 100. };
        if self.link_pitch {
            self.pitch = semitones(self.speed);
        }
    }
    pub fn set_pitch(&mut self, to: f32) {
        self.choose_pitch();
        let to = if to.is_finite() { to.clamp(-12., 12.) } else { 0. };
        if self.link_pitch {
            self.set_speed(2f32.powf(to / 12.));
        } else {
            self.pitch = if to.abs() < 0.15 { 0. } else { (to * 10.).round() / 10. };
        }
    }
    /// Part them, or make them one again. Parted, the song is at its own pitch.
    pub fn set_linked(&mut self, on: bool) {
        self.pitch_chosen = true;
        self.link_pitch = on;
        self.pitch = if on { semitones(self.speed) } else { 0. };
    }
    pub fn apply_preset(&mut self, p: &Preset) {
        self.pitch_chosen = true;
        self.link_pitch = p.linked();
        self.speed = p.speed.clamp(*SPEEDS.start(), *SPEEDS.end());
        self.pitch = p.pitch.clamp(-12., 12.);
        self.reverb = p.reverb.clamp(0., 1.);
        self.echo = p.echo.clamp(0., 1.);
        self.distortion = p.distortion.clamp(0., 1.);
        self.eq = p.eq.map(|g| g.clamp(-12., 12.));
        self.ranges = p.ranges.map(crate::dsp::tidy_range);
    }
    /// Whether the sound is what this preset makes it.
    pub fn sounds_like(&self, p: &Preset) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() < 0.006;
        near(p.speed, self.speed)
            && near(p.reverb, self.reverb)
            && near(p.echo, self.echo)
            && near(p.distortion, self.distortion)
            && p.eq.iter().zip(&self.eq).all(|(a, b)| near(*a, *b))
            && p.ranges.iter().flatten().zip(self.ranges.iter().flatten()).all(|(a, b)| (a - b).abs() < 1.)
            && (if self.linked() { p.linked() } else { (p.pitch - self.pitch).abs() < 0.1 })
    }
    /// The sound as a preset of this name.
    pub fn as_preset(&self, name: &str) -> Preset {
        Preset {
            name: name.into(),
            speed: self.speed,
            pitch: if self.linked() { semitones(self.speed) } else { self.pitch },
            reverb: self.reverb,
            echo: self.echo,
            distortion: self.distortion,
            eq: self.eq,
            ranges: self.ranges,
        }
    }
    /// Everything back to how the song was made. The crossfade is not a sound.
    pub fn reset_sound(&mut self) {
        self.apply_preset(&built_in_presets()[0]);
        self.preamp = 0.;
    }
}

impl Settings {
    /// Keep an eye on a folder. One inside a watched folder is watched already.
    pub fn watch(&mut self, folder: &Path) {
        let inside = |a: &Path, b: &str| a.starts_with(Path::new(b));
        if self.watched.iter().any(|w| inside(folder, w)) || self.watched.len() >= 50 {
            return;
        }
        let new = folder.to_string_lossy().into_owned();
        self.watched.retain(|w| !inside(Path::new(w), &new));
        self.watched.push(new);
    }
    /// The watched folders that are there now (a stick may be out).
    pub fn watched_now(&self) -> Vec<PathBuf> {
        self.watched.iter().map(PathBuf::from).filter(|p| p.is_dir()).collect()
    }
    /// How far a song's words are moved: for every song, and for this one.
    pub fn offset_for(&self, id: &str) -> f64 {
        self.lyrics_offset + self.lyrics_offsets.get(id).copied().unwrap_or_default()
    }
    /// Move this song's words, and remember it.
    pub fn nudge_lyrics(&mut self, id: &str, by: f64) {
        let to = ((self.lyrics_offsets.get(id).copied().unwrap_or_default() + by) * 10.).round() / 10.;
        self.lyrics_offsets.remove(id);
        if to != 0. && !id.is_empty() && self.lyrics_offsets.len() < 2000 {
            self.lyrics_offsets.insert(id.to_owned(), to.clamp(-60., 60.));
        }
    }
}

/// Balanced shuffle, the way Spotify describes its own. Every artist's songs are laid
/// out evenly along the list: an artist with four songs in a list of twenty lands about
/// every fifth place. Where the first one lands is chance (a random offset inside the
/// first gap), and where the gap is wide enough each song is nudged a place either way,
/// so the spacing is even without being a pattern. Inside one artist the same is done
/// by record, so two songs from one album do not follow each other either. A last pass
/// repairs the rare stretch of five that still holds a third song by one artist.
pub fn spread(tracks: &mut Vec<Track>, rng: &mut fastrand::Rng) {
    let order = balanced(tracks, (0..tracks.len()).collect(), artist_key, Some(album_key), rng);
    let mut slots: Vec<Option<Track>> = std::mem::take(tracks).into_iter().map(Some).collect();
    *tracks = order.into_iter().filter_map(|i| slots[i].take()).collect();
    repair(tracks, rng);
}

/// The order of `members` (indices into `tracks`), balanced by `key`. Songs whose key
/// is theirs alone are dealt first in plain random order, which is what inserting them
/// one at a time at random would give; then each larger group, smallest first, is laid
/// into the list evenly. Laying a group in only ever widens the gaps of the groups
/// already there, and the biggest group, the one that would crowd, goes in last and so
/// keeps its spacing exactly.
fn balanced(
    tracks: &[Track],
    members: Vec<usize>,
    key: fn(&Track) -> String,
    inner: Option<fn(&Track) -> String>,
    rng: &mut fastrand::Rng,
) -> Vec<usize> {
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in members {
        let k = key(&tracks[i]);
        match index.get(&k) {
            Some(&g) => groups[g].push(i),
            None => {
                index.insert(k, groups.len());
                groups.push(vec![i]);
            }
        }
    }
    let (singles, mut groups): (Vec<Vec<usize>>, Vec<Vec<usize>>) =
        groups.into_iter().partition(|g| g.len() == 1);
    let mut list: Vec<usize> = singles.into_iter().flatten().collect();
    rng.shuffle(&mut list);
    rng.shuffle(&mut groups);
    groups.sort_by_key(Vec::len);
    for mut group in groups {
        let group = match inner {
            Some(inner) if group.len() > 2 => balanced(tracks, group, inner, None, rng),
            _ => {
                rng.shuffle(&mut group);
                group
            }
        };
        list = lay_in(list, group, rng);
    }
    list
}

/// Lay `group` into `list` at evenly spaced places with a random offset. A song is
/// nudged one place either way only where the gap is at least four, so two songs of
/// the group never end up next to each other because of it.
fn lay_in(list: Vec<usize>, group: Vec<usize>, rng: &mut fastrand::Rng) -> Vec<usize> {
    if list.is_empty() {
        return group;
    }
    let (k, n) = (group.len(), list.len() + group.len());
    let step = n as f64 / k as f64;
    let offset = rng.f64();
    let mut slots = Vec::with_capacity(k);
    for i in 0..k {
        let mut slot = ((i as f64 + offset) * step) as usize;
        if step >= 4. {
            match rng.usize(0..3) {
                0 if slot > 0 => slot -= 1,
                0 => slot += 1,
                2 if slot + 1 < n => slot += 1,
                2 => slot -= 1,
                _ => {}
            }
        }
        if let Some(&last) = slots.last()
            && slot <= last
        {
            slot = last + 1;
        }
        slots.push(slot.min(n - (k - i)));
    }
    let mut out = Vec::with_capacity(n);
    let (mut from_list, mut from_group) = (list.into_iter(), group.into_iter());
    let mut next_slot = slots.iter().peekable();
    for at in 0..n {
        if next_slot.peek() == Some(&&at) {
            next_slot.next();
            out.extend(from_group.next());
        } else {
            out.extend(from_list.next());
        }
    }
    out
}

// Walk the list once and trade any song that would be the third by its artist inside
/// a stretch of five with a nearby later song that fits there. Only places from the one
/// being looked at onward change, so a stretch already passed stays repaired.
fn repair(tracks: &mut [Track], rng: &mut fastrand::Rng) {
    let mut keys: Vec<String> = tracks.iter().map(artist_key).collect();
    let n = keys.len();
    // How many songs share the artist of the one at `end`, in the stretch ending there.
    let count = |keys: &[String], end: usize| {
        keys[end.saturating_sub(SPREAD_WINDOW - 1)..=end]
            .iter()
            .filter(|k| **k == keys[end])
            .count()
    };
    // A trade touches only the stretches that end within a window of either place.
    let fine_near = |keys: &[String], spots: [usize; 2]| {
        spots
            .iter()
            .flat_map(|&s| s..(s + SPREAD_WINDOW).min(n))
            .all(|end| count(keys, end) <= SPREAD_RUN)
    };
    for i in 0..n {
        if count(&keys, i) <= SPREAD_RUN {
            continue;
        }
        let mut options = Vec::new();
        for j in i + 1..n.min(i + 1 + 4 * SPREAD_WINDOW) {
            if keys[j] == keys[i] {
                continue;
            }
            keys.swap(i, j);
            if fine_near(&keys, [i, j]) {
                options.push(j);
            }
            keys.swap(i, j);
            if options.len() == 6 {
                break;
            }
        }
        if options.is_empty() {
            continue;
        }
        let j = options[rng.usize(0..options.len())];
        tracks.swap(i, j);
        keys.swap(i, j);
    }
}

// The most songs by one artist inside any stretch of `SPREAD_WINDOW`.
pub fn worst_stretch(tracks: &[Track]) -> usize {
    let keys: Vec<String> = tracks.iter().map(artist_key).collect();
    (0..keys.len())
        .map(|end| {
            keys[end.saturating_sub(SPREAD_WINDOW - 1)..=end]
                .iter()
                .filter(|k| **k == keys[end])
                .count()
        })
        .max()
        .unwrap_or(0)
}

/// Smart Shuffle puts one recommendation after every three or four songs.
pub const SMART_GAP: std::ops::RangeInclusive<usize> = 3..=4;

/// Thread recommendations through `rest`, one after every three or four songs that are
/// not themselves recommendations. Picks already in the list are left out. Returns the
/// ids that went in, in order; picks with no slot left are dropped.
pub fn smart_mix(rest: &mut Vec<Track>, picks: Vec<Track>, rng: &mut fastrand::Rng) -> Vec<String> {
    let mut present: std::collections::HashSet<String> = rest.iter().map(|t| t.id.clone()).collect();
    let mut picks = picks.into_iter().filter(move |t| present.insert(t.id.clone()));
    let songs = std::mem::take(rest);
    let mut added = Vec::new();
    let mut gap = rng.usize(SMART_GAP);
    for (n, track) in songs.into_iter().enumerate() {
        rest.push(track);
        if n + 1 == gap {
            if let Some(pick) = picks.next() {
                added.push(pick.id.clone());
                rest.push(pick);
            }
            gap += rng.usize(SMART_GAP);
        }
    }
    added
}

/// Recommendations for Smart Shuffle out of the listener's own library: for each
/// slot, a song from the list is picked at random and the local radio is asked what
/// goes with it. Songs already in the list never come back.
pub fn smart_picks(
    list: &[Track],
    pool: &[Track],
    count: usize,
    mode: &str,
    rng: &mut fastrand::Rng,
) -> Vec<Track> {
    let mut avoid: Vec<String> = list.iter().map(|t| t.id.clone()).collect();
    let mut out = Vec::new();
    if list.is_empty() {
        return out;
    }
    for _ in 0..count * 3 {
        if out.len() >= count {
            break;
        }
        let seed = &list[rng.usize(0..list.len())];
        let options = similar(seed, pool, &avoid, 4, mode);
        if let Some(pick) = (!options.is_empty()).then(|| options[rng.usize(0..options.len())].clone()) {
            avoid.push(pick.id.clone());
            out.push(pick);
        }
    }
    out
}

/// How many songs the local radio adds at a time. Few enough that a listener sees what
/// the radio thought the next songs were; many enough that the music does not stop while
/// it thinks again.
pub const RADIO_RUN: usize = 5;

/// Words worth matching on: long enough to mean something, lowercased so "The Long
/// Road" and "the long road" are the same word.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 4)
        .map(|word| word.to_lowercase())
        .collect()
}

/// How many words two pieces of text share.
fn shared_words(a: &str, b: &str) -> usize {
    let left = words(a);
    let right = words(b);
    left.iter().filter(|word| right.contains(word)).count()
}

/// What one song suggests about another. This is the whole of the local radio: the
/// library, not the network, decides what comes next. Same artist first, then the same
/// record, then songs that share words with the one being finished, with a nudge from
/// what the listener actually plays — or, in Discovery, away from it.
pub fn affinity(seed: &Track, other: &Track, mode: &str) -> f64 {
    if seed.id == other.id || other.blocked {
        return 0.;
    }
    // How much each signal counts, per mode. "Familiar" leans on the artist and on
    // records already in rotation; "Discovery" still wants the same artist but rewards
    // the song that has not been played to death.
    let (artist, album, crowd, word) = match mode {
        "Familiar" => (6., 3., 1.2, 0.5),
        "Discovery" => (2., 1., -0.8, 1.4),
        _ => (4., 2., 0.4, 1.),
    };
    let same = |a: &str, b: &str| !a.is_empty() && a.eq_ignore_ascii_case(b);
    let mut score = 0.;
    if same(&seed.artist, &other.artist) {
        score += artist;
    }
    if same(&seed.album, &other.album) {
        score += album;
    }
    // Words are the weak signal: they reach across artists when a listener's taste
    // does, and they are worth nothing on their own.
    score += word * shared_words(&seed.title, &other.title).min(3) as f64;
    // Plays and skips say what this listener comes back for.
    score += crowd * (f64::from(other.plays).ln_1p() - f64::from(other.skips).ln_1p() * 0.5);
    score
}

/// The next songs after `seed`, in the order the local radio would play them. Songs
/// already in the queue, songs the listener has hidden, and the seed itself never come
/// back. The order is a plain sort rather than a draw, so the same library answers the
/// same question the same way every time.
pub fn similar(
    seed: &Track,
    pool: &[Track],
    avoid: &[String],
    limit: usize,
    mode: &str,
) -> Vec<Track> {
    let mut scored: Vec<(f64, &Track)> = pool
        .iter()
        .filter(|track| !avoid.iter().any(|id| id == &track.id))
        .map(|track| (affinity(seed, track, mode), track))
        .filter(|(score, _)| *score > 0.)
        .collect();
    scored.sort_by(|(left, a), (right, b)| {
        right
            .total_cmp(left)
            .then_with(|| b.plays.cmp(&a.plays))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.id.cmp(&b.id))
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(_, track)| track.clone())
        .collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Queue {
    pub tracks: Vec<Track>,
    pub current: Option<usize>,
    pub shuffle: bool,
    pub repeat: u8,
    pub position: f32,
    /// The order the list had before shuffle mixed it, by song id, so turning
    /// shuffle off puts it back the way it was.
    pub unshuffled: Vec<String>,
    /// The song was playing when one window handed over to the other, so the
    /// window that takes over plays on from where it was.
    pub resume_playing: bool,
    /// Smart Shuffle: shuffle on, with a recommendation after every three or four songs.
    pub smart: bool,
    /// The songs Smart Shuffle put in, by id, so they can be marked and taken out again.
    pub suggested: Vec<String>,
    /// The first song autoplay added to what the listener chose.
    pub continued: Option<String>,
    /// How many times a list was chosen: a new choice, even of the same song again, is a new
    /// list to autoplay, and an answer asked for an earlier one does not belong to it.
    #[serde(skip)]
    pub chosen: u64,
}
impl Queue {
    /// Whether this song is one Smart Shuffle added rather than one the listener chose.
    pub fn is_suggested(&self, id: &str) -> bool {
        self.suggested.iter().any(|s| s == id)
    }
    /// The shuffle button's three states, the way Spotify's goes round: off, shuffle,
    /// Smart Shuffle, off again.
    pub fn cycle_shuffle(&mut self) {
        if !self.shuffle {
            self.toggle_shuffle();
        } else if !self.smart {
            self.smart = true;
        } else {
            self.toggle_shuffle();
        }
    }
    /// How many more recommendations the songs still to come have room for.
    pub fn smart_room(&self) -> usize {
        if !self.smart {
            return 0;
        }
        let start = self.current.map_or(0, |i| i + 1).min(self.tracks.len());
        let (picked, chosen): (Vec<&Track>, Vec<&Track>) =
            self.tracks[start..].iter().partition(|t| self.is_suggested(&t.id));
        // One slot for every three and a half songs of the listener's own.
        (chosen.len() * 2 / 7).saturating_sub(picked.len())
    }
    /// Mix recommendations into the songs still to come, keeping the ones already
    /// there, one after every three or four of the listener's own.
    pub fn add_suggestions(&mut self, picks: Vec<Track>, rng: &mut fastrand::Rng) -> usize {
        if !self.smart || picks.is_empty() {
            return 0;
        }
        let start = self.current.map_or(0, |i| i + 1).min(self.tracks.len());
        let rest = self.tracks.split_off(start);
        let (kept, mut chosen): (Vec<Track>, Vec<Track>) =
            rest.into_iter().partition(|t| self.is_suggested(&t.id));
        let known: std::collections::HashSet<&str> =
            self.tracks.iter().map(|t| t.id.as_str()).collect();
        let picks: Vec<Track> = kept
            .into_iter()
            .chain(picks.into_iter().filter(|t| !known.contains(t.id.as_str())))
            .collect();
        let added = smart_mix(&mut chosen, picks, rng);
        self.tracks.extend(chosen);
        let before = self.suggested.len();
        for id in added {
            if !self.is_suggested(&id) {
                self.suggested.push(id);
            }
        }
        self.suggested.retain(|id| self.tracks.iter().any(|t| &t.id == id));
        self.suggested.len().saturating_sub(before)
    }
    /// Take out the recommendations that have not played yet.
    fn drop_suggestions(&mut self) {
        let start = self.current.map_or(0, |i| i + 1).min(self.tracks.len());
        let suggested = std::mem::take(&mut self.suggested);
        let mut i = start;
        while i < self.tracks.len() {
            if suggested.iter().any(|s| *s == self.tracks[i].id) {
                self.tracks.remove(i);
            } else {
                i += 1;
            }
        }
        self.suggested = suggested
            .into_iter()
            .filter(|id| self.tracks.iter().any(|t| &t.id == id))
            .collect();
    }
    /// Put a fresh list in the queue and say which song to start on. With shuffle
    /// on, the chosen song plays first and everything else in the list, before it
    /// as well as after, follows in a spread-out random order.
    pub fn choose(&mut self, tracks: Vec<Track>, index: usize) -> usize {
        self.tracks = tracks.into_iter().take(5000).collect();
        self.current = None;
        self.unshuffled.clear();
        self.suggested.clear();
        self.continued = None;
        self.chosen = self.chosen.wrapping_add(1);
        if !self.shuffle || self.tracks.len() < 2 {
            return index;
        }
        self.unshuffled = self.tracks.iter().map(|t| t.id.clone()).collect();
        let index = index.min(self.tracks.len() - 1);
        let first = self.tracks.remove(index);
        let mut rng = fastrand::Rng::new();
        rng.shuffle(&mut self.tracks);
        spread(&mut self.tracks, &mut rng);
        self.tracks.insert(0, first);
        0
    }
    /// Once autoplay has taken over, what has played goes: only the song before this one
    /// stays, for a step back. The listener's own list is left as it is while it plays.
    /// How many songs went.
    pub fn drop_played(&mut self) -> usize {
        let (Some(first), Some(now)) = (&self.continued, self.current) else { return 0 };
        // Gone from the list, its place has been passed.
        let from = self.tracks.iter().position(|t| &t.id == first).unwrap_or(0);
        if self.repeat != 0 || now < from || now < 2 || now >= self.tracks.len() {
            return 0;
        }
        self.tracks.drain(..now - 1);
        self.current = Some(1);
        let left: std::collections::HashSet<&str> = self.tracks.iter().map(|t| t.id.as_str()).collect();
        self.unshuffled.retain(|id| left.contains(id.as_str()));
        self.suggested.retain(|id| left.contains(id.as_str()));
        now - 1
    }
    pub fn current(&self) -> Option<&Track> {
        self.current.and_then(|i| self.tracks.get(i))
    }
    /// TIDAL apart from other services (source::tidal::apart): the playing song's side stays.
    /// How many songs left.
    pub fn keep_apart(&mut self) -> usize {
        let tracks = std::mem::take(&mut self.tracks);
        let at = self.current.unwrap_or(usize::MAX);
        let (tracks, index, gone) = crate::source::tidal::apart(tracks, at);
        self.tracks = tracks;
        if gone > 0 {
            self.current = self.current.map(|_| index);
            let left: std::collections::HashSet<&str> = self.tracks.iter().map(|t| t.id.as_str()).collect();
            self.unshuffled.retain(|id| left.contains(id.as_str()));
            self.suggested.retain(|id| left.contains(id.as_str()));
        }
        gone
    }
    pub fn next(&self, automatic: bool) -> Option<usize> {
        let i = self.current?;
        if automatic && self.repeat == 2 {
            return Some(i);
        }
        if i + 1 < self.tracks.len() {
            Some(i + 1)
        } else if self.repeat == 1 {
            Some(0)
        } else {
            None
        }
    }
    pub fn push_next(&mut self, track: Track) {
        if self.tracks.len() >= 5000 {
            return;
        }
        self.tracks.insert(
            self.current.map_or(0, |i| i + 1).min(self.tracks.len()),
            track,
        );
    }
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.tracks.len() {
            return false;
        }
        let active = self.current == Some(i);
        self.tracks.remove(i);
        self.current = self.current.and_then(|n| {
            if active {
                None
            } else if n > i {
                Some(n - 1)
            } else {
                Some(n)
            }
        });
        active
    }
    /// Empty the queue, which is what Riff's Clear queue button does. Riff
    /// throws the whole list away, and this keeps the two playback switches a
    /// listener set — shuffle and repeat — because clearing the list is not a
    /// reason to change them. It answers whether the song that was playing went
    /// with the list, so the app can stop the audio instead of playing a track
    /// that nothing on screen names.
    pub fn clear(&mut self) -> bool {
        let active = self.current.is_some();
        self.tracks.clear();
        self.current = None;
        self.position = 0.;
        self.suggested.clear();
        active
    }
    pub fn move_track(&mut self, from: usize, to: usize) {
        if from >= self.tracks.len() || to >= self.tracks.len() || from == to {
            return;
        }
        let current = self.current;
        let track = self.tracks.remove(from);
        self.tracks.insert(to, track);
        self.current = current.map(|i| {
            if i == from {
                to
            } else if from < i && to >= i {
                i - 1
            } else if from > i && to <= i {
                i + 1
            } else {
                i
            }
        });
    }
    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        if self.shuffle {
            self.unshuffled = self.tracks.iter().map(|t| t.id.clone()).collect();
            // Only the songs that have not been played are shuffled, so turning
            // shuffle on in the middle of a list does not send the listener back to
            // songs already heard.
            let start = self.current.map_or(0, |i| i + 1).min(self.tracks.len());
            let mut rng = fastrand::Rng::new();
            rng.shuffle(&mut self.tracks[start..]);
            let mut rest = self.tracks.split_off(start);
            spread(&mut rest, &mut rng);
            self.tracks.extend(rest);
        } else {
            self.smart = false;
            self.drop_suggestions();
            self.unshuffle();
        }
    }
    /// Return the list to the order it had before shuffle, keeping the song that
    /// is playing. Songs added since keep their order after the ones that were there.
    fn unshuffle(&mut self) {
        if self.unshuffled.is_empty() {
            return;
        }
        let place: std::collections::HashMap<&str, usize> = self
            .unshuffled
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let playing = self.current().map(|t| t.id.clone());
        let mut keyed: Vec<(usize, Track)> = self
            .tracks
            .drain(..)
            .map(|t| (place.get(t.id.as_str()).copied().unwrap_or(usize::MAX), t))
            .collect();
        keyed.sort_by_key(|(k, _)| *k);
        self.tracks = keyed.into_iter().map(|(_, t)| t).collect();
        self.unshuffled.clear();
        if let Some(id) = playing {
            self.current = self.tracks.iter().position(|t| t.id == id);
        }
    }
}

/// The format of a song as a badge: "FLAC 24/96", "OPUS 160".
/// Kilobits a second: tags store those, some tools bits a second.
fn kbps(bitrate: u32) -> u32 {
    if bitrate >= 10_000 { bitrate / 1000 } else { bitrate }
}

/// How a song sounds, in one short line: "OPUS 133 kbps", "FLAC 24/96 · 2304 kbps".
pub fn sound_badge(t: &Track) -> String {
    let codec = t.codec.to_ascii_uppercase();
    match (t.bit_depth, t.sample_rate) {
        (bits, rate) if bits > 0 && rate > 0 => {
            let khz = f64::from(rate) / 1000.;
            let khz = if (khz - khz.round()).abs() < 0.05 { format!("{}", khz.round()) } else { format!("{khz:.1}") };
            let rate = if t.bitrate > 0 { format!(" · {} kbps", kbps(t.bitrate)) } else { String::new() };
            format!("{codec} {bits}/{khz}{rate}").trim().to_owned()
        }
        _ if !codec.is_empty() && t.bitrate > 0 => format!("{codec} {} kbps", kbps(t.bitrate)),
        _ => codec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_says_its_quality_and_bitrate() {
        let t = |codec: &str, bitrate, rate, bits| sound_badge(&Track { codec: codec.into(), bitrate, sample_rate: rate, bit_depth: bits, ..Track::default() });
        assert_eq!(t("opus", 133, 48_000, 0), "OPUS 133 kbps");
        assert_eq!(t("FLAC", 0, 96_000, 24), "FLAC 24/96");
        assert_eq!(t("FLAC", 1411, 44_100, 16), "FLAC 16/44.1 · 1411 kbps");
        assert_eq!(t("AAC", 256_000, 44_100, 0), "AAC 256 kbps");
        assert_eq!(t("FLAC", 0, 0, 0), "FLAC");
    }

    #[test]
    fn dressed_up_letters_are_the_letters_they_are() {
        assert_eq!(plain("\u{1D65B}\u{1D661}\u{1D66A}\u{1D662}\u{1D65A} - \u{1D400}\u{1D7D8}\u{1D7FF}"), "flume - A09");
        assert_eq!(plain("\u{FF32}\u{FF49}\u{FF4C}\u{FF4C}"), "Rill");
        assert_eq!(plain("Žena, 夜に駆ける"), "Žena, 夜に駆ける");
    }
    #[test]
    fn what_autoplay_played_goes_and_the_listeners_own_list_stays() {
        let song = |n: usize| Track { id: format!("s{n}"), ..Track::default() };
        let mut q = Queue { tracks: (0..10).map(song).collect(), current: Some(4), ..Queue::default() };
        assert_eq!(q.drop_played(), 0, "nothing was added yet");
        q.continued = Some("s6".into());
        assert_eq!(q.drop_played(), 0, "the listener's own songs still play");
        q.current = Some(6);
        assert_eq!(q.drop_played(), 5);
        assert_eq!((q.tracks[0].id.as_str(), q.current().unwrap().id.as_str(), q.tracks.len()), ("s5", "s6", 5));
        assert_eq!(q.drop_played(), 0, "one song before it stays");
        q.current = Some(3);
        assert_eq!(q.drop_played(), 2, "the first one is gone, and autoplay still goes on");
        assert_eq!(q.current().unwrap().id, "s8");
        q.repeat = 1;
        q.current = Some(2);
        assert_eq!(q.drop_played(), 0, "a list that goes round is kept whole");
        q.choose((0..3).map(song).collect(), 0);
        assert!(q.continued.is_none());
    }

    #[test]
    fn speed_and_pitch_are_one_control_until_they_are_parted() {
        let mut s = Settings::default();
        assert!(s.linked());
        s.set_speed(1.5);
        assert!((s.pitch - 7.02).abs() < 0.01, "faster is higher");
        s.set_speed(0.5);
        assert!((s.pitch + 12.).abs() < 0.01, "slower is deeper");
        s.set_pitch(12.);
        assert_eq!(s.speed, 2.);
        s.set_speed(9.);
        assert_eq!(s.speed, 2.);
        s.set_speed(1.01);
        assert_eq!((s.speed, s.pitch), (1., 0.), "the middle holds on");
        s.set_speed(f32::NAN);
        assert_eq!(s.speed, 1.);
        s.set_speed(1.2);
        s.set_linked(false);
        assert_eq!((s.speed, s.pitch), (1.2, 0.));
        s.set_speed(1.4);
        s.set_pitch(-3.);
        assert_eq!((s.speed, s.pitch), (1.4, -3.), "parted, each is its own");
        s.set_linked(true);
        assert!((s.pitch - semitones(1.4)).abs() < 1e-4);
        // Settings from before: one who never touched it gets one control, one who
        // had set the two apart keeps them so.
        let old: Settings = serde_json::from_str(r#"{"link_pitch":false}"#).unwrap();
        assert!(old.linked());
        let mut old: Settings = serde_json::from_str(r#"{"link_pitch":false,"speed":1.25,"pitch":0.0}"#).unwrap();
        assert!(!old.linked());
        old.set_speed(1.3);
        assert_eq!(old.pitch, 0.);
        for p in built_in_presets() {
            let mut s = Settings::default();
            s.apply_preset(&p);
            assert!(s.sounds_like(&p), "{}", p.name);
            assert!(s.sounds_like(&s.as_preset("x")));
        }
        s.reset_sound();
        assert!(s.sounds_like(&built_in_presets()[0]));
    }

    #[test]
    fn a_folder_is_watched_once() {
        let mut s = Settings::default();
        for folder in ["music/flac", "music", "music/new", "other", "other"] {
            s.watch(Path::new(folder));
        }
        assert_eq!(s.watched, ["music", "other"]);
        assert!(s.watched_now().is_empty(), "neither is there");
    }

    #[test]
    fn a_songs_words_are_moved_for_that_song_alone() {
        let mut s = Settings { lyrics_offset: 0.5, ..Settings::default() };
        s.nudge_lyrics("a", 0.1);
        s.nudge_lyrics("a", 0.2);
        assert_eq!(((s.offset_for("a") * 10.).round(), s.offset_for("b")), (8., 0.5));
        s.nudge_lyrics("a", -0.3);
        assert!(s.lyrics_offsets.is_empty(), "back where it was is nothing to remember");
    }

    /// A settings file written by an earlier version has to load, with the new
    /// piece quietly absent rather than the library refusing to open.
    /// A song that is being finished points at its own band before anything else.
    #[test]
    fn a_song_points_at_its_own_band_first() {
        let seed = song("seed", "Northern Light", "Kai Fen", "Long Road", 0);
        let band = song("band", "Harbour", "Kai Fen", "Long Road", 0);
        let record = song("record", "Ferries", "Second Unit", "Long Road", 0);
        let words = song("words", "Northern Sky", "Someone Else", "Elsewhere", 0);
        let far = song("far", "Winter Coat", "Someone Else", "Elsewhere", 0);
        let pool = [
            far.clone(),
            words.clone(),
            record.clone(),
            band.clone(),
            seed.clone(),
        ];
        let next = similar(&seed, &pool, &[], 10, "Balanced");
        assert_eq!(
            next.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["band", "record", "words"],
            "the band first, then the record, then the song that shares a word"
        );
        assert!(
            !next.iter().any(|t| t.id == "seed" || t.id == "far"),
            "the song being finished and a song with nothing in common both stay out"
        );
    }

    /// A song already queued is never offered again, and a hidden one never at all.
    #[test]
    fn the_radio_does_not_repeat_itself_or_resurrect_a_hidden_song() {
        let seed = song("seed", "Northern Light", "Kai Fen", "Long Road", 0);
        let mut hidden = song("hidden", "Harbour", "Kai Fen", "Long Road", 0);
        hidden.blocked = true;
        let queued = song("queued", "Ferries", "Kai Fen", "Northern Light", 0);
        let fresh = song("fresh", "Lanterns", "Kai Fen", "Long Road", 0);
        let pool = [hidden.clone(), queued.clone(), fresh.clone(), seed.clone()];
        let avoid = vec![queued.id.clone()];
        let next = similar(&seed, &pool, &avoid, 10, "Balanced");
        assert_eq!(
            next.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["fresh"],
            "the hidden song and the queued one are both gone"
        );
    }

    /// Familiar and Discovery are not the same question. One keeps the listener inside
    /// what they already play; the other looks for the same artist's least played song.
    #[test]
    fn familiar_and_discovery_answer_differently() {
        let seed = song("seed", "Northern Light", "Kai Fen", "Long Road", 0);
        let worn = song("worn", "Harbour", "Kai Fen", "Long Road", 900);
        let new = song("new", "Lanterns", "Kai Fen", "Long Road", 0);
        let pool = [worn.clone(), new.clone(), seed.clone()];
        let familiar = similar(&seed, &pool, &[], 2, "Familiar");
        let discovery = similar(&seed, &pool, &[], 2, "Discovery");
        assert_eq!(
            familiar[0].id, "worn",
            "familiar plays the one already in rotation"
        );
        assert_eq!(
            discovery[0].id, "new",
            "discovery plays the one that has not been heard"
        );
    }

    /// The order is a sort, not a draw: the same library answers the same question the
    /// same way, which is the only way a test can say the algorithm is right.
    #[test]
    fn the_same_library_answers_the_same_way_twice() {
        let seed = song("seed", "Northern Light", "Kai Fen", "Long Road", 0);
        let pool = [
            song("a", "Harbour", "Kai Fen", "Long Road", 3),
            song("b", "Ferries", "Kai Fen", "Long Road", 3),
            song("c", "Northern Sky", "Someone Else", "Elsewhere", 3),
            seed.clone(),
        ];
        let once = similar(&seed, &pool, &[], 3, "Balanced");
        let twice = similar(&seed, &pool, &[], 3, "Balanced");
        assert_eq!(once, twice, "the radio is not a lottery");
        assert_eq!(
            once.len(),
            3,
            "and it hands back as many songs as were asked for"
        );
    }

    /// A shuffle that is not spread out sounds stuck on one record, so the spread is
    /// what is checked: never three songs by one artist inside a stretch of five, which
    /// is what a listener hears as the shuffle having gone wrong.
    #[test]
    fn a_shuffled_list_does_not_stay_on_one_artist() {
        let mut rng = fastrand::Rng::with_seed(7);
        for trial in 0..200 {
            let mut tracks = library(4);
            let before = tracks.clone();
            rng.shuffle(&mut tracks);
            spread(&mut tracks, &mut rng);
            assert!(
                worst_stretch(&tracks) <= SPREAD_RUN,
                "trial {trial}: {}",
                tracks
                    .iter()
                    .map(|track| if track.artist == "Kai Fen" { "K" } else { "O" })
                    .collect::<String>()
            );
            let mut ids: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
            ids.sort();
            let mut expected: Vec<String> = before.iter().map(|track| track.id.clone()).collect();
            expected.sort();
            assert_eq!(ids, expected, "spreading rearranges, it never loses a song");
        }
    }

    /// A list that is nearly half one artist cannot always be spread that far. The
    /// honest promise is that spreading helps: never further than one song over.
    #[test]
    fn a_list_that_is_half_one_artist_is_spread_as_far_as_it_can_be() {
        let mut rng = fastrand::Rng::with_seed(11);
        for _ in 0..100 {
            let mut tracks = library(10);
            rng.shuffle(&mut tracks);
            spread(&mut tracks, &mut rng);
            let spread = worst_stretch(&tracks);
            assert!(
                spread <= SPREAD_RUN + 1,
                "a crowded list still ends up within one song of the limit, not {spread}"
            );
        }
    }

    /// The control: a plain shuffle does cluster, which is what the checks above are
    /// worth anything against.
    #[test]
    fn a_plain_shuffle_does_cluster_sometimes() {
        let mut rng = fastrand::Rng::with_seed(1);
        let mut clustered = 0;
        for _ in 0..40 {
            let mut tracks = library(6);
            rng.shuffle(&mut tracks);
            if worst_stretch(&tracks) > SPREAD_RUN {
                clustered += 1;
            }
        }
        assert!(
            clustered > 0,
            "a plain shuffle never clustered over 40 tries, so spreading it would prove nothing"
        );
    }

    /// The distances, in places, between each of one artist's songs and the next.
    fn gaps(tracks: &[Track], artist: &str) -> Vec<f64> {
        let at: Vec<usize> = tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.artist == artist)
            .map(|(i, _)| i)
            .collect();
        at.windows(2).map(|w| (w[1] - w[0]) as f64).collect()
    }
    fn mean_and_deviation(values: &[f64]) -> (f64, f64) {
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
        (mean, var.sqrt())
    }

    /// Balanced means even: an artist with six songs in a list of thirty lands about
    /// every fifth place, and the gaps vary far less than a plain shuffle's do.
    #[test]
    fn an_artists_songs_land_evenly_spaced() {
        let mut rng = fastrand::Rng::with_seed(3);
        let field = || -> Vec<Track> {
            (0..30)
                .map(|i| {
                    let artist = match i {
                        0..6 => "Kai Fen".to_string(),
                        6..10 => "Second Unit".to_string(),
                        _ => format!("Solo {i}"),
                    };
                    song(&format!("s{i}"), &format!("Song {i}"), &artist, &format!("Album {}", i % 3), 0)
                })
                .collect()
        };
        let (mut balanced_gaps, mut plain_gaps) = (Vec::new(), Vec::new());
        for _ in 0..400 {
            let mut tracks = field();
            rng.shuffle(&mut tracks);
            plain_gaps.extend(gaps(&tracks, "Kai Fen"));
            spread(&mut tracks, &mut rng);
            balanced_gaps.extend(gaps(&tracks, "Kai Fen"));
            assert!(
                gaps(&tracks, "Kai Fen").iter().all(|g| *g >= 2.),
                "one artist's songs never sit side by side when the list has room"
            );
        }
        let (mean, deviation) = mean_and_deviation(&balanced_gaps);
        let (_, plain) = mean_and_deviation(&plain_gaps);
        assert!((mean - 5.).abs() < 0.6, "six songs in thirty land about five apart, not {mean:.2}");
        assert!(
            deviation < plain / 2.,
            "balanced gaps vary far less ({deviation:.2}) than a plain shuffle's ({plain:.2})"
        );
    }

    /// Spreading must not decide where a song goes: over many shuffles every song is
    /// as likely to land in each quarter of the list (a chi-squared test at p = 0.001),
    /// and each of an artist's songs is as likely as the others to be that artist's first.
    #[test]
    fn every_song_is_equally_likely_anywhere() {
        let mut rng = fastrand::Rng::with_seed(19);
        let base = library(4);
        let n = base.len();
        let trials = 4000;
        let mut quarters: std::collections::HashMap<String, [f64; 4]> = std::collections::HashMap::new();
        let mut first_kai: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        for _ in 0..trials {
            let mut tracks = base.clone();
            rng.shuffle(&mut tracks);
            spread(&mut tracks, &mut rng);
            for (i, t) in tracks.iter().enumerate() {
                quarters.entry(t.id.clone()).or_default()[i * 4 / n] += 1.;
            }
            let first = tracks.iter().find(|t| t.artist == "Kai Fen").unwrap();
            *first_kai.entry(first.id.clone()).or_default() += 1.;
        }
        // 16 songs, so each quarter holds exactly four places; three degrees of freedom.
        let critical = 16.27;
        let expected = trials as f64 / 4.;
        for (id, counts) in &quarters {
            let chi: f64 = counts.iter().map(|c| (c - expected).powi(2) / expected).sum();
            assert!(chi < critical, "{id} favours a part of the list: {counts:?} (chi-squared {chi:.1})");
        }
        let chi: f64 = first_kai.values().map(|c| (c - expected).powi(2) / expected).sum();
        assert_eq!(first_kai.len(), 4);
        assert!(chi < critical, "one Kai Fen song leads more often than the others: {first_kai:?}");
    }

    /// A record's songs are spread inside their artist too: with three records of
    /// four songs by one artist, two songs from one record rarely follow each other
    /// among that artist's songs.
    #[test]
    fn one_artists_records_are_spread_as_well() {
        let mut rng = fastrand::Rng::with_seed(5);
        let mut repeats = 0;
        let mut pairs = 0;
        for _ in 0..200 {
            let mut tracks: Vec<Track> = (0..12)
                .map(|i| song(&format!("k{i}"), &format!("K {i}"), "Kai Fen", &format!("Record {}", i % 3), 0))
                .chain((0..24).map(|i| song(&format!("o{i}"), &format!("O {i}"), &format!("Other {i}"), "X", 0)))
                .collect();
            rng.shuffle(&mut tracks);
            spread(&mut tracks, &mut rng);
            let albums: Vec<&str> = tracks
                .iter()
                .filter(|t| t.artist == "Kai Fen")
                .map(|t| t.album.as_str())
                .collect();
            for w in albums.windows(2) {
                pairs += 1;
                repeats += usize::from(w[0] == w[1]);
            }
        }
        // A plain order would put one record next to itself about 3 times in 11.
        assert!((repeats as f64) < pairs as f64 * 0.05, "{repeats} of {pairs} neighbours shared a record");
    }

    /// Smart Shuffle threads a recommendation after every three or four songs, marks
    /// it, and takes the unplayed ones out again when it is switched off.
    #[test]
    fn smart_shuffle_adds_a_marked_pick_every_three_or_four_songs() {
        let mut rng = fastrand::Rng::with_seed(23);
        let list: Vec<Track> = (0..28)
            .map(|i| song(&format!("s{i}"), &format!("Song {i}"), &format!("Artist {}", i % 7), "A", 0))
            .collect();
        let mut queue = Queue { shuffle: true, ..Queue::default() };
        queue.choose(list.clone(), 0);
        queue.current = Some(0);
        queue.cycle_shuffle();
        assert!(queue.shuffle && queue.smart, "the second press is Smart Shuffle");
        let room = queue.smart_room();
        assert_eq!(room, 27 * 2 / 7, "a slot for every three and a half songs to come");
        let picks: Vec<Track> = (0..20)
            .map(|i| song(&format!("p{i}"), &format!("Pick {i}"), &format!("New {i}"), "B", 0))
            .chain([list[3].clone()])
            .collect();
        let added = queue.add_suggestions(picks, &mut rng);
        assert!(added >= room, "every slot to come gets a pick, {added} for {room}");
        assert!(!queue.is_suggested("s3"), "a song already in the list is never a pick");
        let marks: Vec<usize> = queue
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| queue.is_suggested(&t.id))
            .map(|(i, _)| i)
            .collect();
        assert!((4..=5).contains(&marks[0]), "the first pick follows three or four songs: {}", marks[0]);
        for w in marks.windows(2) {
            let between = w[1] - w[0] - 1;
            assert!((3..=4).contains(&between), "{between} songs between two picks");
        }
        assert_eq!(queue.smart_room(), 0, "no more room once every slot is filled");
        // A second batch does not stack picks: the ones there are kept and nothing doubles.
        queue.add_suggestions(vec![song("p99", "Late", "Late", "C", 0)], &mut rng);
        let ids: std::collections::HashSet<_> = queue.tracks.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids.len(), queue.tracks.len(), "no song twice");
        // Third press: off. The unplayed picks leave and the list is the listener's again.
        queue.cycle_shuffle();
        assert!(!queue.shuffle && !queue.smart);
        assert!(queue.suggested.is_empty());
        let mut back: Vec<String> = queue.tracks.iter().map(|t| t.id.clone()).collect();
        back.sort();
        let mut want: Vec<String> = list.iter().map(|t| t.id.clone()).collect();
        want.sort();
        assert_eq!(back, want);
    }

    /// A queue can hold five thousand songs; spreading one that size keeps every
    /// artist apart and loses nothing, and stays quick (it works on positions, not songs).
    #[test]
    fn a_full_queue_spreads_quickly() {
        let mut rng = fastrand::Rng::with_seed(9);
        let mut tracks: Vec<Track> = (0..5000)
            .map(|i| song(&format!("s{i}"), "T", &format!("Artist {}", i % 120), &format!("R {}", i % 7), 0))
            .collect();
        let started = std::time::Instant::now();
        spread(&mut tracks, &mut rng);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(tracks.len(), 5000);
        assert!(worst_stretch(&tracks) <= 1, "120 artists of about 42 songs each never meet within five");
    }

    /// Smart Shuffle's local picks come from the library, never from the list itself.
    #[test]
    fn smart_picks_come_from_outside_the_list() {
        let mut rng = fastrand::Rng::with_seed(2);
        let list = vec![song("a", "Harbour", "Kai Fen", "Long Road", 0)];
        let pool = vec![
            list[0].clone(),
            song("b", "Ferries", "Kai Fen", "Long Road", 1),
            song("c", "Lanterns", "Kai Fen", "Other", 0),
        ];
        let picks = smart_picks(&list, &pool, 2, "Balanced", &mut rng);
        assert_eq!(picks.len(), 2);
        assert!(picks.iter().all(|t| t.id != "a"));
    }

    /// Kai Fen with `kai` songs in a field of twelve others, under other artists.
    fn library(kai: usize) -> Vec<Track> {
        (0..kai)
            .map(|index| {
                song(
                    &format!("kai-{index}"),
                    &format!("Song {index}"),
                    "Kai Fen",
                    "Long Road",
                    0,
                )
            })
            .chain((0..12).map(|index| {
                song(
                    &format!("other-{index}"),
                    &format!("Track {index}"),
                    &format!("Distant Shore {index}"),
                    "Frost",
                    0,
                )
            }))
            .collect()
    }

    /// A hand-over between the two windows keeps the song, the place in it and
    /// whether it was playing; an old saved queue without the flag reads as stopped.
    #[test]
    fn a_handed_over_queue_reads_back_playing() {
        let q = Queue { current: Some(2), position: 61.5, resume_playing: true, ..Queue::default() };
        let back: Queue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert!(back.resume_playing);
        assert_eq!(back.position, 61.5);
        assert_eq!(back.current, Some(2));
        let old: Queue = serde_json::from_str(r#"{"tracks":[],"current":null}"#).unwrap();
        assert!(!old.resume_playing);
    }
    /// With shuffle on, the song pressed plays first and the rest of the list,
    /// earlier songs included, follows mixed; turning shuffle off restores the list
    /// with the same song still playing.
    #[test]
    fn shuffle_plays_the_chosen_song_first_and_restores_the_order() {
        let list: Vec<Track> = (0..30)
            .map(|i| song(&format!("s{i}"), &format!("Song {i}"), &format!("Artist {}", i % 6), "A", 0))
            .collect();
        let original: Vec<String> = list.iter().map(|t| t.id.clone()).collect();
        let mut queue = Queue { shuffle: true, ..Queue::default() };
        let start = queue.choose(list.clone(), 7);
        assert_eq!(start, 0);
        assert_eq!(queue.tracks[0].id, "s7");
        assert_eq!(queue.tracks.len(), 30);
        let mut ids: Vec<String> = queue.tracks.iter().map(|t| t.id.clone()).collect();
        assert_ne!(ids, original, "the list was mixed");
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 30, "no song lost or doubled");
        queue.current = Some(4);
        let playing = queue.tracks[4].id.clone();
        queue.toggle_shuffle();
        assert!(!queue.shuffle);
        assert_eq!(
            queue.tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
            original,
            "the original order is back"
        );
        assert_eq!(queue.current().map(|t| t.id.clone()), Some(playing), "the same song keeps playing");
        // Shuffle off, a chosen list plays exactly as given.
        let start = queue.choose(list, 7);
        assert_eq!(start, 7);
        assert_eq!(queue.tracks[3].id, "s3");
    }
    fn song(id: &str, title: &str, artist: &str, album: &str, plays: u32) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            source: "Local".into(),
            location: format!("/music/{id}.flac"),
            cover: None,
            thumbnail: String::new(),
            duration: 210.,
            codec: "FLAC".into(),
            bitrate: 0,
            sample_rate: 0,
            bit_depth: 0,
            liked: false,
            blocked: false,
            plays,
            skips: 0,
            modified: 0,
            ..Track::default()
        }
    }

    #[test]
    fn an_older_settings_file_still_loads() {
        let older = serde_json::from_str::<Settings>(r##"{"theme":"Dark","accent":"#5247D1"}"##)
            .expect("settings from an earlier version");
        assert_eq!(older.window, [0., 0., 0., 0.], "nothing remembered");
        assert_eq!(older.sort, "Title", "left in the order it started in");
        assert_eq!(older.viz_style, "bars", "the visualizer it started with");
        let kept = serde_json::from_str::<Settings>(r#"{"window":[120.0,80.0,1100.0,700.0]}"#)
            .expect("settings that remember a window");
        assert_eq!(kept.window, [120., 80., 1100., 700.]);
    }

    #[test]
    fn the_karaoke_knobs_start_where_riff_starts_and_survive_an_upgrade() {
        let settings = Settings::default();
        assert_eq!(
            (
                settings.karaoke_size,
                settings.karaoke_weight,
                settings.karaoke_gap
            ),
            (100., 700., 16.)
        );
        assert_eq!(
            (
                settings.karaoke_align.as_str(),
                settings.karaoke_anim.as_str()
            ),
            ("Center", "Slide")
        );
        // A file written before these knobs existed must still load, with the
        // defaults filled in rather than the app refusing to start.
        let old: Settings = serde_json::from_str(r#"{"volume":0.4,"lyrics_offset":1.5}"#).unwrap();
        assert_eq!(old.volume, 0.4);
        assert_eq!(old.karaoke_size, 100.);
        assert_eq!(old.karaoke_anim, "Slide");
        assert_eq!(
            (
                old.theme_intensity,
                old.theme_brightness,
                old.tint_background
            ),
            (85, 20, false),
            "Riff's own numbers for a theme file that predates the knobs"
        );
    }
    #[test]
    fn clearing_the_queue_keeps_the_playback_switches_and_lets_go_of_the_song() {
        let mut queue = Queue {
            tracks: vec![
                Track {
                    id: "a".into(),
                    ..Track::default()
                },
                Track {
                    id: "b".into(),
                    ..Track::default()
                },
            ],
            current: Some(1),
            shuffle: true,
            repeat: 2,
            position: 42.,
            unshuffled: Vec::new(),
            resume_playing: false,
            smart: false,
            suggested: Vec::new(),
            continued: None,
            chosen: 0,
        };
        assert!(
            queue.clear(),
            "a song was playing when the list was cleared"
        );
        assert!(queue.tracks.is_empty());
        assert_eq!(queue.current, None);
        assert_eq!(queue.position, 0.);
        assert!(
            queue.shuffle,
            "shuffle was the listener's choice, not the list's"
        );
        assert_eq!(queue.repeat, 2);
        let mut empty = Queue::default();
        assert!(!empty.clear());
    }

    #[test]
    fn queue_mutations_preserve_the_playing_occurrence() {
        let t = |s: &str| Track {
            id: s.into(),
            ..Track::default()
        };
        let mut q = Queue {
            tracks: vec![t("a"), t("b"), t("b"), t("c")],
            current: Some(2),
            ..Queue::default()
        };
        q.move_track(0, 3);
        assert_eq!(q.current, Some(1));
        assert!(!q.remove(0));
        assert_eq!(q.current, Some(0));
        q.push_next(t("manual"));
        assert_eq!(q.next(false), Some(1));
        q.repeat = 2;
        assert_eq!(q.next(true), Some(0));
        assert!(q.remove(0));
        assert!(q.current.is_none());
    }
}
