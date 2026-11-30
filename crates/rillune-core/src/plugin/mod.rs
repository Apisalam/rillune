//! Sources that are attached rather than built in.
//!
//! A source is anything that implements [`AudioSourceProvider`]: it can be searched, and
//! it can say where a song's audio is. Where that is, is either an address FFmpeg plays
//! (plain audio over http or https) or a file on this computer.
//!
//! What a provider must not be is a way around a service's protection: an address has to
//! be plain audio the listener may play, and there is nowhere here to put a key.
//!
//! [`local_files`] is the example to read first. `crates/rillune-plugins/README.md` says
//! how to attach one.

pub mod local_files;
mod manager;

pub use manager::{Info, SourceManager, State, manager};

use crate::{model::Track, work::Ticket};
use anyhow::Result;
use std::{path::PathBuf, sync::Arc};

/// How a provider speaks to the listener while signing in. Rillune never sees a
/// password: the listener types it on the service's own page.
pub trait LoginHost: Send + Sync {
    /// Open a page in the listener's browser.
    fn open(&self, url: &str);
    /// A line for the listener to read: a code to type, what is being waited for.
    fn say(&self, text: &str);
}

/// What a provider is given when it is made.
#[derive(Clone, Debug)]
pub struct Host {
    /// A folder of the provider's own, for what it has to remember. Only this user can
    /// read it, and it is not part of what Rillune publishes or exports.
    pub folder: PathBuf,
    /// The library, for providers that read it.
    pub database: PathBuf,
}
impl Host {
    /// Keep something, such as a sign-in. Nothing to keep removes it.
    pub fn keep(&self, name: &str, value: &str) -> Result<()> {
        let path = self.folder.join(Self::file(name)?);
        if value.is_empty() {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        std::fs::create_dir_all(&self.folder)?;
        let part = path.with_extension("part");
        std::fs::write(&part, value)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&part, &path)?;
        Ok(())
    }
    pub fn kept(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.folder.join(Self::file(name).ok()?)).ok()
    }
    fn file(name: &str) -> Result<String> {
        anyhow::ensure!(
            !name.is_empty() && name.len() <= 60 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "That is not a name to keep something under."
        );
        Ok(format!("{name}.kept"))
    }
}

/// A source of music.
///
/// Every call is made on a thread of its own, never on the one that draws the window, so
/// a provider may simply wait for the network. Ask `ticket.canceled()` now and then in
/// anything long, and stop when it says yes.
pub trait AudioSourceProvider: Send + Sync {
    /// Whether the listener is signed in, as far as is known here. It must not ask the
    /// network: it is called while drawing.
    fn is_authenticated(&self) -> bool;
    /// Sign in. Called only when the listener pressed the button for it.
    fn login(&self, with: &dyn LoginHost, ticket: &Ticket) -> Result<()>;
    /// Sign out, and forget whatever was kept.
    fn logout(&self) -> Result<()>;
    /// Songs that match what was typed. `id` is the provider's own; Rillune makes it
    /// unique across sources.
    fn search(&self, query: &str, ticket: &Ticket) -> Result<Vec<Track>>;
    /// The song with its audio: `stream` is set to an address, or `location` to a file.
    /// Called right before it is needed, and again when an address stops working.
    fn get_stream_url(&self, track_id: &str, ticket: &Ticket) -> Result<Track>;
}

/// How a provider makes itself known. Nothing of it runs until the listener picks it.
#[derive(Clone)]
pub struct Registration {
    /// Short, lower case, and never changed: songs in the library carry it.
    pub id: &'static str,
    /// What the listener sees.
    pub name: &'static str,
    pub make: fn(Host) -> Result<Arc<dyn AudioSourceProvider>>,
}
