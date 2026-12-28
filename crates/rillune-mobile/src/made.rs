//! What Rillune makes out of a listener's own music: the story of a month or a year, a
//! picture of a few lines of a song, and how one song goes over into the next. Everything here reads the library or the play log and
//! works for up to a second, so the app asks for it beside its drawing thread and beside
//! its quick requests.

use crate::player::{Inner, hold, text, tracks};
use anyhow::{Context, Result, bail};
use rillune_core::{
    audio::{Command, State},
    integrations::unix_now,
    lyrics,
    mix::{
        Analysis,
        keep::{About, may},
        live::{Ask, Live, rows},
    },
    model::{Queue, Track},
    recap::{self, Period, Zone},
    words::{self, Shape},
    work::Ticket,
};
use serde_json::{Value, json};

/// The requests of this file, and whether each changes something the app shows.
const ASKED: &[(&str, bool)] = &[("recap_periods", false), ("recap", false), ("recap_keep", true), ("words_card", false), ("dj_mix", false), ("dj_mix_rows", false), ("dj_mix_ask", false), ("dj_set", false), ("dj_set_out", true), ("dj_set_back", true), ("dj_mix_get", false), ("dj_mix_getting", false), ("dj_mix_stop", false)];
pub(crate) fn knows(what: &str) -> bool {
    ASKED.iter().any(|a| a.0 == what)
}
pub(crate) fn only_reads(what: &str) -> bool {
    ASKED.contains(&(what, false))
}

impl Inner {
    pub(crate) fn made(&self, v: &Value, ticket: &Ticket) -> Result<Value> {
        // How far the phone's clock is from Greenwich, and since when. A clock that says
        // nothing usable is Greenwich itself.
        let zone: Zone = serde_json::from_value(v["zone"].clone()).unwrap_or_default();
        match text(v, "do") {
            "recap_periods" => Ok(json!(recap::periods(&self.data, &zone, unix_now()).into_iter().map(|(p, plays)| json!({"period": p.key(), "name": p.name(), "plays": plays})).collect::<Vec<_>>())),
            "recap" => Ok(json!(self.recap(v, zone)?)),
            "recap_keep" => {
                // Made before the library is held: everything else would wait for it.
                let made = self.recap(v, zone)?;
                let name = if text(v, "name").trim().is_empty() { made.name.as_str() } else { text(v, "name") };
                let (id, left_out) = recap::keep(&mut hold(&self.store), name, &made.playlist)?;
                Ok(json!({"id": id, "left_out": left_out}))
            }
            "dj_mix" => Ok(self.dj_mix()),
            "dj_set" | "dj_set_out" | "dj_set_back" | "dj_mix_get" | "dj_mix_getting" | "dj_mix_stop" => self.set_asked(v),
            "dj_mix_rows" => {
                let st = self.engine.state();
                // A list handed over, or the queue as it plays.
                let list = if v["tracks"].is_array() { tracks(&v["tracks"])? } else { st.queue.tracks.clone() };
                let s = hold(&self.settings).clone();
                let notes = self.engine.notes();
                let rows = rows(&notes, &list, s.crossfade, s.normalize, !st.queue.shuffle);
                Ok(json!(rows.into_iter().zip(&list).map(|(r, t)| {
                    let join = r.join.map(|j| json!({"clean": j.clean, "beats": j.beats, "words": j.words}));
                    let (can, why) = crate::set::can(t, &notes);
                    json!({"facts": facts(&r.about), "known": r.about.known, "mixes": may(t), "energy": r.about.energy, "join": join, "can": can, "why": why})
                }).collect::<Vec<_>>()))
            }
            "dj_mix_ask" => {
                let ask = match text(v, "ask") {
                    "now" => Ask::Now,
                    "not_this_time" => Ask::NotThisTime,
                    "stay" => Ask::Stay,
                    "skip_ahead" => Ask::SkipAhead,
                    "order" => Ask::Order,
                    other => bail!("There is nothing called {other}"),
                };
                if ask == Ask::Order {
                    self.set_ordered();
                }
                self.engine.send(Command::Mix(ask))?;
                Ok(json!(true))
            }
            _ => {
                let t: Track = serde_json::from_value(v["track"].clone())?;
                let source = hold(&self.settings).lyrics_source.clone();
                let found = lyrics::fetch(&t, &self.data.join("lyrics"), &source, ticket)?;
                let places: Vec<usize> = serde_json::from_value(v["places"].clone()).context("Choose a line first.")?;
                let lines = words::choose(&found, &places)?;
                let shape: Shape = serde_json::from_value(v["shape"].clone()).unwrap_or_default();
                // The accent the app wears just now, which may be the song's; else the one that is set.
                let set = hold(&self.settings).accent.clone();
                let accent = [text(v, "accent"), set.as_str()].into_iter().find_map(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok()).unwrap_or(0x7c6fe0) & 0xff_ffff;
                Ok(json!({"says": words::chosen(lines.len()), "board": words::board(&t, &lines, shape, accent, v["light"].as_bool().unwrap_or(false))}))
            }
        }
    }
    /// What the screen of the mix shows: the two songs, or why there are none.
    fn dj_mix(&self) -> Value {
        let st = self.engine.state();
        let on = hold(&self.settings).automix;
        let from = self.played_list(&st.queue);
        let mix = st.mix.as_ref().filter(|_| on).map(|m| {
            let mut told = told(m, f64::from(hold(&self.settings).speed.clamp(0.4, 2.5)));
            for (key, t) in [("old", &m.old), ("new", &m.new)] {
                told[key] = json!(self.known(vec![t.clone()]).pop());
            }
            told
        });
        json!({"on": on, "from": from, "mix": mix, "why": if mix.is_none() { why_not(&st, on) } else { String::new() }})
    }
    /// The name of the list it is played from, if the song that is on is still of it.
    pub(crate) fn played_list(&self, q: &Queue) -> String {
        let now = q.current();
        hold(&self.more.phone).back_in.first().filter(|b| b.kind != "song" && now.is_some_and(|t| t.id == b.song)).map(|b| b.title.clone()).unwrap_or_default()
    }
    fn recap(&self, v: &Value, zone: Zone) -> Result<recap::Recap> {
        let period = Period::parse(text(v, "period")).context("That is not a month or a year.")?;
        let blocked = hold(&self.settings).blocked_artists.clone();
        let south = v["south"].as_bool().unwrap_or_else(|| recap::south(text(v, "country")));
        recap::recap(&self.data, period, &recap::Ask { zone, now: unix_now(), blocked, south })
    }
}

