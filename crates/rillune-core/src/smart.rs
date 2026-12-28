//! Playlists that fill themselves: a few rules, an order and a limit, looked up anew each
//! time, or once and then left as they were. The rules become one question to the library,
//! with everything the listener typed handed over beside it and never inside it.
//!
//! What a rule can ask is what Rillune really keeps. Two things to know:
//! - A play is counted as a song begins, and "last played" is when it was last played or
//!   passed over. Only the diary of what was heard can tell that a song never came to its end.
//! - The library has no genres and no years. For files they are read from their tags, by
//!   `read_tags`, into `facts.sqlite` beside it. Streamed songs have none, and only files
//!   have a day on which they were added.

use crate::{
    download::still_there,
    model::Track,
    recap::{Period, Zone, civil, counted, days},
    recommend::song_key,
    source::{norm, tidal::is_tidal},
    stats::log_path,
    store::Store,
    transfers::{Item, Stage},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, params, types::Value};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

const DAY: i64 = 86_400;
/// No list is longer than a playlist may be.
pub const MOST: usize = 5000;
const RULES: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Artist,
    Album,
    Title,
    Genre,
    Year,
    Source,
    Format,
    Lossless,
    Length,
    Plays,
    Skips,
    LastPlayed,
    Added,
    Liked,
    Downloaded,
    Finished,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Is,
    IsNot,
    Contains,
    ContainsNot,
    Starts,
    /// More or less than `number`; for a day, that long ago.
    More,
    Less,
    /// From `number` to `to`, both counted in.
    Between,
    /// Within this `week`, `month` or `year`, as `text` says.
    This,
    Never,
}

/// One rule: a field, a comparison and a value. The value is `text`, or `number` (a length
/// is in seconds, a time ago in `unit`s), and `yes` or `no` for what is one or the other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub field: Field,
    pub op: Op,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "nought")]
    pub number: f64,
    #[serde(default, skip_serializing_if = "nought")]
    pub to: f64,
    /// `days`, `weeks`, `months` or `years`, for a time ago; days when nothing is said.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
}
fn nought(n: &f64) -> bool {
    *n == 0.
}
impl Rule {
    pub fn text(field: Field, op: Op, text: &str) -> Self {
        Self { field, op, text: text.into(), number: 0., to: 0., unit: String::new() }
    }
    pub fn number(field: Field, op: Op, number: f64) -> Self {
        Self { number, ..Self::text(field, op, "") }
    }
    /// More or less than so many `unit`s ago.
    pub fn ago(field: Field, op: Op, number: f64, unit: &str) -> Self {
        Self { unit: unit.into(), ..Self::number(field, op, number) }
    }
    /// A rule that is a yes or a no.
    pub fn yes(field: Field, yes: bool) -> Self {
        Self::text(field, Op::Is, if yes { "yes" } else { "no" })
    }
    /// The three parts as they stand in a row: `Last played`, `is more than`, `12 months ago`.
    pub fn row(&self) -> [String; 3] {
        let name = FIELDS.iter().find(|f| f.0 == self.field).map_or("", |f| f.1);
        let value = match (takes(self.field), self.op) {
            (_, Op::Never) => String::new(),
            (_, Op::This) | ("text" | "yes", _) => self.text.trim().to_owned(),
            ("seconds", Op::Between) => format!("{} and {}", long(self.number), long(self.to)),
            ("seconds", _) => long(self.number),
            ("ago", _) => format!("{} ago", span(self.number, &self.unit)),
            (_, Op::Between) => format!("{} and {}", self.number, self.to),
            _ => self.number.to_string(),
        };
        [name.into(), word(self.field, self.op).into(), value]
    }
}
fn span(n: f64, unit: &str) -> String {
    let unit = match unit { "weeks" => "week", "months" => "month", "years" => "year", _ => "day" };
    counted(n.max(0.) as u64, unit)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Title,
    Artist,
    Album,
    Added,
    LastPlayed,
    Plays,
    Skips,
    Length,
    Year,
    /// Another order each day, and the same one all day.
    Random,
}

/// A playlist that fills itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Smart {
    /// Given when it is kept.
    pub id: String,
    pub name: String,
    /// Every rule has to hold, or any one of them.
    pub all: bool,
    pub rules: Vec<Rule>,
    pub sort: Sort,
    /// The greatest, newest or last first.
    pub down: bool,
    /// At most so many songs, and at most so many minutes; nought is no limit.
    pub songs: u32,
    pub minutes: u32,
    /// Looked up anew each time. Else it stays as it was when it was kept.
    pub live: bool,
}
impl Default for Smart {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), all: true, rules: Vec::new(), sort: Sort::Title, down: false, songs: 0, minutes: 0, live: true }
    }
}

/// What a field may be asked, for the interface to offer.
#[derive(Clone, Debug, Serialize)]
pub struct Offer {
    pub field: Field,
    pub name: &'static str,
    /// What is to be entered: `text`, `number`, `seconds`, `ago` or `yes`.
    pub takes: &'static str,
    pub ops: Vec<(Op, &'static str)>,
}
const FIELDS: [(Field, &str); 16] = [
    (Field::Artist, "Artist"),
    (Field::Album, "Album"),
    (Field::Title, "Title"),
    (Field::Genre, "Genre"),
    (Field::Year, "Year"),
    (Field::Source, "Source"),
    (Field::Format, "Format"),
    (Field::Lossless, "Lossless"),
    (Field::Length, "Length"),
    (Field::Plays, "Plays"),
    (Field::Skips, "Skips"),
    (Field::LastPlayed, "Last played"),
    (Field::Added, "Added"),
    (Field::Liked, "Liked"),
    (Field::Downloaded, "Downloaded"),
    (Field::Finished, "Heard to the end"),
];
pub fn offers() -> Vec<Offer> {
    FIELDS.into_iter().map(|(field, name)| Offer { field, name, takes: takes(field), ops: ops(field).iter().map(|o| (*o, word(field, *o))).collect() }).collect()
}
/// The orders to offer, each with whether it is turned round.
pub const ORDERS: [(Sort, bool, &str); 17] = [
    (Sort::Title, false, "By title"),
    (Sort::Artist, false, "By artist"),
    (Sort::Album, false, "By album"),
    (Sort::Added, true, "Newest first"),
    (Sort::Added, false, "Oldest first"),
    (Sort::LastPlayed, false, "Longest ago first"),
    (Sort::LastPlayed, true, "Last played first"),
    (Sort::Plays, true, "Most played first"),
    (Sort::Plays, false, "Least played first"),
    (Sort::Skips, true, "Most skipped first"),
    (Sort::Skips, false, "Least skipped first"),
    (Sort::Length, true, "Longest first"),
    (Sort::Length, false, "Shortest first"),
    (Sort::Year, true, "Latest year first"),
    (Sort::Year, false, "Earliest year first"),
    (Sort::Random, false, "Another order each day"),
    (Sort::Title, true, "By title, backwards"),
];
fn takes(field: Field) -> &'static str {
    match field {
        Field::Artist | Field::Album | Field::Title | Field::Genre | Field::Source | Field::Format => "text",
        Field::Year | Field::Plays | Field::Skips => "number",
        Field::Length => "seconds",
        Field::LastPlayed | Field::Added => "ago",
        Field::Lossless | Field::Liked | Field::Downloaded | Field::Finished => "yes",
    }
}
fn ops(field: Field) -> &'static [Op] {
    match field {
        Field::Source | Field::Format => &[Op::Is, Op::IsNot],
        Field::LastPlayed => &[Op::More, Op::Less, Op::This, Op::Never],
        Field::Added => &[Op::More, Op::Less, Op::This],
        Field::Length => &[Op::More, Op::Less, Op::Between],
        _ => match takes(field) {
            "text" => &[Op::Is, Op::IsNot, Op::Contains, Op::ContainsNot, Op::Starts],
            "yes" => &[Op::Is],
            _ => &[Op::Is, Op::IsNot, Op::More, Op::Less, Op::Between],
        },
    }
}
fn word(field: Field, op: Op) -> &'static str {
    match op {
        Op::Is => "is",
        Op::IsNot => "is not",
        Op::Contains => "contains",
        Op::ContainsNot => "does not contain",
        Op::Starts => "begins with",
        Op::More if field == Field::Length => "is over",
        Op::More => "is more than",
        Op::Less if field == Field::Length => "is under",
        Op::Less => "is less than",
        Op::Between => "is between",
        Op::This => "is this",
        Op::Never => "is never",
    }
}

