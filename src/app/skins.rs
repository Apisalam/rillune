//! The two skins that are not the main design. Each is its own window layout around
//! the same player: the same queue, the same pages, the same handlers, drawn the way
//! a different kind of player draws them.
//!
//! - Classic is a compact desktop player of the late nineties: a bevelled panel with an
//!   LCD clock and a spectrum, transport buttons, an equaliser strip and a playlist
//!   editor, with the media library beside it.
//! - Columns is a catalogue player: a toolbar, an album list, a column view of the
//!   songs with a properties panel, and a status bar.
//!
//! The pictures, names and layouts are Rillune's own; nothing is taken from any other
//! player.

use super::*;

/// Which of the seven segments are lit for each digit, as bits a–g.
const SEGMENTS: [u8; 10] = [
    0b0111111, 0b0000110, 0b1011011, 0b1001111, 0b1100110, 0b1101101, 0b1111101, 0b0000111,
    0b1111111, 0b1101111,
];

impl PlayerApp {
    /// A raised bevel: a light edge top and left, a dark edge bottom and right.
    fn bevel(&self, d: Div) -> Div {
        // GPUI paints one colour on all four borders, so the dark lower-right edge
        // is a hard shadow one pixel down and to the right.
        d.border_1()
            .border_color(rgb(crate::theme::AMP.bright))
            .shadow(vec![BoxShadow {
                color: Hsla::from(rgb(crate::theme::AMP.border)),
                offset: point(px(1.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
            }])
            .bg(rgb(crate::theme::AMP.panel))
    }
    /// A sunken bevel, the way a display or a list sits in the panel.
    fn inset(&self, d: Div) -> Div {
        d.border_1()
            .border_color(rgb(crate::theme::AMP.border))
            .shadow(vec![BoxShadow {
                color: Hsla::from(rgb(crate::theme::AMP.bright)),
                offset: point(px(1.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
            }])
            .bg(rgb(crate::theme::AMP.lowest))
    }

    /// One digit of the clock, drawn as seven lit or dim bars.
    fn segment_digit(&self, digit: u8, w: f32, h: f32, lit: Hsla) -> AnyElement {
        let mask = SEGMENTS.get(digit as usize).copied().unwrap_or(0);
        let dim = lit.opacity(0.08);
        let t = (w * 0.18).max(2.);
        let on = |bit: u8| if mask & (1 << bit) != 0 { lit } else { dim };
        let half = h / 2.;
        div()
            .relative()
            .w(px(w))
            .h(px(h))
            .flex_shrink_0()
            // a: top
            .child(div().absolute().left(px(t)).top_0().w(px(w - 2. * t)).h(px(t)).bg(on(0)))
            // b: top right
            .child(div().absolute().right_0().top(px(t * 0.6)).w(px(t)).h(px(half - t * 0.9)).bg(on(1)))
            // c: bottom right
            .child(div().absolute().right_0().top(px(half + t * 0.3)).w(px(t)).h(px(half - t * 0.9)).bg(on(2)))
            // d: bottom
            .child(div().absolute().left(px(t)).bottom_0().w(px(w - 2. * t)).h(px(t)).bg(on(3)))
            // e: bottom left
            .child(div().absolute().left_0().top(px(half + t * 0.3)).w(px(t)).h(px(half - t * 0.9)).bg(on(4)))
            // f: top left
            .child(div().absolute().left_0().top(px(t * 0.6)).w(px(t)).h(px(half - t * 0.9)).bg(on(5)))
            // g: middle
            .child(div().absolute().left(px(t)).top(px(half - t / 2.)).w(px(w - 2. * t)).h(px(t)).bg(on(6)))
            .into_any_element()
    }

    /// The clock as minutes and seconds in seven-segment digits.
    fn segment_clock(&self, seconds: f32, remaining: bool) -> AnyElement {
        let total = seconds.max(0.).floor() as u32;
        let minutes = (total / 60).min(99);
        let secs = total % 60;
        let lit: Hsla = rgb(crate::theme::AMP.accent).into();
        let (w, h) = (16., 30.);
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .w(px(10.))
                    .h(px(3.))
                    .bg(if remaining { lit } else { lit.opacity(0.08) }),
            )
            .child(self.segment_digit((minutes / 10) as u8, w, h, lit))
            .child(self.segment_digit((minutes % 10) as u8, w, h, lit))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().size(px(3.)).bg(lit))
                    .child(div().size(px(3.)).bg(lit)),
            )
            .child(self.segment_digit((secs / 10) as u8, w, h, lit))
            .child(self.segment_digit((secs % 10) as u8, w, h, lit))
            .into_any_element()
    }

    /// The spectrum: bars that run green to yellow to red with the level, read from
    /// the same analyser the other visualisers use.
    fn amp_spectrum(&self, bars: usize, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let _ = bars;
        // Drawn by the bar layer, which redraws only the spectrum. A click turns it
        // off, the way the classic players did; off, nothing is measured or drawn.
        let on = self.settings.amp_analyzer;
        div()
            .id("amp-analyzer")
            .w(px(19. * 5.))
            .h(px(height))
            .cursor_pointer()
            .when(on, |d| {
                d.child(self.viz_slot(vizlayer::VizStyle::Segments, rgb(crate::theme::AMP.accent).into()))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings.amp_analyzer = !this.settings.amp_analyzer;
                this.save();
                this.wake_viz(cx);
                cx.notify();
            }))
            .into_any_element()
    }
    #[allow(dead_code)]
    fn amp_spectrum_inline(&self, bars: usize, height: f32) -> AnyElement {
        let strip = crate::theme::viz_karaoke_height(self.viewport_height).max(1.);
        let source = &self.viz;
        let mut row = div().flex().items_end().gap(px(1.)).h(px(height));
        for i in 0..bars {
            let at = i * source.len() / bars;
            let level = if self.state.playing {
                // The analyser's heights are drawn for a taller strip; this one is
                // short, so the reading is lifted to fill it.
                (source[at] / strip * 1.8).clamp(0., 1.)
            } else {
                0.
            };
            let cells = (level * 12.).round() as usize;
            let mut bar = div().flex().flex_col_reverse().gap(px(1.)).w(px(4.)).h_full();
            for cell in 0..12 {
                let colour = if cell >= 10 {
                    0xff3b30
                } else if cell >= 7 {
                    0xffd60a
                } else {
                    0x00d82a
                };
                bar = bar.child(
                    div()
                        .w_full()
                        .flex_1()
                        .bg(rgb(colour))
                        .opacity(if cell < cells { 1. } else { 0.06 }),
                );
            }
            row = row.child(bar);
        }
        row.into_any_element()
    }

