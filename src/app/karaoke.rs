use super::*;

impl PlayerApp {
    /// Riff's fullscreen karaoke (`#tv-karaoke`): a surface of its own black over
    /// the whole window, the record on one side and the words on the other, the
    /// line being sung at full colour while the rest of the song is held back at
    /// 45%. Riff stacks the two columns at its 700 pixel query and shrinks the
    /// cover to 140 pixels; and because GPUI can neither blur nor scale, its
    /// `smooth` motion is carried here by opacity alone, with the lines standing
    /// in the layout instead of being positioned absolutely and translated.
    pub(super) fn karaoke(&self, cx: &mut Context<Self>) -> AnyElement {
        let width = self.viewport_width;
        let stacked = crate::theme::karaoke_stacked(width);
        let track = self.state.queue.current().cloned().unwrap_or_default();
        let position = self.state.position as f64 + self.settings.offset_for(&self.song_id());
        let active = self.lyrics.active(position);
        let cover = crate::theme::karaoke_cover(width);
        let radius = if stacked {
            crate::theme::KARAOKE_STACK_COVER_RADIUS
        } else {
            crate::theme::KARAOKE_COVER_RADIUS
        };
        // Light mode has a light surface with dark words; the dark one keeps its own black.
        let (base, ink): (Hsla, Hsla) = if self.light() {
            (self.background(), self.foreground())
        } else {
            (rgb(crate::theme::KARAOKE_BASE).into(), rgb(crate::theme::KARAOKE_FOREGROUND).into())
        };
        // Riff keeps five knobs on this surface, and they are its own numbers:
        // the words scaled by --tvk-scale, weighted by --tvk-weight, spaced by
        // --tvk-gap, aligned by data-tvk-align, and held back by whatever the
        // chosen animation leaves of the rest of the song.
        let words_size = crate::theme::karaoke_line_at(width, self.settings.karaoke_size);
        let words_weight = FontWeight(self.settings.karaoke_weight);
        let words_align = match self.settings.karaoke_align.as_str() {
            "Left" => TextAlign::Left,
            "Right" => TextAlign::Right,
            _ => TextAlign::Center,
        };
        let justify = match self.settings.karaoke_align.as_str() {
            "Left" => "start",
            "Right" => "end",
            _ => "center",
        };
        let dim = crate::theme::karaoke_dim(&self.settings.karaoke_anim);

        // `.tv-side`: the cover, then the record, then the controls, 24 pixels
        // apart (10 in Riff's stacked rule, which it pairs with a smaller cover).
        let side = div()
            .flex()
            .flex_col()
            .items_center()
            .flex_none()
            .gap(px(if stacked {
                10.
            } else {
                crate::theme::KARAOKE_SIDE_GAP
            }))
            .child(
                div()
                    .w(px(cover))
                    .h(px(cover))
                    .flex_none()
                    .rounded(px(radius))
                    .overflow_hidden()
                    .child(self.cover_at(&track, cover, radius, base, cover * 0.34)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(crate::theme::KARAOKE_META_GAP))
                    .w(px(cover))
                    .max_w_full()
                    .child(
                        div()
                            .w_full()
                            .text_align(TextAlign::Center)
                            .text_size(px(crate::theme::karaoke_title(width)))
                            .line_height(px(crate::theme::karaoke_title(width) * 1.25))
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(track.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_align(TextAlign::Center)
                            .text_size(px(crate::theme::karaoke_artist(width)))
                            .line_height(px(crate::theme::karaoke_artist(width) * 1.3))
                            .text_color(ink.opacity(crate::theme::KARAOKE_SECONDARY))
                            .truncate()
                            .child(track.artist.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(crate::theme::KARAOKE_CONTROLS_GAP))
                    .mt(px(8.))
                    .child(
                        glyph_button("karaoke-shuffle", "Shuffle", "shuffle", ink)
                            .on_click(cx.listener(|this, _, _, cx| this.key_shuffle(cx))),
                    )
                    .child(
                        glyph_button("karaoke-previous", "Previous", "previous", ink).on_click(
                            cx.listener(|this, _, _, cx| this.command(Command::Previous, cx)),
                        ),
                    )
                    .child(
                        glyph_button(
                            "karaoke-play",
                            if self.state.playing { "Pause" } else { "Play" },
                            if self.state.playing { "pause" } else { "play" },
                            ink,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.command(Command::Toggle, cx))),
                    )
                    .child(
                        glyph_button("karaoke-next", "Next", "next", ink).on_click(
                            cx.listener(|this, _, _, cx| this.command(Command::Next, cx)),
                        ),
                    )
                    .child(
                        glyph_button("karaoke-repeat", "Repeat", "repeat", ink)
                            .on_click(cx.listener(|this, _, _, cx| this.key_repeat(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .w(px(crate::theme::karaoke_progress(width)))
                    .h(px(crate::theme::KARAOKE_PROGRESS_HEIGHT))
                    .mt(px(6.))
                    .text_size(px(crate::theme::META))
                    .text_color(ink.opacity(crate::theme::KARAOKE_SECONDARY))
                    .child(clock(self.state.position as f64))
                    .child(self.progress(0, 4., 0., cx))
                    .child(clock(self.state.duration as f64)),
            )
            // The volume, under the song, the same speaker and slider as the play bar.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .w(px(crate::theme::karaoke_progress(width) * 0.6))
                    .text_color(ink.opacity(crate::theme::KARAOKE_SECONDARY))
                    .child(
                        div()
                            .id("karaoke-mute")
                            .cursor_pointer()
                            .child(icon(crate::theme::volume_glyph(self.settings.volume)).size(px(18.)))
                            .on_click(cx.listener(|this, _, _, cx| this.key_mute(cx))),
                    )
                    .child(div().flex_1().child(self.progress(1, 24., crate::theme::VOLUME_THUMB, cx))),
            );

        // `.tv-karaoke-content`: the words, centred, at most 900 pixels across.
        let words = if self.lyrics.lines.is_empty() {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .text_size(px(crate::theme::karaoke_line(width)))
                .text_color(ink.opacity(crate::theme::KARAOKE_SECONDARY))
                .child(if self.lyric_loading {
                    "Finding the words…"
                } else if self.lyrics.instrumental {
                    "This song is instrumental."
                } else {
                    "No words for this song."
                })
        } else if self.lyrics.synchronized {
            // Timed lyrics flow in the lyrics layer, at the size, weight, alignment and
            // spacing the karaoke settings choose.
            div().flex_1().min_w_0().h_full().flex().flex_col().child(self.lyrics_slot(
                true,
                ink,
                words_size,
                words_weight,
                words_align,
                self.settings.karaoke_gap,
                cx,
            ))
        } else {
            // Riff stacks every line and moves the column; without a transform
            // the same effect is a window of lines around the one being sung.
            let centre = active.unwrap_or(0);
            let first = centre.saturating_sub(3);
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .when(justify == "start", |column| column.items_start())
                .when(justify == "end", |column| column.items_end())
                .when(justify == "center", |column| column.items_center())
                .justify_center()
                .gap(px(self.settings.karaoke_gap))
                .overflow_hidden()
                .children(
                    self.lyrics
                        .lines
                        .iter()
                        .enumerate()
                        .skip(first)
                        .take(7)
                        .map(|(index, (at, line))| {
                            let at = *at as f32;
                            let sung = active == Some(index);
                            div()
                                .id(("karaoke-line", index))
                                // A line keeps the height of its words. Allowed to shrink,
                                // a wrapped line was squeezed into the space of one and
                                // ran into its neighbours; the column clips at its edges
                                // instead, with the line being sung kept in the middle.
                                .flex_shrink_0()
                                .w_full()
                                .max_w(px(crate::theme::KARAOKE_LINE_MAX_WIDTH))
                                .mx_auto()
                                .text_align(words_align)
                                .text_size(px(words_size))
                                .line_height(px(words_size * 1.5))
                                .font_weight(words_weight)
                                .text_color(ink.opacity(if sung { 1. } else { dim }))
                                .cursor_pointer()
                                .hover(move |state| state.text_color(ink).text_align(words_align))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.command(Command::Seek(at), cx)
                                }))
                                .child(word_line(
                                    &self.lyrics.words.get(index).cloned(),
                                    line,
                                    position,
                                    sung,
                                    ink,
                                    self.accent(),
                                    words_size,
                                ))
                        }),
                )
        };

        div()
            .id("karaoke")
            .absolute()
            .inset_0()
            .bg(base)
            .text_color(ink)
            .occlude()
            // Riff's bars stand behind everything else in the surface, along the
            // bottom edge, and never take a click.
            .when(
                crate::theme::karaoke_bars_shown(
                    self.settings.karaoke_visualizer,
                    !self.lyrics.lines.is_empty(),
                    self.settings.karaoke_visualizer_lyrics,
                ),
                |surface| surface.child(self.viz_strip(width, if self.light() { self.accent() } else { ink })),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(crate::theme::karaoke_gap(width)))
                    .when(stacked, |row| {
                        row.flex_col()
                            .pt(px(crate::theme::KARAOKE_STACK_PADDING_TOP))
                            .px(px(crate::theme::KARAOKE_STACK_PADDING_X))
                            .pb(px(16.))
                    })
                    .when(!stacked, |row| {
                        row.flex_row()
                            .py(px(crate::theme::KARAOKE_PADDING_Y))
                            .px(px(crate::theme::karaoke_padding_x(width)))
                    })
                    .child(side)
                    .child(words),
            )
            // Riff's own close: a 44 pixel pill 28 pixels in from the corner,
            // filled white at 15% and edged at 20%.
            .child(
                div()
                    .id("karaoke-close")
                    .absolute()
                    .top(px(crate::theme::KARAOKE_CLOSE_INSET))
                    .right(px(crate::theme::KARAOKE_CLOSE_INSET))
                    .w(px(crate::theme::KARAOKE_CLOSE))
                    .h(px(crate::theme::KARAOKE_CLOSE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(ink.opacity(crate::theme::KARAOKE_CLOSE_FILL))
                    .hover(|state| state.bg(ink.opacity(crate::theme::KARAOKE_CLOSE_HOVER)))
                    .border_1()
                    .border_color(ink.opacity(crate::theme::KARAOKE_CLOSE_EDGE))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.leave_karaoke(window);
                        cx.notify();
                    }))
                    .child(icon("close").size(px(20.)).text_color(ink)),
            )
            // Riff hangs its corner buttons 52 pixels apart, so the customise
            // pill sits one step left of the close.
            .child(
                div()
                    .id("karaoke-customise")
                    .absolute()
                    .top(px(crate::theme::KARAOKE_CLOSE_INSET))
                    .right(px(
                        crate::theme::KARAOKE_CLOSE_INSET + crate::theme::KARAOKE_ACTION_GAP
                    ))
                    .w(px(crate::theme::KARAOKE_CLOSE))
                    .h(px(crate::theme::KARAOKE_CLOSE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if self.karaoke_customise {
                        ink.opacity(crate::theme::KARAOKE_CLOSE_FILL * 2.)
                    } else {
                        ink.opacity(crate::theme::KARAOKE_CLOSE_FILL)
                    })
                    .hover(|state| state.bg(ink.opacity(crate::theme::KARAOKE_CLOSE_HOVER)))
                    .border_1()
                    .border_color(ink.opacity(crate::theme::KARAOKE_CLOSE_EDGE))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.karaoke_customise = !this.karaoke_customise;
                        cx.notify();
                    }))
                    .child(icon("settings").size(px(20.)).text_color(ink)),
            )
            .when(self.karaoke_customise, |surface| {
                surface.child(self.karaoke_panel(cx))
            })
            .into_any_element()
    }

    /// The panel Riff hangs inside its karaoke surface: 300 pixels wide, padded
    /// 16, rounded 24, centred 64 pixels below the top edge, its rows 14 apart
    /// and each row a label with its current value above the control.
    fn karaoke_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = self.foreground();
        let row = |label: &'static str, value: String, control: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(crate::theme::KARAOKE_ROW_GAP))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(crate::theme::KARAOKE_ROW_TEXT))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink.opacity(crate::theme::KARAOKE_SECONDARY))
                                .child(label),
                        )
                        .child(
                            div()
                                .text_size(px(crate::theme::KARAOKE_ROW_TEXT))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(value),
                        ),
                )
                .child(control)
        };
        div()
            .id("karaoke-panel")
            .absolute()
            .top(px(crate::theme::KARAOKE_PANEL_TOP))
            .left_0()
            .right_0()
            .mx_auto()
            .w(px(crate::theme::KARAOKE_PANEL_WIDTH))
            .flex()
            .flex_col()
            .gap(px(crate::theme::KARAOKE_ROWS_GAP))
            .p(px(crate::theme::KARAOKE_PANEL_PADDING))
            .rounded(px(crate::theme::KARAOKE_PANEL_RADIUS))
            .bg(self.panel())
            .text_color(ink)
            .occlude()
            .child(row(
                "Alignment",
                String::new(),
                self.karaoke_pills(
                    "karaoke-align",
                    &crate::theme::KARAOKE_ALIGNMENTS,
                    &self.settings.karaoke_align,
                    true,
                    cx,
                ),
            ))
            .child(row(
                "Size",
                format!("{}%", self.settings.karaoke_size as i32),
                self.progress(2, 12., 12., cx),
            ))
            .child(row(
                "Weight",
                format!("{}", self.settings.karaoke_weight as i32),
                self.progress(3, 12., 12., cx),
            ))
            .child(row(
                "Line spacing",
                format!("{}px", self.settings.karaoke_gap as i32),
                self.progress(4, 12., 12., cx),
            ))
            .child(row(
                "Animation",
                String::new(),
                self.karaoke_pills(
                    "karaoke-anim",
                    &crate::theme::KARAOKE_ANIMATIONS,
                    &self.settings.karaoke_anim,
                    false,
                    cx,
                ),
            ))
            // Riff keeps its three visualizer switches on the karaoke surface:
            // `riff_tvk_visualizer`, `riff_tvk_visualizer_lyrics` and
            // `riff_tvk_visualizer_opacity`.
            .child(row(
                "Bars",
                String::new(),
                self.karaoke_pills(
                    "karaoke-viz",
                    &crate::theme::KARAOKE_SWITCH,
                    if self.settings.karaoke_visualizer {
                        "On"
                    } else {
                        "Off"
                    },
                    false,
                    cx,
                ),
            ))
            .child(row(
                "Bars with words",
                String::new(),
                self.karaoke_pills(
                    "karaoke-viz-lyrics",
                    &crate::theme::KARAOKE_SWITCH,
                    if self.settings.karaoke_visualizer_lyrics {
                        "On"
                    } else {
                        "Off"
                    },
                    false,
                    cx,
                ),
            ))
            .child(row(
                "Bar opacity",
                format!("{}%", self.settings.karaoke_visualizer_opacity),
                self.progress(5, 12., 12., cx),
            ))
            .into_any_element()
    }
    /// `.tvk-pill-group`: a rounded tray padded 3 with 2 pixel gaps, each pill
    /// flexed to fill, at radius 8 with 6 by 4 padding, and the chosen one on
    /// `primary-container` at weight 600. Riff shows icons for alignment and
    /// words for the animation; the same rule drives both.
    fn karaoke_pills(
        &self,
        group: &'static str,
        options: &'static [&'static str],
        chosen: &str,
        icons: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.foreground();
        div()
            .id(group)
            .w_full()
            .flex()
            .gap(px(crate::theme::KARAOKE_PILL_GROUP_GAP))
            .p(px(crate::theme::KARAOKE_PILL_GROUP_PADDING))
            .rounded(px(crate::theme::KARAOKE_PILL_GROUP_RADIUS))
            .bg(self.raised())
            .children(options.iter().map(|name| {
                let name = name.to_string();
                let picked = name == chosen;
                let assigned = name.clone();
                let glyph = match name.as_str() {
                    "Left" => "align-left",
                    "Center" => "align-center",
                    "Right" => "align-right",
                    _ => "",
                };
                div()
                    .id(SharedString::from(format!("{group}-{name}")))
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(px(crate::theme::KARAOKE_PILL_PADDING_Y))
                    .px(px(crate::theme::KARAOKE_PILL_PADDING_X))
                    .rounded(px(crate::theme::KARAOKE_PILL_RADIUS))
                    .cursor_pointer()
                    .when(picked, |pill| {
                        pill.bg(self.accent_container())
                            .text_color(self.on_accent_container())
                    })
                    .when(!picked, |pill| {
                        // `.tvk-pill-btn` rests at 70% of the ink and goes to full
                        // colour under the pointer, with no background of its own.
                        pill.text_color(ink.opacity(crate::theme::KARAOKE_SECONDARY))
                    })
                    .when(!picked, |pill| pill.hover(|state| state.text_color(ink)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match group {
                            "karaoke-align" => this.settings.karaoke_align = assigned.clone(),
                            "karaoke-viz" => {
                                this.settings.karaoke_visualizer = assigned == "On";
                            }
                            "karaoke-viz-lyrics" => {
                                this.settings.karaoke_visualizer_lyrics = assigned == "On";
                            }
                            _ => this.settings.karaoke_anim = assigned.clone(),
                        }
                        this.save();
                        cx.notify();
                    }))
                    .child(if icons {
                        icon(glyph).size(px(18.)).into_any_element()
                    } else {
                        div()
                            .text_size(px(crate::theme::KARAOKE_PILL_TEXT))
                            .font_weight(if picked {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .child(name.clone())
                            .into_any_element()
                    })
            }))
            .into_any_element()
    }
}

