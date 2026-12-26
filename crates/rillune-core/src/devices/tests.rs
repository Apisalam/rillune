//! A renderer and a Cast receiver that exist only here, and the engine playing on them.
use super::*;
use crate::{
    audio::{Command, Engine, State},
    model::{Queue, Settings, Track},
    provider::Tools,
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket},
};

/// What a device that plays has got, and how it is.
#[derive(Default)]
struct Played {
    orders: Vec<String>,
    /// The song that is on: when it was begun, and what came of it.
    url: String,
    card: String,
    heard: Vec<i16>,
    came: Option<Instant>,
    playing: bool,
    volume: u32,
    failed: bool,
    /// What it will not play, and whether it fetches anything at all.
    refuses: &'static str,
    deaf: bool,
    gone: bool,
}
type Shared = Arc<Mutex<Played>>;
fn see(p: &Shared) -> MutexGuard<'_, Played> {
    held(p)
}
/// Fetch a recording as a device does, and keep the sound of it if it is WAV.
fn fetch(p: &Shared, url: &str) {
    let Some(rest) = url.strip_prefix("http://") else { return };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let Ok(mut s) = TcpStream::connect(host) else { return };
    let _ = write!(s, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    let (mut all, mut buffer) = (Vec::new(), [0u8; 4096]);
    let mut body = None;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    while let Ok(n) = s.read(&mut buffer) {
        {
            let mut q = see(p);
            if n == 0 || !q.playing || q.url != url || q.gone {
                return;
            }
            q.came.get_or_insert_with(Instant::now);
        }
        all.extend_from_slice(&buffer[..n]);
        if body.is_none() {
            let Some(end) = all.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
            assert!(all.starts_with(b"HTTP/1.1 200"), "{}", String::from_utf8_lossy(&all[..end]));
            body = Some(end + 4 + if url.ends_with(".wav") { 44 } else { 0 });
        }
        if let Some(from) = body.filter(|b| all.len() > *b + 1) {
            let whole = (all.len() - from) / 4 * 4;
            let mut q = see(p);
            q.heard.extend(all[from..from + whole].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
            all.drain(..from + whole);
            body = Some(0);
        }
    }
}
fn begin(p: &Shared, url: &str) {
    let mut q = see(p);
    q.heard.clear();
    q.came = None;
    q.url = url.into();
    q.failed = !q.refuses.is_empty() && url.ends_with(q.refuses);
    q.playing = !q.failed;
    if q.failed || q.deaf {
        return;
    }
    drop(q);
    let (p, url) = (p.clone(), url.to_owned());
    std::thread::spawn(move || fetch(&p, &url));
}
/// Half a second behind what it has fetched first, as a device with a small buffer is.
fn position(p: &Played) -> f64 {
    p.came.map_or(0., |c| (c.elapsed().as_secs_f64() - 0.5).max(0.))
}

const DESCRIPTION: &str = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device><deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType><friendlyName>Kitchen &amp; hall</friendlyName><manufacturer>Nobody</manufacturer><modelName>Speaker 1</modelName><UDN>uuid:of-a-test</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/av</controlURL></service><service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><SCPDURL>/sound.xml</SCPDURL><controlURL>/rc</controlURL></service><service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><controlURL>cm</controlURL></service></serviceList></device></root>"#;
const SOUND: &str = "<scpd><serviceStateTable><stateVariable><name>Mute</name></stateVariable><stateVariable><name>Volume</name><allowedValueRange><minimum>0</minimum><maximum>40</maximum></allowedValueRange></stateVariable></serviceStateTable></scpd>";

/// A renderer at an address of this computer.
fn renderer(takes: &'static str) -> (SocketAddr, Shared) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let p: Shared = Arc::new(Mutex::new(Played { volume: 10, ..Played::default() }));
    let q = p.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let p = q.clone();
            std::thread::spawn(move || serve_one(s, &p, takes));
        }
    });
    (at, p)
}
fn serve_one(mut s: TcpStream, p: &Shared, takes: &str) {
    let mut all = Vec::new();
    let mut buffer = [0u8; 4096];
    let (head, body) = loop {
        let Ok(n) = s.read(&mut buffer) else { return };
        if n == 0 {
            return;
        }
        all.extend_from_slice(&buffer[..n]);
        let Some(end) = all.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        let length = net::header(&head, "content-length").and_then(|l| l.parse::<usize>().ok()).unwrap_or(0);
        if all.len() >= end + 4 + length {
            break (head, String::from_utf8_lossy(&all[end + 4..]).into_owned());
        }
    };
    if see(p).gone {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    let action = net::header(&head, "soapaction").and_then(|a| a.trim_matches('"').split_once('#').map(|(_, w)| w.to_owned())).unwrap_or_default();
    let inside = match action.as_str() {
        "GetProtocolInfo" => format!("<Sink>http-get:*:{takes}:*</Sink>"),
        "SetAVTransportURI" => {
            let url = net::unescape(net::tag(&body, "CurrentURI").unwrap_or_default());
            let mut q = see(p);
            q.card = net::unescape(net::tag(&body, "CurrentURIMetaData").unwrap_or_default());
            q.url = url;
            String::new()
        }
        "Play" => {
            let url = see(p).url.clone();
            begin(p, &url);
            String::new()
        }
        "Stop" => {
            see(p).playing = false;
            String::new()
        }
        "SetVolume" => {
            see(p).volume = net::tag(&body, "DesiredVolume").and_then(|v| v.parse().ok()).unwrap_or(99);
            String::new()
        }
        "GetVolume" => format!("<CurrentVolume>{}</CurrentVolume>", see(p).volume),
        "GetTransportInfo" => {
            let q = see(p);
            let state = if q.playing { "PLAYING" } else { "STOPPED" };
            format!("<CurrentTransportState>{state}</CurrentTransportState><CurrentTransportStatus>{}</CurrentTransportStatus>", if q.failed { "ERROR_OCCURRED" } else { "OK" })
        }
        "GetPositionInfo" => {
            let at = position(&see(p));
            format!("<RelTime>0:{:02}:{:06.3}</RelTime>", (at / 60.) as u32, at % 60.)
        }
        _ => String::new(),
    };
    if !action.starts_with("Get") && !action.is_empty() {
        see(p).orders.push(action.clone());
    }
    let body = if head.starts_with("GET /sound.xml") {
        SOUND.to_owned()
    } else if head.starts_with("GET ") {
        DESCRIPTION.to_owned()
    } else {
        format!("<s:Envelope><s:Body><u:{action}Response>{inside}</u:{action}Response></s:Body></s:Envelope>")
    };
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}
/// Found the way devices are: something answers a search.
fn found(at: SocketAddr) -> Device {
    let ssdp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let to = ssdp.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut b = [0u8; 2048];
        while let Ok((n, from)) = ssdp.recv_from(&mut b) {
            assert!(String::from_utf8_lossy(&b[..n]).starts_with("M-SEARCH"));
            let _ = ssdp.send_to(format!("HTTP/1.1 200 OK\r\nST: x\r\nLocation: http://{at}/d.xml\r\n\r\n").as_bytes(), from);
        }
    });
    let all = Mutex::new(Vec::new());
    dlna::look(Some(to), Duration::from_millis(900), &|d| held(&all).push(d));
    let all = all.into_inner().unwrap();
    assert_eq!(all.len(), 1, "a device that answers twice is one device");
    all[0].clone()
}

