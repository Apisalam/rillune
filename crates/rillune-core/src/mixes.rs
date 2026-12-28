//! The playlists made for the listener, once a day, out of what they listen to: artists
//! they hear together, songs they have not met, the ones they cannot stop playing, the
//! ones they have not heard for long, what belongs to this time of day, and one for each kind
//! of music they play most. Everything they are made of stays on this computer.

use crate::{
    model::{Track, similar},
    recommend::{Heard, service_radio, song_key},
    source::{Kind, norm, ytm},
    work::Ticket,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Songs in a mix at most, and how many it should have: an evening's worth.
pub const SONGS: usize = 100;
const LEAST: usize = 50;
/// How often one artist may be in it, among the songs that are new and among those the listener
/// knows. More often only where there would be too few songs otherwise.
const ONE_ARTIST: usize = 3;
const KNOWN_OF_ONE: usize = 8;
/// Mixes of artists that go together, and artists in each.
const MIXES: usize = 6;
const ARTISTS: usize = 5;
/// Mixes of one kind of music, and for how many artists it is found out what they play.
const GENRE_MIXES: usize = 6;
const ASKED: usize = 48;
/// So many of them on one day, those that are played most first: a page each, on a phone too.
const ASKED_A_DAY: usize = 16;
/// What an artist plays is asked again after so many days.
const GENRE_FOR: i64 = 90;
/// Goes up when they are made in another way: those there are made anew the same day.
const MADE: u32 = 2;
const DAY: i64 = 86_400;
/// A day begins at four in the morning: what is played after midnight belongs to the evening.
const BEGINS: i64 = 4 * 3600;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mix {
    /// `mix-1`, `genre-house`, `new`, `repeat`, `long`, `hour-2`, `out`.
    pub key: String,
    pub title: String,
    /// A few words under it, and why it was made.
    pub note: String,
    pub why: String,
    pub tracks: Vec<Track>,
    /// How many of them the listener has not heard.
    pub fresh: usize,
    /// The day it was made, counted from 1970.
    pub day: i64,
}

/// A record by an artist the listener plays.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail: String,
    /// By an artist the listener follows.
    pub followed: bool,
    /// The day it was first seen, counted from 1970; new until it is opened.
    pub found: i64,
    pub opened: bool,
}

/// An artist the listener follows: by the service's id, so that two of one name are not one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Followed {
    pub id: String,
    pub name: String,
    pub thumbnail: String,
    /// Unix second.
    pub since: i64,
}

