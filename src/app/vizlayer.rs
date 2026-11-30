//! The moving bars, drawn in a layer of their own.
//!
//! GPUI redraws a view and every view around it when it changes. The bars change
//! thirty times a second, and drawn inside the player they made the whole window —
//! every row, shelf and cover — lay itself out thirty times a second: a quarter of a
//! CPU core for a strip of rectangles. Here they live in a sibling layer beside the
//! player, which is cached, so a new reading redraws only the bars.
//!
//! The player says where the bars go and how they look by filling in a [`VizTarget`]
//! while it draws; this layer reads it, follows the analyser, and stops itself when
//! there is nothing to show.

use super::*;
use crate::spectrum::Levels;
use std::{cell::RefCell, rc::Rc, sync::Mutex};

/// How the bars are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum VizStyle {
    /// A short strip along the bottom of the now playing panel.
    #[default]
    Panel,
    /// The classic skin's green-to-red segmented spectrum.
    Segments,
}

/// Where the player wants bars this frame. `active` is cleared at the start of every
/// player frame and set again by whichever surface draws a strip.
#[derive(Clone, Copy, Debug, Default)]
pub struct VizTarget {
    pub active: bool,
    pub playing: bool,
    pub style: VizStyle,
    pub bounds: Bounds<Pixels>,
    pub ink: Option<Hsla>,
    pub sens: f32,
    pub smooth: f32,
    /// The little playing mark beside the song that plays, when one is on screen:
    /// four bars that move with the music, drawn here so they move without the
    /// window redrawing.
    pub mark: Option<Bounds<Pixels>>,
    pub mark_ink: Option<Hsla>,
    /// Where to draw a peak meter, beside the spectrum.
    pub meter: Option<Bounds<Pixels>>,
}

pub type SharedTarget = Rc<RefCell<VizTarget>>;

pub struct VizLayer {
    target: SharedTarget,
    levels: Arc<Mutex<Levels>>,
    bars: Vec<f32>,
    mark_bars: [f32; 4],
    windows: u64,
    task: Option<Task<()>>,
    quiet: u32,
    /// The meter's held peak, which falls slowly after the level drops.
    held: f32,
}

impl VizLayer {
    pub fn new(target: SharedTarget, levels: Arc<Mutex<Levels>>) -> Self {
        Self {
            target,
            levels,
            bars: vec![0.; 24],
            mark_bars: [0.; 4],
            windows: 0,
            task: None,
            quiet: 0,
            held: 0.,
        }
    }

