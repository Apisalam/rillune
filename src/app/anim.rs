use super::*;

/// Riff's easing curve is cubic-bezier(0.2, 0, 0, 1): quick out of the gate,
/// then a long soft settle. GPUI's quint ease-out reads the same way, and the
/// durations below are Riff's own 150, 200, 350 and 400 millisecond steps.
fn enter(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(ease_out_quint())
}

/// A stable id for something that animates, so every row, bar or card in a
/// list keeps its own timeline without colliding with its neighbours.
fn timeline(name: &str, index: usize) -> ElementId {
    ElementId::Name(SharedString::from(format!("{name}-{index}")))
}

impl PlayerApp {
    /// Whether motion is allowed at all. The person can switch every animation
    /// off in Settings, and then nothing below moves.
    /// Whether anything moves that does not have to. The classic and column skins
    /// are still by design: no page rises, nothing breathes, nothing fades.
    pub(super) fn motion(&self) -> bool {
        !self.settings.reduced_motion && crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Rillune
    }
    /// The classic skin with only the player and its playlist showing: nothing on
    /// screen wants Home, covers or lyrics, so none of them are fetched.
    pub(super) fn classic_bare(&self) -> bool {
        crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Amp && !self.amp_lib
    }
    /// Whether anything on screen shows lyrics.
    pub(super) fn wants_lyrics(&self) -> bool {
        crate::theme::skin(&self.settings.theme) != crate::theme::Skin::Amp
            || self.fullscreen
            || self.mini_lyrics
    }
    /// Fetch what a bare classic window skipped, once something shows it.
    pub(super) fn catch_up(&mut self, cx: &mut Context<Self>) {
        if self.home_deferred && !self.classic_bare() {
            self.home_deferred = false;
            self.load_home(cx);
        }
        if self.wants_lyrics()
            && let Some(track) = self.state.queue.current().cloned()
            && track.id != self.lyric_track
        {
            self.load_lyrics(&track);
            self.wake(cx);
        }
    }

    /// Content that rises into place and fades in when a page or section
    /// appears. With motion off, the same path runs in one millisecond.
    pub(super) fn enter<T: IntoElement + Styled + 'static>(
        &self,
        name: &str,
        content: T,
        rise: f32,
    ) -> AnimationElement<T> {
        let (steps, shift) = if self.motion() { (350, rise) } else { (1, 0.) };
        content.with_animation(timeline(name, 0), enter(steps), move |item, delta| {
            item.opacity(delta).top(px((1.0 - delta) * shift))
        })
    }

    /// Reveals the actions of a row or card only while that group is hovered,
    /// which is how Riff keeps a long list quiet.
    pub(super) fn on_hover<T: IntoElement + 'static>(
        &self,
        group: impl Into<SharedString>,
        content: T,
    ) -> AnyElement {
        let group: SharedString = group.into();
        div()
            .when(self.motion(), |wrap| wrap.opacity(0.))
            .child(
                div()
                    .group_hover(group, |style| style.opacity(1.))
                    .child(content),
            )
            .into_any_element()
    }

    /// The playing indicator: four 2.5 by 14 pixel bars. While the song plays they
    /// move with its clock, each on its own beat, on the redraws the window makes
    /// anyway; a repeating animation here used to make GPUI redraw the whole window
    /// sixty times a second for as long as the row was on screen, playing or not.
    /// While the song is paused the bars lie low and still.
    pub(super) fn eq_bars(&self, group: &str, count: usize, height: f32) -> AnyElement {
        let _ = group;
        let mut row = div()
            .flex()
            .items_end()
            .gap(px(2.))
            .h(px(height))
            .flex_shrink_0();
        // Playing, the bars are drawn by the bar layer from the music itself, so they
        // move without the window redrawing; this box only says where they go.
        let covered = self.settings_open || !matches!(self.modal, Modal::None) || self.fullscreen || self.mini;
        if self.state.playing && self.motion() && !covered {
            {
                let mut target = self.viz_target.borrow_mut();
                target.mark_ink = Some(self.accent());
                target.playing = true;
            }
            let target = self.viz_target.clone();
            let width = count as f32 * 2.5 + (count.saturating_sub(1)) as f32 * 2.;
            return div()
                .w(px(width))
                .h(px(height))
                .flex_shrink_0()
                .child(
                    canvas(move |bounds, _, _| target.borrow_mut().mark = Some(bounds), |_, _, _, _| {})
                        .size_full(),
                )
                .into_any_element();
        }
        let t = self.state.position;
        // Paused, the bars hold an uneven rest shape, so the mark still reads as an
        // equaliser rather than as an ellipsis.
        const REST: [f32; 4] = [0.45, 0.85, 0.6, 0.35];
        for index in 0..count {
            let level = if self.state.playing && self.motion() {
                let beat = 1.7 + index as f32 * 0.55;
                0.3 + 0.7 * ((t * beat + index as f32 * 1.3).sin() * 0.5 + 0.5)
            } else {
                REST[index % REST.len()]
            };
            row = row.child(
                div()
                    .w(px(2.5))
                    .h(px(height * level))
                    .rounded(px(1.))
                    .bg(self.accent()),
            );
        }
        row.into_any_element()
    }

    /// Placeholder block shown while a page loads, so nothing jumps when the
    /// real content arrives. It breathes instead of spinning.
    pub(super) fn skeleton(&self, group: &str, width: f32, height: f32) -> AnyElement {
        let block = div()
            .w(px(width))
            .h(px(height))
            .rounded_lg()
            .bg(self.raised());
        if !self.motion() {
            return block.into_any_element();
        }
        block
            .with_animation(
                timeline(&format!("skel-{group}"), 0),
                Animation::new(Duration::from_millis(1400))
                    .repeat()
                    .with_easing(pulsating_between(0.35, 0.85)),
                |item: Div, delta| item.opacity(0.4 + 0.6 * delta),
            )
            .into_any_element()
    }
}