/// Three songs of their own pitch each, in stereo: 300, 400 and 500 Hz.
fn songs(dir: &Path, seconds: u32) -> Vec<Track> {
    std::fs::create_dir_all(dir).unwrap();
    (0..3)
        .map(|n| {
            let path = dir.join(format!("{n}.wav"));
            let data: Vec<u8> = (0..48_000 * seconds)
                .flat_map(|i| {
                    let v = ((f64::from(i) * (300. + 100. * f64::from(n)) * std::f64::consts::TAU / 48_000.).sin() * 8000.) as i16;
                    [v.to_le_bytes(), v.to_le_bytes()].concat()
                })
                .collect();
            let mut file = Vec::from(*b"RIFF");
            file.extend((36 + data.len() as u32).to_le_bytes());
            file.extend(*b"WAVEfmt ");
            for v in [16u32, 0x0002_0001, 48_000, 192_000, 0x0010_0004] {
                file.extend(v.to_le_bytes());
            }
            file.extend(*b"data");
            file.extend((data.len() as u32).to_le_bytes());
            file.extend(data);
            std::fs::write(&path, file).unwrap();
            Track { id: format!("t{n}"), title: format!("Tone <{n}>"), artist: "Nobody & Co".into(), source: "Local".into(), location: path.to_string_lossy().into(), duration: f64::from(seconds), ..Track::default() }
        })
        .collect()
}
struct Bench {
    engine: Engine,
    dir: PathBuf,
}
impl Bench {
    fn new(name: &str, device: &Device, seconds: u32) -> Self {
        let dir = std::env::temp_dir().join(format!("rillune-devices-{name}-{}", std::process::id()));
        let engine = Engine::new(Settings { volume: 0., crossfade: 0., ..Settings::default() }, Queue::default(), dir.join("cache"));
        engine.send(Command::PlayOn(Some(Box::new(device.clone())))).unwrap();
        engine.send(Command::Choose(songs(&dir, seconds), 0)).unwrap();
        Self { engine, dir }
    }
    #[track_caller]
    fn until(&self, most: f32, what: impl Fn(&State) -> bool) -> State {
        let start = Instant::now();
        loop {
            let s = self.engine.state();
            if what(&s) {
                return s;
            }
            // Four times as long when it goes wrong: a computer may be busy with something else.
            assert!(start.elapsed().as_secs_f32() < most * 4., "{:?} {} {} {:?} {}", s.elsewhere, s.position, s.playing, s.queue.current, s.status);
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    fn stage(s: &State) -> Option<&Stage> {
        s.elsewhere.as_ref().map(|e| &e.stage)
    }
}
impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
/// The pitch of a piece of what came, by how often the left side rises through zero.
fn pitch(heard: &[i16]) -> f64 {
    let left: Vec<i16> = heard.iter().step_by(2).copied().collect();
    let rises = left.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
    rises as f64 * 48_000. / left.len().max(1) as f64
}
#[track_caller]
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} is not {b}");
}

