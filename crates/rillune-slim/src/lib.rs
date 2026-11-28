//! Rillune's lean edition: the same player as the full app, drawn with Slint.
//!
//! It serves performance mode on the desktop and, in its phone layout, the Android
//! app. This first cut is the spike that decides whether Slint meets the memory
//! target: the shell, a song list with covers, the play bar, now playing and the
//! lyric sweep, on the real engine and library.

use rillune_core::{
    audio::{Command, Engine, State},
    lyrics::Lyrics,
    model::{Queue, Settings, Track},
    store::{self, Store},
};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::Duration};

slint::slint! {
    import { ListView, Slider } from "std-widgets.slint";

    export struct Song {
        title: string,
        artist: string,
        length: string,
        cover: image,
        has-cover: bool,
        playing: bool,
    }

    export struct Line {
        text: string,
        state: int, // 0 ahead, 1 sung, 2 singing
    }

    component Icon inherits Rectangle {
        in property <string> glyph;
        in property <color> ink: #e8e8e8;
        callback clicked;
        width: 36px; height: 36px; border-radius: 18px;
        background: area.has-hover ? #ffffff14 : transparent;
        Text { text: root.glyph; color: root.ink; font-size: 16px; horizontal-alignment: center; vertical-alignment: center; }
        area := TouchArea { clicked => { root.clicked(); } }
    }

    component NavItem inherits Rectangle {
        in property <string> label;
        in property <bool> selected;
        callback clicked;
        height: 40px; border-radius: 8px;
        background: selected ? #ffffff1a : area.has-hover ? #ffffff0d : transparent;
        Text { x: 14px; text: root.label; color: selected ? #ffffff : #b3b3b3; font-size: 14px; font-weight: 600; vertical-alignment: center; }
        area := TouchArea { clicked => { root.clicked(); } }
    }

    export component SlimWindow inherits Window {
        title: "Rillune";
        preferred-width: 1180px;
        preferred-height: 760px;
        background: #121212;
        default-font-size: 14px;

        in property <[Song]> songs;
        in property <string> now-title: "Nothing playing";
        in property <string> now-artist;
        in property <image> now-cover;
        in property <bool> now-has-cover;
        in property <bool> playing;
        in property <float> progress;     // 0..1
        in property <string> elapsed: "0:00";
        in property <string> total: "0:00";
        in-out property <float> volume: 0.5;
        in property <color> accent: #b69df8;
        in property <[Line]> lyric-lines;
        in property <float> sweep;        // 0..1 through the sung line
        in property <int> page;           // 0 home, 1 library, 2 liked

        callback play(int);
        callback toggle();
        callback next();
        callback previous();
        callback seek(float);
        callback set-volume(float);
        callback navigate(int);

        HorizontalLayout {
            padding: 8px; spacing: 8px;

            // Sidebar
            Rectangle {
                width: 240px; border-radius: 10px; background: #181818;
                VerticalLayout {
                    padding: 12px; spacing: 4px; alignment: start;
                    Text { text: "Rillune"; color: white; font-size: 20px; font-weight: 800; }
                    Rectangle { height: 12px; }
                    NavItem { label: "Home"; selected: root.page == 0; clicked => { root.navigate(0); } }
                    NavItem { label: "Your Library"; selected: root.page == 1; clicked => { root.navigate(1); } }
                    NavItem { label: "Liked Songs"; selected: root.page == 2; clicked => { root.navigate(2); } }
                }
            }

            // Main column
            VerticalLayout {
                spacing: 8px;
                Rectangle {
                    border-radius: 10px;
                    background: @linear-gradient(180deg, root.accent.with-alpha(0.25) 0%, #181818 40%);
                    VerticalLayout {
                        padding: 16px; spacing: 10px;
                        Text { text: root.page == 0 ? "Recently played" : root.page == 1 ? "Your Library" : "Liked Songs"; color: white; font-size: 28px; font-weight: 800; }
                        ListView {
                            for song[i] in root.songs : Rectangle {
                                height: 56px; border-radius: 6px;
                                background: row.has-hover ? #ffffff10 : transparent;
                                HorizontalLayout {
                                    padding-left: 8px; padding-right: 12px; spacing: 12px; alignment: stretch;
                                    Rectangle {
                                        width: 44px; height: 44px; y: 6px; border-radius: 4px; background: #282828; clip: true;
                                        if song.has-cover : Image { source: song.cover; width: 44px; height: 44px; image-fit: cover; }
                                    }
                                    VerticalLayout {
                                        alignment: center;
                                        Text { text: song.title; color: song.playing ? root.accent : white; font-size: 15px; overflow: elide; }
                                        Text { text: song.artist; color: #b3b3b3; font-size: 13px; overflow: elide; }
                                    }
                                    Text { text: song.length; color: #b3b3b3; vertical-alignment: center; horizontal-stretch: 0; }
                                }
                                row := TouchArea { double-clicked => { root.play(i); } }
                            }
                        }
                    }
                }

                // Play bar
                Rectangle {
                    height: 84px; border-radius: 10px; background: #181818;
                    HorizontalLayout {
                        padding: 12px; spacing: 14px;
                        Rectangle {
                            width: 60px; height: 60px; border-radius: 6px; background: #282828; clip: true;
                            if root.now-has-cover : Image { source: root.now-cover; width: 60px; height: 60px; image-fit: cover; }
                        }
                        VerticalLayout {
                            width: 220px; alignment: center;
                            Text { text: root.now-title; color: white; font-weight: 700; overflow: elide; }
                            Text { text: root.now-artist; color: #b3b3b3; font-size: 12px; overflow: elide; }
                        }
                        VerticalLayout {
                            alignment: center; spacing: 4px;
                            HorizontalLayout {
                                alignment: center; spacing: 10px;
                                Icon { glyph: "⏮"; clicked => { root.previous(); } }
                                Rectangle {
                                    width: 40px; height: 40px; border-radius: 20px; background: white;
                                    Text { text: root.playing ? "⏸" : "▶"; color: black; font-size: 16px; horizontal-alignment: center; vertical-alignment: center; }
                                    TouchArea { clicked => { root.toggle(); } }
                                }
                                Icon { glyph: "⏭"; clicked => { root.next(); } }
                            }
                            HorizontalLayout {
                                spacing: 8px;
                                Text { text: root.elapsed; color: #b3b3b3; font-size: 11px; vertical-alignment: center; }
                                Slider { minimum: 0; maximum: 1; value: root.progress; released(v) => { root.seek(v); } }
                                Text { text: root.total; color: #b3b3b3; font-size: 11px; vertical-alignment: center; }
                            }
                        }
                        HorizontalLayout {
                            width: 160px; alignment: center;
                            Slider { minimum: 0; maximum: 1; value <=> root.volume; changed(v) => { root.set-volume(v); } }
                        }
                    }
                }
            }

            // Now playing panel with lyrics
            Rectangle {
                width: 320px; border-radius: 10px; background: #181818; clip: true;
                VerticalLayout {
                    padding: 16px; spacing: 12px;
                    Rectangle {
                        height: 288px; border-radius: 8px; background: #282828; clip: true;
                        if root.now-has-cover : Image { source: root.now-cover; width: parent.width; height: parent.height; image-fit: cover; }
                    }
                    Text { text: root.now-title; color: white; font-size: 18px; font-weight: 800; overflow: elide; }
                    Text { text: root.now-artist; color: #b3b3b3; overflow: elide; }
                    VerticalLayout {
                        spacing: 10px;
                        for line in root.lyric-lines : Rectangle {
                            height: label.preferred-height;
                            label := Text {
                                width: parent.width;
                                text: line.text; wrap: word-wrap; font-size: 20px; font-weight: 800;
                                color: line.state == 1 ? #ffffff : #ffffff55;
                            }
                            // The line being sung fills from the left as it is sung.
                            if line.state == 2 : Rectangle {
                                x: 0; y: 0; width: parent.width * root.sweep; height: parent.height; clip: true;
                                Text {
                                    x: 0; width: label.width;
                                    text: line.text; wrap: word-wrap; font-size: 20px; font-weight: 800; color: white;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn clock(seconds: f32) -> String {
    let s = seconds.max(0.) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Covers decoded once at the small size and kept while the list shows them.
struct Covers {
    cache: HashMap<PathBuf, Image>,
}
impl Covers {
    fn get(&mut self, path: &std::path::Path) -> Option<Image> {
        if let Some(i) = self.cache.get(path) {
            return Some(i.clone());
        }
        let small = rillune_core::library::small_cover(path);
        let file = if small.is_file() { small } else { path.to_path_buf() };
        let img = image::open(&file).ok()?.thumbnail(96, 96).to_rgba8();
        let (w, h) = img.dimensions();
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(img.as_raw(), w, h);
        let image = Image::from_rgba8(buffer);
        if self.cache.len() > 200 {
            self.cache.clear();
        }
        self.cache.insert(path.to_path_buf(), image.clone());
        Some(image)
    }
}

struct App {
    engine: Engine,
    store: Store,
    settings: Settings,
    rows: Vec<Track>,
    covers: Covers,
    lyrics: Lyrics,
    lyric_for: String,
    /// The line the lyric list was last built around, so it is rebuilt (and the
    /// window redrawn) only when the sung line moves on.
    lyric_shown: Option<Option<usize>>,
    lyric_path: PathBuf,
    /// Discord Rich Presence, the same as from the full player.
    discord: rillune_core::integrations::discord::Discord,
}

fn song(t: &Track, playing: bool, covers: &mut Covers) -> Song {
    let cover = t.cover.as_deref().and_then(|p| covers.get(p));
    Song {
        title: SharedString::from(t.title.as_str()),
        artist: SharedString::from(t.artist.as_str()),
        length: clock(t.duration as f32).into(),
        has_cover: cover.is_some(),
        cover: cover.unwrap_or_default(),
        playing,
    }
}

fn refresh(ui: &SlimWindow, app: &mut App, st: &State) {
    let current = st.queue.current().map(|t| t.id.clone());
    let songs: Vec<Song> = app
        .rows
        .iter()
        .map(|t| song(t, current.as_deref() == Some(t.id.as_str()), &mut app.covers))
        .collect();
    ui.set_songs(ModelRc::new(VecModel::from(songs)));
}

fn tick(ui: &SlimWindow, app: &mut App, last_track: &mut String) {
    let st = app.engine.state();
    let song = st.queue.current().map(|t| {
        let mut song = rillune_core::integrations::NowPlaying::from_track(t, f64::from(st.position), st.playing);
        if st.duration > 0. {
            song.duration = f64::from(st.duration);
        }
        song
    });
    app.discord.update(song.as_ref());
    ui.set_playing(st.playing);
    ui.set_elapsed(clock(st.position).into());
    ui.set_total(clock(st.duration).into());
    ui.set_progress(if st.duration > 0. { (st.position / st.duration).clamp(0., 1.) } else { 0. });
    let Some(track) = st.queue.current().cloned() else { return };
    if &track.id != last_track {
        *last_track = track.id.clone();
        ui.set_now_title(track.title.clone().into());
        ui.set_now_artist(track.artist.clone().into());
        let cover = track.cover.as_deref().and_then(|p| app.covers.get(p));
        ui.set_now_has_cover(cover.is_some());
        ui.set_now_cover(cover.unwrap_or_default());
        refresh(ui, app, &st);
    }
    // Lyrics: fetched once per song, from the cache the full player fills.
    if app.lyric_for != track.id {
        app.lyric_for = track.id.clone();
        app.lyrics = rillune_core::lyrics::fetch(
            &track,
            &app.lyric_path,
            &app.settings.lyrics_source,
            &rillune_core::work::Ticket::detached(),
        )
        .unwrap_or_default();
        app.lyrics.estimate_words(track.duration);
        app.lyric_shown = None;
    }
    let now = f64::from(st.position) + app.settings.lyrics_offset;
    let active = app.lyrics.active(now);
    if app.lyric_shown != Some(active) {
        app.lyric_shown = Some(active);
        show_lines(ui, app, active);
    }
    let sweep = active
        .and_then(|a| {
            let start = app.lyrics.lines[a].0;
            let end = app.lyrics.lines.get(a + 1).map_or(start + 4., |l| l.0).min(start + 6.);
            (end > start).then(|| ((now - start) / (end - start)).clamp(0., 1.) as f32)
        })
        .unwrap_or(0.);
    ui.set_sweep(sweep);
}

fn show_lines(ui: &SlimWindow, app: &App, active: Option<usize>) {
    let first = active.unwrap_or(0).saturating_sub(1);
    let lines: Vec<Line> = app
        .lyrics
        .lines
        .iter()
        .enumerate()
        .skip(first)
        .take(7)
        .map(|(i, (_, text))| Line {
            text: text.trim().into(),
            state: match active {
                Some(a) if i == a => 2,
                Some(a) if i < a => 1,
                _ => 0,
            },
        })
        .collect();
    ui.set_lyric_lines(ModelRc::new(VecModel::from(lines)));
}

/// Run the lean edition until its window closes.
pub fn run() -> anyhow::Result<()> {
    let data = store::data_dir();
    std::fs::create_dir_all(&data)?;
    let store = Store::open(&data.join("library.sqlite"))?;
    let settings: Settings = store.state("settings").unwrap_or_default();
    let mut queue: Queue = store.state("queue").unwrap_or_default();
    queue.tracks.truncate(5000);
    queue.current = queue.current.filter(|i| *i < queue.tracks.len());
    let engine = Engine::new(settings.clone(), queue, data.join("audio-cache"));
    let rows = store.history().unwrap_or_default();
    let mut discord = rillune_core::integrations::discord::Discord::new();
    discord.configure(rillune_core::integrations::discord::Config {
        enabled: settings.discord_presence,
        app_id: settings.discord_app_id.clone(),
        show_artist: settings.discord_show_artist,
    });
    let ui = SlimWindow::new()?;
    let accent = rillune_core::theme::accent(&settings.accent);
    ui.set_accent(slint::Color::from_rgb_u8((accent >> 16) as u8, (accent >> 8) as u8, accent as u8));
    ui.set_volume(settings.volume);
    let app = Rc::new(RefCell::new(App {
        engine,
        store,
        settings,
        rows,
        covers: Covers { cache: HashMap::new() },
        lyrics: Lyrics::default(),
        lyric_for: String::new(),
        lyric_shown: None,
        discord,
        lyric_path: data.join("lyrics"),
    }));
    {
        let st = app.borrow().engine.state();
        refresh(&ui, &mut app.borrow_mut(), &st);
    }
    if std::env::var_os("RILLUNE_MUTE").is_some() {
        let _ = app.borrow().engine.send(Command::Volume(0.));
    }
    if std::env::var_os("RILLUNE_PLAY").is_some() {
        let _ = app.borrow().engine.send(Command::Play);
    }
    let a = app.clone();
    ui.on_play(move |i| {
        let app = a.borrow();
        let list = app.rows.clone();
        let _ = app.engine.send(Command::Choose(list, i.max(0) as usize));
    });
    let a = app.clone();
    ui.on_toggle(move || {
        let _ = a.borrow().engine.send(Command::Toggle);
    });
    let a = app.clone();
    ui.on_next(move || {
        let _ = a.borrow().engine.send(Command::Next);
    });
    let a = app.clone();
    ui.on_previous(move || {
        let _ = a.borrow().engine.send(Command::Previous);
    });
    let a = app.clone();
    ui.on_seek(move |f| {
        let app = a.borrow();
        let d = app.engine.state().duration;
        let _ = app.engine.send(Command::Seek(f * d));
    });
    let a = app.clone();
    ui.on_set_volume(move |v| {
        let mut app = a.borrow_mut();
        app.settings.volume = v;
        let _ = app.engine.send(Command::Volume(v));
    });
    let a = app.clone();
    let weak = ui.as_weak();
    ui.on_navigate(move |page| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        app.rows = match page {
            1 => app.store.page("", "Local", "Title", 0, 500).unwrap_or_default(),
            2 => app.store.page("", "Liked", "Title", 0, 500).unwrap_or_default(),
            _ => app.store.history().unwrap_or_default(),
        };
        ui.set_page(page);
        let st = app.engine.state();
        refresh(&ui, &mut app, &st);
    });
    // The clock and the lyric sweep: twenty times a second while playing, twice a
    // second while paused (enough to notice a song changed elsewhere).
    let timer = slint::Timer::default();
    let a = app.clone();
    let weak = ui.as_weak();
    let mut last = String::new();
    let mut skipped = 0u32;
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(ui) = weak.upgrade() else { return };
        if !ui.get_playing() && skipped < 9 {
            skipped += 1;
            return;
        }
        skipped = 0;
        tick(&ui, &mut a.borrow_mut(), &mut last);
    });
    ui.run()?;
    let app = app.borrow();
    let mut q = app.engine.state().queue.as_ref().clone();
    q.position = app.engine.state().position;
    let _ = app.store.save_state("queue", &q);
    let _ = app.store.save_state("settings", &app.settings);
    Ok(())
}
