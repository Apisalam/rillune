//! What Rillune keeps on the disk and can do without: streamed songs, covers, lyrics and
//! update files. Never the listener's own: their music, playlists, likes, history, lyrics
//! they imported, the pictures they chose, and the covers read out of their files, which
//! nothing would bring back.

use crate::model::digest;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Songs,
    Covers,
    Lyrics,
    Updates,
}
impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Songs, Kind::Covers, Kind::Lyrics, Kind::Updates];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Songs => "Streamed songs",
            Kind::Covers => "Covers",
            Kind::Lyrics => "Lyrics",
            Kind::Updates => "Update files",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// "1.2 GB", "510 MB", "64 KB", "Empty".
pub fn size(bytes: u64) -> String {
    match bytes {
        0 => "Empty".into(),
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1 << 30)),
        b if b >= 1 << 20 => format!("{} MB", b >> 20),
        b => format!("{} KB", (b >> 10).max(1)),
    }
}

/// The name Rillune itself gives a cached file: a digest, and for a cover its small copy.
fn ours(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let stem = stem.strip_suffix("-small").unwrap_or(stem);
    stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The files of one kind that may go.
fn files(data: &Path, kind: Kind) -> Vec<(PathBuf, u64)> {
    let list = |dir: PathBuf| {
        std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
            // A link is not followed: what it points at is not ours to remove.
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            meta.is_file().then(|| (e.path(), meta))
        })
    };
    match kind {
        Kind::Songs => list(data.join("audio-cache"))
            .filter(|(p, _)| ours(p) || p.file_stem().is_some_and(|s| ours(Path::new(s))))
            // A song that is arriving is left to arrive.
            .filter(|(p, m)| {
                p.extension().is_some_and(|x| x == "audio")
                    || m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(3600))
            })
            .map(|(p, m)| (p, m.len()))
            .collect(),
        Kind::Covers => {
            let own = own_covers(data);
            list(data.join("covers"))
                .filter(|(p, _)| ours(p) && !own.contains(p))
                .chain(list(data.join("covers-square")).filter(|(p, _)| ours(p)))
                .map(|(p, m)| (p, m.len()))
                .collect()
        }
        Kind::Lyrics => list(data.join("lyrics"))
            .filter(|(p, _)| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                name.ends_with(".json") && !name.ends_with(".custom.json") && name.get(..64).is_some_and(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            })
            .map(|(p, m)| (p, m.len()))
            .collect(),
        Kind::Updates => list(data.join("update")).map(|(p, m)| (p, m.len())).collect(),
    }
}

/// The covers that came out of the listener's own files, and their small copies.
fn own_covers(data: &Path) -> HashSet<PathBuf> {
    let mut out = HashSet::new();
    let Ok(connection) = rusqlite::Connection::open_with_flags(
        data.join("library.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return out;
    };
    let _ = connection.busy_timeout(Duration::from_secs(2));
    let Ok(mut st) = connection.prepare("SELECT id FROM tracks WHERE local=1") else { return out };
    let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) else { return out };
    for id in rows.flatten() {
        let cover = data.join("covers").join(format!("{id}.jpg"));
        out.insert(crate::library::small_cover(&cover));
        out.insert(cover);
    }
    out
}

/// How much each kind takes.
pub fn used(data: &Path) -> Vec<(Kind, u64)> {
    Kind::ALL.into_iter().map(|k| (k, files(data, k).iter().map(|(_, n)| n).sum())).collect()
}

/// Remove one kind, or all of them. The songs named stay: one of them is playing. How
/// much was freed.
pub fn clear(data: &Path, kind: Option<Kind>, keep: &[String]) -> u64 {
    let keep: HashSet<PathBuf> = keep.iter().map(|id| data.join("audio-cache").join(format!("{}.audio", digest(id.as_bytes())))).collect();
    let mut freed = 0;
    for k in Kind::ALL.into_iter().filter(|k| kind.is_none_or(|only| only == *k)) {
        for (path, bytes) in files(data, k) {
            if !keep.contains(&path) && std::fs::remove_file(&path).is_ok() {
                freed += bytes;
            }
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;

    #[test]
    fn only_what_can_be_had_again_is_cleared() {
        let data = std::env::temp_dir().join(format!("rillune-storage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let put = |p: &str| {
            let p = data.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, vec![7; 2048]).unwrap();
            p
        };
        let (a, b, own) = (digest(b"a"), digest(b"b"), digest(b"own"));
        let store = crate::store::Store::open(&{
            std::fs::create_dir_all(&data).unwrap();
            data.join("library.sqlite")
        })
        .unwrap();
        store.upsert(&Track { id: own.clone(), title: "Mine".into(), source: "Local".into(), ..Track::default() }).unwrap();
        let go: Vec<PathBuf> = [
            format!("audio-cache/{a}.audio"),
            format!("covers/{a}.jpg"),
            format!("covers/{a}-small.jpg"),
            format!("covers-square/{a}.jpg"),
            format!("lyrics/{a}.auto.2.json"),
            "update/Rillune-Setup-9.9.9.exe".into(),
        ]
        .iter()
        .map(|p| put(p))
        .collect();
        let stay: Vec<PathBuf> = [
            format!("audio-cache/{b}.audio"),
            format!("audio-cache/{a}.part"),
            format!("covers/{own}.jpg"),
            format!("covers/{own}-small.jpg"),
            "covers/playlist-3.jpg".into(),
            format!("lyrics/{a}.custom.json"),
            "lyrics/notes.json".into(),
            "audio-cache/My song.flac".into(),
            "bin/yt-dlp.exe".into(),
            "classic-skin.wsz".into(),
        ]
        .iter()
        .map(|p| put(p))
        .collect();
        let sum = |k: Kind| used(&data).into_iter().find(|(x, _)| *x == k).unwrap().1;
        assert_eq!((sum(Kind::Songs), sum(Kind::Covers), sum(Kind::Lyrics), sum(Kind::Updates)), (4096, 6144, 2048, 2048));
        assert_eq!(clear(&data, Some(Kind::Lyrics), &[]), 2048);
        assert!(go[1].is_file(), "one kind at a time");
        assert_eq!(clear(&data, None, &["b".into()]), 2048 + 6144 + 2048);
        for p in &go {
            assert!(!p.exists(), "{p:?} should be gone");
        }
        for p in &stay {
            assert!(p.is_file(), "{p:?} should have stayed");
        }
        assert!(store.get(&own).unwrap().is_some());
        drop(store);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn sizes_read_as_a_person_says_them() {
        assert_eq!([0, 500, 1 << 20, 510 << 20, 3 << 29].map(size), ["Empty", "1 KB", "1 MB", "510 MB", "1.5 GB"]);
        assert_eq!(Kind::from_name("Covers"), Some(Kind::Covers));
    }
}
