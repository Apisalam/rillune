//! The Sound Lab and the sleep timer's card: what the listener does to them, and what they
//! show. The sounds themselves are the core's.

use crate::{App, AppWindow, PresetCard, Sleep, Sound, Theme, desk, draw, shared, wake};
use rillune_core::{
    audio::Command,
    dsp,
    model::{Preset, Settings, built_in_presets, semitones},
    spectrum::{self, BINS},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc};

const BARS: usize = 48;

#[derive(Default)]
pub(crate) struct Lab {
    /// The sheet is open: the bars behind the curve follow the music.
    pub open: bool,
    /// The song is heard untouched, to compare.
    without: bool,
    bars: [f32; 32],
    more: [f32; 16],
    drawn: Option<([f32; 10], f32, u32)>,
}
impl Lab {
    fn bar(&mut self, i: usize) -> &mut f32 {
        if i < 32 { &mut self.bars[i] } else { &mut self.more[i - 32] }
    }
}

fn heard(app: &App) -> Settings {
    let mut s = app.settings.clone();
    if app.sound.without {
        s.reset_sound();
        s.normalize = false;
    }
    s
}
fn apply(app: &App) {
    let _ = app.engine.send(Command::Settings(heard(app)));
}

fn presets(s: &Settings) -> Vec<(Preset, bool)> {
    built_in_presets().into_iter().map(|p| (p, false)).chain(s.presets.iter().cloned().map(|p| (p, true))).collect()
}

/// Everything the sheet shows, as the settings have it.
pub(crate) fn fill(ui: &AppWindow, app: &App) {
    let g = ui.global::<Sound>();
    let t = ui.global::<Theme>();
    let s = &app.settings;
    let eq = g.get_eq();
    if eq.row_count() == s.eq.len() {
        for (i, gain) in s.eq.iter().enumerate() {
            if eq.row_data(i) != Some(*gain) {
                eq.set_row_data(i, *gain);
            }
        }
    } else {
        g.set_eq(ModelRc::new(VecModel::from(s.eq.to_vec())));
    }
    let ranges: Vec<f32> = s.ranges.iter().flatten().copied().collect();
    let shown = g.get_ranges();
    if shown.row_count() == ranges.len() {
        for (i, v) in ranges.into_iter().enumerate() {
            if shown.row_data(i) != Some(v) {
                shown.set_row_data(i, v);
            }
        }
    } else {
        g.set_ranges(ModelRc::new(VecModel::from(ranges)));
    }
    g.set_speed(s.speed);
    g.set_speed_note(shared(&if s.linked() {
        let st = semitones(s.speed);
        if st.abs() < 0.05 { "Normal".to_owned() } else { format!("{st:+.1} semitones") }
    } else {
        "Pitch kept".into()
    }));
    g.set_pitch(s.pitch);
    g.set_link(s.linked());
    g.set_reverb(s.reverb);
    g.set_echo(s.echo);
    g.set_distortion(s.distortion);
    g.set_preamp(s.preamp);
    g.set_crossfade(s.crossfade);
    g.set_even(s.normalize);
    g.set_without(app.sound.without);
    if g.get_bars().row_count() != BARS {
        g.set_bars(ModelRc::new(VecModel::from(vec![0f32; BARS])));
    }
    // The pictures cost something to draw, and are only looked at while the sheet is open.
    if !g.get_shown() {
        return;
    }
    let accent = t.get_accent();
    g.set_curve(draw::curve(&s.eq, accent));
    g.set_dial(draw::dial(s.speed, accent, t.get_border(), t.get_raised(), t.get_border()));
    let cards: Vec<PresetCard> = presets(s)
        .into_iter()
        .map(|(p, own)| {
            let on = !app.sound.without && s.sounds_like(&p);
            PresetCard {
                name: shared(&p.name),
                curve: draw::small_curve(&p.eq, p.speed, if on { t.get_on_accent_container() } else { t.get_muted() }),
                on,
                own,
            }
        })
        .collect();
    g.set_cards(ModelRc::new(VecModel::from(cards)));
}

/// Speed and pitch held together are one control seen two ways.
pub(crate) fn set(s: &mut Settings, key: &str, value: f32) {
    match key {
        "speed" => s.set_speed(value),
        "pitch" => s.set_pitch(value),
        "link" => s.set_linked(value > 0.5),
        "normalize" => s.normalize = value > 0.5,
        "preamp" => s.preamp = if value.abs() < 0.4 { 0. } else { value.clamp(-12., 12.).round() },
        "reverb" => s.reverb = value.clamp(0., 1.),
        "echo" => s.echo = value.clamp(0., 1.),
        "distortion" => s.distortion = value.clamp(0., 1.),
        "crossfade" => s.crossfade = value.clamp(0., 12.).round(),
        _ => {
            if let Some(gain) = key.strip_prefix("eq").and_then(|i| i.parse::<usize>().ok()).and_then(|i| s.eq.get_mut(i)) {
                *gain = if value.abs() < 0.4 { 0. } else { (value.clamp(-12., 12.) * 2.).round() / 2. };
            }
        }
    }
}

