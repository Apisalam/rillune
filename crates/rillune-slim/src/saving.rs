//! Downloads in the window: the pop-up in the bar, the sheet with everything that can be
//! chosen, and the page that shows what is under way and what is done.

use crate::{App, AppWindow, Choice, Nav, Page, SaveFormat, SaveItem, Saving, View, covers, draw, go, plural, shared};
use rillune_core::{
    audio::Command,
    model::Track,
    render::{self, Options, Shape},
    transfers::{Item, Place, Stage, Transfers},
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

/// How many bars the outline of a song has.
const BARS: usize = 118;

#[derive(Default)]
pub(crate) struct Sheet {
    tracks: Vec<Track>,
    options: Options,
    /// The sounds that can be chosen, and which is.
    shapes: Vec<Shape>,
    shape: usize,
    with_sound: bool,
    /// Which song the outline that is on its way belongs to.
    asked: u64,
    hearing: Option<rillune_core::audio::Audition>,
    /// What the page showed last, so that it is only drawn again when it changed.
    shown: String,
    ring: i32,
}

impl Sheet {
    /// The page is opened: it is drawn whatever it showed before.
    pub(crate) fn fresh(&mut self) {
        self.shown.clear();
        crate::wake();
    }
}

pub(crate) fn place(app: &App) -> Place {
    Place {
        tools: app.tools(),
        folder: rillune_core::download::folder(&app.settings.downloads).join("Rillune"),
        cache: app.data.join("audio-cache"),
        covers: app.data.join("covers"),
        lyrics: app.data.join("lyrics"),
        database: app.data.join("library.sqlite"),
        lyrics_source: app.settings.lyrics_source.clone(),
        quality: rillune_core::source::Quality::from_setting(&app.settings.quality),
        offline: app.settings.offline,
    }
}

fn size(bytes: u64) -> String {
    match bytes as f64 / 1_000_000. {
        m if m >= 1000. => format!("{:.1} GB", m / 1000.),
        m if m >= 100. => format!("{m:.0} MB"),
        m if m >= 10. => format!("{m:.0} MB"),
        m => format!("{m:.1} MB"),
    }
}
fn clock(seconds: f64) -> String {
    let hundredths = (seconds.max(0.) * 100.).round() as u64;
    format!("{}:{:02}.{:02}", hundredths / 6000, hundredths / 100 % 60, hundredths % 100)
}
/// `1:02.5`, `62`, `1:00:02`: seconds.
fn seconds(text: &str) -> Option<f64> {
    let mut out = 0.;
    for part in text.trim().split(':') {
        let n: f64 = part.trim().replace(',', ".").parse().ok().filter(|n: &f64| *n >= 0. && n.is_finite())?;
        out = out * 60. + n;
    }
    Some(out)
}
/// One line for each part: a time, and a name.
fn parts(text: &str) -> Vec<(f64, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (at, name) = line.split_once([' ', '\t']).unwrap_or((line, ""));
            Some((seconds(at.trim_matches(['[', ']', '-']))?, name.trim().trim_start_matches(['-', '\u{2013}']).trim().to_owned()))
        })
        .collect()
}

