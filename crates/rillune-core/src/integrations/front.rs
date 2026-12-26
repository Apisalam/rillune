//! What a start of Rillune asks for: songs a file manager gives it, or only the window that is
//! there already. On Linux a second start hands this to the first through a socket in the data
//! folder, which only its owner can reach, so it needs no D-Bus and a test's folder has its own.

use super::{Action, send};
use std::{path::PathBuf, sync::Mutex};

static ASKED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The files among a program's arguments: a path, or a `file://` link. What is relative is
/// meant from where the program was started.
pub fn files(arguments: impl IntoIterator<Item = std::ffi::OsString>) -> Vec<PathBuf> {
    arguments
        .into_iter()
        .filter(|a| !a.to_string_lossy().starts_with('-'))
        .map(|a| match a.to_str().filter(|t| t.starts_with("file://")).and_then(|t| url::Url::parse(t).ok()?.to_file_path().ok()) {
            Some(path) => path,
            None => std::path::absolute(&a).unwrap_or_else(|_| a.into()),
        })
        .collect()
}

/// The window comes to the front, and plays these if there are any.
pub fn ask(files: Vec<PathBuf>) {
    ASKED.lock().unwrap_or_else(|p| p.into_inner()).extend(files);
    send(Action::Show);
}
/// What was asked for and not opened yet.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut ASKED.lock().unwrap_or_else(|p| p.into_inner()))
}

#[cfg(target_os = "linux")]
mod door {
    use super::*;
    use std::{
        ffi::OsStr,
        io::{Read, Write},
        os::{
            fd::AsRawFd,
            unix::{
                ffi::OsStrExt,
                net::{UnixListener, UnixStream},
            },
        },
        path::Path,
        time::Duration,
    };

    /// A socket's path may have about a hundred letters. A longer one is reached by way of the
    /// opened folder, which has to stay open until the path was used.
    fn door(data: &Path) -> std::io::Result<(std::fs::File, PathBuf)> {
        let folder = std::fs::File::open(data)?;
        let path = data.join("rillune.sock");
        let path = if path.as_os_str().len() < 100 { path } else { PathBuf::from(format!("/proc/self/fd/{}/rillune.sock", folder.as_raw_fd())) };
        Ok((folder, path))
    }

    /// The first start listens. It has the lock, so a socket that is there was left behind.
    pub fn listen(data: &Path) -> std::io::Result<()> {
        let (_folder, path) = door(data)?;
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        std::thread::Builder::new().name("front".into()).spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut said = Vec::new();
                if (&mut stream).take(4 << 20).read_to_end(&mut said).is_ok() {
                    ask(said.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| PathBuf::from(OsStr::from_bytes(p))).collect());
                }
            }
        })?;
        Ok(())
    }

    /// A later start says what it was asked for, and goes.
    pub fn knock(data: &Path, files: &[PathBuf]) -> std::io::Result<()> {
        let (_folder, path) = door(data)?;
        let mut stream = UnixStream::connect(path)?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(&files.iter().map(|f| f.as_os_str().as_bytes()).collect::<Vec<_>>().join(&0))
    }
}
#[cfg(target_os = "linux")]
pub use door::{knock, listen};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_from_what_else_a_program_is_started_with() {
        assert!(files(["--slim".into(), "--resume".into()]).is_empty());
        let one = files(["a b.mp3".into()]);
        assert!(one[0].is_absolute() && one[0].ends_with("a b.mp3"), "{one:?}");
        #[cfg(unix)]
        assert_eq!(files(["file:///m/Zw%C3%B6lf%20B%25.ogg".into(), "/m/x.ogg".into()]), [PathBuf::from("/m/Zwölf B%.ogg"), "/m/x.ogg".into()]);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_second_start_hands_its_songs_to_the_first() {
        // Longer than a socket's path may be.
        let dir = std::env::temp_dir().join(format!("rillune-front-{}-{}", std::process::id(), "x".repeat(110)));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(knock(&dir, &[]).is_err(), "nobody is there");
        std::fs::write(dir.join("rillune.sock"), "left behind").unwrap();
        listen(&dir).unwrap();
        knock(&dir, &["/m/One, two.mp3".into(), "/m/Drei.flac".into()]).unwrap();
        let mut got = Vec::new();
        for _ in 0..200 {
            got = take();
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(got, [PathBuf::from("/m/One, two.mp3"), "/m/Drei.flac".into()]);
        assert_eq!(crate::integrations::actions().try_recv(), Ok(Action::Show));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
