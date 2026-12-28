use super::*;
use crate::app::row_menu::{RowPlace, row_actions, row_icon, row_label, row_offers};
use crate::download;
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};

impl PlayerApp {
    pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        // The brand block holds the width of the sidebar below it, which is how
        // Riff's `.titlebar .app-logo` lines up with `.sidebar`.
        // On the right, the sidebar leaves the brand block a width of its own.
        let brand = crate::theme::brand(u32::from(Rgba::from(self.accent())) >> 8);
        let column = if self.desktop.sidebar_right() {
            crate::theme::DRAWER
        } else {
            self.sidebar_width()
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
                    .when(column < 150., |brand| brand.justify_center())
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
                    .when(column >= 150., |brand| {
                        brand.child(
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(
                                    glyph_button("brand-toggle", "Collapse the sidebar", "sidebar-lines", self.muted())
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                                ),
                        )
                    })
                    // The mark wears the accent, so it belongs to every theme.
                    .child(
                        div()
                            .size(px(40.))
                            .flex_none()
                            .rounded(px(12.))
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(rgb(brand.0), 0.),
                                linear_color_stop(rgb(brand.1), 1.),
                            ))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("brand").size(px(27.)).text_color(white())),
                    )
                    // The collapsed rail leaves room for the mark alone.
                    .when(column >= 150., |brand| {
                        brand.child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(desktop::fs(19.))
                                        .line_height(px(22.))
                                        .font_weight(FontWeight::BOLD)
                                        .truncate()
                                        .child("Rillune"),
                                )
                                .child(
                                    div()
                                        .text_size(desktop::fs(12.))
                                        .line_height(px(15.))
                                        .text_color(self.muted())
                                        .truncate()
                                        .child(concat!("Version ", env!("CARGO_PKG_VERSION"))),
                                ),
                        )
                    }),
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
                                            this.cards.clear();
                                            this.forget_search();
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
                    // Connections are reached from Settings; the top bar keeps only the
                    // window's own buttons.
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
        self.settings.sidebar_expanded
            && !crate::theme::panel_crowds_sidebar(self.viewport_width, self.right_panel)
    }
    /// The audio picker behind Add music.
    pub(super) fn pick_files(&mut self, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter(
                "Audio",
                &[
                    "flac", "mp3", "wav", "m4a", "aac", "ogg", "opus", "aiff", "wma",
                ],
            );
        self.ask(
            async move { dialog.pick_files().await },
            cx,
            |app, files, cx| {
                let paths = files.iter().map(|f| f.path().to_path_buf()).collect();
                app.import_paths(paths, cx);
            },
        );
    }
    /// The folder picker behind Import folder.
    pub(super) fn pick_folder(&mut self, cx: &mut Context<Self>) {
        self.ask_folder(cx, |app, path, cx| app.import_paths(vec![path], cx));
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
                    .text_size(desktop::fs(crate::theme::ROW_INDEX))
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
                            .text_size(desktop::fs(self.look().list_text))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .text_color(if active {
                                self.accent()
                            } else {
                                self.foreground()
                            })
                            .child(track.title.clone()),
                    )
                    .child({
                        // A song found on one service and played from another says where it
                        // really plays from.
                        let provenance = track.provenance();
                        div()
                            .flex()
                            .min_w_0()
                            .text_size(desktop::fs(self.row_second_line()))
                            .text_color(self.muted())
                            // Smart Shuffle's picks say so, the way Spotify marks them.
                            .when(queue && self.state.queue.is_suggested(&track.id), |line| {
                                line.child(div().flex_none().child("Recommended · "))
                            })
                            .child(if track.artist.trim().is_empty() {
                                div().min_w_0().truncate().child(track.source.clone())
                            } else {
                                self.artist_links(format!("row-{index}"), &track, self.foreground(), cx)
                            })
                            .when(!provenance.is_empty(), |line| {
                                line.child(div().min_w_0().truncate().child(format!(" · {provenance}")))
                            })
                    }),
            )
            // A detailed look lists what each file is as well as what it is called.
            .when(self.look().columns, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(crate::theme::ROW_TECH_MAX_WIDTH))
                        .text_size(desktop::fs(crate::theme::ROW_TECH_TEXT))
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
                    .text_size(desktop::fs(crate::theme::ROW_DURATION))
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
            for (i, group) in offered.iter().enumerate() {
                let group: Vec<_> = group.iter().copied().filter(|a| row_offers(*a, &menu_track)).collect();
                if i > 0 && !group.is_empty() {
                    menu = menu.separator();
                }
                for action in group {
                    let owner = owner.clone();
                    let track = menu_track.clone();
                    menu = menu.item(
                        PopupMenuItem::new(row_label(action, liked_now, blocked_now))
                            .icon(icon(row_icon(action, liked_now)))
                            .on_click(move |_, _, cx| {
                                owner.update(cx, |this, cx| {
                                    this.row_action(action, &track, menu_index, place, cx);
                                });
                            }),
                    );
                }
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
        let mut cover = cover;
        if size * self.scale.max(1.) <= crate::theme::COVER_SMALL as f32 {
            let small = crate::library::small_cover(&cover);
            if small.is_file() {
                cover = small;
            }
        }
        // Every frame a cover is drawn in is square, so the square copy is drawn.
        self.squares.get(&cover)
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
        let radius = radius.min(size / 2.);
        if let Some(path) = path.filter(|p| p.is_file()) {
            div()
                .size(px(size))
                .flex_shrink_0()
                .rounded(px(radius))
                .overflow_hidden()
                // The picture carries the corner itself: a clip is a rectangle.
                .child(img(path).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover))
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
            .text_size(desktop::fs(crate::theme::ROW_INDEX))
            .child((self.index + 1).to_string())
    }
}

/// The window's icon in the accent, which the taskbar shows too.
#[cfg(windows)]
pub(super) fn window_icon(window: &Window, accent: u32) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SendMessageW, WM_SETICON,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = handle.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    for (kind, size) in [(ICON_SMALL, 32u32), (ICON_BIG, 64)] {
        // A bitmap as an icon file holds it: the header, the rows from the bottom up in
        // BGRA, and an empty mask.
        let mut bits: Vec<u8> = Vec::new();
        for v in [40, size, size * 2, 1 | (32 << 16), 0, 0, 0, 0, 0, 0] {
            bits.extend(v.to_le_bytes());
        }
        for row in rillune_core::mark::rgba(accent, size).chunks_exact(size as usize * 4).rev() {
            for p in row.chunks_exact(4) {
                bits.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        bits.resize(bits.len() + (size * size / 8) as usize, 0);
        // SAFETY: the bits live through the call, the window is this thread's own, and an
        // icon it gives back was set here and is used by nothing else.
        unsafe {
            let icon = CreateIconFromResourceEx(bits.as_ptr(), bits.len() as u32, 1, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR);
            if !icon.is_null() {
                let old = SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
                if old != 0 && ICONS_SET.load(std::sync::atomic::Ordering::Relaxed) {
                    DestroyIcon(old as _);
                }
            }
        }
    }
    ICONS_SET.store(true, std::sync::atomic::Ordering::Relaxed);
}
/// Whether the icons on the window are ones made here.
#[cfg(windows)]
static ICONS_SET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(not(windows))]
pub(super) fn window_icon(_: &Window, _: u32) {}