    /// Starts following the analyser, if it is not already.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        self.quiet = 0;
        self.task = Some(cx.spawn(async move |this, cx| {
            loop {
                // The classic LCD spectrum steps at fifteen frames a second, which is
                // the look it imitates and well under half the redraws.
                let every = this
                    .update(cx, |layer, _| match layer.target.borrow().style {
                        VizStyle::Segments => 66,
                        VizStyle::Panel => 40,
                    })
                    .unwrap_or(40);
                cx.background_executor()
                    .timer(Duration::from_millis(every))
                    .await;
                let keep = this
                    .update(cx, |layer, cx| {
                        let keep = layer.step();
                        cx.notify();
                        if !keep {
                            layer.task = None;
                        }
                        keep
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    /// One reading. Returns whether the loop should go on.
    fn step(&mut self) -> bool {
        let target = *self.target.borrow();
        let count = match target.style {
            VizStyle::Panel => 24,
            VizStyle::Segments => 19,
        };
        if self.bars.len() != count {
            self.bars = vec![0.; count];
        }
        let fresh = self
            .levels
            .lock()
            .map(|l| *l)
            .unwrap_or_default();
        let showing = target.active && target.playing;
        let marking = target.mark.is_some() && target.playing;
        if showing || marking {
            crate::spectrum::watch();
        }
        if (showing || marking) && fresh.windows != self.windows {
            self.windows = fresh.windows;
            let bins = fresh.bins;
            // The mark's four bars: bass, low mids, high mids, treble.
            for (k, (from, to)) in [(1, 3), (3, 8), (8, 18), (18, 40)].into_iter().enumerate() {
                let peak = bins[from..to].iter().copied().max().unwrap_or(0) as f32 / 255.;
                // Music sits in the top half of the analyser's range; stretching that
                // half over the whole bar keeps the mark lively rather than pinned.
                let lift = 1. + 0.5 * k as f32 / 3.;
                let aimed = (((peak - 0.25) / 0.65) * lift).clamp(0., 1.);
                self.mark_bars[k] = self.mark_bars[k] * 0.45 + aimed * 0.55;
            }
            // The bars cover what music actually fills: from just above the steady
            // offset bin up to about 15 kHz. A streamed song is cut off near 16 kHz,
            // and a strip spread to 22 kHz leaves its right third standing still.
            const FIRST: usize = 1;
            let last = (bins.len() * 7 / 10).max(FIRST + count);
            let span = (last - FIRST) as f32;
            for (i, bar) in self.bars.iter_mut().enumerate() {
                // Low frequencies on the left, spread over the bins on a gentle curve
                // so the bass does not take half the strip.
                let from = FIRST + ((i as f32 / count as f32).powf(1.6) * span) as usize;
                let to = FIRST + ((((i + 1) as f32) / count as f32).powf(1.6) * span) as usize;
                let to = to.max(from + 1).min(bins.len());
                let peak = bins[from.min(bins.len() - 1)..to]
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(0) as f32;
                // Music carries less energy the higher it goes; analysers tilt the
                // treble up a little, here 9 dB at the top bar, so cymbals still move
                // their bars. A bin with no sound at all stays down.
                const BYTES_PER_DB: f32 = 255. / 70.;
                let tilt = if peak > 0. { 9. * BYTES_PER_DB * (i as f32 / count as f32) } else { 0. };
                let peak = ((peak + tilt) / 255.).min(1.);
                let aimed = (peak * target.sens.max(0.2)).clamp(0., 1.);
                let keep = target.smooth.clamp(0., 0.9);
                *bar = *bar * keep + aimed * (1. - keep);
            }
            self.quiet = 0;
        } else {
            // Nothing new: let the bars fall.
            for bar in self.bars.iter_mut() {
                *bar *= 0.82;
            }
            for bar in self.mark_bars.iter_mut() {
                *bar *= 0.82;
            }
            self.quiet += 1;
        }
        let resting = self.bars.iter().chain(self.mark_bars.iter()).all(|b| *b < 0.01);
        // Stop once the bars are down and nothing is playing, or after a second with
        // nowhere to draw.
        !((resting && !showing && !marking) || (!target.active && target.mark.is_none() && self.quiet > 25))
    }
}

/// How many times each layer has drawn, for `RILLUNE_FRAME_LOG`.
pub static VIZ_FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static APP_FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static WINDOW_FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A measuring run can ask for the draw counts every few seconds in a file, which
/// is how the cost of playback is taken apart without a profiler.
pub fn start_frame_log() {
    let Some(path) = std::env::var_os("RILLUNE_FRAME_LOG") else { return };
    let _ = std::thread::Builder::new().name("rillune-frame-log".into()).spawn(move || {
        use std::io::Write;
        use std::sync::atomic::Ordering::Relaxed;
        let mut last = (0, 0, 0);
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let now = (APP_FRAMES.load(Relaxed), VIZ_FRAMES.load(Relaxed), WINDOW_FRAMES.load(Relaxed));
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(
                    f,
                    "app {:.1}/s  viz {:.1}/s  window {:.1}/s",
                    (now.0 - last.0) as f32 / 5.,
                    (now.1 - last.1) as f32 / 5.,
                    (now.2 - last.2) as f32 / 5.
                );
            }
            last = now;
        }
    });
}

impl Render for VizLayer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        VIZ_FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let target = *self.target.borrow();
        let mark = target.mark.filter(|_| target.playing).map(|m| {
            let ink = target.mark_ink.unwrap_or(gpui::white());
            let height = f32::from(m.size.height);
            let mut bars = div()
                .absolute()
                .left(m.origin.x)
                .top(m.origin.y)
                .w(m.size.width)
                .h(m.size.height)
                .flex()
                .items_end()
                .gap(px(2.));
            for level in self.mark_bars {
                bars = bars.child(
                    div()
                        .w(px(2.5))
                        .h(px(height * (0.22 + 0.78 * level)))
                        .rounded(px(1.))
                        .bg(ink),
                );
            }
            bars
        });
        let b = target.bounds;
        if !target.active || b.size.width <= px(1.) || self.bars.iter().all(|v| *v < 0.01) {
            return div().children(mark).into_any_element();
        }
        let width = f32::from(b.size.width);
        let height = f32::from(b.size.height);
        let ink = target.ink.unwrap_or(gpui::white().opacity(0.3));
        let count = self.bars.len() as f32;
        let gap = match target.style {
            VizStyle::Panel => 3.,
            VizStyle::Segments => 1.,
        };
        let bar_width = ((width - gap * (count - 1.)) / count).max(1.);
        let mut row = div()
            .absolute()
            .left(b.origin.x)
            .top(b.origin.y)
            .w(b.size.width)
            .h(b.size.height)
            .flex()
            .items_end()
            .gap(px(gap));
        for level in &self.bars {
            row = row.child(match target.style {
                VizStyle::Panel => div()
                    .w(px(bar_width))
                    .h(px((level * height).max(2.)))
                    .rounded_t(px(2.))
                    .bg(ink)
                    .into_any_element(),
                VizStyle::Segments => {
                    let cells = (level * 12.).round() as usize;
                    let mut bar = div().flex().flex_col_reverse().gap(px(1.)).w(px(bar_width)).h_full();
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
                    bar.into_any_element()
                }
            });
        }
        let meter = target.meter.map(|m| {
            let ink = target.ink.unwrap_or(gpui::white());
            let peak = self.bars.iter().copied().fold(0., f32::max).clamp(0., 1.);
            let mean = (self.bars.iter().sum::<f32>() / count).clamp(0., 1.);
            self.held = if peak >= self.held { peak } else { (self.held - 0.012).max(peak) };
            let width = f32::from(m.size.width);
            let line = |level: f32, held: Option<f32>| {
                let colour = if level > 0.9 {
                    rgb(0xff3b30)
                } else if level > 0.7 {
                    rgb(0xffd60a)
                } else {
                    rgb(0x00d82a)
                };
                div()
                    .relative()
                    .w(px(width))
                    .h(px(6.))
                    .rounded(px(1.))
                    .bg(ink.opacity(0.15))
                    .child(div().absolute().left_0().top_0().h_full().w(px(width * level)).rounded(px(1.)).bg(colour))
                    .when_some(held, |bar, held| {
                        bar.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px((width * held - 2.).max(0.)))
                                .w(px(2.))
                                .h_full()
                                .bg(ink.opacity(0.85)),
                        )
                    })
            };
            div()
                .absolute()
                .left(m.origin.x)
                .top(m.origin.y)
                .w(m.size.width)
                .h(m.size.height)
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(4.))
                .child(line(peak, Some(self.held)))
                .child(line(mean, None))
        });
        div().child(row).children(mark).children(meter).into_any_element()
    }
}

