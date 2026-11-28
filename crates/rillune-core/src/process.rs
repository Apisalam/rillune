//! One place for the single platform difference in child-process spawning.
//!
//! Rillune runs helper binaries (FFmpeg, yt-dlp, curl) from the UI. On Windows a
//! console subsystem child would flash a black window for every one of those
//! calls, so the process is created with `CREATE_NO_WINDOW`. On Unix there is no
//! console to hide, and `creation_flags` does not exist at all, so the same call
//! is a no-op. Call sites stay readable and compile on both targets.

/// `CREATE_NO_WINDOW` — MSDN: do not create a new console for the child process.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub trait CommandExt {
    /// Run the child without opening a console window, where that is a thing.
    fn without_console(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl CommandExt for std::process::Command {
    fn without_console(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt as _;
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

#[cfg(not(windows))]
impl CommandExt for std::process::Command {
    fn without_console(&mut self) -> &mut Self {
        self
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn the_helper_chains_and_spawns_on_unix() {
        use std::process::Stdio;
        let mut command = std::process::Command::new("true");
        let mut child = command
            .without_console()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("`true` should start");
        assert!(child.wait().expect("exit status").success());
    }
}
