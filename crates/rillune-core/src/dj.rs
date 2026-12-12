//! The DJ: sets made out of the day's mixes and the listener's own history, each with a few
//! short lines between its songs that say what was played and why the next one comes. The
//! lines are Rillune's own words over the listener's own data; they are spoken by the
//! computer's or phone's own voice, so nothing is sent anywhere to make them.
/// Off: the system's voices sound too poor for it (the user, 2026-12-10). Kept for a better voice.
pub const ON: bool = false;

use crate::{
    mixes::Kept,
    model::Track,
    recommend::Heard,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One set: its songs, and what is said before some of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Set {
    pub key: String,
    pub title: String,
    pub note: String,
    pub tracks: Vec<Track>,
    /// Before the song at this place, these words.
    pub lines: Vec<(usize, String)>,
}

impl Set {
    /// What is said as the song at `index` begins, if anything.
    pub fn line(&self, index: usize) -> Option<&str> {
        self.lines.iter().find(|(i, _)| *i == index).map(|(_, l)| l.as_str())
    }
}

const SEASONS: [&str; 4] = ["winter", "spring", "summer", "autumn"];

/// The season and year a time was in, as a person would say it: "last spring", "in 2023".
fn when(at: i64, now: i64) -> String {
    let date = |t: i64| crate::stats::date(t.max(0) as u64);
    let (d, n) = (date(at), date(now));
    let year: i64 = d[..4].parse().unwrap_or(0);
    let this: i64 = n[..4].parse().unwrap_or(0);
    let month: usize = d[5..7].parse().unwrap_or(1);
    let season = SEASONS[(month % 12) / 3];
    match this - year {
        0 => format!("this {season}"),
        1 => format!("last {season}"),
        _ => format!("in {year}"),
    }
}

/// The sets for today, out of what the mixes and the history hold. Two of them at least for
/// anyone who has played anything; none for someone who has not.
pub fn sets(kept: &Kept, heard: &[Heard], now: i64) -> Vec<Set> {
    let by_id: HashMap<&str, &Heard> = heard.iter().map(|h| (h.track.id.as_str(), h)).collect();
    let fresh = kept.mix("new").map(|m| m.tracks.clone()).unwrap_or_default();
    let mut out = Vec::new();
    // What was loved a year ago, with something new now and then.
    let year = 365 * 86_400;
    let mut loved: Vec<&Heard> = heard.iter().filter(|h| h.plays >= 3 && now - h.at > 60 * 86_400 && now - h.at < 2 * year).collect();
    loved.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| a.track.id.cmp(&b.track.id)));
    if loved.len() >= 6 {
        let mut tracks = Vec::new();
        let mut new = fresh.iter();
        for (i, h) in loved.iter().take(18).enumerate() {
            tracks.push(h.track.clone());
            if i % 3 == 2
                && let Some(t) = new.next()
            {
                tracks.push(t.clone());
            }
        }
        let then = when(loved[0].at, now);
        out.push(speak(Set { key: "dj-loved".into(), title: format!("Songs you loved {then}, and a few you have not heard"), note: "Your DJ, from your own history".into(), tracks, lines: Vec::new() }, &by_id, now));
    }
    if fresh.len() >= 6 {
        out.push(speak(Set { key: "dj-new".into(), title: "New for you".into(), note: "Artists like yours, none of it heard yet".into(), tracks: fresh.iter().take(20).cloned().collect(), lines: Vec::new() }, &by_id, now));
    }
    for (key, title, note) in [("long", "Back then", "What you could not stop playing, months ago"), ("repeat", "On repeat", "This month, as you played it")] {
        if let Some(m) = kept.mix(key).filter(|m| m.tracks.len() >= 6) {
            out.push(speak(Set { key: format!("dj-{key}"), title: title.into(), note: note.into(), tracks: m.tracks.iter().take(20).cloned().collect(), lines: Vec::new() }, &by_id, now));
        }
    }
    out
}

/// The words of a set: a welcome, then before every third or fourth song what was played and
/// why the next one comes.
fn speak(mut set: Set, by_id: &HashMap<&str, &Heard>, now: i64) -> Set {
    let Some(first) = set.tracks.first() else { return set };
    let mut lines = vec![(0, format!("Hey, it's your DJ. {}. First up: {} by {}.", sentence(&set.title), first.title, first.artist))];
    let mut i = 3;
    while i < set.tracks.len() {
        let (before, next) = (&set.tracks[i - 1], &set.tracks[i]);
        let why = match by_id.get(next.id.as_str()) {
            Some(h) if h.plays >= 5 => format!("Next, one you played {} times {}: {} by {}.", h.plays, when(h.at, now), next.title, next.artist),
            Some(h) => format!("Next, back to {} by {}, last heard {}.", next.title, next.artist, when(h.at, now)),
            None if before.artist != next.artist && !before.artist.is_empty() => format!("Something new now: {}, who sounds a lot like {}. This is {}.", next.artist, before.artist, next.title),
            None => format!("Something you have not heard yet: {} by {}.", next.title, next.artist),
        };
        lines.push((i, format!("That was {}. {why}", before.title)));
        i += if i % 2 == 0 { 4 } else { 3 };
    }
    set.lines = lines;
    set
}

