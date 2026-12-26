//! What Rillune knows of TIDAL while it runs. Asked while windows draw, so it is held in
//! memory. In the tests every thread has its own, so that tests running side by side do not
//! change it under one another.

use super::auth::Trouble;

#[derive(Default)]
pub(super) struct State {
    /// Whether a listener is signed in; None until the file was looked at.
    pub signed_in: Option<bool>,
    /// What is the matter with the sign-in.
    pub trouble: Option<Trouble>,
    /// Whether TIDAL gives this app whole songs (true) or previews (false); None until it said.
    pub whole: Option<bool>,
    /// TIDAL failed to give a song this session.
    pub failed: bool,
}

const NOTHING: State = State { signed_in: None, trouble: None, whole: None, failed: false };

#[cfg(not(test))]
pub(super) fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    static STATE: std::sync::Mutex<State> = std::sync::Mutex::new(NOTHING);
    f(&mut STATE.lock().unwrap_or_else(|p| p.into_inner()))
}
#[cfg(test)]
pub(super) fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    thread_local! {
        static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(NOTHING) };
    }
    STATE.with(|s| f(&mut s.borrow_mut()))
}
