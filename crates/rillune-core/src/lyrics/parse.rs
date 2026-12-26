//! What each lyrics service answers, read without touching the network.
//!
//! Every function here takes an answer that has already arrived and turns it into
//! `Lyrics`, or into the one id the next request needs. Keeping them apart from the
//! requests is what lets each one be checked against an answer saved under
//! `tests/fixtures/lyrics/`.

use super::Lyrics;
use crate::model::Track;
use base64::Engine;
use serde_json::Value;

/// The words of a title or an artist, lower case, with punctuation dropped.
fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Riff's `isInstrumentalOrBreakcore`: a title that says nobody sings on it. Looking
/// such a song up only ever finds the words of the song it is a backing track for.
pub fn instrumental(title: &str, artist: &str) -> bool {
    const MARKS: [&[&str]; 9] = [
        &["instrumental"],
        &["breakcore"],
        &["type", "beat"],
        &["backing", "track"],
        &["minus", "one"],
        &["minusovka"],
        &["минусовка"],
        &["karaoke", "version"],
        &["karaoke", "mix"],
    ];
    let words = tokens(&format!("{title} {artist}"));
    MARKS.iter().any(|mark| {
        words
            .windows(mark.len())
            .any(|run| run.iter().zip(mark.iter()).all(|(a, b)| a == b))
    })
}

/// Removes the bracketed parts of `text` that `drop` picks out, keeping the rest.
fn without_brackets(text: &str, drop: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') { ')' } else { ']' };
        out.push_str(&rest[..open]);
        let Some(length) = rest[open + 1..].find(close) else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inner = &rest[open + 1..open + 1 + length];
        if !drop(inner) {
            out.push_str(&rest[open..open + 2 + length]);
        }
        rest = &rest[open + 2 + length..];
    }
    out.push_str(rest);
    out
}

/// Riff's `normalizeLyricMeta`: a title or an artist with the parts that only describe
/// the upload taken off ("(Official Video)", "- Topic"), compared word for word.
pub fn normalize(text: &str) -> String {
    const UPLOAD: [&str; 10] = [
        "official",
        "audio",
        "video",
        "lyric",
        "lyrics",
        "visualizer",
        "hd",
        "hq",
        "4k",
        "mv",
    ];
    let lower = text.trim().to_lowercase();
    let lower = lower
        .strip_suffix("- topic")
        .or_else(|| lower.strip_suffix("-topic"))
        .unwrap_or(&lower);
    let kept = without_brackets(lower, |inner| {
        tokens(inner).iter().any(|word| UPLOAD.contains(&word.as_str()))
    });
    tokens(&kept).join(" ")
}

/// A title with every bracket, featured guest and dash suffix taken off: "Song" for
/// "Song (feat. X) - 2011 Remaster". Two titles that only agree this far are the same
/// song only when their lengths agree as well.
fn base_title(text: &str) -> String {
    let kept = without_brackets(text, |_| true);
    let lower = kept.to_lowercase();
    let mut cut = lower.len();
    for marker in [" feat.", " feat ", " ft.", " ft ", " featuring ", " - "] {
        if let Some(at) = lower.find(marker) {
            cut = cut.min(at);
        }
    }
    tokens(&lower[..cut]).join(" ")
}

/// The separate names in an artist credit: "A & B feat. C" is A, B and C.
fn artists(text: &str) -> Vec<String> {
    let mut lower = format!(" {} ", text.to_lowercase());
    for separator in [
        ",", "&", "/", ";", "、", "，", " x ", " and ", " feat. ", " feat ", " ft. ", " ft ",
        " featuring ", " with ", " vs. ", " vs ",
    ] {
        lower = lower.replace(separator, "\u{1}");
    }
    lower
        .split('\u{1}')
        .map(normalize)
        .filter(|name| !name.is_empty())
        .collect()
}

fn same_artist(asked: &str, found: &str) -> bool {
    let (a, b) = (normalize(asked), normalize(found));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let found = artists(found);
    artists(asked).iter().any(|name| found.contains(name))
}

/// Riff's `isStrictLyricMatch`, with one allowance. A service's answer is used only
/// when it is the song asked for: the same title and one of the same artists. A wrong
/// answer is worse than none, because words from a different song scroll past with
/// complete confidence. Titles that differ only in a bracket or a "feat." are allowed
/// through when both lengths are known and agree within three seconds.
pub fn matches(track: &Track, title: &str, artist: &str, seconds: f64) -> bool {
    if instrumental(title, artist) || !same_artist(&track.artist, artist) {
        return false;
    }
    let known = track.duration > 0. && seconds > 0.;
    let close = |limit: f64| !known || (track.duration - seconds).abs() <= limit;
    let (asked, found) = (normalize(&track.title), normalize(title));
    if asked.is_empty() || found.is_empty() {
        return false;
    }
    if asked == found {
        return close(4.);
    }
    let (asked, found) = (base_title(&track.title), base_title(title));
    known && !asked.is_empty() && asked == found && close(3.)
}

