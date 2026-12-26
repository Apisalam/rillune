//! A month or a year in music, told back to the one who listened: a row of cards that are
//! ready to draw, and a playlist of the time. It is made on this device out of the
//! library and the play log, and goes nowhere.
//!
//! Nothing is said that the log does not know. A play is written down as a song begins, so
//! one counts here only if it was then heard for half a minute, or for half of a shorter
//! song. For plays from before listening was timed, or brought in from elsewhere, the time
//! until the next play says as much. The history's bare totals from before the log have no
//! dates, so they only ever tell that a song was known already.

use crate::{
    mixes::{day_of, part_of},
    model::Track,
    recommend::song_key,
    source::norm,
    stats::log_path,
    store::Store,
};
use anyhow::{Result, bail};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};

const DAY: i64 = 86_400;
/// Cards of a month at most.
pub const MONTH: usize = 7;
/// With fewer plays than this there is a first card and no more.
pub const ENOUGH: u32 = 10;
/// A pause longer than this ends a sitting.
const SITTING: i64 = 30 * 60;
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Days since 1970 of a date (Howard Hinnant's algorithm).
pub(crate) fn days(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
/// Year, month and day of a day since 1970.
pub(crate) fn civil(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

/// How far the clock here is from Greenwich, and since when: summer time comes and goes
/// within a year. Written as a list of `[from, seconds east]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Zone(Vec<(i64, i64)>);
impl Zone {
    /// One offset for all time, when that is all that is known.
    pub fn fixed(seconds: i64) -> Self {
        Self(vec![(i64::MIN, seconds.clamp(-50_400, 50_400))])
    }
    /// Asks the system's clock, given as a function, for every change between two times.
    pub fn ask(from: i64, to: i64, east: impl Fn(i64) -> i64) -> Self {
        let mut last = east(from);
        let mut out = vec![(i64::MIN, last)];
        let mut at = from;
        while at < to {
            let next = (at + 7 * DAY).min(to);
            let then = east(next);
            if then != last {
                let (mut a, mut b) = (at, next);
                while b - a > 1 {
                    let m = a + (b - a) / 2;
                    if east(m) == last { a = m } else { b = m }
                }
                out.push((b, then));
                last = then;
            }
            at = next;
        }
        Self(out)
    }
    fn east(&self, at: i64) -> i64 {
        let i = self.0.partition_point(|(from, _)| *from <= at);
        self.0.get(i.max(1) - 1).map_or(0, |(_, s)| *s)
    }
    /// What the clock on the wall says, as seconds since 1970.
    pub fn local(&self, at: i64) -> i64 {
        at.saturating_add(self.east(at))
    }
    /// The moment the clock on the wall says this.
    pub(crate) fn moment(&self, local: i64) -> i64 {
        let first = local - self.east(local);
        local - self.east(first)
    }
}

/// What a recap is of: written `2026` or `2026-07`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Year(i64),
    Month(i64, i64),
}
impl Period {
    pub fn parse(text: &str) -> Option<Self> {
        let year = |t: &str| t.parse::<i64>().ok().filter(|y| t.len() == 4 && (1970..=9999).contains(y));
        match text.trim().split_once('-') {
            None => year(text.trim()).map(Self::Year),
            Some((y, m)) => Some(Self::Month(year(y)?, m.parse().ok().filter(|m| m_ok(*m))?)),
        }
    }
    /// The month or the year a time is in.
    pub fn of(at: i64, zone: &Zone, month: bool) -> Self {
        let (y, m, _) = civil(zone.local(at).div_euclid(DAY));
        if month { Self::Month(y, m) } else { Self::Year(y) }
    }
    pub fn key(self) -> String {
        match self {
            Self::Year(y) => format!("{y:04}"),
            Self::Month(y, m) => format!("{y:04}-{m:02}"),
        }
    }
    /// `2026`, or `July 2026`.
    pub fn name(self) -> String {
        match self {
            Self::Year(y) => y.to_string(),
            Self::Month(y, m) => format!("{} {y}", MONTHS[(m - 1) as usize]),
        }
    }
    /// `December`, or `2026`: as it is said within its own time.
    fn said(self) -> String {
        match self {
            Self::Year(y) => y.to_string(),
            Self::Month(_, m) => MONTHS[(m - 1) as usize].into(),
        }
    }
    /// The first and the last of the twelve months that end with this one, or make the year.
    fn window(self) -> (Self, Self) {
        match self {
            Self::Year(y) => (Self::Month(y, 1), Self::Month(y, 12)),
            Self::Month(y, 12) => (Self::Month(y, 1), self),
            Self::Month(y, m) => (Self::Month(y - 1, m + 1), self),
        }
    }
    fn short(self) -> &'static str {
        if matches!(self, Self::Year(_)) { "year" } else { "month" }
    }
    fn next(self) -> Self {
        match self {
            Self::Year(y) => Self::Year(y + 1),
            Self::Month(y, 12) => Self::Month(y + 1, 1),
            Self::Month(y, m) => Self::Month(y, m + 1),
        }
    }
    fn before(self) -> Self {
        match self {
            Self::Year(y) => Self::Year(y - 1),
            Self::Month(y, 1) => Self::Month(y - 1, 12),
            Self::Month(y, m) => Self::Month(y, m - 1),
        }
    }
    fn first_day(self) -> i64 {
        match self {
            Self::Year(y) => days(y, 1, 1),
            Self::Month(y, m) => days(y, m, 1),
        }
    }
    /// From the first second up to, and without, the last.
    pub fn span(self, zone: &Zone) -> (i64, i64) {
        (zone.moment(self.first_day() * DAY), zone.moment(self.next().first_day() * DAY))
    }
}
fn m_ok(m: i64) -> bool {
    (1..=12).contains(&m)
}

/// A song on a card, and how often it was played.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Song {
    pub track: Track,
    pub plays: u32,
}
/// An artist, a record, a way of listening or a season, with a song whose cover stands for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Name {
    pub name: String,
    pub note: String,
    pub plays: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
}
/// Bars: one value for each label, and the one to bring out.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Chart {
    pub labels: Vec<String>,
    pub values: Vec<f64>,
    pub unit: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<usize>,
}
impl Chart {
    fn new(labels: Vec<String>, values: Vec<f64>, unit: &'static str) -> Self {
        let top = (0..values.len()).filter(|i| values[*i] > 0.).max_by(|a, b| values[*a].total_cmp(&values[*b]).then(b.cmp(a)));
        Self { labels, values, unit, top }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Card {
    /// `time`, `first`, `songs`, `artists`, `back`, `new`, `row`, `albums`, `streak`,
    /// `hours`, `night`, `ways`, `seasons`, `end`, in this order. A month has the first of
    /// them that can be told, `MONTH` in all; what cannot be told is not there.
    pub kind: &'static str,
    pub title: String,
    /// The one big thing on it.
    pub value: String,
    /// One plain sentence, and at times a smaller one under it.
    pub line: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// What a button on it plays; on the last card that is the playlist instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<Track>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub songs: Vec<Song>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<Name>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<Chart>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Recap {
    pub period: String,
    pub name: String,
    /// The month or the year is not over.
    pub so_far: bool,
    /// Enough was played for more than the first card.
    pub enough: bool,
    pub plays: u32,
    pub seconds: f64,
    /// Some of the time is worked out from the length of the songs, not measured.
    pub about: bool,
    /// Plays of songs that are no longer in the library: in the totals, on no card.
    pub gone: u32,
    /// True things that are on no card: on how many days, how it compares with the time before.
    pub facts: Vec<String>,
    /// Something to say beneath, such as that the log began in the middle of it.
    pub note: String,
    pub cards: Vec<Card>,
    pub playlist: Vec<Track>,
}

/// What to make one from, besides the data folder.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub zone: Zone,
    pub now: i64,
    /// Artists the listener has hidden.
    pub blocked: Vec<String>,
    /// South of the equator, where July is winter.
    pub south: bool,
}
/// Whether a country, in two letters, has its summer in January. Those on the equator count
/// as north, as the rest of Rillune does.
pub fn south(country: &str) -> bool {
    matches!(country, "AR" | "AU" | "BO" | "BW" | "CL" | "FJ" | "LS" | "MG" | "MU" | "MZ" | "NA" | "NC" | "NZ" | "PY" | "RE" | "SZ" | "UY" | "ZA" | "ZM" | "ZW" | "BR" | "PE" | "AO" | "MW")
}

fn read_only(path: &Path) -> Option<Connection> {
    let c = path.is_file().then(|| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok())??;
    c.busy_timeout(std::time::Duration::from_secs(2)).ok()?;
    Some(c)
}

/// A month or year there is something to tell of, newest first, with how many songs were
/// begun in it.
pub fn periods(data: &Path, zone: &Zone, now: i64) -> Vec<(Period, u32)> {
    let Some(log) = read_only(&log_path(data)) else { return Vec::new() };
    let Ok((Some(first), Some(last))) = log.query_row("SELECT min(at), max(at) FROM plays WHERE at > 0 AND at <= ?1", [now], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))) else { return Vec::new() };
    let mut out = Vec::new();
    for month in [false, true] {
        let mut p = Period::of(last, zone, month);
        loop {
            let (from, to) = p.span(zone);
            if to <= first {
                break;
            }
            let n: u32 = log.query_row("SELECT count(*) FROM plays WHERE at >= ?1 AND at < ?2", params![from.max(1), to.min(now + 1)], |r| r.get(0)).unwrap_or(0);
            if n > 0 {
                out.push((p, n));
            }
            p = p.before();
        }
    }
    out
}