/// With every look: what plays goes behind the curve, and the timer counts down.
pub(crate) fn follow(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Sound>();
    let open = g.get_shown();
    if open != app.sound.open {
        app.sound.open = open;
        if open {
            app.sound.drawn = None;
            fill(ui, app);
        } else {
            g.set_lit(-1);
            g.set_naming(SharedString::default());
            if app.sound.without {
                app.sound.without = false;
                apply(app);
            }
        }
    }
    if ui.global::<Sleep>().get_shown() {
        desk::show_sleep(ui, app);
    }
    if !open {
        return;
    }
    spectrum::watch();
    let levels = app.engine.levels();
    let bars = g.get_bars();
    for i in 0..BARS {
        // Bins are even in hertz and ears are not: each bar takes a wider slice.
        let edge = |i: usize| (((BINS as f32).powf(i as f32 / BARS as f32) - 1.) as usize).min(BINS - 1);
        let (from, to) = (edge(i), edge(i + 1).max(edge(i) + 1).min(BINS));
        let now = f32::from(levels.bins[from..to].iter().copied().max().unwrap_or(0)) / 255.;
        let bar = app.sound.bar(i);
        let next = if now > *bar { *bar + (now - *bar) * 0.6 } else { *bar * 0.82 };
        if (next - *bar).abs() > 0.004 {
            *bar = next;
            bars.set_row_data(i, next);
        }
    }
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Sound>();
    let on = |f: fn(&AppWindow, &mut App)| {
        let (a, weak) = (app.clone(), ui.as_weak());
        move || {
            if let Some(ui) = weak.upgrade() {
                f(&ui, &mut a.borrow_mut());
            }
        }
    };
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_set(move |key, value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        set(&mut app.settings, key.as_str(), value);
        app.sound.without = false;
        apply(&app);
        fill(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_set_range(move |which, low, high| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if let Some(range) = app.settings.ranges.get_mut(which.max(0) as usize) {
            *range = dsp::tidy_range([low, high]);
        }
        app.sound.without = false;
        apply(&app);
        fill(&ui, &app);
    });
    g.on_keep(on(|_, app| app.save()));
    g.on_reset(on(|ui, app| {
        app.settings.reset_sound();
        app.settings.crossfade = 0.;
        app.sound.without = false;
        apply(app);
        app.save();
        fill(ui, app);
    }));
    g.on_save_preset(on(|ui, app| {
        let mut n = app.settings.presets.len() + 1;
        while app.settings.presets.iter().any(|p| p.name == format!("My sound {n}")) {
            n += 1;
        }
        let name = format!("My sound {n}");
        let preset = app.settings.as_preset(&name);
        app.settings.presets.push(preset);
        app.save();
        ui.global::<Sound>().set_naming(shared(&name));
        fill(ui, app);
    }));
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_rename(move |new| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let g = ui.global::<Sound>();
        let old = g.get_naming();
        let new: String = new.trim().chars().take(40).collect();
        let taken = app.settings.presets.iter().any(|p| p.name == new && p.name != old.as_str());
        if !new.is_empty()
            && !taken
            && let Some(p) = app.settings.presets.iter_mut().find(|p| p.name == old.as_str())
        {
            p.name = new;
        }
        g.set_naming(SharedString::default());
        app.save();
        fill(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_use_preset(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        if let Some((p, _)) = presets(&app.settings).get(i.max(0) as usize) {
            app.settings.apply_preset(p);
            app.sound.without = false;
            apply(&app);
            app.save();
        }
        fill(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_remove_preset(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let own = (i.max(0) as usize).checked_sub(built_in_presets().len());
        if let Some(i) = own.filter(|i| *i < app.settings.presets.len()) {
            app.settings.presets.remove(i);
            app.save();
        }
        fill(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_compare(move |without| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.sound.without = without;
        apply(&app);
        fill(&ui, &app);
    });
    let g = ui.global::<Sleep>();
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_set(move |choice| {
        let Some(ui) = weak.upgrade() else { return };
        desk::set_sleep(&ui, &mut a.borrow_mut(), choice.as_str());
        wake();
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_set_fade(move |seconds| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.settings.sleep_fade = f64::from(seconds);
        app.desk.sleep.set_fade(f64::from(seconds));
        app.save();
        desk::show_sleep(&ui, &app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_curve_goes_by_halves_and_holds_in_the_middle() {
        let mut s = Settings::default();
        set(&mut s, "eq3", 3.3);
        set(&mut s, "eq4", 0.3);
        set(&mut s, "eq9", 40.);
        assert_eq!((s.eq[3], s.eq[4], s.eq[9]), (3.5, 0., 12.));
        set(&mut s, "eq77", 3.);
        set(&mut s, "nonsense", 3.);
        set(&mut s, "speed", 1.25);
        assert!(s.linked() && s.pitch > 3.8, "one control");
    }
}
