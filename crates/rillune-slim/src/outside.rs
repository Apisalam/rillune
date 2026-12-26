//! Everything that opens something outside the window: the system's file dialogs, pages in
//! the browser, folders. `RILLUNE_NO_SYSTEM` keeps all of it closed, for tests.

use std::path::PathBuf;

pub(crate) fn quiet() -> bool {
    static QUIET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *QUIET.get_or_init(|| std::env::var_os("RILLUNE_NO_SYSTEM").is_some())
}

pub(crate) fn open(what: impl AsRef<std::ffi::OsStr>) {
    if quiet() {
        *WOULD.lock().unwrap_or_else(|p| p.into_inner()) = what.as_ref().to_string_lossy().into_owned();
    } else {
        let _ = open::that_detached(what);
    }
}

/// What would have been opened last, while everything is kept closed: for the window's checks.
static WOULD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
pub(crate) fn would_open() -> String {
    WOULD.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// The system's file dialog.
pub(crate) struct Dialog(rfd::FileDialog);
impl Dialog {
    pub(crate) fn new() -> Self {
        Self(rfd::FileDialog::new())
    }
    pub(crate) fn set_title(self, title: impl Into<String>) -> Self {
        Self(self.0.set_title(title))
    }
    pub(crate) fn set_file_name(self, name: impl Into<String>) -> Self {
        Self(self.0.set_file_name(name))
    }
    pub(crate) fn add_filter(self, name: impl Into<String>, endings: &[&str]) -> Self {
        Self(self.0.add_filter(name, endings))
    }
    pub(crate) fn pick_file(self) -> Option<PathBuf> {
        if quiet() { None } else { self.0.pick_file() }
    }
    pub(crate) fn pick_files(self) -> Option<Vec<PathBuf>> {
        if quiet() { None } else { self.0.pick_files() }
    }
    pub(crate) fn pick_folder(self) -> Option<PathBuf> {
        if quiet() { None } else { self.0.pick_folder() }
    }
    pub(crate) fn save_file(self) -> Option<PathBuf> {
        if quiet() { None } else { self.0.save_file() }
    }
}
