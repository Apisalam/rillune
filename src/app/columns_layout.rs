//! The Columns design's own layout: panels in a tree of splits that the listener cuts,
//! swaps, sizes and empties as they like, saved with the rest of the desktop's
//! preferences and passed on as text.

use super::*;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};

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
            (Some((second, rest)), Node::Split { first, second: other, .. }) => {
                if *second { other } else { first }.get_mut(rest)
            }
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
    /// A saved or pasted layout, made one that can be drawn: known panels, shares that
    /// leave both halves some room, no deeper than the editor itself goes, and the
    /// playlist somewhere, for a player that lists nothing is no use.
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
}

/// What the editor keeps while it is open.
#[derive(Default)]
pub(crate) struct LayoutState {
    pub editing: bool,
    selected: Path,
    undo: Vec<Node>,
    /// Where every split was last drawn, to turn a drag into a share of it.
    boxes: Rc<RefCell<HashMap<Path, Bounds<Pixels>>>>,
    /// The bar being dragged: its split, and which way it runs.
    pulling: Option<(Path, bool)>,
    /// How far the box was moved from its corner, and where it was last held.
    moved: (f32, f32),
    held_at: Option<gpui::Point<Pixels>>,
}

/// A panel on its way to another's place.
#[derive(Clone)]
struct PanelDrag(Path, SharedString);
impl Render for PanelDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(12.)).py(px(5.)).rounded(px(6.)).bg(black().opacity(0.8)).text_color(white()).child(self.1.clone())
    }
}

/// A kind of panel on its way from the box to a place in the layout.
#[derive(Clone)]
struct KindDrag(&'static str, SharedString);
impl Render for KindDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(12.)).py(px(5.)).rounded(px(6.)).bg(black().opacity(0.8)).text_color(white()).child(self.1.clone())
    }
}

/// The box itself, held by its title. It moves along, so nothing has to be drawn for it.
#[derive(Clone)]
struct BoxDrag;
impl Render for BoxDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl PlayerApp {
    fn layout_change(&mut self, change: impl FnOnce(&mut Node), cx: &mut Context<Self>) {
        let before = self.desktop.columns.tree.clone();
        change(&mut self.desktop.columns.tree);
        let tree = std::mem::take(&mut self.desktop.columns.tree).repaired();
        self.desktop.columns.tree = tree;
        if self.desktop.columns.tree != before {
            self.layout.undo.push(before);
            let over = self.layout.undo.len().saturating_sub(50);
            self.layout.undo.drain(..over);
        }
        if !matches!(self.desktop.columns.tree.get(&self.layout.selected), Some(Node::Panel(_))) {
            self.layout.selected.clear();
        }
        self.save_desktop();
        cx.notify();
    }

    pub(super) fn layout_edit(&mut self, on: bool, cx: &mut Context<Self>) {
        self.layout.editing = on;
        cx.notify();
    }

    /// The pointer moved while a bar is held: the split follows it.
    pub(super) fn layout_pull(&mut self, at: Point<Pixels>, held: bool, cx: &mut Context<Self>) {
        let Some((path, down)) = self.layout.pulling.clone() else { return };
        if !held {
            self.layout.pulling = None;
            self.save_desktop();
            return cx.notify();
        }
        let Some(area) = self.layout.boxes.borrow().get(&path).copied() else { return };
        let (from, size) = if down {
            (f32::from(at.y - area.origin.y), f32::from(area.size.height))
        } else {
            (f32::from(at.x - area.origin.x), f32::from(area.size.width))
        };
        if size > 1. {
            self.desktop.columns.tree.size(&path, from / size);
            cx.notify();
        }
    }

