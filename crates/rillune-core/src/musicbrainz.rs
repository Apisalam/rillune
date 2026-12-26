//! What a file does not say about itself, from MusicBrainz: who it is by, the record it is
//! on, how it is written, and the front of it from the Cover Art Archive.
//!
//! Only songs whose own tags leave it open are asked about, by what their file and folder
//! are called and how long they are. An answer is taken when it can be nothing else, and is
//! written into the library, never into the file. One question a second, as the service
//! asks for; what was answered is kept, and what was not is asked again after a month.

use crate::{
    model::{Settings, Track},
    source::http,
    store::Store,
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// How many songs have been filled in since the start.
static FILLED: AtomicU64 = AtomicU64::new(0);
static RUNS: AtomicBool = AtomicBool::new(false);
static MAY: AtomicBool = AtomicBool::new(false);
const PAUSE: Duration = Duration::from_millis(1100);
const AGAIN: i64 = 30 * 86_400;
/// How far apart two lengths of the same recording are at most, in seconds.
const NEAR: f64 = 4.;

/// Who asks: Rillune and where it is found, nothing of the listener.
pub(crate) const AGENT: &str = concat!("Rillune/", env!("CARGO_PKG_VERSION"), " ( https://github.com/", "Apisalam/rillune", " )");

/// A window or an app says once that questions may be asked. A test never does.
pub fn allow() {
    MAY.store(true, Ordering::Relaxed);
}
/// Whether a window or an app said so.
pub(crate) fn may() -> bool {
    MAY.load(Ordering::Relaxed)
}
/// Waits until a second has gone by since the last question, whoever asked it: the files
/// being looked up and an artist's page take turns, one a second, as MusicBrainz asks.
pub(crate) fn turn() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(at) = *last
        && at.elapsed() < PAUSE
    {
        std::thread::sleep(PAUSE - at.elapsed().min(PAUSE));
    }
    *last = Some(Instant::now());
}
/// Changes whenever a song was filled in.
pub fn filled() -> u64 {
    FILLED.load(Ordering::Relaxed)
}

