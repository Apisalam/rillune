//! How the app is answered: what wakes it and what does not, what it may ask wrongly, and
//! what is still there when it comes back.

use crate::player::{Player, READS, Shown, hold};
use rillune_core::{
    audio::State,
    model::{Queue, Track},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rillune-asked-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}
/// A player that asks nothing of the network, with nothing more to say about its start.
fn player(dir: &std::path::Path) -> Player {
    let p = Player::start(dir.into()).unwrap();
    p.call(&json!({"do": "set", "values": {"offline": true, "autoplay": false}})).unwrap();
    let mut last = version(&p);
    loop {
        std::thread::sleep(Duration::from_millis(150));
        if std::mem::replace(&mut last, version(&p)) == last {
            return p;
        }
    }
}
fn version(p: &Player) -> u64 {
    p.call(&json!({"do": "state"})).unwrap()["version"].as_u64().unwrap()
}
fn song(i: usize) -> Track {
    Track { id: format!("s{i}"), title: format!("Song {i}"), artist: format!("Artist {}", i % 7), album: format!("Record {}", i % 11), source: "YouTube Music".into(), duration: 200., ..Track::default() }
}
fn state(n: usize, current: usize, position: f32) -> State {
    State { queue: Arc::new(Queue { tracks: (0..n).map(song).collect(), current: Some(current), position, ..Queue::default() }), position, duration: 200., ..State::default() }
}
/// What is asked of the services, of a computer or of the devices in the house.
const OUTSIDE: &[&str] = &["search", "home", "page", "taste", "find", "find_more", "find_page", "find_whole", "rest", "around", "radio", "lyrics", "translate", "cover", "computers", "devices", "accounts"];

#[test]
fn what_only_reads_wakes_nobody() {
    let dir = folder("reads");
    let p = player(&dir);
    let before = version(&p);
    for what in READS.iter().filter(|w| !OUTSIDE.contains(w)) {
        let _ = p.call(&json!({"do": what, "track": song(1), "id": 1}));
        assert_eq!(version(&p), before, "{what} only reads");
    }
    for v in [json!({"do": "repeat"}), json!({"do": "phone_set", "values": {"grid": true}})] {
        let before = version(&p);
        let _ = p.call(&v);
        assert!(version(&p) > before, "{v} changes something");
    }
}

#[test]
fn a_rest_is_answered_in_two_words_and_a_change_at_once() {
    let dir = folder("rest");
    let p = player(&dir);
    let (since, began) = (version(&p), Instant::now());
    assert_eq!(p.wait(since), json!({"version": since, "playing": false}));
    // Less than the five seconds after which Android gives an app up.
    assert!((Duration::from_secs(2)..Duration::from_millis(4500)).contains(&began.elapsed()), "{:?}", began.elapsed());

    let q = p.0.clone();
    let waits = std::thread::spawn(move || (Player(q).wait(since), Instant::now()));
    std::thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    p.call(&json!({"do": "repeat"})).unwrap();
    let (told, at) = waits.join().unwrap();
    assert!(told["version"].as_u64().unwrap() > since && told["length"].is_u64(), "the whole of it: {told}");
    assert!(at.duration_since(asked) < Duration::from_secs(1));
}

