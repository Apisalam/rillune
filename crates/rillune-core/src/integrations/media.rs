//! The keyboard's media keys and the system's own media card (SMTC on Windows, MPRIS
//! on Linux): what plays, and the buttons that answer.

use crate::audio::{Command, State};
use anyhow::Result;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::{sync::mpsc, time::Duration};
pub struct Controls {
    controls: MediaControls,
    track: String,
    playing: bool,
    second: u32,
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
        controls.attach(move |event| {
            let command = match event {
                MediaControlEvent::Play => Some(Command::Play),
                MediaControlEvent::Pause => Some(Command::Pause),
                MediaControlEvent::Toggle => Some(Command::Toggle),
                MediaControlEvent::Next => Some(Command::Next),
                MediaControlEvent::Previous => Some(Command::Previous),
                MediaControlEvent::Stop => Some(Command::Stop),
                MediaControlEvent::SetPosition(pos) => Some(Command::Seek(pos.0.as_secs_f32())),
                MediaControlEvent::SetVolume(value) => Some(Command::Volume(value as f32)),
                _ => None,
            };
            if let Some(command) = command {
                let _ = sender.try_send(command);
            }
        })?;
        Ok(Self {
            controls,
            track: String::new(),
            playing: false,
            second: u32::MAX,
        })
    }
    pub fn update(&mut self, state: &State) {
        if let Some(track) = state.queue.current()
            && self.track != track.id
        {
            let cover = track
                .cover
                .as_ref()
                .and_then(|p| url::Url::from_file_path(p).ok())
                .map(|u| u.to_string());
            let _ = self.controls.set_metadata(MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artist),
                album: Some(&track.album),
                cover_url: cover.as_deref(),
                duration: Some(Duration::from_secs_f32(state.duration.max(0.))),
            });
            self.track = track.id.clone();
        }
        let second = state.position.max(0.) as u32;
        if self.playing != state.playing || self.second != second {
            let progress = Some(MediaPosition(Duration::from_secs_f32(
                state.position.max(0.),
            )));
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
}
