//! Which TIDAL client ID Rillune signs in with, and where it comes from.
//!
//! The listener can set one in Settings, without building Rillune again; it is kept with the
//! other settings and wins over the one the build came with. There is no secret with either:
//! Rillune signs in with PKCE, as a public app does. Only a client ID registered for Rillune,
//! or for the listener's own build of it, belongs here, never one of TIDAL's own apps or of
//! somebody else's.

use crate::model::Settings;
use std::path::Path;

/// Where Rillune's own registered client ID goes. This is a PLACEHOLDER, not an ID: it is not
/// of the shape of one, so it is never sent to TIDAL, and until it is replaced the listener is
/// asked for theirs. A build may bring its own instead, in `RILLUNE_TIDAL_CLIENT_ID`.
pub const DEFAULT_TIDAL_CLIENT_ID: &str = "<rillune-client-id-not-set>";

/// Whether this build offers TIDAL at all: only one built with `RILLUNE_TIDAL_CLIENT_ID`. A
/// build without it shows nothing of TIDAL, also not to someone signed in before, so that no
/// release has TIDAL in it by accident. The variable need not hold an ID: with any other word
/// in it (`set-in-settings`) TIDAL is offered, and the ID is asked for in Settings.
pub const OFFERED: bool = option_env!("RILLUNE_TIDAL_CLIENT_ID").is_some();

/// Said when what was typed is not a client ID.
pub const EMPTY: &str = "Type a client ID first.";
pub const MALFORMED: &str = "That is not a TIDAL client ID. It is 8 to 40 letters and digits, with nothing between them.";
/// Said when there is no ID to sign in with.
pub const MISSING: &str = "There is no TIDAL client ID yet. Put yours, from developer.tidal.com, under TIDAL in Settings.";

/// Where the ID in use comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Set by the listener, in Settings.
    Configured,
    /// The one this build came with.
    BuiltIn,
}

/// The ID in use, and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    pub id: String,
    pub origin: Origin,
}

/// Whether something is of the shape of a TIDAL client ID: `^[A-Za-z0-9]{8,40}$`.
fn shaped(id: &str) -> bool {
    (8..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// What was typed, as a client ID, or why it is not one. Spaces a copy brought along at
/// either end are not part of it.
pub fn checked(typed: &str) -> Result<String, &'static str> {
    match typed.trim() {
        "" => Err(EMPTY),
        id if shaped(id) => Ok(id.to_owned()),
        _ => Err(MALFORMED),
    }
}

/// The ID of the build: its own, or the constant above once that is one. None while both are
/// only placeholders.
fn built_in() -> Option<&'static str> {
    [option_env!("RILLUNE_TIDAL_CLIENT_ID").unwrap_or_default().trim(), DEFAULT_TIDAL_CLIENT_ID].into_iter().find(|id| shaped(id))
}

fn choose(settings: &str, built_in: Option<&str>) -> Option<Active> {
    // Something kept by an earlier version that is not an ID is as good as nothing set.
    if let Ok(id) = checked(settings) {
        return Some(Active { id, origin: Origin::Configured });
    }
    built_in.map(|id| Active { id: id.to_owned(), origin: Origin::BuiltIn })
}

/// The ID a sign-in uses now, and where it is from; `settings` is `Settings::tidal_client`.
pub fn active_client(settings: &str) -> Option<Active> {
    OFFERED.then(|| choose(settings, built_in())).flatten()
}

/// The ID a sign-in uses now.
pub fn client_id(settings: &str) -> Option<String> {
    active_client(settings).map(|a| a.id)
}

/// Puts what the listener typed in use, or says why not and changes nothing. True when the
/// ID in use is another one now: whoever was signed in was signed in to the old one, and has
/// been signed out of it. The caller saves the settings.
pub fn configure(data: &Path, settings: &mut Settings, typed: &str) -> Result<bool, &'static str> {
    let id = checked(typed)?;
    Ok(put(data, settings, id, built_in()))
}

/// Goes back to the ID the build came with. True when that is another one than before.
pub fn restore_default(data: &Path, settings: &mut Settings) -> bool {
    put(data, settings, String::new(), built_in())
}

