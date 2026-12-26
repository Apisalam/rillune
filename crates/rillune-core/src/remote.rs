//! Rillune to Rillune: a phone steers a computer on the same home network.
//!
//! The computer (`Host`) says now and then on the network that it is there, and listens on a
//! port of its own. A phone (`Link`) that has not been paired asks; the computer then shows a
//! six-digit code, the listener types it on the phone, and the phone is given a token it keeps.
//! After that the phone connects with its token alone. Messages are lines of JSON both ways:
//! the phone sends what is pressed, the computer sends what it plays, at once when it changes
//! and every second. Nothing goes beyond the network the two are on, and nothing is asked of
//! anybody else.
use crate::model::Track;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

/// Where a computer says that it is there.
pub const BEACON_PORT: u16 = 47_811;
const BEACON: &str = "RILLUNE1 ";
/// How long a code may be typed, and how many wrong ones a phone may try.
const CODE_FOR: Duration = Duration::from_secs(120);
const TRIES: u32 = 5;
/// How long nobody new may ask after a code was wrong too often: guessing on takes years.
const AFTER: Duration = Duration::from_secs(30);
/// How many are connected at once.
const PHONES: usize = 8;
/// The longest line of somebody who is not known yet, and of a phone that sends songs.
const SHORT: usize = 4 << 10;
const LONG: usize = 4 << 20;

/// What the computer plays, as a phone shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// An address the phone can fetch the cover from, if there is one.
    pub thumbnail: String,
    pub quality: String,
    pub position: f32,
    pub duration: f32,
    pub playing: bool,
    pub loading: bool,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: u8,
    /// What comes next, a few of them.
    pub next: Vec<Track>,
    /// Its name, as the computer is called.
    pub host: String,
}

/// What a phone may ask of the computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Ask {
    Toggle,
    Next,
    Previous,
    Seek { to: f32 },
    Volume { to: f32 },
    Shuffle,
    Repeat,
    /// Play these, from this one.
    Play { tracks: Vec<Track>, index: usize },
    /// Put these after the song that plays.
    Queue { tracks: Vec<Track> },
}

/// What the computer is told by its host.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A phone wants to steer this computer: show this code.
    Code { phone: String, code: String },
    /// It typed it: from now on it knows this computer.
    Paired { phone: String },
    /// The code is no longer needed (typed, wrong too often, or too late).
    CodeGone,
    Asked(Ask),
}

/// The phones that know this computer, kept beside the library.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Paired {
    phones: Vec<Phone>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Phone {
    name: String,
    token: String,
}
fn paired_file(data: &Path) -> PathBuf {
    data.join("remote.json")
}
impl Paired {
    fn load(data: &Path) -> Self {
        let Ok(b) = std::fs::read(paired_file(data)) else { return Self::default() };
        serde_json::from_slice(&b).unwrap_or_else(|_| {
            crate::outside::set_aside(&paired_file(data));
            Self::default()
        })
    }
    fn save(&self, data: &Path) {
        if let Ok(b) = serde_json::to_vec(self) {
            let _ = crate::outside::write(&paired_file(data), &b, true);
        }
    }
}

/// Drawn by the system, or not at all: a token or a code that could be guessed is none.
fn drawn<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|_| anyhow::anyhow!("This system gives no random numbers, so no phone can be paired."))?;
    Ok(b)
}
fn new_token() -> Result<String> {
    Ok(drawn::<32>()?.iter().map(|x| format!("{x:02x}")).collect())
}
fn new_code() -> Result<String> {
    Ok(format!("{:06}", u32::from_le_bytes(drawn()?) % 1_000_000))
}
/// Two strings compared in the same time whatever they hold.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Whether somebody is on a network of one's own, as far as an address says: at home, or in a
/// private network laid over the internet.
fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local() || a.octets()[0] == 100 && a.octets()[1] & 0xC0 == 64,
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or_else(|| a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(), |a| near(a.into())),
    }
}

