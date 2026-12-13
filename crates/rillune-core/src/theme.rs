//! Riff's colour tokens, copied from `src/renderer/styles.css` and
//! `src/renderer/index.html` of Riff 44.2.0. The values are the same Material 3
//! tokens the Electron build uses, so the two apps share one palette.

/// One flat colour set. Values are 24-bit RGB, matching the CSS hexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    /// `--md-sys-color-surface-container-lowest`.
    pub lowest: u32,
    /// `--md-sys-color-surface-container-low`.
    pub low: u32,
    pub panel: u32,
    pub raised: u32,
    pub highest: u32,
    /// `--md-sys-color-surface-dim`, the sunken side of the ladder.
    pub dim: u32,
    /// `--md-sys-color-surface-bright`, the raised side of the ladder.
    pub bright: u32,
    pub foreground: u32,
    pub muted: u32,
    pub outline: u32,
    pub border: u32,
    pub danger: u32,
    /// `--md-sys-color-primary`: the accent after Riff's palette engine has
    /// pushed it onto the Material lightness ladder.
    pub accent: u32,
    pub on_accent: u32,
    pub accent_container: u32,
    pub on_accent_container: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
}

/// The `:root` block of styles.css. Riff paints with these for the moment
/// before `applyTheme` runs; [`live`] is what the running app actually shows.
pub const DARK: Palette = Palette {
    background: 0x121214,
    lowest: 0x0d0e0f,
    low: 0x1a1b1e,
    panel: 0x1e1f22,
    raised: 0x28292c,
    highest: 0x333438,
    dim: 0x121214,
    bright: 0x38383a,
    foreground: 0xe6e6e8,
    muted: 0xcac4d0,
    outline: 0x938f99,
    border: 0x49454f,
    danger: 0xf2b8b5,
    accent: 0x5247d1,
    on_accent: 0xffffff,
    accent_container: 0x282366,
    on_accent_container: 0xe0dfff,
    secondary_container: 0x4a4458,
    on_secondary_container: 0xe8def8,
};

/// Light tokens. Riff's stylesheet carries no light ladder of its own, so the
/// surfaces here are the ones `generateM3Palette` writes for the default
/// accent, and the page colour is the mix its CSS uses for `--panel-bg`:
/// `color-mix(in srgb, var(--page-bg) 96.5%, black 3.5%)`.
pub const LIGHT: Palette = Palette {
    background: 0xfafafc,
    lowest: 0xededed,
    low: 0xe3e3e3,
    panel: mix(0xfafafc, 0x000000, 35),
    raised: mix(0xfafafc, 0x000000, 65),
    highest: 0xd4d4d4,
    dim: 0xcccccc,
    bright: 0xe8e8e8,
    foreground: 0x1d1b20,
    muted: 0x49454f,
    outline: 0x79747e,
    border: 0xcac4d0,
    danger: 0xba1a1a,
    accent: 0x433c90,
    on_accent: 0xfefbff,
    accent_container: 0xbbb6f1,
    on_accent_container: 0x1c1843,
    secondary_container: 0xcac8df,
    on_secondary_container: 0x21202d,
};

/// Blend two colours: `percent` is the share of `right` in thousandths, which is
/// how Riff writes `color-mix(... 96.5%, black 3.5%)`.
pub const fn mix(left: u32, right: u32, percent: u32) -> u32 {
    let keep = 1000 - percent;
    let red = (((left >> 16) & 0xff) * keep + ((right >> 16) & 0xff) * percent) / 1000;
    let green = (((left >> 8) & 0xff) * keep + ((right >> 8) & 0xff) * percent) / 1000;
    let blue = ((left & 0xff) * keep + (right & 0xff) * percent) / 1000;
    red << 16 | green << 8 | blue
}

/// What light mode wears where nobody chose an accent: a soft peach, terracotta where
/// something is lit.
pub const LIGHT_ACCENT: u32 = 0xD49C83;

/// The accent row a person sees in Riff: seven named swatches in index.html.
pub const ACCENTS: [(&str, u32); 7] = [
    ("Purple", 0xb69df8),
    ("Blue", 0x7aa7ff),
    ("Teal", 0x56c5c5),
    ("Green", 0x6dd58c),
    ("Amber", 0xf5b83d),
    ("Red", 0xf28b82),
    ("Pink", 0xf48fb1),
];

/// Riff 44.2.0 moves new installs to this hue (`riff_defaults_v44_hue246`).
pub const DEFAULT_ACCENT: u32 = 0x5247d1;

/// Shapes follow Riff's `--md-shape-corner-*` steps.
pub const RADIUS_EXTRA_SMALL: f32 = 4.;
pub const RADIUS_SMALL: f32 = 8.;
pub const RADIUS_MEDIUM: f32 = 12.;
pub const RADIUS_LARGE: f32 = 16.;
pub const RADIUS_EXTRA_LARGE: f32 = 28.;
pub const RADIUS_PILL: f32 = 9999.;

/// Layout sizes from Riff's CSS: title bar 40, top nav 64, the 84 pixel icon
/// rail, a 98 pixel player bar, a 296 pixel expanded sidebar and an 8 pixel
/// gutter. The rail is 84 pixels wide (`body:not(.sidebar-expanded) .sidebar`)
/// even though the base `.sidebar` rule says 80, and it is the later rule that
/// reaches the screen.
pub const TITLE_BAR: f32 = 40.;
pub const TOP_NAV: f32 = 64.;
pub const RAIL: f32 = 84.;
pub const DRAWER: f32 = 296.;
pub const PLAYER_BAR: f32 = 98.;
pub const GUTTER: f32 = 8.;
/// `.sidebar` pads itself 16 pixels top and bottom with a 12 pixel gap between
/// the groups in the nav column.
pub const RAIL_PADDING: f32 = 16.;
pub const RAIL_GAP: f32 = 12.;
/// `.rail-icon-btn` is a 44 pixel square with the medium corner, and the rail
/// divider is 32 pixels of `surface-container-high` one pixel tall.
pub const RAIL_ACTION: f32 = 44.;
pub const RAIL_DIVIDER: f32 = 32.;
/// The expanded sidebar is `12px 12px 10px 12px` with an 8 pixel gap.
pub const SIDEBAR_PADDING: f32 = 12.;
pub const SIDEBAR_GAP: f32 = 8.;
/// `.sb-bottom-icon-bar` is a 44 pixel row holding 40 pixel buttons.
pub const BOTTOM_BAR_H: f32 = 44.;
/// `.sb-bottom-icon-btn` squares off at 20 pixels when active and its hover
/// layer is `on-surface` at 10% instead of the usual 8%.
pub const BOTTOM_BAR_HOVER: f32 = 0.10;
pub const BOTTOM_BAR_RADIUS: f32 = 20.;
/// What a labelled footer button costs across the sidebar: its padding, the glyph, the gap
/// to the word, and the word itself at roughly 0.58 of the type size per character. Three
/// of them side by side needed more than a 296 pixel drawer can give, which is how the word
/// "Settings" came to be cut in half; one labelled row and two icon squares fit.
pub const FOOTER_PADDING: f32 = 32.;
pub const FOOTER_ICON: f32 = 22.;
pub const FOOTER_GAP: f32 = 8.;
pub const FOOTER_WORD_PER_CHAR: f32 = 0.58;

pub fn footer_label_width(word: &str, size: f32) -> f32 {
    FOOTER_PADDING
        + FOOTER_ICON
        + FOOTER_GAP
        + word.chars().count() as f32 * size * FOOTER_WORD_PER_CHAR
}

/// The width the expanded sidebar has left inside its padding.
pub fn sidebar_inner() -> f32 {
    DRAWER - SIDEBAR_PADDING * 2.
}
/// `--right-panel-width` defaults to 340 (260 minimum). `.right-panel` is a 28
/// pixel radius column on `surface-container-low`, padded 24 with 24 pixels
/// pulled off the top for its floating header, and a live gap of 12. Its cover
/// is `clamp(240px, width - 36px, 320px)` at the large radius; the header
/// actions sit in a pill of 32 pixel buttons.
pub const RIGHT_PANEL: f32 = 340.;
pub const RIGHT_PANEL_RADIUS: f32 = RADIUS_EXTRA_LARGE;
/// `.right-panel` is `width: var(--right-panel-width, 340px)` with
/// `min-width: 260px` and `max-width: min(720px, 100vw − 300px)`. Riff lets you
/// drag that width; Rillune keeps the same bounds and offers the widths in
/// Settings until there is a drag handle.
/// The three widths the settings page offers for the panel on the right. Between them
/// sits whatever width a person drags it to.
pub const RIGHT_PANEL_COMFORTABLE: f32 = 340.;
pub const RIGHT_PANEL_ROOMY: f32 = 420.;
pub const RIGHT_PANEL_WIDE: f32 = 520.;

pub const RIGHT_PANEL_MIN: f32 = 260.;
pub const RIGHT_PANEL_MAX: f32 = 720.;
/// The room Riff always leaves for the rest of the window.
pub const RIGHT_PANEL_KEEP: f32 = 300.;
/// `.panel-resize-edge` is a 12 pixel strip hanging 5 pixels outside the panel's
/// left edge; inside it a 2 pixel bar at radius 1 runs from 14% to 86% of the
/// height in `primary`, invisible until you are on it or dragging it, when it
/// sits at 70%.
pub const PANEL_EDGE_WIDTH: f32 = 18.;
pub const PANEL_EDGE_OFFSET: f32 = -12.;
pub const PANEL_EDGE_BAR: f32 = 2.;
pub const PANEL_EDGE_INSET: f32 = 0.14;
pub const PANEL_EDGE_ALPHA: f32 = 0.7;
pub const RIGHT_PANEL_PADDING: f32 = 24.;
/// Riff's clamp for the now playing column: no narrower than 260, no wider than
/// 720, and never so wide that the page beside it keeps less than 300 pixels.
pub fn panel_width(requested: f32, viewport: f32) -> f32 {
    let cap = (viewport - RIGHT_PANEL_KEEP).max(RIGHT_PANEL_MIN);
    requested.clamp(RIGHT_PANEL_MIN, RIGHT_PANEL_MAX.min(cap))
}

/// The cover in the now playing column: as wide as the column allows, and never so tall
/// that the words under it have no room.
pub fn panel_art(width: f32, window_height: f32) -> f32 {
    (width - 2. * RIGHT_PANEL_PADDING).min((window_height * 0.4).max(160.)).max(120.)
}

/// Pulled in further than this the column closes.
pub const RIGHT_PANEL_CLOSE: f32 = 170.;

/// The width the panel ends up with when the edge is dragged to `x` in a window
/// this wide: the panel sits on the right, so its width is whatever is left of
/// the cursor, put through Riff's clamp.
pub fn panel_width_from_edge(viewport: f32, x: f32) -> f32 {
    panel_width(viewport - x, viewport)
}

/// `.right-panel` is a 12 pixel column: the base rule says 24 and the live
/// override at 13401 pins it to 12.
pub const RIGHT_PANEL_GAP: f32 = 12.;
pub const RIGHT_PANEL_HEADER_SPACE: f32 = 56.;
pub const RIGHT_PANEL_ART: f32 = 304.;
/// `.right-panel.lyrics-empty` grows the cover to `clamp(268px, width − 28px,
/// 356px)` because the lyrics block is gone.
pub const RIGHT_PANEL_ART_EMPTY: f32 = 312.;
pub const RIGHT_PANEL_ART_RADIUS: f32 = RADIUS_LARGE;
pub const RIGHT_PANEL_ART_GAP: f32 = 8.;
pub const RIGHT_PANEL_TITLE: f32 = scaled(16.);
pub const RIGHT_PANEL_ARTIST: f32 = scaled(12.);
pub const RIGHT_PANEL_ACTION: f32 = 32.;
pub const RIGHT_PANEL_ACTION_GLYPH: f32 = 16.;
pub const RIGHT_PANEL_ACTION_GAP: f32 = 6.;
/// `.lyrics-container` is padded `0 8px`. A `.lyric-line` is 18 pixels at the
/// font scale, weight 600, line-height 1.45, padded 8 by 12 at the medium
/// corner, and waits at 45% opacity until it is the line being sung. The words
/// of the active line go full `on-surface`, the word being sung goes `primary`,
/// and words ahead of it stay at 85%.
pub const LYRICS_PADDING: f32 = 8.;
pub const LYRIC_LINE: f32 = scaled(18.);
pub const LYRIC_LINE_HEIGHT: f32 = LYRIC_LINE * 1.45;
pub const LYRIC_LINE_PADDING_Y: f32 = 8.;
pub const LYRIC_LINE_PADDING_X: f32 = 12.;
pub const LYRIC_LINE_MUTED: f32 = 0.45;
/// A colour written as `#RRGGBB`, or nothing for anything else.
pub fn hex(value: &str) -> Option<u32> {
    let v = value.trim().strip_prefix('#')?;
    (v.len() == 6).then(|| u32::from_str_radix(v, 16).ok()).flatten()
}
/// `a` moved `t` of the way to `b`, channel by channel.
pub fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, shift: u32| ((c >> shift) & 0xff) as f32;
    let one = |shift: u32| (ch(a, shift) + (ch(b, shift) - ch(a, shift)) * t).round().clamp(0., 255.) as u32;
    (one(16) << 16) | (one(8) << 8) | one(0)
}
/// The generated palette with the listener's own background, surface and text laid
/// over it. Each one is optional; the ladder of surfaces between background and text
/// is rebuilt from whatever was given, so every raised card still steps up evenly.
pub fn customise(mut p: Palette, background: &str, surface: &str, text: &str) -> Palette {
    let (bg, sf, tx) = (hex(background), hex(surface), hex(text));
    if bg.is_none() && sf.is_none() && tx.is_none() {
        return p;
    }
    let text = tx.unwrap_or(p.foreground);
    let back = bg.unwrap_or(p.background);
    let card = sf.unwrap_or_else(|| blend(back, text, 0.06));
    p.background = back;
    p.dim = back;
    p.lowest = blend(back, card, 0.4);
    p.low = blend(back, card, 0.7);
    p.panel = card;
    p.raised = blend(card, text, 0.06);
    p.highest = blend(card, text, 0.11);
    p.bright = blend(card, text, 0.16);
    p.foreground = text;
    p.muted = blend(text, card, 0.32);
    p.outline = blend(text, card, 0.55);
    p.border = blend(text, card, 0.8);
    p.secondary_container = blend(card, p.accent, 0.22);
    p.on_secondary_container = text;
    // What is chosen, and the mixes' covers, sit on these surfaces too: the light ladder's
    // pale container would stand out on a dark page of one's own, and the dark one's on a light.
    p.accent_container = blend(card, p.accent, 0.3);
    p.on_accent_container = [text, 0x000000, 0xffffff]
        .into_iter()
        .find(|&ink| contrast(ink, p.accent_container) >= 4.5)
        .unwrap_or(if contrast(0x000000, p.accent_container) > contrast(0xffffff, p.accent_container) { 0x000000 } else { 0xffffff });
    p
}
/// The corner multiplier and row padding a shape choice gives the Rillune look.
pub fn shape(corners: &str, density: &str) -> (f32, f32) {
    let radius = match corners {
        "Sharp" => 0.25,
        "Round" => 1.5,
        _ => 1.,
    };
    let padding = match density {
        "Compact" => 0.6,
        "Spacious" => 1.45,
        _ => 1.,
    };
    (radius, padding)
}

/// The speaker glyph for a volume: crossed out when silent, one wave when quiet,
/// two waves above a third.
pub fn volume_glyph(volume: f32) -> &'static str {
    if volume <= 0.001 {
        "volume-off"
    } else if volume < 0.34 {
        "volume-low"
    } else {
        "volume"
    }
}
/// Timed lyrics in the panel, in the Beautiful Lyrics manner: large, bold, airy.
pub const LYRIC_FLOW: f32 = scaled(22.);
pub const LYRIC_FLOW_GAP: f32 = 14.;
pub const LYRIC_WORD_AHEAD: f32 = 0.85;
pub const LYRIC_WORD_GAP: f32 = 4.;
/// `.track-row` is `gap: 16px; padding: 10px 18px` at a 10 pixel corner. The
/// thumb is 44 pixels at the medium corner with a 20 pixel `outline` fallback,
/// the index column is 24 pixels of `outline` type, the two text lines sit 3
/// pixels apart, and the row actions are 32 pixel buttons that Riff keeps
/// hidden until the row is hovered.
/// `.tracks-list` holds its rows 4 pixels apart.
pub const ROW_LIST_GAP: f32 = 4.;
pub const ROW_GAP: f32 = 16.;
pub const ROW_PADDING_X: f32 = 18.;
/// The width the "what this file is" column may take in a detailed look.
pub const ROW_TECH_MAX_WIDTH: f32 = 250.;
pub const ROW_TECH_TEXT: f32 = 11.5;
pub const ROW_PADDING_Y: f32 = 10.;
pub const ROW_RADIUS: f32 = 10.;
pub const ROW_THUMB: f32 = 44.;
/// The cover cache keeps two sizes. A row or a list asks for the small one; the now
/// playing panel and the cards ask for the large one. Decoding a 640 pixel picture for
/// a 48 pixel square is fourteen times more image than anyone can see, and it is the
/// single largest thing a big library puts in memory.
pub const COVER_SMALL: u32 = 192;
pub const COVER_LARGE: u32 = 640;
/// A cover shown no wider than this is served from the small file.
pub const COVER_SMALL_MAX: f32 = 96.;
/// Decoded pictures the window may keep while nobody is looking at them: a few
/// dozen covers. Anything on screen is kept regardless.
pub const IMAGE_BUDGET: usize = 24 * 1024 * 1024;
pub const ROW_THUMB_GLYPH: f32 = 20.;
pub const ROW_INDEX_WIDTH: f32 = 24.;
pub const ROW_INDEX: f32 = scaled(12.);
pub const ROW_ARTIST: f32 = scaled(12.);
pub const ROW_INFO_GAP: f32 = 3.;
pub const ROW_DURATION: f32 = scaled(12.);
pub const ROW_ACTION: f32 = 32.;
/// The clock at the end of a row. Six glyphs at `ROW_DURATION` type — `999:59`, the
/// longest time a stream can report — is what the row has to hold room for.
pub const ROW_CLOCK_WIDTH: f32 = 48.;
/// Four buttons is the most a row carries: like, play next, add to playlist and the
/// download mark when the song can be fetched. The cluster holds them at four pixels
/// apart, which is what `track-row-actions` does.
pub const ROW_MAX_ACTIONS: usize = 4;
pub const ROW_ACTION_GAP: f32 = 4.;
/// A row's words column may be squeezed, but never past the point where a title is
/// still worth reading.
pub const ROW_WORDS_MIN: f32 = 100.;
/// A right-click menu on a song: Riff's own menu is 220 pixels across its widest
/// words, and Rillune's longest item is shorter than that.
pub const ROW_MENU_WIDTH: f32 = 220.;
/// How many songs one page of a list holds. Only the rows on screen are drawn, so the
/// number is about how much of the catalogue is held in memory at once, not what is
/// painted.
pub const PAGE_ROWS: usize = 500;
/// A page of artists or records. It is smaller than a page of songs on purpose: names
/// are drawn whole rather than virtualised, and a window shows a dozen of them, so a
/// page of a hundred was work nobody could see the end of.
pub const PAGE_GROUPS: usize = 50;

