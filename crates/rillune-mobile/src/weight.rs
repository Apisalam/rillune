//! What the bridge costs, on an invented library: how large the answers are, how long they
//! take, how often the app is told something, and what goes to the disk. Not a check but a
//! scale, so it is left for a run alone:
//!
//!     cargo test --release -p rillune-mobile -- --ignored --nocapture weigh

use rillune_core::{
    model::{Queue, Settings, Track},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SONGS: usize = 3000;

fn song(i: usize) -> Track {
    let local = i.is_multiple_of(2);
    Track {
        id: if local { format!("/storage/emulated/0/Music/Artist {}/Song {i}.flac", i % 400) } else { format!("yt{i:09}") },
        title: format!("An invented song, number {i}"),
        artist: format!("Artist {}, Guest {}", i % 400, i % 37),
        album: format!("Record {}", i % 700),
        source: if local { "Local" } else { "YouTube Music" }.into(),
        location: if local { format!("/storage/emulated/0/Music/Artist {}/Song {i}.flac", i % 400) } else { format!("https://music.youtube.com/watch?v=yt{i:09}") },
        cover: local.then(|| PathBuf::from(format!("/data/user/0/app/files/covers/{i:064}.jpg"))),
        thumbnail: if local { String::new() } else { format!("https://lh3.googleusercontent.com/{i:0>96}=w544-h544-l90-rj") },
        duration: 180. + (i % 120) as f64,
        codec: if local { "FLAC" } else { "" }.into(),
        bitrate: if local { 911 } else { 0 },
        sample_rate: if local { 44_100 } else { 0 },
        bit_depth: if local { 16 } else { 0 },
        liked: i.is_multiple_of(3),
        ..Track::default()
    }
}
fn library(dir: &Path, queue: usize) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut store = Store::open(&dir.join("library.sqlite")).unwrap();
    let all: Vec<Track> = (0..SONGS).map(song).collect();
    store.ingest_all(&all).unwrap();
    for t in all.iter().filter(|t| t.liked) {
        store.upsert(t).unwrap();
    }
    for p in 0..20 {
        store.save_playlist(None, &format!("Playlist {p}"), &all[p * 100..p * 100 + 100]).unwrap();
    }
    for t in &all[..200] {
        store.heard(t, false).unwrap();
    }
    // Offline from the first moment, so that nothing is asked of the network.
    store.save_state("settings", &Settings { offline: true, ..Settings::default() }).unwrap();
    // Home comes back to eight lists.
    let back: Vec<Value> = (0..8).map(|i| json!({"kind": if i % 2 == 0 { "playlist" } else { "artist" }, "key": if i % 2 == 0 { format!("{}", i + 1) } else { format!("Artist {i}, Guest {i}") }, "title": "A list", "song": all[i].id, "at": 1, "of": 9})).collect();
    store.save_state("phone", &json!({"back_in": back})).unwrap();
    let queue = Queue { tracks: all[..queue].to_vec(), current: (queue > 0).then_some(3), ..Queue::default() };
    store.save_state("queue", &queue).unwrap();
}
/// Asked as the app asks: through the C function, text in and text out.
fn ask(v: &Value) -> (usize, Value) {
    let text = CString::new(v.to_string()).unwrap();
    // SAFETY: the text lives until the call is over, and the answer is given back once.
    unsafe {
        let answer = crate::rl_call(text.as_ptr());
        let bytes = CStr::from_ptr(answer).to_bytes().to_vec();
        crate::rl_free(answer);
        (bytes.len(), serde_json::from_slice(&bytes).unwrap())
    }
}
fn told(since: u64) -> (usize, Value) {
    let answer = crate::rl_wait(since);
    // SAFETY: as above.
    unsafe {
        let bytes = CStr::from_ptr(answer).to_bytes().to_vec();
        crate::rl_free(answer);
        (bytes.len(), serde_json::from_slice(&bytes).unwrap())
    }
}
fn version() -> u64 {
    told(u64::MAX).1["version"].as_u64().unwrap()
}
fn median(mut all: Vec<f64>) -> f64 {
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

#[test]
#[ignore = "a scale, not a check"]
fn weigh_what_is_asked() {
    let dir = std::env::temp_dir().join(format!("rillune-weight-{}", std::process::id()));
    library(&dir, 500);
    assert_eq!(crate::start(dir.to_str().unwrap())["ok"], true);
    std::thread::sleep(Duration::from_millis(400));
    println!("{:<26}{:>11}{:>11}  wakes", "asked", "bytes", "ms");
    for (name, v) in [
        ("state", json!({"do": "state"})),
        ("queue", json!({"do": "queue"})),
        ("queue, covers", json!({"do": "queue_art"})),
        ("library page", json!({"do": "library"})),
        ("groups, albums", json!({"do": "groups", "kind": "Album"})),
        ("groups, artists", json!({"do": "groups", "kind": "Artist"})),
        ("playlists", json!({"do": "playlists"})),
        ("playlist page", json!({"do": "playlist_page", "id": 1})),
        ("songs on this phone", json!({"do": "songs_of", "kind": "local"})),
        ("liked songs", json!({"do": "songs_of", "kind": "liked"})),
        ("history", json!({"do": "history"})),
        ("front", json!({"do": "front"})),
        ("settings", json!({"do": "settings"})),
        ("phone", json!({"do": "phone"})),
        ("look", json!({"do": "look", "dark": true})),
        ("downloads", json!({"do": "downloads"})),
        ("bars", json!({"do": "bars"})),
        ("find, offline", json!({"do": "find", "query": "song"})),
    ] {
        let before = version();
        let (mut bytes, mut times) = (0, Vec::new());
        let began = Instant::now();
        while times.len() < 9 && (times.len() < 3 || began.elapsed() < Duration::from_secs(4)) {
            let at = Instant::now();
            let (n, answer) = ask(&v);
            times.push(at.elapsed().as_secs_f64() * 1000.);
            bytes = n;
            if answer["error"].is_string() {
                bytes = 0;
            }
        }
        let n = times.len() as f64;
        println!("{name:<26}{bytes:>11}{:>11.2}  {:.0}", median(times), (version() - before) as f64 / n);
    }
    // Nothing plays and nobody asks: how often the app's watcher is still answered.
    let (began, mut since, mut n, mut bytes) = (Instant::now(), version(), 0, 0);
    while began.elapsed() < Duration::from_secs(10) {
        let (b, s) = told(since);
        since = s["version"].as_u64().unwrap();
        (n, bytes) = (n + 1, bytes + b);
    }
    println!("paused, 10 seconds: {n} answers, {bytes} bytes");
}

/// The same while a song plays, silently: what the app's watcher passes on to its pages, and
/// what the database writes. Needs a sound device; run with RILLUNE_MUTE=1.
#[test]
#[ignore = "a scale, not a check; needs a sound device"]
fn weigh_a_song_that_plays() {
    assert!(std::env::var_os("RILLUNE_MUTE").is_some(), "played silently, or not at all");
    let dir = std::env::temp_dir().join(format!("rillune-weight-play-{}", std::process::id()));
    library(&dir, 0);
    let wav = dir.join("tone.wav");
    let n = 8000u32 * 60;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(8000u32.to_le_bytes());
    b.extend(16000u32.to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend((n * 2).to_le_bytes());
    b.extend((0..n).flat_map(|i| (((i as f32 * 0.3).sin() * 9000.) as i16).to_le_bytes()));
    std::fs::write(&wav, b).unwrap();
    assert_eq!(crate::start(dir.to_str().unwrap())["ok"], true);
    let mut list: Vec<Track> = (0..500).map(song).collect();
    list[0] = Track { id: wav.to_string_lossy().into_owned(), location: wav.to_string_lossy().into_owned(), duration: 60., ..song(0) };
    assert_eq!(ask(&json!({"do": "play", "tracks": list, "index": 0})).1["ok"], true);
    let began = Instant::now();
    while told(u64::MAX).1["position"].as_f64().unwrap() < 2. {
        assert!(began.elapsed() < Duration::from_secs(15), "it does not play");
        std::thread::sleep(Duration::from_millis(100));
    }
    for (name, bars) in [("playing", false), ("playing, with the bars", true), ("playing, 1.5 times as fast", false)] {
        if name.contains("fast") {
            ask(&json!({"do": "set", "values": {"speed": 1.5}}));
        }
        let (began, mut since, mut n, mut bytes, mut asked) = (Instant::now(), version(), 0, 0, Instant::now());
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let asker = bars.then(|| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    ask(&json!({"do": "bars"}));
                    asked = Instant::now();
                    std::thread::sleep(Duration::from_millis(50));
                }
                asked
            })
        });
        while began.elapsed() < Duration::from_secs(15) {
            let (b, s) = told(since);
            since = s["version"].as_u64().unwrap();
            (n, bytes) = (n + 1, bytes + b);
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(a) = asker {
            a.join().unwrap();
        }
        println!("{name}, 15 seconds: {n} answers ({:.1} a second), {bytes} bytes", f64::from(n) / 15.);
    }
    ask(&json!({"do": "pause"}));
    // What the disk is given every twenty seconds: the list only if it is another one.
    ask(&json!({"do": "save"}));
    let store = Store::open(&dir.join("library.sqlite")).unwrap();
    let size = |key: &str| store.state::<Value>(key).unwrap().to_string().len();
    println!("kept: the queue {} bytes, the place in it {} bytes", size("queue"), size("queue_at"));
}
