//! TIDAL's play log: what was played from TIDAL, reported to TIDAL as its own Player does.
//!
//! TIDAL's approval of Rillune's own engine asks that "playlogs look like playlogs": the
//! item actually played, at the quality actually played, one play per listen, through the
//! event producer of TIDAL's SDK. This is that producer's transport (tidal-sdk
//! `EventProducer.md`, tidal-sdk-web `event-producer` and `player/.../play-log`), in Rust:
//! a `playback_session` event of the `play_log` group, version 2, kept in a small queue on
//! disk until TIDAL confirms it, and sent in batches of ten every 30 seconds.
//!
//! What is kept is the event only: ids, positions and times, never any of the music.

use crate::model::Track;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const EVENTS: &str = "https://ec.tidal.com/api/event-batch";
const QUEUE: &str = "tidal-events.json";
/// At most this many events wait; the oldest go first.
const KEPT: usize = 500;
/// TIDAL takes ten at a time.
const BATCH: usize = 10;
const EVERY: Duration = Duration::from_secs(30);

/// What TIDAL gave for a song about to play: the playback session its manifest was asked
/// in, and what it is. Kept from the manifest until the song sounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub session: String,
    pub product: String,
    /// "LOW", "HIGH", "LOSSLESS" or "HI_RES_LOSSLESS".
    pub quality: &'static str,
    /// "FULL" or "PREVIEW".
    pub presentation: &'static str,
}

static PREPARED: Mutex<Vec<(String, Played)>> = Mutex::new(Vec::new());

/// The song with this id (`tidal:…`) will play as `played`.
pub fn prepared(id: &str, played: Played) {
    let mut p = PREPARED.lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|(i, _)| i != id);
    p.push((id.to_owned(), played));
    let over = p.len().saturating_sub(64);
    p.drain(..over);
}

fn prepared_for(id: &str) -> Option<Played> {
    PREPARED.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|(i, _)| i == id).map(|(_, p)| p.clone())
}

