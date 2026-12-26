//! Tries the recap, the playlists that fill themselves, the sets and the words card on an
//! invented listener, and says how long each took.
//!
//!     cargo run --release -p rillune-core --example ideas -- <folder> [a library to copy]
//!
//! Without a library to copy it invents a small one. The folder is only ever filled when it
//! has no library yet, and nothing outside it is written to.

use rillune_core::{
    flow::{self, Sound, Sounds, Way, Wish},
    model::Track,
    recap::{self, Ask, Period, Zone},
    smart::{self, Here},
    stats,
    store::Store,
};
use rusqlite::{Connection, params};
use std::{collections::HashMap, path::Path, time::Instant};

const DAY: i64 = 86_400;
/// 24 December 2026, noon.
const NOW: i64 = 1_798_113_600;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else { anyhow::bail!("Say which folder to use.") };
    let dir = std::path::PathBuf::from(dir);
    let library = dir.join("library.sqlite");
    if !library.is_file() {
        std::fs::create_dir_all(&dir)?;
        match args.next() {
            Some(from) => {
                std::fs::copy(from, &library)?;
                live(&dir, 200_000)?;
            }
            None => {
                small(&dir)?;
                live(&dir, 9000)?;
            }
        }
    }
    let count = |file: &Path, sql: &str| -> i64 { Connection::open(file).and_then(|c| c.query_row(sql, [], |r| r.get(0))).unwrap_or(0) };
    println!("{} songs, {} plays, {} pieces of listening", count(&library, "SELECT count(*) FROM tracks"), count(&stats::log_path(&dir), "SELECT count(*) FROM plays"), count(&stats::log_path(&dir), "SELECT count(*) FROM listened"));

    let zone = Zone::fixed(3600);
    let ask = Ask { zone: zone.clone(), now: NOW, ..Ask::default() };
    timed("periods", || Ok(recap::periods(&dir, &zone, NOW)))?;
    for p in ["2026-12", "2026"] {
        let r = timed(p, || recap::recap(&dir, Period::parse(p).unwrap_or(Period::Year(2026)), &ask))?;
        println!("  {} songs, {:.0} hours, {} {}", r.plays, r.seconds / 3600., r.facts.join(" "), r.note);
        for c in &r.cards {
            println!("  [{}] {} | {} | {} {}", c.kind, c.title, c.value, c.line, c.detail);
            for n in &c.names {
                println!("      {} ({}) {}", n.name, n.note, n.plays);
            }
        }
        std::fs::write(dir.join(format!("recap-{p}.json")), serde_json::to_vec_pretty(&r)?)?;
    }
    let here = Here { data: dir.clone(), downloads: dir.join("saved"), zone, now: NOW, blocked: Vec::new() };
    for s in smart::ready() {
        let f = timed(&s.name, || smart::fill(&s, &here))?;
        println!("  {} {} -> {}: {}", smart::describe(&s), smart::describe_order(&s), f.count(), f.tracks.iter().zip(&f.why).take(3).map(|(t, w)| format!("{} ({w})", t.title)).collect::<Vec<_>>().join(", "));
    }
    sets(&dir, &here.zone)?;
    // What an interface is handed, as it goes over in JSON.
    let ready = smart::ready();
    let filled = smart::fill(&ready[0], &here)?;
    let set = flow::make(&filled.tracks, &Wish { minutes: 5, ..Wish::default() }, &(), &HashMap::new());
    let words = ["Leave a light on".to_owned(), "by the water,".to_owned()];
    let board = rillune_core::words::board(filled.tracks.first().unwrap_or(&Track::default()), &words, rillune_core::words::Shape::Square, 0x7c6fe0, false);
    let rows: Vec<_> = ready[0].rules.iter().map(|r| r.row()).collect();
    std::fs::write(dir.join("examples.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "offers": &smart::offers()[..2], "smart": ready[0], "rows": rows, "life": smart::describe_life(&ready[0]), "problems": smart::problems(&smart::Smart::default(), false),
        "count": filled.count(), "why": filled.why, "matched": filled.matched, "wish": Wish::default(), "set": set, "board": board,
    }))?)?;
    pictures(&dir.join("pictures"))
}