fn formats(app: &App) -> Vec<SaveFormat> {
    let (tracks, o) = (&app.saving.tracks, &app.saving.options);
    let lossy = tracks.first().is_some_and(|t| !render::lossless(t));
    let mp3 = if o.format.starts_with("mp3") { o.format.as_str() } else { "mp3-320" };
    ["same", "flac", mp3, "aac-256", "opus-160", "wav"]
        .iter()
        .map(|key| {
            let f = render::format(key);
            let all = render::estimate_all(tracks, &Options { format: (*key).into(), sound: sounding(app), ..o.clone() });
            let note = match *key {
                "same" => tracks.first().filter(|_| tracks.len() == 1).map_or_else(
                    || "Nothing changed".to_owned(),
                    |t| if t.codec.is_empty() { "Nothing changed".into() } else { format!("{} {}, nothing changed", t.codec, if t.bitrate > 0 { t.bitrate.to_string() } else { String::new() }).replace(" ,", ",") },
                ),
                "flac" | "wav" if lossy => "Larger, not better: the source is lossy".into(),
                _ => f.note.to_owned(),
            };
            SaveFormat { key: shared(key), name: shared(if key.starts_with("mp3") { "MP3" } else { f.name }), note: shared(&note), size: shared(&if all > 0 { size(all) } else { String::new() }), on: o.format == *key }
        })
        .collect()
}
fn sounding(app: &App) -> Option<Shape> {
    let s = &app.saving;
    if s.with_sound { s.shapes.get(s.shape).cloned() } else { None }
}
/// What is being made, in words, with its size and length.
fn fill(ui: &AppWindow, app: &App) {
    let g = ui.global::<Saving>();
    let s = &app.saving;
    let o = &s.options;
    let one = s.tracks.first().filter(|_| s.tracks.len() == 1);
    g.set_one(one.is_some());
    g.set_title(shared(&one.map_or_else(|| plural(s.tracks.len(), "song"), |t| t.title.clone())));
    g.set_subtitle(shared(&match one {
        Some(t) => format!("{}, {}{}", if t.artist.is_empty() { "Unknown artist" } else { &t.artist }, crate::songs::clock(t.duration), if t.is_local() { String::new() } else { format!(", from {}", rillune_core::provider::current_source(&t.source)) }),
        None => crate::minutes(&s.tracks),
    }));
    let cover = s.tracks.iter().find_map(|t| app.cover_of(t));
    let image = app.covers.borrow_mut().get(cover.as_deref(), if g.get_sheet() { covers::SHEET } else { covers::ROW });
    g.set_has_cover(image.is_some());
    g.set_cover(image.unwrap_or_default());
    g.set_formats(ModelRc::new(VecModel::from(formats(app))));
    g.set_format(shared(&o.format));
    g.set_bitrates(o.format.starts_with("mp3"));
    g.set_plays(one.is_some_and(|t| t.id == app.last_track));
    g.set_with_sound(s.with_sound);
    g.set_shapes(ModelRc::new(VecModel::from(s.shapes.iter().enumerate().map(|(i, p)| Choice { label: shared(&p.name), value: shared(&i.to_string()) }).collect::<Vec<_>>())));
    g.set_shape(s.shape as i32);
    g.set_shape_words(shared(&s.shapes.get(s.shape).map(Shape::words).unwrap_or_default()));
    let duration = one.map_or(0., |t| t.duration);
    let end = if o.to > 0. { o.to } else { duration };
    if duration > 0. {
        g.set_from((o.from / duration) as f32);
        g.set_to((end / duration) as f32);
    }
    g.set_from_text(shared(&clock(o.from)));
    g.set_to_text(shared(&clock(end)));
    g.set_fade_in(shared(&format!("{} s", o.fade_in)));
    g.set_fade_out(shared(&format!("{} s", o.fade_out)));
    g.set_long(shared(&clock(Options { sound: sounding(app), ..o.clone() }.length(duration))));
    g.set_cut(!o.whole(duration));
    g.set_split(o.parts.len() as i32);
    g.set_tags(o.tags);
    g.set_with_cover(o.cover);
    g.set_lyrics(o.lyrics);
    let stem = one.map_or_else(|| o.name.clone(), |t| render::file_stem(t, &o.name));
    g.set_name(shared(&stem));
    g.set_folder(shared(&rillune_core::download::folder_words(&folder(app))));
    let all = render::estimate_all(&s.tracks, &Options { sound: sounding(app), ..o.clone() });
    let saved = s.tracks.iter().filter(|t| render::may(t).is_ok()).count();
    g.set_estimate(shared(&match (saved, s.tracks.len()) {
        (0, _) => s.tracks.first().and_then(|t| render::may(t).err()).unwrap_or("There is nothing to save.").to_owned(),
        (_, 1) if all == 0 => "How large is known once it is here.".to_owned(),
        (a, b) if a < b && all == 0 => format!("{} cannot be saved.", plural(b - a, "song")),
        (_, _) if all == 0 => "How large is known once they are here.".to_owned(),
        (a, b) if a < b => format!("About {}. {} cannot be saved.", size(all), plural(b - a, "song")),
        _ => format!("About {}", size(all)),
    }));
    g.set_may(saved > 0);
    let again = o.touches(duration) || sounding(app).is_some_and(|x| x.words() != "Nothing changed");
    g.set_hint(shared(if o.format == "same" && again { "Cut or changed, it is encoded again in its own format." } else { "Only for your own use." }));
}
fn folder(app: &App) -> PathBuf {
    let chosen = &app.saving.options.folder;
    if rillune_core::download::still_there(chosen) { PathBuf::from(chosen) } else { place(app).folder }
}

