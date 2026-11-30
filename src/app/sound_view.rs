//! The Sound Lab: the equaliser as a curve to pull at over what is playing, the speed as a
//! dial, and the rest of the sound. And the sleep timer's card, which shares its drawing.

use super::*;
use crate::spectrum::{BINS, Levels};
use gpui::{PathBuilder, canvas};
use gpui_component::slider::Slider;
use std::f32::consts::TAU;

const BANDS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
/// Decibels from the middle of the curve to its edge.
const REACH: f32 = 13.5;

/// The equaliser's stage. A view of its own: what plays moves behind the curve thirty times
/// a second, and only this is drawn again for it.
pub(super) struct Stage {
    app: WeakEntity<PlayerApp>,
    levels: Arc<std::sync::Mutex<Levels>>,
    pub eq: [f32; 10],
    pub ink: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
    bars: [f32; 48],
    held: Option<usize>,
    bounds: std::rc::Rc<std::cell::RefCell<Option<Bounds<Pixels>>>>,
    task: Option<Task<()>>,
}
impl Stage {
    pub fn new(app: WeakEntity<PlayerApp>, levels: Arc<std::sync::Mutex<Levels>>) -> Self {
        let none = gpui::transparent_black();
        Self { app, levels, eq: [0.; 10], ink: none, line: none, accent: none, bars: [0.; 48], held: None, bounds: std::rc::Rc::default(), task: None }
    }
    /// Follow the music for as long as the sheet is open.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        self.task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(40)).await;
                let on = this.update(cx, |stage, cx| {
                    let open = stage.app.upgrade().is_some_and(|a| matches!(a.read(cx).modal, Modal::Sound));
                    if !open {
                        stage.task = None;
                        return false;
                    }
                    if stage.follow() {
                        cx.notify();
                    }
                    true
                });
                if !matches!(on, Ok(true)) {
                    return;
                }
            }
        }));
    }
    /// Whether any bar moved enough to be seen.
    fn follow(&mut self) -> bool {
        crate::spectrum::watch();
        let Ok(levels) = self.levels.try_lock().map(|l| *l) else { return false };
        let mut moved = false;
        for (i, bar) in self.bars.iter_mut().enumerate() {
            // Bins are even in hertz and ears are not: each bar takes a wider slice.
            let edge = |i: usize| (((BINS as f32).powf(i as f32 / 48.) - 1.) as usize).min(BINS - 1);
            let (from, to) = (edge(i), edge(i + 1).max(edge(i) + 1).min(BINS));
            let loud = levels.bins[from..to].iter().copied().max().unwrap_or(0);
            let now = f32::from(loud) / 255.;
            let next = if now > *bar { *bar + (now - *bar) * 0.6 } else { *bar * 0.82 };
            moved |= (next - *bar).abs() > 0.004;
            *bar = next;
        }
        moved
    }
    fn pull(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(b) = *self.bounds.borrow() else { return };
        let x = f32::from(at.x - b.left()) / f32::from(b.size.width).max(1.);
        let band = *self.held.get_or_insert(((x * 10.) as i32).clamp(0, 9) as usize);
        let y = f32::from(at.y - b.top()) / f32::from(b.size.height).max(1.);
        let gain = ((0.5 - y) * 2. * REACH).clamp(-12., 12.);
        let gain = if gain.abs() < 0.4 { 0. } else { (gain * 2.).round() / 2. };
        self.set(band, gain, cx);
    }
    fn set(&mut self, band: usize, gain: f32, cx: &mut Context<Self>) {
        self.eq[band] = gain;
        let _ = self.app.update(cx, |app, cx| {
            app.settings.eq[band] = gain;
            app.sound_without = false;
            app.apply_audio_live(cx);
        });
        cx.notify();
    }
}
impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (eq, bars, held) = (self.eq, self.bars, self.held);
        let (ink, line, accent) = (self.ink, self.line, self.accent);
        let place = self.bounds.clone();
        div()
            .id("eq-stage")
            .size_full()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                this.held = None;
                // Twice on a band puts it back.
                if e.click_count == 2 {
                    let bounds = *this.bounds.borrow();
                    if let Some(b) = bounds {
                        let x = f32::from(e.position.x - b.left()) / f32::from(b.size.width).max(1.);
                        let band = ((x * 10.) as i32).clamp(0, 9) as usize;
                        this.set(band, 0., cx);
                    }
                } else {
                    this.pull(e.position, cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) && this.held.is_some() {
                    this.pull(e.position, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.held = None;
                cx.notify();
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.held = None))
            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                let bounds = *this.bounds.borrow();
                let Some(b) = bounds else { return };
                let x = f32::from(e.position.x - b.left()) / f32::from(b.size.width).max(1.);
                let band = ((x * 10.) as i32).clamp(0, 9) as usize;
                let up = f32::from(e.delta.pixel_delta(px(20.)).y).signum() * 0.5;
                let gain = (this.eq[band] + up).clamp(-12., 12.);
                this.set(band, gain, cx);
                cx.stop_propagation();
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        *place.borrow_mut() = Some(bounds);
                    },
                    move |b, (), window, _| {
                        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                        let at = |x: f32, y: f32| point(b.left() + px(x), b.top() + px(y));
                        let level = |gain: f32| h / 2. - gain / REACH * h / 2.;
                        for (i, bar) in bars.iter().enumerate() {
                            let (each, tall) = (w / bars.len() as f32, bar * h * 0.9);
                            if tall > 1. {
                                let r = Bounds::new(at(i as f32 * each + 1., h - tall), size(px(each - 2.), px(tall)));
                                window.paint_quad(gpui::fill(r, accent.opacity(0.16)).corner_radii(px(2.)));
                            }
                        }
                        for gain in [-12., -6., 0., 6., 12.] {
                            let y = level(gain);
                            let strong = if gain == 0. { 0.5 } else { 0.2 };
                            window.paint_quad(gpui::fill(Bounds::new(at(0., y), size(px(w), px(1.))), line.opacity(strong)));
                        }
                        let curve: Vec<(f32, f32)> = (0..=120)
                            .map(|i| {
                                let x = i as f32 / 120.;
                                let hz = 31.25 * 2f32.powf((x * 10. - 0.5).clamp(-0.5, 9.5));
                                (x * w, level(rillune_core::dsp::response(&eq, hz)).clamp(1., h - 1.))
                            })
                            .collect();
                        let mut area = PathBuilder::fill();
                        area.move_to(at(0., h));
                        curve.iter().for_each(|(x, y)| area.line_to(at(*x, *y)));
                        area.line_to(at(w, h));
                        area.close();
                        if let Ok(path) = area.build() {
                            window.paint_path(path, accent.opacity(0.1));
                        }
                        let mut stroke = PathBuilder::stroke(px(2.5));
                        for (i, (x, y)) in curve.iter().enumerate() {
                            if i == 0 { stroke.move_to(at(*x, *y)) } else { stroke.line_to(at(*x, *y)) }
                        }
                        if let Ok(path) = stroke.build() {
                            window.paint_path(path, accent);
                        }
                        for (i, gain) in eq.iter().enumerate() {
                            let r = if held == Some(i) { 9. } else { 7. };
                            let (x, y) = ((i as f32 + 0.5) / 10. * w, level(*gain));
                            let dot = |r: f32| Bounds::new(at(x - r, y - r), size(px(r * 2.), px(r * 2.)));
                            window.paint_quad(gpui::fill(dot(r), accent).corner_radii(px(r)));
                            window.paint_quad(gpui::fill(dot(r - 3.), ink).corner_radii(px(r - 3.)));
                        }
                    },
                )
                .size_full(),
            )
    }
}