/// The names a song should be looked up by, best first. An upload often carries its artist
/// in its title ("The Neighbourhood - Reflections"), by the artist themselves or by
/// somebody else altogether.
pub fn names(track: &Track) -> Vec<Track> {
    let title = track.title.split(" | ").next().unwrap_or_default().trim();
    let plain = Track { title: title.to_owned(), artist: query_artist(&track.artist), ..track.clone() };
    let mut out = Vec::new();
    for dash in [" - ", " \u{2013} ", " \u{2014} "] {
        let Some((who, what)) = title.split_once(dash) else { continue };
        let (who, what) = (who.trim(), what.trim());
        if who.is_empty() || what.is_empty() {
            continue;
        }
        let part = |whole: &str, piece: &str| !piece.is_empty() && whole.contains(piece);
        let (artist, left, right) = (normalize(&plain.artist), normalize(who), normalize(what));
        if part(&artist, &left) || part(&left, &artist) {
            // "Artist - Song", by the artist: the song alone.
            out.push(Track { title: what.to_owned(), ..plain.clone() });
        } else if part(&artist, &right) || part(&right, &artist) && !artist.is_empty() {
            out.push(Track { title: who.to_owned(), ..plain.clone() });
        } else {
            // Uploaded by somebody else: as it is, then as it reads.
            out.push(plain.clone());
            out.push(Track { title: what.to_owned(), artist: who.to_owned(), ..plain.clone() });
        }
        break;
    }
    if out.is_empty() {
        out.push(plain);
    }
    out
}

/// Riff's `sanitizeForLyrics`: the title as a search box should see it, without the
/// brackets and guests that make a search miss.
pub fn query_title(title: &str) -> String {
    let base = without_brackets(title, |_| true);
    // Some letters take more or fewer bytes in lower case, and the place would be another one.
    let lower = base.to_ascii_lowercase();
    let mut cut = base.len();
    for marker in [" feat.", " feat ", " ft.", " ft ", " featuring "] {
        if let Some(at) = lower.find(marker) {
            cut = cut.min(at);
        }
    }
    let cleaned = base[..cut].split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        title.trim().to_owned()
    } else {
        cleaned
    }
}

/// The artist as a search box should see it: no "- Topic" and no "VEVO".
pub fn query_artist(artist: &str) -> String {
    let trimmed = artist.trim();
    let trimmed = trimmed.strip_suffix(" - Topic").unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix("VEVO").unwrap_or(trimmed);
    trimmed.trim().to_owned()
}

/// A line that credits the writers rather than being sung: "作词 : …" from NetEase,
/// "Lyrics by：…" from Kugou. Shown as a lyric, it sits on screen through the intro.
pub fn credit_line(text: &str) -> bool {
    const LABELS: [&str; 22] = [
        "作词",
        "作曲",
        "编曲",
        "制作人",
        "制作",
        "监制",
        "混音",
        "母带",
        "录音",
        "和声",
        "词",
        "曲",
        "lyrics by",
        "lyricist",
        "composed by",
        "composer",
        "produced by",
        "producer",
        "written by",
        "writer",
        "arranged by",
        "mixed by",
    ];
    let lower = text.trim().to_lowercase();
    // The label is whatever comes before the colon, kept short: NetEase often follows
    // the Chinese label with more words ("作词Lyrics : …", "制作协力Produce Cooperation : …").
    let Some((head, _)) = lower.split_once([':', '：']) else {
        return false;
    };
    head.chars().count() <= 32 && LABELS.iter().any(|label| head.starts_with(label))
}

/// Drops credit lines and a first line that only repeats the title and artist.
fn without_credits(mut lyrics: Lyrics, track: Option<&Track>) -> Lyrics {
    let heading = track.map(|t| {
        [
            normalize(&format!("{} {}", t.title, t.artist)),
            normalize(&format!("{} {}", t.artist, t.title)),
        ]
    });
    let mut kept_lines = Vec::with_capacity(lyrics.lines.len());
    let mut kept_words = Vec::with_capacity(lyrics.words.len());
    let mut words = std::mem::take(&mut lyrics.words).into_iter();
    // Before the first sung line, a credits block can name anyone ("出品人 : …",
    // "OP/SP : …") and end in a bracketed rights notice. Every "name : value" line and
    // every 【…】 line there is dropped; past the first sung line only known labels are.
    let mut leading = true;
    for (index, line) in std::mem::take(&mut lyrics.lines).into_iter().enumerate() {
        let stamped = words.next().unwrap_or_default();
        let repeats_heading = index == 0
            && heading
                .as_ref()
                .is_some_and(|h| h.contains(&normalize(&line.1)));
        let text = line.1.trim();
        let credits_block = leading
            && (text.split_once([':', '：']).is_some_and(|(head, _)| head.chars().count() <= 32)
                || (text.starts_with('【') && text.ends_with('】')));
        if credit_line(&line.1) || repeats_heading || credits_block || text.is_empty() && leading {
            continue;
        }
        leading = false;
        kept_lines.push(line);
        kept_words.push(stamped);
    }
    lyrics.lines = kept_lines;
    lyrics.words = if lyrics.synchronized {
        kept_words
    } else {
        Vec::new()
    };
    lyrics.synchronized = lyrics.synchronized && !lyrics.lines.is_empty();
    lyrics
}

/// Text that came through a broken decoder. Riff refuses lyrics with the replacement
/// character in them rather than show a song full of boxes.
fn readable(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains('\u{FFFD}')
}