/// What is kept from day to day.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub day: i64,
    pub mixes: Vec<Mix>,
    pub out: Vec<Release>,
    /// What the listener did not want: songs by `song_key`, artists by name, and kinds of music
    /// as `genre-house` among the artists.
    pub not_songs: Vec<String>,
    pub not_artists: Vec<String>,
    /// Artists they picked when they began.
    pub picked: Vec<String>,
    /// Artists they follow, newest first: their new records come first, and some of their
    /// songs are in every mix.
    pub followed: Vec<Followed>,
    /// How old a mix of the week is: the day it was made, so it lasts until Monday.
    pub online: bool,
    pub made: u32,
    /// What an artist plays, by their name: the keys of `GENRES`, and the day it was found out.
    pub genres: HashMap<String, (Vec<String>, i64)>,
}
fn file(data: &Path) -> PathBuf {
    data.join("mixes.json")
}
impl Kept {
    pub fn load(data: &Path) -> Self {
        std::fs::read(file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, data: &Path) {
        let part = file(data).with_extension("json.part");
        if let Ok(bytes) = serde_json::to_vec(self)
            && std::fs::write(&part, bytes).is_ok()
        {
            let _ = std::fs::rename(part, file(data));
        }
    }
    /// Whether today's are still to be made. `local` is the time here, in seconds. Ones
    /// made without the internet are made again when it is there.
    pub fn due(&self, local: i64, online: bool) -> bool {
        day_of(local) != self.day || self.made != MADE || online && !self.online || self.mixes.is_empty()
    }
    /// Whether an artist is followed, by id or, without one, by name.
    pub fn follows(&self, id: &str, name: &str) -> bool {
        Self::follows_in(&self.followed, id, name)
    }
    pub fn follows_in(followed: &[Followed], id: &str, name: &str) -> bool {
        followed.iter().any(|f| (!id.is_empty() && f.id == id) || (id.is_empty() && norm(&f.name) == norm(name)))
    }
    /// Follow or stop following; what it is now.
    pub fn follow(&mut self, artist: Followed, on: bool) -> bool {
        self.followed.retain(|f| !((!artist.id.is_empty() && f.id == artist.id) || (artist.id.is_empty() && norm(&f.name) == norm(&artist.name))));
        if on {
            self.followed.insert(0, artist);
            self.followed.truncate(2000);
        }
        on
    }
    /// A new record was opened: it is no longer new.
    pub fn opened(&mut self, id: &str) {
        for r in self.out.iter_mut().filter(|r| r.id == id) {
            r.opened = true;
        }
    }
    pub fn mix(&self, key: &str) -> Option<&Mix> {
        self.mixes.iter().find(|m| m.key == key)
    }
    /// Those to show now: of the ones for a time of day, the one for this time.
    pub fn shown(&self, local: i64) -> Vec<&Mix> {
        let now = format!("hour-{}", part_of(local));
        self.mixes.iter().filter(|m| !m.key.starts_with("hour-") || m.key == now).collect()
    }
    /// A song the listener does not want here.
    pub fn refuse(&mut self, track: &Track) {
        let key = song_key(track);
        for m in &mut self.mixes {
            m.tracks.retain(|t| song_key(t) != key);
        }
        self.not_songs.push(key);
        let many = self.not_songs.len().saturating_sub(5000);
        self.not_songs.drain(..many);
    }
    /// A whole mix they do not want: it goes, and its artists lead none for a while.
    pub fn refuse_mix(&mut self, key: &str) {
        if let Some(i) = self.mixes.iter().position(|m| m.key == key) {
            let m = self.mixes.remove(i);
            if m.key.starts_with("mix-") || m.key.starts_with("genre-") {
                self.not_artists.extend(if m.key.starts_with("genre-") { Some(m.key) } else { m.tracks.first().map(|t| norm(&t.artist)) });
                let many = self.not_artists.len().saturating_sub(40);
                self.not_artists.drain(..many);
            }
        }
    }
}
pub fn day_of(local: i64) -> i64 {
    (local - BEGINS).div_euclid(DAY)
}
/// The part of the day: morning, afternoon, evening, night.
pub fn part_of(local: i64) -> usize {
    match local.rem_euclid(DAY) / 3600 {
        5..=10 => 0,
        11..=16 => 1,
        17..=22 => 2,
        _ => 3,
    }
}
/// The Monday a day belongs to: the first of January 1970 was a Thursday.
fn monday(day: i64) -> i64 {
    day - (day + 3).rem_euclid(7)
}

/// Who it is made for.
#[derive(Clone, Debug, Default)]
pub struct Listener {
    /// Every song heard, the last one first.
    pub heard: Vec<Heard>,
    pub liked: Vec<Track>,
    /// Each play with its time, the oldest first.
    pub plays: Vec<(String, i64)>,
    pub blocked: Vec<String>,
    /// The genre in the file of a song, by its id, for those that have one.
    pub tags: HashMap<String, String>,
    /// Seconds between here and Greenwich.
    pub offset: i64,
    pub now: i64,
}
impl Listener {
    pub fn read(store: &crate::store::Store, data: &Path, blocked: &[String], offset: i64) -> Self {
        Self {
            heard: store.listening(6000).unwrap_or_default(),
            liked: store.liked(2000).unwrap_or_default(),
            plays: crate::stats::plays_since(&crate::stats::log_path(data), crate::integrations::unix_now() - 200 * DAY),
            blocked: blocked.to_vec(),
            tags: crate::smart::genre_of_each(data),
            offset,
            now: crate::integrations::unix_now(),
        }
    }
    fn local(&self, at: i64) -> i64 {
        at + self.offset
    }
}

/// Where songs the listener does not know come from.
pub trait Ask: Sync {
    fn radio(&self, seed: &Track) -> Vec<Track>;
    fn by(&self, artist: &str) -> Vec<Track>;
    fn releases(&self, track: &Track) -> Vec<(Release, Vec<Track>)>;
    /// What is written about the artist of a song, or the genre the song was given.
    fn about(&self, _track: &Track) -> String {
        String::new()
    }
    fn online(&self) -> bool;
}
/// The services.
pub struct Online;
impl Ask for Online {
    fn radio(&self, seed: &Track) -> Vec<Track> {
        service_radio(seed, "Balanced", &Ticket::detached()).unwrap_or_default()
    }
    fn by(&self, artist: &str) -> Vec<Track> {
        ytm::search_long(artist, &Ticket::detached()).unwrap_or_default()
    }
    fn releases(&self, track: &Track) -> Vec<(Release, Vec<Track>)> {
        let year = chrono_year(crate::integrations::unix_now());
        let newest = |cards: &[crate::source::Card], open: &dyn Fn(&str) -> Vec<Track>| -> Vec<(Release, Vec<Track>)> {
            // The newest record first; one dated this year or the last is new.
            cards
                .iter()
                .find(|c| c.kind == Kind::Album && [year, year - 1].iter().any(|y| c.subtitle.contains(&y.to_string())))
                .into_iter()
                .map(|c| (Release { id: c.id.clone(), title: c.title.clone(), artist: track.artist.clone(), thumbnail: c.thumbnail.clone(), ..Release::default() }, open(&c.id).into_iter().take(5).collect()))
                .collect()
        };
        // A TIDAL artist the listener follows: their records as TIDAL has them.
        if track.artist_id.starts_with("tidal:artist:") {
            use crate::source::tidal;
            let data = crate::store::data_dir();
            let Ok(page) = tidal::catalogue().page(&data, &track.artist_id) else { return Vec::new() };
            let albums: Vec<crate::source::Card> = page.shelves.into_iter().find(|s| s.title == "Albums").map(|s| s.cards).unwrap_or_default();
            return newest(&albums, &|id| tidal::catalogue().page(&data, id).map(|p| p.tracks).unwrap_or_default());
        }
        if !track.artist_id.starts_with("UC") {
            return Vec::new();
        }
        let ticket = Ticket::detached();
        let Ok(page) = ytm::page(&track.artist_id, &ticket) else { return Vec::new() };
        let cards: Vec<crate::source::Card> = page
            .shelves
            .into_iter()
            .filter(|s| ["single", "album", "release"].iter().any(|w| s.title.to_lowercase().contains(w)))
            .flat_map(|s| s.cards)
            .collect();
        newest(&cards, &|id| ytm::page(id, &ticket).map(|p| p.tracks).unwrap_or_default())
    }
    fn about(&self, track: &Track) -> String {
        let ticket = Ticket::detached();
        if crate::source::soundcloud::is_soundcloud(track) {
            return crate::source::soundcloud::genre(track).unwrap_or_default();
        }
        if !track.artist_id.starts_with("UC") {
            return String::new();
        }
        ytm::page(&track.artist_id, &ticket).map(|p| p.description).unwrap_or_default()
    }
    fn online(&self) -> bool {
        true
    }
}
fn chrono_year(now: i64) -> i64 {
    crate::stats::date(now.max(0) as u64)[..4].parse().unwrap_or(2026)
}
/// The library, when there is nothing else.
pub struct Library(pub Vec<Track>);
impl Ask for Library {
    fn radio(&self, seed: &Track) -> Vec<Track> {
        similar(seed, &self.0, &[], 40, "Balanced")
    }
    fn by(&self, artist: &str) -> Vec<Track> {
        let a = norm(artist);
        self.0.iter().filter(|t| norm(&t.artist) == a).cloned().collect()
    }
    fn releases(&self, _: &Track) -> Vec<(Release, Vec<Track>)> {
        Vec::new()
    }
    fn online(&self) -> bool {
        false
    }
}

/// Which artists go together: heard within a few songs of each other, in one sitting.
fn together(l: &Listener, of: &HashMap<String, String>) -> HashMap<(String, String), f64> {
    let mut plays: Vec<(String, i64)> = l.plays.clone();
    if plays.len() < 30 {
        // Before the log there is when each song was last heard.
        plays.extend(l.heard.iter().map(|h| (h.track.id.clone(), h.at)));
        plays.sort_by_key(|(_, at)| *at);
    }
    let mut pairs: HashMap<(String, String), f64> = HashMap::new();
    let mut sitting: Vec<&str> = Vec::new();
    let mut last = i64::MIN;
    for (id, at) in &plays {
        if at.saturating_sub(last) > 40 * 60 {
            sitting.clear();
        }
        last = *at;
        let Some(artist) = of.get(id).map(String::as_str).filter(|a| !a.is_empty()) else { continue };
        for (far, other) in sitting.iter().rev().take(6).enumerate() {
            if *other != artist {
                let w = 1. / (1. + far as f64 * 0.5);
                let (a, b) = if *other < artist { (*other, artist) } else { (artist, *other) };
                *pairs.entry((a.to_owned(), b.to_owned())).or_default() += w;
            }
        }
        sitting.push(artist);
        if sitting.len() > 12 {
            sitting.remove(0);
        }
    }
    pairs
}

struct Maker<'a> {
    l: &'a Listener,
    not: HashSet<String>,
    blocked: HashSet<String>,
    known: HashSet<String>,
    skipped: HashSet<String>,
    used: HashSet<String>,
}
impl Maker<'_> {
    fn wanted(&self, t: &Track) -> bool {
        let key = song_key(t);
        !t.id.is_empty() && !t.title.trim().is_empty() && !t.blocked && !self.not.contains(&key) && !self.skipped.contains(&key) && !self.blocked.contains(&norm(&t.artist))
    }
    /// Known and new in turn, each in its order, no artist more than a few times: `cap` of those
    /// that are known, and of those that are new. A mix that would be short takes more of each.
    fn weave(&mut self, known: Vec<Track>, new: Vec<Track>, cap: [usize; 2], once: bool) -> (Vec<Track>, usize) {
        let mut of: HashMap<String, usize> = HashMap::new();
        let mut here = HashSet::new();
        let (mut out, mut fresh) = (Vec::new(), 0);
        for wider in [1, 2, 4] {
            let (mut a, mut b) = (known.iter(), new.iter());
            let (mut a_left, mut b_left) = (true, true);
            let mut turn = 0;
            while out.len() < SONGS && (a_left || b_left) {
                // In turn while there are both; the lane whose turn it is may be empty.
                let from_a = a_left && (!b_left || turn % 2 == 0);
                let next = if from_a { a.next() } else { b.next() };
                let Some(t) = next else {
                    if from_a { a_left = false } else { b_left = false }
                    continue;
                };
                let (key, artist) = (song_key(t), norm(&t.artist));
                let most = cap[usize::from(!from_a)] * wider;
                if !self.wanted(t) || here.contains(&key) || once && self.used.contains(&key) || of.get(&artist).copied().unwrap_or(0) >= most {
                    continue;
                }
                *of.entry(artist).or_default() += 1;
                here.insert(key.clone());
                fresh += usize::from(!self.known.contains(&key));
                out.push(t.clone());
                turn += 1;
            }
            if out.len() >= LEAST {
                break;
            }
        }
        if once {
            self.used.extend(here);
        }
        // Nobody twice in a row, as long as there is somebody else.
        for i in 1..out.len() {
            let before = norm(&out[i - 1].artist);
            if norm(&out[i].artist) == before
                && let Some(j) = (i + 1..out.len()).find(|j| norm(&out[*j].artist) != before)
            {
                let other = out.remove(j);
                out.insert(i, other);
            }
        }
        (out, fresh)
    }
}

