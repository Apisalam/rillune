//! A service that is busy, says no, breaks off or has new addresses, played by a small server
//! on this computer.
use super::*;
use std::{
    net::{TcpListener, TcpStream},
    sync::atomic::AtomicUsize,
};

/// What was asked for: which one it was, the path, and the range if there was one.
#[derive(Clone, Debug)]
struct Asked {
    n: usize,
    path: String,
    from: Option<u64>,
    to: u64,
    at: Instant,
}
type Seen = Arc<Mutex<Vec<Asked>>>;
fn seen(s: &Seen) -> Vec<Asked> {
    s.lock().unwrap().clone()
}

/// A server that has `how` answer. The address it is at, and everything it was asked.
fn serve(how: impl Fn(&Asked, &mut TcpStream) + Send + Sync + 'static) -> (String, Seen) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let all = Seen::default();
    let (kept, how) = (all.clone(), Arc::new(how));
    std::thread::spawn(move || {
        for mut c in server.incoming().flatten() {
            let (kept, how) = (kept.clone(), how.clone());
            std::thread::spawn(move || {
                let mut b = [0u8; 4096];
                let n = c.read(&mut b).unwrap_or(0);
                let text = String::from_utf8_lossy(&b[..n]).into_owned();
                let range = text.to_lowercase().split("bytes=").nth(1).and_then(|r| r.split_whitespace().next().map(str::to_owned));
                let (from, to) = range.as_deref().and_then(|r| r.split_once('-')).map_or((None, 0), |(a, b)| (a.parse().ok(), b.parse().unwrap_or(0)));
                let asked = {
                    let mut all = kept.lock().unwrap();
                    let a = Asked { n: all.len(), path: text.split(' ').nth(1).unwrap_or_default().to_owned(), from, to, at: Instant::now() };
                    all.push(a.clone());
                    a
                };
                how(&asked, &mut c);
            });
        }
    });
    (base, all)
}
fn say(c: &mut TcpStream, status: &str, more: &str) {
    let _ = c.write_all(format!("HTTP/1.1 {status}\r\n{more}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
}
fn whole(c: &mut TcpStream, body: &[u8]) {
    let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
    let _ = c.write_all(body);
}
/// The range that was asked for, or only the first `cut` bytes of it before the line drops.
fn part(c: &mut TcpStream, song: &[u8], a: &Asked, cut: usize) {
    let from = a.from.unwrap_or(0) as usize;
    let to = (a.to as usize + 1).min(song.len());
    let _ = c.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", to - 1, song.len(), to - from).as_bytes());
    let _ = c.write_all(&song[from..to.min(from.saturating_add(cut))]);
}
/// Holds an answer back until this many were asked for, so that they are all on their way.
fn until(here: &AtomicUsize, n: usize) {
    here.fetch_add(1, Ordering::SeqCst);
    let began = Instant::now();
    while here.load(Ordering::SeqCst) < n && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn song(bytes: usize) -> Arc<Vec<u8>> {
    let mut rng = fastrand::Rng::with_seed(5);
    Arc::new((0..bytes).map(|_| rng.u8(..)).collect())
}
fn place(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rillune-trouble-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}
fn stream(url: String, length: usize) -> Stream {
    Stream { url, mime: "audio/mp4; codecs=\"mp4a.40.2\"".into(), bitrate: 128_000, length: length as u64, ..Stream::default() }
}
fn wait(p: &Arc<Progress>) -> Result<u64> {
    p.wait_for(u64::MAX, Duration::from_secs(20), || false)
}

#[test]
fn a_service_that_says_when_to_come_back_is_not_asked_before() {
    let all = song(1_500_000);
    let body = all.clone();
    let (base, asked) = serve(move |a, c| match a.n {
        1 => say(c, "429 Too Many Requests", "Retry-After: 1\r\n"),
        2 => say(c, "503 Service Unavailable", "Retry-After: 1\r\n"),
        _ => part(c, &body, a, usize::MAX),
    });
    let file = place("later.audio");
    let p = fetch(&stream(format!("{base}/a"), all.len()), &file, None);
    wait(&p).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), *all);
    let asked = seen(&asked);
    assert_eq!(asked.len(), 4, "{asked:?}");
    for (told, next) in [(1, 2), (2, 3)] {
        let waited = asked[next].at - asked[told].at;
        assert!(waited >= Duration::from_secs(1) && waited < Duration::from_millis(1900), "{waited:?}");
    }
}

/// One of four that ask at the same time is told to wait. The others, which only heard that
/// the service has trouble, wait as long; nobody comes back early, and nothing is lost.
#[test]
fn all_the_parts_of_a_download_wait_together() {
    let told = Arc::new(Mutex::new(None::<Instant>));
    let (when, there) = (told.clone(), AtomicUsize::new(0));
    let (base, asked) = serve(move |a, c| {
        let piece: usize = a.path[1..].parse().unwrap();
        if piece >= 4 {
            until(&there, 4);
        }
        let early = {
            let mut t = when.lock().unwrap();
            if piece == 5 && t.is_none() {
                *t = Some(Instant::now());
                drop(t);
                return say(c, "429 Too Many Requests", "Retry-After: 2\r\n");
            }
            piece >= 4 && t.is_none_or(|t| t.elapsed() < Duration::from_secs(2))
        };
        if early {
            // On their way already when the first was told.
            std::thread::sleep(Duration::from_millis(200));
            return say(c, "503 Service Unavailable", "");
        }
        whole(c, &[piece as u8; 1000]);
    });
    let urls: Vec<String> = (0..12).map(|n| format!("{base}/{n}")).collect();
    let file = place("together.audio");
    wait(&fetch_segments(&urls, &file, None)).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), (0..12u8).flat_map(|n| [n; 1000]).collect::<Vec<_>>());
    let told = told.lock().unwrap().unwrap();
    let asked = seen(&asked);
    let during = asked.iter().filter(|a| a.at > told + Duration::from_millis(150) && a.at < told + Duration::from_secs(2)).count();
    assert_eq!(during, 0, "asked while it was to be left alone");
    assert_eq!(asked.len(), 12 + 4, "each of the four is asked for once more, and no other");
}

