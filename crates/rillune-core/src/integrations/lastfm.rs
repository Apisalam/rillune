//! Last.fm scrobbling, the way Riff does it: a "now playing" note once a song has
//! been heard for a moment, and a scrobble once it has been heard for half its
//! length or four minutes, whichever comes first.
//!
//! The listener brings their own API account (key and secret from
//! <https://www.last.fm/api/account/create>); Rillune ships none. Signing in is
//! Last.fm's desktop flow: ask for a token, open the browser on Last.fm's approval
//! page, and trade the approved token for a session key. The key is kept in the data
//! folder, apart from the settings, and a scrobble that cannot be delivered is kept
//! there too and sent with the next one that can.
//!
//! All the talking happens on one thread that sleeps on its channel; the only time it
//! wakes by itself is the few minutes it waits for the browser approval.

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

const API: &str = "https://ws.audioscrobbler.com/2.0/";
const AUTH_PAGE: &str = "https://www.last.fm/api/auth/";
/// Riff sends "now playing" once a song has played for about a second and a half,
/// so a song skipped straight away is not announced.
pub const NOW_PLAYING_AFTER: f64 = 1.5;
/// Songs shorter than this are never scrobbled, and nothing scrobbles sooner.
pub const SHORTEST: f64 = 25.;
/// Nothing waits longer than four minutes to scrobble.
pub const LONGEST_WAIT: f64 = 240.;
/// A song whose length is not known is treated as this long.
const UNKNOWN_LENGTH: f64 = 180.;
/// Gaps between two looks at the clock longer than this are not counted as heard:
/// the machine slept, or the app was stopped in a debugger.
const LONGEST_GAP: f64 = 2.5;
/// How often the approval is checked while the browser is open, and for how long.
const APPROVAL_EVERY: Duration = Duration::from_secs(3);
const APPROVAL_FOR: Duration = Duration::from_secs(300);
/// Last.fm takes up to fifty scrobbles in one request.
const BATCH: usize = 50;
/// The queue is not allowed to grow past a few weeks of listening.
const QUEUE_LIMIT: usize = 5000;

/// How many seconds of listening a song needs before it is scrobbled, or `None` when
/// it is too short to be scrobbled at all. Zero or less means the length is unknown.
pub fn scrobble_point(duration: f64) -> Option<f64> {
    let length = if duration > 0. {
        duration
    } else {
        UNKNOWN_LENGTH
    };
    if length < SHORTEST {
        return None;
    }
    Some((length * 0.5).clamp(SHORTEST, LONGEST_WAIT))
}

/// What the listening clock says should be sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Due {
    NowPlaying,
    /// Scrobble the song, saying it started at this Unix time.
    Scrobble(i64),
}

/// Counts the seconds a song has actually been heard: paused time, seeking forward
/// and a sleeping machine do not count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clock {
    key: String,
    started: i64,
    heard: f64,
    announced: bool,
    scrobbled: bool,
}

impl Clock {
    /// A song came on. The same key again (a pause and resume, a seek) keeps counting.
    pub fn track(&mut self, key: &str, unix_now: i64) {
        if self.key != key {
            *self = Self {
                key: key.to_string(),
                started: unix_now,
                ..Self::default()
            };
        }
    }
    #[cfg(test)]
    pub fn heard(&self) -> f64 {
        self.heard
    }
    /// `elapsed` is the wall-clock time since the last look, `position` and
    /// `duration` the song's, in seconds.
    pub fn advance(
        &mut self,
        elapsed: f64,
        playing: bool,
        position: f64,
        duration: f64,
        unix_now: i64,
    ) -> Option<Due> {
        if !playing || self.key.is_empty() {
            return None;
        }
        if elapsed > 0. && elapsed < LONGEST_GAP {
            self.heard += elapsed;
        }
        if self.scrobbled {
            // The same song started over (repeat one): it is a new listen.
            if position < 3. && self.heard > SHORTEST {
                let key = std::mem::take(&mut self.key);
                self.track(&key, unix_now);
            }
            return None;
        }
        if !self.announced && self.heard >= NOW_PLAYING_AFTER {
            self.announced = true;
            return Some(Due::NowPlaying);
        }
        if let Some(point) = scrobble_point(duration)
            && self.heard >= point
        {
            self.scrobbled = true;
            return Some(Due::Scrobble(self.started));
        }
        None
    }
}