/// Today's playlists. The same day makes the same ones, whenever it is asked.
pub fn build(l: &Listener, kept: &Kept, ask: &dyn Ask) -> Kept {
    let day = day_of(l.local(l.now));
    let mut rng = fastrand::Rng::with_seed(day as u64 ^ 0x9e37_79b9);
    let of: HashMap<String, String> = l.heard.iter().map(|h| (h.track.id.clone(), norm(&h.track.artist))).collect();
    let name_of: HashMap<String, String> = l.heard.iter().rev().map(|h| (norm(&h.track.artist), h.track.artist.clone())).collect();
    let mut m = Maker {
        l,
        not: kept.not_songs.iter().cloned().collect(),
        blocked: l.blocked.iter().map(|a| norm(a)).collect(),
        known: l.heard.iter().map(|h| song_key(&h.track)).chain(l.liked.iter().map(song_key)).collect(),
        // Skipped more than it was played, or in the last two days.
        skipped: l.heard.iter().filter(|h| h.skips > 1 && h.skips > h.plays).map(|h| song_key(&h.track)).collect(),
        used: HashSet::new(),
    };
    // What each artist is worth: what was played lately, and often, and not skipped.
    let mut worth: HashMap<String, f64> = HashMap::new();
    let mut songs: HashMap<String, Vec<(f64, Track)>> = HashMap::new();
    for h in &l.heard {
        let artist = norm(&h.track.artist);
        if artist.is_empty() || matches!(artist.as_str(), "unknown" | "unknown artist" | "various artists") {
            continue;
        }
        let days = (l.now - h.at).max(0) as f64 / DAY as f64;
        let w = 0.5f64.powf(days / 30.) * (0.4 + f64::from(h.plays).ln_1p()) - 0.5 * f64::from(h.skips).ln_1p();
        *worth.entry(artist.clone()).or_default() += w;
        if m.wanted(&h.track) {
            songs.entry(artist).or_default().push((f64::from(h.plays).ln_1p() + rng.f64() * 1.2, h.track.clone()));
        }
    }
    for t in &l.liked {
        let artist = norm(&t.artist);
        *worth.entry(artist.clone()).or_default() += 0.6;
        let mine = songs.entry(artist).or_default();
        if m.wanted(t) && !mine.iter().any(|(_, x)| x.id == t.id) {
            mine.push((1. + rng.f64() * 1.2, t.clone()));
        }
    }
    for list in songs.values_mut() {
        list.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    }
    // Who is followed counts as much as a favourite, always.
    for f in &kept.followed {
        *worth.entry(norm(&f.name)).or_default() += 1.5;
    }
    // Who was picked at the beginning counts until there is something to go by.
    let mut first: Vec<String> = Vec::new();
    for p in kept.picked.iter().chain(kept.followed.iter().map(|f| &f.name)) {
        let a = norm(p);
        if !a.is_empty() {
            *worth.entry(a.clone()).or_default() += if l.heard.len() < 60 { 2.5 } else { 0.3 };
            if !songs.contains_key(&a) {
                first.push(p.clone());
            }
        }
    }
    let found: Vec<(String, Vec<Track>)> = ask_all(&first, &|p: &String| (p.clone(), ask.by(p)));
    for (p, list) in found {
        let a = norm(&p);
        let mine: Vec<(f64, Track)> = list.into_iter().filter(|t| norm(&t.artist).contains(&a) && m.wanted(t)).take(12).enumerate().map(|(i, t)| (10. - i as f64, t)).collect();
        if !mine.is_empty() {
            songs.entry(a).or_default().extend(mine);
        }
    }
    let mut artists: Vec<(String, f64)> = worth.into_iter().filter(|(a, w)| *w > 0. && songs.get(a).is_some_and(|s| !s.is_empty()) && !m.blocked.contains(a)).collect();
    artists.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let many: Vec<(String, f64)> = artists.iter().take(ASKED).cloned().collect();
    artists.truncate(MIXES * ARTISTS);
    let pairs = together(l, &of);
    let near = |a: &str, b: &str| {
        let key = if a < b { (a.to_owned(), b.to_owned()) } else { (b.to_owned(), a.to_owned()) };
        pairs.get(&key).copied().unwrap_or(0.)
    };
    // Each mix begins with the best artist left, and takes those heard with them.
    let shunned: HashSet<&str> = kept.not_artists.iter().map(String::as_str).collect();
    let mut left: Vec<String> = artists.iter().map(|(a, _)| a.clone()).collect();
    let mut groups: Vec<Vec<String>> = Vec::new();
    while groups.len() < MIXES
        && let Some(at) = left.iter().position(|a| !shunned.contains(a.as_str()))
    {
        let mut group = vec![left.remove(at)];
        while group.len() < ARTISTS && !left.is_empty() {
            let score = |a: &String| group.iter().map(|g| near(g, a)).sum::<f64>();
            let Some((at, best)) = left.iter().enumerate().map(|(i, a)| (i, score(a))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))) else { break };
            // Nobody else was heard with them: what is left of a short list joins all the same.
            if best <= 0. && (group.len() >= 2 || left.len() >= MIXES) {
                break;
            }
            group.push(left.remove(at));
        }
        groups.push(group);
    }
    // Songs the listener does not know, for each group, all asked for at once.
    let seeds: Vec<Vec<Track>> = groups
        .iter()
        .map(|g| g.iter().filter_map(|a| songs.get(a)).filter_map(|s| s.first().map(|(_, t)| t.clone())).collect())
        .collect();
    let flat: Vec<(usize, Track)> = seeds.iter().enumerate().flat_map(|(i, s)| s.iter().cloned().map(move |t| (i, t))).collect();
    let answers: Vec<(usize, Vec<Track>)> = ask_all(&flat, &|(i, t): &(usize, Track)| (*i, ask.radio(t)));
    let mut radio: Vec<Vec<Vec<Track>>> = vec![Vec::new(); groups.len()];
    // What followed the song of an artist, for the mixes of what they play.
    let mut after: HashMap<String, Vec<Track>> = HashMap::new();
    for ((i, list), (_, seed)) in answers.into_iter().zip(&flat) {
        after.insert(norm(&seed.artist), list.clone());
        radio[i].push(list);
    }
    // Some of what is new is kept back for "New to you": with only a few artists to go by, the
    // mixes would leave none of it.
    let mut kept_back: Vec<Track> = radio.iter().flatten().flatten().filter(|t| !m.known.contains(&song_key(t)) && m.wanted(t)).cloned().collect();
    rng.shuffle(&mut kept_back);
    let mut of: HashMap<String, usize> = HashMap::new();
    kept_back.retain(|t| {
        let n = of.entry(norm(&t.artist)).or_default();
        *n += 1;
        *n <= 1
    });
    kept_back.truncate(24);
    let back: HashSet<String> = kept_back.iter().map(song_key).collect();
    m.used.extend(back.iter().cloned());
    let mut out: Vec<Mix> = Vec::new();
    let mut unheard: Vec<Track> = Vec::new();
    for (i, group) in groups.iter().enumerate() {
        let mut known: Vec<Track> = Vec::new();
        for n in 0..KNOWN_OF_ONE * 2 {
            known.extend(group.iter().filter_map(|a| songs.get(a)).filter_map(|s| s.get(n)).map(|(_, t)| t.clone()));
        }
        let first = known.first().cloned();
        // The surest of each stay in front of the others, in another order every day.
        for some in known.chunks_mut(group.len() * 4) {
            rng.shuffle(some);
        }
        // The mix opens with the one it is named after.
        if let Some(first) = first {
            known.retain(|t| t.id != first.id);
            known.insert(0, first);
        }
        // One of each list in turn, so that no seed has the mix to itself.
        let mut new: Vec<Track> = Vec::new();
        let longest = radio[i].iter().map(Vec::len).max().unwrap_or(0);
        for n in 0..longest {
            new.extend(radio[i].iter().filter_map(|r| r.get(n)).cloned());
        }
        unheard.extend(new.iter().filter(|t| !m.known.contains(&song_key(t))).skip(3).cloned());
        let (tracks, fresh) = m.weave(known, new, [KNOWN_OF_ONE, ONE_ARTIST], true);
        if tracks.len() < 8 {
            continue;
        }
        let names: Vec<String> = group.iter().map(|a| name_of.get(a).cloned().unwrap_or_else(|| songs.get(a).and_then(|s| s.first()).map_or_else(|| a.clone(), |(_, t)| t.artist.clone()))).collect();
        out.push(Mix {
            key: format!("mix-{}", i + 1),
            title: format!("Mix {}", out.len() + 1),
            note: said(&names, 3, " and more"),
            why: if names.len() > 1 { format!("Because you play {} together.", said(&names, 3, "")) } else { format!("Because you play {}.", names[0]) },
            tracks,
            fresh,
            day,
        });
    }
    let mut kinds = kept.genres.clone();
    out.extend(genre_mixes(&mut m, &mut kinds, &many, &songs, &name_of, &mut after, ask, day, &shunned, &mut rng));
    m.used.retain(|k| !back.contains(k));
    unheard.extend(kept_back);
    // New to you: once a week, on Monday.
    let old = kept.mix("new").filter(|o| monday(o.day) == monday(day) && o.tracks.len() >= 8 && kept.online == ask.online() && kept.made == MADE);
    if let Some(old) = old {
        let mut old = old.clone();
        old.tracks.retain(|t| m.wanted(t));
        out.push(old);
    } else if l.heard.len() >= 8 || !kept.picked.is_empty() {
        unheard.retain(|t| !m.known.contains(&song_key(t)));
        rng.shuffle(&mut unheard);
        let (tracks, fresh) = m.weave(Vec::new(), unheard, [2, 2], true);
        if tracks.len() >= 8 {
            out.push(Mix { key: "new".into(), title: "New to you".into(), note: format!("{} songs you have not heard", tracks.len()), why: "Close to what you play, and none of it heard yet. A new one on Monday.".into(), tracks, fresh, day });
        }
    }
    let by_id: HashMap<&str, &Heard> = l.heard.iter().map(|h| (h.track.id.as_str(), h)).collect();
    let mut add = |m: &mut Maker, key: &str, title: &str, note: &str, why: &str, list: Vec<Track>, cap: usize, least: usize| {
        let (tracks, fresh) = m.weave(list, Vec::new(), [cap, cap], false);
        if tracks.len() >= least {
            out.push(Mix { key: key.into(), title: title.into(), note: note.into(), why: why.into(), tracks, fresh, day });
        }
    };
    // On repeat: this month, as often as it was.
    let mut times: HashMap<&str, usize> = HashMap::new();
    for (id, _) in l.plays.iter().filter(|(_, at)| l.now - at < 30 * DAY) {
        *times.entry(id).or_default() += 1;
    }
    if times.len() < 8 {
        for h in l.heard.iter().filter(|h| l.now - h.at < 30 * DAY && h.plays >= 2) {
            times.entry(h.track.id.as_str()).or_insert(h.plays as usize);
        }
    }
    let mut most: Vec<(&str, usize)> = times.into_iter().filter(|(_, n)| *n >= 2).collect();
    most.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let repeat: Vec<Track> = most.iter().take(SONGS).filter_map(|(id, _)| by_id.get(id).map(|h| h.track.clone())).collect();
    add(&mut m, "repeat", "On repeat", "What you could not stop playing", "The songs you played most often in the last 30 days.", repeat, SONGS, 8);
    // Long time no hear.
    let mut long: Vec<(f64, Track)> = l
        .heard
        .iter()
        .filter(|h| l.now - h.at > 60 * DAY && (h.plays >= 3 || h.track.liked) && h.skips <= h.plays)
        .map(|h| (f64::from(h.plays).ln_1p() + rng.f64() * 1.5, h.track.clone()))
        .collect();
    long.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    add(&mut m, "long", "Long time no hear", "Loved once, not heard for months", "Songs you played often, and not in the last two months.", long.into_iter().map(|(_, t)| t).collect(), ONE_ARTIST, 8);
    // What belongs to the four parts of the day.
    for (part, title, note) in [(0, "This morning", "What you wake up to"), (1, "This afternoon", "What gets you through the day"), (2, "Tonight", "What you play when it gets dark"), (3, "After midnight", "What you play when others sleep")] {
        let mut here: HashMap<&str, f64> = HashMap::new();
        let mut all: HashMap<&str, f64> = HashMap::new();
        for (id, at) in &l.plays {
            *all.entry(id).or_default() += 1.;
            if part_of(m.l.local(*at)) == part {
                *here.entry(id).or_default() += 1.;
            }
        }
        // Played here more than elsewhere says more than played a lot.
        let mut ids: Vec<(&str, f64)> = here.into_iter().collect();
        ids.sort_by(|a, b| a.0.cmp(b.0));
        let mut list: Vec<(f64, &str)> = ids.into_iter().map(|(id, n)| (n * (n / all[id]) + rng.f64() * 0.4, id)).collect();
        list.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
        let tracks: Vec<Track> = list.iter().filter_map(|(_, id)| by_id.get(id).map(|h| h.track.clone())).collect();
        add(&mut m, &format!("hour-{part}"), title, note, "The songs you play at this time of day more than at others.", tracks, ONE_ARTIST, 10);
    }
    // Just out: by the artists that matter most.
    let mut releases: Vec<Release> = Vec::new();
    if ask.online() {
        // Who is followed first, then the artists that matter most.
        let mut who: Vec<Track> = kept.followed.iter().take(30).filter(|f| f.id.starts_with("UC") || f.id.starts_with("tidal:artist:")).map(|f| Track { artist: f.name.clone(), artist_id: f.id.clone(), ..Track::default() }).collect();
        for t in artists.iter().take(14).filter_map(|(a, _)| songs.get(a)?.iter().map(|(_, t)| t).find(|t| !t.artist_id.is_empty()).cloned()) {
            if !who.iter().any(|w| w.artist_id == t.artist_id) {
                who.push(t);
            }
        }
        let found: Vec<Vec<(Release, Vec<Track>)>> = ask_all(&who, &|t: &Track| ask.releases(t));
        let mut tracks = Vec::new();
        for (mut release, songs) in found.into_iter().flatten() {
            if !releases.iter().any(|r| r.id == release.id) {
                release.followed = kept.follows("", &release.artist) || who.iter().any(|w| norm(&w.artist) == norm(&release.artist) && kept.follows(&w.artist_id, &w.artist));
                // What was seen before keeps the day it was first seen, and whether it was opened.
                match kept.out.iter().find(|r| r.id == release.id) {
                    Some(old) => {
                        release.found = old.found;
                        release.opened = old.opened;
                    }
                    None => release.found = day,
                }
                releases.push(release);
                // A TIDAL record is shown on TIDAL's own Home; its songs are never woven in
                // among another service's, which is what the mix plays.
                tracks.extend(songs.into_iter().filter(|t| !crate::source::tidal::is_tidal(t)));
            }
        }
        releases.sort_by_key(|r| (!r.followed, r.opened, std::cmp::Reverse(r.found)));
        let (tracks, fresh) = m.weave(tracks, Vec::new(), [ONE_ARTIST; 2], false);
        if tracks.len() >= 5 {
            out.push(Mix { key: "out".into(), title: "Just out".into(), note: "New songs by artists you play".into(), why: "The newest records by the artists you play most.".into(), tracks, fresh, day });
        }
    }
    Kept { day, mixes: out, out: releases, online: ask.online(), made: MADE, genres: kinds, ..kept.clone() }
}

