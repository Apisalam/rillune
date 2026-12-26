pub mod parse;
pub mod translate;

/// How much of the lyrics that were found is kept.
pub const BUDGET: u64 = 16 * 1024 * 1024;

use crate::{model::Track, work::Ticket};
use anyhow::Result;
use std::{path::Path, time::Duration};
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Lyrics {
    pub lines: Vec<(f64, String)>,
    pub synchronized: bool,
    pub credit: String,
    pub words: Vec<Vec<(f64, String)>>,
    /// Nobody sings on the song, so there is nothing to look up or show.
    pub instrumental: bool,
}
fn time(text: &str) -> Option<f64> {
    let (m, s) = text.split_once(':')?;
    let m: f64 = m.parse().ok()?;
    let s: f64 = s.parse().ok()?;
    let at = m * 60. + s;
    (m >= 0. && (0. ..60.).contains(&s) && (at == 0. || crate::outside::seconds(at) > 0.)).then_some(at)
}
impl Lyrics {
    /// Word timings for timed lyrics that came with line timings only: each line's
    /// time, up to the next line (or a pace of about a third of a second a word for
    /// the last), shared between its words by their length — Riff's "Estimate".
    /// Lines that already carry word timings keep them.
    pub fn estimate_words(&mut self, song_length: f64) {
        if !self.synchronized || self.lines.is_empty() {
            return;
        }
        self.words.resize(self.lines.len(), Vec::new());
        for i in 0..self.lines.len() {
            if !self.words[i].is_empty() {
                continue;
            }
            let (start, line) = &self.lines[i];
            let pieces: Vec<&str> = line.split_whitespace().collect();
            if pieces.is_empty() {
                continue;
            }
            let natural = 0.32 * pieces.len() as f64 + 0.4;
            let next = self.lines.get(i + 1).map(|(t, _)| *t);
            let mut end = next.unwrap_or(start + natural);
            if song_length > 0. {
                end = end.min(song_length);
            }
            // A long instrumental gap before the next line is not sung through: the
            // words finish at a natural pace and the line waits.
            let span = (end - start).clamp(0.2, natural * 1.6);
            let weight: f64 = pieces.iter().map(|w| w.chars().count() as f64 + 1.).sum();
            let mut at = *start;
            let mut words = Vec::with_capacity(pieces.len());
            for w in pieces {
                words.push((at, w.to_owned()));
                at += span * (w.chars().count() as f64 + 1.) / weight;
            }
            self.words[i] = words;
        }
    }
    /// A song with no words, as a service or the title reports it.
    pub fn instrumental(credit: &str) -> Self {
        Self {
            instrumental: true,
            credit: credit.into(),
            ..Self::default()
        }
    }
    pub fn parse(text: &str) -> Self {
        /// More than any song repeats a line, sings in one or has altogether.
        const TIMES: usize = 200;
        const WORDS: usize = 500;
        const ALL: usize = 12_000;
        const ALL_WORDS: usize = 200_000;
        let mut all_words = 0;
        let mut lines = Vec::new();
        let mut plain = Vec::new();
        let mut offset = 0.;
        let mut word_lines = Vec::new();
        for line in text.lines().take(4000) {
            let mut tail = line.trim();
            if tail.is_empty() {
                continue;
            }
            if let Some(v) = tail
                .strip_prefix("[offset:")
                .and_then(|v| v.strip_suffix(']'))
            {
                offset = v
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .unwrap_or_default()
                    .clamp(-60_000., 60_000.)
                    / 1000.;
                continue;
            }
            let mut stamps = Vec::new();
            while tail.starts_with('[') {
                let Some(end) = tail.find(']') else { break };
                if let Some(t) = time(&tail[1..end])
                    && stamps.len() < TIMES
                {
                    stamps.push(t)
                }
                tail = &tail[end + 1..];
            }
            let mut words = Vec::new();
            let mut clean = String::new();
            while let Some(start) = tail.find('<') {
                let Some(end) = tail[start..].find('>') else {
                    break;
                };
                clean.push_str(&tail[..start]);
                let end = start + end;
                if let Some(stamp) = time(&tail[start + 1..end]) {
                    let rest = &tail[end + 1..];
                    let stop = rest.find('<').unwrap_or(rest.len());
                    if words.len() < WORDS {
                        words.push((stamp, rest[..stop].chars().take(WORDS).collect::<String>()));
                    }
                    clean.push_str(&rest[..stop]);
                    tail = &rest[stop..];
                } else {
                    clean.push_str(&tail[start..=end]);
                    tail = &tail[end + 1..];
                }
            }
            clean.push_str(tail);
            let content: String = clean
                .chars()
                .filter(|c| !c.is_control())
                .take(500)
                .collect();
            if stamps.is_empty() {
                if !line.starts_with('[') {
                    plain.push(content)
                }
            } else {
                for stamp in stamps.into_iter().take(ALL - lines.len()) {
                    lines.push((stamp, content.clone()));
                    all_words += words.len();
                    word_lines.push(if all_words <= ALL_WORDS { words.clone() } else { Vec::new() });
                }
            }
        }
        let synchronized = !lines.is_empty();
        if synchronized {
            let mut paired: Vec<_> = lines.into_iter().zip(word_lines).collect();
            for ((at, _), words) in &mut paired {
                // The format's own rule: a positive offset brings the words sooner.
                *at = (*at - offset).max(0.);
                for (at, _) in words {
                    *at = (*at - offset).max(0.);
                }
            }
            paired.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
            (lines, word_lines) = paired.into_iter().unzip();
        } else {
            lines = plain.into_iter().map(|s| (0., s)).collect();
        }
        Self {
            lines,
            synchronized,
            credit: "Local lyrics".into(),
            words: word_lines,
            instrumental: false,
        }
    }
    pub fn active(&self, position: f64) -> Option<usize> {
        if !self.synchronized {
            return None;
        }
        self.lines
            .partition_point(|(t, _)| *t <= position)
            .checked_sub(1)
    }
    pub fn local(path: &Path) -> Result<Self> {
        let bytes = crate::outside::read(path, 512 * 1024).map_err(|_| anyhow::anyhow!("The lyrics file could not be read, or is too large."))?;
        Ok(Self::parse(&crate::outside::text(&bytes).replace("\r\n", "\n").replace('\r', "\n")))
    }
}
/// The lyrics services Rillune can ask, in the order Auto asks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Lrclib,
    YouTubeMusic,
    NetEase,
    Kugou,
    Musixmatch,
}