/// The three sets, once with tempo and energy made up from the song's number, once without.
fn sets(dir: &Path, zone: &Zone) -> anyhow::Result<()> {
    let c = Connection::open(dir.join("library.sqlite"))?;
    let pool: Vec<Track> = c.prepare("SELECT data FROM tracks")?.query_map([], |r| r.get::<_, String>(0))?.flatten().filter_map(|d| serde_json::from_str(&d).ok()).collect();
    let late = timed("hours of the plays", || Ok(flow::late(dir, zone, NOW)))?;
    let known: HashMap<String, Sound> = pool.iter().enumerate().map(|(i, t)| (t.id.clone(), Sound { tempo: Some(68. + (i * 31 % 113) as f32), key: None, energy: Some((i * 37 % 101) as f32 / 100.) })).collect();
    for way in [Way::WindDown, Way::WarmUp, Way::Workout] {
        let wish = Wish { way, minutes: 45, tempo: 160., ..Wish::default() };
        for sounds in [&known as &dyn Sounds, &()] {
            let f = timed(&format!("{way:?}, 45 minutes of {} songs", pool.len()), || Ok(flow::make(&pool, &wish, sounds, &late)))?;
            println!("  {} songs, {:.0} s off. {} {}", f.steps.len(), f.seconds - 2700., f.note, f.steps.iter().map(|s| match (way, s.tempo, s.level) { (Way::Workout, Some(t), _) => format!("{t:.0}"), (_, _, Some(l)) => format!("{l:.2}"), _ => "-".into() }).collect::<Vec<_>>().join(" "));
        }
    }
    Ok(())
}

