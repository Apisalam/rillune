//! An invented library to try and to measure the window on: songs, records, artists, covers,
//! playlists, likes, what was played, and one song that can be heard, with words that move.
//! Nothing in it is anybody's. `cargo run -p rillune-slim --example invent -- <empty folder>`,
//! then point `RILLUNE_DATA_DIR` at that folder. A folder that holds anything is left alone.
//! It is the same library every time, so that pictures and times can be compared.

use rillune_core::{
    lyrics::{self, Lyrics},
    model::{Queue, Settings, Track, digest},
    store::Store,
};
use std::{io::Write, path::Path};

const FIRST: [&str; 24] = [
    "Amber", "Silver", "Hollow", "Northern", "Velvet", "Paper", "Distant", "Crimson", "Quiet", "Golden", "Winter", "Electric", "Broken", "Lunar", "Salt", "Marble", "Hidden", "Copper", "Restless",
    "Glass", "Wandering", "Ivory", "Burning", "Faded",
];
const LAST: [&str; 24] = [
    "Harbour", "Lanterns", "Rivers", "Avenue", "Orchard", "Signals", "Tide", "Meadow", "Mirrors", "Station", "Echoes", "Garden", "Skyline", "Letters", "Compass", "Embers", "Atlas", "Horizon", "Parade",
    "Shoreline", "Motel", "Cathedral", "Satellites", "Afternoon",
];
const SONGS: usize = 3000;
const RECORDS: usize = 300;
const ARTISTS: usize = 110;

fn name(n: usize, salt: usize) -> String {
    format!("{} {}", FIRST[(n * 7 + salt) % FIRST.len()], LAST[(n * 5 + n / FIRST.len() + salt * 3) % LAST.len()])
}

/// A cover with something in every part of it, as photographs have.
fn cover(n: usize, side: u32) -> image::RgbImage {
    let mut seed = n as u32 * 7919 + 17;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as f32 / 65535.
    };
    let ground = [next() * 200., next() * 200., next() * 200.];
    let foot = [next() * 255., next() * 255., next() * 255.];
    let moons: Vec<([f32; 3], [f32; 3])> = (0..5).map(|_| ([next(), next(), 0.08 + next() * 0.3], [next() * 255., next() * 255., next() * 255.])).collect();
    image::RgbImage::from_fn(side, side, |x, y| {
        let (u, v) = (x as f32 / side as f32, y as f32 / side as f32);
        let mut c = [0f32; 3];
        for k in 0..3 {
            c[k] = ground[k] + (foot[k] - ground[k]) * v + 14. * ((u * 40.).sin() * (v * 31.).cos());
        }
        for ([mx, my, r], ink) in &moons {
            let d = ((u - mx).powi(2) + (v - my).powi(2)).sqrt();
            let a = ((r - d) * 60.).clamp(0., 0.8);
            for k in 0..3 {
                c[k] += (ink[k] - c[k]) * a;
            }
        }
        image::Rgb(c.map(|v| v.clamp(0., 255.) as u8))
    })
}

/// Four quiet minutes, a note every second.
fn sound(path: &Path) -> std::io::Result<f64> {
    const RATE: u32 = 22_050;
    const LONG: u32 = 240;
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    let bytes = RATE * LONG * 2;
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + bytes).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    for part in [1u16, 1] {
        out.write_all(&part.to_le_bytes())?;
    }
    out.write_all(&RATE.to_le_bytes())?;
    out.write_all(&(RATE * 2).to_le_bytes())?;
    for part in [2u16, 16] {
        out.write_all(&part.to_le_bytes())?;
    }
    out.write_all(b"data")?;
    out.write_all(&bytes.to_le_bytes())?;
    for i in 0..RATE * LONG {
        let t = i as f32 / RATE as f32;
        let note = [220., 277.2, 329.6, 440., 554.4, 659.3][t as usize % 6];
        let wave = (t * note * std::f32::consts::TAU).sin() * 0.2 * (1. - t.fract() * 0.8);
        out.write_all(&((wave * 32767.) as i16).to_le_bytes())?;
    }
    out.flush()?;
    Ok(f64::from(LONG))
}

