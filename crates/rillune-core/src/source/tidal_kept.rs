//! What is left on a device from earlier builds that could keep songs from TIDAL and reported
//! what was played. Rillune does neither: no song of TIDAL's is written to a file
//! (`render::may`), and TIDAL is sent no report of what was played. Here is only what clears up
//! after them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Said when a file marked as kept from TIDAL would be played or made into another file.
pub const REFUSED: &str = "This file is marked as a song kept from TIDAL, and Rillune has no authorization to play those. The file stays where it is.";

/// What earlier builds kept beside the library: plays waiting to be reported, which are a
/// history of what was listened to, and what was known of the listener's plan.
const FILES: [&str; 4] = ["tidal-events.json", "tidal-events.json.part", "tidal-plan.json", "tidal-plan.json.part"];

/// Removes what earlier builds left: those files, unsent, and what a song that was being kept
/// had fetched. Files the listener has in their own folders are not touched.
pub fn clear_leftovers(data: &Path) {
    for name in FILES {
        let _ = std::fs::remove_file(data.join(name));
    }
    let keeping = data.join("audio-cache").join("keeping");
    // A link is not followed: what it points at is not ours to remove.
    if !std::fs::symlink_metadata(&keeping).is_ok_and(|m| m.is_dir()) {
        return;
    }
    for f in std::fs::read_dir(&keeping).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("tidal-") {
            let _ = std::fs::remove_file(f.path());
        }
    }
    // Only when nothing else is in it.
    let _ = std::fs::remove_dir(&keeping);
}

/// The TIDAL id a file is marked with; read once for each file and kept while it is the same
/// file.
fn id_of(file: &Path) -> Option<String> {
    type Seen = HashMap<PathBuf, (Option<std::time::SystemTime>, Option<String>)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let changed = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashMap::new);
    if let Some((when, id)) = seen.get(file)
        && *when == changed
    {
        return id.clone();
    }
    let id = crate::render::tidal_id_of(file);
    if seen.len() > 4096 {
        seen.clear();
    }
    seen.insert(file.to_owned(), (changed, id.clone()));
    id
}

/// A song of the listener's own is about to play, or to be made into another file: not if it
/// is marked as kept from TIDAL. Only a build that offers TIDAL looks.
pub fn before_playing(t: &crate::model::Track) -> anyhow::Result<()> {
    anyhow::ensure!(!super::tidal::OFFERED || !t.is_local() || id_of(Path::new(&t.location)).is_none(), REFUSED);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opening Rillune, and signing out, take away what earlier builds left, and nothing else.
    #[test]
    fn what_earlier_builds_left_goes_and_nothing_else() {
        for signing_out in [false, true] {
            let dir = std::env::temp_dir().join(format!("rillune-leftovers-{signing_out}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let keeping = dir.join("audio-cache").join("keeping");
            std::fs::create_dir_all(&keeping).unwrap();
            let theirs = [dir.join(FILES[0]), dir.join(FILES[1]), dir.join(FILES[2]), dir.join(FILES[3]), keeping.join("tidal-77.flac"), keeping.join("tidal-77.part")];
            let own = [dir.join("library.json"), keeping.join("mine.flac"), dir.join("tidal-mine.flac")];
            for f in theirs.iter().chain(&own) {
                std::fs::write(f, b"x").unwrap();
            }
            if signing_out {
                let _alone = super::super::tidal::alone();
                super::super::tidal::Account::forget(&dir);
            } else {
                crate::storage::tidy(&dir, 128);
            }
            assert!(theirs.iter().all(|f| !f.exists()), "{:?}", theirs.iter().filter(|f| f.exists()).collect::<Vec<_>>());
            assert!(own.iter().all(|f| f.exists()));
            std::fs::remove_file(&own[1]).unwrap();
            clear_leftovers(&dir);
            assert!(!keeping.exists(), "an empty folder goes too");
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
