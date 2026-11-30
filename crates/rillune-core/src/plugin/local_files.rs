//! The music on this computer, as a provider: the example to copy from.
//!
//! It needs no sign-in and no network, so each method is as short as it can be. The
//! comments say what a provider that does need them would do in the same place.

use super::{AudioSourceProvider, Host, LoginHost, Registration};
use crate::{model::Track, store::Store, work::Ticket};
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct LocalFilesProvider {
    database: PathBuf,
}

/// What `rillune-plugins` (or, for this one, the manager) registers.
pub fn provider() -> Registration {
    Registration { id: "local", name: "Local", make: |host| Ok(Arc::new(LocalFilesProvider::new(&host))) }
}

impl LocalFilesProvider {
    /// Made the first time the listener picks the source. Read what `host.kept("token")`
    /// gives here, and do not go to the network: nobody has asked to sign in yet.
    pub fn new(host: &Host) -> Self {
        Self { database: host.database.clone() }
    }
}

impl AudioSourceProvider for LocalFilesProvider {
    /// Your own files ask for nobody's permission. Another provider answers whether it
    /// has a token, without trying it out.
    fn is_authenticated(&self) -> bool {
        true
    }

    /// Nothing to do here. Another provider opens the service's page with `with.open`,
    /// waits for the answer (asking `ticket.canceled()` as it waits), and keeps the
    /// token with `host.keep("token", …)`.
    fn login(&self, _: &dyn LoginHost, _: &Ticket) -> Result<()> {
        Ok(())
    }

    /// Nothing to forget. Another provider empties what it kept.
    fn logout(&self) -> Result<()> {
        Ok(())
    }

    /// The library's songs on this computer. Another provider asks its service, and
    /// fills in as much of each `Track` as it is told: title, artist, album, duration,
    /// thumbnail, and an `id` by which `get_stream_url` will know it again.
    fn search(&self, query: &str, _: &Ticket) -> Result<Vec<Track>> {
        Store::open(&self.database)?.page(query.trim(), "Local", "Title", 0, 200)
    }

    /// A file: `location` says where, and that is all there is to it. Another provider
    /// sets `stream` instead:
    ///
    /// ```ignore
    /// track.stream = Some(RemoteStream {
    ///     url: "https://music.example.com/song.flac".into(),
    ///     headers: vec![("Authorization".into(), format!("Bearer {token}"))],
    ///     sample_rate: 44_100,        // 0 when unknown
    ///     expires: 0,                 // Unix seconds; 0 for never
    ///     ..RemoteStream::default()
    /// });
    /// ```
    fn get_stream_url(&self, track_id: &str, _: &Ticket) -> Result<Track> {
        let track = Store::open(&self.database)?.get(track_id)?.context("That song is not in your library.")?;
        anyhow::ensure!(track.is_local(), "That song is not on this computer.");
        anyhow::ensure!(Path::new(&track.location).is_file(), "{} is no longer where Rillune last found it.", track.title);
        Ok(track)
    }
}