/// The song as Last.fm should hear about it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration: u32,
}

impl Song {
    /// Riff tidies YouTube's names before it sends them: no "VEVO" or " - Topic"
    /// channel suffix, no "(Official Video)", and "Artist - Title" split apart when
    /// the channel name says nothing better.
    pub fn tidy(title: &str, artist: &str, album: &str, duration: f64) -> Self {
        let mut artist = channel_name(artist);
        let mut title = strip_noise(title.trim());
        if let Some((left, right)) = title.split_once(" - ") {
            let (left, right) = (left.trim(), right.trim());
            if !left.is_empty()
                && !right.is_empty()
                && (artist.is_empty()
                    || artist.eq_ignore_ascii_case("unknown artist")
                    || !artist.to_lowercase().contains(&left.to_lowercase()))
            {
                artist = channel_name(left);
                title = right.to_string();
            }
        }
        Self {
            artist: if artist.is_empty() {
                "Unknown Artist".into()
            } else {
                artist
            },
            title: if title.is_empty() {
                "Untitled".into()
            } else {
                title
            },
            album: album.trim().to_string(),
            duration: duration.max(0.).round() as u32,
        }
    }
}

fn channel_name(artist: &str) -> String {
    let mut artist = artist.trim();
    for suffix in [" - Topic", "VEVO", "Vevo"] {
        if let Some(stripped) = artist.strip_suffix(suffix) {
            artist = stripped.trim_end();
        }
    }
    artist.to_string()
}

