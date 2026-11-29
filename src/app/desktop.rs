//! Preferences that only the desktop window has: the sidebar's library, the play
//! bar's layout, type size, lyrics type, Home's shelves and the column view's
//! layout.
//!
//! They are kept under their own key in the library's state table rather than in
//! the shared `Settings`, so the lean editions and the core never have to know
//! about them, and a settings file written by an older version reads as defaults.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

/// The key in the state table.
pub(crate) const KEY: &str = "desktop";

/// The library filter pills, in the order the sidebar shows them.
/// The kinds Your Library holds, one shown at a time; the first is where it opens.
pub(crate) const FILTERS: [&str; 4] = ["Playlists", "Albums", "Artists", "Local files"];
/// The sidebar's sort orders.
pub(crate) const LIBRARY_SORTS: [&str; 3] = ["Recents", "Recently added", "Alphabetical"];

/// Home's shelves, by key, with the name a listener sees.
pub(crate) const SHELVES: [(&str, &str); 3] = [
    ("jump", "Jump back in"),
    ("made", "Made for you"),
    ("service", "From the service"),
];

/// The column view's columns, by key, with their heading and starting width.
pub(crate) const COLUMNS: [(&str, &str, f32); 11] = [
    ("index", "#", 44.),
    ("title", "Title", 240.),
    ("artist", "Artist", 150.),
    ("album", "Album", 150.),
    ("duration", "Length", 58.),
    ("codec", "Codec", 56.),
    ("bitrate", "Bitrate", 70.),
    ("rate", "Rate", 70.),
    ("plays", "Plays", 50.),
    ("added", "Added", 88.),
    ("source", "Source", 96.),
];
pub(crate) const COLUMN_MIN: f32 = 36.;
pub(crate) const COLUMN_MAX: f32 = 640.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Column {
    pub key: String,
    pub width: f32,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ColumnsLayout {
    /// Every column, in the order it is drawn; hidden ones keep their place.
    pub columns: Vec<Column>,
    /// The column the list is sorted by, and whether it runs backwards.
    pub sort: String,
    pub descending: bool,
    /// Songs grouped under album headers that carry the cover.
    pub grouped: bool,
    /// The panels and how they share the window.
    pub tree: super::columns_layout::Node,
    pub dark: bool,
    /// Which facet is open: Genre, Artist or Album.
    pub facet: String,
}
impl Default for ColumnsLayout {
    fn default() -> Self {
        Self {
            columns: COLUMNS
                .iter()
                .map(|(key, _, width)| Column {
                    key: (*key).into(),
                    width: *width,
                    shown: !matches!(*key, "rate" | "added"),
                })
                .collect(),
            sort: String::new(),
            descending: false,
            grouped: true,
            tree: Default::default(),
            dark: true,
            facet: "Artist".into(),
        }
    }
}
impl ColumnsLayout {
    /// The saved layout with any column a newer version added put back at the end,
    /// and any it no longer knows dropped, so an old layout never hides a column for
    /// good or names one that cannot be drawn.
    pub fn repaired(mut self) -> Self {
        self.columns
            .retain(|c| COLUMNS.iter().any(|(key, _, _)| *key == c.key));
        let mut seen = std::collections::HashSet::new();
        self.columns.retain(|c| seen.insert(c.key.clone()));
        for (key, _, width) in COLUMNS {
            if !self.columns.iter().any(|c| c.key == key) {
                self.columns.push(Column {
                    key: key.into(),
                    width,
                    shown: true,
                });
            }
        }
        for column in &mut self.columns {
            column.width = column.width.clamp(COLUMN_MIN, COLUMN_MAX);
        }
        self.tree = self.tree.repaired();
        // The title is what a row is; it cannot be hidden.
        if let Some(title) = self.columns.iter_mut().find(|c| c.key == "title") {
            title.shown = true;
        }
        self
    }
    /// Move the column at `from` so it lands where `to` is.
    pub fn move_column(&mut self, from: usize, to: usize) {
        if from >= self.columns.len() || to >= self.columns.len() || from == to {
            return;
        }
        let column = self.columns.remove(from);
        self.columns.insert(to, column);
    }
    pub fn resize(&mut self, key: &str, width: f32) {
        if let Some(column) = self.columns.iter_mut().find(|c| c.key == key) {
            column.width = width.clamp(COLUMN_MIN, COLUMN_MAX);
        }
    }
    /// Pressing a heading sorts by it; pressing it again turns the order round, and
    /// a third press goes back to the page's own order.
    pub fn press_heading(&mut self, key: &str) {
        if self.sort != key {
            self.sort = key.into();
            self.descending = false;
        } else if !self.descending {
            self.descending = true;
        } else {
            self.sort.clear();
            self.descending = false;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Desktop {
    /// Small, Default, Large or Larger type.
    pub font_size: String,
    /// The accent follows the cover on show.
    pub accent_from_cover: bool,
    /// Left or Right.
    pub sidebar_side: String,
    /// Home's shelves in the order they appear, each with whether it shows.
    pub home_shelves: Vec<(String, bool)>,
    /// Large or Compact.
    pub playbar: String,
    /// Sans, Serif or Mono.
    pub lyrics_font: String,
    /// Small, Medium or Large.
    pub lyrics_size: String,
    /// Left, Center or Right.
    pub lyrics_align: String,
    /// The library pill that is on, empty for everything.
    pub library_filter: String,
    pub library_sort: String,
    /// Playlists kept at the top of the library, by id, in the order they were pinned.
    pub pinned: Vec<i64>,
    /// A picture the listener chose for a playlist, by playlist id.
    pub playlist_covers: HashMap<i64, String>,
    /// The library as a list or a grid of covers when expanded.
    pub library_grid: bool,
    /// How wide the open sidebar was pulled; nothing pulled yet is its own width.
    pub sidebar_width: f32,
    pub columns: ColumnsLayout,
    /// 4 weeks, 6 months or All time.
    pub stats_range: String,
}
impl Default for Desktop {
    fn default() -> Self {
        Self {
            font_size: "Default".into(),
            accent_from_cover: false,
            sidebar_side: "Left".into(),
            home_shelves: SHELVES.iter().map(|(k, _)| ((*k).into(), true)).collect(),
            playbar: "Large".into(),
            lyrics_font: "Sans".into(),
            lyrics_size: "Medium".into(),
            lyrics_align: "Left".into(),
            library_filter: String::new(),
            library_sort: "Recents".into(),
            pinned: Vec::new(),
            playlist_covers: HashMap::new(),
            library_grid: false,
            sidebar_width: 0.,
            columns: ColumnsLayout::default(),
            stats_range: "4 weeks".into(),
        }
    }
}
impl Desktop {
    /// What was saved, mended: unknown shelves dropped, missing ones added back
    /// shown, and the column layout repaired.
    pub fn repaired(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.home_shelves
            .retain(|(k, _)| SHELVES.iter().any(|(key, _)| key == k) && seen.insert(k.clone()));
        for (key, _) in SHELVES {
            if !self.home_shelves.iter().any(|(k, _)| k == key) {
                self.home_shelves.push((key.into(), true));
            }
        }
        if !LIBRARY_SORTS.contains(&self.library_sort.as_str()) {
            self.library_sort = "Recents".into();
        }
        if !self.library_filter.is_empty() && !FILTERS.contains(&self.library_filter.as_str()) {
            self.library_filter.clear();
        }
        self.columns = self.columns.repaired();
        self
    }
    /// Move a shelf one place up (`-1`) or down (`1`).
    pub fn move_shelf(&mut self, key: &str, step: isize) {
        let Some(at) = self.home_shelves.iter().position(|(k, _)| k == key) else {
            return;
        };
        let to = at as isize + step;
        if to < 0 || to as usize >= self.home_shelves.len() {
            return;
        }
        self.home_shelves.swap(at, to as usize);
    }
    pub fn toggle_pin(&mut self, id: i64) {
        if let Some(at) = self.pinned.iter().position(|p| *p == id) {
            self.pinned.remove(at);
        } else {
            self.pinned.push(id);
        }
    }
    pub fn scale(&self) -> f32 {
        font_scale_for(&self.font_size)
    }
    /// The family the lyrics are set in. Sans is the bundled face; the other two are
    /// what every desktop of that kind carries, and a missing one falls back to Sans.
    pub fn lyrics_family(&self) -> gpui::SharedString {
        let (serif, mono) = if cfg!(windows) {
            ("Georgia", "Consolas")
        } else if cfg!(target_os = "macos") {
            ("Georgia", "Menlo")
        } else {
            ("DejaVu Serif", "DejaVu Sans Mono")
        };
        match self.lyrics_font.as_str() {
            "Serif" => serif.into(),
            "Mono" => mono.into(),
            _ => crate::fonts::FAMILY.into(),
        }
    }
    pub fn lyrics_text_align(&self) -> gpui::TextAlign {
        match self.lyrics_align.as_str() {
            "Center" => gpui::TextAlign::Center,
            "Right" => gpui::TextAlign::Right,
            _ => gpui::TextAlign::Left,
        }
    }
    pub fn compact_playbar(&self) -> bool {
        self.playbar == "Compact"
    }
    pub fn sidebar_right(&self) -> bool {
        self.sidebar_side == "Right"
    }
    /// The lyrics' own size, as a factor of the panel's type.
    pub fn lyrics_scale(&self) -> f32 {
        match self.lyrics_size.as_str() {
            "Small" => 0.82,
            "Large" => 1.22,
            _ => 1.,
        }
    }
}

pub(crate) fn font_scale_for(name: &str) -> f32 {
    match name {
        "Small" => 0.92,
        "Large" => 1.08,
        "Larger" => 1.16,
        _ => 1.,
    }
}

/// The type scale every explicit text size is drawn at, shared with the code that
/// builds rows inside list processors where the app itself is not at hand.
static SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0

pub(crate) fn set_scale(scale: f32) {
    SCALE.store(scale.clamp(0.8, 1.3).to_bits(), Ordering::Relaxed);
}
pub(crate) fn scale() -> f32 {
    f32::from_bits(SCALE.load(Ordering::Relaxed))
}
/// A text size at the listener's type scale.
pub(crate) fn fs(size: f32) -> gpui::Pixels {
    gpui::px((size * scale()).round_ties_even_half())
}

trait HalfPixel {
    fn round_ties_even_half(self) -> f32;
}
impl HalfPixel for f32 {
    /// Sizes land on half pixels, which keeps glyph baselines crisp at 1× and 2×.
    fn round_ties_even_half(self) -> f32 {
        (self * 2.).round() / 2.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_or_odd_file_reads_as_something_drawable() {
        let mut saved = Desktop::default();
        saved.home_shelves = vec![("made".into(), false), ("nonsense".into(), true)];
        saved.library_sort = "Shoe size".into();
        saved.library_filter = "Podcasts".into();
        saved.columns.columns.retain(|c| c.key != "plays");
        saved.columns.columns[0].width = 9000.;
        let mended = saved.repaired();
        assert_eq!(mended.home_shelves[0], ("made".to_string(), false));
        assert_eq!(mended.home_shelves.len(), SHELVES.len());
        assert!(mended.home_shelves.iter().all(|(k, _)| k != "nonsense"));
        assert_eq!(mended.library_sort, "Recents");
        assert!(mended.library_filter.is_empty());
        assert!(mended.columns.columns.iter().any(|c| c.key == "plays"));
        assert_eq!(mended.columns.columns[0].width, COLUMN_MAX);
    }

    #[test]
    fn a_settings_blob_from_before_the_field_existed_loads() {
        let parsed: Desktop = serde_json::from_str(r#"{"playbar":"Compact"}"#).unwrap();
        assert!(parsed.compact_playbar());
        assert_eq!(parsed.lyrics_align, "Left");
        assert_eq!(parsed.columns.columns.len(), COLUMNS.len());
    }

    #[test]
    fn shelves_move_within_bounds() {
        let mut d = Desktop::default();
        d.move_shelf("jump", -1);
        assert_eq!(d.home_shelves[0].0, "jump");
        d.move_shelf("jump", 1);
        assert_eq!(d.home_shelves[1].0, "jump");
        let last = d.home_shelves.last().unwrap().0.clone();
        d.move_shelf(&last, 1);
        assert_eq!(d.home_shelves.last().unwrap().0, last);
    }

    #[test]
    fn a_heading_cycles_up_down_and_off() {
        let mut layout = ColumnsLayout::default();
        layout.press_heading("artist");
        assert_eq!((layout.sort.as_str(), layout.descending), ("artist", false));
        layout.press_heading("artist");
        assert!(layout.descending);
        layout.press_heading("artist");
        assert!(layout.sort.is_empty());
    }

    #[test]
    fn columns_reorder_and_the_title_never_hides() {
        let mut layout = ColumnsLayout::default();
        layout.move_column(1, 3);
        assert_eq!(layout.columns[3].key, "title");
        layout.columns[3].shown = false;
        let layout = layout.repaired();
        assert!(layout.columns.iter().find(|c| c.key == "title").unwrap().shown);
        layout.clone().move_column(0, 99); // out of range is ignored
    }

    #[test]
    fn pins_toggle() {
        let mut d = Desktop::default();
        d.toggle_pin(3);
        d.toggle_pin(5);
        assert_eq!(d.pinned, vec![3, 5]);
        d.toggle_pin(3);
        assert_eq!(d.pinned, vec![5]);
    }

    #[test]
    fn type_sizes_follow_the_scale() {
        set_scale(1.);
        assert_eq!(fs(14.), gpui::px(14.));
        set_scale(1.16);
        assert_eq!(fs(14.), gpui::px(16.));
        set_scale(1.);
    }
}