/// What a file's name and folders give away.
#[derive(Clone, Debug, Default, PartialEq)]
struct Guess {
    title: String,
    artist: String,
    album: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Answer {
    title: String,
    artist: String,
    album: String,
    /// The record's number, under which its front is found.
    release: String,
    isrc: String,
}

/// Whether a song's own tags leave something open that can be looked up.
fn open(t: &Track) -> bool {
    t.is_local() && t.duration > 20. && (t.artist.trim().is_empty() || t.artist.eq_ignore_ascii_case("unknown artist") || t.album.trim().is_empty())
}

/// "03 - Name (Official Audio)" without what is not its name.
fn tidy(text: &str) -> String {
    let mut s = text.replace('_', " ");
    // A number in front: a track's, of two or three digits, or with a dot or a dash after it.
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    let rest = &s[digits..];
    let cut = rest.trim_start_matches([' ', '.', '-', ')']);
    if (1..=3).contains(&digits) && !cut.is_empty() && cut.len() < rest.len() && (digits >= 2 || !rest.starts_with(' ')) {
        s = cut.to_owned();
    }
    for mark in ["official", "lyric", "audio", "video", "visuali", "remaster", "hd", "hq", "320", "explicit", "clean"] {
        for (a, b) in [('(', ')'), ('[', ']')] {
            // The marks are plain letters, and every other letter keeps its place this way.
            let lower = s.to_ascii_lowercase();
            if let Some(from) = lower.rfind(a)
                && let Some(to) = lower[from..].find(b)
                && lower[from..from + to].contains(mark)
            {
                s.replace_range(from..from + to + 1, "");
            }
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(['-', ' ']).to_owned()
}

fn guess(t: &Track) -> Guess {
    let path = Path::new(&t.location);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    // A title from a tag stands; one that is only the file's name is taken apart.
    let named = t.title == stem;
    let text = if named { tidy(&stem) } else { t.title.clone() };
    let mut g = Guess { title: text.clone(), artist: t.artist.trim().to_owned(), album: t.album.trim().to_owned() };
    if g.artist.eq_ignore_ascii_case("unknown artist") {
        g.artist.clear();
    }
    if named
        && g.artist.is_empty()
        && let Some((who, what)) = text.split_once(" - ").or_else(|| text.split_once(" \u{2013} "))
        && !who.trim().is_empty()
        && !what.trim().is_empty()
    {
        g.artist = tidy(who);
        g.title = tidy(what.rsplit(" - ").next().unwrap_or(what));
    }
    // "Artist/Album/01 Song", or "Artist - Album/01 Song". What the listener is called on this
    // computer is no artist, and nobody else's business.
    let folder = |n: usize| path.ancestors().nth(n).filter(|p| !somebody(p)).and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    if g.artist.is_empty() {
        if let Some((who, record)) = folder(1).split_once(" - ") {
            g.artist = who.trim().to_owned();
            g.album = if g.album.is_empty() { tidy(record) } else { g.album };
        } else if !ordinary(&folder(2)) && !ordinary(&folder(1)) {
            g.artist = folder(2);
            g.album = if g.album.is_empty() { tidy(&folder(1)) } else { g.album };
        }
    }
    g
}

/// Whether a folder is a person's own on this computer, or on another: `C:\Users\Jane`,
/// `/home/jane`, `/media/jane`.
fn somebody(folder: &Path) -> bool {
    let named = |p: Option<&Path>| p.and_then(Path::file_name).map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let above = folder.parent();
    let own = ["USERPROFILE", "HOME"].iter().filter_map(std::env::var_os).any(|home| Path::new(&home).file_name().is_some_and(|n| folder.file_name() == Some(n)));
    own || matches!(named(above).as_str(), "users" | "home") || named(above) == "media" && matches!(named(above.and_then(Path::parent)).as_str(), "" | "run") && above.is_some_and(|a| a.starts_with("/"))
}

/// Folders that say nothing about what is in them.
fn ordinary(name: &str) -> bool {
    let n = name.to_lowercase();
    n.is_empty() || ["music", "musik", "songs", "download", "audio", "media", "mp3", "flac", "desktop", "documents", "rillune", "users", "home", "storage", "emulated", "sdcard", "playlist", "mix"].iter().any(|w| n.contains(w))
}

/// Letters and digits alone, so that two ways to write a name compare as one.
fn plain(text: &str) -> String {
    let base = text.split(['(', '[']).next().unwrap_or(text);
    let base = if base.trim().is_empty() { text } else { base };
    base.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect()
}

fn term(text: &str) -> String {
    let kept: String = text.chars().map(|c| if c == '"' || c == '\\' || c.is_control() { ' ' } else { c }).take(120).collect();
    format!("\"{}\"", kept.trim())
}

fn question(g: &Guess) -> String {
    let mut q = format!("recording:{}", term(&g.title));
    if !g.artist.is_empty() {
        q.push_str(&format!(" AND artist:{}", term(&g.artist)));
    }
    q
}

/// The recording that is meant, if it can be no other.
fn choose(g: &Guess, seconds: f64, v: &Value) -> Option<Answer> {
    struct One<'a> {
        v: &'a Value,
        artist: String,
        off: f64,
    }
    let mut fit: Vec<One> = v["recordings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["score"].as_u64().unwrap_or(0) >= 80 && plain(r["title"].as_str().unwrap_or_default()) == plain(&g.title))
        .filter_map(|v| {
            let artist: String = v["artist-credit"].as_array()?.iter().map(|c| format!("{}{}", c["name"].as_str().unwrap_or_default(), c["joinphrase"].as_str().unwrap_or_default())).collect();
            let off = v["length"].as_f64().map_or(f64::MAX, |ms| (ms / 1000. - seconds).abs());
            Some(One { v, artist, off })
        })
        .collect();
    if g.artist.is_empty() {
        // Nothing says who it is by: only a song of that name and that length by one alone.
        fit.retain(|o| o.off <= 2.);
        let first = fit.first().map(|o| plain(&o.artist))?;
        if fit.iter().any(|o| plain(&o.artist) != first) {
            return None;
        }
    } else {
        let who = plain(&g.artist);
        fit.retain(|o| {
            let a = plain(&o.artist);
            (a == who || a.starts_with(&who) || who.starts_with(&a)) && (o.off <= NEAR || o.off == f64::MAX)
        });
    }
    fit.sort_by(|a, b| a.off.total_cmp(&b.off));
    let best = fit.first()?;
    // A record of their own rather than a collection, the one that was guessed before all.
    let releases = fit.iter().filter(|o| plain(&o.artist) == plain(&best.artist)).flat_map(|o| o.v["releases"].as_array().into_iter().flatten());
    let rank = |r: &Value| {
        let group = &r["release-group"];
        let kinds: Vec<&str> = group["secondary-types"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let guessed = !g.album.is_empty() && plain(r["title"].as_str().unwrap_or_default()) == plain(&g.album);
        let kind = match group["primary-type"].as_str() {
            Some("Album") => 0,
            Some("EP") => 1,
            Some("Single") => 2,
            _ => 3,
        };
        (!guessed, r["status"].as_str() != Some("Official"), !kinds.is_empty(), kind, r["date"].as_str().filter(|d| d.len() >= 4).unwrap_or("9999").to_owned())
    };
    let release = releases.min_by_key(|r| rank(r));
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    Some(Answer {
        title: text(&best.v["title"]),
        artist: best.artist.trim().to_owned(),
        album: release.map(|r| text(&r["title"])).unwrap_or_default(),
        release: release.map(|r| text(&r["id"])).filter(|id| id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).unwrap_or_default(),
        isrc: best.v["isrcs"][0].as_str().unwrap_or_default().to_owned(),
    })
}

/// Only what was open is filled in.
fn fill(t: &mut Track, a: &Answer) {
    let stem = Path::new(&t.location).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if t.title == stem && !a.title.is_empty() {
        t.title.clone_from(&a.title);
    }
    if t.artist.trim().is_empty() || t.artist.eq_ignore_ascii_case("unknown artist") {
        t.artist.clone_from(&a.artist);
    }
    if t.album.trim().is_empty() {
        t.album.clone_from(&a.album);
    }
    if t.cover.is_none() && t.thumbnail.is_empty() && !a.release.is_empty() {
        t.thumbnail = format!("https://coverartarchive.org/release/{}/front-500", a.release);
    }
    if t.isrc.is_empty() {
        t.isrc.clone_from(&a.isrc);
    }
}

fn ask(g: &Guess) -> Result<Value> {
    let url = url::Url::parse_with_params("https://musicbrainz.org/ws/2/recording", &[("query", question(g).as_str()), ("fmt", "json"), ("limit", "25")])?;
    for wait in [0, 2, 4, 8, 15] {
        std::thread::sleep(Duration::from_secs(wait));
        turn();
        let answer = http::client().get(url.clone()).header("User-Agent", AGENT).header("Accept", "application/json").send()?;
        // It is busy, or we are too quick.
        if matches!(answer.status().as_u16(), 429 | 502 | 503 | 504) {
            continue;
        }
        return Ok(serde_json::from_slice(&http::body(answer.error_for_status()?, 4 * 1024 * 1024)?)?);
    }
    anyhow::bail!("MusicBrainz is busy")
}

fn table(database: &Path) -> Result<Connection> {
    let c = Connection::open(database)?;
    c.busy_timeout(Duration::from_secs(4))?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS looked_up(id TEXT PRIMARY KEY, at INTEGER NOT NULL, data TEXT NOT NULL)")?;
    Ok(c)
}

/// The songs that leave something open and were not asked about lately.
fn pending(c: &Connection, now: i64) -> Result<Vec<Track>> {
    let mut st = c.prepare("SELECT t.data FROM tracks t LEFT JOIN looked_up l ON l.id = t.id WHERE t.local = 1 AND (t.artist = '' OR t.album = '' OR lower(t.artist) = 'unknown artist') AND (l.id IS NULL OR l.at < ?1 OR l.at > ?2 OR l.data <> '') LIMIT 5000")?;
    // Noted while the clock was ahead, it would else not be asked about for years.
    let rows = st.query_map([now - AGAIN, now + 86_400], |r| r.get::<_, String>(0))?;
    Ok(rows.flatten().filter_map(|d| serde_json::from_str::<Track>(&d).ok()).filter(open).collect())
}

fn known(c: &Connection, id: &str) -> Option<Answer> {
    let data: Option<String> = c.query_row("SELECT data FROM looked_up WHERE id=?", [id], |r| r.get(0)).optional().ok()?;
    serde_json::from_str(&data?).ok()
}

/// Looks up, in the background, what the library's files leave open. Asked while it already
/// does that, it changes nothing.
pub fn start(database: PathBuf) {
    if !MAY.load(Ordering::Relaxed) || RUNS.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("rillune-musicbrainz".into()).spawn(move || {
        let _ = crate::outside::guarded("The look-up stopped.", || work(&database));
        RUNS.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        RUNS.store(false, Ordering::Release);
    }
}

fn work(database: &Path) -> Result<()> {
    let c = table(database)?;
    let store = Store::open(database)?;
    let mut failed = 0;
    for t in pending(&c, crate::integrations::unix_now())? {
        // Offline, or not wanted any more: at once.
        let settings: Settings = store.state("settings").unwrap_or_default();
        if settings.offline || !settings.look_up {
            break;
        }
        let answer = match known(&c, &t.id) {
            Some(a) => Some(a),
            None => {
                let g = guess(&t);
                if g.title.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
                    None
                } else {
                    match ask(&g) {
                        Ok(v) => {
                            failed = 0;
                            choose(&g, t.duration, &v)
                        }
                        Err(_) => {
                            failed += 1;
                            if failed >= 5 {
                                break;
                            }
                            continue;
                        }
                    }
                }
            }
        };
        let data = answer.as_ref().and_then(|a| serde_json::to_string(a).ok()).unwrap_or_default();
        c.execute("INSERT INTO looked_up VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET at=excluded.at, data=excluded.data", params![t.id, crate::integrations::unix_now(), data])?;
        let Some(answer) = answer else { continue };
        // As it is now: it may have been liked or played meanwhile.
        let Some(mut now) = store.get(&t.id)? else { continue };
        let before = now.clone();
        fill(&mut now, &answer);
        if now != before {
            store.upsert(&now)?;
            FILLED.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(path: &str, seconds: f64) -> Track {
        let stem = Path::new(path).file_stem().unwrap().to_string_lossy().into_owned();
        Track { id: path.into(), title: stem, source: "Local".into(), location: path.into(), duration: seconds, ..Track::default() }
    }
    fn of(path: &str) -> (String, String, String) {
        let g = guess(&file(path, 200.));
        (g.artist, g.title, g.album)
    }
    #[test]
    fn a_file_and_its_folders_give_away_what_it_is() {
        let s = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(of("/m/Music/Ida Fenn - Paper Boats.mp3"), s("Ida Fenn", "Paper Boats", ""));
        assert_eq!(of("/m/Music/Ida_Fenn_-_Paper_Boats_(Official Audio).mp3"), s("Ida Fenn", "Paper Boats", ""));
        assert_eq!(of("/m/Ida Fenn/Small Hours/03 - Paper Boats.flac"), s("Ida Fenn", "Paper Boats", "Small Hours"));
        assert_eq!(of("/m/Ida Fenn - Small Hours/3. Paper Boats.flac"), s("Ida Fenn", "Paper Boats", "Small Hours"));
        assert_eq!(of("/m/Music/Downloads/1979.mp3"), s("", "1979", ""));
        assert_eq!(of("/m/Music/Downloads/99 Problems.mp3").1, "Problems", "a number in front is taken for a track's");
        assert_eq!(of("/m/Music/Downloads/7 Rings.mp3").1, "7 Rings");
    }
    #[test]
    fn what_the_listener_is_called_here_is_told_to_nobody() {
        for path in ["C:/Users/Jane Doe/Stuff/03 - Song.mp3", "C:/Users/Jane Doe/03 - Song.mp3", "/home/jane/stuff/Song.mp3", "/media/jane/stick/Song.mp3", "/run/media/jane/stick/Song.mp3"] {
            let g = guess(&file(path, 200.));
            assert!(!question(&g).to_lowercase().contains("jane"), "{path}: {}", question(&g));
        }
        assert_eq!(of("C:/Users/Jane/Music/Ida Fenn/Small Hours/01 Song.mp3").0, "Ida Fenn");
        assert_eq!(of("D:/Media/Ida Fenn/Small Hours/01 Song.mp3").0, "Ida Fenn");
    }
    #[test]
    fn a_broken_name_or_answer_is_no_more_than_that() {
        // As long in lower case as before, with every letter at another place.
        assert_eq!(tidy("İẞİẞ (Official Video)"), "İẞİẞ");
        let g = Guess { title: "Paper Boats".into(), artist: "Ida Fenn".into(), album: "Small Hours".into() };
        let good = json!({"recordings": [one("Paper Boats", "Ida Fenn", 201_000, 95), one("Paper Boats", "Someone Else", 200_000, 100)]}).to_string();
        let name = "/m/İda Fenn - Small Hours/03 - Paper_ẞoats [HD] (Official Audio) - x.mp3";
        crate::outside::broken::all("musicbrainz", 6000, &[good.as_bytes(), name.as_bytes()], |b| {
            let text = crate::outside::text(b);
            tidy(&text);
            question(&guess(&file(&format!("/m/{text}/x"), 200.)));
            if let Ok(v) = serde_json::from_slice(b) {
                let _ = choose(&g, 200., &v);
            }
        });
    }
    fn one(title: &str, artist: &str, ms: u64, score: u64) -> Value {
        json!({"score": score, "title": title, "length": ms, "artist-credit": [{"name": artist}], "isrcs": ["XX0000000001"], "releases": [
            {"id": "11111111-1111-1111-1111-111111111111", "title": "Best Of", "status": "Official", "date": "2001", "release-group": {"primary-type": "Album", "secondary-types": ["Compilation"]}},
            {"id": "22222222-2222-2222-2222-222222222222", "title": "Small Hours", "status": "Official", "date": "2004-05-01", "release-group": {"primary-type": "Album"}}]})
    }
    #[test]
    fn an_answer_is_taken_only_when_it_can_be_no_other() {
        let g = Guess { title: "Paper Boats".into(), artist: "Ida Fenn".into(), album: String::new() };
        let a = choose(&g, 200., &json!({"recordings": [one("Paper Boats", "Someone Else", 200_000, 100), one("Paper Boats", "Ida Fenn", 201_000, 95)]})).unwrap();
        assert_eq!((a.artist.as_str(), a.album.as_str(), a.release.as_str()), ("Ida Fenn", "Small Hours", "22222222-2222-2222-2222-222222222222"));
        assert!(choose(&g, 260., &json!({"recordings": [one("Paper Boats", "Ida Fenn", 201_000, 100)]})).is_none(), "another length is another recording");
        assert!(choose(&g, 200., &json!({"recordings": [one("Paper Planes", "Ida Fenn", 201_000, 100)]})).is_none());
        let alone = Guess { artist: String::new(), ..g };
        assert!(choose(&alone, 200., &json!({"recordings": [one("Paper Boats", "Ida Fenn", 200_500, 100), one("Paper Boats", "Someone Else", 199_000, 100)]})).is_none(), "two may be meant");
        assert_eq!(choose(&alone, 200., &json!({"recordings": [one("Paper Boats", "Ida Fenn", 200_500, 100), one("Paper Boats", "Someone Else", 150_000, 100)]})).unwrap().artist, "Ida Fenn");
        assert!(choose(&alone, 200., &json!({})).is_none());
    }
    #[test]
    fn only_what_a_file_leaves_open_is_filled_in() {
        let a = Answer { title: "Paper Boats".into(), artist: "Ida Fenn".into(), album: "Small Hours".into(), release: "22222222-2222-2222-2222-222222222222".into(), isrc: String::new() };
        let mut t = file("/m/01 paper boats.mp3", 200.);
        assert!(open(&t));
        fill(&mut t, &a);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Paper Boats", "Ida Fenn", "Small Hours"));
        assert_eq!(t.thumbnail, "https://coverartarchive.org/release/22222222-2222-2222-2222-222222222222/front-500");
        assert!(!open(&t));
        let mut own = Track { title: "My Name".into(), artist: "My Artist".into(), cover: Some("c.jpg".into()), ..file("/m/x.mp3", 200.) };
        fill(&mut own, &a);
        assert_eq!((own.title.as_str(), own.artist.as_str(), own.album.as_str(), own.thumbnail.as_str()), ("My Name", "My Artist", "Small Hours", ""));
    }
    #[test]
    fn a_question_holds_nothing_that_would_end_it() {
        let g = Guess { title: "Say \"Hi\" \\".into(), artist: "A".into(), album: String::new() };
        assert_eq!(question(&g), "recording:\"Say  Hi\" AND artist:\"A\"");
    }
    #[test]
    fn nothing_is_asked_unless_it_was_allowed() {
        start(PathBuf::from("/nowhere/library.sqlite"));
        assert!(!RUNS.load(Ordering::Relaxed));
    }
    #[test]
    #[ignore = "reaches musicbrainz.org"]
    fn live_a_song_without_tags_is_found() {
        let t = file("/m/Music/Kevin MacLeod - Carefree.mp3", 205.);
        let g = guess(&t);
        let a = choose(&g, t.duration, &ask(&g).unwrap());
        println!("{a:?}");
        assert_eq!(a.unwrap().artist, "Kevin MacLeod");
    }
}
