//! What is said of an artist, and their whole work on one line of time: a few sentences from
//! Wikipedia, the facts MusicBrainz keeps (what they are, where and when they began, who is
//! in them) and their albums, EPs and singles, year by year.
//!
//! The artist is found on MusicBrainz: by the service's own page for them where MusicBrainz
//! links it, and otherwise by name; when two artists share a name, the one whose records
//! and songs the page already shows is meant, and when none of them is, nobody is. The
//! article is the one MusicBrainz links to, through Wikidata, in the language asked for
//! where Wikipedia has it and in English where not. MusicBrainz is asked one question a
//! second and forgiven when it is busy; what was found is kept a week on disk, a few
//! artists in memory, and offline only what is kept is shown.
//!
//! Wikipedia's text is CC BY-SA 4.0 and is shown with its article and the licence;
//! MusicBrainz's data is CC0 and is named as the source of the facts.

use crate::{
    musicbrainz::{AGENT, may, turn},
    source::http,
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

/// The licence Wikipedia's words are under, and its name.
pub const LICENCE: &str = "https://creativecommons.org/licenses/by-sa/4.0/";
pub const LICENCE_NAME: &str = "CC BY-SA 4.0";
/// How long what was found is taken as it is, in seconds.
const AGE: i64 = 7 * 86_400;
/// How many artists are kept on disk, and in memory.
const FILES: usize = 300;
const HELD: usize = 32;
/// The largest a kept artist may be, and the most of an article's words and of their work.
const FILE_SIZE: u64 = 256 * 1024;
const WORDS: usize = 1600;
const WORKS: usize = 80;
/// How much of an answer is read, at most.
const ANSWER: usize = 3 * 1024 * 1024;

/// What a record is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Album,
    Ep,
    Single,
}
impl Form {
    pub fn label(self) -> &'static str {
        match self {
            Self::Album => "Album",
            Self::Ep => "EP",
            Self::Single => "Single",
        }
    }
}

/// One record on the line of time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    pub title: String,
    pub year: u16,
    pub form: Form,
    /// The day it came out, as far as it is known: "1991-09-24", "1991".
    pub date: String,
    /// MusicBrainz's release group.
    pub id: String,
}

/// What is known of an artist. Without an `id` nobody was found, which is kept too, so that
/// the same artist is not asked about every time the page opens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// What it was asked as (see [`Ask::key`]).
    pub key: String,
    pub name: String,
    /// MusicBrainz's id of the artist.
    pub id: String,
    /// "Group", "Person", "Orchestra", "Choir", "Character" or "Other".
    pub kind: String,
    /// The year they began (were born, or formed) and ended, as MusicBrainz has them.
    pub begin: String,
    pub end: String,
    pub ended: bool,
    /// Where they began, and the country they are of.
    pub place: String,
    pub country: String,
    /// Those in the group, those who were in it longest first.
    pub members: Vec<String>,
    /// Wikipedia's summary, its language and its article.
    pub text: String,
    pub language: String,
    pub article: String,
    pub works: Vec<Work>,
    /// When it was found, in seconds since 1970.
    pub at: i64,
}

impl About {
    /// Whether there is anything to show: no section at all when not.
    pub fn found(&self) -> bool {
        !self.id.is_empty() && (!self.text.is_empty() || !self.works.is_empty() || !self.facts().is_empty())
    }
    pub fn fresh(&self, now: i64) -> bool {
        (0..AGE).contains(&(now - self.at))
    }
    /// MusicBrainz's page of the artist: where the facts are from.
    pub fn source(&self) -> String {
        if self.id.is_empty() { String::new() } else { format!("https://musicbrainz.org/artist/{}", self.id) }
    }
    /// What they are, where they are from and when: "Group from Aberdeen, United States,
    /// 1987 to 1994", "Person from London, United Kingdom, born 1985".
    pub fn facts(&self) -> String {
        let group = matches!(self.kind.as_str(), "Group" | "Orchestra" | "Choir");
        let what = match self.kind.as_str() {
            "Group" => "Band",
            "Orchestra" => "Orchestra",
            "Choir" => "Choir",
            "Person" => "Artist",
            _ => "",
        };
        let place = match (self.place.as_str(), self.country.as_str()) {
            ("", c) | (c, "") => c.to_owned(),
            (p, c) if p == c => p.to_owned(),
            (p, c) => format!("{p}, {c}"),
        };
        let when = match (self.begin.as_str(), self.end.as_str()) {
            ("", _) => String::new(),
            (b, "") if !group && !self.ended => format!("born {b}"),
            (b, "") if self.ended => format!("from {b}"),
            (b, "") => format!("since {b}"),
            (b, e) => format!("{b} to {e}"),
        };
        let mut line = what.to_owned();
        if !place.is_empty() {
            line = if line.is_empty() { place } else { format!("{line} from {place}") };
        }
        if !when.is_empty() {
            line = if line.is_empty() { capital(&when) } else { format!("{line}, {when}") };
        }
        if line == what { String::new() } else { line }
    }
    /// Who is in the group: "Kurt Cobain, Krist Novoselic, Dave Grohl and 6 more".
    pub fn members_line(&self) -> String {
        const SHOWN: usize = 4;
        let names = &self.members[..self.members.len().min(SHOWN)];
        match self.members.len() {
            0 => String::new(),
            n if n <= SHOWN => and(names),
            n => format!("{} and {} more", names.join(", "), n - SHOWN),
        }
    }
    /// The first sentences of the text, for the page before "More" is pressed; empty when
    /// the whole text is short enough to be shown at once.
    pub fn short(&self) -> String {
        const ABOUT: usize = 260;
        if self.text.chars().count() <= ABOUT + 60 {
            return String::new();
        }
        let mut end = 0;
        for (i, _) in self.text.match_indices(". ") {
            if self.text[..i].chars().count() > ABOUT {
                break;
            }
            end = i + 1;
        }
        if end == 0 {
            // One long sentence: cut at a word.
            let cut: String = self.text.chars().take(ABOUT).collect();
            let at = cut.rfind(' ').unwrap_or(cut.len());
            return format!("{}\u{2026}", cut[..at].trim_end_matches([',', ';', ':', ' ']));
        }
        self.text[..end].to_owned()
    }
}

fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
fn and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a page asks about: the artist's name, the service's id for them if it has one
/// ("UC…" for YouTube Music, "tidal:artist:…"), the titles of their songs and records the
/// page shows, and the language the words are wanted in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub name: String,
    pub service: String,
    pub known: Vec<String>,
    pub language: String,
}
impl Ask {
    pub fn key(&self) -> String {
        format!("{}|{}|{}", language(&self.language), self.service.trim(), plain(&who(&self.name)))
    }
}

/// The language asked for, if it can be one of Wikipedia's; English if not.
fn language(code: &str) -> String {
    let code = code.trim().to_ascii_lowercase();
    let code = code.split(['-', '_']).next().unwrap_or_default();
    if (2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase()) { code.to_owned() } else { "en".into() }
}

/// The artist a credit names first: "Ida Fenn feat. Someone" is Ida Fenn's.
fn who(name: &str) -> String {
    let mut n = name.trim();
    for cut in [" feat. ", " feat ", " ft. ", " featuring ", " Feat. ", " Ft. ", " FEAT. "] {
        if let Some(at) = n.find(cut) {
            n = &n[..at];
        }
    }
    n.split([',', ';']).next().unwrap_or(n).trim().to_owned()
}

/// Letters and digits alone, so that two ways to write a title compare as one; what is in
/// brackets is left out ("Song (Remastered)" is "song").
fn plain(text: &str) -> String {
    let base = text.split(['(', '[']).next().unwrap_or(text);
    let base = if base.trim().is_empty() { text } else { base };
    base.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// A term of a MusicBrainz search, with nothing in it that would end it.
fn term(text: &str) -> String {
    let kept: String = text.chars().map(|c| if c == '"' || c == '\\' || c.is_control() { ' ' } else { c }).take(120).collect();
    format!("\"{}\"", kept.trim())
}

fn year(date: &str) -> u16 {
    date.get(..4).and_then(|y| y.parse().ok()).filter(|y| (1000..=2999).contains(y)).unwrap_or(0)
}

// ------------------------------------------------------------------ reading the answers

/// The artists a search found who go by the name asked for, best first, with MusicBrainz's
/// score.
fn candidates(v: &Value, name: &str) -> Vec<(String, u64)> {
    let want = plain(name);
    if want.is_empty() {
        return Vec::new();
    }
    v["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| {
            let named = |n: &Value| plain(n.as_str().unwrap_or_default()) == want;
            named(&a["name"]) || a["aliases"].as_array().into_iter().flatten().any(|x| named(&x["name"]))
        })
        .filter_map(|a| Some((a["id"].as_str().filter(|id| id.len() == 36)?.to_owned(), a["score"].as_u64().unwrap_or(0))))
        .collect()
}

/// The artist the service's own page is linked to, if it is one alone.
fn linked(v: &Value) -> Option<String> {
    let ids: HashSet<&str> = v["relations"].as_array().into_iter().flatten().filter(|r| r["target-type"] == "artist").filter_map(|r| r["artist"]["id"].as_str()).collect();
    (ids.len() == 1).then(|| ids.into_iter().next().map(str::to_owned)).flatten()
}

/// How many of the titles a page shows are among an artist's records.
fn matches(groups: &[Value], known: &HashSet<String>) -> usize {
    groups.iter().filter_map(|g| g["title"].as_str()).map(plain).filter(|t| !t.is_empty() && known.contains(t)).collect::<HashSet<_>>().len()
}

/// Where the artist's article is: an item of Wikidata, or an article of Wikipedia.
#[derive(Clone, Debug, PartialEq)]
enum Wiki {
    Data(String),
    Pedia { language: String, title: String },
}

/// The facts MusicBrainz keeps of an artist, and where their article is.
fn read_artist(v: &Value) -> (About, Option<Wiki>) {
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    let span = &v["life-span"];
    let mut about = About {
        name: text(&v["name"]),
        id: text(&v["id"]),
        kind: text(&v["type"]),
        begin: span["begin"].as_str().map(|d| d.chars().take(4).collect()).unwrap_or_default(),
        end: span["end"].as_str().map(|d| d.chars().take(4).collect()).unwrap_or_default(),
        ended: span["ended"].as_bool().unwrap_or(false),
        place: text(&v["begin-area"]["name"]),
        country: text(&v["area"]["name"]),
        ..About::default()
    };
    let relations: Vec<&Value> = v["relations"].as_array().into_iter().flatten().collect();
    // Those in the group: who is in it now first, then who was in it longest.
    let now = 1970 + crate::integrations::unix_now() / 31_556_952;
    let last = i64::from(year(&about.end));
    let mut members: Vec<(String, bool, i64)> = Vec::new();
    for r in relations.iter().filter(|r| r["type"] == "member of band" && r["direction"] == "backward") {
        let name = text(&r["artist"]["name"]);
        if name.is_empty() {
            continue;
        }
        let ended = r["ended"].as_bool().unwrap_or(false);
        let from = year(r["begin"].as_str().unwrap_or_default()) as i64;
        let to = match year(r["end"].as_str().unwrap_or_default()) as i64 {
            0 if !ended => now,
            0 => if last > 0 { last } else { from },
            y => y,
        };
        let years = if from > 0 { (to - from).max(0) } else { 0 };
        match members.iter_mut().find(|m| m.0 == name) {
            Some(m) => {
                m.1 |= !ended;
                m.2 = m.2.max(years);
            }
            None => members.push((name, !ended, years)),
        }
    }
    // A stable sort keeps MusicBrainz's order among equals.
    members.sort_by_key(|m| (!m.1, -m.2));
    about.members = members.into_iter().map(|m| m.0).take(40).collect();
    let url = |kind: &str| relations.iter().filter(|r| r["type"] == kind).find_map(|r| r["url"]["resource"].as_str());
    let wiki = url("wikidata")
        .and_then(|u| u.rsplit('/').next())
        .filter(|q| q.starts_with('Q') && q.len() > 1 && q[1..].bytes().all(|b| b.is_ascii_digit()))
        .map(|q| Wiki::Data(q.to_owned()))
        .or_else(|| {
            let u = url::Url::parse(url("wikipedia")?).ok()?;
            let language = u.host_str()?.strip_suffix(".wikipedia.org")?.to_owned();
            let title = u.path().strip_prefix("/wiki/")?;
            let title = percent(title);
            (!title.is_empty()).then_some(Wiki::Pedia { language, title })
        });
    (about, wiki)
}

