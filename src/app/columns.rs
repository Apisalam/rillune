//! The Columns skin: a catalogue player in the manner of the classic desktop
//! players that list a whole collection as a table.
//!
//! - A toolbar with the transport, the seek bar, the volume, the playback order, a
//!   spectrum with a peak meter, and the search box.
//! - Playlist tabs: the collection, liked songs, the queue, the history and every
//!   playlist.
//! - A facets panel: Genre, Artist or Album as a tree, with a filter box; picking a
//!   value narrows the list.
//! - The list: songs grouped under album headers that carry the cover, in columns
//!   that can be resized (drag a heading's edge), moved (drag a heading) and sorted
//!   (press a heading: up, down, off). Click, Ctrl-click and Shift-click select;
//!   the arrows, Page Up/Down, Home and End move; Enter plays.
//! - A properties panel with what is known about the song, technical details first.
//! - A status bar, and a light and a dark variant.
//!
//! The layout (columns, widths, order, sort, panels, variant) is saved with the
//! desktop's own preferences.

use super::desktop::{COLUMNS, Column};
use super::row_menu::{RowPlace, row_actions, row_icon, row_label, row_offers};
use super::*;
use gpui_component::menu::ContextMenuExt;
use gpui_component::tooltip::Tooltip;
use std::collections::{BTreeSet, HashSet};

const ROW: f32 = 24.;
/// The window widths from which the toolbar shows its meters, its playback order and
/// its clock.
const COLUMNS_METERS_AT: f32 = 1320.;
const COLUMNS_ORDER_AT: f32 = 1140.;
const COLUMNS_CLOCK_AT: f32 = 940.;
/// Under this the volume and the search box are shorter, so the toolbar still fits.
const COLUMNS_ROOM_AT: f32 = 880.;
const HEADER: f32 = 54.;
const HEADER_ART: f32 = 40.;

/// The skin's colours, light and dark.
#[derive(Clone, Copy)]
pub(super) struct Pal {
    pub bg: Hsla,
    pub panel: Hsla,
    pub lowest: Hsla,
    pub raised: Hsla,
    pub border: Hsla,
    pub grid: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub select: Hsla,
    pub select_fg: Hsla,
    pub alt: Hsla,
    pub head: Hsla,
}
impl Pal {
    pub fn light() -> Self {
        Self {
            bg: rgb(0xeef0f3).into(),
            panel: rgb(0xe6e9ed).into(),
            lowest: rgb(0xffffff).into(),
            raised: rgb(0xdde3eb).into(),
            border: rgb(0xc9ced6).into(),
            grid: rgb(0xedf0f3).into(),
            fg: rgb(0x16191d).into(),
            muted: rgb(0x5d6570).into(),
            accent: rgb(0x2463d1).into(),
            on_accent: rgb(0xffffff).into(),
            select: rgb(0xcfe0fb).into(),
            select_fg: rgb(0x0a1b3d).into(),
            alt: rgb(0xf7f8fa).into(),
            head: rgb(0xf3f5f7).into(),
        }
    }
    pub fn dark() -> Self {
        Self {
            bg: rgb(0x15181d).into(),
            panel: rgb(0x1a1e24).into(),
            lowest: rgb(0x101216).into(),
            raised: rgb(0x262a31).into(),
            border: rgb(0x2a2f38).into(),
            grid: rgb(0x191c21).into(),
            fg: rgb(0xdfe2e8).into(),
            muted: rgb(0x9aa1ab).into(),
            accent: rgb(0xb69df8).into(),
            on_accent: rgb(0x1b1240).into(),
            select: rgb(0x2b2560).into(),
            select_fg: rgb(0xffffff).into(),
            alt: rgb(0x13161a).into(),
            head: rgb(0x1a1e24).into(),
        }
    }
}

/// What narrows the list: any of a genre, an artist and a record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Facet {
    pub genre: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}
impl Facet {
    fn is_empty(&self) -> bool {
        self.genre.is_none() && self.artist.is_none() && self.album.is_none()
    }
}

/// One line of the list: an album header, or a song by its place in the source.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    Header {
        album: String,
        artist: String,
        first: usize,
        count: usize,
        seconds: f64,
    },
    Song(usize),
}

/// The list as it is drawn, with the songs in the order they are read.
#[derive(Clone, Debug, Default)]
pub(super) struct Built {
    pub entries: Vec<Entry>,
    /// Song indices in display order.
    pub order: Vec<usize>,
    /// Where each song index is among the entries.
    pub entry_of: HashMap<usize, usize>,
}

/// The genre a song is filed under, or the word for none.
pub(super) const NO_GENRE: &str = "(no genre)";

fn sort_key_text(key: &str, t: &Track) -> String {
    match key {
        "title" => t.title.to_lowercase(),
        "artist" => t.artist.to_lowercase(),
        "album" => t.album.to_lowercase(),
        "codec" => t.codec.to_lowercase(),
        "source" => t.source.to_lowercase(),
        _ => String::new(),
    }
}
fn sort_key_number(key: &str, t: &Track, plays: u32) -> f64 {
    match key {
        "duration" => t.duration,
        "bitrate" => f64::from(kbps(t.bitrate)),
        "rate" => f64::from(t.sample_rate),
        "plays" => f64::from(plays),
        "added" => t.modified as f64,
        _ => 0.,
    }
}

/// A bitrate in kbps whether the service gave bits or kilobits.
pub(super) fn kbps(bitrate: u32) -> u32 {
    if bitrate >= 10_000 { bitrate / 1000 } else { bitrate }
}

/// Whether a song is by an artist: by them alone, or by them among others.
fn by(t: &Track, artist: &str) -> bool {
    t.artist.trim() == artist || t.credits.iter().any(|c| c.name.trim() == artist)
}

/// Build the list: filter by the facet, sort by the column asked for, and group
/// consecutive songs of one record under a header.
pub(super) fn build(
    tracks: &[Track],
    facet: &Facet,
    sort: &str,
    descending: bool,
    grouped: bool,
    genre: &dyn Fn(&Track) -> String,
    plays: &dyn Fn(&Track) -> u32,
) -> Built {
    let mut order: Vec<usize> = (0..tracks.len())
        .filter(|&i| {
            let t = &tracks[i];
            facet.genre.as_ref().is_none_or(|g| genre(t) == *g)
                && facet.artist.as_ref().is_none_or(|a| by(t, a))
                && facet.album.as_ref().is_none_or(|a| t.album.trim() == a)
        })
        .collect();
    if !sort.is_empty() && sort != "index" {
        let textual = matches!(sort, "title" | "artist" | "album" | "codec" | "source");
        order.sort_by(|&a, &b| {
            let (ta, tb) = (&tracks[a], &tracks[b]);
            let ordering = if textual {
                sort_key_text(sort, ta).cmp(&sort_key_text(sort, tb))
            } else {
                sort_key_number(sort, ta, plays(ta)).total_cmp(&sort_key_number(sort, tb, plays(tb)))
            };
            // Within one artist or record the songs keep their own order.
            ordering.then_with(|| a.cmp(&b))
        });
        if descending {
            order.reverse();
        }
    }
    let mut built = Built {
        order: order.clone(),
        ..Built::default()
    };
    let mut at = 0;
    while at < order.len() {
        let first = &tracks[order[at]];
        let mut end = at + 1;
        if grouped {
            while end < order.len() {
                let next = &tracks[order[end]];
                if next.album.trim() != first.album.trim() || next.artist.trim() != first.artist.trim() {
                    break;
                }
                end += 1;
            }
        }
        // A record of one song gets no header: in a streamed library nearly every song
        // is its own "record", and a header over each would bury the list.
        if grouped && end - at >= 2 {
            built.entries.push(Entry::Header {
                album: first.album.trim().to_string(),
                artist: first.artist.trim().to_string(),
                first: order[at],
                count: end - at,
                seconds: order[at..end].iter().map(|&i| tracks[i].duration.max(0.)).sum(),
            });
        }
        for &index in &order[at..end] {
            built.entry_of.insert(index, built.entries.len());
            built.entries.push(Entry::Song(index));
        }
        at = end;
    }
    built
}