/// The quality as TIDAL names it, from what the stream is.
pub fn quality_of(codec: &str, bit_depth: u32, kbps: u32) -> &'static str {
    if codec.eq_ignore_ascii_case("FLAC") {
        if bit_depth > 16 { "HI_RES_LOSSLESS" } else { "LOSSLESS" }
    } else if kbps >= 256 {
        "HIGH"
    } else {
        "LOW"
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Action {
    start: bool,
    at: f64,
    ms: u64,
}

#[derive(Debug)]
struct Session {
    id: String,
    played: Played,
    start_ms: u64,
    start_at: f64,
    last_at: f64,
    last_ms: u64,
    sounding: bool,
    actions: Vec<Action>,
}

/// Follows what the engine plays and makes one `playback_session` of each listen to a TIDAL
/// song. Fed as often as the engine looks at itself.
#[derive(Debug)]
pub struct Log {
    data: Option<PathBuf>,
    open: Option<Session>,
    /// Made but not yet in the queue: only for a log without a place (the tests).
    pub made: Vec<Value>,
}

impl Log {
    /// `data`: where the listener's data is. Without it nothing is kept or sent.
    pub fn new(data: Option<PathBuf>) -> Self {
        if let Some(d) = &data {
            sender(d.clone());
        }
        Self { data, open: None, made: Vec::new() }
    }

    /// What plays now: the song, whether it is heard, and where it is. `ms`: now, since 1970.
    pub fn look(&mut self, ms: u64, track: Option<&Track>, sounds: bool, position: f32) {
        let at = f64::from(position.max(0.));
        // TIDAL's songs, and the listener's own kept from TIDAL, which say so before they play.
        let id = track.filter(|t| super::tidal::is_tidal(t) || t.is_local() && self.open.as_ref().is_some_and(|s| s.id == t.id) || t.is_local() && prepared_for(&t.id).is_some()).map(|t| t.id.as_str());
        // Another song, or none: the listen to the last one is over.
        if self.open.as_ref().is_some_and(|s| Some(s.id.as_str()) != id) {
            self.close();
        }
        let Some(id) = id else { return };
        if let Some(s) = &mut self.open {
            let since = ms.saturating_sub(s.last_ms) as f64 / 1000.;
            if s.sounding && sounds {
                let expected = s.last_at + since;
                let near_end = track.is_some_and(|t| t.duration > 0. && s.last_at >= f64::from(t.duration) - 3.);
                if at + 1.5 < s.last_at && at < 2. && near_end {
                    // Round again (repeat one): a new listen.
                    self.close();
                    self.begin(ms, id, at);
                    return;
                }
                if (at - expected).abs() > 1.5 {
                    // A seek: it stopped there and started here.
                    let (last_at, last_ms) = (s.last_at, s.last_ms);
                    s.actions.push(Action { start: false, at: last_at, ms: last_ms });
                    s.actions.push(Action { start: true, at, ms });
                }
            } else if s.sounding && !sounds {
                s.actions.push(Action { start: false, at: s.last_at, ms });
                s.sounding = false;
                return;
            } else if !s.sounding && sounds {
                s.actions.push(Action { start: true, at, ms });
                s.sounding = true;
            } else {
                return;
            }
            s.last_at = at;
            s.last_ms = ms;
        } else if sounds {
            self.begin(ms, id, at);
        }
    }

    fn begin(&mut self, ms: u64, id: &str, at: f64) {
        // A song TIDAL gave no manifest for in this run is not one Rillune can speak for.
        let Some(played) = prepared_for(id) else { return };
        self.open = Some(Session { id: id.to_owned(), played, start_ms: ms, start_at: at, last_at: at, last_ms: ms, sounding: true, actions: Vec::new() });
    }

    /// The listen to the song open now is over: it goes to TIDAL.
    pub fn close(&mut self) {
        let Some(s) = self.open.take() else { return };
        let mut actions = s.actions;
        // A pause at the very end says nothing the end does not.
        if actions.last().is_some_and(|a| !a.start && (a.at - s.last_at).abs() < 0.01) {
            actions.pop();
        }
        let payload = json!({
            "actions": actions.iter().map(|a| json!({"actionType": if a.start { "PLAYBACK_START" } else { "PLAYBACK_STOP" }, "assetPosition": round(a.at), "timestamp": a.ms})).collect::<Vec<_>>(),
            "actualAssetPresentation": s.played.presentation,
            "actualAudioMode": "STEREO",
            "actualProductId": s.played.product,
            "actualQuality": s.played.quality,
            "endAssetPosition": round(s.last_at),
            "endTimestamp": s.last_ms,
            "isPostPaywall": false,
            "playbackSessionId": s.played.session,
            "productType": "TRACK",
            "requestedProductId": s.played.product,
            "sourceId": s.played.product,
            "sourceType": "TRACK",
            "startAssetPosition": round(s.start_at),
            "startTimestamp": s.start_ms,
        });
        let event = json!({"group": "play_log", "name": "playback_session", "payload": payload, "version": 2});
        match &self.data {
            Some(d) => keep(d, event),
            None => self.made.push(event),
        }
    }
}

fn round(s: f64) -> f64 {
    (s * 1000.).round() / 1000.
}

/// Now, in milliseconds since 1970, as TIDAL's events count time.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default()
}

static FILE: Mutex<()> = Mutex::new(());

/// An event, with the id and time TIDAL's producer gives each, put in the queue on disk.
fn keep(data: &Path, mut event: Value) {
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let ts = now_ms();
    event["ts"] = json!(ts);
    event["uuid"] = json!(uuid());
    let mut queue = load(data);
    queue.push(event);
    let over = queue.len().saturating_sub(KEPT);
    queue.drain(..over);
    save(data, &queue);
}