/// The next whole line, once it is there. What has come of it so far stays in `kept` when the
/// time to read is over: half a letter may be the last of it.
fn next_line(from: &mut impl BufRead, kept: &mut Vec<u8>, most: usize) -> std::io::Result<Option<serde_json::Value>> {
    use std::io::{Error, ErrorKind::*};
    loop {
        let some = match from.fill_buf() {
            Ok([]) => return Err(Error::from(UnexpectedEof)),
            Ok(some) => some,
            Err(e) if matches!(e.kind(), WouldBlock | TimedOut) => return Ok(None),
            Err(e) if e.kind() == Interrupted => continue,
            Err(e) => return Err(e),
        };
        let end = some.iter().position(|b| *b == b'\n');
        kept.extend_from_slice(&some[..end.unwrap_or(some.len())]);
        let used = end.map_or(some.len(), |e| e + 1);
        from.consume(used);
        if kept.len() > most {
            return Err(Error::from(InvalidData));
        }
        if end.is_some() {
            let said = serde_json::from_slice(kept).ok();
            kept.clear();
            if said.is_some() {
                return Ok(said);
            }
        }
    }
}

/// Who may come in: a few at a time, and one stranger after the other.
#[derive(Default)]
struct Door {
    inside: AtomicUsize,
    asking: Mutex<Asking>,
}
#[derive(Default)]
struct Asking {
    now: bool,
    not_before: Option<Instant>,
}
/// A stranger who is shown a code. When it is over, however it ends, the code goes from the
/// screen and the next one may ask.
struct Stranger<'a>(&'a Door, &'a Sender<Event>);
impl Door {
    fn knock<'a>(&'a self, events: &'a Sender<Event>) -> Option<Stranger<'a>> {
        let mut a = self.asking.lock().unwrap_or_else(|p| p.into_inner());
        if a.now || a.not_before.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        a.now = true;
        Some(Stranger(self, events))
    }
}
impl Stranger<'_> {
    fn guessed(&self) {
        self.0.asking.lock().unwrap_or_else(|p| p.into_inner()).not_before = Some(Instant::now() + AFTER);
    }
}
impl Drop for Stranger<'_> {
    fn drop(&mut self) {
        self.0.asking.lock().unwrap_or_else(|p| p.into_inner()).now = false;
        let _ = self.1.send(Event::CodeGone);
    }
}

/// The computer's side.
pub struct Host {
    now: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
    pub port: u16,
}

impl Host {
    /// Listen for phones, and say on the network now and then that this computer is here.
    /// `name` is what the phone shows: the computer's name, or "This computer".
    pub fn start(name: &str, data: &Path, events: Sender<Event>) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).context("Rillune could not open a way for phones to reach this computer.")?;
        let port = listener.local_addr()?.port();
        let now = Arc::new(Mutex::new(Now { host: name.to_owned(), ..Now::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let paired = Arc::new(Mutex::new(Paired::load(data)));
        let data = data.to_path_buf();
        {
            let (now, stop, name) = (now.clone(), stop.clone(), name.to_owned());
            let door = Arc::new(Door::default());
            std::thread::Builder::new().name("rillune-remote".into()).spawn(move || {
                let _ = listener.set_nonblocking(true);
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, from)) => {
                            if !near(from.ip()) || door.inside.load(Ordering::Acquire) >= PHONES {
                                continue;
                            }
                            door.inside.fetch_add(1, Ordering::AcqRel);
                            let (now, stop, paired, data, events, name, inside) = (now.clone(), stop.clone(), paired.clone(), data.clone(), events.clone(), name.clone(), door.clone());
                            let come = std::thread::Builder::new().name("rillune-remote-phone".into()).spawn(move || {
                                let _ = crate::outside::guarded("", || serve(stream, &now, &stop, &paired, &data, &events, &name, &inside));
                                inside.inside.fetch_sub(1, Ordering::AcqRel);
                            });
                            if come.is_err() {
                                door.inside.fetch_sub(1, Ordering::AcqRel);
                            }
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(150)),
                    }
                }
            })?;
        }
        {
            let (stop, name) = (stop.clone(), name.to_owned());
            std::thread::Builder::new().name("rillune-remote-beacon".into()).spawn(move || {
                let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return };
                let _ = socket.set_broadcast(true);
                let line = format!("{BEACON}{}", serde_json::json!({"name": name, "port": port, "version": crate::update::current()}));
                while !stop.load(Ordering::Relaxed) {
                    let _ = socket.send_to(line.as_bytes(), (Ipv4Addr::BROADCAST, BEACON_PORT));
                    for _ in 0..20 {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })?;
        }
        Ok(Self { now, stop, port })
    }
    /// What plays now, for the phones.
    pub fn publish(&self, now: Now) {
        if let Ok(mut n) = self.now.lock() {
            let host = std::mem::take(&mut n.host);
            *n = Now { host, ..now };
        }
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn say(stream: &mut TcpStream, what: serde_json::Value) -> std::io::Result<()> {
    let mut line = what.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes())
}