fn put(data: &Path, settings: &mut Settings, id: String, built_in: Option<&str>) -> bool {
    let of = |s: &Settings| choose(&s.tidal_client, built_in).map(|a| a.id);
    let before = of(settings);
    settings.tidal_client = id;
    let changed = of(settings) != before;
    if changed {
        // A token belongs to the ID it was given to, and so does a sign-in still waiting for
        // the browser: neither is of any use to the new one.
        super::cancel_sign_in();
        super::Account::forget(data);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::super::{Account, sign_in_page};
    use super::*;

    const MINE: &str = "InventedForATest01";
    const OTHER: &str = "AnotherInvented02";

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rillune-client-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_what_looks_like_a_client_id_is_taken() {
        assert_eq!(checked(MINE).unwrap(), MINE);
        assert_eq!(checked("  InventedForATest01\r\n").unwrap(), MINE, "a copy brings spaces along");
        assert_eq!([checked(""), checked("   ")], [Err(EMPTY), Err(EMPTY)]);
        for bad in ["short7c", "with-hyphens-in-it", "with space inside", "https://developer.tidal.com", "ünïcödé12345", &"a".repeat(41)] {
            assert_eq!(checked(bad), Err(MALFORMED), "{bad}");
        }
        assert!(checked(&"a".repeat(8)).is_ok() && checked(&"a".repeat(40)).is_ok());
    }

    /// The default is a placeholder, and a placeholder is never used as an ID.
    #[test]
    fn the_placeholder_is_never_sent_to_tidal() {
        assert!(!shaped(DEFAULT_TIDAL_CLIENT_ID));
        assert!(built_in().is_none_or(shaped));
        assert_eq!(choose("", None), None);
        assert_eq!(choose("not an id", None), None);
    }

    #[test]
    fn the_id_in_use_says_where_it_is_from() {
        assert_eq!(choose(MINE, Some(OTHER)), Some(Active { id: MINE.into(), origin: Origin::Configured }));
        assert_eq!(choose("", Some(OTHER)), Some(Active { id: OTHER.into(), origin: Origin::BuiltIn }));
        assert_eq!(choose("left by an older version", Some(OTHER)).unwrap().origin, Origin::BuiltIn);
    }

    /// Set, refused, set again, gone back to the default: what is kept is only ever an ID or
    /// nothing, and it is there after Rillune was closed.
    #[test]
    fn a_client_id_is_kept_across_restarts_and_a_wrong_one_is_not() {
        let _alone = super::super::alone();
        let dir = folder("kept");
        let library = dir.join("library.sqlite");
        let read = || crate::store::Store::open(&library).unwrap().state::<Settings>("settings").unwrap();
        let write = |s: &Settings| crate::store::Store::open(&library).unwrap().save_state("settings", s).unwrap();
        let mut s = Settings::default();
        assert!(s.tidal_client.is_empty(), "nothing is set to begin with");
        assert_eq!(configure(&dir, &mut s, MINE), Ok(true));
        write(&s);
        let mut s = read();
        assert_eq!(s.tidal_client, MINE);
        assert_eq!((configure(&dir, &mut s, " "), configure(&dir, &mut s, "no good!")), (Err(EMPTY), Err(MALFORMED)));
        assert_eq!(s.tidal_client, MINE, "a refused one changes nothing");
        restore_default(&dir, &mut s);
        write(&s);
        assert!(read().tidal_client.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another ID signs out of the old one and ends a sign-in still waiting; the same one again
    /// does neither. What a sign-in then asks TIDAL with is the new ID.
    #[test]
    fn another_client_id_asks_for_a_new_sign_in() {
        let _alone = super::super::alone();
        let dir = folder("applied");
        let mut s = Settings { tidal_client: MINE.into(), ..Settings::default() };
        let account = Account { access: "a".into(), refresh: "r".into(), client: MINE.into(), ..Account::default() };
        account.save(&dir).unwrap();
        assert!(!put(&dir, &mut s, MINE.into(), None));
        assert!(Account::load(&dir).is_some(), "nothing changed, so nobody is signed out");

        super::super::begin_sign_in(MINE, super::super::DESKTOP_REDIRECT, |_| {});
        assert!(put(&dir, &mut s, OTHER.into(), None));
        assert!(Account::load(&dir).is_none() && !dir.join("tidal.json").exists(), "the old ID's token is gone");
        assert!(sign_in_page().is_none(), "and so is the sign-in that waited");

        let next = choose(&s.tidal_client, None).unwrap().id;
        let page = super::super::begin_sign_in(&next, super::super::DESKTOP_REDIRECT, |_| {});
        assert!(page.contains(&format!("client_id={OTHER}")) && !page.contains(MINE), "{page}");
        super::super::cancel_sign_in();

        // Back to a default that is the very ID in use: no reason to sign anyone out.
        account.save(&dir).unwrap();
        assert!(!put(&dir, &mut s, String::new(), Some(OTHER)));
        assert!(s.tidal_client.is_empty() && Account::load(&dir).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
