use super::*;

impl PlayerApp {
    /// The page body, wrapped so every view change gets the same soft rise and
    /// fade-in Riff uses when it swaps views. The key changes on each visit, so
    /// returning to a page you had open before animates again too.
    pub(super) fn main_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("{:?}-{}", self.page, self.visit);
        let body = self.main_body(cx);
        if !self.motion() {
            return body;
        }
        self.enter(
            &key,
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(body),
            14.,
        )
        .into_any_element()
    }
    fn main_body(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.page == Page::Home {
            return self.home_content(cx);
        }
        if matches!(self.page, Page::Remote(_)) {
            return self.remote_view(cx);
        }
        let title = match self.page {
            Page::Search => "Search".into(),
            Page::Library => "Your library".into(),
            Page::Liked => "Liked songs".into(),
            Page::History => "Recently played".into(),
            Page::Queue => "Playback queue".into(),
            Page::Artists => "Artists".into(),
            Page::Albums => "Albums".into(),
            Page::Group { ref name, .. } => if name.is_empty() {
                "Unknown"
            } else {
                name.as_str()
            }
            .to_string(),
            Page::Playlist(id) => self
                .playlists
                .iter()
                .find(|(n, _)| *n == id)
                .map(|(_, n)| n.clone())
                .unwrap_or("Playlist".into()),
            _ => "Music".into(),
        };
        // The page header carries the play controls and, on the search page,
        // one chip per source. Four chips do not always fit beside the title,
        // so the row wraps instead of cutting a label in half.
        let mut actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                Button::new("play-all")
                    .primary()
                    .icon(icon("play"))
                    .label("Play")
                    .on_click(cx.listener(|this, _, _, cx| this.play(0, cx))),
            )
            .child(
                Button::new("shuffle-play")
                    .ghost()
                    .icon(icon("shuffle"))
                    .label("Shuffle")
                    .on_click(cx.listener(|this, _, _, cx| {
                        // Shuffle play turns shuffle on and starts anywhere in the list;
                        // the queue mixes the rest so no artist bunches up.
                        let tracks = this.page_songs();
                        if !tracks.is_empty() {
                            let start = fastrand::usize(..tracks.len());
                            if !this.state.queue.shuffle {
                                Arc::make_mut(&mut this.state.queue).shuffle = true;
                                this.queue_change(cx);
                            }
                            this.command(Command::Choose(tracks, start), cx)
                        }
                    })),
            );
        // Riff offers a sort menu on the file list and on the favourites list, so the
        // control belongs on both, and the choice is kept for the next session.
        if matches!(self.page, Page::Library | Page::Liked | Page::Group { .. }) {
            actions = actions.child(
                Button::new("sort")
                    .ghost()
                    .label(format!(
                        "Sort · {}",
                        crate::theme::sort_label(&self.sort, self.viewport_width >= 1040.)
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sort = crate::theme::next_sort(&this.sort).into();
                        this.settings.sort = this.sort.clone();
                        this.save();
                        this.offset = 0;
                        this.refresh();
                        cx.notify();
                    })),
            );
        }
        if self.page == Page::Library {
            for (i, label) in ["Songs", "Artists", "Albums"].into_iter().enumerate() {
                actions = actions.child(
                    Button::new(("library-filter", i))
                        .ghost()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.navigate(
                                match i {
                                    1 => Page::Artists,
                                    2 => Page::Albums,
                                    _ => Page::Library,
                                },
                                cx,
                            );
                        })),
                );
            }
        }
        if self.page == Page::Search {
            actions = actions.child(self.source_pill(cx));
        }
        if self.page == Page::Queue {
            let autoplay = self.settings.autoplay;
            actions = actions
                .child(
                    // Riff keeps the autoplay switch on the queue itself, where the
                    // songs it adds turn up.
                    Button::new("queue-autoplay")
                        .ghost()
                        .selected(autoplay)
                        .icon(icon("plays"))
                        .label(if autoplay { "Autoplay on" } else { "Autoplay off" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.autoplay = !this.settings.autoplay;
                            // Turning it on near the end of the list asks for more
                            // straight away rather than at the next song.
                            this.radio_for.clear();
                            this.save();
                            this.wake(cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("save-queue")
                        .ghost()
                        .label("Save playlist")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_playlist_modal(None, window, cx)
                        })),
                )
                .child(
                    // Riff's `.btn-outline-pill`: surface-container-high at
                    // radius 10, 40 tall, padded 8 by 20, with words at
                    // 14 × font-scale and weight 500.
                    div()
                        .id("clear-queue")
                        .h(px(crate::theme::OUTLINE_PILL_HEIGHT))
                        .px(px(crate::theme::OUTLINE_PILL_PADDING_X))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(crate::theme::OUTLINE_PILL_RADIUS))
                        .cursor_pointer()
                        .bg(self.raised())
                        .text_color(self.muted())
                        .text_size(px(crate::theme::OUTLINE_PILL_TEXT))
                        .font_weight(FontWeight::MEDIUM)
                        .when(self.motion(), |pill| {
                            pill.hover(|state| state.bg(self.highest()))
                        })
                        .child("Clear queue")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.command(Command::Stop, cx);
                            Arc::make_mut(&mut this.state.queue).clear();
                            this.status = "Queue cleared.".into();
                            this.queue_change(cx);
                        })),
                );
        }
        if let Page::Playlist(id) = self.page {
            actions = actions
                .child(
                    button("edit-playlist", "Rename playlist", IconName::Settings2).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.open_playlist_modal(Some(id), window, cx)
                        }),
                    ),
                )
                .child(
                    Button::new("export-playlist")
                        .ghost()
                        .label("Export")
                        .on_click(cx.listener(move |this, _, _, cx| this.export_playlist(id, cx))),
                )
                .child(
                    Button::new("delete-playlist")
                        .ghost()
                        .label("Delete playlist")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(e) = this.store.delete_playlist(id) {
                                this.status = e.to_string()
                            }
                            this.navigate(Page::Library, cx);
                        })),
                );
        }
        let queue = self.page == Page::Queue;
        let mut view = div()
            .flex()
            .flex_col()
            .size_full()
            .p_5()
            .gap_4()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_3xl()
                    .font_weight(FontWeight::BOLD)
                    .truncate()
                    .child(title),
            )
            .child(actions);
        if self.page == Page::Artists || self.page == Page::Albums {
            // These pages hold groups rather than songs, so emptiness is about the
            // groups: asking whether the songs are empty was always true here and the
            // page showed a polite nothing where its artists should have been.
            if self.groups.is_empty() {
                return view.child(self.empty_hint(cx)).into_any_element();
            }
            let albums = self.page == Page::Albums;
            let kind = if albums { "Album" } else { "Artist" };
            let list =
                div()
                    .id("group-scroll")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .flex_1()
                    // Without this the list grew to the height of its own rows and the
                    // window cut the bottom of it off: an artist page could not be
                    // scrolled at all.
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_group)
                    .children(self.groups.clone().into_iter().enumerate().map(
                        |(i, (name, count))| {
                            let title = if name.is_empty() {
                                "Unknown".into()
                            } else {
                                name.clone()
                            };
                            let opening = name.clone();
                            div()
                                .id(("group", i))
                                .p_3()
                                .rounded_lg()
                                .bg(self.accent().opacity(0.07))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    Button::new(("group-open", i))
                                        .ghost()
                                        .label(title)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.navigate(
                                                Page::Group {
                                                    kind,
                                                    name: opening.clone(),
                                                },
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new(("group-play", i))
                                        .ghost()
                                        .label(format!("Play {count} songs"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            // The group page carries names and counts; the
                                            // songs are read when one is asked for, which is
                                            // how a whole artist plays rather than the part of
                                            // it that happened to be on screen.
                                            match this.store.group_songs(kind, &name) {
                                                Ok(songs) if !songs.is_empty() => {
                                                    this.command(Command::Choose(songs, 0), cx);
                                                }
                                                Ok(_) => {
                                                    this.status =
                                                        "That group has no songs left.".into();
                                                    cx.notify();
                                                }
                                                Err(error) => {
                                                    this.status = error.to_string();
                                                    cx.notify();
                                                }
                                            }
                                        })),
                                )
                        },
                    ));
            let naming = format!(
                "{} {} · showing {}–{}",
                self.total,
                if albums { "records" } else { "artists" },
                self.offset + 1,
                self.offset + self.groups.len()
            );
            view = view.child(self.scrolled(list, &self.scroll_group));
            if crate::theme::pager_shown_at(self.total, crate::theme::PAGE_GROUPS) {
                view = view.child(self.pager(
                    &naming,
                    self.offset + self.groups.len(),
                    crate::theme::PAGE_GROUPS,
                    cx,
                ));
            }
            return view.into_any_element();
        }
        if self.page == Page::Search {
            view = view.child(self.filter_chips(cx));
            view = view.child(self.search_sections(cx));
            return view.into_any_element();
        }
        if self.searching && self.page == Page::Search {
            view = view.child(div().text_color(self.muted()).child("Searching…"));
        }
        if self.rows.is_empty() {
            view = view.child(self.empty_hint(cx));
            return view.into_any_element();
        }
        let count = self.rows.len();
        view = view.child(
            uniform_list(
                "songs",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    range
                        .map(|i| this.row(i, this.rows[i].clone(), queue, cx))
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0()
            .track_scroll(self.scroll_rows.clone()),
        );
        // The favourites list is read a page at a time like the library, so it needs
        // the same controls. A list that fits in one page gets none, because buttons
        // that do nothing look broken.
        if matches!(
            self.page,
            Page::Library | Page::Liked | Page::Playlist(_) | Page::Group { .. }
        ) && crate::theme::pager_shown(self.total)
        {
            let naming = match &self.page {
                Page::Library => format!("{} tracks indexed", self.count),
                Page::Liked => format!("{} liked songs", self.total),
                Page::Group { kind, name } => format!(
                    "{} songs {} {}",
                    self.total,
                    if *kind == "Artist" { "by" } else { "on" },
                    if name.is_empty() {
                        "Unknown"
                    } else {
                        name.as_str()
                    }
                ),
                _ => format!("{} songs in this playlist", self.total),
            };
            view =
                view.child(self.pager(&naming, self.offset + count, crate::theme::PAGE_ROWS, cx));
        } else if let Page::Group { kind, name } = &self.page {
            // A short artist still says how many songs it holds, even though there is
            // nothing to turn.
            view = view.child(div().text_xs().text_color(self.muted()).child(format!(
                "{} songs {} {}",
                self.total,
                if *kind == "Artist" { "by" } else { "on" },
                if name.is_empty() {
                    "Unknown"
                } else {
                    name.as_str()
                }
            )));
        }
        view.into_any_element()
    }
    /// The strip under a long list: which part of how many songs are on show, and the
    /// two buttons that turn the page. A list that fits in one page does not get this
    /// strip at all, because buttons that do nothing look broken.
    fn pager(&self, naming: &str, shown: usize, page: usize, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .justify_between()
            .items_center()
            .child(div().text_xs().text_color(self.muted()).child(format!(
                "{naming} · showing {}–{}",
                self.offset + 1,
                shown
            )))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("previous-page")
                            .ghost()
                            .label("Previous")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.offset = crate::theme::previous_offset_at(this.offset, page);
                                this.refresh();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("next-page")
                            .ghost()
                            .label("Next")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let shown = if matches!(this.page, Page::Artists | Page::Albums) {
                                    this.groups.len()
                                } else {
                                    this.rows.len()
                                };
                                if let Some(next) =
                                    crate::theme::next_offset_at(this.offset, shown, page)
                                {
                                    this.offset = next;
                                    this.refresh();
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
    /// The now playing panel. `.right-panel` is 340 wide at the extra-large
    /// radius on `surface-container-low`, padded 24 with 56 pixels held back at
    /// the top for the header pill, and a live gap of 12. Its cover is 304 at
    /// the large radius, with the title at 19 and the artist at 14.25.
    /// `.panel-resize-edge`: a 12 pixel strip outside the panel's left edge that
    /// drags the panel between Riff's 260 and 720 pixel bounds.
    fn panel_edge(&self) -> AnyElement {
        div()
            .id("panel-edge")
            .absolute()
            .left(px(crate::theme::PANEL_EDGE_OFFSET))
            .top_0()
            .bottom_0()
            .w(px(crate::theme::PANEL_EDGE_WIDTH))
            .occlude()
            .cursor_col_resize()
            .group("panel-edge")
            .on_drag(PanelEdge, move |_, _, _, cx| cx.new(|_| DragPixel))
            .child(
                div()
                    .absolute()
                    .left(px(-crate::theme::PANEL_EDGE_OFFSET))
                    .top(relative(crate::theme::PANEL_EDGE_INSET))
                    .bottom(relative(crate::theme::PANEL_EDGE_INSET))
                    .w(px(crate::theme::PANEL_EDGE_BAR))
                    .rounded(px(1.))
                    .bg(self.accent().opacity(if self.panel_drag {
                        crate::theme::PANEL_EDGE_ALPHA
                    } else {
                        0.
                    }))
                    .group_hover("panel-edge", |bar| {
                        bar.bg(self.accent().opacity(crate::theme::PANEL_EDGE_ALPHA))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn now_playing(&self, cx: &mut Context<Self>) -> AnyElement {
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let liked = track.clone();
        let mut panel = div()
            .relative()
            .w(px(crate::theme::panel_width(
                self.settings.right_panel_width,
                self.viewport_width,
            )))
            .flex_shrink_0()
            .min_w(px(crate::theme::RIGHT_PANEL_MIN))
            .h_full()
            .rounded(px(crate::theme::RIGHT_PANEL_RADIUS))
            .bg(self.low())
            // The panel takes the colour of the cover on show, fading into the
            // surface below it, as Riff's dynamic colour does.
            .when_some(self.cover_colour(), |p, colour| {
                p.bg(linear_gradient(
                    180.,
                    linear_color_stop(colour.opacity(0.55), 0.),
                    linear_color_stop(self.low(), 0.75),
                ))
            })
            .flex()
            .flex_col()
            .pt(px(crate::theme::RIGHT_PANEL_HEADER_SPACE))
            .px(px(crate::theme::RIGHT_PANEL_PADDING))
            .pb(px(crate::theme::RIGHT_PANEL_PADDING))
            .gap(px(crate::theme::RIGHT_PANEL_GAP))
            // Riff's bars live here by default, behind the artwork and the words.
            .child(self.panel_bars(crate::theme::panel_width(
                self.settings.right_panel_width,
                self.viewport_width,
            )))
            .child(self.panel_edge())
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left(px(12.))
                    .right(px(12.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(crate::theme::RIGHT_PANEL_ACTION_GAP))
                            .py(px(5.))
                            .px(px(10.))
                            .rounded_full()
                            .bg(self.panel())
                            .child(self.rp_action("np-lyrics", "lyrics", self.lyrics_panel, cx))
                            .child(self.rp_action("np-queue", "queue", !self.lyrics_panel, cx))
                            .child(self.rp_action("close-panel", "close", false, cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(crate::theme::RIGHT_PANEL_ART_GAP))
                    .flex_shrink_0()
                    .child(self.cover_at(
                        &track,
                        // `.right-panel.lyrics-empty` grows the cover, because
                        // the room the lyrics block took has suddenly come free.
                        if self.lyrics_panel {
                            crate::theme::RIGHT_PANEL_ART
                        } else {
                            crate::theme::RIGHT_PANEL_ART_EMPTY
                        },
                        crate::theme::RIGHT_PANEL_ART_RADIUS,
                        self.panel(),
                        36.,
                    ))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_align(TextAlign::Center)
                                    .text_size(px(crate::theme::RIGHT_PANEL_TITLE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(if track.title.is_empty() {
                                        "No track playing".into()
                                    } else {
                                        track.title.clone()
                                    }),
                            )
                            .child(
                                self.pill(
                                    "np-like",
                                    if track.liked { "liked" } else { "like" },
                                    track.liked,
                                )
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.like(liked.clone(), cx)),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_align(TextAlign::Center)
                            .text_size(px(crate::theme::RIGHT_PANEL_ARTIST))
                            .text_color(self.muted())
                            .truncate()
                            .child(if track.artist.is_empty() {
                                "Select a track to listen".into()
                            } else {
                                track.artist.clone()
                            }),
                    ),
            );
        if self.lyrics_panel {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(px(8.))
                    .child(
                        div()
                            .text_size(px(crate::theme::META))
                            .font_weight(FontWeight::BOLD)
                            .child("Lyrics"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .when(!self.lyrics.lines.is_empty(), |chips| {
                                chips.child(
                                    self.chip(
                                        "lyrics-translate",
                                        if self.translating { "Translating…" } else { "Translate" },
                                        self.translation_shown,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_translation();
                                        cx.notify();
                                    })),
                                )
                            })
                            .child(self.chip("lyrics-earlier", "−0.1s", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.settings.lyrics_offset =
                                        (this.settings.lyrics_offset - 0.1).max(-60.);
                                    this.save();
                                    cx.notify();
                                }),
                            ))
                            .child(self.chip("lyrics-later", "+0.1s", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.settings.lyrics_offset =
                                        (this.settings.lyrics_offset + 0.1).min(60.);
                                    this.save();
                                    cx.notify();
                                }),
                            )),
                    ),
            );
            panel = panel.child(self.lyric_view(false, cx));
        } else {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(px(8.))
                    .child(
                        div()
                            .text_size(px(crate::theme::META))
                            .font_weight(FontWeight::BOLD)
                            .child("Up next"),
                    ),
            );
            let start = self.state.queue.current.map_or(0, |i| i + 1);
            panel = panel.child(
                self.scrolled(
                    div()
                        .id("up-next-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll_up_next)
                        .children(
                            self.state
                                .queue
                                .tracks
                                .iter()
                                .enumerate()
                                .skip(start)
                                .take(40)
                                .map(|(i, t)| {
                                    Button::new(("up-next", i))
                                        .ghost()
                                        .w_full()
                                        .justify_start()
                                        .label(t.title.clone())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.command(Command::Select(i), cx)
                                        }))
                                }),
                        ),
                    &self.scroll_up_next,
                ),
            );
        }
        panel.into_any_element()
    }
    /// The now playing header pill: `.lyrics-action-btn` is a 32 pixel circle
    /// with a 16 pixel glyph on `surface-container` that lightens to
    /// `surface-container-high` on hover and turns `primary` while its mode is
    /// on.
    pub(super) fn rp_action(
        &self,
        id: &'static str,
        glyph: &'static str,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .flex_none()
            .size(px(crate::theme::RIGHT_PANEL_ACTION))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(if selected {
                self.accent()
            } else {
                self.panel()
            })
            .text_color(if selected {
                self.on_accent()
            } else {
                self.muted()
            })
            .when(!selected, |action| {
                action.hover(|state| state.bg(self.raised()).text_color(self.foreground()))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                match id {
                    // Each button is the way back from the half of the panel it shows.
                    "np-lyrics" => this.toggle_now_playing("np-lyrics"),
                    "np-queue" => this.toggle_now_playing("np-queue"),
                    "close-panel" => this.toggle_now_playing("close"),
                    _ => {}
                }
                cx.notify();
            }))
            .child(icon(glyph).size(px(crate::theme::RIGHT_PANEL_ACTION_GLYPH)))
            .into_any_element()
    }
    /// `.lyrics-action-btn` when it carries a word: 4 by 10 pixels of padding
    /// in a full radius, 11 pixels of type at the font scale.
    pub(super) fn chip(
        &self,
        id: &'static str,
        label: &'static str,
        selected: bool,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(4.))
            .flex_none()
            .px(px(10.))
            .py(px(4.))
            .rounded_full()
            .cursor_pointer()
            .bg(if selected {
                self.accent()
            } else {
                self.panel()
            })
            .text_color(if selected {
                self.on_accent()
            } else {
                self.muted()
            })
            .text_size(px(crate::theme::CHIP))
            .when(!selected, |chip| {
                chip.hover(|state| state.bg(self.raised()).text_color(self.foreground()))
            })
            .child(label)
    }
    pub(super) fn lyric_view(&self, large: bool, cx: &mut Context<Self>) -> AnyElement {
        // Timed lyrics flow in the lyrics layer: a sweep through each word, lines that
        // fade with distance, a gliding column.
        if self.lyrics.synchronized && !self.lyrics.lines.is_empty() {
            return self.lyrics_slot(
                large,
                self.foreground(),
                crate::theme::LYRIC_FLOW,
                FontWeight::BOLD,
                TextAlign::Left,
                crate::theme::LYRIC_FLOW_GAP,
                cx,
            );
        }
        let active = self
            .lyrics
            .active(self.state.position as f64 + self.settings.lyrics_offset);
        if self.lyrics.lines.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .justify_center()
                .gap_3()
                .child(div().text_color(self.muted()).child(if self.lyric_loading {
                    "Finding lyrics…"
                } else if self.lyrics.instrumental {
                    "This song is instrumental."
                } else {
                    "Lyrics are not available for this song."
                }))
                .child(
                    Button::new("load-lrc")
                        .ghost()
                        .label("Import lyrics")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Lyrics", &["lrc", "txt"])
                                .pick_file()
                            {
                                match Lyrics::local(&path) {
                                    Ok(l) => {
                                        if let Some(track) = this.state.queue.current()
                                            && let Err(e) = lyrics::save_custom(
                                                track,
                                                &l,
                                                &this.data.join("lyrics"),
                                            )
                                        {
                                            this.status = e.to_string();
                                        }
                                        this.lyrics = l;
                                    }
                                    Err(e) => this.status = e.to_string(),
                                }
                                cx.notify();
                            }
                        })),
                )
                .into_any_element();
        }
        let start = if self.lyrics.synchronized {
            active
                .unwrap_or(0)
                .saturating_sub(if large { 2 } else { 1 })
        } else {
            0
        };
        self.scrolled(
            div()
                .id(if large {
                    "lyrics-full-scroll"
                } else {
                    "lyrics-sidebar-scroll"
                })
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll_lyrics)
                .flex()
                .flex_col()
                .px(px(crate::theme::LYRICS_PADDING))
                .children(
                    self.lyrics
                        .lines
                        .iter()
                        .enumerate()
                        .skip(start)
                        .take(if large { 24 } else { 80 })
                        .map(|(i, (at, line))| {
                            let at = *at as f32;
                            let sung = active == Some(i);
                            // Arabic and Hebrew lines are set from the right, and their
                            // timed words run right to left.
                            let rtl = crate::lyrics::is_rtl(line);
                            let translated = self
                                .translation
                                .as_ref()
                                .filter(|_| self.translation_shown)
                                .and_then(|t| t.lines.get(i))
                                .filter(|t| !t.is_empty() && t.trim() != line.trim())
                                .cloned();
                            // Riff never recolours the line being sung: it lifts it
                            // from 45% to full `on-surface` and pushes everything
                            // else back. Only the word being spoken turns accent.
                            let row = div()
                                .id(("lyric", i))
                                .text_size(px(crate::theme::LYRIC_LINE))
                                .line_height(px(crate::theme::LYRIC_LINE_HEIGHT))
                                .font_weight(FontWeight::SEMIBOLD)
                                .py(px(crate::theme::LYRIC_LINE_PADDING_Y))
                                .px(px(crate::theme::LYRIC_LINE_PADDING_X))
                                .rounded(px(crate::theme::RADIUS_MEDIUM))
                                .when(rtl, |row| row.text_align(TextAlign::Right))
                                .text_color(self.foreground().opacity(if sung {
                                    1.
                                } else {
                                    crate::theme::LYRIC_LINE_MUTED
                                }))
                                .cursor_pointer()
                                .hover(|state| state.text_color(self.foreground()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.command(Command::Seek(at), cx)
                                }));
                            // Only the line being sung is built word by word; every other
                            // line is one run of text, which keeps a redraw for the next
                            // word to a few dozen elements rather than several hundred.
                            if let Some(words) = self
                                .lyrics
                                .words
                                .get(i)
                                .filter(|w| sung && !w.is_empty())
                            {
                                let now = self.state.position as f64 + self.settings.lyrics_offset;
                                let spoken = words.iter().rposition(|(at, _)| *at <= now);
                                // Left to right, the sung line is the same single run of
                                // text as its neighbours with its words coloured in
                                // place: one element, and the line cannot reflow the
                                // moment it is reached.
                                if !rtl && let Some(ranges) = word_ranges(line, words) {
                                    let highlights = ranges.into_iter().enumerate().map(|(j, range)| {
                                        let colour = if Some(j) == spoken {
                                            self.accent()
                                        } else if spoken.is_some_and(|k| j < k) {
                                            self.foreground()
                                        } else {
                                            self.foreground().opacity(crate::theme::LYRIC_WORD_AHEAD)
                                        };
                                        (range, HighlightStyle { color: Some(colour), ..Default::default() })
                                    });
                                    return row
                                        .child(StyledText::new(line.clone()).with_highlights(highlights))
                                        .when_some(translated, |row, text| {
                                            row.child(self.translated_line(text))
                                        })
                                        .into_any_element();
                                }
                                let sweep = div()
                                    .flex()
                                    .flex_wrap()
                                    .when(rtl, |line| line.flex_row_reverse())
                                    .gap(px(crate::theme::LYRIC_WORD_GAP))
                                    .children(words.iter().enumerate().map(|(j, (_, word))| {
                                        div()
                                            .text_color(if !sung {
                                                self.foreground()
                                                    .opacity(crate::theme::LYRIC_LINE_MUTED)
                                            } else if Some(j) == spoken {
                                                self.accent()
                                            } else if spoken.is_some_and(|k| j < k) {
                                                self.foreground()
                                            } else {
                                                self.foreground()
                                                    .opacity(crate::theme::LYRIC_WORD_AHEAD)
                                            })
                                            .child(word.clone())
                                    }));
                                row.child(sweep)
                                    .when_some(translated, |row, text| {
                                        row.child(self.translated_line(text))
                                    })
                                    .into_any_element()
                            } else {
                                row.child(if rtl {
                                    right_to_left(line, crate::theme::LYRIC_WORD_GAP)
                                        .into_any_element()
                                } else {
                                    line.clone().into_any_element()
                                })
                                    .when_some(translated, |row, text| {
                                        row.child(self.translated_line(text))
                                    })
                                    .into_any_element()
                            }
                        }),
                )
                .child(
                    div()
                        .mt_4()
                        .text_xs()
                        .text_color(self.muted())
                        .child(match self.translation.as_ref().filter(|_| self.translation_shown) {
                            Some(t) => format!("{} · Translated by {}", self.lyrics.credit, t.by),
                            None => self.lyrics.credit.clone(),
                        }),
                )
                .into_any_element(),
            &self.scroll_lyrics,
        )
    }
    /// A translated line under the one it translates: smaller, quieter, and set from
    /// the right when the translation is into Arabic or Hebrew.
    fn translated_line(&self, text: String) -> AnyElement {
        div()
            .pt(px(2.))
            .text_size(px(crate::theme::LYRIC_LINE * 0.72))
            .line_height(px(crate::theme::LYRIC_LINE_HEIGHT * 0.72))
            .font_weight(FontWeight::NORMAL)
            .text_color(self.muted())
            .child(if crate::lyrics::is_rtl(&text) {
                right_to_left(&text, 4.).into_any_element()
            } else {
                text.into_any_element()
            })
            .into_any_element()
    }
    /// The player bar. Riff's `.playbar` floats 16 pixels off the left, right
    /// and bottom edges at 98 pixels tall with the extra-large radius, and is a
    /// `minmax(0,1fr) auto minmax(0,1fr)` grid, so the transport stays exactly
    /// centred no matter how much metadata is on show. The classic mode rule
    /// drops the float and takes the bar full-bleed at 96 pixels.
    pub(super) fn transport(&self, center: f32, cx: &mut Context<Self>) -> AnyElement {
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let liked = track.clone();
        let classic = self.settings.mode == "Classic";
        div()
            .h(px(if classic {
                crate::theme::CLASSIC_PLAYER_BAR
            } else {
                crate::theme::PLAYER_BAR
            }))
            .flex_shrink_0()
            .when(!classic, |bar| {
                bar.mx(px(crate::theme::PLAYBAR_INSET))
                    .mb(px(crate::theme::PLAYBAR_INSET))
                    .rounded(px(crate::theme::RADIUS_EXTRA_LARGE))
            })
            .bg(self.panel())
            .when_some(self.cover_colour(), |bar, colour| {
                bar.bg(linear_gradient(
                    90.,
                    linear_color_stop(colour.opacity(0.45), 0.),
                    linear_color_stop(self.panel(), 0.55),
                ))
            })
            .flex()
            .items_center()
            .gap(px(crate::theme::PLAYBAR_GAP))
            .pt(px(if classic {
                crate::theme::CLASSIC_PLAYBAR_PADDING_TOP
            } else {
                8.
            }))
            .pb(px(10.))
            .when(classic, |bar| {
                bar.px(px(crate::theme::CLASSIC_PLAYBAR_PADDING_X))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(crate::theme::PLAYBAR_LEFT_GAP))
                    .pl(px(crate::theme::PLAYBAR_LEFT_PADDING))
                    .child(
                        div()
                            .flex_none()
                            .child(self.cover(&track, crate::theme::PLAYBAR_ART)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(crate::theme::TRACK_META_GAP))
                            .pr(px(6.))
                            .child(
                                div()
                                    .text_size(px(crate::theme::TRACK_TITLE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(if track.title.is_empty() {
                                        "Choose something to play".into()
                                    } else {
                                        track.title.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(crate::theme::SUBTITLE))
                                    .text_color(self.muted())
                                    .truncate()
                                    .child(track.artist.clone()),
                            ),
                    )
                    .child(
                        self.pill(
                            "like-current",
                            if track.liked { "liked" } else { "like" },
                            track.liked,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.like(liked.clone(), cx))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(center))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(crate::theme::CONTROL_GAP))
                            .child(
                                self.control("shuffle", "shuffle", self.state.queue.shuffle)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        Arc::make_mut(&mut this.state.queue).toggle_shuffle();
                                        this.queue_change(cx);
                                    })),
                            )
                            .child(self.control("previous", "previous", false).on_click(
                                cx.listener(|this, _, _, cx| this.command(Command::Previous, cx)),
                            ))
                            .child(
                                div()
                                    .id("play")
                                    .flex_none()
                                    .size(px(crate::theme::PLAY_BUTTON))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .text_color(self.foreground())
                                    .hover(|state| {
                                        state.bg(self
                                            .foreground()
                                            .opacity(crate::theme::HOVER_STATE))
                                    })
                                    .active(|state| {
                                        state.bg(self
                                            .foreground()
                                            .opacity(crate::theme::PRESSED_STATE))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.command(
                                            if this.state.playing {
                                                Command::Pause
                                            } else {
                                                Command::Play
                                            },
                                            cx,
                                        )
                                    }))
                                    .child(
                                        icon(if self.state.playing { "pause" } else { "play" })
                                            .size(px(crate::theme::PLAY_GLYPH)),
                                    ),
                            )
                            .child(self.control("next", "next", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    if let Some(t) = this.state.queue.current() {
                                        let _ = this.store.heard(t, true);
                                    }
                                    this.command(Command::Next, cx);
                                },
                            )))
                            .child(
                                self.control("repeat", "repeat", self.state.queue.repeat > 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let queue = Arc::make_mut(&mut this.state.queue);
                                        queue.repeat = (queue.repeat + 1) % 3;
                                        this.queue_change(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(self.time_label(self.state.position))
                            .child(self.progress(0, crate::theme::SCRUBBER_HEIGHT, 0., cx))
                            .child(self.time_label(self.state.duration)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(crate::theme::PLAYBAR_RIGHT_GAP))
                    .pr(px(crate::theme::PLAYBAR_RIGHT_PADDING))
                    .child(
                        self.control("queue", "queue", self.page == Page::Queue)
                            // The queue button shows the queue, and pressed again takes the
                            // listener back to where they were.
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.page == Page::Queue && !this.back.is_empty() {
                                    this.go_back(cx);
                                } else if this.page == Page::Queue {
                                    this.navigate(Page::Home, cx);
                                } else {
                                    this.navigate(Page::Queue, cx);
                                }
                            })),
                    )
                    .child(
                        self.control("lyrics", "lyrics", self.right_panel && self.lyrics_panel)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.right_panel = !(this.right_panel && this.lyrics_panel);
                                this.lyrics_panel = this.right_panel;
                                cx.notify();
                            })),
                    )
                    .child(
                        self.control("sound", "equalizer", matches!(self.modal, Modal::Sound))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.modal = if matches!(this.modal, Modal::Sound) {
                                    Modal::None
                                } else {
                                    Modal::Sound
                                };
                                cx.notify();
                            })),
                    )
                    .child(self.sleep_menu(cx))
                    // Riff drops the volume slider from the right column when the
                    // row runs out of room; the same arithmetic decides it here.
                    .when(
                        crate::theme::playbar_volume_shown(
                            self.viewport_width,
                            self.settings.mode == "Classic",
                        ),
                        |column| {
                            column.child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(crate::theme::VOLUME_GAP))
                                    .child(
                                        self.control("mute", crate::theme::volume_glyph(self.settings.volume), self.settings.volume == 0.)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.key_mute(cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .w(px(crate::theme::VOLUME_WIDTH))
                                            .flex()
                                            .items_center()
                                            .child(self.progress(
                                                1,
                                                24.,
                                                crate::theme::VOLUME_THUMB,
                                                cx,
                                            )),
                                    ),
                            )
                        },
                    )
                    .child(
                        self.pill("fullscreen", "maximize", self.fullscreen)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.fullscreen {
                                    this.leave_karaoke(window);
                                } else {
                                    this.fullscreen = true;
                                    if !window.is_fullscreen() {
                                        window.toggle_fullscreen();
                                    }
                                    this.start_visualizer(cx);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
    /// `.control-btn` is a 36 pixel transparent circle carrying an 18 pixel
    /// glyph at 55% `on-surface` that brightens to full `on-surface` on hover,
    /// when active and when the mode it switches is on.
    pub(super) fn control(
        &self,
        id: &'static str,
        glyph: &'static str,
        selected: bool,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .size(px(crate::theme::CONTROL_BUTTON))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(if selected {
                self.foreground()
            } else {
                self.foreground().opacity(crate::theme::CONTROL_MUTED)
            })
            .hover(|state| state.bg(self.foreground().opacity(crate::theme::HOVER_STATE)))
            .active(|state| state.bg(self.foreground().opacity(crate::theme::PRESSED_STATE)))
            .child(icon(glyph).size(px(crate::theme::CONTROL_GLYPH)))
    }
    /// `.btn-icon-pill` is the same 36 pixel circle but on `surface-container`
    /// with an `on-surface-variant` glyph, used for the like and fullscreen
    /// actions that sit apart from the transport.
    pub(super) fn pill(
        &self,
        id: &'static str,
        glyph: &'static str,
        selected: bool,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .size(px(crate::theme::PILL_BUTTON))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(if selected {
                self.accent_container()
            } else {
                self.raised()
            })
            .text_color(if selected {
                self.on_accent_container()
            } else {
                self.muted()
            })
            .hover(|state| state.bg(self.foreground().opacity(crate::theme::HOVER_STATE)))
            .active(|state| state.bg(self.foreground().opacity(crate::theme::PRESSED_STATE)))
            .child(icon(glyph).size(px(crate::theme::PILL_GLYPH)))
    }
    /// `.time-label` is 36 pixels of centred 12 pixel type at 65% `on-surface`.
    pub(super) fn time_label(&self, seconds: f32) -> AnyElement {
        div()
            .flex_none()
            .w(px(crate::theme::TIME_LABEL_WIDTH))
            .text_align(TextAlign::Center)
            .text_size(px(crate::theme::TIME_LABEL))
            .text_color(self.foreground().opacity(crate::theme::TIME_LABEL_ALPHA))
            .child(clock(seconds as f64))
            .into_any_element()
    }

    /// The shelf a search runs against. Riff keeps this choice in Settings, and
    /// Rillune does too, but because every result says where it came from the
    /// search page also offers it. Measured from `.theme-mode-toggle`: a pill
    /// with 4 pixels of padding holding 6 by 16 pixel buttons at 12 pixels of
    /// type, the chosen one on `secondary-container` at weight 700.
    fn source_pill(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut pill = div()
            .flex()
            .flex_none()
            .items_center()
            .rounded_full()
            .bg(self.panel())
            .p(px(crate::theme::SEGMENT_PADDING))
            .gap(px(crate::theme::SEGMENT_GAP));
        let mut sources = vec![crate::provider::MUSIC, "YouTube", "SoundCloud"];
        if crate::source::tidal::signed_in() {
            sources.push(crate::source::tidal::SOURCE);
        }
        sources.push("Local");
        for (i, source) in sources.into_iter().enumerate() {
            let chosen = self.source == source;
            pill = pill.child(
                div()
                    .id(("search-source", i))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .py(px(crate::theme::SEGMENT_BUTTON_PADDING_Y))
                    .px(px(crate::theme::SEGMENT_BUTTON_PADDING_X))
                    .text_size(px(crate::theme::SEGMENT_TYPE))
                    .font_weight(if chosen {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .cursor_pointer()
                    .when(chosen, |item| {
                        item.bg(self.secondary_container())
                            .text_color(self.on_secondary_container())
                    })
                    .when(!chosen, |item| {
                        item.text_color(self.muted()).hover(|item| {
                            item.bg(self.foreground().opacity(crate::theme::HOVER_STATE))
                        })
                    })
                    .truncate()
                    .child(source)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.source = source.into();
                        this.settings.music_source = source.into();
                        this.save();
                        this.search_deadline = Some(Instant::now());
                        this.searching = true;
                        this.wake(cx);
                        cx.notify();
                    })),
            );
        }
        pill.into_any_element()
    }

    /// `.search-filter-chips` over the results: All, Songs, Artists, Albums and
    /// Playlists as 32 pixel pills at radius 16, the chosen one filled with
    /// `primary-container`.
    fn filter_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(crate::theme::SEARCH_CHIPS_GAP))
            .pb(px(crate::theme::SEARCH_CHIPS_BOTTOM));
        for (i, label) in ["All", "Songs", "Artists", "Albums", "Playlists"]
            .into_iter()
            .enumerate()
        {
            let chosen = self.search_filter == label;
            row = row.child(
                div()
                    .id(("search-filter", i))
                    .flex()
                    .items_center()
                    .h(px(crate::theme::SEARCH_CHIP_HEIGHT))
                    .px(px(crate::theme::SEARCH_CHIP_PADDING))
                    .rounded(px(crate::theme::SEARCH_CHIP_RADIUS))
                    .text_size(px(crate::theme::SEARCH_CHIP_TYPE))
                    .font_weight(if chosen {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .cursor_pointer()
                    .when(chosen, |chip| {
                        chip.bg(self.accent_container())
                            .text_color(self.on_accent_container())
                    })
                    .when(!chosen, |chip| {
                        chip.bg(self.panel())
                            .text_color(self.muted())
                            .hover(|chip| chip.bg(self.raised()).text_color(self.foreground()))
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.search_filter = label.into();
                        cx.notify();
                    })),
            );
        }
        row.into_any_element()
    }

    /// Put a query in the box and search straight away, which is what tapping an
    /// artist or album card does.
    fn search_for(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = query.to_string();
        self.search
            .update(cx, |field, cx| field.set_value(text, window, cx));
        self.search_deadline = Some(Instant::now());
        self.searching = true;
        self.wake(cx);
        cx.notify();
    }

    fn search_section(&self, title: &str, body: AnyElement) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(crate::theme::SEARCH_SECTION_TITLE))
                    .font_weight(FontWeight::BOLD)
                    .text_color(self.foreground())
                    .mb(px(crate::theme::SEARCH_SECTION_TITLE_GAP))
                    .truncate()
                    .child(title.to_string()),
            )
            .child(body)
            .into_any_element()
    }

    /// Riff's `.empty-hint`: when a list has nothing in it, the list says so in
    /// its own body text instead of leaving a blank rectangle. Riff's line sits
    /// at the top of the column; here it sits in the middle of the space the rows
    /// would have had, which is where the eye is already looking.
    /// An empty page says what would be here, and offers the step that fills it.
    fn empty_hint(&self, cx: &mut Context<Self>) -> AnyElement {
        let (glyph, title, action): (&'static str, &'static str, Option<(&'static str, u8)>) = match self.page {
            Page::Library | Page::Artists | Page::Albums => ("library", "Your music lives here", Some(("Add music", 0))),
            Page::Liked => ("liked", "Songs you love", Some(("Find something to love", 1))),
            Page::History => ("history", "Nothing played yet", Some(("Find something to play", 1))),
            Page::Playlist(_) => ("playlists", "An empty playlist", Some(("Find songs to add", 1))),
            Page::Queue => ("queue", "The queue is empty", Some(("Find something to play", 1))),
            _ => ("search", "Nothing here yet", None),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(
                div()
                    .size(px(64.))
                    .rounded_full()
                    .bg(self.raised())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph).size(px(28.)).text_color(self.accent())),
            )
            .child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).child(title))
            .child(
                div()
                    .max_w(px(360.))
                    .text_center()
                    .text_size(px(crate::theme::EMPTY_HINT_TEXT))
                    .text_color(self.muted())
                    .child(empty_words(&self.page)),
            )
            .when_some(action, |d, (label, what)| {
                d.child(
                    Button::new("empty-action")
                        .primary()
                        .label(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if what == 0 {
                                this.pick_files(cx);
                            } else {
                                this.search.update(cx, |s, cx| s.focus(window, cx));
                            }
                        })),
                )
            })
            .into_any_element()
    }

    fn search_sections(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search.read(cx).value().trim().to_string();
        let shelves = super::search::shelves(&self.rows);
        let playlists = super::search::matching_playlists(&self.playlists, &query);
        let filter = self.search_filter.as_str();
        let show = |kind: &str| filter == "All" || filter == kind;
        let queue = self.page == Page::Queue;
        let mut body = div()
            .id("search-scroll")
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_search)
            .gap(px(crate::theme::SEARCH_SECTIONS_GAP));
        if self.searching {
            body = body.child(div().text_color(self.muted()).child("Searching\u{2026}"));
        }
        if self.rows.is_empty() && !self.searching {
            body = body.child(div().text_color(self.muted()).child(if query.is_empty() {
                format!("Type in the search box to look on {}.", self.source)
            } else {
                format!("Nothing found on {}.", self.source)
            }));
        }
        if !self.cards.is_empty() {
            // The service said which artists, records and playlists match, so those
            // are shown as themselves and open as their own pages.
            let pick = |kinds: &[crate::source::Kind]| crate::source::Shelf {
                title: String::new(),
                cards: self
                    .cards
                    .iter()
                    .filter(|c| kinds.contains(&c.kind))
                    .cloned()
                    .collect(),
                more: String::new(),
            };
            use crate::source::Kind;
            for (chip, title, kinds) in [
                ("Artists", "Artists", &[Kind::Artist][..]),
                ("Albums", "Albums", &[Kind::Album, Kind::Single][..]),
                ("Playlists", "Playlists", &[Kind::Playlist][..]),
            ] {
                let mut shelf = pick(kinds);
                if show(chip) && !shelf.cards.is_empty() {
                    shelf.title = title.into();
                    body = body.child(self.shelf_row(&format!("search-{chip}"), &shelf, cx));
                }
            }
            if show("Playlists") && !playlists.is_empty() {
                body = body.child(self.playlist_section(&playlists, cx));
            }
        } else {
            // An empty shelf is left out rather than drawn as a heading over nothing.
            if show("Artists") && !shelves.artists.is_empty() {
                body = body.child(self.artist_section(&shelves.artists, cx));
            }
            if show("Albums") && !shelves.albums.is_empty() {
                body = body.child(self.album_section(&shelves.albums, cx));
            }
            if show("Playlists") && !playlists.is_empty() {
                body = body.child(self.playlist_section(&playlists, cx));
            }
        }
        if show("Songs") {
            let mut songs = div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(crate::theme::ROW_LIST_GAP));
            for (i, track) in self.rows.iter().enumerate() {
                songs = songs.child(self.row(i, track.clone(), queue, cx));
            }
            body = body.child(songs);
        }
        self.scrolled(body, &self.scroll_search)
    }

    /// The artist cards Riff stacks above the results: a 420 pixel maximum card
    /// with a 64 pixel circle, the name at 16 over a 12 pixel label.
    fn artist_section(&self, cards: &[super::search::Card], cx: &mut Context<Self>) -> AnyElement {
        let mut column = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(crate::theme::SEARCH_ARTIST_CARDS_GAP));
        for (i, card) in cards.iter().enumerate() {
            let artist = card.name.clone();
            column = column.child(
                div()
                    .id(("search-artist", i))
                    .flex()
                    .items_center()
                    .min_w_0()
                    .max_w(px(crate::theme::SEARCH_ARTIST_CARD_MAX))
                    .gap(px(crate::theme::SEARCH_ARTIST_CARD_GAP))
                    .p(px(crate::theme::SEARCH_ARTIST_CARD_PADDING))
                    .rounded(px(crate::theme::SEARCH_ARTIST_CARD_RADIUS))
                    .bg(self.panel())
                    .hover(|card| card.bg(self.raised()))
                    .cursor_pointer()
                    .child(self.cover_at(
                        &self.rows[card.index],
                        crate::theme::SEARCH_AVATAR,
                        crate::theme::SEARCH_AVATAR / 2.,
                        self.panel(),
                        22.,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(crate::theme::SEARCH_ARTIST_INFO_GAP))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(px(crate::theme::SEARCH_ARTIST_NAME))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(self.foreground())
                                    .truncate()
                                    .child(card.name.clone()),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(px(crate::theme::SEARCH_ARTIST_LABEL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(self.muted())
                                    .truncate()
                                    .child(card.sub.clone()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.search_for(&artist, window, cx);
                    })),
            );
        }
        self.search_section("Artists", column.into_any_element())
    }

    /// `.search-albums-row` is a horizontal shelf of 172 pixel cards, 16 pixels
    /// apart, whose scrollbar is hidden rather than styled.
    fn album_section(&self, cards: &[super::search::Card], cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .id("search-albums")
            .flex()
            .items_start()
            .w_full()
            .min_w_0()
            .gap(px(crate::theme::SEARCH_SHELF_GAP))
            .pt(px(crate::theme::SEARCH_SHELF_PADDING_TOP))
            .pb(px(crate::theme::SEARCH_SHELF_PADDING_BOTTOM))
            .overflow_x_scroll();
        for (i, card) in cards.iter().enumerate() {
            let album = card.name.clone();
            let artist = self.rows[card.index].artist.clone();
            row = row.child(
                div()
                    .id(("search-album", i))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(crate::theme::SEARCH_CARD))
                    .gap(px(crate::theme::SEARCH_CARD_GAP))
                    .cursor_pointer()
                    .hover(|card| card.bg(self.highest()))
                    .child(self.cover_at(
                        &self.rows[card.index],
                        crate::theme::SEARCH_COVER,
                        crate::theme::SEARCH_COVER_RADIUS,
                        self.panel(),
                        30.,
                    ))
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_CARD))
                            .min_w_0()
                            .text_size(px(crate::theme::SEARCH_CARD_TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.foreground())
                            .truncate()
                            .child(card.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_CARD))
                            .min_w_0()
                            .text_size(px(crate::theme::SEARCH_CARD_SUB))
                            .text_color(self.muted())
                            .truncate()
                            .child(card.sub.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.search_for(&format!("{artist} {album}"), window, cx);
                    })),
            );
        }
        self.search_section("Albums", row.into_any_element())
    }

    /// Playlists you already own whose name matches the search, in the same
    /// shelf shape as the albums.
    fn playlist_section(&self, playlists: &[(i64, String)], cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .id("search-playlists")
            .flex()
            .items_start()
            .w_full()
            .min_w_0()
            .gap(px(crate::theme::SEARCH_SHELF_GAP))
            .pt(px(crate::theme::SEARCH_SHELF_PADDING_TOP))
            .pb(px(crate::theme::SEARCH_SHELF_PADDING_BOTTOM))
            .overflow_x_scroll();
        for (i, (id, name)) in playlists.iter().enumerate() {
            let id = *id;
            let name = name.clone();
            row = row.child(
                div()
                    .id(("search-playlist", i))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(crate::theme::SEARCH_CARD))
                    .gap(px(crate::theme::SEARCH_CARD_GAP))
                    .cursor_pointer()
                    .hover(|card| card.bg(self.highest()))
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_COVER))
                            .h(px(crate::theme::SEARCH_COVER))
                            .rounded(px(crate::theme::SEARCH_COVER_RADIUS))
                            .bg(self.panel())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                icon("playlists")
                                    .size(px(crate::theme::ROW_THUMB_GLYPH + 12.))
                                    .text_color(self.muted()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_CARD))
                            .min_w_0()
                            .text_size(px(crate::theme::SEARCH_CARD_TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.foreground())
                            .truncate()
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_CARD))
                            .min_w_0()
                            .text_size(px(crate::theme::SEARCH_CARD_SUB))
                            .text_color(self.muted())
                            .truncate()
                            .child("Playlist"),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(Page::Playlist(id), cx);
                    })),
            );
        }
        self.search_section("Playlists", row.into_any_element())
    }
}