/// A connection that waits for what is said, a moment at a time, and does not wait for ever for
/// somebody who no longer listens. One that was let in by a door that does not wait would not
/// either, and ask without a pause.
fn patient(stream: &TcpStream, wait: Duration) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(wait))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))
}

/// One phone, from its hello to its leaving.
#[allow(clippy::too_many_arguments)]
fn serve(stream: TcpStream, now: &Mutex<Now>, stop: &AtomicBool, paired: &Mutex<Paired>, data: &Path, events: &Sender<Event>, host: &str, door: &Door) -> Result<()> {
    patient(&stream, Duration::from_millis(250))?;
    let mut out = stream.try_clone()?;
    let mut lines = BufReader::new(stream);
    let mut line = Vec::new();
    let read = |lines: &mut BufReader<TcpStream>, line: &mut Vec<u8>, until: Instant, most: usize| -> Result<Option<serde_json::Value>> {
        loop {
            if Instant::now() > until || stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            if let Some(said) = next_line(lines, line, most)? {
                return Ok(Some(said));
            }
        }
    };
    // Hello: a name, and a token if it has one.
    let hello = read(&mut lines, &mut line, Instant::now() + Duration::from_secs(10), SHORT)?.context("no hello")?;
    let phone: String = crate::outside::line(hello["hello"]["name"].as_str().unwrap_or("A phone"), 60);
    let token = hello["hello"]["token"].as_str().unwrap_or_default().to_owned();
    let known = !token.is_empty() && paired.lock().is_ok_and(|p| p.phones.iter().any(|x| same(&x.token, &token)));
    if !known {
        let Some(stranger) = door.knock(events) else {
            say(&mut out, serde_json::json!({"refused": "Somebody else is being connected. Try again in a minute."}))?;
            return Ok(());
        };
        let code = new_code()?;
        let _ = events.send(Event::Code { phone: phone.clone(), code: code.clone() });
        say(&mut out, serde_json::json!({"code": true, "host": host}))?;
        let until = Instant::now() + CODE_FOR;
        let mut tries = 0;
        let token = loop {
            let Some(v) = read(&mut lines, &mut line, until, SHORT)? else {
                say(&mut out, serde_json::json!({"refused": "The code was not typed in time."}))?;
                return Ok(());
            };
            let typed: String = v["code"].as_str().unwrap_or_default().chars().filter(char::is_ascii_digit).collect();
            if same(&typed, &code) {
                break new_token()?;
            }
            tries += 1;
            if tries >= TRIES {
                stranger.guessed();
                say(&mut out, serde_json::json!({"refused": "That code was wrong too often. Ask again."}))?;
                return Ok(());
            }
            say(&mut out, serde_json::json!({"wrong": TRIES - tries}))?;
        };
        if let Ok(mut p) = paired.lock() {
            p.phones.retain(|x| x.name != phone);
            p.phones.push(Phone { name: phone.clone(), token: token.clone() });
            let many = p.phones.len().saturating_sub(20);
            p.phones.drain(..many);
            p.save(data);
        }
        drop(stranger);
        let _ = events.send(Event::Paired { phone: phone.clone() });
        say(&mut out, serde_json::json!({"token": token, "host": host}))?;
    } else {
        say(&mut out, serde_json::json!({"welcome": true, "host": host}))?;
    }
    // Steering: what is pressed comes in, what plays goes out.
    let mut sent = Now::default();
    let mut at = Instant::now() - Duration::from_secs(5);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let current = now.lock().map(|n| n.clone()).unwrap_or_default();
        if current != sent || at.elapsed() >= Duration::from_secs(1) {
            say(&mut out, serde_json::json!({"now": current}))?;
            sent = current;
            at = Instant::now();
        }
        match read(&mut lines, &mut line, Instant::now() + Duration::from_millis(200), LONG) {
            Ok(Some(v)) => {
                if let Ok(ask) = serde_json::from_value::<Ask>(v) {
                    let _ = events.send(Event::Asked(ask));
                }
            }
            Ok(None) => {}
            Err(_) => return Ok(()),
        }
    }
}

