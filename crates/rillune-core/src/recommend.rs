//! Autoplay's recommendation engine: what plays when the queue runs out.
//!
//! Candidates come from four places: the service's radio for the last few songs,
//! the top songs of artists related to the one playing, the listener's history and
//! their likes. Each is scored against a taste profile built from this session and
//! the history behind it (recency, plays and likes count for a song or an artist,
//! skips count against), then picked under three rules: nothing played recently,
//! never the same artist twice within five songs, and about six new songs to every
//! four familiar ones. The network half (`gather_online`) is kept apart from the
//! scoring half (`recommend`), which is pure and takes a seed, so the scoring can be
//! tested exactly.

use crate::model::{Track, similar};
use crate::source::{self, Kind, ytm};
use crate::work::Ticket;
use std::collections::{HashMap, HashSet};

/// Refill when this many songs or fewer are left after the one playing, early
/// enough that a slow network never lets the music stop.
pub const REFILL_AT: usize = 5;
/// How many songs one refill adds.
pub const BATCH: usize = 10;
/// One artist at most once inside any run of this many songs.
pub const ARTIST_GAP: usize = 5;
/// A song played within `RECENT_HOURS`, or among the last `RECENT_SONGS` played in the
/// past week, is not offered. Older history is fair game: that is what familiar means.
pub const RECENT_SONGS: usize = 30;
pub const RECENT_HOURS: i64 = 48;
const WEEK: i64 = 7 * 86_400;
/// How many of the last songs seed the service radio.
pub const SEEDS: usize = 3;

/// One song from the listening history, with what the history table says about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub track: Track,
    /// When it last played, in seconds since 1970.
    pub at: i64,
    pub plays: u32,
    pub skips: u32,
}

/// Where a candidate came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// The service's radio (or, offline, the library's) for one of the last songs.
    Radio,
    /// A top song of an artist the service says is related.
    Related,
    History,
    Liked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub track: Track,
    pub origin: Origin,
    /// Its place in the list it came from; the radio's first answers are its surest.
    pub rank: usize,
}

/// Everything the engine needs to know about the listener, taken on the thread that
/// owns the store and handed to the one that does the asking.
#[derive(Clone, Debug, Default)]
pub struct Listening {
    /// The history, newest first.
    pub heard: Vec<Heard>,
    pub liked: Vec<Track>,
    /// This session's songs, newest first, each with whether it was skipped.
    pub session: Vec<(Track, bool)>,
    /// The whole queue, and which song in it is playing.
    pub queue: Vec<Track>,
    pub current: Option<usize>,
    pub blocked_artists: Vec<String>,
    /// `Balanced`, `Familiar` or `Discovery`.
    pub mode: String,
    pub now: i64,
}

impl Listening {
    /// Read what the engine needs out of the store.
    pub fn from_store(
        store: &crate::store::Store,
        queue: &crate::model::Queue,
        session: &[(Track, bool)],
        settings: &crate::model::Settings,
    ) -> Self {
        Self {
            heard: store.listening(400).unwrap_or_default(),
            liked: store.liked(300).unwrap_or_default(),
            session: session.to_vec(),
            queue: queue.tracks.clone(),
            current: queue.current,
            blocked_artists: settings.blocked_artists.clone(),
            mode: settings.recommendation.clone(),
            now: now(),
        }
    }
    /// The songs that seed the radio: the one playing and the few before it.
    pub fn seeds(&self) -> Vec<Track> {
        let end = self.current.map_or(self.queue.len(), |i| (i + 1).min(self.queue.len()));
        self.queue[..end].iter().rev().take(SEEDS).cloned().collect()
    }
    /// Whether the songs left after the one playing are few enough to refill.
    pub fn wants_more(&self) -> bool {
        let left = self.queue.len().saturating_sub(self.current.map_or(0, |i| i + 1));
        left <= REFILL_AT
    }
    fn familiar_share(&self) -> f64 {
        match self.mode.as_str() {
            "Familiar" => 0.6,
            "Discovery" => 0.2,
            _ => 0.4,
        }
    }
}