/// "%C3%A9" as "é".
fn percent(text: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", text.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default()
}

/// The albums, EPs and singles of the artist's own, each once, oldest first. Collections,
/// live records, remixes and the like are left out, and so is what has no year.
fn read_works(groups: &[Value]) -> Vec<Work> {
    let mut works: Vec<Work> = Vec::new();
    for g in groups {
        let form = match g["primary-type"].as_str() {
            Some("Album") => Form::Album,
            Some("EP") => Form::Ep,
            Some("Single") => Form::Single,
            _ => continue,
        };
        if g["secondary-types"].as_array().is_some_and(|s| !s.is_empty()) {
            continue;
        }
        let date = g["first-release-date"].as_str().unwrap_or_default().to_owned();
        let title = g["title"].as_str().unwrap_or_default().trim().to_owned();
        let y = year(&date);
        if y == 0 || plain(&title).is_empty() {
            continue;
        }
        let w = Work { title, year: y, form, date, id: g["id"].as_str().unwrap_or_default().to_owned() };
        match works.iter_mut().find(|o| o.form == w.form && plain(&o.title) == plain(&w.title)) {
            Some(o) if w.date < o.date => *o = w,
            Some(_) => {}
            None => works.push(w),
        }
    }
    works.sort_by(|a, b| a.date.cmp(&b.date).then(a.form.cmp(&b.form)));
    works
}

/// What a single is named after: "Candy / Molly's Lips" after "Candy".
fn song_of(single: &str) -> String {
    plain(single.split(" / ").next().unwrap_or(single))
}

/// The songs on the artist's albums, with the year each album came out: from a search for
/// their singles' songs on albums.
fn read_held(v: &Value) -> Vec<(String, u16)> {
    let mut held = Vec::new();
    for r in v["recordings"].as_array().into_iter().flatten() {
        let title = plain(r["title"].as_str().unwrap_or_default());
        for release in r["releases"].as_array().into_iter().flatten() {
            let group = &release["release-group"];
            let own = group["primary-type"] == "Album" && group["secondary-types"].as_array().is_none_or(Vec::is_empty);
            let y = year(release["date"].as_str().unwrap_or_default());
            if own && release["status"] == "Official" && y > 0 {
                held.push((title.clone(), y));
            }
        }
    }
    held
}

/// Leaves out the singles an album holds: a song on an album that came out before the
/// single or up to a year after it, or an album of the single's name; and a single given
/// again later. An album that gives a song again years later, in a deluxe edition, does not
/// hold a single of before it.
fn drop_held(works: &mut Vec<Work>, held: &[(String, u16)]) {
    let albums: Vec<(String, u16)> = works.iter().filter(|w| w.form != Form::Single).map(|w| (plain(&w.title), w.year)).collect();
    let on = |song: &str, y: u16, (t, at): &(String, u16)| t == song && *at <= y + 1;
    let mut seen = HashSet::new();
    works.retain(|w| {
        let song = song_of(&w.title);
        w.form != Form::Single || (seen.insert(song.clone()) && !held.iter().chain(&albums).any(|h| on(&song, w.year, h)))
    });
}

/// Too many records for one line: the albums and EPs all, and the latest singles.
fn trim(works: &mut Vec<Work>) {
    let mut singles = works.iter().filter(|w| w.form == Form::Single).count();
    let mut over = works.len().saturating_sub(WORKS);
    works.retain(|w| {
        if over > 0 && w.form == Form::Single && singles > 0 {
            over -= 1;
            singles -= 1;
            return false;
        }
        true
    });
}

/// The article's title in the language asked for, or in English.
fn sitelink(v: &Value, item: &str, language: &str) -> Option<(String, String)> {
    let links = &v["entities"][item]["sitelinks"];
    [language, "en"].into_iter().find_map(|l| links[format!("{l}wiki")]["title"].as_str().filter(|t| !t.is_empty()).map(|t| (l.to_owned(), t.to_owned())))
}

/// Wikipedia's summary of an article and its address; nothing for a page that only lists
/// what a name may mean.
fn read_summary(v: &Value) -> Option<(String, String)> {
    if v["type"].as_str() != Some("standard") {
        return None;
    }
    let text = v["extract"].as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() < 20 {
        return None;
    }
    let text = if text.chars().count() > WORDS {
        let cut: String = text.chars().take(WORDS).collect();
        let end = cut.rfind(". ").map_or(cut.len(), |i| i + 1);
        cut[..end].to_owned()
    } else {
        text
    };
    let page = v["content_urls"]["desktop"]["page"].as_str().filter(|u| u.starts_with("https://")).unwrap_or_default().to_owned();
    Some((text, page))
}

// ------------------------------------------------------------------ asking

