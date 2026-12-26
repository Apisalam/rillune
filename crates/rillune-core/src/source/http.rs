//! One HTTP client for every catalogue call, so connections are kept alive and
//! reused instead of each request paying for its own TLS handshake.

use anyhow::{Context, Result};
use std::{
    io::Read,
    sync::OnceLock,
    time::{Duration, Instant},
};

/// The browser Google is told it is talking to for page and catalogue requests.
pub const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

/// A client to build on. On Android the system's own verifier needs a Java side the
/// core does not have, so the roots browsers trust come with the app.
pub fn builder() -> reqwest::blocking::ClientBuilder {
    let builder = reqwest::blocking::Client::builder();
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(
        webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().filter_map(|c| reqwest::Certificate::from_der(c).ok()),
    );
    builder
}

pub fn client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        crate::source::http::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .user_agent(BROWSER)
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

/// A client for media byte ranges: a longer read window, since a slow network may
/// take a while to deliver a whole chunk, and no overall deadline beyond it.
pub fn media() -> &'static reqwest::blocking::Client {
    static MEDIA: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    MEDIA.get_or_init(|| {
        crate::source::http::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(45))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

/// Reads a response body up to `limit` bytes, refusing anything larger, so a
/// misbehaving server cannot make the app hold an unbounded amount of memory. Nor its time:
/// the client only waits so long for each piece, and a server may send one letter at a time.
pub fn body(response: reqwest::blocking::Response, limit: usize) -> Result<Vec<u8>> {
    slowly(response, limit, Duration::from_secs(30))
}
/// `patience` is what the first bytes may take. What keeps coming at eight kilobytes a second
/// gets longer: a song may come whole this way.
pub(crate) fn slowly(response: impl Read, limit: usize, patience: Duration) -> Result<Vec<u8>> {
    let mut response = response.take(limit as u64 + 1);
    let began = Instant::now();
    let mut bytes = Vec::new();
    let mut piece = [0; 16 * 1024];
    loop {
        match response.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&piece[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e).context("The connection closed before the answer arrived"),
        }
        let may = patience + Duration::from_secs(bytes.len() as u64 / 8192);
        anyhow::ensure!(began.elapsed() < may, "The service took too long to answer. Check the connection and try again.");
    }
    anyhow::ensure!(bytes.len() <= limit, "The service answered with too much data");
    Ok(bytes)
}

/// What a failed request means to a listener.
pub fn explain(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "The service took too long to answer. Check the connection and try again.".into()
    } else if error.is_connect() {
        "Nothing answered on the internet. Check the connection and try again.".into()
    } else if let Some(status) = error.status() {
        words(status.as_u16())
    } else if round_in_circles(error) {
        "The service sends Rillune from one address to the next and never answers. Try again later.".into()
    } else if error.is_body() || error.is_decode() || error.is_request() {
        "The connection closed before the answer arrived. Try again.".into()
    } else {
        // Without the address: a music server's carries its sign-in.
        let text = error.to_string();
        crate::secret::clean(&format!("The request failed: {}", text.split(" for url").next().unwrap_or_default()))
    }
}

/// It is wrapped into the error of the request that ended so.
fn round_in_circles(error: &reqwest::Error) -> bool {
    std::iter::successors(Some(error as &dyn std::error::Error), |e| e.source()).any(|e| e.to_string().contains("too many redirects"))
}

/// What a status other than success means to a listener.
pub fn words(status: u16) -> String {
    match status {
        401 | 403 => "The service refused the request.".into(),
        404 => "The service no longer has that.".into(),
        429 => "The service asked Rillune to slow down. Try again in a minute.".into(),
        500..=599 => "The service is having trouble right now. Try again shortly.".into(),
        code => format!("The service answered with an error ({code})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
    };

    /// A server on this computer that answers every request as `answer` does.
    fn server(answer: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let answer = std::sync::Arc::new(answer);
        std::thread::spawn(move || {
            for mut socket in listener.incoming().flatten() {
                let answer = answer.clone();
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(socket.try_clone().unwrap()).lines().map_while(Result::ok);
                    let first = lines.next().unwrap_or_default();
                    while lines.next().is_some_and(|l| !l.is_empty()) {}
                    answer(first.split([' ', '?']).nth(1).unwrap_or_default(), &mut socket);
                });
            }
        });
        base
    }

    #[test]
    fn a_server_that_never_ends_is_left() {
        let base = server(|path, socket| {
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            // One letter at a time, or as much as fits, for as long as somebody listens.
            let piece = if path == "/slow" { vec![b'x'] } else { vec![b'x'; 64 * 1024] };
            for _ in 0..100_000 {
                if socket.write_all(&piece).is_err() {
                    break;
                }
                if path == "/slow" {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        let start = Instant::now();
        let get = |path: &str| client().get(format!("{base}{path}")).send().unwrap();
        assert!(slowly(get("/slow"), 1 << 20, Duration::from_millis(600)).unwrap_err().to_string().contains("took too long"));
        assert!(body(get("/much"), 1 << 20).unwrap_err().to_string().contains("too much data"));
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    }

    #[test]
    fn what_went_wrong_is_one_plain_sentence() {
        let base = server(|path, socket| {
            let _ = match path {
                "/round" => socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: /round?token=secret123\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                "/short" => socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\nbegun"),
                "/none" => socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                _ => Ok(()),
            };
        });
        let plain = |words: String| {
            assert!(words.ends_with('.') && !words.contains("http") && !words.contains("secret") && !words.contains("127.0"), "{words}");
            words
        };
        let say = |path: &str| plain(explain(&client().get(format!("{base}{path}?token=secret123")).send().and_then(|r| r.error_for_status()).unwrap_err()));
        assert!(say("/round").contains("from one address to the next"));
        say("/closed");
        let short = client().get(format!("{base}/short")).send().unwrap();
        assert!(body(short, 100_000).unwrap_err().to_string().contains("closed before"));
        assert!(body(client().get(format!("{base}/none")).send().unwrap(), 10).unwrap().is_empty());
        let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(plain(explain(&client().get(format!("http://{nobody}/")).send().unwrap_err())).contains("Nothing answered"));
    }
}