/// The value the `lyrics_source` setting holds when every service is asked in turn.
pub const AUTO: &str = "auto";

/// What the Settings page offers for `lyrics_source`, as label and stored value.
pub const SOURCES: [(&str, &str); 6] = [
    ("Auto", AUTO),
    ("LRCLIB", "lrclib"),
    ("YouTube Music", "ytmusic"),
    ("NetEase", "netease"),
    ("Kugou", "kugou"),
    ("Musixmatch", "musixmatch"),
];

/// LRCLIB asks clients to say who they are; the other services are asked the way a
/// browser would ask them.
const AGENT: &str = concat!("Rillune/", env!("CARGO_PKG_VERSION"), " (native music player)");

impl Provider {
    /// Riff's chain, with the two that already know the song first: LRCLIB
    /// for its open catalogue, then the service the song is playing from, then the
    /// three catalogues that are searched by title.
    pub const ALL: [Provider; 5] = [
        Provider::Lrclib,
        Provider::YouTubeMusic,
        Provider::NetEase,
        Provider::Kugou,
        Provider::Musixmatch,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Provider::Lrclib => "lrclib",
            Provider::YouTubeMusic => "ytmusic",
            Provider::NetEase => "netease",
            Provider::Kugou => "kugou",
            Provider::Musixmatch => "musixmatch",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Provider::Lrclib => "LRCLIB",
            Provider::YouTubeMusic => "YouTube Music",
            Provider::NetEase => "NetEase",
            Provider::Kugou => "Kugou",
            Provider::Musixmatch => "Musixmatch",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }
    /// Why this service cannot be asked about this song, in words for the listener.
    fn unavailable(self, track: &Track) -> Option<String> {
        match self {
            Provider::YouTubeMusic if !track.id.starts_with("ytmusic:") => Some(
                "YouTube Music lyrics are only for songs played from YouTube Music.".into(),
            ),
            Provider::YouTubeMusic => None,
            _ if track.title.trim().is_empty() || track.artist.trim().is_empty() => {
                Some("Add artist metadata or import an LRC file.".into())
            }
            _ => None,
        }
    }
    fn fetch(self, track: &Track, ticket: &Ticket) -> Result<Option<Lyrics>> {
        match self {
            Provider::Lrclib => lrclib(track, ticket),
            Provider::YouTubeMusic => {
                let Some(video) = crate::source::ytm::parse_video(&track.id) else {
                    return Ok(None);
                };
                let found = crate::source::ytm::lyrics(&video, ticket).map_err(|e| {
                    anyhow::anyhow!("YouTube Music lyrics could not be loaded. {e}")
                })?;
                Ok(found.and_then(|(text, footer)| parse::ytm_text(&text, &footer)))
            }
            Provider::NetEase => netease(track, ticket),
            Provider::Kugou => kugou(track, ticket),
            Provider::Musixmatch => musixmatch(track, ticket),
        }
    }
}

/// What a status code from a lyrics or translation service means to a listener.
pub(crate) fn refusal(service: &str, code: u16) -> String {
    match code {
        401 | 403 => format!("{service} turned the request away."),
        429 => format!("{service} asked Rillune to slow down. Try again in a minute."),
        500..=599 => format!("{service} is having trouble right now. Try again shortly."),
        code => format!("{service} answered with an error ({code})."),
    }
}