/// An answer of MusicBrainz, waiting for its turn and a little longer when it is busy;
/// nothing when it does not know what was asked.
fn brainz(path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
    let mut url = url::Url::parse(&format!("https://musicbrainz.org/ws/2/{path}"))?;
    url.query_pairs_mut().extend_pairs(query).append_pair("fmt", "json");
    for wait in [0, 2, 5, 10, 15] {
        std::thread::sleep(Duration::from_secs(wait));
        turn();
        let answer = http::client().get(url.clone()).header("User-Agent", AGENT).header("Accept", "application/json").send()?;
        match answer.status().as_u16() {
            404 => return Ok(None),
            429 | 502 | 503 | 504 => continue,
            _ => return Ok(Some(serde_json::from_slice(&http::body(answer.error_for_status()?, ANSWER)?)?)),
        }
    }
    bail!("MusicBrainz is busy")
}

/// An answer of Wikipedia or Wikidata.
fn wiki(url: url::Url) -> Result<Option<Value>> {
    let answer = http::client().get(url).header("User-Agent", AGENT).header("Accept", "application/json").send()?;
    if answer.status().as_u16() == 404 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&http::body(answer.error_for_status()?, ANSWER)?)?))
}

/// The address MusicBrainz would keep for the service's page of an artist.
fn service_page(id: &str) -> Option<String> {
    let id = id.trim();
    if let Some(n) = id.strip_prefix("tidal:artist:").filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        return Some(format!("https://tidal.com/artist/{n}"));
    }
    (id.starts_with("UC") && id.len() == 24 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| format!("https://music.youtube.com/channel/{id}"))
}

/// Every record of an artist (two pages of them at most).
fn groups(id: &str) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    for offset in ["0", "100"] {
        let v = brainz("release-group", &[("artist", id), ("type", "album|ep|single"), ("release-group-status", "website-default"), ("limit", "100"), ("offset", offset)])?.unwrap_or_default();
        let page = v["release-groups"].as_array().cloned().unwrap_or_default();
        let total = v["release-group-count"].as_u64().unwrap_or(0) as usize;
        let short = page.len() < 100;
        all.extend(page);
        if short || all.len() >= total {
            break;
        }
    }
    Ok(all)
}

/// Which of those found by name is meant, and their records if they were asked for on the way.
fn pick(found: &[(String, u64)], known: &[String], mut records: impl FnMut(&str) -> Result<Vec<Value>>) -> Result<Option<(String, Option<Vec<Value>>)>> {
    match found {
        [] => return Ok(None),
        [one] => return Ok(Some((one.0.clone(), None))),
        _ => {}
    }
    let known: HashSet<String> = known.iter().map(|t| plain(t)).filter(|t| t.chars().count() >= 2).collect();
    if known.is_empty() {
        // Nothing to tell them apart by: only one far better known than the next.
        return Ok((found[0].1 >= found[1].1 + 15).then(|| (found[0].0.clone(), None)));
    }
    for (id, _) in found.iter().take(3) {
        let g = records(id)?;
        if matches(&g, &known) > 0 {
            return Ok(Some((id.clone(), Some(g))));
        }
    }
    Ok(None)
}

/// The singles' songs that are on albums, asked twelve at a time, two pages of each at
/// most. Live records and demos are not asked about: they hold other recordings.
fn held(id: &str, works: &[Work]) -> Vec<(String, u16)> {
    let mut songs: Vec<String> = Vec::new();
    for w in works.iter().filter(|w| w.form == Form::Single) {
        let s = w.title.split(" / ").next().unwrap_or(&w.title).trim().to_owned();
        if !songs.iter().any(|o| plain(o) == plain(&s)) {
            songs.push(s);
        }
    }
    let mut held = Vec::new();
    for part in songs.chunks(12).take(4) {
        let titles: Vec<String> = part.iter().map(|s| format!("recording:{}", term(s))).collect();
        let q = format!("arid:{id} AND status:official AND primarytype:album AND NOT secondarytype:live AND NOT secondarytype:demo AND ({})", titles.join(" OR "));
        for offset in ["0", "100"] {
            match brainz("recording", &[("query", &q), ("limit", "100"), ("offset", offset)]) {
                Ok(Some(v)) => {
                    held.extend(read_held(&v));
                    if v["count"].as_u64().unwrap_or(0) <= 100 {
                        break;
                    }
                }
                // Busy: the singles stay on the line.
                _ => return held,
            }
        }
    }
    held
}

/// Wikipedia's summary for the artist, in the language asked for or in English.
fn article(at: &Wiki, language: &str) -> Result<Option<(String, String, String)>> {
    let (lang, title) = match at {
        Wiki::Data(item) => {
            let sites = format!("{language}wiki|enwiki");
            let mut url = url::Url::parse("https://www.wikidata.org/w/api.php")?;
            url.query_pairs_mut().extend_pairs([("action", "wbgetentities"), ("ids", item), ("props", "sitelinks"), ("sitefilter", &sites), ("format", "json")]);
            match wiki(url)?.and_then(|v| sitelink(&v, item, language)) {
                Some(found) => found,
                None => return Ok(None),
            }
        }
        Wiki::Pedia { language, title } => (language.clone(), title.clone()),
    };
    let mut url = url::Url::parse(&format!("https://{lang}.wikipedia.org/api/rest_v1/page/summary/"))?;
    url.path_segments_mut().map_err(|()| anyhow::anyhow!("no path"))?.pop_if_empty().push(&title.replace(' ', "_"));
    Ok(wiki(url)?.as_ref().and_then(read_summary).map(|(text, page)| (text, page, lang)))
}