/// A file of the listener's that an earlier build marked as kept from TIDAL does not sound where
/// TIDAL is offered, also when it is opened straight from the disk; it stays where it is.
#[test]
fn a_file_marked_as_kept_from_tidal_does_not_sound() {
    let (at, _seen) = renderer("*");
    let b = Bench::new("marked", &found(at), 3);
    b.until(8., |s| s.playing);
    let mut marked = songs(&b.dir.join("marked"), 4);
    marked.truncate(1);
    marked[0].id = "marked".into();
    let file = PathBuf::from(&marked[0].location);
    crate::render::tag_for_test(&file, &marked[0]);
    crate::render::mark_for_test(&file, "77");
    b.engine.send(Command::Choose(marked, 0)).unwrap();
    if crate::source::tidal::OFFERED {
        let s = b.until(8., |s| !s.loading && s.status == crate::source::tidal_kept::REFUSED);
        assert!(!s.playing);
    } else {
        b.until(8., |s| s.playing && s.queue.current().is_some_and(|t| t.id == "marked"));
    }
    assert!(file.is_file());
}
#[test]
fn a_tidal_song_is_not_sent_to_another_device() {
    let (at, _seen) = renderer("*");
    let b = Bench::new("tidal", &found(at), 3);
    b.until(8., |s| s.playing);
    // Chosen while a device plays, and not only when the device is: nothing of it is asked for.
    let theirs = Track { id: "tidal:1".into(), source_id: "1".into(), title: "Theirs".into(), source: "TIDAL".into(), duration: 30., ..Track::default() };
    b.engine.send(Command::Choose(vec![theirs], 0)).unwrap();
    let s = b.until(8., |s| !s.loading && !s.status.is_empty());
    assert_eq!(s.status, crate::source::tidal::HERE_ONLY);
    assert!(!s.playing);
}
#[test]
fn a_renderer_is_found_and_described() {
    let (at, _) = renderer("audio/wav");
    let d = found(at);
    assert_eq!((d.name.as_str(), d.model.as_str(), d.looks, d.way.name()), ("Kitchen & hall", "Speaker 1", Looks::Speaker, "DLNA"));
    assert_eq!(d.address.ip(), at.ip());
}

#[test]
fn songs_play_on_a_renderer_one_after_the_other() {
    let (at, p) = renderer("audio/wav");
    let b = Bench::new("songs", &found(at), 6);
    let s = b.until(6., |s| Bench::stage(s) == Some(&Stage::Playing) && s.position > 1.);
    assert_eq!(s.elsewhere.as_ref().unwrap().name, "Kitchen & hall");
    assert_eq!(s.device, "Kitchen & hall");
    assert!(see(&p).card.contains("Tone &lt;0&gt;") && see(&p).card.contains("Nobody &amp; Co"), "{}", see(&p).card);
    // What is said to be heard is what the device is at, not what was made for it.
    let at = position(&see(&p));
    near(f64::from(b.engine.state().position), at, 0.8);
    let s = b.until(9., |s| s.queue.current == Some(1) && s.position > 0.5);
    assert!(s.playing);
    let q = see(&p);
    assert_eq!(q.orders.iter().filter(|o| *o == "Play").count(), 1, "the next song is in the same breath");
    // Every sample, full scale: the volume here is none of the device's business.
    let n = 48_000 * 2;
    near(pitch(&q.heard[n..n * 5]), 300., 2.);
    near(pitch(&q.heard[n * 6 + 9_600..n * 8]), 400., 2.);
    let silent = q.heard.windows(400).position(|w| w.iter().all(|x| x.abs() < 40));
    assert!(silent.is_none_or(|at| at < 4_000 || at > n * 8), "there is a hole at {silent:?}");
    assert!(q.heard.iter().any(|x| *x > 7_000));
}