    /// While a bar is held, a sheet over the whole window takes every move, so no panel
    /// under the pointer can keep one to itself.
    pub(super) fn layout_catcher(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, down) = self.layout.pulling.as_ref()?;
        Some(
            div()
                .id("layout-catcher")
                .absolute()
                .inset_0()
                .occlude()
                .map(|d| if *down { d.cursor_row_resize() } else { d.cursor_col_resize() })
                .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                    this.layout_pull(e.position, e.pressed_button == Some(MouseButton::Left), cx)
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseUpEvent, _, cx| this.layout_pull(e.position, false, cx)),
                )
                .into_any_element(),
        )
    }

    pub(super) fn layout_view(&self, tracks: &Rc<Vec<Track>>, cx: &mut Context<Self>) -> AnyElement {
        let tree = self.desktop.columns.tree.clone();
        self.layout_node(&tree, Vec::new(), tracks, cx)
    }

    fn layout_node(&self, node: &Node, path: Path, tracks: &Rc<Vec<Track>>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        match node {
            Node::Panel(name) => self.layout_panel(name, path, tracks, cx),
            Node::Split { down, at, first, second } => {
                let down = *down;
                let mut to_first = path.clone();
                to_first.push(false);
                let mut to_second = path.clone();
                to_second.push(true);
                let (boxes, key, held) = (self.layout.boxes.clone(), path.clone(), path.clone());
                let pulled = self.layout.pulling.as_ref().is_some_and(|(p, _)| *p == path);
                let half = |share: f32| div().min_w_0().min_h_0().flex().flex_col().flex_basis(relative(share)).flex_grow().flex_shrink();
                div()
                    .relative()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .when(down, |d| d.flex_col())
                    .child(
                        canvas(move |bounds, _, _| boxes.borrow_mut().insert(key, bounds), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(half(*at).child(self.layout_node(first, to_first, tracks, cx)))
                    .child(
                        div()
                            .id(SharedString::from(format!("bar-{path:?}")))
                            .flex_none()
                            .map(|b| if down { b.w_full().h(px(5.)).cursor_row_resize() } else { b.h_full().w(px(5.)).cursor_col_resize() })
                            .bg(if pulled { p.accent } else { p.border })
                            .hover(|b| b.bg(p.accent))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.layout.pulling = Some((held.clone(), down));
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(half(1. - *at).child(self.layout_node(second, to_second, tracks, cx)))
                    .into_any_element()
            }
        }
    }

    fn layout_panel(&self, name: &str, path: Path, tracks: &Rc<Vec<Track>>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let editing = self.layout.editing;
        let label = PANELS.iter().find(|(n, ..)| *n == name).map_or("Panel", |(_, l, _)| *l);
        let body = match name {
            "playlist" => self.columns_list(tracks.clone(), cx),
            "tree" => self.columns_facets(tracks, cx),
            "properties" => self.columns_properties(tracks, cx),
            // Their layers draw over everything else, the editor's frames included.
            "lyrics" | "spectrum" if editing => {
                div().size_full().flex().items_center().justify_center().text_color(p.muted).child(label).into_any_element()
            }
            "lyrics" => div()
                .size_full()
                .p(px(16.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(self.lyrics_slot(false, p.fg, 18., FontWeight::SEMIBOLD, TextAlign::Left, 10., cx))
                .into_any_element(),
            "spectrum" => div()
                .id("layout-spectrum")
                .size_full()
                .p(px(8.))
                .cursor_pointer()
                .when(self.settings.amp_analyzer, |d| d.child(self.viz_slot(vizlayer::VizStyle::Segments, p.accent)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.amp_analyzer = !this.settings.amp_analyzer;
                    this.save();
                    this.wake_viz(cx);
                    cx.notify();
                }))
                .into_any_element(),
            "art" => {
                let path = self.state.queue.current().and_then(|t| {
                    let file = |c: &PathBuf| c.is_file();
                    t.cover
                        .clone()
                        .filter(file)
                        .or_else(|| self.stored_cover(&t.id).filter(file))
                        .or_else(|| self.card_art.get(&t.id).cloned().filter(file))
                        .or_else(|| self.store.get(&t.id).ok().flatten().and_then(|t| t.cover).filter(file))
                });
                div()
                    .size_full()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.lowest)
                    .map(|d| match path {
                        Some(path) => d.child(img(self.squares.get(&path)).size_full().object_fit(ObjectFit::Contain)),
                        None => d.child(icon("play-circle").size(px(40.)).text_color(p.muted)),
                    })
                    .into_any_element()
            }
            _ => self.layout_next(cx),
        };
        let selected = editing && self.layout.selected == path;
        let (pick, from, onto, into) = (path.clone(), path.clone(), path.clone(), path.clone());
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(p.bg)
            .child(body)
            .when(editing, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("panel-{path:?}")))
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor_grab()
                        .border_2()
                        .border_color(if selected { p.accent } else { gpui::transparent_black() })
                        .bg(p.accent.opacity(if selected { 0.12 } else { 0. }))
                        .hover(|d| d.bg(p.accent.opacity(0.16)))
                        .drag_over::<PanelDrag>(|d, _, _, _| d.border_color(white()))
                        .on_drag(PanelDrag(from, label.into()), |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_drop(cx.listener(move |this, drag: &PanelDrag, _, cx| {
                            let (a, b) = (drag.0.clone(), onto.clone());
                            this.layout.selected = b.clone();
                            this.layout_change(|tree| tree.swap(&a, &b), cx);
                        }))
                        .drag_over::<KindDrag>(|d, _, _, _| d.border_color(white()))
                        .on_drop(cx.listener(move |this, drag: &KindDrag, _, cx| {
                            let (name, at) = (drag.0, into.clone());
                            this.layout.selected = at.clone();
                            this.layout_change(|tree| tree.set(&at, name), cx);
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.layout.selected = pick.clone();
                            cx.notify();
                        }))
                        .child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .left(px(6.))
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .bg(black().opacity(0.65))
                                .text_color(white())
                                .text_size(px(12.))
                                .child(label),
                        ),
                )
            })
            .into_any_element()
    }

    fn layout_next(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let start = self.state.queue.current.map_or(0, |i| i + 1);
        div()
            .id("layout-next")
            .size_full()
            .overflow_y_scroll()
            .py(px(4.))
            .children(self.state.queue.tracks.iter().enumerate().skip(start).take(100).map(|(i, t)| {
                div()
                    .id(("next", i))
                    .h(px(26.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .hover(|r| r.bg(p.raised))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .when(!t.artist.trim().is_empty(), |line| {
                                line.child(self.artist_links(format!("next-{i}"), t, p.accent, cx)).child(div().flex_none().child(" - "))
                            })
                            .child(div().min_w_0().truncate().child(t.title.clone())),
                    )
                    .child(div().text_color(p.muted).child(clock(t.duration)))
                    .on_click(cx.listener(move |this, _, _, cx| this.command(Command::Select(i), cx)))
            }))
            .into_any_element()
    }

    /// The card the layout is edited from.
    pub(super) fn layout_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.col_pal();
        let tree = &self.desktop.columns.tree;
        let chosen = match tree.get(&self.layout.selected) {
            Some(Node::Panel(name)) => name.clone(),
            _ => String::new(),
        };
        let mut kinds = div().flex().flex_wrap().gap(px(6.));
        for (i, (name, label, glyph)) in PANELS.into_iter().enumerate() {
            let on = name == chosen;
            kinds = kinds.child(
                div()
                    .id(("panel-kind", i))
                    .w(px(150.))
                    .flex_grow()
                    .h(px(34.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(8.))
                    .cursor_grab()
                    .bg(if on { p.select } else { p.raised })
                    .on_drag(KindDrag(name, label.into()), |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .text_color(if on { p.select_fg } else { p.fg })
                    .hover(|k| k.bg(p.select).text_color(p.select_fg))
                    .child(icon(glyph).size(px(16.)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let at = this.layout.selected.clone();
                        this.layout_change(|tree| tree.set(&at, name), cx);
                    })),
            );
        }
        let act = |id: &'static str, glyph: &'static str, tip: &'static str| self.col_tool(id, glyph, tip, false);
        let mut starts = div().flex().flex_wrap().gap(px(6.));
        for (i, (name, node)) in presets().into_iter().enumerate() {
            let on = *tree == node;
            starts = starts.child(
                div()
                    .id(("layout-preset", i))
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if on { p.select } else { p.raised })
                    .text_color(if on { p.select_fg } else { p.fg })
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let node = node.clone();
                        this.layout.selected.clear();
                        this.layout_change(|tree| *tree = node, cx);
                    })),
            );
        }
        div()
            .id("layout-editor")
            .absolute()
            .right(px(20. + self.layout.moved.0))
            .bottom(px(44. + self.layout.moved.1))
            .w(px(348.))
            .occlude()
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<BoxDrag>, window, cx| {
                let now = e.event.position;
                if let Some(last) = this.layout.held_at.replace(now) {
                    let room = window.viewport_size();
                    let (x, y) = this.layout.moved;
                    let x = x - f32::from(now.x - last.x);
                    let y = y - f32::from(now.y - last.y);
                    this.layout.moved = (x.clamp(-18., (f32::from(room.width) - 380.).max(0.)), y.clamp(-40., (f32::from(room.height) - 160.).max(0.)));
                    cx.notify();
                }
            }))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.border)
            .bg(p.panel)
            .shadow_lg()
            .text_size(px(13.))
            .text_color(p.fg)
            .child(
                div()
                    .id("layout-hold")
                    .cursor_grab()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &gpui::MouseDownEvent, _, _| this.layout.held_at = Some(e.position)))
                    .on_drag(BoxDrag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Edit layout"))
                    .child(div().text_color(p.muted).child("Drag a panel, or a card into one")),
            )
            .child(kinds)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(div().flex_1().text_color(p.muted).child("The chosen panel"))
                    .child(act("layout-right", "split-right", "Split to the right").on_click(cx.listener(|this, _, _, cx| {
                        let at = this.layout.selected.clone();
                        this.layout_change(|tree| { tree.cut(&at, false); }, cx);
                    })))
                    .child(act("layout-down", "split-down", "Split downwards").on_click(cx.listener(|this, _, _, cx| {
                        let at = this.layout.selected.clone();
                        this.layout_change(|tree| { tree.cut(&at, true); }, cx);
                    })))
                    .child(act("layout-remove", "trash", "Remove").on_click(cx.listener(|this, _, _, cx| {
                        let at = this.layout.selected.clone();
                        this.layout_change(|tree| { tree.remove(&at); }, cx);
                    }))),
            )
            .child(starts)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Button::new("layout-undo").ghost().small().label("Undo").disabled(self.layout.undo.is_empty()).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(before) = this.layout.undo.pop() {
                                this.desktop.columns.tree = before;
                                this.layout.selected.clear();
                                this.save_desktop();
                                cx.notify();
                            }
                        }),
                    ))
                    .child(Button::new("layout-copy").ghost().small().label("Copy").on_click(cx.listener(|this, _, _, cx| {
                        if let Ok(text) = serde_json::to_string(&this.desktop.columns.tree) {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.say("Layout copied.", ToastKind::Success, cx);
                        }
                    })))
                    .child(Button::new("layout-paste").ghost().small().label("Paste").on_click(cx.listener(|this, _, _, cx| {
                        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                        match serde_json::from_str::<Node>(&text) {
                            Ok(node) => this.layout_change(|tree| *tree = node, cx),
                            Err(_) => this.say("What was copied is not a layout.", ToastKind::Error, cx),
                        }
                    })))
                    .child(div().flex_1())
                    .child(
                        Button::new("layout-done")
                            .primary()
                            .small()
                            .label("Done")
                            .on_click(cx.listener(|this, _, _, cx| this.layout_edit(false, cx))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Node, PANELS, panel, presets, split};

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
}
