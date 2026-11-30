//! Synced lyrics drawn the way Beautiful Lyrics draws them: big bold lines that fade
//! with their distance from the one being sung, a colour sweep through each word as
//! it is sung, a column that glides to keep the sung line in view, and three
//! breathing dots through an instrumental gap.
//!
//! The sweep moves thirty times a second, which would cost a quarter of a core if
//! the whole window drew each time. So, like the bars, the lyrics live in a layer of
//! their own beside the cached player: a frame of the sweep redraws only these lines.
//! The player says where the lyrics go and what they are by filling in a
//! [`LyricsFeed`] while it draws; the layer follows the clock from there.

use super::*;
use crate::lyrics::Lyrics;
use std::{cell::RefCell, ops::Range, rc::Rc, time::Instant};

/// Everything the layer needs, written by the player while it draws.
#[derive(Clone)]
pub struct LyricsFeed {
    /// The player drew a slot for the layer this frame, and nothing covers it.
    pub active: bool,
    pub bounds: Bounds<Pixels>,
    /// Fullscreen lyrics rather than the panel.
    pub large: bool,
    pub lyrics: Rc<Lyrics>,
    /// Which lyrics `lyrics` holds, so a new song starts at the top.
    pub key: String,
    pub translation: Option<Rc<Vec<String>>>,
    /// The engine's position when it last reported, and when that was.
    pub position: f64,
    pub at: Instant,
    pub playing: bool,
    /// How fast the song moves against the wall clock (speed and pitch).
    pub rate: f64,
    pub offset: f64,
    pub ink: Hsla,
    pub accent: Hsla,
    pub size: f32,
    pub weight: FontWeight,
    pub align: TextAlign,
    pub gap: f32,
    /// The family the lines are set in.
    pub font: SharedString,
    /// Off: words light whole and the column jumps, for Reduced motion.
    pub motion: bool,
    /// Where the column is scrolled to, written by the layer, so a frame drawn by the
    /// player while the layer is covered stands where the layer left it.
    pub scroll: f32,
}

impl Default for LyricsFeed {
    fn default() -> Self {
        Self {
            active: false,
            bounds: Bounds::default(),
            large: false,
            lyrics: Rc::new(Lyrics::default()),
            key: String::new(),
            translation: None,
            position: 0.,
            at: Instant::now(),
            playing: false,
            rate: 1.,
            offset: 0.,
            ink: gpui::white(),
            accent: gpui::white(),
            size: 20.,
            weight: FontWeight::BOLD,
            align: TextAlign::Left,
            gap: 14.,
            font: crate::fonts::FAMILY.into(),
            motion: true,
            scroll: 0.,
        }
    }
}

impl LyricsFeed {
    /// Where the song is now, between the engine's reports.
    pub fn now(&self) -> f64 {
        let moved = if self.playing { self.at.elapsed().as_secs_f64() * self.rate } else { 0. };
        self.position + moved + self.offset
    }
}

pub type SharedFeed = Rc<RefCell<LyricsFeed>>;

/// How far a line is held back by its distance from the sung line.
fn distance_opacity(distance: usize, past: bool) -> f32 {
    match distance {
        0 => 1.,
        1 => 0.62,
        2 => 0.52,
        _ if past => 0.4,
        _ => 0.46,
    }
}

