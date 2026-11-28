use super::*;

#[derive(Clone)]
struct DragValue {
    owner: EntityId,
    kind: usize,
}
impl Render for DragValue {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}
impl PlayerApp {
    /// The scrubber and the volume slider share one control: a 4 pixel
    /// `on-surface` at 30% track filled with `primary`, and for the volume a 12
    /// pixel `primary` thumb. Riff's seek bar is a 28 pixel lane carrying a
    /// waveform, so it is drawn without a thumb.
    pub(super) fn progress(
        &self,
        kind: usize,
        height: f32,
        thumb: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = match kind {
            0 => {
                if self.state.duration > 0. {
                    self.state.position / self.state.duration
                } else {
                    0.
                }
            }
            1 => self.settings.volume,
            2 => crate::theme::karaoke_fraction(
                self.settings.karaoke_size,
                crate::theme::KARAOKE_SIZE_MIN,
                crate::theme::KARAOKE_SIZE_MAX,
            ),
            3 => crate::theme::karaoke_fraction(
                self.settings.karaoke_weight,
                crate::theme::KARAOKE_WEIGHT_MIN,
                crate::theme::KARAOKE_WEIGHT_MAX,
            ),
            5 => crate::theme::karaoke_fraction(
                self.settings.karaoke_visualizer_opacity as f32,
                crate::theme::VIZ_OPACITY_MIN as f32,
                crate::theme::VIZ_OPACITY_MAX as f32,
            ),
            _ => crate::theme::karaoke_fraction(
                self.settings.karaoke_gap,
                crate::theme::KARAOKE_GAP_MIN,
                crate::theme::KARAOKE_GAP_MAX,
            ),
        }
        .clamp(0., 1.);
        let bounds = self.progress_bounds[kind].clone();
        let owner = cx.entity_id();
        div()
            .id(("transport-progress", kind))
            .relative()
            .flex_1()
            .h(px(height))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.set_progress(kind, event.position, cx);
                }),
            )
            .on_drag(DragValue { owner, kind }, |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DragValue>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.owner == owner {
                        this.set_progress(drag.kind, event.event.position, cx);
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px((height - crate::theme::VOLUME_TRACK) / 2.))
                    .h(px(crate::theme::VOLUME_TRACK))
                    .rounded_full()
                    .bg(self.slider_ink().0.opacity(crate::theme::VOLUME_TRACK_ALPHA))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(relative(value))
                            .rounded_full()
                            .bg(self.slider_ink().1),
                    ),
            )
            .when(thumb > 0., |bar| {
                bar.child(
                    div()
                        .absolute()
                        .left(relative(value))
                        .ml(px(-thumb / 2.))
                        .top(px((height - thumb) / 2.))
                        .size(px(thumb))
                        .rounded_full()
                        .bg(self.slider_ink().1),
                )
            })
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .into_any_element()
    }
    fn set_progress(&mut self, kind: usize, point: Point<Pixels>, cx: &mut Context<Self>) {
        let bounds = self.progress_bounds[kind].get();
        if bounds.size.width <= px(0.) {
            return;
        }
        let value = ((point.x - bounds.left()) / bounds.size.width).clamp(0., 1.);
        match kind {
            0 => {
                if self.state.duration > 0. {
                    self.command(Command::Seek(value * self.state.duration), cx);
                }
            }
            // The last two percent of the slider is silence, so a drag or a click
            // at its left end mutes, and the speaker shows it.
            1 => self.set_volume(if value < 0.02 { 0. } else { value }, cx),
            // Riff moves in steps of 5 percent, 100 weight and 1 pixel, so the
            // value is snapped before it is kept.
            2 => {
                self.settings.karaoke_size = crate::theme::karaoke_value(
                    value,
                    crate::theme::KARAOKE_SIZE_MIN,
                    crate::theme::KARAOKE_SIZE_MAX,
                    crate::theme::KARAOKE_SIZE_STEP,
                );
                self.save();
                cx.notify();
            }
            3 => {
                self.settings.karaoke_weight = crate::theme::karaoke_value(
                    value,
                    crate::theme::KARAOKE_WEIGHT_MIN,
                    crate::theme::KARAOKE_WEIGHT_MAX,
                    crate::theme::KARAOKE_WEIGHT_STEP,
                );
                self.save();
                cx.notify();
            }
            5 => {
                self.settings.karaoke_visualizer_opacity = crate::theme::karaoke_value(
                    value,
                    crate::theme::VIZ_OPACITY_MIN as f32,
                    crate::theme::VIZ_OPACITY_MAX as f32,
                    1.,
                ) as i32;
                self.save();
                cx.notify();
            }
            _ => {
                self.settings.karaoke_gap = crate::theme::karaoke_value(
                    value,
                    crate::theme::KARAOKE_GAP_MIN,
                    crate::theme::KARAOKE_GAP_MAX,
                    crate::theme::KARAOKE_GAP_STEP,
                );
                self.save();
                cx.notify();
            }
        }
    }
}

impl PlayerApp {
    /// The track and fill of a slider: the column skin wears its own light or dark
    /// colours, everything else the palette's.
    fn slider_ink(&self) -> (Hsla, Hsla) {
        if crate::theme::skin(&self.settings.theme) == crate::theme::Skin::Columns {
            let p = self.col_pal();
            (p.fg, p.accent)
        } else {
            (self.foreground(), self.accent())
        }
    }
}
