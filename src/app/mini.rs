use super::*;

impl PlayerApp {
    /// Riff's mini player: the same window shrunk to a card that hides the rail,
    /// the library, the now playing panel and the header, and keeps only the
    /// artwork, the record, three controls and the scrubber. Everything in it is
    /// grown from `vmin` — a hundredth of the shorter window edge — the way
    /// `body.mini` does it, so the card reads at 380 x 160 and at any size the
    /// window manager settles on. Riff also drops the time labels, the shuffle
    /// and repeat buttons and the share and favourite marks in this mode; the
    /// scrubber keeps its waveform canvas in the parity list.
    pub(super) fn mini_player(&self, cx: &mut Context<Self>) -> AnyElement {
        let width = self.viewport_width;
        let height = self.viewport_height;
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let cover = crate::theme::vmin_band(crate::theme::MINI_COVER, width, height);
        let title_size = crate::theme::vmin_band(crate::theme::MINI_TITLE, width, height);
        let artist_size = crate::theme::vmin_band(crate::theme::MINI_ARTIST, width, height);
        let button_size = crate::theme::vmin_band(crate::theme::MINI_BUTTON, width, height);
        let play_size = crate::theme::vmin_band(crate::theme::MINI_PLAY, width, height);
        let surface = self.panel();

        div()
            .id("mini")
            .absolute()
            .inset_0()
            .bg(surface)
            .text_color(self.foreground())
            .occlude()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .py(px(crate::theme::vmin_band(
                        crate::theme::MINI_PADDING_Y,
                        width,
                        height,
                    )))
                    .px(px(crate::theme::vmin_band(
                        crate::theme::MINI_PADDING_X,
                        width,
                        height,
                    )))
                    .gap(px(crate::theme::MINI_CONTROLS_GAP))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w(px(cover))
                                    .h(px(cover))
                                    .m(px(crate::theme::MINI_COVER_MARGIN))
                                    .flex_none()
                                    .rounded(px(crate::theme::MINI_COVER_RADIUS))
                                    .overflow_hidden()
                                    .child(self.cover_at(
                                        &track,
                                        cover,
                                        crate::theme::MINI_COVER_RADIUS,
                                        self.lowest(),
                                        cover * 0.34,
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_size(px(title_size))
                                            .font_weight(FontWeight(
                                                crate::theme::MINI_TITLE_WEIGHT,
                                            ))
                                            .child(track.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_size(px(artist_size))
                                            .text_color(
                                                self.foreground()
                                                    .opacity(crate::theme::MINI_ARTIST_ALPHA),
                                            )
                                            .child(track.artist.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(crate::theme::MINI_CONTROLS_GAP))
                                    .child(
                                        div()
                                            .id("mini-previous")
                                            .size(px(button_size))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|state| {
                                                state.bg(self
                                                    .foreground()
                                                    .opacity(crate::theme::HOVER_STATE))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.command(Command::Previous, cx)
                                            }))
                                            .child(
                                                icon("previous")
                                                    .size(px(button_size * 0.55))
                                                    .text_color(self.foreground()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("mini-play")
                                            .size(px(play_size))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|state| {
                                                state.bg(self
                                                    .foreground()
                                                    .opacity(crate::theme::HOVER_STATE))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.command(Command::Toggle, cx)
                                            }))
                                            .child(
                                                icon(if self.state.playing {
                                                    "pause"
                                                } else {
                                                    "play"
                                                })
                                                .size(px(play_size * 0.55))
                                                .text_color(self.accent()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("mini-next")
                                            .size(px(button_size))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|state| {
                                                state.bg(self
                                                    .foreground()
                                                    .opacity(crate::theme::HOVER_STATE))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.command(Command::Next, cx)
                                            }))
                                            .child(
                                                icon("next")
                                                    .size(px(button_size * 0.55))
                                                    .text_color(self.foreground()),
                                            ),
                                    ),
                            ),
                    )
                    .when(self.mini_lyrics, |column| {
                        let active = self
                            .lyrics
                            .active(self.state.position as f64 + self.settings.offset_for(&self.song_id()));
                        let first = active.unwrap_or(0).saturating_sub(1);
                        column.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .overflow_hidden()
                                .text_size(px(crate::theme::MINI_LYRICS_TEXT))
                                .children(
                                    self.lyrics
                                        .lines
                                        .iter()
                                        .enumerate()
                                        .skip(first)
                                        .take(5)
                                        .map(|(index, (_, line))| {
                                            div()
                                                .truncate()
                                                .text_color(self.foreground().opacity(
                                                    if active == Some(index) {
                                                        1.
                                                    } else {
                                                        crate::theme::MINI_LYRICS_MUTED
                                                    },
                                                ))
                                                .child(line.clone())
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .h(px(crate::theme::MINI_SCRUBBER_HEIGHT))
                            .flex()
                            .flex_none()
                            .items_center()
                            .rounded(px(crate::theme::MINI_SCRUBBER_RADIUS))
                            .child(self.progress(0, crate::theme::MINI_SCRUBBER_HEIGHT, 0., cx)),
                    ),
            )
            .child(
                div()
                    .id("mini-lyrics")
                    .absolute()
                    .top(px(6.))
                    .right(px(crate::theme::MINI_COVER_MARGIN))
                    .size(px(button_size))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_color(if self.mini_lyrics {
                        self.accent()
                    } else {
                        self.foreground().opacity(crate::theme::MINI_ARTIST_ALPHA)
                    })
                    .hover(|state| state.bg(self.foreground().opacity(crate::theme::HOVER_STATE)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        // Riff lifts the window to 360 tall, and no smaller than
                        // 320 x 240, when the words are on.
                        this.mini_lyrics = !this.mini_lyrics;
                        let (width, height) = this.mini_size();
                        window.resize(size(px(width), px(height)));
                        this.status = (if this.mini_lyrics {
                            "Mini lyrics on."
                        } else {
                            "Mini lyrics off."
                        })
                        .into();
                        cx.notify();
                    }))
                    .child(icon("lyrics").size(px(button_size * 0.55)).text_color(
                        if self.mini_lyrics {
                            self.accent()
                        } else {
                            self.foreground().opacity(crate::theme::MINI_ARTIST_ALPHA)
                        },
                    )),
            )
            .into_any_element()
    }
}