/// What a failed request to a lyrics or translation service means to a listener.
pub(crate) fn failure(service: &str, error: &reqwest::Error) -> String {
    if error.is_timeout() {
        format!("{service} took too long to answer. Check the connection and try again.")
    } else if let Some(status) = error.status() {
        refusal(service, status.as_u16())
    } else {
        format!("{service} could not be reached. Check the connection and try again.")
    }
}

/// Sends a request and reads its JSON answer. A 404 is "not there", which is an
/// answer rather than a failure.
pub(crate) fn answer(
    service: &str,
    request: reqwest::blocking::RequestBuilder,
    ticket: &Ticket,
) -> Result<Option<serde_json::Value>> {
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    let response = request
        .send()
        .map_err(|e| anyhow::anyhow!(failure(service, &e)))?;
    let status = response.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    anyhow::ensure!((200..300).contains(&status), "{}", refusal(service, status));
    let unreadable = || anyhow::anyhow!("{service} sent an answer Rillune could not read.");
    let bytes =
        crate::source::http::body(response, 4 * 1024 * 1024).map_err(|_| unreadable())?;
    anyhow::ensure!(!ticket.canceled(), "Canceled");
    serde_json::from_slice(&bytes).map(Some).map_err(|_| unreadable())
}

fn lrclib(track: &Track, ticket: &Ticket) -> Result<Option<Lyrics>> {
    let client = crate::source::http::client();
    let (title, artist) = (
        parse::query_title(&track.title),
        parse::query_artist(&track.artist),
    );
    let mut url = url::Url::parse("https://lrclib.net/api/get")?;
    url.query_pairs_mut()
        .append_pair("track_name", &title)
        .append_pair("artist_name", &artist);
    let request = client.get(url).header(reqwest::header::USER_AGENT, AGENT);
    if let Some(found) =
        answer("LRCLIB", request, ticket)?.and_then(|v| parse::lrclib_record(&v, track))
    {
        return Ok(Some(found));
    }
    // `/api/get` wants the exact names; the search finds uploads filed under a
    // slightly different title.
    let mut url = url::Url::parse("https://lrclib.net/api/search")?;
    url.query_pairs_mut()
        .append_pair("q", &format!("{artist} {title}"));
    let request = client.get(url).header(reqwest::header::USER_AGENT, AGENT);
    Ok(answer("LRCLIB", request, ticket)?.and_then(|v| parse::lrclib_search(&v, track)))
}

fn netease(track: &Track, ticket: &Ticket) -> Result<Option<Lyrics>> {
    let client = crate::source::http::client();
    let query = format!(
        "{} {}",
        parse::query_title(&track.title),
        parse::query_artist(&track.artist)
    );
    // The `/web` search answers with an encrypted body now; the plain one does not.
    let mut url = url::Url::parse("https://music.163.com/api/search/get")?;
    url.query_pairs_mut()
        .append_pair("s", &query)
        .append_pair("type", "1")
        .append_pair("limit", "5");
    let request = client
        .get(url)
        .header(reqwest::header::REFERER, "https://music.163.com");
    let Some(found) = answer("NetEase", request, ticket)? else {
        return Ok(None);
    };
    // NetEase answers 200 and puts its own refusal in the body.
    if matches!(found["code"].as_i64(), Some(405 | -460 | -462)) {
        anyhow::bail!("NetEase asked Rillune to slow down. Try again in a minute.");
    }
    let Some(id) = parse::netease_song(&found, track) else {
        return Ok(None);
    };
    let mut url = url::Url::parse("https://music.163.com/api/song/lyric")?;
    url.query_pairs_mut()
        .append_pair("id", &id.to_string())
        .append_pair("lv", "1")
        .append_pair("kv", "1")
        .append_pair("tv", "-1")
        .append_pair("yv", "1");
    let request = client
        .get(url)
        .header(reqwest::header::REFERER, "https://music.163.com");
    Ok(answer("NetEase", request, ticket)?.and_then(|v| parse::netease_lyrics(&v)))
}

fn kugou(track: &Track, ticket: &Ticket) -> Result<Option<Lyrics>> {
    let client = crate::source::http::client();
    let keyword = format!(
        "{} - {}",
        parse::query_artist(&track.artist),
        parse::query_title(&track.title)
    );
    // Kugou ranks its candidates by how close their length is to the one given.
    let milliseconds = (track.duration.max(0.) * 1000.).round() as u64;
    let mut url = url::Url::parse("https://lyrics.kugou.com/search")?;
    url.query_pairs_mut()
        .append_pair("ver", "1")
        .append_pair("man", "yes")
        .append_pair("client", "pc")
        .append_pair("keyword", &keyword)
        .append_pair("duration", &milliseconds.to_string())
        .append_pair("hash", "");
    let Some(found) = answer("Kugou", client.get(url), ticket)? else {
        return Ok(None);
    };
    let Some((id, key)) = parse::kugou_candidate(&found, track) else {
        return Ok(None);
    };
    let mut url = url::Url::parse("https://lyrics.kugou.com/download")?;
    url.query_pairs_mut()
        .append_pair("ver", "1")
        .append_pair("client", "pc")
        .append_pair("id", &id)
        .append_pair("accesskey", &key)
        .append_pair("fmt", "lrc")
        .append_pair("charset", "utf8");
    Ok(answer("Kugou", client.get(url), ticket)?.and_then(|v| parse::kugou_lyrics(&v, track)))
}