/// A kind of music: its key, its name, what it is called where people write about an artist, and
/// what it is called as a genre, where a word alone is enough. The narrower ones come first:
/// what they are found by is not looked at again.
type Genre = (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);
const GENRES: [Genre; 24] = [
    ("k-pop", "K-pop", &["k pop", "south korean girl group", "south korean boy band", "korean pop"], &["kpop"]),
    ("lo-fi", "Lo-fi", &["lo fi", "lofi", "chillhop"], &[]),
    ("drum-and-bass", "Drum and bass", &["drum and bass", "drum n bass", "drum & bass", "dnb", "jungle music"], &["jungle"]),
    ("dubstep", "Dubstep", &["dubstep", "riddim", "future bass", "bass music"], &["trap edm"]),
    ("techno", "Techno", &["techno", "hardstyle", "hard dance", "gabber"], &[]),
    ("trance", "Trance", &["trance music", "trance producer", "trance dj", "psytrance", "progressive trance", "uplifting trance"], &["trance"]),
    ("house", "House", &["deep house", "tech house", "afro house", "progressive house", "french house", "future house", "house music", "house producer", "house dj", "amapiano", "uk garage"], &["house", "garage"]),
    ("indie", "Indie", &["indie rock", "indie pop", "indie folk", "indie band", "indie music", "dream pop", "shoegaze", "bedroom pop"], &["indie"]),
    ("punk", "Punk", &["pop punk", "punk rock", "post punk", "hardcore punk", "punk band", "emo"], &["punk"]),
    ("metal", "Metal", &["heavy metal", "nu metal", "death metal", "black metal", "thrash metal", "metalcore", "metal band", "deathcore"], &["metal"]),
    ("afrobeats", "Afrobeats", &["afrobeats", "afrobeat", "afropop", "afro fusion", "afroswing"], &["afro"]),
    ("latin", "Latin", &["reggaeton", "latin trap", "latin pop", "latin music", "salsa", "bachata", "corridos", "regional mexican", "cumbia"], &["latin", "urbano latino"]),
    ("reggae", "Reggae", &["reggae", "dancehall", "ska band", "dub music"], &["dub", "ska"]),
    ("hip-hop", "Hip-hop", &["hip hop", "rapper", "rap", "trap music", "drill", "grime", "beatmaker"], &["trap", "phonk"]),
    ("r-and-b", "R&B", &["r&b", "rnb", "rhythm and blues", "neo soul", "contemporary r b"], &["r n b"]),
    ("soul", "Soul and funk", &["soul music", "soul singer", "soul band", "funk", "motown", "disco"], &["soul"]),
    ("jazz", "Jazz", &["jazz", "bossa nova", "bebop", "swing band"], &["swing"]),
    ("blues", "Blues", &["blues"], &[]),
    ("country", "Country", &["country music", "country singer", "country pop", "country artist", "country band", "country rock", "bluegrass", "americana"], &["country"]),
    ("classical", "Classical", &["classical music", "classical composer", "classical pianist", "baroque", "opera singer", "symphony orchestra", "philharmonic", "neoclassical", "film composer"], &["classical", "soundtrack", "score"]),
    ("folk", "Folk", &["folk music", "folk singer", "folk rock", "folk band", "folk pop", "singer songwriter"], &["folk", "acoustic"]),
    ("electronic", "Electronic", &["electronic music", "electronic duo", "electronic producer", "electronic", "edm", "electro", "synth pop", "synthpop", "synthwave", "ambient", "dj and producer", "dj and record producer", "eurodance", "dance pop"], &["dance", "dance & edm", "house music"]),
    ("rock", "Rock", &["rock band", "alternative rock", "hard rock", "rock music", "rock and roll", "rock", "grunge", "britpop"], &["alternative"]),
    ("pop", "Pop", &["pop singer", "pop star", "pop music", "pop band", "pop", "girl group", "boy band"], &["schlager"]),
];
/// Which kinds of music a text is about: at most two, those it names first. Of an article only
/// the beginning is looked at, where it says what somebody is.
fn genres_in(text: &str) -> Vec<&'static str> {
    // As words with one space between, so that "Hip-Hop/Rap" is "hip hop rap".
    let mut words = String::from(" ");
    for c in text.chars().take(600).flat_map(char::to_lowercase) {
        let c = if c.is_alphanumeric() || c == '&' { c } else { ' ' };
        if c != ' ' || !words.ends_with(' ') {
            words.push(c);
        }
    }
    words.push(' ');
    let short = words.split_whitespace().count() <= 5;
    let mut found: Vec<(usize, &'static str)> = Vec::new();
    for (key, _, said, alone) in &GENRES {
        for w in said.iter().chain(alone.iter().filter(|_| short)) {
            let w = format!(" {w} ");
            while let Some(at) = words.find(&w) {
                found.push((at, *key));
                // Its place stays, so that what comes after it does.
                let gap = format!(" {} ", "\u{1}".repeat(w.len() - 2));
                words.replace_range(at..at + w.len(), &gap);
            }
        }
    }
    found.sort_unstable();
    let mut out: Vec<&'static str> = Vec::new();
    for (_, key) in found {
        if !out.contains(&key) && out.len() < 2 {
            out.push(key);
        }
    }
    out
}

