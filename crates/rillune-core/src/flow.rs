//! Sets that go somewhere and end on time: one that winds down, one that warms up, and one
//! to train to. They are put together from songs the listener has, by how the songs sound
//! where that is known (tempo, key, energy), else by the hours at which the listener plays
//! them, else only so that the time is right and no artist comes twice in a row. `Flow::by`
//! says which it was, so that nothing is promised that was not done.

use crate::{model::Track, recap::Zone, recommend::song_key, source::norm};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

/// The key of a song: 0 is C, 1 is C sharp, up to 11, B.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}
impl Key {
    /// Its place on the circle of fifths; a minor key stands with its major.
    fn place(self) -> i32 {
        let major = if self.minor { self.tonic + 3 } else { self.tonic };
        i32::from(major) * 7 % 12
    }
    /// Steps apart on the circle, up to six. Up to one goes well together.
    pub fn away(self, other: Self) -> i32 {
        let d = (self.place() - other.place()).rem_euclid(12);
        d.min(12 - d)
    }
}
/// How a song sounds, as far as anybody has listened to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// Beats in a minute.
    pub tempo: Option<f32>,
    pub key: Option<Key>,
    /// From 0, still, to 1, loud and busy.
    pub energy: Option<f32>,
}
/// Whoever knows how songs sound.
pub trait Sounds {
    fn of(&self, track: &Track) -> Sound;
}
/// Nobody does.
impl Sounds for () {
    fn of(&self, _: &Track) -> Sound {
        Sound::default()
    }
}
impl Sounds for HashMap<String, Sound> {
    fn of(&self, track: &Track) -> Sound {
        self.get(&track.id).copied().unwrap_or_default()
    }
}