/// A computer a phone found on the network.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub version: String,
}

/// The computers saying they are here, for as long as `wait` (the beacon says so every two
/// seconds). A phone without permission to hear the network finds none; it types the address.
pub fn find(wait: Duration) -> Vec<Found> {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, BEACON_PORT)) else { return Vec::new() };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
    let until = Instant::now() + wait;
    let mut out: Vec<Found> = Vec::new();
    let mut buf = [0u8; 1024];
    while Instant::now() < until {
        if let Ok((n, from)) = socket.recv_from(&mut buf)
            && let Some(rest) = std::str::from_utf8(&buf[..n]).ok().and_then(|s| s.strip_prefix(BEACON))
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(rest)
        {
            let f = Found {
                name: v["name"].as_str().unwrap_or("A computer").chars().take(60).collect(),
                address: from.ip().to_string(),
                port: v["port"].as_u64().unwrap_or(0) as u16,
                version: v["version"].as_str().unwrap_or_default().to_owned(),
            };
            if f.port != 0 && !out.iter().any(|o| o.address == f.address && o.port == f.port) {
                out.push(f);
            }
        }
    }
    out
}

/// What a link hears from the computer.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// The computer shows a code: type it with `code`.
    WantsCode,
    Wrong { left: u64 },
    /// Paired: keep this token for the next time.
    Token(String),
    Welcome,
    Refused(String),
    Now(Box<Now>),
    Gone,
}

/// The phone's side: one connection to one computer.
pub struct Link {
    out: Mutex<TcpStream>,
    pub heard: Receiver<Heard>,
    stop: Arc<AtomicBool>,
}