/// One id of the log, as the library knows it.
#[derive(Default)]
struct Fact {
    id: String,
    title: String,
    artist: String,
    album: String,
    seconds: f64,
    here: bool,
    shown: bool,
    /// The recording it is of: one song may be there under several ids.
    group: usize,
    /// Played more often than the log has it, so before the log began.
    older: bool,
}
struct Play {
    of: usize,
    at: i64,
    /// Measured seconds, when any were measured.
    heard: Option<f64>,
    /// How often the song went through; nought for one that was passed over.
    times: u32,
}

/// The recap of a month or a year.
pub fn recap(data: &Path, period: Period, ask: &Ask) -> Result<Recap> {
    let (from, to) = period.span(&ask.zone);
    if from > ask.now {
        bail!("{} has not begun.", period.name());
    }
    let so_far = to > ask.now;
    let mut out = Recap { period: period.key(), name: period.name(), so_far, ..Recap::default() };
    let Some(log) = read_only(&log_path(data)) else { return Ok(nothing(out)) };

    // Every play up to the end of the time, the oldest first.
    let mut facts: Vec<Fact> = Vec::new();
    let mut place: HashMap<String, usize> = HashMap::new();
    let mut plays: Vec<Play> = Vec::new();
    {
        let mut st = log.prepare("SELECT id, at FROM plays WHERE at > 0 AND at < ?1 ORDER BY at")?;
        let mut rows = st.query([to.min(ask.now + 1)])?;
        while let Some(r) = rows.next()? {
            let (id, at) = (r.get_ref(0)?.as_str()?, r.get::<_, i64>(1)?);
            let of = match place.get(id) {
                Some(i) => *i,
                None => {
                    place.insert(id.to_owned(), facts.len());
                    facts.push(Fact { id: id.to_owned(), ..Fact::default() });
                    facts.len() - 1
                }
            };
            // The same play twice, from a history brought in twice.
            if !plays.iter().rev().take_while(|p| p.at == at).any(|p| p.of == of) {
                plays.push(Play { of, at, heard: None, times: 1 });
            }
        }
    }
    let begun = plays.partition_point(|p| p.at < from);
    let log_start = plays.first().map(|p| p.at);
    // A comeback is shown over twelve months, so the eleven before a month are looked at too.
    let back = period.window().0.span(&ask.zone).0;
    let looked = plays.partition_point(|p| p.at < back);
    let (known, mut heard) = measure(&log, &place, &mut plays, looked, back, to.min(ask.now + 1));
    heard.retain(|h| h.0 >= from);
    if plays.len() == begun && heard.is_empty() {
        return Ok(nothing(out));
    }
    let Some(library) = read_only(&data.join("library.sqlite")) else { bail!("The library cannot be read.") };
    // Every play of the log, also the ones since: what the history has beyond them is older.
    let mut logged = vec![0i64; facts.len()];
    {
        let mut st = log.prepare("SELECT id, count(*) FROM plays GROUP BY id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(i) = place.get(r.get_ref(0)?.as_str()?) {
                logged[*i] = r.get(1)?;
            }
        }
    }
    learn(&library, &place, &mut facts, &logged, &ask.blocked)?;
    let groups = facts.iter().map(|f| f.group + 1).max().unwrap_or(0);
    same_play_once(&facts, &mut plays, looked);

    // What each play came to, and the seconds by day.
    let first_day = period.first_day();
    let span_days = (period.next().first_day() - first_day) as usize;
    // Seconds of each day: after midnight, in the morning, the afternoon and the evening.
    let mut by_day = vec![[0f64; 4]; span_days];
    let day_in = |at: i64| (ask.zone.local(at).div_euclid(DAY) - first_day).clamp(0, span_days as i64 - 1) as usize;
    let part_in = |at: i64| match ask.zone.local(at).rem_euclid(DAY) / 3600 { 0..=4 => 0, 5..=10 => 1, 11..=16 => 2, _ => 3 };
    for (at, seconds) in &heard {
        by_day[day_in(*at)][part_in(*at)] += seconds;
    }
    for i in looked..plays.len() {
        let next = plays.get(i + 1).map(|n| n.at);
        let p = &plays[i];
        let long = facts[p.of].seconds;
        let (seconds, times) = match p.heard {
            Some(s) => (0., if s >= 30. || long > 0. && s >= long / 2. { if long >= 30. { (s / long + 0.1).floor().max(1.) as u32 } else { 1 } } else { 0 }),
            None if p.times == 0 => (0., 0),
            None => {
                out.about |= i >= begun;
                // A list that has only days has many plays at one second: that says nothing.
                let gap = next.map(|n| (n - p.at) as f64).filter(|g| *g > 0.).unwrap_or(f64::MAX);
                let passed = gap < 30. && !(long > 0. && gap >= long / 2.);
                (long.min(gap), u32::from(!passed))
            }
        };
        if i >= begun {
            by_day[day_in(p.at)][part_in(p.at)] += seconds;
        }
        plays[i].times = times;
    }
    out.seconds = by_day.iter().flatten().sum();
    let now_plays: Vec<&Play> = plays[begun..].iter().filter(|p| p.times > 0).collect();
    out.plays = now_plays.iter().map(|p| p.times).sum();
    out.gone = now_plays.iter().filter(|p| !facts[p.of].here).map(|p| p.times).sum();
    let whole = log_start.is_some_and(|s| s < from);
    if !whole && let Some(s) = log_start {
        out.note = format!("Rillune has kept a diary of plays since {}. What came before is not in here.", said(&ask.zone, s, true));
    }

    let mut t = Teller { ask, period, facts: &facts, plays: &plays, now: &now_plays, begun, groups, library: &library, counts: vec![0; groups], played_as: vec![HashMap::new(); groups] };
    for p in &now_plays {
        let g = facts[p.of].group;
        t.counts[g] += p.times;
        *t.played_as[g].entry(p.of).or_default() += p.times;
    }
    // Last time, if all of it and all of this was measured.
    let last = period.before().span(&ask.zone);
    let before = (!so_far && !out.about && known.is_some_and(|k| k <= last.0)).then(|| log.query_row("SELECT total(seconds) FROM listened WHERE at >= ?1 AND at < ?2", params![last.0, last.1], |r| r.get::<_, f64>(0)).ok()).flatten().filter(|s| *s >= 3600.);
    out.facts = t.facts(&out, &by_day, before);
    out.cards.extend(t.time(&out, &by_day));
    out.enough = out.plays >= ENOUGH;
    if !out.enough {
        return Ok(out);
    }
    let ranked = t.ranked();
    let songs: Vec<Song> = ranked.iter().take(5).filter_map(|g| t.song(*g)).collect();
    let month = matches!(period, Period::Month(..));
    let more = [
        (whole && !month).then(|| t.first()).flatten(),
        t.songs(&ranked, songs),
        t.artists(),
        t.back(&ranked),
        t.new(&ranked),
        t.row(),
        t.albums(),
        t.streak(),
        t.hours(),
        t.night(),
        t.ways(),
        t.seasons(),
    ];
    out.cards.extend(more.into_iter().flatten());
    out.playlist = t.playlist(&ranked);
    let list = out.playlist.len() >= 10;
    if month {
        out.cards.truncate(MONTH - usize::from(list));
    }
    for c in &mut out.cards {
        c.play = c.songs.first().map(|s| &s.track).or(c.names.first().and_then(|n| n.track.as_ref())).cloned();
    }
    if list {
        out.cards.push(Card {
            kind: "end",
            title: format!("Your {} as a playlist", period.said()),
            value: counted(out.playlist.len() as u64, "song"),
            line: format!("The ones you played most, in the order they came up this {}.", period.short()),
            songs: out.playlist.iter().take(4).map(|t| Song { track: t.clone(), plays: 0 }).collect(),
            ..Card::default()
        });
    }
    Ok(out)
}

fn nothing(mut out: Recap) -> Recap {
    out.note = format!("Nothing was played in {}, as far as Rillune knows.", out.name);
    out
}

