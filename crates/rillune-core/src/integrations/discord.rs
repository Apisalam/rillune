//! Discord Rich Presence: "Listening to" the song that is on, with its cover, a
//! clock that runs to the end of the song and a "Listen" button that opens it.
//!
//! Riff's own Discord application ID is Riff's; Rillune ships none, so the
//! listener creates an application at <https://discord.com/developers/applications>
//! and pastes its ID in Settings. With the setting off or the ID empty no thread
//! runs at all. With it on, one thread owns the IPC pipe and sleeps on its channel;
//! while something is playing and Discord is closed it tries the pipe again every
//! fifteen seconds, as Riff does.

use super::{NowPlaying, unix_now};
use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Where the presence stands, for Settings to say.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    /// Off, or no application ID.
    #[default]
    Off,
    /// On, but Discord is not running (or nothing has played yet).
    Waiting,
    /// Discord answered and is showing what plays.
    Connected,
    /// Discord turned the application ID down, with its reason.
    Refused(String),
}

/// How long Riff waits before it looks for Discord again.
pub const RECONNECT: Duration = Duration::from_secs(15);
/// Discord moves the clock when the start it was given drifts by more than this,
/// which is a seek rather than the ordinary wobble between two looks.
const DRIFT: i64 = 2;
/// The Rich Presence art asset key of the logo, shown when a song has no cover.
pub const LOGO_ASSET: &str = "rillune";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub app_id: String,
    pub show_artist: bool,
}

impl Config {
    /// The setting is on and there is an ID to talk to Discord with.
    pub fn active(&self) -> bool {
        self.enabled && valid_id(&self.app_id)
    }
}

/// Discord application IDs are snowflakes: a long run of digits.
/// Rillune's own application at Discord: what its name and picture are shown from. A
/// public number, and not the listener's to fill in.
pub const APP_ID: &str = "1575972103532847265";

pub fn valid_id(id: &str) -> bool {
    let id = id.trim();
    (15..=22).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// What Discord is shown: the song, and the Unix second it would have started at.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    song: NowPlaying,
    start: i64,
}

enum Message {
    Show(Option<Shown>),
    ShowArtist(bool),
    Stop,
}

pub struct Discord {
    config: Config,
    status: Arc<Mutex<Status>>,
    thread: Option<mpsc::Sender<Message>>,
    /// The last thing sent, so a song that carries on is not sent five times a second.
    sent: Option<(String, bool, i64)>,
    latest: Option<Shown>,
}

impl Default for Discord {
    fn default() -> Self {
        Self::new()
    }
}

impl Discord {
    pub fn new() -> Self {
        Self {
            config: Config::default(),
            status: Arc::default(),
            thread: None,
            sent: None,
            latest: None,
        }
    }
    pub fn running(&self) -> bool {
        self.thread.is_some()
    }
    /// What Discord last said.
    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
    pub fn configure(&mut self, config: Config) {
        if config == self.config {
            return;
        }
        let restart = config.app_id.trim() != self.config.app_id.trim();
        let artist_only = !restart && config.active() == self.config.active();
        self.config = config;
        if artist_only {
            if let Some(thread) = &self.thread {
                let _ = thread.send(Message::ShowArtist(self.config.show_artist));
            }
            return;
        }
        self.stop();
        if self.config.active() {
            let (sender, receiver) = mpsc::channel();
            let id = self.config.app_id.trim().to_string();
            let show_artist = self.config.show_artist;
            let first = self.latest.clone();
            let status = self.status.clone();
            set(&status, Status::Waiting);
            if std::thread::Builder::new()
                .name("rillune-discord".into())
                .spawn(move || run(id, show_artist, first, receiver, status))
                .is_ok()
            {
                self.thread = Some(sender);
                self.sent = self
                    .latest
                    .as_ref()
                    .map(|shown| (shown.song.id.clone(), shown.song.playing, shown.start));
            }
        }
    }
    /// Called whenever the audio owner publishes a change. Cheap when nothing
    /// Discord would show has changed.
    pub fn update(&mut self, song: Option<&NowPlaying>) {
        let shown = song.map(|song| Shown {
            start: unix_now() - song.position.round() as i64,
            song: song.clone(),
        });
        let key = shown
            .as_ref()
            .map(|shown| (shown.song.id.clone(), shown.song.playing, shown.start));
        self.latest = shown.clone();
        let same = match (&self.sent, &key) {
            (None, None) => true,
            (Some((id, playing, start)), Some((new_id, new_playing, new_start))) => {
                id == new_id
                    && playing == new_playing
                    && (!playing || (start - new_start).abs() <= DRIFT)
            }
            _ => false,
        };
        if same {
            return;
        }
        self.sent = key;
        if let Some(thread) = &self.thread {
            let _ = thread.send(Message::Show(shown));
        }
    }
    pub fn stop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.send(Message::Stop);
        }
        set(&self.status, Status::Off);
    }
}

