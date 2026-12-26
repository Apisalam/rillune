//! What the Columns design keeps: its columns, its order, its light or dark, and its own
//! layout, a tree of splits that the listener cuts, swaps, sizes and empties as they like.
//!
//! It is the same data the full window writes, read from and written back to the `columns`
//! part of the state it calls `desktop`, so a layout made in either opens in both. Whatever
//! else that state holds is left as it was found.

use rillune_core::store::Store;
use serde::{Deserialize, Serialize};

/// The columns there are, by key, with their heading and starting width.
pub(crate) const COLUMNS: [(&str, &str, f32); 11] = [
    ("index", "#", 44.),
    ("title", "Title", 240.),
    ("artist", "Artist", 150.),
    ("album", "Album", 150.),
    ("duration", "Length", 58.),
    ("codec", "Codec", 56.),
    ("bitrate", "Bitrate", 84.),
    ("rate", "Rate", 70.),
    ("plays", "Plays", 50.),
    ("added", "Added", 88.),
    ("source", "Source", 96.),
];
pub(crate) const COLUMN_MIN: f32 = 36.;
pub(crate) const COLUMN_MAX: f32 = 640.;

pub(crate) fn heading(key: &str) -> &'static str {
    COLUMNS.iter().find(|(k, _, _)| *k == key).map_or("", |(_, h, _)| *h)
}
/// Numbers stand at the right of their column.
pub(crate) fn at_the_right(key: &str) -> bool {
    matches!(key, "duration" | "bitrate" | "rate" | "plays" | "index")
}
/// What is written more quietly than the song itself.
pub(crate) fn quiet(key: &str) -> bool {
    matches!(key, "codec" | "bitrate" | "rate" | "added" | "source" | "plays")
}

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
    pub tree: Node,
    pub dark: bool,
    /// Which facet is open: Genre, Artist or Album.
    pub facet: String,
}
impl Default for ColumnsLayout {
    fn default() -> Self {
        Self {
            columns: COLUMNS
                .iter()
                .map(|(key, _, width)| Column { key: (*key).into(), width: *width, shown: !matches!(*key, "rate" | "added") })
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
    /// The saved layout with any column a newer version added put back at the end, and any
    /// it no longer knows dropped, so an old layout never hides a column for good or names
    /// one that cannot be drawn.
    pub fn repaired(mut self) -> Self {
        self.columns.retain(|c| COLUMNS.iter().any(|(key, _, _)| *key == c.key));
        let mut seen = std::collections::HashSet::new();
        self.columns.retain(|c| seen.insert(c.key.clone()));
        for (key, _, width) in COLUMNS {
            if !self.columns.iter().any(|c| c.key == key) {
                self.columns.push(Column { key: key.into(), width, shown: true });
            }
        }
        for column in &mut self.columns {
            column.width = column.width.clamp(COLUMN_MIN, COLUMN_MAX);
        }
        self.tree = self.tree.repaired();
        if !matches!(self.facet.as_str(), "Genre" | "Artist" | "Album") {
            self.facet = "Artist".into();
        }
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
    /// Show or hide a column; the title always shows.
    pub fn turn(&mut self, key: &str) {
        if let Some(column) = self.columns.iter_mut().find(|c| c.key == key && c.key != "title") {
            column.shown = !column.shown;
        }
    }
    /// Pressing a heading sorts by it; pressing it again turns the order round, and a third
    /// press goes back to the page's own order.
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
    /// Which column stands at `x` of the header, by its place among all of them.
    pub fn column_at(&self, x: f32) -> Option<usize> {
        let mut left = 0.;
        for (i, column) in self.columns.iter().enumerate().filter(|(_, c)| c.shown) {
            left += column.width;
            if x < left {
                return Some(i);
            }
        }
        None
    }
}

/// The state both windows keep it in, and the part of that which is ours.
const KEPT: &str = "desktop";
const PART: &str = "columns";

pub(crate) fn load(store: &Store) -> ColumnsLayout {
    let whole: serde_json::Value = store.state(KEPT).unwrap_or_default();
    whole.get(PART).cloned().and_then(|part| serde_json::from_value::<ColumnsLayout>(part).ok()).unwrap_or_default().repaired()
}
pub(crate) fn save(store: &Store, layout: &ColumnsLayout) {
    let mut whole: serde_json::Value = store.state(KEPT).unwrap_or_default();
    if !whole.is_object() {
        whole = serde_json::Value::Object(Default::default());
    }
    if let Ok(part) = serde_json::to_value(layout) {
        whole[PART] = part;
        let _ = store.save_state(KEPT, &whole);
    }
}

// ------------------------------------------------------------------ the panels

/// The panels there are, by the name they are saved under.
pub(crate) const PANELS: [(&str, &str, &str); 7] = [
    ("playlist", "Playlist", "queue"),
    ("tree", "Library tree", "files"),
    ("art", "Album art", "albums"),
    ("lyrics", "Lyrics", "words"),
    ("spectrum", "Spectrum", "equalizer"),
    ("properties", "Properties", "info"),
    ("next", "Up next", "playlists"),
];
const DEEPEST: usize = 7;
/// The bar between two halves.
pub(crate) const SPLIT: f32 = 5.;

/// A panel, or two halves with a bar between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Node {
    Panel(String),
    Split { down: bool, at: f32, first: Box<Node>, second: Box<Node> },
}
/// Where a node is: which half at every split on the way to it.
pub(crate) type Path = Vec<bool>;

fn panel(name: &str) -> Node {
    Node::Panel(name.into())
}
fn split(down: bool, at: f32, first: Node, second: Node) -> Node {
    Node::Split { down, at, first: Box::new(first), second: Box::new(second) }
}
impl Default for Node {
    fn default() -> Self {
        presets()[0].1.clone()
    }
}
/// The layouts to start from.
pub(crate) fn presets() -> [(&'static str, Node); 4] {
    let side = split(true, 0.42, panel("art"), split(true, 0.25, panel("spectrum"), panel("lyrics")));
    [
        ("Studio", split(false, 0.17, panel("tree"), split(false, 0.74, panel("playlist"), side))),
        ("Album list", split(false, 0.2, panel("tree"), panel("playlist"))),
        ("Listening", split(false, 0.5, split(true, 0.72, panel("art"), panel("spectrum")), split(true, 0.5, panel("lyrics"), panel("playlist")))),
        ("Minimal", panel("playlist")),
    ]
}

/// A rectangle of the window's middle, in whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
/// The tree laid out: every panel with its room, and every bar with the room its split has.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Laid {
    pub panels: Vec<(Path, String, Area)>,
    pub bars: Vec<(Path, bool, Area, Area)>,
}

impl Node {
    pub fn get(&self, path: &[bool]) -> Option<&Node> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (Some((second, rest)), Node::Split { first, second: other, .. }) => if *second { other } else { first }.get(rest),
            _ => None,
        }
    }
    fn get_mut(&mut self, path: &[bool]) -> Option<&mut Node> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (Some((second, rest)), Node::Split { first, second: other, .. }) => if *second { other } else { first }.get_mut(rest),
            _ => None,
        }
    }
    pub fn holds(&self, name: &str) -> bool {
        match self {
            Node::Panel(p) => p == name,
            Node::Split { first, second, .. } => first.holds(name) || second.holds(name),
        }
    }
    /// Cut a panel in two; the new half starts as the first kind not on show yet.
    pub fn cut(&mut self, path: &[bool], down: bool) -> bool {
        if path.len() >= DEEPEST {
            return false;
        }
        let fresh = PANELS.iter().find(|(n, ..)| !self.holds(n)).map_or("properties", |(n, ..)| n);
        match self.get_mut(path) {
            Some(node @ Node::Panel(_)) => {
                let old = node.clone();
                *node = split(down, 0.5, old, panel(fresh));
                true
            }
            _ => false,
        }
    }
    /// Take a panel away; its neighbour takes the room. The last one stays.
    pub fn remove(&mut self, path: &[bool]) -> bool {
        let Some((gone, above)) = path.split_last() else { return false };
        match self.get_mut(above) {
            Some(node @ Node::Split { .. }) => {
                let Node::Split { first, second, .. } = node.clone() else { return false };
                *node = if *gone { *first } else { *second };
                true
            }
            _ => false,
        }
    }
    pub fn set(&mut self, path: &[bool], name: &str) {
        if let Some(node @ Node::Panel(_)) = self.get_mut(path) {
            *node = panel(name);
        }
    }
    pub fn swap(&mut self, a: &[bool], b: &[bool]) {
        let (Some(Node::Panel(x)), Some(Node::Panel(y))) = (self.get(a).cloned(), self.get(b).cloned()) else { return };
        self.set(a, &y);
        self.set(b, &x);
    }
    pub fn size(&mut self, path: &[bool], share: f32) {
        if let Some(Node::Split { at, .. }) = self.get_mut(path) {
            *at = share.clamp(0.06, 0.94);
        }
    }
    fn depth(&self) -> usize {
        match self {
            Node::Panel(_) => 0,
            Node::Split { first, second, .. } => 1 + first.depth().max(second.depth()),
        }
    }
    /// A saved or pasted layout, made one that can be drawn: known panels, shares that leave
    /// both halves some room, no deeper than the editor itself goes, and the playlist
    /// somewhere, for a player that lists nothing is no use.
    pub fn repaired(mut self) -> Self {
        fn mend(node: &mut Node) {
            match node {
                Node::Panel(name) if !PANELS.iter().any(|(n, ..)| n == name) => *node = panel("properties"),
                Node::Panel(_) => {}
                Node::Split { at, first, second, .. } => {
                    *at = if at.is_finite() { at.clamp(0.06, 0.94) } else { 0.5 };
                    mend(first);
                    mend(second);
                }
            }
        }
        if self.depth() > DEEPEST {
            return Self::default();
        }
        mend(&mut self);
        if !self.holds("playlist") {
            self = split(false, 0.6, panel("playlist"), self);
        }
        self
    }
    /// Every panel and every bar in a room of this size, on whole pixels.
    pub fn laid(&self, w: f32, h: f32) -> Laid {
        fn go(node: &Node, path: Path, room: Area, out: &mut Laid) {
            match node {
                Node::Panel(name) => out.panels.push((path, name.clone(), room)),
                Node::Split { down, at, first, second } => {
                    let long = if *down { room.h } else { room.w };
                    let one = ((long - SPLIT).max(0.) * at).round();
                    let two = (long - SPLIT - one).max(0.);
                    let part = |from: f32, size: f32| if *down { Area { y: room.y + from, h: size, ..room } } else { Area { x: room.x + from, w: size, ..room } };
                    let step = |second: bool| path.iter().copied().chain([second]).collect::<Path>();
                    out.bars.push((path.clone(), *down, part(one, SPLIT), room));
                    go(first, step(false), part(0., one), out);
                    go(second, step(true), part(one + SPLIT, two), out);
                }
            }
        }
        let mut out = Laid::default();
        go(self, Vec::new(), Area { x: 0., y: 0., w: w.max(0.).round(), h: h.max(0.).round() }, &mut out);
        out
    }
}