/// How much of a song's plays were late, between nine in the evening and four, from 0 to 1;
/// for songs that were begun at least three times in the last two years.
pub fn late(data: &Path, zone: &Zone, now: i64) -> HashMap<String, f32> {
    let mut seen: HashMap<String, (u32, u32)> = HashMap::new();
    for (id, at) in crate::stats::plays_since(&crate::stats::log_path(data), now - 730 * 86_400) {
        let hour = zone.local(at).rem_euclid(86_400) / 3600;
        let n = seen.entry(id).or_default();
        *n = (n.0 + u32::from(!(4..21).contains(&hour)), n.1 + 1);
    }
    seen.into_iter().filter(|(_, n)| n.1 >= 3).map(|(id, n)| (id, n.0 as f32 / n.1 as f32)).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    #[default]
    WindDown,
    WarmUp,
    Workout,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub way: Way,
    pub minutes: u32,
    /// Beats in a minute, to train to.
    pub tempo: f32,
    /// Seconds for which one song sounds over the next, as the crossfade is set.
    pub overlap: f64,
    /// Play each song a little faster or slower, up to a sixteenth, so that the beat is
    /// the one that was asked for.
    pub exact: bool,
    /// Another number makes another set out of the same songs.
    pub seed: u64,
}
impl Default for Wish {
    fn default() -> Self {
        Self { way: Way::WindDown, minutes: 45, tempo: 150., overlap: 0., exact: false, seed: 0 }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Step {
    pub track: Track,
    /// Seconds after the beginning of the set.
    pub starts: f64,
    pub speed: f32,
    /// How lively it is among the songs there were, 0 to 1; for a small curve.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<f32>,
    /// The beat to move to, which may be half or twice what the song is counted in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f32>,
}
/// What a set was ordered by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Sound,
    Hours,
    #[default]
    Time,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Flow {
    pub steps: Vec<Step>,
    pub seconds: f64,
    pub by: By,
    /// What to say under it.
    pub note: String,
}

struct Candidate<'a> {
    track: &'a Track,
    sound: Sound,
    artist: String,
    /// Among all of them from the calmest, 0, to the liveliest, 1.
    level: Option<f32>,
    seconds: f64,
    luck: f32,
}

/// The tempo a song has when it is counted near `want`: as it is, twice or half as fast.
fn near(tempo: f32, want: f32) -> f32 {
    [tempo, tempo * 2., tempo / 2.].into_iter().min_by(|a, b| (a / want).ln().abs().total_cmp(&(b / want).ln().abs())).unwrap_or(tempo)
}
/// The beat a workout asks for at a part of its time: up from a walk, steady, and down.
fn beat(want: f32, minutes: u32, x: f32) -> f32 {
    let up = (5. / minutes as f32).min(0.15);
    let down = (4. / minutes as f32).min(0.1);
    if x < up { want * (0.85 + 0.15 * x / up) } else if x > 1. - down { want * (1. - 0.15 * (x - 1. + down) / down) } else { want }
}

/// Puts a set together. The pool is what the listener chose it from: the library, their
/// likes or a playlist.
pub fn make(pool: &[Track], wish: &Wish, sounds: &dyn Sounds, late: &HashMap<String, f32>) -> Flow {
    let minutes = wish.minutes.clamp(5, 300);
    let want = f64::from(minutes) * 60.;
    let overlap = wish.overlap.clamp(0., 12.);
    let tempo = if wish.tempo.is_finite() { wish.tempo.clamp(60., 200.) } else { 150. };
    let mut rng = fastrand::Rng::with_seed(wish.seed ^ 0x5eed);
    let mut seen = HashSet::new();
    let mut all: Vec<Candidate> = pool
        .iter()
        // A service's previews end after half a minute, whatever the length says.
        .filter(|t| !t.blocked && !t.id.is_empty() && (60. ..=1200.).contains(&t.duration) && t.duration <= want && !crate::source::tidal::is_tidal(t))
        .filter(|t| seen.insert(song_key(t)))
        .map(|track| {
            let mut sound = sounds.of(track);
            sound.tempo = sound.tempo.filter(|t| (30. ..=300.).contains(t));
            sound.energy = sound.energy.filter(|e| e.is_finite()).map(|e| e.clamp(0., 1.));
            Candidate { track, sound, artist: norm(&track.artist), level: None, seconds: track.duration, luck: rng.f32() }
        })
        .collect();
    let train = wish.way == Way::Workout;
    // Half as many again as are needed have to be known, or there is nothing to choose from.
    let enough = |all: &[Candidate], f: &dyn Fn(&Candidate) -> bool| all.iter().filter(|c| f(c)).map(|c| c.seconds).sum::<f64>() >= want * 1.5;
    let fits = |c: &Candidate| c.sound.tempo.is_some_and(|t| (near(t, tempo) / tempo - 1.).abs() <= 0.08);
    let lively = |s: &Sound| {
        let t = s.tempo.map(|t| ((near(t, 110.) - 78.) / 78.).clamp(0., 1.));
        match (s.energy, t) {
            (Some(e), Some(t)) => Some(e * 0.75 + t * 0.25),
            (e, t) => e.or(t),
        }
    };
    let (by, note) = if train && enough(&all, &fits) {
        all.retain(|c| c.sound.tempo.is_some_and(|t| (near(t, tempo) / tempo - 1.).abs() <= 0.2));
        (By::Sound, format!("Songs around {tempo:.0} beats a minute, slower at the beginning and the end."))
    } else if enough(&all, &|c| lively(&c.sound).is_some()) {
        all.retain(|c| lively(&c.sound).is_some());
        all.iter_mut().for_each(|c| c.level = lively(&c.sound));
        (By::Sound, match wish.way {
            Way::WindDown => "From livelier songs to calm ones.".into(),
            Way::WarmUp => "From calm songs to lively ones.".into(),
            Way::Workout => format!("There are too few songs around {tempo:.0} beats a minute, so these are your livelier ones."),
        })
    } else if !train && enough(&all, &|c| late.contains_key(&c.track.id)) {
        all.retain(|c| late.contains_key(&c.track.id));
        all.iter_mut().for_each(|c| c.level = late.get(&c.track.id).map(|l| 1. - l));
        (By::Hours, if wish.way == Way::WindDown { "The songs you play late at night come last. How they sound is not known yet.".into() } else { "It begins with songs you play late at night and goes on to those of the day. How they sound is not known yet.".into() })
    } else {
        (By::Time, "It ends on time. How the songs sound is not known yet, so they are in no special order.".into())
    };
    rank(&mut all);
    // Where on the way from calm to lively the set should be after a part of its time.
    let curve = |x: f32| match wish.way {
        Way::WindDown => 0.7 - 0.65 * x,
        Way::WarmUp => 0.1 + 0.75 * x,
        Way::Workout => if x < 0.12 { 0.6 + 2.5 * x } else if x > 0.92 { 0.6 } else { 0.9 },
    };
    let steady = train && by == By::Sound && all.iter().all(|c| c.level.is_none());
    let speed = |c: &Candidate, x: f32| match c.sound.tempo {
        Some(t) if steady && wish.exact => { let b = beat(tempo, minutes, x); (b / near(t, b)).clamp(15. / 16., 17. / 16.) }
        _ => 1.,
    };
    let cost = |c: &Candidate, last: &[usize], all: &[Candidate], x: f32| {
        let mut n = c.luck * 0.12;
        if steady && let Some(t) = c.sound.tempo {
            let b = beat(tempo, minutes, x);
            n += (near(t, b) / b - 1.).abs() * 12.;
        }
        if let Some(l) = c.level {
            n += (l - curve(x)).abs() * 3.;
        }
        for (back, i) in last.iter().rev().take(3).enumerate() {
            if !c.artist.is_empty() && all[*i].artist == c.artist {
                n += [4., 0.8, 0.4][back];
            }
        }
        if let Some(l) = last.last().map(|i| &all[*i].sound) {
            if let (Some(a), Some(b)) = (l.key, c.sound.key) {
                n += (a.away(b) - 1).max(0) as f32 * 0.06;
            }
            if let (Some(a), Some(b)) = (l.tempo, c.sound.tempo) {
                n += ((near(b, a) / a - 1.).abs() * 1.5).min(0.4);
            }
        }
        n
    };

    let usual = all.iter().map(|c| c.seconds).sum::<f64>() / all.len().max(1) as f64;
    let mut picked: Vec<usize> = Vec::new();
    let mut free = vec![true; all.len()];
    let mut at = 0f64;
    let part = |at: f64| (at / want).clamp(0., 1.) as f32;
    // Song by song until only the end is left to be made to fit.
    while want - at > usual * 2.6 {
        let best = (0..all.len()).filter(|i| free[*i] && all[*i].seconds + usual * 1.2 < want - at).map(|i| (i, cost(&all[i], &picked, &all, part(at + all[i].seconds / 2.)))).min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = best else { break };
        free[i] = false;
        at += all[i].seconds / f64::from(speed(&all[i], part(at))) - if picked.is_empty() { 0. } else { overlap };
        picked.push(i);
    }
    // The one, two or three songs that end closest to the time, among those that suit it.
    let left = want - at + if picked.is_empty() { 0. } else { overlap };
    let mut last: Vec<(usize, f32, f64)> = (0..all.len()).filter(|i| free[*i]).map(|i| { let x = part(at + left / 2.); (i, cost(&all[i], &picked, &all, x), all[i].seconds / f64::from(speed(&all[i], x))) }).collect();
    last.sort_by(|a, b| a.1.total_cmp(&b.1));
    last.truncate(140);
    // Too late is worse than too early, and ten seconds are nothing.
    let miss = |seconds: f64| { let d = seconds - left; (if d > 0. { d * 1.5 } else { -d } - 10.).max(0.) as f32 * 0.05 };
    let mut best: Option<(f32, Vec<usize>)> = None;
    let mut offer = |score: f32, set: &[usize]| {
        if best.as_ref().is_none_or(|b| score < b.0) {
            best = Some((score, set.to_vec()));
        }
    };
    let twice = |a: usize, b: usize| if !all[a].artist.is_empty() && all[a].artist == all[b].artist { 2. } else { 0. };
    for (n, a) in last.iter().enumerate() {
        offer(miss(a.2) + a.1, &[a.0]);
        for (m, b) in last.iter().enumerate().skip(n + 1) {
            let two = a.2 + b.2 - overlap;
            let score = (a.1 + b.1) / 2. + twice(a.0, b.0);
            offer(miss(two) + score, &[a.0, b.0]);
            if two < left && n < 60 && m < 60 {
                for c in last.iter().take(60).skip(m + 1) {
                    offer(miss(two + c.2 - overlap) + (a.1 + b.1 + c.1) / 3. + twice(a.0, b.0) + twice(b.0, c.0) + twice(a.0, c.0), &[a.0, b.0, c.0]);
                }
            }
        }
    }
    if let Some((_, mut end)) = best {
        let sign = if wish.way == Way::WarmUp { 1. } else { -1. };
        let of = |i: usize| all[i].level.or(all[i].sound.tempo.filter(|_| steady).map(|t| near(t, tempo) / tempo)).unwrap_or(0.) * sign;
        end.sort_by(|a, b| of(*a).total_cmp(&of(*b)));
        // Not the artist who was just heard, if the end can begin with another.
        if let Some(l) = picked.last() && end.len() > 1 && all[end[0]].artist == all[*l].artist {
            end.swap(0, 1);
        }
        picked.extend(end);
    }

    let mut out = Flow { by, note, ..Flow::default() };
    for (n, i) in picked.iter().enumerate() {
        let c = &all[*i];
        let starts = if n == 0 { 0. } else { out.seconds - overlap };
        let speed = speed(c, part(starts));
        let count = c.sound.tempo.map(|t| if steady { near(t, beat(tempo, minutes, part(starts))) } else { t } * speed);
        out.steps.push(Step { track: c.track.clone(), starts, speed, level: c.level, tempo: count });
        out.seconds = starts + c.seconds / f64::from(speed);
    }
    if out.steps.is_empty() {
        out.note = "There are no songs here that a set can be made of.".into();
    } else if out.seconds < want - 60. {
        out.note = format!("There are only {} of music here that fit.", crate::recap::counted((out.seconds / 60.).round() as u64, "minute"));
    }
    out
}

/// From what is measured to places among the others, so that a quiet library has its lively
/// songs too. Songs alike share a place.
fn rank(all: &mut [Candidate]) {
    let mut values: Vec<f32> = all.iter().filter_map(|c| c.level).collect();
    if values.is_empty() {
        return;
    }
    values.sort_by(f32::total_cmp);
    let n = values.len();
    for c in all {
        if let Some(l) = c.level {
            let (a, b) = (values.partition_point(|v| *v < l), values.partition_point(|v| *v <= l));
            c.level = Some(if n == 1 { 0.5 } else { ((a + b - 1) as f32 / 2. / (n - 1) as f32).clamp(0., 1.) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(n: usize) -> Vec<Track> {
        (0..n).map(|i| Track { id: format!("s{i}"), title: format!("Song {i}"), artist: format!("Artist {}", i % 23), source: "Local".into(), duration: 140. + (i * 53 % 211) as f64, ..Track::default() }).collect()
    }
    fn sounds(n: usize) -> HashMap<String, Sound> {
        (0..n).map(|i| (format!("s{i}"), Sound { tempo: Some(70. + (i * 29 % 110) as f32), key: Some(Key { tonic: (i % 12) as u8, minor: i % 2 == 0 }), energy: Some((i * 37 % 100) as f32 / 100.) })).collect()
    }
    fn wish(way: Way, minutes: u32) -> Wish {
        Wish { way, minutes, ..Wish::default() }
    }
    fn mean(steps: &[Step]) -> f32 {
        steps.iter().filter_map(|s| s.level).sum::<f32>() / steps.len() as f32
    }

    #[test]
    fn every_set_ends_on_time_and_has_no_artist_twice_in_a_row() {
        let songs = pool(400);
        let known = sounds(400);
        for way in [Way::WindDown, Way::WarmUp, Way::Workout] {
            for minutes in [10, 20, 45, 60, 90, 180] {
                for (what, by) in [(&known as &dyn Sounds, By::Sound), (&() as &dyn Sounds, By::Time)] {
                    for overlap in [0., 8.] {
                        let f = make(&songs, &Wish { overlap, seed: u64::from(minutes), ..wish(way, minutes) }, what, &HashMap::new());
                        let late = f.seconds - f64::from(minutes) * 60.;
                        assert!((-20. ..=10.).contains(&late), "{way:?} {minutes} {by:?}: {late:.0} s");
                        assert_eq!(f.by, by);
                        assert!(f.steps.windows(2).all(|w| w[0].track.artist != w[1].track.artist), "{way:?} {minutes}");
                        assert_eq!(f.steps.iter().map(|s| &s.track.id).collect::<HashSet<_>>().len(), f.steps.len());
                        let last = f.steps.last().unwrap();
                        assert!((last.starts + last.track.duration - f.seconds).abs() < 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn it_goes_down_or_up() {
        let (songs, known) = (pool(400), sounds(400));
        for seed in 0..10 {
            let down = make(&songs, &Wish { seed, ..wish(Way::WindDown, 60) }, &known, &HashMap::new()).steps;
            let up = make(&songs, &Wish { seed, ..wish(Way::WarmUp, 60) }, &known, &HashMap::new()).steps;
            let third = down.len() / 3;
            assert!(mean(&down[..third]) > mean(&down[down.len() - third..]) + 0.25);
            let third = up.len() / 3;
            assert!(mean(&up[..third]) + 0.25 < mean(&up[up.len() - third..]));
        }
        let two = |seed| make(&songs, &Wish { seed, ..wish(Way::WindDown, 60) }, &known, &HashMap::new());
        assert!(two(1) == two(1) && two(1) != two(2));
    }

    #[test]
    fn without_sound_the_hours_speak_and_it_is_said() {
        let songs = pool(200);
        let late: HashMap<String, f32> = (0..200).map(|i| (format!("s{i}"), (i % 10) as f32 / 9.)).collect();
        let f = make(&songs, &wish(Way::WindDown, 60), &(), &late);
        let share = |s: &Step| late[&s.track.id];
        let n = f.steps.len();
        let sum = |s: &[Step]| s.iter().map(share).sum::<f32>() / s.len() as f32;
        assert!(f.by == By::Hours && f.note.contains("not known yet") && sum(&f.steps[..n / 3]) + 0.25 < sum(&f.steps[n - n / 3..]));
        // Nothing is said about a beat nobody has counted.
        let f = make(&songs, &wish(Way::Workout, 40), &(), &late);
        assert!(f.by == By::Time && f.note.contains("not known yet") && f.steps.iter().all(|s| s.tempo.is_none()));
    }

    #[test]
    fn a_workout_keeps_the_beat_also_in_half_or_twice_the_time() {
        let songs = pool(600);
        let known: HashMap<String, Sound> = (0..600).map(|i| (format!("s{i}"), Sound { tempo: Some(60. + (i * 7 % 130) as f32), ..Sound::default() })).collect();
        let f = make(&songs, &Wish { tempo: 160., ..wish(Way::Workout, 60) }, &known, &HashMap::new());
        assert_eq!(f.by, By::Sound);
        let steady: Vec<f32> = f.steps.iter().filter(|s| (600. ..3000.).contains(&s.starts)).filter_map(|s| s.tempo).collect();
        assert!(steady.len() >= 8 && steady.iter().all(|t| (t / 160. - 1.).abs() < 0.05), "{steady:?}");
        assert!(f.steps[0].tempo.unwrap() < 150., "{:?}", f.steps[0].tempo);
        let exact = make(&songs, &Wish { tempo: 160., exact: true, ..wish(Way::Workout, 60) }, &known, &HashMap::new());
        let beats: Vec<f32> = exact.steps.iter().filter(|s| (600. ..3000.).contains(&s.starts)).filter_map(|s| s.tempo).collect();
        assert!(beats.iter().all(|t| (t - 160.).abs() < 0.5), "{beats:?}");
        assert!(exact.steps.iter().all(|s| (0.93..=1.07).contains(&s.speed)) && (exact.seconds - 3600.).abs() < 30., "{}", exact.seconds);
        // Too few of that beat, and energy is known: lively songs, and that is said.
        let slow: HashMap<String, Sound> = (0..600).map(|i| (format!("s{i}"), Sound { tempo: Some(100.), energy: Some(i as f32 / 600.), ..Sound::default() })).collect();
        let f = make(&songs, &Wish { tempo: 160., ..wish(Way::Workout, 40) }, &slow, &HashMap::new());
        assert!(f.note.starts_with("There are too few songs around 160") && mean(&f.steps) > 0.7);
    }

    #[test]
    fn a_small_or_odd_pool_is_no_trouble() {
        let none = HashMap::new();
        assert!(make(&[], &wish(Way::WindDown, 45), &(), &none).note.starts_with("There are no songs"));
        let few = make(&pool(4), &wish(Way::WarmUp, 90), &(), &none);
        assert!(few.steps.len() == 4 && few.note.starts_with("There are only "), "{few:?}");
        let mut odd = pool(3);
        odd[0].duration = 0.;
        odd[1].blocked = true;
        odd[2].source = "TIDAL".into();
        assert!(make(&odd, &wish(Way::WindDown, 45), &(), &none).steps.is_empty());
        let mut one = pool(60);
        one.iter_mut().for_each(|t| t.artist = "One".into());
        let f = make(&one, &Wish { tempo: f32::NAN, overlap: f64::MAX, ..wish(Way::Workout, 0) }, &(), &none);
        assert!(!f.steps.is_empty() && f.seconds <= 310., "one artist only: {}", f.seconds);
        let bad: HashMap<String, Sound> = (0..60).map(|i| (format!("s{i}"), Sound { tempo: Some(0.), energy: Some(f32::NAN), ..Sound::default() })).collect();
        assert_eq!(make(&pool(60), &wish(Way::WindDown, 30), &bad, &none).by, By::Time);
    }

    #[test]
    fn keys_beside_each_other_are_near() {
        let k = |tonic, minor| Key { tonic, minor };
        assert_eq!((k(0, false).away(k(9, true)), k(0, false).away(k(7, false)), k(0, false).away(k(6, false)), k(0, false).away(k(5, false)), k(11, true).away(k(2, false))), (0, 1, 6, 1, 0));
    }

    #[test]
    fn late_songs_are_those_played_late_here() {
        let dir = std::env::temp_dir().join(format!("rillune-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = crate::stats::log_path(&dir);
        for d in 1..=4 {
            crate::stats::log_play(&log, "night", d * 86_400 + 20 * 3600);
            crate::stats::log_play(&log, "noon", d * 86_400 + 12 * 3600);
        }
        crate::stats::log_play(&log, "once", 86_400 + 22 * 3600);
        let found = late(&dir, &Zone::fixed(2 * 3600), 10 * 86_400);
        assert_eq!((found.get("night"), found.get("noon"), found.get("once")), (Some(&1.), Some(&0.), None));
        assert!(late(&dir.join("none"), &Zone::fixed(0), 0).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