#[test]
fn a_wait_nobody_would_sit_through_ends_at_once() {
    let (base, asked) = serve(|_, c| say(c, "429 Too Many Requests", "Retry-After: 3600\r\n"));
    let began = Instant::now();
    let e = wait(&fetch(&stream(format!("{base}/a"), 5000), &place("hour.audio"), None)).unwrap_err().to_string();
    assert!(e.contains("slow down"), "{e}");
    assert!(began.elapsed() < Duration::from_secs(3) && seen(&asked).len() == 1);
}

#[test]
fn a_no_is_a_no_and_asked_for_once() {
    for status in ["404 Not Found", "400 Bad Request", "451 Unavailable For Legal Reasons"] {
        let (base, asked) = serve(move |_, c| say(c, status, ""));
        let file = place("no.audio");
        let began = Instant::now();
        assert!(wait(&fetch(&stream(format!("{base}/a"), 5000), &file, None)).is_err());
        assert_eq!(seen(&asked).len(), 1, "{status}");
        assert!(began.elapsed() < Duration::from_secs(3));
        assert!(!file.exists() && !file.with_extension("part").exists(), "nothing is left behind");
    }
    // One piece is refused while the three beside it would try for a while yet.
    let there = AtomicUsize::new(0);
    let (base, asked) = serve(move |a, c| {
        until(&there, 4);
        if a.path == "/2" {
            std::thread::sleep(Duration::from_millis(100));
            say(c, "404 Not Found", "")
        } else {
            say(c, "503 Service Unavailable", "Retry-After: 9\r\n")
        }
    });
    let urls: Vec<String> = (0..8).map(|n| format!("{base}/{n}")).collect();
    let began = Instant::now();
    let e = wait(&fetch_segments(&urls, &place("no-piece.audio"), None)).unwrap_err().to_string();
    assert!(e.contains("no longer has"), "{e}");
    assert!(began.elapsed() < Duration::from_secs(4), "the others stop as well: {:?}", began.elapsed());
    assert_eq!(seen(&asked).len(), 4);
}

