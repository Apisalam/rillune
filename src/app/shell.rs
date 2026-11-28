use super::*;
use crate::app::row_menu::{RowPlace, row_actions, row_label};
use crate::download;
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};

impl PlayerApp {
    pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        // The brand block holds the width of the sidebar below it, which is how
        // Riff's `.titlebar .app-logo` lines up with `.sidebar`.
        let column = if self.expanded_sidebar() {
            crate::theme::DRAWER
        } else {
            crate::theme::RAIL
        };
        // The bar packs its gaps tighter before it would rather push the window buttons
        // off the screen than lose them.
        let gap = if self.viewport_width < crate::theme::TOP_NAV_COMPACT_BELOW {
            crate::theme::TOP_NAV_GAP_COMPACT
        } else {
            crate::theme::TOP_NAV_GAP
        };
        div()
            .flex()
            .items_center()
            .h(px(crate::theme::TOP_NAV))
            .gap(px(gap))
            .px(px(crate::theme::TOP_NAV_PADDING))
            .child(
                div()
                    .id(("brand-bar", 0usize))
                    .w(px(column))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    // Windows moves a window by its caption, which this marks; Linux needs the
                    // explicit request.
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    // Double-clicking a bar of chrome maximises and puts it back, which is
                    // what a listener expects a bar to do.
                    .on_click(|event: &gpui::ClickEvent, window, _| {
                        if event.click_count() >= 2 {
                            window.zoom_window();
                        }
                    })
                    .child(
                        div()
                            .size(px(32.))
                            .rounded(px(crate::theme::RADIUS_SMALL))
                            .bg(self.accent())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("brand").size(px(22.)).text_color(self.on_accent())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(crate::theme::TRACK_TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child("Rillune"),
                            )
                            .child(
                                div()
                                    .text_size(px(crate::theme::CHIP))
                                    .text_color(self.muted())
                                    .truncate()
                                    .child("by apisalam"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .gap(px(gap))
                    .child(
                        button(("nav-back", 0usize), "Go back", IconName::ChevronLeft)
                            .disabled(self.back.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    )
                    .child(
                        button(
                            ("nav-forward", 1usize),
                            "Go forward",
                            IconName::ChevronRight,
                        )
                        .disabled(self.forward.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx))),
                    ),
            )
            // The empty middle of the bar is the part of the window you can drag it
            // by: a client-decorated window has no title bar of its own to grab, and
            // before this only the little block with the mark could move the window.
            .child(
                div()
                    .id(("drag-bar", 1usize))
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    // Windows moves a window by its caption, which this marks; Linux needs the
                    // explicit request.
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .on_click(|event: &gpui::ClickEvent, window, _| {
                        if event.click_count() >= 2 {
                            window.zoom_window();
                        }
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(crate::theme::SEARCH_MIN))
                    .max_w(px(crate::theme::SEARCH_MAX))
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(crate::theme::SEARCH_FIELD))
                            .rounded_full()
                            .bg(if self.suggestions {
                                self.raised()
                            } else {
                                self.panel()
                            })
                            .hover(|field| field.bg(self.raised()))
                            // A press anywhere else closes the suggestions. Clicking a
                            // plain part of the window does not take focus from the field,
                            // so blurring alone never closed them. They go a beat late so
                            // a press on a suggestion still lands on it.
                            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                                // A press anywhere else ends typing: the caret leaves the
                                // field, and an open list closes a beat later.
                                if this.search.read(cx).focus_handle(cx).is_focused(window) {
                                    this.key_focus.focus(window);
                                }
                                if this.suggestions {
                                    this.suggestions_until = Some(
                                        Instant::now()
                                            + Duration::from_millis(crate::theme::SUGGESTIONS_LINGER_MS),
                                    );
                                    this.wake(cx);
                                }
                            }))
                            .px(px(crate::theme::SEARCH_PADDING))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon("search").size(px(18.)).text_color(self.muted()))
                            .child(
                                Input::new(&self.search)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .flex_1(),
                            )
                            // A field with words in it can be emptied in one press, which
                            // is also the way out of a search that has gone the wrong way.
                            .when(!self.search.read(cx).value().is_empty(), |field| {
                                field.child(
                                    button("search-clear", "Clear search", IconName::Close)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.search.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                            });
                                            this.results.clear();
                                            this.searching = false;
                                            this.suggestions = false;
                                            this.suggestions_until = None;
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(
                                self.suggestions
                                    && matches!(self.modal, Modal::None)
                                    && !self.fullscreen,
                                |v| v.child(deferred(self.search_popup(cx)).with_priority(1)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .gap(px(gap))
                    .child(
                        // Connections live in one place, the Settings tab of that name;
                        // this button opens it there and closes it again.
                        button("connections", "Connections", IconName::Globe).on_click(
                            cx.listener(|this, _, _, cx| {
                                let showing = this.settings_open && this.settings_tab == 3;
                                this.settings_open = !showing;
                                this.settings_tab = 3;
                                this.suggestions = false;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button("min", "Minimize", IconName::WindowMinimize).on_click(cx.listener(
                            |this, _, window, _| {
                                this.minimise_requests += 1;
                                window.minimize_window();
                            },
                        )),
                    )
                    .child(
                        button("max", "Maximize", IconName::WindowMaximize)
                            .on_click(|_, w, _| w.zoom_window()),
                    )
                    // The way out of the app, at the top right, at every width the window
                    // is allowed to be.
                    .child(
                        button("exit", "Close", IconName::Close).on_click(cx.listener(
                            |this, _, window, cx| {
                                if this.close_requested(window, cx) {
                                    cx.quit();
                                }
                            },
                        )),
                    ),
            )
            .into_any_element()
    }
    /// The window has no title bar of its own, so its edges have to be the handle: a
    /// thin strip along each edge and a wider one at each corner, which shows the resize
    /// cursor the edge deserves and hands the press to the compositor. Without them the
    /// window can only be resized where the toolkit happens to have put its own hitbox,
    /// which is not where a listener aims.
    pub(super) fn resize_handles(&self) -> AnyElement {
        let grab = px(crate::theme::RESIZE_GRAB);
        let corner = px(crate::theme::RESIZE_CORNER);
        let strip = |edge: gpui::ResizeEdge, cursor: gpui::CursorStyle, element: gpui::Div| {
            element
                .absolute()
                .cursor(cursor)
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| {
                    window.start_window_resize(edge)
                })
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .child(strip(
                gpui::ResizeEdge::Top,
                gpui::CursorStyle::ResizeUpDown,
                div().top_0().left_0().w_full().h(grab),
            ))
            .child(strip(
                gpui::ResizeEdge::Bottom,
                gpui::CursorStyle::ResizeUpDown,
                div().bottom_0().left_0().w_full().h(grab),
            ))
            .child(strip(
                gpui::ResizeEdge::Left,
                gpui::CursorStyle::ResizeLeftRight,
                div().left_0().top_0().h_full().w(grab),
            ))
            .child(strip(
                gpui::ResizeEdge::Right,
                gpui::CursorStyle::ResizeLeftRight,
                div().right_0().top_0().h_full().w(grab),
            ))
            // Corners come last, so a pointer that aims at one gets the corner.
            .child(strip(
                gpui::ResizeEdge::TopLeft,
                gpui::CursorStyle::ResizeUpLeftDownRight,
                div().top_0().left_0().w(corner).h(corner),
            ))
            .child(strip(
                gpui::ResizeEdge::TopRight,
                gpui::CursorStyle::ResizeUpRightDownLeft,
                div().top_0().right_0().w(corner).h(corner),
            ))
            .child(strip(
                gpui::ResizeEdge::BottomLeft,
                gpui::CursorStyle::ResizeUpRightDownLeft,
                div().bottom_0().left_0().w(corner).h(corner),
            ))
            .child(strip(
                gpui::ResizeEdge::BottomRight,
                gpui::CursorStyle::ResizeUpLeftDownRight,
                div().bottom_0().right_0().w(corner).h(corner),
            ))
            .into_any_element()
    }

    /// Riff keeps two sidebar states: `.sidebar` is an 84 pixel icon rail, and
    /// `body.sidebar-expanded .sidebar` is a 296 pixel drawer. Rillune opens in
    /// the drawer, which is the state the design shows.
    pub(super) fn expanded_sidebar(&self) -> bool {
        self.settings.mode != "Classic" && self.settings.sidebar_expanded
    }
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let drawer = self.expanded_sidebar();
        let mut side = div()
            .w(px(if drawer {
                crate::theme::DRAWER
            } else {
                crate::theme::RAIL
            }))
            .h_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .rounded(px(crate::theme::RADIUS_EXTRA_LARGE))
            .bg(self.panel())
            .when(drawer, |rail| {
                rail.pt(px(crate::theme::SIDEBAR_PADDING))
                    .px(px(crate::theme::SIDEBAR_PADDING))
                    .pb(px(10.))
                    .gap(px(crate::theme::SIDEBAR_GAP))
            })
            .when(!drawer, |rail| {
                rail.py(px(crate::theme::RAIL_PADDING))
                    .gap(px(crate::theme::RAIL_GAP))
                    .items_center()
            });
        for (id, label, glyph, page) in [
            ("nav-home", "Home", "home", Page::Home),
            ("nav-library", "Library", "library", Page::Library),
            ("nav-liked", "Liked songs", "liked", Page::Liked),
            ("nav-history", "Recently played", "history", Page::History),
            ("nav-queue", "Queue", "queue", Page::Queue),
        ] {
            side = side.child(self.nav_row(id, label, glyph, page, drawer, cx));
        }
        if drawer {
            side = side.child(self.playlist_header(cx));
            side = side.child(
                self.scrolled(
                    div()
                        .id("sidebar-playlists")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll_sidebar)
                        .children(
                            self.playlists
                                .iter()
                                .map(|(id, name)| self.playlist_row(*id, name, cx)),
                        )
                        .when(self.playlists.is_empty(), |list| {
                            list.child(
                                div()
                                    .px(px(12.))
                                    .py(px(10.))
                                    .text_size(px(12.5))
                                    .line_height(px(18.))
                                    .text_color(self.muted().opacity(0.8))
                                    .child("No playlists yet. Press + to start one, or bring one in from Spotify, Deezer, Apple Music, TIDAL or a file."),
                            )
                        }),
                    &self.scroll_sidebar,
                ),
            );
        } else {
            // `.rail-divider` then the `.rail-action-group` of 44 pixel squares
            // on `surface-container-high`.
            side = side
                .child(
                    div()
                        .w(px(crate::theme::RAIL_DIVIDER))
                        .h(px(1.))
                        .my(px(4.))
                        .bg(self.raised()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.))
                        .child(self.square_button(
                            "add-files",
                            "Add music",
                            "import",
                            crate::theme::RAIL_ACTION,
                            true,
                            cx,
                        ))
                        .child(self.square_button(
                            "add-folder",
                            "Import folder",
                            "files",
                            crate::theme::RAIL_ACTION,
                            true,
                            cx,
                        )),
                );
        }
        // `.sidebar-bottom-spacer` then `.sb-bottom-icon-bar`.
        side = side.child(div().flex_1().flex_shrink_0().min_h(px(8.)));
        if drawer {
            // Three labelled buttons share 296 pixels. The icon, the gap and the padding
            // left the word "Settings" about half the room it needs, and it was cut. The
            // two import actions become icon squares — which is what they already are in
            // the collapsed sidebar — and Settings keeps a row of its own, at full width,
            // with its name spelled out.
            side = side.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        // A 44 pixel row holding 40 pixel buttons, as Riff measures
                        // `.sb-bottom-icon-bar`.
                        div()
                            .w_full()
                            .h(px(crate::theme::BOTTOM_BAR_H))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(self.square_button(
                                "add-files",
                                "Add music",
                                "import",
                                40.,
                                true,
                                cx,
                            ))
                            .child(self.square_button(
                                "add-folder",
                                "Import folder",
                                "files",
                                40.,
                                true,
                                cx,
                            )),
                    )
                    .child(self.square_button("settings", "Settings", "settings", 40., false, cx)),
            );
        } else {
            side = side.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(crate::theme::RAIL_GAP))
                    .child(self.square_button("settings", "Settings", "settings", 40., false, cx))
                    .child(self.square_button("add-files", "Add music", "import", 40., false, cx))
                    .child(self.square_button(
                        "add-folder",
                        "Import folder",
                        "files",
                        40.,
                        false,
                        cx,
                    )),
            );
        }
        side.into_any_element()
    }
    /// `.nav-item` is a 48 pixel circle with a 24 pixel glyph in the rail and a
    /// full width row in the drawer. The active item sits on `primary` in the
    /// rail and on `primary-container` in the drawer, and every inactive item
    /// takes the 8% `on-surface` state layer on hover and 12% while pressed.
    fn nav_row(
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
        div()
            .id(id)
            .flex()
            .items_center()
            .when(drawer, |row| {
                row.w_full()
                    .h(px(crate::theme::NAV_ITEM))
                    .gap_3()
                    .px(px(12.))
                    .rounded(px(crate::theme::RADIUS_MEDIUM))
            })
            .when(!drawer, |row| {
                row.size(px(crate::theme::NAV_ITEM))
                    .justify_center()
                    .rounded_full()
            })
            .when(selected, |row| {
                row.bg(if drawer {
                    self.accent_container()
                } else {
                    self.accent()
                })
            })
            .when(!selected, |row| {
                row.hover(|style| style.bg(state.opacity(crate::theme::HOVER_STATE)))
                    .active(|style| style.bg(state.opacity(crate::theme::PRESSED_STATE)))
            })
            .child(
                icon(glyph)
                    .size(px(crate::theme::NAV_ICON))
                    .text_color(self.nav_foreground(selected, drawer)),
            )
            .when(drawer, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(crate::theme::TRACK_TITLE))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .text_color(self.nav_foreground(selected, drawer))
                        .child(label),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(page.clone(), cx)))
            .into_any_element()
    }
    /// The glyph and label colour for a nav row: `on-primary` on the rail's
    /// filled circle, `on-primary-container` on a selected drawer row, and
    /// `on-surface` or `on-surface-variant` when it is idle.
    fn nav_foreground(&self, selected: bool, drawer: bool) -> Hsla {
        match (selected, drawer) {
            (true, true) => self.on_accent_container(),
            (true, false) => self.on_accent(),
            (false, true) => self.foreground(),
            (false, false) => self.muted(),
        }
    }
    /// The Playlists header in the drawer: label, count and the create action.
    fn playlist_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(6.))
            .text_size(px(crate::theme::CHIP))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.muted())
            .child("Playlists")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(crate::theme::CHIP))
                            .text_color(self.muted())
                            .child(self.playlists.len().to_string()),
                    )
                    .child(
                        button("playlist-add", "New playlist", IconName::Plus).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.open_playlist_modal(None, window, cx)
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }
    fn playlist_row(&self, id: i64, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.page == Page::Playlist(id);
        let state = self.foreground();
        let owner = cx.entity().clone();
        let naming = name.to_string();
        div()
            .id(("playlist", id as usize))
            .w_full()
            .h(px(40.))
            .flex()
            .items_center()
            .gap_3()
            .px(px(12.))
            .rounded(px(crate::theme::RADIUS_MEDIUM))
            .when(selected, |row| row.bg(self.accent_container()))
            .when(!selected, |row| {
                row.hover(|style| style.bg(state.opacity(crate::theme::HOVER_STATE)))
                    .active(|style| style.bg(state.opacity(crate::theme::PRESSED_STATE)))
            })
            .child(
                icon("playlists")
                    .size(px(20.))
                    .text_color(self.nav_foreground(selected, true)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(crate::theme::META))
                    .truncate()
                    .text_color(self.nav_foreground(selected, true))
                    .child(name.to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(Page::Playlist(id), cx)))
            // A playlist a listener made is theirs to rename or take away, and the way
            // to ask in a list this crowded is to right click it.
            .context_menu(move |menu: PopupMenu, _, _| {
                let mut menu = menu.min_w(px(crate::theme::ROW_MENU_WIDTH));
                let naming = naming.clone();
                let owner = owner.clone();
                let rename_owner = owner.clone();
                menu = menu.item(PopupMenuItem::new(format!("Rename {naming}")).on_click(
                    move |_, window, cx| {
                        rename_owner.update(cx, |this, cx| {
                            this.open_playlist_modal(Some(id), window, cx)
                        });
                    },
                ));
                menu = menu.item(PopupMenuItem::new("Delete playlist").on_click(
                    move |_, _, cx| {
                        owner.update(cx, |this, cx| this.delete_playlist(id, cx));
                    },
                ));
                menu
            })
            .into_any_element()
    }
    /// `.sb-bottom-icon-btn` is 40 pixels tall at radius 12, turns into a pill
    /// at radius 20 filled with `primary` when it is selected, and only carries
    /// The shared shape behind `.rail-icon-btn` (a 44 pixel square on
    /// `surface-container-high`) and the bottom bar buttons.
    fn square_button(
        &self,
        id: &'static str,
        label: &'static str,
        glyph: &'static str,
        height: f32,
        filled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let drawer = self.expanded_sidebar();
        let selected = id == "settings" && self.settings_open;
        let state = self.foreground();
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .h(px(height))
            .w_full()
            .min_w_0()
            .when(!drawer, |cell| cell.w(px(height)))
            .rounded(px(if selected && !filled {
                crate::theme::BOTTOM_BAR_RADIUS
            } else {
                crate::theme::RADIUS_MEDIUM
            }))
            .bg(if selected {
                self.accent()
            } else if filled {
                self.raised()
            } else {
                self.panel()
            })
            .when(!selected, |cell| {
                cell.hover(|style| style.bg(state.opacity(crate::theme::BOTTOM_BAR_HOVER)))
                    .active(|style| style.bg(state.opacity(crate::theme::PRESSED_STATE)))
            })
            .child(
                icon(glyph)
                    .size(px(if filled { 20. } else { 22. }))
                    .text_color(if selected {
                        self.on_accent()
                    } else {
                        self.muted()
                    }),
            )
            .when(drawer && !filled, |cell| {
                cell.child(
                    div()
                        .text_size(px(crate::theme::META))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .text_color(if selected {
                            self.on_accent()
                        } else {
                            self.foreground()
                        })
                        .child(label),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| match id {
                "settings" => {
                    this.settings_open = true;
                    cx.notify();
                }
                "add-files" => this.pick_files(cx),
                "add-folder" => this.pick_folder(cx),
                _ => {}
            }))
            .into_any_element()
    }
    /// The audio picker behind Add music.
    pub(super) fn pick_files(&mut self, cx: &mut Context<Self>) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter(
                "Audio",
                &[
                    "flac", "mp3", "wav", "m4a", "aac", "ogg", "opus", "aiff", "wma",
                ],
            )
            .pick_files()
        {
            self.import_paths(paths, cx);
        }
    }
    /// The folder picker behind Import folder.
    pub(super) fn pick_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            self.import_paths(vec![path], cx);
        }
    }
    /// `.track-row` is a 16 pixel gap, `10px 18px` of padding and a 10 pixel
    /// corner; the thumb is 44 pixels at the medium corner on
    /// `surface-container-high`, the index column is 24 pixels of `outline`
    /// type, and the two text lines sit 3 pixels apart. A playing row is
    /// `surface-container-high` with its title in `primary`; a hovered row is
    /// `surface-container`.
    pub(super) fn row(
        &self,
        index: usize,
        track: Track,
        queue: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.state.queue.current().is_some_and(|t| t.id == track.id);
        let next = track.clone();
        let liked = track.clone();
        let info = track.clone();
        let save = track.clone();
        let filed = track.clone();
        let taken = track.clone();
        let cover = self.cover_at(
            &track,
            crate::theme::ROW_THUMB,
            self.radius(crate::theme::RADIUS_MEDIUM),
            self.raised(),
            crate::theme::ROW_THUMB_GLYPH,
        );
        let group = format!("row-{index}");
        let row = div()
            .group(group.clone())
            .id(("track-row", index)) // Riff makes its queue list sortable by dragging (`enableTrackSort`),
            // so a queue row can be picked up and dropped on another row.
            .when(queue, |row| {
                row.on_drag(RowDrag { index }, |drag: &RowDrag, _, _, cx| {
                    cx.new(|_| drag.clone())
                })
                .can_drop(|value: &dyn std::any::Any, _, _| {
                    value.downcast_ref::<RowDrag>().is_some()
                })
                .on_drop::<RowDrag>(cx.listener(
                    move |this, drag: &RowDrag, _, cx| {
                        if drag.index != index {
                            Arc::make_mut(&mut this.state.queue).move_track(drag.index, index);
                            this.queue_change(cx);
                        }
                    },
                ))
            })
            .w_full()
            .flex()
            .items_center()
            .gap(px(crate::theme::ROW_GAP))
            .py(px(self.look().row_padding))
            .px(px(crate::theme::ROW_PADDING_X))
            .rounded(px(self.radius(crate::theme::ROW_RADIUS)))
            .when(active, |v| v.bg(self.raised()))
            // A dense list keeps a line between its rows, which is how a player that
            // shows three thousand files at once stays readable.
            .when(self.look().hairline, |v| {
                v.border_b(px(1.)).border_color(self.hairline())
            })
            // The wash answers the pointer whether or not motion is turned down:
            // reduced motion takes the animation out, not the feedback.
            .when(!active, |v| v.hover(|s| s.bg(self.panel())))
            .child(
                div()
                    .w(px(crate::theme::ROW_INDEX_WIDTH))
                    .flex()
                    .justify_center()
                    .flex_shrink_0()
                    .text_size(px(crate::theme::ROW_INDEX))
                    .text_color(if active {
                        self.accent()
                    } else {
                        self.outline()
                    })
                    .child(if active {
                        self.eq_bars(&group, 4, 14.)
                    } else {
                        div().child((index + 1).to_string()).into_any_element()
                    }),
            )
            .child(
                Button::new(("play-row", index))
                    .ghost()
                    .p_0()
                    .flex_shrink_0()
                    .child(cover)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if queue {
                            this.command(Command::Select(index), cx)
                        } else {
                            this.play(index, cx)
                        }
                    })),
            )
            .child(
                div()
                    .id(("track-row-text", index))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(crate::theme::ROW_INFO_GAP))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // The words are the widest natural target on a row, so a click
                        // there plays the song the way Riff's row click does, while the
                        // buttons further right keep doing only their own work.
                        if queue {
                            this.command(Command::Select(index), cx)
                        } else {
                            this.play(index, cx)
                        }
                    }))
                    .child(
                        div()
                            .text_size(px(self.look().list_text))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .text_color(if active {
                                self.accent()
                            } else {
                                self.foreground()
                            })
                            .child(track.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(self.row_second_line()))
                            .text_color(self.muted())
                            .truncate()
                            .child(if track.artist.is_empty() {
                                track.source.clone()
                            } else {
                                track.artist.clone()
                            }),
                    ),
            )
            // A detailed look lists what each file is as well as what it is called.
            .when(self.look().columns, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(crate::theme::ROW_TECH_MAX_WIDTH))
                        .text_size(px(crate::theme::ROW_TECH_TEXT))
                        .text_color(self.outline())
                        .truncate()
                        .child(crate::theme::technical(
                            &track.codec,
                            track.bitrate,
                            track.sample_rate,
                            track.bit_depth,
                        )),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(crate::theme::ROW_DURATION))
                    .text_color(self.outline())
                    // A length the service did not give is left blank rather than
                    // shown as a zero that looks like a broken song.
                    .child(if track.duration > 0. {
                        clock(track.duration)
                    } else {
                        String::new()
                    }),
            );
        let mut actions = div().flex().items_center().gap(px(4.)).child(
            glyph_button(
                ("row-like", index),
                if track.liked { "Unlike" } else { "Like" },
                if track.liked { "liked" } else { "like" },
                if track.liked {
                    self.accent()
                } else {
                    self.muted()
                },
            )
            .on_click(cx.listener(move |this, _, _, cx| this.like(liked.clone(), cx))),
        );
        if queue {
            actions = actions
                .child(
                    glyph_button(("up", index), "Move up", "chevron-up", self.muted()).on_click(
                        cx.listener(move |this, _, _, cx| {
                            Arc::make_mut(&mut this.state.queue)
                                .move_track(index, index.saturating_sub(1));
                            this.queue_change(cx);
                        }),
                    ),
                )
                .child(
                    glyph_button(("down", index), "Move down", "chevron-down", self.muted())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let len = this.state.queue.tracks.len();
                            Arc::make_mut(&mut this.state.queue)
                                .move_track(index, (index + 1).min(len.saturating_sub(1)));
                            this.queue_change(cx);
                        })),
                )
                .child(
                    glyph_button(
                        ("remove", index),
                        "Remove from queue",
                        "close",
                        self.muted(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let active = Arc::make_mut(&mut this.state.queue).remove(index);
                        if active {
                            this.command(Command::Stop, cx);
                        }
                        this.queue_change(cx);
                    })),
                );
        } else {
            actions = actions.child(
                glyph_button(("next", index), "Play next", "add", self.muted())
                    .on_click(cx.listener(move |this, _, _, cx| this.add_next(next.clone(), cx))),
            );
            // A playlist row can be taken back out; anywhere else a row can be put
            // into one. Riff's row carries a plus with the title "Add to playlist";
            // the picker behind it is the dialog measured in the design notes.
            if let Page::Playlist(id) = self.page {
                actions = actions.child(
                    glyph_button(
                        ("unpick", index),
                        "Remove from this playlist",
                        "close",
                        self.muted(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match this.store.remove_from_playlist(id, &taken.id) {
                            Ok(true) => {
                                this.status = "Taken out of the playlist".into();
                                this.refresh();
                            }
                            Ok(false) => {}
                            Err(error) => this.status = error.to_string(),
                        }
                        cx.notify();
                    })),
                );
            } else {
                actions = actions.child(
                    glyph_button(
                        ("pick", index),
                        "Add to playlist",
                        "new-playlist",
                        self.muted(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.modal = Modal::AddToPlaylist(filed.clone());
                        cx.notify();
                    })),
                );
            }
        }
        if download::request_for(&save, &self.download_format, &self.download_quality).is_some() {
            actions = actions.child(
                glyph_button(("download", index), "Download", "download", self.muted()).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.modal = Modal::Download(save.clone());
                        cx.notify();
                    }),
                ),
            );
        }
        actions = actions.child(
            glyph_button(("info", index), "Track details", "more", self.muted()).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.modal = Modal::Track(info.clone());
                    cx.notify();
                }),
            ),
        );
        // Riff hides a row's buttons until the cursor is over the row, but a
        // liked or playing row keeps them in place so its state stays visible.
        let pinned = track.liked || active || !self.motion();
        let row = row.child(if pinned {
            actions.into_any_element()
        } else {
            self.on_hover(group, actions)
        });
        // Riff answers a right click on a song with a menu of everything it can do to
        // that song. Rillune keeps the handful it can actually do, in Riff's order, and
        // leaves out pinning, sharing, renaming and banners, which it has no way to do.
        let place = if queue {
            RowPlace::Queue
        } else if matches!(self.page, Page::Playlist(_)) {
            RowPlace::Playlist
        } else if self.page == Page::Search {
            RowPlace::Search
        } else if self.page == Page::Liked {
            RowPlace::Liked
        } else {
            RowPlace::Library
        };
        let offered = row_actions(place);
        let menu_index = index;
        let menu_track = track.clone();
        let (liked_now, blocked_now) = (track.liked, track.blocked);
        let owner = cx.entity().clone();
        row.context_menu(move |menu: PopupMenu, _, _| {
            let mut menu = menu.min_w(px(crate::theme::ROW_MENU_WIDTH));
            for action in offered.iter().copied() {
                let owner = owner.clone();
                let track = menu_track.clone();
                menu = menu.item(
                    PopupMenuItem::new(row_label(action, liked_now, blocked_now)).on_click(
                        move |_, _, cx| {
                            owner.update(cx, |this, cx| {
                                this.row_action(action, &track, menu_index, place, cx);
                            });
                        },
                    ),
                );
            }
            menu
        })
        .into_any_element()
    }
    /// Row covers: a 12 pixel corner on `surface-container-highest`, which is
    /// what Riff's `.artwork-wrapper` and `.track-artwork` fall back to.
    pub(super) fn cover(&self, track: &Track, size: f32) -> AnyElement {
        self.cover_at(
            track,
            size,
            crate::theme::RADIUS_MEDIUM,
            self.highest(),
            (size * 0.28).clamp(16., 36.),
        )
    }
    /// The file to decode for a picture drawn `size` window pixels wide: the small
    /// copy whenever it is sharp enough at this screen's density. A 640 pixel cover
    /// is 1.6 MB once decoded; the small one is about a tenth of that.
    pub(super) fn cover_file(&self, cover: PathBuf, size: f32) -> PathBuf {
        if size * self.scale.max(1.) <= crate::theme::COVER_SMALL as f32 {
            let small = crate::library::small_cover(&cover);
            if small.is_file() {
                return small;
            }
        }
        cover
    }
    /// Riff ties a cover's corner to where it sits: 12 pixels in a row, 16 in
    /// the now playing panel. An empty cover is never tinted; it is a flat
    /// container carrying Riff's play-circle in `outline`.
    pub(super) fn cover_at(
        &self,
        track: &Track,
        size: f32,
        radius: f32,
        fallback: Hsla,
        glyph: f32,
    ) -> AnyElement {
        // A cover file can be trimmed from the cache while a track still names it,
        // so the first picture that is really on disk wins.
        let path = track
            .cover
            .clone()
            .filter(|p| p.is_file())
            .or_else(|| self.stored_cover(&track.id).filter(|p| p.is_file()))
            .or_else(|| self.card_art.get(&track.id).cloned());
        // A small square gets the small file. Decoding a panel-sized picture for a row
        // is the largest thing a library puts in memory, and nobody can see the extra
        // pixels.
        let path = path.map(|cover| self.cover_file(cover, size));
        if let Some(path) = path.filter(|p| p.is_file()) {
            div()
                .size(px(size))
                .flex_shrink_0()
                .rounded(px(radius))
                .overflow_hidden()
                .child(img(path).size_full().object_fit(ObjectFit::Cover))
                .into_any_element()
        } else {
            div()
                .size(px(size))
                .flex_shrink_0()
                .rounded(px(radius))
                .bg(fallback)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    icon("play-circle")
                        .size(px(glyph))
                        .text_color(self.outline()),
                )
                .into_any_element()
        }
    }
}

/// The value a queue row carries when it is picked up to be dropped further down
/// the list.
#[derive(Clone)]
pub(crate) struct RowDrag {
    index: usize,
}
impl Render for RowDrag {
    /// What rides along under the pointer: the row number in a small pill, since
    /// a full row would swallow the list it is being dragged over.
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(crate::theme::ROW_INDEX_WIDTH))
            .h(px(crate::theme::ROW_THUMB))
            .rounded(px(crate::theme::RADIUS_MEDIUM))
            .bg(black().opacity(0.6))
            .text_color(white())
            .text_size(px(crate::theme::ROW_INDEX))
            .child((self.index + 1).to_string())
    }
}