/// What the editor keeps while it is open.
#[derive(Default)]
pub(crate) struct Editor {
    pub editing: bool,
    pub chosen: Path,
    undo: Vec<Node>,
}
impl Editor {
    /// Change the tree, keeping what it was for Undo. Whether it is another one now.
    pub fn change(&mut self, tree: &mut Node, change: impl FnOnce(&mut Node)) -> bool {
        let before = tree.clone();
        change(tree);
        *tree = std::mem::take(tree).repaired();
        let other = *tree != before;
        if other {
            self.undo.push(before);
            let over = self.undo.len().saturating_sub(50);
            self.undo.drain(..over);
        }
        if !matches!(tree.get(&self.chosen), Some(Node::Panel(_))) {
            self.chosen.clear();
        }
        other
    }
    pub fn undo(&mut self, tree: &mut Node) -> bool {
        let Some(before) = self.undo.pop() else { return false };
        *tree = before;
        self.chosen.clear();
        true
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_are_cut_swapped_and_taken_away() {
        let mut tree = panel("playlist");
        assert!(!tree.remove(&[]), "the last panel stays");
        assert!(tree.cut(&[], false) && tree.cut(&[true], true));
        assert_eq!(tree.get(&[true, false]), Some(&panel("tree")));
        assert!(!tree.cut(&[true], true), "a split is not a panel");
        tree.swap(&[false], &[true, true]);
        assert_eq!(tree.get(&[true, true]), Some(&panel("playlist")));
        assert!(tree.remove(&[true, false]));
        assert_eq!(tree.get(&[true]), Some(&panel("playlist")));
        tree.size(&[], 2.);
        assert!(matches!(tree, Node::Split { at, .. } if at == 0.94));
        let mut deep = panel("playlist");
        let mut path = Vec::new();
        while deep.cut(&path, false) {
            path.push(true);
        }
        assert_eq!(path.len(), super::DEEPEST);
        assert_eq!(deep.clone().repaired(), deep);
    }

    #[test]
    fn a_saved_layout_is_made_one_that_can_be_drawn() {
        for (_, tree) in presets() {
            let text = serde_json::to_string(&tree).unwrap();
            assert_eq!(serde_json::from_str::<Node>(&text).unwrap().repaired(), tree);
        }
        let odd = split(false, f32::NAN, panel("a toaster"), panel("art")).repaired();
        assert!(odd.holds("playlist") && odd.holds("art") && !odd.holds("a toaster"));
        let mut tower = panel("playlist");
        for _ in 0..40 {
            tower = split(true, 0.5, tower, panel("art"));
        }
        assert_eq!(tower.repaired(), Node::default());
        assert!(PANELS.iter().all(|(n, ..)| !n.is_empty()));
    }

    #[test]
    fn panels_and_bars_fill_the_room_and_nothing_overlaps() {
        for (name, tree) in presets() {
            for (w, h) in [(1440., 800.), (801., 443.), (13., 7.)] {
                let laid = tree.laid(w, h);
                assert_eq!(laid.panels.len(), laid.bars.len() + 1, "{name}");
                let area: f32 = laid.panels.iter().map(|(_, _, a)| a.w * a.h).chain(laid.bars.iter().map(|(_, _, a, _)| a.w * a.h)).sum();
                if w > 100. {
                    assert_eq!(area, w * h, "{name} in {w} by {h}");
                }
                for (_, _, a) in &laid.panels {
                    assert!(a.w >= 0. && a.h >= 0. && a.x.fract() == 0. && a.y.fract() == 0.);
                }
            }
        }
        let laid = presets()[1].1.laid(1005., 500.);
        assert_eq!(laid.panels[0].2, Area { x: 0., y: 0., w: 200., h: 500. });
        assert_eq!(laid.panels[1].2, Area { x: 205., y: 0., w: 800., h: 500. });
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
        layout.turn("title");
        assert!(layout.columns[3].shown);
        layout.columns[3].shown = false;
        let mut layout = layout.repaired();
        assert!(layout.columns.iter().find(|c| c.key == "title").unwrap().shown);
        layout.move_column(0, 99); // out of range is ignored
        layout.turn("rate");
        assert!(layout.columns.iter().find(|c| c.key == "rate").unwrap().shown);
        layout.resize("rate", 4.);
        assert_eq!(layout.columns.iter().find(|c| c.key == "rate").unwrap().width, COLUMN_MIN);
    }

    #[test]
    fn a_place_in_the_header_is_a_column_and_hidden_ones_take_no_room() {
        let layout = ColumnsLayout::default();
        assert_eq!(layout.column_at(10.), Some(0));
        assert_eq!(layout.column_at(44.), Some(1));
        // Rate is hidden, so Plays comes right after Bitrate.
        let upto: f32 = layout.columns.iter().take(7).map(|c| c.width).sum();
        assert_eq!(layout.columns[layout.column_at(upto + 1.).unwrap()].key, "plays");
        assert_eq!(layout.column_at(5000.), None);
    }

    /// What the full window wrote opens here, and what it keeps beside it is still there
    /// after this one has saved.
    #[test]
    fn a_layout_of_the_full_window_loads_and_the_rest_of_its_state_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("rillune-columns-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir.join("library.sqlite")).unwrap();
        assert_eq!(load(&store), ColumnsLayout::default(), "nothing kept yet");
        let written: serde_json::Value = serde_json::from_str(
            r#"{"font_size":"Large","pinned":[3,5],"playbar":"Compact","something_newer":{"a":1},
                "columns":{"columns":[{"key":"title","width":312.5,"shown":true},{"key":"plays","width":9000,"shown":false},{"key":"gone","width":50,"shown":true}],
                "sort":"artist","descending":true,"grouped":false,"dark":false,"facet":"Album",
                "tree":{"split":{"down":true,"at":0.3,"first":{"panel":"lyrics"},"second":{"panel":"playlist"}}}}}"#,
        )
        .unwrap();
        store.save_state(KEPT, &written).unwrap();
        let mut layout = load(&store);
        assert_eq!((layout.sort.as_str(), layout.descending, layout.grouped, layout.dark, layout.facet.as_str()), ("artist", true, false, false, "Album"));
        assert_eq!(layout.tree, split(true, 0.3, panel("lyrics"), panel("playlist")));
        assert_eq!((layout.columns[0].width, layout.columns[1].width, layout.columns[1].shown), (312.5, COLUMN_MAX, false));
        assert_eq!(layout.columns.len(), COLUMNS.len());
        layout.dark = true;
        save(&store, &layout);
        let after: serde_json::Value = store.state(KEPT).unwrap();
        for key in ["font_size", "pinned", "playbar", "something_newer"] {
            assert_eq!(after[key], written[key], "{key}");
        }
        assert_eq!(load(&store), layout);
        // Something unreadable is not a reason to have no window.
        store.save_state(KEPT, &serde_json::json!({"columns": {"columns": "nonsense"}})).unwrap();
        assert_eq!(load(&store), ColumnsLayout::default());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_was_changed_can_be_taken_back() {
        let mut tree = Node::default();
        let first = tree.clone();
        let mut editor = Editor { chosen: vec![true, false], ..Editor::default() };
        assert!(editor.change(&mut tree, |t| {
            t.remove(&[true, false]);
        }));
        assert!(tree.holds("playlist"), "the list comes back if it is taken away");
        assert!(!editor.change(&mut tree, |_| {}), "nothing changed, nothing to take back");
        assert!(editor.undo(&mut tree) && tree == first && editor.chosen.is_empty());
        assert!(!editor.can_undo() && !editor.undo(&mut tree));
    }
}