/// The page after this one, for a page of any size. A short page is the last one, so
/// there is nothing after it and the button does nothing.
pub fn next_offset_at(offset: usize, shown: usize, page: usize) -> Option<usize> {
    (shown == page).then(|| offset + page)
}
/// The page before this one, never before the first.
pub fn previous_offset_at(offset: usize, page: usize) -> usize {
    offset.saturating_sub(page)
}
/// Whether turning pages is worth showing at all: a list that fits in one page needs
/// no controls pretending to work.
pub fn pager_shown(total: usize) -> bool {
    pager_shown_at(total, PAGE_ROWS)
}
pub fn pager_shown_at(total: usize, page: usize) -> bool {
    total > page
}

pub fn row_words(inner: f32) -> f32 {
    let actions = crate::theme::ROW_MAX_ACTIONS as f32 * ROW_ACTION
        + (ROW_MAX_ACTIONS - 1) as f32 * ROW_ACTION_GAP;
    inner - 4. * ROW_GAP - ROW_INDEX_WIDTH - ROW_THUMB - ROW_CLOCK_WIDTH - actions
}
/// `.main-content` is a `surface-container-low` panel at the extra-large radius,
/// padded `22px 14px 120px 22px`; the live rule takes the bottom padding down to
/// 24. It is a panel, not transparent — the transparent variant only applies
/// under `body.no-clip-fx`.
pub const MAIN_RADIUS: f32 = RADIUS_EXTRA_LARGE;
pub const MAIN_PADDING_TOP: f32 = 22.;
pub const MAIN_PADDING_X: f32 = 14.;
pub const MAIN_PADDING_BOTTOM: f32 = 24.;
/// Home is `.sp-home`: a 28 pixel column, 40 pixels of air at the bottom./// `.sp-section h2` is 22 pixels at weight 700 with 14 pixels below it. The
/// greeting tiles are 64 pixels tall with a flush 64 pixel cover and 12 pixels
/// of radius; the card shelves are 180 pixel columns 16 pixels apart with a 14
/// pixel cover corner, a 14.5 pixel title 10 pixels under the cover and a 12.5
/// pixel subtitle 2 pixels under that.
pub const HOME_GAP: f32 = 28.;
pub const HOME_PADDING_BOTTOM: f32 = 40.;
pub const HOME_SECTION_TITLE: f32 = 22.;
pub const HOME_SECTION_GAP: f32 = 14.;
pub const HOME_TILE_HEIGHT: f32 = 64.;
pub const HOME_TILE_COVER: f32 = 64.;
pub const HOME_TILE_GAP: f32 = 12.;
pub const HOME_TILE_RADIUS: f32 = 12.;
pub const HOME_CARD: f32 = 180.;
pub const HOME_CARD_GAP: f32 = 16.;
pub const HOME_CARD_RADIUS: f32 = 14.;
pub const CARD_TITLE: f32 = 14.5;
pub const CARD_TITLE_GAP: f32 = 10.;
pub const CARD_SUB: f32 = 12.5;
pub const CARD_SUB_GAP: f32 = 2.;
/// Settings is a page over a dim scrim: `#view-settings` is a 52% black wash
/// padded 28 holding a `min(1060px, 94vw)` by `min(750px, 88vh)` card at the
/// extra-large radius on `surface-container-low`. Its nav is 256 pixels of
/// `surface-container-lowest` padded `18px 12px` with 48 pixel pills whose type
/// is `14.5 × 1.1875`; the pane is padded `28px 68px 40px 32px`, its sections
/// are 12 pixels apart under a 13.6 pixel label, and a row is a
/// `surface-container` card at a 16 pixel corner.
pub const SETTINGS_SCRIM: f32 = 0.52;
pub const SETTINGS_SCRIM_PADDING: f32 = 28.;
pub const SETTINGS_WIDTH: f32 = 1060.;
pub const SETTINGS_WIDTH_VIEWPORT: f32 = 0.94;
pub const SETTINGS_HEIGHT: f32 = 750.;
pub const SETTINGS_HEIGHT_VIEWPORT: f32 = 0.88;
pub const SETTINGS_RADIUS: f32 = RADIUS_EXTRA_LARGE;
pub const SETTINGS_NAV: f32 = 256.;
pub const SETTINGS_NAV_PADDING_Y: f32 = 18.;
pub const SETTINGS_NAV_PADDING_X: f32 = 12.;
pub const SETTINGS_NAV_GAP: f32 = 4.;
/// How many categories the settings card carries, so the stacked nav row can be
/// held to size. The view asserts its own list against this.
pub const SETTINGS_TABS: usize = 5;
/// Two short settings share a row with this much air between them.
pub const SETTING_PAIR_GAP: f32 = 12.;
/// A setting has to be findable without reading a page of it, so no group on the settings
/// page holds more rows than this. Short ones pair up instead.
pub const SETTINGS_MAX_ITEMS: usize = 6;
pub const SETTINGS_NAV_ITEM: f32 = 48.;
pub const SETTINGS_NAV_PADDING: f32 = 18.;
pub const SETTINGS_NAV_TYPE: f32 = scaled(14.5);
pub const SETTINGS_NAV_ICON: f32 = 20.;
pub const SETTINGS_SEARCH_HEIGHT: f32 = 42.;
pub const SETTINGS_PANE_PADDING_TOP: f32 = 28.;
pub const SETTINGS_PANE_PADDING_RIGHT: f32 = 68.;
pub const SETTINGS_PANE_PADDING_BOTTOM: f32 = 40.;
pub const SETTINGS_PANE_PADDING_LEFT: f32 = 32.;
pub const SETTINGS_SECTION_GAP: f32 = 12.;
pub const SETTINGS_SECTIONS_GAP: f32 = 24.;
pub const SETTINGS_SECTION_TITLE: f32 = 13.6;
pub const SETTING_ITEM_RADIUS: f32 = 16.;
/// `.setting-item` sets its label row and its hint 8 pixels apart.
pub const SETTING_ITEM_GAP: f32 = 8.;
pub const SETTING_ITEM_MIN: f32 = 48.;
pub const SETTING_ITEM_PADDING_Y: f32 = 10.;
pub const SETTING_ITEM_PADDING_X: f32 = 16.;
pub const SETTING_ITEM_TALL_PADDING_Y: f32 = 14.;
pub const SETTING_ITEM_TALL_PADDING_X: f32 = 18.;
pub const SETTING_LABEL: f32 = scaled(13.);
pub const SETTING_HINT: f32 = scaled(12.);
pub const SETTING_HINT_ALPHA: f32 = 0.78;
pub const SEGMENT_PADDING: f32 = 4.;
pub const SEGMENT_GAP: f32 = 4.;
pub const SEGMENT_BUTTON_PADDING_Y: f32 = 6.;
pub const SEGMENT_BUTTON_PADDING_X: f32 = 16.;
pub const SEGMENT_TYPE: f32 = scaled(12.);
pub const SETTINGS_CLOSE: f32 = 20.;
/// The search page is its own layout in Riff, measured from `styles.css` 11868
/// (chips), 1681 (section heads), 9275 (the album shelf) and 9350 (cards).
///
/// `.search-filter-chips` is a wrapping row with an 8 pixel gap and 14 pixels
/// of air under it.
pub const SEARCH_CHIPS_GAP: f32 = 8.;
pub const SEARCH_CHIPS_BOTTOM: f32 = 14.;
/// `.search-chip` is a 32 pixel pill, padded 14, radius `corner-l` 16, at 13px
/// flat weight 500; the chosen chip is `primary-container` at weight 600.
/// How long a blurred search box keeps its suggestions, so a click on one of them
/// still lands before the popup goes away.
pub const SUGGESTIONS_LINGER_MS: u64 = 180;

pub const SEARCH_CHIP_HEIGHT: f32 = 32.;
pub const SEARCH_CHIP_PADDING: f32 = 14.;
pub const SEARCH_CHIP_RADIUS: f32 = 16.;
pub const SEARCH_CHIP_TYPE: f32 = 13.;
/// `.section-sub-header h3` on a search section is 20 at the font scale, bold,
/// with 12 pixels under it; `.search-albums-section` puts 24 pixels between
/// sections.
pub const SEARCH_SECTION_TITLE: f32 = scaled(20.);
pub const SEARCH_SECTION_TITLE_GAP: f32 = 12.;
pub const SEARCH_SECTIONS_GAP: f32 = 24.;
/// `.search-albums-row` is a horizontal shelf: 16 pixel gap, 4 pixels above and
/// 12 below, and its scrollbar is hidden rather than styled.
pub const SEARCH_SHELF_GAP: f32 = 16.;
pub const SEARCH_SHELF_PADDING_TOP: f32 = 4.;
pub const SEARCH_SHELF_PADDING_BOTTOM: f32 = 12.;
/// `.search-album-card` is a 172 pixel column with a 10 pixel gap; its cover
/// box is 172 square at radius 18 on `surface-container`.
pub const SEARCH_CARD: f32 = 172.;
pub const SEARCH_CARD_GAP: f32 = 10.;
pub const SEARCH_COVER: f32 = 172.;
pub const SEARCH_COVER_RADIUS: f32 = 18.;
/// `.search-album-title` is 13 at the scale at weight 600, `.search-album-sub`
/// is 12 at the scale in `on-surface-variant`; both cut off with an ellipsis.
pub const SEARCH_CARD_TITLE: f32 = scaled(13.);
pub const SEARCH_CARD_SUB: f32 = scaled(12.);
/// `.search-artist-avatar-wrap` is a 64 pixel circle on `surface-container`;
/// the name is 16 at the scale at weight 700 over a 12 at the scale label,
/// 2 pixels apart.
pub const SEARCH_AVATAR: f32 = 64.;
pub const SEARCH_ARTIST_NAME: f32 = scaled(16.);
pub const SEARCH_ARTIST_LABEL: f32 = scaled(12.);
pub const SEARCH_ARTIST_INFO_GAP: f32 = 2.;
/// `#search-artist-card-container .search-artist-card` is a 420 pixel maximum
/// card: 20 pixels of padding, radius 20, an 18 pixel gap, and 16 pixels of air
/// between cards.
pub const SEARCH_ARTIST_CARD_MAX: f32 = 420.;
pub const SEARCH_ARTIST_CARD_PADDING: f32 = 20.;
pub const SEARCH_ARTIST_CARD_RADIUS: f32 = 20.;
pub const SEARCH_ARTIST_CARD_GAP: f32 = 18.;
pub const SEARCH_ARTIST_CARDS_GAP: f32 = 16.;
/// Sound Lab. Riff draws `.eq-row` as a `44px 1fr 56px` grid — name, slider, value —
/// padded `12px 16px` at radius 4 on `surface-container-high`, gap 12. Rillune keeps
/// those paddings, radius and gap but lays each control differently: the name and its
/// value share a line and the slider sits under them, six of those cells in two columns
/// above the ten bands. One column of full-width rows left the other half of a 540
/// pixel card empty.
pub const EQ_ROW_RADIUS: f32 = 4.;
pub const EQ_ROW_PADDING_Y: f32 = 12.;
pub const EQ_ROW_PADDING_X: f32 = 16.;
pub const EQ_ROW_GAP: f32 = 12.;
/// `.eq-name` is 13 at the scale at weight 500 in `on-surface-variant`, and
/// `.eq-val` is 12 at the scale at weight 500 in `primary`, right aligned.
pub const EQ_NAME: f32 = scaled(13.);
pub const EQ_VALUE: f32 = scaled(12.);
/// `.eq-section-10band` starts 14 pixels lower behind an outline hairline with
/// 12 pixels of padding above it; `.eq-section-header` puts 8 pixels under the
/// heading, `.eq-spotify-stage` is 120 pixels tall and `.eq-spotify-label` is
/// 11 at the scale.
pub const EQ_SECTION_TOP: f32 = 14.;
pub const EQ_SECTION_PADDING: f32 = 12.;
pub const EQ_SECTION_HEADER_GAP: f32 = 8.;
pub const EQ_STAGE: f32 = 120.;
pub const EQ_BAND_LABEL: f32 = scaled(11.);
/// `.search-box-wrapper` is `min(560px, …)`.
pub const SEARCH_MAX: f32 = 560.;
/// The search box shrinks before the window controls are pushed off the screen: this is
/// how narrow it may get before the bar stops giving it room.
pub const SEARCH_MIN: f32 = 200.;
/// `.top-nav` is padded 24 with a 24 pixel gap; its arrows are 34 pixel circles
/// and the menu button is a 36 pixel circle.
pub const TOP_NAV_PADDING: f32 = 24.;
pub const TOP_NAV_GAP: f32 = 24.;
/// Below this window width the top bar packs its gaps tighter, which is what keeps the
/// window buttons on the screen at the smallest size the app allows.
pub const TOP_NAV_COMPACT_BELOW: f32 = 1120.;
pub const TOP_NAV_GAP_COMPACT: f32 = 12.;
/// The brand block at its narrowest: the mark, a gap, and a few letters of the name.
pub const TOP_NAV_BRAND_MIN: f32 = 76.;
/// An icon button in the top bar.
pub const TOP_NAV_BUTTON: f32 = 40.;
pub const NAV_ARROW: f32 = 34.;
pub const MENU_BUTTON: f32 = 36.;
/// `.nav-badge` is 9 pixels of type at the font scale, padded 1 by 5.
pub const NAV_BADGE: f32 = scaled(9.);
/// `.sidebar-nav .nav-item` is a 48 pixel circle holding a 24 pixel glyph.
pub const NAV_ITEM: f32 = 48.;
pub const NAV_ICON: f32 = 24.;
/// `.search-box` is 44 pixels tall with 16 pixels of side padding.
pub const SEARCH_FIELD: f32 = 44.;
pub const SEARCH_PADDING: f32 = 16.;
/// The volume slider in the player bar: 80 pixels wide.
pub const VOLUME_WIDTH: f32 = 80.;
/// `.app-layout` is `gap: 16px; padding: 0 16px; margin-bottom: 16px`, and
/// `.playbar` is fixed 16 pixels from the left, right and bottom edges.
pub const LAYOUT_GAP: f32 = 16.;
pub const LAYOUT_PADDING: f32 = 16.;
pub const PLAYBAR_INSET: f32 = 16.;
/// `.playbar` is a 98 pixel bar at the extra-large radius with a
/// `minmax(0,1fr) auto minmax(0,1fr)` grid and a 16 pixel gap. The centre
/// column is `clamp(340px, 40vw, 580px)`.
pub const PLAYBAR_GAP: f32 = 16.;
pub const PLAYBAR_CENTER_MIN: f32 = 340.;
pub const PLAYBAR_CENTER_MAX: f32 = 580.;
pub const PLAYBAR_CENTER_VIEWPORT: f32 = 0.4;
/// `.playback-controls` is a 6 pixel row of 36 pixel transparent circles with
/// 18 pixel glyphs that brighten from `on-surface` at 55% to full on hover.
pub const CONTROL_GAP: f32 = 6.;
pub const CONTROL_BUTTON: f32 = 36.;
pub const CONTROL_GLYPH: f32 = 18.;
pub const CONTROL_MUTED: f32 = 0.55;
/// `.btn-play-pause` is a 48 pixel circle carrying a 28 pixel glyph.
pub const PLAY_BUTTON: f32 = 48.;
pub const PLAY_GLYPH: f32 = 28.;
/// `.playbar-left` holds a 72 pixel cover at radius 12 lifted 12 pixels above
/// the bar, with a 14 pixel gap and 14 pixels of left padding.
pub const PLAYBAR_ART: f32 = 72.;
pub const PLAYBAR_ART_LIFT: f32 = 12.;
pub const PLAYBAR_LEFT_GAP: f32 = 14.;
pub const PLAYBAR_LEFT_PADDING: f32 = 14.;
/// The title column is a 4 pixel column with 6 pixels of right padding.
pub const TRACK_META_GAP: f32 = 4.;
/// `.scrubber-track-container` is 28 pixels tall and carries a 40 pixel wave.
pub const SCRUBBER_HEIGHT: f32 = 28.;
pub const WAVE_HEIGHT: f32 = 40.;
/// `.time-label` is 12 pixels of tabular type in a 36 pixel column at 65%
/// `on-surface`.
pub const TIME_LABEL: f32 = scaled(12.);
pub const TIME_LABEL_WIDTH: f32 = 36.;
pub const TIME_LABEL_ALPHA: f32 = 0.65;
/// `.btn-icon-pill` is a 36 pixel circle on `surface-container` carrying an
/// `on-surface-variant` glyph.
pub const PILL_BUTTON: f32 = 36.;
pub const PILL_GLYPH: f32 = 18.;
/// The volume slider is a 4 pixel `on-surface` at 30% track with a 12 pixel
/// `primary` thumb, 8 pixels inside a 80 pixel wrapper; the right slot is
/// padded 24 with a 12 pixel gap.
pub const VOLUME_TRACK: f32 = 4.;
pub const VOLUME_THUMB: f32 = 12.;
pub const VOLUME_TRACK_ALPHA: f32 = 0.30;
pub const VOLUME_GAP: f32 = 8.;
pub const PLAYBAR_RIGHT_GAP: f32 = 12.;
pub const PLAYBAR_RIGHT_PADDING: f32 = 24.;
/// `body:not(.classic-sidebar) .playbar` drops the float: the bar goes
/// full-bleed, 96 pixels tall, square corners, `6px 18px 10px 18px` padding.
pub const CLASSIC_PLAYER_BAR: f32 = 96.;
pub const CLASSIC_PLAYBAR_PADDING_X: f32 = 18.;
pub const CLASSIC_PLAYBAR_PADDING_TOP: f32 = 6.;
/// Riff's gutter: `::-webkit-scrollbar` is 5 pixels wide over a transparent
/// track, and `::-webkit-scrollbar-thumb` is fully rounded and transparent
/// until the pointer is over it or the page is moving, when it becomes
/// `on-surface` at 28%. GPUI reserves a gutter but paints nothing in it, so
/// Rillune paints its own bar with these numbers.
pub const SCROLLBAR: f32 = 5.;
pub const SCROLLBAR_ALPHA: f32 = 0.28;
/// A thumb this short stops being a thing a pointer can hit.
pub const SCROLLBAR_MIN: f32 = 28.;

/// Where a scrollbar thumb sits and how tall it is, from what the gutter holds:
/// the viewport, the content inside it, and how far that content has moved. A
/// region that already fits gets no thumb at all.
// — The play bar's three columns have to share one row. Riff squeezes them with a
// grid (`min-width: 0` on the title, `justify-self: end` on the right) and hides the
// volume slider when the row runs out of room
// (`.playbar-right .volume-control-group { display: none }`). Rillune does the same
// arithmetic in the open, so the columns can be held apart by a test.
/// A title column has to keep some words for the truncation to mean anything.
pub const PLAYBAR_TITLE_MIN: f32 = 96.;
/// What the right column takes: three controls, the volume group, the karaoke pill,
/// the gaps between them and the padding after.
pub fn playbar_right_width(volume: bool) -> f32 {
    // queue, lyrics, sound and the karaoke pill; the volume group joins them.
    let mut groups = 4;
    let mut width = PLAYBAR_RIGHT_PADDING + 3. * CONTROL_BUTTON + PILL_BUTTON;
    if volume {
        groups += 1;
        width += CONTROL_BUTTON + VOLUME_GAP + VOLUME_WIDTH;
    }
    width + PLAYBAR_RIGHT_GAP * (groups as f32 - 1.)
}
/// The room inside the bar, past its margins or its padding.
pub fn playbar_inner(width: f32, classic: bool) -> f32 {
    width
        - 2. * if classic {
            CLASSIC_PLAYBAR_PADDING_X
        } else {
            PLAYBAR_INSET
        }
}
/// What the left column needs before the title is worth reading.
pub fn playbar_left_width() -> f32 {
    PLAYBAR_LEFT_PADDING + PLAYBAR_ART + PLAYBAR_LEFT_GAP + PLAYBAR_TITLE_MIN
}
/// The volume slider gets a place only while the middle column can still have
/// Riff's minimum with it up.
pub fn playbar_volume_shown(width: f32, classic: bool) -> bool {
    playbar_inner(width, classic)
        - 2. * PLAYBAR_GAP
        - playbar_left_width()
        - playbar_right_width(true)
        >= PLAYBAR_CENTER_MIN
}
/// The narrowest the middle column is allowed to get. Riff never has to ask, because
/// its grid lets the title column collapse; Rillune keeps the artwork whole and the
/// scrubber usable, so the middle gives a little way at the window floor instead.
pub const PLAYBAR_CENTER_FLOOR: f32 = 280.;
/// `.playbar-center` is `clamp(340px, 40vw, 580px)`, held back by whatever the two
/// sides leave, so the three columns never overlap.
pub fn playbar_center(width: f32, classic: bool) -> f32 {
    let right = playbar_right_width(playbar_volume_shown(width, classic));
    let room = playbar_inner(width, classic) - 2. * PLAYBAR_GAP - playbar_left_width() - right;
    (width * PLAYBAR_CENTER_VIEWPORT)
        .clamp(PLAYBAR_CENTER_MIN, PLAYBAR_CENTER_MAX)
        .min(room)
        .max(PLAYBAR_CENTER_FLOOR)
}

