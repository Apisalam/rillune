//! The two skins that are not the main design. Each is its own window layout around
//! the same player: the same queue, the same pages, the same handlers, drawn the way
//! a different kind of player draws them.
//!
//! - Classic is a compact desktop player of the late nineties: a bevelled panel with an
//!   LCD clock and a spectrum, transport buttons, an equaliser strip and a playlist
//!   editor, with the media library beside it.
//! - Columns is a catalogue player, rebuilt in `columns.rs`.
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
}
