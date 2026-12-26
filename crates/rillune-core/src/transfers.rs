//! The downloads: two at a time, each of which can be stopped, gone on with and tried
//! again, and all of which are still there after a restart.

use crate::{
    model::Track,
    provider::Tools,
    render::{self, Extras, Options},
    source::Quality,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// How many are made at once.
const HANDS: usize = 2;
/// Finished ones that are remembered.
const REMEMBERED: usize = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    #[default]
    Waiting,
    Running,
    Paused,
    Done,
    Failed,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u64,
    pub track: Track,
    pub options: Options,
    pub stage: Stage,
    /// How much of it is done, 0 to 1. Fetching is the first part, making the second.
    pub done: f32,
    /// What is being done, for the listener.
    pub doing: String,
    /// Bytes that came and are to come, while they are fetched.
    pub bytes: (u64, u64),
    /// Seconds left, when that can be told.
    pub left: Option<f32>,
    pub files: Vec<PathBuf>,
    pub size: u64,
    pub error: String,
    pub at: i64,
}

/// What a download needs to know of the program.
#[derive(Clone)]
pub struct Place {
    pub tools: Tools,
    pub folder: PathBuf,
    pub cache: PathBuf,
    pub covers: PathBuf,
    pub lyrics: PathBuf,
    pub database: PathBuf,
    pub lyrics_source: String,
    pub quality: Quality,
    pub offline: bool,
}

struct Inner {
    items: Vec<Item>,
    stops: HashMap<u64, Arc<AtomicBool>>,
    place: Place,
    next: u64,
    running: usize,
    /// How often the list has changed.
    changes: u64,
    /// Something has finished that the window has not been told of.
    news: Vec<(Item, bool)>,
}

#[derive(Clone)]
pub struct Transfers {
    inner: Arc<Mutex<Inner>>,
    /// Where the list is kept, and which change of it was written last. The list itself is free
    /// while the disk is busy.
    disk: Arc<Mutex<(PathBuf, u64)>>,
    wake: fn(),
}