fn load(data: &Path) -> Vec<Value> {
    std::fs::read(data.join(QUEUE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(data: &Path, queue: &[Value]) {
    let path = data.join(QUEUE);
    if queue.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if let Ok(b) = serde_json::to_vec(queue) {
        // Written beside and moved over, so that a crash never leaves half a queue.
        let part = path.with_extension("json.part");
        if std::fs::write(&part, b).is_ok() {
            let _ = std::fs::rename(&part, &path);
        }
    }
}

/// Signed out: what was not sent goes, so that it is never sent under someone else's name.
pub fn forget(data: &Path) {
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_file(data.join(QUEUE));
}

pub(crate) fn uuid() -> String {
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "ios" => "iOS",
        "android" => "Android",
        "linux" => "Linux",
        other => other,
    }
}

/// The headers TIDAL's producer adds to each event.
fn headers(client: &str, token: &str, ts: u64) -> Value {
    let mut h = json!({
        "app-name": "Rillune",
        "app-version": env!("CARGO_PKG_VERSION"),
        "client-id": client,
        "consent-category": "NECESSARY",
        "os-name": os_name(),
        "requested-sent-timestamp": ts,
    });
    // Only for the listener's own events; the monitoring event names nobody.
    if !token.is_empty() {
        h["authorization"] = json!(token);
    }
    h
}

/// A batch as TIDAL's event endpoint takes it: an SQS `SendMessageBatch`, form-encoded.
pub fn body(events: &[Value], client: &str, token: &str) -> String {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    for (i, e) in events.iter().enumerate() {
        let key = format!("SendMessageBatchRequestEntry.{}", i + 1);
        let attr = format!("{key}.MessageAttribute");
        form.append_pair(&format!("{key}.Id"), e["uuid"].as_str().unwrap_or_default());
        form.append_pair(&format!("{key}.MessageBody"), &e.to_string());
        form.append_pair(&format!("{attr}.1.Name"), "Name");
        form.append_pair(&format!("{attr}.1.Value.StringValue"), e["name"].as_str().unwrap_or_default());
        form.append_pair(&format!("{attr}.1.Value.DataType"), "String");
        form.append_pair(&format!("{attr}.2.Name"), "Headers");
        form.append_pair(&format!("{attr}.2.Value.DataType"), "String");
        form.append_pair(&format!("{attr}.2.Value.StringValue"), &headers(client, token, e["ts"].as_u64().unwrap_or_default()).to_string());
    }
    form.finish()
}

/// The ids TIDAL took, and those it will never take (a fault of the event): both leave the queue.
pub fn settled(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (open, close) in [("<SendMessageBatchResultEntry>", "</SendMessageBatchResultEntry>"), ("<BatchResultErrorEntry>", "</BatchResultErrorEntry>")] {
        for part in xml.split(open).skip(1) {
            let entry = part.split(close).next().unwrap_or_default();
            let error = open.contains("Error");
            if error && !entry.contains("<SenderFault>true</SenderFault>") {
                continue;
            }
            if let Some(id) = entry.split("<Id>").nth(1).and_then(|r| r.split("</Id>").next()) {
                out.push(id.trim().to_owned());
            }
        }
    }
    out
}

/// Sends what waits, ten at a time, while TIDAL takes them.
fn send(data: &Path) -> Result<()> {
    let waiting = {
        let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
        load(data)
    };
    if waiting.is_empty() || !super::tidal::signed_in() {
        return Ok(());
    }
    let account = super::tidal::fresh(data)?;
    for batch in waiting.chunks(BATCH) {
        let answer = crate::source::http::client()
            .post(EVENTS)
            .bearer_auth(&account.access)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body(batch, &account.client, &account.access))
            .timeout(Duration::from_secs(10))
            .send()?;
        let ok = answer.status().is_success();
        let text = answer.text().unwrap_or_default();
        anyhow::ensure!(ok, "TIDAL's event service said no");
        let gone = settled(&text);
        if gone.is_empty() {
            break;
        }
        let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
        let mut queue = load(data);
        queue.retain(|e| !gone.iter().any(|g| e["uuid"].as_str() == Some(g.as_str())));
        save(data, &queue);
    }
    Ok(())
}

static STARTED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// One sender a process, every 30 seconds, as TIDAL's producer schedules it.
fn sender(data: PathBuf) {
    let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if started.is_some() {
        return;
    }
    *started = Some(data.clone());
    let _ = std::thread::Builder::new().name("rillune-tidal-log".into()).spawn(move || {
        loop {
            // The plan of a listener who keeps TIDAL's songs, on signing in and once a day.
            let _ = super::tidal_kept::check_if_due(&data);
            std::thread::sleep(EVERY);
            let _ = send(&data);
        }
    });
}

/// Sends what waits now, before the program ends.
pub fn flush() {
    let data = STARTED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(d) = data {
        let _ = send(&d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn song(id: &str) -> Track {
        Track { id: id.into(), source: "TIDAL".into(), duration: 200., ..Track::default() }
    }

    fn played(session: &str) -> Played {
        Played { session: session.into(), product: "123".into(), quality: "LOSSLESS", presentation: "FULL" }
    }

    #[test]
    fn one_listen_is_one_playback_session_with_its_pauses_and_seeks() {
        prepared("tidal:123", played("s-1"));
        let t = song("tidal:123");
        let mut log = Log::new(None);
        let mut ms = 1_000_000;
        // Loading: nothing yet.
        log.look(ms, Some(&t), false, 0.);
        assert!(log.open.is_none());
        // It sounds: the listen begins.
        for i in 0..=100 {
            log.look(ms, Some(&t), true, i as f32 * 0.1);
            ms += 100;
        }
        // Paused at 10 s, for a while; then on.
        log.look(ms, Some(&t), false, 10.);
        ms += 5000;
        log.look(ms, Some(&t), true, 10.);
        ms += 100;
        log.look(ms, Some(&t), true, 10.1);
        // Sought to 60 s.
        ms += 100;
        log.look(ms, Some(&t), true, 60.);
        ms += 100;
        log.look(ms, Some(&t), true, 60.1);
        // Another song, not from TIDAL: the listen is over.
        log.look(ms + 100, Some(&Track { id: "yt".into(), source: "YouTube Music".into(), ..Track::default() }), true, 0.);
        assert_eq!(log.made.len(), 1);
        let e = &log.made[0];
        assert_eq!((e["group"].as_str(), e["name"].as_str(), e["version"].as_u64()), (Some("play_log"), Some("playback_session"), Some(2)));
        let p = &e["payload"];
        assert_eq!(p["playbackSessionId"], "s-1");
        assert_eq!(p["actualProductId"], "123");
        assert_eq!(p["actualQuality"], "LOSSLESS");
        assert_eq!(p["startAssetPosition"], 0.0);
        assert_eq!(p["endAssetPosition"], 60.1);
        let kinds: Vec<(&str, f64)> = p["actions"].as_array().unwrap().iter().map(|a| (a["actionType"].as_str().unwrap(), a["assetPosition"].as_f64().unwrap())).collect();
        assert_eq!(kinds, [("PLAYBACK_STOP", 10.), ("PLAYBACK_START", 10.), ("PLAYBACK_STOP", 10.1), ("PLAYBACK_START", 60.)]);
    }

    #[test]
    fn a_song_kept_from_tidal_is_logged_and_ones_own_files_are_not() {
        let kept = Track { id: "local-kept".into(), source: "Local".into(), location: "kept.flac".into(), duration: 100., ..Track::default() };
        let own = Track { id: "local-own".into(), source: "Local".into(), location: "own.flac".into(), duration: 100., ..Track::default() };
        assert!(kept.is_local() && own.is_local());
        // Said before it played, as `tidal_kept::before_playing` does for a kept file.
        prepared("local-kept", Played { product: "777".into(), ..played("s-kept") });
        let mut log = Log::new(None);
        let mut ms = 9_000_000;
        for i in 0..50 {
            log.look(ms, Some(&kept), true, i as f32 * 0.1);
            ms += 100;
        }
        for i in 0..50 {
            log.look(ms, Some(&own), true, i as f32 * 0.1);
            ms += 100;
        }
        log.close();
        assert_eq!(log.made.len(), 1, "one listen, the kept song's");
        let p = &log.made[0]["payload"];
        assert_eq!((p["actualProductId"].as_str(), p["actualAssetPresentation"].as_str()), (Some("777"), Some("FULL")));
    }

    #[test]
    fn repeat_one_is_a_new_listen_and_other_songs_are_not_logged() {
        prepared("tidal:9", Played { product: "9".into(), ..played("s-9") });
        let t = Track { id: "tidal:9".into(), source: "TIDAL".into(), duration: 30., ..Track::default() };
        let mut log = Log::new(None);
        let mut ms = 5_000;
        let mut at = 0.;
        while at < 29.9 {
            log.look(ms, Some(&t), true, at);
            ms += 100;
            at += 0.1;
        }
        log.look(ms, Some(&t), true, 0.05);
        log.look(ms + 100, None, false, 0.);
        assert_eq!(log.made.len(), 2, "two listens");
        // A song from elsewhere, or a TIDAL song without a manifest from this run: no event.
        let mut other = Log::new(None);
        other.look(1, Some(&Track { id: "f".into(), source: "Local".into(), ..Track::default() }), true, 1.);
        other.look(2, Some(&song("tidal:never-prepared")), true, 1.);
        other.close();
        assert!(other.made.is_empty());
    }

    #[test]
    fn a_batch_reads_as_tidal_s_producer_writes_it() {
        let e = json!({"group": "play_log", "name": "playback_session", "payload": {"a": 1}, "version": 2, "ts": 7, "uuid": "u-1"});
        let form: HashMap<String, String> = url::form_urlencoded::parse(body(&[e.clone()], "client", "token").as_bytes()).into_owned().collect();
        assert_eq!(form["SendMessageBatchRequestEntry.1.Id"], "u-1");
        assert_eq!(serde_json::from_str::<Value>(&form["SendMessageBatchRequestEntry.1.MessageBody"]).unwrap(), e);
        assert_eq!(form["SendMessageBatchRequestEntry.1.MessageAttribute.1.Value.StringValue"], "playback_session");
        let h: Value = serde_json::from_str(&form["SendMessageBatchRequestEntry.1.MessageAttribute.2.Value.StringValue"]).unwrap();
        assert_eq!((h["client-id"].as_str(), h["consent-category"].as_str(), h["authorization"].as_str(), h["requested-sent-timestamp"].as_u64()), (Some("client"), Some("NECESSARY"), Some("token"), Some(7)));
        let xml = "<SendMessageBatchResponse><SendMessageBatchResult><SendMessageBatchResultEntry><Id>a</Id></SendMessageBatchResultEntry><BatchResultErrorEntry><Id>b</Id><SenderFault>true</SenderFault></BatchResultErrorEntry><BatchResultErrorEntry><Id>c</Id><SenderFault>false</SenderFault></BatchResultErrorEntry></SendMessageBatchResult></SendMessageBatchResponse>";
        assert_eq!(settled(xml), ["a", "b"], "a retryable error stays");
        assert_eq!([quality_of("FLAC", 24, 0), quality_of("FLAC", 16, 0), quality_of("AAC", 0, 320), quality_of("AAC", 0, 96)], ["HI_RES_LOSSLESS", "LOSSLESS", "HIGH", "LOW"]);
    }

    #[test]
    #[ignore = "reaches TIDAL's event service with the account signed in on this computer"]
    fn live_tidal_takes_a_batch() {
        // The monitoring event TIDAL's producer sends every minute anyway: nothing of the
        // listener in it, and no play made up.
        let data = crate::store::data_dir();
        let account = crate::source::tidal::fresh(&data).unwrap();
        let e = json!({"name": "tep-tl-monitoring", "payload": {"consentFilteredEvents": {}, "validationFailedEvents": {}, "storingFailedEvents": {}}, "ts": now_ms(), "uuid": uuid()});
        let answer = crate::source::http::client()
            .post(EVENTS)
            .bearer_auth(&account.access)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body(&[e.clone()], &account.client, ""))
            .send()
            .unwrap();
        let status = answer.status();
        let text = answer.text().unwrap();
        println!("{status}: {}", &text[..text.len().min(600)]);
        assert_eq!(settled(&text), [e["uuid"].as_str().unwrap()]);
    }

    #[test]
    fn the_queue_keeps_events_until_taken_and_goes_on_sign_out() {
        let dir = std::env::temp_dir().join(format!("rillune-tidal-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        keep(&dir, json!({"name": "playback_session"}));
        keep(&dir, json!({"name": "playback_session"}));
        let q = load(&dir);
        assert_eq!(q.len(), 2);
        assert!(q.iter().all(|e| e["uuid"].as_str().is_some_and(|u| u.len() == 36) && e["ts"].as_u64().is_some()));
        forget(&dir);
        assert!(load(&dir).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