const MUSIXMATCH: &str = "https://apic-desktop.musixmatch.com/ws/1.1";

/// The desktop app's token, kept for a day the way Riff keeps it.
fn musixmatch_token(ticket: &Ticket) -> Result<String> {
    static TOKEN: std::sync::Mutex<Option<(String, std::time::Instant)>> =
        std::sync::Mutex::new(None);
    if let Ok(slot) = TOKEN.lock()
        && let Some((token, at)) = slot.as_ref()
        && at.elapsed() < Duration::from_secs(24 * 3600)
    {
        return Ok(token.clone());
    }
    let request = crate::source::http::client()
        .get(format!("{MUSIXMATCH}/token.get?app_id=web-desktop-app-v1.0"));
    let token = answer("Musixmatch", request, ticket)?
        .and_then(|v| parse::musixmatch_token(&v))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Musixmatch is not letting Rillune in right now. Try another lyrics source."
            )
        })?;
    if let Ok(mut slot) = TOKEN.lock() {
        *slot = Some((token.clone(), std::time::Instant::now()));
    }
    Ok(token)
}

fn musixmatch(track: &Track, ticket: &Ticket) -> Result<Option<Lyrics>> {
    let token = musixmatch_token(ticket)?;
    let mut url = url::Url::parse(&format!("{MUSIXMATCH}/macro.subtitles.get"))?;
    url.query_pairs_mut()
        .append_pair("app_id", "web-desktop-app-v1.0")
        .append_pair("usertoken", &token)
        .append_pair("q_track", &parse::query_title(&track.title))
        .append_pair("q_artist", &parse::query_artist(&track.artist));
    let Some(found) = answer("Musixmatch", crate::source::http::client().get(url), ticket)?
    else {
        return Ok(None);
    };
    anyhow::ensure!(
        !parse::musixmatch_refused(&found),
        "Musixmatch turned the request away. Try another lyrics source."
    );
    Ok(parse::musixmatch_lyrics(&found, track))
}

/// Asks the chosen service, or every service in turn for Auto. Auto stops at the
/// first timed lyrics and otherwise keeps the first plain ones it was given, because
/// a song that scrolls along is worth one more request.
/// How long the services further down the list wait before they are asked too, and how
/// long the ones further up are waited for once somebody has timed words.
const HEDGE: std::time::Duration = std::time::Duration::from_millis(250);
const GRACE: std::time::Duration = std::time::Duration::from_millis(600);