/// One karaoke line. Riff sweeps a continuous gradient across the line being
/// sung; GPUI cannot fill text with a gradient, so the same reading is done word
/// by word from the word timings it already fetched — the words behind the singer
/// at full white, the word being sung in the accent at weight 600, the words
/// ahead held at 38%, and a parenthetical phrase kept small and quiet until it is
/// reached, which is how Riff treats `(.lyric-paren)` in both modes.
fn word_line(
    words: &Option<Vec<(f64, String)>>,
    line: &str,
    position: f64,
    sung: bool,
    ink: Hsla,
    accent: Hsla,
    size: f32,
) -> AnyElement {
    let Some(words) = words.as_deref().filter(|words| !words.is_empty()) else {
        return div().child(line.to_owned()).into_any_element();
    };
    // Past lines would otherwise mark their last word as the one being sung.
    let spoken = sung.then(|| words.iter().rposition(|(at, _)| *at <= position)).flatten();
    div()
        .flex()
        .flex_wrap()
        // Timed words of an Arabic or Hebrew line run right to left.
        .when(crate::lyrics::is_rtl(line), |row| row.flex_row_reverse())
        .justify_center()
        .gap(px(crate::theme::LYRIC_WORD_GAP))
        .children(words.iter().enumerate().map(|(index, (_, word))| {
            let paren = word.starts_with('(') || word.starts_with('[');
            // Only the line being sung lights word by word; the lines around it
            // stay dimmed as whole lines, so the eye finds the one to follow.
            // stay dimmed as whole lines (their words take the line's colour), so
            // the eye finds the one to follow. Every line keeps its words apart, so
            // a line does not reflow the moment it is reached.
            let colour = sung.then(|| {
                let colour = match word_at(index, spoken) {
                    Word::Singing => accent,
                    Word::Past => ink,
                    Word::Ahead => ink.opacity(crate::theme::KARAOKE_UNSUNG),
                };
                if paren {
                    colour.opacity(if word_at(index, spoken) != Word::Ahead {
                        crate::theme::KARAOKE_PAREN_SUNG
                    } else {
                        crate::theme::KARAOKE_PAREN_QUIET
                    })
                } else {
                    colour
                }
            });
            div()
                .text_size(px(if paren {
                    size * crate::theme::KARAOKE_PAREN_SCALE
                } else {
                    size
                }))
                .font_weight(if word_at(index, spoken) == Word::Singing {
                    FontWeight(crate::theme::KARAOKE_ACTIVE_WEIGHT)
                } else {
                    FontWeight::BOLD
                })
                .when_some(colour, |word, colour| word.text_color(colour))
                .child(word.clone())
        }))
        .into_any_element()
}

/// Which side of the singer a word stands on, the thing Riff marks with
/// `.past-word` and `.active-word`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    Past,
    Singing,
    Ahead,
}

fn word_at(index: usize, spoken: Option<usize>) -> Word {
    match spoken {
        None => Word::Ahead,
        Some(spoken) if index < spoken => Word::Past,
        Some(spoken) if index == spoken => Word::Singing,
        Some(_) => Word::Ahead,
    }
}

#[cfg(test)]
mod tests {
    use super::{Word, word_at};

    #[test]
    fn words_are_sorted_by_where_the_singer_has_reached() {
        for (index, expected) in [
            (0, Word::Past),
            (1, Word::Past),
            (2, Word::Singing),
            (3, Word::Ahead),
        ] {
            assert_eq!(word_at(index, Some(2)), expected, "word {index}");
        }
        // With no timings at all the line has no singer to be behind.
        assert_eq!(word_at(0, None), Word::Ahead);
        assert_eq!(word_at(0, Some(0)), Word::Singing);
    }
}
