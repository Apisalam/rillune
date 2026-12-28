//! Autoplay's recommendation engine: what plays when the queue runs out.
//!
//! Candidates come from four places: the service's radio for the last few songs,
//! the top songs of artists related to the one playing, the listener's history and
//! their likes. Each is scored against a taste profile built from this session and
//! the history behind it (recency, plays and likes count for a song or an artist,
//! skips count against), then picked under four rules: nothing played in the past week or
//! among the last hundred and fifty songs, never the same artist twice within five songs nor
//! more than twice in one batch, and mostly songs the listener has never heard: eight new
//! to two familiar, as a radio does it. The network half (`gather_online`) is kept apart from the
//! scoring half (`recommend`), which is pure and takes a seed, so the scoring can be
//! tested exactly.

use crate::model::{Track, similar};
use crate::source::{self, Kind, soundcloud, ytm};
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
/// past month, is not offered. Older history is fair game: that is what familiar means.
pub const RECENT_SONGS: usize = 150;
pub const RECENT_HOURS: i64 = 7 * 24;
const WEEK: i64 = 30 * 86_400;
/// One artist at most this many times in one batch.
pub const ARTIST_BATCH: usize = 2;
/// How many of the last songs seed the service radio.
pub const SEEDS: usize = 3;
/// How many places further down an autoplay song's radio starts, beside the listener's own.
const AUTOPLAY_SEED_BEHIND: usize = 10;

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
    /// How far the rule against what was heard lately is let go, when keeping it leaves
    /// nothing to play: 0 a week and a hundred and fifty songs, 1 two days and thirty, 2 only
    /// what is queued and what was skipped tonight.
    pub relax: u8,
    /// Only one artist's songs are offered, so one after another is what is wanted.
    pub alone: bool,
    /// Artists the listener follows: they count for, as a favourite does.
    pub followed: Vec<String>,
    /// The songs the listener chose for this list, in its order, without what autoplay or
    /// Smart Shuffle put in. They seed the radio beside the song playing, so that autoplay
    /// keeps to them rather than following its own last picks further and further away.
    pub chosen: Vec<Track>,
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
            relax: 0,
            alone: false,
            followed: crate::mixes::Kept::load(&crate::store::data_dir()).followed.into_iter().map(|f| f.name).collect(),
            chosen: chosen_part(queue),
        }
    }
    /// The songs that seed the radio: the one playing, and two more out of the last ten, a
    /// different two each time, so that the radio does not offer the same songs again.
    /// The two others come from the songs the listener chose, the last ten of them, while
    /// there are any; only without them from autoplay's own.
    pub fn seeds(&self) -> Vec<Track> {
        let end = self.current.map_or(self.queue.len(), |i| (i + 1).min(self.queue.len()));
        let mut back: Vec<Track> = self.queue[..end].iter().rev().take(10).cloned().collect();
        if back.is_empty() {
            back = self.chosen.iter().rev().take(10).cloned().collect();
        }
        if back.is_empty() {
            return back;
        }
        let first = back.remove(0);
        let own: Vec<Track> = self.chosen.iter().rev().filter(|t| t.id != first.id).take(10).cloned().collect();
        let mut rest = if own.is_empty() { back } else { own };
        if rest.len() > SEEDS - 1 {
            let mut rng = fastrand::Rng::with_seed(self.now as u64 ^ self.queue.len() as u64);
            rng.shuffle(&mut rest);
        }
        std::iter::once(first).chain(rest.into_iter().take(SEEDS - 1)).collect()
    }
    /// The kinds of version (slowed, sped up, ...) the listener is on: the song playing and
    /// the songs they chose. Others are not offered.
    fn versions(&self) -> u16 {
        self.seeds().iter().chain(&self.chosen).fold(0, |kinds, t| kinds | version(t))
    }
    /// Whether the songs left after the one playing are few enough to refill.
    pub fn wants_more(&self) -> bool {
        let left = self.queue.len().saturating_sub(self.current.map_or(0, |i| i + 1));
        left <= REFILL_AT
    }
    fn familiar_share(&self) -> f64 {
        match self.mode.as_str() {
            "Familiar" => 0.45,
            "Discovery" => 0.05,
            _ => 0.2,
        }
    }
}

/// The songs of a queue the listener chose: those before autoplay's first, less what Smart
/// Shuffle put in. Once autoplay's songs are all that is left, none.
pub fn chosen_part(queue: &crate::model::Queue) -> Vec<Track> {
    let end = match &queue.continued {
        Some(first) => queue.tracks.iter().position(|t| &t.id == first).unwrap_or(0),
        None => queue.tracks.len(),
    };
    queue.tracks[..end].iter().filter(|t| !queue.is_suggested(&t.id)).cloned().collect()
}

/// The last `n` of them, in their order.
fn chosen_last(queue: &crate::model::Queue, n: usize) -> Vec<Track> {
    let end = match &queue.continued {
        Some(first) => queue.tracks.iter().position(|t| &t.id == first).unwrap_or(0),
        None => queue.tracks.len(),
    };
    let mut last: Vec<Track> = queue.tracks[..end].iter().rev().filter(|t| !queue.is_suggested(&t.id)).take(n).cloned().collect();
    last.reverse();
    last
}

/// Kinds of version that are another song to the ear, and that autoplay offers only after
/// songs of the same kind: a radio from one slowed song is all anonymous slowed uploads.
pub const SLOWED: u16 = 1;
pub const SPED_UP: u16 = 2;
pub const EIGHT_D: u16 = 4;
pub const BOOSTED: u16 = 8;
pub const HOURS: u16 = 16;
pub const TYPE_BEAT: u16 = 32;
pub const AI: u16 = 64;
pub const KARAOKE: u16 = 128;
pub const COVER: u16 = 256;
/// A song uploaded again with its words on screen, often under somebody else's name.
pub const LYRIC_VIDEO: u16 = 512;