/// The window's content: the player, cached, with the bars beside it.
pub struct Frame {
    pub app: Entity<PlayerApp>,
    pub viz: Entity<VizLayer>,
    pub lyrics: Entity<super::lyricslayer::LyricsLayer>,
    /// The player's resting focus: a press anywhere that is not a field lands here,
    /// so the shortcuts answer.
    pub focus: FocusHandle,
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        WINDOW_FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // GPUI hands a key pressed with nothing focused to the outermost element of
        // the window, which is this frame rather than the player inside it, so the
        // player's shortcuts are hung here.
        super::keys::with_keys(div().track_focus(&self.focus), &self.app, window)
            .relative()
            .size_full()
            .child(
                AnyView::from(self.app.clone())
                    .cached(StyleRefinement::default().absolute().size_full()),
            )
            .child(self.lyrics.clone())
            .child(self.viz.clone())
    }
}

impl PlayerApp {
    /// An empty box that tells the bar layer where to draw, and in what style.
    pub(super) fn viz_slot(&self, style: VizStyle, ink: Hsla) -> AnyElement {
        let showing = self.state.playing
            && self.window_active
            && !self.settings_open
            && matches!(self.modal, Modal::None)
            && !self.fullscreen
            && !self.mini;
        {
            let mut t = self.viz_target.borrow_mut();
            t.active = showing;
            t.playing = self.state.playing;
            t.style = style;
            t.ink = Some(ink);
            t.sens = crate::theme::panel_viz_sens(self.settings.panel_viz_sens);
            t.smooth = crate::theme::panel_viz_smoothness(self.settings.panel_viz_smooth);
        }
        let target = self.viz_target.clone();
        canvas(
            move |bounds, _, _| target.borrow_mut().bounds = bounds,
            |_, _, _, _| {},
        )
        .size_full()
        .into_any_element()
    }

    /// Wakes the bar layer when there is music to show.
    pub(super) fn wake_viz(&self, cx: &mut Context<Self>) {
        // Only when the last frame drew a strip for it: with the lyrics covering the
        // panel there is nothing to draw, and a loop started anyway redraws the
        // window twenty-five times a second for no picture.
        if let Some(layer) = &self.viz_layer
            && self.state.playing
            && self.window_active
            && (self.viz_target.borrow().active || self.viz_target.borrow().mark.is_some())
        {
            layer.update(cx, |l, cx| l.start(cx));
        }
    }
}
