//! Google Cast: one connection, on which short messages go both ways.
use super::{About, Device, Format, Looks, Phase, Receiver, Refused, Status, Way, net};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

const SERVICE: &str = "_googlecast._tcp.local";
/// The player every receiver has.
pub(super) const PLAYER: &str = "CC1AD845";
pub(super) const CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
pub(super) const HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub(super) const RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
pub(super) const MEDIA: &str = "urn:x-cast:com.google.cast.media";
/// No message of a receiver is longer than this.
const MOST: usize = 64 * 1024;

pub(super) fn look(to: Option<SocketAddr>, time: Duration, found: &(dyn Fn(Device) + Sync)) {
    let everyone = to.unwrap_or_else(|| SocketAddr::from(([224, 0, 0, 251], 5353)));
    net::ask(&net::sockets(to), everyone, &[net::question(SERVICE)], time, |bytes, from| {
        if let Some(t) = net::told(bytes)
            && net::near(from.ip())
        {
            // A group answers with the address of the one that leads it.
            let ip = t.ip.map(std::net::IpAddr::V4).filter(|ip| net::near(*ip)).unwrap_or(from.ip());
            found(Device {
                id: format!("cast-{}", if t.id.is_empty() { &t.name } else { &t.id }),
                name: t.name.chars().take(60).collect(),
                model: t.model.chars().take(60).collect(),
                address: SocketAddr::new(ip, t.port),
                looks: if t.video { Looks::Tv } else { Looks::Speaker },
                way: Way::Cast,
            });
        }
    });
}

/// Receivers sign their own certificates, so there is nobody to ask whether one is right.
/// What is said here is which song to fetch, to a device on the local network.
#[derive(Debug)]
struct Anyone(Arc<rustls::crypto::CryptoProvider>);
impl rustls::client::danger::ServerCertVerifier for Anyone {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        s: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, s, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        s: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, s, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
pub(super) type Line = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;
fn connect(to: SocketAddr) -> Result<Line> {
    ensure!(net::near(to.ip()), "That is not on this network.");
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anyone(provider)))
        .with_no_client_auth();
    let socket = TcpStream::connect_timeout(&to, Duration::from_secs(4)).context("The device does not answer.")?;
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    socket.set_write_timeout(Some(Duration::from_secs(4)))?;
    let _ = socket.set_nodelay(true);
    let line = rustls::ClientConnection::new(Arc::new(config), rustls::pki_types::ServerName::IpAddress(to.ip().into()))?;
    Ok(rustls::StreamOwned::new(line, socket))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Message {
    pub from: String,
    pub to: String,
    pub about: String,
    pub text: String,
}
fn number(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}
fn read_number(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *bytes.get(*at)?;
        *at += 1;
        n |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Some(n);
        }
    }
    None
}
impl Message {
    pub fn write(&self) -> Vec<u8> {
        let mut body = vec![0x08, 0];
        for (key, s) in [(0x12, &self.from), (0x1a, &self.to), (0x22, &self.about)] {
            body.push(key);
            number(&mut body, s.len() as u64);
            body.extend_from_slice(s.as_bytes());
        }
        body.extend_from_slice(&[0x28, 0, 0x32]);
        number(&mut body, self.text.len() as u64);
        body.extend_from_slice(self.text.as_bytes());
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend(body);
        out
    }
    pub fn read(body: &[u8]) -> Option<Self> {
        let mut m = Self::default();
        let mut at = 0;
        while at < body.len() {
            let key = read_number(body, &mut at)?;
            match key & 7 {
                0 => {
                    read_number(body, &mut at)?;
                }
                2 => {
                    let n = usize::try_from(read_number(body, &mut at)?).ok()?;
                    let end = at.checked_add(n)?;
                    let s = String::from_utf8_lossy(body.get(at..end)?).into_owned();
                    at = end;
                    match key >> 3 {
                        2 => m.from = s,
                        3 => m.to = s,
                        4 => m.about = s,
                        6 => m.text = s,
                        _ => {}
                    }
                }
                _ => return None,
            }
        }
        Some(m)
    }
}
/// The whole messages at the front of what has come, taken from it.
pub(super) fn messages(came: &mut Vec<u8>) -> Result<Vec<Message>> {
    let mut all = Vec::new();
    while came.len() >= 4 {
        let n = u32::from_be_bytes([came[0], came[1], came[2], came[3]]) as usize;
        ensure!(n <= MOST, "The device said something that cannot be.");
        if came.len() < 4 + n {
            break;
        }
        all.extend(Message::read(&came[4..4 + n]));
        came.drain(..4 + n);
    }
    Ok(all)
}