/// For what the app is told every second: the song that comes, once it is near. Little, and
/// the same until something happens.
pub(crate) fn near(st: &State) -> Option<Value> {
    let m = st.mix.as_ref().filter(|m| !m.plan.join && (m.running || m.starts_in < 45.))?;
    Some(json!({"new": m.new.title, "running": m.running}))
}
/// "120 BPM · 9A", as far as it is known.
pub(crate) fn facts(a: &About) -> String {
    [a.bpm.map(|b| format!("{b:.0} BPM")), a.key.clone()].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
}
/// In words for the listener why no song goes over into another.
fn why_not(st: &State, on: bool) -> String {
    let q = &st.queue;
    let next = q.next(true).and_then(|i| q.tracks.get(i));
    if !on {
        return "Automix is off. It is in Settings, under Sound and playing.".into();
    }
    if st.elsewhere.is_some() {
        return "On another device each song is played as it is.".into();
    }
    let Some(now) = q.current() else { return "Nothing plays.".into() };
    let Some(next) = next else { return "No song comes after this one.".into() };
    if let Some(t) = [now, next].into_iter().find(|t| !may(t)) {
        return format!("\u{201c}{}\u{201d} is TIDAL's. TIDAL's songs are played as they are: Rillune never analyses, mixes or keeps them.", t.title);
    }
    if now.id == next.id {
        return "This song is repeated as it is.".into();
    }
    "Rillune has not listened to both songs yet. It does while this one plays, as soon as the next is on this phone.".into()
}