/// Where each timed word sits in its line, in order, or nothing if the words do not
/// read back out of the line as written.
pub fn word_ranges(line: &str, words: &[(f64, String)]) -> Option<Vec<Range<usize>>> {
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

/// The colours of a sung line at `now`: words already sung in full ink, words to
/// come dimmed, and the word being sung swept letter by letter from one to the other
/// as its time runs, with the letter at the edge part way between. `ends` is when
/// the line's last word finishes.
pub fn sweep(
    line: &str,
    words: &[(f64, String)],
    ends: f64,
    now: f64,
    motion: bool,
) -> Option<Vec<(Range<usize>, f32)>> {
    const DIM: f32 = 0.32;
    let ranges = word_ranges(line, words)?;
    let mut out = Vec::new();
    for (i, range) in ranges.into_iter().enumerate() {
        let start = words[i].0;
        let end = words.get(i + 1).map_or(ends, |w| w.0).max(start + 0.05);
        if now >= end {
            out.push((range, 1.));
        } else if now < start {
            out.push((range, DIM));
        } else if !motion {
            out.push((range, 1.));
        } else {
            // The sweep runs through the word's letters as its time passes.
            let progress = ((now - start) / (end - start)).clamp(0., 1.) as f32;
            let letters: Vec<(usize, char)> = line[range.clone()].char_indices().collect();
            let lit = progress * letters.len() as f32;
            for (k, (offset, c)) in letters.iter().enumerate() {
                let from = range.start + offset;
                let level = (lit - k as f32).clamp(0., 1.);
                out.push((from..from + c.len_utf8(), DIM + (1. - DIM) * level));
            }
        }
    }
    Some(out)
}

/// When a line's singing is over: its last word plus a beat, or, without word
/// times, a few seconds, never past the next line.
fn line_end(lyrics: &Lyrics, index: usize) -> f64 {
    let start = lyrics.lines[index].0;
    let next = lyrics.lines.get(index + 1).map_or(f64::MAX, |l| l.0);
    let sung = lyrics
        .words
        .get(index)
        .and_then(|w| w.last())
        .map_or(start + 4., |(at, _)| at + 0.9);
    sung.min(next)
}

/// How far through an instrumental gap the song is, when it is in one long enough to
/// mark: before the first line, or between a line's end and the next line.
fn interlude(lyrics: &Lyrics, active: Option<usize>, now: f64) -> Option<f32> {
    const LONG: f64 = 4.;
    let (from, to) = match active {
        None => (0., lyrics.lines.first()?.0),
        Some(i) => (line_end(lyrics, i), lyrics.lines.get(i + 1)?.0),
    };
    (to - from >= LONG && now >= from && now < to - 0.3).then(|| ((now - from) / (to - from)) as f32)
}

/// Three dots that fill one after another through a gap, breathing as they wait.
fn dots(progress: f32, ink: Hsla, size: f32, motion: bool, align: TextAlign) -> AnyElement {
    let breath = if motion {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0., |d| (d.as_millis() % 100_000) as f32 / 1000.);
        (t * 2.4).sin() * 0.5 + 0.5
    } else {
        1.
    };
    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .when(align == TextAlign::Center, |r| r.justify_center())
        .when(align == TextAlign::Right, |r| r.justify_end())
        .gap(px(size * 0.35))
        .py(px(size * 0.35));
    for k in 0..3 {
        let fill = (progress * 3. - k as f32).clamp(0., 1.);
        let alpha = 0.22 + 0.78 * fill * (0.75 + 0.25 * breath);
        row = row.child(div().size(px(size * 0.42)).rounded_full().bg(ink.opacity(alpha)));
    }
    row.into_any_element()
}