impl Drop for Discord {
    fn drop(&mut self) {
        self.stop();
    }
}

fn set(status: &Arc<Mutex<Status>>, value: Status) {
    if let Ok(mut s) = status.lock() {
        *s = value;
    }
}

/// Open the pipe and say hello, and read Discord's answer. The library sends the
/// handshake but never looks at the reply, so a wrong application ID looked
/// connected while nothing ever showed; Discord answers it with a close frame and a
/// reason, which is passed on.
fn handshake(client: &mut DiscordIpcClient, id: &str) -> Result<(), Option<String>> {
    client.connect_ipc().map_err(|_| None)?;
    client
        .send(serde_json::json!({ "v": 1, "client_id": id }), 0)
        .map_err(|_| None)?;
    match client.recv() {
        Ok((2, reply)) => Err(Some(
            reply["message"].as_str().unwrap_or("Discord closed the connection").to_string(),
        )),
        Ok((_, reply)) if reply["evt"] == "ERROR" => Err(Some(
            reply["data"]["message"].as_str().unwrap_or("Discord refused the connection").to_string(),
        )),
        Ok(_) => Ok(()),
        Err(_) => Err(None),
    }
}

/// Ask Discord once whether it takes this application ID, without showing anything.
pub fn probe(id: &str) -> Status {
    let mut client = DiscordIpcClient::new(id.trim());
    let status = match handshake(&mut client, id.trim()) {
        Ok(()) => Status::Connected,
        Err(Some(reason)) => Status::Refused(reason),
        Err(None) => Status::Waiting,
    };
    let _ = client.close();
    status
}

