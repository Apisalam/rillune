use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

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
    /// The id the service itself uses: a YouTube video id, a TIDAL track number.
    pub source_id: String,
    /// The service's id for the artist and the record, so their pages can open.
    pub artist_id: String,
    pub album_id: String,
    /// The recording's ISRC, when the service names it; the surest way to find the
    /// same recording on another service.
    pub isrc: String,
    pub explicit: bool,
    /// The best quality the service offers this recording in, as it names it
    /// (`LOSSLESS`, `HI_RES_LOSSLESS`).
    pub quality: String,
}
impl Track {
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
        let file = lofty::read_from_path(&path).ok();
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
            accent: "#B69DF8".into(),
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
        t("Rillune Night", "Dark", "#B69DF8", "classic", 85, 20, "", "", ""),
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
pub fn built_in_presets() -> Vec<Preset> {
    let mut bass = Preset::new("Bass boost", 1., 0., 0., 0., 0.);
    bass.eq = [6., 5., 3.5, 1.5, 0., 0., 0., 0., 0., 0.];
    let mut vocal = Preset::new("Vocal clarity", 1., 0., 0., 0., 0.);
    vocal.eq = [-2., -1.5, -1., 0., 1.5, 3., 3.5, 2.5, 1., 0.];
    vec![
        Preset::new("Default", 1., 0., 0., 0., 0.),
        Preset::new("Speed up", 1.25, 0., 0., 0., 0.),
        Preset::new("Slowed + reverb", 0.85, 0., 0.45, 0., 0.),
        Preset::new("Nightcore", 1.12, 2., 0., 0., 0.),
        Preset::new("Distortion", 1., 0., 0., 0., 0.45),
        bass,
        vocal,
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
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
    pub speed: f32,
    pub pitch: f32,
    pub reverb: f32,
    pub echo: f32,
    pub distortion: f32,
    pub eq: [f32; 10],
    pub quality: String,
    pub device: String,
    pub autoplay: bool,
    pub offline: bool,
    pub recommendation: String,
    pub yt_dlp: String,
    pub ffmpeg: String,
    /// A browser whose saved sign-in the tools may read when a service refuses
    /// anonymous listeners. Empty means no sign-in is offered.
    #[serde(default)]
    pub cookies: String,
    pub spotify_client: String,
    pub tidal_client: String,
    /// The secret that goes with the TIDAL client ID, when the client has one.
    pub tidal_secret: String,
    /// `HIGH`, `LOSSLESS` or `HI_RES_LOSSLESS`.
    pub tidal_quality: String,
    pub soundcloud_client: String,
    pub first_run: bool,
    pub lyrics_offset: f64,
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
    #[serde(default = "shown_by_default")]
    pub lastfm_scrobble: bool,
    /// Closing the window leaves the player in the tray. Riff does this on Windows.
    #[serde(default = "crate::integrations::tray::close_to_tray_by_default")]
    pub close_to_tray: bool,
    /// Ctrl+Shift with Space and the arrows, from anywhere on the desktop.
    pub global_shortcuts: bool,
    /// Look for a new release on GitHub twice a day.
    #[serde(default = "shown_by_default")]
    pub auto_update: bool,
    /// The Unix second of the last look for a release.
    pub update_checked: i64,
    /// A version the listener chose to skip; it is not offered again.
    pub update_skipped: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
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
            speed: 1.,
            pitch: 0.,
            reverb: 0.,
            echo: 0.,
            distortion: 0.,
            eq: [0.; 10],
            quality: "Medium".into(),
            device: String::new(),
            autoplay: true,
            offline: false,
            recommendation: "Balanced".into(),
            yt_dlp: String::new(),
            ffmpeg: String::new(),
            cookies: String::new(),
            spotify_client: String::new(),
            tidal_client: String::new(),
            tidal_secret: String::new(),
            tidal_quality: "LOSSLESS".into(),
            soundcloud_client: String::new(),
            first_run: true,
            lyrics_offset: 0.,
            lyrics_source: crate::lyrics::AUTO.into(),
            translate_to: "en".into(),
            auto_translate: false,
            deepl_key: String::new(),
            cache_mib: 512,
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
            update_skipped: String::new(),
            lastfm_key: String::new(),
            lastfm_secret: String::new(),
            lastfm_scrobble: true,
            close_to_tray: crate::integrations::tray::close_to_tray_by_default(),
            global_shortcuts: false,
        }
    }
}
/// A stretch of songs over which one artist should not repeat.
pub const SPREAD_WINDOW: usize = 5;
/// How many songs by one artist are allowed inside that stretch.
pub const SPREAD_RUN: usize = 2;