/// Make ready to save these songs, as the listener last saved one.
fn begin(app: &mut App, tracks: Vec<Track>) {
    // What a radio brought comes without its length; the library or the player may have it.
    let st = app.engine.state();
    let mut tracks = tracks;
    for t in tracks.iter_mut().filter(|t| t.duration <= 0.) {
        t.duration = match st.queue.current() {
            Some(c) if c.id == t.id => f64::from(st.duration),
            _ => app.store.get(&t.id).ok().flatten().map_or(0., |k| k.duration),
        };
    }
    app.saving.tracks = tracks;
    // A folder that was chosen on another computer, or that has gone, is not kept.
    if !rillune_core::download::still_there(&app.slim.save.folder) {
        app.slim.save.folder.clear();
    }
    app.saving.options = Options { from: 0., to: 0., fade_in: 0., fade_out: 0., parts: Vec::new(), sound: None, ..app.slim.save.clone() };
    app.saving.with_sound = app.slim.save_sound;
    let mut shapes = vec![Shape::now(&app.settings)];
    shapes.extend(rillune_core::model::all_presets(&app.settings).iter().filter(|p| p.name != "Default").map(|p| Shape::preset(p, &app.settings)));
    app.saving.shapes = shapes;
    app.saving.shape = 0;
}

/// The song that plays, in the pop-up by the heart.
fn quick(ui: &AppWindow, app: &mut App) {
    let Some(track) = app.engine.state().queue.current().cloned() else { return };
    let track = app.with_cover(track);
    begin(app, vec![track]);
    fill(ui, app);
    ui.global::<Saving>().set_quick(true);
}

/// The sheet, for one song or many.
pub(crate) fn sheet(ui: &AppWindow, app: &mut App, tracks: Vec<Track>) {
    // Keeping a TIDAL album, playlist or artist leaves out what the listener already owns as
    // well as or better, and takes one edition of each recording — Waves' "skip what you
    // have, fullest edition". A single song the listener chose by hand is always kept.
    let tracks = if tracks.len() > 1 && tracks.iter().all(rillune_core::source::tidal::is_tidal) {
        let kept = rillune_core::better::worth_keeping(tracks.clone());
        if kept.is_empty() {
            ui.global::<Nav>().invoke_say(shared("Every song here is already in your library."));
            return;
        }
        if kept.len() < tracks.len() {
            ui.global::<Nav>().invoke_say(shared(&format!("Keeping {} — the rest you already have.", plural(kept.len(), "song"))));
        }
        kept
    } else {
        tracks
    };
    if tracks.is_empty() {
        return;
    }
    begin(app, tracks);
    opened(ui, app);
}
fn opened(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Saving>();
    g.set_quick(false);
    g.set_parts_open(false);
    g.set_parts(shared(""));
    g.set_peaks(ModelRc::default());
    g.set_keep(false);
    g.set_sheet(true);
    fill(ui, app);
    app.saving.asked += 1;
    let asked = app.saving.asked;
    let Some(track) = app.saving.tracks.first().filter(|t| app.saving.tracks.len() == 1 && render::may(t).is_ok()).cloned() else { return };
    // Its outline, to cut along, and what it is made of.
    let p = place(app);
    app.prefs.away(move || {
        let found = render::recording(&p.tools, &track, &p.cache, p.quality, &|| false, &mut |_, _| {}).and_then(|(t, file)| Ok((t, render::probe(&p.tools.ffmpeg, &file), render::outline(&p.tools.ffmpeg, &file, BARS)?)));
        Box::new(move |ui, app| {
            if app.saving.asked != asked || !ui.global::<Saving>().get_sheet() {
                return;
            }
            let g = ui.global::<Saving>();
            match found {
                Ok((t, probed, peaks)) => {
                    if let Some(mine) = app.saving.tracks.first_mut() {
                        mine.codec = if probed.codec.is_empty() { t.codec } else { probed.codec };
                        mine.bitrate = if t.bitrate > 0 { t.bitrate } else { probed.bitrate };
                        (mine.sample_rate, mine.bit_depth) = (probed.sample_rate, probed.bit_depth);
                        if probed.duration > 0. {
                            mine.duration = probed.duration;
                        }
                    }
                    g.set_peaks(ModelRc::new(VecModel::from(peaks)));
                    fill(ui, app);
                }
                Err(e) => g.set_hint(shared(&e.to_string())),
            }
        })
    });
}