pub fn thumb(viewport: f32, content: f32, offset: f32) -> Option<(f32, f32)> {
    if viewport <= 0. || content <= viewport + 0.5 {
        return None;
    }
    let height = (viewport * viewport / content).max(SCROLLBAR_MIN);
    let travel = content - viewport;
    // A strip shorter than the smallest thumb has no room to move it in.
    let track = (viewport - height).max(0.);
    let top = if travel <= 0. {
        0.
    } else {
        (offset / travel) * track
    };
    Some((top.clamp(0., track), height))
}

/// `--font-scale: 1.1875`. Every font size in Riff's stylesheet is written
/// `calc(Npx * var(--font-scale))`, so one multiplication reproduces the type.
pub const FONT_SCALE: f32 = 1.1875;

/// `calc(Npx * var(--font-scale))` as Rust sees it.
pub const fn scaled(pixels: f32) -> f32 {
    pixels * FONT_SCALE
}

/// Type ramp at the scale Riff ships: display 28, section title 16, track
/// title 14, meta 13, chips 11.
pub const DISPLAY: f32 = scaled(28.);
pub const SECTION_TITLE: f32 = scaled(16.);
pub const TRACK_TITLE: f32 = scaled(14.);
/// `.track-artist` sits half a step under the title at 12.5 pixels.
pub const SUBTITLE: f32 = scaled(12.5);
pub const META: f32 = scaled(13.);
pub const CHIP: f32 = scaled(11.);

/// State layers: `color-mix(in srgb, on-surface 8%, transparent)` on hover and
/// 12% while pressed, with the active nav item moving to `on-primary`.
pub const HOVER_STATE: f32 = 0.08;
pub const PRESSED_STATE: f32 = 0.12;

/// Motion tokens: `--dur-fast`, `--dur-normal`, `--dur-emphasized` and friends.
pub const MOTION_FAST_MS: u64 = 150;
pub const MOTION_NORMAL_MS: u64 = 200;
pub const MOTION_EMPHASIZED_MS: u64 = 400;
pub const MOTION_HOVER_MS: u64 = 70;
pub const MOTION_HOVER_OUT_MS: u64 = 100;
/// `.nav-item:active` squashes to `scale(0.92)` on a 400 ms jelly curve.
pub const JELLY_PRESS: f32 = 0.92;

/// `color-mix(in srgb, tint percent%, base)`, which is how Riff paints state
/// layers, dividers and the `rgba(primary, 0.18)` containers. The live surfaces
/// let GPUI composite the alpha itself, so this stays for the tests that pin
/// the maths behind them.
#[cfg(test)]
pub fn mix_over(tint: u32, percent: f32, base: u32) -> u32 {
    crate::palette::overlay(tint, percent as f64, base)
}

/// The colours Riff actually paints with. `generateM3Palette` runs at boot and
/// rewrites every token from the stored accent, intensity and brightness, so the
/// stylesheet ladder is only the first frame. The three knobs are the ones Riff's
/// Settings page carries: `riff_theme_intensity` (0 to 100, and under 8 the palette
/// turns gray), `riff_theme_brightness` (0 to 100, which lifts or sinks the surface
/// ladder) and `riff_adv_intensity_bg` (tint the surfaces with the accent).
pub fn live(
    theme: &str,
    stored_accent: &str,
    style: &str,
    intensity: i32,
    brightness: i32,
    tint_surfaces: bool,
) -> Palette {
    // The two other skins wear fixed colours: they are recreations of a style, and
    // a cover-tinted accent would make them something else.
    match skin(theme) {
        Skin::Amp => return AMP,
        Skin::Columns => return COLUMNS,
        Skin::Rillune => {}
    }
    let light = theme.eq_ignore_ascii_case("light");
    let warm = light && accent(stored_accent) == DEFAULT_ACCENT;
    let settings = crate::palette::Theme {
        accent: if warm { LIGHT_ACCENT } else { accent(stored_accent) },
        light,
        style: crate::palette::Style::parse(style),
        intensity: intensity.clamp(0, 100),
        brightness: brightness.clamp(0, 100),
        tint_background: tint_surfaces,
        ..crate::palette::Theme::default()
    };
    let tokens = crate::palette::generate(&settings);
    let mut p = Palette {
        background: tokens.background,
        lowest: tokens.container_lowest,
        low: tokens.container_low,
        panel: tokens.container,
        raised: tokens.container_high,
        highest: tokens.container_highest,
        dim: tokens.surface_dim,
        bright: tokens.surface_bright,
        foreground: tokens.on_surface,
        muted: tokens.on_surface_variant,
        outline: tokens.outline,
        border: tokens.outline_variant,
        danger: tokens.error,
        accent: tokens.primary,
        on_accent: tokens.on_primary,
        accent_container: tokens.primary_container,
        on_accent_container: tokens.on_primary_container,
        secondary_container: tokens.secondary_container,
        on_secondary_container: tokens.on_secondary_container,
    };
    if warm {
        (p.accent, p.on_accent) = (LIGHT_ACCENT, 0x381A0D);
        (p.accent_container, p.on_accent_container) = (0xF2D9CC, 0x4A2414);
        (p.secondary_container, p.on_secondary_container) = (0xF6E7DF, 0x4A2414);
    }
    // In light mode a pale accent is taken down until it reads: as a lit icon on a panel,
    // and under the words of a button.
    if settings.light {
        for _ in 0..if warm { 0 } else { 20 } {
            if contrast(p.accent, p.on_accent) >= 4.6 && contrast(p.accent, p.panel) >= 3.1 {
                break;
            }
            p.accent = blend(p.accent, 0x000000, 0.06);
        }
        // The red of the source is one for both modes, and made for dark.
        if p.danger == 0xf2b8b5 {
            p.danger = 0xb3261e;
        }
        for _ in 0..20 {
            if contrast(p.danger, p.panel) >= 4.6 {
                break;
            }
            p.danger = blend(p.danger, 0x000000, 0.06);
        }
    }
    p
}

/// The two colours of the logo's tile, from the accent: its hue, lit at the top and deep
/// at the foot, and both dark enough for the white mark on it.
pub fn brand(accent: u32) -> (u32, u32) {
    let (hue, saturation, _) = crate::palette::rgb_to_hsl(accent);
    // A grey accent keeps a grey logo.
    let saturation = if saturation > 8 { saturation.clamp(50, 75) } else { saturation };
    let shade = |from: i32, needs: f32| {
        (5..=from).rev().map(|l| crate::palette::hsl(hue, saturation, l)).find(|c| contrast(*c, 0xffffff) >= needs).unwrap_or(0x101014)
    };
    (shade(62, 3.4), shade(30, 7.))
}

/// The accent as words are written in it: on this ground, at 4.5 and more.
pub fn lit(accent: u32, ground: u32) -> u32 {
    let mut c = accent;
    for _ in 0..40 {
        if contrast(c, ground) >= 4.6 {
            break;
        }
        c = blend(c, if contrast(0xffffff, ground) > contrast(0, ground) { 0xffffff } else { 0x000000 }, 0.05);
    }
    c
}

/// A surface washed with a cover's colour, no stronger than lets `text` be read on it.
pub fn wash(ground: u32, cover: u32, strength: f32, text: u32) -> u32 {
    let mut strength = strength;
    while strength > 0. {
        let washed = blend(ground, cover, strength);
        if contrast(washed, text) >= 4.6 {
            return washed;
        }
        strength -= 0.03;
    }
    ground
}

/// The palette for these settings, as the main design wears it.
pub fn of(settings: &crate::model::Settings, light: bool) -> Palette {
    let base = live(
        if light { "Light" } else { "Dark" },
        &settings.accent,
        &settings.palette_style,
        settings.theme_intensity,
        settings.theme_brightness,
        settings.tint_background,
    );
    // On a light page what is raised is lighter than what it stands on, as paper is.
    let base = if light {
        let up = |c: u32, by: f32| blend(c, 0xffffff, by);
        Palette {
            background: up(base.background, 0.6),
            low: up(base.low, 0.72),
            panel: up(base.panel, 0.78),
            raised: up(base.raised, 0.3),
            highest: up(base.highest, 0.12),
            ..base
        }
    } else {
        base
    };
    customise(base, &settings.custom_background, &settings.custom_surface, &settings.custom_text)
}

/// The washes of the accent: behind a page, at the panel's two ends, at the bar's two ends.
pub fn washes(p: &Palette, light: bool, rich: bool) -> [u32; 5] {
    let washed = |ground: u32, strength: f32| if rich { wash(ground, p.accent_container, strength, p.muted) } else { ground };
    [
        wash(p.background, p.accent_container, if light { 0.8 } else { 1. }, p.muted),
        washed(p.panel, if light { 0.6 } else { 0.75 }),
        washed(p.panel, 0.06),
        washed(p.panel, if light { 0.55 } else { 0.7 }),
        washed(p.panel, 0.06),
    ]
}

/// How far apart two colours are in lightness: 1 for the same, 21 for black and white.
pub fn contrast(a: u32, b: u32) -> f32 {
    let light = |rgb: u32| {
        let part = |shift: u32| {
            let c = ((rgb >> shift) & 0xff) as f32 / 255.;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The palette for a stored theme name: anything but "Light" keeps the dark set,
/// which is also how Riff treats an unset `data-theme`.
pub fn palette(theme: &str) -> Palette {
    if theme.eq_ignore_ascii_case("light") {
        LIGHT
    } else {
        match skin(theme) {
            Skin::Amp => AMP,
            Skin::Columns => COLUMNS,
            Skin::Rillune => DARK,
        }
    }
}

/// The three designs Rillune can wear. Each one is its own window layout, not the
/// same window in another colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skin {
    /// The main design: Riff's Material layout, rounded, with cover colour and motion.
    Rillune,
    /// A compact classic player: an LCD clock, a spectrum, bevelled buttons, an
    /// equaliser strip and a playlist editor, in the style of the late-90s desktop
    /// players.
    Amp,
    /// A catalogue player: an album tree, a sortable column list, a properties panel
    /// and a status bar, in the style of the plain, dense Windows players.
    Columns,
}

/// The skin a stored theme name asks for. Names older versions wrote still work:
/// "Detailed" was the dense look and becomes Columns; "Minimal", "Dark" and "Light"
/// were variations of the main design.
pub fn skin(theme: &str) -> Skin {
    match theme.to_ascii_lowercase().as_str() {
        "amp" => Skin::Amp,
        "columns" | "detailed" => Skin::Columns,
        _ => Skin::Rillune,
    }
}

/// The classic player: gunmetal chrome, a black display, LCD green, and a blue bar
/// for the selected row.
pub const AMP: Palette = Palette {
    background: 0x1c1c26,
    lowest: 0x000000,
    low: 0x14141c,
    panel: 0x262633,
    raised: 0x323242,
    highest: 0x3d3d50,
    dim: 0x0d0d13,
    bright: 0x55556b,
    foreground: 0xe4e6ee,
    muted: 0xa3a8ba,
    outline: 0x767b8f,
    border: 0x07070b,
    danger: 0xff5050,
    accent: 0x00d82a,
    on_accent: 0x001405,
    accent_container: 0x0d3d14,
    on_accent_container: 0xb9ffbf,
    secondary_container: 0x2d3d9a,
    on_secondary_container: 0xffffff,
};

/// The catalogue player: a light window, white lists, hairlines, and the system blue
/// for the selection.
pub const COLUMNS: Palette = Palette {
    background: 0xf0f0f0,
    lowest: 0xffffff,
    low: 0xf7f7f7,
    panel: 0xffffff,
    raised: 0xe5f1fb,
    highest: 0xcce8ff,
    dim: 0xe6e6e6,
    bright: 0xffffff,
    foreground: 0x1b1b1b,
    muted: 0x5a5a5a,
    outline: 0x7f7f7f,
    border: 0xd6d6d6,
    danger: 0xc42b1c,
    accent: 0x0063b1,
    on_accent: 0xffffff,
    accent_container: 0xcce4f7,
    on_accent_container: 0x003a6c,
    secondary_container: 0xcce8ff,
    on_secondary_container: 0x000000,
};

/// The three looks the app offers. One is the design the whole project was drawn
/// against; the other two are what the same player looks like when it is set for a
/// listener who wants more of the collection on screen, or wants the window to disappear.
pub const LOOKS: [&str; 3] = ["Rillune", "Amp", "Columns"];

/// The shape tokens of a look. Colour is half of what a look is; the other half is how
/// much room a row takes, how square its corners are, and whether a long list keeps
/// hairlines between its rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub name: &'static str,
    /// Multiplied into every corner radius. Winamp drew its panels square; the main
    /// look rounds them.
    pub radius: f32,
    /// Padding inside a list row. A detailed look packs more rows into a window.
    pub row_padding: f32,
    /// The size a list is set in.
    pub list_text: f32,
    /// A hairline under each row, which is how a dense list stays readable.
    pub hairline: bool,
    /// A column saying what each file *is* — codec, bitrate, rate, depth. A catalogue
    /// player lists that; the other looks leave the row to its title and artist.
    pub columns: bool,
}

/// The look a stored name asks for. Anything else — including the colour names older
/// settings carry — is the main look, whose colours still answer on their own.
pub fn look(name: &str) -> Look {
    if skin(name) == Skin::Columns {
        Look {
            name: "Columns",
            radius: 0.15,
            row_padding: 3.,
            list_text: 13.,
            hairline: true,
            columns: true,
        }
    } else if skin(name) == Skin::Amp {
        Look {
            name: "Amp",
            radius: 0.,
            row_padding: 3.,
            list_text: 12.5,
            hairline: false,
            columns: false,
        }
    } else {
        Look {
            name: "Rillune",
            radius: 1.,
            row_padding: ROW_PADDING_Y,
            list_text: TRACK_TITLE,
            hairline: false,
            columns: false,
        }
    }
}

/// Near-neutral chrome, crisp text and hairlines, in the way a catalogue player that
/// lists ten thousand files keeps them legible rather than pretty.
pub const DETAILED: Palette = Palette {
    background: 0xf2f3f5,
    lowest: 0xffffff,
    low: 0xeceef1,
    panel: 0xf7f8fa,
    raised: 0xe4e7ec,
    highest: 0xd7dbe2,
    dim: 0xe9ebee,
    bright: 0xffffff,
    foreground: 0x14161a,
    muted: 0x53585f,
    outline: 0x6b7078,
    border: 0xc3c8d0,
    danger: 0xb3261e,
    accent: 0x2f6fed,
    on_accent: 0xffffff,
    accent_container: 0xdce7fd,
    on_accent_container: 0x0b2e68,
    secondary_container: 0xe4e7ec,
    on_secondary_container: 0x22262c,
};

/// Almost no chrome at all: the window is a dark rectangle, one bright accent, and the
/// list. This is the shape of the little players that sat in the corner of a desk.
pub const MINIMAL: Palette = Palette {
    background: 0x07070a,
    lowest: 0x050507,
    low: 0x0b0b0f,
    panel: 0x101015,
    raised: 0x18181f,
    highest: 0x22222b,
    dim: 0x06060a,
    bright: 0x1c1c24,
    foreground: 0xe8eef2,
    muted: 0x8f979e,
    outline: 0x6d747b,
    border: 0x2a2a33,
    danger: 0xff5c5c,
    accent: 0x22c3ff,
    on_accent: 0x04141d,
    accent_container: 0x0e2b36,
    on_accent_container: 0xbfeeff,
    secondary_container: 0x1a1a22,
    on_secondary_container: 0xd6dbe0,
};

/// What a file is, in the way a catalogue player lists it: codec, bitrate, rate and
/// depth, leaving out whatever is not known.
pub fn technical(codec: &str, bitrate: u32, sample_rate: u32, bit_depth: u8) -> String {
    let mut parts: Vec<String> = Vec::new();
    let codec = codec.trim();
    if !codec.is_empty() {
        parts.push(codec.to_string());
    }
    if bitrate > 0 {
        // Tags store kilobits a second, some tools bits a second; anything this large
        // can only be the latter.
        let kbps = if bitrate >= 10_000 { bitrate / 1000 } else { bitrate };
        parts.push(format!("{kbps} kbps"));
    }
    if sample_rate > 0 {
        let kilohertz = f64::from(sample_rate) / 1000.;
        parts.push(if kilohertz.fract() == 0. {
            format!("{kilohertz:.0} kHz")
        } else {
            format!("{kilohertz:.1} kHz")
        });
    }
    if bit_depth > 0 {
        parts.push(format!("{bit_depth}-bit"));
    }
    parts.join(" · ")
}

/// Accepts `#5247D1` or `5247D1`; anything else falls back to Riff's default.
pub fn accent(value: &str) -> u32 {
    let digits = value.trim().trim_start_matches('#');
    if digits.len() != 6 {
        return DEFAULT_ACCENT;
    }
    match u32::from_str_radix(digits, 16) {
        Ok(color) => color,
        Err(_) => DEFAULT_ACCENT,
    }
}

/// Name of a stored accent when it is one of the seven swatches.
pub fn accent_name(value: &str) -> Option<&'static str> {
    let wanted = accent(value);
    ACCENTS
        .iter()
        .find(|(_, color)| *color == wanted)
        .map(|(name, _)| *name)
}

// — Narrow windows. Riff carries media queries for the same surfaces, and they
// are the only rules that decide what fits: `.right-panel` is hidden below 1020
// (`body:not(.mini) .right-panel { display: none }`), and `.sp-quick` drops from
// three columns to two below 900. GPUI has no media queries, so the same
// thresholds live here as numbers a test can hold.
/// Riff refuses to be shrunk past 800 × 540 (`minWidth`/`minHeight` in its main
/// process), which is what keeps its chrome from colliding at all.
/// GPUI fixes a window's minimum when the window is created, and Riff's mini player
/// is far smaller than its working floor, so the window is created with the mini
/// floor and the 800 × 540 floor is held by the app itself (see `render`).
pub const WINDOW_CREATE_MIN_WIDTH: f32 = 280.;
pub const WINDOW_CREATE_MIN_HEIGHT: f32 = 115.;

/// How far inside the window the pointer may grab an edge to resize it. The app draws
/// its own frame, so these strips are the handle.
pub const RESIZE_GRAB: f32 = 6.;
/// A corner is grabbable further in than an edge, because that is where a pointer aims
/// when it wants a corner.
pub const RESIZE_CORNER: f32 = 22.;

pub const WINDOW_MIN_WIDTH: f32 = 800.;
pub const WINDOW_MIN_HEIGHT: f32 = 540.;

