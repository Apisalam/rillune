//! Classic on its own, without the rest of Rillune, on an invented library: for trying it,
//! measuring it and photographing it. It only opens in a folder it was given.
//!
//!     cargo run --release -p rillune-lite --example classic -- make <folder>
//!     RILLUNE_DATA_DIR=<folder> cargo run --release -p rillune-lite --example classic
//!
//! `make` takes what the window should look like after the folder: `zoom=1`, `list=0`,
//! `pieces=6`, `shade=1`, `spectrum=0`, `at=200,120` and so on.

use rillune_core::{
    model::{Queue, Settings, Track},
    store::Store,
};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "make") {
        let folder = args.get(1).ok_or_else(|| anyhow::anyhow!("make <folder>"))?;
        return make(Path::new(folder), &args[2..]);
    }
    anyhow::ensure!(std::env::var_os("RILLUNE_DATA_DIR").is_some_and(|d| !d.is_empty()), "Set RILLUNE_DATA_DIR to a folder made with `make`.");
    let exit = rillune_lite::run(args.iter().any(|a| a == "--resume"))?;
    println!("{exit:?}");
    Ok(())
}

fn make(folder: &Path, asked: &[String]) -> anyhow::Result<()> {
    let value = |name: &str, or: i32| asked.iter().find_map(|a| a.strip_prefix(name)?.strip_prefix('=')?.parse().ok()).unwrap_or(or);
    std::fs::create_dir_all(folder.join("songs"))?;
    let mut tracks = Vec::new();
    for i in 0..value("songs", 12).max(0) {
        let path = folder.join("songs").join(format!("song-{i:02}.wav"));
        if !path.exists() {
            std::fs::write(&path, tune(i as u32))?;
        }
        let mut t = Track::local(&path)?;
        t.title = format!("Invented song number {}, with a name that goes on", i + 1);
        t.artist = ["Nobody", "The Examples", "Žuti Primjer"][i as usize % 3].into();
        tracks.push(t);
    }
    let store = Store::open(&folder.join("library.sqlite"))?;
    let tracks = store.ingest_all(&tracks)?;
    let queue = Queue { current: (!tracks.is_empty()).then_some(0), tracks, repeat: 1, ..Queue::default() };
    let settings = Settings { theme: "Classic".into(), offline: true, autoplay: false, discord_presence: false, volume: 0.6, amp_analyzer: value("spectrum", 1) != 0, ..Settings::default() };
    store.save_state("settings", &settings)?;
    store.save_state("queue", &queue)?;
    store.save_state("classic-units", &[value("eq", 1), value("list", 1), value("lab", 0), value("words", 1), value("shade", 0), value("pieces", 4)])?;
    store.save_state("classic-zoom", &(value("zoom", 2) as u32))?;
    if let Some((x, y)) = asked.iter().find_map(|a| a.strip_prefix("at=")?.split_once(',')) {
        store.save_state("lite-window", &[x.parse::<f64>()?, y.parse()?, 550., 500.])?;
    }
    Ok(())
}

/// Two minutes of a few tones that come and go, so that the spectrum has something to do.
fn tune(seed: u32) -> Vec<u8> {
    const RATE: u32 = 22_050;
    let samples = RATE * 120;
    let mut out = Vec::with_capacity(44 + samples as usize * 2);
    out.extend(*b"RIFF");
    out.extend((36 + samples * 2).to_le_bytes());
    out.extend(*b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(*b"data");
    out.extend((samples * 2).to_le_bytes());
    let root = 110. * 2f32.powf(seed as f32 / 12.);
    for i in 0..samples {
        let t = i as f32 / RATE as f32;
        let beat = 1. - (t * 2.).fract();
        let sound: f32 = [1f32, 1.5, 2., 3., 5., 8., 13., 21., 34.]
            .iter()
            .enumerate()
            .map(|(k, by)| (t * root * by * std::f32::consts::TAU).sin() * (0.5 + 0.5 * (t * (0.7 + k as f32 * 0.31)).sin()) / (1.5 + k as f32 * 0.7))
            .sum();
        out.extend((((sound * beat * 0.22).clamp(-1., 1.) * 32_000.) as i16).to_le_bytes());
    }
    out
}
