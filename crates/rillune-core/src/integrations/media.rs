//! The keyboard's media keys and the system's own media card (SMTC on Windows, MPRIS
//! on Linux): what plays, and the buttons that answer.

use super::{Action, send};
use crate::audio::{Command, State};
use crate::model::{Queue, Track};
use anyhow::Result;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

/// What the card was last told of the song. How long a stream is, and its cover, are known only
/// some time after it began: then the card is told again.
#[derive(Default, PartialEq, Debug)]
struct Told {
    id: String,
    title: String,
    artist: String,
    album: String,
    cover: Option<PathBuf>,
    seconds: u32,
}
impl Told {
    fn of(track: &Track, cover: Option<&Path>, seconds: u32) -> Self {
        Self {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            cover: cover.map(Path::to_owned),
            seconds,
        }
    }
    /// Asked with every tick, so nothing is copied for it.
    fn holds(&self, track: &Track, cover: Option<&Path>, seconds: u32) -> bool {
        self.id == track.id
            && self.seconds == seconds
            && self.cover.as_deref() == cover
            && self.title == track.title
            && self.artist == track.artist
            && self.album == track.album
    }
}

/// A picture's file as the system's card takes it. On Windows what follows `file://` is handed
/// to the system as it is, and that opens nothing but a path of its own kind.
fn link(picture: &Path) -> Option<String> {
    if cfg!(windows) {
        return Some(format!("file://{}", picture.to_str()?.replace('/', "\\")));
    }
    url::Url::from_file_path(picture).ok().map(|u| u.to_string())
}

/// Seconds as a time. What is not a number, or has no end, is none.
fn time(seconds: f32) -> Duration {
    crate::outside::duration(f64::from(seconds))
}

pub struct Controls {
    controls: MediaControls,
    told: Told,
    playing: bool,
    second: u32,
    /// What a card that shuffles, repeats or changes the volume starts from.
    now: Arc<Mutex<Now>>,
}
#[derive(Default)]
struct Now {
    queue: Arc<Queue>,
    volume: f32,
}
impl Controls {
    /// `hwnd` is the window's handle on Windows and unused elsewhere.
    pub fn new(hwnd: isize, sender: mpsc::SyncSender<Command>) -> Result<Self> {
        // souvlaki's Windows backend cannot work without a window to speak for.
        anyhow::ensure!(!cfg!(windows) || hwnd != 0, "There is no window for the media keys yet");
        let mut controls = MediaControls::new(PlatformConfig {
            display_name: "Rillune",
            dbus_name: "rillune",
            hwnd: Some(hwnd as *mut std::ffi::c_void),
        })?;
        let now = Arc::new(Mutex::new(Now::default()));
        let known = now.clone();
        controls.attach(move |event| {
            let known = known.lock().unwrap_or_else(|p| p.into_inner());
            let command = match event {
                MediaControlEvent::Play => Some(Command::Play),
                MediaControlEvent::Pause => Some(Command::Pause),
                MediaControlEvent::Toggle => Some(Command::Toggle),
                MediaControlEvent::Next => Some(Command::Next),
                MediaControlEvent::Previous => Some(Command::Previous),
                MediaControlEvent::Stop => Some(Command::Stop),
                MediaControlEvent::SetPosition(pos) => Some(Command::Seek(pos.0.as_secs_f32())),
                // The window does the rest, so that its own slider and what it keeps agree.
                other => {
                    match other {
                        MediaControlEvent::SetVolume(value) => send(Action::Volume(value as f32 - known.volume)),
                        MediaControlEvent::SeekBy(way, by) => {
                            send(Action::Seek(if way == SeekDirection::Forward { by.as_secs_f32() } else { -by.as_secs_f32() }))
                        }
                        MediaControlEvent::Raise => send(Action::Show),
                        MediaControlEvent::Quit => send(Action::Quit),
                        _ => {}
                    }
                    modes(&other, &known.queue)
                }
            };
            if let Some(command) = command {
                let _ = sender.try_send(command);
            }
        })?;
        Ok(Self {
            controls,
            told: Told::default(),
            playing: false,
            second: u32::MAX,
            now,
        })
    }
    /// How loud it is, which only Linux shows on its card.
    pub fn volume(&mut self, volume: f32) {
        let mut now = self.now.lock().unwrap_or_else(|p| p.into_inner());
        if now.volume != volume {
            now.volume = volume;
            #[cfg(target_os = "linux")]
            let _ = self.controls.set_volume((f64::from(volume) * 1000.).round() / 1000.);
        }
    }
    pub fn update(&mut self, state: &State) {
        {
            let mut now = self.now.lock().unwrap_or_else(|p| p.into_inner());
            if !Arc::ptr_eq(&now.queue, &state.queue) {
                now.queue = state.queue.clone();
                #[cfg(target_os = "linux")]
                let _ = self.controls.set_modes(state.queue.shuffle, repeats(state.queue.repeat));
            }
        }
        let second = state.position.max(0.) as u32;
        if let Some(track) = state.queue.current() {
            let same = self.told.id == track.id;
            // A streamed song has its cover once it was fetched: looked for once a second.
            let kept = match &track.cover {
                None if same && self.told.cover.is_some() => self.told.cover.clone(),
                None if !same || self.second != second => {
                    crate::library::kept_thumbnail(track, &crate::store::data_dir().join("covers"))
                }
                _ => None,
            };
            let cover = track.cover.as_deref().or(kept.as_deref());
            // Linux shows the length the library has until the song itself is open.
            let length = if cfg!(target_os = "linux") && state.duration <= 0. { track.duration as f32 } else { state.duration };
            self.tell(track, cover, length);
        }
        if self.playing != state.playing || self.second != second {
            let progress = Some(MediaPosition(time(state.position)));
            let status = if state.playing {
                MediaPlayback::Playing { progress }
            } else if state.position > 0. {
                MediaPlayback::Paused { progress }
            } else {
                MediaPlayback::Stopped
            };
            let _ = self.controls.set_playback(status);
            self.playing = state.playing;
            self.second = second;
        }
    }
    fn tell(&mut self, track: &Track, cover: Option<&Path>, duration: f32) {
        let length = time(duration);
        let seconds = length.as_secs() as u32;
        if !self.told.holds(track, cover, seconds) {
            let link = cover.and_then(link);
            let _ = self.controls.set_metadata(MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artist),
                album: Some(&track.album),
                cover_url: link.as_deref(),
                duration: Some(length),
            });
            self.told = Told::of(track, cover, seconds);
            // A Mac forgets with it how far the song is, so that is said again as well.
            self.second = u32::MAX;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_is_told_again_when_the_length_or_the_cover_comes_later() {
        let song = Track { id: "a".into(), title: "Slow Water".into(), artist: "Nobody".into(), ..Default::default() };
        let cover = Path::new("covers/a.jpg");
        let told = Told::of(&song, None, 0);
        assert!(told.holds(&song, None, 0));
        assert!(!told.holds(&song, None, 212), "the length came");
        assert!(!told.holds(&song, Some(cover), 0), "the cover came");
        let told = Told::of(&song, Some(cover), 212);
        assert!(told.holds(&song, Some(cover), 212));
        assert!(!told.holds(&Track { id: "b".into(), ..song.clone() }, Some(cover), 212));
        assert!(!told.holds(&Track { title: "Slow Water, live".into(), ..song }, Some(cover), 212));
    }