#[test]
fn a_passing_fault_passes_and_the_song_goes_on_from_where_it_was() {
    let all = song(1_800_000);
    let body = all.clone();
    let (base, asked) = serve(move |a, c| match a.n {
        0 | 1 => say(c, "502 Bad Gateway", ""),
        // The line drops in the middle of a range, once.
        3 => part(c, &body, a, 300_000),
        _ => part(c, &body, a, usize::MAX),
    });
    let file = place("passing.audio");
    wait(&fetch(&stream(format!("{base}/a"), 0), &file, None)).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), *all);
    let asked = seen(&asked);
    let (first, second) = (asked[1].at - asked[0].at, asked[2].at - asked[1].at);
    assert!(first >= Duration::from_millis(225) && second >= Duration::from_millis(450), "{first:?}, then {second:?}");
    let from = asked[4].from.unwrap();
    assert!(from > FIRST_RANGE && from <= FIRST_RANGE + 300_000, "from {from}");

    // One that never gets better is given up, and one that sends nothing as well.
    for empty in [false, true] {
        let (base, asked) = serve(move |a, c| if empty { part(c, &[0; 5000], a, 0) } else { say(c, "500 Internal Server Error", "") });
        assert!(wait(&fetch(&stream(format!("{base}/a"), 5000), &place("never.audio"), None)).is_err());
        assert_eq!(seen(&asked).len(), 5);
    }
}

/// A server that knows no ranges sends all of it again when the line dropped: what is here
/// already is not written twice.
#[test]
fn a_server_without_ranges_is_followed_as_well() {
    let all = song(700_000);
    let body = all.clone();
    let (base, _) = serve(move |a, c| {
        let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
        let _ = c.write_all(&body[..if a.n == 0 { 250_000 } else { body.len() }]);
    });
    let file = place("plain.audio");
    wait(&fetch(&stream(format!("{base}/a"), 0), &file, None)).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), *all);
}

#[test]
fn a_part_that_is_not_the_one_asked_for_is_not_joined() {
    let body = song(1_500_000);
    let (base, _) = serve(move |a, c| {
        let wrong = Asked { from: a.from.map(|f| f.saturating_sub(1000)), ..a.clone() };
        part(c, &body, &wrong, usize::MAX)
    });
    let e = wait(&fetch(&stream(format!("{base}/a"), 0), &place("other.audio"), None)).unwrap_err().to_string();
    assert!(e.contains("another part"), "{e}");
}

/// Everything about a new address: how often it was asked for, and what it is.
fn renewal(new: Stream) -> (Arc<AtomicUsize>, Renew<Stream>) {
    let times = Arc::new(AtomicUsize::new(0));
    let count = times.clone();
    (times, Box::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        // The service takes a moment. The song goes on meanwhile.
        std::thread::sleep(Duration::from_millis(400));
        Ok(new)
    }))
}

#[test]
fn an_address_that_runs_out_partway_is_renewed_and_the_song_goes_on() {
    let all = song(6_000_000);
    let body = all.clone();
    let (base, asked) = serve(move |a, c| if a.path == "/old" && a.from.unwrap_or(0) > 0 { say(c, "403 Forbidden", "") } else { part(c, &body, a, usize::MAX) });
    let (times, renew) = renewal(stream(format!("{base}/new"), all.len()));
    let file = place("renewed.audio");
    let p = fetch(&stream(format!("{base}/old"), all.len()), &file, Some(renew));
    p.wait_for(START_BYTES, Duration::from_secs(5), || false).unwrap();
    // The player reads all the while, and hears neither an error nor a gap in what is there.
    let mut reader = Growing::open(p.clone()).unwrap();
    let mut first = vec![0; FIRST_RANGE as usize];
    let began = Instant::now();
    reader.read_exact(&mut first).unwrap();
    assert!(began.elapsed() < Duration::from_millis(350), "what is here plays while the new address is asked for");
    let mut heard = first;
    reader.read_to_end(&mut heard).unwrap();
    assert!(heard == *all, "every byte in its place");
    wait(&p).unwrap();
    assert!(std::fs::read(&file).unwrap() == *all);
    assert_eq!(times.load(Ordering::SeqCst), 1);
    let new = seen(&asked).into_iter().find(|a| a.path == "/new").unwrap();
    assert_eq!(new.from, Some(FIRST_RANGE), "from the place it had reached");
}