/// Ask every service, the first at once and each next one a moment later, so a slow one
/// holds nobody up. Timed words win over plain ones; between two that are timed, the one
/// further up the list, if it answers in time.
fn race<P: Copy + Send + 'static + Asked>(
    order: Vec<P>,
    track: &Track,
    ticket: &Ticket,
    ask: impl Fn(P, &Track, &Ticket) -> Result<Option<Lyrics>> + Send + Sync + Clone + 'static,
) -> Result<Lyrics> {
    use std::sync::{Arc, atomic::{AtomicU64, Ordering}, mpsc};
    use std::time::Instant;
    let flag = Arc::new(AtomicU64::new(0));
    let (send, receive) = mpsc::channel();
    let mut needs_artist = false;
    let mut asked = 0;
    for provider in order {
        if let Some(why) = provider.missing(track) {
            needs_artist |= why.starts_with("Add artist");
            continue;
        }
        let (rank, track, flag, send, ask) = (asked, track.clone(), flag.clone(), send.clone(), ask.clone());
        std::thread::Builder::new().name("rillune-lyrics".into()).spawn(move || {
            let ticket = Ticket::from_flag(flag, 0);
            let from = Instant::now() + HEDGE * rank as u32;
            while Instant::now() < from {
                if ticket.canceled() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let _ = send.send((rank, ask(provider, &track, &ticket)));
        })?;
        asked += 1;
    }
    drop(send);
    let mut answers: Vec<Option<Result<Option<Lyrics>>>> = (0..asked).map(|_| None).collect();
    let mut timed_at: Option<Instant> = None;
    let timed = |a: &Option<Result<Option<Lyrics>>>| matches!(a, Some(Ok(Some(l))) if l.synchronized || l.instrumental);
    loop {
        if ticket.canceled() {
            flag.store(1, Ordering::Relaxed);
            anyhow::bail!("Canceled");
        }
        match receive.recv_timeout(std::time::Duration::from_millis(25)) {
            Ok((rank, answer)) => answers[rank] = Some(answer),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if let Some(best) = answers.iter().position(timed) {
            let since = *timed_at.get_or_insert_with(Instant::now);
            if answers[..best].iter().all(Option::is_some) || since.elapsed() >= GRACE {
                break;
            }
        }
    }
    flag.store(1, Ordering::Relaxed);
    let mut plain = None;
    let mut failures = Vec::new();
    let mut answered = false;
    for answer in answers.into_iter().flatten() {
        match answer {
            Ok(Some(l)) if l.synchronized || l.instrumental => return Ok(l),
            Ok(Some(l)) => {
                answered = true;
                if plain.is_none() && !l.lines.is_empty() {
                    plain = Some(l);
                }
            }
            Ok(None) => answered = true,
            Err(e) => failures.push(e.to_string()),
        }
    }
    if let Some(found) = plain {
        return Ok(found);
    }
    if !answered {
        match failures.len() {
            0 if needs_artist => anyhow::bail!("Add artist metadata or import an LRC file."),
            0 => {}
            1 => anyhow::bail!(failures.remove(0)),
            _ => anyhow::bail!("No lyrics service could be reached. Check the connection and try again."),
        }
    }
    anyhow::bail!("No lyrics were found for this song. You can import an LRC file.")
}
/// Why a service can't be asked about a song, if it can't.
trait Asked {
    fn missing(self, track: &Track) -> Option<String>;
}
impl Asked for Provider {
    fn missing(self, track: &Track) -> Option<String> {
        self.unavailable(track).map(|w| w.to_string())
    }
}

static ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
pub(crate) fn kept() -> usize {
    ASKED.lock().map_or(0, |a| a.len())
}

/// Fetch a song's words ahead of time, so they are there when it begins. Once each, in the
/// background, and quietly.
pub fn prefetch(track: &Track, cache: &Path, source: &str) {
    {
        let mut asked = ASKED.lock().unwrap_or_else(|p| p.into_inner());
        if asked.contains(&track.id) {
            return;
        }
        asked.push(track.id.clone());
        let many = asked.len().saturating_sub(200);
        asked.drain(..many);
    }
    let (track, cache, source) = (track.clone(), cache.to_owned(), source.to_owned());
    let _ = std::thread::Builder::new().name("rillune-words-next".into()).spawn(move || {
        let _ = fetch(&track, &cache, &source, &Ticket::detached());
    });
}

pub fn look_up(track: &Track, source: &str, ticket: &Ticket) -> Result<Lyrics> {
    let chosen = Provider::from_key(source);
    if let Some(provider) = chosen
        && let Some(why) = provider.unavailable(track)
    {
        anyhow::bail!(why);
    }
    if chosen.is_none() {
        return race(Provider::ALL.to_vec(), track, ticket, |p, t, k| p.fetch(t, k));
    }
    let order = chosen.map_or(Provider::ALL.to_vec(), |p| vec![p]);
    let mut plain: Option<Lyrics> = None;
    let mut answered = false;
    let mut failures: Vec<String> = Vec::new();
    let mut needs_artist = false;
    for provider in order {
        anyhow::ensure!(!ticket.canceled(), "Canceled");
        if let Some(why) = provider.unavailable(track) {
            needs_artist |= why.starts_with("Add artist");
            continue;
        }
        match provider.fetch(track, ticket) {
            Ok(Some(found)) if found.instrumental || found.synchronized => return Ok(found),
            Ok(Some(found)) => {
                answered = true;
                if plain.is_none() && !found.lines.is_empty() {
                    plain = Some(found);
                }
            }
            Ok(None) => answered = true,
            Err(e) if ticket.canceled() => return Err(e),
            Err(e) => failures.push(e.to_string()),
        }
    }
    if let Some(found) = plain {
        return Ok(found);
    }
    if !answered {
        match failures.len() {
            0 if needs_artist => anyhow::bail!("Add artist metadata or import an LRC file."),
            0 => {}
            1 => anyhow::bail!(failures.remove(0)),
            _ => anyhow::bail!(
                "No lyrics service could be reached. Check the connection and try again."
            ),
        }
    }
    match chosen {
        Some(provider) => anyhow::bail!(
            "{} has no lyrics for this song. Choose Auto in Settings to look everywhere, or import an LRC file.",
            provider.name()
        ),
        None => anyhow::bail!("No lyrics were found for this song. You can import an LRC file."),
    }
}

/// The lyrics for a song: words the listener saved, a `.lrc` beside the file, the
/// copy kept from last time, or a fresh look through `source` (`auto` or one key from
/// `SOURCES`).
pub fn fetch(track: &Track, cache: &Path, source: &str, ticket: &Ticket) -> Result<Lyrics> {
    let custom = cache.join(format!(
        "{}.custom.json",
        crate::model::digest(track.id.as_bytes())
    ));
    if custom.is_file() {
        match std::fs::read(&custom).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            Some(own) => return Ok(own),
            // Broken, it would stand in the way of every other source for good. It is the
            // listener's own work, so it is put aside and not deleted.
            None => crate::outside::set_aside(&custom),
        }
    }
    if track.is_local() {
        let adjacent = Path::new(&track.location).with_extension("lrc");
        if adjacent.is_file()
            && let Ok(own) = Lyrics::local(&adjacent)
            && !own.lines.is_empty()
        {
            return Ok(own);
        }
    }
    if parse::instrumental(&track.title, &track.artist) {
        return Ok(Lyrics::instrumental(""));
    }
    let source = Provider::from_key(source).map_or(AUTO, Provider::key);
    // The source is part of the name, so changing it in Settings asks again rather
    // than showing what the old source found.
    let file = cache.join(format!(
        "{}.{source}.3.json",
        crate::model::digest(track.id.as_bytes())
    ));
    let kept = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice::<Lyrics>(&bytes).ok());
    // Words without times are asked for again now and then: somebody may have timed them.
    let old = || file.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age.as_secs() > 3 * 86_400));
    if let Some(kept) = &kept
        && (kept.synchronized || kept.instrumental || !old())
    {
        return Ok(kept.clone());
    }
    let mut best: Option<Result<Lyrics>> = None;
    for named in parse::names(track) {
        let found = look_up(&named, source, ticket);
        let timed = found.as_ref().is_ok_and(|l| l.synchronized || l.instrumental);
        let words = found.as_ref().is_ok_and(|l| !l.lines.is_empty());
        if timed || words && !best.as_ref().is_some_and(|b| b.as_ref().is_ok_and(|l| !l.lines.is_empty())) || best.is_none() {
            best = Some(found);
        }
        if timed || ticket.canceled() {
            break;
        }
    }
    let lyrics = match (best, kept) {
        (Some(Ok(l)), _) => l,
        (_, Some(kept)) => return Ok(kept),
        (Some(Err(e)), None) => return Err(e),
        (None, None) => anyhow::bail!("No lyrics were found for this song. You can import an LRC file."),
    };
    if !lyrics.lines.is_empty() || lyrics.instrumental {
        // With a full disk the words are shown all the same, and looked up again next time.
        let _ = std::fs::create_dir_all(cache);
        let _ = crate::outside::write(&file, &serde_json::to_vec(&lyrics)?, false);
    }
    trim(cache, BUDGET);
    Ok(lyrics)
}