/// An arc, from one angle to another, in turns from the top.
fn arc(b: Bounds<Pixels>, radius: f32, width: f32, from: f32, to: f32, color: Hsla, window: &mut Window) {
    let steps = ((to - from).abs() * 96.).ceil().max(2.) as usize;
    let (cx, cy) = (f32::from(b.left()) + f32::from(b.size.width) / 2., f32::from(b.top()) + f32::from(b.size.height) / 2.);
    let mut path = PathBuilder::stroke(px(width));
    for i in 0..=steps {
        let turn = (from + (to - from) * i as f32 / steps as f32) * TAU;
        let p = point(px(cx + turn.sin() * radius), px(cy - turn.cos() * radius));
        if i == 0 { path.move_to(p) } else { path.line_to(p) }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
    // Round ends.
    for turn in [from, to] {
        let (s, c) = (turn * TAU).sin_cos();
        let r = width / 2.;
        let dot = Bounds::new(point(px(cx + s * radius - r), px(cy - c * radius - r)), size(px(width), px(width)));
        window.paint_quad(gpui::fill(dot, color).corner_radii(px(r)));
    }
}

/// How far round the dial a speed is: from -0.375 at half to +0.375 at double, normal on top.
fn turn_of(speed: f32) -> f32 {
    (speed.max(0.01).log2() * 0.375).clamp(-0.375, 0.375)
}

impl PlayerApp {
    /// The sound as it is heard: the listener's, or the song untouched while comparing.
    pub(super) fn heard_settings(&self) -> Settings {
        let mut s = self.settings.clone();
        if self.sound_without {
            s.reset_sound();
            s.normalize = false;
        }
        s
    }
    pub(super) fn sound_set(&mut self, change: impl FnOnce(&mut Settings), window: &mut Window, cx: &mut Context<Self>) {
        change(&mut self.settings);
        self.sound_without = false;
        self.sliders_follow(window, cx);
        self.apply_audio_live(cx);
    }
    /// Every slider where its setting is.
    pub(super) fn sliders_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = &self.settings;
        let values = [s.speed, s.pitch, s.reverb, s.echo, s.distortion, s.crossfade];
        let eq = s.eq;
        for (i, slider) in self.effects.clone().iter().enumerate() {
            let value = if i < 6 { values[i] } else { eq[i - 6] };
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        let preamp = self.settings.preamp;
        self.preamp_slider.clone().update(cx, |slider, cx| slider.set_value(preamp, window, cx));
        self.stage.clone().update(cx, |stage, cx| {
            stage.eq = eq;
            cx.notify();
        });
    }

    fn preset_cards(&self, cx: &mut Context<Self>) -> AnyElement {
        let built_in = crate::model::built_in_presets();
        let count = built_in.len();
        let mut row = div().id("preset-cards").flex().flex_wrap().gap(px(8.));
        for (i, preset) in built_in.into_iter().chain(self.settings.presets.clone()).enumerate() {
            let on = !self.sound_without && self.settings.sounds_like(&preset);
            let ink = if on { self.on_accent_container() } else { self.muted() };
            let (eq, speed) = (preset.eq, preset.speed);
            let mine = i >= count;
            let (chosen, name) = (preset.clone(), preset.name.clone());
            row = row.child(
                div()
                    .id(("preset", i))
                    .group("preset")
                    .relative()
                    .min_w(px(96.))
                    .px(px(12.))
                    .py(px(9.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .rounded(px(self.radius(12.)))
                    .cursor_pointer()
                    .bg(if on { self.accent_container() } else { self.raised() })
                    .text_color(ink)
                    .when(!on, |c| c.hover(|c| c.bg(self.highest())))
                    .child(
                        canvas(|_, _, _| {}, move |b, (), window, _| {
                            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                            let mut path = PathBuilder::stroke(px(2.));
                            for n in 0..10 {
                                // A speed shows as a slope, an equaliser as its curve.
                                let lift = eq[n] / 12. * h * 0.42 + (speed - 1.) * (n as f32 - 4.5) * 2.2;
                                let p = point(b.left() + px(w * n as f32 / 9.), b.top() + px((h / 2. - lift).clamp(1., h - 1.)));
                                if n == 0 { path.move_to(p) } else { path.line_to(p) }
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, ink);
                            }
                        })
                        .w_full()
                        .h(px(24.)),
                    )
                    .child(div().text_size(desktop::fs(12.5)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().max_w(px(150.)).truncate().child(preset.name.clone()))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if mine && e.click_count() == 2 {
                            this.preset_naming = Some(chosen.name.clone());
                            let name = chosen.name.clone();
                            this.preset_input.update(cx, |input, cx| {
                                input.set_value(name, window, cx);
                                input.focus(window, cx);
                            });
                            cx.notify();
                        } else {
                            let chosen = chosen.clone();
                            this.sound_set(|s| s.apply_preset(&chosen), window, cx);
                        }
                    }))
                    .when(mine, |c| {
                        c.child(
                            div()
                                .id(("preset-remove", i))
                                .absolute()
                                .top(px(4.))
                                .right(px(6.))
                                .invisible()
                                .group_hover("preset", |d| d.visible())
                                .text_color(self.muted())
                                .hover(|d| d.text_color(self.foreground()))
                                .child("\u{00D7}")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.settings.presets.retain(|p| p.name != name);
                                    this.save();
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        row.child(
            div()
                .id("save-preset")
                .w(px(52.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(self.radius(12.)))
                .bg(self.raised())
                .cursor_pointer()
                .hover(|p| p.bg(self.highest()))
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Keep this sound as a preset").build(window, cx))
                .child(icon("add").size(px(18.)))
                .on_click(cx.listener(|this, _, window, cx| {
                    let mut n = this.settings.presets.len() + 1;
                    while this.settings.presets.iter().any(|p| p.name == format!("My sound {n}")) {
                        n += 1;
                    }
                    let name = format!("My sound {n}");
                    let preset = this.settings.as_preset(&name);
                    this.settings.presets.push(preset);
                    this.save();
                    this.preset_naming = Some(name.clone());
                    this.preset_input.update(cx, |input, cx| {
                        input.set_value(name, window, cx);
                        input.focus(window, cx);
                    });
                    cx.notify();
                })),
        )
        .into_any_element()
    }
    /// The name typed becomes the preset's.
    pub(super) fn preset_named(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.preset_naming.take() else { return };
        let new: String = self.preset_input.read(cx).value().trim().chars().take(40).collect();
        let taken = self.settings.presets.iter().any(|p| p.name == new && p.name != old);
        if !new.is_empty() && !taken
            && let Some(p) = self.settings.presets.iter_mut().find(|p| p.name == old)
        {
            p.name = new;
        }
        self.save();
        cx.notify();
    }

    fn dial(&self, cx: &mut Context<Self>) -> AnyElement {
        let speed = self.settings.speed;
        let (track, mark, accent) = (self.highest(), self.muted(), self.accent());
        let place = self.dial_bounds.clone();
        let shown = if self.settings.linked() {
            let st = crate::model::semitones(speed);
            if st.abs() < 0.05 { "Normal".to_owned() } else { format!("{st:+.1} semitones") }
        } else {
            "Pitch kept".into()
        };
        div()
            .id("speed-dial")
            .relative()
            .size(px(184.))
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .child(
                canvas(move |b, _, _| *place.borrow_mut() = Some(b), move |b, (), window, _| {
                    let r = f32::from(b.size.width) / 2. - 12.;
                    arc(b, r, 8., -0.375, 0.375, track, window);
                    let to = turn_of(speed);
                    if to.abs() > 0.002 {
                        arc(b, r, 8., 0f32.min(to), 0f32.max(to), accent, window);
                    }
                    for mark_at in [0.5f32, 0.75, 1., 1.25, 1.5, 2.] {
                        let t = turn_of(mark_at);
                        arc(b, r - 14., 2., t, t + 0.0005, mark, window);
                    }
                    let (s, c) = (to * TAU).sin_cos();
                    let (x, y) = (f32::from(b.left()) + f32::from(b.size.width) / 2. + s * r, f32::from(b.top()) + f32::from(b.size.height) / 2. - c * r);
                    let dot = Bounds::new(point(px(x - 10.), px(y - 10.)), size(px(20.), px(20.)));
                    window.paint_quad(gpui::fill(dot, accent).corner_radii(px(10.)));
                })
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(div().text_size(desktop::fs(30.)).font_weight(FontWeight::BOLD).child(format!("{speed:.2}\u{00D7}")))
                    .child(div().text_size(desktop::fs(12.5)).text_color(self.muted()).child(shown)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                if e.click_count == 2 {
                    this.dial_held = None;
                    this.sound_set(|s| s.set_speed(1.), window, cx);
                } else {
                    this.dial_held = Some((f32::from(e.position.x), f32::from(e.position.y), this.settings.speed));
                }
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                let Some((x, y, from)) = this.dial_held else { return };
                if e.pressed_button != Some(MouseButton::Left) {
                    this.dial_held = None;
                    return;
                }
                // Up or to the right is faster, like turning a knob up.
                let moved = (f32::from(e.position.x) - x) - (f32::from(e.position.y) - y);
                let to = from * 2f32.powf(moved / 160.);
                if (to - this.settings.speed).abs() > 0.004 {
                    this.sound_set(|s| s.set_speed(to), window, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dial_held = None))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.dial_held = None))
            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, window, cx| {
                let up = f32::from(e.delta.pixel_delta(px(20.)).y).signum();
                // Past the middle's hold, whichever way it is going.
                let step = if (this.settings.speed - 1.).abs() < 0.005 { 0.02 } else { 0.01 };
                let to = this.settings.speed + up * step;
                this.sound_set(|s| s.set_speed(to), window, cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    fn knob(&self, label: &str, shown: String, slider: &Entity<SliderState>) -> AnyElement {
        div()
            .flex_1()
            .min_w(px(180.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(desktop::fs(13.5))
                    .child(div().font_weight(FontWeight::MEDIUM).child(label.to_owned()))
                    .child(div().text_color(self.muted()).child(shown)),
            )
            .child(Slider::new(slider).w_full())
            .into_any_element()
    }

    pub(super) fn sound_sheet(&self, cx: &mut Context<Self>) -> AnyElement {
        let percent = |v: f32| if v < 0.005 { "Off".to_owned() } else { format!("{:.0}%", v * 100.) };
        let s = &self.settings;
        let wide = self.viewport_width > 900.;
        let seg = |id: &'static str, label: &'static str, on: bool, without: bool| {
            div()
                .id(id)
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded_full()
                .cursor_pointer()
                .text_size(desktop::fs(13.))
                .font_weight(FontWeight::MEDIUM)
                .bg(if on { self.accent_container() } else { gpui::transparent_black() })
                .text_color(if on { self.on_accent_container() } else { self.muted() })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sound_without = without;
                    let _ = this.engine.send(Command::Settings(this.heard_settings()));
                    this.wake(cx);
                    cx.notify();
                }))
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .pr(px(36.))
            .child(div().flex_1().text_size(desktop::fs(20.)).font_weight(FontWeight::BOLD).child("Sound Lab"))
            .child(Button::new("reset-fx").ghost().small().label("Reset").on_click(cx.listener(|this, _, window, cx| {
                this.sound_set(
                    |s| {
                        s.reset_sound();
                        s.crossfade = 0.;
                    },
                    window,
                    cx,
                );
            })))
            .child(
                div()
                    .flex()
                    .p(px(3.))
                    .rounded_full()
                    .bg(self.raised())
                    .child(seg("sound-without", "Without", self.sound_without, true))
                    .child(seg("sound-with", "With", !self.sound_without, false)),
            );
        let naming = self.preset_naming.is_some().then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(desktop::fs(13.5)).text_color(self.muted()).child("Name"))
                .child(div().w(px(260.)).child(gpui_component::input::Input::new(&self.preset_input)))
                .child(Button::new("preset-name").primary().small().label("Save").on_click(cx.listener(|this, _, _, cx| this.preset_named(cx))))
        });
        let stage = div()
            .flex_1()
            .min_w(px(260.))
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .rounded(px(self.radius(14.)))
            .bg(self.raised())
            .child(div().h(px(if wide { 214. } else { 150. })).w_full().child(self.stage.clone()))
            .child(div().flex().text_size(desktop::fs(11.)).text_color(self.muted()).children(
                BANDS.into_iter().map(|b| div().flex_1().min_w_0().flex().justify_center().child(b)),
            ));
        let speed = div()
            .flex_none()
            .w(px(228.))
            .p(px(14.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .rounded(px(self.radius(14.)))
            .bg(self.raised())
            .child(div().font_weight(FontWeight::SEMIBOLD).child(if s.linked() { "Speed (pitch)" } else { "Speed" }))
            .child(self.dial(cx))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(desktop::fs(13.))
                    .text_color(self.muted())
                    .child("Pitch separately")
                    .child(gpui_component::switch::Switch::new("link-pitch").checked(!s.linked()).on_click(
                        cx.listener(|this, apart: &bool, window, cx| {
                            let apart = *apart;
                            this.sound_set(|s| s.set_linked(!apart), window, cx);
                        }),
                    )),
            )
            .when(!s.linked(), |c| {
                c.child(div().w_full().child(self.knob("Pitch", format!("{:+.1} st", s.pitch), &self.effects[1])))
            });
        let row = || div().flex().flex_wrap().gap_x(px(28.)).gap_y(px(16.));
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(head)
            .child(self.preset_cards(cx))
            .children(naming)
            .child(div().flex().flex_wrap().gap(px(16.)).child(stage).child(speed))
            .child(
                row()
                    .child(self.knob("Preamp", if s.preamp.abs() < 0.05 { "0 dB".into() } else { format!("{:+.1} dB", s.preamp) }, &self.preamp_slider))
                    .child(self.knob("Reverb", percent(s.reverb), &self.effects[2]))
                    .child(self.knob("Echo", percent(s.echo), &self.effects[3])),
            )
            .child(
                row()
                    .child(self.knob("Drive", percent(s.distortion), &self.effects[4]))
                    .child(self.knob("Crossfade", if s.crossfade < 0.25 { "Off".into() } else { format!("{:.1} s", s.crossfade) }, &self.effects[5]))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(desktop::fs(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Even loudness")
                            .child(gpui_component::switch::Switch::new("sound-level").checked(s.normalize).on_click(
                                cx.listener(|this, on: &bool, window, cx| {
                                    let on = *on;
                                    this.sound_set(|s| s.normalize = on, window, cx);
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The sleep timer's card opens, and counts down while it is.
    pub(super) fn open_sleep(&mut self, cx: &mut Context<Self>) {
        if matches!(self.modal, Modal::Sleep) {
            self.modal = Modal::None;
            cx.notify();
            return;
        }
        self.modal = Modal::Sleep;
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let open = this.update(cx, |app, cx| {
                    cx.notify();
                    matches!(app.modal, Modal::Sleep)
                });
                if !matches!(open, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }
    pub(super) fn sleep_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let timer = &self.system.sleep;
        let left = timer.remaining(now).map(|d| d.as_secs_f32());
        let whole = timer.minutes().map_or(1., |m| m as f32 * 60.);
        let choice = self.sleep_choice();
        let song_left = ((self.state.duration - self.state.position) / self.settings.speed.max(0.1)).max(0.);
        let clock = |s: f32| {
            let s = s.max(0.) as u64;
            if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
        };
        let (share, big, small) = match (&left, choice.as_str()) {
            (Some(s), _) => (
                (s / whole).clamp(0., 1.),
                clock(*s),
                if self.state.playing { "until it stops".to_owned() } else { "music is paused".into() },
            ),
            (None, "end") => ((song_left / self.state.duration.max(1.)).clamp(0., 1.), clock(song_left), "to the end of this song".into()),
            (None, "queue") => (1., "\u{221E}".into(), "until the queue has played".into()),
            _ => (0., "Off".into(), "Choose when to stop".into()),
        };
        let (track, accent) = (self.highest(), self.accent());
        let ring = div()
            .relative()
            .size(px(188.))
            .child(
                canvas(|_, _, _| {}, move |b, (), window, _| {
                    let r = f32::from(b.size.width) / 2. - 10.;
                    arc(b, r, 10., 0., 1., track, window);
                    if share > 0.004 {
                        arc(b, r, 10., 0., share, accent, window);
                    }
                })
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(div().text_size(desktop::fs(34.)).font_weight(FontWeight::BOLD).child(big))
                    .child(div().text_size(desktop::fs(12.5)).text_color(self.muted()).child(small)),
            );
        let chip = |id: &'static str, label: String, value: String, on: bool, grow: bool| {
            div()
                .id(id)
                .h(px(36.))
                .px(px(14.))
                .when(grow, |c| c.flex_1())
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_size(desktop::fs(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(if on { self.accent_container() } else { self.raised() })
                .text_color(if on { self.on_accent_container() } else { self.foreground() })
                .when(!on, |c| c.hover(|c| c.bg(self.highest())))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_sleep(&value, cx)))
        };
        let minutes = timer.minutes().unwrap_or(0);
        let times = [("sleep-15", 15u32), ("sleep-30", 30), ("sleep-45", 45), ("sleep-60", 60), ("sleep-90", 90)];
        let own = minutes > 0 && !times.iter().any(|(_, m)| *m == minutes);
        let fades = [("fade-10", "10 s", 10.), ("fade-60", "1 min", 60.), ("fade-300", "5 min", 300.)];
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .pr(px(34.))
                    .child(div().flex_1().text_size(desktop::fs(17.)).font_weight(FontWeight::BOLD).child("Sleep timer"))
                    .when(timer.is_set(), |r| {
                        r.child(Button::new("sleep-off").ghost().small().label("Turn off").on_click(cx.listener(|this, _, _, cx| this.set_sleep("off", cx))))
                    }),
            )
            .child(ring)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.))
                    .children(times.into_iter().map(|(id, m)| chip(id, format!("{m} min"), m.to_string(), minutes == m, false)))
                    .child(chip("sleep-plus", "+5".into(), "plus".into(), false, false))
                    .child(chip("sleep-less", "\u{2212}5".into(), minutes.saturating_sub(5).max(5).to_string(), false, false))
                    .when(own, |r| r.child(chip("sleep-own", format!("{minutes} min"), minutes.to_string(), true, false))),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(8.))
                    .child(chip("sleep-end", "End of song".into(), "end".into(), choice == "end", true))
                    .child(chip("sleep-queue", "End of queue".into(), "queue".into(), choice == "queue", true)),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(desktop::fs(13.5)).text_color(self.muted()).child("Fade out over"))
                    .child(div().flex().p(px(3.)).rounded_full().bg(self.raised()).children(fades.into_iter().map(|(id, label, seconds)| {
                        let on = (self.settings.sleep_fade - seconds).abs() < 0.5;
                        div()
                            .id(id)
                            .h(px(28.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .cursor_pointer()
                            .text_size(desktop::fs(12.5))
                            .bg(if on { self.accent_container() } else { gpui::transparent_black() })
                            .text_color(if on { self.on_accent_container() } else { self.muted() })
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.sleep_fade = seconds;
                                this.system.sleep.set_fade(seconds);
                                this.save();
                                cx.notify();
                            }))
                    }))),
            )
            .into_any_element()
    }
    /// The bar's button: how many minutes are left, when there are any.
    pub(super) fn sleep_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let set = self.system.sleep.is_set();
        let label = self.sleep_label();
        let left = self.system.sleep.remaining(Instant::now()).map(|d| d.as_secs().div_ceil(60));
        self.control("sleep-timer", "timer", set || matches!(self.modal, Modal::Sleep))
            .when_some(left, |b, minutes| {
                b.child(
                    div()
                        .absolute()
                        .top(px(-5.))
                        .right(px(-6.))
                        .px(px(4.))
                        .rounded_full()
                        .bg(self.accent_container())
                        .text_color(self.on_accent_container())
                        .text_size(desktop::fs(10.))
                        .font_weight(FontWeight::BOLD)
                        .child(minutes.to_string()),
                )
            })
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(if set { format!("Sleep timer: {label}") } else { "Sleep timer".to_owned() }).build(window, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| this.open_sleep(cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::turn_of;

    #[test]
    fn the_dial_turns_up_for_faster() {
        assert_eq!(turn_of(1.), 0.);
        assert_eq!((turn_of(2.), turn_of(0.5)), (0.375, -0.375));
        let turns: Vec<f32> = (50..=200).map(|s| turn_of(s as f32 / 100.)).collect();
        assert!(turns.windows(2).all(|w| w[1] > w[0]));
    }
}