/// Asks MusicBrainz and Wikipedia about an artist and keeps what was found, or that nothing
/// was. Takes some seconds: never on a page's own thread.
pub fn find(dir: &Path, ask: &Ask) -> Result<About> {
    if !may() {
        bail!("Nothing is asked of MusicBrainz here");
    }
    let name = who(&ask.name);
    let nobody = About { key: ask.key(), at: crate::integrations::unix_now(), ..About::default() };
    if plain(&name).is_empty() {
        return Ok(nobody);
    }
    let mut chosen = None;
    if let Some(page) = service_page(&ask.service) {
        chosen = brainz("url", &[("resource", &page), ("inc", "artist-rels")])?.as_ref().and_then(linked).map(|id| (id, None));
    }
    if chosen.is_none() {
        let v = brainz("artist", &[("query", &format!("artist:{}", term(&name))), ("limit", "10")])?.unwrap_or_default();
        chosen = pick(&candidates(&v, &name), &ask.known, groups)?;
    }
    let Some((id, records)) = chosen else { return keep(dir, nobody) };
    let Some(v) = brainz(&format!("artist/{id}"), &[("inc", "url-rels+artist-rels")])? else { return keep(dir, nobody) };
    let (mut about, at) = read_artist(&v);
    let records = match records {
        Some(r) => r,
        None => groups(&id)?,
    };
    let mut works = read_works(&records);
    if works.iter().any(|w| w.form == Form::Single) {
        let on_albums = held(&id, &works);
        drop_held(&mut works, &on_albums);
    }
    trim(&mut works);
    about.works = works;
    let language = language(&ask.language);
    // Without Wikipedia the facts and the records are still worth keeping.
    if let Some(at) = at
        && let Ok(Some((text, page, lang))) = article(&at, &language)
    {
        (about.text, about.article, about.language) = (text, page, lang);
    }
    about.key = nobody.key;
    about.at = nobody.at;
    keep(dir, about)
}

/// What is kept of an artist, fresh or not, or what was found now: the page calls this
/// away from its own thread and shows what it gives. Offline only what is kept.
pub fn look(dir: &Path, ask: &Ask, offline: bool) -> Option<About> {
    let old = kept(dir, ask);
    if offline || old.as_ref().is_some_and(|a| a.fresh(crate::integrations::unix_now())) {
        return old;
    }
    find(dir, ask).ok().or(old)
}

// ------------------------------------------------------------------ keeping

static MEMORY: Mutex<Vec<About>> = Mutex::new(Vec::new());

fn remember(about: &About) {
    let mut m = MEMORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    m.retain(|a| a.key != about.key);
    m.push(about.clone());
    if m.len() > HELD {
        let over = m.len() - HELD;
        m.drain(..over);
    }
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("artists")
}
fn file(dir: &Path, key: &str) -> PathBuf {
    // FNV-1a: the same name for the same key on every run.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    folder(dir).join(format!("{hash:016x}.json"))
}

/// What is kept of an artist, from memory or from disk, however old. Quick: a page may ask
/// on its own thread.
pub fn kept(dir: &Path, ask: &Ask) -> Option<About> {
    let key = ask.key();
    {
        let mut m = MEMORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(at) = m.iter().position(|a| a.key == key) {
            let a = m.remove(at);
            m.push(a.clone());
            return Some(a);
        }
    }
    let path = file(dir, &key);
    if std::fs::metadata(&path).ok()?.len() > FILE_SIZE {
        return None;
    }
    let about: About = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (about.key == key).then(|| {
        remember(&about);
        about
    })
}

/// Keeps what was found, and lets the oldest go when there are too many.
fn keep(dir: &Path, about: About) -> Result<About> {
    remember(&about);
    let path = file(dir, &about.key);
    let data = serde_json::to_vec(&about)?;
    if data.len() as u64 <= FILE_SIZE {
        std::fs::create_dir_all(folder(dir))?;
        let part = path.with_extension("part");
        std::fs::write(&part, data)?;
        std::fs::rename(&part, &path)?;
        prune(&folder(dir), FILES);
    }
    Ok(about)
}

fn prune(folder: &Path, most: usize) {
    let Ok(read) = std::fs::read_dir(folder) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = read
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() <= most {
        return;
    }
    files.sort();
    // A few more than needed, so that every new one does not walk the folder again.
    let over = files.len() - most + most / 10;
    for (_, path) in files.into_iter().take(over) {
        let _ = std::fs::remove_file(path);
    }
}