fn start(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Saving>();
    let mut o = app.saving.options.clone();
    o.sound = sounding(app);
    if app.saving.tracks.len() > 1 {
        (o.from, o.to, o.parts) = (0., 0., Vec::new());
    }
    let tracks = std::mem::take(&mut app.saving.tracks);
    let (n, why) = app.transfers.add(&tracks, &o);
    app.saving.hearing = None;
    app.saving.asked += 1;
    if g.get_keep() {
        app.slim.save = Options { from: 0., to: 0., parts: Vec::new(), sound: None, name: if o.name.contains('{') { o.name.clone() } else { render::NAME.into() }, ..o.clone() };
        app.slim.save_sound = app.saving.with_sound;
        app.save();
    } else if app.slim.save.format != o.format {
        // The format is the one thing that stays as it was last chosen.
        app.slim.save.format.clone_from(&o.format);
        app.save();
    }
    g.set_quick(false);
    g.set_sheet(false);
    let text = match (n, why) {
        (0, Some(why)) => why.to_owned(),
        (0, None) => "It is being downloaded already.".into(),
        (1, _) => format!("{} is downloading.", tracks[0].title),
        (n, None) => format!("{} are downloading.", plural(n, "song")),
        (n, Some(_)) => format!("{} are downloading. The others cannot be saved.", plural(n, "song")),
    };
    ui.global::<Nav>().invoke_say(shared(&text));
    if n > 0 {
        ui.global::<Nav>().set_toast_action(shared("Show"));
    }
    look(ui, app);
}

fn item(app: &App, i: &Item) -> SaveItem {
    let image = app.covers.borrow_mut().of(&i.track, covers::ROW);
    let mut what = vec![render::format(&i.options.format).name.to_owned()];
    if let Some(s) = &i.options.sound {
        what.push(if s.name.starts_with("The sound") { "with my sound".into() } else { s.name.clone() });
    }
    if !i.options.parts.is_empty() {
        what.push(plural(i.options.parts.len(), "part"));
    } else if i.options.from > 0. || i.options.to > 0. {
        what.push("cut".into());
    }
    let what = what.join(", ");
    let left = i.left.map(|s| if s >= 60. { format!("{} min left", (s / 60.).ceil()) } else { format!("{} s left", s.ceil().max(1.)) });
    let note = match i.stage {
        Stage::Running => {
            let bytes = (i.bytes.1 > 0 && i.doing == "Fetching").then(|| format!("{:.1} of {}", i.bytes.0 as f64 / 1e6, size(i.bytes.1)));
            [Some(what), Some(i.doing.clone()), bytes, left].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
        }
        Stage::Waiting => format!("{what} \u{b7} waiting"),
        Stage::Paused => format!("{what} \u{b7} paused"),
        Stage::Failed => i.error.clone(),
        Stage::Done if i.files.iter().any(|f| f.is_file()) => format!("{what} \u{b7} {}", size(i.size)),
        Stage::Done => "The file has been moved or deleted.".into(),
    };
    SaveItem {
        id: shared(&i.id.to_string()),
        title: shared(&i.track.title),
        artist: shared(&i.track.artist),
        has_cover: image.is_some(),
        cover: image.unwrap_or_default(),
        stage: match i.stage {
            Stage::Running => 0,
            Stage::Waiting => 1,
            Stage::Paused => 2,
            Stage::Failed => 3,
            Stage::Done => 4,
        },
        done: i.done,
        note: shared(&note),
        here: i.files.iter().any(|f| f.is_file()),
    }
}