/// What to play when a song is chosen among search results: the song alone, and what suits
/// it follows by itself. Only where nothing follows do the other results.
pub fn found(results: Vec<Track>, index: usize, autoplay: bool) -> (Vec<Track>, usize) {
    match results.get(index) {
        Some(track) if autoplay => (vec![track.clone()], 0),
        _ => (results, index),
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn artist_key(name: &str) -> String {
    source::norm(name)
}
/// Two uploads of one recording share a title and an artist, not an id.
pub(crate) fn song_key(track: &Track) -> String {
    format!("{}\u{1}{}", source::norm(&track.title), source::norm(&track.artist))
}

/// The session's taste: a weight for each artist and each song the listener has met.
/// Positive is wanted, negative is not.
#[derive(Clone, Debug, Default)]
pub struct Taste {
    pub artists: HashMap<String, f64>,
    pub songs: HashMap<String, f64>,
}

impl Taste {
    pub fn build(listening: &Listening) -> Self {
        let mut taste = Taste::default();
        let add = |taste: &mut Taste, track: &Track, artist: f64, song: f64| {
            if !track.artist.is_empty() {
                *taste.artists.entry(artist_key(&track.artist)).or_default() += artist;
            }
            *taste.songs.entry(track.id.clone()).or_default() += song;
        };
        // History: recent listening counts most, a song halving in weight every two
        // weeks. Plays count, logarithmically; skips count against.
        for heard in &listening.heard {
            let days = ((listening.now - heard.at).max(0) as f64) / 86_400.;
            let recency = 0.5f64.powf(days / 14.);
            let plays = f64::from(heard.plays).ln_1p();
            let skips = f64::from(heard.skips).ln_1p();
            add(&mut taste, &heard.track, recency * (0.5 + plays) - 0.8 * recency * skips, plays - 1.2 * skips);
        }
        for track in &listening.liked {
            add(&mut taste, track, 1.5, 2.);
        }
        // This session leans hardest: the last song finished or skipped says most.
        for (i, (track, skipped)) in listening.session.iter().enumerate() {
            let weight = 0.85f64.powi(i as i32);
            if *skipped {
                add(&mut taste, track, -2.5 * weight, -3. * weight);
            } else {
                add(&mut taste, track, 2. * weight, 0.5 * weight);
            }
        }
        taste
    }
    pub fn artist(&self, name: &str) -> f64 {
        self.artists.get(&artist_key(name)).copied().unwrap_or(0.)
    }
    pub fn song(&self, id: &str) -> f64 {
        self.songs.get(id).copied().unwrap_or(0.)
    }
}

/// How well a candidate suits this listener now.
pub fn score(candidate: &Candidate, taste: &Taste, votes: usize) -> f64 {
    let origin = match candidate.origin {
        Origin::Radio => 1.0,
        Origin::Liked => 0.7,
        Origin::Related => 0.6,
        Origin::History => 0.4,
    };
    let place = 1. / (1. + candidate.rank as f64 * 0.08);
    origin * place
        + 0.3 * votes.saturating_sub(1) as f64
        + 0.6 * taste.artist(&candidate.track.artist).tanh()
        + 0.4 * taste.song(&candidate.track.id).tanh()
        + if candidate.track.liked { 0.4 } else { 0. }
}

/// Pick `count` songs out of `candidates` for the end of the queue.
pub fn recommend(candidates: Vec<Candidate>, listening: &Listening, count: usize, seed: u64) -> Vec<Track> {
    let taste = Taste::build(listening);
    let mut rng = fastrand::Rng::with_seed(seed);
    // What the listener already knows: anything in their history or their likes.
    let known: HashSet<&str> = listening
        .heard
        .iter()
        .map(|h| h.track.id.as_str())
        .chain(listening.liked.iter().map(|t| t.id.as_str()))
        .collect();
    let known_songs: HashSet<String> = listening
        .heard
        .iter()
        .map(|h| song_key(&h.track))
        .chain(listening.liked.iter().map(song_key))
        .collect();
    // Never: what is queued, what played recently, what was skipped this session.
    let mut banned: HashSet<String> = listening.queue.iter().map(|t| t.id.clone()).collect();
    let mut banned_songs: HashSet<String> = listening.queue.iter().map(song_key).collect();
    for (i, heard) in listening.heard.iter().enumerate() {
        let age = listening.now - heard.at;
        if age < RECENT_HOURS * 3600 || (i < RECENT_SONGS && age < WEEK) {
            banned.insert(heard.track.id.clone());
            banned_songs.insert(song_key(&heard.track));
        }
    }
    for (track, skipped) in &listening.session {
        banned.insert(track.id.clone());
        banned_songs.insert(song_key(track));
        if *skipped {
            // A song skipped today is not wanted back tonight under another upload.
            banned_songs.insert(song_key(track));
        }
    }
    let blocked: HashSet<String> = listening.blocked_artists.iter().map(|a| artist_key(a)).collect();

    // One entry per song, counting how many lists offered it.
    let mut votes: HashMap<String, usize> = HashMap::new();
    let mut best: HashMap<String, Candidate> = HashMap::new();
    for candidate in candidates {
        let t = &candidate.track;
        if t.id.is_empty()
            || t.blocked
            || banned.contains(&t.id)
            || banned_songs.contains(&song_key(t))
            || blocked.contains(&artist_key(&t.artist))
        {
            continue;
        }
        let key = song_key(t);
        *votes.entry(key.clone()).or_default() += 1;
        let keep = match best.get(&key) {
            Some(old) => score(&candidate, &taste, 1) > score(old, &taste, 1),
            None => true,
        };
        if keep {
            best.insert(key, candidate);
        }
    }
    // Scored, with a little seeded chance so two evenings do not sound the same, and
    // songs the taste profile counts against left out altogether.
    let mut fresh: Vec<(f64, Track)> = Vec::new();
    let mut familiar: Vec<(f64, Track)> = Vec::new();
    let mut entries: Vec<(String, Candidate)> = best.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (key, candidate) in entries {
        if taste.song(&candidate.track.id) < -1. || taste.artist(&candidate.track.artist) < -2. {
            continue;
        }
        let value = score(&candidate, &taste, votes[&key]) + rng.f64() * 0.15;
        let is_known = known.contains(candidate.track.id.as_str()) || known_songs.contains(&key);
        if is_known { &mut familiar } else { &mut fresh }.push((value, candidate.track));
    }
    let order = |list: &mut Vec<(f64, Track)>| {
        list.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    };
    order(&mut fresh);
    order(&mut familiar);

    // The artists of the last songs in the queue count for the gap rule.
    let mut recent: Vec<String> = listening
        .queue
        .iter()
        .rev()
        .take(ARTIST_GAP - 1)
        .map(|t| artist_key(&t.artist))
        .collect();
    recent.reverse();
    let share = listening.familiar_share();
    let mut out: Vec<Track> = Vec::with_capacity(count);
    let mut taken_familiar = 0usize;
    while out.len() < count && !(fresh.is_empty() && familiar.is_empty()) {
        // Keep the familiar share as close to its target as the picks so far allow.
        let want_familiar = (taken_familiar as f64) < share * (out.len() + 1) as f64 - 0.5 + f64::EPSILON;
        let fits = |t: &Track| {
            let a = artist_key(&t.artist);
            a.is_empty() || !recent.iter().rev().take(ARTIST_GAP - 1).any(|r| *r == a)
        };
        let from_fresh = fresh.iter().position(|(_, t)| fits(t));
        let from_familiar = familiar.iter().position(|(_, t)| fits(t));
        let pick = match (want_familiar, from_fresh, from_familiar) {
            (true, _, Some(i)) | (false, None, Some(i)) => {
                taken_familiar += 1;
                familiar.remove(i).1
            }
            (_, Some(i), _) => fresh.remove(i).1,
            // Nothing left fits the artist rule: stop rather than break it.
            (_, None, None) => break,
        };
        recent.push(artist_key(&pick.artist));
        out.push(pick);
    }
    out
}

/// The songs a service would play after `seed`. YouTube Music is asked, by its own id or, for a local or imported song, by the id
/// of its closest match there. `Familiar` keeps to the same artist; `Discovery` leaves
/// that artist out.
pub fn service_radio(seed: &Track, mode: &str, ticket: &Ticket) -> anyhow::Result<Vec<Track>> {
    let artist = source::norm(&seed.artist);
    if mode == "Familiar" && !seed.artist.is_empty() {
        let found = ytm::search(&seed.artist, source::Filter::Songs, ticket)?;
        return Ok(found
            .tracks
            .into_iter()
            .filter(|t| t.id != seed.id && source::norm(&t.artist).contains(&artist))
            .take(25)
            .collect());
    }
    let video = match ytm::parse_video(&seed.id).or_else(|| ytm::parse_video(&seed.source_id)) {
        Some(v) => v,
        None => youtube_match(seed, ticket)?,
    };
    let (list, _) = ytm::radio(&video, ticket)?;
    Ok(list
        .into_iter()
        .filter(|t| mode != "Discovery" || source::norm(&t.artist) != artist)
        .collect())
}

/// The YouTube Music video that best matches a song from elsewhere.
pub fn youtube_match(seed: &Track, ticket: &Ticket) -> anyhow::Result<String> {
    let query = format!("{} {}", seed.artist, seed.title);
    let found = ytm::search(&query, source::Filter::Songs, ticket)?;
    found
        .tracks
        .into_iter()
        .max_by(|a, b| {
            crate::provider::match_score(seed, a).total_cmp(&crate::provider::match_score(seed, b))
        })
        .map(|t| t.source_id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| anyhow::anyhow!("Nothing like this song was found"))
}

/// The top songs of a few artists YouTube Music says are related to this one.
pub fn related_artists(seed: &Track, ticket: &Ticket) -> Vec<Track> {
    let artist = if seed.artist_id.starts_with("UC") {
        seed.artist_id.clone()
    } else if !seed.artist.is_empty() {
        match ytm::search(&seed.artist, source::Filter::Artists, ticket) {
            Ok(found) => found
                .cards
                .into_iter()
                .find(|c| c.kind == Kind::Artist && source::norm(&c.title) == source::norm(&seed.artist))
                .map(|c| c.id)
                .unwrap_or_default(),
            Err(_) => String::new(),
        }
    } else {
        String::new()
    };
    if artist.is_empty() {
        return Vec::new();
    }
    let Ok(page) = ytm::page(&artist, ticket) else {
        return Vec::new();
    };
    let related: Vec<String> = page
        .shelves
        .iter()
        .flat_map(|s| &s.cards)
        .filter(|c| c.kind == Kind::Artist && c.id != artist)
        .map(|c| c.id.clone())
        .take(3)
        .collect();
    let mut out = Vec::new();
    for id in related {
        if ticket.canceled() {
            break;
        }
        if let Ok(page) = ytm::page(&id, ticket) {
            out.extend(page.tracks.into_iter().take(5));
        }
    }
    out
}

/// The history and likes, as candidates: songs the listener knows and has not heard
/// lately, from the artists the session is on first.
pub fn gather_known(listening: &Listening) -> Vec<Candidate> {
    let seeds: HashSet<String> = listening.seeds().iter().map(|t| artist_key(&t.artist)).collect();
    let mut history: Vec<&Heard> = listening.heard.iter().collect();
    history.sort_by_key(|h| std::cmp::Reverse((seeds.contains(&artist_key(&h.track.artist)), h.plays)));
    let mut out: Vec<Candidate> = history
        .into_iter()
        .take(60)
        .enumerate()
        .map(|(rank, h)| Candidate { track: h.track.clone(), origin: Origin::History, rank })
        .collect();
    out.extend(listening.liked.iter().take(60).enumerate().map(|(rank, t)| Candidate {
        track: t.clone(),
        origin: Origin::Liked,
        rank,
    }));
    out
}

/// Everything the network offers: the radio for the last few songs, and the top songs
/// of related artists, then the history and likes.
pub fn gather_online(listening: &Listening, ticket: &Ticket) -> Vec<Candidate> {
    let mut out = Vec::new();
    let seeds = listening.seeds();
    for seed in &seeds {
        if ticket.canceled() {
            break;
        }
        if let Ok(list) = service_radio(seed, &listening.mode, ticket) {
            out.extend(list.into_iter().take(25).enumerate().map(|(rank, track)| Candidate {
                track,
                origin: Origin::Radio,
                rank,
            }));
        }
    }
    if let Some(seed) = seeds.first()
        && listening.mode != "Familiar"
        && !ticket.canceled()
    {
        out.extend(related_artists(seed, ticket).into_iter().enumerate().map(|(rank, track)| Candidate {
            track,
            origin: Origin::Related,
            rank,
        }));
    }
    out.extend(gather_known(listening));
    out
}

/// Offline, the library is the radio: what the local radio would play after each of
/// the last few songs, then the history and likes.
pub fn gather_local(listening: &Listening, pool: &[Track]) -> Vec<Candidate> {
    let queued: Vec<String> = listening.queue.iter().map(|t| t.id.clone()).collect();
    let mut out = Vec::new();
    for seed in listening.seeds() {
        out.extend(
            similar(&seed, pool, &queued, 25, &listening.mode)
                .into_iter()
                .enumerate()
                .map(|(rank, track)| Candidate { track, origin: Origin::Radio, rank }),
        );
    }
    let known: HashSet<&str> = pool.iter().map(|t| t.id.as_str()).collect();
    // Offline, only songs that can play from here are worth offering.
    out.extend(gather_known(listening).into_iter().filter(|c| c.track.is_local() || known.contains(c.track.id.as_str())));
    out
}

/// The whole of autoplay in one call: gather, then pick. Online asks the services;
/// offline (or with nothing from them) the library answers.
fn seed_of(listening: &Listening) -> u64 {
    listening.now as u64 ^ listening.queue.len() as u64
}
pub fn autoplay(listening: &Listening, pool: &[Track], online: bool, ticket: &Ticket) -> Vec<Track> {
    let seed = seed_of(listening);
    if online {
        let picks = recommend(gather_online(listening, ticket), listening, BATCH, seed);
        if !picks.is_empty() {
            return picks;
        }
        // A song no service has a radio for still says what to look for.
        if let Some(seed) = listening.seeds().into_iter().find(|t| !t.artist.trim().is_empty())
            && let Ok(found) = crate::source::ytm::search(&format!("{} music mix", seed.artist), crate::source::Filter::Songs, ticket)
        {
            let found = found.tracks.into_iter().enumerate().map(|(rank, track)| Candidate { track, origin: Origin::Related, rank }).collect();
            let picks = recommend(found, listening, BATCH, seed_of(listening));
            if !picks.is_empty() {
                return picks;
            }
        }
    }
    recommend(gather_local(listening, pool), listening, BATCH, seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, artist: &str) -> Track {
        Track {
            id: id.into(),
            title: format!("Title {id}"),
            artist: artist.into(),
            source: "YouTube Music".into(),
            ..Track::default()
        }
    }
    fn radio(ids: &[(&str, &str)]) -> Vec<Candidate> {
        ids.iter()
            .enumerate()
            .map(|(rank, (id, artist))| Candidate { track: song(id, artist), origin: Origin::Radio, rank })
            .collect()
    }
    const DAY: i64 = 86_400;
    #[test]
    fn a_found_song_plays_alone_and_what_suits_it_follows() {
        let all = vec![song("a", "Ada"), song("b", "Bo"), song("c", "Cy")];
        let (list, at) = found(all.clone(), 1, true);
        assert_eq!((list.len(), list[at].id.as_str()), (1, "b"));
        assert_eq!(found(all.clone(), 1, false).1, 1);
        assert_eq!(found(all, 9, true).0.len(), 3);
    }
    const NOW: i64 = 1_800_000_000;
    fn heard(id: &str, artist: &str, days_ago: i64, plays: u32, skips: u32) -> Heard {
        Heard { track: song(id, artist), at: NOW - days_ago * DAY, plays, skips }
    }
    fn listening(queue: Vec<Track>) -> Listening {
        Listening {
            current: Some(queue.len().saturating_sub(1)),
            queue,
            mode: "Balanced".into(),
            now: NOW,
            ..Listening::default()
        }
    }
    /// A broad field: twenty new songs over ten artists, and ten known ones (heard
    /// long enough ago to be offered again) over five more.
    fn field() -> (Listening, Vec<Candidate>) {
        let mut l = listening(vec![song("q1", "Queue One"), song("q2", "Queue Two")]);
        let mut candidates = Vec::new();
        for i in 0..20 {
            candidates.push(Candidate { track: song(&format!("new{i}"), &format!("Fresh {}", i % 10)), origin: Origin::Radio, rank: i });
        }
        for i in 0..10 {
            let h = heard(&format!("old{i}"), &format!("Known {}", i % 5), 30 + i as i64, 4, 0);
            candidates.push(Candidate { track: h.track.clone(), origin: Origin::History, rank: i });
            l.heard.push(h);
        }
        // The very latest listening is recent and so off limits.
        l.heard.insert(0, heard("just", "Recent", 0, 1, 0));
        candidates.push(Candidate { track: song("just", "Recent"), origin: Origin::Radio, rank: 0 });
        (l, candidates)
    }

    #[test]
    fn the_same_seed_gives_the_same_picks() {
        let (l, c) = field();
        assert_eq!(recommend(c.clone(), &l, 10, 42), recommend(c.clone(), &l, 10, 42));
        let other: Vec<_> = (0..20).map(|s| recommend(c.clone(), &l, 10, s)).collect();
        assert!(other.iter().any(|p| *p != other[0]), "the seed does change the order");
    }

    #[test]
    fn nothing_played_recently_or_already_queued_comes_back() {
        let (mut l, mut c) = field();
        c.extend(radio(&[("q1", "Queue One"), ("q2", "Queue Two")]));
        // A different upload of a queued song, by title and artist.
        let mut copy = song("q1-copy", "Queue One");
        copy.title = "Title q1".into();
        c.push(Candidate { track: copy, origin: Origin::Radio, rank: 0 });
        l.session.push((song("skipped", "Skippy"), true));
        c.extend(radio(&[("skipped", "Skippy")]));
        for seed in 0..30 {
            let picks = recommend(c.clone(), &l, 10, seed);
            for banned in ["q1", "q2", "q1-copy", "just", "skipped"] {
                assert!(picks.iter().all(|t| t.id != banned), "{banned} came back with seed {seed}");
            }
        }
    }

    /// Recent is two days, or the last thirty plays of the past week; a song from a
    /// month ago is what familiar means and may come back.
    #[test]
    fn recent_means_days_not_forever() {
        let mut l = listening(vec![song("q", "Queue")]);
        l.heard = vec![
            heard("yesterday", "A1", 1, 3, 0),
            heard("this-week", "A2", 4, 3, 0),
            heard("last-month", "A3", 30, 3, 0),
        ];
        let c = radio(&[("yesterday", "A1"), ("this-week", "A2"), ("last-month", "A3")]);
        let picks: Vec<String> = recommend(c, &l, 3, 1).into_iter().map(|t| t.id).collect();
        assert_eq!(picks, vec!["last-month".to_string()]);
    }

    #[test]
    fn one_artist_never_twice_within_five_songs() {
        let (l, mut c) = field();
        // A radio that wants the same artist over and over.
        for i in 0..15 {
            c.push(Candidate { track: song(&format!("pile{i}"), "Pile"), origin: Origin::Radio, rank: 0 });
        }
        for seed in 0..50 {
            let picks = recommend(c.clone(), &l, 10, seed);
            assert_eq!(picks.len(), 10);
            let mut all: Vec<String> = l.queue.iter().map(|t| artist_key(&t.artist)).collect();
            all.extend(picks.iter().map(|t| artist_key(&t.artist)));
            for w in all.windows(ARTIST_GAP) {
                let distinct: HashSet<&String> = w.iter().collect();
                assert_eq!(distinct.len(), ARTIST_GAP, "an artist twice in {w:?} (seed {seed})");
            }
        }
    }

    #[test]
    fn about_six_new_songs_to_four_familiar() {
        let (l, c) = field();
        let mut familiar = 0;
        let mut total = 0;
        for seed in 0..40 {
            let picks = recommend(c.clone(), &l, 10, seed);
            total += picks.len();
            familiar += picks.iter().filter(|t| t.id.starts_with("old")).count();
            let mine = picks.iter().filter(|t| t.id.starts_with("old")).count();
            assert!((3..=5).contains(&mine), "{mine} familiar in ten (seed {seed})");
        }
        let share = familiar as f64 / total as f64;
        assert!((share - 0.4).abs() < 0.05, "familiar share {share:.2}");
        // Discovery leans new, Familiar leans known.
        let mut d = l.clone();
        d.mode = "Discovery".into();
        let known = |p: &[Track]| p.iter().filter(|t| t.id.starts_with("old")).count();
        assert!(known(&recommend(c.clone(), &d, 10, 1)) <= 2);
        let mut f = l.clone();
        f.mode = "Familiar".into();
        assert!(known(&recommend(c.clone(), &f, 10, 1)) >= 6);
    }

    #[test]
    fn skips_count_against_and_likes_and_plays_count_for() {
        let mut l = listening(vec![song("q", "Queue")]);
        l.session = vec![(song("s1", "Skipped Artist"), true), (song("s2", "Skipped Artist"), true)];
        l.heard = vec![heard("h", "Loved Artist", 40, 30, 0)];
        let taste = Taste::build(&l);
        assert!(taste.artist("Skipped Artist") < 0.);
        assert!(taste.artist("Loved Artist") > 0.);
        let c = radio(&[("a", "Skipped Artist"), ("b", "Neutral"), ("c", "Loved Artist")]);
        // Equal radio places, so taste decides: loved first, the skipped artist last or out.
        let c: Vec<Candidate> = c.into_iter().map(|mut x| { x.rank = 0; x }).collect();
        let picks = recommend(c, &l, 3, 7);
        assert_eq!(picks[0].id, "c", "{picks:?}");
        assert!(picks.iter().all(|t| t.id != "a"), "an artist skipped twice tonight is left out");
        // A liked song outranks the same place in the radio without one.
        let mut liked = song("liked", "Other");
        liked.liked = true;
        let t = Taste::default();
        let a = Candidate { track: liked, origin: Origin::Radio, rank: 3 };
        let b = Candidate { track: song("plain", "Other2"), origin: Origin::Radio, rank: 3 };
        assert!(score(&a, &t, 1) > score(&b, &t, 1));
        // A song more lists agree on wins over one only one list offered.
        assert!(score(&b, &t, 3) > score(&b, &t, 1));
    }

    #[test]
    fn hidden_artists_and_hidden_songs_stay_out() {
        let (mut l, mut c) = field();
        l.blocked_artists = vec!["fresh 1".into()];
        let mut hidden = song("hidden", "Somebody");
        hidden.blocked = true;
        c.push(Candidate { track: hidden, origin: Origin::Radio, rank: 0 });
        let picks = recommend(c, &l, 10, 3);
        assert!(picks.iter().all(|t| t.artist != "Fresh 1" && t.id != "hidden"));
    }

    #[test]
    fn the_queue_asks_for_more_while_five_songs_are_left() {
        let queue: Vec<Track> = (0..10).map(|i| song(&format!("s{i}"), "A")).collect();
        let mut l = listening(queue);
        l.current = Some(3);
        assert!(!l.wants_more(), "six left");
        l.current = Some(4);
        assert!(l.wants_more(), "five left is early enough to refill");
        assert_eq!(l.seeds().iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["s4", "s3", "s2"]);
    }

    #[test]
    fn offline_the_library_is_the_radio() {
        let mut l = listening(vec![Track { id: "seed".into(), title: "Northern Light".into(), artist: "Kai Fen".into(), album: "Long Road".into(), ..Track::default() }]);
        l.current = Some(0);
        let pool: Vec<Track> = (0..7)
            .map(|i| Track { id: format!("lib{i}"), title: format!("Song {i}"), artist: if i < 3 { "Kai Fen".into() } else { format!("Other {i}") }, album: "Long Road".into(), ..Track::default() })
            .collect();
        let picks = recommend(gather_local(&l, &pool), &l, 6, 1);
        assert!(!picks.is_empty());
        assert!(picks.iter().all(|t| t.id != "seed"));
        assert_ne!(picks[0].artist, "Kai Fen", "the artist just played waits its five songs");
        assert!(picks.iter().any(|t| t.artist == "Kai Fen"), "and comes back after them: {picks:?}");
    }
}

/// The first of each recording, in the order given. A service keeps several uploads
/// of one song, and the catalogue ends up holding some of them twice.
/// Smart Shuffle's picks for the songs still to come: as many from the listener's own
/// library as there is room for, none already there, none by an artist they hid.
pub fn smart_picks(q: &crate::model::Queue, store: &crate::store::Store, settings: &crate::model::Settings) -> Vec<Track> {
    let room = q.smart_room();
    if room == 0 {
        return Vec::new();
    }
    let start = q.current.map_or(0, |i| i + 1);
    let pool = store.radio_pool(300).unwrap_or_default();
    let list: Vec<Track> = q.tracks.iter().skip(start).cloned().collect();
    let mut rng = fastrand::Rng::new();
    crate::model::smart_picks(&list, &pool, room, &settings.recommendation, &mut rng)
        .into_iter()
        .filter(|t| !q.tracks.iter().any(|have| have.id == t.id))
        .filter(|t| !settings.blocked_artists.iter().any(|a| a.eq_ignore_ascii_case(&t.artist)))
        .collect()
}
/// Put them into the queue, one after every three or four songs.
pub fn fill_smart(q: &mut crate::model::Queue, store: &crate::store::Store, settings: &crate::model::Settings) {
    let picks = smart_picks(q, store, settings);
    q.add_suggestions(picks, &mut fastrand::Rng::new());
}

/// The first of each id, in the order given.
pub fn unique_ids(tracks: Vec<Track>) -> Vec<Track> {
    let mut seen = HashSet::new();
    tracks.into_iter().filter(|t| seen.insert(t.id.clone())).collect()
}
pub fn unique(tracks: Vec<Track>) -> Vec<Track> {
    let mut seen = std::collections::HashSet::new();
    tracks.into_iter().filter(|t| t.is_local() || seen.insert(song_key(t))).collect()
}

#[cfg(test)]
mod unique_tests {
    use super::*;

    #[test]
    fn a_recording_is_listed_once_and_files_are_all_kept() {
        let song = |id: &str, title: &str, source: &str| Track {
            id: id.into(),
            title: title.into(),
            artist: "The Neighbourhood".into(),
            source: source.into(),
            ..Track::default()
        };
        let ids: Vec<String> = unique(vec![
            song("youtube:a", "Sweater Weather", "YouTube Music"),
            song("ytmusic:a", "Sweater Weather", "YouTube Music"),
            song("b", "Fallen Star", "YouTube Music"),
            song("c", "Sweater Weather", "Local"),
        ])
        .into_iter()
        .map(|t| t.id)
        .collect();
        assert_eq!(ids, ["youtube:a", "b", "c"]);
    }
}