/// The picture of a mix: so many bars, over four times as long as both songs are heard. It
/// begins a good while before that and goes on after it.
const BARS: usize = 88;
const SPAN: f32 = 4.;
const BEFORE: f32 = 1.26;
/// One of the songs through that picture, 0 to 100, as loud as it is heard: `at` has its own
/// second for each second of the mix, and how much of it is heard there.
fn wave(a: &Analysis, seconds: f32, at: impl Fn(f32) -> (f32, f32)) -> Vec<u8> {
    let loud: Vec<(f32, f32)> = (0..BARS)
        .map(|i| {
            let (from, to) = (i as f32, i as f32 + 1.);
            let time = |k: f32| (k / BARS as f32 * SPAN - BEFORE) * seconds;
            let ((a0, _), (a1, _), (_, much)) = (at(time(from)), at(time(to)), at(time(i as f32 + 0.5)));
            let place = |s: f32| (s / rillune_core::mix::analyse::OUTLINE_STEP).max(0.) as usize;
            let top = if a1 <= 0. { 0 } else { a.outline.iter().skip(place(a0)).take(place(a1).saturating_sub(place(a0)).max(1)).copied().max().unwrap_or(0) };
            (f32::from(top), much)
        })
        .collect();
    let most = loud.iter().filter(|l| l.1 > 0.).map(|l| l.0).fold(1., f32::max);
    loud.into_iter().map(|(v, much)| (v / most * much * 100.).round() as u8).collect()
}
/// A mix in what the app draws of it. `speed` is how fast the listener has songs play.
fn told(m: &Live, speed: f64) -> Value {
    let p = &m.plan;
    // Songs that follow each other with nothing between are drawn over half a minute.
    let seconds = if p.join { 8. } else { p.seconds.max(1.) };
    let leave = if p.join { m.songs[0].duration } else { p.leave };
    let (over, new) = (|h: f32| (h / seconds).clamp(0., 1.), About::from(&*m.songs[1]));
    let old_wave = wave(&m.songs[0], seconds, |h| (leave + h * if h > 0. { p.old_rate } else { 1. }, if p.join { f32::from(h < 0.) } else { 1. - over(h) }));
    let new_wave = wave(&m.songs[1], seconds, |h| (p.enter + h * p.new_rate, if p.join { f32::from(h >= 0.) } else { over(h) }));
    json!({
        "words": m.words,
        "clean": p.join,
        "running": m.running,
        "starts_in": m.starts_in,
        "done": m.done,
        "beats": p.beats,
        "beats_left": m.beats_left,
        // How long both are heard, by the clock on the wall.
        "seconds": f64::from(seconds) / speed,
        // And how long the whole picture is, by the same clock.
        "length": f64::from(seconds * SPAN) / speed,
        "facts": facts(&new),
        "old_wave": old_wave,
        "new_wave": new_wave,
        // Where in the picture both begin to be heard, and for how much of it.
        "begins": BEFORE / SPAN,
        "takes": if p.join { 0. } else { 1. / SPAN },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;
    use rillune_core::stats::{log_path, log_play};

    /// An invented listener with a month behind them, on a phone that asks nothing of the network.
    fn player(name: &str) -> Player {
        let dir = std::env::temp_dir().join(format!("rillune-made-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Player::bare(dir.clone()).unwrap();
        p.call(&json!({"do": "set", "values": {"offline": true, "autoplay": false}})).unwrap();
        let song = |i: usize| Track {
            // The last one is TIDAL's: it is played, and never kept.
            id: if i == 5 { "tidal:5".into() } else { format!("s{i}") },
            title: format!("Song {i}"),
            artist: format!("Artist {}", i % 3),
            album: format!("Record {}", i % 2),
            source: if i == 5 { "TIDAL".into() } else { "Local".into() },
            duration: 200.,
            ..Track::default()
        };
        for i in 0..14 {
            hold(&p.0.store).upsert(&song(i)).unwrap();
        }
        // The fourth to the tenth of July 2026, five songs a day, a song apart.
        for day in 0..7 {
            for n in 0..5 {
                log_play(&log_path(&dir), &song((day * 5 + n) % 14).id, 1_783_152_000 + day as i64 * 86_400 + n as i64 * 205);
            }
        }
        p
    }

    #[test]
    fn a_month_is_told_and_kept() {
        let p = player("month");
        let ask = |v: Value| p.call(&v).unwrap();
        let zone = json!([[i64::MIN, 7200]]);
        let there = ask(json!({"do": "recap_periods", "zone": zone}));
        assert_eq!(there, json!([{"period": "2026", "name": "2026", "plays": 35}, {"period": "2026-07", "name": "July 2026", "plays": 35}]));
        let version = || p.call(&json!({"do": "state"})).unwrap()["version"].as_u64().unwrap();
        let before = version();
        let r = ask(json!({"do": "recap", "period": "2026-07", "zone": zone}));
        assert_eq!((r["name"].as_str(), r["enough"].as_bool()), (Some("July 2026"), Some(true)));
        let cards = r["cards"].as_array().unwrap();
        assert_eq!((cards[0]["kind"].as_str(), cards.last().unwrap()["kind"].as_str()), (Some("time"), Some("end")), "{cards:?}");
        assert_eq!(cards[0]["chart"]["values"].as_array().unwrap().len(), 31);
        assert_eq!(version(), before, "telling it wakes nobody");
        let kept = ask(json!({"do": "recap_keep", "period": "2026-07", "name": "My July", "zone": zone}));
        assert!(version() > before, "a new playlist is news");
        assert_eq!(kept["left_out"], 1, "TIDAL's song stays with TIDAL");
        let songs = ask(json!({"do": "playlist", "id": kept["id"]}));
        assert_eq!(songs.as_array().unwrap().len(), 13);
        // Kept again, it does not replace the first.
        ask(json!({"do": "recap_keep", "period": "2026-07", "name": "My July", "zone": zone}));
        let names: Vec<String> = hold(&p.0.store).playlists().unwrap().into_iter().map(|p| p.1).collect();
        assert!(names.contains(&"My July".into()) && names.contains(&"My July (2)".into()), "{names:?}");
    }

    /// Two songs of a minute, the second with a quiet first half.
    fn mixed(join: bool) -> Live {
        use rillune_core::mix::{Kind, Style, Transition, plan::Why};
        let song = |bpm: f32, outline: Vec<u8>| std::sync::Arc::new(Analysis { duration: 60., bpm, certain: 1., kind: Kind::Beat, outline, ..Analysis::default() });
        let plan = Transition { join, leave: 40., enter: 5., seconds: 8., beats: 16, style: Style::Blend, ..Transition::join(if join { Why::Record } else { Why::Fits }) };
        let track = |i: usize| Track { id: format!("s{i}"), title: format!("Song {i}"), ..Track::default() };
        let half: Vec<u8> = (0..600).map(|i| if i < 300 { 40 } else { 200 }).collect();
        Live { old: track(0), new: track(1), plan, words: plan.words(), running: !join, starts_in: if join { 20. } else { 0. }, done: 0.5, beats_left: 8, old_at: 44., new_at: 9., songs: [song(118., vec![200; 600]), song(120.4, half)] }
    }

    #[test]
    fn a_mix_is_told_as_it_is_heard() {
        let m = told(&mixed(false), 2.);
        assert_eq!((m["words"].as_str(), m["facts"].as_str(), m["beats_left"].as_u64(), m["seconds"].as_f64()), (Some("Blend over 16 beats"), Some("120 BPM"), Some(8), Some(4.)));
        let of = |v: &Value, k: &str| v[k].as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect::<Vec<_>>();
        let (old, new) = (of(&m, "old_wave"), of(&m, "new_wave"));
        assert_eq!((old.len(), new.len()), (BARS, BARS));
        // From 28 to 49 of the bars both are heard, one going as the other comes.
        assert!(old[..27].iter().all(|v| *v == 100) && old[50..].iter().all(|v| *v == 0), "{old:?}");
        assert!(new[..27].iter().all(|v| *v == 0) && new[50..60].iter().all(|v| *v > 0), "{new:?}");
        assert!(old[30] > old[38] && old[38] > old[46] && new[30] < new[38] && new[38] < new[46]);
        let clean = told(&mixed(true), 1.);
        let (old, new) = (of(&clean, "old_wave"), of(&clean, "new_wave"));
        assert!(old.iter().zip(&new).all(|(a, b)| *a == 0 || *b == 0), "nothing over each other");
        assert_eq!((clean["clean"].as_bool(), clean["words"].as_str()), (Some(true), Some("Clean cut, they belong together on one record")));
        // What is told every second is there when it is near, and never for a clean cut.
        let state = |m: Live| State { mix: Some(std::sync::Arc::new(m)), ..State::default() };
        assert_eq!(near(&state(mixed(false))), Some(json!({"new": "Song 1", "running": true})));
        assert_eq!(near(&state(Live { running: false, starts_in: 300., ..mixed(false) })), None);
        assert_eq!(near(&state(mixed(true))), None);
        assert_eq!(near(&State::default()), None);
    }

    #[test]
    fn what_is_not_mixed_says_why() {
        let p = player("mix");
        let ask = |v: Value| p.call(&v).unwrap();
        let mix = || ask(json!({"do": "dj_mix"}));
        assert_eq!((mix()["on"].as_bool(), mix()["mix"].is_null()), (Some(false), true));
        assert!(mix()["why"].as_str().unwrap().contains("Automix is off"));
        let track = |id: &str, source: &str| Track { id: id.into(), title: id.into(), source: source.into(), ..Track::default() };
        let state = |tracks: Vec<Track>, repeat: u8| State { queue: std::sync::Arc::new(rillune_core::model::Queue { tracks, current: Some(0), repeat, ..Default::default() }), ..State::default() };
        let (own, theirs) = (track("a", "Local"), track("tidal:7", "TIDAL"));
        assert_eq!(why_not(&state(vec![own.clone()], 0), true), "No song comes after this one.");
        for pair in [vec![own.clone(), theirs.clone()], vec![theirs.clone(), own.clone()]] {
            assert!(why_not(&state(pair, 0), true).contains("never analyses, mixes or keeps them"));
        }
        assert!(why_not(&state(vec![own.clone(), track("b", "Local")], 0), true).contains("not listened to both"));
        assert_eq!(why_not(&State::default(), true), "Nothing plays.");
        // The rows of a list: nothing is known of these, and TIDAL's is not to be known.
        let rows = ask(json!({"do": "dj_mix_rows", "tracks": [own, theirs]}));
        assert_eq!((rows[0]["mixes"].as_bool(), rows[1]["mixes"].as_bool(), rows[0]["known"].as_bool(), rows[0]["join"].is_null()), (Some(true), Some(false), Some(false), true), "{rows}");
        for what in ["now", "not_this_time", "stay", "skip_ahead", "order"] {
            assert_eq!(ask(json!({"do": "dj_mix_ask", "ask": what})), true);
        }
        assert!(p.call(&json!({"do": "dj_mix_ask", "ask": "louder"})).is_err());
    }

    #[test]
    fn what_cannot_be_told_says_why() {
        let p = player("why");
        let why = |v: Value| p.call(&v).unwrap_err().to_string();
        assert_eq!(why(json!({"do": "recap", "period": "last week"})), "That is not a month or a year.");
        assert_eq!(why(json!({"do": "recap", "period": "9000-01"})), "January 9000 has not begun.");
        // A month without a play, and without a clock: a note, and no story.
        let empty = p.call(&json!({"do": "recap", "period": "2026-03"})).unwrap();
        assert_eq!((empty["enough"].as_bool(), empty["cards"].as_array().map(Vec::len)), (Some(false), Some(0)));
        assert!(!empty["note"].as_str().unwrap().is_empty());
    }

    #[test]
    fn a_few_lines_make_a_board() {
        let p = player("words");
        let t = Track { id: "s1".into(), title: "Song 1".into(), artist: "Artist 1".into(), source: "Local".into(), duration: 200., ..Track::default() };
        let song = lyrics::Lyrics::parse("[00:01.00]Leave a light on\n[00:05.00]by the water,\n[00:09.00]\n[00:12.00]I will find my own\n[00:15.00]way over\n[00:18.00]and over\n[00:21.00]again");
        lyrics::save_custom(&t, &song, &p.0.data.join("lyrics")).unwrap();
        let card = |places: Value, more: Value| {
            let mut v = json!({"do": "words_card", "track": t, "places": places});
            more.as_object().unwrap().iter().for_each(|(k, x)| v[k] = x.clone());
            p.call(&v)
        };
        let found = p.call(&json!({"do": "lyrics", "track": t})).unwrap();
        let place = |line: &str| found["lines"].as_array().unwrap().iter().position(|l| l[1] == line).unwrap();
        let four = json!([place("way over"), place("Leave a light on"), place("I will find my own"), place("by the water,")]);
        let c = card(four.clone(), json!({"shape": "square", "accent": "#a49fe0"})).unwrap();
        assert_eq!(c["says"], "Four lines chosen, five at most");
        let b = &c["board"];
        assert_eq!((b["width"].as_u64(), b["height"].as_u64(), b["title_text"].as_str()), (Some(1080), Some(1080), Some("Song 1")));
        let lines: Vec<(&str, bool)> = b["lines"].as_array().unwrap().iter().map(|l| (l["text"].as_str().unwrap(), l["accent"].as_bool().unwrap())).collect();
        assert_eq!(lines, [("Leave a light on", false), ("by the water,", false), ("I will find my own", true), ("way over", true)], "in the order of the song");
        // A story, light, in the accent that is set when the app names none.
        let story = card(four, json!({"light": true})).unwrap();
        assert_eq!(story["board"]["height"], 1920);
        assert!(story["board"]["ground"].as_u64() > b["ground"].as_u64());
        assert_eq!(card(json!([]), json!({})).unwrap_err().to_string(), "Choose a line first.");
        let all: Vec<usize> = (0..found["lines"].as_array().unwrap().len()).collect();
        assert_eq!(card(json!(all), json!({})).unwrap_err().to_string(), "Five lines at most.");
    }
}