/// Draw the page again where it changed, the buttons, and say what is done.
pub(crate) fn look(ui: &AppWindow, app: &mut App) {
    let g = ui.global::<Saving>();
    for (i, well) in app.transfers.news() {
        let n = ui.global::<Nav>();
        if well {
            n.invoke_say(shared(&format!("{} is saved.", i.track.title)));
            n.set_toast_action(shared("Show"));
        } else {
            n.invoke_say(shared(&format!("{} could not be saved. {}", i.track.title, i.error)));
            n.set_toast_action(shared("Show"));
        }
        app.tiles_stale = true;
    }
    if app.saving.hearing.as_ref().is_some_and(|a| a.over()) {
        app.saving.hearing = None;
        g.set_hearing(false);
    }
    let (count, done) = app.transfers.under_way();
    if g.get_count() != count as i32 {
        g.set_count(count as i32);
    }
    let ring = if count == 0 { -1 } else { (done * 50.) as i32 };
    if app.saving.ring != ring {
        app.saving.ring = ring;
        if ring >= 0 {
            let t = ui.global::<crate::Theme>();
            g.set_ring(draw::ring(ring as f32 / 50., t.get_accent(), t.get_highest()));
        }
    }
    // The song that plays: not here, on its way, or on this computer.
    let state = match app.transfers.of(&app.last_track).map(|i| (i.stage, i.files.iter().any(|f| f.is_file()))) {
        Some((Stage::Done, true)) => 2,
        Some((Stage::Running | Stage::Waiting | Stage::Paused, _)) => 1,
        _ => 0,
    };
    if g.get_state() != state {
        g.set_state(state);
    }
    if app.view.page != Page::Downloads {
        return;
    }
    let all = app.transfers.list();
    let filter = g.get_filter();
    let rank = |s: Stage| match s {
        Stage::Running => 0,
        Stage::Waiting | Stage::Paused => 1,
        Stage::Failed => 2,
        Stage::Done => 3,
    };
    let mut rows: Vec<&Item> = all.iter().filter(|i| filter == 0 || rank(i.stage) == filter - 1).collect();
    rows.sort_by_key(|i| rank(i.stage));
    let key = format!("{filter} {:?}", rows.iter().map(|i| (i.id, i.stage, (i.done * 200.) as i32, i.left.map(|l| l as i32), &i.doing)).collect::<Vec<_>>());
    if key == app.saving.shown {
        return;
    }
    app.saving.shown = key;
    let new: Vec<SaveItem> = rows.iter().take(400).map(|i| item(app, i)).collect();
    // Rows that only moved on are changed where they are: the list stays where it was.
    let old = g.get_items();
    if old.row_count() == new.len() && (0..new.len()).all(|r| old.row_data(r).is_some_and(|o| o.id == new[r].id)) && old.as_any().is::<VecModel<SaveItem>>() {
        for (r, i) in new.into_iter().enumerate() {
            old.set_row_data(r, i);
        }
    } else {
        g.set_items(ModelRc::new(VecModel::from(new)));
    }
    let of = |r: i32| all.iter().filter(|i| rank(i.stage) == r).count() as i32;
    g.set_running(of(0));
    g.set_waiting(of(1));
    g.set_failed(of(2));
    g.set_finished(of(3));
    let there: u64 = all.iter().filter(|i| i.stage == Stage::Done).map(|i| i.size).sum();
    g.set_total(shared(&format!("{} \u{b7} {}, {}", rillune_core::download::folder_words(&place(app).folder), plural(of(3) as usize, "song"), size(there))));
}