#[test]
fn what_stirs_all_the_time_is_told_now_and_then() {
    let dir = folder("stirs");
    let p = player(&dir);
    let since = version(&p);
    let q = p.0.clone();
    let stirs = std::thread::spawn(move || {
        for _ in 0..100 {
            q.stir();
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let (began, mut last, mut told) = (Instant::now(), since, 0);
    while began.elapsed() < Duration::from_millis(1100) {
        last = p.wait(last)["version"].as_u64().unwrap();
        told += 1;
    }
    stirs.join().unwrap();
    assert!((2..=5).contains(&told), "a hundred in a second were told {told} times");
    // The last of them is not lost, whether or not somebody was waiting when it came.
    let before = version(&p);
    p.0.stir();
    let began = Instant::now();
    assert!(p.wait(before)["version"].as_u64().unwrap() > before);
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[test]
fn time_alone_is_no_news() {
    let at = |st: &State, speed: f64, later: f64| {
        let mut s = Shown::of(st, speed);
        s.at += Duration::from_secs_f64(later);
        s
    };
    let on = |position: f32| State { playing: true, ..state(5, 1, position) };
    let first = at(&on(10.), 1., 0.);
    assert!(!first.moved(&at(&on(10.4), 1., 0.4)), "time goes by");
    assert!(first.moved(&at(&on(60.), 1., 0.4)), "a jump ahead");
    assert!(first.moved(&at(&on(2.), 1., 0.4)), "a jump back");
    assert!(first.moved(&at(&State { playing: false, ..on(10.4) }, 1., 0.4)), "a pause");
    assert!(first.moved(&at(&State { loading: true, ..on(10.4) }, 1., 0.4)));
    assert!(first.moved(&at(&State { status: "The line went dead.".into(), ..on(10.4) }, 1., 0.4)));
    assert!(first.moved(&at(&State { playing: true, ..state(6, 1, 10.4) }, 1., 0.4)), "a longer list");
    assert!(first.moved(&at(&State { playing: true, ..state(5, 2, 0.) }, 1., 0.4)), "another song");
    // Twice as fast, two seconds of the song go by in one.
    assert!(!at(&on(10.), 2., 0.).moved(&at(&on(14.), 2., 2.)));
    assert!(at(&on(10.), 1., 0.).moved(&at(&on(14.), 1., 2.)));
    // Paused, the smallest step is one that was asked for.
    assert!(at(&state(5, 1, 10.), 1., 0.).moved(&at(&state(5, 1, 10.3), 1., 5.)));
    assert!(!at(&state(5, 1, 10.), 1., 0.).moved(&at(&state(5, 1, 10.), 1., 60.)));
}

#[test]
fn the_queue_is_written_once_and_the_place_in_it_every_time() {
    let dir = folder("queue");
    let p = player(&dir);
    let kept = || hold(&p.0.store).state::<Queue>("queue").unwrap();
    p.0.save_queue(&state(40, 3, 12.));
    p.0.save_queue(&state(40, 3, 150.));
    p.0.save_queue(&state(40, 4, 7.5));
    assert_eq!((kept().current, kept().position), (Some(3), 12.), "the list itself was written once");
    let (again, back) = (folder("queue-again"), folder("queue-changed"));
    let copy = |to: &PathBuf| {
        std::fs::create_dir_all(to).unwrap();
        let store = Store::open(&to.join("library.sqlite")).unwrap();
        store.save_state("queue", &kept()).unwrap();
        store.save_state("queue_at", &hold(&p.0.store).state::<Value>("queue_at").unwrap()).unwrap();
        store
    };
    drop(copy(&again));
    let s = Player::start(again).unwrap().call(&json!({"do": "state"})).unwrap();
    assert_eq!((s["index"].as_u64(), s["position"].as_f64(), s["track"]["id"].as_str(), s["length"].as_u64()), (Some(4), Some(7.5), Some("s4"), Some(40)), "{s}");
    // A place in another list is no place in this one.
    let store = copy(&back);
    store.save_state("queue", &Queue { tracks: (20..30).map(song).collect(), current: Some(2), position: 5., ..Queue::default() }).unwrap();
    drop(store);
    let s = Player::start(back).unwrap().call(&json!({"do": "state"})).unwrap();
    assert_eq!((s["index"].as_u64(), s["position"].as_f64(), s["track"]["id"].as_str()), (Some(2), Some(5.), Some("s22")), "{s}");
    // Another list is written.
    p.0.save_queue(&state(41, 4, 8.));
    assert_eq!((kept().tracks.len(), kept().current), (41, Some(4)));
}

#[test]
fn a_long_list_is_answered_whole() {
    let dir = folder("long");
    let p = player(&dir);
    let all: Vec<Track> = (0..1203).map(|i| Track { id: format!("/music/{i}.flac"), location: format!("/music/{i}.flac"), source: "Local".into(), liked: i % 2 == 0, ..song(i) }).collect();
    {
        let store = hold(&p.0.store);
        store.ingest_all(&all).unwrap();
        all.iter().filter(|t| t.liked).for_each(|t| store.upsert(t).unwrap());
    }
    let ids = |kind: &str| {
        let list = p.call(&json!({"do": "songs_of", "kind": kind})).unwrap();
        list.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect::<std::collections::HashSet<_>>().len()
    };
    assert_eq!((ids("local"), ids("liked")), (1203, 602), "each of them, once");
    let artists = p.call(&json!({"do": "groups", "kind": "Artist"})).unwrap();
    assert_eq!(artists.as_array().unwrap().iter().map(|a| a["count"].as_u64().unwrap()).sum::<u64>(), 1203);
    assert_eq!((artists[0]["name"].as_str(), artists.as_array().unwrap().len()), (Some("Artist 0"), 7));
}

#[test]
fn a_request_that_makes_no_sense_is_answered_too() {
    let dir = folder("sense");
    let p = player(&dir);
    for v in [json!(null), json!([]), json!("state"), json!(7), json!({}), json!({"do": null}), json!({"do": 3}), json!({"do": ["state"]}), json!({"do": ""}), json!({"do": "STATE"})] {
        assert!(p.call(&v).is_err(), "{v}");
    }
    let names = [
        "state", "play", "pause", "previous", "select", "seek", "volume", "shuffle", "repeat", "queue", "queue_next", "queue_add", "queue_remove", "queue_move", "queue_clear", "queue_drop", "like", "library", "history",
        "groups", "group", "playlists", "playlist", "playlist_save", "playlist_add", "playlist_remove", "playlist_page", "playlist_rename", "playlist_move", "playlist_drop", "playlist_sort", "playlist_undo", "playlist_delete",
        "playlist_add_all", "playlist_text", "playlist_picture", "follow", "following", "steer_now", "steer_do", "steer_code", "nudge", "update_due", "update_progress", "settings", "set", "storage", "presets", "sleep", "save",
        "look", "phone", "phone_set", "front", "come_back", "songs_of", "mix_refuse", "mix_drop", "taste_set", "outline", "bars", "play_on", "volume_there", "download", "downloads", "download_news", "download_turn", "download_about", "stats", "find_turn", "find_more", "find_page",
        "dj_mix", "dj_mix_rows", "dj_mix_ask", "dj_set", "dj_set_out", "dj_set_back", "dj_mix_getting", "dj_mix_stop",
        "decks_load", "decks_do", "decks_state", "decks_songs", "decks_out", "decks_back", "decks_close",
    ];
    let odd = [json!(null), json!(-1), json!(1e300), json!(u64::MAX), json!(i64::MIN), json!(0.5), json!("\u{0}'\"%_\\"), json!([]), json!([[]]), json!([null, 3]), json!([{"id": 5}]), json!({}), json!({"nonsense": 1}), json!(true)];
    let keys = ["tracks", "track", "index", "from", "to", "id", "name", "kind", "key", "query", "offset", "sort", "by", "values", "places", "names", "file", "ask", "range", "options", "on", "dark", "mode", "code", "ids", "fresh", "side", "v", "n", "seen", "tab"];
    for name in names {
        for o in &odd {
            let mut v = json!({"do": name});
            for k in keys {
                v[k] = o.clone();
            }
            let _ = p.call(&v);
        }
        assert!(p.call(&json!({"do": "state"})).unwrap().is_object(), "still there after {name}");
    }
    // What could not be meant is brought to what can be.
    assert_eq!(p.call(&json!({"do": "sleep", "to": "4294967295"})).unwrap(), true);
    assert_eq!(p.wait(0)["sleep_whole"], 24 * 60 * 60);
    p.call(&json!({"do": "sleep", "to": "off"})).unwrap();
    p.call(&json!({"do": "seek", "to": 1e300})).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(p.wait(0)["position"].is_number(), "a place in the song, and not beyond every number");
    // The text itself may be broken as well, and there may be none.
    for text in ["", "{", "{\"do\":", "nul", "\u{feff}{}"] {
        assert!(crate::call(text)["error"].is_string(), "{text}");
    }
    // SAFETY: nothing is a text here, which is what is asked about.
    unsafe {
        let answer = crate::rl_call(std::ptr::null());
        assert!(std::ffi::CStr::from_ptr(answer).to_str().unwrap().contains("error"));
        crate::rl_free(answer);
        crate::rl_free(std::ptr::null_mut());
    }
}

#[test]
fn settings_and_smart_shuffle_do_not_wait_for_each_other() {
    let dir = folder("locks");
    let p = player(&dir);
    p.call(&json!({"do": "queue_add", "tracks": (0..60).map(song).collect::<Vec<_>>()})).unwrap();
    let (to, done) = std::sync::mpsc::channel();
    for what in ["set", "shuffle", "accounts"] {
        let (q, to) = (p.0.clone(), to.clone());
        std::thread::spawn(move || {
            let p = Player(q);
            for i in 0..150 {
                let _ = match what {
                    "set" => p.call(&json!({"do": "set", "values": {"speed": 1. + f64::from(i % 3) / 10.}})),
                    "shuffle" => p.call(&json!({"do": "shuffle"})),
                    _ => p.call(&json!({"do": "accounts"})),
                };
            }
            to.send(what).unwrap();
        });
    }
    for _ in 0..3 {
        done.recv_timeout(Duration::from_secs(60)).expect("two requests wait for each other for ever");
    }
}

/// How far two colours are apart, as WCAG counts it.
fn apart(a: &Value, b: &Value) -> f64 {
    let light = |c: &Value| {
        let c = u32::from_str_radix(&c.as_str().unwrap()[1..], 16).unwrap();
        let part = |shift: u32| {
            let v = f64::from(c >> shift & 255) / 255.;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn what_is_written_can_be_read_in_every_accent() {
    let dir = folder("contrast");
    let p = player(&dir);
    let mut low = Vec::new();
    for accent in ["#5247D1", "#7AA7FF", "#56C5C5", "#6DD58C", "#F5B83D", "#F28B82", "#F48FB1", "#FFFF00", "#0000FF", "#808080"] {
        for mode in ["Light", "Dark"] {
            p.call(&json!({"do": "set", "values": {"accent": accent, "color_mode": mode}})).unwrap();
            let l = p.call(&json!({"do": "look"})).unwrap();
            let on = [("text", "page"), ("text", "panel"), ("text", "raised"), ("text", "wash"), ("muted", "page"), ("muted", "panel"), ("muted", "wash"), ("faint", "page"), ("faint", "panel"), ("faint", "wash"), ("lit", "page"), ("lit", "panel"), ("lit", "wash"), ("on_box", "box"), ("on_accent", "accent"), ("danger", "page")];
            for (ink, ground) in on {
                let far = apart(&l[ink], &l[ground]);
                if far < 4.5 {
                    low.push(format!("{mode} {accent}: {ink} {} on {ground} {} is {far:.2}", l[ink], l[ground]));
                }
            }
        }
    }
    assert!(low.is_empty(), "{}", low.join("\n"));
}