/// Riff's empty-list wording, taken from the map in its `renderTracksList`.
pub(super) fn empty_words(page: &Page) -> &'static str {
    match page {
        Page::Search => "No matching tracks. Try a different search.",
        Page::Liked => "Press the heart on any song and it is kept here.",
        Page::Playlist(_) => "Right-click any song and choose a playlist to file it here.",
        Page::Library => "Add files or a folder from your computer, or download songs you stream.",
        Page::History => "What you play shows up here, newest first.",
        Page::Queue => "Play a song, an album or a playlist and what comes next lines up here.",
        _ => "No songs to show.",
    }
}

/// A right-to-left line set word by word: the words run from the right and wrap
/// between one another. GPUI wraps a line by measuring it in reading order, which for
/// Arabic or Hebrew breaks inside words and leaves letters stranded on the next line;
/// a word on its own is one right-to-left run, which it draws correctly.
pub(super) fn right_to_left(text: &str, gap: f32) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_row_reverse()
        .gap(px(gap))
        .children(text.split_whitespace().map(|word| div().child(word.to_owned())))
}

/// Where each timed word sits in its line, in order, or nothing if the words do not
/// read back out of the line as written.
fn word_ranges(line: &str, words: &[(f64, String)]) -> Option<Vec<std::ops::Range<usize>>> {
    let mut from = 0;
    let mut ranges = Vec::with_capacity(words.len());
    for (_, word) in words {
        let word = word.trim();
        if word.is_empty() {
            return None;
        }
        let at = from + line.get(from..)?.find(word)?;
        ranges.push(at..at + word.len());
        from = at + word.len();
    }
    Some(ranges)
}