/// Something to put right, or to know. `rule` is the rule it is about.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<usize>,
    pub text: String,
    /// It cannot be used like this; else it can, and may stay empty.
    pub stops: bool,
}
/// What is wrong with it, in words for the listener. `tags` is what `tags_read` says.
pub fn problems(s: &Smart, tags: bool) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut say = |rule: Option<usize>, text: &str, stops: bool| out.push(Problem { rule, text: text.into(), stops });
    if s.name.trim().is_empty() {
        say(None, "Enter a playlist name", true);
    }
    if s.rules.is_empty() && s.songs == 0 && s.minutes == 0 {
        say(None, "Add a rule or a limit, or this is the whole library.", true);
    }
    if s.rules.len() > RULES {
        say(None, "That is more than 30 rules.", true);
    }
    if s.songs as usize > MOST {
        say(None, "A playlist holds at most 5,000 songs.", true);
    }
    for (i, r) in s.rules.iter().enumerate() {
        let at = Some(i);
        if !ops(r.field).contains(&r.op) {
            say(at, "These two do not go together. Choose the condition again.", true);
            continue;
        }
        match (takes(r.field), r.op) {
            (_, Op::This) if !matches!(r.text.as_str(), "week" | "month" | "year") => say(at, "Choose this week, this month or this year.", true),
            (_, Op::This | Op::Never) => {}
            ("yes", _) if !matches!(r.text.as_str(), "yes" | "no") => say(at, "Choose yes or no.", true),
            ("yes", _) => {}
            ("text", _) if r.text.trim().is_empty() => say(at, "Enter some text.", true),
            ("text", _) if r.text.chars().count() > 200 => say(at, "That text is too long.", true),
            ("text", _) => {}
            _ if !r.number.is_finite() || !r.to.is_finite() || r.number < 0. || r.to < 0. || r.number > 1e9 || r.to > 1e9 => say(at, "Enter a number, nought or more.", true),
            (_, Op::Between) if r.to < r.number => say(at, "The first number has to be the smaller one.", true),
            ("number" | "seconds", Op::Less) if r.number == 0. => say(at, "Nothing is less than nought.", true),
            ("ago", _) if !matches!(r.unit.as_str(), "" | "days" | "weeks" | "months" | "years") => say(at, "Choose days, weeks, months or years.", true),
            ("ago", _) if r.number < 1. || r.number.fract() != 0. => say(at, "Enter a whole number, one or more.", true),
            _ => {}
        }
        if matches!(r.field, Field::Genre | Field::Year) && !tags {
            say(at, "Genres and years have not been read from your files yet.", false);
        }
    }
    if s.all {
        for (i, r) in s.rules.iter().enumerate() {
            let other = |o: &Rule| o.field == r.field && takes(r.field) == "yes" && o.text != r.text;
            if s.rules[..i].iter().any(other) {
                say(Some(i), "This rule and one above it cannot both hold.", false);
            }
        }
    }
    out
}

fn list(words: &[String], last: &str) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., end] => format!("{} {last} {end}", rest.join(", ")),
    }
}
fn long(seconds: f64) -> String {
    let s = seconds.round() as u64;
    match (s / 60, s % 60) {
        (0, s) => counted(s, "second"),
        (m, 0) => counted(m, "minute"),
        (m, s) => format!("{m}:{s:02} minutes"),
    }
}
/// What a rule says of a song: of the listener ("have not played for a year"), or, with
/// `false`, of the song itself ("are under 8 minutes").
fn phrase(r: &Rule) -> (bool, String) {
    let t = r.text.trim();
    let yes = |yes: &str, no: &str| if t == "no" { no.to_owned() } else { yes.to_owned() };
    let not = |yes: String, no: String| if r.op == Op::IsNot { no } else { yes };
    let words = |what: &str| match r.op {
        Op::Contains => format!("have \u{201c}{t}\u{201d} in the {what}"),
        Op::ContainsNot => format!("do not have \u{201c}{t}\u{201d} in the {what}"),
        _ => format!("have {} {what} that begins with \u{201c}{t}\u{201d}", if what.starts_with('a') { "an" } else { "a" }),
    };
    let plain = matches!(r.op, Op::Is | Op::IsNot);
    // "a year" for one, and for the twelve months that are one.
    let time = match (r.number as u64, r.unit.as_str()) {
        (12, "months") | (1, "years") => "a year".to_owned(),
        (1, u) => format!("a {}", match u { "weeks" => "week", "months" => "month", _ => "day" }),
        _ => span(r.number, &r.unit),
    };
    let last = time.strip_prefix("a ").unwrap_or(&time);
    let times = |what: &str| {
        let n = |n: f64| match n as u64 { 1 => "once".into(), 2 => "twice".into(), n => counted(n, "time") };
        match r.op {
            Op::Is if r.number == 0. => format!("never {what}"),
            Op::Is => format!("{what} exactly {}", n(r.number)),
            Op::IsNot => format!("have not {what} exactly {}", n(r.number)),
            Op::More if r.number == 0. => format!("{what} at least once"),
            Op::More => format!("{what} more than {}", n(r.number)),
            Op::Less => format!("{what} less than {}", n(r.number)),
            _ => format!("{what} {} to {} times", r.number, r.to),
        }
    };
    let you = matches!(r.field, Field::Plays | Field::Skips | Field::LastPlayed | Field::Liked | Field::Finished);
    let said = match r.field {
        Field::Artist if plain => not(format!("are by {t}"), format!("are not by {t}")),
        Field::Artist => words("artist"),
        Field::Album if plain => not(format!("are on the album \u{201c}{t}\u{201d}"), format!("are not on the album \u{201c}{t}\u{201d}")),
        Field::Album => words("album"),
        Field::Title if plain => not(format!("are called \u{201c}{t}\u{201d}"), format!("are not called \u{201c}{t}\u{201d}")),
        Field::Title => words("title"),
        Field::Genre if plain => not(format!("are {t}"), format!("are not {t}, as far as is known")),
        Field::Genre => words("genre"),
        Field::Year => match r.op {
            Op::Is => format!("are from {}", r.number),
            Op::IsNot => format!("are not from {}, as far as is known", r.number),
            Op::More => format!("are from after {}", r.number),
            Op::Less => format!("are from before {}", r.number),
            _ => format!("are from {} to {}", r.number, r.to),
        },
        Field::Source if t.eq_ignore_ascii_case("local") => not("are files here".into(), "are not files here".into()),
        Field::Source => not(format!("come from {t}"), format!("do not come from {t}")),
        Field::Format => not(format!("are {}", t.to_uppercase()), format!("are not {}", t.to_uppercase())),
        Field::Lossless => yes("are lossless", "are not lossless"),
        Field::Length => match r.op {
            Op::More => format!("are over {}", long(r.number)),
            Op::Less => format!("are under {}", long(r.number)),
            _ => format!("are between {} and {}", long(r.number), long(r.to)),
        },
        Field::Plays => times("played"),
        Field::Skips => times("skipped"),
        Field::LastPlayed => match r.op {
            Op::More => format!("have not played for {time}"),
            Op::Less => format!("played in the last {last}"),
            Op::This => format!("played this {t}"),
            _ => "never played".into(),
        },
        Field::Added => match r.op {
            Op::More => format!("were added more than {time} ago"),
            Op::Less => format!("were added in the last {last}"),
            _ => format!("were added this {t}"),
        },
        Field::Liked => yes("liked", "have not liked"),
        Field::Downloaded => yes("are downloaded", "are not downloaded"),
        Field::Finished => yes("heard to the end", "have not heard to the end"),
    };
    (you, said)
}
/// The rules as a person would say them: "Songs you liked and have not played for a year."
pub fn describe(s: &Smart) -> String {
    let end = if s.all { "and" } else { "or" };
    let part = |you: bool| list(&s.rules.iter().map(phrase).filter(|p| p.0 == you).map(|p| p.1).collect::<Vec<_>>(), end);
    match (part(true).as_str(), part(false).as_str()) {
        ("", "") => "Songs of the library.".into(),
        (you, "") => format!("Songs you {you}."),
        ("", it) => format!("Songs that {it}."),
        (you, it) => format!("Songs you {you}, {end} that {it}."),
    }
}
/// Its order and its limit: "Longest ago first, at most 50 songs."
pub fn describe_order(s: &Smart) -> String {
    let order = match (s.sort, s.down) {
        (Sort::Artist, true) => "By artist, backwards",
        (Sort::Album, true) => "By album, backwards",
        (Sort::Random, _) => "Another order each day",
        (sort, down) => ORDERS.iter().find(|o| o.0 == sort && o.1 == down).map_or("By title", |o| o.2),
    };
    let limit: Vec<String> = [(s.songs, "song"), (s.minutes, "minute")].iter().filter(|(n, _)| *n > 0).map(|(n, w)| counted(u64::from(*n), w)).collect();
    if limit.is_empty() { format!("{order}.") } else { format!("{order}, at most {}.", list(&limit, "and")) }
}
/// Whether it goes on filling itself, in words.
pub fn describe_life(s: &Smart) -> &'static str {
    if s.live { "It fills itself again every time you open it." } else { "It is filled once and stays as it is." }
}