impl Link {
    /// Reach a computer, with the token from an earlier pairing if there is one.
    pub fn open(address: &str, port: u16, phone: &str, token: &str) -> Result<Self> {
        let ip: IpAddr = address.parse().context("That is not an address on this network")?;
        let stream = TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(4)).context("The computer did not answer. Is Rillune open on it?")?;
        patient(&stream, Duration::from_millis(500))?;
        let mut out = stream.try_clone()?;
        say(&mut out, serde_json::json!({"hello": {"name": phone, "token": token}}))?;
        let (tx, heard) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        {
            let stop = stop.clone();
            std::thread::Builder::new().name("rillune-remote-link".into()).spawn(move || {
                let mut lines = BufReader::new(stream);
                let mut line = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    match next_line(&mut lines, &mut line, LONG) {
                        Ok(None) => {}
                        Ok(Some(v)) => {
                            let h = if v["code"].as_bool() == Some(true) {
                                Heard::WantsCode
                            } else if let Some(left) = v["wrong"].as_u64() {
                                Heard::Wrong { left }
                            } else if let Some(t) = v["token"].as_str() {
                                Heard::Token(t.to_owned())
                            } else if v["welcome"].as_bool() == Some(true) {
                                Heard::Welcome
                            } else if let Some(r) = v["refused"].as_str() {
                                Heard::Refused(r.to_owned())
                            } else if let Ok(n) = serde_json::from_value::<Now>(v["now"].clone()) {
                                Heard::Now(Box::new(n))
                            } else {
                                continue;
                            };
                            if tx.send(h).is_err() {
                                return;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let _ = tx.send(Heard::Gone);
            })?;
        }
        Ok(Self { out: Mutex::new(out), heard, stop })
    }
    /// The code the computer shows.
    pub fn code(&self, code: &str) -> Result<()> {
        let mut out = self.out.lock().map_err(|_| anyhow::anyhow!("The link broke"))?;
        Ok(say(&mut out, serde_json::json!({"code": code}))?)
    }
    pub fn ask(&self, ask: &Ask) -> Result<()> {
        let mut out = self.out.lock().map_err(|_| anyhow::anyhow!("The link broke"))?;
        Ok(say(&mut out, serde_json::to_value(ask)?)?)
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(s) = self.out.lock() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait<T>(rx: &Receiver<T>, what: impl Fn(&T) -> bool) -> T {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if let Ok(x) = rx.recv_timeout(Duration::from_millis(100))
                && what(&x)
            {
                return x;
            }
        }
        panic!("nothing came");
    }

    #[test]
    fn a_phone_pairs_once_with_the_code_and_then_steers() {
        let data = std::env::temp_dir().join(format!("rillune-remote-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let (tx, events) = channel();
        let host = Host::start("Studio PC", &data, tx).unwrap();
        host.publish(Now { title: "Lantern Hill".into(), artist: "Marlow & Reed".into(), playing: true, ..Now::default() });

        // A stranger: the computer shows a code, a wrong one is refused, the right one pairs.
        let link = Link::open("127.0.0.1", host.port, "Pixel", "").unwrap();
        let code = match wait(&events, |e| matches!(e, Event::Code { .. })) {
            Event::Code { phone, code } => {
                assert_eq!(phone, "Pixel");
                code
            }
            _ => unreachable!(),
        };
        wait(&link.heard, |h| *h == Heard::WantsCode);
        let wrong = if code == "000000" { "111111" } else { "000000" };
        link.code(wrong).unwrap();
        assert_eq!(wait(&link.heard, |h| matches!(h, Heard::Wrong { .. })), Heard::Wrong { left: TRIES as u64 - 1 });
        link.code(&code).unwrap();
        let token = match wait(&link.heard, |h| matches!(h, Heard::Token(_))) {
            Heard::Token(t) => t,
            _ => unreachable!(),
        };
        assert_eq!(token.len(), 64);
        wait(&events, |e| *e == Event::Paired { phone: "Pixel".into() });
        // What plays comes to the phone; what is pressed comes to the computer.
        let now = wait(&link.heard, |h| matches!(h, Heard::Now(_)));
        assert!(matches!(now, Heard::Now(n) if n.title == "Lantern Hill" && n.host == "Studio PC"));
        link.ask(&Ask::Seek { to: 42. }).unwrap();
        assert_eq!(wait(&events, |e| matches!(e, Event::Asked(_))), Event::Asked(Ask::Seek { to: 42. }));
        drop(link);

        // The next time the token is enough: no code.
        let again = Link::open("127.0.0.1", host.port, "Pixel", &token).unwrap();
        wait(&again.heard, |h| *h == Heard::Welcome);
        again.ask(&Ask::Toggle).unwrap();
        assert_eq!(wait(&events, |e| matches!(e, Event::Asked(_))), Event::Asked(Ask::Toggle));
        // A made-up token is a stranger.
        let other = Link::open("127.0.0.1", host.port, "Pixel", &"0".repeat(64)).unwrap();
        wait(&other.heard, |h| *h == Heard::WantsCode);
        drop(host);
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn whoever_guesses_or_goes_away_leaves_the_screen_free() {
        let data = std::env::temp_dir().join(format!("rillune-remote-guess-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(paired_file(&data), b"{\"phones\":[{").unwrap();
        let (tx, events) = channel();
        let host = Host::start("PC", &data, tx).unwrap();
        assert!(data.join("remote.json.unreadable").exists());
        // Gone in the middle of it: the code goes from the screen too.
        let gone = Link::open("127.0.0.1", host.port, "A\nB", "").unwrap();
        assert!(matches!(wait(&events, |e| matches!(e, Event::Code { .. })), Event::Code { phone, .. } if phone == "A B"));
        // Meanwhile nobody else puts a code on the screen.
        let second = Link::open("127.0.0.1", host.port, "C", "").unwrap();
        wait(&second.heard, |h| matches!(h, Heard::Refused(_)));
        drop(gone);
        wait(&events, |e| *e == Event::CodeGone);
        let guess = Link::open("127.0.0.1", host.port, "D", "").unwrap();
        let Event::Code { code, .. } = wait(&events, |e| matches!(e, Event::Code { .. })) else { unreachable!() };
        for _ in 0..TRIES {
            guess.code(if code == "000000" { "1" } else { "000000" }).unwrap();
        }
        wait(&guess.heard, |h| matches!(h, Heard::Refused(why) if why.contains("too often")));
        wait(&events, |e| *e == Event::CodeGone);
        let next = Link::open("127.0.0.1", host.port, "D", "").unwrap();
        wait(&next.heard, |h| matches!(h, Heard::Refused(_)));
        assert!(events.try_iter().all(|e| !matches!(e, Event::Code { .. })), "no guessing on at once");
        drop(host);
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn a_connection_waits_for_what_is_said() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        door.set_nonblocking(true).unwrap();
        let _phone = TcpStream::connect(door.local_addr().unwrap()).unwrap();
        let stream = loop {
            if let Ok((s, _)) = door.accept() {
                break s;
            }
        };
        patient(&stream, Duration::from_millis(250)).unwrap();
        let start = Instant::now();
        assert!(next_line(&mut BufReader::new(stream), &mut Vec::new(), SHORT).unwrap().is_none());
        assert!(start.elapsed() > Duration::from_millis(150), "it asks without a pause: {:?}", start.elapsed());
    }

    #[test]
    fn what_a_phone_sends_is_read_a_piece_at_a_time_and_never_without_end() {
        /// Every piece on its own, with a pause behind it.
        struct Pieces(Vec<Vec<u8>>, bool);
        impl std::io::Read for Pieces {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.1 = !self.1;
                if self.1 {
                    return Err(std::io::ErrorKind::WouldBlock.into());
                }
                let Some(p) = (!self.0.is_empty()).then(|| self.0.remove(0)) else { return Ok(0) };
                buf[..p.len()].copy_from_slice(&p);
                Ok(p.len())
            }
        }
        let line = "{\"code\":\"\u{fc}\"}\nno json\n{\"b\":1}\n".as_bytes();
        let mut from = BufReader::new(Pieces(line.chunks(1).map(<[u8]>::to_vec).collect(), false));
        let (mut kept, mut came) = (Vec::new(), Vec::new());
        while let Ok(said) = next_line(&mut from, &mut kept, 64) {
            came.extend(said);
        }
        assert_eq!(came, [serde_json::json!({"code": "\u{fc}"}), serde_json::json!({"b": 1})]);
        assert!(next_line(&mut &[b'x'; 100][..], &mut Vec::new(), 64).is_err(), "longer than anything it may say");
        let good: Vec<Vec<u8>> = [Ask::Seek { to: 3. }, Ask::Play { tracks: vec![Track::default()], index: 1 }, Ask::Volume { to: 0.5 }].iter().map(|a| serde_json::to_vec(a).unwrap()).collect();
        let store = crate::store::Store::open(&std::env::temp_dir().join(format!("rillune-asked-{}.sqlite", std::process::id()))).unwrap();
        let store = std::panic::AssertUnwindSafe(store);
        crate::outside::broken::all("a phone", 1500, &good.iter().map(Vec::as_slice).collect::<Vec<_>>(), |b| {
            let store = &store;
            let Ok(ask) = serde_json::from_slice::<Ask>(b) else { return };
            let mut settings = crate::model::Settings::default();
            if let Some(crate::audio::Command::Seek(to)) = command_for(ask, &crate::model::Queue::default(), store, &mut settings) {
                let _ = Duration::from_secs_f32(to);
            }
            assert!((0. ..=1.).contains(&settings.volume));
        });
    }

    #[test]
    fn only_a_network_of_ones_own_steers() {
        let is = |a: &str| near(a.parse().unwrap());
        assert!(["127.0.0.1", "192.168.1.4", "10.0.0.2", "172.20.1.1", "169.254.3.3", "100.101.1.1", "::1", "fe80::1", "::ffff:192.168.1.4"].iter().all(|a| is(a)));
        assert!(["8.8.8.8", "100.32.0.1", "172.32.0.1", "2001:db8::1", "::ffff:8.8.8.8"].iter().all(|a| !is(a)));
    }

    #[test]
    fn a_phone_is_told_the_song_and_not_where_the_file_is() {
        let file = Track { id: "f".into(), title: "Mine".into(), source: "Local".into(), location: "/home/somebody/a.flac".into(), ..Track::default() };
        let mut st = crate::audio::State::default();
        st.queue = Arc::new(crate::model::Queue { tracks: vec![file.clone(), file.clone()], current: Some(0), ..Default::default() });
        let told = serde_json::to_string(&now_of(&st, 0.5)).unwrap();
        assert!(told.contains("Mine") && !told.contains("somebody"), "{told}");
        // Asked for again, it is the song this library has, and the library keeps knowing where.
        let path = std::env::temp_dir().join(format!("rillune-own-{}.sqlite", std::process::id()));
        let store = crate::store::Store::open(&path).unwrap();
        store.upsert(&file).unwrap();
        let back = Ask::Play { tracks: vec![Track { location: String::new(), ..file.clone() }], index: 9 };
        let Some(crate::audio::Command::Choose(tracks, 0)) = command_for(back, &st.queue, &store, &mut crate::model::Settings::default()) else { panic!() };
        assert_eq!(tracks[0].location, file.location);
        assert_eq!(store.get("f").unwrap().unwrap().location, file.location);
    }

    #[test]
    fn codes_and_tokens_are_not_guessable_shapes() {
        let codes: std::collections::HashSet<String> = (0..50).map(|_| new_code().unwrap()).collect();
        assert!(codes.len() > 40 && codes.iter().all(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit())));
        assert_ne!(new_token().unwrap(), new_token().unwrap());
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}

/// What the computer plays, as a phone is told it.
pub fn now_of(st: &crate::audio::State, volume: f32) -> Now {
    let track = st.queue.current();
    Now {
        title: track.map(|t| t.title.clone()).unwrap_or_default(),
        artist: track.map(|t| t.artist.clone()).unwrap_or_default(),
        album: track.map(|t| t.album.clone()).unwrap_or_default(),
        thumbnail: track.map(|t| t.thumbnail.clone()).filter(|u| u.starts_with("https://")).unwrap_or_default(),
        quality: track.map(|t| t.codec.clone()).unwrap_or_default(),
        position: st.position,
        duration: st.duration,
        playing: st.playing,
        loading: st.loading,
        volume,
        shuffle: st.queue.shuffle,
        repeat: st.queue.repeat,
        next: st.queue.tracks.iter().skip(st.queue.current.map_or(0, |i| i + 1)).take(12).map(|t| Track { cover: None, location: if t.location.starts_with("https://") { t.location.clone() } else { String::new() }, ..t.clone() }).collect(),
        ..Now::default()
    }
}

/// The songs a phone named, as this library has them: where a file is, it knows itself.
fn known(tracks: Vec<Track>, store: &crate::store::Store) -> Vec<Track> {
    let known: Vec<Track> = tracks
        .into_iter()
        .take(5000)
        .map(|t| store.get(&t.id).ok().flatten().unwrap_or_else(|| Track { cover: None, duration: crate::outside::seconds(t.duration), ..t }))
        .collect();
    let _ = store.ingest_all(&known);
    known
}

/// What a phone asked, as the engine is told it. A new volume is the setting's too.
pub fn command_for(ask: Ask, queue: &crate::model::Queue, store: &crate::store::Store, settings: &mut crate::model::Settings) -> Option<crate::audio::Command> {
    use crate::audio::Command;
    Some(match ask {
        Ask::Toggle => Command::Toggle,
        Ask::Next => Command::Next,
        Ask::Previous => Command::Previous,
        Ask::Seek { to } => Command::Seek(crate::outside::seconds(to.into()) as f32),
        Ask::Volume { to } => {
            settings.volume = to.clamp(0., 1.);
            Command::Volume(settings.volume)
        }
        Ask::Shuffle => {
            let mut q = queue.clone();
            q.cycle_shuffle();
            crate::recommend::fill_smart(&mut q, store, settings);
            Command::Queue(q)
        }
        Ask::Repeat => {
            let mut q = queue.clone();
            q.repeat = (q.repeat + 1) % 3;
            Command::Queue(q)
        }
        Ask::Play { tracks, index } if !tracks.is_empty() => {
            let tracks = known(tracks, store);
            let index = index.min(tracks.len() - 1);
            Command::Choose(tracks, index)
        }
        Ask::Queue { tracks } if !tracks.is_empty() => {
            Command::Append(known(tracks, store))
        }
        _ => return None,
    })
}

/// This computer's name as a phone shows it.
pub fn computer_name() -> String {
    let own = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    let own = own.trim();
    if own.is_empty() { "This computer".into() } else { own.to_owned() }
}
/// Where a phone reaches this computer on the home network, as an iPhone types it. Nothing is
/// sent to find it out.
pub fn address(port: u16) -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(format!("{}:{port}", socket.local_addr().ok()?.ip()))
}