/// Bracketed words that say something about the upload rather than the song.
fn strip_noise(title: &str) -> String {
    const NOISE: [&str; 22] = [
        "official video",
        "official music video",
        "official audio",
        "official lyric video",
        "official visualizer",
        "official",
        "lyric video",
        "lyrics video",
        "lyrics",
        "lyric",
        "audio",
        "video",
        "hd",
        "hq",
        "4k",
        "remastered",
        "explicit",
        "clean",
        "visualizer",
        "mv",
        "sped up",
        "nightcore",
    ];
    let mut out = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let close_char = if rest[open..].starts_with('(') { ')' } else { ']' };
        let Some(close) = rest[open..].find(close_char).map(|at| open + at) else {
            break;
        };
        let inner = rest[open + 1..close].trim().to_lowercase();
        out.push_str(&rest[..open]);
        if !NOISE.contains(&inner.as_str()) {
            out.push_str(&rest[open..=close]);
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Last.fm's request signature: every parameter but `format` and `callback`, sorted
/// by name, written as name and value with nothing between, the secret appended, and
/// the whole thing hashed with MD5.
pub fn signature(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut text = String::new();
    for (name, value) in params {
        if name == "format" || name == "callback" {
            continue;
        }
        text.push_str(name);
        text.push_str(value);
    }
    text.push_str(secret);
    let digest = Md5::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A Last.fm answer that was an error, with its number.
#[derive(Debug)]
struct Refused {
    code: i64,
    message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Last.fm said: {} ({})", self.message, self.code)
    }
}
impl std::error::Error for Refused {}

/// Codes after which the same request can succeed later.
fn worth_retrying(error: &anyhow::Error) -> bool {
    match error.downcast_ref::<Refused>() {
        // 11 service offline, 16 temporarily unavailable, 29 rate limited, 8 backend.
        Some(refused) => matches!(refused.code, 8 | 11 | 16 | 29),
        // No answer at all: the network is down or Last.fm did not respond.
        None => true,
    }
}

fn session_expired(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<Refused>()
        .is_some_and(|refused| matches!(refused.code, 4 | 9 | 10 | 26))
}

struct Api {
    key: String,
    secret: String,
    client: reqwest::blocking::Client,
}

impl Api {
    fn new(key: &str, secret: &str) -> Self {
        Self {
            key: key.trim().to_string(),
            secret: secret.trim().to_string(),
            client: crate::source::http::builder()
                .user_agent(concat!("Rillune/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_else(|_| reqwest::blocking::Client::new()),
        }
    }
    fn ready(&self) -> bool {
        !self.key.is_empty() && !self.secret.is_empty()
    }
    fn call(&self, method: &str, extra: &[(String, String)], post: bool) -> anyhow::Result<serde_json::Value> {
        anyhow::ensure!(self.ready(), "Add your Last.fm API key and secret first.");
        let mut params = BTreeMap::new();
        params.insert("method".to_string(), method.to_string());
        params.insert("api_key".to_string(), self.key.clone());
        for (name, value) in extra {
            params.insert(name.clone(), value.clone());
        }
        let signed = signature(&params, &self.secret);
        params.insert("api_sig".into(), signed);
        params.insert("format".into(), "json".into());
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(params.iter())
            .finish();
        let response = if post {
            self.client
                .post(API)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(encoded)
                .send()
        } else {
            self.client.get(format!("{API}?{encoded}")).send()
        };
        // The error's own words would carry the address, and with it the key and the token.
        let response = response.map_err(|e| anyhow::anyhow!(crate::source::http::explain(&e.without_url())))?;
        let value: serde_json::Value = serde_json::from_slice(&crate::source::http::body(response, 1024 * 1024)?)
            .map_err(|_| anyhow::anyhow!("Last.fm answered in a way Rillune cannot read. Try again later."))?;
        if let Some(code) = value.get("error").and_then(|code| code.as_i64()) {
            return Err(Refused {
                code,
                message: value
                    .get("message")
                    .and_then(|m| m.as_str())
                    .map(|m| crate::outside::line(&crate::secret::clean(m), 200))
                    .unwrap_or_else(|| "no reason given".into()),
            }
            .into());
        }
        Ok(value)
    }
    fn token(&self) -> anyhow::Result<String> {
        let answer = self.call("auth.getToken", &[], false)?;
        answer
            .get("token")
            .and_then(|t| t.as_str())
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("Last.fm did not hand out a token."))
    }
    fn session(&self, token: &str) -> anyhow::Result<Session> {
        let answer = self.call("auth.getSession", &[("token".into(), token.into())], false)?;
        let session = answer
            .get("session")
            .ok_or_else(|| anyhow::anyhow!("Last.fm did not open a session."))?;
        Ok(Session {
            key: session
                .get("key")
                .and_then(|k| k.as_str())
                .unwrap_or_default()
                .to_string(),
            name: session
                .get("name")
                .and_then(|k| k.as_str())
                .unwrap_or_default()
                .to_string(),
        })
    }
    fn now_playing(&self, session: &str, song: &Song) -> anyhow::Result<()> {
        let mut params = vec![
            ("sk".to_string(), session.to_string()),
            ("artist".to_string(), song.artist.clone()),
            ("track".to_string(), song.title.clone()),
        ];
        if !song.album.is_empty() {
            params.push(("album".into(), song.album.clone()));
        }
        if song.duration > 0 {
            params.push(("duration".into(), song.duration.to_string()));
        }
        self.call("track.updateNowPlaying", &params, true).map(|_| ())
    }
    fn scrobble(&self, session: &str, batch: &[Pending]) -> anyhow::Result<()> {
        let mut params = vec![("sk".to_string(), session.to_string())];
        for (index, pending) in batch.iter().enumerate() {
            let song = &pending.song;
            params.push((format!("artist[{index}]"), song.artist.clone()));
            params.push((format!("track[{index}]"), song.title.clone()));
            params.push((format!("timestamp[{index}]"), pending.timestamp.to_string()));
            if !song.album.is_empty() {
                params.push((format!("album[{index}]"), song.album.clone()));
            }
            if song.duration > 0 {
                params.push((format!("duration[{index}]"), song.duration.to_string()));
            }
        }
        self.call("track.scrobble", &params, true).map(|_| ())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub key: String,
    pub name: String,
}

/// A scrobble that has not reached Last.fm yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub song: Song,
    pub timestamp: i64,
}

fn session_path(data: &Path) -> PathBuf {
    data.join("lastfm-session.json")
}
fn queue_path(data: &Path) -> PathBuf {
    data.join("lastfm-queue.json")
}

/// The account a previous run connected, if any.
pub fn saved_session(data: &Path) -> Option<Session> {
    let text = std::fs::read_to_string(session_path(data)).ok()?;
    serde_json::from_str::<Session>(&text)
        .ok()
        .filter(|session| !session.key.is_empty())
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::outside::write(path, text.as_bytes(), true)
}

fn load_queue(data: &Path) -> Vec<Pending> {
    let path = queue_path(data);
    let Ok(bytes) = std::fs::read(&path) else { return Vec::new() };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        // Weeks of listening may be in it: it is not written over.
        crate::outside::set_aside(&path);
        Vec::new()
    })
}

fn store_queue(data: &Path, queue: &[Pending]) {
    let path = queue_path(data);
    if queue.is_empty() {
        let _ = crate::outside::forget(&path);
    } else if let Ok(text) = serde_json::to_string(queue) {
        let _ = write_private(&path, &text);
    }
}

/// What the app asks of the Last.fm thread.
pub enum Job {
    /// The key and secret the listener typed.
    Account { key: String, secret: String },
    Connect,
    Cancel,
    Disconnect,
    NowPlaying(Song),
    Scrobble(Song, i64),
}

/// What the thread tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    /// Open this page so the listener can approve Rillune.
    Approve(String),
    Connected(String),
    Disconnected,
    /// A line for the settings page: what happened last.
    Note(String),
}