#[test]
fn what_is_pressed_is_heard_there() {
    let (at, p) = renderer("audio/wav");
    let b = Bench::new("pressed", &found(at), 30);
    b.until(6., |s| Bench::stage(s) == Some(&Stage::Playing) && s.position > 0.7);
    // Next: the rest of the old song on its way is not played first.
    b.engine.send(Command::Next).unwrap();
    b.until(4., |s| s.queue.current == Some(1) && Bench::stage(s) == Some(&Stage::Playing) && s.position > 0.3);
    {
        let q = see(&p);
        near(pitch(&q.heard[9_600..48_000]), 400., 4.);
        assert!(q.card.contains("Tone &lt;1&gt;"));
    }
    // Seek.
    b.engine.send(Command::Seek(20.)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let s = b.until(4., |s| Bench::stage(s) == Some(&Stage::Playing) && s.position > 20.4);
    near(f64::from(s.position), 20.5, 1.);
    // Pause: quiet at once, and it goes on where it was heard, not where it was made.
    let heard = b.engine.state().position;
    b.engine.send(Command::Pause).unwrap();
    b.until(2., |s| !s.playing && Bench::stage(s) == Some(&Stage::Resting));
    assert!(!see(&p).playing);
    near(f64::from(b.engine.state().position), f64::from(heard), 0.5);
    b.engine.send(Command::Play).unwrap();
    let s = b.until(4., |s| s.playing && Bench::stage(s) == Some(&Stage::Playing));
    near(f64::from(s.position), f64::from(heard), 1.5);
    // Its volume, as far as it goes: forty is all.
    b.engine.send(Command::VolumeThere(0.5)).unwrap();
    b.until(2., |_| see(&p).volume == 20);
    see(&p).volume = 30;
    b.until(5., |s| s.elsewhere.as_ref().is_some_and(|e| e.volume.is_some_and(|v| (v - 0.75).abs() < 0.01)));
    // Stopped with its own remote control: paused here.
    see(&p).playing = false;
    b.until(4., |s| !s.playing && Bench::stage(s) == Some(&Stage::Stopped));
    b.engine.send(Command::Play).unwrap();
    b.until(4., |s| s.playing && Bench::stage(s) == Some(&Stage::Playing));
    // And back: the device is told to stop, and is not this player's any more.
    b.engine.send(Command::Pause).unwrap();
    b.engine.send(Command::PlayOn(None)).unwrap();
    let s = b.until(2., |s| s.elsewhere.is_none());
    assert_eq!(s.queue.current, Some(1));
    b.until(2., |_| !see(&p).playing);
}

#[test]
fn the_queue_ends_when_the_device_has_played_it() {
    let (at, p) = renderer("audio/wav");
    let b = Bench::new("end", &found(at), 3);
    b.engine.send(Command::Select(2)).unwrap();
    b.until(5., |s| s.queue.current == Some(2) && Bench::stage(s) == Some(&Stage::Playing));
    b.until(9., |s| !s.playing && !s.loading && s.position == 0.);
    assert!(see(&p).heard.len() >= 48_000 * 2 * 3 - 2_000, "{}", see(&p).heard.len());
}

#[test]
fn a_format_it_cannot_play_is_followed_by_one_it_can() {
    let (at, p) = renderer("audio/flac");
    if !runs(&Tools::discover("", "").ffmpeg) {
        return;
    }
    see(&p).refuses = "flac";
    // FLAC is what it says it plays, and does not; MP3 and WAV come after that.
    let b = Bench::new("format", &found(at), 20);
    b.until(12., |s| Bench::stage(s) == Some(&Stage::Playing));
    assert!(!see(&p).url.ends_with("flac"));
}

#[test]
fn one_that_goes_away_pauses_the_song_where_it_was() {
    let (at, p) = renderer("audio/wav");
    let b = Bench::new("away", &found(at), 60);
    b.until(6., |s| Bench::stage(s) == Some(&Stage::Playing) && s.position > 1.);
    see(&p).gone = true;
    let s = b.until(40., |s| !s.playing && matches!(Bench::stage(s), Some(Stage::Lost(_))));
    assert!(s.status.contains("stopped answering"), "{}", s.status);
    // Nothing happens to it until somebody says what now.
    b.engine.send(Command::Play).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(!b.engine.state().playing);
    b.engine.send(Command::PlayOn(None)).unwrap();
    let s = b.until(2., |s| s.elsewhere.is_none());
    assert!(s.queue.position > 0.5 || s.position > 0.5);
}

#[test]
fn one_that_cannot_reach_this_computer_says_so() {
    let (at, p) = renderer("audio/wav");
    see(&p).deaf = true;
    let b = Bench::new("deaf", &found(at), 60);
    let s = b.until(40., |s| matches!(Bench::stage(s), Some(Stage::Lost(_))));
    assert!(s.status.contains("firewall"), "{}", s.status);
    let l = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    b.engine.send(Command::PlayOn(Some(Box::new(Device { address: l, way: Way::Cast, ..found(at) })))).unwrap();
    b.until(12., |s| matches!(Bench::stage(s), Some(Stage::Lost(why)) if why.contains("does not answer")));
}

#[test]
fn nobody_else_is_served_and_the_address_is_secret() {
    let get = |at: &str, path: &str| {
        let mut s = TcpStream::connect(at).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
        let _ = write!(s, "GET {path} HTTP/1.1\r\n\r\n");
        let mut b = [0u8; 64];
        let n = s.read(&mut b[..12]).unwrap_or(0);
        String::from_utf8_lossy(&b[..n]).into_owned()
    };
    let here = std::net::IpAddr::V4(Ipv4Addr::LOCALHOST);
    let server = serve::Server::open(here, here, Path::new("ffmpeg")).unwrap();
    let n = server.fresh(48_000);
    let url = server.url(n, Format::Wav);
    let (host, path) = url[7..].split_once('/').map(|(h, p)| (h.to_owned(), format!("/{p}"))).unwrap();
    assert!(get(&host, &path).starts_with("HTTP/1.1 200"));
    for wrong in ["/", "/1.wav", "/../../x", &path.replace(".wav", ".exe"), &path.replace(&format!("/{n}."), "/99."), &format!("{path}x")] {
        assert!(get(&host, wrong).starts_with("HTTP/1.1 404"), "{wrong}: {:?}", get(&host, wrong));
    }
    server.hush();
    assert!(get(&host, &path).starts_with("HTTP/1.1 404"), "what is over is not given out");
    let other = serve::Server::open(here, std::net::IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)), Path::new("ffmpeg")).unwrap();
    let n = other.fresh(48_000);
    let url = other.url(n, Format::Wav);
    let (host, path) = url[7..].split_once('/').map(|(h, p)| (h.to_owned(), format!("/{p}"))).unwrap();
    assert_eq!(get(&host, &path), "", "only the device is answered");
}

