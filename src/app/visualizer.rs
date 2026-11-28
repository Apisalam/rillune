use super::*;

impl PlayerApp {
    /// Riff's bars keep moving because a browser calls it every frame. GPUI
    /// repaints when something changes, so while the karaoke surface is open this
    /// asks the audio thread what the sound looks like about thirty times a
    /// second, and stops the moment the surface is gone. When the song is silent
    /// the bars fall toward their floor instead of freezing mid jump.
    pub(super) fn start_visualizer(&mut self, cx: &mut Context<Self>) {
        if self.viz_running || std::env::var_os("RILLUNE_NO_VIZ").is_some() {
            return;
        }
        self.viz_running = true;
        self.viz_task = Some(cx.spawn(async move |entity, cx| {
            loop {
                let reading = entity.update(cx, |this, cx| {
                    let panel_visible = crate::theme::panel_shown(
                        this.viewport_width,
                        this.right_panel,
                        this.settings.mode == "Classic",
                    );
                    let _ = panel_visible;
                    // This loop serves the fullscreen lyrics only; the panel and the
                    // classic skin draw through the bar layer. A paused song gets a
                    // second and a half for its bars to fall, then the loop ends.
                    let alive = this.window_active && (this.state.playing || this.viz_stall < 45);
                    if !alive || !this.fullscreen {
                        this.viz_running = false;
                        return false;
                    }
                    let strip = crate::theme::viz_karaoke_height(this.viewport_height);
                    crate::spectrum::watch();
                    let levels = this.engine.levels();
                    let panel_height = crate::theme::panel_viz_surface_height(this.viewport_height);
                    let playing = this.state.playing;
                    let sens = crate::theme::panel_viz_sens(this.settings.panel_viz_sens);
                    let smooth = crate::theme::panel_viz_smoothness(this.settings.panel_viz_smooth);
                    let opacity =
                        crate::theme::viz_opacity(this.settings.karaoke_visualizer_opacity);
                    if levels.windows != this.viz_windows {
                        this.viz_windows = levels.windows;
                        this.viz_stall = 0;
                        this.viz_alpha = opacity;
                        this.viz = crate::theme::viz_bar_heights(&levels.bins, strip);
                        let aimed =
                            crate::theme::panel_viz_heights(&levels.bins, panel_height, sens);
                        for (bar, target) in this.panel_viz.iter_mut().zip(aimed) {
                            *bar = crate::theme::panel_viz_blend(*bar, target, smooth);
                        }
                    } else {
                        // Nothing new arrived. Silence while the song runs pulls the
                        // bars toward their floor; a paused song decays them to
                        // nothing and takes the strip's opacity with them.
                        this.viz_stall += 1;
                        for height in this.viz.iter_mut() {
                            *height = crate::theme::karaoke_bar_height(*height, playing);
                        }
                        this.viz_alpha = if playing {
                            opacity
                        } else {
                            crate::theme::viz_decay_alpha(this.viz_stall, opacity)
                        };
                        for bar in this.panel_viz.iter_mut() {
                            *bar = crate::theme::panel_viz_blend(
                                *bar,
                                crate::theme::PANEL_VIZ_MIN_HEIGHT,
                                smooth,
                            );
                        }
                    }
                    cx.notify();
                    true
                });
                if !reading.unwrap_or(false) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
            }
        }));
    }

    /// The strip the bars stand in: pinned to the bottom edge of the karaoke
    /// surface, `clamp(52px, 8.5vh, 84px)` tall, 28 bars in the karaoke ink at 85%,
    /// each rounded at half its width up to 3 pixels, and transparent to the
    /// pointer so a click on the words is still a click on the words.
    pub(super) fn viz_strip(&self, width: f32, ink: Hsla) -> AnyElement {
        let height = crate::theme::viz_karaoke_height(self.viewport_height);
        if crate::theme::viz_style_chosen(&self.settings.viz_style) == "wave" {
            // The same heights, drawn as columns with nothing between them: a wave
            // rather than a picket fence.
            let columns = crate::theme::viz_wave_heights(&self.viz, width);
            let column = width / columns.len() as f32;
            return div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(height))
                .flex()
                .items_end()
                .justify_center()
                .children(columns.iter().map(|bar| {
                    div()
                        .w(px(column))
                        .h(px(*bar))
                        .flex_shrink_0()
                        .rounded_tl(px(1.))
                        .rounded_tr(px(1.))
                        .bg(ink.opacity(self.viz_alpha))
                }))
                .into_any_element();
        }
        let bar_width = crate::theme::viz_bar_width(width);
        let radius = (bar_width / 2.).min(crate::theme::VIZ_RADIUS);
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(height))
            .flex()
            .items_end()
            .justify_center()
            .gap(px(crate::theme::viz_gap(width)))
            .children(self.viz.iter().map(|bar| {
                div()
                    .w(px(bar_width))
                    .h(px(*bar))
                    .flex_shrink_0()
                    .rounded(px(radius))
                    .bg(ink.opacity(self.viz_alpha))
            }))
            .into_any_element()
    }

    /// Riff's default background for the now playing panel: 52 mirrored bars in
    /// the accent colour at 22%, standing on the bottom edge, behind everything
    /// else the panel holds and never taking a click.
    pub(super) fn panel_bars(&self, width: f32) -> AnyElement {
        let _ = width;
        // The bars are drawn above the page, so they stay off a panel that is
        // showing words rather than run across the lyrics.
        if self.lyrics_panel && !self.lyrics.lines.is_empty() {
            return div().into_any_element();
        }
        // A low strip hugging the bottom edge, drawn by the bar layer so it costs a
        // strip's worth of drawing rather than a window's.
        let ink = self.accent().opacity(crate::theme::panel_viz_opacity(
            self.settings.panel_viz_opacity,
        ));
        div()
            .absolute()
            .bottom(px(10.))
            .left(px(16.))
            .right(px(16.))
            .h(px(34.))
            .child(self.viz_slot(vizlayer::VizStyle::Panel, ink))
            .into_any_element()
    }
    #[allow(dead_code)]
    fn panel_bars_inline(&self, width: f32) -> AnyElement {
        // Riff clears the canvas behind the panel rather than leaving a flat line,
        // so a paused song shows no bars at all.
        if !crate::theme::panel_bars_shown(self.state.playing) {
            return div().into_any_element();
        }
        let bar_width = crate::theme::panel_viz_bar_width(width);
        let ink = self.accent().opacity(crate::theme::panel_viz_opacity(
            self.settings.panel_viz_opacity,
        ));
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(crate::theme::panel_viz_surface_height(
                self.viewport_height,
            )))
            .flex()
            .items_end()
            .justify_center()
            .gap(px(crate::theme::PANEL_VIZ_GAP))
            .children(self.panel_viz.iter().map(|bar| {
                div()
                    .w(px(bar_width))
                    .h(px(*bar))
                    .flex_shrink_0()
                    .rounded(px(2.))
                    .bg(ink)
            }))
            .into_any_element()
    }
}