    #[test]
    fn a_cover_is_named_the_way_the_system_opens_it() {
        if cfg!(windows) {
            assert_eq!(link(Path::new("C:/Some music/a b.jpg")).as_deref(), Some("file://C:\\Some music\\a b.jpg"));
        } else {
            assert_eq!(link(Path::new("/Some music/a b.jpg")).as_deref(), Some("file:///Some%20music/a%20b.jpg"));
        }
    }

    #[test]
    fn a_stream_without_an_end_has_no_length() {
        assert_eq!(time(f32::INFINITY), Duration::ZERO);
        assert_eq!(time(f32::NAN), Duration::ZERO);
        assert_eq!(time(-3.), Duration::ZERO);
        assert_eq!(time(1.5), Duration::from_millis(1500));
    }
}

/// The queue as a card asks for it: shuffled or not, and what is repeated.
#[cfg(target_os = "linux")]
fn modes(event: &MediaControlEvent, queue: &Queue) -> Option<Command> {
    let mut queue = queue.clone();
    match event {
        MediaControlEvent::SetShuffle(on) if *on != queue.shuffle => queue.toggle_shuffle(),
        MediaControlEvent::SetLoop(what) if *what != repeats(queue.repeat) => queue.repeat = (0..3).find(|n| repeats(*n) == *what)?,
        _ => return None,
    }
    Some(Command::Queue(queue))
}
#[cfg(not(target_os = "linux"))]
fn modes(_: &MediaControlEvent, _: &Queue) -> Option<Command> {
    None
}
#[cfg(target_os = "linux")]
fn repeats(repeat: u8) -> souvlaki::LoopStatus {
    match repeat {
        0 => souvlaki::LoopStatus::None,
        1 => souvlaki::LoopStatus::Playlist,
        _ => souvlaki::LoopStatus::Track,
    }
}