/// Lets go of the oldest words that were looked up, down to what may be kept. What the
/// listener saved is never among them.
fn trim(cache: &Path, budget: u64) {
    let Ok(entries) = std::fs::read_dir(cache) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let ours = name.ends_with(".json") && !name.ends_with(".custom.json") && name.get(..64).is_some_and(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
            let meta = e.metadata().ok().filter(|m| ours && m.is_file())?;
            Some((meta.modified().ok(), meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, n, _)| n).sum();
    if total <= budget {
        return;
    }
    files.sort();
    for (_, size, path) in files {
        if total <= budget {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

/// Whether a line reads right to left: its first letter is Hebrew, Arabic, Syriac,
/// Thaana or another right-to-left script.
pub fn is_rtl(text: &str) -> bool {
    for c in text.chars() {
        if matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}' | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
        {
            return true;
        }
        if c.is_alphabetic() {
            return false;
        }
    }
    false
}
pub fn save_custom(track: &Track, lyrics: &Lyrics, cache: &Path) -> Result<()> {
    std::fs::create_dir_all(cache)?;
    let file = cache.join(format!("{}.custom.json", crate::model::digest(track.id.as_bytes())));
    crate::outside::write(&file, &serde_json::to_vec(lyrics)?, false).map_err(|e| anyhow::anyhow!("The lyrics could not be saved. {}", crate::outside::unwritten(&e)))
}
#[cfg(test)]
mod tests {
    /// Services that answer as they are told: after so long, and with what.
    #[derive(Clone, Copy)]
    struct Fake(u64, &'static str);
    impl super::Asked for Fake {
        fn missing(self, _: &super::Track) -> Option<String> {
            None
        }
    }
    fn answers(p: Fake, _: &super::Track, t: &super::Ticket) -> super::Result<Option<super::Lyrics>> {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(p.0);
        while std::time::Instant::now() < until && !t.canceled() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let found = |synchronized| super::Lyrics { lines: vec![(1., p.0.to_string())], synchronized, ..super::Lyrics::default() };
        match p.1 {
            "timed" => Ok(Some(found(true))),
            "plain" => Ok(Some(found(false))),
            "none" => Ok(None),
            _ => Err(anyhow::anyhow!("unreachable")),
        }
    }

    #[test]
    fn a_slow_service_holds_nobody_up_and_timed_words_win() {
        let ask = |list: &[Fake]| {
            let start = std::time::Instant::now();
            let got = super::race(list.to_vec(), &super::Track::default(), &super::Ticket::detached(), answers);
            (got.map(|l| (l.lines[0].1.clone(), l.synchronized)).map_err(|e| e.to_string()), start.elapsed().as_millis())
        };
        let (got, took) = ask(&[Fake(50, "timed"), Fake(10, "timed")]);
        assert_eq!(got.unwrap().0, "50", "the first choice, when it answers");
        assert!(took < 240, "{took}: the others are not even asked");
        let (got, took) = ask(&[Fake(8000, "timed"), Fake(20, "timed")]);
        assert_eq!(got.unwrap().0, "20");
        assert!(took < 1300, "{took}");
        let (got, _) = ask(&[Fake(10, "plain"), Fake(30, "timed")]);
        assert_eq!(got.unwrap(), ("30".into(), true));
        let (got, _) = ask(&[Fake(10, "plain"), Fake(30, "none")]);
        assert_eq!(got.unwrap(), ("10".into(), false));
        assert!(ask(&[Fake(5, "none"), Fake(5, "error")]).0.unwrap_err().contains("No lyrics were found"));
        assert!(ask(&[Fake(5, "error"), Fake(5, "error")]).0.unwrap_err().contains("could be reached"));
    }

    use super::*;

    #[test]
    fn line_timed_lyrics_get_word_times_shared_by_length() {
        let mut l = Lyrics {
            lines: vec![(10., "Hello there my friend".into()), (14., "Goodbye".into())],
            synchronized: true,
            ..Lyrics::default()
        };
        l.estimate_words(200.);
        assert_eq!(l.words.len(), 2);
        let first = &l.words[0];
        assert_eq!(first.len(), 4);
        assert_eq!(first[0], (10., "Hello".to_string()));
        assert!(first.windows(2).all(|w| w[0].0 < w[1].0), "words run forward");
        assert!(first[3].0 < 14., "the last word starts before the next line");
        assert_eq!(l.words[1][0].0, 14.);
        let mut plain = Lyrics { lines: vec![(0., "a b".into())], synchronized: false, ..Lyrics::default() };
        plain.estimate_words(100.);
        assert!(plain.words.is_empty(), "untimed lyrics are not given word times");
    }
    #[test]
    fn timestamps_offsets_and_repeat_lines() {
        let l = Lyrics::parse("[offset:500]\n[00:01.00][00:03.00]A\n[00:02.00]B");
        assert_eq!(l.active(0.4), None);
        assert_eq!(l.active(0.6), Some(0));
        assert_eq!(l.active(2.6), Some(2));
        assert_eq!(l.lines[1].1, "B");
        assert!(!Lyrics::parse("Words\nMore words").synchronized);
        let l = Lyrics::parse("[00:01.00]<00:01.00>One <00:01.50>two");
        assert_eq!(l.lines[0].1, "One two");
        assert_eq!(l.words[0][1].0, 1.5);
    }

    #[test]
    fn a_sign_in_a_line_is_not_said_twice() {
        assert_eq!(Lyrics::parse("[00:01.00]a < b").lines[0].1, "a < b");
        assert_eq!(Lyrics::parse("I <3 you").lines[0].1, "I <3 you");
        assert_eq!(Lyrics::parse("[00:01.00]<b>so</b>").lines[0].1, "<b>so</b>");
        assert!(!Lyrics::parse("[9e999:00.00]x\n[NaN:01]y").synchronized, "a time that is none");
    }

    #[test]
    fn a_line_with_a_thousand_times_does_not_fill_the_memory() {
        // Half a megabyte that once became tens of gigabytes.
        let text = format!("{}{}", "[00:01.00]".repeat(25_000), "<00:01.00>a".repeat(23_000));
        let l = Lyrics::parse(&vec![text; 4].join("\n"));
        assert!(l.lines.len() <= 800 && l.words.iter().map(Vec::len).sum::<usize>() <= 200_000);
        assert!(Lyrics::parse(&format!("{}x\n", "[00:01.00]".repeat(300)).repeat(4000)).lines.len() <= 12_000);
    }

    #[test]
    fn a_lyrics_file_is_read_in_whatever_letters_it_was_written() {
        let dir = std::env::temp_dir().join(format!("rillune-lrc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.lrc");
        let text = "[00:01.00]Café\r\n[00:02.00]noir";
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        for bytes in [["\u{feff}", text].concat().into_bytes(), wide, b"[00:01.00]Caf\xE9\r[00:02.00]noir".to_vec()] {
            std::fs::write(&file, bytes).unwrap();
            let l = Lyrics::local(&file).unwrap();
            assert!(l.synchronized);
            assert_eq!((l.lines.len(), l.lines[0].1.chars().count()), (2, 4));
        }
        std::fs::write(&file, vec![b'a'; 600 * 1024]).unwrap();
        assert!(Lyrics::local(&file).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_words_of_ones_own_are_put_aside_and_old_ones_go() {
        let dir = std::env::temp_dir().join(format!("rillune-words-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let track = Track { id: "one".into(), title: "One (Instrumental)".into(), artist: "A".into(), ..Track::default() };
        let mine = Lyrics { lines: vec![(0., "mine".into())], ..Lyrics::default() };
        save_custom(&track, &mine, &dir).unwrap();
        let get = || fetch(&track, &dir, AUTO, &Ticket::detached()).unwrap();
        assert_eq!(get().lines[0].1, "mine");
        let name = format!("{}.custom.json", crate::model::digest(b"one"));
        std::fs::write(dir.join(&name), &serde_json::to_vec(&mine).unwrap()[..20]).unwrap();
        assert!(get().instrumental, "a file cut in half does not stand in the way");
        assert!(dir.join(format!("{name}.unreadable")).is_file(), "and is not thrown away");
        save_custom(&track, &mine, &dir).unwrap();
        for n in 0..4 {
            let file = dir.join(format!("{}.auto.3.json", crate::model::digest(&[n])));
            std::fs::write(&file, vec![b' '; 1000]).unwrap();
            let at = std::time::SystemTime::now() - Duration::from_secs(1000 - u64::from(n) * 10);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        }
        trim(&dir, 2500);
        let left = |n: u8| dir.join(format!("{}.auto.3.json", crate::model::digest(&[n]))).is_file();
        assert_eq!([0, 1, 2, 3].map(left), [false, false, true, true]);
        assert_eq!(get().lines[0].1, "mine", "the listener's own are never let go");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_lyrics_are_no_more_than_that() {
        let good = "[ti:One]\n[offset:-500]\n[00:01.00][00:03.00]A <b\n[00:02.00]<00:02.00>One <00:02.50>two\n歌词 <3\n";
        crate::outside::broken::all("lrc", 15_000, &[good.as_bytes(), b"Words\nMore words\n"], |b| {
            let mut l = Lyrics::parse(&crate::outside::text(b));
            assert!(l.lines.iter().all(|(at, _)| at.is_finite()) && (!l.synchronized || l.lines.len() == l.words.len()));
            l.active(3.);
            l.estimate_words(200.);
        });
    }

    #[test]
    fn right_to_left_is_read_from_the_first_letter() {
        assert!(is_rtl("لقد كنت أحاول الاتصال"));
        assert!(is_rtl("שלום עולם"));
        assert!(is_rtl("(×2) لقد كنت"));
        assert!(!is_rtl("Hello שלום"));
        assert!(!is_rtl("123"));
    }

    #[test]
    fn sources_and_providers_agree() {
        for (_, key) in SOURCES.iter().skip(1) {
            assert_eq!(Provider::from_key(key).map(Provider::key), Some(*key));
        }
        assert_eq!(Provider::from_key(AUTO), None);
        assert_eq!(SOURCES.len(), Provider::ALL.len() + 1);
    }

    #[test]
    fn a_service_that_cannot_know_the_song_says_why() {
        let track = Track {
            id: "local-1".into(),
            title: "Song".into(),
            artist: "Band".into(),
            ..Track::default()
        };
        let error = look_up(&track, "ytmusic", &Ticket::detached()).unwrap_err();
        assert!(error.to_string().contains("only for songs played from YouTube Music"));
        let nameless = Track {
            artist: String::new(),
            ..track
        };
        let error = look_up(&nameless, "netease", &Ticket::detached()).unwrap_err();
        assert_eq!(error.to_string(), "Add artist metadata or import an LRC file.");
    }

    fn blinding_lights() -> Track {
        Track {
            id: "ytmusic:4NRXx6U8ABQ".into(),
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            duration: 200.,
            ..Track::default()
        }
    }

    // The tests below ask the real services and are run by hand:
    // `cargo test lyrics::tests::live -- --ignored --nocapture`.
    fn live(source: &str) -> Result<Lyrics> {
        let found = look_up(&blinding_lights(), source, &Ticket::detached());
        match &found {
            Ok(l) => eprintln!(
                "{source}: {} lines, timed {}, words on {} lines, {}",
                l.lines.len(),
                l.synchronized,
                l.words.iter().filter(|w| !w.is_empty()).count(),
                l.credit
            ),
            Err(e) => eprintln!("{source}: {e}"),
        }
        found
    }

    #[test]
    #[ignore]
    fn live_lrclib() {
        assert!(live("lrclib").unwrap().synchronized);
    }

    #[test]
    #[ignore]
    fn live_youtube_music() {
        assert!(!live("ytmusic").unwrap().lines.is_empty());
    }

    #[test]
    #[ignore]
    fn live_netease() {
        assert!(live("netease").unwrap().synchronized);
    }

    #[test]
    #[ignore]
    fn live_kugou() {
        assert!(live("kugou").unwrap().synchronized);
    }

    #[test]
    #[ignore]
    fn live_musixmatch() {
        // An untrusted caller is turned away; what matters is that it is said plainly
        // and that a decoy never comes back as the song.
        match live("musixmatch") {
            Ok(l) => assert!(!l.lines.is_empty()),
            Err(e) => assert!(e.to_string().starts_with("Musixmatch")),
        }
    }

    #[test]
    #[ignore]
    fn live_auto() {
        assert!(live(AUTO).unwrap().synchronized);
    }
}