fn parsed(text: &str, credit: &str) -> Option<Lyrics> {
    // Kugou's files start with a byte order mark, which would hide the first stamp.
    let text = text.trim_start_matches('\u{FEFF}');
    if !readable(text) {
        return None;
    }
    let mut lyrics = Lyrics::parse(text);
    lyrics.credit = credit.into();
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

/// One scalar of the small YAML LRCLIB writes: double quoted with backslash escapes,
/// single quoted with doubled quotes, or bare.
fn scalar(text: &str) -> String {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let code: String = chars.by_ref().take(4).collect();
                        if let Some(c) = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32)
                        {
                            out.push(c)
                        }
                    }
                    Some(other) => out.push(other),
                    None => break,
                },
                c => out.push(c),
            }
        }
        out
    } else if let Some(inner) = text.strip_prefix('\'') {
        inner
            .strip_suffix('\'')
            .unwrap_or(inner)
            .replace("''", "'")
    } else {
        text.to_owned()
    }
}

/// LRCLIB's `lyricsfile`: a YAML document with every line and, where somebody timed
/// them, every word. It is the only place LRCLIB keeps word timing, which is what the
/// karaoke sweep needs. Only the `lines` list is read.
pub fn lyricsfile(text: &str) -> Option<Lyrics> {
    struct Line {
        at: f64,
        text: String,
        words: Vec<(f64, String)>,
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut inside = false;
    let mut item_indent: Option<usize> = None;
    for raw in text.lines().take(40_000) {
        let indent = raw.len() - raw.trim_start().len();
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if indent == 0 && !line.starts_with("- ") {
            inside = line == "lines:";
            continue;
        }
        if !inside {
            continue;
        }
        let (item, field) = match line.strip_prefix("- ") {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        let Some((key, value)) = field.split_once(':') else {
            continue;
        };
        let level = *item_indent.get_or_insert(indent);
        let word = indent > level + usize::from(!item) * 2 || (item && indent > level);
        match (item, word) {
            (true, false) => lines.push(Line {
                at: f64::NAN,
                text: String::new(),
                words: Vec::new(),
            }),
            (true, true) => {
                if let Some(current) = lines.last_mut() {
                    current.words.push((f64::NAN, String::new()))
                }
            }
            _ => {}
        }
        let Some(current) = lines.last_mut() else {
            continue;
        };
        match (key.trim(), word) {
            ("text", false) => current.text = scalar(value),
            ("start_ms", false) => current.at = scalar(value).parse::<f64>().unwrap_or(f64::NAN) / 1000.,
            ("text", true) => {
                if let Some(w) = current.words.last_mut() {
                    w.1 = scalar(value)
                }
            }
            ("start_ms", true) => {
                if let Some(w) = current.words.last_mut() {
                    w.0 = scalar(value).parse::<f64>().unwrap_or(f64::NAN) / 1000.
                }
            }
            _ => {}
        }
    }
    let mut lines: Vec<Line> = lines
        .into_iter()
        .filter(|line| line.at.is_finite() && line.at >= 0. && !line.text.trim().is_empty())
        .take(4000)
        .collect();
    if lines.is_empty() {
        return None;
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut lyrics = Lyrics {
        synchronized: true,
        ..Lyrics::default()
    };
    for line in lines {
        let words: Vec<(f64, String)> = line
            .words
            .into_iter()
            .filter(|(at, text)| at.is_finite() && !text.is_empty())
            .collect();
        let text: String = line.text.chars().filter(|c| !c.is_control()).take(500).collect();
        lyrics.lines.push((line.at, text.trim().to_owned()));
        lyrics.words.push(words);
    }
    Some(lyrics)
}

/// One LRCLIB record, already known to be the right song.
fn lrclib_lyrics(v: &Value) -> Option<Lyrics> {
    if v["instrumental"].as_bool() == Some(true) {
        return Some(Lyrics::instrumental("LRCLIB"));
    }
    let worded = v["lyricsfile"]
        .as_str()
        .filter(|text| readable(text))
        .and_then(lyricsfile)
        .filter(|l| l.words.iter().any(|w| !w.is_empty()));
    let mut lyrics = worded
        .or_else(|| parsed(v["syncedLyrics"].as_str().unwrap_or_default(), "LRCLIB"))
        .or_else(|| parsed(v["plainLyrics"].as_str().unwrap_or_default(), "LRCLIB"))?;
    lyrics.credit = "LRCLIB".into();
    Some(lyrics)
}

fn lrclib_names(v: &Value) -> (&str, &str, f64) {
    (
        v["trackName"]
            .as_str()
            .or_else(|| v["name"].as_str())
            .unwrap_or_default(),
        v["artistName"].as_str().unwrap_or_default(),
        v["duration"].as_f64().unwrap_or(0.),
    )
}

/// LRCLIB's `/api/get`: one record, used only when it is the song asked for.
pub fn lrclib_record(v: &Value, track: &Track) -> Option<Lyrics> {
    let (title, artist, seconds) = lrclib_names(v);
    matches(track, title, artist, seconds)
        .then(|| lrclib_lyrics(v))
        .flatten()
}

/// LRCLIB's `/api/search`: a list of uploads, many of them the same song under a
/// title like "Artist - Song". The ones that are the song asked for are ranked timed
/// first, then by how close their length is.
pub fn lrclib_search(v: &Value, track: &Track) -> Option<Lyrics> {
    let mut found: Vec<&Value> = v
        .as_array()?
        .iter()
        .filter(|item| {
            let (title, artist, seconds) = lrclib_names(item);
            matches(track, title, artist, seconds)
        })
        .collect();
    let untimed = |item: &Value| {
        item["syncedLyrics"]
            .as_str()
            .is_none_or(|text| text.trim().is_empty())
    };
    let distance = |item: &Value| {
        let seconds = item["duration"].as_f64().unwrap_or(0.);
        if track.duration > 0. && seconds > 0. {
            (track.duration - seconds).abs()
        } else {
            f64::MAX
        }
    };
    found.sort_by(|a, b| {
        untimed(a)
            .cmp(&untimed(b))
            .then(distance(a).total_cmp(&distance(b)))
    });
    found.into_iter().find_map(lrclib_lyrics)
}

/// NetEase's song search: the id of the first result that is the song asked for.
pub fn netease_song(v: &Value, track: &Track) -> Option<u64> {
    v["result"]["songs"].as_array()?.iter().find_map(|song| {
        let people = if song["artists"].is_array() {
            &song["artists"]
        } else {
            &song["ar"]
        };
        let artist = people
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|a| a["name"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let milliseconds = song["duration"]
            .as_f64()
            .or_else(|| song["dt"].as_f64())
            .unwrap_or(0.);
        matches(
            track,
            song["name"].as_str().unwrap_or_default(),
            &artist,
            milliseconds / 1000.,
        )
        .then(|| song["id"].as_u64())
        .flatten()
    })
}

fn cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}')
}

/// A `(start,length,0)` stamp at the head of `text`: its start in milliseconds and
/// how many bytes the stamp takes.
fn yrc_stamp(text: &str) -> Option<(u64, usize)> {
    let inner = text.strip_prefix('(')?;
    // Looked for no further than three numbers reach: a line of nothing but brackets would
    // else be read from each of them to its end.
    let close = inner.bytes().take(64).position(|b| b == b')')?;
    let mut parts = inner[..close].split(',');
    let start = parts.next()?.trim().parse::<u64>().ok()?;
    parts.next()?.trim().parse::<u64>().ok()?;
    parts.all(|p| p.trim().parse::<i64>().is_ok()).then_some((start, close + 2))
}

/// NetEase's YRC: `[line start,length](word start,length,0)word(…)word`, all in
/// milliseconds. Pieces are joined into words the way Riff's `parseYrcWords` does: a
/// piece that does not end in a space runs on into the next, and each CJK character is
/// a word of its own. Each word keeps its trailing space, as an enhanced LRC word does,
/// so the words still read as the line when they are put back together.
pub fn yrc(text: &str) -> Lyrics {
    let mut lines: Vec<(f64, String, Vec<(f64, String)>)> = Vec::new();
    for raw in text.lines().take(4000) {
        let line = raw.trim();
        let Some(close) = line.strip_prefix('[').and_then(|l| l.find(']')) else {
            continue;
        };
        let Some(start) = line[1..close + 1]
            .split(',')
            .next()
            .and_then(|s| s.trim().parse::<u64>().ok())
        else {
            continue;
        };
        let mut rest = &line[close + 2..];
        let mut pieces: Vec<(f64, String)> = Vec::new();
        while let Some((at, length)) = yrc_stamp(rest) {
            rest = &rest[length..];
            // The piece runs to the next stamp, so a sung "(oh)" stays in the words.
            let mut end = rest.len();
            let mut from = 0;
            while let Some(open) = rest[from..].find('(') {
                if yrc_stamp(&rest[from + open..]).is_some() {
                    end = from + open;
                    break;
                }
                from += open + 1;
            }
            pieces.push((at as f64 / 1000., rest[..end].to_owned()));
            rest = &rest[end..];
        }
        let sung: String = pieces.iter().map(|(_, p)| p.as_str()).collect();
        let sung: String = sung.chars().filter(|c| !c.is_control()).take(500).collect();
        let sung = sung.trim().to_owned();
        if sung.is_empty() || credit_line(&sung) {
            continue;
        }
        let mut words: Vec<(f64, String)> = Vec::new();
        let mut current: Option<(f64, String)> = None;
        for (at, piece) in pieces {
            if piece.chars().any(cjk) {
                words.extend(current.take());
                words.push((at, piece));
                continue;
            }
            match &mut current {
                Some((_, word)) => word.push_str(&piece),
                None => current = Some((at, piece)),
            }
            if current
                .as_ref()
                .is_some_and(|(_, word)| word.ends_with(char::is_whitespace))
            {
                words.extend(current.take());
            }
        }
        words.extend(current);
        words.retain(|(_, word)| !word.trim().is_empty());
        lines.push((start as f64 / 1000., sung, words));
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let synchronized = !lines.is_empty();
    let (lines, words) = lines.into_iter().map(|(at, text, w)| ((at, text), w)).unzip();
    Lyrics {
        lines,
        words,
        synchronized,
        ..Lyrics::default()
    }
}

/// NetEase's `song/lyric` answer: word-timed YRC where it has it, timed LRC otherwise.
/// A song NetEase marks as pure music is reported as instrumental.
pub fn netease_lyrics(v: &Value) -> Option<Lyrics> {
    let lrc = v["lrc"]["lyric"].as_str().unwrap_or_default();
    if v["pureMusic"].as_bool() == Some(true) || lrc.contains("纯音乐，请欣赏") {
        return Some(Lyrics::instrumental("NetEase"));
    }
    if let Some(text) = v["yrc"]["lyric"].as_str().filter(|t| readable(t)) {
        let mut lyrics = yrc(text);
        if lyrics.synchronized {
            lyrics.credit = "NetEase".into();
            return Some(lyrics);
        }
    }
    let lyrics = without_credits(parsed(lrc, "NetEase")?, None);
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

/// Kugou's search: the id and access key of the first candidate that is the song.
pub fn kugou_candidate(v: &Value, track: &Track) -> Option<(String, String)> {
    v["candidates"].as_array()?.iter().find_map(|candidate| {
        let id = candidate["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| candidate["id"].as_u64().map(|id| id.to_string()))?;
        let key = candidate["accesskey"].as_str()?.to_owned();
        let milliseconds = candidate["duration"].as_f64().unwrap_or(0.);
        matches(
            track,
            candidate["song"].as_str().unwrap_or_default(),
            candidate["singer"].as_str().unwrap_or_default(),
            milliseconds / 1000.,
        )
        .then_some((id, key))
    })
}

/// Kugou's download: timed LRC, base64 encoded, with a credits block at the top.
pub fn kugou_lyrics(v: &Value, track: &Track) -> Option<Lyrics> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(v["content"].as_str()?.trim())
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let lyrics = without_credits(parsed(&text, "Kugou")?, Some(track));
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

/// The token Musixmatch's desktop app is given. A listener the service does not trust
/// is handed a token of zeros, and every answer to it is a decoy: a different song
/// with made-up words. Such a token is treated as no token.
pub fn musixmatch_token(v: &Value) -> Option<String> {
    v["message"]["body"]["user_token"]
        .as_str()
        .filter(|token| token.len() >= 16 && !token.chars().all(|c| c == '0'))
        .filter(|token| !token.starts_with("UpgradeOnly"))
        .map(str::to_owned)
}

/// Whether Musixmatch turned the request away (a captcha, or an expired token).
pub fn musixmatch_refused(v: &Value) -> bool {
    let header = &v["message"]["header"];
    header["status_code"].as_u64() == Some(401) || header["hint"].as_str() == Some("captcha")
}

/// Musixmatch's own subtitle format: a JSON list of lines with their start time.
fn musixmatch_subtitles(text: &str) -> Option<Lyrics> {
    let list: Vec<Value> = serde_json::from_str(text).ok()?;
    let mut lyrics = Lyrics {
        synchronized: true,
        credit: "Musixmatch".into(),
        ..Lyrics::default()
    };
    for line in list.iter().take(4000) {
        let at = line["time"]["total"].as_f64().filter(|t| t.is_finite() && *t >= 0.)?;
        let text: String = line["text"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(500)
            .collect();
        lyrics.lines.push((at, text));
        lyrics.words.push(Vec::new());
    }
    lyrics.lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

/// `macro.subtitles.get`: the track Musixmatch matched, its timed lines and its plain
/// words. The match is checked here, because Musixmatch answers every question with
/// some song, and for an untrusted caller it is always the wrong one.
pub fn musixmatch_lyrics(v: &Value, track: &Track) -> Option<Lyrics> {
    let calls = &v["message"]["body"]["macro_calls"];
    let found = &calls["matcher.track.get"]["message"]["body"]["track"];
    let found = if found.is_object() {
        found
    } else {
        &calls["track.get"]["message"]["body"]["track"]
    };
    if !matches(
        track,
        found["track_name"].as_str().unwrap_or_default(),
        found["artist_name"].as_str().unwrap_or_default(),
        found["track_length"].as_f64().unwrap_or(0.),
    ) {
        return None;
    }
    if found["instrumental"].as_u64() == Some(1) {
        return Some(Lyrics::instrumental("Musixmatch"));
    }
    let subtitle = calls["track.subtitles.get"]["message"]["body"]["subtitle_list"][0]
        ["subtitle"]["subtitle_body"]
        .as_str()
        .unwrap_or_default();
    let timed = if subtitle.trim_start().starts_with("[{") {
        musixmatch_subtitles(subtitle)
    } else {
        parsed(subtitle, "Musixmatch").filter(|l| l.synchronized)
    };
    if timed.is_some() {
        return timed;
    }
    // The plain words end with a notice that is not part of the song.
    let body = calls["track.lyrics.get"]["message"]["body"]["lyrics"]["lyrics_body"]
        .as_str()
        .unwrap_or_default();
    let body = body.split("*******").next().unwrap_or_default();
    let body = body.trim_end().trim_end_matches("...").trim_end();
    parsed(body, "Musixmatch")
}


/// YouTube Music's lyrics page, already split into its words and its footer ("Source:
/// Musixmatch"). The words are plain: the web client is never given their timing.
pub fn ytm_text(text: &str, footer: &str) -> Option<Lyrics> {
    let mut lyrics = parsed(text, "YouTube Music")?;
    let footer = footer.trim();
    if !footer.is_empty() {
        lyrics.credit = format!("YouTube Music · {footer}");
    }
    Some(lyrics)
}

/// The same, read from a whole lyrics browse answer.
pub fn ytm_lyrics(v: &Value) -> Option<Lyrics> {
    let (text, footer) = crate::source::ytm::parse::lyrics(v)?;
    ytm_text(&text, &footer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
            .join("tests/fixtures/lyrics")
            .join(name);
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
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

    #[test]
    fn instrumental_titles_are_recognised_by_whole_words() {
        assert!(instrumental("Song (Instrumental)", "Band"));
        assert!(instrumental("Drill type beat", "Producer"));
        assert!(instrumental("Песня (минусовка)", "Артист"));
        assert!(instrumental("Hit (Karaoke Version)", "Band"));
        assert!(!instrumental("Instrumentality", "Band"));
        assert!(!instrumental("Blinding Lights", "The Weeknd"));
    }

    #[test]
    fn matching_takes_off_upload_noise_and_checks_the_length() {
        let track = blinding_lights();
        assert!(matches(&track, "Blinding Lights", "The Weeknd", 200.));
        assert!(matches(&track, "Blinding Lights (Official Audio)", "The Weeknd - Topic", 0.));
        assert!(matches(&track, "Blinding Lights", "The Weeknd, Someone", 201.));
        assert!(!matches(&track, "Blinding Lights", "The Weeknd", 263.));
        assert!(!matches(&track, "The Weeknd - Blinding Lights", "The Weeknd", 200.));
        assert!(!matches(&track, "NOKIA", "Drake", 200.));
        assert!(!matches(&track, "Blinding Lights (Instrumental)", "The Weeknd", 200.));
        // A remaster under a longer title is the same song when the lengths agree.
        assert!(matches(&track, "Blinding Lights - 2020 Remaster", "The Weeknd", 201.));
        assert!(!matches(&track, "Blinding Lights - 2020 Remaster", "The Weeknd", 0.));
    }

    #[test]
    fn queries_lose_brackets_and_guests() {
        assert_eq!(query_title("Song (Official Video) [HD]"), "Song");
        assert_eq!(query_title("Song feat. Guest"), "Song");
        assert_eq!(query_title("(Intro)"), "(Intro)");
        assert_eq!(query_artist("The Weeknd - Topic"), "The Weeknd");
        assert_eq!(query_artist("TheWeekndVEVO"), "TheWeeknd");
    }

    #[test]
    fn a_title_in_letters_that_change_their_size_is_cut_where_it_should() {
        // In lower case the first grows and the others shrink: the place of "feat." moved, and
        // could lie inside a letter.
        assert_eq!(query_title("İİİİ feat. É"), "İİİİ");
        assert_eq!(query_title("ẞKẞé FEAT. B"), "ẞKẞé");
        for t in ["İİİéé ft. x", "KKéééé feat x"] {
            assert!(!query_title(t).contains('x'));
        }
    }

    #[test]
    fn a_line_of_nothing_but_brackets_takes_no_time() {
        let start = std::time::Instant::now();
        assert!(yrc(&format!("[0,1](0,1,0){}", "(".repeat(300_000))).synchronized);
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }

    #[test]
    fn a_broken_answer_is_no_more_than_that() {
        let track = blinding_lights();
        let read = |name: &str| serde_json::to_vec(&fixture(name)).unwrap();
        let some = |v: Value| serde_json::to_vec(&v).unwrap();
        let small = |mut bytes: Vec<u8>, name: &str| {
            assert!(serde_json::from_slice::<Value>(&bytes).is_ok(), "{name}");
            bytes.shrink_to_fit();
            bytes
        };
        let first = |v: Value| Value::Array(v.as_array().into_iter().flatten().take(2).cloned().collect());
        let answers: Vec<Vec<u8>> = vec![
            some(first(fixture("lrclib_search.json"))),
            small(read("lrclib_get.json"), "get"),
            small(read("netease_search.json"), "search"),
            small(read("netease_lyric.json"), "lyric"),
            small(read("kugou_search.json"), "kugou"),
            small(read("kugou_download.json"), "download"),
            small(read("musixmatch_macro_decoy.json"), "macro"),
        ];
        let good: Vec<&[u8]> = answers.iter().map(Vec::as_slice).collect();
        crate::outside::broken::all("lyrics answers", 1500, &good, |b| {
            let Ok(v) = serde_json::from_slice::<Value>(b) else { return };
            let _ = (lrclib_record(&v, &track), lrclib_search(&v, &track), lrclib_lyrics(&v), netease_song(&v, &track), netease_lyrics(&v));
            let _ = (kugou_candidate(&v, &track), kugou_lyrics(&v, &track), musixmatch_token(&v), musixmatch_refused(&v), musixmatch_lyrics(&v, &track), ytm_lyrics(&v));
        });
        // And the texts inside them, which are read by hand.
        let file = "version: \"1.0\"\nlines:\n  - text: \"Hello \\\"you\\\"\"\n    start_ms: 1500\n    words:\n      - text: 'it''s '\n        start_ms: 1500\n  - text: Bare\n    start_ms: 3000\n";
        let words = "{\"t\":0}\n[1000,2000](1000,500,0)Oh (1500,500,0)(yeah)\n[4000,1000](4000,300,0)你(4300,300,0)好\n";
        let title = "İ (Official Video) [HD] feat. ẞ - 2011 Remaster | Lyrics";
        crate::outside::broken::all("lyrics texts", 5000, &[file.as_bytes(), words.as_bytes(), title.as_bytes()], |b| {
            let text = crate::outside::text(b);
            lyricsfile(&text);
            yrc(&text);
            query_title(&text);
            query_artist(&text);
            matches(&track, &text, &text, 200.);
            names(&Track { title: text.clone(), artist: text.chars().take(20).collect(), ..Track::default() });
            instrumental(&text, "");
            credit_line(&text);
        });
    }

    #[test]
    fn lrclib_get_prefers_word_timing_from_the_lyricsfile() {
        let lyrics = lrclib_record(&fixture("lrclib_get.json"), &blinding_lights()).unwrap();
        assert!(lyrics.synchronized);
        assert_eq!(lyrics.credit, "LRCLIB");
        assert_eq!(lyrics.lines[0].1, "I been tryna call");
        assert!((lyrics.lines[0].0 - 27.395).abs() < 1e-6);
        assert_eq!(lyrics.words[0][0], (27.395, "I ".into()));
        assert_eq!(lyrics.words[0].len(), 4);
        // A different song under the same answer is not used.
        let other = Track {
            title: "Save Your Tears".into(),
            ..blinding_lights()
        };
        assert!(lrclib_record(&fixture("lrclib_get.json"), &other).is_none());
    }

    #[test]
    fn a_song_is_looked_up_by_its_own_name() {
        let of = |artist: &str, title: &str| {
            names(&Track { artist: artist.into(), title: title.into(), ..Track::default() })
                .into_iter()
                .map(|t| format!("{}/{}", t.artist, t.title))
                .collect::<Vec<_>>()
        };
        assert_eq!(of("The Neighbourhood", "The Neighbourhood - Reflections"), ["The Neighbourhood/Reflections"]);
        assert_eq!(of("Lil Peep", "Lil Peep - Star Shopping (Official Audio)"), ["Lil Peep/Star Shopping (Official Audio)"]);
        assert_eq!(of("Coldplay", "Yellow"), ["Coldplay/Yellow"]);
        assert_eq!(of("Coldplay", "Yellow - Coldplay"), ["Coldplay/Yellow"]);
        assert_eq!(of("7clouds", "Hozier - Too Sweet | Lyrics"), ["7clouds/Hozier - Too Sweet", "Hozier/Too Sweet"]);
        assert_eq!(of("The Bangles - Topic", "Walk Like an Egyptian"), ["The Bangles/Walk Like an Egyptian"]);
        assert_eq!(of("", "Somebody - Something"), ["/Somebody - Something", "Somebody/Something"]);
    }

    #[test]
    fn lrclib_search_skips_artist_dash_title_uploads() {
        let lyrics = lrclib_search(&fixture("lrclib_search.json"), &blinding_lights()).unwrap();
        assert!(lyrics.synchronized);
        assert!(lyrics.lines.len() > 20);
    }

    #[test]
    fn lyricsfile_reads_lines_and_words_at_either_indent() {
        let lyrics = lyricsfile(
            "version: \"1.0\"\nlines:\n  - text: \"Hello \\\"you\\\"\"\n    start_ms: 1500\n    words:\n      - text: 'it''s '\n        start_ms: 1500\n      - text: \"me\"\n        start_ms: 1900\n  - text: Bare line\n    start_ms: 3000\nmetadata:\n  - text: \"not a line\"\n    start_ms: 0\n",
        )
        .unwrap();
        assert_eq!(lyrics.lines, vec![(1.5, "Hello \"you\"".into()), (3., "Bare line".into())]);
        assert_eq!(lyrics.words[0], vec![(1.5, "it's ".into()), (1.9, "me".into())]);
        assert!(lyrics.words[1].is_empty());
    }

    #[test]
    fn netease_search_picks_the_song_and_its_yrc_words() {
        let id = netease_song(&fixture("netease_search.json"), &blinding_lights()).unwrap();
        assert_eq!(id, 1406633327);
        let lyrics = netease_lyrics(&fixture("netease_lyric.json")).unwrap();
        assert!(lyrics.synchronized);
        assert_eq!(lyrics.credit, "NetEase");
        // The three credit lines at the top are gone; the first sung line is "Yeah".
        assert_eq!(lyrics.lines[0], (23.55, "Yeah".into()));
        assert_eq!(lyrics.lines[1].1, "I've been tryna call");
        assert_eq!(
            lyrics.words[1],
            vec![
                (27.36, "I've ".into()),
                (27.6, "been ".into()),
                (27.69, "tryna ".into()),
                (28.05, "call".into()),
            ]
        );
        assert_eq!(lyrics.lines.len(), lyrics.words.len());
    }

    #[test]
    fn yrc_keeps_parentheses_that_are_sung_and_splits_cjk() {
        let lyrics = yrc("{\"t\":0,\"c\":[]}\n[1000,2000](1000,500,0)Oh (1500,500,0)(yeah)\n[4000,1000](4000,300,0)你(4300,300,0)好\n");
        assert_eq!(lyrics.lines[0].1, "Oh (yeah)");
        assert_eq!(lyrics.words[0], vec![(1., "Oh ".into()), (1.5, "(yeah)".into())]);
        assert_eq!(lyrics.words[1], vec![(4., "你".into()), (4.3, "好".into())]);
    }

    #[test]
    fn netease_without_yrc_falls_back_to_lrc_without_credits() {
        let mut answer = fixture("netease_lyric.json");
        answer["yrc"] = Value::Null;
        let lyrics = netease_lyrics(&answer).unwrap();
        assert!(lyrics.synchronized);
        assert!(lyrics.words.iter().all(|w| w.is_empty()));
        assert!(lyrics.lines.iter().all(|(_, l)| !credit_line(l)));
        assert!(!lyrics.lines[0].1.contains("作词"));
        let pure = serde_json::json!({"pureMusic": true, "lrc": {"lyric": "[00:00.00]纯音乐，请欣赏"}});
        assert!(netease_lyrics(&pure).unwrap().instrumental);
    }

    #[test]
    fn kugou_candidate_and_download_decode() {
        let track = blinding_lights();
        let (id, key) = kugou_candidate(&fixture("kugou_search.json"), &track).unwrap();
        assert_eq!(id, "821332895");
        assert_eq!(key, "CD9F2F53F0971A6057B89D90A5394163");
        let lyrics = kugou_lyrics(&fixture("kugou_download.json"), &track).unwrap();
        assert!(lyrics.synchronized);
        assert_eq!(lyrics.credit, "Kugou");
        // "Blinding Lights - The Weeknd" and the three credits are dropped.
        assert_eq!(lyrics.lines[0].1, "Yeah");
        assert!(lyrics.lines.iter().all(|(_, l)| !l.contains("Composed by")));
    }

    #[test]
    fn musixmatch_decoy_is_refused_and_a_real_match_is_read() {
        let track = blinding_lights();
        // A zero token is the sign of an untrusted caller.
        assert_eq!(musixmatch_token(&fixture("musixmatch_token.json")), None);
        // Asked for Blinding Lights with that token, Musixmatch answers with a
        // different song and invented words. The match check is what catches it.
        let decoy = fixture("musixmatch_macro_decoy.json");
        assert!(musixmatch_lyrics(&decoy, &track).is_none());
        assert!(!musixmatch_refused(&decoy));
        // The same saved answer with the asked-for names written into its track is
        // read as timed lines, which is the path a trusted token takes.
        let mut answer = decoy.clone();
        let found = &mut answer["message"]["body"]["macro_calls"]["matcher.track.get"]["message"]
            ["body"]["track"];
        found["track_name"] = "Blinding Lights".into();
        found["artist_name"] = "The Weeknd".into();
        found["track_length"] = 200.into();
        let lyrics = musixmatch_lyrics(&answer, &track).unwrap();
        assert!(lyrics.synchronized);
        assert_eq!(lyrics.credit, "Musixmatch");
        assert!((lyrics.lines[0].0 - 12.).abs() < 1e-6);
        assert!(musixmatch_subtitles(
            "[{\"text\":\"One\",\"time\":{\"total\":1.5}},{\"text\":\"\",\"time\":{\"total\":3}}]"
        )
        .is_some_and(|l| l.lines.len() == 2 && l.lines[0].0 == 1.5));
        let refused = serde_json::json!({"message": {"header": {"status_code": 401, "hint": "captcha"}}});
        assert!(musixmatch_refused(&refused));
    }

    #[test]
    fn ytm_lyrics_are_plain_with_their_source() {
        let lyrics = ytm_lyrics(&fixture("ytm_lyrics_browse.json")).unwrap();
        assert!(!lyrics.synchronized);
        assert_eq!(lyrics.credit, "YouTube Music · Source: Musixmatch");
        assert!(lyrics.lines.len() > 10);
    }

    #[test]
    fn a_leading_credits_block_is_dropped_whatever_it_names() {
        let lyrics = without_credits(
            Lyrics::parse(
                "[00:05.00] 总监制Executive Producer : 张榕泰\n[00:06.00] OP/SP : 地心引力\n[00:15.51]【本作品声明：未经许可，严禁使用。】\n[00:20.00]第一句\n[00:24.00]Time: is a line now\n",
            ),
            None,
        );
        assert_eq!(lyrics.lines[0].1, "第一句");
        assert_eq!(lyrics.lines[1].1, "Time: is a line now");
        assert_eq!(lyrics.lines.len(), lyrics.words.len());
    }

    #[test]
    fn credit_lines_need_a_label_and_a_colon() {
        assert!(credit_line("作词 : Max Martin"));
        assert!(credit_line("Lyrics by：Max Martin"));
        assert!(credit_line("Produced by: Someone"));
        assert!(credit_line(" 作词Lyrics : 池舟"));
        assert!(credit_line("编曲Arranger : 邱沐阳/梅锦豪"));
        assert!(credit_line(" 制作协力Produce Cooperation : 张榕泰/郭琛"));
        assert!(!credit_line("Words before: a colon"));
        assert!(!credit_line("Producer of my dreams"));
        assert!(!credit_line("I've been tryna call"));
    }
}