/// One row of the facets tree.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FacetRow {
    pub depth: u8,
    pub label: String,
    pub count: usize,
    pub facet: Facet,
    /// The key that opens and closes it, when it has children.
    pub branch: Option<String>,
    pub open: bool,
}

/// The facets tree for a mode: Genre (genres, then their artists), Artist
/// (artists, then their records) or Album (records). The filter keeps the values
/// whose name holds it, and a branch whose child matches.
pub(super) fn facet_tree(
    tracks: &[Track],
    mode: &str,
    filter: &str,
    open: &HashSet<String>,
    genre: &dyn Fn(&Track) -> String,
) -> Vec<FacetRow> {
    let filter = filter.trim().to_lowercase();
    let top_of = |t: &Track| -> String {
        match mode {
            "Genre" => genre(t),
            "Album" => t.album.trim().to_string(),
            _ => t.artist.trim().to_string(),
        }
    };
    let child_of = |t: &Track| -> Option<String> {
        match mode {
            "Genre" => Some(t.artist.trim().to_string()),
            "Artist" => Some(t.album.trim().to_string()),
            _ => None,
        }
    };
    let mut tops: std::collections::BTreeMap<String, (usize, std::collections::BTreeMap<String, usize>)> =
        Default::default();
    for t in tracks {
        let top = top_of(t);
        if top.is_empty() {
            continue;
        }
        let entry = tops.entry(top).or_default();
        entry.0 += 1;
        if let Some(child) = child_of(t).filter(|c| !c.is_empty()) {
            *entry.1.entry(child).or_default() += 1;
        }
    }
    let mut rows = vec![FacetRow {
        depth: 0,
        label: "All".into(),
        count: tracks.len(),
        facet: Facet::default(),
        branch: None,
        open: false,
    }];
    let mut sorted: Vec<_> = tops.into_iter().collect();
    sorted.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (top, (count, children)) in sorted {
        let matches_top = filter.is_empty() || top.to_lowercase().contains(&filter);
        let kids: Vec<(String, usize)> = children
            .into_iter()
            .filter(|(child, _)| matches_top || child.to_lowercase().contains(&filter))
            .collect();
        if !matches_top && kids.is_empty() {
            continue;
        }
        let branch = (!kids.is_empty()).then(|| format!("{mode}\u{1}{top}"));
        let is_open = branch.as_ref().is_some_and(|b| open.contains(b)) || (!filter.is_empty() && !matches_top);
        let facet = match mode {
            "Genre" => Facet { genre: Some(top.clone()), ..Facet::default() },
            "Album" => Facet { album: Some(top.clone()), ..Facet::default() },
            _ => Facet { artist: Some(top.clone()), ..Facet::default() },
        };
        rows.push(FacetRow {
            depth: 0,
            label: top.clone(),
            count,
            facet: facet.clone(),
            branch,
            open: is_open,
        });
        if is_open {
            let mut kids = kids;
            kids.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
            for (child, n) in kids {
                let mut nested = facet.clone();
                if mode == "Genre" {
                    nested.artist = Some(child.clone());
                } else {
                    nested.album = Some(child.clone());
                }
                rows.push(FacetRow {
                    depth: 1,
                    label: child,
                    count: n,
                    facet: nested,
                    branch: None,
                    open: false,
                });
            }
        }
    }
    rows
}

/// A Unix time as a date, `2026-11-28`.
pub(super) fn date(seconds: u64) -> String {
    rillune_core::stats::date(seconds)
}

/// The words in one cell.
pub(super) fn cell_text(key: &str, t: &Track, number: usize, plays: u32) -> String {
    match key {
        "index" => number.to_string(),
        "title" => t.title.clone(),
        "artist" => t.artist.clone(),
        "album" => t.album.clone(),
        "duration" if t.duration > 0. => clock(t.duration),
        "codec" => t.codec.to_uppercase(),
        "bitrate" if t.bitrate > 0 => format!("{} kbps", kbps(t.bitrate)),
        "rate" if t.sample_rate > 0 => format!("{:.1} kHz", f64::from(t.sample_rate) / 1000.),
        "plays" if plays > 0 => plays.to_string(),
        "added" => date(t.modified),
        "source" => t.source.clone(),
        _ => String::new(),
    }
}

/// What the skin keeps between frames.
pub(super) struct ColumnsState {
    pub list: ListState,
    cache: RefCell<(u64, std::rc::Rc<Built>)>,
    /// The page the list was last made for.
    list_of: RefCell<String>,
    /// Song indices that are selected, the one the keyboard is on, and where a
    /// Shift-selection started.
    pub selected: BTreeSet<usize>,
    pub cursor: Option<usize>,
    pub anchor: Option<usize>,
    /// What the selection belongs to, so a new list starts with nothing selected.
    selection_for: u64,
    pub facet: Facet,
    pub open: HashSet<String>,
    pub filter: Entity<InputState>,
    pub focus: FocusHandle,
    /// The whole catalogue, for the collection tab, and the library size it was read at.
    catalogue: RefCell<(usize, std::rc::Rc<Vec<Track>>)>,
    /// Play counts from the history, and the library size they were read at.
    plays: RefCell<std::rc::Rc<HashMap<String, u32>>>,
    pub plays_at: std::cell::Cell<Option<usize>>,
    /// Genres read from the tags of local files, by path.
    pub genres: HashMap<String, String>,
    genre_asked: HashSet<String>,
    genre_out: mpsc::Sender<Vec<String>>,
    pub genre_in: mpsc::Receiver<(String, String)>,
    _filter_watch: Subscription,
}
use std::cell::RefCell;

impl ColumnsState {
    pub fn new(window: &mut Window, cx: &mut Context<PlayerApp>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
        let watch = cx.observe(&filter, |_, _, cx| cx.notify());
        let (genre_out, asked) = mpsc::channel::<Vec<String>>();
        let (answer, genre_in) = mpsc::channel::<(String, String)>();
        // Genres are not in the catalogue, so a local file's tag is read when the
        // Genre facet is first opened, one file after another on a thread of its own.
        let _ = std::thread::Builder::new().name("columns-genres".into()).spawn(move || {
            while let Ok(paths) = asked.recv() {
                for path in paths {
                    use lofty::{file::TaggedFileExt, tag::Accessor};
                    let genre = lofty::read_from_path(&path)
                        .ok()
                        .and_then(|f| {
                            f.primary_tag()
                                .or_else(|| f.first_tag())
                                .and_then(|t| t.genre().map(|g| g.trim().to_string()))
                        })
                        .filter(|g| !g.is_empty())
                        .unwrap_or_else(|| NO_GENRE.to_string());
                    if answer.send((path, genre)).is_err() {
                        return;
                    }
                }
            }
        });
        Self {
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            cache: RefCell::new((u64::MAX, std::rc::Rc::new(Built::default()))),
            list_of: RefCell::default(),
            selected: BTreeSet::new(),
            cursor: None,
            anchor: None,
            selection_for: 0,
            facet: Facet::default(),
            open: HashSet::new(),
            filter,
            focus: cx.focus_handle(),
            catalogue: RefCell::new((usize::MAX, std::rc::Rc::new(Vec::new()))),
            plays: RefCell::new(std::rc::Rc::new(HashMap::new())),
            plays_at: std::cell::Cell::new(None),
            genres: HashMap::new(),
            genre_asked: HashSet::new(),
            genre_out,
            genre_in,
            _filter_watch: watch,
        }
    }
}

