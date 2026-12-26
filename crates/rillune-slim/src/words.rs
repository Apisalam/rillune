//! What is done with the words of a song beside showing them: their translation, how far
//! they are moved, how the full page sets them, the bars under them, and a file of one's own.

use crate::{App, AppWindow, Line, Nav, Page, Player, shared, wake};
use rillune_core::{
    lyrics::{self, Lyrics, translate},
    spectrum::{self, BINS},
    theme,
    work::Ticket,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};

const BARS: usize = 28;

#[derive(Default)]
pub(crate) struct Words {
    /// The translation is asked for, or shown.
    pub translated: bool,
    asking: String,
    /// The bars under the full page.
    bars: [f32; BARS],
    pub dancing: bool,
    beat: bool,
}

/// The full page's setting of the words, as the settings have it.
pub(crate) fn style(ui: &AppWindow, app: &App) {
    let p = ui.global::<Player>();
    let s = &app.settings;
    p.set_words_font(shared(crate::words_font(&app.slim.words_font)));
    p.set_words_size(s.karaoke_size);
    p.set_words_weight(s.karaoke_weight as i32);
    p.set_words_gap(s.karaoke_gap);
    p.set_words_align(shared(&s.karaoke_align));
    p.set_words_anim(shared(&s.karaoke_anim));
    p.set_words_dim(theme::karaoke_dim(&s.karaoke_anim));
    p.set_viz(s.karaoke_visualizer);
    p.set_viz_words(s.karaoke_visualizer_lyrics);
    p.set_viz_opacity(s.karaoke_visualizer_opacity as f32);
    offset(ui, app);
}

/// How far this song's words are moved.
pub(crate) fn offset(ui: &AppWindow, app: &App) {
    let id = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
    let moved = app.settings.offset_for(&id);
    let p = ui.global::<Player>();
    p.set_moved(if moved.abs() > 0.05 { moved as f32 } else { 0. });
    p.set_moved_label(shared(&if moved.abs() > 0.05 { format!("{moved:+.1} s").replace('-', "\u{2212}") } else { "In time".into() }));
}

/// Lines with their translation under them, when there is one.
pub(crate) fn lines(app: &App, translation: Option<&[String]>) -> ModelRc<Line> {
    let lines: Vec<Line> = app
        .lyrics
        .lines
        .iter()
        .take(400)
        .enumerate()
        .map(|(i, (_, text))| Line {
            text: shared(text.trim()),
            second: shared(translation.and_then(|t| t.get(i)).map_or("", |t| t.trim())),
            index: i as i32,
        })
        .collect();
    ModelRc::new(VecModel::from(lines))
}

/// Another song: its words are not translated yet.
pub(crate) fn fresh(ui: &AppWindow, app: &mut App) {
    app.words.asking.clear();
    ui.global::<Player>().set_translating(false);
    ui.global::<Player>().set_translated(app.words.translated);
    offset(ui, app);
}

/// Ask for the translation, if it is wanted and there are words.
pub(crate) fn ask(ui: &AppWindow, app: &mut App) {
    let id = app.lyric_for.clone();
    if !app.words.translated || app.lyrics.lines.is_empty() || app.words.asking == id {
        return;
    }
    app.words.asking = id.clone();
    ui.global::<Player>().set_translating(true);
    let (to, key) = (app.settings.translate_to.clone(), app.settings.deepl_key.clone());
    let text: Vec<String> = app.lyrics.lines.iter().map(|(_, t)| t.clone()).collect();
    app.prefs.away(move || {
        let answer = translate::translate(&text, &to, &key, &Ticket::detached()).map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            // Another song is on by now.
            if app.lyric_for != id {
                return;
            }
            let p = ui.global::<Player>();
            p.set_translating(false);
            let mut off = |text: String| {
                app.words.translated = false;
                app.words.asking.clear();
                p.set_translated(false);
                ui.global::<Nav>().invoke_say(shared(&text));
            };
            match answer {
                Ok(t) if t.same_language(&to) => off(format!("These lyrics are already in {}.", translate::language_name(&to))),
                Ok(t) => {
                    if !t.note.is_empty() {
                        ui.global::<Nav>().invoke_say(shared(&t.note));
                    }
                    p.set_lines(lines(app, Some(&t.lines)));
                }
                Err(e) => off(e),
            }
        })
    });
}