pub struct Lastfm {
    jobs: mpsc::Sender<Job>,
    pub reports: async_channel::Receiver<Report>,
}

impl Lastfm {
    /// Start the thread. `data` is the folder the session and the queue are kept in.
    pub fn start(data: PathBuf, key: &str, secret: &str) -> Self {
        let (jobs, receive) = mpsc::channel();
        let (report, reports) = async_channel::unbounded();
        let api = Api::new(key, secret);
        std::thread::Builder::new()
            .name("rillune-lastfm".into())
            .spawn(move || run(data, api, receive, report))
            .ok();
        Self { jobs, reports }
    }
    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn run(data: PathBuf, mut api: Api, jobs: mpsc::Receiver<Job>, report: async_channel::Sender<Report>) {
    let mut session = saved_session(&data);
    let mut queue = load_queue(&data);
    let tell = |what: Report| {
        let _ = report.send_blocking(what);
    };
    if let Some(found) = &session {
        tell(Report::Connected(found.name.clone()));
        // Whatever a previous run could not send goes now.
        flush(&api, found, &mut queue, &data, &tell);
    }
    // What was asked while the browser was open comes first.
    let mut later = std::collections::VecDeque::new();
    while let Some(job) = later.pop_front().or_else(|| jobs.recv().ok()) {
        match job {
            Job::Account { key, secret } => api = Api::new(&key, &secret),
            Job::Cancel => {}
            Job::Disconnect => {
                session = None;
                let _ = crate::outside::forget(&session_path(&data));
                tell(Report::Disconnected);
            }
            Job::Connect => match approve(&api, &jobs, &mut later, &tell) {
                Ok(Some(found)) => {
                    if let Ok(text) = serde_json::to_string(&found) {
                        let _ = write_private(&session_path(&data), &text);
                    }
                    tell(Report::Connected(found.name.clone()));
                    flush(&api, &found, &mut queue, &data, &tell);
                    session = Some(found);
                }
                Ok(None) => tell(Report::Note("Connecting to Last.fm was cancelled.".into())),
                Err(error) => tell(Report::Note(error.to_string())),
            },
            Job::NowPlaying(song) => {
                let Some(found) = &session else { continue };
                match api.now_playing(&found.key, &song) {
                    Ok(()) => tell(Report::Note(format!(
                        "Now playing: {} — {}",
                        song.artist, song.title
                    ))),
                    Err(error) if session_expired(&error) => {
                        tell(Report::Note(format!(
                            "{error}. Connect Last.fm again to keep scrobbling."
                        )));
                    }
                    Err(_) => {}
                }
            }
            Job::Scrobble(song, timestamp) => {
                queue.push(Pending { song, timestamp });
                if queue.len() > QUEUE_LIMIT {
                    let extra = queue.len() - QUEUE_LIMIT;
                    queue.drain(..extra);
                }
                match &session {
                    Some(found) => flush(&api, found, &mut queue, &data, &tell),
                    None => store_queue(&data, &queue),
                }
            }
        }
    }
}

/// Send what is waiting, fifty at a time, oldest first. A batch Last.fm cannot take
/// right now stays queued on disk for the next try; one it refuses outright is
/// dropped, since sending it again would be refused again.
fn flush(
    api: &Api,
    session: &Session,
    queue: &mut Vec<Pending>,
    data: &Path,
    tell: &impl Fn(Report),
) {
    while !queue.is_empty() {
        let size = queue.len().min(BATCH);
        match api.scrobble(&session.key, &queue[..size]) {
            Ok(()) => {
                let last = queue[size - 1].song.clone();
                queue.drain(..size);
                tell(Report::Note(if size == 1 {
                    format!("Scrobbled: {} — {}", last.artist, last.title)
                } else {
                    format!("Scrobbled {size} songs.")
                }));
            }
            Err(error) if session_expired(&error) => {
                tell(Report::Note(format!(
                    "{error}. Connect Last.fm again; {} scrobbles are waiting.",
                    queue.len()
                )));
                break;
            }
            Err(error) if worth_retrying(&error) => {
                tell(Report::Note(format!(
                    "Last.fm could not be reached; {} scrobbles will be sent later.",
                    queue.len()
                )));
                break;
            }
            Err(error) => {
                tell(Report::Note(error.to_string()));
                queue.drain(..size);
            }
        }
    }
    store_queue(data, queue);
}

/// The desktop flow: a token, the browser, then a session once the listener has said
/// yes. Returns `None` when the app cancelled the wait.
fn approve(
    api: &Api,
    jobs: &mpsc::Receiver<Job>,
    later: &mut std::collections::VecDeque<Job>,
    tell: &impl Fn(Report),
) -> anyhow::Result<Option<Session>> {
    let token = api.token()?;
    tell(Report::Approve(format!(
        "{AUTH_PAGE}?api_key={}&token={}",
        url::form_urlencoded::byte_serialize(api.key.as_bytes()).collect::<String>(),
        url::form_urlencoded::byte_serialize(token.as_bytes()).collect::<String>(),
    )));
    let started = std::time::Instant::now();
    while started.elapsed() < APPROVAL_FOR {
        match jobs.recv_timeout(APPROVAL_EVERY) {
            Ok(Job::Cancel) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Ok(Job::Connect) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            // Anything else that arrives while the browser is open waits for a session. Only
            // the newest song is still playing by then.
            Ok(job) => {
                if matches!(job, Job::NowPlaying(_)) {
                    later.retain(|j| !matches!(j, Job::NowPlaying(_)));
                }
                later.push_back(job);
                continue;
            }
        }
        match api.session(&token) {
            Ok(session) if !session.key.is_empty() => return Ok(Some(session)),
            Ok(_) => {}
            // 14: the token has not been approved yet. Keep waiting.
            Err(error)
                if error
                    .downcast_ref::<Refused>()
                    .is_some_and(|refused| refused.code == 14) => {}
            Err(error) if worth_retrying(&error) => {}
            Err(error) => return Err(error),
        }
    }
    anyhow::bail!("Last.fm was not approved within five minutes. Press Connect to try again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_the_song_or_four_minutes_whichever_is_sooner() {
        assert_eq!(scrobble_point(200.), Some(100.));
        assert_eq!(scrobble_point(480.), Some(240.));
        assert_eq!(scrobble_point(3600.), Some(240.));
        // The floor: a 30 second song still waits 25 seconds, not 15.
        assert_eq!(scrobble_point(30.), Some(25.));
        assert_eq!(scrobble_point(25.), Some(25.));
    }

    #[test]
    fn songs_under_twenty_five_seconds_are_never_scrobbled() {
        assert_eq!(scrobble_point(24.9), None);
        assert_eq!(scrobble_point(10.), None);
    }

    #[test]
    fn a_song_of_unknown_length_is_taken_as_three_minutes() {
        assert_eq!(scrobble_point(0.), Some(90.));
        assert_eq!(scrobble_point(-1.), Some(90.));
    }

    /// Play a song in steps of `step` seconds and note when each thing fell due.
    fn play(clock: &mut Clock, seconds: f64, step: f64, duration: f64) -> Vec<(f64, Due)> {
        let mut due = Vec::new();
        let mut at = 0.;
        while at < seconds {
            at += step;
            if let Some(what) = clock.advance(step, true, at, duration, 1_000) {
                due.push((at, what));
            }
        }
        due
    }

    #[test]
    fn now_playing_after_a_second_and_a_half_then_one_scrobble() {
        let mut clock = Clock::default();
        clock.track("a", 1_000);
        let due = play(&mut clock, 200., 0.18, 200.);
        assert_eq!(due.len(), 2, "{due:?}");
        assert_eq!(due[0].1, Due::NowPlaying);
        assert!(due[0].0 >= 1.5 && due[0].0 < 1.8, "{due:?}");
        assert_eq!(due[1].1, Due::Scrobble(1_000));
        assert!(due[1].0 >= 100. && due[1].0 < 100.2, "{due:?}");
    }

    #[test]
    fn paused_time_and_long_gaps_are_not_heard() {
        let mut clock = Clock::default();
        clock.track("a", 0);
        assert_eq!(clock.advance(1.0, false, 0., 200., 0), None);
        assert_eq!(clock.heard(), 0.);
        // A machine that slept for an hour does not hand the song an hour.
        assert_eq!(clock.advance(3600., true, 50., 200., 0), None);
        assert_eq!(clock.heard(), 0.);
        clock.advance(1.0, true, 1., 200., 0);
        assert_eq!(clock.heard(), 1.0);
    }

    #[test]
    fn seeking_forward_does_not_scrobble_early() {
        let mut clock = Clock::default();
        clock.track("a", 0);
        // The listener jumps to the last ten seconds of the song straight away.
        let due = play(&mut clock, 10., 0.2, 200.);
        assert!(due.iter().all(|(_, what)| *what == Due::NowPlaying), "{due:?}");
    }

    #[test]
    fn the_same_song_again_keeps_counting_and_a_new_one_starts_over() {
        let mut clock = Clock::default();
        clock.track("a", 0);
        clock.advance(1.0, true, 1., 200., 0);
        clock.track("a", 50);
        assert_eq!(clock.heard(), 1.0);
        clock.track("b", 60);
        assert_eq!(clock.heard(), 0.);
    }

    #[test]
    fn repeat_one_scrobbles_each_listen() {
        let mut clock = Clock::default();
        clock.track("a", 0);
        let first = play(&mut clock, 40., 0.5, 40.);
        assert!(first.contains(&(25., Due::Scrobble(0))), "{first:?}");
        // The song starts over from the top.
        assert_eq!(clock.advance(0.5, true, 0.5, 40., 500), None);
        let second = play(&mut clock, 40., 0.5, 40.);
        assert!(second.iter().any(|(_, what)| *what == Due::Scrobble(500)), "{second:?}");
    }

    #[test]
    fn a_short_song_is_announced_but_not_scrobbled() {
        let mut clock = Clock::default();
        clock.track("jingle", 0);
        let due = play(&mut clock, 20., 0.2, 20.);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, Due::NowPlaying);
    }