/// The value a heading's edge carries while it is dragged to resize a column.
#[derive(Clone)]
struct ColumnEdge {
    key: String,
}
/// The value a heading carries while it is dragged to a new place.
#[derive(Clone)]
struct ColumnMove {
    from: usize,
    label: String,
}
impl Render for ColumnMove {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(3.))
            .rounded(px(3.))
            .bg(black().opacity(0.7))
            .text_color(white())
            .text_size(px(12.))
            .child(self.label.clone())
    }
}

impl PlayerApp {
    pub(super) fn col_pal(&self) -> Pal {
        if self.desktop.columns.dark { Pal::dark() } else { Pal::light() }
    }

    /// Every song in the library, read a page at a time (a page holds at most 500).
    pub(super) fn all_songs(&self, kind: &str) -> Vec<Track> {
        let mut out = Vec::new();
        loop {
            let page = self
                .store
                .page("", kind, "Title", out.len(), 500)
                .unwrap_or_default();
            let short = page.len() < 500;
            out.extend(page);
            if short || out.len() >= 50_000 {
                break;
            }
        }
        out
    }

    /// The songs the tab on show lists.
    fn columns_source(&self) -> std::rc::Rc<Vec<Track>> {
        // The play counts are read with the collection, and on any tab opened first.
        if self.columns.plays_at.get() != Some(self.count) {
            self.columns.plays_at.set(Some(self.count));
            let heard = super::stats::history(&self.data.join("library.sqlite"));
            *self.columns.plays.borrow_mut() = std::rc::Rc::new(heard.into_iter().map(|(id, h)| (id, h.count)).collect());
        }
        match self.page {
            // A page of a service lists its songs, as many as were asked for.
            Page::Remote(_) => {
                let songs = self.remote.iter().flat_map(|p| p.tracks.iter().take(self.remote_songs.shown));
                std::rc::Rc::new(songs.cloned().collect())
            }
            Page::Library | Page::Home | Page::Artists | Page::Albums => {
                let mut cached = self.columns.catalogue.borrow_mut();
                if cached.0 != self.count {
                    *cached = (self.count, std::rc::Rc::new(self.all_songs("")));
                }
                cached.1.clone()
            }
            Page::Queue => std::rc::Rc::new(self.state.queue.tracks.clone()),
            Page::Search => std::rc::Rc::new(self.results.clone()),
            _ => std::rc::Rc::new(self.rows.clone()),
        }
    }

    fn col_plays(&self, track: &Track) -> u32 {
        self.columns
            .plays
            .borrow()
            .get(&track.id)
            .copied()
            .unwrap_or(track.plays)
    }

    fn col_genre(&self, track: &Track) -> String {
        self.columns
            .genres
            .get(&track.location)
            .cloned()
            .unwrap_or_else(|| NO_GENRE.to_string())
    }

    /// Ask for the genre tags of the local files in the source, once each.
    pub(super) fn request_genres(&mut self, tracks: &[Track]) {
        let wanted: Vec<String> = tracks
            .iter()
            .filter(|t| t.source == "Local" && !t.location.is_empty())
            .map(|t| t.location.clone())
            .filter(|l| !self.columns.genre_asked.contains(l))
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.columns.genre_asked.extend(wanted.iter().cloned());
        let _ = self.columns.genre_out.send(wanted);
    }

    /// A song was liked or blocked: the collection and the search results the tabs list
    /// hold copies of their own, which would otherwise say what it was before.
    pub(super) fn columns_touch(&mut self, track: &Track) {
        for t in self.results.iter_mut().filter(|t| t.id == track.id) {
            (t.liked, t.blocked) = (track.liked, track.blocked);
        }
        let mut cached = self.columns.catalogue.borrow_mut();
        if let Some(at) = cached.1.iter().position(|t| t.id == track.id) {
            let t = &mut std::rc::Rc::make_mut(&mut cached.1)[at];
            (t.liked, t.blocked) = (track.liked, track.blocked);
        }
    }

    /// Take the genres that have been read. True when the list must be drawn again.
    pub(super) fn genres_arrived(&mut self) -> bool {
        let mut changed = false;
        while let Ok((path, genre)) = self.columns.genre_in.try_recv() {
            self.columns.genres.insert(path, genre);
            changed = true;
        }
        changed
    }

    /// The list as drawn, rebuilt only when what it is made from changes.
    fn columns_built(&self, tracks: &[Track]) -> std::rc::Rc<Built> {
        use std::hash::{Hash, Hasher};
        let layout = &self.desktop.columns;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", self.page).hash(&mut hasher);
        for t in tracks {
            t.id.hash(&mut hasher);
        }
        self.columns.facet.hash(&mut hasher);
        layout.sort.hash(&mut hasher);
        layout.descending.hash(&mut hasher);
        layout.grouped.hash(&mut hasher);
        self.columns.genres.len().hash(&mut hasher);
        let key = hasher.finish();
        let mut cache = self.columns.cache.borrow_mut();
        if cache.0 != key {
            let built = build(
                tracks,
                &self.columns.facet,
                &layout.sort,
                layout.descending,
                layout.grouped,
                &|t| self.col_genre(t),
                &|t| self.col_plays(t),
            );
            // More songs of the page that is open join its foot: it stays where it was scrolled to.
            let page = format!("{:?}", self.page);
            let top = (matches!(self.page, Page::Remote(_)) && *self.columns.list_of.borrow() == page).then(|| self.columns.list.logical_scroll_top());
            self.columns.list.reset(built.entries.len());
            if let Some(top) = top {
                self.columns.list.scroll_to(top);
            }
            *self.columns.list_of.borrow_mut() = page;
            *cache = (key, std::rc::Rc::new(built));
        }
        cache.1.clone()
    }

    /// Whether the selection belongs to the list on show. It is kept by place in the
    /// list, so another tab, facet, search or order starts with nothing selected rather
    /// than with whatever stands in the same places there.
    fn selection_live(&self) -> bool {
        self.columns.selection_for == self.columns.cache.borrow().0
    }

    // ------------------------------------------------------------------ toolbar

    pub(super) fn col_tool(&self, id: &'static str, glyph: &'static str, label: &'static str, on: bool) -> Stateful<Div> {
        let p = self.col_pal();
        div()
            .id(id)
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .text_color(if on { p.accent } else { p.fg })
            .hover(|b| b.bg(p.raised))
            .active(|b| b.bg(p.border))
            .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
            .child(icon(glyph).size(px(16.)))
    }