/// Rearrange a shuffled list so it does not sound like a shuffled list. A true shuffle
/// puts three songs by the same artist side by side about as often as a listener expects,
/// which is to say often enough to sound stuck on one record. Two within a stretch of five
/// still feels like chance; a third is repaired by trading the song with a later one from
/// elsewhere in the list.
pub fn spread(tracks: &mut Vec<Track>, rng: &mut fastrand::Rng) {
    // Songs are gathered under the artist they belong to — an unnamed song stands
    // alone — and each pile is shuffled, so which Kai Fen song comes first is still
    // chance. What is not left to chance is the order the piles are drawn from.
    let mut piles: Vec<(String, Vec<Track>)> = Vec::new();
    for track in tracks.drain(..) {
        let name = track.artist.to_lowercase();
        match piles.iter_mut().find(|(known, _)| *known == name) {
            Some((_, pile)) => pile.push(track),
            None => piles.push((name, vec![track])),
        }
    }
    for (_, pile) in piles.iter_mut() {
        rng.shuffle(pile);
    }
    piles.sort_by(|(a, _), (b, _)| a.cmp(b));
    let total = tracks.len();
    let mut order: Vec<Track> = Vec::with_capacity(total);
    while piles.iter().any(|(_, pile)| !pile.is_empty()) {
        // How many songs each artist already has in the stretch being built.
        let window = order.len().saturating_sub(SPREAD_WINDOW - 1);
        let recent = |name: &str| {
            order[window..]
                .iter()
                .filter(|track| track.artist.to_lowercase() == name)
                .count()
        };
        // An artist is eligible when its pile still has songs and the stretch is not
        // already full of it. Of those, the pile with the most songs left is drawn
        // first, because it is the one that would otherwise run out of room; a tie is
        // broken by chance, which is what keeps the result a shuffle.
        let mut eligible: Vec<usize> = (0..piles.len())
            .filter(|i| !piles[*i].1.is_empty() && recent(&piles[*i].0) < SPREAD_RUN)
            .collect();
        if eligible.is_empty() {
            // Nothing can be placed without repeating an artist: better to repeat than
            // to stop, which happens only when the list is nearly one artist anyway.
            eligible = (0..piles.len())
                .filter(|i| !piles[*i].1.is_empty())
                .collect();
        }
        let most = eligible
            .iter()
            .map(|i| piles[*i].1.len())
            .max()
            .unwrap_or(0);
        let widest: Vec<usize> = eligible
            .into_iter()
            .filter(|i| piles[*i].1.len() == most)
            .collect();
        let pick = widest[rng.usize(0..widest.len())];
        order.push(piles[pick].1.remove(0));
    }
    // The greedy can reach a point where every artist already fills the stretch — two
    // artists of the same size will do it. Then the song that would repeat is traded
    // forward, to the next place where it fits.
    let mut attempts = order.len();
    while worst_stretch(&order) > SPREAD_RUN && attempts > 0 {
        attempts -= 1;
        let Some(i) = first_crowded(&order) else {
            break;
        };
        let name = order[i].artist.to_lowercase();
        let options: Vec<usize> = (i + 1..order.len())
            .filter(|j| order[*j].artist.to_lowercase() != name && room_at(&order, *j, &name))
            .collect();
        if options.is_empty() {
            break;
        }
        order.swap(i, options[rng.usize(0..options.len())]);
    }
    *tracks = order;
}