/// Show one song through the same path the player uses, for `hold`, and say what
/// Discord answered: `Ok(true)` with cover and button, `Ok(false)` as plain text
/// after Discord turned the full presence down, `Err` with Discord's reason.
pub fn check(id: &str, song: &NowPlaying, show_artist: bool, hold: Duration) -> Result<bool, String> {
    let id = id.trim();
    let mut client = DiscordIpcClient::new(id);
    handshake(&mut client, id).map_err(|reason| reason.unwrap_or_else(|| "Discord is not running".into()))?;
    let shown = Shown {
        start: unix_now() - song.position.round() as i64,
        song: song.clone(),
    };
    let result = match show_as(&mut client, &shown, show_artist, true) {
        Ok(None) => Ok(true),
        Ok(Some(_)) => match show_as(&mut client, &shown, show_artist, false) {
            Ok(None) => Ok(false),
            Ok(Some(reason)) => Err(reason),
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    };
    if result.is_ok() {
        std::thread::sleep(hold);
    }
    let _ = client.clear_activity();
    let _ = answer(&mut client);
    let _ = client.close();
    result
}

/// Read Discord's answer to a command, so answers do not pile up in the pipe until
/// Discord gives up on it. A refusal comes back as its message.
fn answer(client: &mut DiscordIpcClient) -> anyhow::Result<Option<String>> {
    let (op, reply) = client.recv().map_err(|e| anyhow::anyhow!("{e}"))?;
    if op == 2 {
        anyhow::bail!("Discord closed the connection");
    }
    Ok((reply["evt"] == "ERROR").then(|| {
        reply["data"]["message"].as_str().unwrap_or("Discord refused the presence").to_string()
    }))
}

/// Discord takes between two and 128 characters in a text field.
fn field(text: &str) -> String {
    let mut out: String = text.trim().chars().take(128).collect();
    while out.chars().count() < 2 {
        out.push(' ');
    }
    out
}

/// Discord takes a picture link of at most 256 characters, and turns the whole
/// presence down when it is longer. Google's cover links carry their size after an
/// `=` and YouTube's after a `?`; trimmed, they fit and still show the cover.
fn cover_link(link: &str) -> Option<String> {
    const MOST: usize = 256;
    if link.len() <= MOST {
        return Some(link.to_string());
    }
    let trimmed = if link.contains("googleusercontent.com/") || link.contains("ggpht.com/") {
        link.rsplit_once('=').map(|(base, _)| format!("{base}=w512-h512"))
    } else {
        link.split_once('?').map(|(base, _)| base.to_string())
    };
    trimmed.filter(|t| t.len() <= MOST && t.starts_with("https://"))
}

/// Show the song, and if Discord turns the full presence down (a picture or link
/// it does not take), show it again as plain text, so the song still appears.
fn show(client: &mut DiscordIpcClient, shown: &Shown, show_artist: bool) -> anyhow::Result<Option<String>> {
    match show_as(client, shown, show_artist, true)? {
        None => Ok(None),
        Some(_) if shown.song.playing => show_as(client, shown, show_artist, false),
        Some(reason) => Ok(Some(reason)),
    }
}

fn show_as(
    client: &mut DiscordIpcClient,
    shown: &Shown,
    show_artist: bool,
    rich: bool,
) -> anyhow::Result<Option<String>> {
    let song = &shown.song;
    if !song.playing {
        client.clear_activity().map_err(|e| anyhow::anyhow!("{e}"))?;
        return answer(client);
    }
    let title = field(if song.title.is_empty() {
        "Unknown Track"
    } else {
        &song.title
    });
    let artist = if song.artist.is_empty() {
        "Unknown Artist"
    } else {
        &song.artist
    };
    let state = if show_artist {
        field(artist)
    } else {
        field(&format!("by {artist}"))
    };
    let mut timestamps = Timestamps::new().start(shown.start);
    if song.duration > 0. {
        timestamps = timestamps.end(shown.start + song.duration.round() as i64);
    }
    let album = field(&song.album);
    let cover = song.cover.as_deref().filter(|_| rich).and_then(cover_link);
    let mut activity = Activity::new()
        .activity_type(ActivityType::Listening)
        .details(title.as_str())
        .state(state.as_str())
        .timestamps(timestamps);
    if let Some(cover) = &cover {
        let mut assets = Assets::new().large_image(cover.as_str());
        if !song.album.trim().is_empty() {
            assets = assets.large_text(album.as_str());
        }
        activity = activity.assets(assets);
    } else if rich {
        // A song with no picture of its own (a local file, most often) shows the
        // Rillune logo, uploaded to the application's Rich Presence art assets under
        // this key. An application without the asset just shows no picture.
        activity = activity.assets(Assets::new().large_image(LOGO_ASSET).large_text("Rillune"));
    }
    if show_artist {
        // "Listening to <artist>" in the member list, the way Riff asks for it.
        activity = activity.status_display_type(StatusDisplayType::State);
    }
    if let Some(link) = song.link.as_deref().filter(|_| rich) {
        activity = activity.buttons(vec![Button::new("Listen", link)]);
    }
    client
        .set_activity(activity)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    answer(client)
}

fn run(
    id: String,
    mut show_artist: bool,
    first: Option<Shown>,
    messages: mpsc::Receiver<Message>,
    status: Arc<Mutex<Status>>,
) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut current = first;
    let mut first_pass = true;
    loop {
        // With a song on and no pipe, look for Discord again in fifteen seconds. With
        // nothing to show, there is nothing to look for until the app says so.
        let wanted = current.as_ref().is_some_and(|shown| shown.song.playing);
        let message = if first_pass {
            first_pass = false;
            Err(mpsc::RecvTimeoutError::Timeout)
        } else if client.is_none() && wanted {
            messages.recv_timeout(RECONNECT)
        } else {
            messages
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(Message::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Message::Show(shown)) => current = shown,
            Ok(Message::ShowArtist(value)) => show_artist = value,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let wanted = current.as_ref().is_some_and(|shown| shown.song.playing);
        if client.is_none() && wanted {
            let mut fresh = DiscordIpcClient::new(&id);
            match handshake(&mut fresh, &id) {
                Ok(()) => {
                    set(&status, Status::Connected);
                    client = Some(fresh);
                }
                Err(Some(reason)) => {
                    // A refused ID stays refused: say so, and do not knock again
                    // every fifteen seconds until the ID changes.
                    set(&status, Status::Refused(reason));
                    let _ = fresh.close();
                    loop {
                        match messages.recv() {
                            Ok(Message::Stop) | Err(_) => return,
                            Ok(_) => {}
                        }
                    }
                }
                Err(None) => set(&status, Status::Waiting),
            }
        }
        let Some(connected) = client.as_mut() else {
            continue;
        };
        let result = match &current {
            Some(shown) => show(connected, shown, show_artist),
            None => connected
                .clear_activity()
                .map_err(|e| anyhow::anyhow!("{e}"))
                .and_then(|_| answer(connected)),
        };
        match result {
            Ok(None) => set(&status, Status::Connected),
            Ok(Some(reason)) => set(&status, Status::Refused(reason)),
            Err(_) => {
                // Discord went away. The pipe is dropped and found again later.
                let _ = connected.close();
                client = None;
                set(&status, Status::Waiting);
            }
        }
    }
    if let Some(mut connected) = client {
        let _ = connected.clear_activity();
        let _ = connected.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_application_id_is_a_long_number() {
        assert!(valid_id("1234567890123456789"));
        assert!(valid_id(" 1234567890123456789 "));
        assert!(!valid_id(""));
        assert!(!valid_id("12345"));
        assert!(!valid_id("12345678901234567x9"));
    }

    #[test]
    fn nothing_runs_while_the_setting_is_off_or_the_id_is_empty() {
        let mut discord = Discord::new();
        discord.configure(Config {
            enabled: true,
            app_id: String::new(),
            show_artist: true,
        });
        assert!(!discord.running());
        discord.configure(Config {
            enabled: false,
            app_id: "1234567890123456789".into(),
            show_artist: true,
        });
        assert!(!discord.running());
    }

    #[test]
    fn cover_links_are_trimmed_to_what_discord_takes() {
        let short = "https://i.ytimg.com/vi/abc/hqdefault.jpg";
        assert_eq!(cover_link(short).as_deref(), Some(short));
        let google = format!("https://lh3.googleusercontent.com/{}=w1200-h1200-l90-rj", "a".repeat(240));
        assert!(cover_link(&google).is_none(), "still too long after trimming");
        let google = format!("https://lh3.googleusercontent.com/{}=w1200-h1200-l90-rj-{}", "a".repeat(150), "b".repeat(120));
        let trimmed = cover_link(&google).unwrap();
        assert!(trimmed.len() <= 256 && trimmed.ends_with("=w512-h512"));
        let youtube = format!("https://i.ytimg.com/vi/abc/hq720.jpg?sqp={}", "x".repeat(300));
        assert_eq!(cover_link(&youtube).as_deref(), Some("https://i.ytimg.com/vi/abc/hq720.jpg"));
    }

    #[test]
    fn text_fields_fit_what_discord_accepts() {
        assert_eq!(field("a"), "a ");
        assert_eq!(field(&"x".repeat(300)).chars().count(), 128);
    }
}