/// The records on the line, as one year after another: which titles each year has.
pub fn years(works: &[Work]) -> Vec<(u16, Vec<&Work>)> {
    let mut by: HashMap<u16, Vec<&Work>> = HashMap::new();
    for w in works {
        by.entry(w.year).or_default().push(w);
    }
    let mut list: Vec<(u16, Vec<&Work>)> = by.into_iter().collect();
    list.sort_by_key(|(y, _)| *y);
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A search for "Lantern Bay": two artists of the name, one a band, and one of another.
    fn search() -> Value {
        json!({"artists": [
            {"id": "aaaaaaaa-0000-0000-0000-000000000001", "name": "Lantern Bay", "score": 100, "type": "Group"},
            {"id": "aaaaaaaa-0000-0000-0000-000000000002", "name": "Lantern Bay", "score": 74, "type": "Person"},
            {"id": "aaaaaaaa-0000-0000-0000-000000000003", "name": "Lantern Bay Orchestra", "score": 70},
            {"id": "aaaaaaaa-0000-0000-0000-000000000004", "name": "L. Bay", "score": 60, "aliases": [{"name": "Lantern Bay"}]},
        ]})
    }
    fn group(title: &str, kind: &str, more: &[&str], date: &str) -> Value {
        json!({"id": format!("rg-{}", plain(title)), "title": title, "primary-type": kind, "secondary-types": more, "first-release-date": date})
    }
    /// The band's records, as MusicBrainz lists them.
    fn records() -> Vec<Value> {
        vec![
            group("Harbour Lights", "Album", &[], "2009-03-02"),
            group("Paper Moon", "Single", &[], "2008-11"),
            group("Paper Moon", "Single", &[], "2008-10-20"),
            group("Salt", "Single", &[], "2011-05-01"),
            group("Greatest Tides", "Album", &["Compilation"], "2015"),
            group("Live at the Pier", "Album", &["Live"], "2012"),
            group("Undated", "EP", &[], ""),
            group("Driftwood", "EP", &[], "2007-06"),
            group("Low Water", "Album", &[], "2012-09-14"),
            group("Low Water", "Single", &[], "2012-08"),
            group("Northbound / Southbound", "Single", &[], "2016-02-01"),
            group("Northbound / Paper Moon", "Single", &[], "2021-02-01"),
            group("Paper Moon / Salt", "Single", &[], "2020-02-01"),
            group("Paper Moon (Remixes)", "Single", &["Remix"], "2009"),
        ]
    }

    #[test]
    fn those_of_the_name_are_found_and_no_others() {
        let c = candidates(&search(), "Lantern Bay");
        let ids: Vec<&str> = c.iter().map(|(id, _)| &id[id.len() - 1..]).collect();
        assert_eq!(ids, ["1", "2", "4"], "an alias counts, another name does not");
        assert_eq!(c[0].1, 100);
        assert!(candidates(&search(), "  ").is_empty());
        assert!(candidates(&json!({}), "Lantern Bay").is_empty());
    }

    #[test]
    fn two_of_one_name_are_told_apart_by_what_the_page_shows() {
        let found = vec![("one".to_owned(), 100), ("two".to_owned(), 100)];
        let theirs = |id: &str| -> Result<Vec<Value>> { Ok(if id == "two" { records() } else { vec![group("Other Things", "Album", &[], "1999")] }) };
        let (id, kept) = pick(&found, &["Low Water (Deluxe)".into(), "A song".into()], theirs).unwrap().unwrap();
        assert_eq!(id, "two");
        assert_eq!(kept.unwrap().len(), records().len(), "their records are not asked for twice");
        assert!(pick(&found, &["Nothing Of Theirs".into()], theirs).unwrap().is_none(), "nobody rather than the wrong one");
        assert!(pick(&found, &[], theirs).unwrap().is_none(), "two as well known: nobody");
        let clear = vec![("one".to_owned(), 100), ("two".to_owned(), 75)];
        assert_eq!(pick(&clear, &[], theirs).unwrap().unwrap().0, "one", "one far better known");
        let alone = vec![("one".to_owned(), 90)];
        assert_eq!(pick(&alone, &["Nothing Of Theirs".into()], |_| -> Result<Vec<Value>> { unreachable!() }).unwrap().unwrap().0, "one");
        assert!(pick(&[], &[], theirs).unwrap().is_none());
    }

    #[test]
    fn the_service_page_names_one_artist() {
        let v = json!({"resource": "https://tidal.com/artist/123", "relations": [
            {"target-type": "artist", "type": "streaming", "artist": {"id": "aaaaaaaa-0000-0000-0000-000000000001", "name": "Lantern Bay"}}]});
        assert_eq!(linked(&v).as_deref(), Some("aaaaaaaa-0000-0000-0000-000000000001"));
        assert_eq!(linked(&json!({"relations": []})), None);
        assert_eq!(service_page("tidal:artist:123").as_deref(), Some("https://tidal.com/artist/123"));
        assert_eq!(service_page("UCabcdefghijklmnopqrstuv").as_deref(), Some("https://music.youtube.com/channel/UCabcdefghijklmnopqrstuv"));
        assert_eq!(service_page("tidal:album:5"), None);
        assert_eq!(service_page("MPREb_x"), None);
        assert_eq!(service_page(""), None);
    }

    /// The band's entry: who is in it, where it began, and its links.
    fn artist() -> Value {
        json!({
            "id": "aaaaaaaa-0000-0000-0000-000000000001", "name": "Lantern Bay", "type": "Group",
            "life-span": {"begin": "2005-04", "end": "2019-12-31", "ended": true},
            "begin-area": {"name": "Portwick"}, "area": {"name": "Wales"},
            "relations": [
                {"type": "member of band", "direction": "backward", "target-type": "artist", "begin": "2010", "end": "2011", "ended": true, "artist": {"name": "Ben Short"}},
                {"type": "member of band", "direction": "backward", "target-type": "artist", "begin": "2005", "ended": true, "artist": {"name": "Ada Long"}},
                {"type": "member of band", "direction": "backward", "target-type": "artist", "begin": "2005", "ended": true, "artist": {"name": "Ada Long"}, "attributes": ["lead vocals"]},
                {"type": "member of band", "direction": "backward", "target-type": "artist", "begin": "2008", "end": "2019", "ended": true, "artist": {"name": "Cy Mid"}},
                {"type": "tribute", "direction": "backward", "target-type": "artist", "artist": {"name": "Lantern Bay Tribute"}},
                {"type": "member of band", "direction": "forward", "target-type": "artist", "artist": {"name": "Some Supergroup"}},
                {"type": "wikidata", "target-type": "url", "url": {"resource": "https://www.wikidata.org/wiki/Q123"}},
                {"type": "free streaming", "target-type": "url", "url": {"resource": "https://tidal.com/artist/123"}}
            ]
        })
    }

    #[test]
    fn the_facts_are_read_from_the_entry() {
        let (a, wiki) = read_artist(&artist());
        assert_eq!((a.name.as_str(), a.kind.as_str(), a.begin.as_str(), a.end.as_str(), a.ended), ("Lantern Bay", "Group", "2005", "2019", true));
        assert_eq!(a.members, ["Ada Long", "Cy Mid", "Ben Short"], "who was in it longest first, each once; tributes and their own groups are not members");
        assert_eq!(a.facts(), "Band from Portwick, Wales, 2005 to 2019");
        assert_eq!(a.members_line(), "Ada Long, Cy Mid and Ben Short");
        assert_eq!(a.source(), "https://musicbrainz.org/artist/aaaaaaaa-0000-0000-0000-000000000001");
        assert_eq!(wiki, Some(Wiki::Data("Q123".into())));
        // An older entry links the article itself.
        let old = json!({"id": "x", "relations": [{"type": "wikipedia", "url": {"resource": "https://de.wikipedia.org/wiki/Lantern_Bay_%28Band%29"}}]});
        assert_eq!(read_artist(&old).1, Some(Wiki::Pedia { language: "de".into(), title: "Lantern_Bay_(Band)".into() }));
        let person = About { kind: "Person".into(), begin: "1985".into(), place: "London".into(), country: "United Kingdom".into(), ..About::default() };
        assert_eq!(person.facts(), "Artist from London, United Kingdom, born 1985");
        let many = About { members: (1..=7).map(|i| format!("M{i}")).collect(), ..About::default() };
        assert_eq!(many.members_line(), "M1, M2, M3, M4 and 3 more");
        assert_eq!(About::default().facts(), "");
        assert_eq!(About { kind: "Group".into(), ..About::default() }.facts(), "", "a word alone says nothing");
    }

    #[test]
    fn the_line_holds_their_own_records_once_and_in_order() {
        let works = read_works(&records());
        let line: Vec<(u16, &str, Form)> = works.iter().map(|w| (w.year, w.title.as_str(), w.form)).collect();
        assert_eq!(
            line,
            [
                (2007, "Driftwood", Form::Ep),
                (2008, "Paper Moon", Form::Single),
                (2009, "Harbour Lights", Form::Album),
                (2011, "Salt", Form::Single),
                (2012, "Low Water", Form::Single),
                (2012, "Low Water", Form::Album),
                (2016, "Northbound / Southbound", Form::Single),
                (2020, "Paper Moon / Salt", Form::Single),
                (2021, "Northbound / Paper Moon", Form::Single),
            ]
        );
        assert_eq!(works[1].date, "2008-10-20", "the first time it came out");
    }

    /// The band's singles' songs found on albums, as a recording search gives them.
    fn songs() -> Value {
        json!({"recordings": [
            {"title": "Paper Moon", "releases": [
                {"status": "Official", "date": "2009-03-02", "release-group": {"primary-type": "Album"}},
                {"status": "Official", "date": "2015", "release-group": {"primary-type": "Album", "secondary-types": ["Compilation"]}}]},
            {"title": "Northbound", "releases": [
                {"status": "Official", "date": "2031-01-01", "release-group": {"primary-type": "Album", "secondary-types": []}},
                {"status": "Bootleg", "date": "2016", "release-group": {"primary-type": "Album"}}]},
            {"title": "Salt (live)", "releases": [
                {"status": "Official", "date": "2012", "release-group": {"primary-type": "Album", "secondary-types": ["Live"]}}]}
        ]})
    }

    #[test]
    fn singles_an_album_holds_are_left_out() {
        let mut works = read_works(&records());
        let held = read_held(&songs());
        assert_eq!(held, [("papermoon".to_owned(), 2009), ("northbound".to_owned(), 2031)]);
        drop_held(&mut works, &held);
        let titles: Vec<&str> = works.iter().map(|w| w.title.as_str()).collect();
        // Paper Moon is on the next year's album, and on it when it came again; Low Water is
        // the album's own name; Salt is only on a live record, and Northbound only on a
        // deluxe edition years later, which does not hold it, but came out before.
        assert_eq!(titles, ["Driftwood", "Harbour Lights", "Salt", "Low Water", "Northbound / Southbound"]);
        let mut many: Vec<Work> = (0..WORKS + 10).map(|i| Work { title: format!("S{i}"), year: 2000 + i as u16, form: if i % 10 == 0 { Form::Album } else { Form::Single }, ..Work::default() }).collect();
        trim(&mut many);
        assert_eq!(many.len(), WORKS);
        assert_eq!(many.iter().filter(|w| w.form == Form::Album).count(), (WORKS + 10).div_ceil(10), "every album stays");
        assert_eq!(many.last().unwrap().title, format!("S{}", WORKS + 9), "the latest singles stay");
    }

    #[test]
    fn the_article_is_wikipedias_in_the_language_asked_for() {
        let v = json!({"entities": {"Q123": {"sitelinks": {"enwiki": {"title": "Lantern Bay (band)"}, "dewiki": {"title": "Lantern Bay (Band)"}}}}});
        assert_eq!(sitelink(&v, "Q123", "de"), Some(("de".into(), "Lantern Bay (Band)".into())));
        assert_eq!(sitelink(&v, "Q123", "fr"), Some(("en".into(), "Lantern Bay (band)".into())), "English where there is none in the language");
        assert_eq!(sitelink(&json!({}), "Q123", "en"), None);
        assert_eq!(language("de-AT"), "de");
        assert_eq!(language(""), "en");
        assert_eq!(language("../x"), "en");
        let summary = json!({"type": "standard", "title": "Lantern Bay (band)", "extract": "Lantern Bay was a Welsh band  formed in Portwick in 2005.\nThey made three albums.",
            "content_urls": {"desktop": {"page": "https://en.wikipedia.org/wiki/Lantern_Bay_(band)"}}});
        let (text, page) = read_summary(&summary).unwrap();
        assert_eq!(text, "Lantern Bay was a Welsh band formed in Portwick in 2005. They made three albums.");
        assert_eq!(page, "https://en.wikipedia.org/wiki/Lantern_Bay_(band)");
        assert!(read_summary(&json!({"type": "disambiguation", "extract": "Lantern Bay may refer to many things and places."})).is_none());
    }

    #[test]
    fn a_long_text_shows_its_first_sentences_first() {
        let sentence = "Lantern Bay was a band from a small harbour town who played quiet songs about the sea. ";
        let a = About { text: sentence.repeat(6).trim().to_owned(), ..About::default() };
        let short = a.short();
        assert!(short.ends_with('.') && short.len() < a.text.len() && short.chars().count() <= 260, "{short}");
        assert_eq!(About { text: sentence.into(), ..About::default() }.short(), "", "short enough as it is");
        let one = About { text: "word ".repeat(100), ..About::default() };
        assert!(one.short().ends_with('\u{2026}'));
    }

    #[test]
    fn a_name_is_asked_as_the_artist_it_names_first() {
        assert_eq!(who("Ida Fenn feat. Someone"), "Ida Fenn");
        assert_eq!(who("Ida Fenn, Someone"), "Ida Fenn");
        assert_eq!(who("Simon & Garfunkel"), "Simon & Garfunkel");
        let ask = Ask { name: "Ida Fenn".into(), language: "en".into(), ..Ask::default() };
        assert_eq!(ask.key(), Ask { name: "ida fenn ft. X".into(), ..Ask::default() }.key());
        assert_ne!(ask.key(), Ask { service: "tidal:artist:1".into(), ..ask.clone() }.key());
    }

    #[test]
    fn what_was_found_is_kept_a_week_and_within_limits() {
        let dir = std::env::temp_dir().join(format!("rillune-about-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ask = Ask { name: "Kept Band".into(), service: "UCabcdefghijklmnopqrstuv".into(), ..Ask::default() };
        assert!(kept(&dir, &ask).is_none());
        let now = crate::integrations::unix_now();
        let about = About { key: ask.key(), id: "x".into(), name: "Kept Band".into(), text: "Kept Band are a band who are kept.".into(), at: now, ..About::default() };
        keep(&dir, about.clone()).unwrap();
        assert_eq!(kept(&dir, &ask), Some(about.clone()));
        // From disk as well, once memory has let it go.
        MEMORY.lock().unwrap().retain(|a| a.key != ask.key());
        assert_eq!(kept(&dir, &ask), Some(about.clone()));
        assert!(about.fresh(now) && !About { at: now - AGE - 1, ..about.clone() }.fresh(now));
        // Offline only what is kept, however old, and nothing is asked.
        let old = About { at: now - AGE - 1, ..about.clone() };
        keep(&dir, old.clone()).unwrap();
        assert_eq!(look(&dir, &ask, true), Some(old));
        assert_eq!(look(&dir, &Ask { name: "Never Asked".into(), ..Ask::default() }, true), None);
        // A file of another key is not taken for this one.
        std::fs::write(file(&dir, &Ask { name: "Other".into(), ..Ask::default() }.key()), serde_json::to_vec(&about).unwrap()).unwrap();
        assert_eq!(kept(&dir, &Ask { name: "Other".into(), ..Ask::default() }), None);
        // Too many: the oldest go.
        for i in 0..12 {
            std::fs::write(folder(&dir).join(format!("{i:016x}.json")), b"{}").unwrap();
        }
        prune(&folder(&dir), 10);
        assert!(std::fs::read_dir(folder(&dir)).unwrap().count() <= 10);
        let _ = std::fs::remove_dir_all(&dir);
        // Memory holds a few.
        for i in 0..HELD + 5 {
            remember(&About { key: format!("many {i}"), ..About::default() });
        }
        assert!(MEMORY.lock().unwrap().len() <= HELD);
    }

    #[test]
    fn nothing_is_asked_unless_it_was_allowed() {
        if !may() {
            assert!(find(&std::env::temp_dir(), &Ask { name: "Lantern Bay".into(), ..Ask::default() }).is_err());
        }
    }

    #[test]
    fn years_gather_their_records() {
        let works = read_works(&records());
        let y = years(&works);
        assert_eq!(y.iter().map(|(y, w)| (*y, w.len())).collect::<Vec<_>>(), [(2007, 1), (2008, 1), (2009, 1), (2011, 1), (2012, 2), (2016, 1), (2020, 1), (2021, 1)]);
    }

    #[test]
    #[ignore = "reaches musicbrainz.org and wikipedia.org"]
    fn live_a_well_known_band_is_found() {
        crate::musicbrainz::allow();
        let dir = std::env::temp_dir().join(format!("rillune-about-live-{}", std::process::id()));
        let ask = Ask { name: "Nirvana".into(), known: vec!["Nevermind".into(), "Smells Like Teen Spirit".into()], language: "en".into(), ..Ask::default() };
        let a = find(&dir, &ask).unwrap();
        println!("{}\n{}\n{}\n{}", a.facts(), a.members_line(), a.text, a.article);
        for w in &a.works {
            println!("{} {:?} {}", w.year, w.form, w.title);
        }
        assert_eq!(a.id, "5b11f4ce-a62d-471e-81fc-a69a8278c7da", "the band from Aberdeen, not another Nirvana");
        assert!(a.text.contains("Aberdeen") && a.article.starts_with("https://en.wikipedia.org/wiki/"));
        assert!(a.members.iter().take(3).any(|m| m == "Kurt Cobain"));
        let titles: Vec<&str> = a.works.iter().map(|w| w.title.as_str()).collect();
        assert!(["Bleach", "Nevermind", "In Utero"].iter().all(|t| titles.contains(t)));
        assert!(!titles.contains(&"Smells Like Teen Spirit"), "a single Nevermind holds");
        // By TIDAL's page of them as well.
        let tidal = find(&dir, &Ask { name: "Nirvana".into(), service: "tidal:artist:19368".into(), language: "de".into(), ..Ask::default() }).unwrap();
        assert_eq!(tidal.id, a.id);
        assert_eq!(tidal.language, "de");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
