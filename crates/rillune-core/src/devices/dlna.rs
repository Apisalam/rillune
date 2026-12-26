//! DLNA: televisions, speakers and receivers that are told what to play by short letters
//! in XML.
use super::{About, Device, Format, Looks, Phase, Receiver, Status, Way, net};
use anyhow::{Result, ensure};
use std::{net::SocketAddr, time::Duration};

const RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
/// Where a renderer takes its orders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doors {
    transport: String,
    transport_kind: String,
    sound: String,
    sound_kind: String,
    sound_about: String,
    connection: String,
    connection_kind: String,
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .connect_timeout(Duration::from_secs(3))
        .build()?)
}
fn text(r: reqwest::blocking::Response) -> Result<String> {
    // One that says a letter at a time does not hold up the others, nor the search.
    let out = crate::source::http::slowly(r, 512 * 1024, Duration::from_secs(6))?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// The devices that answer, one after the other as they do.
pub(super) fn look(to: Option<SocketAddr>, time: Duration, found: &(dyn Fn(Device) + Sync)) {
    let everyone = to.unwrap_or_else(|| SocketAddr::from(([239, 255, 255, 250], 1900)));
    let words = [net::search(RENDERER), net::search("urn:schemas-upnp-org:service:AVTransport:1")];
    let mut seen: Vec<String> = Vec::new();
    std::thread::scope(|all| {
        net::ask(&net::sockets(to), everyone, &words, time, |bytes, from| {
            let answer = String::from_utf8_lossy(bytes);
            if let Some(at) = net::header(&answer, "location").filter(|l| l.len() < 400)
                && net::near(from.ip())
                && seen.len() < 64
                && !seen.iter().any(|s| s == at)
            {
                let at = at.to_owned();
                seen.push(at.clone());
                all.spawn(move || {
                    if let Ok(d) = describe(&at, from) {
                        found(d);
                    }
                });
            }
        });
    });
}
/// What a renderer says it is. What it names has to be the device that answered.
fn describe(location: &str, from: SocketAddr) -> Result<Device> {
    let base = url::Url::parse(location)?;
    let same = |u: &url::Url| u.scheme() == "http" && u.host_str().and_then(|h| h.parse::<std::net::IpAddr>().ok()) == Some(from.ip());
    ensure!(same(&base), "It answers for someone else.");
    let xml = text(client()?.get(base.clone()).send()?.error_for_status()?)?;
    let base = net::tag(&xml, "URLBase").and_then(|b| url::Url::parse(b.trim()).ok()).filter(|b| same(b)).unwrap_or(base);
    let mut doors = Doors::default();
    for service in net::tags(&xml, "service") {
        let kind = net::tag(service, "serviceType").unwrap_or_default().trim().to_owned();
        let reach = |t: &str| {
            let place = net::tags(service, t).next()?;
            base.join(&net::unescape(place.trim())).ok().filter(same).map(String::from)
        };
        let reach = |t: &str| reach(t).unwrap_or_default();
        if kind.contains(":AVTransport:") {
            (doors.transport, doors.transport_kind) = (reach("controlURL"), kind);
        } else if kind.contains(":RenderingControl:") {
            (doors.sound, doors.sound_about, doors.sound_kind) = (reach("controlURL"), reach("SCPDURL"), kind);
        } else if kind.contains(":ConnectionManager:") {
            (doors.connection, doors.connection_kind) = (reach("controlURL"), kind);
        }
    }
    ensure!(!doors.transport.is_empty(), "It plays nothing.");
    let said = |t: &'static str| net::tag(&xml, t).map(|s| net::unescape(s.trim())).unwrap_or_default();
    let (name, model, id) = (said("friendlyName"), said("modelName"), said("UDN"));
    ensure!(!id.is_empty(), "It has no name of its own.");
    let words = format!("{name} {model} {} {}", said("manufacturer"), said("modelDescription")).to_lowercase();
    let tv = words.split(|c: char| !c.is_alphanumeric()).any(|w| w.ends_with("tv") || matches!(w, "television" | "bravia" | "webos" | "projector" | "fernseher"));
    Ok(Device {
        id,
        name: if name.is_empty() { from.ip().to_string() } else { name.chars().take(60).collect() },
        model: model.chars().take(60).collect(),
        address: SocketAddr::new(from.ip(), base.port_or_known_default().unwrap_or(80)),
        looks: if tv { Looks::Tv } else { Looks::Speaker },
        way: Way::Dlna(doors),
    })
}

pub(super) struct Renderer {
    client: reqwest::blocking::Client,
    doors: Doors,
    loudest: f32,
}
impl Renderer {
    pub fn open(doors: &Doors) -> Result<(Self, Vec<Format>)> {
        let mut r = Self { client: client()?, doors: doors.clone(), loudest: 100. };
        // It has to be there before it is said to be.
        r.transport("GetTransportInfo", "")?;
        let takes = r.order(&doors.connection, &doors.connection_kind, "GetProtocolInfo", "").ok().and_then(|x| net::tag(&x, "Sink").map(str::to_lowercase)).unwrap_or_default();
        let mut formats = Vec::new();
        let known: [(&[&str], Format); 3] = [
            (&["audio/flac", "audio/x-flac"], Format::Flac),
            (&["audio/wav", "audio/x-wav", "audio/wave"], Format::Wav),
            (&["audio/mpeg", "audio/mp3", "audio/x-mpeg"], Format::Mp3),
        ];
        for (words, format) in known {
            if words.iter().any(|w| takes.contains(w)) {
                formats.push(format);
            }
        }
        // What it does not mention is still tried, last.
        for f in [Format::Mp3, Format::Wav, Format::Flac] {
            if !formats.contains(&f) {
                formats.push(f);
            }
        }
        if !doors.sound_about.is_empty()
            && let Ok(about) = r.client.get(&doors.sound_about).send().map_err(anyhow::Error::from).and_then(text)
            && let Some(v) = net::tags(&about, "stateVariable").find(|v| net::tag(v, "name").map(str::trim) == Some("Volume"))
            && let Some(m) = net::tag(v, "maximum").and_then(|m| m.trim().parse::<f32>().ok())
            && (1. ..=10_000.).contains(&m)
        {
            r.loudest = m;
        }
        Ok((r, formats))
    }
    fn order(&self, door: &str, kind: &str, what: &str, inside: &str) -> Result<String> {
        ensure!(!door.is_empty(), "The device does not offer that.");
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{what} xmlns:u=\"{kind}\">{inside}</u:{what}></s:Body></s:Envelope>"
        );
        let r = self
            .client
            .post(door)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPACTION", format!("\"{kind}#{what}\""))
            .body(body)
            .send()?;
        let ok = r.status().is_success();
        let said = text(r)?;
        if !ok {
            let why = net::tag(&said, "errorDescription").map(|s| net::unescape(s.trim())).unwrap_or_default();
            anyhow::bail!(super::Refused(if why.is_empty() { "The device did not take that.".into() } else { why }));
        }
        Ok(said)
    }
    fn transport(&self, what: &str, inside: &str) -> Result<String> {
        self.order(&self.doors.transport, &self.doors.transport_kind, what, &format!("<InstanceID>0</InstanceID>{inside}"))
    }
    fn control(&self, what: &str, inside: &str) -> Result<String> {
        self.order(&self.doors.sound, &self.doors.sound_kind, what, &format!("<InstanceID>0</InstanceID><Channel>Master</Channel>{inside}"))
    }
}
impl Receiver for Renderer {
    fn load(&mut self, url: &str, format: Format, about: &About) -> Result<()> {
        // Some will not take a new song while the old one is on.
        let _ = self.transport("Stop", "");
        let cover = about.cover.as_deref().map(|c| format!("<upnp:albumArtURI>{}</upnp:albumArtURI>", net::escape(c))).unwrap_or_default();
        let card = format!(
            "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"><item id=\"0\" parentID=\"-1\" restricted=\"1\"><dc:title>{}</dc:title><dc:creator>{}</dc:creator><upnp:artist>{}</upnp:artist>{cover}<upnp:class>object.item.audioItem.musicTrack</upnp:class><res protocolInfo=\"http-get:*:{}:{}\">{}</res></item></DIDL-Lite>",
            net::escape(&about.title),
            net::escape(&about.artist),
            net::escape(&about.artist),
            format.mime(),
            format.features(),
            net::escape(url)
        );
        self.transport("SetAVTransportURI", &format!("<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>", net::escape(url), net::escape(&card)))?;
        self.transport("Play", "<Speed>1</Speed>").map(|_| ())
    }
    fn stop(&mut self) -> Result<()> {
        self.transport("Stop", "").map(|_| ())
    }
    fn volume(&mut self, volume: f32) -> Result<()> {
        self.control("SetVolume", &format!("<DesiredVolume>{}</DesiredVolume>", (volume.clamp(0., 1.) * self.loudest).round())).map(|_| ())
    }
    fn status(&mut self) -> Result<Status> {
        let state = self.transport("GetTransportInfo", "")?;
        let phase = match net::tag(&state, "CurrentTransportState").unwrap_or_default().trim() {
            "PLAYING" => Phase::Playing,
            "TRANSITIONING" => Phase::Starting,
            "PAUSED_PLAYBACK" => Phase::Paused,
            _ if net::tag(&state, "CurrentTransportStatus").is_some_and(|s| s.trim() == "ERROR_OCCURRED") => Phase::Failed,
            _ => Phase::Idle,
        };
        let position = self.transport("GetPositionInfo", "").ok().and_then(|x| seconds(net::tag(&x, "RelTime")?.trim()));
        let volume = self.control("GetVolume", "").ok().and_then(|x| net::tag(&x, "CurrentVolume")?.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).map(|v| (v / self.loudest).clamp(0., 1.));
        Ok(Status { phase, position, volume })
    }
    fn patience(&self) -> Duration {
        Duration::from_secs(1)
    }
}
/// "0:01:02.500" as seconds.
pub(super) fn seconds(s: &str) -> Option<f64> {
    let parts: Vec<f64> = s.split(':').map(|p| p.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.)).collect::<Option<_>>()?;
    (parts.len() == 3).then(|| crate::outside::seconds(parts[0] * 3600. + parts[1] * 60. + parts[2]))
}
