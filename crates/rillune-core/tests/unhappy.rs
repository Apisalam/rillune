//! The library on a bad day: torn, busy, read-only, from a newer Rillune, opened twice.

use rillune_core::{model::Track, store::Store};
use rusqlite::Connection;
use std::{path::PathBuf, time::Duration};

fn place(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rillune-unhappy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("library.sqlite")
}
fn song(n: usize) -> Track {
    Track { id: format!("s{n}"), title: format!("Song {n}"), artist: "A".into(), source: "Local".into(), location: format!("{n}.flac"), duration: 60., ..Track::default() }
}
fn with(path: &std::path::Path, songs: usize) -> Store {
    let store = Store::open(path).unwrap();
    for n in 0..songs {
        store.upsert(&song(n)).unwrap();
    }
    store
}
fn titles(store: &Store) -> usize {
    store.page("", "All", "Title", 0, 100).map_or(0, |p| p.len())
}

#[test]
fn a_file_that_is_no_library_stays_as_it_is() {
    let path = place("garbage");
    let junk = b"this was a library once ".repeat(500);
    std::fs::write(&path, &junk).unwrap();
    let (store, said) = Store::open_resilient(&path).unwrap();
    assert!(said.is_some(), "the listener is told");
    store.upsert(&song(1)).unwrap();
    drop(store);
    assert_eq!(std::fs::read(&path).unwrap(), junk);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn stopped_in_the_middle_of_a_write_it_opens_with_what_was_done_before() {
    let path = place("killed");
    let store = with(&path, 40);
    let wal = path.with_file_name("library.sqlite-wal");
    let (main, log) = (std::fs::read(&path).unwrap(), std::fs::read(&wal).unwrap());
    assert!(log.len() > 10_000);
    for part in [100, 99, 90, 60, 30] {
        let copy = path.with_file_name(format!("copy{part}.sqlite"));
        std::fs::write(&copy, &main).unwrap();
        std::fs::write(copy.with_file_name(format!("copy{part}.sqlite-wal")), &log[..log.len() * part / 100]).unwrap();
        let (again, said) = Store::open_resilient(&copy).unwrap();
        assert_eq!(said, None, "{part}");
        let all = again.count().unwrap();
        assert!(all <= 40 && (part < 100 || all == 40), "{part}: {all}");
    }
    drop(store);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn without_its_folder_it_still_opens_and_says_so() {
    let path = place("gone").with_file_name("not-there").join("library.sqlite");
    let (store, said) = Store::open_resilient(&path).unwrap();
    store.upsert(&song(1)).unwrap();
    assert_eq!(store.count().unwrap(), 1);
    assert!(said.is_some() || path.exists());
    let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
}

#[test]
fn a_library_that_is_busy_is_not_taken_for_a_broken_one() {
    let path = place("busy");
    drop(with(&path, 3));
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let wait = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        other.execute_batch("COMMIT").unwrap();
    });
    let (store, said) = Store::open_resilient(&path).unwrap();
    wait.join().unwrap();
    assert!(!path.with_file_name("library-fresh.sqlite").exists(), "an empty library beside the full one: {said:?}");
    assert_eq!(store.count().unwrap(), 3);
}

#[test]
fn a_library_that_can_only_be_read_is_read() {
    let path = place("readonly");
    drop(with(&path, 3));
    let mut may = std::fs::metadata(&path).unwrap().permissions();
    may.set_readonly(true);
    std::fs::set_permissions(&path, may.clone()).unwrap();
    let found = Store::open_resilient(&path).map(|(s, _)| s.count().unwrap_or(0));
    #[allow(clippy::permissions_set_readonly_false)]
    may.set_readonly(false);
    std::fs::set_permissions(&path, may).unwrap();
    assert_eq!(found.unwrap(), 3);
}

#[test]
fn a_newer_library_keeps_its_version() {
    let path = place("newer");
    drop(with(&path, 1));
    Connection::open(&path).unwrap().execute_batch("PRAGMA user_version=9").unwrap();
    let _ = Store::open_resilient(&path).unwrap();
    let now: i64 = Connection::open(&path).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(now, 9);
}

#[test]
fn one_unreadable_song_does_not_hide_the_others() {
    let path = place("row");
    let store = with(&path, 5);
    Connection::open(&path).unwrap().execute("UPDATE tracks SET data='{\"id\":' WHERE id='s2'", []).unwrap();
    assert_eq!(titles(&store), 4);
}

#[test]
fn a_length_without_end_does_not_make_a_song_unreadable() {
    let path = place("endless");
    let store = with(&path, 1);
    store.upsert(&Track { duration: f64::INFINITY, ..song(7) }).unwrap();
    assert!(store.get("s7").is_ok_and(|t| t.is_some()));
    assert_eq!(titles(&store), 2);
}

#[test]
fn two_at_once_both_put_their_songs_in_a_playlist() {
    let path = place("two");
    let mut store = with(&path, 40);
    let list = store.save_playlist(None, "Night", &[song(0)]).unwrap();
    std::thread::scope(|s| {
        for half in 0..2 {
            let path = &path;
            s.spawn(move || {
                let mut own = Store::open(path).unwrap();
                for n in (1..40).filter(|n| n % 2 == half) {
                    own.add_to_playlist(list, &song(n)).unwrap();
                }
            });
        }
    });
    assert_eq!(store.count_playlist(list), 40);
}