/// How much of a remembered window has to be on a screen for it to be trusted. A
/// monitor that has gone since the last run used to leave Rillune opening out at the
/// edge of nowhere, so a window with too little of itself visible is brought back to
/// the middle instead.
pub const WINDOW_OFF_SCREEN_MARGIN: f32 = 60.;

/// The rectangle a remembered window opens at, or nothing when nothing was kept.
/// A size that has become impossible — narrower than the working floor, wider than
/// the screen it is being put on — is folded back into what is possible, and a
/// position that no longer touches the screen is dropped.
/// The orders Riff's sort menu offers, in the order the control steps through them.
/// Manual order is the collection as it was built, and the date a recording joined it
/// is the date on the file itself.
pub const SORTS: [&str; 6] = [
    "Title",
    "Artist",
    "Album",
    "Added (newest)",
    "Added (oldest)",
    "Manual",
];
/// The name of an order in the control. A narrow window gets the short form, the way
/// Riff hides the words of its sort menu and leaves only the icon.
pub fn sort_label(sort: &str, wide: bool) -> &str {
    if wide {
        return sort;
    }
    match sort {
        "Added (newest)" => "Newest",
        "Added (oldest)" => "Oldest",
        "Manual" => "Own",
        other => other,
    }
}

/// The next order in the cycle. Anything not on the list starts it again, which is
/// what a settings file from an earlier version asks for.
pub fn next_sort(current: &str) -> &'static str {
    match SORTS.iter().position(|sort| *sort == current) {
        Some(at) => SORTS[(at + 1) % SORTS.len()],
        None => SORTS[0],
    }
}

pub fn remembered_window(
    saved: [f32; 4],
    screen: Option<(f32, f32)>,
) -> Option<(f32, f32, f32, f32)> {
    let [mut x, mut y, width, height] = saved;
    if width <= 0. || height <= 0. {
        return None;
    }
    let mut width = width.max(WINDOW_MIN_WIDTH);
    let mut height = height.max(WINDOW_MIN_HEIGHT);
    let Some((screen_width, screen_height)) = screen else {
        return Some((x, y, width, height));
    };
    width = width
        .min((screen_width - 2. * WINDOW_OFF_SCREEN_MARGIN).max(WINDOW_MIN_WIDTH))
        .max(WINDOW_MIN_WIDTH);
    height = height
        .min((screen_height - 2. * WINDOW_OFF_SCREEN_MARGIN).max(WINDOW_MIN_HEIGHT))
        .max(WINDOW_MIN_HEIGHT);
    // Some compositors report no position for a window at all, and a zero at the
    // origin is that report rather than a corner the listener chose.
    if x == 0. && y == 0. {
        x = (screen_width - width) / 2.;
        y = (screen_height - height) / 2.;
    }
    if x + width < WINDOW_OFF_SCREEN_MARGIN || x > screen_width - WINDOW_OFF_SCREEN_MARGIN {
        x = (screen_width - width) / 2.;
    }
    if y + height < WINDOW_OFF_SCREEN_MARGIN || y > screen_height - WINDOW_OFF_SCREEN_MARGIN {
        y = (screen_height - height) / 2.;
    }
    Some((x, y, width, height))
}
pub const PANEL_HIDE_BELOW: f32 = 1020.;
pub const QUICK_TILES_TWO_BELOW: f32 = 900.;
/// Riff stacks Settings below 760: the nav leaves the left edge and becomes a
/// row of icons across the top of the card, `flex: 0 0 auto` padded `0
/// calc(14px * font-scale)`, labels hidden except on the chosen one, and the row
/// scrolls sideways with its gutter hidden.
pub const SETTINGS_STACK_BELOW: f32 = 760.;
pub const SETTINGS_NAV_STACK_PADDING: f32 = scaled(14.);

/// Whether the now playing panel is on screen: whenever it is open and the window is
/// at least its working size. Riff drops it at 1020 and in Classic mode, but its
/// button stayed there and did nothing; here the sidebar makes room instead.
pub fn panel_shown(width: f32, enabled: bool, _classic: bool) -> bool {
    enabled && width >= WINDOW_MIN_WIDTH - 1.
}
/// Whether an open panel leaves the sidebar only its rail.
pub fn panel_crowds_sidebar(width: f32, panel: bool) -> bool {
    panel && width <= PANEL_HIDE_BELOW
}
/// How far the sidebar can be pulled, and the width under which it lets go and
/// becomes the rail.
pub const DRAWER_MIN: f32 = 220.;
pub const DRAWER_MAX: f32 = 480.;
pub const DRAWER_LETS_GO: f32 = 160.;
/// The narrowest the page between the two panes may get: a song's cover, some of its
/// title, its buttons and its length.
pub const PAGE_MIN: f32 = 440.;
/// How wide the sidebar may be with the panel beside it.
pub fn drawer_room(viewport: f32, panel: bool, panel_wide: f32) -> f32 {
    let panel = if panel { panel_width(panel_wide, viewport) + LAYOUT_GAP } else { 0. };
    (viewport - 2. * LAYOUT_PADDING - LAYOUT_GAP - panel - PAGE_MIN).max(DRAWER_MIN)
}

/// How many quick tiles fit across Home. Riff's grid is three columns and drops
/// to two below 900, which leaves the third tile alone on a second row at half
/// the width rather than squashed into a third of one.
pub fn quick_tile_columns(width: f32) -> usize {
    if width <= QUICK_TILES_TWO_BELOW { 2 } else { 3 }
}

/// Whether Settings should stack its navigation above the pane instead of beside
/// it. The threshold is Riff's, measured against the window rather than the card.
pub fn settings_stacked(width: f32) -> bool {
    width <= SETTINGS_STACK_BELOW
}

// — Fullscreen karaoke (`#tv-karaoke`, `.tv-karaoke-layout`, `.tv-side`,
// `.tv-karaoke-content .lyric-line`). Riff paints this surface over everything
// at its own colours — a base of #0a0a0e and white words — and sizes nearly
// everything with `clamp(low, Nvw, high)`, so the numbers below carry the same
// band and the functions resolve it at a given window width. Sizes written in
// `rem` are taken at the browser's 16 pixel root, which is what Riff uses.
pub const KARAOKE_BASE: u32 = 0x0a0a0e;
pub const KARAOKE_FOREGROUND: u32 = 0xffffff;
/// `color-mix(in srgb, var(--tvk-fg) 75%, transparent)` for the secondary line.
pub const KARAOKE_SECONDARY: f32 = 0.75;
/// The default animation keeps the rest of the song at 45%, since GPUI cannot
/// blur or scale the way Riff's `smooth` mode does.
pub const KARAOKE_DIM: f32 = 0.45;
pub const KARAOKE_STACK_BELOW: f32 = 700.;
pub const KARAOKE_SIDE_GAP: f32 = 24.;
pub const KARAOKE_META_GAP: f32 = 8.;
pub const KARAOKE_CONTROLS_GAP: f32 = 8.;
pub const KARAOKE_LINE_GAP: f32 = 16.;
pub const KARAOKE_LINE_MAX_WIDTH: f32 = 900.;
pub const KARAOKE_COVER_RADIUS: f32 = 28.;
pub const KARAOKE_STACK_COVER: f32 = 140.;
pub const KARAOKE_STACK_COVER_RADIUS: f32 = 18.;
pub const KARAOKE_PADDING_Y: f32 = 40.;
pub const KARAOKE_STACK_PADDING_TOP: f32 = 24.;
pub const KARAOKE_STACK_PADDING_X: f32 = 16.;
pub const KARAOKE_STACK_GAP: f32 = 16.;
pub const KARAOKE_PROGRESS_HEIGHT: f32 = 36.;
pub const KARAOKE_CLOSE: f32 = 44.;
pub const KARAOKE_CLOSE_INSET: f32 = 28.;
pub const KARAOKE_CLOSE_FILL: f32 = 0.15;
pub const KARAOKE_CLOSE_EDGE: f32 = 0.2;
/// `.tv-karaoke-close:hover` brightens its circle to `rgba(255,255,255,0.3)`.
pub const KARAOKE_CLOSE_HOVER: f32 = 0.30;
/// Riff's sweep paints the unsung half of a line as
/// `color-mix(in srgb, var(--tvk-fg) 38%, transparent)`; without a gradient
/// fill the same hold-back falls on the words that have not been reached.
pub const KARAOKE_UNSUNG: f32 = 0.38;
/// `.lyric-word.active-word { font-weight: 600 }`.
pub const KARAOKE_ACTIVE_WEIGHT: f32 = 600.;
/// `.lyric-paren { font-size: 0.72em }`, at 60% until it is sung and 90% in
/// Riff's karaoke once it is.
pub const KARAOKE_PAREN_SCALE: f32 = 0.72;
pub const KARAOKE_PAREN_QUIET: f32 = 0.6;
pub const KARAOKE_PAREN_SUNG: f32 = 0.9;
// The customisation Riff keeps on the karaoke surface: `#tvk-size` is a range of
// 60 to 160 percent in steps of 5, `#tvk-weight` 400 to 900 in steps of 100, and
// `#tvk-gap` 4 to 40 pixels in steps of 1. Alignment offers left, centre and
// right; animation offers smooth, slide, fade, pop and none.
pub const KARAOKE_SIZE_MIN: f32 = 60.;
pub const KARAOKE_SIZE_MAX: f32 = 160.;
pub const KARAOKE_SIZE_STEP: f32 = 5.;
pub const KARAOKE_SIZE_DEFAULT: f32 = 100.;
pub const KARAOKE_WEIGHT_MIN: f32 = 400.;
pub const KARAOKE_WEIGHT_MAX: f32 = 900.;
pub const KARAOKE_WEIGHT_STEP: f32 = 100.;
pub const KARAOKE_WEIGHT_DEFAULT: f32 = 700.;
pub const KARAOKE_GAP_MIN: f32 = 4.;
pub const KARAOKE_GAP_MAX: f32 = 40.;
pub const KARAOKE_GAP_STEP: f32 = 1.;
pub const KARAOKE_ALIGNMENTS: [&str; 3] = ["Left", "Center", "Right"];
/// Riff's on/off pill pairs on the karaoke surface.
pub const KARAOKE_SWITCH: [&str; 2] = ["On", "Off"];

pub const KARAOKE_ANIMATIONS: [&str; 5] = ["Smooth", "Slide", "Fade", "Pop", "None"];
// `.tvk-panel`: 300 wide, padded 16, rounded 24, hung 64 pixels from the top,
// rows 14 apart; a row is a column 6 apart with a label and a value on the line
// above its control, and a pill group at radius 12 padded 3 with 2 pixel gaps.
pub const KARAOKE_PANEL_WIDTH: f32 = 300.;
pub const KARAOKE_PANEL_PADDING: f32 = 16.;
pub const KARAOKE_PANEL_RADIUS: f32 = 24.;
pub const KARAOKE_PANEL_TOP: f32 = 64.;
pub const KARAOKE_ROWS_GAP: f32 = 14.;
pub const KARAOKE_ROW_GAP: f32 = 6.;
pub const KARAOKE_ROW_TEXT: f32 = scaled(12.);
pub const KARAOKE_PILL_GROUP_RADIUS: f32 = 12.;
pub const KARAOKE_PILL_GROUP_PADDING: f32 = 3.;
pub const KARAOKE_PILL_GROUP_GAP: f32 = 2.;
pub const KARAOKE_PILL_RADIUS: f32 = 8.;
pub const KARAOKE_PILL_PADDING_Y: f32 = 6.;
pub const KARAOKE_PILL_PADDING_X: f32 = 4.;
pub const KARAOKE_PILL_TEXT: f32 = scaled(11.);
pub const KARAOKE_ACTION_GAP: f32 = 52.;

/// How far the rest of the song is held back, which is the part of each of
/// Riff's animation modes GPUI can actually show: `smooth` keeps inactive lines
/// at 0.45, `slide` at 0.35, `fade` at 0.3, `pop` and `none` at 0.5. The scale,
/// translate and blur that go with them are not available.
pub fn karaoke_dim(animation: &str) -> f32 {
    match animation {
        "Smooth" => 0.45,
        "Slide" => 0.35,
        "Fade" => 0.3,
        _ => 0.5,
    }
}

/// `font-size: calc(clamp(…) * var(--tvk-scale))` — the words at their clamped
/// size, scaled by Riff's percentage.
pub fn karaoke_line_at(width: f32, percent: f32) -> f32 {
    karaoke_line(width) * percent / 100.
}

/// Where a value sits in one of Riff's slider ranges, as a fraction of the track.
pub fn karaoke_fraction(value: f32, low: f32, high: f32) -> f32 {
    ((value - low) / (high - low)).clamp(0., 1.)
}

/// And back again, snapped to the step the slider moves in.
pub fn karaoke_value(fraction: f32, low: f32, high: f32, step: f32) -> f32 {
    let raw = low + fraction.clamp(0., 1.) * (high - low);
    (raw / step).round() * step
}

/// Riff's `clamp(low, Nvw, high)`: the band edge, a share of the window width,
/// and the ceiling.
fn band(low: f32, share: f32, high: f32, width: f32) -> f32 {
    low.max(width * share).min(high)
}

/// Whether karaoke stacks its side above the words instead of beside them, at
/// Riff's 700 pixel query.
pub fn karaoke_stacked(width: f32) -> bool {
    width <= KARAOKE_STACK_BELOW
}
/// `gap: clamp(32px, 5vw, 72px)` between the side and the words.
pub fn karaoke_gap(width: f32) -> f32 {
    if karaoke_stacked(width) {
        KARAOKE_STACK_GAP
    } else {
        band(32., 0.05, 72., width)
    }
}
/// `padding: 40px clamp(32px, 6vw, 96px)`.
pub fn karaoke_padding_x(width: f32) -> f32 {
    if karaoke_stacked(width) {
        KARAOKE_STACK_PADDING_X
    } else {
        band(32., 0.06, 96., width)
    }
}
/// `.tv-cover { width: clamp(200px, 28vw, 420px) }`, and 140 once stacked.
pub fn karaoke_cover(width: f32) -> f32 {
    if karaoke_stacked(width) {
        KARAOKE_STACK_COVER
    } else {
        band(200., 0.28, 420., width)
    }
}
/// `.tv-karaoke-title { font-size: clamp(20px, 2.4vw, 30px) }`, 18 stacked.
pub fn karaoke_title(width: f32) -> f32 {
    if karaoke_stacked(width) {
        18.
    } else {
        band(20., 0.024, 30., width)
    }
}
/// `.tv-karaoke-artist { font-size: clamp(14px, 1.6vw, 18px) }`, 13 stacked.
pub fn karaoke_artist(width: f32) -> f32 {
    if karaoke_stacked(width) {
        13.
    } else {
        band(14., 0.016, 18., width)
    }
}
/// `.tvk-progress-row { width: clamp(220px, 28vw, 400px) }`.
pub fn karaoke_progress(width: f32) -> f32 {
    band(220., 0.28, 400., width)
}
/// The words themselves: `clamp(1.8rem, 3.2vw, 2.8rem)`, and
/// `clamp(1.4rem, 4vw, 1.8rem)` once stacked.
pub fn karaoke_line(width: f32) -> f32 {
    if karaoke_stacked(width) {
        band(22.4, 0.04, 28.8, width)
    } else {
        band(28.8, 0.032, 44.8, width)
    }
}

// — Visualizer. Riff pulls 64 bytes out of its Web Audio analyser — a 128 point
// transform of what is actually playing, each byte a decibel reading squeezed
// between -100 and -30 — and draws them as 28 bars, two bytes to a bar. In the
// karaoke surface they live in a strip pinned to the bottom edge:
// `height: clamp(52px, 8.5vh, 84px)`, 85% opacity, bars standing on the bottom
// line, and no pointer events so they never catch a click meant for the words.
pub const VIZ_BARS: usize = 28;
pub const VIZ_MIN_HEIGHT: f32 = 4.;
pub const VIZ_RADIUS: f32 = 3.;
/// `compressed = Math.pow(norm, 1.3) * 0.78`, the curve that keeps quiet parts
/// visible without letting loud ones blow past the strip.
pub const VIZ_COMPRESS: (f32, f32) = (1.3, 0.78);
/// How far a bar falls toward its floor in one frame when nothing is playing:
/// `h += (minHeight - h) * 0.15`.
pub const VIZ_IDLE_PULL: f32 = 0.15;
pub const VIZ_KARAOKE_HEIGHT: (f32, f32, f32) = (52., 0.085, 84.);

/// `Math.max(3, Math.min(6, Math.round(w / 115)))`.
pub fn viz_gap(width: f32) -> f32 {
    (width / 115.).round().clamp(3., 6.)
}

/// `Math.max(4, Math.floor((w - totalGap) / barCount))`.
pub fn viz_bar_width(width: f32) -> f32 {
    let gap = viz_gap(width);
    ((width - gap * (VIZ_BARS - 1) as f32) / VIZ_BARS as f32)
        .floor()
        .max(4.)
}

/// `Math.max(10, h - minHeight - 2)`.
pub fn viz_usable_height(height: f32) -> f32 {
    (height - VIZ_MIN_HEIGHT - 2.).max(10.)
}

/// How tall one bar stands for the byte its analyser reported.
pub fn viz_bar_height(byte: u8, height: f32) -> f32 {
    let (power, gain) = VIZ_COMPRESS;
    VIZ_MIN_HEIGHT + (f32::from(byte) / 255.).powf(power) * gain * viz_usable_height(height)
}

/// Two bytes to a bar, averaged, the way Riff reads its analyser.
/// A wave is drawn as columns this wide, because GPUI has no filled path: enough
/// columns with no gap between them read as one shape.
pub const VIZ_WAVE_COLUMN: f32 = 3.;
/// Riff's `riff_viz_style` offers `bars`, `wave` (its connected liquid wave) and
/// `swift`, a radial shape around the record that needs a canvas. `swift` falls back
/// to bars until there is a way to draw it.
pub const VIZ_STYLES: [&str; 3] = ["bars", "wave", "swift"];
pub fn viz_style_chosen(style: &str) -> &'static str {
    if style == "wave" { "wave" } else { "bars" }
}
/// The word the setting shows.
pub fn viz_style_label(style: &str) -> &'static str {
    if viz_style_chosen(style) == "wave" {
        "Wave"
    } else {
        "Bars"
    }
}

/// The 28 bars read through a curve, sampled every `VIZ_WAVE_COLUMN` pixels: this is
/// Riff's connected wave, drawn as columns rather than a path.
pub fn viz_wave_heights(bars: &[f32; VIZ_BARS], width: f32) -> Vec<f32> {
    let columns = ((width / VIZ_WAVE_COLUMN) as usize).max(VIZ_BARS);
    (0..columns)
        .map(|column| {
            let at = (column as f32 + 0.5) / columns as f32 * (VIZ_BARS - 1) as f32;
            curve_through(bars, at)
        })
        .collect()
}
/// Monotone cubic interpolation with Fritsch–Carlson tangents. The curve passes
/// through every bar and stays inside the pair of bars it is standing between, which
/// is what keeps a wave from inventing a peak the sound never made.
fn curve_through(points: &[f32], at: f32) -> f32 {
    let last = points.len() - 1;
    if at <= 0. {
        return points[0];
    }
    if at >= last as f32 {
        return points[last];
    }
    let index = at as usize;
    let step = at - index as f32;
    let tangent = |at: usize| -> f32 {
        if at == 0 {
            points[1] - points[0]
        } else if at >= last {
            points[last] - points[last - 1]
        } else {
            let before = points[at] - points[at - 1];
            let after = points[at + 1] - points[at];
            if before == 0. || after == 0. || before.signum() != after.signum() {
                0.
            } else {
                ((before + after) * 0.5).clamp(
                    -3. * before.abs().min(3. * after.abs()),
                    3. * before.abs().min(3. * after.abs()),
                )
            }
        }
    };
    let (y0, y1) = (points[index], points[index + 1]);
    let (m0, m1) = (tangent(index), tangent(index + 1));
    let t2 = step * step;
    let t3 = t2 * step;
    (2. * t3 - 3. * t2 + 1.) * y0
        + (t3 - 2. * t2 + step) * m0
        + (t3 - t2) * m1
        + (-2. * t3 + 3. * t2) * y1
}