/// Gives each play of the time the seconds it was really heard, and says since when that is
/// known. What was heard within the time comes back as it was written, whatever play it is of.
fn measure(log: &Connection, place: &HashMap<String, usize>, plays: &mut [Play], begun: usize, from: i64, to: i64) -> (Option<i64>, Vec<(i64, f64)>) {
    let known = log.query_row("SELECT min(at) FROM listened", [], |r| r.get::<_, Option<i64>>(0)).ok().flatten();
    let mut heard = Vec::new();
    // An older log has no such table.
    let Ok(mut st) = log.prepare("SELECT id, at, seconds FROM listened WHERE at >= ?1 AND at < ?2 ORDER BY at") else { return (known, heard) };
    // A song that began just before midnight was heard after it.
    let Ok(mut rows) = st.query(params![from, to + 3600]) else { return (known, heard) };
    let mut i = begun;
    while let Ok(Some(r)) = rows.next() {
        let (Ok(Ok(id)), Ok(at), Ok(seconds)) = (r.get_ref(0).map(|v| v.as_str()), r.get::<_, i64>(1), r.get::<_, f64>(2)) else { continue };
        if !(0. ..=DAY as f64).contains(&seconds) {
            continue;
        }
        if at < to {
            heard.push((at, seconds));
        }
        // The two clocks may be a second apart.
        while i < plays.len() && plays[i].at <= at + 2 {
            i += 1;
        }
        if let Some(of) = place.get(id)
            && let Some(p) = plays[begun..i].iter_mut().rev().take(6).find(|p| p.of == *of)
        {
            *p.heard.get_or_insert(0.) += seconds;
        }
    }
    (known, heard)
}

/// What the library says of the ids in the log.
fn learn(library: &Connection, place: &HashMap<String, usize>, facts: &mut [Fact], logged: &[i64], blocked: &[String]) -> Result<()> {
    let blocked: Vec<String> = blocked.iter().map(|a| norm(a)).collect();
    let one = "SELECT id, title, artist, album, CASE WHEN json_valid(data) THEN json_extract(data,'$.duration') END, CASE WHEN json_valid(data) THEN coalesce(json_extract(data,'$.blocked'),0) ELSE 1 END FROM tracks";
    let mut take = |r: &rusqlite::Row| -> rusqlite::Result<()> {
        if let Some(i) = place.get(r.get_ref(0)?.as_str().unwrap_or_default()) {
            let f = &mut facts[*i];
            (f.title, f.artist, f.album) = (text(r, 1), text(r, 2), text(r, 3));
            f.seconds = r.get::<_, Option<f64>>(4)?.unwrap_or(0.).clamp(0., DAY as f64);
            f.here = true;
            f.shown = r.get::<_, i64>(5)? == 0 && !blocked.contains(&norm(&f.artist));
        }
        Ok(())
    };
    let songs = library.query_row("SELECT count(*) FROM tracks", [], |r| r.get::<_, i64>(0))? as usize;
    if place.len() * 4 < songs {
        let mut st = library.prepare(&format!("{one} WHERE id = ?1"))?;
        for id in place.keys() {
            let mut rows = st.query([id])?;
            if let Some(r) = rows.next()? {
                take(r)?;
            }
        }
    } else {
        let mut st = library.prepare(one)?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            take(r)?;
        }
    }
    let mut st = library.prepare("SELECT id, coalesce(count,0) FROM history")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        if let Some(i) = place.get(r.get_ref(0)?.as_str().unwrap_or_default()) {
            facts[*i].older = r.get::<_, i64>(1)? > logged[*i];
        }
    }
    let mut groups: HashMap<String, usize> = HashMap::new();
    for f in facts.iter_mut() {
        let key = if f.title.trim().is_empty() { format!("\u{2}{}", f.id) } else { song_key(&Track { title: f.title.clone(), artist: f.artist.clone(), ..Track::default() }) };
        let next = groups.len();
        f.group = *groups.entry(key).or_insert(next);
    }
    Ok(())
}
fn text(r: &rusqlite::Row, i: usize) -> String {
    r.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default()
}

/// A play that was brought in from elsewhere and is in the log already counts once.
fn same_play_once(facts: &[Fact], plays: &mut [Play], begun: usize) {
    for i in begun..plays.len() {
        if plays[i].heard.is_some() {
            continue;
        }
        let (group, at, long) = (facts[plays[i].of].group, plays[i].at, facts[plays[i].of].seconds.max(120.) as i64);
        let same = |p: &Play| p.heard.is_some() && facts[p.of].group == group;
        let twin = plays[..i].iter().rev().take_while(|p| at - p.at <= long).any(same) || plays[i + 1..].iter().take_while(|p| p.at - at <= long).any(same);
        if twin {
            plays[i].times = 0;
        }
    }
}