fn set(ui: &AppWindow, app: &mut App, key: &str, value: &str) {
    let duration = app.saving.tracks.first().map_or(0., |t| t.duration);
    let o = &mut app.saving.options;
    let on = value == "true";
    match key {
        "format" => {
            o.format = value.to_owned();
        }
        "sound" => app.saving.with_sound = on,
        "shape" => {
            app.saving.shape = value.parse().unwrap_or(0);
            app.saving.hearing = None;
        }
        "from" => {
            if let Some(s) = seconds(value) {
                let end = if o.to > 0. { o.to } else { duration };
                o.from = s.min((end - 0.1).max(0.));
            }
        }
        "to" => {
            if let Some(s) = seconds(value) {
                o.to = if duration > 0. && s >= duration - 0.01 { 0. } else { s.max(o.from + 0.1) };
            }
        }
        "fade-in" => o.fade_in = seconds(value.trim_end_matches(['s', ' '])).unwrap_or(o.fade_in).min(60.),
        "fade-out" => o.fade_out = seconds(value.trim_end_matches(['s', ' '])).unwrap_or(o.fade_out).min(60.),
        "whole" => (o.from, o.to) = (0., 0.),
        "here" => {
            let st = app.engine.state();
            if st.queue.current().is_some_and(|t| app.saving.tracks.first().is_some_and(|x| x.id == t.id)) {
                o.from = f64::from(st.position).min((if o.to > 0. { o.to } else { duration } - 0.1).max(0.));
            } else {
                ui.global::<Nav>().invoke_say(shared("That song is not the one that plays."));
            }
        }
        "parts" => o.parts = parts(value),
        "name" => {
            let name = value.trim();
            // What the pattern makes of this song is the pattern, not a name of its own.
            if app.saving.tracks.len() == 1 && render::file_stem(&app.saving.tracks[0], &o.name) != name || app.saving.tracks.len() != 1 {
                o.name = if name.is_empty() { render::NAME.into() } else { name.to_owned() };
            }
        }
        "cover" => o.cover = on,
        "tags" => o.tags = on,
        "lyrics" => o.lyrics = on,
        _ => return,
    }
    fill(ui, app);
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Saving>();
    macro_rules! on {
        ($name:ident, |$ui:ident, $app:ident $(, $arg:ident)*| $body:block) => {{
            let (a, weak) = (app.clone(), ui.as_weak());
            g.$name(move |$($arg),*| {
                let Some($ui) = weak.upgrade() else { return };
                let mut guard = a.borrow_mut();
                let $app: &mut App = &mut guard;
                $body
            });
        }};
    }
    on!(on_open, |ui, app| {
        let g = ui.global::<Saving>();
        if g.get_quick() {
            g.set_quick(false);
        } else if app.transfers.of(&app.last_track).is_some_and(|i| matches!(i.stage, Stage::Running | Stage::Waiting | Stage::Paused)) {
            go(&ui, app, View { page: Page::Downloads, collection: None });
            look(&ui, app);
        } else {
            quick(&ui, app);
        }
    });
    on!(on_more, |ui, app| { opened(&ui, app) });
    on!(on_start, |ui, app| { start(&ui, app) });
    on!(on_set, |ui, app, key, value| { set(&ui, app, key.as_str(), value.as_str()) });
    on!(on_cut_at, |ui, app, left, share| {
        let duration = app.saving.tracks.first().map_or(0., |t| t.duration);
        let at = f64::from(share.clamp(0., 1.)) * duration;
        // Steps of a hundredth of a second, as they are written.
        let at = (at * 100.).round() / 100.;
        set(&ui, app, if left { "from" } else { "to" }, &at.to_string());
    });
    on!(on_choose_folder, |ui, app| {
        let _ = &ui;
        app.prefs.away(move || {
            let chosen = crate::outside::Dialog::new().set_title("Where it is saved").pick_folder();
            Box::new(move |ui, app| {
                if let Some(path) = chosen {
                    app.saving.options.folder = path.display().to_string();
                    fill(ui, app);
                }
            })
        });
    });
    on!(on_hear, |ui, app| {
        let g = ui.global::<Saving>();
        if app.saving.hearing.take().is_some() {
            g.set_hearing(false);
            return;
        }
        let Some(track) = app.saving.tracks.first().cloned() else { return };
        let (p, o, shape, volume) = (place(app), app.saving.options.clone(), sounding(app), app.settings.volume);
        let _ = app.engine.send(Command::Pause);
        g.set_hearing(true);
        app.prefs.away(move || {
            let made = render::recording(&p.tools, &track, &p.cache, p.quality, &|| false, &mut |_, _| {}).and_then(|(_, file)| {
                let speed = shape.as_ref().map_or(1., |s| f64::from(s.speed));
                // Ten seconds of it, from where the cut begins or from where it gets going.
                let from = if o.from > 0. { o.from } else { (track.duration * 0.3).min(60.) };
                let samples: Vec<f32> = render::sound(&p.tools.ffmpeg, &file, 48_000, from, from + 10. * speed, shape.as_ref())?.collect();
                Ok(samples)
            });
            Box::new(move |ui, app| {
                let g = ui.global::<Saving>();
                if !g.get_hearing() {
                    return;
                }
                match made.and_then(|s| rillune_core::audio::Audition::play(s, 48_000, volume)) {
                    Ok(a) => app.saving.hearing = Some(a),
                    Err(e) => {
                        g.set_hearing(false);
                        g.set_hint(shared(&e.to_string()));
                    }
                }
            })
        });
    });
    on!(on_closed, |ui, app| {
        let g = ui.global::<Saving>();
        (app.saving.hearing, app.saving.asked) = (None, app.saving.asked + 1);
        app.saving.tracks.clear();
        g.set_hearing(false);
        g.set_sheet(false);
        g.set_quick(false);
        g.set_peaks(ModelRc::default());
    });
    on!(on_act, |ui, app, id, what| {
        let id: u64 = id.parse().unwrap_or_default();
        let t = app.transfers.clone();
        let found = t.list().into_iter().find(|i| i.id == id);
        match what.as_str() {
            "pause" => t.pause(Some(id)),
            "go" => t.go_on(Some(id)),
            "again" => t.again(Some(id)),
            "remove" => t.remove(id),
            "play" => {
                if let Some(track) = found.and_then(|i| i.files.first().and_then(|f| Track::local(f).ok())) {
                    let _ = app.engine.send(Command::Choose(vec![track], 0));
                }
            }
            "show" => {
                if let Some(f) = found.and_then(|i| i.files.first().cloned()) {
                    reveal(&f);
                }
            }
            _ => {}
        }
        look(&ui, app);
    });
    on!(on_all, |ui, app, what| {
        let t: Transfers = app.transfers.clone();
        match what.as_str() {
            "pause" => t.pause(None),
            "go" => t.go_on(None),
            "again" => t.again(None),
            "clear" => t.forget_finished(),
            "folder" => {
                let folder = place(app).folder;
                let _ = std::fs::create_dir_all(&folder);
                crate::outside::open(folder);
            }
            _ => {}
        }
        look(&ui, app);
    });
    on!(on_set_filter, |ui, app, i| {
        ui.global::<Saving>().set_filter(i);
        app.saving.shown.clear();
        look(&ui, app);
    });
}