/// The ones to begin with. Each makes sense for any library; how many songs are in one says
/// `fill`.
pub fn ready() -> Vec<Smart> {
    use Field::*;
    let of = |name: &str, rules: Vec<Rule>, sort: Sort, down: bool, songs: u32, minutes: u32| Smart { name: name.into(), rules, sort, down, songs, minutes, ..Smart::default() };
    vec![
        of("Forgotten favourites", vec![Rule::yes(Liked, true), Rule::ago(LastPlayed, Op::More, 12., "months")], Sort::LastPlayed, false, 50, 0),
        of("Not played for a year", vec![Rule::ago(LastPlayed, Op::More, 12., "months")], Sort::Plays, true, 100, 0),
        of("Added this month", vec![Rule::text(Added, Op::This, "month")], Sort::Added, true, 0, 0),
        of("Liked but never finished", vec![Rule::yes(Liked, true), Rule::yes(Finished, false)], Sort::Artist, false, 0, 0),
        of("Never played", vec![Rule::number(LastPlayed, Op::Never, 0.)], Sort::Random, false, 50, 0),
        of("An hour of favourites", vec![Rule::yes(Liked, true)], Sort::Random, false, 0, 60),
        of("Played to pieces", vec![Rule::number(Plays, Op::More, 20.)], Sort::Plays, true, 50, 0),
        of("Skipped more than once", vec![Rule::number(Skips, Op::More, 1.)], Sort::Skips, true, 50, 0),
    ]
}

/// What a lookup goes by, besides the rules.
#[derive(Clone, Debug, Default)]
pub struct Here {
    /// The folder of the library.
    pub data: PathBuf,
    /// The downloads folder.
    pub downloads: PathBuf,
    pub zone: Zone,
    pub now: i64,
    /// Artists the listener has hidden.
    pub blocked: Vec<String>,
}

/// The songs, and how many there would be without the limit.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Filled {
    pub tracks: Vec<Track>,
    /// Beside each song what brought it here, in two or three words: "14 months ago".
    /// Empty when the rules and the order have nothing like it.
    pub why: Vec<String>,
    /// Every song that fits, also those beyond the limit.
    pub matched: usize,
    pub seconds: f64,
}
impl Filled {
    /// `50 of 137 songs`, or `12 songs` when they are all there.
    pub fn count(&self) -> String {
        if self.tracks.len() < self.matched { format!("{} of {}", crate::recap::grouped(self.tracks.len() as u64), counted(self.matched as u64, "song")) } else { counted(self.matched as u64, "song") }
    }
}

/// What is said beside a song: what the order goes by, else the first rule that has a
/// number to it.
#[derive(Clone, Copy, PartialEq)]
enum Why {
    Played,
    Added,
    Plays,
    Skips,
    Length,
    Year,
    Nothing,
}
/// What the reasons beside the songs are about, as a heading over them. Nothing when there are
/// none, and for lengths, which every list has.
pub fn why_of(s: &Smart) -> &'static str {
    match reason(s) {
        _ if !s.live => "",
        Why::Played => "Last played",
        Why::Added => "Added",
        Why::Plays => "Plays",
        Why::Skips => "Skips",
        Why::Year => "Year",
        Why::Length | Why::Nothing => "",
    }
}
fn reason(s: &Smart) -> Why {
    let sort = match s.sort {
        Sort::LastPlayed => Why::Played,
        Sort::Added => Why::Added,
        Sort::Plays => Why::Plays,
        Sort::Skips => Why::Skips,
        Sort::Length => Why::Length,
        Sort::Year => Why::Year,
        _ => Why::Nothing,
    };
    let rule = |r: &Rule| match r.field {
        Field::LastPlayed => Some(Why::Played),
        Field::Added => Some(Why::Added),
        Field::Plays => Some(Why::Plays),
        Field::Skips => Some(Why::Skips),
        Field::Length => Some(Why::Length),
        Field::Year => Some(Why::Year),
        _ => None,
    };
    if sort == Why::Nothing { s.rules.iter().find_map(rule).unwrap_or(sort) } else { sort }
}
/// How long ago a day was, in whole units, as the wall's calendar has it.
fn ago(at: i64, here: &Here) -> String {
    let (a, b) = (here.zone.local(at).div_euclid(DAY), here.zone.local(here.now).div_euclid(DAY));
    let ((y, m, d), (y2, m2, d2)) = (civil(a), civil(b));
    let months = (y2 - y) * 12 + m2 - m - i64::from(d2 < d);
    match (b - a, months) {
        (..=0, _) => "today".into(),
        (1, _) => "yesterday".into(),
        (n, ..=0) => format!("{n} days ago"),
        (_, 1) => "a month ago".into(),
        (_, 12) => "a year ago".into(),
        (_, n @ ..=23) => format!("{n} months ago"),
        (_, n) => format!("{} years ago", n / 12),
    }
}
fn say(why: Why, n: f64, here: &Here) -> String {
    match why {
        Why::Played if n > 0. => ago(n as i64, here),
        Why::Played => "never played".into(),
        Why::Added if n > 0. => ago(n as i64, here),
        Why::Plays => counted(n as u64, "play"),
        Why::Skips => counted(n as u64, "skip"),
        Why::Length if n > 0. => format!("{}:{:02}", n as u64 / 60, n as u64 % 60),
        Why::Year if n > 0. => n.to_string(),
        _ => String::new(),
    }
}

struct Query {
    sql: String,
    values: Vec<Value>,
}
/// Which other tables are there to be asked.
#[derive(Clone, Copy)]
struct Beside {
    tags: bool,
    log: bool,
    /// Since when it is known how long songs were heard.
    timed: Option<i64>,
}

const CODEC: &str = "upper(coalesce(CASE WHEN json_valid(t.data) THEN json_extract(t.data,'$.codec') END,''))";
const DURATION: &str = "coalesce(CASE WHEN json_valid(t.data) THEN json_extract(t.data,'$.duration') END,0)";

/// The rules as one question. The answer has the songs in their order, each with its id,
/// whether it is a file, title, artist, and the number behind its reason.
fn query(s: &Smart, here: &Here, beside: Beside) -> Query {
    let mut values: Vec<Value> = Vec::new();
    let mut put = |v: Value| {
        values.push(v);
        format!("?{}", values.len())
    };
    let mut rules: Vec<(u8, String)> = Vec::new();
    for r in &s.rules {
        let cost = match r.field {
            Field::Artist | Field::Album | Field::Title | Field::Added => 0,
            Field::Plays | Field::Skips | Field::LastPlayed | Field::Genre | Field::Year => 1,
            Field::Finished => 3,
            _ => 2,
        };
        rules.push((cost, condition(r, here, beside, &mut put)));
    }
    // What is quick to look at first.
    if s.all {
        rules.sort_by_key(|r| r.0);
    }
    let why = reason(s);
    let uses = |fields: &[Field], sorts: &[Sort]| s.rules.iter().any(|r| fields.contains(&r.field)) || sorts.contains(&s.sort);
    let mut from = "tracks t".to_owned();
    if uses(&[Field::Plays, Field::Skips, Field::LastPlayed, Field::Finished], &[Sort::Plays, Sort::Skips, Sort::LastPlayed]) || matches!(why, Why::Played | Why::Plays | Why::Skips) {
        from += " LEFT JOIN history h ON h.id=t.id";
    }
    if beside.tags && uses(&[Field::Genre, Field::Year], &[Sort::Year]) {
        from += " LEFT JOIN tags.facts f ON f.id=t.id";
    }
    if let Some(since) = beside.timed.filter(|_| uses(&[Field::Finished], &[])) {
        let since = put(Value::Integer(since));
        from += &format!(
            " LEFT JOIN (SELECT id, total(seconds) heard FROM log.listened GROUP BY id) w ON w.id=t.id\
             \n LEFT JOIN (SELECT id, count(*) n FROM log.plays WHERE at>={since} GROUP BY id) l ON l.id=t.id"
        );
    }
    let year = if beside.tags { "coalesce(f.year,0)" } else { "0" };
    let down = if s.down { " DESC" } else { "" };
    let order = match s.sort {
        Sort::Title => format!("t.title COLLATE NOCASE{down}"),
        Sort::Artist => format!("t.artist COLLATE NOCASE{down}, t.album COLLATE NOCASE, t.title COLLATE NOCASE"),
        Sort::Album => format!("t.album COLLATE NOCASE{down}, t.title COLLATE NOCASE"),
        Sort::Added => format!("t.modified{down}, t.title COLLATE NOCASE"),
        Sort::LastPlayed => format!("coalesce(h.played,0){down}, t.title COLLATE NOCASE"),
        Sort::Plays => format!("coalesce(h.count,0){down}, coalesce(h.played,0) DESC, t.title COLLATE NOCASE"),
        Sort::Skips => format!("coalesce(h.skips,0){down}, t.title COLLATE NOCASE"),
        Sort::Length => format!("{DURATION}{down}, t.title COLLATE NOCASE"),
        // Songs without a year come last either way.
        Sort::Year => format!("{year}=0, {year}{down}, t.album COLLATE NOCASE, t.title COLLATE NOCASE"),
        Sort::Random => {
            // Multiplying by the day's number modulo a prime puts the rows in another order.
            let day = here.zone.local(here.now).div_euclid(DAY);
            let by = put(Value::Integer(fastrand::Rng::with_seed(day as u64).i64(100_000..999_983)));
            format!("(t.rowid % 999983) * {by} % 999983")
        }
    };
    let why = match why {
        // One that was only ever passed over was never played.
        Why::Played => "CASE WHEN coalesce(h.count,0)=0 THEN 0 ELSE h.played END",
        Why::Added => "t.modified",
        Why::Plays => "h.count",
        Why::Skips => "h.skips",
        Why::Length => DURATION,
        Why::Year => year,
        Why::Nothing => "0",
    };
    let rules: Vec<String> = rules.into_iter().map(|r| format!("({})", r.1)).collect();
    let rules = if rules.is_empty() { "1".to_owned() } else { rules.join(if s.all { " AND " } else { " OR " }) };
    let sql = format!("SELECT t.id, t.local, t.title, t.artist, coalesce({why},0) FROM {from}\n WHERE ({rules}) AND CASE WHEN json_valid(t.data) THEN coalesce(json_extract(t.data,'$.blocked'),0) ELSE 1 END=0\n ORDER BY {order}, t.id");
    Query { sql, values }
}