/// Which of those kinds a song is, by its title (and, for the edits, its artist's name, as
/// with channels that upload nothing else).
pub fn version(track: &Track) -> u16 {
    let words = |s: &str| -> Vec<String> { s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect() };
    let title = words(&track.title);
    let artist = words(&track.artist);
    let has = |w: &[String], a: &str| w.iter().any(|x| x == a);
    let pair = |w: &[String], a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    let mut kinds = 0;
    for w in [&title, &artist] {
        if has(w, "slowed") || has(w, "reverb") || has(w, "screwed") {
            kinds |= SLOWED;
        }
        if pair(w, "sped", "up") || pair(w, "speed", "up") || has(w, "spedup") || has(w, "nightcore") {
            kinds |= SPED_UP;
        }
        if has(w, "8d") {
            kinds |= EIGHT_D;
        }
        if pair(w, "bass", "boosted") || has(w, "bassboosted") {
            kinds |= BOOSTED;
        }
    }
    if title.windows(2).any(|p| p[0].chars().all(|c| c.is_ascii_digit()) && (p[1] == "hour" || p[1] == "hours")) || has(&title, "1hour") {
        kinds |= HOURS;
    }
    if pair(&title, "type", "beat") {
        kinds |= TYPE_BEAT;
    }
    if pair(&title, "ai", "cover") || pair(&title, "ai", "version") || pair(&title, "ai", "remix") || pair(&title, "ai", "generated") {
        kinds |= AI;
    } else if has(&title, "cover") {
        kinds |= COVER;
    }
    if has(&title, "karaoke") || has(&title, "instrumental") {
        kinds |= KARAOKE;
    }
    if has(&title, "lyrics") || has(&title, "lyric") {
        kinds |= LYRIC_VIDEO;
    }
    kinds
}

/// Every artist of a song, "A, B & C" as three.
fn artists_of(artist: &str) -> Vec<String> {
    let mut all = artist.to_lowercase();
    for and in [" & ", " x ", " feat. ", " feat ", " ft. ", " ft ", " and ", " with "] {
        all = all.replace(and, ",");
    }
    all.split(',').map(artist_key).filter(|a| !a.is_empty()).collect()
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
    format!("{}\u{1}{}", source::norm(&bare_title(&track.title)), source::norm(first_artist(&track.artist)))
}

/// A title without what only tells one version from another: "(Radio Edit)", "[Remastered]",
/// "- Live", "feat. Somebody". Autoplay does not play the same song twice under two names.
fn bare_title(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in title.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let lower = out.to_lowercase();
    let cut = [" - ", " feat.", " feat ", " ft.", " ft "].iter().filter_map(|w| lower.find(w)).min().unwrap_or(out.len());
    let bare = out.get(..cut).unwrap_or(&out).trim();
    if bare.is_empty() { title.trim().to_owned() } else { bare.to_owned() }
}

