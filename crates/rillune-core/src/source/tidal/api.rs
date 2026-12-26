//! Asking TIDAL's official interface (`openapi.tidal.com/v2`), and saying in words what went
//! wrong. Every question Rillune asks TIDAL's catalogue or its `trackManifests` goes through
//! `ask`; signing in and renewing ask `auth.tidal.com` (see `auth`).

use super::auth::{Account, renewed_after};
use anyhow::Result;
use serde_json::Value;
use std::borrow::Cow;

const API: &str = "https://openapi.tidal.com/v2";
const TOKEN: &str = "https://auth.tidal.com/v1/oauth2/token";

/// Rillune says who it is to TIDAL: its own name, and never a browser's.
const AGENT: &str = concat!("Rillune/", env!("CARGO_PKG_VERSION"));

pub(super) fn line() -> &'static reqwest::blocking::Client {
    static CLIENT: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        crate::source::http::builder()
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_secs(15))
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .user_agent(AGENT)
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

/// Where the interface is. The tests stand in for TIDAL on this computer, each on a thread of
/// its own; the app itself has no way to be pointed elsewhere.
fn api() -> Cow<'static, str> {
    #[cfg(test)]
    if let Some(at) = fake::at() {
        return at.into();
    }
    API.into()
}
/// Where a sign-in is given and renewed.
pub(super) fn token() -> Cow<'static, str> {
    #[cfg(test)]
    if let Some(at) = fake::at() {
        return format!("{at}/token").into();
    }
    TOKEN.into()
}

/// TIDAL could not be reached at all, in the listener's words.
pub(super) fn unreached(e: reqwest::Error) -> anyhow::Error {
    if e.is_timeout() {
        anyhow::anyhow!("TIDAL took too long to answer. Check the connection and try again.")
    } else {
        anyhow::anyhow!("TIDAL could not be reached. Check the connection and try again.")
    }
}

/// What TIDAL said when it did not give what was asked, in the listener's words, with the
/// status it came with, for whoever needs to tell one from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub status: u16,
}
impl Refused {
    pub(super) fn of(status: u16) -> Self {
        Self { status }
    }
    pub fn words(self) -> &'static str {
        match self.status {
            401 => "TIDAL asks you to sign in again.",
            403 => "Your TIDAL plan does not include this.",
            404 => "TIDAL does not have that here.",
            429 => "TIDAL asks Rillune to wait a moment. Try again shortly.",
            500.. => "TIDAL is having trouble just now. Try again in a moment.",
            _ => "TIDAL could not answer that just now.",
        }
    }
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}
impl std::error::Error for Refused {}

/// One question to TIDAL's interface. `renewing`: whether an access token TIDAL turns away is
/// renewed and the question asked once more, which is what a sign-in taken back or run out
/// early needs; a refused renewal signs the listener out and says so.
pub(super) fn ask(account: &Account, path: &str, query: &[(&str, &str)], renewing: bool) -> Result<Value> {
    let api = api();
    // The address of a next page comes from TIDAL, as a path or whole; it is only ever asked
    // of the interface itself, because the listener's token goes with it.
    let path = path.strip_prefix(api.as_ref()).unwrap_or(path);
    anyhow::ensure!(path.starts_with('/'), "TIDAL's answer could not be read.");
    let mut u = url::Url::parse(&format!("{api}{path}"))?;
    {
        let mut q = u.query_pairs_mut();
        // An empty value is left out: TIDAL reads "include=" as asking for nothing by name.
        for (k, v) in query.iter().filter(|(_, v)| !v.is_empty()) {
            q.append_pair(k, v);
        }
        // The address of a next page already says the country.
        if !account.country.is_empty() && !path.contains("countryCode=") {
            q.append_pair("countryCode", &account.country);
        }
    }
    let mut access = account.access.clone();
    let (mut tries, mut renewed) = (0, !renewing);
    let answer = loop {
        let answer = line().get(u.clone()).bearer_auth(&access).header("Accept", "application/vnd.api+json").send().map_err(unreached)?;
        let status = answer.status().as_u16();
        // TIDAL counts how often an app asks: wait as long as it says, a few times.
        if status == 429 && tries < 4 {
            tries += 1;
            let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<f64>().ok()).unwrap_or(f64::from(tries)).clamp(0.5, 8.);
            std::thread::sleep(crate::outside::duration(wait));
            continue;
        }
        if status == 401 && !renewed {
            renewed = true;
            if let Some(again) = renewed_after(&account.home(), &access) {
                access = again?.access;
                continue;
            }
        }
        break answer;
    };
    let status = answer.status().as_u16();
    if !answer.status().is_success() {
        return Err(Refused::of(status).into());
    }
    read(answer)
}

/// What TIDAL answered, no longer than an answer is.
pub(super) fn read(answer: reqwest::blocking::Response) -> Result<Value> {
    let bytes = crate::source::http::body(answer, 16 * 1024 * 1024).unwrap_or_default();
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("TIDAL's answer could not be read."))
}

/// A stand-in for TIDAL on this computer: it answers what it was told to, in order, and keeps
/// what it was asked. Only for the tests.
#[cfg(test)]
pub(crate) mod fake {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    thread_local! {
        static AT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }
    pub(super) fn at() -> Option<String> {
        AT.with(|a| a.borrow().clone())
    }

    #[derive(Clone)]
    pub struct Answer {
        pub status: u16,
        pub body: Vec<u8>,
    }
    pub fn json(status: u16, body: serde_json::Value) -> Answer {
        Answer { status, body: body.to_string().into_bytes() }
    }

    pub struct Tidal {
        /// Where it answers: `http://127.0.0.1:` and a port of its own.
        pub address: String,
        asked: Arc<Mutex<Vec<String>>>,
    }
    impl Tidal {
        /// Stands in for TIDAL on this thread until it is dropped. `answer` is given the first
        /// line of what is asked ("GET /tracks/1?… HTTP/1.1") and how many came before it.
        pub fn new(answer: impl Fn(&str, usize) -> Answer + Send + 'static) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            let asked = Arc::new(Mutex::new(Vec::new()));
            let kept = asked.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let mut read = BufReader::new(stream.try_clone().unwrap());
                    let (mut whole, mut length) = (String::new(), 0);
                    loop {
                        let mut line = String::new();
                        if read.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap_or(0);
                        }
                        whole.push_str(&line);
                    }
                    let mut body = vec![0; length];
                    let _ = read.read_exact(&mut body);
                    whole.push_str(&String::from_utf8_lossy(&body));
                    let first = whole.lines().next().unwrap_or_default().to_owned();
                    let n = {
                        let mut kept = kept.lock().unwrap();
                        kept.push(whole);
                        kept.len() - 1
                    };
                    let a = answer(&first, n);
                    let _ = write!(stream, "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", a.status, a.body.len());
                    let _ = stream.write_all(&a.body);
                }
            });
            AT.with(|a| *a.borrow_mut() = Some(address.clone()));
            Self { address, asked }
        }
        /// All that was asked so far, whole.
        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }
    impl Drop for Tidal {
        fn drop(&mut self) {
            AT.with(|a| *a.borrow_mut() = None);
        }
    }
}
