//! The sidebar, laid out the way Spotify lays out its own: a small card of places
//! (Home, Stats, the queue, what was played) above "Your Library".
//!
//! Expanded, the library is a list with filter pills, a search box and a sort menu.
//! Collapsed — one press on the library mark, remembered — it is a narrow rail of
//! square covers, pinned playlists first, each naming itself on hover.

use super::catalog::{self, Item, Kind};
use super::*;
use gpui_component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::tooltip::Tooltip;

/// The collapsed rail's width and the cover it carries, after Spotify's 72 and 48.
pub(super) const RAIL_WIDTH: f32 = 76.;
const RAIL_COVER: f32 = 48.;
/// An expanded row: 48 pixel cover, 8 pixels of padding top and bottom.
const ROW_COVER: f32 = 48.;
const ROW_HEIGHT: f32 = 64.;

/// What the sidebar keeps between frames.
pub(super) struct LibraryPane {
    pub items: Vec<Item>,
    /// The three songs heard last.
    pub recent: Vec<Track>,
    /// A picture for every artist and record, for their pages.
    pub covers: HashMap<String, catalog::GroupArt>,
    /// What the library looked like when the list was last built: songs, liked songs
    /// and each playlist's size, so a change anywhere asks for a new list.
    stamp: (usize, usize, Vec<(i64, String, usize)>),
    worker: crate::work::Worker<catalog::Request>,
    results: mpsc::Receiver<(u64, Result<catalog::Built, String>)>,
    version: u64,
    pub building: bool,
    pub query: Entity<InputState>,
    pub search_open: bool,
}
impl LibraryPane {
    pub fn new(window: &mut Window, cx: &mut Context<PlayerApp>) -> Self {
        let (worker, results) =
            crate::work::Worker::new("library-list", |request: catalog::Request, _| {
                catalog::build(&request)
            });
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search in Your Library"));
        Self {
            items: Vec::new(),
            recent: Vec::new(),
            covers: HashMap::new(),
            stamp: (usize::MAX, 0, Vec::new()),
            worker,
            results,
            version: 0,
            building: false,
            query,
            search_open: false,
        }
    }
}