struct Teller<'a> {
    ask: &'a Ask,
    period: Period,
    facts: &'a [Fact],
    plays: &'a [Play],
    /// Those of the time that count.
    now: &'a [&'a Play],
    begun: usize,
    groups: usize,
    library: &'a Connection,
    counts: Vec<u32>,
    played_as: Vec<HashMap<usize, u32>>,
}
impl Teller<'_> {
    fn fact(&self, p: &Play) -> &Fact {
        &self.facts[p.of]
    }
    fn local(&self, at: i64) -> i64 {
        self.ask.zone.local(at)
    }
    fn date(&self, at: i64) -> String {
        said(&self.ask.zone, at, false)
    }
    /// The id a recording was played as most, of those the library has.
    fn best(&self, group: usize) -> Option<&Fact> {
        self.played_as[group].iter().map(|(of, n)| (&self.facts[*of], *n)).filter(|(f, _)| f.shown).max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.id.cmp(&a.0.id))).map(|(f, _)| f)
    }
    fn song(&self, group: usize) -> Option<Song> {
        Some(Song { track: self.track(&self.best(group)?.id)?, plays: self.counts[group] })
    }
    fn track(&self, id: &str) -> Option<Track> {
        let data: String = self.library.query_row("SELECT data FROM tracks WHERE id = ?1", [id], |r| r.get(0)).ok()?;
        serde_json::from_str(&data).ok()
    }
    /// The songs of the time that can be shown, the most played first; of two alike the one
    /// that came first.
    fn ranked(&self) -> Vec<usize> {
        let mut order = Vec::new();
        let mut seen = vec![false; self.groups];
        for p in self.now {
            let g = self.fact(p).group;
            if !std::mem::replace(&mut seen[g], true) && self.best(g).is_some() {
                order.push(g);
            }
        }
        order.sort_by_key(|g| std::cmp::Reverse(self.counts[*g]));
        order
    }

    fn facts(&self, out: &Recap, by_day: &[[f64; 4]], before: Option<f64>) -> Vec<String> {
        let mut facts = vec![format!("{}, on {}.", counted(u64::from(out.plays), "song"), counted(active(by_day), "day"))];
        if let Some(b) = before {
            let last = self.period.before().name();
            let more = (out.seconds / b - 1.) * 100.;
            facts.push(match more {
                m if m.abs() < 5. => format!("About as much as in {last}."),
                m if m >= 100. => format!("{} times as much as in {last}.", one_place(out.seconds / b)),
                m => format!("{:.0}% {} than in {last}.", m.abs(), if m > 0. { "more" } else { "less" }),
            });
        }
        if out.about {
            facts.push("Part of the time is worked out from how long the songs are.".into());
        }
        facts
    }

    fn time(&self, out: &Recap, by_day: &[[f64; 4]]) -> Option<Card> {
        let minutes = (out.seconds / 60.).floor() as u64;
        if minutes == 0 {
            return None;
        }
        // The days of a month, or the months of a year.
        let (labels, bars): (Vec<String>, Vec<[f64; 4]>) = match self.period {
            Period::Month(..) => ((1..=by_day.len()).map(|d| d.to_string()).collect(), by_day.to_vec()),
            Period::Year(y) => {
                let mut months = vec![[0.; 4]; 12];
                for (d, parts) in by_day.iter().enumerate() {
                    let m = civil(days(y, 1, 1) + d as i64).1 as usize - 1;
                    (0..4).for_each(|i| months[m][i] += parts[i]);
                }
                (MONTHS.iter().map(|m| m[..3].to_owned()).collect(), months)
            }
        };
        let values: Vec<f64> = bars.iter().map(|b| (b.iter().sum::<f64>() / 60.).round()).collect();
        let mut chart = Chart::new(labels, values, "minutes");
        // Two alike: neither was the longest.
        if chart.top.is_some_and(|t| chart.values.iter().filter(|v| **v == chart.values[t]).count() > 1) {
            chart.top = None;
        }
        let some = chart.values.iter().filter(|v| **v > 0.).count();
        let (line, detail) = match chart.top.filter(|_| some > 1) {
            Some(t) => {
                let (unit, name) = match self.period {
                    Period::Month(..) => ("day", format!("The {}", ordinal(t as u64 + 1))),
                    Period::Year(_) => ("month", MONTHS[t].to_owned()),
                };
                let all: f64 = bars[t].iter().sum();
                let most = bars[t].iter().position(|p| *p > all / 2.).map(|p| format!(", most of it {}", ["after midnight", "in the morning", "in the afternoon", "in the evening"][p])).unwrap_or_default();
                let time = stretch((all / 60.).round() as u64);
                (format!("{name} was your longest {unit}."), capital(&format!("{}{time}{most}.", if out.about { "about " } else { "" })))
            }
            None => (out.facts[0].clone(), String::new()),
        };
        let much = if minutes >= 120 { counted(minutes / 60, "hour") } else { counted(minutes, "minute") };
        Some(Card {
            kind: "time",
            title: format!("Your {}{}", self.period.said(), if out.so_far { " so far" } else { "" }),
            value: format!("{}{much} of music", if out.about { "About " } else { "" }),
            line,
            detail,
            chart: Some(chart),
            ..Card::default()
        })
    }

    fn first(&self) -> Option<Card> {
        let p = self.now.first()?;
        let f = self.fact(p);
        // One that is hidden or gone is not named, and the next one was not the first.
        let track = f.shown.then(|| self.track(&f.id))??;
        let l = self.local(p.at).rem_euclid(DAY);
        Some(Card {
            kind: "first",
            title: "It began with".into(),
            value: track.title.clone(),
            line: format!("{}the first song of {}, on {} at {:02}:{:02}.", by(&track), self.period.name(), self.date(p.at), l / 3600, l % 3600 / 60),
            songs: vec![Song { track, plays: self.counts[f.group] }],
            ..Card::default()
        })
    }

    fn songs(&self, ranked: &[usize], songs: Vec<Song>) -> Option<Card> {
        let top = songs.first().filter(|s| s.plays >= 2)?;
        let alike = ranked.iter().filter(|g| self.counts[**g] == top.plays).count();
        let line = match alike {
            1 => format!("{}played {}. {} in all.", by(&top.track), often(top.plays), counted(ranked.len() as u64, "different song")),
            _ => format!("{}played {}, and so {}. {} in all.", by(&top.track), often(top.plays), if alike == 2 { "was one other".into() } else { format!("were {} others", alike - 1) }, counted(ranked.len() as u64, "different song")),
        };
        Some(Card { kind: "songs", title: format!("Songs of the {}", self.period.short()), value: top.track.title.clone(), line, songs, ..Card::default() })
    }

    /// Plays and different songs for each name, the most played first, with the group that
    /// stands for it.
    fn by(&self, plays: &[&Play], name: impl Fn(&Fact) -> Option<(String, String)>) -> Vec<(String, u32, usize, usize)> {
        #[derive(Default)]
        struct Sum {
            name: String,
            plays: u32,
            songs: HashMap<usize, u32>,
            order: usize,
        }
        let mut all: HashMap<String, Sum> = HashMap::new();
        for p in plays {
            let f = self.fact(p);
            if let Some((key, name)) = f.shown.then(|| name(f)).flatten() {
                let order = all.len();
                let s = all.entry(key).or_insert_with(|| Sum { name, order, ..Sum::default() });
                s.plays += p.times;
                *s.songs.entry(f.group).or_default() += p.times;
            }
        }
        let mut all: Vec<Sum> = all.into_values().collect();
        all.sort_by(|a, b| b.plays.cmp(&a.plays).then(a.order.cmp(&b.order)));
        all.into_iter().map(|s| (s.name, s.plays, s.songs.len(), s.songs.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map_or(0, |(g, _)| *g))).collect()
    }
    fn artist(f: &Fact) -> Option<(String, String)> {
        let key = norm(&f.artist);
        (!matches!(key.as_str(), "" | "unknown" | "unknown artist" | "various artists")).then(|| (key, f.artist.trim().to_owned()))
    }
    fn names(&self, all: &[(String, u32, usize, usize)], note: impl Fn(&(String, u32, usize, usize)) -> String) -> Vec<Name> {
        all.iter().take(5).map(|n| Name { name: n.0.clone(), note: note(n), plays: n.1, track: self.song(n.3).map(|s| s.track) }).collect()
    }

    fn artists(&self) -> Option<Card> {
        let all = self.by(self.now, Self::artist);
        let (name, plays, songs, _) = all.first().filter(|a| a.1 >= 3)?;
        Some(Card {
            kind: "artists",
            title: format!("Artists of the {}", self.period.short()),
            value: name.clone(),
            line: format!("{} of {}. You heard {}.", counted(u64::from(*plays), "play"), counted(*songs as u64, "song"), counted(all.len() as u64, "artist")),
            names: self.names(&all, |n| counted(n.2 as u64, "song")),
            ..Card::default()
        })
    }

    fn albums(&self) -> Option<Card> {
        // One name may be on many records ("Greatest Hits"): the artist tells them apart.
        let mut all = self.by(self.now, |f| (!f.album.trim().is_empty()).then(|| (format!("{}\u{1}{}", norm(&f.album), norm(&f.artist)), format!("{}\u{1}{}", f.album.trim(), f.artist.trim()))));
        // One song of a record is a song, not a record.
        all.retain(|a| a.2 >= 3);
        let split = |n: &str| n.split_once('\u{1}').map(|(a, b)| (a.to_owned(), b.to_owned())).unwrap_or_default();
        let (name, plays, songs, _) = all.first()?;
        let (album, artist) = split(name);
        Some(Card {
            kind: "albums",
            title: format!("Albums of the {}", self.period.short()),
            value: album,
            line: format!("{}{} of it, {} in all.", if artist.is_empty() { String::new() } else { format!("By {artist}. ") }, counted(*songs as u64, "song"), counted(u64::from(*plays), "play")),
            names: all.iter().take(5).map(|n| { let (name, note) = split(&n.0); Name { name, note, plays: n.1, track: self.song(n.3).map(|s| s.track) } }).collect(),
            ..Card::default()
        })
    }

    /// Runs of plays without a long pause between: where each begins and ends in `now`.
    fn runs(&self, same: impl Fn(&Fact, &Fact) -> bool) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut from = 0;
        for i in 1..=self.now.len() {
            let on = self.now.get(i).is_some_and(|p| {
                let last = self.now[i - 1];
                let long = last.heard.unwrap_or(0.).max(self.fact(last).seconds) as i64;
                p.at - last.at <= long + SITTING && same(self.fact(last), self.fact(p))
            });
            if !on {
                if from < self.now.len() {
                    out.push((from, i));
                }
                from = i;
            }
        }
        out
    }
    fn times(&self, (a, b): (usize, usize)) -> u32 {
        self.now[a..b].iter().map(|p| p.times).sum()
    }

    fn row(&self) -> Option<Card> {
        let runs = self.runs(|a, b| a.group == b.group);
        let best = runs.into_iter().filter(|r| self.best(self.fact(self.now[r.0]).group).is_some()).max_by(|a, b| self.times(*a).cmp(&self.times(*b)).then(b.0.cmp(&a.0)))?;
        let (n, p) = (self.times(best), self.now[best.0]);
        if n < 3 {
            return None;
        }
        let song = self.song(self.fact(p).group)?;
        Some(Card {
            kind: "row",
            title: "Again, and again".into(),
            value: format!("{n} times in a row"),
            line: format!("\u{201c}{}\u{201d}{}, on {}, with no other song in between.", song.track.title, after(&song.track), self.date(p.at)),
            songs: vec![song],
            ..Card::default()
        })
    }

    /// Whether a recording was played before the time began.
    fn known(&self) -> Vec<bool> {
        let mut known = vec![false; self.groups];
        for p in &self.plays[..self.begun] {
            known[self.fact(p).group] = true;
        }
        for f in self.facts.iter().filter(|f| f.older) {
            known[f.group] = true;
        }
        known
    }

    fn new(&self, ranked: &[usize]) -> Option<Card> {
        let known = self.known();
        // When everything is new, nothing is.
        if !known.contains(&true) {
            return None;
        }
        let least = if matches!(self.period, Period::Year(_)) { 5 } else { 3 };
        let group = *ranked.iter().find(|g| !known[**g] && self.counts[**g] >= least)?;
        let song = self.song(group)?;
        let at = self.now.iter().find(|p| self.fact(p).group == group)?.at;
        let old: std::collections::HashSet<String> = self.facts.iter().filter(|f| known[f.group]).filter_map(|f| Self::artist(f).map(|a| a.0)).collect();
        let met: std::collections::HashSet<String> = self.now.iter().filter_map(|p| Self::artist(self.fact(p)).map(|a| a.0)).filter(|a| !old.contains(a)).collect();
        let mut line = format!("{}first played here on {}, and {} in all.", by(&song.track), self.date(at), often(song.plays));
        if met.len() > 1 {
            line += &format!(" You met {} artists.", grouped(met.len() as u64));
        }
        Some(Card { kind: "new", title: format!("Found this {}", self.period.short()), value: song.track.title.clone(), line, songs: vec![song], ..Card::default() })
    }

    fn back(&self, ranked: &[usize]) -> Option<Card> {
        let away = if matches!(self.period, Period::Year(_)) { 120 } else { 60 };
        // The longest silence of each song that ended in the time, and the plays after it.
        let mut last: Vec<Option<i64>> = vec![None; self.groups];
        let mut best: Vec<Option<(i64, i64, u32)>> = vec![None; self.groups];
        for (i, p) in self.plays.iter().enumerate() {
            let g = self.fact(p).group;
            // Even one that was passed over was not forgotten.
            if let Some(l) = last[g]
                && i >= self.begun
                && p.times > 0
                && (p.at - l) / DAY >= away
                && best[g].is_none_or(|b| p.at - l > b.0)
            {
                best[g] = Some((p.at - l, p.at, 0));
            }
            if i >= self.begun && let Some(b) = &mut best[g] {
                b.2 += p.times;
            }
            last[g] = Some(p.at);
        }
        let mut pick: Option<(usize, (i64, i64, u32))> = None;
        for g in ranked {
            if let Some(b) = best[*g].filter(|b| b.2 >= 3)
                && pick.is_none_or(|(_, x)| (b.2, b.0) > (x.2, x.0))
            {
                pick = Some((*g, b));
            }
        }
        let (group, (gap, at, plays)) = pick?;
        let song = self.song(group)?;
        let of = |p: &&Play| self.fact(p).group == group;
        let week: u32 = self.plays[self.begun..].iter().filter(of).filter(|p| p.at >= at && p.at < at + 7 * DAY).map(|p| p.times).sum();
        let then = if week >= 3 { format!("{} in a week", often(week)) } else { format!("{} this {}", often(plays), self.period.short()) };
        // Plays in each of twelve months, the month it came back in brought out.
        let month = |at: i64| { let (y, m, _) = civil(self.local(at).div_euclid(DAY)); y * 12 + m - 1 };
        let Period::Month(y, m) = self.period.window().0 else { return None };
        let first = y * 12 + m - 1;
        let mut bars = vec![0.; 12];
        for p in self.plays.iter().filter(of) {
            if let Some(b) = usize::try_from(month(p.at) - first).ok().and_then(|i| bars.get_mut(i)) {
                *b += f64::from(p.times);
            }
        }
        let labels = (0..12).map(|i| MONTHS[((first + i) % 12) as usize].to_owned()).collect();
        Some(Card {
            kind: "back",
            title: "The comeback".into(),
            value: format!("{} apart, then {then}", capital(&self.apart(at - gap, at))),
            line: format!("\u{201c}{}\u{201d}{} came back on {}.", song.track.title, after(&song.track), self.date(at)),
            songs: vec![song],
            chart: Some(Chart { labels, values: bars, unit: "plays", top: usize::try_from(month(at) - first).ok() }),
            ..Card::default()
        })
    }
    /// The time between two moments in whole months or years, never more than it was.
    fn apart(&self, a: i64, b: i64) -> String {
        let ((y, m, d), (y2, m2, d2)) = (civil(self.local(a).div_euclid(DAY)), civil(self.local(b).div_euclid(DAY)));
        let months = (y2 - y) * 12 + m2 - m - i64::from(d2 < d);
        match months {
            ..=1 => format!("{} days", (b - a) / DAY),
            2..=23 => format!("{} months", spelled(months as u64)),
            _ => format!("{} years", spelled(months as u64 / 12)),
        }
    }

    fn hours(&self) -> Option<Card> {
        let mut hours = vec![0.; 24];
        let mut parts = [0u32; 4];
        for p in self.now {
            let l = self.local(p.at);
            hours[(l.rem_euclid(DAY) / 3600) as usize] += f64::from(p.times);
            parts[part_of(l)] += p.times;
        }
        let total: u32 = parts.iter().sum();
        if total < 20 {
            return None;
        }
        let chart = Chart::new((0..24).map(|h| h.to_string()).collect(), hours, "plays");
        let busy = chart.top?;
        let (part, n) = parts.iter().enumerate().max_by_key(|(i, n)| (**n, std::cmp::Reverse(*i)))?;
        let share = percent(*n, total);
        let (value, line) = if share >= 40 {
            let (name, when) = [("The morning", "between 5 and 11"), ("The afternoon", "between 11 and 17"), ("The evening", "between 17 and 23"), ("The night", "between 23 and 5")][part];
            (name.to_owned(), format!("{share}% of your songs began {when}. The busiest hour begins at {busy}:00."))
        } else {
            ("All day long".to_owned(), format!("No part of the day has most of it. The busiest hour begins at {busy}:00."))
        };
        Some(Card { kind: "hours", title: "Your hours".into(), value, line, chart: Some(chart), ..Card::default() })
    }

    fn night(&self) -> Option<Card> {
        let mut late = vec![0u32; self.groups];
        for p in self.now.iter().filter(|p| self.local(p.at).rem_euclid(DAY) < 5 * 3600) {
            late[self.fact(p).group] += p.times;
        }
        let group = (0..self.groups).filter(|g| late[*g] >= 4 && late[*g] * 2 > self.counts[*g] && self.best(*g).is_some()).max_by_key(|g| (late[*g], std::cmp::Reverse(*g)))?;
        let song = self.song(group)?;
        Some(Card {
            kind: "night",
            title: "After midnight".into(),
            value: song.track.title.clone(),
            line: format!("{}{} of its {} plays were between midnight and 5.", by(&song.track), late[group], self.counts[group]),
            songs: vec![song],
            ..Card::default()
        })
    }

    fn streak(&self) -> Option<Card> {
        // The night belongs to the day before it, except on the first of the time.
        let first = self.period.first_day();
        let mut on: Vec<i64> = self.now.iter().map(|p| day_of(self.local(p.at)).max(first)).collect();
        on.dedup();
        let (mut best, mut from) = ((0, 0), 0);
        for i in 0..on.len() {
            if i > 0 && on[i] != on[i - 1] + 1 {
                from = i;
            }
            if i + 1 - from > best.1 - best.0 {
                best = (from, i + 1);
            }
        }
        let n = best.1 - best.0;
        if n < 3 {
            return None;
        }
        let name = |d: i64| { let (_, m, d) = civil(d); format!("{d} {}", MONTHS[m as usize - 1]) };
        Some(Card {
            kind: "streak",
            title: "Day after day".into(),
            value: format!("{n} days"),
            line: if n == on.len() && n as i64 == self.period.next().first_day() - first { format!("There was music on every single day of the {}.", self.period.short()) } else { format!("From {} to {} there was music every day.", name(on[best.0]), name(on[best.1 - 1])) },
            ..Card::default()
        })
    }

    /// Ways of listening, each a share that was counted, the most marked first.
    fn ways(&self) -> Option<Card> {
        let total: u32 = self.now.iter().map(|p| p.times).sum();
        if total < 30 {
            return None;
        }
        let share = |f: &dyn Fn(&Play) -> bool| percent(self.now.iter().filter(|p| f(p)).map(|p| p.times).sum(), total);
        let hour = |p: &Play| self.local(p.at).rem_euclid(DAY) / 3600;
        let mut found: Vec<(f64, Name)> = Vec::new();
        let mut say = |n: u32, least: u32, name: &str, note: String| {
            if n >= least {
                found.push((f64::from(n) / f64::from(least), Name { name: name.into(), note, plays: n, track: None }));
            }
        };
        let night = share(&|p| hour(p) >= 23 || hour(p) < 5);
        say(night, 25, "Night owl", format!("{night}% of your songs began between 23 and 5."));
        let early = share(&|p| (5..9).contains(&hour(p)));
        say(early, 25, "Early bird", format!("{early}% of your songs began between 5 and 9 in the morning."));
        // 1970 began on a Thursday.
        let weekend = share(&|p| (day_of(self.local(p.at)) + 3).rem_euclid(7) >= 5);
        say(weekend, 45, "Weekender", format!("{weekend}% of your songs were on a Saturday or Sunday."));
        let artists = self.by(self.now, Self::artist);
        if artists.len() >= 12 {
            let five = percent(artists.iter().take(5).map(|a| a.1).sum(), total);
            say(five, 50, "Faithful", format!("Five of {} artists make up {five}% of it.", grouped(artists.len() as u64)));
            let one = 100 - percent(total - artists[0].1.min(total), total);
            say(100 - one, 96, "All over the place", format!("{} artists, and none has more than {one}% of it.", grouped(artists.len() as u64)));
        }
        let known = self.known();
        if known.contains(&true) {
            let new = share(&|p| !known[self.fact(p).group]);
            say(new, 50, "Explorer", format!("{new}% of what you played was new to you this {}.", self.period.short()));
            let old = share(&|p| known[self.fact(p).group]);
            say(old, 85, "Keeper", format!("{old}% of what you played you knew already."));
        }
        let again: u32 = self.runs(|a, b| a.group == b.group).into_iter().map(|r| self.times(r)).filter(|n| *n >= 2).sum();
        let again = percent(again, total);
        say(again, 20, "On a loop", format!("{again}% of your plays were the same song at least twice in a row."));
        let records: u32 = self
            .runs(|a, b| !a.album.trim().is_empty() && norm(&a.album) == norm(&b.album) && norm(&a.artist) == norm(&b.artist))
            .into_iter()
            .filter(|r| self.now[r.0..r.1].iter().map(|p| self.fact(p).group).collect::<std::collections::HashSet<_>>().len() >= 4)
            .map(|r| self.times(r))
            .sum();
        let records = percent(records, total);
        say(records, 25, "Album listener", format!("{records}% of your songs came four or more in a row from one record."));
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(3);
        let first = found.first()?.1.clone();
        Some(Card { kind: "ways", title: "The way you listen".into(), value: first.name, line: first.note, names: found.into_iter().map(|f| f.1).collect(), ..Card::default() })
    }

    fn seasons(&self) -> Option<Card> {
        if !matches!(self.period, Period::Year(_)) {
            return None;
        }
        // In the order they come within a year; December stands alone, a winter away from January.
        const PARTS: [(&str, &str, std::ops::RangeInclusive<i64>); 5] = [("Winter", "Summer", 1..=2), ("Spring", "Autumn", 3..=5), ("Summer", "Winter", 6..=8), ("Autumn", "Spring", 9..=11), ("December", "December", 12..=12)];
        let month: Vec<i64> = self.now.iter().map(|p| civil(self.local(p.at).div_euclid(DAY)).1).collect();
        let mut names = Vec::new();
        for (north, south, months) in PARTS {
            let part: Vec<&Play> = self.now.iter().zip(&month).filter(|(_, m)| months.contains(m)).map(|(p, _)| *p).collect();
            let all = self.by(&part, Self::artist);
            // Somebody has to stand out for the season to be theirs.
            if part.len() >= 20
                && let Some(first) = all.first().filter(|a| a.1 >= 5 && all.get(1).is_none_or(|b| a.1 > b.1))
            {
                names.push(Name { name: first.0.clone(), note: if self.ask.south { south } else { north }.into(), plays: first.1, track: self.song(first.3).map(|s| s.track) });
            }
        }
        if names.len() < 2 {
            return None;
        }
        let (a, b) = (&names[0], &names[names.len() - 1]);
        let same = names.iter().all(|n| norm(&n.name) == norm(&a.name));
        let line = if same {
            format!("{} led in every part of the year that can be told.", a.name)
        } else if norm(&a.name) == norm(&b.name) {
            format!("It began and ended with {}, with others in between.", a.name)
        } else {
            format!("From {} in {} to {} in {}.", a.name, in_words(&a.note), b.name, in_words(&b.note))
        };
        Some(Card { kind: "seasons", title: "Through the year".into(), value: if same { a.name.clone() } else { format!("{} \u{2192} {}", a.name, b.name) }, line, names, ..Card::default() })
    }

    /// The most played, in the order they first came up.
    fn playlist(&self, ranked: &[usize]) -> Vec<Track> {
        let most = if matches!(self.period, Period::Year(_)) { 50 } else { 30 };
        let mut picked: Vec<usize> = ranked.iter().take(most).copied().collect();
        let mut first = vec![i64::MAX; self.groups];
        for p in self.now {
            let g = self.fact(p).group;
            first[g] = first[g].min(p.at);
        }
        picked.sort_by_key(|g| first[*g]);
        picked.into_iter().filter_map(|g| self.song(g)).map(|s| s.track).collect()
    }
}

