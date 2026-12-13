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
    file: PathBuf,
    /// Something has finished that the window has not been told of.
    news: Vec<(Item, bool)>,
}

#[derive(Clone)]
pub struct Transfers {
    inner: Arc<Mutex<Inner>>,
    wake: fn(),
}

impl Transfers {
    pub fn open(data: &Path, place: Place, wake: fn()) -> Self {
        let file = data.join("downloads.json");
        let mut items: Vec<Item> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for i in &mut items {
            // What was under way when the program ended begins again.
            if i.stage == Stage::Running {
                i.stage = Stage::Waiting;
            }
            (i.done, i.left) = (if i.stage == Stage::Done { 1. } else { 0. }, None);
        }
        let next = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        let it = Self { inner: Arc::new(Mutex::new(Inner { items, stops: HashMap::new(), place, next, running: 0, file, news: Vec::new() })), wake };
        it.work();
        it
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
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
                l.next += 1;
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
            save(&l);
        }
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
            save(&l);
        }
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
            save(&l);
        }
        self.work();
        (self.wake)();
    }
    pub fn forget_finished(&self) {
        let mut l = self.lock();
        l.items.retain(|i| i.stage != Stage::Done);
        save(&l);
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
                let result = me.one(&item, &place, &stop);
                me.end(id, &stop, result);
            });
            if started.is_err() {
                self.lock().running -= 1;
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
        // What was fetched from TIDAL is only the way to the file the listener keeps.
        if crate::source::tidal::is_tidal(&item.track) {
            let _ = std::fs::remove_file(&file);
            if files.is_ok() {
                crate::source::tidal_kept::kept(&crate::store::data_dir(), &item.track.source_id);
            }
        }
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
                        (i.stage, i.left, i.error) = (Stage::Failed, None, e.to_string());
                        news = Some((i.clone(), false));
                    }
                }
            }
            l.news.extend(news);
            save(&l);
        }
        self.work();
        (self.wake)();
    }
}

/// Written beside and put in its place, so that a crash leaves the old list or the new.
fn save(l: &Inner) {
    if let Ok(bytes) = serde_json::to_vec(&l.items) {
        let part = l.file.with_extension("json.part");
        if std::fs::write(&part, bytes).is_ok() {
            let _ = std::fs::rename(&part, &l.file);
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
