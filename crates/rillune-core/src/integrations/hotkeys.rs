//! Riff's global shortcuts: Ctrl+Shift with Space, the arrows left and right, and
//! the arrows up and down play or pause, step through the queue and move the volume
//! from anywhere on the desktop, with Rillune in the background.
//!
//! They are registered with the window system, so they cost nothing until pressed.
//! Wayland has no way for an application to take a key for the whole desktop (a
//! compositor may offer its own shortcut settings instead), so under Wayland the
//! setting is shown switched off with that explanation, and nothing is registered.

use super::{Action, send};
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::sync::OnceLock;

/// How far one press of Ctrl+Shift+Up or Down moves the volume.
pub const VOLUME_STEP: f32 = 0.05;

/// What each key does, and how the settings page names it.
pub const KEYS: [(Code, &str, Action); 5] = [
    (Code::Space, "Ctrl+Shift+Space", Action::PlayPause),
    (Code::ArrowLeft, "Ctrl+Shift+←", Action::Previous),
    (Code::ArrowRight, "Ctrl+Shift+→", Action::Next),
    (Code::ArrowUp, "Ctrl+Shift+↑", Action::Volume(VOLUME_STEP)),
    (Code::ArrowDown, "Ctrl+Shift+↓", Action::Volume(-VOLUME_STEP)),
];

/// The words the settings page shows under the switch when it cannot be used.
pub const WAYLAND_NOTE: &str = "Wayland does not let an app take keys for the whole desktop. \
     Bind these in your desktop's own shortcut settings instead.";

/// Whether this session is a Wayland one, where global hotkeys cannot exist.
pub fn wayland() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    set("WAYLAND_DISPLAY")
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind.eq_ignore_ascii_case("wayland"))
}

fn hotkeys() -> Vec<HotKey> {
    KEYS.iter()
        .map(|(code, _, _)| HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), *code))
        .collect()
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    keys: Vec<HotKey>,
    /// Keys another program already holds, by name. The rest still work.
    pub taken: Vec<&'static str>,
}

impl Hotkeys {
    /// Register the five keys. Fails on Wayland, and when the window system refuses
    /// every one of them; keys another program holds are named in `taken`.
    pub fn start() -> anyhow::Result<Self> {
        anyhow::ensure!(!wayland(), "{WAYLAND_NOTE}");
        static HANDLER: OnceLock<()> = OnceLock::new();
        HANDLER.get_or_init(|| {
            let table: Vec<(u32, Action)> = hotkeys()
                .iter()
                .zip(KEYS)
                .map(|(key, (_, _, action))| (key.id(), action))
                .collect();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state != HotKeyState::Pressed {
                    return;
                }
                if let Some((_, action)) = table.iter().find(|(id, _)| *id == event.id) {
                    send(*action);
                }
            }));
        });
        let manager = GlobalHotKeyManager::new().map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut keys = Vec::new();
        let mut taken = Vec::new();
        for (key, (_, name, _)) in hotkeys().into_iter().zip(KEYS) {
            match manager.register(key) {
                Ok(()) => keys.push(key),
                Err(_) => taken.push(name),
            }
        }
        anyhow::ensure!(
            !keys.is_empty(),
            "Another program already uses {}.",
            taken.join(", ")
        );
        Ok(Self {
            manager,
            keys,
            taken,
        })
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        let _ = self.manager.unregister_all(&self.keys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_keys_each_with_its_own_job() {
        let keys = hotkeys();
        assert_eq!(keys.len(), 5);
        let mut ids: Vec<u32> = keys.iter().map(|k| k.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 5, "two keys would collide");
        assert!(KEYS.iter().all(|(_, name, _)| name.starts_with("Ctrl+Shift+")));
    }

    #[test]
    fn windows_is_never_taken_for_wayland() {
        if cfg!(windows) {
            assert!(!wayland());
        }
    }
}