fn in_words(season: &str) -> String {
    if season == "December" { season.into() } else { season.to_lowercase() }
}
/// Rounded down: nothing is said to be more than it is, and all of it only when it is.
fn percent(n: u32, of: u32) -> u32 {
    (u64::from(n) * 100 / u64::from(of.max(1))) as u32
}
fn often(n: u32) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n if n <= 12 => format!("{} times", spelled(u64::from(n))),
        n => format!("{} times", grouped(u64::from(n))),
    }
}
/// `By Somebody: ` before what is said of a song, or nothing when nobody is known.
fn by(t: &Track) -> String {
    if t.artist.trim().is_empty() { String::new() } else { format!("By {}: ", t.artist.trim()) }
}
fn after(t: &Track) -> String {
    if t.artist.trim().is_empty() { String::new() } else { format!(" by {}", t.artist.trim()) }
}
fn one_place(n: f64) -> String {
    let s = format!("{n:.1}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}
/// 12,480
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
/// `1 song`, `12,480 songs`
pub fn counted(n: u64, what: &str) -> String {
    format!("{} {what}{}", grouped(n), if n == 1 { "" } else { "s" })
}
/// `three hours and ten minutes`
fn stretch(minutes: u64) -> String {
    let word = |n: u64, what: &str| format!("{} {what}{}", if n == 1 && what == "hour" { "an".into() } else { spelled(n) }, if n == 1 { "" } else { "s" });
    match (minutes / 60, minutes % 60) {
        (0, m) => word(m, "minute"),
        (h, 0) => word(h, "hour"),
        (h, m) => format!("{} and {}", word(h, "hour"), word(m, "minute")),
    }
}
/// A small number in words, a large one in figures.
fn spelled(n: u64) -> String {
    const SMALL: [&str; 20] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    match n {
        0..20 => SMALL[n as usize].into(),
        20..100 if n % 10 == 0 => TENS[n as usize / 10].into(),
        20..100 => format!("{}-{}", TENS[n as usize / 10], SMALL[n as usize % 10]),
        _ => grouped(n),
    }
}
fn ordinal(n: u64) -> String {
    let end = match (n % 10, n % 100) { (_, 11..=13) => "th", (1, _) => "st", (2, _) => "nd", (3, _) => "rd", _ => "th" };
    format!("{n}{end}")
}
fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
fn active(by_day: &[[f64; 4]]) -> u64 {
    by_day.iter().filter(|d| d.iter().sum::<f64>() >= 1.).count().max(1) as u64
}
fn said(zone: &Zone, at: i64, year: bool) -> String {
    let (y, m, d) = civil(zone.local(at).div_euclid(DAY));
    format!("{d} {}{}", MONTHS[m as usize - 1], if year { format!(" {y}") } else { String::new() })
}

/// Keeps songs as an ordinary playlist under this name, or the name with a number after it.
/// Songs that may only be played are left out; how many comes back with the playlist's id.
pub fn keep(store: &mut Store, name: &str, tracks: &[Track]) -> Result<(i64, usize)> {
    let may: Vec<Track> = tracks.iter().filter(|t| !crate::source::tidal::is_tidal(t)).take(5000).cloned().collect();
    if may.is_empty() {
        bail!("There is nothing here that can be kept as a playlist.");
    }
    let taken: std::collections::HashSet<String> = store.playlists()?.into_iter().map(|p| p.1).collect();
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(70).collect();
    let free = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} ({n})") }).find(|n| !taken.contains(n)).unwrap_or_default();
    Ok((store.save_playlist(None, &free, &may)?, tracks.len() - may.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::log_play;

    /// An invented library with a diary: `d` is the folder, songs are `a0`, `a1`, ...
    struct Life {
        d: std::path::PathBuf,
        store: Store,
        log: Connection,
    }
    impl Life {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("rillune-recap-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            let store = Store::open(&d.join("library.sqlite")).unwrap();
            log_play(&log_path(&d), "none", 0);
            let log = Connection::open(log_path(&d)).unwrap();
            log.execute_batch("PRAGMA synchronous=OFF; DELETE FROM plays;").unwrap();
            Self { d, store, log }
        }
        fn song(&self, id: &str, title: &str, artist: &str, album: &str) {
            self.store.upsert(&Track { id: id.into(), title: title.into(), artist: artist.into(), album: album.into(), duration: 200., source: "Local".into(), ..Track::default() }).unwrap();
        }
        fn songs(&self, n: usize) {
            for i in 0..n {
                self.song(&format!("a{i}"), &format!("Song {i}"), &format!("Artist {}", i % 7), &format!("Album {}", i % 7));
            }
        }
        /// A play, and how long it was heard; less than nothing when nobody measured it.
        fn play(&self, id: &str, at: i64, heard: f64) {
            self.log.execute("INSERT INTO plays VALUES(?1,?2)", params![id, at]).unwrap();
            let mut left = heard;
            let mut t = at as f64;
            while left > 0. {
                let s = left.min(30.);
                t += s;
                left -= s;
                self.log.execute("INSERT INTO listened VALUES(?1,?2,?3)", params![id, t as i64, s]).unwrap();
            }
        }
        fn tell(&self, period: &str, now: i64) -> Recap {
            recap(&self.d, Period::parse(period).unwrap(), &Ask { zone: Zone::fixed(0), now, ..Ask::default() }).unwrap()
        }
    }
    impl Drop for Life {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.d);
        }
    }
    fn at(y: i64, m: i64, d: i64, h: i64) -> i64 {
        days(y, m, d) * DAY + h * 3600
    }
    fn card<'a>(r: &'a Recap, kind: &str) -> Option<&'a Card> {
        r.cards.iter().find(|c| c.kind == kind)
    }

    #[test]
    fn a_share_is_never_said_to_be_more_than_it_is() {
        assert_eq!((percent(1290, 58_120), percent(999, 1000), percent(1000, 1000), percent(0, 0), percent(u32::MAX, u32::MAX)), (2, 99, 100, 0, 100));
    }

    #[test]
    fn the_calendar_is_right_with_leap_years_and_summer_time() {
        assert_eq!((days(1970, 1, 1), days(2024, 2, 29), days(2000, 3, 1)), (0, 19_782, 11_017));
        for d in (-800_000..800_000).step_by(371) {
            let (y, m, dd) = civil(d);
            assert_eq!(days(y, m, dd), d);
        }
        let len = |p: &str| { let (a, b) = Period::parse(p).unwrap().span(&Zone::fixed(3600)); (b - a) / DAY };
        assert_eq!((len("2024"), len("2026"), len("2024-02"), len("2026-02"), len("2026-12")), (366, 365, 29, 28, 31));
        assert_eq!((Period::parse("2026-13"), Period::parse("26"), Period::parse("x"), Period::parse("2026-07").map(Period::name)), (None, None, None, Some("July 2026".into())));
        // Berlin: summer time from 29 March 2026, 01:00 in Greenwich, to 25 October.
        let (on, off) = (at(2026, 3, 29, 1), at(2026, 10, 25, 1));
        let zone = Zone::ask(at(2025, 12, 1, 0), at(2027, 1, 1, 0), |t| if (on..off).contains(&t) { 7200 } else { 3600 });
        assert_eq!(zone.0.len(), 3);
        assert_eq!((zone.east(on - 1), zone.east(on), zone.east(off - 1), zone.east(off)), (3600, 7200, 7200, 3600));
        let (a, b) = Period::parse("2026-03").unwrap().span(&zone);
        assert_eq!((a, b, b - a), (at(2026, 3, 1, 0) - 3600, at(2026, 4, 1, 0) - 7200, 31 * DAY - 3600), "March loses an hour");
        let text = serde_json::to_string(&zone).unwrap();
        assert_eq!(serde_json::from_str::<Zone>(&text).unwrap(), zone);
    }

    #[test]
    fn nobody_and_a_beginner_are_told_the_truth() {
        let l = Life::new("few");
        l.songs(5);
        let r = l.tell("2026", at(2026, 6, 1, 0));
        assert!(r.cards.is_empty() && r.note.contains("Nothing was played in 2026") && r.playlist.is_empty());
        for i in 0..5 {
            l.play(&format!("a{i}"), at(2026, 5, 1 + i, 10), 200.);
        }
        let r = l.tell("2026", at(2026, 6, 1, 0));
        assert_eq!((r.plays, r.enough, r.cards.len(), r.so_far, r.about), (5, false, 1, true, false));
        assert_eq!((r.cards[0].value.as_str(), r.cards[0].line.as_str()), ("16 minutes of music", "5 songs, on 5 days."));
        assert!(recap(&l.d, Period::Year(2027), &Ask { now: at(2026, 6, 1, 0), ..Ask::default() }).is_err());
        assert_eq!(periods(&l.d, &Zone::fixed(0), at(2026, 6, 1, 0)), [(Period::Year(2026), 5), (Period::Month(2026, 5), 5)]);
        // A folder with nothing in it.
        let none = l.d.join("none");
        assert!(recap(&none, Period::Year(2026), &Ask { now: at(2026, 6, 1, 0), ..Ask::default() }).unwrap().cards.is_empty());
        assert!(periods(&none, &Zone::fixed(0), at(2026, 6, 1, 0)).is_empty() && !none.exists());
    }

    #[test]
    fn a_play_counts_only_when_it_was_heard() {
        let l = Life::new("heard");
        l.songs(12);
        l.play("a0", at(2025, 12, 1, 9), 200.);
        let mut t = at(2026, 1, 2, 9);
        for i in 0..10 {
            l.play(&format!("a{i}"), t, 200.);
            t += 201;
        }
        // Passed over after five seconds, forty times: no song of the year.
        for _ in 0..40 {
            l.play("a11", t, 5.);
            t += 6;
        }
        // On repeat for one: one line in the log, twelve times through.
        l.play("a3", t + 90_000, 2400.);
        let r = l.tell("2026", at(2027, 1, 1, 0));
        assert_eq!(r.plays, 22);
        assert!((r.seconds - 4600.).abs() < 1., "{}", r.seconds);
        let songs = card(&r, "songs").unwrap();
        assert_eq!((songs.value.as_str(), songs.songs[0].plays), ("Song 3", 13));
        let row = card(&r, "row").unwrap();
        assert_eq!(row.value, "12 times in a row");
        assert!(row.line.contains("on 3 January"), "{}", row.line);
        assert!(!r.playlist.iter().any(|t| t.id == "a11"));
        assert!(!r.about && !r.so_far && r.note.is_empty());
    }

    #[test]
    fn plays_from_before_listening_was_timed_count_by_the_time_until_the_next() {
        let l = Life::new("old");
        l.songs(12);
        let mut t = at(2026, 1, 2, 9);
        for i in 0..10 {
            l.play(&format!("a{i}"), t, -1.);
            t += 200;
        }
        for _ in 0..20 {
            l.play("a11", t, -1.);
            t += 4;
        }
        l.play("a10", t, -1.);
        // A list with days and no times, and brought in twice.
        for _ in 0..2 {
            for i in 0..5 {
                l.play(&format!("a{i}"), at(2026, 3, 1, 0), -1.);
            }
        }
        let r = l.tell("2026", at(2026, 4, 1, 0));
        assert_eq!(r.plays, 16);
        assert!(r.about && r.cards[0].value.starts_with("About ") && r.facts.last().unwrap().contains("worked out"));
        assert!(r.seconds <= 16. * 200. + 80. + 1., "{}", r.seconds);
        assert!(card(&r, "first").is_none(), "the log began within the year");
        assert!(r.note.contains("since 2 January 2026"));
    }

    #[test]
    fn a_history_brought_in_does_not_count_a_play_twice() {
        let l = Life::new("twice");
        l.songs(12);
        for i in 0..12 {
            let t = at(2026, 2, 1 + i, 20);
            l.play(&format!("a{i}"), t, 200.);
            // The same evening as another service wrote it down.
            l.song(&format!("b{i}"), &format!("Song {i} (Remastered)"), &format!("Artist {}", i % 7), "");
            l.play(&format!("b{i}"), t + 40, -1.);
        }
        let r = l.tell("2026-02", at(2026, 4, 1, 0));
        assert_eq!((r.plays, r.seconds.round()), (12, 2400.));
    }

    #[test]
    fn first_new_and_back_are_said_only_when_the_log_can_tell() {
        let l = Life::new("claims");
        l.songs(20);
        for i in 0..8 {
            l.play(&format!("a{i}"), at(2025, 6, 1, 8 + i), 200.);
        }
        // Known from before the log: the history has one play more than the log.
        l.store.heard(&l.store.get("a10").unwrap().unwrap(), false).unwrap();
        l.play("a9", at(2026, 1, 1, 0) - 60, 200.);
        l.play("a5", at(2026, 1, 1, 0) + 60, 200.);
        for d in 0..9 {
            l.play("a10", at(2026, 2, 1 + d, 12), 200.);
        }
        let log = l.log.execute("DELETE FROM plays WHERE id='a10' AND at=?1", [at(2026, 2, 1, 12)]).unwrap();
        assert_eq!(log, 1);
        for _ in 0..8 {
            l.store.heard(&l.store.get("a10").unwrap().unwrap(), false).unwrap();
        }
        for d in 0..6 {
            l.play("a12", at(2026, 3, 1 + d, 12), 200.);
        }
        for d in 0..4 {
            l.play("a2", at(2026, 5, 1 + d, 12), 200.);
        }
        let r = l.tell("2026", at(2027, 2, 1, 0));
        let first = card(&r, "first").unwrap();
        assert_eq!((first.value.as_str(), first.line.as_str()), ("Song 5", "By Artist 5: the first song of 2026, on 1 January at 00:01."));
        let new = card(&r, "new").unwrap();
        assert_eq!(new.value, "Song 12", "not the one the history knew");
        assert!(new.line.contains("first played here on 1 March, and six times in all"), "{}", new.line);
        let back = card(&r, "back").unwrap();
        assert_eq!(back.play.as_ref().unwrap().title, "Song 2");
        assert!(back.value == "Eleven months apart, then four times in a week" && back.line.contains("came back on 1 May"), "{back:?}");
        // The songs of the year before had nothing before them.
        let r = l.tell("2025", at(2027, 2, 1, 0));
        assert!(card(&r, "first").is_none() && card(&r, "back").is_none());
    }

    #[test]
    fn songs_that_are_gone_or_hidden_are_counted_and_not_shown() {
        let l = Life::new("gone");
        l.songs(12);
        l.store.upsert(&Track { blocked: true, ..l.store.get("a1").unwrap().unwrap() }).unwrap();
        l.play("a0", at(2025, 1, 1, 0), 200.);
        l.play("deleted", at(2026, 1, 1, 3), 200.);
        for i in 0..30 {
            l.play(["deleted", "a1", "a2"][i % 3], at(2026, 1, 2, 0) + i as i64 * 300, 200.);
        }
        for i in 3..12 {
            l.play(&format!("a{i}"), at(2026, 1, 9, i), 200.);
        }
        let ask = Ask { zone: Zone::fixed(0), now: at(2026, 2, 1, 0), blocked: vec!["artist 3".into()], ..Ask::default() };
        let r = recap(&l.d, Period::Month(2026, 1), &ask).unwrap();
        assert_eq!((r.plays, r.gone), (40, 11));
        assert!(card(&r, "first").is_none(), "the first is gone, and the second was not the first");
        assert_eq!(card(&r, "songs").unwrap().value, "Song 2");
        let text = serde_json::to_string(&r).unwrap();
        assert!(!text.contains("\"Song 1\"") && !text.contains("\"Song 3\"") && !text.contains("\"Song 10\"") && !text.contains("deleted"));
    }

    #[test]
    fn days_hours_and_midnights_are_those_of_the_place() {
        let l = Life::new("zone");
        l.songs(12);
        // Five hours west: half past three in Greenwich on 1 February is still January there.
        for d in 0..14 {
            for i in 0..3 {
                l.play(&format!("a{i}"), at(2026, 1, 18 + d, 27) + 1800 + i * 210, 200.);
            }
        }
        let ask = |s| Ask { zone: Zone::fixed(s), now: at(2026, 6, 1, 0), ..Ask::default() };
        let west = recap(&l.d, Period::Month(2026, 1), &ask(-5 * 3600)).unwrap();
        let here = recap(&l.d, Period::Month(2026, 1), &ask(0)).unwrap();
        assert_eq!((west.plays, here.plays), (42, 39));
        let hours = card(&west, "hours").unwrap();
        assert_eq!((hours.value.as_str(), hours.chart.as_ref().unwrap().top), ("The evening", Some(22)));
        assert_eq!(card(&here, "hours").unwrap().value, "The night");
        assert_eq!(card(&here, "night").unwrap().songs[0].plays, 13);
        let streak = card(&west, "streak").unwrap();
        assert_eq!((streak.value.as_str(), streak.line.as_str()), ("14 days", "From 18 January to 31 January there was music every day."));
    }

    #[test]
    fn a_gap_ends_a_streak_and_every_day_is_said_so() {
        let l = Life::new("streak");
        l.songs(3);
        for d in 1..=28 {
            l.play("a0", at(2026, 2, d, 12), 200.);
            if d % 9 != 0 {
                l.play("a1", at(2026, 3, d, 12), 200.);
            }
        }
        let feb = l.tell("2026-02", at(2026, 6, 1, 0));
        assert_eq!(card(&feb, "streak").unwrap().line, "There was music on every single day of the month.");
        let march = l.tell("2026-03", at(2026, 6, 1, 0));
        assert_eq!(card(&march, "streak").unwrap().value, "8 days");
    }

    #[test]
    fn seasons_records_and_ways_come_from_counts() {
        let l = Life::new("year");
        l.songs(70);
        l.play("a69", at(2025, 11, 1, 12), 200.);
        // Whole records in January, one artist in summer.
        for d in 0..12 {
            for i in 0..5 {
                l.play(&format!("a{}", i * 7), at(2026, 1, 5 + d, 6) + i * 210, 200.);
            }
        }
        for d in 0..20 {
            l.play(&format!("a{}", 1 + 7 * (d % 6)), at(2026, 7, 1 + d, 7), 200.);
            l.play(&format!("a{}", 3 + d % 3), at(2026, 7, 1 + d, 8), 200.);
        }
        let r = l.tell("2026", at(2027, 1, 5, 0));
        let s = card(&r, "seasons").unwrap();
        assert_eq!((s.value.as_str(), s.line.as_str()), ("Artist 0 \u{2192} Artist 1", "From Artist 0 in winter to Artist 1 in summer."));
        let ask = Ask { zone: Zone::fixed(0), now: at(2027, 1, 5, 0), south: south("AU"), ..Ask::default() };
        assert_eq!(card(&recap(&l.d, Period::Year(2026), &ask).unwrap(), "seasons").unwrap().line, "From Artist 0 in summer to Artist 1 in winter.");
        let albums = card(&r, "albums").unwrap();
        assert_eq!((albums.value.as_str(), albums.line.as_str()), ("Album 0", "By Artist 0. 5 songs of it, 60 plays in all."));
        let ways: Vec<&str> = card(&r, "ways").unwrap().names.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(ways, ["Early bird", "Album listener", "Explorer"]);
        let chart = r.cards[0].chart.as_ref().unwrap();
        assert_eq!((chart.values.len(), chart.values[0], chart.top), (12, 200., Some(0)));
        assert_eq!(r.playlist.first().map(|t| t.id.as_str()), Some("a0"), "in the order they came up");
        assert_eq!(r.cards.last().unwrap().kind, "end");
    }

    #[test]
    fn a_month_is_told_as_it_was_drawn() {
        let l = Life::new("drawn");
        l.songs(14);
        l.song("glass", "Glass Mirrors", "The Velvet Meadow", "");
        l.play("glass", at(2026, 1, 8, 20), 200.);
        // Passed over at once in May: it is no play in the bars, and yet it was not eleven months.
        l.song("other", "Other", "Somebody", "");
        l.play("other", at(2026, 1, 8, 21), 200.);
        l.play("other", at(2026, 11, 30, 21), 3.);
        for i in 0..9 {
            l.play("glass", at(2026, 12, 9, 12) + i * DAY / 2, 200.);
            l.play("other", at(2026, 12, 9, 13) + i * DAY / 2, 200.);
        }
        // The 20th: two hours after midnight, one in the evening.
        for i in 0..36 {
            l.play(&format!("a{}", i % 14), at(2026, 12, 20, 0) + i * 210, 200.);
        }
        for i in 0..18 {
            l.play(&format!("a{}", i % 14), at(2026, 12, 20, 20) + i * 210, 200.);
        }
        let r = l.tell("2026-12", at(2027, 1, 3, 0));
        let c = &r.cards[0];
        assert_eq!((c.title.as_str(), c.value.as_str(), c.line.as_str(), c.detail.as_str()), ("Your December", "4 hours of music", "The 20th was your longest day.", "Three hours, most of it after midnight."));
        let chart = c.chart.as_ref().unwrap();
        assert_eq!((chart.values.len(), chart.top, chart.values[19]), (31, Some(19), 180.));
        let back = card(&r, "back").unwrap();
        assert_eq!((back.title.as_str(), back.value.as_str()), ("The comeback", "Eleven months apart, then nine times in a week"));
        assert_eq!(back.play.as_ref().map(|t| (t.title.as_str(), t.artist.as_str())), Some(("Glass Mirrors", "The Velvet Meadow")));
        let bars = back.chart.as_ref().unwrap();
        assert_eq!((bars.labels[0].as_str(), bars.labels[11].as_str(), bars.top), ("January", "December", Some(11)));
        assert_eq!(bars.values, [1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 9.]);
        assert!(r.cards.len() <= MONTH && r.cards.last().unwrap().kind == "end");
        assert_eq!(r.cards.iter().position(|c| c.kind == "back"), Some(3), "the fourth, as drawn");
        // A month in the middle of the year looks back over the turn of it.
        assert_eq!(Period::Month(2026, 3).window(), (Period::Month(2025, 4), Period::Month(2026, 3)));
    }

    #[test]
    fn numbers_and_times_are_said_as_a_person_would() {
        assert_eq!((stretch(190), stretch(61), stretch(45), stretch(120)), ("three hours and ten minutes".into(), "an hour and one minute".into(), "forty-five minutes".into(), "two hours".into()));
        assert_eq!([1, 2, 3, 11, 12, 13, 20, 21, 22, 31].map(ordinal).join(" "), "1st 2nd 3rd 11th 12th 13th 20th 21st 22nd 31st");
        assert_eq!((grouped(999), grouped(12_480), counted(1, "song")), ("999".into(), "12,480".into(), "1 song".into()));
    }

    #[test]
    fn it_is_compared_only_with_a_year_that_was_measured() {
        let l = Life::new("compare");
        l.songs(12);
        for d in 0..40 {
            l.play("a1", at(2025, 3, 1, 0) + d * 4000, 200.);
        }
        for d in 0..80 {
            l.play("a2", at(2026, 3, 1, 0) + d * 4000, 200.);
        }
        for d in 0..100 {
            l.play("a2", at(2027, 3, 1, 0) + d * 4000, 200.);
        }
        assert!(!l.tell("2026", at(2028, 1, 1, 0)).facts.iter().any(|f| f.contains("2025")), "2025 was not measured from its beginning");
        let r = l.tell("2027", at(2028, 1, 1, 0));
        assert!(r.facts.iter().any(|f| f == "25% more than in 2026."), "{:?}", r.facts);
        assert!(!l.tell("2027", at(2027, 6, 1, 0)).facts.iter().any(|f| f.contains("than in")), "half a year is not set against a whole one");
    }

    #[test]
    fn a_recap_is_kept_as_a_playlist_without_songs_that_may_not_be() {
        let mut l = Life::new("keep");
        l.songs(3);
        let mut all: Vec<Track> = (0..3).map(|i| l.store.get(&format!("a{i}")).unwrap().unwrap()).collect();
        all.push(Track { id: "tidal:track:1".into(), title: "T".into(), source: "TIDAL".into(), ..Track::default() });
        let (id, left) = keep(&mut l.store, "Your 2026", &all).unwrap();
        assert_eq!((l.store.count_playlist(id), left), (3, 1));
        let (other, _) = keep(&mut l.store, "Your 2026", &all).unwrap();
        let names: Vec<String> = l.store.playlists().unwrap().into_iter().map(|p| p.1).collect();
        assert!(other != id && names == ["Your 2026", "Your 2026 (2)"]);
        assert!(keep(&mut l.store, "x", &all[3..]).is_err());
    }
}