pub(super) struct Cast {
    line: Line,
    came: Vec<u8>,
    number: u64,
    /// The player on the receiver, and what it plays.
    player: String,
    session: String,
    media: Option<u64>,
    heard: Instant,
    beat: Instant,
    last: Status,
    refused: Option<&'static str>,
    /// Our player was there, and then it was not.
    taken: bool,
}
impl Cast {
    pub fn open(to: SocketAddr) -> Result<(Self, Vec<Format>)> {
        let mut c = Self {
            line: connect(to)?,
            came: Vec::new(),
            number: 0,
            player: String::new(),
            session: String::new(),
            media: None,
            heard: Instant::now(),
            beat: Instant::now(),
            last: Status { phase: Phase::Idle, position: None, volume: None },
            refused: None,
            taken: false,
        };
        c.say("receiver-0", CONNECTION, &json!({"type": "CONNECT"}))?;
        c.ask("receiver-0", RECEIVER, json!({"type": "GET_STATUS"}))?;
        let until = Instant::now() + Duration::from_secs(5);
        while c.last.volume.is_none() && Instant::now() < until {
            c.listen()?;
        }
        ensure!(c.last.volume.is_some(), "The device does not answer.");
        Ok((c, vec![Format::Flac, Format::Mp3, Format::Wav]))
    }
    fn say(&mut self, to: &str, about: &str, what: &Value) -> Result<()> {
        let m = Message { from: "sender-0".into(), to: to.into(), about: about.into(), text: what.to_string() };
        self.line.write_all(&m.write())?;
        self.line.flush()?;
        Ok(())
    }
    fn ask(&mut self, to: &str, about: &str, mut what: Value) -> Result<()> {
        self.number += 1;
        what["requestId"] = json!(self.number);
        self.say(to, about, &what)
    }
    /// Read what has come, for a moment, and answer what wants an answer.
    fn listen(&mut self) -> Result<()> {
        let mut buffer = [0u8; 8 * 1024];
        match self.line.read(&mut buffer) {
            Ok(0) => bail!("The device has gone."),
            Ok(n) => {
                self.came.extend_from_slice(&buffer[..n]);
                self.heard = Instant::now();
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(e.into()),
        }
        for m in messages(&mut self.came)? {
            self.take(&m)?;
        }
        if self.beat.elapsed() > Duration::from_secs(4) {
            self.beat = Instant::now();
            self.say("receiver-0", HEARTBEAT, &json!({"type": "PING"}))?;
        }
        ensure!(self.heard.elapsed() < Duration::from_secs(12), "The device stopped answering.");
        Ok(())
    }
    fn lose(&mut self) {
        self.player.clear();
        self.media = None;
        self.last.phase = Phase::Idle;
        self.taken = true;
    }
    fn take(&mut self, m: &Message) -> Result<()> {
        let Ok(v) = serde_json::from_str::<Value>(&m.text) else { return Ok(()) };
        match (m.about.as_str(), v["type"].as_str().unwrap_or_default()) {
            (HEARTBEAT, "PING") => self.say(&m.from, HEARTBEAT, &json!({"type": "PONG"}))?,
            (CONNECTION, "CLOSE") if m.from == self.player && !self.player.is_empty() => self.lose(),
            (RECEIVER, "RECEIVER_STATUS") => {
                let status = &v["status"];
                if let Some(level) = status["volume"]["level"].as_f64() {
                    self.last.volume = Some(if status["volume"]["muted"] == json!(true) { 0. } else { (level as f32).clamp(0., 1.) });
                }
                // The player of somebody else may be running: what is ours is the one we started.
                let ours = status["applications"].as_array().and_then(|a| a.iter().find(|a| a["appId"] == json!(PLAYER)));
                match ours {
                    Some(a) => {
                        let to = a["transportId"].as_str().unwrap_or_default().to_owned();
                        if !self.player.is_empty() && self.player != to {
                            self.lose();
                        } else if !to.is_empty() && self.player.is_empty() && self.refused == Some("starting") {
                            self.session = a["sessionId"].as_str().unwrap_or_default().to_owned();
                            self.player.clone_from(&to);
                            self.say(&to, CONNECTION, &json!({"type": "CONNECT"}))?;
                        }
                    }
                    // Something else has taken the receiver.
                    None if !self.player.is_empty() => self.lose(),
                    None => {}
                }
            }
            (RECEIVER, "LAUNCH_ERROR") => self.refused = Some("The device would not start its player."),
            (MEDIA, "MEDIA_STATUS") => {
                if let Some(s) = v["status"].as_array().and_then(|a| a.first()) {
                    self.media = s["mediaSessionId"].as_u64().or(self.media);
                    self.last.position = s["currentTime"].as_f64().map(crate::outside::seconds).or(self.last.position);
                    self.last.phase = match s["playerState"].as_str().unwrap_or_default() {
                        "PLAYING" => Phase::Playing,
                        "PAUSED" => Phase::Paused,
                        "BUFFERING" | "LOADING" => Phase::Starting,
                        _ if s["idleReason"] == json!("ERROR") => Phase::Failed,
                        _ => Phase::Idle,
                    };
                }
            }
            (MEDIA, "LOAD_FAILED" | "INVALID_REQUEST") => self.last.phase = Phase::Failed,
            _ => {}
        }
        Ok(())
    }
}
impl Receiver for Cast {
    fn load(&mut self, url: &str, format: Format, about: &About) -> Result<()> {
        self.taken = false;
        if self.player.is_empty() {
            self.refused = Some("starting");
            self.ask("receiver-0", RECEIVER, json!({"type": "LAUNCH", "appId": PLAYER}))?;
            let until = Instant::now() + Duration::from_secs(12);
            while self.player.is_empty() && self.refused == Some("starting") && Instant::now() < until {
                self.listen()?;
            }
            let why = self.refused.take();
            if self.player.is_empty() {
                bail!(Refused(why.filter(|w| *w != "starting").unwrap_or("The device did not start its player.").into()));
            }
        }
        let images: Vec<Value> = about.cover.iter().map(|c| json!({"url": c})).collect();
        self.media = None;
        (self.last.phase, self.last.position) = (Phase::Starting, None);
        let to = self.player.clone();
        let load = json!({"type": "LOAD", "sessionId": self.session, "autoplay": true, "media": {
            "contentId": url, "contentType": format.mime(), "streamType": "LIVE",
            "metadata": {"metadataType": 3, "title": about.title, "artist": about.artist, "images": images}}});
        self.ask(&to, MEDIA, load)
    }
    fn stop(&mut self) -> Result<()> {
        if let Some(media) = self.media.take()
            && !self.player.is_empty()
        {
            let to = self.player.clone();
            self.ask(&to, MEDIA, json!({"type": "STOP", "mediaSessionId": media}))?;
        }
        Ok(())
    }
    fn volume(&mut self, volume: f32) -> Result<()> {
        self.ask("receiver-0", RECEIVER, json!({"type": "SET_VOLUME", "volume": {"level": volume.clamp(0., 1.), "muted": false}}))
    }
    fn status(&mut self) -> Result<Status> {
        if !self.player.is_empty() && self.media.is_some() {
            let to = self.player.clone();
            self.ask(&to, MEDIA, json!({"type": "GET_STATUS"}))?;
        }
        self.listen()?;
        Ok(self.last.clone())
    }
    fn taken(&self) -> bool {
        self.taken
    }
    fn leave(&mut self) {
        if !self.session.is_empty() && !self.player.is_empty() {
            let session = self.session.clone();
            let _ = self.ask("receiver-0", RECEIVER, json!({"type": "STOP", "sessionId": session}));
        }
        let _ = self.say("receiver-0", CONNECTION, &json!({"type": "CLOSE"}));
        self.line.conn.send_close_notify();
        let _ = self.line.flush();
    }
    fn patience(&self) -> Duration {
        Duration::from_millis(500)
    }
}