    /// A small bevelled button with a glyph.
    fn amp_button(
        &self,
        id: &'static str,
        glyph: &'static str,
        active: bool,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.bevel(div())
            .id(id)
            .w(px(34.))
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|b| b.bg(rgb(crate::theme::AMP.raised)))
            .active(|b| b.bg(rgb(crate::theme::AMP.dim)))
            .child(
                icon(glyph)
                    .size(px(14.))
                    .text_color(if active {
                        rgb(crate::theme::AMP.accent).into()
                    } else {
                        Hsla::from(rgb(crate::theme::AMP.foreground))
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
            .into_any_element()
    }

    /// A text toggle in the panel (EQ, PL, LIB): lit green when on.
    fn amp_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        flip: impl Fn(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.bevel(div())
            .id(id)
            .px(px(6.))
            .h(px(16.))
            .flex()
            .items_center()
            .text_size(px(9.))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .text_color(if on {
                rgb(crate::theme::AMP.accent).into()
            } else {
                Hsla::from(rgb(crate::theme::AMP.muted))
            })
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                flip(this);
                this.catch_up(cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// The title strip: the name, a handle to drag the window, and its three buttons.
    fn amp_titlebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let small = |id: &'static str, glyph: IconName| {
            div()
                .id(id)
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(rgb(crate::theme::AMP.bright))
                .bg(rgb(crate::theme::AMP.raised))
                .cursor_pointer()
                .child(Icon::new(glyph).size(px(9.)).text_color(rgb(crate::theme::AMP.foreground)))
        };
        div()
            .h(px(20.))
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .bg(rgb(crate::theme::AMP.dim))
            .child(
                div()
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(crate::theme::AMP.muted))
                    .child("RILLUNE"),
            )
            .child(
                div()
                    .flex_1()
                    .h(px(6.))
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgb(crate::theme::AMP.raised))
                    // Windows moves a window by its caption, which this marks; Linux needs the
                    // explicit request.
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            )
            .child(small("amp-min", IconName::WindowMinimize).on_click(cx.listener(
                |this, _, window, _| {
                    this.minimise_requests += 1;
                    window.minimize_window();
                },
            )))
            .child(small("amp-max", IconName::WindowMaximize).on_click(|_, w, _| w.zoom_window()))
            .child(small("amp-close", IconName::Close).on_click(cx.listener(|this, _, window, cx| {
                // The same way out as the main skin: to the tray when that is set.
                if this.close_requested(window, cx) {
                    cx.quit();
                }
            })))
            .into_any_element()
    }