/// The window of performance mode has told its news.
#[derive(serde::Serialize)]
struct Seen {
    seen: &'static str,
}

fn main() -> anyhow::Result<()> {
    let Some(dir) = std::env::args_os().nth(1).map(std::path::PathBuf::from) else { anyhow::bail!("say which empty folder it goes into") };
    anyhow::ensure!(!dir.exists() || std::fs::read_dir(&dir)?.next().is_none(), "that folder is not empty: nothing was written");
    let covers = dir.join("covers");
    std::fs::create_dir_all(&covers)?;
    let dir = dir.canonicalize()?;
    // Without the prefix Windows puts before such a path.
    let dir = std::path::PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
    let covers = dir.join("covers");

    let paths: Vec<std::path::PathBuf> = (0..RECORDS).map(|n| covers.join(format!("{}.jpg", digest(format!("invented {n}").as_bytes())))).collect();
    std::thread::scope(|s| {
        for part in 0..4 {
            let paths = &paths;
            s.spawn(move || {
                for (n, path) in paths.iter().enumerate().filter(|(n, _)| n % 4 == part) {
                    let large = cover(n, 640);
                    let _ = large.save(path);
                    let _ = image::imageops::resize(&large, 192, 192, image::imageops::FilterType::CatmullRom).save(rillune_core::library::small_cover(path));
                }
            });
        }
    });
    let heard = dir.join("tones.wav");
    let long = sound(&heard)?;

    let mut store = Store::open(&dir.join("library.sqlite"))?;
    let all: Vec<Track> = (0..SONGS)
        .map(|n| {
            let record = n / 10;
            Track {
                id: format!("invented:{n}"),
                title: if n % 37 == 5 { format!("{} (the long version with everybody from the {} on it)", name(n, 3), name(n, 5)) } else { name(n, 3) },
                artist: format!("The {}", name(record % ARTISTS, 11)),
                album: name(record, 1),
                source: "Local".into(),
                location: heard.to_string_lossy().into(),
                cover: Some(paths[record].clone()),
                duration: if n < 400 { long } else { 120. + (n * 37 % 260) as f64 },
                codec: if record % 3 == 0 { "FLAC".into() } else { "MP3".into() },
                bitrate: 320,
                sample_rate: 44_100,
                bit_depth: if record % 3 == 0 { 16 } else { 0 },
                liked: n % 7 == 0,
                plays: (n * 13 % 41) as u32,
                modified: 1_700_000_000 + n as u64 * 60,
                ..Track::default()
            }
        })
        .collect();
    store.ingest_all(&all)?;
    for n in (0..60).rev() {
        store.heard(&all[n * 17 % SONGS], false)?;
    }
    store.save_playlist(None, "Everything at once", &all[..1500])?;
    for n in 0..24 {
        let songs: Vec<Track> = all.iter().skip(n * 53).step_by(7 + n % 5).take(12 + n * 4).cloned().collect();
        store.save_playlist(None, &name(n, 8), &songs)?;
    }
    // Words with a time for each line, and for each word once they are estimated.
    let lines = (0..80).map(|n| (n as f64 * 3., if n % 9 == 4 { format!("{} and {} and the {}", name(n, 2), name(n, 6), name(n, 9)) } else { format!("Over the {} again", name(n, 2)) })).collect();
    let words = Lyrics { lines, synchronized: true, ..Lyrics::default() };
    for t in all.iter().take(40) {
        lyrics::save_custom(t, &words, &dir.join("lyrics"))?;
    }
    store.save_state("queue", &Queue { tracks: all[..400].to_vec(), current: Some(0), ..Queue::default() })?;
    store.save_state("settings", &Settings { offline: true, first_run: false, look_up: false, autoplay: false, edition: "slim".into(), theme: "Rillune".into(), downloads: dir.join("saved").to_string_lossy().into_owned(), ..Settings::default() })?;
    store.save_state("slim", &Seen { seen: env!("CARGO_PKG_VERSION") })?;
    println!("{SONGS} songs, {RECORDS} records and {ARTISTS} artists in {}", dir.display());
    Ok(())
}