/// How many songs by one artist sit in the stretch of `SPREAD_WINDOW` ending at `end`.
fn stretch_count(tracks: &[Track], end: usize, name: &str) -> usize {
    let start = end.saturating_sub(SPREAD_WINDOW - 1);
    tracks[start..=end]
        .iter()
        .filter(|track| track.artist.to_lowercase() == name)
        .count()
}

/// The worst stretch in the list, counted by artist.
fn worst_stretch(tracks: &[Track]) -> usize {
    let mut worst = 0;
    for artist in tracks.iter().map(|track| track.artist.to_lowercase()) {
        if artist.is_empty() {
            continue;
        }
        for end in 0..tracks.len() {
            worst = worst.max(stretch_count(tracks, end, &artist));
        }
    }
    worst
}

/// The first position whose stretch holds too many songs by one artist.
fn first_crowded(tracks: &[Track]) -> Option<usize> {
    (0..tracks.len()).find(|end| {
        let name = tracks[*end].artist.to_lowercase();
        !name.is_empty() && stretch_count(tracks, *end, &name) > SPREAD_RUN
    })
}

/// Whether a song by this artist could sit at `at` instead of what is there now.
fn room_at(tracks: &[Track], at: usize, name: &str) -> bool {
    let start = at.saturating_sub(SPREAD_WINDOW - 1);
    let inside = tracks[start..at]
        .iter()
        .filter(|track| track.artist.to_lowercase() == name)
        .count();
    inside < SPREAD_RUN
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
}
impl Queue {
    /// Put a fresh list in the queue and say which song to start on. With shuffle
    /// on, the chosen song plays first and everything else in the list, before it
    /// as well as after, follows in a spread-out random order.
    pub fn choose(&mut self, tracks: Vec<Track>, index: usize) -> usize {
        self.tracks = tracks.into_iter().take(5000).collect();
        self.current = None;
        self.unshuffled.clear();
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
    pub fn current(&self) -> Option<&Track> {
        self.current.and_then(|i| self.tracks.get(i))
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

#[cfg(test)]
mod tests {
    use super::*;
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
        for trial in 0..40 {
            let mut tracks = library(4);
            let before = tracks.clone();
            rng.shuffle(&mut tracks);
            spread(&mut tracks, &mut rng);
            for i in 0..tracks.len() {
                let same = stretch_count(&tracks, i, "kai fen");
                assert!(
                    same <= SPREAD_RUN,
                    "trial {trial}: {same} Kai Fen songs inside a stretch of {SPREAD_WINDOW} at {i}: {}",
                    tracks
                        .iter()
                        .map(|track| if track.artist == "Kai Fen" { "K" } else { "O" })
                        .collect::<String>()
                );
            }
            let mut ids: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
            ids.sort();
            let mut expected: Vec<String> = before.iter().map(|track| track.id.clone()).collect();
            expected.sort();
            assert_eq!(ids, expected, "spreading rearranges, it never loses a song");
        }
    }

    /// A list that is half one artist cannot always be spread that far. The honest
    /// promise is that spreading helps: never worse than it was, and never further than
    /// one song over the limit.
    #[test]
    fn a_list_that_is_half_one_artist_is_spread_as_far_as_it_can_be() {
        let mut rng = fastrand::Rng::with_seed(11);
        for _ in 0..20 {
            let mut tracks = library(8);
            rng.shuffle(&mut tracks);
            let plain = worst_stretch(&tracks);
            spread(&mut tracks, &mut rng);
            let spread = worst_stretch(&tracks);
            assert!(
                spread <= SPREAD_RUN + 1,
                "a crowded list still ends up within one song of the limit, not {spread}"
            );
            assert!(
                spread <= plain,
                "spreading never makes a crowded list more crowded"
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
