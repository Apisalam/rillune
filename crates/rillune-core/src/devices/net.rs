//! Finding devices on the local network: SSDP for DLNA, multicast DNS for Cast.
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

/// The address of this computer that a device at another one can reach.
pub(super) fn toward(device: IpAddr) -> Option<IpAddr> {
    let s = UdpSocket::bind(if device.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    s.connect((device, 9)).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}
/// The addresses of this computer on the networks it is part of.
fn own() -> Vec<Ipv4Addr> {
    let mut all = Vec::new();
    let mut add = |ip: Ipv4Addr| {
        if !ip.is_loopback() && !ip.is_unspecified() && !all.contains(&ip) {
            all.push(ip);
        }
    };
    // The way out, and whatever the computer's own name stands for.
    for target in [Ipv4Addr::new(192, 168, 0, 1), Ipv4Addr::new(239, 255, 255, 250), Ipv4Addr::new(10, 0, 0, 1)] {
        if let Some(IpAddr::V4(ip)) = toward(IpAddr::V4(target)) {
            add(ip);
        }
    }
    let name = std::env::var("COMPUTERNAME").or_else(|_| std::fs::read_to_string("/etc/hostname")).unwrap_or_default();
    if !name.trim().is_empty()
        && let Ok(found) = (name.trim(), 0).to_socket_addrs()
    {
        for a in found {
            if let SocketAddr::V4(a) = a {
                add(*a.ip());
            }
        }
    }
    all.truncate(8);
    all
}
/// Only what is on the local network is ever spoken to.
pub(super) fn near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_link_local() || v.is_loopback(),
        IpAddr::V6(v) => v.is_loopback() || v.is_unicast_link_local() || v.is_unique_local(),
    }
}

