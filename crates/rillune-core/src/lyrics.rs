pub mod parse;
pub mod translate;

use crate::{model::Track, work::Ticket};
use anyhow::Result;
use std::{io::Read, path::Path, time::Duration};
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
    (m >= 0. && (0. ..60.).contains(&s) && m.is_finite() && s.is_finite()).then_some(m * 60. + s)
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
                    .parse::<f64>()
                    .unwrap_or_default()
                    .clamp(-60_000., 60_000.)
                    / 1000.;
                continue;
            }
            let mut stamps = Vec::new();
            while tail.starts_with('[') {
                let Some(end) = tail.find(']') else { break };
                if let Some(t) = time(&tail[1..end]) {
                    stamps.push(t)
                }
                tail = &tail[end + 1..];
            }
            let mut words = Vec::new();
            let mut clean = String::new();
            while let Some(start) = tail.find('<') {
                clean.push_str(&tail[..start]);
                let Some(end) = tail[start..].find('>') else {
                    break;
                };
                let end = start + end;
                if let Some(stamp) = time(&tail[start + 1..end]) {
                    let rest = &tail[end + 1..];
                    let stop = rest.find('<').unwrap_or(rest.len());
                    words.push((stamp, rest[..stop].to_owned()));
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
                for stamp in stamps {
                    lines.push((stamp, content.clone()));
                    word_lines.push(words.clone());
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
        let mut text = String::new();
        std::fs::File::open(path)?
            .take(512 * 1024 + 1)
            .read_to_string(&mut text)?;
        anyhow::ensure!(text.len() <= 512 * 1024, "Lyrics file is too large");
        Ok(Self::parse(&text))
    }
}
/// The lyrics services Rillune can ask, in the order Auto asks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Lrclib,
    YouTubeMusic,
    Tidal,
    NetEase,
    Kugou,
    Musixmatch,
}

/// The value the `lyrics_source` setting holds when every service is asked in turn.
pub const AUTO: &str = "auto";

/// What the Settings page offers for `lyrics_source`, as label and stored value.
pub const SOURCES: [(&str, &str); 7] = [
    ("Auto", AUTO),
    ("LRCLIB", "lrclib"),
    ("YouTube Music", "ytmusic"),
    ("TIDAL", "tidal"),
    ("NetEase", "netease"),
    ("Kugou", "kugou"),
    ("Musixmatch", "musixmatch"),
];

/// LRCLIB asks clients to say who they are; the other services are asked the way a
/// browser would ask them.
const AGENT: &str = concat!("Rillune/", env!("CARGO_PKG_VERSION"), " (native music player)");

impl Provider {
    /// Riff's chain, with the two services that already know the song first: LRCLIB
    /// for its open catalogue, then the service the song is playing from, then the
    /// three catalogues that are searched by title.
    pub const ALL: [Provider; 6] = [
        Provider::Lrclib,
        Provider::YouTubeMusic,
        Provider::Tidal,
        Provider::NetEase,
        Provider::Kugou,
        Provider::Musixmatch,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Provider::Lrclib => "lrclib",
            Provider::YouTubeMusic => "ytmusic",
            Provider::Tidal => "tidal",
            Provider::NetEase => "netease",
            Provider::Kugou => "kugou",
            Provider::Musixmatch => "musixmatch",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Provider::Lrclib => "LRCLIB",
            Provider::YouTubeMusic => "YouTube Music",
            Provider::Tidal => "TIDAL",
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
            Provider::Tidal if !track.id.starts_with("tidal:") => {
                Some("TIDAL lyrics are only for songs played from TIDAL.".into())
            }
            Provider::Tidal if !crate::source::tidal::signed_in() => {
                Some("Sign in to TIDAL in Settings to use its lyrics.".into())
            }
            Provider::YouTubeMusic | Provider::Tidal => None,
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
            Provider::Tidal => {
                let answer = crate::source::tidal::lyrics(&track.id, ticket)
                    .map_err(|e| anyhow::anyhow!("TIDAL lyrics could not be loaded. {e}"))?;
                Ok(parse::tidal_lyrics(&answer))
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
pub fn look_up(track: &Track, source: &str, ticket: &Ticket) -> Result<Lyrics> {
    let chosen = Provider::from_key(source);
    if let Some(provider) = chosen
        && let Some(why) = provider.unavailable(track)
    {
        anyhow::bail!(why);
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
        return Ok(serde_json::from_slice(&std::fs::read(custom)?)?);
    }
    if track.is_local() {
        let adjacent = Path::new(&track.location).with_extension("lrc");
        if adjacent.is_file() {
            return Lyrics::local(&adjacent);
        }
    }
    if parse::instrumental(&track.title, &track.artist) {
        return Ok(Lyrics::instrumental(""));
    }
    let source = Provider::from_key(source).map_or(AUTO, Provider::key);
    std::fs::create_dir_all(cache)?;
    // The source is part of the name, so changing it in Settings asks again rather
    // than showing what the old source found.
    let file = cache.join(format!(
        "{}.{source}.2.json",
        crate::model::digest(track.id.as_bytes())
    ));
    if let Ok(bytes) = std::fs::read(&file)
        && let Ok(kept) = serde_json::from_slice::<Lyrics>(&bytes)
    {
        return Ok(kept);
    }
    let lyrics = look_up(track, source, ticket)?;
    if !lyrics.lines.is_empty() || lyrics.instrumental {
        std::fs::write(&file, serde_json::to_vec(&lyrics)?)?
    }
    crate::library::trim_artifacts(cache, &["json"], 16 * 1024 * 1024, &[]);
    Ok(lyrics)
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
    std::fs::write(
        cache.join(format!(
            "{}.custom.json",
            crate::model::digest(track.id.as_bytes())
        )),
        serde_json::to_vec(lyrics)?,
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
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