/// The column of lines. Shared by the layer, which animates it, and by the player,
/// which draws it still while something covers the layer. `seek` sends the song to a
/// line; `tops` (the layer's) learns where each line landed.
pub fn column(
    feed: &LyricsFeed,
    seek: Rc<dyn Fn(f32, &mut App)>,
    tops: Option<Rc<RefCell<Vec<f32>>>>,
) -> AnyElement {
    let lyrics = &feed.lyrics;
    let now = feed.now();
    let active = lyrics.active(now);
    let gap = interlude(lyrics, active, now);
    let line_height = feed.size * 1.3;
    let mut col = div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(-feed.scroll))
        .flex()
        .flex_col()
        .gap(px(feed.gap))
        .pt(px(f32::from(feed.bounds.size.height) * if feed.large { 0.38 } else { 0.28 }))
        .pb(px(f32::from(feed.bounds.size.height) * 0.6))
        .px(px(if feed.large { 24. } else { 10. }));
    if active.is_none()
        && let Some(progress) = gap
    {
        col = col.child(dots(progress, feed.ink, feed.size, feed.motion, feed.align));
    }
    for (index, (at, line)) in lyrics.lines.iter().enumerate() {
        let sung = active == Some(index);
        let distance = active.map_or(index + 1, |a| a.abs_diff(index));
        let past = active.is_some_and(|a| index < a);
        let rtl = crate::lyrics::is_rtl(line);
        let text: StyledText = if sung {
            let ends = line_end(lyrics, index);
            match lyrics
                .words
                .get(index)
                .filter(|w| !w.is_empty())
                .and_then(|w| sweep(line.trim(), w, ends, now, feed.motion))
            {
                Some(levels) => {
                    // GPUI blends a highlight colour over the line's own colour, so a
                    // see-through colour would vanish into the line; the colour stays
                    // solid and `fade_out` sets how far each letter is lit.
                    let highlights = levels.into_iter().map(|(range, level)| {
                        (
                            range,
                            HighlightStyle {
                                color: Some(feed.ink),
                                fade_out: Some(1. - level),
                                ..Default::default()
                            },
                        )
                    });
                    StyledText::new(line.trim().to_owned()).with_highlights(highlights)
                }
                // The text goes straight into the line's box, so a wrapped line is
                // aligned across the whole width rather than inside a box that shrank
                // to its longest row.
                None => StyledText::new(line.trim().to_owned()),
            }
        } else {
            // Some services lead a line with a space, which pushes it off centre.
            StyledText::new(line.trim().to_owned())
        };
        // Where the song has to go for this line to be the one lit, which is not the
        // line's own time when the listener has shifted the lyrics.
        let offset = feed.offset;
        let at = (*at - offset).max(0.) as f32;
        // A word that has a time of its own takes the song to it.
        let text = match lyrics
            .words
            .get(index)
            .filter(|w| !w.is_empty())
            .and_then(|w| Some((word_ranges(line.trim(), w)?, w)))
        {
            Some((ranges, words)) => {
                let starts: Vec<f32> = words.iter().map(|(t, _)| (*t - offset).max(0.) as f32).collect();
                let seek = seek.clone();
                gpui::InteractiveText::new(("lyric-words", index), text)
                    .on_click(ranges, move |word, _, cx| {
                        cx.stop_propagation();
                        seek(starts[word], cx)
                    })
                    .into_any_element()
            }
            None => text.into_any_element(),
        };
        let seek = seek.clone();
        let mut row = div()
            .id(("lyric-line", index))
            .relative()
            .w_full()
            .text_size(px(feed.size))
            .line_height(px(line_height))
            .font_family(feed.font.clone())
            .font_weight(feed.weight)
            .text_align(if rtl { TextAlign::Right } else { feed.align })
            .text_color(feed.ink.opacity(distance_opacity(distance, past)))
            .cursor_pointer()
            // GPUI's hover style replaces the text style rather than merging it, so
            // the alignment is given again or a hovered line jumps to the left.
            .hover({
                let align = if rtl { TextAlign::Right } else { feed.align };
                let ink = feed.ink;
                move |s| s.text_color(ink.opacity(0.9)).text_align(align)
            })
            .on_click(move |_, _, cx| seek(at, cx))
            .child(text);
        if let Some(t) = feed
            .translation
            .as_ref()
            .and_then(|t| t.get(index))
            .filter(|t| !t.is_empty() && t.trim() != line.trim())
        {
            row = row.child(
                div()
                    .text_size(px(feed.size * 0.62))
                    .line_height(px(feed.size * 0.85))
                    .font_weight(FontWeight::MEDIUM)
                    .opacity(0.8)
                    .child(t.clone()),
            );
        }
        if let Some(tops) = tops.clone() {
            row = row.child(
                canvas(
                    move |bounds, _, _| {
                        let mut tops = tops.borrow_mut();
                        if tops.len() <= index {
                            tops.resize(index + 1, 0.);
                        }
                        tops[index] = f32::from(bounds.origin.y);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        }
        col = col.child(row);
        if sung && let Some(progress) = gap {
            col = col.child(dots(progress, feed.ink, feed.size, feed.motion, feed.align));
        }
    }
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .child(col)
        .into_any_element()
}

pub struct LyricsLayer {
    feed: SharedFeed,
    app: WeakEntity<PlayerApp>,
    /// Where each line's top landed in the last frame, in window pixels.
    tops: Rc<RefCell<Vec<f32>>>,
    key: String,
    /// A wheel moved the column: it stays where it was put until the listener comes
    /// back to the sung line, by the button or by choosing a line.
    away: bool,
    task: Option<Task<()>>,
}

impl LyricsLayer {
    pub fn new(feed: SharedFeed, app: WeakEntity<PlayerApp>) -> Self {
        Self {
            feed,
            app,
            tops: Rc::new(RefCell::new(Vec::new())),
            key: String::new(),
            away: false,
            task: None,
        }
    }

    /// Follow the song at thirty frames a second until it stops and the column rests.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut wait = 33;
            loop {
                cx.background_executor().timer(Duration::from_millis(wait)).await;
                let next = this
                    .update(cx, |layer, cx| {
                        let next = layer.step();
                        cx.notify();
                        if next.is_none() {
                            layer.task = None;
                        }
                        next
                    })
                    .ok()
                    .flatten();
                match next {
                    Some(ms) => wait = ms,
                    None => break,
                }
            }
        }));
    }

    /// One frame: glide the column toward the sung line. Returns how long to wait
    /// for the next frame, or nothing to stop. Thirty frames a second while a word is
    /// being swept or the column glides; between words it waits for the next one,
    /// and the dots of a gap breathe at fifteen.
    fn step(&mut self) -> Option<u64> {
        let mut feed = self.feed.borrow_mut();
        if !feed.active {
            return None;
        }
        if feed.key != self.key {
            self.key = feed.key.clone();
            self.tops.borrow_mut().clear();
            feed.scroll = 0.;
            self.away = false;
        }
        let target = self.target(&feed);
        let mut settled = true;
        if !self.away && let Some(target) = target {
            let gap = target - feed.scroll;
            if !feed.motion || gap.abs() < 0.5 {
                feed.scroll = target;
            } else {
                feed.scroll += gap * 0.16;
                settled = false;
            }
        }
        if !settled {
            return Some(33);
        }
        if !feed.playing {
            return None;
        }
        let now = feed.now();
        let lyrics = &feed.lyrics;
        let active = lyrics.active(now);
        if interlude(lyrics, active, now).is_some() {
            return Some(66);
        }
        let next_line = lyrics
            .lines
            .get(active.map_or(0, |a| a + 1))
            .map_or(f64::MAX, |l| l.0);
        let mut next = next_line;
        if let Some(i) = active
            && let Some(words) = lyrics.words.get(i).filter(|w| !w.is_empty())
        {
            let ends = line_end(lyrics, i);
            for (k, (start, _)) in words.iter().enumerate() {
                let end = words.get(k + 1).map_or(ends, |w| w.0);
                if *start <= now && now < end && feed.motion {
                    return Some(33);
                }
                if *start > now {
                    next = next.min(*start);
                    break;
                }
            }
        }
        let wait = ((next - now) / feed.rate.max(0.1) * 1000.).clamp(33., 500.);
        Some(wait as u64)
    }

    /// Where the column should stand: the sung line at a little above a third of the
    /// way down, or the top before the first line.
    fn target(&self, feed: &LyricsFeed) -> Option<f32> {
        let active = feed.lyrics.active(feed.now()).unwrap_or(0);
        let tops = self.tops.borrow();
        let first = *tops.first()?;
        let line = *tops.get(active)?;
        Some((line - first).max(0.))
    }
}