impl PlayerApp {
    /// Ask for the library list again if anything it is made from has changed.
    /// Three small counts are read to decide; the list itself is built off the thread.
    pub(super) fn library_changed(&mut self) {
        self.library.recent =
            self.store.history().unwrap_or_default().into_iter().filter(|t| !t.blocked).take(3).collect();
        let stamp = (
            self.count,
            self.store.count_kind("", "Liked").unwrap_or(0),
            self.store.playlist_picks().unwrap_or_default(),
        );
        if stamp == self.library.stamp {
            return;
        }
        self.library.stamp = stamp;
        self.library.building = true;
        self.library.version = self.library.worker.submit(catalog::Request {
            database: self.data.join("library.sqlite"),
            downloads: download::folder(&self.settings.downloads),
        });
    }
    /// Take a finished list, if one has arrived. True when the sidebar must redraw.
    pub(super) fn library_arrived(&mut self) -> bool {
        let mut changed = false;
        while let Ok((version, result)) = self.library.results.try_recv() {
            if version != self.library.version {
                continue;
            }
            self.library.building = false;
            match result {
                Ok((items, covers)) => {
                    self.library.items = items;
                    self.library.covers = covers;
                    self.request_group_art();
                }
                Err(error) => rillune_core::secret::log(format_args!("Rillune library list: {error}")),
            }
            changed = true;
        }
        changed
    }
    /// Fetch the service's picture for each artist or record on show that has no
    /// cover file, through the same fetcher service cards use.
    pub(super) fn request_group_art(&mut self) {
        let kind = match self.page {
            Page::Artists => "Artist",
            Page::Albums => "Album",
            _ => "",
        };
        // The groups on the page, then the artists and records in Your Library that
        // came without a cover.
        let mut wanted: Vec<(&str, String)> = if kind.is_empty() {
            Vec::new()
        } else {
            self.groups.iter().map(|(name, _)| (kind, name.clone())).collect()
        };
        wanted.extend(self.library.items.iter().filter_map(|item| match item.kind {
            Kind::Artist if item.covers.is_empty() => Some(("Artist", item.name.clone())),
            Kind::Album if item.covers.is_empty() => Some(("Album", item.name.clone())),
            _ => None,
        }));
        let cards: Vec<crate::source::Card> = wanted
            .iter()
            .filter_map(|(kind, name)| {
                let key = catalog::group_key(kind, name);
                let art = self.library.covers.get(&key)?;
                if art.cover.as_ref().is_some_and(|c| c.is_file()) || art.thumbnail.is_empty() {
                    return None;
                }
                Some(crate::source::Card {
                    kind: crate::source::Kind::Artist,
                    id: key,
                    title: name.clone(),
                    subtitle: String::new(),
                    thumbnail: art.thumbnail.clone(),
                    track: None,
                })
            })
            .collect();
        self.request_card_art(&cards);
    }
    /// The picture to draw for a group: its cover file, or the fetched picture.
    pub(super) fn group_picture(&self, kind: &str, name: &str) -> Option<PathBuf> {
        let key = catalog::group_key(kind, name);
        self.library
            .covers
            .get(&key)
            .and_then(|art| art.cover.clone())
            .filter(|c| c.is_file())
            .or_else(|| self.card_art.get(&key).cloned())
    }
    /// Expanded or the collapsed rail; the Classic window mode is always the rail.
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.expanded_sidebar() {
            match self.desktop.sidebar_width {
                width if width >= crate::theme::DRAWER_MIN => width.min(crate::theme::DRAWER_MAX),
                _ => crate::theme::DRAWER,
            }
            .min(crate::theme::drawer_room(
                self.viewport_width,
                self.right_panel,
                self.settings.right_panel_width,
            ))
        } else {
            RAIL_WIDTH
        }
    }
    /// The sidebar's edge pulled to `x`: wider or narrower, folded into the rail when
    /// pushed far enough in, and back out when pulled again.
    pub(super) fn pull_sidebar(&mut self, viewport: f32, x: f32, cx: &mut Context<Self>) {
        let width = if self.desktop.sidebar_right() { viewport - x } else { x } - crate::theme::LAYOUT_PADDING;
        let open = width >= crate::theme::DRAWER_LETS_GO;
        if open && crate::theme::panel_crowds_sidebar(self.viewport_width, self.right_panel) {
            self.right_panel = false;
        }
        self.settings.sidebar_expanded = open;
        if open {
            self.desktop.sidebar_width = width.clamp(crate::theme::DRAWER_MIN, crate::theme::DRAWER_MAX);
        }
        cx.notify();
    }
    /// The strip along the sidebar's edge that it is pulled by.
    fn sidebar_edge(&self) -> AnyElement {
        div()
            .id("sidebar-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(crate::theme::PANEL_EDGE_WIDTH))
            .map(|edge| {
                if self.desktop.sidebar_right() {
                    edge.left(px(-10.))
                } else {
                    edge.right(px(-10.))
                }
            })
            .occlude()
            .cursor_col_resize()
            .group("sidebar-edge")
            .on_drag(SidebarEdge, move |_, _, _, cx| cx.new(|_| DragPixel))
            .child(
                div()
                    .absolute()
                    .left(px(5.))
                    .top(relative(crate::theme::PANEL_EDGE_INSET))
                    .bottom(relative(crate::theme::PANEL_EDGE_INSET))
                    .w(px(crate::theme::PANEL_EDGE_BAR))
                    .rounded(px(1.))
                    .group_hover("sidebar-edge", |bar| {
                        bar.bg(self.accent().opacity(crate::theme::PANEL_EDGE_ALPHA))
                    }),
            )
            .into_any_element()
    }
    pub(super) fn save_desktop(&self) {
        if self.writable
            && let Err(error) = self.store.save_state(super::desktop::KEY, &self.desktop)
        {
            rillune_core::secret::log(format_args!("Rillune persistence: {error}"));
        }
    }
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let open = !self.expanded_sidebar();
        // In a narrow window the open panel holds the sidebar to its rail; asking for
        // the sidebar puts the panel away rather than doing nothing.
        if open && crate::theme::panel_crowds_sidebar(self.viewport_width, self.right_panel) {
            self.right_panel = false;
        }
        self.settings.sidebar_expanded = open;
        self.save();
        cx.notify();
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let drawer = self.expanded_sidebar();
        div()
            .relative()
            .w(px(self.sidebar_width()))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.places(drawer, cx))
            .child(self.library_card(drawer, cx))
            .child(self.sidebar_edge())
            .into_any_element()
    }

    /// The card of places above the library.
    fn places(&self, drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut card = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(self.radius(crate::theme::RADIUS_EXTRA_LARGE * 0.6)))
            .bg(self.panel())
            .p(px(if drawer { 8. } else { 10. }))
            .gap(px(2.))
            .when(!drawer, |card| card.items_center());
        for (id, label, glyph, page) in [
            ("nav-home", "Home", "home", Page::Home),
            ("nav-stats", "Stats", "stats", Page::Stats),
            ("nav-queue", "Queue", "queue", Page::Queue),
            ("nav-history", "Recently played", "history", Page::History),
        ] {
            card = card.child(self.place(id, label, glyph, page, drawer, cx));
        }
        card.into_any_element()
    }

    fn place(
        &self,
        id: &'static str,
        label: &'static str,
        glyph: &'static str,
        page: Page,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.page == page;
        let state = self.foreground();
        let colour = if selected { self.foreground() } else { self.muted() };
        div()
            .id(id)
            .flex()
            .items_center()
            .cursor_pointer()
            .rounded(px(self.radius(crate::theme::RADIUS_MEDIUM)))
            .when(drawer, |row| row.w_full().h(px(40.)).gap(px(14.)).px(px(12.)))
            .when(!drawer, |row| {
                let label = SharedString::from(label);
                row.size(px(44.))
                    .justify_center()
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            })
            .when(selected, |row| row.bg(state.opacity(0.08)))
            .hover(|style| style.bg(state.opacity(crate::theme::HOVER_STATE)))
            .active(|style| style.bg(state.opacity(crate::theme::PRESSED_STATE)))
            .child(icon(glyph).size(px(22.)).text_color(if selected {
                self.accent()
            } else {
                colour
            }))
            .when(drawer, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(desktop::fs(15.))
                        .font_weight(if selected {
                            FontWeight::BOLD
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(colour)
                        .child(label),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(page.clone(), cx)))
            .into_any_element()
    }

    fn library_card(&self, drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let query = self.library.query.read(cx).value().to_string();
        let shown = catalog::visible(
            &self.library.items,
            &self.desktop.library_filter,
            &query,
            &self.desktop.library_sort,
            &self.desktop.pinned,
        );
        let mut card = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(px(self.radius(crate::theme::RADIUS_EXTRA_LARGE * 0.6)))
            .bg(self.panel())
            .pt(px(10.))
            .pb(px(8.));
        card = card.child(self.library_head(drawer, cx));
        if drawer {
            card = card
                .child(self.library_pills(cx))
                .when(query.is_empty(), |card| card.child(self.library_recent(cx)))
                .child(self.library_tools(&query, cx));
        }
        let list = div()
            .id("sidebar-playlists")
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_sidebar)
            .when(drawer, |list| list.px(px(8.)))
            .when(drawer && self.desktop.library_grid, |list| {
                list.flex_row().flex_wrap().content_start()
            })
            .when(!drawer, |list| list.items_center().gap(px(6.)).pt(px(4.)))
            .children(
                shown
                    .iter()
                    .enumerate()
                    .map(|(at, item)| self.library_entry(at, item, drawer, cx)),
            )
            .when(shown.is_empty(), |list| {
                list.child(self.library_empty(drawer, &query, cx))
            });
        card = card.child(self.scrolled(list, &self.scroll_sidebar));
        card = card.child(self.library_foot(drawer, cx));
        card.into_any_element()
    }

    /// The three songs heard last, with the way to the rest.
    fn library_recent(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.library.recent.is_empty() || self.viewport_height < 760. {
            return div().into_any_element();
        }
        let state = self.foreground();
        let playing = self.state.queue.current().map(|t| t.id.clone()).unwrap_or_default();
        div()
            .w_full()
            .flex_none()
            .px(px(8.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(desktop::fs(15.)).font_weight(FontWeight::BOLD).child("Recently played"))
                    .child(
                        div()
                            .id("recent-all")
                            .text_size(desktop::fs(13.))
                            .text_color(self.muted())
                            .cursor_pointer()
                            .hover(|t| t.text_color(state))
                            .child("History")
                            .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::History, cx))),
                    ),
            )
            .children(self.library.recent.iter().enumerate().map(|(i, track)| {
                let on = track.id == playing;
                div()
                    .id(("recent", i))
                    .h(px(56.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(self.radius(6.)))
                    .cursor_pointer()
                    .hover(|r| r.bg(state.opacity(0.06)))
                    .child(self.cover_at(track, 44., self.radius(6.), self.raised(), 18.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(desktop::fs(15.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if on { self.accent() } else { state })
                                    .child(track.title.clone()),
                            )
                            .child(
                                self.artist_links(format!("recent-{i}"), track, state, cx)
                                    .text_size(desktop::fs(13.))
                                    .text_color(self.muted()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let songs = this.library.recent.clone();
                        this.command(Command::Choose(songs, i), cx);
                    }))
            }))
            .child(div().mx(px(8.)).mt(px(4.)).h(px(1.)).bg(self.hairline().opacity(0.5)))
            .into_any_element()
    }

    /// "Your Library": the mark that collapses and expands it, and the create button.
    fn library_head(&self, drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let state = self.foreground();
        let toggle = div()
            .id("library-toggle")
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(40.))
            .px(px(if drawer { 8. } else { 0. }))
            .rounded(px(self.radius(crate::theme::RADIUS_SMALL)))
            .cursor_pointer()
            .text_color(self.muted())
            .hover(|style| style.text_color(state))
            .when(!drawer, |toggle| toggle.w(px(44.)).justify_center())
            .tooltip(move |window, cx| {
                Tooltip::new(if drawer {
                    "Collapse Your Library"
                } else {
                    "Expand Your Library"
                })
                .build(window, cx)
            })
            .child(icon("library").size(px(24.)))
            .when(drawer, |toggle| {
                toggle.child(
                    div()
                        .text_size(desktop::fs(16.))
                        .font_weight(FontWeight::BOLD)
                        .child("Your Library"),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
        let create = div()
            .id("playlist-add")
            .size(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(self.muted())
            .bg(if drawer { self.raised() } else { self.panel() })
            .hover(|style| style.bg(self.highest()).text_color(state))
            .active(|style| style.bg(state.opacity(crate::theme::PRESSED_STATE)))
            .tooltip(|window, cx| Tooltip::new("Create playlist").build(window, cx))
            .child(icon("add").size(px(18.)))
            .on_click(cx.listener(|this, _, window, cx| this.open_playlist_modal(None, window, cx)));
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .when(drawer, |head| head.justify_between().px(px(8.)).pb(px(6.)))
            .when(!drawer, |head| head.flex_col().gap(px(6.)).pb(px(6.)))
            .child(toggle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(create)
                    .when(drawer, |row| {
                        row.child(
                            glyph_button(
                                "library-grid",
                                if self.desktop.library_grid {
                                    "Show as list"
                                } else {
                                    "Show as grid"
                                },
                                if self.desktop.library_grid { "menu" } else { "grid" },
                                self.muted(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.desktop.library_grid = !this.desktop.library_grid;
                                this.save_desktop();
                                cx.notify();
                            })),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Playlists, Artists, Albums, Downloaded. One can be on at a time; pressing it
    /// again, or the cross in front, turns it off.
    fn library_pills(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.desktop.library_filter.clone();
        let mut row = div()
            .id("library-pills")
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .pb(px(8.))
            .overflow_x_scroll();
        for (index, name) in desktop::FILTERS.iter().enumerate() {
            let on = current == *name || (current.is_empty() && index == 0);
            row = row.child(
                div()
                    .id(("library-filter", index))
                    .h(px(30.))
                    .px(px(10.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(desktop::fs(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .when(on, |pill| pill.bg(self.accent_container()).text_color(self.on_accent_container()))
                    .when(!on, |pill| {
                        let wash = self.foreground();
                        pill.bg(wash.opacity(0.08))
                            .text_color(self.foreground())
                            .hover(|style| style.bg(wash.opacity(0.14)))
                    })
                    .child(if *name == "Local files" { "Local" } else { *name })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.desktop.library_filter = (*name).into();
                        this.save_desktop();
                        cx.notify();
                    })),
            );
        }
        // Four pills are wider than the drawer, so the row scrolls sideways the way
        // Spotify's does, and fades out at the edge to say there is more.
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .child(row)
            .when(self.sidebar_width() < 320., |wrap| {
                wrap.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h(px(30.))
                        .w(px(24.))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(self.panel().opacity(0.), 0.),
                            linear_color_stop(self.panel(), 0.9),
                        )),
                )
            })
            .into_any_element()
    }

    /// The search glyph that opens into a field, and the sort menu.
    fn library_tools(&self, query: &str, cx: &mut Context<Self>) -> AnyElement {
        let open = self.library.search_open || !query.is_empty();
        let owner = cx.entity();
        let sort = self.desktop.library_sort.clone();
        let search: AnyElement = if open {
            div()
                .flex_1()
                .min_w_0()
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .rounded(px(self.radius(crate::theme::RADIUS_SMALL)))
                .bg(self.raised())
                .child(icon("search").size(px(16.)).text_color(self.muted()))
                .child(
                    Input::new(&self.library.query)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .small()
                        .flex_1(),
                )
                .child(
                    glyph_button("library-search-close", "Close search", "close", self.muted())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.library.query.update(cx, |input, cx| input.set_value("", window, cx));
                            this.library.search_open = false;
                            this.key_focus.focus(window);
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .child(
                    glyph_button("library-search", "Search in Your Library", "search", self.muted())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.library.search_open = true;
                            let handle = this.library.query.read(cx).focus_handle(cx);
                            handle.focus(window);
                            cx.notify();
                        })),
                )
                .into_any_element()
        };
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .pb(px(4.))
            .child(search)
            .child(
                Button::new("library-sort")
                    .ghost()
                    .small()
                    .label(sort.clone())
                    .icon(icon("sort"))
                    .tooltip("Sort Your Library")
                    .dropdown_menu_with_anchor(Corner::TopRight, move |menu: PopupMenu, _, _| {
                        let mut menu = menu.label("Sort by");
                        for order in desktop::LIBRARY_SORTS {
                            let owner = owner.clone();
                            menu = menu.item(
                                PopupMenuItem::new(order).checked(sort == order).on_click(
                                    move |_, _, cx| {
                                        owner.update(cx, |this, cx| {
                                            this.desktop.library_sort = order.into();
                                            this.save_desktop();
                                            cx.notify();
                                        })
                                    },
                                ),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element()
    }

    fn library_empty(&self, drawer: bool, query: &str, cx: &mut Context<Self>) -> AnyElement {
        if !drawer {
            return div().into_any_element();
        }
        let (title, body) = if self.library.building && self.library.items.is_empty() {
            ("Reading your library…", "")
        } else if !query.is_empty() {
            ("Nothing matches", "Try another word, or clear the search.")
        } else if self.desktop.library_filter == "Local files" {
            (
                "No music from this computer yet",
                "Add songs or a folder with the two buttons below, and they show here.",
            )
        } else if self.desktop.library_filter == "Albums" {
            (
                "No albums saved yet",
                "Like a song, or put it in a playlist, and its album shows here.",
            )
        } else if self.desktop.library_filter == "Artists" {
            (
                "No artists saved yet",
                "Like a song, or put it in a playlist, and its artist shows here.",
            )
        } else {
            (
                "Create your first playlist",
                "It's easy, we'll help you. Bring one in from Spotify, Deezer, Apple Music or a file too.",
            )
        };
        div()
            .m(px(8.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(self.radius(crate::theme::RADIUS_SMALL)))
            .bg(self.raised())
            .child(
                div()
                    .text_size(desktop::fs(15.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .when(!body.is_empty(), |card| {
                card.child(
                    div()
                        .text_size(desktop::fs(13.))
                        .line_height(desktop::fs(18.))
                        .text_color(self.muted())
                        .child(body),
                )
            })
            .when(query.is_empty() && matches!(self.desktop.library_filter.as_str(), "" | "Playlists"), |card| {
                card.child(
                    div().flex().gap(px(8.)).child(
                        Button::new("library-empty-create")
                            .small()
                            .label("Create playlist")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_playlist_modal(None, window, cx)
                            })),
                    )
                    .child(
                        Button::new("library-empty-import")
                            .small()
                            .ghost()
                            .label("Import")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.modal = Modal::Import;
                                cx.notify();
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    /// Where an item goes when it is pressed.
    fn item_page(item: &Item) -> Page {
        match &item.kind {
            Kind::Liked => Page::Liked,
            Kind::Songs => Page::Library,
            Kind::Playlist(id) => Page::Playlist(*id),
            Kind::Artist => Page::Group {
                kind: "Artist",
                name: item.name.clone(),
            },
            Kind::Album => Page::Group {
                kind: "Album",
                name: item.name.clone(),
            },
        }
    }

    fn library_entry(&self, at: usize, item: &Item, drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let page = Self::item_page(item);
        let selected = self.page == page;
        let playing_here = self.playing_from(item);
        let pinned = matches!(item.kind, Kind::Playlist(id) if self.desktop.pinned.contains(&id))
            || item.kind == Kind::Liked;
        let state = self.foreground();
        let radius = self.radius(if item.round() { 999. } else { 4. });
        let name = item.name.clone();
        let tip = format!("{} · {}", item.name, item.subtitle());
        let opening = page.clone();
        let base = div()
            .id(("library-item", at))
            .flex_shrink_0()
            .flex()
            .items_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(opening.clone(), cx)));
        let entry = if drawer && !self.desktop.library_grid {
            base.w_full()
                .h(px(ROW_HEIGHT))
                .gap(px(12.))
                .px(px(8.))
                .rounded(px(self.radius(6.)))
                .when(selected, |row| row.bg(state.opacity(0.1)))
                .when(!selected, |row| row.hover(|style| style.bg(state.opacity(0.06))))
                .active(|style| style.bg(state.opacity(0.14)))
                .child(self.item_cover(item, ROW_COVER, radius))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .truncate()
                                .text_size(desktop::fs(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if playing_here {
                                    self.accent()
                                } else {
                                    self.foreground()
                                })
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .text_size(desktop::fs(13.))
                                .text_color(self.muted())
                                .when(pinned, |line| {
                                    line.child(icon("pin").size(px(12.)).text_color(self.accent()))
                                })
                                .when(item.downloaded(), |line| {
                                    line.child(
                                        icon("downloaded").size(px(13.)).text_color(self.accent()),
                                    )
                                })
                                .child(div().min_w_0().truncate().child(item.subtitle())),
                        ),
                )
                .when(playing_here, |row| {
                    row.child(icon("volume").size(px(16.)).text_color(self.accent()))
                })
        } else if drawer {
            // The grid: two covers to a row, names under them.
            base.w(px((crate::theme::DRAWER - 16.) / 2.))
                .flex_col()
                .items_start()
                .gap(px(6.))
                .p(px(8.))
                .rounded(px(self.radius(6.)))
                .when(selected, |cell| cell.bg(state.opacity(0.1)))
                .when(!selected, |cell| cell.hover(|style| style.bg(state.opacity(0.06))))
                .child(self.item_cover(item, (crate::theme::DRAWER - 16.) / 2. - 16., radius))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(desktop::fs(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if playing_here {
                            self.accent()
                        } else {
                            self.foreground()
                        })
                        .child(name.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(desktop::fs(12.5))
                        .text_color(self.muted())
                        .child(item.subtitle()),
                )
        } else {
            // The rail: a square, ringed when it is the page on show, named on hover.
            base.size(px(RAIL_COVER + 8.))
                .justify_center()
                .rounded(px(self.radius(8.)))
                .when(selected, |cell| cell.bg(state.opacity(0.12)))
                .hover(|style| style.bg(state.opacity(0.08)))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    div()
                        .relative()
                        .child(self.item_cover(item, RAIL_COVER, radius))
                        .when(playing_here, |cover| {
                            cover.child(
                                div()
                                    .absolute()
                                    .right(px(-3.))
                                    .bottom(px(-3.))
                                    .size(px(16.))
                                    .rounded_full()
                                    .bg(self.accent())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("volume").size(px(10.)).text_color(self.on_accent())),
                            )
                        }),
                )
        };
        self.item_menu(entry, item, cx)
    }

    /// Whether the song on show came from this item, by what the queue is playing.
    fn playing_from(&self, item: &Item) -> bool {
        let Some(current) = self.state.queue.current() else {
            return false;
        };
        if !self.state.playing {
            return false;
        }
        match &item.kind {
            Kind::Artist => current.artist.trim() == item.name,
            Kind::Album => current.album.trim() == item.name && current.artist.trim() == item.artist,
            _ => false,
        }
    }

    /// Right-click: play, pin, choose a cover, rename, delete.
    fn item_menu(&self, entry: Stateful<Div>, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity().clone();
        let item = item.clone();
        entry
            .context_menu(move |menu: PopupMenu, _, cx| {
                let mut menu = menu.min_w(px(crate::theme::ROW_MENU_WIDTH));
                let play_owner = owner.clone();
                let playing = item.clone();
                menu = menu.item(PopupMenuItem::new("Play").on_click(move |_, _, cx| {
                    play_owner.update(cx, |this, cx| this.play_item(&playing, false, cx));
                }));
                let shuffle_owner = owner.clone();
                let shuffling = item.clone();
                menu = menu.item(PopupMenuItem::new("Shuffle play").on_click(move |_, _, cx| {
                    shuffle_owner.update(cx, |this, cx| this.play_item(&shuffling, true, cx));
                }));
                if let Kind::Playlist(id) = item.kind {
                    let pinned = owner.read(cx).desktop.pinned.contains(&id);
                    menu = menu.separator();
                    let pin_owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(if pinned { "Unpin playlist" } else { "Pin playlist" })
                            .on_click(move |_, _, cx| {
                                pin_owner.update(cx, |this, cx| {
                                    this.desktop.toggle_pin(id);
                                    this.save_desktop();
                                    cx.notify();
                                });
                            }),
                    );
                    let cover_owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new("Choose cover image…").on_click(
                        move |_, _, cx| {
                            cover_owner.update(cx, |this, cx| this.choose_playlist_cover(id, cx));
                        },
                    ));
                    let rename_owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new("Rename").on_click(move |_, window, cx| {
                        rename_owner.update(cx, |this, cx| this.open_playlist_modal(Some(id), window, cx));
                    }));
                    let export_owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new("Export…").on_click(move |_, _, cx| {
                        export_owner.update(cx, |this, cx| this.export_playlist(id, cx));
                    }));
                    menu = menu.separator();
                    let delete_owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new("Delete playlist").on_click(
                        move |_, _, cx| {
                            delete_owner.update(cx, |this, cx| this.ask_delete_playlist(id, cx));
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }

    /// Play everything an item holds, from the top or shuffled.
    pub(super) fn play_item(&mut self, item: &Item, shuffle: bool, cx: &mut Context<Self>) {
        let songs = match &item.kind {
            Kind::Liked => self.all_songs("Liked"),
            Kind::Songs => self.all_songs("Local"),
            Kind::Playlist(id) => self.store.playlist(*id).unwrap_or_default(),
            Kind::Artist => self.store.group_songs("Artist", &item.name).unwrap_or_default(),
            Kind::Album => self.store.group_songs("Album", &item.name).unwrap_or_default(),
        };
        if songs.is_empty() {
            self.status = format!("{} has nothing to play yet.", item.name);
            cx.notify();
            return;
        }
        let start = if shuffle { fastrand::usize(..songs.len()) } else { 0 };
        if shuffle != self.state.queue.shuffle {
            Arc::make_mut(&mut self.state.queue).shuffle = shuffle;
            self.queue_change(cx);
        }
        self.command(Command::Choose(songs, start), cx);
    }

    /// A picture of the listener's own for a playlist.
    pub(super) fn choose_playlist_cover(&mut self, id: i64, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "webp"]);
        self.ask_file(dialog, cx, move |app, path, _| {
            app.desktop
                .playlist_covers
                .insert(id, path.to_string_lossy().into_owned());
            app.save_desktop();
            app.status = "Cover changed.".into();
        });
    }

    /// The picture that stands for an item: the listener's own choice, a 2×2 mosaic
    /// of its first four covers, one cover, or a mark on a quiet square.
    pub(super) fn item_cover(&self, item: &Item, size: f32, radius: f32) -> AnyElement {
        // A picture's corner is not clamped the way a box's is; past half the side it
        // stops being drawn round at all.
        let radius = radius.min(size / 2.);
        let frame = div()
            .size(px(size))
            .flex_none()
            .rounded(px(radius))
            .overflow_hidden();
        if let Kind::Playlist(id) = item.kind
            && let Some(own) = self.desktop.playlist_covers.get(&id).map(PathBuf::from)
            && own.is_file()
        {
            return frame
                .child(img(own).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        if item.kind == Kind::Liked {
            // Spotify's liked songs square: a deep gradient with a white heart.
            let accent = self.accent();
            return frame
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(hsla(accent.h, accent.s.max(0.55), 0.32, 1.), 0.),
                    linear_color_stop(hsla(accent.h, (accent.s * 0.7).max(0.35), 0.72, 1.), 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(icon("liked").size(px(size * 0.42)).text_color(white()))
                .into_any_element();
        }
        let mut covers: Vec<PathBuf> = item
            .covers
            .iter()
            .filter(|c| c.is_file())
            .cloned()
            .collect();
        if covers.is_empty() {
            match item.kind {
                Kind::Artist => covers.extend(self.group_picture("Artist", &item.name)),
                Kind::Album => covers.extend(self.group_picture("Album", &item.name)),
                _ => {}
            }
        }
        if covers.len() >= 4 && matches!(item.kind, Kind::Playlist(_) | Kind::Songs) {
            let half = size / 2.;
            let r = px(radius);
            let tile = |path: &PathBuf| {
                img(self.cover_file(path.clone(), half))
                    .size(px(half))
                    .object_fit(ObjectFit::Cover)
            };
            // Images are clipped to rectangles, so each corner tile rounds its own
            // outer corner.
            return frame
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .child(tile(&covers[0]).rounded_tl(r))
                        .child(tile(&covers[1]).rounded_tr(r)),
                )
                .child(
                    div()
                        .flex()
                        .child(tile(&covers[2]).rounded_bl(r))
                        .child(tile(&covers[3]).rounded_br(r)),
                )
                .into_any_element();
        }
        if let Some(first) = covers.first() {
            return frame
                .child(
                    img(self.cover_file(first.clone(), size))
                        .size_full()
                        .rounded(px(radius))
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element();
        }
        let glyph = match item.kind {
            Kind::Artist => "artist",
            Kind::Album => "albums",
            Kind::Songs => "library",
            _ => "note",
        };
        frame
            .bg(self.highest())
            .flex()
            .items_center()
            .justify_center()
            .child(icon(glyph).size(px(size * 0.42)).text_color(self.muted()))
            .into_any_element()
    }

    /// Add music, import a folder and Settings, at the foot of the library.
    fn library_foot(&self, drawer: bool, cx: &mut Context<Self>) -> AnyElement {
        let tool = |id: &'static str, label: &'static str, glyph: &'static str, this: &Self| {
            let state = this.foreground();
            let selected = id == "settings" && this.settings_open;
            div()
                .id(id)
                .size(px(36.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_color(if selected { this.on_accent() } else { this.muted() })
                .when(selected, |b| b.bg(this.accent()))
                .when(!selected, |b| {
                    b.hover(|style| style.bg(state.opacity(crate::theme::HOVER_STATE)).text_color(state))
                })
                .active(|style| style.bg(state.opacity(crate::theme::PRESSED_STATE)))
                .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                .child(icon(glyph).size(px(20.)))
        };
        let open_import = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.modal = Modal::Import;
            cx.notify();
        });
        let open_settings = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.settings_open = true;
            cx.notify();
        });
        if !drawer {
            return div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(6.))
                .gap(px(4.))
                .child(tool("add-files", "Import music", "import", self).on_click(open_import))
                .child(tool("settings", "Settings", "settings", self).on_click(open_settings))
                .into_any_element();
        }
        let line = |id: &'static str, label: &'static str, glyph: &'static str, key: &'static str, this: &Self| {
            let state = this.foreground();
            div()
                .id(id)
                .w_full()
                .h(px(44.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(14.))
                .rounded(px(this.radius(crate::theme::RADIUS_MEDIUM)))
                .cursor_pointer()
                .text_color(this.muted())
                .hover(|b| b.bg(state.opacity(crate::theme::HOVER_STATE)).text_color(state))
                .child(icon(glyph).size(px(20.)))
                .child(div().flex_1().text_size(desktop::fs(15.)).font_weight(FontWeight::SEMIBOLD).child(label))
                .child(div().text_size(desktop::fs(12.)).text_color(this.outline()).child(key))
        };
        div()
            .w_full()
            .flex_shrink_0()
            .px(px(8.))
            .pt(px(6.))
            .border_t_1()
            .border_color(self.hairline().opacity(0.5))
            .child(line("add-files", "Import music", "import", "", self).on_click(open_import))
            .child(line("settings", "Settings", "settings", "Ctrl ,", self).on_click(open_settings))
            .into_any_element()
    }
}