/// A Cast receiver: its own certificate, its player, and what it is told.
fn receiver() -> (Device, Shared) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = l.local_addr().unwrap();
    let own = rcgen::generate_simple_self_signed(vec!["receiver".into()]).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(own.key_pair.serialize_der().into());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.cert.der().clone()], key)
        .unwrap();
    let config = Arc::new(config);
    let p: Shared = Arc::new(Mutex::new(Played { volume: 25, ..Played::default() }));
    let q = p.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (config, p) = (config.clone(), q.clone());
            std::thread::spawn(move || receive(s, config, &p));
        }
    });
    (Device { id: "cast-1".into(), name: "Living room".into(), model: "Cast".into(), address, looks: Looks::Tv, way: Way::Cast }, p)
}
fn receive(socket: TcpStream, config: Arc<rustls::ServerConfig>, p: &Shared) {
    socket.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let mut line = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), socket);
    let (mut came, mut running, mut session, mut pinged) = (Vec::new(), false, 0, Instant::now());
    let mut b = [0u8; 4096];
    loop {
        match line.read(&mut b) {
            Ok(0) => return,
            Ok(n) => came.extend_from_slice(&b[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        let mut out: Vec<(&str, &str, Value)> = Vec::new();
        if see(p).gone {
            // Somebody else's app takes the receiver.
            see(p).gone = false;
            running = false;
            see(p).playing = false;
            out.push(("receiver-0", cast::RECEIVER, json!({"type": "RECEIVER_STATUS", "status": {"volume": {"level": 0.25}, "applications": [{"appId": "OTHER", "transportId": "o", "sessionId": "o"}]}})));
        }
        if pinged.elapsed() > Duration::from_millis(400) {
            pinged = Instant::now();
            out.push(("receiver-0", cast::HEARTBEAT, json!({"type": "PING"})));
        }
        for m in cast::messages(&mut came).unwrap() {
            let v: Value = serde_json::from_str(&m.text).unwrap();
            let kind = v["type"].as_str().unwrap_or_default().to_owned();
            if !matches!(kind.as_str(), "GET_STATUS" | "PING" | "PONG") {
                see(p).orders.push(kind.clone());
            }
            let status = |running: bool, p: &Shared| {
                let apps = if running { json!([{"appId": cast::PLAYER, "transportId": "web-5", "sessionId": "s-1"}]) } else { json!([]) };
                json!({"type": "RECEIVER_STATUS", "status": {"volume": {"level": f64::from(see(p).volume) / 100., "muted": false}, "applications": apps}})
            };
            match (m.about.as_str(), kind.as_str()) {
                (cast::HEARTBEAT, "PING") => out.push(("receiver-0", cast::HEARTBEAT, json!({"type": "PONG"}))),
                (cast::RECEIVER, "LAUNCH") => {
                    assert_eq!(v["appId"], json!(cast::PLAYER));
                    running = true;
                    out.push(("receiver-0", cast::RECEIVER, status(true, p)));
                }
                (cast::RECEIVER, "GET_STATUS") => out.push(("receiver-0", cast::RECEIVER, status(running, p))),
                (cast::RECEIVER, "SET_VOLUME") => {
                    see(p).volume = (v["volume"]["level"].as_f64().unwrap() * 100.).round() as u32;
                    out.push(("receiver-0", cast::RECEIVER, status(running, p)));
                }
                (cast::RECEIVER, "STOP") => {
                    running = false;
                    see(p).playing = false;
                }
                (cast::MEDIA, "LOAD") => {
                    assert_eq!(m.to, "web-5");
                    session += 1;
                    see(p).card = v["media"]["metadata"].to_string();
                    begin(p, v["media"]["contentId"].as_str().unwrap());
                    if see(p).failed {
                        out.push(("web-5", cast::MEDIA, json!({"type": "LOAD_FAILED"})));
                    }
                }
                (cast::MEDIA, "STOP") => see(p).playing = false,
                _ => {}
            }
            if m.about == cast::MEDIA && !see(p).failed {
                let q = see(p);
                let state = if q.playing { "PLAYING" } else { "IDLE" };
                out.push(("web-5", cast::MEDIA, json!({"type": "MEDIA_STATUS", "status": [{"mediaSessionId": session, "playerState": state, "currentTime": position(&q)}]})));
            }
        }
        for (from, about, text) in out {
            let m = cast::Message { from: from.into(), to: "sender-0".into(), about: about.into(), text: text.to_string() };
            if line.write_all(&m.write()).and_then(|()| line.flush()).is_err() {
                return;
            }
        }
    }
}

#[test]
fn songs_play_on_a_cast_receiver() {
    let (d, p) = receiver();
    see(&p).refuses = "flac";
    if !runs(&Tools::discover("", "").ffmpeg) {
        return;
    }
    let b = Bench::new("cast", &d, 40);
    b.until(8., |s| Bench::stage(s) == Some(&Stage::Playing) && s.position > 0.8);
    assert!(see(&p).card.contains("Tone <0>"));
    assert!(see(&p).url.ends_with(".mp3"));
    near(f64::from(b.engine.state().position), position(&see(&p)), 0.8);
    b.engine.send(Command::VolumeThere(0.6)).unwrap();
    b.until(3., |_| see(&p).volume == 60);
    b.engine.send(Command::Next).unwrap();
    b.until(5., |s| s.queue.current == Some(1) && Bench::stage(s) == Some(&Stage::Playing) && s.position > 0.2);
    assert!(see(&p).card.contains("Tone <1>"));
    b.engine.send(Command::Pause).unwrap();
    b.until(3., |s| Bench::stage(s) == Some(&Stage::Resting));
    b.until(2., |_| !see(&p).playing);
    b.engine.send(Command::Play).unwrap();
    b.until(4., |s| Bench::stage(s) == Some(&Stage::Playing));
    see(&p).gone = true;
    b.until(4., |s| !s.playing && Bench::stage(s) == Some(&Stage::Stopped));
    b.engine.send(Command::Play).unwrap();
    b.until(6., |s| Bench::stage(s) == Some(&Stage::Playing));
    b.engine.send(Command::Pause).unwrap();
    b.engine.send(Command::PlayOn(None)).unwrap();
    b.until(4., |_| see(&p).orders.last().is_some_and(|o| o == "CLOSE"));
}

#[test]
fn a_cast_receiver_is_found_by_what_it_says() {
    fn part(out: &mut Vec<u8>, name: &str) {
        for p in name.split('.') {
            out.push(p.len() as u8);
            out.extend_from_slice(p.as_bytes());
        }
        out.push(0);
    }
    let mut a = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3];
    let service = a.len();
    part(&mut a, "_googlecast._tcp.local");
    a.extend([0, 12, 0, 1, 0, 0, 0, 120]);
    // The name of this one points back at the name of the service.
    let mut own = vec![5];
    own.extend_from_slice(b"Cast1");
    own.extend([0xc0, service as u8]);
    a.extend((own.len() as u16).to_be_bytes());
    let at = a.len();
    a.extend_from_slice(&own);
    let me = [0xc0, at as u8];
    let mut record = |kind: u16, data: &[u8]| {
        a.extend_from_slice(&me);
        a.extend(kind.to_be_bytes());
        a.extend([0x80, 1, 0, 0, 0, 120]);
        a.extend((data.len() as u16).to_be_bytes());
        a.extend_from_slice(data);
    };
    let mut text = Vec::new();
    for t in ["id=abc", "fn=Living room", "md=Screen", "ca=4101"] {
        text.push(t.len() as u8);
        text.extend_from_slice(t.as_bytes());
    }
    record(16, &text);
    record(33, &[0, 0, 0, 0, 0x1f, 0x49, 0]);
    record(1, &[192, 168, 1, 20]);
    let t = net::told(&a).unwrap();
    assert_eq!(t, net::Told { id: "abc".into(), name: "Living room".into(), model: "Screen".into(), port: 8009, ip: Some(Ipv4Addr::new(192, 168, 1, 20)), video: true });
    // Nothing that can come on a network brings it down.
    let mut rng = fastrand::Rng::with_seed(7);
    for _ in 0..20_000 {
        let mut x = a.clone();
        for _ in 0..rng.usize(1..6) {
            let i = rng.usize(..x.len());
            x[i] = rng.u8(..);
        }
        x.truncate(rng.usize(..=x.len()));
        let _ = net::told(&x);
        let _ = cast::Message::read(&x);
        let _ = cast::messages(&mut x);
        let text = String::from_utf8_lossy(&x).into_owned();
        let _ = net::tags(&text, "x").count();
    }
    let mut whole = cast::Message { from: "a".into(), to: "b".into(), about: "c".into(), text: "é".repeat(200) };
    let mut bytes = whole.write();
    assert_eq!(cast::messages(&mut bytes).unwrap(), vec![whole.clone()]);
    whole.text.clear();
    let mut half = whole.write();
    half.pop();
    assert!(cast::messages(&mut half).unwrap().is_empty());
    assert!(cast::messages(&mut vec![0xff; 8]).is_err());
}

#[test]
fn an_output_is_drawn_as_what_it_is() {
    assert_eq!(looks("Headphones WH-1000", false, false), Looks::Headphones);
    assert_eq!(looks("Something", true, false), Looks::Headphones);
    assert_eq!(looks("LG TV (NVIDIA High Definition Audio)", false, true), Looks::Tv);
    assert_eq!(looks("Speakers Realtek", false, false), Looks::Speaker);
    assert_eq!(dlna::seconds("1:02:03.5"), Some(3723.5));
    assert_eq!(dlna::seconds("NOT_IMPLEMENTED"), None);
    for s in ["<a:b><c>1</c><c x='2'>3</c><d/></a:b>"] {
        assert_eq!(net::tags(s, "c").collect::<Vec<_>>(), ["1", "3"]);
        assert_eq!(net::tag(s, "d"), Some(""));
        assert_eq!(net::tag(s, "e"), None);
    }
    assert!(net::near("192.168.0.4".parse().unwrap()) && !net::near("8.8.8.8".parse().unwrap()));
}

/// A song that was made ready, and whose address went stale while it was arriving, is asked for
/// anew when it is played, and not refused with the old answer for as long as the app is open.
#[test]
fn a_song_whose_address_went_stale_is_asked_for_anew() {
    use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}};
    let (at, _seen) = renderer("*");
    let b = Bench::new("stale", &found(at), 60);
    let mut list = songs(&b.dir, 60);
    let whole = Arc::new(std::fs::read(&list[1].location).unwrap());
    let (stale, refused) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let here = server.local_addr().unwrap();
    {
        let (whole, stale, refused) = (whole.clone(), stale.clone(), refused.clone());
        std::thread::spawn(move || {
            for mut c in server.incoming().flatten() {
                let (whole, stale, refused) = (whole.clone(), stale.clone(), refused.clone());
                std::thread::spawn(move || {
                    let mut b = [0u8; 4096];
                    let n = c.read(&mut b).unwrap_or(0);
                    let asked = String::from_utf8_lossy(&b[..n]).to_lowercase();
                    let range = asked.split("bytes=").nth(1).and_then(|r| r.split_whitespace().next()).unwrap_or("0-0").to_owned();
                    let (from, to) = range.split_once('-').unwrap();
                    let (from, to) = (from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap().min(whole.len() - 1));
                    if from > 0 && stale.load(Ordering::SeqCst) {
                        refused.fetch_add(1, Ordering::SeqCst);
                        let _ = c.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    }
                    let _ = c.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", whole.len(), to - from + 1).as_bytes());
                    let _ = c.write_all(&whole[from..=to]);
                });
            }
        });
    }
    crate::source::subsonic::use_for_test(&format!("http://{here}"));
    list.truncate(2);
    list[1] = Track { id: "subsonic:stale".into(), source_id: "stale".into(), source: crate::source::subsonic::SOURCE.into(), location: "x".into(), codec: "FLAC".into(), title: "Far".into(), duration: 60., ..Track::default() };
    b.engine.send(Command::Choose(list, 0)).unwrap();
    b.until(8., |s| s.playing);
    // The next song is made ready ahead of time, and breaks off.
    let start = Instant::now();
    while refused.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed().as_secs() < 40, "the next song was not asked for");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(1500));
    // The service would answer by now.
    stale.store(false, Ordering::SeqCst);
    b.engine.send(Command::Next).unwrap();
    b.until(8., |s| s.playing && s.position > 0.5 && s.queue.current == Some(1) && s.status.is_empty());
    crate::source::subsonic::sign_out();
}