pub fn viz_bar_heights(bins: &[u8], height: f32) -> [f32; VIZ_BARS] {
    std::array::from_fn(|bar| {
        let low = u16::from(bins.get(bar * 2).copied().unwrap_or(0));
        let high = u16::from(bins.get(bar * 2 + 1).copied().unwrap_or(0));
        viz_bar_height(((low + high) / 2) as u8, height)
    })
}

/// Where a bar falls to next frame while the song is silent.
pub fn viz_idle(height: f32) -> f32 {
    height + (VIZ_MIN_HEIGHT - height) * VIZ_IDLE_PULL
}

// A paused song is different from a silent one. While the song runs and nothing is
// loud, Riff pulls each karaoke bar toward the floor by 15% a frame; when the song is
// paused it instead shrinks each bar by 12% a frame and fades the strip with it, for
// at most 35 frames, after which the bars are gone.
pub const VIZ_DECAY: f32 = 0.88;
pub const VIZ_DECAY_FRAMES: u32 = 35;

/// `h *= 0.88`, once a frame while the song is paused.
pub fn viz_decay(height: f32) -> f32 {
    height * VIZ_DECAY
}
/// `(1 - f / 35) * opacity`, and nothing after the 35th frame.
pub fn viz_decay_alpha(frame: u32, opacity: f32) -> f32 {
    (1. - frame as f32 / VIZ_DECAY_FRAMES as f32).max(0.) * opacity
}
/// The choice between the two rests: silence pulls toward the floor, a pause decays
/// to nothing.
pub fn karaoke_bar_height(height: f32, playing: bool) -> f32 {
    if playing {
        viz_idle(height)
    } else {
        viz_decay(height)
    }
}

// Riff's karaoke bars carry three settings of their own: `riff_tvk_visualizer`
// (on unless switched off), `riff_tvk_visualizer_lyrics` (on: the bars stay while
// the words are showing) and `riff_tvk_visualizer_opacity`, which is clamped to
// 10…100 percent and starts at 85.
pub const VIZ_OPACITY_MIN: i32 = 10;
pub const VIZ_OPACITY_MAX: i32 = 100;
pub const VIZ_OPACITY_DEFAULT: i32 = 85;

/// `Math.max(10, Math.min(100, visOpacity)) / 100`.
pub fn viz_opacity(percent: i32) -> f32 {
    percent.clamp(VIZ_OPACITY_MIN, VIZ_OPACITY_MAX) as f32 / 100.
}

/// The two classes together decide whether the bars are up:
/// `.tv-karaoke.tv-nolyrics:not(.no-tvk-visualizer)` shows them when there are no
/// words, and `.tv-karaoke:not(.tv-nolyrics).tvk-show-lyrics-visualizer` shows them
/// with words only while the second switch is on.
pub fn karaoke_bars_shown(enabled: bool, words_shown: bool, bars_with_words: bool) -> bool {
    enabled && (!words_shown || bars_with_words)
}

/// The karaoke strip: `clamp(52px, 8.5vh, 84px)` of the window's height.
pub fn viz_karaoke_height(viewport_height: f32) -> f32 {
    band(
        VIZ_KARAOKE_HEIGHT.0,
        VIZ_KARAOKE_HEIGHT.1,
        VIZ_KARAOKE_HEIGHT.2,
        viewport_height,
    )
}

// — The now playing panel keeps its bars behind the artwork, which is where Riff
// puts them by default (`riff_bar_viz_pos` starts as `behind`): 26 bands measured
// and mirrored into 52 bars, in the accent colour, at 22% opacity
// (`riff_bar_viz_opacity` starts at 22), standing on the bottom edge of the panel.
pub const PANEL_VIZ_BANDS: usize = 26;
pub const PANEL_VIZ_BARS: usize = PANEL_VIZ_BANDS * 2;
pub const PANEL_VIZ_MIN_HEIGHT: f32 = 3.;
pub const PANEL_VIZ_EXPONENT: f32 = 1.25;
pub const PANEL_VIZ_GAP: f32 = 2.;
// Three of Riff's own sliders steer these bars: `riff_bar_viz_opacity`
// (a range of 5 to 85, at 22), `riff_viz_sens` (20 to 250, at 100, clamped to 3 by
// the drawer) and `riff_viz_smooth` (0 to 90 in steps of 5, at 55, clamped to 0.95).
pub const PANEL_VIZ_OPACITY_MIN: i32 = 5;
pub const PANEL_VIZ_OPACITY_MAX: i32 = 85;
pub const PANEL_VIZ_OPACITY_DEFAULT: i32 = 22;
pub const PANEL_VIZ_SENS_MIN: i32 = 20;
pub const PANEL_VIZ_SENS_MAX: i32 = 250;
pub const PANEL_VIZ_SENS_DEFAULT: i32 = 100;
pub const PANEL_VIZ_SMOOTH_MIN: i32 = 0;
pub const PANEL_VIZ_SMOOTH_MAX: i32 = 90;
pub const PANEL_VIZ_SMOOTH_DEFAULT: i32 = 55;

// The ranges above are what the sliders allow; the numbers below are what the
// drawer accepts, because a settings file can hold anything. Riff writes
// `--bar-viz-opacity` as `v / 100` with no clamp at all, and clamps the other two
// with `Math.min(3, …)` and `Math.min(0.95, …)`.

/// `v / 100`, held to a legal alpha.
pub fn panel_viz_opacity(percent: i32) -> f32 {
    (percent.max(0) as f32 / 100.).min(1.)
}
/// `Math.min(3, Math.max(0, v / 100))`.
pub fn panel_viz_sens(percent: i32) -> f32 {
    (percent.max(0) as f32 / 100.).min(3.)
}
/// `Math.min(0.95, Math.max(0, v / 100))`: how much of the last frame a bar keeps.
pub fn panel_viz_smoothness(percent: i32) -> f32 {
    (percent.max(0) as f32 / 100.).min(0.95)
}
/// The canvas behind the panel is cleared and redrawn only
/// `if (state.isPlaying && freqData)`, so a paused song shows no bars at all rather
/// than a flat line standing at the floor.
pub fn panel_bars_shown(playing: bool) -> bool {
    playing
}
/// `riff_viz_smooth` starts at 55, which is how much of last frame a bar keeps.
/// `Math.max(2, (bw - totalGap) / symCount)`.
pub fn panel_viz_bar_width(width: f32) -> f32 {
    let total_gap = PANEL_VIZ_GAP * (PANEL_VIZ_BARS - 1) as f32;
    ((width - total_gap) / PANEL_VIZ_BARS as f32).max(2.)
}

/// The 52 bars for one reading, mirrored so the panel reads symmetrically.
pub fn panel_viz_heights(bins: &[u8], height: f32, sens: f32) -> [f32; PANEL_VIZ_BARS] {
    let usable = height - 6.;
    let measured: [f32; PANEL_VIZ_BANDS] = std::array::from_fn(|band| {
        let low = f32::from(bins.get(band * 2).copied().unwrap_or(0));
        let high = f32::from(bins.get(band * 2 + 1).copied().unwrap_or(0));
        let norm = (((low + high) * 0.5) * sens / 255.).clamp(0., 1.);
        PANEL_VIZ_MIN_HEIGHT + norm.powf(PANEL_VIZ_EXPONENT) * usable
    });
    std::array::from_fn(|bar| {
        let band = if bar < PANEL_VIZ_BANDS {
            PANEL_VIZ_BANDS - 1 - bar
        } else {
            bar - PANEL_VIZ_BANDS
        };
        measured[band].clamp(2., (height - 2.).max(2.))
    })
}

/// A bar keeps most of the frame before it: `h = h * smooth + target * (1 - smooth)`.
pub fn panel_viz_blend(previous: f32, target: f32, smooth: f32) -> f32 {
    previous * smooth + target * (1. - smooth)
}

/// The bars stand on the bottom of the now playing panel, which is the window less
/// the play bar and the margins around it.
pub fn panel_viz_surface_height(viewport_height: f32) -> f32 {
    (viewport_height - (PLAYER_BAR + 2. * PLAYBAR_INSET)).max(0.)
}

// — Mini player. Riff's P key shrinks the *same* window: it drops the minimum to
// 280 x 115 and sets the size to 380 x 160, and turning mini lyrics on lifts the
// minimum to 320 x 240 and the height to 360. Inside, `body.mini` hides the
// sidebar, the main column, the right panel, the top nav and the drawer, squares
// off the play bar to fill what is left, and grows its pieces from `vmin` — a
// percentage of the smaller window edge — so the card reads at any size.
/// How long a typed query settles before the online sources are asked. Riff
/// itself only searches on Enter; Rillune answers as you type as well, and waits
/// this long after the last keystroke so a six letter word costs one search and not
/// six. Enter skips the wait.
pub const SEARCH_SETTLE_MS: u64 = 120;

/// Riff's `.empty-hint`, the line a list shows when it has nothing in it. Riff
/// gives it no styling of its own, so it is body text in the list's colour.
pub const EMPTY_HINT_TEXT: f32 = scaled(14.);
/// Riff's `.btn-outline-pill`, the button it puts next to a heading: 40 tall on
/// `surface-container-high` at radius 10, padded 8 by 20, words at 14 × scale
/// and weight 500.
pub const OUTLINE_PILL_HEIGHT: f32 = 40.;
pub const OUTLINE_PILL_PADDING_X: f32 = 20.;
pub const OUTLINE_PILL_RADIUS: f32 = 10.;
pub const OUTLINE_PILL_TEXT: f32 = scaled(14.);
pub const MINI_WINDOW_MIN_WIDTH: f32 = 280.;
pub const MINI_WINDOW_MIN_HEIGHT: f32 = 115.;
pub const MINI_WINDOW_WIDTH: f32 = 380.;
pub const MINI_WINDOW_HEIGHT: f32 = 160.;
pub const MINI_LYRICS_MIN_WIDTH: f32 = 320.;
pub const MINI_LYRICS_MIN_HEIGHT: f32 = 240.;
pub const MINI_LYRICS_HEIGHT: f32 = 360.;
/// `padding: clamp(8px, 2.5vmin, 20px) clamp(12px, 3.5vmin, 24px)`
pub const MINI_PADDING_Y: (f32, f32, f32) = (8., 0.025, 20.);
pub const MINI_PADDING_X: (f32, f32, f32) = (12., 0.035, 24.);
/// The artwork: `clamp(48px, 24vmin, 136px)` square with a 12px corner and 4px of
/// margin, no shadow.
pub const MINI_COVER: (f32, f32, f32) = (48., 0.24, 136.);
pub const MINI_COVER_RADIUS: f32 = 12.;
pub const MINI_COVER_MARGIN: f32 = 4.;
/// Title and artist: `clamp(13px, 3.6vmin, 20px)` at weight 600, and
/// `clamp(11px, 2.8vmin, 15px)` at 70%, both cut with an ellipsis.
pub const MINI_TITLE: (f32, f32, f32) = (13., 0.036, 20.);
pub const MINI_TITLE_WEIGHT: f32 = 600.;
pub const MINI_ARTIST: (f32, f32, f32) = (11., 0.028, 15.);
pub const MINI_ARTIST_ALPHA: f32 = 0.7;
/// Controls: a 6 pixel row of buttons at `clamp(32px, 8.5vmin, 46px)`, the play
/// button at `clamp(40px, 11vmin, 64px)`.
pub const MINI_CONTROLS_GAP: f32 = 6.;
pub const MINI_BUTTON: (f32, f32, f32) = (32., 0.085, 46.);
pub const MINI_PLAY: (f32, f32, f32) = (40., 0.11, 64.);
/// The scrubber is a full-width row 18 tall with a 9 pixel radius.
pub const MINI_SCRUBBER_HEIGHT: f32 = 18.;
pub const MINI_SCRUBBER_RADIUS: f32 = 9.;
pub const MINI_LYRICS_TEXT: f32 = scaled(12.);
pub const MINI_LYRICS_MUTED: f32 = 0.6;

/// Riff's `vmin`: one hundredth of the shorter window edge.
pub fn vmin(width: f32, height: f32) -> f32 {
    width.min(height) / 100.
}

/// Riff's `clamp(low, N vmin, high)` resolved at a given window.
pub fn vmin_band(range: (f32, f32, f32), width: f32, height: f32) -> f32 {
    let (low, share, high) = range;
    band(low, share, high, vmin(width, height) * 100.)
}

// — Messages. Riff answers a one-off event with a droplet hanging from the top
// edge of the window: `.toast-container` centres the card and spaces stacked
// cards by 6; `.riff-toast` is 220 at least and 480 at most, padded 6/16/8/16
// and rounded 22 along its bottom edge only, on `surface-container-highest`;
// `.toast-row` is a 28-high line with a 10 gap and 6/4 padding; the repeat
// badge is an 11px bold pill padded 7. Bad news stays up longer than news.
pub const TOAST_GROUP_GAP: f32 = 6.;
pub const TOAST_MIN_WIDTH: f32 = 220.;
pub const TOAST_MAX_WIDTH: f32 = 480.;
pub const TOAST_PADDING_TOP: f32 = 6.;
pub const TOAST_PADDING_X: f32 = 16.;
pub const TOAST_PADDING_BOTTOM: f32 = 8.;
pub const TOAST_RADIUS: f32 = 22.;
pub const TOAST_FILLET: f32 = 18.;
pub const TOAST_ROW_GAP: f32 = 10.;
pub const TOAST_ROW_PADDING_Y: f32 = 6.;
pub const TOAST_ROW_PADDING_X: f32 = 4.;
pub const TOAST_ROW_HEIGHT: f32 = 28.;
pub const TOAST_ROWS_MAX: usize = 4;
pub const TOAST_ICON: f32 = 18.;
pub const TOAST_TYPE: f32 = 13.5;
pub const TOAST_TYPE_WEIGHT: f32 = 500.;
pub const TOAST_BADGE: f32 = 11.;
pub const TOAST_BADGE_PADDING_X: f32 = 7.;
pub const TOAST_LIFE_MS: u64 = 2600;
pub const TOAST_ERROR_MS: u64 = 4000;
pub const TOAST_SUCCESS: u32 = 0x388e3c;
pub const TOAST_WARNING: u32 = 0xf9a825;

// — Keycaps (`.keycap`, `.keycap.wide`) and the shortcuts card. Riff draws a
// key as a physical thing: a 40px tile at least as wide as it is tall (72 for
// Space, Ctrl, Shift and Escape), radius 9, on a face inset 2 on the sides and
// top and 6 at the bottom with radius 7 and a 1px top line, and the label at a
// flat 13px in weight 600.
pub const KEYCAP_MIN: f32 = 40.;
pub const KEYCAP_WIDE_MIN: f32 = 72.;
pub const KEYCAP_HEIGHT: f32 = 40.;
pub const KEYCAP_RADIUS: f32 = 9.;
pub const KEYCAP_FACE_RADIUS: f32 = 7.;
pub const KEYCAP_INSET_TOP: f32 = 2.;
pub const KEYCAP_INSET_X: f32 = 2.;
pub const KEYCAP_INSET_BOTTOM: f32 = 6.;
pub const KEYCAP_TYPE: f32 = 13.;
pub const KEYCAP_TYPE_WEIGHT: f32 = 600.;
pub const KEYCAP_GAP: f32 = 6.;
pub const KEYCAP_ROWS_GAP: f32 = 8.;
pub const KEYCAP_ROWS_TEXT: f32 = 15.4375;
pub const KEYCAP_BASE_ALPHA: f32 = 0.06;
pub const KEYCAP_FACE_ALPHA: f32 = 0.16;
pub const KEYCAP_TOP_LINE: f32 = 0.22;
// The add-to-playlist dialog. `.dialog-card` is `min(440px, 100vw - 32px)` wide
// with a 14 pixel gap; the song being added sits in a `.add-playlist-track-preview`
// padded 8 by 12 with a 12 gap, at the medium radius and a hairline outline, its
// artwork 40 at radius 8, title 13 at weight 600 and artist 11; the
// `.playlist-pick-list` is a column with a 6 gap that stops at 300 and scrolls on a
// four pixel rail; each `.playlist-pick-item` is 56 tall, padded 6 by 12 with a 12
// gap at radius 14, its cover 44 at radius 10.
pub const PICK_WIDTH: f32 = 440.;
pub const PICK_VIEWPORT_INSET: f32 = 32.;
pub const PICK_GAP: f32 = 14.;
pub const PICK_PREVIEW_PADDING_Y: f32 = 8.;
pub const PICK_PREVIEW_PADDING_X: f32 = 12.;
pub const PICK_PREVIEW_GAP: f32 = 12.;
pub const PICK_PREVIEW_THUMB: f32 = 40.;
pub const PICK_PREVIEW_TYPE: f32 = scaled(13.);
pub const PICK_PREVIEW_HINT: f32 = scaled(11.);
pub const PICK_LIST_MAX_HEIGHT: f32 = 300.;
pub const PICK_LIST_GAP: f32 = 6.;
pub const PICK_ITEM_HEIGHT: f32 = 56.;
pub const PICK_ITEM_PADDING_Y: f32 = 6.;
pub const PICK_ITEM_PADDING_X: f32 = 12.;
pub const PICK_ITEM_GAP: f32 = 12.;
pub const PICK_ITEM_RADIUS: f32 = 14.;
pub const PICK_ITEM_THUMB: f32 = 44.;
pub const PICK_ITEM_THUMB_RADIUS: f32 = 10.;
/// `.playlist-pick-item.already-added`: the song is already inside, so the row
/// dims rather than repeats itself.
pub const PICK_ADDED_ALPHA: f32 = 0.75;

pub const DIALOG_KEYS_WIDTH: f32 = 440.;

/// What the top bar needs at a given window width: the padding, the brand block at its
/// narrowest, two navigation buttons, the search box at its narrowest, the connections
/// button and the three window buttons, and the gaps between the nine pieces.
pub fn top_nav_minimum(width: f32) -> f32 {
    let gap = if width < TOP_NAV_COMPACT_BELOW {
        TOP_NAV_GAP_COMPACT
    } else {
        TOP_NAV_GAP
    };
    TOP_NAV_PADDING * 2.
        + TOP_NAV_BRAND_MIN
        + 2. * TOP_NAV_BUTTON
        + SEARCH_MIN
        + 4. * TOP_NAV_BUTTON
        + 8. * gap
}

/// What the top bar would need if the brand block and the search box kept their widest
/// widths and nothing gave way — the layout that pushed the window buttons off the
/// screen, kept here so the comparison can be made.
pub fn top_nav_fixed(brand: f32, search: f32) -> f32 {
    TOP_NAV_PADDING * 2.
        + brand
        + 2. * TOP_NAV_BUTTON
        + search
        + 4. * TOP_NAV_BUTTON
        + 8. * TOP_NAV_GAP
}

#[cfg(test)]
mod tests {