#[test]
fn a_new_address_is_asked_for_once_and_has_to_be_the_same_song() {
    let all = song(3_000_000);
    let body = all.clone();
    // The new one is refused as well, partway or at once.
    for good in [0u64, 1_000_000] {
        let body = body.clone();
        let (base, asked) = serve(move |a, c| {
            let from = a.from.unwrap_or(0);
            if from > 0 && (a.path == "/old" || from > good) { say(c, "403 Forbidden", "") } else { part(c, &body, a, usize::MAX) }
        });
        let (times, renew) = renewal(stream(format!("{base}/new"), all.len()));
        let p = fetch(&stream(format!("{base}/old"), all.len()), &place("twice.audio"), Some(renew));
        assert_eq!(wait(&p).unwrap_err().to_string(), EXPIRED);
        assert_eq!(times.load(Ordering::SeqCst), 1);
        assert!(seen(&asked).len() <= 4, "{}", seen(&asked).len());
    }
    // Another length, another sound, or the very same address: nothing is joined to what is here.
    let (base, asked) = serve(move |a, c| if a.from.unwrap_or(0) > 0 { say(c, "410 Gone", "") } else { part(c, &body, a, usize::MAX) });
    let old = stream(format!("{base}/old"), all.len());
    for new in [
        Stream { url: format!("{base}/new"), length: 2_999_999, ..old.clone() },
        Stream { url: format!("{base}/new"), mime: "audio/webm; codecs=\"opus\"".into(), ..old.clone() },
        Stream { url: format!("{base}/new"), bitrate: 48_000, ..old.clone() },
        old.clone(),
    ] {
        let (times, renew) = renewal(new);
        let p = fetch(&old, &place("another.audio"), Some(renew));
        assert_eq!(wait(&p).unwrap_err().to_string(), EXPIRED);
        assert_eq!(times.load(Ordering::SeqCst), 1);
    }
    assert!(seen(&asked).iter().all(|a| a.path == "/old"));
}

#[test]
fn pieces_go_on_at_new_addresses_too() {
    let here = AtomicUsize::new(0);
    let (base, asked) = serve(move |a, c| {
        let (of, n) = a.path[1..].split_once('/').unwrap();
        let n: u8 = n.parse().unwrap();
        // The four that go together are all on their way before one of them is refused.
        if of == "old" && (4..8).contains(&n) {
            until(&here, 4);
        }
        if of == "old" && n >= 6 { say(c, "403 Forbidden", "") } else { whole(c, &[n; 500]) }
    });
    let list = |of: &str| (0..11).map(|n| format!("{base}/{of}/{n}")).collect::<Vec<_>>();
    let new = list("new");
    let file = place("pieces.audio");
    wait(&fetch_segments(&list("old"), &file, Some(Box::new(move |_| Ok(new))))).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), (0..11u8).flat_map(|n| [n; 500]).collect::<Vec<_>>());
    let asked = seen(&asked);
    assert!(asked.iter().filter(|a| a.path.starts_with("/new")).all(|a| a.path[5..].parse::<u8>().unwrap() >= 6), "what is here is not fetched again");
    // Not as many pieces: another cut of it.
    let short = list("new")[..9].to_vec();
    let p = fetch_segments(&list("old"), &place("cut.audio"), Some(Box::new(move |_| Ok(short))));
    assert_eq!(wait(&p).unwrap_err().to_string(), EXPIRED);
}

#[test]
fn nobody_waits_for_a_song_that_was_let_go_of() {
    let (base, _) = serve(|_, c| say(c, "503 Service Unavailable", "Retry-After: 25\r\n"));
    let p = fetch(&stream(format!("{base}/a"), 5000), &place("let-go.audio"), None);
    let q = fetch_segments(&[format!("{base}/0"), format!("{base}/1")], &place("let-go-pieces.audio"), None);
    let held = fetch_segments_in_memory(&[format!("{base}/0"), format!("{base}/1")], None);
    std::thread::sleep(Duration::from_millis(500));
    let began = Instant::now();
    p.abandon();
    q.abandon();
    // One in memory only is simply dropped.
    let gone = Arc::downgrade(&held);
    drop(held);
    assert!(wait(&p).is_err() && wait(&q).is_err());
    assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
    while gone.upgrade().is_some() {
        assert!(began.elapsed() < Duration::from_secs(3), "still held");
        std::thread::sleep(Duration::from_millis(50));
    }
}