impl Render for LyricsLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let feed = self.feed.borrow().clone();
        if !feed.active || feed.bounds.size.width <= px(1.) {
            return div().into_any_element();
        }
        let app = self.app.clone();
        let layer = cx.entity().downgrade();
        let seek: Rc<dyn Fn(f32, &mut App)> = Rc::new(move |at, cx| {
            let _ = app.update(cx, |player, cx| player.command(Command::Seek(at), cx));
            let _ = layer.update(cx, |layer, cx| {
                layer.away = false;
                layer.start(cx);
            });
        });
        let b = feed.bounds;
        div()
            .id("lyrics-layer")
            .absolute()
            .left(b.origin.x)
            .top(b.origin.y)
            .w(b.size.width)
            .h(b.size.height)
            .on_scroll_wheel(cx.listener(|layer, event: &ScrollWheelEvent, window, cx| {
                let delta = f32::from(event.delta.pixel_delta(window.line_height()).y);
                let mut feed = layer.feed.borrow_mut();
                let most = layer
                    .tops
                    .borrow()
                    .last()
                    .zip(layer.tops.borrow().first())
                    .map_or(0., |(l, f)| (l - f).max(0.));
                feed.scroll = (feed.scroll - delta).clamp(0., most);
                layer.away = true;
                drop(feed);
                layer.start(cx);
                cx.notify();
            }))
            .child(column(&feed, seek, Some(self.tops.clone())))
            .when(self.away, |layer| {
                layer.child(
                    div().absolute().bottom(px(14.)).left_0().right_0().flex().justify_center().child(
                        div()
                            .id("lyrics-return")
                            .occlude()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(16.))
                            .py(px(8.))
                            .rounded_full()
                            .bg(feed.accent)
                            .text_color(if feed.accent.l > 0.6 { gpui::black() } else { gpui::white() })
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow_lg()
                            .child(icon("lyrics").size(px(16.)))
                            .child("Back to the current line")
                            .on_click(cx.listener(|layer, _, _, cx| {
                                layer.away = false;
                                layer.start(cx);
                                cx.notify();
                            })),
                    ),
                )
            })
            .into_any_element()
    }
}