    /// The main panel: display, title, sliders and transport.
    fn amp_main(&self, cx: &mut Context<Self>) -> AnyElement {
        let lit: Hsla = rgb(crate::theme::AMP.accent).into();
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let remaining = self.amp_remaining;
        let shown = if remaining {
            (self.state.duration - self.state.position).max(0.)
        } else {
            self.state.position
        };
        let state_glyph = if self.state.loading {
            "\u{25CC}"
        } else if self.state.playing {
            "\u{25B6}"
        } else if self.state.position > 0. {
            "\u{275A}\u{275A}"
        } else {
            "\u{25A0}"
        };
        let display = self
            .inset(div())
            .id("amp-display")
            .w(px(220.))
            .h(px(92.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(8.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.amp_remaining = !this.amp_remaining;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().w(px(18.)).text_size(px(12.)).text_color(lit).child(state_glyph))
                    .child(self.segment_clock(shown, remaining)),
            )
            .child(self.amp_spectrum(19, 26., cx));
        // The title runs across its window when it is longer than the window: the
        // offset comes from the clock, so it moves only while frames are drawn anyway.
        let title = if track.title.is_empty() {
            "Rillune".to_string()
        } else if track.artist.is_empty() {
            track.title.clone()
        } else {
            format!("{} - {}", track.artist, track.title)
        };
        let label = format!("{title}  ***  ");
        let marquee_text: String = if self.state.playing && self.motion() && title.chars().count() > 38 {
            let chars: Vec<char> = label.chars().collect();
            let step = (self.state.position * 4.) as usize % chars.len().max(1);
            chars.iter().cycle().skip(step).take(60).collect()
        } else {
            title.clone()
        };
        let codec_line = {
            let kbps = if track.bitrate >= 10_000 { track.bitrate / 1000 } else { track.bitrate };
            (
                if kbps > 0 { kbps.to_string() } else { "---".into() },
                if track.sample_rate > 0 {
                    format!("{}", (track.sample_rate as f32 / 1000.).round() as u32)
                } else {
                    "--".into()
                },
            )
        };
        let small_box = |text: String, unit: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .child(
                    self.inset(div())
                        .px(px(4.))
                        .h(px(14.))
                        .flex()
                        .items_center()
                        .text_size(px(10.))
                        .font_family("Consolas")
                        .text_color(lit)
                        .child(text),
                )
                .child(div().text_size(px(9.)).text_color(rgb(crate::theme::AMP.muted)).child(unit))
        };
        let right = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                self.inset(div())
                    .h(px(22.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .font_family("Consolas")
                    .text_color(lit)
                    .child(marquee_text),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(small_box(codec_line.0, "kbps"))
                    .child(small_box(codec_line.1, "kHz"))
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if self.state.playing { lit } else { lit.opacity(0.15) })
                            .child("STEREO"),
                    )
                    .child(div().flex_1())
                    .child(self.amp_toggle("amp-eq", "EQ", self.amp_eq, |t| t.amp_eq = !t.amp_eq, cx))
                    .child(self.amp_toggle("amp-pl", "PL", self.amp_pl, |t| t.amp_pl = !t.amp_pl, cx))
                    .child(self.amp_toggle("amp-lib", "LIB", self.amp_lib, |t| t.amp_lib = !t.amp_lib, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(crate::theme::volume_glyph(self.settings.volume)).size(px(12.)).text_color(rgb(crate::theme::AMP.muted)))
                    .child(div().w(px(140.)).child(self.progress(1, 14., 10., cx))),
            );
        let seek = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().child(self.progress(0, 14., 12., cx)));
        let queue = self.state.queue.clone();
        let transport = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(self.amp_button("amp-prev", "previous", false, |t, cx| t.command(Command::Previous, cx), cx))
            .child(self.amp_button("amp-play", "play", self.state.playing, |t, cx| t.command(Command::Play, cx), cx))
            .child(self.amp_button("amp-pause", "pause", false, |t, cx| t.command(Command::Pause, cx), cx))
            .child(self.amp_button("amp-stop", "close", false, |t, cx| t.command(Command::Stop, cx), cx))
            .child(self.amp_button("amp-next", "next", false, |t, cx| t.command(Command::Next, cx), cx))
            .child(div().w(px(8.)))
            .child(self.amp_button("amp-open", "import", false, |t, cx| t.pick_files(cx), cx))
            .child(div().flex_1())
            .child(self.amp_button("amp-shuffle", "shuffle", queue.shuffle, |t, cx| t.key_shuffle(cx), cx))
            .child(self.amp_button("amp-repeat", "repeat", queue.repeat > 0, |t, cx| t.key_repeat(cx), cx))
            .child(self.amp_button(
                "amp-settings",
                "settings",
                false,
                |t, cx| {
                    t.toggle_settings();
                    cx.notify();
                },
                cx,
            ));
        self.bevel(div())
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .child(div().flex().gap(px(8.)).child(display).child(right))
            .child(seek)
            .child(transport)
            .into_any_element()
    }

    /// The equaliser strip: the ten bands the engine applies, as vertical sliders.
    fn amp_equalizer(&self) -> AnyElement {
        let mut bands = div().flex().flex_1().gap(px(4.)).h(px(96.));
        for (i, label) in ["31", "62", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"]
            .into_iter()
            .enumerate()
        {
            bands = bands.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(2.))
                    .child(Slider::new(&self.effects[i + 6]).vertical().flex_1())
                    .child(
                        div()
                            .text_size(px(9.))
                            .text_color(rgb(crate::theme::AMP.muted))
                            .child(label),
                    ),
            );
        }
        self.bevel(div())
            .flex()
            .gap(px(10.))
            .p(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .text_size(px(9.))
                    .text_color(rgb(crate::theme::AMP.muted))
                    .child("+12 dB")
                    .child("0 dB")
                    .child("-12 dB"),
            )
            .child(bands)
            .into_any_element()
    }

    /// The playlist editor: the queue, numbered, green on black, with its total.
    fn amp_playlist(&self, cx: &mut Context<Self>) -> AnyElement {
        let lit: Hsla = rgb(crate::theme::AMP.accent).into();
        let tracks = self.state.queue.tracks.clone();
        let current = self.state.queue.current;
        let selected = self.amp_selected;
        let count = tracks.len();
        let total: f64 = tracks.iter().map(|t| t.duration.max(0.)).sum();
        let list = uniform_list(
            "amp-playlist",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let t = &this.state.queue.tracks[i];
                        let playing = this.state.queue.current == Some(i);
                        let chosen = this.amp_selected == Some(i);
                        let name = if t.artist.is_empty() {
                            t.title.clone()
                        } else {
                            format!("{} - {}", t.artist, t.title)
                        };
                        div()
                            .id(("amp-row", i))
                            .w_full()
                            .h(px(18.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .font_family("Consolas")
                            .when(chosen, |r| r.bg(rgb(crate::theme::AMP.secondary_container)))
                            .text_color(if playing {
                                Hsla::from(rgb(0xffffff))
                            } else {
                                rgb(crate::theme::AMP.accent).into()
                            })
                            .child(div().w(px(34.)).flex_shrink_0().child(format!("{}.", i + 1)))
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(div().flex_shrink_0().child(if t.duration > 0. {
                                clock(t.duration)
                            } else {
                                String::new()
                            }))
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.amp_selected = Some(i);
                                if event.click_count() >= 2 {
                                    this.command(Command::Select(i), cx);
                                }
                                cx.notify();
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.amp_scroll.clone())
        .flex_1()
        .min_h_0();
        let _ = (current, selected);
        let footer_button = |id: &'static str, label: &'static str| {
            self.bevel(div())
                .id(id)
                .px(px(8.))
                .h(px(18.))
                .flex()
                .items_center()
                .text_size(px(9.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(crate::theme::AMP.foreground))
                .cursor_pointer()
                .hover(|b| b.bg(rgb(crate::theme::AMP.raised)))
                .child(label)
        };
        self.bevel(div())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p(px(6.))
            .gap(px(6.))
            .child(
                self.inset(div())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .when(count == 0, |l| {
                        l.items_center().justify_center().child(
                            div()
                                .text_size(px(12.))
                                .text_color(lit.opacity(0.6))
                                .child("The playlist is empty. Add files or play something from the library."),
                        )
                    })
                    .when(count > 0, |l| l.child(list)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(footer_button("amp-add", "ADD").on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))))
                    .child(footer_button("amp-rem", "REM").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(i) = this.amp_selected.take()
                            && i < this.state.queue.tracks.len()
                        {
                            let queue = Arc::make_mut(&mut this.state.queue);
                            queue.tracks.remove(i);
                            queue.current = match queue.current {
                                Some(c) if c == i => None,
                                Some(c) if c > i => Some(c - 1),
                                other => other,
                            };
                            this.queue_change(cx);
                        }
                        cx.notify();
                    })))
                    .child(footer_button("amp-clr", "CLR").on_click(cx.listener(|this, _, _, cx| {
                        this.command(Command::Stop, cx);
                        let queue = Arc::make_mut(&mut this.state.queue);
                        queue.tracks.clear();
                        queue.current = None;
                        this.amp_selected = None;
                        this.queue_change(cx);
                        cx.notify();
                    })))
                    .child(footer_button("amp-save", "SAVE").on_click(cx.listener(|this, _, window, cx| {
                        this.open_playlist_modal(None, window, cx)
                    })))
                    .child(div().flex_1())
                    .child(
                        self.inset(div())
                            .px(px(6.))
                            .h(px(16.))
                            .flex()
                            .items_center()
                            .text_size(px(10.))
                            .font_family("Consolas")
                            .text_color(lit)
                            .child(format!(
                                "{} / {}  ({} songs)",
                                clock(self.state.position as f64),
                                clock(total),
                                count
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The media library pane: the app's pages under a row of plain tabs.
    fn amp_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = |id: &'static str, label: &'static str, page: Page, this: &Self| {
            let on = this.page == page;
            this.bevel(div())
                .id(id)
                .px(px(8.))
                .h(px(20.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .font_weight(if on { FontWeight::BOLD } else { FontWeight::NORMAL })
                .text_color(if on {
                    rgb(crate::theme::AMP.accent).into()
                } else {
                    Hsla::from(rgb(crate::theme::AMP.foreground))
                })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(page.clone(), cx)))
        };
        self.bevel(div())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p(px(6.))
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(3.))
                    .child(tab("amp-home", "Home", Page::Home, self))
                    .child(tab("amp-library", "Library", Page::Library, self))
                    .child(tab("amp-liked", "Liked", Page::Liked, self))
                    .child(tab("amp-history", "History", Page::History, self))
                    .child(tab("amp-artists", "Artists", Page::Artists, self))
                    .child(tab("amp-albums", "Albums", Page::Albums, self))
                    .child(div().flex_1())
                    .child(div().w(px(220.)).child(Input::new(&self.search).small())),
            )
            .child(
                self.inset(div())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p(px(8.))
                    .bg(rgb(crate::theme::AMP.low))
                    .child(self.main_content(cx)),
            )
            .into_any_element()
    }

    pub(super) fn amp_shell(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut lower = div().flex().flex_1().min_h_0().gap(px(4.));
        if self.amp_pl {
            lower = lower.child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .when(self.amp_lib, |d| d.w(px(380.)).flex_shrink_0())
                    .when(!self.amp_lib, |d| d.flex_1())
                    .child(self.amp_playlist(cx)),
            );
        }
        if self.amp_lib {
            lower = lower.child(self.amp_library(cx));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .bg(rgb(crate::theme::AMP.background))
            .child(self.amp_titlebar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(4.))
                    .p(px(4.))
                    .child(self.amp_main(cx))
                    .when(self.amp_eq, |d| d.child(self.amp_equalizer()))
                    .child(lower),
            )
            .into_any_element()
    }

    // ---------------------------------------------------------------- Columns

    /// The toolbar: transport, a long seek bar, the volume, and the playback order.
    fn columns_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let tool = |id: &'static str, glyph: &'static str, active: bool| {
            div()
                .id(id)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .cursor_pointer()
                .hover(|b| b.bg(rgb(crate::theme::COLUMNS.raised)))
                .child(icon(glyph).size(px(15.)).text_color(if active {
                    Hsla::from(rgb(crate::theme::COLUMNS.accent))
                } else {
                    Hsla::from(rgb(crate::theme::COLUMNS.foreground))
                }))
        };
        let order = if self.state.queue.shuffle {
            "Shuffle"
        } else {
            match self.state.queue.repeat {
                1 => "Repeat (playlist)",
                2 => "Repeat (track)",
                _ => "Default",
            }
        };
        div()
            .h(px(36.))
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .border_b_1()
            .border_color(rgb(crate::theme::COLUMNS.border))
            .bg(rgb(crate::theme::COLUMNS.background))
            .child(tool("col-stop", "close", false).on_click(cx.listener(|t, _, _, cx| t.command(Command::Stop, cx))))
            .child(tool("col-play", "play", self.state.playing).on_click(cx.listener(|t, _, _, cx| t.command(Command::Play, cx))))
            .child(tool("col-pause", "pause", false).on_click(cx.listener(|t, _, _, cx| t.command(Command::Pause, cx))))
            .child(tool("col-prev", "previous", false).on_click(cx.listener(|t, _, _, cx| t.command(Command::Previous, cx))))
            .child(tool("col-next", "next", false).on_click(cx.listener(|t, _, _, cx| t.command(Command::Next, cx))))
            .child(tool("col-shuffle", "shuffle", self.state.queue.shuffle).on_click(cx.listener(|t, _, _, cx| t.key_shuffle(cx))))
            .child(tool("col-repeat", "repeat", self.state.queue.repeat > 0).on_click(cx.listener(|t, _, _, cx| t.key_repeat(cx))))
            .child(div().w(px(10.)))
            .child(div().flex_1().min_w(px(160.)).max_w(px(520.)).child(self.progress(0, 18., 12., cx)))
            .child(div().w(px(10.)))
            .child(icon(crate::theme::volume_glyph(self.settings.volume)).size(px(14.)).text_color(rgb(crate::theme::COLUMNS.muted)))
            .child(div().w(px(110.)).child(self.progress(1, 18., 10., cx)))
            .child(
                div()
                    .ml(px(10.))
                    .px(px(8.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .border_1()
                    .border_color(rgb(crate::theme::COLUMNS.border))
                    .bg(rgb(crate::theme::COLUMNS.lowest))
                    .text_size(px(12.))
                    .child(order),
            )
            // The empty stretch of the toolbar is the handle that moves the window.
            .child(
                div()
                    .id("col-drag")
                    .flex_1()
                    .min_w(px(24.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            )
            .child(div().w(px(200.)).child(Input::new(&self.search).small()))
            .child(tool("col-settings", "settings", false).on_click(cx.listener(|t, _, _, cx| {
                t.toggle_settings();
                cx.notify();
            })))
            .child(tool("col-min", "minimize", false).on_click(cx.listener(|t, _, window, _| {
                t.minimise_requests += 1;
                window.minimize_window();
            })))
            .child(tool("col-max", "maximize", false).on_click(|_, w, _| w.zoom_window()))
            .child(tool("col-close", "close", false).on_click(cx.listener(|t, _, window, cx| {
                if t.close_requested(window, cx) {
                    cx.quit();
                }
            })))
            .into_any_element()
    }

    /// The album list: the library's views, the playlists, and the artists with a filter.
    fn columns_tree(&self, cx: &mut Context<Self>) -> AnyElement {
        let entry = |id: SharedString, label: String, page: Page, depth: f32, this: &Self| {
            let on = this.page == page;
            div()
                .id(ElementId::Name(id))
                .h(px(22.))
                .pl(px(8. + depth * 14.))
                .pr(px(6.))
                .flex()
                .items_center()
                .text_size(px(12.5))
                .when(on, |e| {
                    e.bg(rgb(crate::theme::COLUMNS.highest))
                        .text_color(rgb(crate::theme::COLUMNS.on_secondary_container))
                })
                .when(!on, |e| e.hover(|e| e.bg(rgb(crate::theme::COLUMNS.raised))))
                .cursor_pointer()
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(page.clone(), cx)))
        };
        let heading = |text: &'static str| {
            div()
                .h(px(22.))
                .px(px(8.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(crate::theme::COLUMNS.muted))
                .child(text)
        };
        let mut tree = div()
            .id("columns-tree")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py(px(4.))
            .child(heading("LIBRARY"))
            .child(entry("t-home".into(), "Home".into(), Page::Home, 0., self))
            .child(entry("t-all".into(), "All music".into(), Page::Library, 0., self))
            .child(entry("t-liked".into(), "Liked".into(), Page::Liked, 0., self))
            .child(entry("t-history".into(), "Recently played".into(), Page::History, 0., self))
            .child(entry("t-queue".into(), "Playback queue".into(), Page::Queue, 0., self))
            .child(entry("t-artists".into(), "Artists".into(), Page::Artists, 0., self))
            .child(entry("t-albums".into(), "Albums".into(), Page::Albums, 0., self))
            .child(heading("PLAYLISTS"));
        for (id, name) in &self.playlists {
            tree = tree.child(entry(
                format!("t-pl-{id}").into(),
                name.clone(),
                Page::Playlist(*id),
                1.,
                self,
            ));
        }
        div()
            .w(px(220.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(crate::theme::COLUMNS.border))
            .bg(rgb(crate::theme::COLUMNS.lowest))
            .child(tree)
            .child(
                div()
                    .p(px(6.))
                    .flex()
                    .gap(px(4.))
                    .border_t_1()
                    .border_color(rgb(crate::theme::COLUMNS.border))
                    .child(Button::new("col-add").small().ghost().label("Add files").on_click(cx.listener(|t, _, _, cx| t.pick_files(cx))))
                    .child(Button::new("col-folder").small().ghost().label("Add folder").on_click(cx.listener(|t, _, _, cx| t.pick_folder(cx)))),
            )
            .into_any_element()
    }

    /// One header cell of the column view; pressing it sorts by that column.
    fn columns_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let cell = |id: &'static str, label: &'static str, width: Option<f32>, sort: Option<&'static str>, this: &Self| {
            let sorted = sort.is_some_and(|s| this.sort == s);
            div()
                .id(id)
                .h_full()
                .px(px(6.))
                .flex()
                .items_center()
                .border_r_1()
                .border_color(rgb(crate::theme::COLUMNS.border))
                .when_some(width, |c, w| c.w(px(w)).flex_shrink_0())
                .when(width.is_none(), |c| c.flex_1().min_w_0())
                .text_size(px(12.))
                .font_weight(if sorted { FontWeight::BOLD } else { FontWeight::NORMAL })
                .when(sort.is_some(), |c| c.cursor_pointer().hover(|c| c.bg(rgb(crate::theme::COLUMNS.raised))))
                .child(div().truncate().child(if sorted { format!("{label} \u{25BE}") } else { label.to_string() }))
                .when_some(sort, |c, order| {
                    c.on_click(cx.listener(move |this, _, _, cx| {
                        this.sort = order.into();
                        this.settings.sort = order.into();
                        this.save();
                        this.refresh();
                        cx.notify();
                    }))
                })
        };
        div()
            .h(px(24.))
            .flex()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(crate::theme::COLUMNS.border))
            .bg(rgb(crate::theme::COLUMNS.background))
            .child(cell("ch-n", "#", Some(44.), None, self))
            .child(cell("ch-title", "Title", None, Some("Title"), self))
            .child(cell("ch-artist", "Artist", Some(170.), Some("Artist"), self))
            .child(cell("ch-album", "Album", Some(170.), Some("Album"), self))
            .child(cell("ch-len", "Length", Some(64.), None, self))
            .child(cell("ch-codec", "Codec", Some(64.), None, self))
            .child(cell("ch-rate", "Bitrate", Some(70.), None, self))
            .child(cell("ch-src", "Source", Some(96.), None, self))
            .into_any_element()
    }

    /// The column view of the songs on the page on show.
    fn columns_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.rows.len();
        let list = uniform_list(
            "columns-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let t = &this.rows[i];
                        let playing = this.state.queue.current().is_some_and(|c| c.id == t.id);
                        let chosen = this.amp_selected == Some(i);
                        let kbps = if t.bitrate >= 10_000 { t.bitrate / 1000 } else { t.bitrate };
                        let fixed = |w: f32, text: String| {
                            div().w(px(w)).flex_shrink_0().px(px(6.)).truncate().child(text)
                        };
                        div()
                            .id(("col-row", i))
                            .w_full()
                            .h(px(22.))
                            .flex()
                            .items_center()
                            .text_size(px(12.5))
                            .border_b_1()
                            .border_color(rgb(0xf0f0f0))
                            .when(i % 2 == 1, |r| r.bg(rgb(0xfafafa)))
                            .when(chosen, |r| r.bg(rgb(crate::theme::COLUMNS.highest)))
                            .when(!chosen, |r| r.hover(|r| r.bg(rgb(crate::theme::COLUMNS.raised))))
                            .when(playing, |r| r.font_weight(FontWeight::BOLD).text_color(rgb(crate::theme::COLUMNS.accent)))
                            .child(fixed(44., if playing { "\u{25B6}".into() } else { (i + 1 + this.offset).to_string() }))
                            .child(div().flex_1().min_w_0().px(px(6.)).truncate().child(t.title.clone()))
                            .child(fixed(170., t.artist.clone()))
                            .child(fixed(170., t.album.clone()))
                            .child(fixed(64., if t.duration > 0. { clock(t.duration) } else { String::new() }))
                            .child(fixed(64., t.codec.clone()))
                            .child(fixed(70., if kbps > 0 { format!("{kbps} kbps") } else { String::new() }))
                            .child(fixed(96., t.source.clone()))
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.amp_selected = Some(i);
                                if event.click_count() >= 2 {
                                    this.play(i, cx);
                                }
                                cx.notify();
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.scroll_rows.clone())
        .flex_1()
        .min_h_0();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(crate::theme::COLUMNS.lowest))
            .child(self.columns_header(cx))
            .when(count == 0, |d| {
                d.child(
                    div()
                        .p(px(16.))
                        .text_color(rgb(crate::theme::COLUMNS.muted))
                        .child(if self.searching || self.home_loading {
                            "Loading\u{2026}"
                        } else {
                            "Nothing to list here. Add files, or search from the box at the top."
                        }),
                )
            })
            .when(count > 0, |d| d.child(list))
            .into_any_element()
    }

    /// The properties panel: the cover and everything known about the song.
    fn columns_properties(&self) -> AnyElement {
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let kbps = if track.bitrate >= 10_000 { track.bitrate / 1000 } else { track.bitrate };
        let row = |name: &'static str, value: String| {
            div()
                .flex()
                .gap(px(8.))
                .py(px(2.))
                .text_size(px(12.))
                .child(div().w(px(84.)).flex_shrink_0().text_color(rgb(crate::theme::COLUMNS.muted)).child(name))
                .child(div().flex_1().min_w_0().truncate().child(if value.is_empty() { "\u{2014}".into() } else { value }))
        };
        div()
            .w(px(260.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(10.))
            .border_l_1()
            .border_color(rgb(crate::theme::COLUMNS.border))
            .bg(rgb(crate::theme::COLUMNS.background))
            .child(self.cover_at(&track, 240., 2., rgb(crate::theme::COLUMNS.dim).into(), 40.))
            .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(rgb(crate::theme::COLUMNS.muted)).child("PROPERTIES"))
            .child(row("Title", track.title.clone()))
            .child(row("Artist", track.artist.clone()))
            .child(row("Album", track.album.clone()))
            .child(row("Length", if track.duration > 0. { clock(track.duration) } else { String::new() }))
            .child(row("Codec", track.codec.clone()))
            .child(row("Bitrate", if kbps > 0 { format!("{kbps} kbps") } else { String::new() }))
            .child(row("Sample rate", if track.sample_rate > 0 { format!("{} Hz", track.sample_rate) } else { String::new() }))
            .child(row("Bit depth", if track.bit_depth > 0 { format!("{}-bit", track.bit_depth) } else { String::new() }))
            .child(row("Quality", track.quality.replace('_', " ").to_lowercase()))
            .child(row("ISRC", track.isrc.clone()))
            .child(row("Source", track.source.clone()))
            .child(row("Location", track.location.clone()))
            .into_any_element()
    }

    /// The status bar: what is playing, in numbers.
    fn columns_status(&self) -> AnyElement {
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let kbps = if track.bitrate >= 10_000 { track.bitrate / 1000 } else { track.bitrate };
        let mut parts: Vec<String> = Vec::new();
        if !track.codec.is_empty() {
            parts.push(track.codec.clone());
        }
        if kbps > 0 {
            parts.push(format!("{kbps} kbps"));
        }
        if track.sample_rate > 0 {
            parts.push(format!("{} Hz", track.sample_rate));
        }
        if track.bit_depth > 0 {
            parts.push(format!("{}-bit", track.bit_depth));
        }
        let state = if self.state.loading {
            "Loading".to_string()
        } else if track.title.is_empty() {
            "Stopped".to_string()
        } else {
            format!(
                "{} / {}",
                clock(self.state.position as f64),
                clock(self.state.duration as f64)
            )
        };
        parts.push(state);
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_t_1()
            .border_color(rgb(crate::theme::COLUMNS.border))
            .bg(rgb(crate::theme::COLUMNS.background))
            .text_size(px(11.5))
            .text_color(rgb(crate::theme::COLUMNS.muted))
            .child(div().flex_1().min_w_0().truncate().child(parts.join("  |  ")))
            .child(format!("{} items", self.total.max(self.rows.len())))
            .into_any_element()
    }

    pub(super) fn columns_shell(&self, cx: &mut Context<Self>) -> AnyElement {
        // Pages that are not lists of songs (Home, a service page, the artist index)
        // still draw as themselves inside the centre pane.
        let listing = !matches!(
            self.page,
            Page::Home | Page::Artists | Page::Albums | Page::Remote(_) | Page::Search
        );
        let centre = if listing {
            self.columns_list(cx)
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .p(px(10.))
                .bg(rgb(crate::theme::COLUMNS.lowest))
                .child(self.main_content(cx))
                .into_any_element()
        };
        let mut middle = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.columns_tree(cx))
            .child(centre);
        if self.viewport_width >= 1100. {
            middle = middle.child(self.columns_properties());
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .bg(rgb(crate::theme::COLUMNS.background))
            .text_color(rgb(crate::theme::COLUMNS.foreground))
            .child(self.columns_toolbar(cx))
            .child(middle)
            .child(self.columns_status())
            .into_any_element()
    }
}