/// Whatever a device says, it costs that device and nothing else.
#[test]
fn a_device_may_say_anything() {
    use super::{cast, dlna, net};
    fn part(name: &str) -> Vec<u8> {
        name.split('.').flat_map(|p| std::iter::once(p.len() as u8).chain(p.bytes())).chain([0]).collect()
    }
    let record = |kind: u16, data: &[u8]| [&part("Speaker._googlecast._tcp.local")[..], &kind.to_be_bytes(), &[0, 1, 0, 0, 0, 9], &(data.len() as u16).to_be_bytes(), data].concat();
    let txt: Vec<u8> = ["id=ab", "fn=Kitchen", "md=Mini", "ca=5"].iter().flat_map(|s| std::iter::once(s.len() as u8).chain(s.bytes())).collect();
    let answer = [&[0, 0, 0x84, 0, 0, 0, 0, 3, 0, 0, 0, 0][..], &record(16, &txt), &record(33, &[0, 0, 0, 0, 0x1f, 0x49, 0xc0, 12]), &record(1, &[192, 168, 1, 9])].concat();
    assert_eq!(net::told(&answer).unwrap().name, "Kitchen");
    crate::outside::broken::all("a Cast answer", 10_000, &[&answer], |b| drop(net::told(b)));
    let said = cast::Message { from: "a".into(), to: "b".into(), about: cast::MEDIA.into(), text: "{\"type\":\"PING\"}".into() }.write();
    let twice = said.repeat(2);
    crate::outside::broken::all("a Cast message", 10_000, &[&said, &twice], |b| drop(cast::messages(&mut b.to_vec())));
    let xml = b"HTTP/1.1 200 OK\r\nLOCATION: http://192.168.1.4:80/d.xml\r\n\r\n<root><URLBase>http://x/</URLBase><s:service a='b'><serviceType>urn:x:AVTransport:1</serviceType><controlURL>/c</controlURL></s:service><service/><RelTime>0:01:02.500</RelTime></root>";
    crate::outside::broken::all("a DLNA answer", 10_000, &[xml], |b| {
        let text = String::from_utf8_lossy(b);
        let _ = (net::header(&text, "location"), net::tag(&text, "URLBase").map(net::unescape));
        assert!(net::tags(&text, "service").count() <= text.len());
        if let Some(s) = net::tag(&text, "RelTime").and_then(dlna::seconds) {
            let _ = Duration::from_secs_f64(s);
        }
    });
    // Many beginnings and no end: each is looked for to the end of the text, once.
    let many = "<service>".repeat(50_000);
    let start = Instant::now();
    assert_eq!(net::tags(&many, "service").count(), 0);
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
}
