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
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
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
        std::fs::read(paired_file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, data: &Path) {
        if let Ok(b) = serde_json::to_vec(self) {
            let _ = std::fs::write(paired_file(data), b);
        }
    }
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    if getrandom::fill(&mut b).is_err() {
        // Never a token that could be guessed.
        for x in &mut b {
            *x = fastrand::u8(..);
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn new_code() -> String {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    format!("{:06}", u32::from_le_bytes(b) % 1_000_000)
}
/// Two strings compared in the same time whatever they hold.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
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
            std::thread::Builder::new().name("rillune-remote".into()).spawn(move || {
                let _ = listener.set_nonblocking(true);
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (now, stop, paired, data, events, name) = (now.clone(), stop.clone(), paired.clone(), data.clone(), events.clone(), name.clone());
                            let _ = std::thread::Builder::new().name("rillune-remote-phone".into()).spawn(move || {
                                let _ = serve(stream, &now, &stop, &paired, &data, &events, &name);
                            });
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

/// One phone, from its hello to its leaving.
fn serve(stream: TcpStream, now: &Mutex<Now>, stop: &AtomicBool, paired: &Mutex<Paired>, data: &Path, events: &Sender<Event>, host: &str) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    let mut out = stream.try_clone()?;
    let mut lines = BufReader::new(stream);
    let mut line = String::new();
    let read = |lines: &mut BufReader<TcpStream>, line: &mut String, until: Instant| -> Result<Option<serde_json::Value>> {
        loop {
            if Instant::now() > until || stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            match lines.read_line(line) {
                Ok(0) => bail!("gone"),
                Ok(_) => {
                    anyhow::ensure!(line.len() < 4 << 20, "too much");
                    let v = serde_json::from_str(line.trim()).ok();
                    line.clear();
                    if v.is_some() {
                        return Ok(v);
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(e.into()),
            }
        }
    };
    // Hello: a name, and a token if it has one.
    let hello = read(&mut lines, &mut line, Instant::now() + Duration::from_secs(10))?.context("no hello")?;
    let phone: String = hello["hello"]["name"].as_str().unwrap_or("A phone").chars().take(60).collect();
    let token = hello["hello"]["token"].as_str().unwrap_or_default().to_owned();
    let known = !token.is_empty() && paired.lock().is_ok_and(|p| p.phones.iter().any(|x| same(&x.token, &token)));
    if !known {
        let code = new_code();
        let _ = events.send(Event::Code { phone: phone.clone(), code: code.clone() });
        say(&mut out, serde_json::json!({"code": true, "host": host}))?;
        let until = Instant::now() + CODE_FOR;
        let mut tries = 0;
        let token = loop {
            let Some(v) = read(&mut lines, &mut line, until)? else {
                let _ = events.send(Event::CodeGone);
                say(&mut out, serde_json::json!({"refused": "The code was not typed in time."}))?;
                return Ok(());
            };
            let typed: String = v["code"].as_str().unwrap_or_default().chars().filter(char::is_ascii_digit).collect();
            if same(&typed, &code) {
                break random_hex(32);
            }
            tries += 1;
            if tries >= TRIES {
                let _ = events.send(Event::CodeGone);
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
        let _ = events.send(Event::CodeGone);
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
        match read(&mut lines, &mut line, Instant::now() + Duration::from_millis(200)) {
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
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut out = stream.try_clone()?;
        say(&mut out, serde_json::json!({"hello": {"name": phone, "token": token}}))?;
        let (tx, heard) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        {
            let stop = stop.clone();
            std::thread::Builder::new().name("rillune-remote-link".into()).spawn(move || {
                let mut lines = BufReader::new(stream);
                let mut line = String::new();
                while !stop.load(Ordering::Relaxed) {
                    match lines.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap_or_default();
                            line.clear();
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
                        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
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
    fn codes_and_tokens_are_not_guessable_shapes() {
        let codes: std::collections::HashSet<String> = (0..50).map(|_| new_code()).collect();
        assert!(codes.len() > 40 && codes.iter().all(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit())));
        assert_ne!(random_hex(32), random_hex(32));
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
        next: st.queue.tracks.iter().skip(st.queue.current.map_or(0, |i| i + 1)).take(12).map(|t| Track { cover: None, ..t.clone() }).collect(),
        ..Now::default()
    }
}

/// What a phone asked, as the engine is told it. A new volume is the setting's too.
pub fn command_for(ask: Ask, queue: &crate::model::Queue, store: &crate::store::Store, settings: &mut crate::model::Settings) -> Option<crate::audio::Command> {
    use crate::audio::Command;
    Some(match ask {
        Ask::Toggle => Command::Toggle,
        Ask::Next => Command::Next,
        Ask::Previous => Command::Previous,
        Ask::Seek { to } => Command::Seek(to.max(0.)),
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
            let _ = store.ingest_all(&tracks);
            let index = index.min(tracks.len() - 1);
            Command::Choose(tracks, index)
        }
        Ask::Queue { tracks } if !tracks.is_empty() => {
            let _ = store.ingest_all(&tracks);
            Command::Append(tracks)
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