impl PlayerApp {
    /// A place in the page for the lyrics layer: it records where the lyrics go and
    /// hands the layer what to draw. While a dialog, Settings or the suggestions list
    /// covers it, the window draws the same column itself, standing still.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lyrics_slot(
        &self,
        large: bool,
        ink: Hsla,
        size: f32,
        weight: FontWeight,
        align: TextAlign,
        gap: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!(
            "{}:{}:{}",
            self.lyric_track,
            self.lyrics.lines.len(),
            self.lyrics.words.iter().map(Vec::len).sum::<usize>()
        );
        let lyrics = {
            let mut snap = self.lyrics_snapshot.borrow_mut();
            if snap.0 != key {
                *snap = (key.clone(), Rc::new(self.lyrics.clone()));
            }
            snap.1.clone()
        };
        let covered = self.settings_open || !matches!(self.modal, Modal::None) || self.suggestions;
        {
            let mut f = self.lyrics_feed.borrow_mut();
            f.active = !covered;
            f.large = large;
            f.lyrics = lyrics;
            f.key = key;
            f.translation = self
                .translation
                .as_ref()
                .filter(|_| self.translation_shown)
                .map(|t| Rc::new(t.lines.clone()));
            f.position = f64::from(self.state.position);
            f.at = self.state_at;
            f.playing = self.state.playing;
            f.rate = f64::from(self.play_rate());
            f.offset = self.settings.offset_for(&self.song_id());
            f.ink = ink;
            f.accent = self.accent();
            f.size = size;
            f.weight = weight;
            f.align = align;
            f.gap = gap;
            f.font = self.desktop.lyrics_family();
            f.motion = self.motion();
        }
        let feed = self.lyrics_feed.clone();
        let layer = self.lyrics_layer.clone();
        let mut slot = div().flex_1().min_h_0().w_full().h_full().relative().child(
            canvas(
                move |bounds, window, _| {
                    let moved = {
                        let mut f = feed.borrow_mut();
                        let moved = f.bounds != bounds;
                        f.bounds = bounds;
                        moved
                    };
                    // The layer drew before the slot knew where it was; once the place
                    // is known or changes, it draws again.
                    if moved && let Some(layer) = layer.clone() {
                        window.on_next_frame(move |_, cx| {
                            layer.update(cx, |layer, cx| {
                                layer.start(cx);
                                cx.notify();
                            })
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        );
        if covered {
            let app = cx.entity().downgrade();
            let seek: Rc<dyn Fn(f32, &mut App)> = Rc::new(move |at, cx| {
                let _ = app.update(cx, |player, cx| player.command(Command::Seek(at), cx));
            });
            slot = slot.child(column(&self.lyrics_feed.borrow(), seek, None));
        }
        slot.into_any_element()
    }

    /// How fast the song moves against the wall clock, as the engine plays it.
    pub(super) fn play_rate(&self) -> f32 {
        self.settings.speed.clamp(0.4, 2.5)
    }

    /// The engine reported: the lyrics clock starts from the new position, and the
    /// layer follows the music while it plays.
    pub(super) fn feed_clock(&mut self, cx: &mut Context<Self>) {
        let active = {
            let mut f = self.lyrics_feed.borrow_mut();
            f.position = f64::from(self.state.position);
            f.at = self.state_at;
            f.playing = self.state.playing;
            f.rate = f64::from(self.play_rate());
            f.active
        };
        if active && let Some(layer) = &self.lyrics_layer {
            layer.update(cx, |l, cx| {
                l.start(cx);
                cx.notify();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{sweep, word_ranges};

    #[test]
    fn a_word_is_swept_letter_by_letter_as_it_is_sung() {
        let line = "hold on tight";
        let words = vec![(10., "hold".to_string()), (11., "on".to_string()), (12., "tight".to_string())];
        assert_eq!(word_ranges(line, &words), Some(vec![0..4, 5..7, 8..13]));
        // Half way through "hold": two letters lit, the rest dim; later words dim.
        let levels = sweep(line, &words, 13., 10.5, true).unwrap();
        let first: Vec<f32> = levels.iter().take(4).map(|(_, l)| *l).collect();
        assert_eq!(first[0], 1.);
        assert_eq!(first[1], 1.);
        assert!(first[3] < 0.5, "the end of the word waits");
        assert!(levels.last().unwrap().1 < 0.5, "a word to come is dim");
        // After the line, everything is lit.
        assert!(sweep(line, &words, 13., 14., true).unwrap().iter().all(|(_, l)| *l == 1.));
        // Without motion, the word lights whole as it starts.
        let still = sweep(line, &words, 13., 10.1, false).unwrap();
        assert_eq!(still[0].1, 1.);
    }

    #[test]
    fn words_that_do_not_read_back_out_of_the_line_are_refused() {
        let words = vec![(1., "elsewhere".to_string())];
        assert_eq!(word_ranges("hold on", &words), None);
    }
}

#[cfg(test)]
mod estimated_tests {
    use super::sweep;
    use crate::lyrics::Lyrics;

    #[test]
    fn an_estimated_line_sweeps_too() {
        let mut l = Lyrics {
            lines: vec![
                (62.99, " Here come Johnny singin' \"I got a woman\"".into()),
                (66.2, " Down in the tunnels, trying to make it pay".into()),
            ],
            synchronized: true,
            ..Lyrics::default()
        };
        l.estimate_words(236.);
        let words = &l.words[0];
        assert!(!words.is_empty());
        let levels = sweep(l.lines[0].1.trim(), words, 66.2, 63.5, true).expect("words read back");
        assert!(levels.iter().any(|(_, v)| *v < 0.5), "{levels:?} / {words:?}");
    }
}