    #[test]
    fn own_colours_carry_the_chosen_colour_with_them() {
        // Light mode with a dark page of one's own (Nord): the chosen colour, and the mixes'
        // covers drawn in it, belong to the dark page, not to the light ladder's pale tint.
        let mut s = crate::model::Settings::default();
        s.color_mode = "Light".into();
        s.accent = "#88C0D0".into();
        (s.custom_background, s.custom_surface, s.custom_text) = ("#2E3440".into(), "#3B4252".into(), "#ECEFF4".into());
        let p = of(&s, true);
        let dark = |c: u32| contrast(c, 0x000000) < contrast(c, 0xffffff);
        assert!(dark(p.panel) && dark(p.accent_container), "{:06X} on {:06X}", p.accent_container, p.panel);
        assert!(contrast(p.on_accent_container, p.accent_container) >= 4.5);
        // And the other way: a light page of one's own in dark mode.
        s.color_mode = "Dark".into();
        (s.custom_background, s.custom_surface, s.custom_text) = ("#FAF7F2".into(), "#FFFFFF".into(), "#1B1B1F".into());
        let p = of(&s, false);
        assert!(!dark(p.accent_container) && contrast(p.on_accent_container, p.accent_container) >= 4.5);
        // Without colours of one's own nothing changes.
        s.custom_background.clear();
        s.custom_surface.clear();
        s.custom_text.clear();
        let plain = live("Dark", &s.accent, &s.palette_style, s.theme_intensity, s.theme_brightness, s.tint_background);
        assert_eq!(of(&s, false).accent_container, plain.accent_container);
    }
    use super::*;

    #[test]
    fn light_mode_is_warm_where_nobody_chose_an_accent() {
        let light = super::live("Light", "", "classic", 85, 20, false);
        let (hue, saturation, _) = crate::palette::rgb_to_hsl(light.accent);
        assert!((8..=28).contains(&hue) && (25..=70).contains(&saturation), "{hue} {saturation}");
        assert!(super::contrast(light.accent, light.on_accent) >= 4.5);
        assert!(super::contrast(light.on_accent_container, light.accent_container) >= 4.5);
        assert!(super::contrast(super::lit(light.accent, light.panel), light.panel) >= 4.5);
        // The same for who has the default saved; an accent that was chosen stays.
        assert_eq!(super::live("Light", "#5247D1", "classic", 85, 20, false).accent, light.accent);
        let (hue, ..) = crate::palette::rgb_to_hsl(super::live("Light", "#10B981", "classic", 85, 20, false).accent);
        assert!((130..=190).contains(&hue), "{hue}");
        let (hue, ..) = crate::palette::rgb_to_hsl(super::live("Dark", "", "classic", 85, 20, false).accent);
        assert!((230..=290).contains(&hue), "{hue}");
    }

    #[test]
    fn a_covers_colour_never_costs_the_words_on_it() {
        let covers = [0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xf0f0f0, 0x101010, 0x8a6d3b, 0xe08ac0, 0x3fb0a0];
        for (light, ground, text, muted) in [(false, 0x121214, 0xe6e6e8, 0xcac4d0), (true, 0xf3f3f3, 0x1b1b1f, 0x49454f)] {
            for cover in covers {
                let washed = super::wash(ground, cover, 0.75, muted);
                assert!(super::contrast(washed, muted) >= 4.5 && super::contrast(washed, text) >= 4.5, "{cover:06x} {light}");
            }
        }
    }