/// A mix for each kind of music the listener plays most. What an artist plays is in the files of
/// their songs, or is asked for once and remembered.
#[allow(clippy::too_many_arguments)]
fn genre_mixes(
    m: &mut Maker,
    kinds: &mut HashMap<String, (Vec<String>, i64)>,
    artists: &[(String, f64)],
    songs: &HashMap<String, Vec<(f64, Track)>>,
    name_of: &HashMap<String, String>,
    after: &mut HashMap<String, Vec<Track>>,
    ask: &dyn Ask,
    day: i64,
    shunned: &HashSet<&str>,
    rng: &mut fastrand::Rng,
) -> Vec<Mix> {
    // Nobody is remembered for ever: thousands of artists pass by in a year.
    kinds.retain(|_, (_, at)| day - *at < GENRE_FOR);
    let mut unknown: Vec<(String, Track)> = Vec::new();
    for (a, _) in artists {
        let own = songs.get(a).map(Vec::as_slice).unwrap_or_default();
        // The files say it for nothing, and are the listener's own word.
        let mut said: HashMap<&'static str, usize> = HashMap::new();
        for g in own.iter().filter_map(|(_, t)| m.l.tags.get(&t.id)).flat_map(|g| genres_in(g)) {
            *said.entry(g).or_default() += 1;
        }
        let mut said: Vec<(&'static str, usize)> = said.into_iter().collect();
        said.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        if !said.is_empty() {
            kinds.insert(a.clone(), (said.iter().take(2).map(|(g, _)| (*g).to_owned()).collect(), day));
        } else if !kinds.contains_key(a)
            && let Some((_, t)) = own.iter().find(|(_, t)| !t.artist_id.is_empty()).or(own.first())
        {
            unknown.push((a.clone(), t.clone()));
        }
    }
    if ask.online() {
        unknown.truncate(ASKED_A_DAY);
        let answers = ask_all(&unknown, &|(a, t): &(String, Track)| (a.clone(), ask.about(t)));
        for (a, text) in answers {
            // One nothing is written about is asked for again in a week, not every day.
            let of: Vec<String> = genres_in(&text).into_iter().map(str::to_owned).collect();
            let at = if of.is_empty() { day - GENRE_FOR + 7 } else { day };
            kinds.insert(a, (of, at));
        }
    }
    // What they play first counts whole, what comes second half.
    let mut all: Vec<(f64, &Genre, Vec<&String>)> = GENRES
        .iter()
        .filter(|(key, ..)| !shunned.contains(format!("genre-{key}").as_str()))
        .map(|g| {
            let share = |a: &String| kinds.get(a).and_then(|(of, _)| of.iter().position(|k| k == g.0)).map(|i| if i == 0 { 1. } else { 0.5 });
            let mut who: Vec<(f64, &String)> = artists.iter().filter_map(|(a, w)| share(a).map(|s| (s * w, a))).collect();
            who.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
            (who.iter().map(|(w, _)| w).sum(), g, who.into_iter().map(|(_, a)| a).collect())
        })
        .filter(|(_, _, who): &(f64, &Genre, Vec<&String>)| who.len() >= 2 || who.iter().filter_map(|a| songs.get(*a)).map(Vec::len).sum::<usize>() >= 6)
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.0.cmp(b.1.0)));
    all.truncate(GENRE_MIXES);
    // Four of each lead on to songs the listener does not know; most of them were asked already.
    let mut missing: Vec<Track> = Vec::new();
    for a in all.iter().flat_map(|(_, _, who)| who.iter().take(4)) {
        if !after.contains_key(*a)
            && let Some((_, t)) = songs.get(*a).and_then(|s| s.first())
            && !missing.iter().any(|x| x.id == t.id)
        {
            missing.push(t.clone());
        }
    }
    for (a, list) in ask_all(&missing, &|t: &Track| (norm(&t.artist), ask.radio(t))) {
        after.insert(a, list);
    }
    let mut out = Vec::new();
    for (_, (key, name, ..), who) in all {
        let mut known: Vec<Track> = Vec::new();
        for n in 0..KNOWN_OF_ONE * 2 {
            known.extend(who.iter().filter_map(|a| songs.get(*a)).filter_map(|s| s.get(n)).map(|(_, t)| t.clone()));
        }
        for some in known.chunks_mut((who.len() * 3).max(6)) {
            rng.shuffle(some);
        }
        let lists: Vec<&Vec<Track>> = who.iter().take(4).filter_map(|a| after.get(*a)).collect();
        let mut new: Vec<Track> = Vec::new();
        for n in 0..lists.iter().map(|l| l.len()).max().unwrap_or(0) {
            // Somebody who is known to play something else does not belong here.
            new.extend(lists.iter().filter_map(|l| l.get(n)).filter(|t| kinds.get(&norm(&t.artist)).is_none_or(|(of, _)| of.is_empty() || of.iter().any(|k| k == key))).cloned());
        }
        let (tracks, fresh) = m.weave(known, new, [KNOWN_OF_ONE, ONE_ARTIST], false);
        if tracks.len() < 15 {
            continue;
        }
        let names: Vec<String> = who.iter().map(|a| name_of.get(*a).cloned().unwrap_or_else(|| songs.get(*a).and_then(|s| s.first()).map_or_else(|| (*a).clone(), |(_, t)| t.artist.clone()))).collect();
        out.push(Mix {
            key: format!("genre-{key}"),
            title: format!("{name} mix"),
            note: said(&names, 3, " and more"),
            why: format!("{name} is among what you play most: {}, and songs that go with them.", said(&names, 3, "")),
            tracks,
            fresh,
            day,
        });
    }
    out
}

