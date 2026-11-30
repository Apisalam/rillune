//! The phone app's side of the player core: the same engine, library and services as
//! the desktop, behind four C functions that speak JSON.
//!
//! `rl_call` takes `{"do": "...", ...}` and answers `{"ok": ...}` or `{"error": "..."}`.
//! Calls that reach the network block, so the app makes them off its own drawing
//! thread. `rl_wait` blocks until something changed and answers with what plays.

mod more;
mod player;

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
        Err(e) => json!({ "error": format!("{e:#}") }),
    }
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

/// Something has moved that nobody waits for: whoever waits is told.
fn woken() {
    with(|p| p.raise());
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

fn out(work: impl FnOnce() -> Value) -> *mut c_char {
    let value = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| json!({ "error": "Something went wrong in the player." }));
    CString::new(value.to_string().replace('\0', "")).map_or(std::ptr::null_mut(), CString::into_raw)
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
