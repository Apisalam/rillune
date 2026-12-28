//! The phone app's side of the player core: the same engine, library and services as
//! the desktop, behind four C functions that speak JSON.
//!
//! `rl_call` takes `{"do": "...", ...}` and answers `{"ok": ...}` or `{"error": "..."}`.
//! Calls that reach the network block, so the app makes them off its own drawing
//! thread. `rl_wait` blocks until something changed and answers with what plays.

mod decks;
mod find;
mod made;
mod more;
mod player;
mod rest;
mod set;
#[cfg(test)]
mod asked;
#[cfg(test)]
mod weight;

use player::Player;
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::OnceLock,
};

static PLAYER: OnceLock<Player> = OnceLock::new();

fn answer(result: anyhow::Result<Value>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(e) => json!({ "error": worded(format!("{e:#}")) }),
    }
}

/// A full phone is said in plain words, whoever noticed it: the library or a file.
fn worded(error: String) -> String {
    if error.contains("database or disk is full") || error.contains("No space left on device") { "There is no room left on this phone.".into() } else { error }
}

#[test]
fn a_full_phone_is_said_in_plain_words() {
    let full = "There is no room left on this phone.";
    assert_eq!(worded("database or disk is full: Error code 13: database or disk is full".into()), full);
    assert_eq!(worded("writing the picture: No space left on device (os error 28)".into()), full);
    assert_eq!(worded("There is no such song.".into()), "There is no such song.");
}

/// Start the player on the app's own folder. Asked again, it only says it is running.
pub fn start(dir: &str) -> Value {
    if PLAYER.get().is_some() {
        return json!({ "ok": true });
    }
    answer(Player::start(dir.into()).map(|p| {
        let _ = PLAYER.set(p);
        json!(true)
    }))
}

/// A download has moved on, which it says many times a second: whoever waits is told, a few
/// times a second at most.
fn woken() {
    with(|p| p.stir());
}
/// Work on the player that runs.
fn with(work: impl FnOnce(&player::Inner)) {
    if let Some(p) = PLAYER.get() {
        work(&p.0);
    }
}

pub fn call(text: &str) -> Value {
    let Some(player) = PLAYER.get() else { return json!({ "error": "The player has not started." }) };
    match serde_json::from_str(text) {
        Ok(request) => answer(player.call(&request)),
        Err(e) => json!({ "error": format!("Not a request: {e}") }),
    }
}

pub fn wait(since: u64) -> Value {
    PLAYER.get().map_or(Value::Null, |p| p.wait(since))
}

/// What the lock screen, a headset, a watch or a car asks for, past the app: it may be asleep,
/// or busy. Done on a thread of its own, in the order it was asked. False while there is no
/// player yet.
pub fn control(what: &str, at: i64) -> bool {
    static TO: OnceLock<std::sync::mpsc::Sender<Value>> = OnceLock::new();
    let request = match what {
        "play" => json!({"do": "resume"}),
        "pause" | "toggle" | "next" | "previous" => json!({"do": what}),
        "seek" => json!({"do": "seek", "to": at.max(0) as f64 / 1000.}),
        _ => return false,
    };
    if PLAYER.get().is_none() {
        return false;
    }
    let to = TO.get_or_init(|| {
        let (to, asked) = std::sync::mpsc::channel::<Value>();
        let _ = std::thread::Builder::new().name("rillune-control".into()).spawn(move || {
            for request in asked {
                let _ = catch_unwind(AssertUnwindSafe(|| PLAYER.get().map(|p| p.call(&request))));
            }
        });
        to
    });
    to.send(request).is_ok()
}

fn out(work: impl FnOnce() -> Value) -> *mut c_char {
    let value = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| json!({ "error": "Something went wrong in the player." }));
    // JSON writes a nul as \u0000, so there is none to end the text early.
    CString::new(value.to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// `text` is null or a C string that lives until this returns.
unsafe fn input(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller's promise.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// # Safety
/// `dir` is null or a C string that lives until this returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rl_start(dir: *const c_char) -> *mut c_char {
    // SAFETY: the caller's promise.
    let dir = unsafe { input(dir) };
    rillune_core::musicbrainz::allow();
    out(|| start(&dir))
}

/// # Safety
/// `request` is null or a C string that lives until this returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rl_call(request: *const c_char) -> *mut c_char {
    // SAFETY: the caller's promise.
    let request = unsafe { input(request) };
    out(|| call(&request))
}

#[unsafe(no_mangle)]
pub extern "C" fn rl_wait(since: u64) -> *mut c_char {
    out(|| wait(since))
}

/// # Safety
/// `text` came from one of the functions here and is given back once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rl_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the caller's promise.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// Android's sound output asks for the app's context. The app hands it over once,
/// before the player starts.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_rillune_player_Native_init(env: jni::JNIEnv, _: jni::objects::JClass, context: jni::objects::JObject) {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        if let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(context)) {
            // SAFETY: the machine outlives the process, and the reference is never let go.
            unsafe { ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), context.as_obj().as_raw().cast()) };
            std::mem::forget(context);
        }
    });
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_rillune_player_Native_control(mut env: jni::JNIEnv, _: jni::objects::JClass, what: jni::objects::JString, at: jni::sys::jlong) -> jni::sys::jboolean {
    let what: String = env.get_string(&what).map(Into::into).unwrap_or_default();
    control(&what, at).into()
}