/// The first of several artists, so "A, B" and "A & B" and "A" are one.
fn first_artist(artist: &str) -> &str {
    let lower = artist.to_lowercase();
    let cut = [",", " & ", " x ", " feat", " ft.", " and "].iter().filter_map(|w| lower.find(w)).min().unwrap_or(artist.len());
    artist.get(..cut).unwrap_or(artist).trim()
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
        for name in &listening.followed {
            *taste.artists.entry(artist_key(name)).or_default() += 1.5;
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
        let (hours, songs, within) = match listening.relax {
            0 => (RECENT_HOURS, RECENT_SONGS, WEEK),
            1 => (48, 30, 7 * 86_400),
            _ => (0, 0, 0),
        };
        if age < hours * 3600 || (i < songs && age < within) {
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
    let versions = listening.versions();
    // Where the music is now: the artists of the seeds and of everything the radios and the
    // related artists offered. A favourite from elsewhere in the history or the likes waits
    // until the listener is there again, rather than breaking into another genre.
    let seeds = listening.seeds();
    let near: HashSet<String> = seeds
        .iter()
        .chain(candidates.iter().filter(|c| matches!(c.origin, Origin::Radio | Origin::Related)).map(|c| &c.track))
        .flat_map(|t| artists_of(&t.artist))
        .collect();
    let radio_answered = candidates.iter().any(|c| matches!(c.origin, Origin::Radio | Origin::Related));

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
            || version(t) & !versions != 0
            || (radio_answered && matches!(candidate.origin, Origin::History | Origin::Liked) && !artists_of(&t.artist).iter().any(|a| near.contains(a)))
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
        // Enough chance that the radio's few surest songs do not come first every time.
        let value = score(&candidate, &taste, votes[&key]) + rng.f64() * 0.35;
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
            listening.alone || a.is_empty() || (!recent.iter().rev().take(ARTIST_GAP - 1).any(|r| *r == a) && out.iter().filter(|o| artist_key(&o.artist) == a).count() < ARTIST_BATCH)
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

/// What follows a SoundCloud song, from SoundCloud: YouTube Music knows few of its songs, and
/// when it knew none, or did not answer, nothing followed. `Familiar` begins with the artist's
/// own songs, and the related ones stand behind them so that the music goes on.
fn soundcloud_radio(seed: &Track, mode: &str, ticket: &Ticket) -> anyhow::Result<Vec<Track>> {
    let artist = source::norm(&seed.artist);
    let versions = version(seed);
    let own = |t: &Track| !artist.is_empty() && source::norm(&t.artist) == artist;
    let mut list = Vec::new();
    if mode == "Familiar" && !artist.is_empty() {
        // The related songs do without it.
        list = soundcloud::search(&seed.artist, ticket).unwrap_or_default();
        list.retain(own);
        list.truncate(15);
    }
    match soundcloud::related(seed, ticket) {
        Ok(more) => list.extend(more),
        Err(e) if list.is_empty() => return Err(e),
        Err(_) => {}
    }
    list.retain(|t| t.id != seed.id && (mode != "Discovery" || !own(t)) && version(t) & !versions == 0);
    Ok(unique_ids(list))
}

/// The songs a service would play after `seed`. SoundCloud is asked about its own songs.
/// YouTube Music is asked about all others, by its own id or, for a local or imported song, by the id
/// of its closest match there. `Familiar` keeps to the same artist; `Discovery` leaves
/// that artist out.
pub fn service_radio(seed: &Track, mode: &str, ticket: &Ticket) -> anyhow::Result<Vec<Track>> {
    if soundcloud::is_soundcloud(seed) {
        return soundcloud_radio(seed, mode, ticket);
    }
    let artist = source::norm(&seed.artist);
    if mode == "Familiar" && !seed.artist.is_empty() {
        return Ok(ytm::search_long(&seed.artist, ticket)?
            .into_iter()
            .filter(|t| t.id != seed.id && source::norm(&t.artist).contains(&artist))
            .take(25)
            .collect());
    }
    // An imported song that has played is known by where it was found, and is not searched again.
    let video = match [&seed.id, &seed.source_id, &seed.location].into_iter().find_map(|s| ytm::parse_video(s)) {
        Some(v) => v,
        None => youtube_match(seed, ticket)?,
    };
    let (list, _) = ytm::radio(&video, ticket)?;
    let versions = version(seed);
    Ok(list
        .into_iter()
        .filter(|t| mode != "Discovery" || source::norm(&t.artist) != artist)
        .filter(|t| version(t) & !versions == 0)
        .collect())
}

/// The YouTube Music video that best matches a song from elsewhere.
pub fn youtube_match(seed: &Track, ticket: &Ticket) -> anyhow::Result<String> {
    let query = format!("{} {}", seed.artist, seed.title);
    let found = ytm::search(&query, source::Filter::Songs, ticket)?;
    best_match(seed, found.tracks).ok_or_else(|| anyhow::anyhow!("Nothing like this song was found"))
}

/// The closest of `found` to `seed`, if it is close enough to be the same song: a radio
/// seeded from another song altogether plays another genre altogether.
pub fn best_match(seed: &Track, found: Vec<Track>) -> Option<String> {
    found
        .into_iter()
        .map(|t| (crate::provider::match_score(seed, &t), t))
        .filter(|(score, _)| *score >= MATCH_AT_LEAST)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t.source_id)
        .filter(|id| !id.is_empty())
}
/// Title and artist both there, or the whole title with the length right.
const MATCH_AT_LEAST: f64 = 0.6;

/// The top songs of a few artists YouTube Music says are related to this one.
pub fn related_artists(seed: &Track, ticket: &Ticket) -> Vec<Track> {
    // Its related songs are by others already, and a name there is often another one here.
    if soundcloud::is_soundcloud(seed) {
        return Vec::new();
    }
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
    let own: HashSet<&str> = listening.chosen.iter().map(|t| t.id.as_str()).collect();
    for seed in &seeds {
        if ticket.canceled() {
            break;
        }
        // The radio of a song autoplay itself chose counts for less than that of a song the
        // listener chose, so that the music does not walk off after its own picks.
        let behind = if own.is_empty() || own.contains(seed.id.as_str()) { 0 } else { AUTOPLAY_SEED_BEHIND };
        if let Ok(list) = service_radio(seed, &listening.mode, ticket) {
            out.extend(list.into_iter().take(25).enumerate().map(|(rank, track)| Candidate {
                track,
                origin: Origin::Radio,
                rank: rank + behind,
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
/// The picks out of `candidates`, letting the rule against what was heard lately go step by
/// step when keeping it would leave too little: the music must never stop for it.
fn pick_loosening(candidates: &[Candidate], listening: &Listening) -> Vec<Track> {
    let mut picks = Vec::new();
    for relax in 0..3 {
        let l = Listening { relax, ..listening.clone() };
        picks = recommend(candidates.to_vec(), &l, BATCH, seed_of(listening));
        if picks.len() >= 3 {
            break;
        }
    }
    picks
}

/// An artist's own songs, from the service their song is from; when that one does not answer,
/// from SoundCloud, which asks for no search of YouTube's.
fn by_the_artist(seed: &Track, ticket: &Ticket) -> Vec<Candidate> {
    let own = artists_of(&seed.artist);
    let theirs = |found: Vec<Track>| -> Vec<Candidate> {
        found
            .into_iter()
            .filter(|t| artists_of(&t.artist).iter().any(|a| own.contains(a)))
            .enumerate()
            .map(|(rank, track)| Candidate { track, origin: Origin::Related, rank })
            .collect()
    };
    if !soundcloud::is_soundcloud(seed) {
        let found = theirs(ytm::search(&seed.artist, source::Filter::Songs, ticket).map(|r| r.tracks).unwrap_or_default());
        if !found.is_empty() || source::tidal::is_tidal(seed) {
            return found;
        }
    }
    theirs(soundcloud::search(&seed.artist, ticket).unwrap_or_default())
}

/// What follows what plays.
pub fn autoplay(listening: &Listening, pool: &[Track], online: bool, ticket: &Ticket) -> Vec<Track> {
    if online {
        let found = gather_online(listening, ticket);
        if found.iter().any(|c| matches!(c.origin, Origin::Radio | Origin::Related)) {
            let picks = pick_loosening(&found, listening);
            if !picks.is_empty() {
                return picks;
            }
        }
        // A song no service has a radio for still says what to look for: its artist's own songs
        // (a search for a "mix" brings anybody's). Without this the history answered, and songs
        // that had nothing to do with this one came back into the queue.
        let seeds = listening.seeds();
        if let Some(seed) = seeds.iter().find(|t| !t.artist.trim().is_empty()) {
            // A few, and the services are asked again: they may answer by then.
            let mut picks = pick_loosening(&by_the_artist(seed, ticket), &Listening { alone: true, ..listening.clone() });
            picks.truncate(BATCH / 2);
            if !picks.is_empty() {
                return picks;
            }
        }
        // Then what the listener knows, that of the same artists before all the rest.
        let near: HashSet<String> = seeds.iter().flat_map(|t| artists_of(&t.artist)).collect();
        let close: Vec<Candidate> = found.iter().filter(|c| artists_of(&c.track.artist).iter().any(|a| near.contains(a))).cloned().collect();
        for some in [close, found] {
            let picks = pick_loosening(&some, listening);
            if !picks.is_empty() {
                return picks;
            }
        }
    }
    pick_loosening(&gather_local(listening, pool), listening)
}

/// Autoplay as every edition does it, in one place: asked for as soon as a song is chosen and
/// five or fewer are left after it (playing or still loading), on its own thread, and asked
/// again if the answer was empty, a little later each time, so the music never just stops.
#[derive(Default)]
pub struct Refill {
    asked_for: String,
    /// Which choice of a list it was asked in (`Queue::chosen`).
    asked_in: u64,
    waiting: Option<std::sync::mpsc::Receiver<Vec<Track>>>,
    again_at: Option<std::time::Instant>,
    misses: u32,
    /// The songs the listener chose for this list, kept for when autoplay's songs are all
    /// the queue still holds.
    chosen: Vec<Track>,
}

impl Refill {
    /// Call it as often as the edition looks at the player. What it returns goes to the end
    /// of the queue as autoplay's (`Command::Continue`). `ends`: the sleep timer stops the
    /// music at the end of the list.
    pub fn step(&mut self, st: &crate::audio::State, store: &crate::store::Store, session: &[(Track, bool)], settings: &crate::model::Settings, ends: bool) -> Option<Vec<Track>> {
        let mut got = None;
        if let Some(rx) = &self.waiting {
            match rx.try_recv() {
                Ok(list) => {
                    self.waiting = None;
                    // A list chosen since: this answer was for the one before, and goes; the
                    // new list is asked for below.
                    if st.queue.chosen == self.asked_in {
                        let have: HashSet<&str> = st.queue.tracks.iter().map(|t| t.id.as_str()).collect();
                        // After a TIDAL song nothing from another service, and the other way round.
                        let here = st.queue.current().and_then(crate::source::tidal::side);
                        let fits = |t: &Track| here.is_none_or(|h| crate::source::tidal::side(t).is_none_or(|s| s == h));
                        let add: Vec<Track> = list.into_iter().filter(|t| !have.contains(t.id.as_str()) && fits(t)).take(20).collect();
                        if add.is_empty() {
                            // Nothing came: ask again soon, then less often.
                            self.misses += 1;
                            self.again_at = Some(std::time::Instant::now() + std::time::Duration::from_secs([10, 30, 90][(self.misses as usize - 1).min(2)]));
                        } else {
                            self.misses = 0;
                            self.again_at = None;
                            let _ = store.ingest_all(&add);
                            got = Some(add);
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.waiting = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            }
        }
        let track = st.queue.current()?;
        let left = st.queue.tracks.len().saturating_sub(st.queue.current.unwrap_or(0) + 1);
        let again = self.again_at.is_some_and(|at| std::time::Instant::now() >= at);
        if !settings.autoplay || ends || st.queue.repeat != 0 || left > REFILL_AT || got.is_some() || (self.asked_for == track.id && self.asked_in == st.queue.chosen && !again) {
            return got;
        }
        if self.asked_in != st.queue.chosen {
            // A new list starts with no misses behind it.
            self.misses = 0;
        }
        self.asked_for = track.id.clone();
        self.asked_in = st.queue.chosen;
        self.again_at = None;
        let last = chosen_last(&st.queue, 20);
        if !last.is_empty() {
            self.chosen = last;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.waiting = Some(rx);
        // Hundreds of songs are read for it, and the followed artists: not by who looks at the
        // player, which is a window's thread at the moment a song begins.
        let (queue, session, settings, kept) = (st.queue.clone(), session.to_vec(), settings.clone(), self.chosen.clone());
        store.apart("rillune-autoplay", move |store| {
            let mut listening = Listening::from_store(store, &queue, &session, &settings);
            if listening.chosen.is_empty() {
                listening.chosen = kept;
            }
            let pool = store.radio_pool(300).unwrap_or_default();
            let _ = tx.send(autoplay(&listening, &pool, !settings.offline, &Ticket::detached()));
        });
        got
    }
    /// Whether an answer is on its way, for an edition that sleeps when nothing moves.
    pub fn busy(&self) -> bool {
        self.waiting.is_some() || self.again_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One song chosen from the service: what follows it is there within seconds, and none of
    /// it twice. Muted; `cargo test -- --ignored live_one_song`.
    #[test]
    #[ignore = "reaches music.youtube.com"]
    fn live_one_song_and_the_night_follows() {
        let dir = std::env::temp_dir().join(format!("rillune-refill-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("library.sqlite")).unwrap();
        let found = ytm::search("Daft Punk Get Lucky", source::Filter::Songs, &Ticket::detached()).unwrap();
        let first = found.tracks[0].clone();
        let mut queue = crate::model::Queue { tracks: vec![first.clone()], current: Some(0), ..Default::default() };
        let settings = crate::model::Settings::default();
        assert!(settings.autoplay, "autoplay is on unless the listener turned it off");
        let st = |q: &crate::model::Queue| crate::audio::State { queue: std::sync::Arc::new(q.clone()), ..Default::default() };
        let mut refill = Refill::default();
        let began = std::time::Instant::now();
        let mut got = None;
        while began.elapsed().as_secs() < 40 && got.is_none() {
            got = refill.step(&st(&queue), &store, &[], &settings, false);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let add = got.expect("autoplay brought nothing");
        println!("{} songs after {:?}: {}", add.len(), began.elapsed(), add.iter().map(|t| format!("{} - {}", t.artist, t.title)).collect::<Vec<_>>().join(" | "));
        assert!(add.len() >= 5);
        let keys: HashSet<String> = add.iter().map(song_key).collect();
        assert_eq!(keys.len(), add.len(), "no song twice");
        assert!(!keys.contains(&song_key(&first)), "not the song itself");
        let mut artists: HashMap<String, usize> = HashMap::new();
        for t in &add {
            *artists.entry(artist_key(&t.artist)).or_default() += 1;
        }
        assert!(artists.values().all(|n| *n <= ARTIST_BATCH), "{artists:?}");
        // The next batch, for the end of these: other songs again.
        queue.tracks.extend(add.clone());
        queue.current = Some(queue.tracks.len() - 1);
        let mut more = None;
        let began = std::time::Instant::now();
        while began.elapsed().as_secs() < 40 && more.is_none() {
            more = refill.step(&st(&queue), &store, &[], &settings, false);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let more = more.expect("the second batch brought nothing");
        println!("then {}: {}", more.len(), more.iter().map(|t| format!("{} - {}", t.artist, t.title)).collect::<Vec<_>>().join(" | "));
        assert!(more.iter().all(|t| !keys.contains(&song_key(t))), "nothing of the first batch again");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A list of three songs, then four batches of autoplay one after the other, each played
    /// to its end: printed, to read by ear, and nothing of another kind of version in it.
    /// `RILLUNE_TRY_SEEDS="Hozier Too Sweet|Dire Straits Walk of Life"`, and
    /// `RILLUNE_TRY_DRIFT=1` for autoplay as it was (seeded from its own picks).
    /// `cargo test -- --ignored live_four_batches --nocapture`.
    #[test]
    #[ignore = "reaches music.youtube.com"]
    fn live_four_batches_stay_near_the_list() {
        let ticket = Ticket::detached();
        let wanted = std::env::var("RILLUNE_TRY_SEEDS").unwrap_or_else(|_| "Hozier Too Sweet|Dire Straits Walk of Life|The Neighbourhood Sweater Weather".into());
        let drift = std::env::var("RILLUNE_TRY_DRIFT").is_ok();
        let list: Vec<Track> = wanted.split('|').filter_map(|q| ytm::search(q, source::Filter::Songs, &ticket).ok()?.tracks.into_iter().next()).collect();
        assert!(!list.is_empty());
        println!("chosen: {}", list.iter().map(|t| format!("{} - {}", t.artist, t.title)).collect::<Vec<_>>().join(" | "));
        let kinds = list.iter().fold(0, |k, t| k | version(t));
        let mut queue = list.clone();
        for batch in 1..=4 {
            let l = Listening {
                current: Some(queue.len() - 1),
                queue: queue.clone(),
                chosen: if drift { Vec::new() } else { list.clone() },
                mode: "Balanced".into(),
                now: now() + batch,
                ..Listening::default()
            };
            let picks = autoplay(&l, &[], true, &ticket);
            println!("batch {batch}: {}", picks.iter().map(|t| format!("{} - {}", t.artist, t.title)).collect::<Vec<_>>().join(" | "));
            assert!(picks.iter().all(|t| version(t) & !kinds == 0), "another kind of version");
            queue.extend(picks);
        }
    }

    /// A song played again from Home ("Jump back in"), after autoplay already answered for it
    /// once: the list is chosen anew, so autoplay asks again (it used to go quiet). The same
    /// list is not asked for twice before the engine has put the answer in, and an answer for
    /// a list chosen away from goes.
    #[test]
    fn a_list_chosen_again_is_followed_again_and_old_answers_go() {
        let dir = std::env::temp_dir().join(format!("rillune-refill-again-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("library.sqlite")).unwrap();
        let library: Vec<Track> = (0..40)
            .map(|n| Track { id: format!("local{n}"), title: format!("Song {n}"), artist: if n % 2 == 0 { "Nova".into() } else { "Rill".into() }, source: "Local".into(), ..Track::default() })
            .collect();
        store.ingest_all(&library).unwrap();
        let settings = crate::model::Settings { offline: true, ..Default::default() };
        let st = |q: &crate::model::Queue| crate::audio::State { queue: std::sync::Arc::new(q.clone()), ..Default::default() };
        let choose = |q: &mut crate::model::Queue, songs: Vec<Track>| {
            q.choose(songs, 0);
            q.current = Some(0);
        };
        let wait = |refill: &mut Refill, q: &crate::model::Queue, secs: u64| {
            let began = std::time::Instant::now();
            while began.elapsed().as_secs() < secs {
                if let Some(add) = refill.step(&st(q), &store, &[], &settings, false) {
                    return Some(add);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            None
        };
        let mut queue = crate::model::Queue::default();
        let mut refill = Refill::default();
        choose(&mut queue, vec![library[0].clone()]);
        assert!(wait(&mut refill, &queue, 10).is_some_and(|a| !a.is_empty()), "a song chosen alone is followed");
        // The answer is on its way to the engine, which has not added it yet: no second ask.
        assert!(wait(&mut refill, &queue, 1).is_none() && !refill.busy(), "the same list is asked for once");
        // The same song chosen alone again.
        choose(&mut queue, vec![library[0].clone()]);
        assert!(wait(&mut refill, &queue, 10).is_some_and(|a| !a.is_empty()), "the same song chosen again is followed again");
        // Asked for one list, then another chosen before the answer came: the old answer goes.
        choose(&mut queue, vec![library[2].clone()]);
        assert!(refill.step(&st(&queue), &store, &[], &settings, false).is_none());
        choose(&mut queue, library[4..14].to_vec());
        assert!(wait(&mut refill, &queue, 2).is_none(), "an answer for a list chosen away from is not added");
        std::fs::remove_dir_all(&dir).ok();
    }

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
        // The radio is on the known artists too, far down: they are where the music is.
        for i in 0..5 {
            candidates.push(Candidate { track: song(&format!("near{i}"), &format!("Known {i}")), origin: Origin::Radio, rank: 30 + i });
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

    /// Recent is a week, or the last hundred and fifty plays of the past month; a song from
    /// two months ago is what familiar means and may come back.
    #[test]
    fn recent_means_days_not_forever() {
        let mut l = listening(vec![song("q", "Queue")]);
        l.heard = vec![
            heard("yesterday", "A1", 1, 3, 0),
            heard("this-week", "A2", 4, 3, 0),
            heard("long-ago", "A3", 60, 3, 0),
        ];
        let c = radio(&[("yesterday", "A1"), ("this-week", "A2"), ("long-ago", "A3")]);
        let picks: Vec<String> = recommend(c, &l, 3, 1).into_iter().map(|t| t.id).collect();
        assert_eq!(picks, vec!["long-ago".to_string()]);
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
    fn mostly_new_songs_and_a_few_familiar() {
        let (l, c) = field();
        let mut familiar = 0;
        let mut total = 0;
        for seed in 0..40 {
            let picks = recommend(c.clone(), &l, 10, seed);
            total += picks.len();
            familiar += picks.iter().filter(|t| t.id.starts_with("old")).count();
            let mine = picks.iter().filter(|t| t.id.starts_with("old")).count();
            assert!((1..=3).contains(&mine), "{mine} familiar in ten (seed {seed})");
        }
        let share = familiar as f64 / total as f64;
        assert!((share - 0.2).abs() < 0.05, "familiar share {share:.2}");
        // Discovery leans new, Familiar leans known.
        let mut d = l.clone();
        d.mode = "Discovery".into();
        let known = |p: &[Track]| p.iter().filter(|t| t.id.starts_with("old")).count();
        assert!(known(&recommend(c.clone(), &d, 10, 1)) <= 2);
        let mut f = l.clone();
        f.mode = "Familiar".into();
        assert!(known(&recommend(c.clone(), &f, 10, 1)) >= 4);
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
    fn one_song_under_two_names_is_one_song() {
        let t = |title: &str, artist: &str| Track { title: title.into(), artist: artist.into(), ..Track::default() };
        let get = song_key(&t("Get Lucky", "Daft Punk"));
        for other in [
            t("Get Lucky (Radio Edit - feat. Pharrell Williams and Nile Rodgers)", "Daft Punk, Pharrell Williams, Nile Rodgers"),
            t("Get Lucky [Remastered]", "Daft Punk & Pharrell Williams"),
            t("Get Lucky - Live", "Daft Punk"),
            t("Get Lucky feat. Pharrell", "Daft Punk"),
        ] {
            assert_eq!(song_key(&other), get, "{other:?}");
        }
        assert_ne!(song_key(&t("Lose Yourself to Dance", "Daft Punk")), get);
        assert_eq!(bare_title("(Untitled)"), "(Untitled)", "a title of only brackets stays");
    }

    /// SoundCloud as the tests know it: `n` songs of its own, each by somebody else.
    fn on_soundcloud(from: u64, n: u64, artist: Option<&str>) -> String {
        let songs: Vec<serde_json::Value> = (from..from + n)
            .map(|i| {
                serde_json::json!({"id": i, "title": format!("Piece {i}"), "permalink_url": format!("https://soundcloud.com/a{i}/piece"), "policy": "ALLOW",
                    "full_duration": 200_000, "user": {"username": artist.map_or(format!("Uploader {i}"), str::to_owned)},
                    "media": {"transcodings": [{"url": "https://api-v2.soundcloud.com/media/1", "preset": "aac_160k", "snipped": false,
                        "format": {"protocol": "hls", "mime_type": "audio/mp4"}}]}})
            })
            .collect();
        serde_json::json!({"collection": songs}).to_string()
    }
    fn from_soundcloud() -> Listening {
        let mut seed = song("soundcloud:7", "June Harbor");
        seed.source = source::soundcloud::SOURCE.into();
        seed.source_id = "7".into();
        listening(vec![seed])
    }

    /// A SoundCloud song is followed by what SoundCloud says goes with it. YouTube Music is
    /// not asked, so that it refusing or not knowing the song cannot stop the music.
    #[test]
    fn a_soundcloud_song_is_followed_by_soundcloud_songs() {
        use source::ytm::stand_in;
        let service = stand_in::start(|path, _| match path {
            p if p.starts_with("/soundcloud/tracks/7/related") => (200, on_soundcloud(100, 20, None), std::time::Duration::ZERO),
            p if p.starts_with("/soundcloud/search/tracks") => (200, on_soundcloud(200, 10, Some("June Harbor")), std::time::Duration::ZERO),
            _ => (403, stand_in::SORRY.into(), std::time::Duration::ZERO),
        });
        for mode in ["Balanced", "Discovery", "Familiar"] {
            let l = Listening { mode: mode.into(), ..from_soundcloud() };
            let picks = autoplay(&l, &[], true, &Ticket::detached());
            assert!(picks.len() >= 5, "{mode}: {} songs follow", picks.len());
            assert!(picks.iter().all(|t| t.source == source::soundcloud::SOURCE && t.id != "soundcloud:7"), "{mode}");
        }
        let asked = service.asked.lock().unwrap();
        assert!(asked.iter().all(|(_, what)| what.starts_with("/soundcloud/")), "{asked:?}");
    }

    /// A song SoundCloud knows nothing to go with still leads on, to its artist's other songs.
    #[test]
    fn a_soundcloud_song_with_nothing_related_leads_to_its_artist() {
        use source::ytm::stand_in;
        let _service = stand_in::start(|path, _| match path {
            p if p.starts_with("/soundcloud/tracks/7/related") => (404, "{}".into(), std::time::Duration::ZERO),
            p if p.starts_with("/soundcloud/search/tracks") => (200, on_soundcloud(200, 10, Some("June Harbor")), std::time::Duration::ZERO),
            _ => (403, stand_in::SORRY.into(), std::time::Duration::ZERO),
        });
        let picks = autoplay(&from_soundcloud(), &[], true, &Ticket::detached());
        assert!(!picks.is_empty() && picks.iter().all(|t| t.artist == "June Harbor"), "{picks:?}");
    }

    fn radio_of(names: &str, n: usize) -> String {
        let songs: Vec<serde_json::Value> = (0..n)
            .map(|i| {
                serde_json::json!({"playlistPanelVideoRenderer": {"videoId": format!("radio{i:06}"), "title": {"runs": [{"text": format!("Radio {i}")}]},
                    "longBylineText": {"runs": [{"text": format!("{names} {i}")}]}, "lengthText": {"runs": [{"text": "3:20"}]}}})
            })
            .collect();
        serde_json::json!({"contents": songs}).to_string()
    }
    /// A library full of songs that were brought in from elsewhere, heard long ago.
    fn brought_in() -> Listening {
        let mut seed = song("spotify:abc", "June Harbor");
        (seed.source, seed.location) = ("YouTube Music".into(), "https://music.youtube.com/watch?v=abcdefghijk".into());
        let mut l = listening(vec![seed]);
        l.heard = (0..30).map(|i| heard(&format!("spotify:old{i}"), &format!("Somebody {i}"), 60, 3, 0)).collect();
        l
    }

    /// An imported song that has played is known by the recording it was matched to: what follows
    /// it is that recording's radio, also while the search is refused, and not songs from
    /// anywhere in the library that come back into the queue.
    #[test]
    fn an_imported_song_is_followed_by_what_suits_it() {
        use source::ytm::stand_in;
        let _service = stand_in::start(|path, _| if path.contains("/next") { (200, radio_of("Near", 20), std::time::Duration::ZERO) } else { (403, stand_in::SORRY.into(), std::time::Duration::ZERO) });
        let picks = autoplay(&brought_in(), &[], true, &Ticket::detached());
        assert!(picks.iter().filter(|t| t.id.starts_with("ytmusic:radio")).count() >= 5, "{:?}", picks.iter().map(|t| &t.id).collect::<Vec<_>>());
    }

    /// When no radio answers at all, the artist's own songs go on, before anything else that
    /// happens to be in the library.
    #[test]
    fn without_a_radio_the_artist_goes_on_first() {
        use source::ytm::stand_in;
        let _service = stand_in::start(|path, _| match path {
            p if p.starts_with("/soundcloud/search/tracks") => (200, on_soundcloud(200, 10, Some("June Harbor")), std::time::Duration::ZERO),
            _ => (403, stand_in::SORRY.into(), std::time::Duration::ZERO),
        });
        let mut l = brought_in();
        l.queue[0].location = "ytsearch1:June Harbor Song".into();
        l.queue[0].source = crate::imports::label("Spotify");
        l.chosen = l.queue.clone();
        let picks = autoplay(&l, &[], true, &Ticket::detached());
        assert!(!picks.is_empty() && picks.iter().all(|t| t.artist == "June Harbor"), "{:?}", picks.iter().map(|t| &t.artist).collect::<Vec<_>>());
        // And with nothing of the artist's anywhere the music still does not stop.
        drop(_service);
        let _service = stand_in::start(|_, _| (403, stand_in::SORRY.into(), std::time::Duration::ZERO));
        assert!(!autoplay(&l, &[], true, &Ticket::detached()).is_empty());
    }

    /// Everything there is was heard lately: the rule gives way rather than the music stopping.
    #[test]
    fn the_music_never_stops_for_the_rule_against_repeats() {
        let mut l = listening(vec![song("q", "Queue")]);
        l.heard = (0..6).map(|i| heard(&format!("h{i}"), &format!("A{i}"), 1, 2, 0)).collect();
        let c: Vec<Candidate> = (0..6).map(|i| Candidate { track: song(&format!("h{i}"), &format!("A{i}")), origin: Origin::Radio, rank: i }).collect();
        assert!(recommend(c.clone(), &l, BATCH, 1).is_empty(), "kept strictly, there is nothing");
        assert!(pick_loosening(&c, &l).len() >= 3, "loosened, the music goes on");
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
        // The one playing, and two others of the ten before it, not always the same two.
        let seeds: Vec<String> = l.seeds().into_iter().map(|t| t.id).collect();
        assert_eq!((seeds.len(), seeds[0].as_str()), (3, "s4"));
        assert!(seeds[1..].iter().all(|s| ["s0", "s1", "s2", "s3"].contains(&s.as_str())) && seeds[1] != seeds[2]);
    }

    /// After a few batches the queue holds autoplay's songs only: the radio is still seeded
    /// from the songs the listener chose, beside the one playing, so it does not wander off
    /// one pick at a time.
    #[test]
    fn autoplay_keeps_to_the_songs_the_listener_chose() {
        let picks: Vec<Track> = (0..8).map(|i| song(&format!("auto{i}"), &format!("Pick {i}"))).collect();
        let mut l = listening(picks);
        l.chosen = vec![song("own1", "Own"), song("own2", "Own Too")];
        let seeds: Vec<String> = l.seeds().into_iter().map(|t| t.id).collect();
        assert_eq!(seeds[0], "auto7", "the song playing seeds first");
        assert_eq!(seeds[1..].iter().filter(|s| s.starts_with("own")).count(), 2, "{seeds:?}");
        // Without any, as before: the songs before the one playing.
        l.chosen.clear();
        assert!(l.seeds()[1..].iter().all(|t| t.id.starts_with("auto")));
        // What the listener chose is what came before autoplay's first, less Smart Shuffle's.
        let q = crate::model::Queue {
            tracks: vec![song("a", "A"), song("s", "S"), song("b", "B"), song("auto", "X")],
            current: Some(2),
            continued: Some("auto".into()),
            suggested: vec!["s".into()],
            ..Default::default()
        };
        assert_eq!(chosen_part(&q).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        let trimmed = crate::model::Queue { tracks: vec![song("auto", "X"), song("auto2", "Y")], continued: Some("gone".into()), ..Default::default() };
        assert!(chosen_part(&trimmed).is_empty(), "autoplay's songs are not the listener's");
    }

    /// One slowed song does not make the night slowed, sped up and nightcore uploads; songs of
    /// that kind come only after songs of that kind.
    #[test]
    fn slowed_and_sped_up_versions_follow_only_their_kind() {
        let named = |id: &str, title: &str, artist: &str| Track { id: id.into(), title: title.into(), artist: artist.into(), ..Track::default() };
        assert_eq!(version(&named("1", "#voyuitwaaien (SUPER slowed + reverb)", "latex fruit")), SLOWED);
        assert_eq!(version(&named("2", "lilacs (sped up)", "azrxel")), SPED_UP);
        assert_eq!(version(&named("3", "all the things she said (nightcore)", "velours")), SPED_UP);
        assert_eq!(version(&named("4", "Song", "Slowed Reverb Gang")), SLOWED);
        assert_eq!(version(&named("5", "Rain 1 Hour Loop", "x")), HOURS);
        assert_eq!(version(&named("6", "Dark Trap Type Beat", "x")), TYPE_BEAT);
        assert_eq!(version(&named("7", "Yesterday (AI Cover)", "x")), AI);
        assert_eq!(version(&named("8", "Yesterday (Acoustic Cover)", "x")), COVER);
        assert_eq!(version(&named("9", "Hello (8D Audio)", "x")), EIGHT_D);
        assert_eq!(version(&named("10", "sombr - homewrecker | Lyrics", "Charlie Puth")), LYRIC_VIDEO);
        for plain in ["Speed of Sound", "Discovery", "Sped", "Hour of Need", "Undercover Martyn", "Slow Hands", "Reverberation"] {
            assert_eq!(version(&named("p", plain, "Somebody")), 0, "{plain}");
        }
        let offered = vec![
            Candidate { track: named("slow", "Night (slowed + reverb)", "Anon"), origin: Origin::Radio, rank: 0 },
            Candidate { track: named("fast", "Night (sped up)", "Anon 2"), origin: Origin::Radio, rank: 1 },
            Candidate { track: named("ai", "Night (AI Cover)", "Anon 3"), origin: Origin::Radio, rank: 2 },
            Candidate { track: named("real", "Night", "Real One"), origin: Origin::Radio, rank: 3 },
            Candidate { track: named("real2", "Day", "Real Two"), origin: Origin::Radio, rank: 4 },
        ];
        let ids = |picks: Vec<Track>| picks.into_iter().map(|t| t.id).collect::<Vec<_>>();
        let plain = listening(vec![named("seed", "Too Sweet", "Hozier")]);
        assert_eq!(ids(recommend(offered.clone(), &plain, 10, 1)).iter().filter(|i| ["real", "real2"].contains(&i.as_str())).count(), 2);
        assert!(ids(recommend(offered.clone(), &plain, 10, 1)).iter().all(|i| i.starts_with("real")));
        let slowed = listening(vec![named("seed", "Moon (slowed + reverb)", "latex fruit")]);
        let got = ids(recommend(offered, &slowed, 10, 1));
        assert!(got.contains(&"slow".to_owned()) && !got.contains(&"fast".to_owned()) && !got.contains(&"ai".to_owned()), "{got:?}");
    }

    /// A favourite from another genre does not break in: the familiar songs autoplay offers
    /// are by artists the radios are on, while the radios answered at all.
    #[test]
    fn a_favourite_from_elsewhere_waits_for_its_own_music() {
        let mut l = listening(vec![song("seed", "Hozier")]);
        l.mode = "Familiar".into();
        l.liked = vec![song("rock", "Dire Straits"), song("near", "Vance Joy")];
        l.heard = vec![heard("rock", "Dire Straits", 40, 30, 0), heard("near", "Vance Joy", 40, 3, 0)];
        let mut c = radio(&[("r1", "Teddy Swims"), ("r2", "Vance Joy"), ("r3", "OneRepublic"), ("r4", "Harry Styles"), ("r5", "Adele"), ("r6", "Djo"), ("r7", "Bastille"), ("r8", "AURORA"), ("r9", "Kaleo")]);
        c.extend(gather_known(&l));
        let picks: Vec<String> = recommend(c.clone(), &l, 10, 1).into_iter().map(|t| t.id).collect();
        assert!(picks.contains(&"near".to_owned()), "a known song by an artist the radio is on: {picks:?}");
        assert!(!picks.contains(&"rock".to_owned()), "the much played one from elsewhere waits: {picks:?}");
        // With no radio at all, the favourites are what there is.
        let known_only = gather_known(&l);
        let picks: Vec<String> = recommend(known_only, &l, 10, 1).into_iter().map(|t| t.id).collect();
        assert!(picks.contains(&"rock".to_owned()), "{picks:?}");
    }

    /// A library song is matched on YouTube Music only if the match is that song: another one
    /// would seed a radio of another genre.
    #[test]
    fn a_library_song_seeds_the_radio_only_through_its_own_match() {
        let seed = Track { title: "Northern Light".into(), artist: "Kai Fen".into(), duration: 200., ..Track::default() };
        let found = |title: &str, artist: &str, id: &str| Track { title: title.into(), artist: artist.into(), source_id: id.into(), duration: 201., ..Track::default() };
        assert_eq!(best_match(&seed, vec![found("Other Song", "Somebody", "x"), found("Northern Light", "Kai Fen", "right")]).as_deref(), Some("right"));
        assert_eq!(best_match(&seed, vec![found("Lights", "Somebody Else", "x"), found("Northern Sky", "Band", "y")]), None);
        assert_eq!(artists_of("Bladee, Thaiboy Digital & Ecco2k"), ["bladee", "thaiboy digital", "ecco2k"]);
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