/// With every look: the bars under the full page follow the music.
pub(crate) fn follow(ui: &AppWindow, app: &mut App) {
    let p = ui.global::<Player>();
    let s = &app.settings;
    let full = ui.global::<Nav>().get_page() == Page::Lyrics;
    // Columns has its own, and no use for these.
    if app.columns.on && !full {
        app.words.dancing = false;
        return;
    }
    // Beside a page they are the three in the row that plays.
    let on = (if full { s.karaoke_visualizer && (s.karaoke_visualizer_lyrics || app.lyrics.lines.is_empty()) } else { !app.slim.plain && !s.reduced_motion })
        && std::env::var_os("RILLUNE_NO_BARS").is_none();
    let still = app.words.bars.iter().all(|b| *b < 0.01);
    app.words.dancing = on && (app.engine.state().playing || !still);
    if !on || !app.words.dancing && still {
        return;
    }
    spectrum::watch();
    // They are small there, and half as often is often enough.
    app.words.beat = !app.words.beat;
    if !full && app.words.beat {
        return;
    }
    let levels = app.engine.levels();
    let bars = p.get_bars();
    if bars.row_count() != BARS {
        p.set_bars(ModelRc::new(VecModel::from(vec![0f32; BARS])));
        return;
    }
    for (i, bar) in app.words.bars.iter_mut().enumerate() {
        let edge = |i: usize| (((BINS as f32).powf(i as f32 / BARS as f32) - 1.) as usize).min(BINS - 1);
        let (from, to) = (edge(i), edge(i + 1).max(edge(i) + 1).min(BINS));
        let now = (f32::from(levels.bins[from..to].iter().copied().max().unwrap_or(0)) / 255.).powf(1.3);
        let next = if now > *bar { *bar + (now - *bar) * 0.55 } else { *bar * 0.84 };
        if (next - *bar).abs() > 0.004 {
            *bar = next;
            bars.set_row_data(i, next);
        }
    }
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let p = ui.global::<Player>();
    let (a, weak) = (app.clone(), ui.as_weak());
    p.on_translate(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.words.translated = !app.words.translated;
        app.words.asking.clear();
        let p = ui.global::<Player>();
        p.set_translated(app.words.translated);
        if app.words.translated {
            ask(&ui, &mut app);
        } else {
            p.set_translating(false);
            p.set_lines(lines(&app, None));
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    p.on_lyrics_offset(move |by| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let id = app.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
        if by == 0. {
            // Back in time: this song's own, and the one for every song.
            app.settings.lyrics_offsets.remove(&id);
            app.settings.lyrics_offset = 0.;
        } else {
            app.settings.nudge_lyrics(&id, f64::from(by));
        }
        app.save();
        offset(&ui, &app);
        wake();
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    p.on_words_set(move |key, value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let number: f32 = value.parse().unwrap_or(0.);
        let s = &mut app.settings;
        match key.as_str() {
            "size" => s.karaoke_size = (number / theme::KARAOKE_SIZE_STEP).round() * theme::KARAOKE_SIZE_STEP,
            "weight" => s.karaoke_weight = (number / 100.).round() * 100.,
            "gap" => s.karaoke_gap = number.round(),
            "align" => s.karaoke_align = value.as_str().into(),
            "anim" => s.karaoke_anim = value.as_str().into(),
            "viz" => s.karaoke_visualizer = value == "On",
            "viz-words" => s.karaoke_visualizer_lyrics = value == "On",
            _ => s.karaoke_visualizer_opacity = number.round() as i32,
        }
        s.karaoke_size = s.karaoke_size.clamp(theme::KARAOKE_SIZE_MIN, theme::KARAOKE_SIZE_MAX);
        s.karaoke_weight = s.karaoke_weight.clamp(theme::KARAOKE_WEIGHT_MIN, theme::KARAOKE_WEIGHT_MAX);
        s.karaoke_gap = s.karaoke_gap.clamp(theme::KARAOKE_GAP_MIN, theme::KARAOKE_GAP_MAX);
        s.karaoke_visualizer_opacity = s.karaoke_visualizer_opacity.clamp(5, 100);
        app.save();
        style(&ui, &app);
    });
    let a = app.clone();
    p.on_import_lyrics(move || {
        let app = a.borrow();
        let Some(track) = app.engine.state().queue.current().cloned() else { return };
        let dir = app.data.join("lyrics");
        app.prefs.away(move || {
            let chosen = crate::outside::Dialog::new().set_title("Lyrics for this song").add_filter("Lyrics", &["lrc", "txt"]).pick_file();
            let answer = chosen.map(|path| {
                Lyrics::local(&path).and_then(|l| lyrics::save_custom(&track, &l, &dir).map(|()| l)).map_err(|e| e.to_string())
            });
            let id = track.id.clone();
            Box::new(move |ui, app| match answer {
                Some(Ok(mut l)) if app.lyric_for == id => {
                    l.estimate_words(track.duration);
                    app.lyrics = l;
                    app.lyric_shown = None;
                }
                Some(Err(e)) => ui.global::<Nav>().invoke_say(shared(&e)),
                _ => {}
            })
        });
    });
}