    #[test]
    fn the_signature_matches_last_fms_worked_example() {
        // api_key + method + token, sorted, then the secret, hashed.
        let mut params = BTreeMap::new();
        params.insert("method".to_string(), "auth.getSession".to_string());
        params.insert("api_key".to_string(), "xxxxxxxx".to_string());
        params.insert("token".to_string(), "yyyyyy".to_string());
        params.insert("format".to_string(), "json".to_string());
        let expected = {
            let digest = Md5::digest(b"api_keyxxxxxxxxmethodauth.getSessiontokenyyyyyyilovecher");
            digest.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        assert_eq!(signature(&params, "ilovecher"), expected);
    }

    #[test]
    fn youtube_names_are_tidied_the_way_riff_tidies_them() {
        let song = Song::tidy("Daft Punk - One More Time (Official Video)", "DaftPunkVEVO", "", 320.4);
        assert_eq!(song.artist, "Daft Punk");
        assert_eq!(song.title, "One More Time");
        assert_eq!(song.duration, 320);
        let song = Song::tidy("Midnight City [HD]", "M83 - Topic", "Hurry Up", 0.);
        assert_eq!(song.artist, "M83");
        assert_eq!(song.title, "Midnight City");
        assert_eq!(song.album, "Hurry Up");
        // A dash in a title by an artist the title already names stays as it is.
        let song = Song::tidy("Queen - Live (Remix)", "Queen", "", 10.);
        assert_eq!(song.artist, "Queen");
        assert_eq!(song.title, "Queen - Live (Remix)");
        let song = Song::tidy("", "", "", 0.);
        assert_eq!((song.artist.as_str(), song.title.as_str()), ("Unknown Artist", "Untitled"));
    }

    #[test]
    fn a_queue_that_cannot_be_read_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("rillune-lastfm-torn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(queue_path(&dir), "[{\"song\":{\"artist\":\"A").unwrap();
        assert!(load_queue(&dir).is_empty());
        store_queue(&dir, &[Pending { song: Song::default(), timestamp: 1 }]);
        assert_eq!(std::fs::read_to_string(dir.join("lastfm-queue.json.unreadable")).unwrap(), "[{\"song\":{\"artist\":\"A");
        assert_eq!(load_queue(&dir).len(), 1);
        std::fs::write(session_path(&dir), "{\"key\":").unwrap();
        assert_eq!(saved_session(&dir), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_names_are_tidied_like_any_other() {
        crate::outside::broken::all("lastfm names", 8000, &["Daft İ - One [HD] (Official Video) - x".as_bytes(), "M83 - Topic".as_bytes()], |b| {
            let text = crate::outside::text(b);
            Song::tidy(&text, &text, &text, f64::INFINITY);
        });
    }

    #[test]
    fn the_queue_survives_on_disk() {
        let dir = std::env::temp_dir().join(format!("rillune-lastfm-{}", std::process::id()));
        let pending = vec![Pending {
            song: Song::tidy("Song", "Artist", "", 200.),
            timestamp: 42,
        }];
        store_queue(&dir, &pending);
        assert_eq!(load_queue(&dir), pending);
        store_queue(&dir, &[]);
        assert!(load_queue(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
