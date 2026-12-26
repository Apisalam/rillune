//! Riff's system integrations: what the player says about itself to the rest of
//! the desktop, and what the desktop can ask of it while the window is out of sight.
//!
//! Each one is its own module with its own thread or none at all, and none of them
//! keeps a clock running while nothing is playing. Discord and Last.fm are told about
//! playback when the audio owner publishes a change; the tray, the global hotkeys and
//! the taskbar buttons are woken by the window system and hand an [`Action`] to the
//! app through one channel that the app awaits.

pub mod discord;
// Global hotkeys take keys for the whole desktop; phones have no such thing.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod hotkeys;
pub mod lastfm;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod front;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod media;
pub mod sleep;
pub mod taskbar;
pub mod tray;

use std::sync::OnceLock;

/// Something the desktop asked the player to do: a tray menu entry, a global hotkey
/// or a taskbar thumbnail button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    ToggleWindow,
    /// The window to the front, and the songs that [`front`] was asked for.
    Show,
    PlayPause,
    Next,
    Previous,
    /// Seconds forward (positive) or back (negative) from where the song is.
    Seek(f32),
    /// A step of the volume, as a fraction of full.
    Volume(f32),
    Quit,
}

struct Channel {
    sender: async_channel::Sender<Action>,
    receiver: async_channel::Receiver<Action>,
}

fn channel() -> &'static Channel {
    static CHANNEL: OnceLock<Channel> = OnceLock::new();
    CHANNEL.get_or_init(|| {
        // The window system may call in faster than the app drains the channel, for
        // example a held hotkey; anything past a few dozen presses is dropped rather
        // than queued for minutes.
        let (sender, receiver) = async_channel::bounded(64);
        Channel { sender, receiver }
    })
}

/// Hand an action to the app. Called from the window system's callbacks, which
/// cannot wait, so a full channel drops the action.
pub fn send(action: Action) {
    let _ = channel().sender.try_send(action);
}

/// The other end, which the app awaits on its foreground executor.
pub fn actions() -> async_channel::Receiver<Action> {
    channel().receiver.clone()
}

/// What Discord and Last.fm are told about the song that is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    /// The queue's id for the song, so a repeat of the same song can be told apart
    /// from the next one.
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds; zero when the length is not known.
    pub duration: f64,
    pub position: f64,
    pub playing: bool,
    /// An https picture of the cover, when the service gave one.
    pub cover: Option<String>,
    /// Where the song lives, when that is an https page someone else can open.
    pub link: Option<String>,
}

impl NowPlaying {
    pub fn from_track(track: &crate::model::Track, position: f64, playing: bool) -> Self {
        let https = |value: &str| {
            let value = value.trim();
            (value.starts_with("https://") && value.len() <= 512).then(|| value.to_string())
        };
        Self {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration: track.duration.max(0.),
            position: position.max(0.),
            playing,
            cover: https(&track.thumbnail).filter(|_| host(&track.thumbnail).is_some_and(|h| crate::library::artwork_host(&h) || h.ends_with(".mzstatic.com") || h.ends_with(".scdn.co") || h.ends_with(".dzcdn.net"))),
            link: https(&track.location).filter(|link| anybodys(link)),
        }
    }
}

fn host(address: &str) -> Option<String> {
    url::Url::parse(address.trim()).ok()?.host_str().map(str::to_owned)
}

/// Whether an address may be shown to everybody the listener knows: a page of a public
/// service. Another one may be the listener's own server, or carry what opens it.
fn anybodys(link: &str) -> bool {
    let Ok(url) = url::Url::parse(link) else { return false };
    let open = ["youtube.com", "youtu.be", "archive.org", "soundcloud.com", "spotify.com", "tidal.com", "deezer.com", "apple.com"];
    let host = url.host_str().unwrap_or_default();
    let known = open.iter().any(|o| host == *o || host.strip_suffix(o).is_some_and(|s| s.ends_with('.')));
    // SoundCloud's private songs open for whoever has the last part of their address.
    let private = host.ends_with("soundcloud.com") && url.path_segments().is_some_and(|mut p| p.any(|s| s.starts_with("s-")));
    known && !private && url.username().is_empty() && url.password().is_none()
}

/// The seconds since the Unix epoch, which is what both Discord and Last.fm count in.
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_pages_and_pictures_are_shown_to_others() {
        let shown = |location: &str, thumbnail: &str| {
            let t = crate::model::Track { location: location.into(), thumbnail: thumbnail.into(), ..Default::default() };
            let now = NowPlaying::from_track(&t, 0., true);
            (now.link.is_some(), now.cover.is_some())
        };
        assert_eq!(shown("https://music.youtube.com/watch?v=x", "https://lh3.googleusercontent.com/x"), (true, true));
        assert_eq!(shown("https://soundcloud.com/a/song", "https://i1.sndcdn.com/a.jpg"), (true, true));
        assert_eq!(shown("https://soundcloud.com/a/song/s-AbCd12", ""), (false, false));
        assert_eq!(shown("https://music.my-home.example/stream?t=1", "https://music.my-home.example/cover?t=1"), (false, false));
        assert_eq!(shown("https://me:word@archive.org/x", "subsonic:7"), (false, false));
        assert_eq!(shown("https://notyoutube.com/x", ""), (false, false));
    }
}