/// Say something to everyone, and hand on every answer until the time is over.
pub(super) fn ask(sockets: &[UdpSocket], to: SocketAddr, words: &[Vec<u8>], time: Duration, mut heard: impl FnMut(&[u8], SocketAddr)) {
    let began = Instant::now();
    let mut said = 0;
    let mut buffer = vec![0u8; 16 * 1024];
    for s in sockets {
        let _ = s.set_nonblocking(true);
        let _ = s.set_multicast_ttl_v4(2);
    }
    while began.elapsed() < time {
        // Three times, since nothing promises that a datagram arrives.
        if said < 3 && began.elapsed() >= Duration::from_millis(700) * said {
            said += 1;
            for s in sockets {
                for w in words {
                    let _ = s.send_to(w, to);
                }
            }
        }
        let mut quiet = true;
        for s in sockets {
            while let Ok((n, from)) = s.recv_from(&mut buffer) {
                quiet = false;
                heard(&buffer[..n], from);
                if began.elapsed() >= time {
                    return;
                }
            }
        }
        if quiet {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}
/// What is asked through: every network of this computer, or the one a test names.
pub(super) fn sockets(to: Option<SocketAddr>) -> Vec<UdpSocket> {
    match to {
        Some(_) => UdpSocket::bind("127.0.0.1:0").into_iter().collect(),
        None => own().into_iter().filter_map(|ip| UdpSocket::bind((ip, 0)).ok()).collect(),
    }
}

/// What an answer to a search says under a name.
pub(super) fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
}
pub(super) fn search(target: &str) -> Vec<u8> {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {target}\r\n\r\n").into_bytes()
}

/// A question in multicast DNS for a kind of service, to be answered to whoever asks.
pub(super) fn question(service: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in service.split('.') {
        let part = &part.as_bytes()[..part.len().min(63)];
        q.push(part.len() as u8);
        q.extend_from_slice(part);
    }
    q.extend_from_slice(&[0, 0, 12, 0x80, 1]);
    q
}
/// What a Cast device says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Told {
    pub id: String,
    pub name: String,
    pub model: String,
    pub port: u16,
    pub ip: Option<Ipv4Addr>,
    pub video: bool,
}
/// A name in an answer, and where it ends. Names may point back at others.
fn name(bytes: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut out, mut end, mut jumps) = (String::new(), None, 0);
    loop {
        let n = *bytes.get(at)? as usize;
        if n & 0xc0 == 0xc0 {
            let to = (n & 0x3f) << 8 | *bytes.get(at + 1)? as usize;
            end.get_or_insert(at + 2);
            jumps += 1;
            if jumps > 16 || to >= bytes.len() {
                return None;
            }
            at = to;
        } else if n == 0 {
            return Some((out, end.unwrap_or(at + 1)));
        } else {
            let part = bytes.get(at + 1..at + 1 + n)?;
            if out.len() + n > 255 {
                return None;
            }
            if !out.is_empty() {
                out.push('.');
            }
            out.push_str(&String::from_utf8_lossy(part));
            at += 1 + n;
        }
    }
}
pub(super) fn told(bytes: &[u8]) -> Option<Told> {
    let two = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    if two(2)? & 0x8000 == 0 {
        return None;
    }
    let questions = two(4)?.min(32);
    let records = (u32::from(two(6)?) + u32::from(two(8)?) + u32::from(two(10)?)).min(128);
    let mut at = 12;
    for _ in 0..questions {
        at = name(bytes, at)?.1 + 4;
    }
    let mut t = Told::default();
    let mut cast = false;
    for _ in 0..records {
        let Some((owner, next)) = name(bytes, at) else { break };
        let (Some(kind), Some(length)) = (two(next), two(next + 8)) else { break };
        let data = next + 10;
        let end = data + length as usize;
        if end > bytes.len() {
            break;
        }
        cast |= owner.to_ascii_lowercase().ends_with("_googlecast._tcp.local");
        match kind {
            33 if length >= 6 => t.port = two(data + 4)?,
            1 if length == 4 && t.ip.is_none() => t.ip = Some(Ipv4Addr::new(bytes[data], bytes[data + 1], bytes[data + 2], bytes[data + 3])),
            16 => {
                let mut p = data;
                while p < end {
                    let n = bytes[p] as usize;
                    let Some(entry) = bytes.get(p + 1..(p + 1 + n).min(end)) else { break };
                    let entry = String::from_utf8_lossy(entry);
                    match entry.split_once('=') {
                        Some(("id", v)) => t.id = v.into(),
                        Some(("fn", v)) => t.name = v.into(),
                        Some(("md", v)) => t.model = v.into(),
                        Some(("ca", v)) => t.video = v.parse::<u32>().is_ok_and(|n| n & 1 == 1),
                        _ => {}
                    }
                    p += 1 + n;
                }
            }
            _ => {}
        }
        at = end;
    }
    (cast && !t.name.is_empty() && t.port > 0).then_some(t)
}

/// What stands between a tag and its end, where it first stands. Prefixes do not count.
pub(super) fn tag<'a>(xml: &'a str, want: &'a str) -> Option<&'a str> {
    tags(xml, want).next()
}
pub(super) fn tags<'a>(xml: &'a str, want: &'a str) -> impl Iterator<Item = &'a str> {
    let mut rest = xml;
    std::iter::from_fn(move || {
        loop {
            let open = rest.find('<')?;
            let after = &rest[open + 1..];
            let close = after.find('>')?;
            let head = &after[..close];
            rest = &after[close + 1..];
            let full = head.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default();
            if head.starts_with(['/', '?', '!']) || full.rsplit(':').next() != Some(want) {
                continue;
            }
            if head.ends_with('/') {
                return Some("");
            }
            let mut from = 0;
            while let Some(i) = rest[from..].find("</") {
                let i = from + i;
                let end = rest[i + 2..].split('>').next().unwrap_or_default().trim();
                if end.rsplit(':').next() == Some(want) {
                    let inside = &rest[..i];
                    rest = &rest[i + 2..];
                    return Some(inside);
                }
                from = i + 2;
            }
            return None;
        }
    })
}
pub(super) fn escape(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).fold(String::new(), |mut out, c| {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
        out
    })
}
pub(super) fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}