fn sentence(title: &str) -> String {
    let mut c = title.chars();
    match c.next() {
        Some(f) => format!("Tonight: {}{}", f.to_lowercase(), c.as_str()),
        None => String::new(),
    }
}

/// About how long a line takes to say, so the music can stay low meanwhile.
pub fn seconds(line: &str) -> f32 {
    (line.split_whitespace().count() as f32 / 2.6).clamp(1.5, 20.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixes::Mix;

    const NOW: i64 = 1_800_000_000;
    fn song(i: usize, artist: &str) -> Track {
        Track { id: format!("s{i}"), title: format!("Song {i}"), artist: artist.into(), ..Track::default() }
    }

    #[test]
    fn a_set_has_its_songs_and_says_why_between_them() {
        let heard: Vec<Heard> = (0..12).map(|i| Heard { track: song(i, &format!("Artist {}", i % 4)), at: NOW - 300 * 86_400, plays: 9 - (i as u32 % 5), skips: 0 }).collect();
        let new: Vec<Track> = (100..110).map(|i| song(i, &format!("New {i}"))).collect();
        let kept = Kept { mixes: vec![Mix { key: "new".into(), tracks: new, ..Mix::default() }], ..Kept::default() };
        let made = super::sets(&kept, &heard, NOW);
        let loved = made.iter().find(|s| s.key == "dj-loved").expect("a set of what was loved");
        assert!(loved.title.starts_with("Songs you loved last ") || loved.title.contains(" in "), "{}", loved.title);
        assert!(loved.tracks.iter().any(|t| t.id.starts_with("s10")) || loved.tracks.iter().any(|t| t.artist.starts_with("New")), "new songs are woven in");
        assert!(loved.line(0).is_some_and(|l| l.starts_with("Hey, it's your DJ.")));
        let spoken: Vec<_> = loved.lines.iter().skip(1).collect();
        assert!(!spoken.is_empty() && spoken.iter().all(|(i, l)| *i > 0 && l.starts_with("That was ")), "{spoken:?}");
        assert!(spoken.windows(2).all(|w| w[1].0 - w[0].0 >= 3), "not after every song");
        assert!(made.iter().any(|s| s.key == "dj-new"));
        // Someone who has played nothing has no DJ yet.
        assert!(super::sets(&Kept::default(), &[], NOW).is_empty());
    }

    #[test]
    fn a_time_is_said_as_a_person_would() {
        let day = 86_400;
        assert!(when(NOW - 30 * day, NOW).starts_with("this ") || when(NOW - 30 * day, NOW).starts_with("last "));
        assert!(when(NOW - 3 * 365 * day, NOW).starts_with("in "));
        assert!((1.5..=20.).contains(&seconds("That was Late Trains. Next, something new.")));
    }
}

/// Say a line aloud with the computer's own voice, without waiting. Windows reads it with its
/// speech built in, a Mac with `say`, Linux with speech-dispatcher or eSpeak if there is one.
/// The words go to the program on its input, never through a shell.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn say_aloud(line: &str) -> std::io::Result<std::process::Child> {
    use crate::process::CommandExt as _;
    use std::{io::Write, process::{Command, Stdio}};
    let line: String = line.chars().filter(|c| !c.is_control()).take(600).collect();
    if cfg!(windows) {
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Speak([Console]::In.ReadToEnd())"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .without_console()
            .spawn()?;
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(line.as_bytes());
        }
        return Ok(child);
    }
    if cfg!(target_os = "macos") {
        return Command::new("say").arg("--").arg(&line).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    Command::new("spd-say").arg("-e").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().or_else(|_| Command::new("espeak-ng").arg("--stdin").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()).map(|mut child| {
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(line.as_bytes());
        }
        child
    })
}

/// A set being played: where it begins in the queue, which line was said last, and when the
/// music may come back up.
#[derive(Default)]
pub struct Playing {
    pub set: Option<Set>,
    /// The id of the set's first song, to know when the queue is another one.
    first: String,
    said: Option<usize>,
    pub low_until: Option<std::time::Instant>,
}

impl Playing {
    pub fn start(&mut self, set: Set) {
        self.first = set.tracks.first().map(|t| t.id.clone()).unwrap_or_default();
        self.set = Some(set);
        self.said = None;
    }
    /// The line due now, if the song at `index` of the queue is one a line comes before. A
    /// queue that is no longer the set ends it.
    pub fn due(&mut self, queue: &crate::model::Queue) -> Option<String> {
        let set = self.set.as_ref()?;
        if queue.tracks.first().map(|t| t.id.as_str()) != Some(self.first.as_str()) {
            self.set = None;
            return None;
        }
        let index = queue.current?;
        if self.said == Some(index) {
            return None;
        }
        self.said = Some(index);
        set.line(index).map(str::to_owned)
    }
}