    #[test]
    fn the_seven_riff_swatches_are_offered() {
        let names: Vec<&str> = ACCENTS.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            vec!["Purple", "Blue", "Teal", "Green", "Amber", "Red", "Pink"]
        );
        assert_eq!(accent_name("#B69DF8"), Some("Purple"));
        assert_eq!(accent_name("#f28b82"), Some("Red"));
        assert_eq!(accent_name("#112233"), None);
    }

    #[test]
    fn dark_surface_steps_match_the_css_tokens() {
        assert_eq!(DARK.background, 0x121214);
        assert_eq!(DARK.panel, 0x1e1f22);
        assert_eq!(DARK.raised, 0x28292c);
        assert_eq!(DARK.highest, 0x333438);
        assert_eq!(DARK.foreground, 0xe6e6e8);
        assert_eq!(DARK.muted, 0xcac4d0);
        assert_eq!(DARK.border, 0x49454f);
        assert_eq!(DARK.danger, 0xf2b8b5);
    }

    // The relationship being asserted is between constants, which is the point.
    #[allow(clippy::assertions_on_constants)]
    #[test]
    fn the_light_page_is_mixed_with_black_like_riff_does() {
        assert_eq!(LIGHT.background, 0xfafafc);
        assert_eq!(LIGHT.foreground, 0x1d1b20);
        assert_eq!(LIGHT.panel, mix(0xfafafc, 0x000000, 35));
        assert!(LIGHT.panel < LIGHT.background && LIGHT.panel > LIGHT.raised);
    }

    #[test]
    fn only_a_saved_light_theme_leaves_the_dark_pages() {
        // Three looks, three different sets of colours.
        assert_eq!(palette("Rillune").background, 0x121214);
        assert_eq!(palette("Columns").background, COLUMNS.background);
        assert_eq!(palette("Detailed").background, COLUMNS.background, "the old dense look is Columns");
        assert_eq!(palette("Amp").background, AMP.background);
        assert_eq!(palette("Minimal").background, 0x121214, "the old bare look is the main design");
        assert_eq!(palette("Light").background, 0xfafafc);
        assert_eq!(palette("light").background, 0xfafafc);
        assert_eq!(palette("Dark").background, 0x121214);
        assert_eq!(palette("").background, 0x121214);
    }

    #[test]
    fn a_broken_accent_falls_back_to_the_default_hue() {
        assert_eq!(accent("#5247d1"), 0x5247d1);
        assert_eq!(accent("b69df8"), 0xb69df8);
        assert_eq!(accent("  #6DD58C "), 0x6dd58c);
        assert_eq!(accent("purple"), DEFAULT_ACCENT);
        assert_eq!(accent("#12"), DEFAULT_ACCENT);
    }

    #[test]
    fn the_live_theme_is_the_one_the_electron_build_paints() {
        let dark = live("Dark", "#5247d1", "classic", 85, 20, false);
        assert_eq!(dark.background, 0x0a0a0a);
        assert_eq!(dark.panel, 0x121212);
        assert_eq!(dark.raised, 0x171717);
        assert_eq!(dark.highest, 0x1c1c1c);
        assert_eq!(dark.accent, 0xa49fe0);
        assert_eq!(dark.on_accent, 0x211d49);
        assert_eq!(dark.border, 0x282a33);
        let light = live("light", "#5247d1", "classic", 85, 20, false);
        assert_eq!(light.background, 0xebebeb);
        assert_eq!(light.accent, LIGHT_ACCENT);
        assert_ne!(
            live("Dark", "#f28b82", "classic", 85, 20, false).accent,
            dark.accent
        );
        // Riff's five palette styles really do move the tones around.
        let classic = live("Dark", "#5247d1", "classic", 85, 20, false);
        for style in ["tonal-spot", "expressive", "vibrant", "neutral"] {
            let other = live("Dark", "#5247d1", style, 85, 20, false);
            assert_ne!(
                (other.secondary_container, other.on_secondary_container),
                (classic.secondary_container, classic.on_secondary_container),
                "{style} should not read as classic"
            );
        }
        assert_eq!(crate::palette::Style::parse("classic").label(), "Classic");
    }

    #[test]
    fn the_type_ramp_is_riff_sizes_times_the_font_scale() {
        assert_eq!(FONT_SCALE, 1.1875);
        assert_eq!(scaled(16.), 19.);
        assert_eq!(DISPLAY, 33.25);
        assert_eq!(SECTION_TITLE, 19.);
        assert_eq!(TRACK_TITLE, 16.625);
        assert_eq!(META, 15.4375);
        assert_eq!(CHIP, 13.0625);
    }

    #[test]
    fn the_chrome_measures_what_riff_measures() {
        assert_eq!(RAIL, 84.);
        assert_eq!(DRAWER, 296.);
        assert_eq!(PLAYER_BAR, 98.);
        assert_eq!(SEARCH_FIELD, 44.);
        assert_eq!(SEARCH_MAX, 560.);
        assert_eq!(NAV_ITEM, 48.);
        assert_eq!(NAV_ICON, 24.);
        assert_eq!(RAIL_ACTION, 44.);
        assert_eq!(RIGHT_PANEL, 340.);
        assert_eq!(RIGHT_PANEL_ART, 304.);
        assert_eq!(RIGHT_PANEL_RADIUS, 28.);
        assert_eq!(RIGHT_PANEL_PADDING, 24.);
        assert_eq!(RIGHT_PANEL_ART_RADIUS, 16.);
        assert_eq!(RADIUS_EXTRA_LARGE, 28.);
        assert_eq!(RADIUS_EXTRA_SMALL, 4.);
        assert_eq!(JELLY_PRESS, 0.92);
        assert_eq!(NAV_BADGE, 10.6875);
        assert_eq!(PLAYBAR_INSET, 16.);
        assert_eq!(PLAYBAR_ART, 72.);
        assert_eq!(CONTROL_BUTTON, 36.);
        assert_eq!(PLAY_BUTTON, 48.);
        assert_eq!(PLAY_GLYPH, 28.);
        assert_eq!(SCRUBBER_HEIGHT, 28.);
        assert_eq!(VOLUME_WIDTH, 80.);
        assert_eq!(VOLUME_TRACK, 4.);
        assert_eq!(VOLUME_THUMB, 12.);
        assert_eq!(TIME_LABEL, 14.25);
        assert_eq!(CLASSIC_PLAYER_BAR, 96.);
        assert_eq!(LYRIC_LINE, 21.375);
        assert!(
            (LYRIC_LINE_HEIGHT - 30.993_75).abs() < 1e-3,
            "the lyric line keeps Riff's 1.45 line-height"
        );
        assert_eq!(LYRIC_LINE_MUTED, 0.45);
    }

    #[test]
    fn the_lists_and_shelves_carry_riffs_measured_numbers() {
        assert_eq!(ROW_RADIUS, 10.);
        assert_eq!(ROW_THUMB, 44.);
        assert_eq!(ROW_INDEX_WIDTH, 24.);
        assert_eq!(ROW_ARTIST, 14.25);
        assert_eq!(ROW_ACTION, 32.);
        assert_eq!(HOME_CARD, 180.);
        assert_eq!(HOME_CARD_RADIUS, 14.);
        assert_eq!(HOME_TILE_HEIGHT, 64.);
        assert_eq!(HOME_SECTION_TITLE, 22.);
        assert_eq!(CARD_TITLE, 14.5);
        assert_eq!(CARD_SUB, 12.5);
        assert_eq!(MAIN_RADIUS, 28.);
        assert_eq!(MAIN_PADDING_TOP, 22.);
        assert_eq!(MAIN_PADDING_X, 14.);
    }

    #[test]
    fn dragging_the_edge_gives_the_width_under_the_cursor() {
        assert_eq!(panel_width_from_edge(1600., 1260.), 340.);
        assert_eq!(panel_width_from_edge(1600., 100.), 720.);
        assert_eq!(panel_width_from_edge(1600., 1590.), 260.);
        assert_eq!(panel_width_from_edge(960., 400.), 560.);
    }

    #[test]
    fn the_now_playing_column_respects_riffs_clamp() {
        assert_eq!(panel_width(RIGHT_PANEL, 1600.), 340.);
        for width in [RIGHT_PANEL_MIN, 340., 500., RIGHT_PANEL_MAX] {
            for height in [540., 900., 1440.] {
                assert!(panel_art(width, height) <= width - 2. * RIGHT_PANEL_PADDING, "the cover never clips");
            }
        }
        assert!(panel_art(500., 900.) > panel_art(340., 900.), "and grows with the column");
        assert_eq!(panel_width(900., 1600.), 720.);
        assert_eq!(panel_width(700., 800.), 500.);
        assert_eq!(panel_width(340., 520.), 260.);
    }

    #[test]
    fn the_footer_labels_fit_the_sidebar_and_the_old_three_across_layout_did_not() {
        // The word on the button that was being cut has to fit the room the drawer gives.
        assert!(footer_label_width("Settings", META) <= sidebar_inner());
        // Three labelled buttons across the same bar is what used to be drawn, and it did
        // not fit — which is the mistake, not the fix.
        let three_across = footer_label_width("Settings", META)
            + footer_label_width("Add music", META)
            + footer_label_width("Import folder", META)
            + 2. * 6.;
        assert!(three_across > sidebar_inner());
        // Two icon squares and one labelled row do fit.
        assert!(40. * 2. + 6. <= sidebar_inner());
        assert!(footer_label_width("Settings", META) <= sidebar_inner());
    }

    #[test]
    fn sound_lab_rows_keep_riffs_measured_numbers() {
        assert_eq!(EQ_ROW_RADIUS, 4.);
        assert_eq!(EQ_ROW_PADDING_X, 16.);
        assert_eq!(EQ_ROW_GAP, 12.);
        assert_eq!(EQ_NAME, 15.4375);
        assert_eq!(EQ_VALUE, 14.25);
        assert_eq!(EQ_STAGE, 120.);
        assert_eq!(EQ_BAND_LABEL, 13.0625);
    }

    #[test]
    fn a_scroll_thumb_tracks_the_content_without_leaving_the_gutter() {
        assert_eq!(
            thumb(300., 300., 0.),
            None,
            "a region that fits has no thumb"
        );
        assert_eq!(thumb(300., 0., 0.), None, "an empty region has no thumb");
        assert_eq!(thumb(300., 900., 0.), Some((0., 100.)));
        assert_eq!(thumb(300., 900., 300.), Some((100., 100.)));
        assert_eq!(thumb(300., 900., 600.), Some((200., 100.)));
        let (top, _) = thumb(300., 900., 5000.).unwrap();
        assert_eq!(top, 200., "the thumb never leaves the gutter");
        let (top, _) = thumb(300., 900., -20.).unwrap();
        assert_eq!(top, 0.);
        let (top, height) = thumb(40., 400., 100.).unwrap();
        assert_eq!(height, SCROLLBAR_MIN, "a thumb never shrinks below a hit");
        assert!(top <= 40. - height, "even a tiny viewport keeps it inside");
    }

    #[test]
    fn the_visualizer_bars_are_measured_as_riff_measures_them() {
        let near = |value: f32, expected: f32| (value - expected).abs() < 0.01;
        assert_eq!(VIZ_BARS, 28);
        assert_eq!((VIZ_MIN_HEIGHT, VIZ_RADIUS, VIZ_IDLE_PULL), (4., 3., 0.15));
        assert_eq!(VIZ_KARAOKE_HEIGHT, (52., 0.085, 84.));
        assert!((viz_opacity(VIZ_OPACITY_DEFAULT) - 0.85).abs() < 1e-6);
        // The gap is a rounded eighth of the width, kept between 3 and 6.
        assert!(near(viz_gap(1440.), 6.));
        assert!(near(viz_gap(400.), 3.));
        assert!(near(viz_gap(300.), 3.));
        assert!(near(viz_gap(460.), 4.));
        // 28 bars share the width once the gaps are taken out.
        assert!(near(viz_bar_width(1440.), 45.));
        assert!(near(viz_bar_width(400.), 11.));
        assert!(near(viz_bar_width(140.), 4.), "never thinner than four");
        // The strip's usable height keeps 4 pixels of floor and 2 of air.
        assert!(near(viz_usable_height(84.), 78.));
        assert!(near(viz_usable_height(52.), 46.));
        assert!(near(viz_usable_height(10.), 10.), "and never collapses");
        // A full scale reading fills 78% of the strip; nothing stands at the floor.
        assert!(near(viz_bar_height(255, 84.), 64.84));
        assert!(near(viz_bar_height(0, 84.), 4.));
        // Half a reading is well under half a bar, which is the whole point of the
        // exponent: quiet parts stay visible and loud parts do not blow the strip.
        assert!(
            viz_bar_height(128, 84.) < (viz_bar_height(255, 84.) + VIZ_MIN_HEIGHT) / 2.,
            "the curve should bend away from a straight line"
        );
        assert!(viz_bar_height(64, 84.) < viz_bar_height(128, 84.));
        assert!(near(viz_bar_height(64, 84.), 14.09));
        // Two bytes per bar, so the 64 the analyser gives are enough.
        let bins = [200u8; 64];
        let bars = viz_bar_heights(&bins, 84.);
        assert_eq!(bars.len(), VIZ_BARS);
        assert!(
            near(bars[0], bars[27]),
            "every bar reads the same on flat input"
        );
        let silence = viz_bar_heights(&[0u8; 64], 84.);
        assert!(silence.iter().all(|h| near(*h, 4.)));
        // An idle bar falls a sixth of the way to the floor each frame.
        assert!(near(viz_idle(40.), 34.6));
        assert!(near(viz_idle(4.), 4.));
        // And the strip itself follows the window.
        assert!(near(viz_karaoke_height(900.), 76.5));
        assert!(near(viz_karaoke_height(1200.), 84.), "capped at 84");
        assert!(near(viz_karaoke_height(500.), 52.), "and floored at 52");
    }

    #[test]
    fn the_theme_knobs_move_the_palette_the_way_riff_moves_them() {
        let neutral = |value: u32| {
            let (red, green, blue) = ((value >> 16) & 255, (value >> 8) & 255, value & 255);
            red == green && green == blue
        };
        // Riff's Intensity slider goes 0 to 100, and below 8 the palette turns
        // gray rather than merely pale.
        assert!(
            neutral(live("Dark", "#5247d1", "classic", 0, 20, false).accent),
            "no intensity is no colour"
        );
        assert!(
            neutral(live("Dark", "#5247d1", "classic", 7, 20, false).accent),
            "under eight percent the palette is gray"
        );
        assert!(
            !neutral(live("Dark", "#5247d1", "classic", 8, 20, false).accent),
            "at eight percent the colour comes back"
        );
        assert_ne!(
            live("Dark", "#5247d1", "classic", 0, 20, false).accent,
            live("Dark", "#5247d1", "classic", 100, 20, false).accent,
            "the slider has somewhere to go"
        );
        // Brightness lifts or sinks the surface ladder, in both directions.
        let dark = live("Dark", "#5247d1", "classic", 85, 0, false);
        let bright = live("Dark", "#5247d1", "classic", 85, 100, false);
        assert!(dark.panel < bright.panel, "brightness lifts the surfaces");
        assert!(dark.lowest < bright.lowest, "and every rung with it");
        // The background switch tints the surfaces with the accent, which is what
        // `riff_adv_intensity_bg` asks for.
        let plain = live("Dark", "#5247d1", "classic", 85, 20, false);
        let tinted = live("Dark", "#5247d1", "classic", 85, 20, true);
        assert_ne!(plain.panel, tinted.panel, "the surfaces take the accent");
        // And the numbers a person leaves the sliders on are stored, so the app
        // opens the next time with the palette they chose.
        let saved = crate::model::Settings {
            theme_intensity: 40,
            theme_brightness: 65,
            ..crate::model::Settings::default()
        };
        let text = serde_json::to_string(&saved).unwrap();
        let back: crate::model::Settings = serde_json::from_str(&text).unwrap();
        assert_eq!((back.theme_intensity, back.theme_brightness), (40, 65));
    }

    // The relationship being asserted is between constants, which is the point.
    #[allow(clippy::assertions_on_constants)]
    #[test]
    fn the_window_is_created_small_enough_for_the_mini_player() {
        assert_eq!(
            (WINDOW_CREATE_MIN_WIDTH, WINDOW_CREATE_MIN_HEIGHT),
            (MINI_WINDOW_MIN_WIDTH, MINI_WINDOW_MIN_HEIGHT),
            "the creation floor is the mini player's own floor"
        );
        assert!(
            WINDOW_CREATE_MIN_WIDTH < WINDOW_MIN_WIDTH
                && WINDOW_CREATE_MIN_HEIGHT < WINDOW_MIN_HEIGHT,
            "the working floor sits above the creation floor"
        );
    }

    #[test]
    fn the_karaoke_bars_follow_riffs_three_switches() {
        // The opacity is clamped, and Riff leaves it at 85.
        assert_eq!(
            (VIZ_OPACITY_MIN, VIZ_OPACITY_MAX, VIZ_OPACITY_DEFAULT),
            (10, 100, 85)
        );
        assert!((viz_opacity(85) - 0.85).abs() < 1e-6);
        assert!((viz_opacity(0) - 0.1).abs() < 1e-6, "the ruler has a floor");
        assert!((viz_opacity(500) - 1.).abs() < 1e-6, "and a ceiling");
        // Both switches on, which is how Riff ships it: bars behind the words.
        assert!(karaoke_bars_shown(true, true, true));
        // With the words up and the second switch off, the bars step out.
        assert!(!karaoke_bars_shown(true, true, false));
        // No words means no competition, so the bars are up on their own.
        assert!(karaoke_bars_shown(true, false, false));
        // And the first switch outranks everything.
        assert!(!karaoke_bars_shown(false, false, true));
    }

    #[test]
    fn the_panel_bars_answer_to_riffs_three_sliders() {
        // The ranges and starts come off Riff's sliders.
        assert_eq!(
            (
                PANEL_VIZ_OPACITY_MIN,
                PANEL_VIZ_OPACITY_MAX,
                PANEL_VIZ_OPACITY_DEFAULT
            ),
            (5, 85, 22)
        );
        assert_eq!(
            (
                PANEL_VIZ_SENS_MIN,
                PANEL_VIZ_SENS_MAX,
                PANEL_VIZ_SENS_DEFAULT
            ),
            (20, 250, 100)
        );
        assert_eq!(
            (
                PANEL_VIZ_SMOOTH_MIN,
                PANEL_VIZ_SMOOTH_MAX,
                PANEL_VIZ_SMOOTH_DEFAULT
            ),
            (0, 90, 55)
        );
        // The drawer clamps sensitivity at three and smoothness at 0.95.
        assert!((panel_viz_opacity(22) - 0.22).abs() < 1e-6);
        // The sliders stop at 85, 250 and 90; the drawer holds whatever a settings
        // file already holds to its own limits.
        assert!((panel_viz_opacity(85) - 0.85).abs() < 1e-6);
        assert!((panel_viz_opacity(500) - 1.).abs() < 1e-6);
        assert!((panel_viz_sens(250) - 2.5).abs() < 1e-6);
        assert!((panel_viz_sens(-20) - 0.).abs() < 1e-6);
        assert!(
            (panel_viz_sens(10_000) - 3.).abs() < 1e-6,
            "three times is the ceiling"
        );
        assert!((panel_viz_smoothness(90) - 0.9).abs() < 1e-6);
        assert!(
            (panel_viz_smoothness(1000) - 0.95).abs() < 1e-6,
            "0.95 is the ceiling"
        );
        // A louder reading makes a taller bar, and a paused song clears the canvas.
        let quiet = [0u8; 64];
        let loud = [200u8; 64];
        let still = panel_viz_heights(&quiet, 300., panel_viz_sens(100));
        let bright = panel_viz_heights(&loud, 300., panel_viz_sens(100));
        assert!(bright[0] > still[0]);
        let boosted = panel_viz_heights(&quiet, 300., panel_viz_sens(250));
        assert_eq!(boosted, still, "there is nothing to boost in silence");
        assert!(panel_bars_shown(true));
        assert!(!panel_bars_shown(false));
    }

    #[test]
    fn a_paused_song_decays_the_karaoke_bars_to_nothing() {
        assert_eq!((VIZ_DECAY, VIZ_DECAY_FRAMES), (0.88, 35));
        let mut height = 40.;
        for _ in 0..VIZ_DECAY_FRAMES {
            height = viz_decay(height);
        }
        assert!(
            height < 1.,
            "the strip is gone after 35 frames, not {height}"
        );
        // Silence while the song runs only pulls toward the floor.
        assert!(karaoke_bar_height(40., true) > 33., "idle pull");
        assert!(karaoke_bar_height(40., false) < 36., "pause decay");
        // The alpha runs out with the frames.
        assert!((viz_decay_alpha(0, 0.85) - 0.85).abs() < 1e-6);
        assert!((viz_decay_alpha(17, 0.85) - 0.85 * (1. - 17. / 35.)).abs() < 1e-6);
        assert_eq!(viz_decay_alpha(35, 0.85), 0.);
        assert_eq!(viz_decay_alpha(400, 0.85), 0.);
    }

    // The relationship being asserted is between constants, which is the point.
    #[allow(clippy::assertions_on_constants)]
    #[test]
    fn the_playlist_picker_measures_the_dialog_riff_draws() {
        assert_eq!(PICK_WIDTH, 440.);
        assert_eq!(PICK_VIEWPORT_INSET, 32.);
        assert_eq!(
            (PICK_ITEM_HEIGHT, PICK_ITEM_RADIUS, PICK_ITEM_THUMB),
            (56., 14., 44.)
        );
        assert_eq!((PICK_LIST_MAX_HEIGHT, PICK_LIST_GAP), (300., 6.));
        // A row has to hold its artwork, its words and its action inside 56.
        let inner = PICK_ITEM_HEIGHT - 2. * PICK_ITEM_PADDING_Y;
        assert!(PICK_ITEM_THUMB <= inner, "the cover fits the row");
        // The dialog never stands outside a window: at the 800 floor it is a
        // 440 card, and it leaves once the window is narrower than its inset.
        assert!(PICK_WIDTH <= 800. - PICK_VIEWPORT_INSET);
    }

    #[test]
    fn the_play_bar_columns_never_stand_on_each_other() {
        // The right column is five groups with the slider and four without.
        assert_eq!(playbar_right_width(true), 340.);
        assert_eq!(playbar_right_width(false), 204.);
        assert_eq!(playbar_left_width(), 196.);
        // The slider stays up only while the middle column still gets Riff's
        // minimum beside it, which is the same remedy Riff's stylesheet takes.
        assert!(playbar_volume_shown(940., false));
        assert!(!playbar_volume_shown(939., false));
        assert!(!playbar_volume_shown(800., false));
        // Riff's clamp holds in the wide part of the range: 40% of the window,
        // never under 340 and never over 580.
        assert_eq!(playbar_center(1440., false), 576.);
        assert_eq!(playbar_center(1920., false), 580.);
        assert_eq!(playbar_center(1000., false), 400.);
        // And at the window floor, where the slider has already left, the middle
        // column takes what is left rather than sitting on its neighbours.
        let width = WINDOW_MIN_WIDTH;
        let center = playbar_center(width, false);
        let used = playbar_left_width() + center + playbar_right_width(false);
        assert!(
            center < PLAYBAR_CENTER_MIN,
            "the floor gives a little way: {center}"
        );
        assert!(
            used + 2. * PLAYBAR_GAP <= playbar_inner(width, false),
            "the row overflows at the floor: {used} in {}",
            playbar_inner(width, false)
        );
        // Classic mode keeps its own padding and holds the same promise.
        let used = playbar_left_width()
            + playbar_center(WINDOW_MIN_WIDTH, true)
            + playbar_right_width(playbar_volume_shown(WINDOW_MIN_WIDTH, true));
        assert!(
            used + 2. * PLAYBAR_GAP <= playbar_inner(WINDOW_MIN_WIDTH, true),
            "classic overflows at the floor: {used} in {}",
            playbar_inner(WINDOW_MIN_WIDTH, true)
        );
        // Every width from the floor to a large display keeps the three columns
        // apart, and the middle column never drops below Riff's minimum.
        for width in [800., 900., 940., 1020., 1280., 1440., 1920., 2560.] {
            let center = playbar_center(width, false);
            let right = playbar_right_width(playbar_volume_shown(width, false));
            assert!(
                center >= PLAYBAR_CENTER_FLOOR,
                "the scrubber got too small at {width}: {center}"
            );
            if playbar_volume_shown(width, false) {
                assert!(
                    center >= PLAYBAR_CENTER_MIN,
                    "with the slider up the middle keeps Riff's 340 at {width}"
                );
            }
            assert!(
                playbar_left_width() + PLAYBAR_GAP + center + PLAYBAR_GAP + right
                    <= playbar_inner(width, false),
                "the row overflows at {width}"
            );
        }
    }

    #[test]
    fn the_panel_bars_are_riffs_default_background() {
        let near = |value: f32, expected: f32| (value - expected).abs() < 0.01;
        assert_eq!((PANEL_VIZ_BANDS, PANEL_VIZ_BARS), (26, 52));
        assert_eq!(
            (PANEL_VIZ_MIN_HEIGHT, PANEL_VIZ_EXPONENT, PANEL_VIZ_GAP),
            (3., 1.25, 2.)
        );
        assert!(
            (panel_viz_opacity(PANEL_VIZ_OPACITY_DEFAULT) - 0.22).abs() < 1e-6,
            "riff_bar_viz_opacity starts at 22"
        );
        assert!(
            (panel_viz_smoothness(PANEL_VIZ_SMOOTH_DEFAULT) - 0.55).abs() < 1e-6,
            "riff_viz_smooth starts at 55"
        );
        assert!((panel_viz_sens(PANEL_VIZ_SENS_DEFAULT) - 1.).abs() < 1e-6);
        // 52 bars with 2 pixel gaps, never thinner than two.
        assert!(near(panel_viz_bar_width(360.), 4.96));
        assert!(
            near(panel_viz_bar_width(120.), 2.),
            "never thinner than two"
        );
        // Mirrored, so the two edges match and the loudest band sits in the middle.
        let mut bins = [0u8; 64];
        bins[0] = 255;
        bins[1] = 255;
        let bars = panel_viz_heights(&bins, 200., panel_viz_sens(PANEL_VIZ_SENS_DEFAULT));
        assert_eq!(bars.len(), PANEL_VIZ_BARS);
        assert!(
            near(bars[0], bars[PANEL_VIZ_BARS - 1]),
            "symmetric at the edges"
        );
        assert!(near(bars[PANEL_VIZ_BANDS - 1], bars[PANEL_VIZ_BANDS]));
        assert!(
            bars[PANEL_VIZ_BARS / 2] > bars[0],
            "the bass sits in the middle, the top of the range at the edges"
        );
        // Full scale in a 200 tall panel reaches 3 + 194, and silence stands at
        // the floor of three.
        assert!(near(bars[PANEL_VIZ_BANDS - 1], 197.));
        assert!(near(bars[PANEL_VIZ_BANDS], 197.));
        let quiet = panel_viz_heights(&[0u8; 64], 200., panel_viz_sens(PANEL_VIZ_SENS_DEFAULT));
        assert!(quiet.iter().all(|h| near(*h, 3.)));
        let short = panel_viz_heights(&[255u8; 64], 10., panel_viz_sens(PANEL_VIZ_SENS_DEFAULT));
        assert!(
            short.iter().all(|h| *h <= 8. && *h >= 2.),
            "clamped inside a short panel: {short:?}"
        );
        // A bar keeps 55% of the frame before it.
        assert!(near(
            panel_viz_blend(100., 0., panel_viz_smoothness(PANEL_VIZ_SMOOTH_DEFAULT)),
            55.
        ));
        assert!(near(
            panel_viz_blend(0., 100., panel_viz_smoothness(PANEL_VIZ_SMOOTH_DEFAULT)),
            45.
        ));
    }

    #[test]
    fn the_mini_player_is_grown_from_the_shorter_window_edge() {
        assert_eq!(
            (
                MINI_WINDOW_MIN_WIDTH,
                MINI_WINDOW_MIN_HEIGHT,
                MINI_WINDOW_WIDTH,
                MINI_WINDOW_HEIGHT
            ),
            (280., 115., 380., 160.)
        );
        assert_eq!(
            (
                MINI_LYRICS_MIN_WIDTH,
                MINI_LYRICS_MIN_HEIGHT,
                MINI_LYRICS_HEIGHT
            ),
            (320., 240., 360.)
        );
        // vmin is a hundredth of the shorter edge, and every piece is clamped
        // against it
        assert_eq!(vmin(380., 160.), 1.6);
        assert_eq!(vmin(1000., 400.), 4.);
        assert_eq!(
            vmin_band(MINI_COVER, 380., 160.),
            48.,
            "24vmin of 160 is 38.4, under the floor"
        );
        assert_eq!(
            vmin_band(MINI_COVER, 600., 600.),
            136.,
            "and over the ceiling at 600"
        );
        assert!(
            (vmin_band(MINI_COVER, 380., 300.) - 72.).abs() < 0.01,
            "24vmin of 300"
        );
        assert!(
            (vmin_band(MINI_TITLE, 380., 160.) - 13.).abs() < 0.01,
            "3.6vmin of 160 is 5.76, so the floor holds"
        );
        assert!(
            (vmin_band(MINI_TITLE, 560., 560.) - 20.).abs() < 0.01,
            "clamped at its ceiling"
        );
        assert!((vmin_band(MINI_PLAY, 380., 160.) - 40.).abs() < 0.01);
        assert!(
            (vmin_band(MINI_BUTTON, 500., 500.) - 42.5).abs() < 0.01,
            "8.5vmin of 500"
        );
        assert_eq!(
            (
                MINI_SCRUBBER_HEIGHT,
                MINI_SCRUBBER_RADIUS,
                MINI_CONTROLS_GAP
            ),
            (18., 9., 6.)
        );
        assert_eq!((MINI_COVER_RADIUS, MINI_COVER_MARGIN), (12., 4.));
        assert_eq!(MINI_TITLE_WEIGHT, 600.);
        assert_eq!(MINI_ARTIST_ALPHA, 0.7);
    }

    #[test]
    fn the_karaoke_surface_keeps_riffs_clamped_measurements() {
        assert_eq!((KARAOKE_BASE, KARAOKE_FOREGROUND), (0x0a0a0e, 0xffffff));
        assert_eq!((KARAOKE_DIM, KARAOKE_SECONDARY), (0.45, 0.75));
        assert_eq!(
            (KARAOKE_CLOSE_FILL, KARAOKE_CLOSE_EDGE, KARAOKE_CLOSE_HOVER),
            (0.15, 0.2, 0.30),
            "the corner circles rest at 15% and 20% and brighten to 30% under the pointer"
        );
        assert_eq!((KARAOKE_LINE_MAX_WIDTH, KARAOKE_COVER_RADIUS), (900., 28.));
        assert_eq!(
            (KARAOKE_CLOSE, KARAOKE_CLOSE_INSET, KARAOKE_PROGRESS_HEIGHT),
            (44., 28., 36.)
        );
        assert_eq!(KARAOKE_UNSUNG, 0.38);
        assert_eq!(KARAOKE_ACTIVE_WEIGHT, 600.);
        assert_eq!(
            (KARAOKE_PAREN_SCALE, KARAOKE_PAREN_QUIET, KARAOKE_PAREN_SUNG),
            (0.72, 0.6, 0.9)
        );
        // clamp(32, 5vw, 72) above the stacked query, and a flat 16 below it
        assert_eq!(karaoke_gap(800.), 40.);
        assert_eq!(karaoke_gap(1000.), 50.);
        assert_eq!(karaoke_gap(2000.), 72.);
        assert_eq!(karaoke_gap(640.), KARAOKE_STACK_GAP, "stacked at 640");
        // clamp(200, 28vw, 420)
        assert!(((karaoke_cover(800.) - 224.).abs()) < 0.01, "28vw of 800");
        assert_eq!(karaoke_cover(1600.), 420.);
        assert_eq!(karaoke_cover(700.), KARAOKE_STACK_COVER, "stacked at 700");
        // clamp(20, 2.4vw, 30) and clamp(14, 1.6vw, 18)
        let near = |value: f32, expected: f32| (value - expected).abs() < 0.01;
        assert!(near(karaoke_title(1250.), 30.), "at its ceiling");
        assert!(near(karaoke_title(900.), 21.6), "2.4vw of 900");
        assert!(near(karaoke_artist(900.), 14.4), "1.6vw of 900");
        // the words: clamp(1.8rem, 3.2vw, 2.8rem), and the stacked band
        assert!(((karaoke_line(1200.) - 38.4).abs()) < 0.01, "3.2vw of 1200");
        assert_eq!(karaoke_line(800.), 28.8, "the band floor below 900 wide");
        assert_eq!(karaoke_line(2000.), 44.8, "and its ceiling far above");
        assert_eq!(karaoke_line(700.), 28., "stacked uses 4vw");
        assert!(karaoke_line(1200.) > karaoke_line(700.));
        // padding and the progress row
        assert_eq!(karaoke_padding_x(1600.), 96.);
        assert_eq!(karaoke_padding_x(700.), KARAOKE_STACK_PADDING_X);
        assert_eq!(karaoke_progress(1440.), 400., "clamped at its ceiling");
        // the knobs Riff keeps on the surface
        assert_eq!(
            (
                KARAOKE_SIZE_MIN,
                KARAOKE_SIZE_MAX,
                KARAOKE_SIZE_STEP,
                KARAOKE_SIZE_DEFAULT
            ),
            (60., 160., 5., 100.)
        );
        assert_eq!(
            (
                KARAOKE_WEIGHT_MIN,
                KARAOKE_WEIGHT_MAX,
                KARAOKE_WEIGHT_STEP,
                KARAOKE_WEIGHT_DEFAULT
            ),
            (400., 900., 100., 700.)
        );
        assert_eq!(
            (KARAOKE_GAP_MIN, KARAOKE_GAP_MAX, KARAOKE_GAP_STEP),
            (4., 40., 1.)
        );
        assert_eq!(
            (
                KARAOKE_PANEL_WIDTH,
                KARAOKE_PANEL_PADDING,
                KARAOKE_PANEL_RADIUS,
                KARAOKE_PANEL_TOP
            ),
            (300., 16., 24., 64.)
        );
        assert_eq!(
            (KARAOKE_ROWS_GAP, KARAOKE_ROW_GAP, KARAOKE_PILL_GROUP_RADIUS),
            (14., 6., 12.)
        );
        // each animation mode leaves a different amount of the song behind
        assert_eq!(karaoke_dim("Smooth"), 0.45);
        assert_eq!(karaoke_dim("Slide"), 0.35);
        assert_eq!(karaoke_dim("Fade"), 0.3);
        assert_eq!(karaoke_dim("Pop"), 0.5);
        assert_eq!(karaoke_dim("None"), 0.5);
        assert_eq!(
            karaoke_dim("Invented"),
            0.5,
            "an unknown mode is the quietest"
        );
        // --tvk-scale multiplies the clamped word size
        assert_eq!(karaoke_line_at(700., 100.), karaoke_line(700.));
        assert!((karaoke_line_at(700., 50.) - karaoke_line(700.) * 0.5).abs() < 0.01);
        assert!((karaoke_line_at(1200., 150.) - 57.6).abs() < 0.01);
        // the sliders report where a value sits in Riff's range and snap back to
        // the step the control moves in
        assert_eq!(karaoke_fraction(100., 60., 160.), 0.4);
        assert_eq!(karaoke_fraction(700., 400., 900.), 0.6);
        assert_eq!(karaoke_fraction(3., 4., 40.), 0.);
        assert_eq!(karaoke_fraction(99., 4., 40.), 1.);
        assert_eq!(karaoke_value(0.7, 60., 160., 5.), 130.);
        assert_eq!(karaoke_value(0.33, 4., 40., 1.), 16.);
        assert_eq!(karaoke_value(0.42, 400., 900., 100.), 600.);
        assert_eq!(KARAOKE_ALIGNMENTS, ["Left", "Center", "Right"]);
        assert_eq!(
            KARAOKE_ANIMATIONS,
            ["Smooth", "Slide", "Fade", "Pop", "None"]
        );
    }

    // The relationship being asserted is between constants, which is the point.
    #[allow(clippy::assertions_on_constants)]
    #[test]
    fn a_narrow_window_loses_what_riff_loses() {
        assert_eq!(
            (
                PANEL_HIDE_BELOW,
                QUICK_TILES_TWO_BELOW,
                SETTINGS_STACK_BELOW
            ),
            (1020., 900., 760.)
        );
        assert!(panel_shown(1021., true, false));
        assert!(
            panel_shown(WINDOW_MIN_WIDTH, true, false),
            "an open panel is seen at every size the window can have"
        );
        assert!(panel_crowds_sidebar(1020., true) && !panel_crowds_sidebar(1021., true));
        assert!(!panel_crowds_sidebar(900., false));
        assert!(!panel_shown(2000., false, false), "the person can close it");
        assert!(panel_shown(2000., true, true), "in Classic as well");
        assert_eq!(quick_tile_columns(1400.), 3, "Riff's grid is three across");
        assert_eq!(
            quick_tile_columns(900.),
            2,
            "max-width: 900px takes effect at 900"
        );
        assert_eq!(quick_tile_columns(600.), 2);
        assert_eq!(SETTINGS_NAV_STACK_PADDING, 16.625);
        assert!(settings_stacked(760.), "Settings stacks at 760");
        assert!(
            WINDOW_MIN_WIDTH < PANEL_HIDE_BELOW && WINDOW_MIN_WIDTH < QUICK_TILES_TWO_BELOW,
            "the smallest window Rillune allows must still be able to lose the panel              and drop to two quick tiles, or those rules are dead code"
        );
        assert!(!settings_stacked(761.));
    }

    #[test]
    fn a_keycap_is_a_physical_key_at_riffs_measurements() {
        assert_eq!(
            (KEYCAP_MIN, KEYCAP_WIDE_MIN, KEYCAP_HEIGHT),
            (40., 72., 40.)
        );
        assert_eq!((KEYCAP_RADIUS, KEYCAP_FACE_RADIUS), (9., 7.));
        assert_eq!(
            (KEYCAP_INSET_TOP, KEYCAP_INSET_X, KEYCAP_INSET_BOTTOM),
            (2., 2., 6.)
        );
        assert_eq!((KEYCAP_TYPE, KEYCAP_TYPE_WEIGHT), (13., 600.));
        assert_eq!(
            (KEYCAP_GAP, KEYCAP_ROWS_GAP, KEYCAP_ROWS_TEXT),
            (6., 8., 15.4375)
        );
        assert_eq!(
            (KEYCAP_BASE_ALPHA, KEYCAP_FACE_ALPHA, KEYCAP_TOP_LINE),
            (0.06, 0.16, 0.22)
        );
        assert_eq!(DIALOG_KEYS_WIDTH, 440.);
    }

    #[test]
    fn the_message_droplet_keeps_riffs_measured_numbers() {
        assert_eq!((TOAST_MIN_WIDTH, TOAST_MAX_WIDTH), (220., 480.));
        assert_eq!(
            (TOAST_PADDING_TOP, TOAST_PADDING_X, TOAST_PADDING_BOTTOM),
            (6., 16., 8.)
        );
        assert_eq!(
            (TOAST_RADIUS, TOAST_FILLET, TOAST_GROUP_GAP),
            (22., 18., 6.)
        );
        assert_eq!(
            (TOAST_ROW_GAP, TOAST_ROW_PADDING_Y, TOAST_ROW_PADDING_X),
            (10., 6., 4.)
        );
        assert_eq!(
            (TOAST_ROW_HEIGHT, TOAST_ROWS_MAX, TOAST_ICON),
            (28., 4, 18.)
        );
        assert_eq!(
            (TOAST_TYPE, TOAST_TYPE_WEIGHT, TOAST_BADGE),
            (13.5, 500., 11.)
        );
        assert_eq!((TOAST_LIFE_MS, TOAST_ERROR_MS), (2600, 4000));
        assert_eq!((TOAST_SUCCESS, TOAST_WARNING), (0x388e3c, 0xf9a825));
        assert_eq!(
            DARK.highest, 0x333438,
            "the card is surface-container-highest"
        );
    }

    #[test]
    fn the_search_page_keeps_riffs_measured_numbers() {
        assert_eq!(SEARCH_CHIP_HEIGHT, 32.);
        assert_eq!(SEARCH_CHIP_RADIUS, 16.);
        assert_eq!(SEARCH_CHIP_TYPE, 13.);
        assert_eq!(SEARCH_CHIPS_GAP, 8.);
        assert_eq!(SEARCH_SECTION_TITLE, 23.75);
        assert_eq!(SEARCH_SECTIONS_GAP, 24.);
        assert_eq!(SEARCH_CARD, 172.);
        assert_eq!(SEARCH_COVER_RADIUS, 18.);
        assert_eq!(SEARCH_AVATAR, 64.);
        assert_eq!(SEARCH_CARD_TITLE, 15.4375);
    }

    #[test]
    fn the_settings_card_keeps_riffs_measured_numbers() {
        assert_eq!(SETTINGS_WIDTH, 1060.);
        assert_eq!(SETTINGS_HEIGHT, 750.);
        assert_eq!(SETTINGS_NAV, 256.);
        assert_eq!(SETTINGS_NAV_ITEM, 48.);
        assert_eq!(SETTINGS_SEARCH_HEIGHT, 42.);
        assert_eq!(SETTINGS_PANE_PADDING_LEFT, 32.);
        assert_eq!(SETTING_ITEM_RADIUS, 16.);
        assert_eq!(SETTING_ITEM_MIN, 48.);
        assert_eq!(SETTING_ITEM_TALL_PADDING_X, 18.);
        assert_eq!(SEGMENT_BUTTON_PADDING_X, 16.);
        assert_eq!(SETTINGS_RADIUS, RADIUS_EXTRA_LARGE);
    }

    #[test]
    fn a_state_layer_is_the_foreground_mixed_over_the_surface() {
        assert_eq!(
            mix_over(DARK.foreground, HOVER_STATE, DARK.panel),
            crate::palette::overlay(0xe6e6e8, 0.08, 0x1e1f22)
        );
        let hovered = mix_over(
            live("Dark", "#5247d1", "classic", 85, 20, false).foreground,
            HOVER_STATE,
            0x121212,
        );
        let pressed = mix_over(
            live("Dark", "#5247d1", "classic", 85, 20, false).foreground,
            PRESSED_STATE,
            0x121212,
        );
        assert_ne!(hovered, pressed);
    }
    /// A remembered window has to come back usable, not off the edge of a screen
    /// that has since been unplugged.
    /// The control steps through every order and comes back where it started, and a
    /// name it does not know — from an older settings file — starts it again.
    /// A narrow header cannot fit `Sort · Added (newest)`, and hiding the words is
    /// what Riff does with its own sort menu.
    #[test]
    fn a_narrow_header_shortens_the_order_it_shows() {
        assert_eq!(sort_label("Added (newest)", true), "Added (newest)");
        assert_eq!(sort_label("Added (newest)", false), "Newest");
        assert_eq!(sort_label("Added (oldest)", false), "Oldest");
        assert_eq!(sort_label("Title", false), "Title", "a short name stays");
        for sort in SORTS {
            assert!(
                sort_label(sort, false).len() <= "Added (newest)".len() - 5,
                "{sort} has to be shorter than the long form"
            );
        }
    }

    /// The wave has to stand between the bars it was given, pass through them, and
    /// never jump harder than they do.
    #[test]
    fn the_wave_reads_the_bars_without_inventing_peaks() {
        let flat = [7.; VIZ_BARS];
        let wave = viz_wave_heights(&flat, 600.);
        assert_eq!(wave.len(), 200, "a column every three pixels");
        assert!(
            wave.iter().all(|height| (height - 7.).abs() < 0.001),
            "a level strip stays level"
        );

        let rising: [f32; VIZ_BARS] = std::array::from_fn(|at| VIZ_MIN_HEIGHT + at as f32 * 2.);
        let ramp = viz_wave_heights(&rising, 600.);
        assert!(
            ramp.windows(2).all(|pair| pair[1] >= pair[0] - 0.001),
            "bars climbing steadily keep climbing"
        );
        assert!(
            (ramp[0] - VIZ_MIN_HEIGHT).abs() < 0.6
                && (ramp[ramp.len() - 1] - (VIZ_MIN_HEIGHT + 2. * 27.)).abs() < 0.6,
            "the wave starts and ends at the bars at the ends"
        );

        let mut spike = [5.; VIZ_BARS];
        spike[10] = 60.;
        let shaped = viz_wave_heights(&spike, 600.);
        assert!(
            shaped
                .iter()
                .all(|height| *height >= 5. - 0.001 && *height <= 60. + 0.001),
            "one tall bar cannot push the curve above itself or below the quiet ones"
        );
        assert!(
            (curve_through(&spike, 10.) - 60.).abs() < 0.001
                && (curve_through(&rising, 5.) - (VIZ_MIN_HEIGHT + 10.)).abs() < 0.001,
            "the curve passes through the bars it was handed"
        );

        let jump = spike.windows(2).fold(0f32, |widest: f32, pair| {
            widest.max((pair[1] - pair[0]).abs())
        });
        let wave_jump = shaped.windows(2).fold(0f32, |widest: f32, pair| {
            widest.max((pair[1] - pair[0]).abs())
        });
        assert!(
            wave_jump <= jump + 0.001,
            "the wave never moves faster than the bars: {wave_jump} against {jump}"
        );
        assert_eq!(viz_style_chosen("wave"), "wave");
        assert_eq!(
            viz_style_chosen(""),
            "bars",
            "nothing chosen is Riff's start"
        );
        assert_eq!(
            viz_style_chosen("swift"),
            "bars",
            "the radial style waits for a canvas"
        );
        assert_eq!(viz_style_label("wave"), "Wave");
        assert_eq!(viz_style_label("bars"), "Bars");
    }

    /// Turning pages has to stop at the end, not walk off into an empty list, and
    /// the controls have to disappear when there is only one page.
    #[test]
    fn a_page_ends_where_the_list_ends() {
        assert_eq!(
            next_offset_at(0, PAGE_ROWS, PAGE_ROWS),
            Some(PAGE_ROWS),
            "a full page has a next"
        );
        assert_eq!(
            next_offset_at(PAGE_ROWS, PAGE_ROWS, PAGE_ROWS),
            Some(2 * PAGE_ROWS),
            "and a next after that"
        );
        assert_eq!(
            next_offset_at(0, 499, PAGE_ROWS),
            None,
            "a short page is the last one"
        );
        assert_eq!(
            next_offset_at(1000, 0, PAGE_ROWS),
            None,
            "an empty page is certainly the last"
        );
        assert_eq!(
            previous_offset_at(0, PAGE_ROWS),
            0,
            "there is nothing before the first page"
        );
        assert_eq!(
            previous_offset_at(120, PAGE_ROWS),
            0,
            "nor from partway into it"
        );
        assert_eq!(previous_offset_at(PAGE_ROWS, PAGE_ROWS), 0);
        assert_eq!(previous_offset_at(2 * PAGE_ROWS, PAGE_ROWS), PAGE_ROWS);
        assert!(!pager_shown(0), "nothing to turn");
        assert!(!pager_shown(PAGE_ROWS), "one page needs no controls");
        assert!(
            pager_shown(PAGE_ROWS + 1),
            "one song over the edge is enough"
        );
    }

    /// A look is colour and shape together, and the three have to be genuinely
    /// different rather than the same window in another hue.
    #[test]
    fn the_three_looks_differ_in_more_than_colour() {
        assert_eq!(LOOKS, ["Rillune", "Amp", "Columns"]);
        let main = look("Rillune");
        let detailed = look("Columns");
        let minimal = look("Amp");
        assert_eq!(
            (main.name, detailed.name, minimal.name),
            ("Rillune", "Columns", "Amp")
        );
        assert_eq!(skin("Detailed"), Skin::Columns);
        assert_eq!(skin("Minimal"), Skin::Rillune);
        assert_eq!(skin("amp"), Skin::Amp);
        assert_eq!(main.radius, 1.);
        assert!(detailed.radius < main.radius, "a detailed look squares off");
        assert_eq!(minimal.radius, 0., "a minimal look is square");
        assert!(
            detailed.row_padding < main.row_padding,
            "a detailed look fits more rows in the same window"
        );
        assert!(
            minimal.row_padding < main.row_padding,
            "a minimal look does the same"
        );
        assert!(detailed.hairline, "and keeps a line between them");
        assert!(!main.hairline && !minimal.hairline);
        assert!(
            detailed.columns,
            "a detailed look says what each file is, not only what it is called"
        );
        assert!(!main.columns && !minimal.columns);
        assert!(
            detailed.list_text < main.list_text && minimal.list_text < main.list_text,
            "both set a list smaller than the main look does"
        );
        // An unknown name, and the colour names older settings carry, are the main look.
        for stored in ["", "who knows", "Dark", "Light"] {
            assert_eq!(look(stored).name, "Rillune", "{stored} is not a look");
        }
        assert_ne!(palette("Columns").accent, palette("Rillune").accent);
        assert_ne!(palette("Amp").accent, palette("Rillune").accent);
        assert_ne!(
            palette("Columns").foreground,
            palette("Amp").foreground,
            "one is dark on light, the other light on dark"
        );
    }

    /// A detailed look lists what a file is, and says nothing it does not know.
    #[test]
    fn a_file_is_described_by_what_is_known_of_it() {
        assert_eq!(
            technical("FLAC", 921_000, 44_100, 24),
            "FLAC · 921 kbps · 44.1 kHz · 24-bit"
        );
        assert_eq!(
            technical("MP3", 320_000, 48_000, 0),
            "MP3 · 320 kbps · 48 kHz"
        );
        assert_eq!(technical("", 0, 0, 0), "");
        assert_eq!(technical("AAC", 128, 44_100, 0), "AAC · 128 kbps · 44.1 kHz", "tags store kbps");
        assert_eq!(
            technical("OPUS", 128_000, 44_100, 16).matches('·').count(),
            3
        );
    }

    /// Artists and records turn pages too, on their own page size.
    #[test]
    fn a_page_of_names_ends_where_a_page_of_names_ends() {
        assert_eq!(PAGE_GROUPS, 50);
        assert_eq!(
            next_offset_at(0, PAGE_GROUPS, PAGE_GROUPS),
            Some(PAGE_GROUPS)
        );
        assert_eq!(next_offset_at(50, 12, PAGE_GROUPS), None);
        assert_eq!(previous_offset_at(50, PAGE_GROUPS), 0);
        assert_eq!(previous_offset_at(0, PAGE_GROUPS), 0);
        assert!(pager_shown_at(51, PAGE_GROUPS));
        assert!(!pager_shown_at(50, PAGE_GROUPS));
        // A page of names is smaller than a page of songs, and the two do not mix.
        assert_eq!(next_offset_at(0, PAGE_ROWS, PAGE_ROWS), Some(PAGE_ROWS));
    }

    /// The small cover is for small squares, and it really is smaller.
    /// The window buttons are the way out of the app, so the top bar has to keep them on
    /// the screen at every size the window is allowed to be.
    #[test]
    fn the_top_bar_keeps_its_window_buttons_at_every_allowed_width() {
        for width in [WINDOW_MIN_WIDTH, 1000., 1200., 1440., 1920.] {
            assert!(
                top_nav_minimum(width) <= width,
                "the top bar needs {} at width {width}, and there is only {width}",
                top_nav_minimum(width)
            );
        }
        // The control: the layout that gave way — brand and search at full width, gaps at
        // full size — does not fit the smallest window, which is why the bar shrinks now.
        assert!(
            top_nav_fixed(DRAWER, SEARCH_MAX) > WINDOW_MIN_WIDTH,
            "a bar that never shrinks needs {} for an {WINDOW_MIN_WIDTH} window",
            top_nav_fixed(DRAWER, SEARCH_MAX)
        );
    }

    /// An edge strip has to be wide enough to aim at and narrow enough to stay out of the
    /// way of the content it lies over.
    #[test]
    fn the_frame_can_be_grabbed_without_covering_the_app() {
        const {
            assert!(RESIZE_GRAB >= 5., "an edge thinner than that is missed");
            assert!(
                RESIZE_GRAB < LAYOUT_PADDING,
                "and sits in the margin, not on the content"
            );
            assert!(
                RESIZE_CORNER > RESIZE_GRAB,
                "a corner is easier to hit than an edge"
            );
        }
    }

    #[test]
    fn the_cache_keeps_two_sizes_of_the_same_picture() {
        const {
            assert!(
                COVER_SMALL < COVER_LARGE,
                "a row cover has to be smaller than a panel cover"
            );
            assert!(COVER_SMALL >= ROW_THUMB as u32, "and still sharp on a row");
        }
        assert!(
            COVER_SMALL_MAX as u32 <= COVER_SMALL,
            "a cover shown at {} pixels or less is served from the {} pixel file",
            COVER_SMALL_MAX,
            COVER_SMALL
        );
    }

    #[test]
    fn the_sort_control_walks_the_whole_cycle() {
        let mut seen = Vec::new();
        let mut current = "Title";
        for _ in 0..SORTS.len() {
            current = next_sort(current);
            seen.push(current);
        }
        assert_eq!(
            seen,
            [
                "Artist",
                "Album",
                "Added (newest)",
                "Added (oldest)",
                "Manual",
                "Title"
            ],
            "every order, then back to the first"
        );
        assert_eq!(
            next_sort("Anything else"),
            "Title",
            "an unknown order restarts"
        );
    }

    #[test]
    fn a_remembered_window_comes_back_usable() {
        let kept = remembered_window([100., 80., 1100., 700.], Some((1920., 1080.)))
            .expect("an ordinary window is remembered");
        assert_eq!(
            (kept.0, kept.1, kept.2, kept.3),
            (100., 80., 1100., 700.),
            "a window that still fits comes back exactly where it was"
        );
        let mini = remembered_window([3000., 2000., 380., 160.], Some((1920., 1080.)))
            .expect("a mini size is remembered as a size");
        assert_eq!(
            (mini.2, mini.3),
            (WINDOW_MIN_WIDTH, WINDOW_MIN_HEIGHT),
            "a mini player's size is remembered as the smallest usable window"
        );
        assert!(
            mini.0 + mini.2 <= 1920. && mini.1 + mini.3 <= 1080.,
            "and it is pulled back onto the screen: {mini:?}"
        );
        let huge = remembered_window([0., 0., 4000., 3000.], Some((1920., 1080.)))
            .expect("an oversized window is remembered too");
        assert!(
            huge.2 <= 1920. - 2. * WINDOW_OFF_SCREEN_MARGIN
                && huge.3 <= 1080. - 2. * WINDOW_OFF_SCREEN_MARGIN,
            "a window wider or taller than the screen is folded into it: {huge:?}"
        );
        assert_eq!(
            remembered_window([0., 0., 0., 0.], None),
            None,
            "all zeroes means nothing was remembered"
        );
        let unplaced = remembered_window([0., 0., 1100., 700.], Some((1920., 1080.)))
            .expect("a size with no real position is remembered");
        assert_eq!(
            (unplaced.0, unplaced.1),
            (410., 190.),
            "a window with no position reported is put back in the middle"
        );
        assert_eq!(
            remembered_window([100., 80., 900., 600.], None).map(|kept| kept.2),
            Some(900.),
            "with no screen to measure against, the remembered size stands"
        );
    }
}