impl Transfers {
    pub fn open(data: &Path, place: Place, wake: fn()) -> Self {
        let file = data.join("downloads.json");
        let mut items = saved(&file);
        for i in &mut items {
            // What was under way when the program ended begins again.
            if i.stage == Stage::Running {
                i.stage = Stage::Waiting;
            }
            (i.done, i.left) = (if i.stage == Stage::Done { 1. } else { 0. }, None);
        }
        let next = items.iter().map(|i| i.id).max().unwrap_or(0).wrapping_add(1);
        let it = Self { inner: Arc::new(Mutex::new(Inner { items, stops: HashMap::new(), place, next, running: 0, changes: 0, news: Vec::new() })), disk: Arc::new(Mutex::new((file, 0))), wake };
        it.work();
        it
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Keeps the list for the next time Rillune is opened.
    fn save(&self) {
        let (bytes, now) = {
            let mut l = self.lock();
            l.changes += 1;
            (serde_json::to_vec(&l.items), l.changes)
        };
        let mut disk = self.disk.lock().unwrap_or_else(|p| p.into_inner());
        // Another change may have been here in between, with a newer list.
        if let Ok(bytes) = bytes
            && disk.1 < now
            && crate::outside::write(&disk.0, &bytes, false).is_ok()
        {
            disk.1 = now;
        }
    }
    pub fn configure(&self, place: Place) {
        self.lock().place = place;
        self.work();
    }
    /// Every download, newest first.
    pub fn list(&self) -> Vec<Item> {
        let mut all = self.lock().items.clone();
        all.reverse();
        all
    }
    /// Running and waiting, and how much of them is done.
    pub fn under_way(&self) -> (usize, f32) {
        let l = self.lock();
        let on: Vec<f32> = l.items.iter().filter(|i| matches!(i.stage, Stage::Running | Stage::Waiting)).map(|i| i.done).collect();
        (on.len(), if on.is_empty() { 0. } else { on.iter().sum::<f32>() / on.len() as f32 })
    }
    pub fn news(&self) -> Vec<(Item, bool)> {
        std::mem::take(&mut self.lock().news)
    }
    /// The last download of a song that is there.
    pub fn of(&self, id: &str) -> Option<Item> {
        self.lock().items.iter().rev().find(|i| i.track.id == id && !matches!(i.stage, Stage::Failed)).cloned()
    }
    /// Ask for songs. Those that may not be saved are left out; how many are asked for
    /// comes back, and why the rest are not.
    pub fn add(&self, tracks: &[Track], options: &Options) -> (usize, Option<&'static str>) {
        let (mut n, mut why) = (0, None);
        {
            let mut l = self.lock();
            for t in tracks {
                if let Err(e) = render::may(t) {
                    why = Some(e);
                    continue;
                }
                // Asked for already, in the same way: once is enough.
                if l.items.iter().any(|i| i.track.id == t.id && i.options == *options && matches!(i.stage, Stage::Waiting | Stage::Running | Stage::Paused)) {
                    continue;
                }
                let id = l.next;
                l.next = l.next.wrapping_add(1);
                let mut track = t.clone();
                track.stream = None;
                l.items.push(Item { id, track, options: options.clone(), at: crate::integrations::unix_now(), ..Item::default() });
                n += 1;
            }
            let finished = l.items.iter().filter(|i| i.stage == Stage::Done).count();
            let mut over = finished.saturating_sub(REMEMBERED);
            l.items.retain(|i| {
                let go = over > 0 && i.stage == Stage::Done;
                over -= usize::from(go);
                !go
            });
        }
        self.save();
        self.work();
        (n, why)
    }
    fn turn(&self, id: Option<u64>, from: &[Stage], to: Stage) {
        {
            let mut l = self.lock();
            let mut stop = Vec::new();
            for i in l.items.iter_mut().filter(|i| id.is_none_or(|id| i.id == id) && from.contains(&i.stage)) {
                if i.stage == Stage::Running {
                    stop.push(i.id);
                }
                i.stage = to;
                (i.done, i.left, i.error) = (0., None, String::new());
            }
            for id in stop {
                if let Some(s) = l.stops.remove(&id) {
                    s.store(true, Ordering::Release);
                }
            }
        }
        self.save();
        self.work();
        (self.wake)();
    }
    pub fn pause(&self, id: Option<u64>) {
        self.turn(id, &[Stage::Running, Stage::Waiting], Stage::Paused);
    }
    pub fn go_on(&self, id: Option<u64>) {
        self.turn(id, &[Stage::Paused], Stage::Waiting);
    }
    pub fn again(&self, id: Option<u64>) {
        self.turn(id, &[Stage::Failed], Stage::Waiting);
    }
    /// Forget one. The file it made stays where it is.
    pub fn remove(&self, id: u64) {
        {
            let mut l = self.lock();
            if let Some(s) = l.stops.remove(&id) {
                s.store(true, Ordering::Release);
            }
            l.items.retain(|i| i.id != id);
        }
        self.save();
        self.work();
        (self.wake)();
    }
    pub fn forget_finished(&self) {
        self.lock().items.retain(|i| i.stage != Stage::Done);
        self.save();
    }

    /// Start as many as may run.
    fn work(&self) {
        loop {
            let mut l = self.lock();
            if l.running >= HANDS || l.place.offline {
                return;
            }
            let Some(at) = l.items.iter().position(|i| i.stage == Stage::Waiting) else { return };
            let stop = Arc::new(AtomicBool::new(false));
            let id = l.items[at].id;
            l.items[at].stage = Stage::Running;
            l.items[at].doing = "Fetching".into();
            l.stops.insert(id, stop.clone());
            l.running += 1;
            let (item, place) = (l.items[at].clone(), l.place.clone());
            drop(l);
            let me = self.clone();
            let started = std::thread::Builder::new().name("rillune-download".into()).spawn(move || {
                // One that falls over leaves its place to the next.
                let result = crate::outside::guarded("The file could not be made. Try again.", || me.one(&item, &place, &stop));
                me.end(id, &stop, result);
            });
            if started.is_err() {
                let mut l = self.lock();
                l.running -= 1;
                l.stops.remove(&id);
                if let Some(i) = l.items.iter_mut().find(|i| i.id == id) {
                    (i.stage, i.error) = (Stage::Failed, "This computer is too busy to begin. Try again.".into());
                }
                return;
            }
        }
    }
    fn tell(&self, id: u64, change: impl FnOnce(&mut Item)) {
        if let Some(i) = self.lock().items.iter_mut().find(|i| i.id == id && i.stage == Stage::Running) {
            change(i);
        }
        (self.wake)();
    }
    fn one(&self, item: &Item, place: &Place, stop: &Arc<AtomicBool>) -> anyhow::Result<(Vec<PathBuf>, Track)> {
        let canceled = || stop.load(Ordering::Acquire);
        let begun = Instant::now();
        let mut last = Instant::now();
        let mut say = |share: f32, doing: &str, bytes: (u64, u64)| {
            if last.elapsed().as_millis() < 120 && share < 1. {
                return;
            }
            last = Instant::now();
            let spent = begun.elapsed().as_secs_f32();
            let left = (share > 0.04 && spent > 1.5).then(|| spent * (1. - share) / share);
            self.tell(item.id, |i| (i.done, i.doing, i.bytes, i.left) = (share, doing.to_owned(), bytes, left));
        };
        let wanted = match item.options.format.as_str() {
            // For a file that is made anew the best there is; as it is, what is heard.
            "flac" | "wav" => Quality::Max,
            _ => place.quality.max(Quality::High),
        };
        let (found, file) = render::recording(&place.tools, &item.track, &place.cache, wanted, &canceled, &mut |have, all| {
            let share = if all > 0 { have as f32 / all as f32 } else { 0. };
            say(share * 0.7, "Fetching", (have, all));
        })?;
        anyhow::ensure!(!canceled(), "Canceled");
        let mut track = item.track.clone();
        if track.duration <= 0. {
            track.duration = found.duration;
        }
        track.codec = found.codec;
        (track.bitrate, track.sample_rate, track.bit_depth) = (found.bitrate, found.sample_rate, found.bit_depth);
        let mut extras = Extras::default();
        if item.options.cover {
            extras.cover = track.cover.clone().filter(|c| c.is_file()).or_else(|| crate::library::kept_thumbnail(&track, &place.covers)).or_else(|| crate::library::thumbnail(&track, &place.covers, &crate::work::Ticket::detached()).ok().flatten());
        }
        if item.options.lyrics
            && !canceled()
            && let Ok(l) = crate::lyrics::fetch(&track, &place.lyrics, &place.lyrics_source, &crate::work::Ticket::detached())
        {
            extras.lyrics = render::lyric_text(&l);
        }
        say(0.7, "Making the file", (0, 0));
        let folder = if item.options.folder.trim().is_empty() { place.folder.clone() } else { PathBuf::from(item.options.folder.trim()) };
        let files = render::make(&place.tools.ffmpeg, &file, &track, &item.options, &folder, &extras, &canceled, &mut |p| say(0.7 + p * 0.3, "Making the file", (0, 0)));
        Ok((files?, track))
    }
    fn end(&self, id: u64, stop: &Arc<AtomicBool>, result: anyhow::Result<(Vec<PathBuf>, Track)>) {
        let database = self.lock().place.database.clone();
        let covers = self.lock().place.covers.clone();
        let mut files = Vec::new();
        if let Ok((made, _)) = &result {
            files.clone_from(made);
            // What has been made is a song of the listener's own from here on.
            for f in made {
                let _ = crate::download::index_track(f, &database, &covers);
            }
        }
        {
            let mut l = self.lock();
            l.running -= 1;
            // One that was asked for again in the meantime has another flag by now.
            let mine = l.stops.get(&id).is_some_and(|s| Arc::ptr_eq(s, stop));
            if mine {
                l.stops.remove(&id);
            }
            let stopped = stop.load(Ordering::Acquire);
            let mut news = None;
            if let Some(i) = l.items.iter_mut().find(|i| i.id == id)
                && i.stage == Stage::Running
                && (mine || result.is_ok())
            {
                match result {
                    Ok(_) => {
                        i.size = files.iter().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
                        (i.stage, i.done, i.left, i.files) = (Stage::Done, 1., None, files);
                        i.error.clear();
                        news = Some((i.clone(), true));
                    }
                    Err(_) if stopped => i.stage = Stage::Paused,
                    Err(e) => {
                        (i.stage, i.left, i.error) = (Stage::Failed, None, crate::outside::said(&e));
                        news = Some((i.clone(), false));
                    }
                }
            }
            l.news.extend(news);
        }
        self.save();
        self.work();
        (self.wake)();
    }
}

/// The list of the last time. One that cannot be read is put aside, and one download in it
/// that cannot is left out.
fn saved(file: &Path) -> Vec<Item> {
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    match serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) {
        Ok(all) => all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        Err(_) => {
            crate::outside::set_aside(file);
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, time::Duration};

    struct Bench {
        dir: PathBuf,
        place: Place,
    }
    fn bench(name: &str) -> Option<Bench> {
        let tools = Tools::discover("", "");
        if !tools.ffmpeg.is_file() {
            eprintln!("skipped: FFmpeg is not installed here");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("rillune-transfers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let place = Place {
            tools,
            folder: dir.join("out"),
            cache: dir.join("cache"),
            covers: dir.join("covers"),
            lyrics: dir.join("lyrics"),
            database: dir.join("library.sqlite"),
            lyrics_source: "auto".into(),
            quality: Quality::High,
            offline: false,
        };
        Some(Bench { dir, place })
    }
    impl Bench {
        fn song(&self, n: usize, seconds: u32) -> Track {
            let path = self.dir.join(format!("{n}.flac"));
            assert!(Command::new(&self.place.tools.ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=f=300:d={seconds}"), "-ac", "2"]).arg(&path).status().unwrap().success());
            Track { id: format!("t{n}"), title: format!("Song {n}"), artist: "A".into(), source: "Local".into(), location: path.to_string_lossy().into_owned(), duration: f64::from(seconds), ..Track::default() }
        }
        fn open(&self) -> Transfers {
            Transfers::open(&self.dir, self.place.clone(), || {})
        }
        fn options(&self) -> Options {
            Options { format: "mp3-192".into(), lyrics: false, cover: false, ..Options::default() }
        }
    }
    fn until(t: &Transfers, what: impl Fn(&[Item]) -> bool) -> Vec<Item> {
        for _ in 0..1500 {
            let l = t.list();
            if what(&l) {
                return l;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{:?}", t.list());
    }

    #[test]
    fn a_torn_list_is_put_aside_and_a_strange_entry_left_out() {
        let dir = std::env::temp_dir().join(format!("rillune-transfers-torn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("downloads.json");
        std::fs::write(&file, br#"[{"id":18446744073709551615,"stage":"Paused"},{"id":"x"},7,{"id":2,"stage":"Later"}]"#).unwrap();
        let all = saved(&file);
        assert_eq!((all.len(), all[0].stage), (1, Stage::Paused));
        std::fs::write(&file, b"[{\"id\":1,").unwrap();
        assert!(saved(&file).is_empty());
        assert_eq!(std::fs::read(dir.join("downloads.json.unreadable")).unwrap(), b"[{\"id\":1,");
        assert!(!file.exists());
        crate::outside::broken::all("downloads.json", 4000, &[serde_json::to_string(&[Item::default()]).unwrap().as_bytes()], |b| {
            if let Ok(all) = serde_json::from_slice::<Vec<serde_json::Value>>(b) {
                all.into_iter().for_each(|v| drop(serde_json::from_value::<Item>(v)));
            }
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A TIDAL song an earlier build still had waiting is not fetched when Rillune opens, nor
    /// when it is tried again: it says why, and no file or folder is made for it.
    #[test]
    fn a_tidal_song_left_waiting_by_an_earlier_build_is_refused() {
        let Some(b) = bench("tidal") else { return };
        let theirs = Track { id: "tidal:1".into(), source_id: "1".into(), title: "Theirs".into(), source: "TIDAL".into(), location: "https://tidal.com/browse/track/1".into(), ..Track::default() };
        let item = Item { id: 1, track: theirs.clone(), options: b.options(), ..Item::default() };
        std::fs::write(b.dir.join("downloads.json"), serde_json::to_vec(&[item]).unwrap()).unwrap();
        let t = b.open();
        for _ in 0..2 {
            let l = until(&t, |l| l[0].stage == Stage::Failed);
            assert_eq!(l[0].error, crate::source::tidal::NOT_KEPT);
            t.again(None);
        }
        until(&t, |l| l[0].stage == Stage::Failed);
        assert_eq!(t.add(&[theirs], &b.options()), (0, Some(crate::source::tidal::NOT_KEPT)));
        assert!(!b.place.folder.exists() && !b.place.cache.exists());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn songs_are_made_two_at_a_time_and_join_the_library() {
        let Some(b) = bench("two") else { return };
        let songs: Vec<Track> = (0..5).map(|n| b.song(n, 3)).collect();
        let t = b.open();
        assert_eq!(t.add(&songs, &b.options()).0, 5);
        assert_eq!(t.add(&songs[4..], &b.options()).0, 0, "asked for once already");
        let all = until(&t, |l| {
            assert!(l.iter().filter(|i| i.stage == Stage::Running).count() <= HANDS);
            l.iter().all(|i| i.stage == Stage::Done)
        });
        assert!(all.iter().all(|i| i.files.len() == 1 && i.files[0].is_file() && i.size > 1000));
        assert_eq!(t.news().len(), 5);
        assert_eq!(t.under_way(), (0, 0.));
        let store = crate::store::Store::open(&b.place.database).unwrap();
        assert_eq!(store.count_kind("", "Local").unwrap(), 5);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn one_that_is_paused_goes_on_and_one_that_failed_is_tried_again() {
        let Some(b) = bench("pause") else { return };
        let t = b.open();
        t.add(&[b.song(1, 600)], &Options { format: "flac".into(), sound: Some(crate::render::Shape { reverb: 0.4, ..Default::default() }), ..b.options() });
        until(&t, |l| l[0].stage == Stage::Running && l[0].done > 0.7);
        t.pause(None);
        assert_eq!(t.list()[0].stage, Stage::Paused);
        std::thread::sleep(Duration::from_millis(400));
        assert!(!std::fs::read_dir(&b.place.folder).unwrap().flatten().any(|_| true), "nothing half made is left");
        let mut short = b.song(2, 2);
        t.add(std::slice::from_ref(&short), &b.options());
        until(&t, |l| l[0].stage == Stage::Done && l[1].stage == Stage::Paused);
        t.remove(t.list()[1].id);
        short.location = b.dir.join("gone.flac").to_string_lossy().into_owned();
        short.id = "gone".into();
        t.add(std::slice::from_ref(&short), &b.options());
        let failed = until(&t, |l| l[0].stage == Stage::Failed);
        assert_eq!(failed[0].error, "The file is not there any more.");
        std::fs::copy(b.dir.join("2.flac"), b.dir.join("gone.flac")).unwrap();
        t.again(None);
        until(&t, |l| l[0].stage == Stage::Done);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn a_restart_goes_on_where_it_was() {
        let Some(mut b) = bench("restart") else { return };
        b.place.offline = true;
        let t = b.open();
        t.add(&[b.song(1, 2), b.song(2, 2)], &b.options());
        t.pause(Some(t.list()[0].id));
        drop(t);
        b.place.offline = false;
        let t = b.open();
        let l = until(&t, |l| l[1].stage == Stage::Done);
        assert_eq!((l.len(), l[0].stage), (2, Stage::Paused));
        // Half a list is never read: what cannot be understood is an empty one.
        drop(t);
        std::fs::write(b.dir.join("downloads.json"), b"[{").unwrap();
        assert!(b.open().list().is_empty());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn what_may_not_be_saved_is_not_asked_for() {
        let Some(b) = bench("may") else { return };
        let t = b.open();
        let (n, why) = t.add(&[Track { id: "s".into(), source: "Spotify".into(), ..Track::default() }], &b.options());
        assert!(n == 0 && why.is_some() && t.list().is_empty());
        let _ = std::fs::remove_dir_all(&b.dir);
    }
}