/// Ask for several things at once, four at a time, in the order they were given.
fn ask_all<T: Sync, R: Send>(of: &[T], ask: &(dyn Fn(&T) -> R + Sync)) -> Vec<R> {
    let mut out = Vec::with_capacity(of.len());
    for some in of.chunks(4) {
        out.extend(std::thread::scope(|s| {
            let hands: Vec<_> = some.iter().map(|x| s.spawn(move || ask(x))).collect();
            hands.into_iter().filter_map(|h| h.join().ok()).collect::<Vec<R>>()
        }));
    }
    out
}
/// Ann, Bo and Cy; with more of them, the first few and what follows.
fn said(names: &[String], most: usize, more: &str) -> String {
    let some: Vec<&str> = names.iter().take(most).map(|n| n.split(" - Topic").next().unwrap_or(n)).collect();
    let rest = names.len() > most && !more.is_empty();
    match (some.as_slice(), rest) {
        ([], _) => String::new(),
        ([one], false) => (*one).to_owned(),
        (list, true) => format!("{}{more}", list.join(", ")),
        ([list @ .., last], false) => format!("{} and {last}", list.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(artist: usize, n: usize) -> Track {
        Track { id: format!("a{artist}s{n}"), title: format!("Song {n} of {artist}"), artist: format!("Artist {artist}"), artist_id: format!("UC{artist}"), source: crate::provider::MUSIC.into(), duration: 200., ..Track::default() }
    }
    /// A service that knows ten other artists around each.
    struct Fake;
    impl Ask for Fake {
        fn radio(&self, seed: &Track) -> Vec<Track> {
            let a: usize = seed.artist.trim_start_matches("Artist ").parse().unwrap_or(0);
            (0..40).map(|n| song(1000 + a * 20 + n % 14, n)).collect()
        }
        fn by(&self, artist: &str) -> Vec<Track> {
            let a: usize = artist.trim_start_matches("Artist ").parse().unwrap_or(0);
            (0..20).map(|n| song(a, n)).collect()
        }
        fn releases(&self, t: &Track) -> Vec<(Release, Vec<Track>)> {
            // A TIDAL artist's record is TIDAL's, and so are its songs.
            let tidal = if t.artist_id.starts_with("tidal:") { "tidal:" } else { "" };
            vec![(Release { id: format!("{tidal}r{}", t.artist), title: "Record".into(), artist: t.artist.clone(), ..Release::default() }, vec![Track { id: format!("{tidal}new{}", t.artist), title: "Brand new".into(), ..t.clone() }])]
        }
        fn about(&self, t: &Track) -> String {
            let a: usize = t.artist.trim_start_matches("Artist ").parse().unwrap_or(0);
            ["Somebody is an American rapper from Atlanta.", "They are a German techno duo.", ""][(a / 4) % 3].into()
        }
        fn online(&self) -> bool {
            true
        }
    }
    const NOW: i64 = 1_800_000_000;
    /// Someone who hears the artists in groups of four, each group in sittings of its own.
    fn someone(artists: usize, plays: usize) -> Listener {
        let mut rng = fastrand::Rng::with_seed(7);
        let mut l = Listener { now: NOW, ..Listener::default() };
        let mut heard: HashMap<String, Heard> = HashMap::new();
        let mut at = NOW - 120 - plays as i64 * 240 - (plays as i64 / 12 + 1) * 3600;
        for n in 0..plays {
            let group = (n / 12) % artists.div_ceil(4);
            if n % 12 == 0 {
                at += 3600;
            }
            let t = song((group * 4 + rng.usize(..4)) % artists, rng.usize(..9));
            at = (at + 240).min(NOW - 60);
            l.plays.push((t.id.clone(), at));
            let h = heard.entry(t.id.clone()).or_insert_with(|| Heard { track: t, ..Heard::default() });
            h.plays += 1;
            h.at = at;
        }
        l.heard = heard.into_values().collect();
        l.heard.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.track.id.cmp(&b.track.id)));
        l
    }
    fn ids(k: &Kept) -> Vec<(String, Vec<String>)> {
        k.mixes.iter().map(|m| (m.key.clone(), m.tracks.iter().map(|t| t.id.clone()).collect())).collect()
    }

    #[test]
    fn a_day_has_its_own_mixes_and_keeps_them() {
        let l = someone(24, 2000);
        let a = build(&l, &Kept::default(), &Fake);
        let b = build(&l, &Kept::default(), &Fake);
        assert_eq!(ids(&a), ids(&b));
        assert!(!a.due(NOW, true) && a.due(NOW + DAY, true));
        let tomorrow = build(&Listener { now: NOW + DAY, ..l }, &a, &Fake);
        let mix = |k: &Kept| k.mix("mix-1").unwrap().tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_ne!(mix(&a), mix(&tomorrow));
    }

    #[test]
    fn the_rules_hold_for_few_plays_and_for_many() {
        for (artists, plays) in [(5, 20), (24, 2000), (80, 20_000)] {
            let l = someone(artists, plays);
            let k = build(&l, &Kept::default(), &Fake);
            assert!(k.mixes.iter().any(|m| m.key == "mix-1"), "{plays}");
            let mut seen = HashSet::new();
            for m in &k.mixes {
                assert!(m.tracks.len() <= SONGS && m.tracks.len() >= 5, "{} {}", m.key, m.tracks.len());
                let keys: HashSet<String> = m.tracks.iter().map(song_key).collect();
                assert_eq!(keys.len(), m.tracks.len(), "{}: a song twice", m.key);
                if m.key != "repeat" {
                    let mut of: HashMap<&str, usize> = HashMap::new();
                    m.tracks.iter().for_each(|t| *of.entry(&t.artist).or_default() += 1);
                    let most = if m.key.starts_with("mix-") || m.key.starts_with("genre-") { KNOWN_OF_ONE } else { ONE_ARTIST };
                    assert!(of.values().all(|n| *n <= most * 4), "{}", m.key);
                }
                if m.key.starts_with("mix-") || m.key == "new" {
                    for key in keys {
                        assert!(seen.insert(key), "{}: in two mixes", m.key);
                    }
                }
                if m.key.starts_with("mix-") && plays > 100 {
                    let twice = m.tracks.windows(2).filter(|w| w[0].artist == w[1].artist).count();
                    assert!(twice <= 2, "{}: {twice} times the same artist twice", m.key);
                }
                assert!(!m.title.is_empty() && !m.note.is_empty() && !m.why.is_empty());
            }
        }
    }

    #[test]
    fn a_mix_is_long_enough_for_an_evening() {
        let k = build(&someone(24, 2000), &Kept::default(), &Fake);
        for m in k.mixes.iter().filter(|m| m.key.starts_with("mix-") || m.key.starts_with("genre-") || m.key == "new") {
            assert!((LEAST..=SONGS).contains(&m.tracks.len()), "{}: {}", m.key, m.tracks.len());
        }
        // Those that were made shorter by an older version are made again the same day.
        assert!(!k.due(NOW, true) && Kept { made: 0, ..k }.due(NOW, true));
    }

    #[test]
    fn what_a_text_is_about() {
        for (text, of) in [
            ("Daft Punk were a French electronic music duo formed in 1993 in Paris. They were known for house music and rock.", vec!["electronic", "house"]),
            ("An American rapper, singer and record producer. He is a popular figure in hip-hop.", vec!["hip-hop"]),
            ("BTS is a K-pop boy band.", vec!["k-pop", "pop"]),
            ("An English indie rock band from Sheffield", vec!["indie"]),
            ("She lives in the country, at the White House in Little Rockville, and is popular.", vec![]),
            ("Hip-Hop/Rap", vec!["hip-hop"]),
            ("House", vec!["house"]),
            ("R&B", vec!["r-and-b"]),
            ("R&B/Soul", vec!["r-and-b", "soul"]),
            ("Drum & Bass", vec!["drum-and-bass"]),
            ("", vec![]),
        ] {
            assert_eq!(genres_in(text), of, "{text}");
        }
        let keys: HashSet<&str> = GENRES.iter().map(|g| g.0).collect();
        assert_eq!(keys.len(), GENRES.len());
    }

    #[test]
    fn what_is_played_most_has_a_mix_of_its_own() {
        let mut l = someone(24, 2000);
        // The files of the third kind of artist say it themselves.
        l.tags = l.heard.iter().filter(|h| (h.track.artist_id[2..].parse::<usize>().unwrap() / 4) % 3 == 2).map(|h| (h.track.id.clone(), "Free Jazz".to_owned())).collect();
        let k = build(&l, &Kept::default(), &Fake);
        let of = |a: &str| a.trim_start_matches("Artist ").parse::<usize>().unwrap();
        for (key, title, kind) in [("genre-hip-hop", "Hip-hop mix", 0), ("genre-techno", "Techno mix", 1), ("genre-jazz", "Jazz mix", 2)] {
            let m = k.mix(key).unwrap_or_else(|| panic!("no {key}"));
            assert_eq!(m.title, title);
            assert!(m.tracks.iter().filter(|t| of(&t.artist) < 1000).all(|t| (of(&t.artist) / 4) % 3 == kind), "{key} keeps to its kind");
            assert!(m.fresh > 5 && m.fresh < m.tracks.len(), "{key}: known and new, {} of {}", m.fresh, m.tracks.len());
        }
        // Without the files only so many artists are asked about in a day, and they are remembered.
        let mut l = Listener { tags: HashMap::new(), ..l };
        let first = build(&l, &Kept::default(), &Fake);
        assert_eq!(first.genres.len(), ASKED_A_DAY);
        l.now += DAY;
        assert_eq!(build(&l, &first, &Fake).genres.len(), 24);
        // What is not wanted does not come back.
        let mut k = k;
        k.refuse_mix("genre-techno");
        let later = build(&Listener { now: NOW + DAY, ..l }, &k, &Fake);
        assert!(later.mix("genre-techno").is_none() && later.mix("genre-jazz").is_some());
    }

    #[test]
    fn artists_heard_together_are_in_one_mix() {
        let k = build(&someone(24, 2000), &Kept::default(), &Fake);
        for m in k.mixes.iter().filter(|m| m.key.starts_with("mix-")) {
            let known: HashSet<usize> = m.tracks.iter().filter_map(|t| t.artist.trim_start_matches("Artist ").parse::<usize>().ok()).filter(|a| *a < 1000).map(|a| a / 4).collect();
            assert!(known.len() <= 2, "{}: {known:?}", m.title);
        }
    }

    #[test]
    fn half_of_a_mix_is_new_and_new_to_you_is_all_new() {
        let l = someone(24, 2000);
        let k = build(&l, &Kept::default(), &Fake);
        let heard: HashSet<&str> = l.heard.iter().map(|h| h.track.id.as_str()).collect();
        let m = k.mix("mix-1").unwrap();
        assert!(m.fresh * 10 >= m.tracks.len() * 3 && m.fresh * 10 <= m.tracks.len() * 9, "{} of {}", m.fresh, m.tracks.len());
        assert!(k.mix("new").unwrap().tracks.iter().all(|t| !heard.contains(t.id.as_str())));
        assert!(k.mix("repeat").unwrap().tracks.iter().all(|t| heard.contains(t.id.as_str())));
        assert!(!k.out.is_empty() && k.mix("out").is_some());
    }

    #[test]
    fn new_to_you_lasts_until_monday() {
        let l = someone(24, 2000);
        let a = build(&l, &Kept::default(), &Fake);
        let start = monday(a.day);
        let of = |k: &Kept| k.mix("new").unwrap().tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        let mut k = a.clone();
        for d in 1..=7 {
            let next = build(&Listener { now: NOW + d * DAY, ..l.clone() }, &k, &Fake);
            if monday(next.day) == start {
                assert_eq!(of(&next), of(&a), "day {d}");
            } else {
                assert_ne!(of(&next), of(&a), "day {d}");
                return;
            }
            k = next;
        }
        panic!("a week has a Monday in it");
    }

    #[test]
    fn what_is_not_wanted_is_not_in_them() {
        let mut l = someone(24, 2000);
        l.blocked = vec!["Artist 3".into()];
        let mut k = build(&l, &Kept::default(), &Fake);
        assert!(k.mixes.iter().flat_map(|m| &m.tracks).all(|t| t.artist != "Artist 3"));
        let song = k.mix("mix-1").unwrap().tracks[0].clone();
        k.refuse(&song);
        let again = build(&l, &k, &Fake);
        assert!(again.mixes.iter().flat_map(|m| &m.tracks).all(|t| t.id != song.id));
        let lead = again.mix("mix-1").unwrap().tracks[0].artist.clone();
        let mut k = again;
        k.refuse_mix("mix-1");
        assert!(k.mix("mix-1").is_none());
        let later = build(&l, &k, &Fake);
        assert_ne!(later.mix("mix-1").unwrap().tracks[0].artist, lead);
    }

    #[test]
    fn who_is_followed_is_in_the_mixes_and_their_records_come_first() {
        let l = someone(6, 400);
        let mut kept = Kept::default();
        let night = Followed { id: "UC31".into(), name: "Artist 31".into(), ..Followed::default() };
        assert!(kept.follow(night.clone(), true) && kept.follows("UC31", "") && !kept.follows("UCother", "Artist 31"));
        assert!(!kept.follow(night.clone(), false) && !kept.follows("UC31", ""));
        kept.follow(night, true);
        kept.follow(Followed { name: "No Id".into(), ..Followed::default() }, true);
        assert!(kept.follows("", "no id") && kept.followed.len() == 2);
        let k = build(&l, &kept, &Fake);
        let all: Vec<&Track> = k.mixes.iter().filter(|m| m.key.starts_with("mix-")).flat_map(|m| &m.tracks).collect();
        assert!(all.iter().any(|t| t.artist == "Artist 31"), "someone followed is in the mixes even unheard");
        let mut k = k;
        if let Some(first) = k.out.first().cloned() {
            k.opened(&first.id);
            assert!(k.out.iter().any(|r| r.id == first.id && r.opened));
        }
    }

    #[test]
    fn a_followed_tidal_artist_feeds_just_in() {
        let l = someone(6, 400);
        let mut kept = Kept::default();
        kept.follow(Followed { id: "tidal:artist:99".into(), name: "Nova".into(), ..Followed::default() }, true);
        let k = build(&l, &kept, &Fake);
        let rel = k.out.iter().find(|r| r.artist == "Nova").expect("a TIDAL artist you follow is in Just in");
        assert!(rel.followed, "a record by someone you follow is marked followed");
        assert!(!rel.opened && rel.found == k.day, "new until it is opened");
        // Its songs are not woven in among other services' in the mix of what is new.
        let out = k.mix("out").expect("a mix of what is new");
        assert!(out.tracks.iter().all(|t| !crate::source::tidal::is_tidal(t)) && !out.tracks.is_empty());
    }

    #[test]
    fn someone_new_has_mixes_of_who_they_picked_and_offline_there_is_the_library() {
        let nobody = Listener { now: NOW, ..Listener::default() };
        assert!(build(&nobody, &Kept::default(), &Fake).mixes.is_empty());
        let picked = Kept { picked: vec!["Artist 1".into(), "Artist 2".into(), "Artist 9".into()], ..Kept::default() };
        let k = build(&nobody, &picked, &Fake);
        assert!(k.mix("mix-1").is_some() && k.mix("new").is_some(), "{:?}", k.mixes.iter().map(|m| &m.key).collect::<Vec<_>>());
        let l = someone(24, 2000);
        let library: Vec<Track> = (0..24).flat_map(|a| (0..9).map(move |n| song(a, n))).collect();
        let k = build(&l, &Kept::default(), &Library(library));
        assert!(k.mix("mix-1").is_some() && !k.online);
        assert!(k.due(NOW, true), "made again when the internet is there");
    }

    #[test]
    fn a_day_begins_at_four_and_a_week_on_monday() {
        let noon = 20_000 * DAY + 12 * 3600;
        assert_eq!(day_of(noon), 20_000);
        assert_eq!(day_of(noon + 15 * 3600), 20_000, "three at night belongs to the evening");
        assert_eq!(day_of(noon + 17 * 3600), 20_001);
        assert_eq!([6, 12, 20, 1].map(|h| part_of(20_000 * DAY + h * 3600)), [0, 1, 2, 3]);
        // 2026-11-30 is a Monday.
        assert_eq!(monday(20_787), 20_787);
        assert_eq!(monday(20_786), 20_780);
    }

    #[test]
    fn names_are_said_as_a_person_would() {
        let n: Vec<String> = ["Ann", "Bo", "Cy", "Di"].map(String::from).to_vec();
        assert_eq!(said(&n[..1], 3, " and more"), "Ann");
        assert_eq!(said(&n[..2], 3, " and more"), "Ann and Bo");
        assert_eq!(said(&n, 3, " and more"), "Ann, Bo, Cy and more");
        assert_eq!(said(&n, 3, ""), "Ann, Bo and Cy");
    }
}
