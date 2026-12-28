use super::*;

/// Where a song comes from in the words of the panel's head, and its format.
fn playing_from(t: &Track) -> (String, String) {
    if t.title.is_empty() {
        return Default::default();
    }
    let from = if !t.plays_from.is_empty() { &t.plays_from } else { &t.source };
    let from = if t.is_local() { "Your files" } else { crate::provider::current_source(from) };
    (from.to_owned(), rillune_core::model::sound_badge(t))
}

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
        if self.page == Page::Stats {
            return self.stats_page(cx);
        }
        let title = match self.page {
            Page::Search => "Search".into(),
            Page::Library => "Local files".into(),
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
        let queue = self.page == Page::Queue;
        let mut view = div().flex().flex_col().size_full().p_5().gap(px(20.));
        if self.has_hero() {
            // A wash of the accent behind the head, fading out before the songs, the
            // way Spotify colours the top of a list page.
            let wash = self.accent();
            view = view
                .rounded(px(self.radius(crate::theme::RADIUS_MEDIUM)))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(wash.opacity(0.2), 0.),
                    linear_color_stop(wash.opacity(0.), 0.4),
                ))
                .child(self.page_hero(&title, cx))
                .child(self.hero_actions(cx));
        } else {
            let mut head = div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(desktop::fs(crate::theme::scaled(28.)))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .truncate()
                        .child(title),
                )
                .child(div().flex_1());
            if matches!(self.page, Page::Artists | Page::Albums) {
                head = head.child(self.collection_tabs(cx));
            }
            view = view.child(head);
            if self.page == Page::Search {
                view = view.child(self.source_pill(cx));
            }
        }
        if self.page == Page::Artists || self.page == Page::Albums {
            // These pages hold groups rather than songs, so emptiness is about the
            // groups: asking whether the songs are empty was always true here and the
            // page showed a polite nothing where its artists should have been.
            if self.groups.is_empty() {
                return view.child(self.empty_hint(cx)).into_any_element();
            }
            let albums = self.page == Page::Albums;
            let kind = if albums { "Album" } else { "Artist" };
            let list = div()
                .id("group-scroll")
                .flex()
                .flex_wrap()
                .content_start()
                .gap(px(8.))
                .flex_1()
                // Without this the list grew to the height of its own rows and the
                // window cut the bottom of it off: an artist page could not be
                // scrolled at all.
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll_group)
                .children(
                    self.groups
                        .clone()
                        .into_iter()
                        .enumerate()
                        .map(|(i, (name, count))| self.group_card(i, kind, name, count, cx)),
                );
            let naming = format!(
                "{} {}",
                self.total,
                match (albums, self.total) {
                    (true, 1) => "record",
                    (true, _) => "records",
                    (false, 1) => "artist",
                    (false, _) => "artists",
                }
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
            view = view.child(div().text_size(desktop::fs(12.)).text_color(self.muted()).child(format!(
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
    /// One artist or record on its page: the cover (round for an artist), the name,
    /// how many songs, and a Play button that rises over the cover on hover.
    fn group_card(
        &self,
        i: usize,
        kind: &'static str,
        name: String,
        count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = 156.;
        let round = kind == "Artist";
        let radius = if round { size / 2. } else { self.radius(6.) };
        let title = if name.is_empty() { "Unknown".to_string() } else { name.clone() };
        let cover = self.group_picture(kind, &name);
        let picture: AnyElement = match cover {
            Some(path) => div()
                .size(px(size))
                .rounded(px(radius))
                .overflow_hidden()
                .child(
                    img(self.cover_file(path, size))
                        .size_full()
                        .rounded(px(radius))
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            None => div()
                .size(px(size))
                .rounded(px(radius))
                .bg(self.highest())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    icon(if round { "artist" } else { "albums" })
                        .size(px(48.))
                        .text_color(self.muted()),
                )
                .into_any_element(),
        };
        let group = format!("group-card-{i}");
        let opening = name.clone();
        let playing = name.clone();
        let state = self.foreground();
        div()
            .id(("group", i))
            .group(group.clone())
            .w(px(size + 24.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(12.))
            .rounded(px(self.radius(8.)))
            .cursor_pointer()
            .hover(|style| style.bg(state.opacity(0.06)))
            .active(|style| style.bg(state.opacity(0.1)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.navigate(
                    Page::Group {
                        kind,
                        name: opening.clone(),
                    },
                    cx,
                );
            }))
            .child(
                div()
                    .relative()
                    .mb(px(6.))
                    .child(picture)
                    .child(
                        div()
                            .id(("group-play", i))
                            .absolute()
                            .right(px(8.))
                            .bottom(px(8.))
                            .size(px(44.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(self.accent())
                            .text_color(self.on_accent())
                            .shadow_md()
                            .opacity(0.)
                            .group_hover(group, |style| style.opacity(1.))
                            .child(icon("play").size(px(20.)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                // The page carries names and counts; the songs are read
                                // when one is asked for, so a whole artist plays rather
                                // than the part that happened to be on screen.
                                match this.store.group_songs(kind, &playing) {
                                    Ok(songs) if !songs.is_empty() => {
                                        this.command(Command::Choose(songs, 0), cx);
                                    }
                                    Ok(_) => {
                                        this.status = "That group has no songs left.".into();
                                        cx.notify();
                                    }
                                    Err(error) => {
                                        this.status = error.to_string();
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .text_size(desktop::fs(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .truncate()
                    .text_size(desktop::fs(13.))
                    .text_color(self.muted())
                    .child(if count == 1 {
                        "1 song".to_string()
                    } else {
                        format!("{count} songs")
                    }),
            )
            .into_any_element()
    }
    /// The strip under a long list: which part of how many songs are on show, and the
    /// two buttons that turn the page. A list that fits in one page does not get this
    /// strip at all, because buttons that do nothing look broken.
    fn pager(&self, naming: &str, shown: usize, page: usize, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .justify_between()
            .items_center()
            .child(div().text_size(desktop::fs(12.)).text_color(self.muted()).child(format!(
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
            .child(self.panel_source(&track))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(crate::theme::RIGHT_PANEL_ART_GAP))
                    .flex_shrink_0()
                    .child(self.cover_at(
                        &track,
                        crate::theme::panel_art(
                            crate::theme::panel_width(self.settings.right_panel_width, self.viewport_width),
                            self.viewport_height,
                        ),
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
                                    .text_size(desktop::fs(crate::theme::RIGHT_PANEL_TITLE))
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
                        self.artist_links("panel", &track, self.foreground(), cx)
                            .w_full()
                            .justify_center()
                            .text_size(desktop::fs(crate::theme::RIGHT_PANEL_ARTIST))
                            .text_color(self.muted())
                            .when(track.title.is_empty(), |line| line.child("Select a track to listen")),
                    ),
            );
        if self.lyrics_panel {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    // In a narrow panel the buttons stand under the two words.
                    .flex_wrap()
                    .gap(px(6.))
                    .pb(px(8.))
                    .child(self.panel_tabs(cx))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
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
                                    let id = this.song_id();
                                    this.settings.nudge_lyrics(&id, -0.1);
                                    this.save();
                                    cx.notify();
                                }),
                            ))
                            .when(self.settings.offset_for(&self.song_id()).abs() > 0.05, |row| {
                                // How far these words are moved; pressing it puts them back.
                                let moved = self.settings.offset_for(&self.song_id());
                                row.child(self.chip("lyrics-moved", format!("{moved:+.1}s ×"), true).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let id = this.song_id();
                                        this.settings.lyrics_offsets.remove(&id);
                                        this.settings.lyrics_offset = 0.;
                                        this.save();
                                        cx.notify();
                                    },
                                )))
                            })
                            .child(self.chip("lyrics-later", "+0.1s", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    let id = this.song_id();
                                    this.settings.nudge_lyrics(&id, 0.1);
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
                    .child(self.panel_tabs(cx)),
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
    /// The head of the panel: where the song that plays comes from, and how good it is.
    fn panel_source(&self, track: &Track) -> AnyElement {
        let playing = self.state.playing;
        let (from, sound) = playing_from(track);
        div()
            .absolute()
            .top(px(16.))
            .left(px(crate::theme::RIGHT_PANEL_PADDING))
            .right(px(crate::theme::RIGHT_PANEL_PADDING))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(desktop::fs(13.))
            .when(!from.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(self.accent())
                        .when(playing, |dot| dot.bg(self.accent())),
                )
                .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(from))
                .when(!sound.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(self.accent_container())
                            .text_color(self.on_accent_container())
                            .text_size(desktop::fs(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(sound),
                    )
                })
            })
            .into_any_element()
    }
    /// The two halves of the panel as words, the one on show in full ink.
    fn panel_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .flex_none()
                .cursor_pointer()
                .text_size(desktop::fs(crate::theme::META))
                .font_weight(FontWeight::BOLD)
                .text_color(if on { self.foreground() } else { self.muted().opacity(0.7) })
                .hover(|d| d.text_color(self.foreground()))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.lyrics_panel = id == "np-lyrics";
                    cx.notify();
                }))
        };
        div()
            .flex()
            .gap(px(14.))
            .child(tab("np-lyrics", "Lyrics", self.lyrics_panel))
            .child(tab("np-queue", "Up next", !self.lyrics_panel))
            .into_any_element()
    }
    /// `.lyrics-action-btn` when it carries a word: 4 by 10 pixels of padding
    /// in a full radius, 11 pixels of type at the font scale.
    pub(super) fn chip(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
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
            .text_size(desktop::fs(crate::theme::CHIP))
            .when(!selected, |chip| {
                chip.hover(|state| state.bg(self.raised()).text_color(self.foreground()))
            })
            .child(label.into())
    }
    pub(super) fn lyric_view(&self, large: bool, cx: &mut Context<Self>) -> AnyElement {
        // Timed lyrics flow in the lyrics layer: a sweep through each word, lines that
        // fade with distance, a gliding column.
        if self.lyrics.synchronized && !self.lyrics.lines.is_empty() {
            return self.lyrics_slot(
                large,
                self.foreground(),
                crate::theme::LYRIC_FLOW * self.desktop.lyrics_scale() * desktop::scale(),
                FontWeight::BOLD,
                self.desktop.lyrics_text_align(),
                crate::theme::LYRIC_FLOW_GAP * self.desktop.lyrics_scale(),
                cx,
            );
        }
        let active = self
            .lyrics
            .active(self.state.position as f64 + self.settings.offset_for(&self.song_id()));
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
                            let dialog = rfd::AsyncFileDialog::new().add_filter("Lyrics", &["lrc", "txt"]);
                            this.ask_file(dialog, cx, |this, path, _| {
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
                            });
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
                            let align = if rtl {
                                TextAlign::Right
                            } else {
                                self.desktop.lyrics_text_align()
                            };
                            let scale = self.desktop.lyrics_scale();
                            let row = div()
                                .id(("lyric", i))
                                .text_size(desktop::fs(crate::theme::LYRIC_LINE * scale))
                                .line_height(desktop::fs(crate::theme::LYRIC_LINE_HEIGHT * scale))
                                .font_family(self.desktop.lyrics_family())
                                .text_align(align)
                                .font_weight(FontWeight::SEMIBOLD)
                                .py(px(crate::theme::LYRIC_LINE_PADDING_Y))
                                .px(px(crate::theme::LYRIC_LINE_PADDING_X))
                                .rounded(px(crate::theme::RADIUS_MEDIUM))
                                .text_color(self.foreground().opacity(if sung {
                                    1.
                                } else {
                                    crate::theme::LYRIC_LINE_MUTED
                                }))
                                .cursor_pointer()
                                // A hover style replaces the text style, so the alignment
                                // is given again or a hovered line jumps.
                                .hover(move |state| state.text_color(self.foreground()).text_align(align))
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
                                let now = self.state.position as f64 + self.settings.offset_for(&self.song_id());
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
                        .text_size(desktop::fs(12.))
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
            .text_size(desktop::fs(crate::theme::LYRIC_LINE * 0.72))
            .line_height(desktop::fs(crate::theme::LYRIC_LINE_HEIGHT * 0.72))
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
        // The compact bar is the same bar with less air: a smaller cover, a smaller
        // play button, and the controls drawn closer to the seek bar.
        let compact = self.desktop.compact_playbar() && !classic;
        let art = if compact { 48. } else { crate::theme::PLAYBAR_ART };
        let play_size = if compact { 38. } else { crate::theme::PLAY_BUTTON };
        let play_glyph = if compact { 22. } else { crate::theme::PLAY_GLYPH };
        div()
            .h(px(if classic {
                crate::theme::CLASSIC_PLAYER_BAR
            } else if compact {
                72.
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
            } else if compact {
                4.
            } else {
                8.
            }))
            .pb(px(if compact { 6. } else { 10. }))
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
                            .child(self.cover(&track, art)),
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
                                    .text_size(desktop::fs(crate::theme::TRACK_TITLE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(if track.title.is_empty() {
                                        "Choose something to play".into()
                                    } else {
                                        track.title.clone()
                                    }),
                            )
                            .child(
                                self.artist_links("bar", &track, self.foreground(), cx)
                                    .text_size(desktop::fs(crate::theme::SUBTITLE))
                                    .text_color(self.muted()),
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
                    .gap(px(if compact { 0. } else { 8. }))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(crate::theme::CONTROL_GAP))
                            .child(
                                self.control("shuffle", "shuffle", self.state.queue.shuffle)
                                    .on_click(cx.listener(|this, _, _, cx| this.key_shuffle(cx))),
                            )
                            .child(self.control("previous", "previous", false).on_click(
                                cx.listener(|this, _, _, cx| this.command(Command::Previous, cx)),
                            ))
                            .child(
                                div()
                                    .id("play")
                                    .flex_none()
                                    .size(px(play_size))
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
                                            .size(px(play_glyph)),
                                    ),
                            )
                            .child(self.control("next", "next", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    if let Some(t) = this.state.queue.current().cloned() {
                                        this.heard(&t, true);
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
                            )
                            .child(self.automix_in_bar(center, cx)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(self.time_label(self.state.position))
                            .child(self.progress(
                                0,
                                if compact { 20. } else { crate::theme::SCRUBBER_HEIGHT },
                                0.,
                                cx,
                            ))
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
                    .child(self.sleep_button(cx))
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
            .relative()
            // On is the accent with a dot under it, so it reads without comparing two
            // greys; the mute button says it with its glyph.
            .text_color(if selected {
                self.accent()
            } else {
                self.foreground().opacity(crate::theme::CONTROL_MUTED)
            })
            .hover(|state| state.bg(self.foreground().opacity(crate::theme::HOVER_STATE)))
            .active(|state| state.bg(self.foreground().opacity(crate::theme::PRESSED_STATE)))
            .child(icon(glyph).size(px(crate::theme::CONTROL_GLYPH)))
            .when(selected && id != "mute", |button| {
                button.child(
                    div()
                        .absolute()
                        .bottom(px(1.))
                        .left(px(crate::theme::CONTROL_BUTTON / 2. - 2.))
                        .size(px(4.))
                        .rounded_full()
                        .bg(self.accent()),
                )
            })
            // Repeat one and Smart Shuffle are more than on, and say so.
            .when_some(self.control_mark(id), |button, mark| {
                button.child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .right(px(0.))
                        .size(px(13.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(self.accent())
                        .text_color(self.on_accent())
                        .text_size(px(9.))
                        .font_weight(FontWeight::BOLD)
                        .child(mark),
                )
            })
            .tooltip({
                let hint = SharedString::from(self.control_hint(id));
                move |window, cx| gpui_component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
            })
    }
    fn control_mark(&self, id: &str) -> Option<&'static str> {
        match id {
            "repeat" if self.state.queue.repeat == 2 => Some("1"),
            "shuffle" if self.state.queue.shuffle && self.state.queue.smart => Some("+"),
            _ => None,
        }
    }
    /// What a button of the play bar does, and where it stands now.
    fn control_hint(&self, id: &str) -> &'static str {
        let queue = &self.state.queue;
        match id {
            "shuffle" => match (queue.shuffle, queue.smart) {
                (true, true) => "Smart Shuffle is on: suggestions are mixed in (H)",
                (true, false) => "Shuffle is on (H)",
                _ => "Shuffle is off (H)",
            },
            "repeat" => match queue.repeat {
                1 => "Repeat is on: the whole queue (R)",
                2 => "Repeat is on: this song (R)",
                _ => "Repeat is off (R)",
            },
            "previous" => "Previous (Ctrl + Left)",
            "next" => "Next (Ctrl + Right)",
            "queue" => "Queue",
            "lyrics" if self.right_panel && self.lyrics_panel => "Hide the now playing panel (L)",
            "lyrics" => "Now playing and lyrics (L)",
            "sound" => "Sound Lab: equalizer, speed, pitch, reverb",
            "mute" if self.settings.volume == 0. => "Unmute (M)",
            "mute" => "Mute (M)",
            _ => "",
        }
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
            // A liked song's heart is filled and in the accent.
            .text_color(if selected && glyph == "liked" {
                self.accent()
            } else if selected {
                self.on_accent_container()
            } else {
                self.muted()
            })
            .hover(|state| state.bg(self.foreground().opacity(crate::theme::HOVER_STATE)))
            .active(|state| state.bg(self.foreground().opacity(crate::theme::PRESSED_STATE)))
            .child(icon(glyph).size(px(crate::theme::PILL_GLYPH)))
            .when_some(
                match glyph {
                    "liked" => Some("Remove from Liked Songs"),
                    "like" => Some("Save to Liked Songs"),
                    _ => None,
                },
                |pill, hint| {
                    pill.tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(hint).build(window, cx))
                },
            )
    }
    /// `.time-label` is 36 pixels of centred 12 pixel type at 65% `on-surface`.
    pub(super) fn time_label(&self, seconds: f32) -> AnyElement {
        div()
            .flex_none()
            .w(px(crate::theme::TIME_LABEL_WIDTH))
            .text_align(TextAlign::Center)
            .text_size(desktop::fs(crate::theme::TIME_LABEL))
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
        let mut sources = vec![crate::provider::MUSIC];
        if crate::source::subsonic::signed_in() {
            sources.push(crate::source::subsonic::SOURCE);
        }
        // Signed in from the main window: the sign-in is the same on this computer.
        if rillune_core::source::tidal::signed_in() {
            sources.push(rillune_core::source::tidal::SOURCE);
        }
        sources.extend([crate::source::archive::SOURCE, "SoundCloud"]);
        sources.extend(rillune_core::plugin::manager().sources().iter().filter(|i| i.id != "local").map(|i| i.name));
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
                    .text_size(desktop::fs(crate::theme::SEGMENT_TYPE))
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
                        // Picking a source is what starts it; signing in is for Settings.
                        if let Some(info) = rillune_core::plugin::manager().named(source) {
                            this.source_job(info.id, sources_view::SourceJob::Start, cx);
                        }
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
                    .text_size(desktop::fs(crate::theme::SEARCH_CHIP_TYPE))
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
                    .text_size(desktop::fs(crate::theme::SEARCH_SECTION_TITLE))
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
            .child(div().text_size(desktop::fs(18.)).font_weight(FontWeight::BOLD).child(title))
            .child(
                div()
                    .max_w(px(360.))
                    .text_center()
                    .text_size(desktop::fs(crate::theme::EMPTY_HINT_TEXT))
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

    /// What of the search did not work, why, and a button to try again. Nothing while all is
    /// well.
    pub(super) fn search_failed(&self, ink: Hsla, quiet: Hsla, cx: &mut Context<Self>) -> Option<AnyElement> {
        let query = self.search.read(cx).value().to_string();
        // Columns lists songs alone, so there the other half is not missed.
        let songs_only = crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Columns;
        let cards = if songs_only { Default::default() } else { self.cards_half(self.cards.len()) };
        let Some(super::search::Note::Failed(what, why)) = super::search::note(&query, self.songs_half(self.results.len()), cards) else {
            return None;
        };
        let own = !self.search_error.is_empty() && !self.results.is_empty();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(ink).child(what))
                        .child(div().text_size(desktop::fs(14.)).text_color(quiet).child(if own {
                            format!("{why} These songs are from your library.")
                        } else {
                            why
                        })),
                )
                .child(Button::new("search-retry").outline().label("Retry").on_click(cx.listener(|this, _, _, cx| this.search_again(cx))))
                .into_any_element(),
        )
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
        // What is under the chosen chip, which is what there is to see.
        let songs = if show("Songs") { self.rows.len() } else { 0 };
        let of_kind = |kind: &str, many: usize| if show(kind) { many } else { 0 };
        let found = if self.cards.is_empty() {
            of_kind("Artists", shelves.artists.len()) + of_kind("Albums", shelves.albums.len())
        } else {
            self.cards.iter().filter(|c| show(chip_of(c.kind))).count()
        };
        let cards = found + of_kind("Playlists", playlists.len());
        match super::search::note(&query, self.songs_half(songs), self.cards_half(cards)) {
            None => {}
            Some(super::search::Note::Failed(..)) => body = body.children(self.search_failed(self.foreground(), self.muted(), cx)),
            Some(note) => {
                body = body.child(div().text_color(self.muted()).child(match note {
                    super::search::Note::Ask => format!("Type in the search box to look on {}.", self.source),
                    super::search::Note::Busy(words) => words.to_owned(),
                    _ => format!("Nothing found for \u{201c}{query}\u{201d} on {}. Try other words, or another source.", self.source),
                }))
            }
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
                ..Default::default()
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
        } else if !self.cards_busy {
            // The service said nothing of them, so they are read from the songs. An empty
            // shelf is left out rather than drawn as a heading over nothing.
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
            // By their id at the service, if the song says it and names nobody else.
            let known = match self.rows[card.index].credited().as_slice() {
                [one] if !one.id.is_empty() => Some(one.clone()),
                _ => None,
            };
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
                                    .text_size(desktop::fs(crate::theme::SEARCH_ARTIST_NAME))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(self.foreground())
                                    .truncate()
                                    .child(card.name.clone()),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(desktop::fs(crate::theme::SEARCH_ARTIST_LABEL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(self.muted())
                                    .truncate()
                                    .child(card.sub.clone()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        match &known {
                            Some(credit) => this.open_credit(credit, window, cx),
                            None => this.search_for(&artist, window, cx),
                        }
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
                            .text_size(desktop::fs(crate::theme::SEARCH_CARD_TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.foreground())
                            .truncate()
                            .child(card.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_CARD))
                            .min_w_0()
                            .text_size(desktop::fs(crate::theme::SEARCH_CARD_SUB))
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
                            .text_size(desktop::fs(crate::theme::SEARCH_CARD_TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.foreground())
                            .truncate()
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .w(px(crate::theme::SEARCH_CARD))
                            .min_w_0()
                            .text_size(desktop::fs(crate::theme::SEARCH_CARD_SUB))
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

/// The chip over the results a card belongs under.
fn chip_of(kind: crate::source::Kind) -> &'static str {
    use crate::source::Kind;
    match kind {
        Kind::Artist => "Artists",
        Kind::Album | Kind::Single => "Albums",
        Kind::Playlist => "Playlists",
        Kind::Song | Kind::Video => "Songs",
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
