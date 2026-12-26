//! TIDAL, through its official interface and nothing else. The listener signs in on TIDAL's own
//! page (authorization code with PKCE, a client ID registered for Rillune, no secret anywhere),
//! browses TIDAL's catalogue, and hears TIDAL's own previews of its songs.
//!
//! In parts, so that each can be read, and replaced, by itself:
//!
//! - `client`: which client ID is used, set in Settings or built in.
//! - `auth`: signing in, renewing, signing out, and the tokens kept on this device.
//! - `api`: asking `openapi.tidal.com/v2`, and saying in words what went wrong.
//! - `catalogue`: search, collection, artists, records, playlists and songs (`Catalogue`).
//! - `resolve`: from a song's id to a stream that may be played (`PlaybackResolver`).
//! - `decode`: from that stream to Rillune's own engine.
//!
//! These are refused here, not only in the windows: a whole song is not played, only TIDAL's
//! preview of it, which is never passed off as the song; an encrypted stream is refused; what
//! is played is held in memory, and never kept as a file; and nothing of it goes to another
//! device. No report of what was played is sent to TIDAL.
//!
//! TIDAL has not approved any of it. Its published terms do not cover previews in an engine of
//! Rillune's own: `docs/tidal/README.md` lists where the two differ.

mod api;
mod auth;
mod catalogue;
mod client;
pub mod decode;
pub mod resolve;
mod state;
#[cfg(test)]
mod tests;

pub use api::Refused;
pub use auth::{
    Account, DESKTOP_REDIRECT, PHONE_REDIRECT, Pkce, SCOPES, Trouble, WAIT, begin_sign_in, cancel_sign_in, challenge_of, finish_sign_in, fresh, paste_sign_in, pasted, renew, sign_in_page,
    sign_in_url, sign_in_waited, signed_in, trouble, wait_for_sign_in,
};
pub use catalogue::{Catalogue, catalogue, page, search, search_cards, seconds, tracks_in_order, tracks_of, use_catalogue, yours};
pub use client::{Active, DEFAULT_TIDAL_CLIENT_ID, EMPTY, MISSING, OFFERED, Origin, active_client, checked, client_id, configure, restore_default};
pub use decode::{Sound, flac_of_piece, segments, sound_of};
pub use resolve::{
    ENCRYPTED, Manifest, NEEDS_AUTHORIZATION, PlaybackResolver, ResolvedStream, Unresolved, formats, judge, learn_access, manifest, manifest_of, plays, plays_in_tidal, plays_previews, previews_only, quality_names, resolver,
    use_resolver,
};

#[cfg(test)]
pub(crate) use {api::fake, auth::alone};

use crate::model::Track;

pub const SOURCE: &str = "TIDAL";

/// Said wherever TIDAL plays: its songs are its service, and what plays here is a preview.
pub const ABOUT: &str = "A TIDAL service, not a local copy. Rillune plays TIDAL's 30-second previews; the whole song plays in TIDAL, with your own plan.";

/// Said when a song of TIDAL's would be kept as a file, by a download or in any other way.
pub const NOT_KEPT: &str = "TIDAL's songs are played, and never kept as files.";
/// Said when a TIDAL song would play on another device.
pub const HERE_ONLY: &str = "TIDAL songs play only on this device.";

/// Where a TIDAL song or page is on TIDAL itself, for its own app or site: the whole song
/// plays there with the listener's plan while Rillune is given previews.
pub fn web(key: &str) -> Option<String> {
    let mut parts = key.strip_prefix("tidal:")?.splitn(2, ':');
    let (what, id) = (parts.next()?, parts.next()?);
    matches!(what, "album" | "playlist" | "artist" | "track").then(|| format!("https://tidal.com/browse/{what}/{id}"))
}

/// Whether a song is TIDAL's own, as it streams: never kept as a file, never sent elsewhere.
pub fn is_tidal(t: &Track) -> bool {
    t.source == SOURCE || t.id.starts_with("tidal:")
}

/// Whether an address is TIDAL's (`tidal.com` and what is under it): nothing there is given to
/// a downloader.
pub fn is_address(url: &str) -> bool {
    url::Url::parse(url.trim()).ok().and_then(|u| u.host_str().map(|h| h == "tidal.com" || h.ends_with(".tidal.com"))).unwrap_or(false)
}

/// Which side of the line a song is on: TIDAL (true), another service (false), or the
/// listener's own file (None), which goes with either.
pub fn side(t: &Track) -> Option<bool> {
    (!t.is_local()).then(|| is_tidal(t))
}

/// TIDAL's songs share a list only with the listener's own files, never with another
/// service's songs: TIDAL's design guidelines do not want TIDAL beside similar services. The
/// side of the song at `at` (or, for one of the listener's files, the first song of a service)
/// stays. The list, where the song at
/// `at` is now, and how many songs left.
pub fn apart(mut tracks: Vec<Track>, at: usize) -> (Vec<Track>, usize, usize) {
    let keep = tracks.get(at).and_then(side).or_else(|| tracks.iter().find_map(side));
    let Some(keep) = keep else { return (tracks, at, 0) };
    let (before, mut index, mut i) = (tracks.len(), at, 0);
    tracks.retain(|t| {
        let stays = side(t).is_none_or(|s| s == keep);
        if !stays && i < at {
            index -= 1;
        }
        i += 1;
        stays
    });
    let (gone, last) = (before - tracks.len(), tracks.len().saturating_sub(1));
    (tracks, index.min(last), gone)
}

/// Said when songs were left out of a list for it.
pub const APART: &str = "TIDAL plays apart from other services, so their songs were left out of this queue.";