/// The words card in its three shapes, dark and light, and in several scripts.
#[cfg(not(windows))]
fn pictures(_: &Path) -> anyhow::Result<()> {
    println!("The pictures are drawn by Windows' own text; elsewhere the interface draws them.");
    Ok(())
}
#[cfg(windows)]
fn pictures(dir: &Path) -> anyhow::Result<()> {
    use rillune_core::words::{self, Shape, SystemPen};
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let cover = dir.join("cover.jpg");
    image::RgbImage::from_fn(640, 640, |x, y| {
        let (x, y) = (x as f32 / 640., y as f32 / 640.);
        image::Rgb(if (x - 0.6).hypot(y - 0.6) < 0.22 { [240, 216, 160] } else if x + y > 1. { [80, 180, 168] } else { [32, 62, 100] })
    })
    .save(&cover)?;
    let inter = ["Regular", "Bold"].map(|w| std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../assets/fonts/Inter-{w}.ttf"))).unwrap_or_default());
    let mut pen = SystemPen::new(&inter.each_ref().map(|f| f.as_slice())).ok_or_else(|| anyhow::anyhow!("no text"))?;
    let sets: [(&str, &str, &[&str]); 7] = [
        ("Hidden Lanterns", "The Marble Station", &["Leave a light on", "by the water,", "I will find my own", "way over"]),
        ("One line", "Somebody", &["Only this"]),
        ("A title that goes on and on until nobody can remember how it began", "The Orchestra of the Longest Names in the World", &["And there it was, a sentence that would not come to an end however long one waited for the breath", "that had to follow, and followed it did, and with it another sentence just as long as the first one was", "so we sat by the river and listened to it going on and on past the bridge and past the houses", "until somebody laughed", "and it was quiet"]),
        ("\u{636}\u{648}\u{621} \u{627}\u{644}\u{642}\u{645}\u{631}", "\u{645}\u{62d}\u{637}\u{629} \u{627}\u{644}\u{631}\u{62e}\u{627}\u{645}", &["\u{627}\u{62a}\u{631}\u{643} \u{636}\u{648}\u{621}\u{64b}\u{627} \u{639}\u{646}\u{62f} \u{627}\u{644}\u{645}\u{627}\u{621}", "\u{633}\u{623}\u{62c}\u{62f} \u{637}\u{631}\u{64a}\u{642}\u{64a} (Rillune) \u{648}\u{62d}\u{62f}\u{64a}"]),
        ("\u{6c34}\u{8fba}\u{306e}\u{706f}", "Marble \u{99c5}", &["\u{6c34}\u{306e}\u{305d}\u{3070}\u{306b}\u{706f}\u{308a}\u{3092}\u{6b8b}\u{3057}\u{3066}\u{304a}\u{3044}\u{3066}\u{3001}\u{81ea}\u{5206}\u{306e}\u{9053}\u{306f}\u{81ea}\u{5206}\u{3067}\u{898b}\u{3064}\u{3051}\u{308b}\u{304b}\u{3089}\u{3002}", "Leave a light on"]),
        ("\u{421}\u{432}\u{435}\u{442} \u{443} \u{432}\u{43e}\u{434}\u{44b}", "\u{39c}\u{3b1}\u{3c1}\u{3af}\u{3b1}", &["\u{41e}\u{441}\u{442}\u{430}\u{432}\u{44c} \u{441}\u{432}\u{435}\u{442} \u{443} \u{432}\u{43e}\u{434}\u{44b}", "\u{0906}\u{092a}\u{0915}\u{093e} \u{0930}\u{093e}\u{0938}\u{094d}\u{0924}\u{093e}", "\u{ac15}\u{ac00}\u{c5d0} \u{bd88}\u{c744} \u{b0a8}\u{aca8}\u{c918}"]),
        ("\u{5d0}\u{5d5}\u{5e8} \u{5e2}\u{5dc} \u{5d4}\u{5de}\u{5d9}\u{5dd}", "The Marble Station", &["\u{5d4}\u{5e9}\u{5d0}\u{5d9}\u{5e8}\u{5d5} \u{5d0}\u{5d5}\u{5e8} \u{5dc}\u{5d9}\u{5d3} \u{5d4}\u{5de}\u{5d9}\u{5dd}, \u{5d0}\u{5e0}\u{5d9} \u{5d0}\u{5de}\u{5e6}\u{5d0} \u{5d0}\u{5ea} \u{5d4}\u{5d3}\u{5e8}\u{5da}"]),
    ];
    let at = Instant::now();
    let mut n = 0;
    for (i, (title, artist, lines)) in sets.iter().enumerate() {
        for (shape, name) in Shape::ALL {
            let track = Track { title: title.to_string(), artist: artist.to_string(), ..Track::default() };
            let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            let light = i % 2 == 1;
            let board = words::board(&track, &lines, shape, if light { 0xf0a988 } else { 0x7c6fe0 }, light);
            words::draw(&board, (i != 1).then_some(cover.as_path()), &mut pen).save(dir.join(format!("{i}-{name}.png")))?;
            n += 1;
        }
    }
    println!("{n} pictures, {:.0} ms each, in {}", at.elapsed().as_secs_f64() * 1000. / f64::from(n), dir.display());
    Ok(())
}

/// The middle of five goes, in milliseconds.
fn timed<T>(what: &str, f: impl Fn() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let mut took = Vec::new();
    let mut last = f()?;
    for _ in 0..5 {
        let at = Instant::now();
        last = f()?;
        took.push(at.elapsed().as_secs_f64() * 1000.);
    }
    took.sort_by(f64::total_cmp);
    println!("{what}: {:.0} ms ({:.0} to {:.0})", took[2], took[0], took[4]);
    Ok(last)
}

fn small(dir: &Path) -> anyhow::Result<()> {
    const A: [&str; 12] = ["Glass", "Hidden", "Burning", "Copper", "Ivory", "Restless", "Wandering", "Silver", "Salt", "Amber", "Velvet", "Electric"];
    const B: [&str; 12] = ["Mirrors", "Lanterns", "Embers", "Skyline", "Signals", "Satellites", "Parade", "Meadow", "Cathedral", "Garden", "Station", "Letters"];
    let store = Store::open(&dir.join("library.sqlite"))?;
    let all: Vec<Track> = (0..600)
        .map(|n| Track {
            id: format!("invented:{n}"),
            title: format!("{} {}{}", A[n % 12], B[n / 12 % 12], ["", " at Night", " Again", " II", " Slowly"][n / 144]),
            artist: format!("The {} {}", A[n / 10 % 12], B[(n / 10 * 5 + n / 120) % 12]),
            album: format!("{} {}", B[n / 10 % 12], A[n / 120 % 12]),
            source: if n % 4 == 0 { "YouTube Music" } else { "Local" }.into(),
            location: format!("/invented/{n}.flac"),
            codec: if n % 4 == 0 { "OPUS" } else { "FLAC" }.into(),
            duration: 130. + (n * 37 % 260) as f64,
            modified: if n % 4 == 0 { 0 } else { (NOW - n as i64 * DAY) as u64 },
            ..Track::default()
        })
        .collect();
    store.ingest_all(&all)?;
    Ok(())
}

/// Three years of somebody listening: evenings and weekends, favourites that change with the
/// months, songs passed over, and some on repeat.
fn live(dir: &Path, plays: usize) -> anyhow::Result<()> {
    let mut rng = fastrand::Rng::with_seed(7);
    let library = Connection::open(dir.join("library.sqlite"))?;
    let songs: Vec<(String, f64)> = library.prepare("SELECT id, json_extract(data,'$.duration') FROM tracks ORDER BY rowid")?.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<f64>>(1)?.unwrap_or(200.))))?.collect::<Result<_, _>>()?;
    stats::log_play(&stats::log_path(dir), "none", 0);
    let log = Connection::open(stats::log_path(dir))?;
    log.execute_batch("PRAGMA synchronous=OFF; DELETE FROM plays; BEGIN;")?;
    let mut history = std::collections::HashMap::<usize, (i64, i64, i64)>::new();
    let span = 3 * 365 * DAY;
    let each = 14;
    let sittings = plays / each;
    for s in 0..sittings {
        let day = NOW - span + s as i64 * span / sittings as i64;
        let hour = if rng.f32() < 0.6 { 18 + rng.i64(0..6) } else { rng.i64(7..23) };
        let mut at = (day.div_euclid(DAY) * DAY + hour * 3600).min(NOW - 7200) + rng.i64(0..900);
        let month = (day / (30 * DAY)) as usize;
        let mut song = 0;
        for i in 0..each {
            if i == 0 || rng.f32() > 0.4 {
                // A few hundred songs that change from month to month, and now and then any.
                let near = (month * 131 % songs.len()) + (rng.f32().powi(3) * (songs.len() as f32 * 0.05).max(60.)) as usize;
                song = if rng.f32() < 0.15 { rng.usize(..songs.len()) } else { near % songs.len() };
            } else {
                song = (song + 1) % songs.len();
            }
            let (id, long) = &songs[song];
            let skipped = rng.f32() < 0.12;
            let heard = if skipped { rng.f64() * 25. + 1. } else if rng.f32() < 0.004 { long * rng.i64(3..9) as f64 } else { *long };
            log.prepare_cached("INSERT INTO plays VALUES(?1,?2)")?.execute(params![id, at])?;
            let mut left = heard;
            while left > 0. {
                let piece = left.min(30.);
                at += piece as i64;
                left -= piece;
                log.prepare_cached("INSERT INTO listened VALUES(?1,?2,?3)")?.execute(params![id, at, piece])?;
            }
            let h = history.entry(song).or_default();
            *h = (at, h.1 + 1, h.2 + i64::from(skipped));
            at += 1;
        }
    }
    log.execute_batch("COMMIT;")?;
    library.execute_batch("PRAGMA synchronous=OFF; BEGIN; DELETE FROM history;")?;
    for (song, (at, count, skips)) in history {
        library.prepare_cached("INSERT INTO history VALUES(?1,?2,?3,?4)")?.execute(params![songs[song].0, at, count, skips])?;
    }
    library.execute_batch("UPDATE tracks SET data=json_set(data,'$.liked',json('true')) WHERE rowid%9=0; COMMIT;")?;
    Ok(())
}