/// A file in the system's own window, marked.
fn reveal(file: &std::path::Path) {
    if crate::outside::quiet() {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("explorer.exe");
        // Explorer reads its own line: the quotes have to be where it wants them.
        c.raw_arg(format!("/select,\"{}\"", file.display().to_string().trim_start_matches(r"\\?\")));
        let _ = c.spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(file).spawn();
    #[cfg(all(not(windows), not(target_os = "macos")))]
    if let Some(dir) = file.parent() {
        crate::outside::open(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_people_write_them() {
        for (text, s) in [("1:02.5", 62.5), ("62", 62.), ("0:00.04", 0.04), ("1:00:02", 3602.), (" 2,5 ", 2.5)] {
            assert_eq!(seconds(text), Some(s), "{text}");
        }
        for text in ["", "x", "1:-2", "-3"] {
            assert_eq!(seconds(text), None, "{text}");
        }
        assert_eq!(clock(62.5), "1:02.50");
        assert_eq!(seconds(&clock(3723.45)), Some(3723.45));
    }

    #[test]
    fn parts_are_a_time_and_a_name() {
        let p = parts("0:00 Intro\n\n[0:41] - Lantern Hill\n3:12\nnot a time\n");
        assert_eq!(p, [(0., "Intro".to_owned()), (41., "Lantern Hill".into()), (192., String::new())]);
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!([size(4_300_000), size(27_000_000), size(1_200_000_000)], ["4.3 MB", "27 MB", "1.2 GB"]);
    }
}