/// A text as it may be written: SQLite only knows that A and a are one, not Ж and ж.
fn spellings(text: &str) -> Vec<String> {
    let mut out = vec![text.to_owned()];
    if !text.is_ascii() {
        let lower = text.to_lowercase();
        let mut start = true;
        let title: String = lower
            .chars()
            .flat_map(|c| {
                let first = std::mem::replace(&mut start, c.is_whitespace());
                if first { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }
            })
            .collect();
        for w in [text.to_uppercase(), title, lower] {
            if !out.contains(&w) {
                out.push(w);
            }
        }
    }
    out
}

fn condition(r: &Rule, here: &Here, beside: Beside, put: &mut dyn FnMut(Value) -> String) -> String {
    let words = |column: &str, put: &mut dyn FnMut(Value) -> String| {
        let not = matches!(r.op, Op::IsNot | Op::ContainsNot);
        let any: Vec<String> = spellings(r.text.trim())
            .into_iter()
            .map(|w| {
                let safe = || w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                match r.op {
                    Op::Is | Op::IsNot => format!("{column}={} COLLATE NOCASE", put(Value::Text(w))),
                    Op::Starts => format!("{column} LIKE {} ESCAPE '\\'", put(Value::Text(format!("{}%", safe())))),
                    _ => format!("{column} LIKE {} ESCAPE '\\'", put(Value::Text(format!("%{}%", safe())))),
                }
            })
            .collect();
        format!("{}({})", if not { "NOT " } else { "" }, any.join(" OR "))
    };
    let number = |column: &str, put: &mut dyn FnMut(Value) -> String| {
        let n = put(Value::Real(r.number));
        match r.op {
            Op::Is => format!("{column}={n}"),
            Op::IsNot => format!("{column}<>{n}"),
            Op::More => format!("{column}>{n}"),
            Op::Less => format!("{column}<{n}"),
            _ => format!("{column} BETWEEN {n} AND {}", put(Value::Real(r.to))),
        }
    };
    let when = |column: &str, put: &mut dyn FnMut(Value) -> String| {
        let from = if r.op == Op::This { begin(&r.text, here) } else { back(r.number, &r.unit, here) };
        format!("{column}>0 AND {column}{}{}", if r.op == Op::More { "<" } else { ">=" }, put(Value::Integer(from.max(1))))
    };
    let yes = |c: String| if r.op == Op::IsNot || takes(r.field) == "yes" && r.text == "no" { format!("NOT ({c})") } else { c };
    match r.field {
        Field::Artist => words("coalesce(t.artist,'')", put).replace("coalesce(t.artist,'')=", "t.artist="),
        Field::Album => words("coalesce(t.album,'')", put).replace("coalesce(t.album,'')=", "t.album="),
        Field::Title => words("coalesce(t.title,'')", put).replace("coalesce(t.title,'')=", "t.title="),
        // What is not known is not Rock, and is not known to be anything else.
        Field::Genre => words(if beside.tags { "coalesce(f.genre,'')" } else { "''" }, put),
        Field::Year if !beside.tags => if r.op == Op::IsNot { "1" } else { "0" }.into(),
        Field::Year if r.op == Op::IsNot => number("coalesce(f.year,0)", put),
        Field::Year => format!("coalesce(f.year,0)>0 AND {}", number("f.year", put)),
        Field::Source if r.text.trim().eq_ignore_ascii_case("local") => yes("t.local=1".into()),
        Field::Source => words("coalesce(CASE WHEN json_valid(t.data) THEN json_extract(t.data,'$.source') END,'')", put),
        Field::Format => {
            let c = format!("{CODEC}={}", put(Value::Text(r.text.trim().to_uppercase())));
            yes(c)
        }
        Field::Lossless => yes(format!("{CODEC} IN ('FLAC','ALAC','WAV','AIFF','AIF','WAVPACK','APE')")),
        Field::Length => format!("{DURATION}>0 AND {}", number(DURATION, put)),
        Field::Plays => number("coalesce(h.count,0)", put),
        Field::Skips => number("coalesce(h.skips,0)", put),
        Field::LastPlayed if r.op == Op::Never => "coalesce(h.count,0)=0".into(),
        // One that was never played was not played long ago either.
        Field::LastPlayed => format!("coalesce(h.count,0)>0 AND {}", when("coalesce(h.played,0)", put)),
        // A streamed song has no such day, and is neither new nor old.
        Field::Added => when("coalesce(t.modified,0)", put),
        Field::Liked => yes("coalesce(CASE WHEN json_valid(t.data) THEN json_extract(t.data,'$.liked') END,0)=1".into()),
        Field::Downloaded => {
            let ids = put(Value::Text(serde_json::to_string(&downloaded(&here.data)).unwrap_or_else(|_| "[]".into())));
            let mut c = format!("t.id IN (SELECT value FROM json_each({ids}))");
            let folder = here.downloads.to_string_lossy();
            if !folder.is_empty() {
                // A path as Windows gives it may begin with \\?\.
                let folder = put(Value::Text(format!("{}{}", folder.trim_start_matches(r"\\?\").trim_end_matches(['/', '\\']), std::path::MAIN_SEPARATOR)));
                let at = "replace(coalesce(CASE WHEN json_valid(t.data) THEN json_extract(t.data,'$.location') END,''),'\\\\?\\','')";
                c += &format!(" OR (t.local=1 AND substr({at},1,length({folder}))={folder} COLLATE NOCASE)");
            }
            yes(c)
        }
        Field::Finished => match (r.text == "no", beside.timed.is_some()) {
            // As much as the song is long, all in all. Never as much: it cannot have ended,
            // unless there were plays from before listening was timed.
            (true, true) => format!("coalesce(h.count,0)=0 OR ({DURATION}>0 AND coalesce(w.heard,0)<0.9*{DURATION} AND coalesce(h.count,0)<=coalesce(l.n,0))"),
            (false, true) => format!("{DURATION}>0 AND coalesce(w.heard,0)>=0.9*{DURATION}"),
            (true, false) => "coalesce(h.count,0)=0".into(),
            (false, false) => "0".into(),
        },
    }
}
/// So long before now, by the calendar: a month before 31 March is the end of February.
fn back(n: f64, unit: &str, here: &Here) -> i64 {
    let n = n.clamp(0., 1e5) as i64;
    let months = match unit { "months" => n, "years" => n * 12, "weeks" => return here.now - n * 7 * DAY, _ => return here.now - n * DAY };
    let local = here.zone.local(here.now);
    let (y, m, d) = civil(local.div_euclid(DAY));
    let month = y * 12 + m - 1 - months;
    let first = |m: i64| days(m.div_euclid(12), m.rem_euclid(12) + 1, 1);
    let day = first(month) + (d - 1).min(first(month + 1) - first(month) - 1);
    here.zone.moment(day * DAY + local.rem_euclid(DAY))
}
fn begin(what: &str, here: &Here) -> i64 {
    match what {
        "week" => {
            let day = here.zone.local(here.now).div_euclid(DAY);
            here.zone.moment((day - (day + 3).rem_euclid(7)) * DAY)
        }
        w => Period::of(here.now, &here.zone, w == "month").span(&here.zone).0,
    }
}
/// The songs whose download is there.
fn downloaded(data: &Path) -> Vec<String> {
    let items: Vec<Item> = std::fs::read(data.join("downloads.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    items.into_iter().filter(|i| i.stage == Stage::Done && i.files.iter().any(|f| still_there(&f.to_string_lossy()))).map(|i| i.track.id).collect()
}

fn open(here: &Here) -> Result<(Connection, Beside)> {
    let c = Connection::open_with_flags(here.data.join("library.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).context("The library cannot be read.")?;
    c.busy_timeout(std::time::Duration::from_secs(2))?;
    let beside = |path: PathBuf, name: &str| path.is_file() && c.execute(&format!("ATTACH DATABASE ?1 AS {name}"), [path.to_string_lossy()]).is_ok();
    let tags = beside(tags_path(&here.data), "tags") && c.prepare("SELECT id, genre, year FROM tags.facts").is_ok();
    let log = beside(log_path(&here.data), "log");
    let timed = if log { c.query_row("SELECT min(at) FROM log.listened", [], |r| r.get(0)).ok().flatten() } else { None };
    Ok((c, Beside { tags, log, timed }))
}

/// Looks the songs up.
pub fn fill(s: &Smart, here: &Here) -> Result<Filled> {
    if let Some(p) = problems(s, true).into_iter().find(|p| p.stops && !(p.rule.is_none() && s.name.trim().is_empty())) {
        bail!(p.text);
    }
    let (c, beside) = open(here)?;
    debug_assert!(beside.log || beside.timed.is_none());
    let q = query(s, here, beside);
    let mut st = c.prepare(&q.sql)?;
    let blocked: HashSet<String> = here.blocked.iter().map(|a| norm(a)).collect();
    let mut seen = HashSet::new();
    let mut fit: Vec<(String, f64)> = Vec::new();
    let mut rows = st.query(rusqlite::params_from_iter(q.values))?;
    while let Some(r) = rows.next()? {
        let word = |i: usize| r.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default();
        let (title, artist) = (word(2), word(3));
        if !blocked.is_empty() && blocked.contains(&norm(&artist)) {
            continue;
        }
        // As everywhere: files are all shown, a streamed recording once.
        if r.get::<_, Option<i64>>(1)? != Some(1) && !seen.insert(song_key(&Track { title, artist, ..Track::default() })) {
            continue;
        }
        fit.push((r.get(0)?, r.get(4)?));
    }
    let mut out = Filled { matched: fit.len(), ..Filled::default() };
    let most = if s.songs == 0 { MOST } else { (s.songs as usize).min(MOST) };
    let room = f64::from(s.minutes) * 60.;
    let mut misses = 0;
    let why = reason(s);
    let mut one = c.prepare("SELECT data FROM tracks WHERE id=?1")?;
    for (id, n) in &fit {
        if out.tracks.len() == most || misses > 60 {
            break;
        }
        let data: String = one.query_row([id], |r| r.get(0))?;
        let Some(track) = crate::store::written(&data) else { continue };
        if s.minutes > 0 {
            // One of unknown length has no place in a list of a known one; of those that are
            // too long for what is left, a shorter one after them may still go in.
            if track.duration <= 0. {
                continue;
            }
            if out.seconds + track.duration > room {
                misses += 1;
                continue;
            }
        }
        out.seconds += track.duration.max(0.);
        out.tracks.push(track);
        out.why.push(say(why, *n, here));
    }
    Ok(out)
}

const KEY: &str = "smart";
fn songs_key(id: &str) -> String {
    format!("smart-{id}")
}
/// One that was kept, or, when a later Rillune made it and it has rules unknown here, its
/// name. Such a one stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Kept {
    Known(Smart),
    Unknown { id: String, name: String },
}
/// Those the listener has made, in the order they were made.
pub fn kept(store: &Store) -> Result<Vec<Kept>> {
    let all: Vec<serde_json::Value> = store.state(KEY)?;
    let word = |v: &serde_json::Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
    Ok(all.into_iter().map(|v| serde_json::from_value(v.clone()).map(Kept::Known).unwrap_or_else(|_| Kept::Unknown { id: word(&v, "id"), name: word(&v, "name") })).collect())
}
/// Keeps one: a new one without an id, else in the place of the one that has it. One that is
/// not live is filled now and stays so; the songs of a service that may only be played are
/// not among them.
pub fn put(store: &Store, mut s: Smart, here: &Here) -> Result<Smart> {
    if let Some(p) = problems(&s, true).into_iter().find(|p| p.stops) {
        bail!(p.text);
    }
    s.name = s.name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    let mut all: Vec<serde_json::Value> = store.state(KEY)?;
    let place = all.iter().position(|v| !s.id.is_empty() && v["id"] == s.id);
    ensure!(place.is_some() || all.len() < 200, "There are 200 of these playlists already.");
    ensure!(!all.iter().enumerate().any(|(i, v)| Some(i) != place && v["name"] == s.name), "There is a playlist with this name already");
    if s.id.is_empty() {
        let next = all.iter().filter_map(|v| v["id"].as_str()?.parse::<u64>().ok()).max().unwrap_or(0) + 1;
        s.id = next.to_string();
    }
    if s.live {
        store.save_state(&songs_key(&s.id), &Vec::<String>::new())?;
    } else {
        let ids: Vec<String> = fill(&s, here)?.tracks.into_iter().filter(|t| !is_tidal(t)).map(|t| t.id).collect();
        store.save_state(&songs_key(&s.id), &ids)?;
    }
    let value = serde_json::to_value(&s)?;
    match place {
        Some(i) => all[i] = value,
        None => all.push(value),
    }
    store.save_state(KEY, &all)?;
    Ok(s)
}
pub fn remove(store: &Store, id: &str) -> Result<()> {
    let mut all: Vec<serde_json::Value> = store.state(KEY)?;
    all.retain(|v| v["id"] != id);
    store.save_state(KEY, &all)?;
    store.save_state(&songs_key(id), &Vec::<String>::new())
}
/// One that was taken away, whole: `give_back` puts it where it was, with the songs it had.
#[derive(Clone, Debug)]
pub struct Gone {
    place: usize,
    value: serde_json::Value,
    songs: Vec<String>,
}
impl Gone {
    pub fn name(&self) -> &str {
        self.value["name"].as_str().unwrap_or_default()
    }
}
/// `remove`, for an interface that offers a way back. None when there is no such one.
pub fn take(store: &Store, id: &str) -> Result<Option<Gone>> {
    let all: Vec<serde_json::Value> = store.state(KEY)?;
    let Some(place) = all.iter().position(|v| v["id"] == id) else { return Ok(None) };
    let gone = Gone { place, value: all[place].clone(), songs: store.state(&songs_key(id))? };
    remove(store, id)?;
    Ok(Some(gone))
}
pub fn give_back(store: &Store, gone: &Gone) -> Result<()> {
    let mut all: Vec<serde_json::Value> = store.state(KEY)?;
    let id = gone.value["id"].as_str().unwrap_or_default();
    ensure!(!all.iter().any(|v| v["id"] == id || v["name"] == gone.value["name"]), "There is a playlist with this name already");
    store.save_state(&songs_key(id), &gone.songs)?;
    all.insert(gone.place.min(all.len()), gone.value.clone());
    store.save_state(KEY, &all)
}
/// The songs of one that was kept: looked up, or as they were. Songs that have gone since
/// are left out.
pub fn songs(store: &Store, s: &Smart, here: &Here) -> Result<Filled> {
    if s.live || s.id.is_empty() {
        return fill(s, here);
    }
    let ids: Vec<String> = store.state(&songs_key(&s.id))?;
    let mut out = Filled { matched: ids.len(), ..Filled::default() };
    for id in &ids {
        if let Some(t) = store.get(id)?.filter(|t| !t.blocked) {
            out.seconds += t.duration.max(0.);
            out.tracks.push(t);
        }
    }
    Ok(out)
}

fn tags_path(data: &Path) -> PathBuf {
    data.join("facts.sqlite")
}
/// Whether genres and years were ever read.
pub fn tags_read(data: &Path) -> bool {
    tags_path(data).is_file()
}
/// Reads genre and year out of the files that are new or have changed since the last time.
/// It takes a while for a large library: on a thread of its own, told how far it is, and
/// stopped at any time, with what was read kept. Says how many files were read.
pub fn read_tags(data: &Path, stop: &dyn Fn() -> bool, told: &mut dyn FnMut(usize, usize)) -> Result<usize> {
    use lofty::{file::TaggedFileExt, tag::Accessor};
    let mut c = Connection::open(tags_path(data))?;
    c.busy_timeout(std::time::Duration::from_secs(3))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
         CREATE TABLE IF NOT EXISTS facts(id TEXT PRIMARY KEY, genre TEXT NOT NULL, year INTEGER NOT NULL, modified INTEGER NOT NULL) WITHOUT ROWID;",
    )?;
    let library = Connection::open_with_flags(data.join("library.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).context("The library cannot be read.")?;
    library.busy_timeout(std::time::Duration::from_secs(3))?;
    let old: std::collections::HashMap<String, i64> = c.prepare("SELECT id, modified FROM facts")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let files: Vec<(String, i64, String)> = library
        .prepare("SELECT id, modified, CASE WHEN json_valid(data) THEN json_extract(data,'$.location') END FROM tracks WHERE local=1")?
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0), r.get::<_, Option<String>>(2)?.unwrap_or_default())))?
        .filter_map(|r| r.ok())
        .filter(|(id, modified, at)| !at.is_empty() && old.get(id) != Some(modified))
        .collect();
    drop(library);
    let mut done = 0;
    for some in files.chunks(200) {
        let mut read = Vec::with_capacity(some.len());
        for (id, modified, at) in some {
            if stop() {
                break;
            }
            // A drive that is not there today is asked again another day.
            if !Path::new(at).is_file() {
                continue;
            }
            let file = lofty::read_from_path(at).ok();
            let tag = file.as_ref().and_then(|f| f.primary_tag().or_else(|| f.first_tag()));
            let genre = tag.and_then(|t| t.genre()).map(|g| g.trim().chars().take(200).collect::<String>()).unwrap_or_default();
            let year = tag.and_then(|t| t.year()).filter(|y| (1000..=9999).contains(y)).unwrap_or(0);
            read.push((id, genre, year, modified));
        }
        let tx = c.transaction()?;
        for (id, genre, year, modified) in &read {
            tx.execute("INSERT INTO facts VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET genre=?2,year=?3,modified=?4", params![id, genre, year, modified])?;
        }
        tx.commit()?;
        done += read.len();
        told(done, files.len());
        if stop() {
            break;
        }
    }
    Ok(done)
}

/// The genre of each song whose file has one, by its id.
pub fn genre_of_each(data: &Path) -> std::collections::HashMap<String, String> {
    let Ok(c) = Connection::open_with_flags(tags_path(data), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return Default::default() };
    c.prepare("SELECT id, genre FROM facts WHERE genre<>''")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .unwrap_or_default()
}
/// What was read, the most frequent first, for the interface to suggest.
pub fn genres(data: &Path) -> Vec<(String, usize)> {
    let Ok(c) = Connection::open_with_flags(tags_path(data), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return Vec::new() };
    c.prepare("SELECT genre, count(*) FROM facts WHERE genre<>'' GROUP BY genre COLLATE NOCASE ORDER BY 2 DESC, 1 LIMIT 300")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)))?.collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::log_play;

    const NOW: i64 = 1_798_113_600; // 24 December 2026, 12:00

    struct Shelf {
        here: Here,
        store: Store,
        own: Connection,
    }
    impl Shelf {
        fn new(name: &str) -> Self {
            let data = std::env::temp_dir().join(format!("rillune-smart-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&data);
            let store = Store::open(&data.join("library.sqlite")).unwrap();
            let own = Connection::open(data.join("library.sqlite")).unwrap();
            let here = Here { downloads: data.join("saved"), data, zone: Zone::fixed(3600), now: NOW, blocked: Vec::new() };
            Self { here, store, own }
        }
        fn song(&self, id: &str, artist: &str, change: impl FnOnce(&mut Track)) {
            let mut t = Track { id: id.into(), title: format!("Song {id}"), artist: artist.into(), source: "Local".into(), location: format!("/m/{id}.flac"), codec: "FLAC".into(), duration: 200., modified: (NOW - 400 * DAY) as u64, ..Track::default() };
            change(&mut t);
            self.store.upsert(&t).unwrap();
        }
        fn played(&self, id: &str, days: i64, count: i64, skips: i64) {
            self.own.execute("INSERT INTO history VALUES(?1,?2,?3,?4)", params![id, NOW - days * DAY, count, skips]).unwrap();
        }
        fn ids(&self, s: &Smart) -> String {
            fill(s, &self.here).unwrap().tracks.into_iter().map(|t| t.id).collect::<Vec<_>>().join(" ")
        }
        fn find(&self, rule: Rule) -> String {
            self.ids(&Smart { name: "x".into(), rules: vec![rule], ..Smart::default() })
        }
    }
    impl Drop for Shelf {
        fn drop(&mut self) {
            let _ = self.own.execute_batch("PRAGMA wal_checkpoint;");
            let _ = std::fs::remove_dir_all(&self.here.data);
        }
    }

    #[test]
    fn a_damaged_song_does_not_take_the_list_with_it() {
        let l = Shelf::new("damaged");
        for id in ["a", "b", "c"] {
            l.song(id, "ABBA", |t| t.liked = true);
        }
        l.own.execute("UPDATE tracks SET data='{\"id\":' WHERE id='b'", []).unwrap();
        l.own.execute("UPDATE tracks SET data=replace(data,'\"duration\":200.0','\"duration\":null') WHERE id='c'", []).unwrap();
        let mut found: Vec<String> = fill(&Smart { name: "x".into(), songs: 50, ..Smart::default() }, &l.here).unwrap().tracks.into_iter().map(|t| t.id).collect();
        found.sort();
        assert_eq!(found, ["a", "c"]);
    }
    #[test]
    fn every_rule_finds_what_it_says_and_nothing_else() {
        let l = Shelf::new("rules");
        l.song("a", "ABBA", |t| { t.album = "Gold 100%".into(); t.liked = true; });
        l.song("b", "Abba Tribute", |t| { t.codec = "MP3".into(); t.duration = 500.; t.modified = NOW as u64 - 5; });
        l.song("c", "\u{416}\u{430}\u{43d}\u{43d}\u{430}", |t| { t.source = "YouTube Music".into(); t.codec = "OPUS".into(); t.modified = 0; t.duration = 0.; });
        l.song("d", "", |t| t.blocked = true);
        l.played("a", 1, 3, 0);
        l.played("b", 500, 25, 4);
        let text = |f, o, t: &str| l.find(Rule::text(f, o, t));
        assert_eq!(text(Field::Artist, Op::Is, "abba"), "a");
        assert_eq!(text(Field::Artist, Op::IsNot, "abba"), "b c");
        assert_eq!(text(Field::Artist, Op::Starts, "abb"), "a b");
        assert_eq!(text(Field::Artist, Op::Contains, "tri"), "b");
        assert_eq!(text(Field::Artist, Op::ContainsNot, "abba"), "c");
        // Another alphabet, in small letters and in large ones.
        assert_eq!(text(Field::Artist, Op::Contains, "\u{436}\u{430}\u{43d}"), "c");
        assert_eq!(text(Field::Artist, Op::Is, "\u{416}\u{410}\u{41d}\u{41d}\u{410}"), "c");
        // What means something to SQL is only a sign here.
        assert_eq!(text(Field::Album, Op::Contains, "0%"), "a");
        assert_eq!(text(Field::Album, Op::Contains, "_"), "");
        assert_eq!(text(Field::Title, Op::Contains, "' OR 1=1 --"), "");
        assert_eq!(text(Field::Title, Op::Is, "song B"), "b");
        assert_eq!((text(Field::Source, Op::Is, "local"), text(Field::Source, Op::IsNot, "Local"), text(Field::Source, Op::Is, "youtube music")), ("a b".into(), "c".into(), "c".into()));
        assert_eq!((text(Field::Format, Op::Is, "mp3"), text(Field::Format, Op::IsNot, "mp3")), ("b".into(), "a c".into()));
        assert_eq!((l.find(Rule::yes(Field::Lossless, true)), l.find(Rule::yes(Field::Lossless, false))), ("a".into(), "b c".into()));
        assert_eq!((l.find(Rule::yes(Field::Liked, true)), l.find(Rule::yes(Field::Liked, false))), ("a".into(), "b c".into()));
        let number = |f, o, n| l.find(Rule::number(f, o, n));
        assert_eq!((number(Field::Length, Op::Less, 480.), number(Field::Length, Op::More, 480.)), ("a".into(), "b".into()), "an unknown length is neither");
        assert_eq!(l.find(Rule { to: 500., ..Rule::number(Field::Length, Op::Between, 200.) }), "a b");
        assert_eq!((number(Field::Plays, Op::Is, 0.), number(Field::Plays, Op::More, 3.), number(Field::Plays, Op::IsNot, 3.)), ("c".into(), "b".into(), "b c".into()));
        assert_eq!((number(Field::Skips, Op::More, 1.), number(Field::Skips, Op::Less, 1.)), ("b".into(), "a c".into()));
        assert_eq!(l.find(Rule::ago(Field::LastPlayed, Op::More, 12., "months")), "b", "never played is not long ago");
        assert_eq!(l.find(Rule::ago(Field::LastPlayed, Op::Less, 2., "days")), "a");
        assert_eq!(l.find(Rule::text(Field::LastPlayed, Op::This, "month")), "a");
        assert_eq!(number(Field::LastPlayed, Op::Never, 0.), "c");
        assert_eq!(l.find(Rule::text(Field::Added, Op::This, "month")), "b");
        assert_eq!(l.find(Rule::ago(Field::Added, Op::More, 1., "years")), "a", "a streamed song has no day");
    }

    #[test]
    fn it_is_filled_as_it_was_drawn() {
        let l = Shelf::new("drawn");
        for i in 0..137 {
            l.song(&format!("s{i:03}"), "The Amber Garden", |t| { t.liked = true; t.title = format!("Signals {i}"); });
            l.played(&format!("s{i:03}"), [430, 400, 367][usize::from(i > 0) + usize::from(i > 2)], 1, 0);
        }
        l.song("long", "Long", |t| { t.liked = true; t.duration = 481.; });
        l.played("long", 900, 1, 0);
        l.song("new", "New", |t| t.liked = true);
        l.played("new", 300, 1, 0);
        let s = Smart {
            name: "Forgotten favourites".into(),
            rules: vec![Rule::yes(Field::Liked, true), Rule::ago(Field::LastPlayed, Op::More, 12., "months"), Rule::number(Field::Length, Op::Less, 480.)],
            sort: Sort::LastPlayed,
            songs: 50,
            ..Smart::default()
        };
        let f = fill(&s, &l.here).unwrap();
        assert_eq!((f.count(), f.tracks.len(), f.why.len(), f.seconds), ("50 of 137 songs".into(), 50, 50, 10_000.));
        assert_eq!(f.why[..4], ["14 months ago", "13 months ago", "13 months ago", "a year ago"]);
        let rows: Vec<String> = s.rules.iter().map(|r| r.row().join("|")).collect();
        assert_eq!(rows, ["Liked|is|yes", "Last played|is more than|12 months ago", "Length|is under|8 minutes"]);
        assert_eq!(describe(&Smart { rules: s.rules[..2].to_vec(), ..s.clone() }), "Songs you liked and have not played for a year.");
        assert_eq!(describe(&s), "Songs you liked and have not played for a year, and that are under 8 minutes.");
        assert_eq!(describe_order(&s), "Longest ago first, at most 50 songs.");
        assert_eq!(describe_life(&s), "It fills itself again every time you open it.");
        assert!(problems(&s, true).is_empty());
    }

    #[test]
    fn all_or_any_order_and_limits() {
        let l = Shelf::new("order");
        for (i, id) in ["a", "b", "c", "d"].into_iter().enumerate() {
            l.song(id, ["Z", "Y", "X", "W"][i], |t| { t.duration = [600., 1000., 200., 0.][i]; t.liked = i % 2 == 0; });
            l.played(id, i as i64, i as i64, 0);
        }
        let of = |s: Smart| l.ids(&Smart { name: "x".into(), ..s });
        let two = vec![Rule::yes(Field::Liked, true), Rule::number(Field::Plays, Op::More, 1.)];
        assert_eq!(of(Smart { rules: two.clone(), ..Smart::default() }), "c");
        assert_eq!(of(Smart { rules: two, all: false, ..Smart::default() }), "a c d");
        assert_eq!(of(Smart { songs: 2, sort: Sort::Artist, ..Smart::default() }), "d c");
        assert_eq!(of(Smart { songs: 9, sort: Sort::Plays, down: true, ..Smart::default() }), "d c b a");
        assert_eq!(of(Smart { songs: 9, sort: Sort::Length, down: true, ..Smart::default() }), "b a c d");
        // Fifteen minutes: the second does not fit, the third does, the last has no length.
        assert_eq!(of(Smart { minutes: 15, ..Smart::default() }), "a c");
        let mixed = Smart { songs: 4, sort: Sort::Random, ..Smart::default() };
        assert_eq!(of(mixed.clone()), of(mixed.clone()), "the same all day");
        let mut days = HashSet::new();
        for d in 0..12 {
            let here = Here { now: NOW + d * DAY, ..l.here.clone() };
            days.insert(fill(&Smart { name: "x".into(), ..mixed.clone() }, &here).unwrap().tracks.into_iter().map(|t| t.id).collect::<String>());
        }
        assert!(days.len() > 3, "and another on other days");
    }

    #[test]
    fn hidden_artists_and_second_uploads_are_not_counted() {
        let mut l = Shelf::new("twice");
        for id in ["y1", "y2"] {
            l.song(id, "Ann", |t| { t.source = "YouTube Music".into(); t.title = "Same".into(); });
        }
        l.song("f", "Ann", |t| t.title = "Same".into());
        l.song("h", "Hidden", |_| {});
        l.here.blocked = vec!["hidden".into()];
        let f = fill(&Smart { name: "x".into(), songs: 10, ..Smart::default() }, &l.here).unwrap();
        assert_eq!((f.matched, f.tracks.len(), f.count()), (2, 2, "2 songs".into()));
    }

    #[test]
    fn never_finished_is_said_only_when_it_is_certain() {
        let l = Shelf::new("finished");
        for id in ["whole", "half", "never", "old"] {
            l.song(id, id, |t| t.liked = true);
        }
        let log = log_path(&l.here.data);
        // Without a diary only a song that was never begun is certain.
        l.played("whole", 3, 1, 0);
        l.played("half", 3, 1, 1);
        l.played("old", 3, 2, 0);
        assert_eq!(l.find(Rule::yes(Field::Finished, false)), "never");
        assert_eq!(l.find(Rule::yes(Field::Finished, true)), "");
        for (id, seconds) in [("whole", 200.), ("half", 90.), ("old", 20.)] {
            log_play(&log, id, NOW - 100);
            crate::stats::log_listened(&log, id, NOW - 100, seconds);
        }
        // "old" was played once more before the diary began, and may have ended then.
        let s = ready().into_iter().find(|s| s.name == "Liked but never finished").unwrap();
        assert_eq!(l.ids(&s), "half never");
        assert_eq!(l.find(Rule::yes(Field::Finished, true)), "whole");
        assert_eq!(describe(&s), "Songs you liked and have not heard to the end.");
    }

    #[test]
    fn downloads_are_the_files_that_are_there() {
        let l = Shelf::new("saved");
        std::fs::create_dir_all(&l.here.downloads).unwrap();
        let file = l.here.downloads.join("x.flac");
        std::fs::write(&file, b"x").unwrap();
        l.song("got", "A", |t| t.source = "YouTube Music".into());
        l.song("lost", "B", |t| t.source = "YouTube Music".into());
        l.song("file", "C", |t| t.location = file.to_string_lossy().into_owned());
        l.song("else", "D", |_| {});
        let item = |id: &str, file: PathBuf, stage| Item { track: Track { id: id.into(), ..Track::default() }, files: vec![file], stage, ..Item::default() };
        let items = vec![item("got", file.clone(), Stage::Done), item("lost", l.here.data.join("gone").join("y.flac"), Stage::Done), item("else", file, Stage::Failed)];
        std::fs::write(l.here.data.join("downloads.json"), serde_json::to_vec(&items).unwrap()).unwrap();
        assert_eq!(l.find(Rule::yes(Field::Downloaded, true)), "file got");
        assert_eq!(l.find(Rule::yes(Field::Downloaded, false)), "else lost");
    }

    #[test]
    fn genres_and_years_come_from_the_files() {
        use lofty::{config::WriteOptions, file::TaggedFileExt, tag::{Accessor, Tag, TagExt, TagType}};
        let l = Shelf::new("tags");
        let mut wav = b"RIFF\x34\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x10\0\0\0".to_vec();
        wav.extend([0; 16]);
        for (id, genre, year) in [("r", "Rock", 1999), ("j", "Free Jazz", 1960), ("n", "", 0)] {
            let path = l.here.data.join(format!("{id}.wav"));
            std::fs::write(&path, &wav).unwrap();
            if year > 0 {
                let mut tag = Tag::new(TagType::Id3v2);
                tag.set_genre(genre.into());
                tag.set_year(year);
                tag.save_to_path(&path, WriteOptions::default()).unwrap();
                assert!(lofty::read_from_path(&path).unwrap().first_tag().is_some());
            }
            l.song(id, id, |t| t.location = path.to_string_lossy().into_owned());
        }
        let jazz = Rule::text(Field::Genre, Op::Contains, "jazz");
        assert_eq!(l.find(jazz.clone()), "", "nothing is known yet, and nothing breaks");
        let s = Smart { name: "x".into(), rules: vec![jazz.clone()], ..Smart::default() };
        assert!(!tags_read(&l.here.data) && problems(&s, false)[0].text.contains("not been read") && !problems(&s, false)[0].stops);
        let mut told = Vec::new();
        assert_eq!(read_tags(&l.here.data, &|| false, &mut |a, b| told.push((a, b))).unwrap(), 3);
        assert_eq!(told, [(3, 3)]);
        assert_eq!(read_tags(&l.here.data, &|| false, &mut |_, _| {}).unwrap(), 0, "each file once");
        assert_eq!(l.find(jazz), "j");
        assert_eq!(l.find(Rule::text(Field::Genre, Op::IsNot, "rock")), "j n");
        assert_eq!(l.find(Rule::number(Field::Year, Op::Less, 1990.)), "j");
        assert_eq!(l.ids(&Smart { songs: 9, sort: Sort::Year, name: "x".into(), ..Smart::default() }), "j r n");
        assert_eq!(genres(&l.here.data), [("Free Jazz".to_owned(), 1), ("Rock".to_owned(), 1)]);
    }

    #[test]
    fn what_is_wrong_is_said_plainly() {
        let with = |r: Rule| Smart { name: "x".into(), rules: vec![r], ..Smart::default() };
        let wrong = |r: Rule| problems(&with(r), true).into_iter().next().filter(|p| p.stops && p.rule == Some(0)).map(|p| p.text).unwrap_or_default();
        assert_eq!(wrong(Rule::text(Field::Artist, Op::Is, "  ")), "Enter some text.");
        assert_eq!(wrong(Rule::text(Field::Liked, Op::Is, "")), "Choose yes or no.");
        assert_eq!(wrong(Rule::text(Field::Liked, Op::Starts, "x")), "These two do not go together. Choose the condition again.");
        assert_eq!(wrong(Rule { to: 1., ..Rule::number(Field::Plays, Op::Between, 5.) }), "The first number has to be the smaller one.");
        assert_eq!(wrong(Rule::number(Field::Plays, Op::More, f64::NAN)), "Enter a number, nought or more.");
        assert_eq!(wrong(Rule::ago(Field::Added, Op::Less, 0.5, "days")), "Enter a whole number, one or more.");
        assert_eq!(wrong(Rule::ago(Field::Added, Op::Less, 2., "eons")), "Choose days, weeks, months or years.");
        assert!(problems(&Smart::default(), true).iter().filter(|p| p.stops).count() == 2, "no name and no rule");
        let both = Smart { rules: vec![Rule::yes(Field::Liked, true), Rule::yes(Field::Liked, false)], ..with(Rule::yes(Field::Liked, true)) };
        assert_eq!(problems(&both, true)[0].text, "This rule and one above it cannot both hold.");
        for o in offers() {
            for (op, word) in &o.ops {
                assert!(!word.is_empty() && *op != Op::Never || o.field == Field::LastPlayed, "{o:?}");
            }
        }
        for s in ready() {
            assert!(problems(&s, true).is_empty() && describe(&s).starts_with("Songs ") && describe(&s).ends_with('.'), "{}", s.name);
        }
        let any = Smart { all: false, rules: vec![Rule::yes(Field::Liked, true), Rule::text(Field::Artist, Op::Is, "Ann"), Rule::number(Field::Plays, Op::More, 2.)], ..Smart::default() };
        assert_eq!(describe(&any), "Songs you liked or played more than twice, or that are by Ann.");
    }

    #[test]
    fn they_are_kept_live_or_as_they_were_and_a_later_one_is_left_alone() {
        let l = Shelf::new("kept");
        l.song("a", "A", |t| t.liked = true);
        l.song("tidal:track:1", "T", |t| { t.liked = true; t.source = "TIDAL".into(); });
        let s = Smart { name: " Mine ".into(), rules: vec![Rule::yes(Field::Liked, true)], ..Smart::default() };
        let live = put(&l.store, s.clone(), &l.here).unwrap();
        assert_eq!((live.id.as_str(), live.name.as_str()), ("1", "Mine"));
        assert!(put(&l.store, s.clone(), &l.here).is_err(), "the name is taken");
        let still = put(&l.store, Smart { name: "Still".into(), live: false, ..s }, &l.here).unwrap();
        l.song("b", "B", |t| t.liked = true);
        let count = |s: &Smart| songs(&l.store, s, &l.here).unwrap().tracks.len();
        assert_eq!((count(&live), count(&still)), (3, 1), "TIDAL's is played, not kept");
        // One made by a later version.
        let mut all: Vec<serde_json::Value> = l.store.state(KEY).unwrap();
        all.push(serde_json::json!({"id": "7", "name": "Later", "rules": [{"field": "smell", "op": "is"}]}));
        l.store.save_state(KEY, &all).unwrap();
        put(&l.store, Smart { name: "Other name".into(), ..live }, &l.here).unwrap();
        let names: Vec<String> = kept(&l.store).unwrap().into_iter().map(|k| match k { Kept::Known(s) => s.name, Kept::Unknown { name, id } => format!("{name} {id}") }).collect();
        assert_eq!(names, ["Other name", "Still", "Later 7"]);
        // Taken away and given back: where it was, with the songs it had.
        let before: Vec<serde_json::Value> = l.store.state(KEY).unwrap();
        let gone = take(&l.store, "2").unwrap().unwrap();
        assert_eq!((gone.name(), count(&still)), ("Still", 0));
        give_back(&l.store, &gone).unwrap();
        assert_eq!((l.store.state::<Vec<serde_json::Value>>(KEY).unwrap() == before, count(&still)), (true, 1));
        assert!(give_back(&l.store, &gone).is_err() && take(&l.store, "99").unwrap().is_none());
        remove(&l.store, "1").unwrap();
        let after: Vec<serde_json::Value> = l.store.state(KEY).unwrap();
        assert_eq!((after.len(), after[1]["rules"][0]["field"].as_str()), (2, Some("smell")));
    }

    #[test]
    fn a_rule_is_written_briefly_and_read_back() {
        let s = Smart { name: "x".into(), rules: vec![Rule::ago(Field::LastPlayed, Op::More, 12., "months"), Rule::yes(Field::Liked, true)], ..Smart::default() };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["rules"], serde_json::json!([{"field": "last_played", "op": "more", "number": 12.0, "unit": "months"}, {"field": "liked", "op": "is", "text": "yes"}]));
        assert_eq!(serde_json::from_value::<Smart>(v).unwrap(), s);
        let brief: Smart = serde_json::from_str(r#"{"name":"y","rules":[{"field":"plays","op":"more","number":3}]}"#).unwrap();
        assert!(brief.all && brief.live && brief.songs == 0);
    }

    #[test]
    fn long_ago_goes_by_the_calendar() {
        let at = |y, m, d| days(y, m, d) * DAY + 12 * 3600;
        let here = |now| Here { zone: Zone::fixed(0), now, ..Here::default() };
        assert_eq!(back(1., "months", &here(at(2026, 3, 31))), at(2026, 2, 28));
        assert_eq!(back(12., "months", &here(at(2024, 2, 29))), at(2023, 2, 28));
        assert_eq!(back(2., "weeks", &here(at(2026, 3, 15))), at(2026, 3, 1));
        let h = here(at(2026, 12, 24));
        assert_eq!([(2026, 12, 24), (2026, 12, 23), (2026, 11, 25), (2026, 11, 24), (2025, 12, 25), (2025, 12, 24), (2025, 10, 24), (2024, 12, 1)].map(|(y, m, d)| ago(at(y, m, d), &h)), ["today", "yesterday", "29 days ago", "a month ago", "11 months ago", "a year ago", "14 months ago", "2 years ago"]);
        // This week began on Monday, the 21st.
        assert_eq!(begin("week", &h), days(2026, 12, 21) * DAY);
    }

    #[test]
    fn an_artist_is_found_by_the_index() {
        let l = Shelf::new("plan");
        l.song("a", "A", |_| {});
        let s = Smart { rules: vec![Rule::text(Field::Artist, Op::Is, "A"), Rule::yes(Field::Liked, true)], ..Smart::default() };
        let (c, beside) = open(&l.here).unwrap();
        let q = query(&s, &l.here, beside);
        let plan: Vec<String> = c.prepare(&format!("EXPLAIN QUERY PLAN {}", q.sql)).unwrap().query_map(rusqlite::params_from_iter(q.values), |r| r.get(3)).unwrap().map(|r| r.unwrap()).collect();
        assert!(plan.iter().any(|p| p.contains("song_artist")), "{plan:?}");
    }
}