    fn columns_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let order = if self.state.queue.shuffle {
            "Shuffle"
        } else {
            match self.state.queue.repeat {
                1 => "Repeat playlist",
                2 => "Repeat track",
                _ => "Default",
            }
        };
        let playing = self.state.playing;
        // A narrow window keeps the buttons at its ends: the meters, the order and the
        // clock (the status bar has it too) give way first, and the search box never
        // shrinks to nothing.
        let wide = self.viewport_width;
        let narrow = wide < COLUMNS_ROOM_AT;
        let (meters, chip, time) = (wide >= COLUMNS_METERS_AT, wide >= COLUMNS_ORDER_AT, wide >= COLUMNS_CLOCK_AT);
        // On a Mac its three lights begin the toolbar, and Rillune's own buttons at the end go.
        let mac = cfg!(target_os = "macos");
        let lights = mac.then(|| self.mac_lights(cx));
        let ends: Vec<AnyElement> = if mac {
            Vec::new()
        } else {
            vec![
                self.col_tool("col-min", "minimize", "Minimize", false)
                    .on_click(cx.listener(|t, _, window, _| {
                        t.minimise_requests += 1;
                        window.minimize_window();
                    }))
                    .into_any_element(),
                self.col_tool("col-max", "maximize", "Maximize", false).on_click(|_, w, _| w.zoom_window()).into_any_element(),
                self.col_tool("col-close", "close", "Close", false)
                    .on_click(cx.listener(|t, _, window, cx| {
                        if t.close_requested(window, cx) {
                            cx.quit();
                        }
                    }))
                    .into_any_element(),
            ]
        };
        div()
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .border_b_1()
            .border_color(p.border)
            .bg(p.bg)
            .children(lights)
            .child(self.col_tool("col-stop", "stop", "Stop", false).on_click(cx.listener(|t, _, _, cx| t.command(Command::Stop, cx))))
            .child(
                self.col_tool("col-play", if playing { "pause" } else { "play" }, "Play or pause", playing)
                    .on_click(cx.listener(|t, _, _, cx| {
                        t.command(if t.state.playing { Command::Pause } else { Command::Play }, cx)
                    })),
            )
            .child(self.col_tool("col-prev", "previous", "Previous", false).on_click(cx.listener(|t, _, _, cx| t.command(Command::Previous, cx))))
            .child(self.col_tool("col-next", "next", "Next", false).on_click(cx.listener(|t, _, _, cx| t.key_next(cx))))
            .child(div().w(px(1.)).h(px(20.)).mx(px(4.)).bg(p.border))
            .child(self.col_tool("col-shuffle", "shuffle", "Shuffle", self.state.queue.shuffle).on_click(cx.listener(|t, _, _, cx| t.key_shuffle(cx))))
            .child(self.col_tool("col-repeat", "repeat", "Repeat", self.state.queue.repeat > 0).on_click(cx.listener(|t, _, _, cx| t.key_repeat(cx))))
            .child(self.automix_in_toolbar(narrow, cx))
            .child(div().w(px(if narrow { 2. } else { 8. })))
            .when(time, |bar| {
                bar.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.muted)
                        .w(px(84.))
                        .flex_none()
                        .child(format!(
                            "{} / {}",
                            clock(self.state.position as f64),
                            clock(self.state.duration as f64)
                        )),
                )
            })
            .child(div().flex_1().min_w(px(48.)).max_w(px(460.)).child(self.progress(0, 18., 12., cx)))
            .child(div().w(px(10.)))
            .child(icon(crate::theme::volume_glyph(self.settings.volume)).size(px(15.)).text_color(p.muted))
            .child(div().w(px(if meters { 90. } else if narrow { 48. } else { 64. })).flex_none().child(self.progress(1, 18., 10., cx)))
            .when(chip, |bar| bar.child(
                div()
                    .ml(px(8.))
                    .px(px(8.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .flex_none()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.lowest)
                    .text_size(px(11.5))
                    .child(order),
            ))
            // The spectrum and the peak meter, drawn by the bar layer so their readings
            // redraw only themselves.
            .when(meters, |bar| bar.child(
                div()
                    .id("col-meters")
                    .ml(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(6.))
                    .flex_none()
                    .rounded(px(3.))
                    .bg(p.lowest)
                    .cursor_pointer()
                    .tooltip(|window, cx| Tooltip::new("Spectrum and peak meter · press to turn off").build(window, cx))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.amp_analyzer = !this.settings.amp_analyzer;
                        this.save();
                        this.wake_viz(cx);
                        cx.notify();
                    }))
                    .child(div().w(px(96.)).h(px(22.)).when(self.settings.amp_analyzer && !self.desktop.columns.tree.holds("spectrum"), |d| {
                        d.child(self.viz_slot(vizlayer::VizStyle::Segments, p.accent))
                    }))
                    .child(div().w(px(70.)).h(px(22.)).when(self.settings.amp_analyzer, |d| {
                        d.child(self.meter_slot())
                    })),
            ))
            // The empty stretch of the toolbar moves the window.
            .child(
                div()
                    .id("col-drag")
                    .flex_1()
                    .min_w(px(if narrow { 8. } else { 16. }))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .on_click(|event: &ClickEvent, window, _| {
                        if event.click_count() >= 2 {
                            window.zoom_window();
                        }
                    }),
            )
            .child(div().w(px(200.)).min_w(px(if narrow { 84. } else { 100. })).child(Input::new(&self.search).small()))
            .child(div().w(px(6.)))
            .child(
                self.col_tool(
                    "col-variant",
                    if self.desktop.columns.dark { "sun" } else { "moon" },
                    "Light or dark",
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.desktop.columns.dark = !this.desktop.columns.dark;
                    this.save_desktop();
                    this.apply_component_theme(window, cx);
                    cx.notify();
                })),
            )
            .child(
                self.col_tool("col-layout", "layout", "Edit the layout", self.layout.editing)
                    .on_click(cx.listener(|this, _, _, cx| this.layout_edit(!this.layout.editing, cx))),
            )
            .child(
                self.col_tool("col-sleep", "clock", "Sleep timer", self.system.sleep.is_set()).on_click(cx.listener(|this, _, _, cx| this.open_sleep(cx))),
            )
            .child(self.col_tool("col-sound", "equalizer", "Sound", false).on_click(cx.listener(|this, _, _, cx| {
                this.modal = Modal::Sound;
                cx.notify();
            })))
            .child(self.col_tool("col-import", "import", "Import music", false).on_click(cx.listener(|this, _, _, cx| {
                this.modal = Modal::Import;
                cx.notify();
            })))
            .child(self.col_tool("col-settings", "settings", "Settings", false).on_click(cx.listener(|t, _, _, cx| {
                t.toggle_settings();
                cx.notify();
            })))
            .children(ends)
            .into_any_element()
    }

    /// A Mac's three lights: close, minimise, and the screen to itself, with their marks when
    /// the pointer is over them, as a Mac draws them.
    fn mac_lights(&self, cx: &mut Context<Self>) -> AnyElement {
        let light = |id: &'static str, colour: u32, glyph: &'static str| {
            div()
                .id(id)
                .size(px(12.))
                .flex_none()
                .rounded_full()
                .bg(rgb(colour))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(div().flex().invisible().group_hover("mac-lights", |s| s.visible()).child(icon(glyph).size(px(8.)).text_color(rgba(0x0000_0099))))
        };
        div()
            .group("mac-lights")
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(8.))
            .pr(px(12.))
            .child(light("mac-close", 0xff5f57, "close").on_click(cx.listener(|t, _, window, cx| {
                if t.close_requested(window, cx) {
                    cx.quit();
                }
            })))
            .child(light("mac-min", 0xfebc2e, "minimize").on_click(cx.listener(|t, _, window, _| {
                t.minimise_requests += 1;
                window.minimize_window();
            })))
            .child(light("mac-full", 0x28c840, "maximize").on_click(|_, w, _| w.toggle_fullscreen()))
            .into_any_element()
    }

    /// Tells the bar layer where to draw the peak meter.
    fn meter_slot(&self) -> AnyElement {
        let target = self.viz_target.clone();
        canvas(move |bounds, _, _| target.borrow_mut().meter = Some(bounds), |_, _, _, _| {})
            .size_full()
            .into_any_element()
    }

    // --------------------------------------------------------------------- tabs

    fn columns_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let tab = |id: SharedString, label: String, page: Page, this: &Self| {
            let on = this.page == page
                || (page == Page::Library && matches!(this.page, Page::Home | Page::Artists | Page::Albums));
            div()
                .id(ElementId::Name(id))
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .flex_none()
                .max_w(px(200.))
                .rounded_t(px(4.))
                .cursor_pointer()
                .text_size(px(12.5))
                .border_1()
                .border_b_0()
                .when(on, |t| t.bg(p.lowest).border_color(p.border).text_color(p.fg).font_weight(FontWeight::SEMIBOLD))
                .when(!on, |t| {
                    t.border_color(gpui::transparent_black())
                        .text_color(p.muted)
                        .hover(|t| t.bg(p.raised).text_color(p.fg))
                })
                .child(div().truncate().child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.columns.facet = Facet::default();
                    this.navigate(page.clone(), cx)
                }))
        };
        let mut row = div()
            .id("col-tabs")
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_end()
            .gap(px(2.))
            .px(px(8.))
            .bg(p.bg)
            .border_b_1()
            .border_color(p.border)
            .overflow_x_scroll()
            .child(tab("ct-library".into(), "Library".into(), Page::Library, self))
            .child(tab("ct-liked".into(), "Liked".into(), Page::Liked, self))
            .child(tab("ct-queue".into(), "Queue".into(), Page::Queue, self))
            .child(tab("ct-history".into(), "History".into(), Page::History, self));
        if self.page == Page::Search {
            row = row.child(tab("ct-search".into(), "Search".into(), Page::Search, self));
        }
        if let Page::Remote(_) = &self.page {
            let name = match &self.remote {
                Some(page) => page.title.clone(),
                None if self.remote_error.is_empty() => "Opening\u{2026}".into(),
                None => "Not opened".into(),
            };
            row = row.child(tab("ct-remote".into(), name, self.page.clone(), self));
        }
        for (id, name) in &self.playlists {
            row = row.child(tab(format!("ct-pl-{id}").into(), name.clone(), Page::Playlist(*id), self));
        }
        row.child(
            div()
                .id("ct-new")
                .size(px(24.))
                .mb(px(2.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .text_color(p.muted)
                .hover(|b| b.bg(p.raised).text_color(p.fg))
                .tooltip(|window, cx| Tooltip::new("New playlist").build(window, cx))
                .child(icon("add").size(px(14.)))
                .on_click(cx.listener(|this, _, window, cx| this.open_playlist_modal(None, window, cx))),
        )
        .child(div().flex_1())
        .child(div().pb(px(4.)).text_size(px(12.)).text_color(p.muted).child(self.col_toggle(
            "col-show-groups",
            "Album groups",
            self.desktop.columns.grouped,
            |d| &mut d.grouped,
            cx,
        )))
        .into_any_element()
    }

    // ------------------------------------------------------------------- facets

    pub(super) fn columns_facets(&self, tracks: &[Track], cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let mode = self.desktop.columns.facet.clone();
        let filter = self.columns.filter.read(cx).value().to_string();
        let rows = facet_tree(tracks, &mode, &filter, &self.columns.open, &|t| self.col_genre(t));
        let mut modes = div().flex().gap(px(2.)).p(px(2.)).rounded(px(4.)).bg(p.panel);
        for (i, name) in ["Genre", "Artist", "Album"].into_iter().enumerate() {
            let on = mode == name;
            modes = modes.child(
                div()
                    .id(("col-facet-mode", i))
                    .flex_1()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .when(on, |m| m.bg(p.lowest).text_color(p.fg).font_weight(FontWeight::SEMIBOLD))
                    .when(!on, |m| m.text_color(p.muted).hover(|m| m.text_color(p.fg)))
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.desktop.columns.facet = name.into();
                        this.columns.facet = Facet::default();
                        if name == "Genre" {
                            let source = this.columns_source();
                            this.request_genres(&source);
                            this.wake(cx);
                        }
                        this.save_desktop();
                        cx.notify();
                    })),
            );
        }
        let list = div()
            .id("col-facet-tree")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py(px(2.))
            .children(rows.into_iter().enumerate().map(|(i, row)| {
                let on = row.facet == self.columns.facet;
                let facet = row.facet.clone();
                let branch = row.branch.clone();
                div()
                    .id(("col-facet", i))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(6. + f32::from(row.depth) * 16.))
                    .pr(px(8.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .when(on, |r| r.bg(p.select).text_color(p.select_fg))
                    .when(!on, |r| r.hover(|r| r.bg(p.raised)))
                    .child(
                        div()
                            .id(("col-facet-twist", i))
                            .size(px(14.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.muted)
                            .when_some(branch, |twist, key| {
                                twist
                                    .child(icon(if row.open { "chevron-down" } else { "next" }).size(px(10.)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if !this.columns.open.remove(&key) {
                                            this.columns.open.insert(key.clone());
                                        }
                                        cx.notify();
                                    }))
                            }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(if row.depth == 0 && row.label == "All" {
                        format!("All ({})", row.count)
                    } else {
                        row.label.clone()
                    }))
                    .when(!(row.depth == 0 && row.label == "All"), |r| {
                        r.child(div().flex_none().text_size(px(11.)).text_color(if on { p.select_fg } else { p.muted }).child(row.count.to_string()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.columns.facet = facet.clone();
                        this.columns.selected.clear();
                        this.columns.cursor = None;
                        cx.notify();
                    }))
            }));
        div()
            .size_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(6.))
            .border_r_1()
            .border_color(p.border)
            .bg(p.lowest)
            .child(modes)
            .child(div().child(Input::new(&self.columns.filter).small()))
            .child(list)
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(p.border)
                    .child(Button::new("col-add").small().ghost().label("Add files").on_click(cx.listener(|t, _, _, cx| t.pick_files(cx))))
                    .child(Button::new("col-folder").small().ghost().label("Add folder").on_click(cx.listener(|t, _, _, cx| t.pick_folder(cx)))),
            )
            .into_any_element()
    }

    // -------------------------------------------------------------------- list

    fn shown_columns(&self) -> Vec<Column> {
        self.desktop.columns.columns.iter().filter(|c| c.shown).cloned().collect()
    }

    fn column_heading(key: &str) -> &'static str {
        COLUMNS.iter().find(|(k, _, _)| *k == key).map(|(_, h, _)| *h).unwrap_or("")
    }

    fn columns_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let layout = &self.desktop.columns;
        let mut row = div()
            .id("col-header")
            .h(px(26.))
            .flex_shrink_0()
            .flex()
            .bg(p.head)
            .border_b_1()
            .border_color(p.border)
            .on_drag_move::<ColumnEdge>(cx.listener(|this, event: &DragMoveEvent<ColumnEdge>, _, cx| {
                let key = event.drag(cx).key.clone();
                // The column's left edge is the header's plus every shown column before it.
                let mut left = f32::from(event.bounds.origin.x);
                for column in this.desktop.columns.columns.iter().filter(|c| c.shown) {
                    if column.key == key {
                        break;
                    }
                    left += column.width;
                }
                let width = f32::from(event.event.position.x) - left;
                this.desktop.columns.resize(&key, width);
                cx.notify();
            }))
            .on_drop::<ColumnEdge>(cx.listener(|this, _, _, cx| {
                this.save_desktop();
                cx.notify();
            }));
        for (at, column) in layout.columns.iter().enumerate() {
            if !column.shown {
                continue;
            }
            let key = column.key.clone();
            let label = Self::column_heading(&key);
            let sorted = layout.sort == key;
            let arrow = if sorted {
                if layout.descending { " \u{25BE}" } else { " \u{25B4}" }
            } else {
                ""
            };
            let right = matches!(key.as_str(), "duration" | "bitrate" | "rate" | "plays" | "index");
            let press = key.clone();
            let edge = key.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("ch-{key}")))
                    .relative()
                    .w(px(column.width))
                    .flex_shrink_0()
                    .h_full()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .when(right, |c| c.justify_end())
                    .border_r_1()
                    .border_color(p.border)
                    .text_size(px(12.))
                    .text_color(if sorted { p.fg } else { p.muted })
                    .font_weight(if sorted { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .cursor_pointer()
                    .hover(|c| c.bg(p.raised))
                    .child(div().truncate().child(format!("{label}{arrow}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.desktop.columns.press_heading(&press);
                        this.save_desktop();
                        cx.notify();
                    }))
                    // Dragging a heading moves the column; dropping it on another heading
                    // puts it there.
                    .on_drag(
                        ColumnMove { from: at, label: label.to_string() },
                        |drag: &ColumnMove, _, _, cx| cx.new(|_| drag.clone()),
                    )
                    .drag_over::<ColumnMove>(move |style, _, _, _| style.bg(p.select))
                    .on_drop::<ColumnMove>(cx.listener(move |this, moved: &ColumnMove, _, cx| {
                        this.desktop.columns.move_column(moved.from, at);
                        this.save_desktop();
                        cx.notify();
                    }))
                    .context_menu({
                        let owner = cx.entity().clone();
                        move |menu: gpui_component::menu::PopupMenu, _, cx| {
                            let mut menu = menu.label("Columns");
                            let columns = owner.read(cx).desktop.columns.columns.clone();
                            for column in columns {
                                if column.key == "title" {
                                    continue;
                                }
                                let owner = owner.clone();
                                let key = column.key.clone();
                                menu = menu.item(
                                    gpui_component::menu::PopupMenuItem::new(Self::column_heading(&column.key))
                                        .checked(column.shown)
                                        .on_click(move |_, _, cx| {
                                            owner.update(cx, |this, cx| {
                                                if let Some(c) = this.desktop.columns.columns.iter_mut().find(|c| c.key == key) {
                                                    c.shown = !c.shown;
                                                }
                                                this.save_desktop();
                                                cx.notify();
                                            })
                                        }),
                                );
                            }
                            let (owner, mixer) = (owner.clone(), owner.clone());
                            let menu = menu.separator().item(
                                gpui_component::menu::PopupMenuItem::new("Automix")
                                    .checked(owner.read(cx).settings.automix)
                                    .on_click(move |_, _, cx| mixer.update(cx, |this, cx| this.turn_automix(cx))),
                            );
                            menu.item(
                                gpui_component::menu::PopupMenuItem::new("Group by album")
                                    .checked(owner.read(cx).desktop.columns.grouped)
                                    .on_click(move |_, _, cx| {
                                        owner.update(cx, |this, cx| {
                                            this.desktop.columns.grouped = !this.desktop.columns.grouped;
                                            this.save_desktop();
                                            cx.notify();
                                        })
                                    }),
                            )
                        }
                    })
                    // The right edge resizes.
                    .child(
                        div()
                            .id(SharedString::from(format!("ch-edge-{edge}")))
                            .absolute()
                            .top_0()
                            .right(px(-3.))
                            .w(px(6.))
                            .h_full()
                            .cursor(CursorStyle::ResizeLeftRight)
                            .on_drag(ColumnEdge { key: edge.clone() }, |_, _, _, cx| cx.new(|_| DragPixel))
                            .on_click(|_, _, cx| cx.stop_propagation()),
                    ),
            );
        }
        row.child(div().flex_1().h_full()).into_any_element()
    }

    pub(super) fn columns_list(&self, tracks: std::rc::Rc<Vec<Track>>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let built = self.columns_built(&tracks);
        let count = built.entries.len();
        // What the table says when there is nothing in it.
        let empty = if self.page == Page::Search && !self.search_error.is_empty() && !self.searching {
            "Your library has nothing like it either."
        } else if let (Page::Remote(_), None, false) = (&self.page, &self.remote, self.remote_error.is_empty()) {
            self.remote_error.as_str()
        } else if self.searching || self.home_loading || self.remote_loading && matches!(self.page, Page::Remote(_)) {
            "Loading\u{2026}"
        } else if self.page == Page::Search && !self.search.read(cx).value().trim().is_empty() && self.columns.facet.is_empty() {
            "Nothing was found. Try other words, or another source."
        } else if !self.columns.facet.is_empty() {
            "Nothing here matches the facet. Pick All to see everything."
        } else if matches!(self.page, Page::Remote(_)) {
            "There are no songs on this page."
        } else {
            "Nothing to list here. Add files, or search from the box at the top."
        };
        let list = list(
            self.columns.list.clone(),
            cx.processor(move |this, ix: usize, _, cx| {
                match built.entries.get(ix) {
                    Some(Entry::Header { album, first, count, seconds, .. }) => {
                        this.columns_group_header(ix, &tracks[*first], album, *count, *seconds, cx)
                    }
                    Some(Entry::Song(index)) => {
                        let position = built.order.iter().position(|i| i == index).unwrap_or(0);
                        this.columns_row(*index, position, &tracks, &built, cx)
                    }
                    None => div().into_any_element(),
                }
            }),
        )
        .flex_1()
        .min_h_0();
        div()
            .id("col-list")
            .track_focus(&self.columns.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(p.lowest)
            .overflow_hidden()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.columns_key(event, cx)))
            .child(self.columns_header(cx))
            // What the search box could not bring, over the songs of the library there are.
            .when(self.page == Page::Search, |d| d.children(self.search_failed(p.fg, p.muted, cx).map(|note| div().px(px(10.)).py(px(8.)).child(note))))
            .when(count == 0, |d| {
                d.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .text_color(p.muted)
                        .child(icon("columns").size(px(28.)).text_color(p.border))
                        .child(div().text_size(px(13.)).child(empty.to_owned()))
                        .when(matches!(self.page, Page::Remote(_)) && self.remote.is_none() && !self.remote_error.is_empty(), |d| d.child(self.remote_retry(cx))),
                )
            })
            .when(count > 0, |d| d.child(list))
            .when(matches!(self.page, Page::Remote(_)), |d| {
                let foot = self.remote.as_ref().and_then(|page| self.songs_foot(page, cx));
                d.children(foot.map(|foot| div().px(px(10.)).pb(px(8.)).border_t_1().border_color(p.border).child(foot)))
            })
            .into_any_element()
    }

    fn columns_group_header(&self, ix: usize, first: &Track, album: &str, count: usize, seconds: f64, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        div()
            .id(("col-group", ix))
            .h(px(HEADER))
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .pt(px(6.))
            .bg(p.lowest)
            .border_b_1()
            .border_color(p.border)
            .child(self.cover_at(first, HEADER_ART, 2., p.raised, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(if album.is_empty() { "(no album)".to_string() } else { album.to_string() }),
                    )
                    .child(
                        self.artist_links(format!("group-{ix}"), first, p.fg, cx)
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .when(first.artist.trim().is_empty(), |line| line.child("Unknown artist")),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.5))
                    .text_color(p.muted)
                    .child(format!(
                        "{} {} · {}",
                        count,
                        if count == 1 { "track" } else { "tracks" },
                        super::hero::length(seconds)
                    )),
            )
            .into_any_element()
    }

    fn columns_row(&self, index: usize, position: usize, tracks: &std::rc::Rc<Vec<Track>>, built: &std::rc::Rc<Built>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let t = &tracks[index];
        let playing = self.state.queue.current().is_some_and(|c| c.id == t.id);
        let live = self.selection_live();
        let chosen = live && self.columns.selected.contains(&index);
        let cursor = live && self.columns.cursor == Some(index);
        let plays = self.col_plays(t);
        let mut row = div()
            .id(("col-row", index))
            .h(px(ROW))
            .w_full()
            .flex()
            .items_center()
            .text_size(px(12.5))
            .border_b_1()
            .border_color(p.grid)
            .text_color(p.fg)
            .when(position % 2 == 1, |r| r.bg(p.alt))
            .when(chosen, |r| r.bg(p.select).text_color(p.select_fg))
            .when(!chosen, |r| r.hover(|r| r.bg(p.raised)))
            .when(cursor, |r| r.border_1().border_color(p.accent))
            .when(playing && !chosen, |r| r.text_color(p.accent))
            .when(playing, |r| r.font_weight(FontWeight::SEMIBOLD));
        for column in self.shown_columns() {
            let right = matches!(column.key.as_str(), "duration" | "bitrate" | "rate" | "plays" | "index");
            let text = if column.key == "index" && playing {
                "\u{25B6}".to_string()
            } else {
                cell_text(&column.key, t, position + 1, plays)
            };
            row = row.child(
                div()
                    .w(px(column.width))
                    .flex_shrink_0()
                    .px(px(6.))
                    .flex()
                    .when(right, |c| c.justify_end())
                    .when(matches!(column.key.as_str(), "codec" | "bitrate" | "rate" | "added" | "source" | "plays") && !chosen, |c| c.text_color(p.muted))
                    .child(if column.key == "artist" {
                        // Under the pointer it is underlined; the row's own colour stays.
                        let ink = if chosen { p.select_fg } else if playing { p.accent } else { p.fg };
                        self.artist_links(format!("cell-{index}"), t, ink, cx)
                    } else {
                        div().truncate().child(text)
                    }),
            );
        }
        let order = built.order.clone();
        // A right click offers what the other windows' song menu does: like it, put it in a
        // playlist or the queue, take it out of the list it is in.
        let place = match self.page {
            Page::Queue => RowPlace::Queue,
            Page::Playlist(_) => RowPlace::Playlist,
            Page::Search => RowPlace::Search,
            Page::Liked => RowPlace::Liked,
            _ => RowPlace::Library,
        };
        let row = row.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.columns.focus.focus(window);
            let modifiers = event.modifiers();
            let several = modifiers.control || modifiers.platform;
            this.columns_select(index, several, modifiers.shift, &order);
            // One click plays. With Ctrl or Shift it only chooses.
            if !several && !modifiers.shift && event.click_count() <= 1 {
                this.columns_play(index, cx);
            }
            cx.notify();
        }));
        let song = t.clone();
        let owner = cx.entity().clone();
        row.context_menu(move |menu: gpui_component::menu::PopupMenu, _, _| {
            let mut menu = menu.min_w(px(crate::theme::ROW_MENU_WIDTH));
            for (i, group) in row_actions(place).iter().enumerate() {
                let group: Vec<_> = group.iter().copied().filter(|a| row_offers(*a, &song)).collect();
                if i > 0 && !group.is_empty() {
                    menu = menu.separator();
                }
                for action in group {
                    let (owner, track) = (owner.clone(), song.clone());
                    menu = menu.item(
                        gpui_component::menu::PopupMenuItem::new(row_label(action, song.liked, song.blocked))
                            .icon(icon(row_icon(action, song.liked)))
                            .on_click(move |_, _, cx| owner.update(cx, |this, cx| this.row_action(action, &track, index, place, cx))),
                    );
                }
            }
            menu
        })
        .into_any_element()
    }

    /// Select a song: alone, toggled with Ctrl, or as a range with Shift.
    fn columns_select(&mut self, index: usize, toggle: bool, range: bool, order: &[usize]) {
        let key = self.columns.cache.borrow().0;
        if key != self.columns.selection_for {
            self.columns.selection_for = key;
            self.columns.selected.clear();
            self.columns.anchor = None;
        }
        if range && let Some(anchor) = self.columns.anchor {
            let a = order.iter().position(|i| *i == anchor).unwrap_or(0);
            let b = order.iter().position(|i| *i == index).unwrap_or(0);
            let (lo, hi) = (a.min(b), a.max(b));
            if !toggle {
                self.columns.selected.clear();
            }
            self.columns.selected.extend(order[lo..=hi].iter().copied());
        } else if toggle {
            if !self.columns.selected.remove(&index) {
                self.columns.selected.insert(index);
            }
            self.columns.anchor = Some(index);
        } else {
            self.columns.selected.clear();
            self.columns.selected.insert(index);
            self.columns.anchor = Some(index);
        }
        self.columns.cursor = Some(index);
    }

    /// Play from a song: the queue's own song is chosen in place; anywhere else the
    /// list as shown becomes the queue, starting there.
    fn columns_play(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.page == Page::Queue {
            self.command(Command::Select(index), cx);
            return;
        }
        let tracks = self.columns_source();
        let built = self.columns_built(&tracks);
        let songs: Vec<Track> = built.order.iter().map(|&i| tracks[i].clone()).collect();
        let start = built.order.iter().position(|&i| i == index).unwrap_or(0);
        // A search result plays alone and autoplay follows it, as in every window.
        let (songs, start) = if self.page == Page::Search {
            crate::recommend::found(songs, start, self.settings.autoplay)
        } else {
            (songs, start)
        };
        if !songs.is_empty() {
            self.command(Command::Choose(songs, start), cx);
        }
    }

    /// The keyboard in the list: arrows, Page Up/Down, Home, End, Enter, Ctrl+A.
    fn columns_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let tracks = self.columns_source();
        let built = self.columns_built(&tracks);
        let order = built.order.clone();
        if order.is_empty() {
            return;
        }
        let at = self
            .columns
            .cursor
            .filter(|_| self.selection_live())
            .and_then(|c| order.iter().position(|i| *i == c));
        let page = 20usize;
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let target = match key {
            "down" => Some(at.map_or(0, |a| (a + 1).min(order.len() - 1))),
            "up" => Some(at.map_or(0, |a| a.saturating_sub(1))),
            "pagedown" => Some(at.map_or(0, |a| (a + page).min(order.len() - 1))),
            "pageup" => Some(at.map_or(0, |a| a.saturating_sub(page))),
            "home" => Some(0),
            "end" => Some(order.len() - 1),
            "enter" => {
                if let Some(c) = self.columns.cursor.filter(|_| self.selection_live()) {
                    self.columns_play(c, cx);
                }
                cx.stop_propagation();
                return;
            }
            "a" if modifiers.control || modifiers.platform => {
                self.columns.selection_for = self.columns.cache.borrow().0;
                self.columns.selected = order.iter().copied().collect();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            _ => None,
        };
        if let Some(target) = target {
            let index = order[target];
            self.columns_select(index, false, modifiers.shift, &order);
            if let Some(&entry) = built.entry_of.get(&index) {
                self.columns.list.scroll_to_reveal_item(entry);
            }
            cx.stop_propagation();
            cx.notify();
        }
    }

    // --------------------------------------------------------------- properties

    pub(super) fn columns_properties(&self, tracks: &[Track], cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let track = self
            .columns
            .cursor
            .filter(|_| self.selection_live())
            .and_then(|c| tracks.get(c).cloned())
            .or_else(|| self.state.queue.current().cloned())
            .unwrap_or_default();
        let row = |name: &'static str, value: String| {
            div()
                .flex()
                .gap(px(8.))
                .py(px(2.))
                .text_size(px(12.))
                .child(div().w(px(92.)).flex_shrink_0().text_color(p.muted).child(name))
                .child(div().flex_1().min_w_0().truncate().text_color(p.fg).child(if value.is_empty() { "\u{2014}".into() } else { value }))
        };
        let heading = |text: &'static str| {
            div()
                .pt(px(8.))
                .pb(px(2.))
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .text_color(p.muted)
                .border_b_1()
                .border_color(p.border)
                .child(text)
        };
        let plays = self.col_plays(&track);
        let channels_hint = if track.codec.is_empty() { String::new() } else { track.codec.to_uppercase() };
        div()
            .id("col-properties")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .overflow_y_scroll()
            .bg(p.bg)
            .child(self.cover_at(&track, 180., 3., p.raised, 40.))
            .child(heading("METADATA"))
            .child(row("Title", track.title.clone()))
            .child(if track.artist.trim().is_empty() {
                row("Artist", String::new())
            } else {
                div()
                    .flex()
                    .gap(px(8.))
                    .py(px(2.))
                    .text_size(px(12.))
                    .child(div().w(px(92.)).flex_shrink_0().text_color(p.muted).child("Artist"))
                    .child(self.artist_links("properties", &track, p.accent, cx).flex_1().text_color(p.fg))
            })
            .child(row("Album", track.album.clone()))
            .child(row("Length", if track.duration > 0. { clock(track.duration) } else { String::new() }))
            .child(row("Plays", if plays > 0 { plays.to_string() } else { String::new() }))
            .child(row("Added", date(track.modified)))
            .child(row("Liked", if track.title.is_empty() { String::new() } else if track.liked { "Yes".into() } else { "No".into() }))
            .child(heading("TECHNICAL"))
            .child(row("Codec", channels_hint))
            .child(row("Bitrate", if track.bitrate > 0 { format!("{} kbps", kbps(track.bitrate)) } else { String::new() }))
            .child(row("Sample rate", if track.sample_rate > 0 { format!("{} Hz", track.sample_rate) } else { String::new() }))
            .child(row("Bit depth", if track.bit_depth > 0 { format!("{}-bit", track.bit_depth) } else { String::new() }))
            .child(row("Quality", track.quality.replace('_', " ").to_lowercase()))
            .child(row(
                "Loudness",
                if self.settings.normalize {
                    "Normalised towards \u{2212}17 dB".into()
                } else {
                    "As recorded".into()
                },
            ))
            .child(heading("WHERE"))
            .child(row("Source", track.source.clone()))
            .child(row("ISRC", track.isrc.clone()))
            .child(row("Location", track.location.clone()))
            .into_any_element()
    }

    // --------------------------------------------------------------- status bar

    fn columns_status(&self, tracks: &[Track]) -> AnyElement {
        let p = self.col_pal();
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let mut parts: Vec<String> = Vec::new();
        parts.push(
            if self.state.loading {
                "Loading"
            } else if track.title.is_empty() {
                "Stopped"
            } else if self.state.playing {
                "Playing"
            } else {
                "Paused"
            }
            .to_string(),
        );
        if !track.codec.is_empty() {
            parts.push(track.codec.to_uppercase());
        }
        if track.bitrate > 0 {
            parts.push(format!("{} kbps", kbps(track.bitrate)));
        }
        if track.sample_rate > 0 {
            parts.push(format!("{} Hz", track.sample_rate));
        }
        if track.bit_depth > 0 {
            parts.push(format!("{}-bit", track.bit_depth));
        }
        if !track.title.is_empty() {
            parts.push(format!(
                "{} / {}",
                clock(self.state.position as f64),
                clock(self.state.duration as f64)
            ));
        }
        let none = BTreeSet::new();
        let selected = if self.selection_live() { &self.columns.selected } else { &none };
        let chosen: f64 = selected.iter().filter_map(|i| tracks.get(*i)).map(|t| t.duration.max(0.)).sum();
        let total: f64 = tracks.iter().map(|t| t.duration.max(0.)).sum();
        div()
            .h(px(24.))
            .flex_shrink_0()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(14.))
            .border_t_1()
            .border_color(p.border)
            .bg(p.bg)
            .text_size(px(11.5))
            .text_color(p.muted)
            .child(div().flex_1().min_w_0().truncate().child(parts.join("  \u{2502}  ")))
            .when(!selected.is_empty(), |bar| {
                bar.child(format!("{} selected \u{00B7} {}", selected.len(), super::hero::length(chosen)))
            })
            .child(format!(
                "{} {} \u{00B7} {}",
                tracks.len(),
                if tracks.len() == 1 { "item" } else { "items" },
                super::hero::length(total)
            ))
            .into_any_element()
    }

    pub(super) fn columns_shell(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let tracks = self.columns_source();
        // Built first, so that every panel knows which list the selection is for.
        self.columns_built(&tracks);
        let middle = div().flex().flex_1().min_h_0().child(self.layout_view(&tracks, cx));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .bg(p.bg)
            .text_color(p.fg)
            .child(self.columns_toolbar(cx))
            .child(self.columns_tabs(cx))
            .child(middle)
            .child(self.columns_status(&tracks))
            .when(self.layout.editing, |shell| shell.child(self.layout_editor(cx)))
            .when_some(self.layout_catcher(cx), |shell, catcher| shell.child(catcher))
            .into_any_element()
    }

    fn col_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        field: fn(&mut super::desktop::ColumnsLayout) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.col_pal();
        div()
            .id(id)
            .h(px(20.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(3.))
            .cursor_pointer()
            .when(on, |b| b.bg(p.select).text_color(p.select_fg))
            .when(!on, |b| b.hover(|b| b.bg(p.raised).text_color(p.fg)))
            .child(div().size(px(7.)).rounded_full().bg(if on { p.accent } else { p.border }))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                let flag = field(&mut this.desktop.columns);
                *flag = !*flag;
                this.save_desktop();
                cx.notify();
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Named one by one: the parent's glob brings GPUI's own `test` attribute along.
    use super::{Entry, Facet, NO_GENRE, build, cell_text, date, facet_tree};
    use crate::model::Track;
    use std::collections::HashSet;

    fn song(title: &str, artist: &str, album: &str, duration: f64) -> Track {
        Track {
            id: title.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration,
            ..Track::default()
        }
    }
    fn library() -> Vec<Track> {
        vec![
            song("b", "Kai", "First", 100.),
            song("a", "Kai", "First", 50.),
            song("c", "Zara", "Second", 30.),
            song("d", "Kai", "Third", 10.),
        ]
    }

    #[test]
    fn consecutive_songs_of_a_record_share_one_header() {
        let tracks = library();
        let built = build(&tracks, &Facet::default(), "", false, true, &|_| NO_GENRE.into(), &|_| 0);
        let headers: Vec<(String, usize, f64)> = built
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Header { album, count, seconds, .. } => Some((album.clone(), *count, *seconds)),
                _ => None,
            })
            .collect();
        // Records of one song are listed without a header.
        assert_eq!(headers, vec![("First".into(), 2, 150.)]);
        assert_eq!(built.entries.len(), 5);
        assert_eq!(built.entry_of[&2], 3);
    }

    #[test]
    fn a_column_sorts_both_ways_and_a_facet_narrows() {
        let tracks = library();
        let up = build(&tracks, &Facet::default(), "title", false, false, &|_| String::new(), &|_| 0);
        assert_eq!(up.order, vec![1, 0, 2, 3]);
        let down = build(&tracks, &Facet::default(), "duration", true, false, &|_| String::new(), &|_| 0);
        assert_eq!(down.order, vec![0, 1, 2, 3]);
        let kai = Facet { artist: Some("Kai".into()), ..Facet::default() };
        let only = build(&tracks, &kai, "", false, false, &|_| String::new(), &|_| 0);
        assert_eq!(only.order, vec![0, 1, 3]);
    }

    #[test]
    fn the_tree_opens_artists_into_records_and_the_filter_finds_children() {
        let tracks = library();
        let mut open = HashSet::new();
        let closed = facet_tree(&tracks, "Artist", "", &open, &|_| String::new());
        assert_eq!(closed.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), vec!["All", "Kai", "Zara"]);
        open.insert("Artist\u{1}Kai".to_string());
        let opened = facet_tree(&tracks, "Artist", "", &open, &|_| String::new());
        assert_eq!(
            opened.iter().map(|r| (r.depth, r.label.as_str())).collect::<Vec<_>>(),
            vec![(0, "All"), (0, "Kai"), (1, "First"), (1, "Third"), (0, "Zara")]
        );
        assert_eq!(opened[2].facet.album.as_deref(), Some("First"));
        // A filter that only a record matches opens its artist to show it.
        let found = facet_tree(&tracks, "Artist", "thi", &HashSet::new(), &|_| String::new());
        assert_eq!(found.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), vec!["All", "Kai", "Third"]);
    }

    #[test]
    fn cells_and_dates_read_cleanly() {
        let mut t = song("x", "Kai", "First", 125.);
        t.bitrate = 320_000;
        t.sample_rate = 44_100;
        t.modified = 1_795_804_232;
        assert_eq!(cell_text("duration", &t, 1, 0), "2:05");
        assert_eq!(cell_text("bitrate", &t, 1, 0), "320 kbps");
        assert_eq!(cell_text("rate", &t, 1, 0), "44.1 kHz");
        assert_eq!(cell_text("plays", &t, 1, 0), "");
        assert_eq!(date(0), "");
        assert_eq!(date(86_400 * 365), "1971-01-01");
        assert_eq!(date(1_795_804_232), "2026-11-27");
    }
}
