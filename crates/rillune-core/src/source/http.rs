//! One HTTP client for every catalogue call, so connections are kept alive and
//! reused instead of each request paying for its own TLS handshake.

use anyhow::{Context, Result};
use std::{io::Read, sync::OnceLock, time::Duration};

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
/// misbehaving server cannot make the app hold an unbounded amount of memory.
pub fn body(response: reqwest::blocking::Response, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    response
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .context("The connection closed before the answer arrived")?;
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
        match status.as_u16() {
            401 | 403 => "The service refused the request.".into(),
            404 => "The service no longer has that.".into(),
            429 => "The service asked Rillune to slow down. Try again in a minute.".into(),
            500..=599 => "The service is having trouble right now. Try again shortly.".into(),
            code => format!("The service answered with an error ({code})."),
        }
    } else {
        // Without the address: a music server's carries its sign-in.
        let text = error.to_string();
        format!("The request failed: {}", text.split(" for url").next().unwrap_or_default())
    }
}
