//! Signing in to TIDAL: the listener signs in on TIDAL's own page (authorization code with
//! PKCE, S256, no secret anywhere), and Rillune keeps the tokens beside the library, renews
//! them, and lets go of them when the listener signs out or TIDAL takes them back.

use super::api::{Refused, ask, line, read, token, unreached};
use super::client::OFFERED;
use super::state::state;
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const LOGIN: &str = "https://login.tidal.com/authorize";
/// What Rillune asks to be allowed: playing, the listener's own library and playlists, search.
/// Every one of them is open to third-party apps, and needed by something Rillune asks.
pub const SCOPES: &str = "user.read playback search.read collection.read playlists.read";

/// The two halves of PKCE: a random verifier kept here, and the challenge sent to TIDAL.
#[derive(Clone)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}
fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}
fn random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    // Never the same for everybody: one source of it or the other.
    if getrandom::fill(&mut b).is_err() {
        let _ = aws_lc_rs::rand::fill(&mut b);
    }
    b
}
pub fn challenge_of(verifier: &str) -> String {
    b64(&Sha256::digest(verifier.as_bytes()))
}
impl Pkce {
    pub fn new() -> Self {
        let verifier = b64(&random(48));
        Self { challenge: challenge_of(&verifier), verifier, state: b64(&random(16)) }
    }
}
impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

/// The address of TIDAL's own sign-in page, opened in the listener's browser.
pub fn sign_in_url(client: &str, redirect: &str, pkce: &Pkce) -> String {
    let mut u = url::Url::parse(LOGIN).expect("a fixed address");
    u.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("state", &pkce.state);
    u.into()
}

/// A signed-in listener: kept beside the library, and never written anywhere else.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub access: String,
    pub refresh: String,
    /// Unix second when `access` ends.
    pub until: i64,
    pub user: String,
    pub country: String,
    /// The client ID it was signed in with, for renewing it.
    pub client: String,
    /// The folder it is kept in, where it is renewed; known once it was read or saved.
    #[serde(skip)]
    pub kept_in: PathBuf,
}
/// Never with its tokens: whatever prints an account prints who it is of, and no more.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("signed_in", &!self.refresh.is_empty()).field("until", &self.until).finish_non_exhaustive()
    }
}
fn account_file(data: &Path) -> PathBuf {
    data.join("tidal.json")
}
impl Account {
    pub fn load(data: &Path) -> Option<Self> {
        let account: Self = std::fs::read(account_file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok())?;
        (!account.refresh.is_empty()).then(|| Self { kept_in: data.to_owned(), ..account })
    }
    /// Written whole beside the old one and put in its place, so that a computer that stops in
    /// the middle leaves the sign-in there was; only the listener's own user can read it.
    pub fn save(&self, data: &Path) -> Result<()> {
        let _one = KEEPING.lock().unwrap_or_else(|p| p.into_inner());
        self.write(data)
    }
    fn write(&self, data: &Path) -> Result<()> {
        crate::outside::write(&account_file(data), &serde_json::to_vec(self)?, true)?;
        state(|s| (s.signed_in, s.trouble) = (Some(true), None));
        Ok(())
    }
    /// The folder this account is kept in.
    pub(super) fn home(&self) -> PathBuf {
        if self.kept_in.as_os_str().is_empty() { crate::store::data_dir() } else { self.kept_in.clone() }
    }
    /// Signs out: the tokens leave this device, and what was waiting in this account's name
    /// goes with them.
    pub fn forget(data: &Path) {
        let _one = KEEPING.lock().unwrap_or_else(|p| p.into_inner());
        Self::clear(data, None);
    }
    fn clear(data: &Path, trouble: Option<Trouble>) {
        let file = account_file(data);
        if crate::outside::forget(&file).is_err() && file.exists() {
            // Something holds the file (a scanner, a backup). It is not left with a sign-in
            // in it, which would be there again the next time Rillune opens.
            let _ = std::fs::write(&file, b"{}");
        }
        crate::source::tidal_kept::clear_leftovers(data);
        // Another account may be given something else.
        state(|s| (s.signed_in, s.trouble, s.whole) = (Some(false), trouble, None));
    }
}

/// One change to the kept account at a time, so that a renewal ending just as the listener
/// signs out does not put the sign-in back.
static KEEPING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

fn read_token(v: &Value, old: Option<&Account>) -> Result<Account> {
    let access = v["access_token"].as_str().context("TIDAL gave no sign-in")?.to_owned();
    Ok(Account {
        access,
        refresh: v["refresh_token"].as_str().map(str::to_owned).or_else(|| old.map(|o| o.refresh.clone())).unwrap_or_default(),
        until: crate::integrations::unix_now() + v["expires_in"].as_i64().unwrap_or(3600).clamp(0, 366 * 86_400) - 60,
        user: v["user_id"].as_i64().map(|u| u.to_string()).or_else(|| v["user_id"].as_str().map(str::to_owned)).or_else(|| old.map(|o| o.user.clone())).unwrap_or_default(),
        country: v["user"]["countryCode"].as_str().map(str::to_owned).or_else(|| old.map(|o| o.country.clone())).unwrap_or_default(),
        client: old.map(|o| o.client.clone()).unwrap_or_default(),
        kept_in: old.map(|o| o.kept_in.clone()).unwrap_or_default(),
    })
}

/// The listener's country, which the catalogue asks for: the sign-in's answer does not say it.
/// Asked with the account as it is, never renewed: it is called while a sign-in is renewed.
fn with_country(mut account: Account) -> Account {
    if account.country.is_empty()
        && let Ok(v) = ask(&account, "/users/me", &[], false)
        && let Some(c) = v["data"]["attributes"]["country"].as_str()
    {
        account.country = c.to_owned();
    }
    account
}

/// The code TIDAL's page sent back, exchanged for a sign-in.
pub fn finish_sign_in(client: &str, redirect: &str, code: &str, pkce: &Pkce) -> Result<Account> {
    let answer = line()
        .post(token().as_ref())
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form(&[("grant_type", "authorization_code"), ("client_id", client), ("code", code), ("redirect_uri", redirect), ("code_verifier", pkce.verifier.as_str())]))
        .send()
        .map_err(unreached)?;
    let ok = answer.status().is_success();
    let v: Value = read(answer).unwrap_or_default();
    if !ok {
        bail!("TIDAL did not sign you in: {}", crate::secret::clean(v["error_description"].as_str().or_else(|| v["error"].as_str()).unwrap_or("no reason given")));
    }
    let mut account = read_token(&v, None)?;
    account.client = client.to_owned();
    Ok(with_country(account))
}

/// Where TIDAL's page sends a computer's listener back to: registered with Rillune's app at
/// TIDAL. Only this computer can reach it, and only while a sign-in waits.
pub const DESKTOP_REDIRECT: &str = "http://127.0.0.1:47812/tidal";
/// Where it sends a phone's listener back: the app opens for it.
pub const PHONE_REDIRECT: &str = "rillune://tidal";
/// The same address, as the little page is answered on it.
pub(super) const DESKTOP_ADDRESS: &str = "127.0.0.1:47812";
/// How long a sign-in is left open. Long enough to open a browser, sign in on TIDAL's page,
/// notice that the page it landed on says nothing useful, find the address in the bar, copy
/// it and paste it into the window.
pub const WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// One sign-in Rillune has started and not finished.
///
/// TIDAL sends the browser to an address that very often has no page behind it, so the browser
/// shows a page that cannot be found; a proxy, a firewall or another program holding the address
/// does the same for the address Rillune answers itself. The code is in the bar either way, so a
/// sign-in can be finished by the listener copying that address and pasting it here. Keeping the
/// attempt in one place is what lets the page Rillune answers and a pasted address both know what
/// was asked, and lets the code go to TIDAL once rather than twice.
#[derive(Clone)]
struct Attempt {
    /// The client ID the sign-in started with; the token asks with the same one.
    client: String,
    /// The address it told TIDAL to answer at. The token has to name that same address, which
    /// is not necessarily the one the listener is now looking at in the bar.
    redirect: String,
    pkce: Pkce,
    /// TIDAL's sign-in page itself, for a listener whose browser did not open, or who wants to
    /// look at the page again without starting a new sign-in.
    page: String,
    began: std::time::Instant,
    /// Whether a code has already gone to TIDAL, which gives every code back only once.
    spent: bool,
}
impl Attempt {
    /// Whether this is the sign-in that waits now: not one given up, or started over since.
    fn waits(&self) -> bool {
        held().is_some_and(|a| self.is(&a))
    }
    fn is(&self, other: &Attempt) -> bool {
        self.pkce.state == other.pkce.state
    }
    /// Gives up on this sign-in, and on no other that took its place.
    fn give_up(&self) {
        PENDING.lock().unwrap_or_else(|p| p.into_inner()).take_if(|a| self.is(a));
    }
}

static PENDING: std::sync::Mutex<Option<Attempt>> = std::sync::Mutex::new(None);
fn held() -> Option<Attempt> {
    PENDING.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Starts a sign-in: keeps what was asked, opens TIDAL's page in the listener's browser
/// (`open`) and gives the page back, so a window can offer it again to a listener whose
/// browser did not open, or who wants another look at it.
pub fn begin_sign_in(client: &str, redirect: &str, open: impl FnOnce(&str)) -> String {
    let pkce = Pkce::new();
    let page = sign_in_url(client, redirect, &pkce);
    let attempt = Attempt {
        client: client.to_owned(),
        redirect: redirect.to_owned(),
        pkce,
        page: page.clone(),
        began: std::time::Instant::now(),
        spent: false,
    };
    *PENDING.lock().unwrap_or_else(|p| p.into_inner()) = Some(attempt);
    open(&page);
    page
}

/// The page of a sign-in that is still waiting, for a listener who wants another look at it.
pub fn sign_in_page() -> Option<String> {
    held().map(|a| a.page)
}

/// How long the sign-in that is waiting has been waiting, for a window to count down on.
pub fn sign_in_waited() -> Option<std::time::Duration> {
    held().map(|a| a.began.elapsed())
}

/// Gives up on whatever sign-in is waiting.
pub fn cancel_sign_in() {
    *PENDING.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// What an address wrote with `%xx`, read back as the character it numbers. A `+` stands for
/// itself, which is how a browser's bar writes and not how a form does: a code of TIDAL can carry
/// a `+`, and a space is not what it meant.
fn percent_read(text: &str) -> String {
    let bytes = text.as_bytes();
    let digit = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 3 <= bytes.len() {
            if let (Some(h), Some(l)) = (digit(bytes[at + 1]), digit(bytes[at + 2])) {
                out.push((h * 16 + l) as u8);
                at += 3;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    // Bytes that do not make UTF-8 between them come back as they sound, which only matters for
    // something odd inside a value; a browser's bar writes UTF-8 whole.
    String::from_utf8(out).unwrap_or_else(|raw| String::from_utf8_lossy(raw.as_bytes()).into_owned())
}

/// What an address says: its code, the state that came with it, and an error TIDAL wrote there
/// instead. Values that are themselves an address are read as well, because a sign-in page can
/// send the answer on inside another address, and the code is then inside a value.
fn read_back(text: &str) -> (Option<String>, Option<String>, Option<String>) {
    let pairs_of = |part: &str| -> Vec<(String, String)> {
        part.split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                (percent_read(name), percent_read(value))
            })
            .collect()
    };
    let (head, fragment) = match text.split_once('#') {
        Some((head, tail)) => (head, tail),
        None => (text, ""),
    };
    let mut pairs = pairs_of(head.split_once('?').map(|(_, query)| query).unwrap_or(""));
    pairs.extend(pairs_of(fragment));
    let inside: Vec<(String, String)> = pairs.iter().flat_map(|(_, value)| pairs_of(value.split_once('?').map(|(_, query)| query).unwrap_or(value))).collect();
    pairs.extend(inside);
    let find = |what: &str| pairs.iter().find(|(name, _)| name == what).map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
    (find("code"), find("state"), find("error"))
}

/// What TIDAL's page meant by an error it left in the address, in Rillune's words.
fn refusal(error: &str) -> String {
    match error {
        "access_denied" | "access_denied_cancelled" => "TIDAL's page was left before signing in. Start the sign-in again when you are ready.".to_owned(),
        other => crate::secret::clean(&format!("TIDAL's page said no: {other}.")),
    }
}

/// The code in what the listener brought back from the browser. That is the whole address bar,
/// or its part behind a `#` the way some pages write it, or the code all by itself when only
/// part of an address was copied. TIDAL's own reason for saying no comes back as an error.
pub fn pasted(link: &str) -> Result<(String, Option<String>)> {
    let text = link.trim().trim_matches(['"', '\'', '<', '>']);
    anyhow::ensure!(!text.is_empty(), "There was nothing to read. Paste the whole address from the browser's bar.");
    let (code, state, error) = read_back(text);
    if let Some(error) = error {
        bail!("{}", refusal(&error));
    }
    if let Some(code) = code {
        return Ok((code, state));
    }
    if text.len() >= 8 && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Ok((text.to_owned(), None));
    }
    bail!("No code could be found in what was pasted. Copy the whole address from the browser's bar, and try again.")
}

/// Hands one code to TIDAL and keeps the account, once: an authorization code comes back to
/// TIDAL once only, so the page Rillune answers itself and an address the listener pasted take
/// turns at it, and only one of them gets through.
fn spend(data: &Path, attempt: &Attempt, code: &str, state: Option<&str>) -> Result<Account> {
    if attempt.began.elapsed() >= WAIT {
        attempt.give_up();
        bail!("That sign-in waited too long for the browser. Start it again.");
    }
    if let Some(state) = state {
        anyhow::ensure!(state == attempt.pkce.state, "That address belongs to an earlier sign-in. Paste the address of the page the browser is on now.");
    }
    {
        let mut held = PENDING.lock().unwrap_or_else(|p| p.into_inner());
        match held.as_mut().filter(|a| attempt.is(a)) {
            None => bail!("That sign-in is over."),
            Some(a) if a.spent => bail!("Rillune is already finishing that sign-in. Give it a moment."),
            Some(a) => a.spent = true,
        }
    }
    match finish_sign_in(&attempt.client, &attempt.redirect, code, &attempt.pkce) {
        Ok(account) => {
            // Given up, or started over with another client ID, while TIDAL was answering:
            // then this account is not the one that is wanted.
            let mut held = PENDING.lock().unwrap_or_else(|p| p.into_inner());
            anyhow::ensure!(held.as_ref().is_some_and(|a| attempt.is(a)), "That sign-in is over.");
            account.save(data)?;
            *held = None;
            Ok(Account { kept_in: data.to_owned(), ..account })
        }
        Err(e) => {
            // TIDAL's own no means the code is spent for good and the sign-in with it. Anything
            // else — a line that went dead, TIDAL being slow — leaves the sign-in open, so the
            // same address can be pasted again a moment later.
            let mut held = PENDING.lock().unwrap_or_else(|p| p.into_inner());
            if held.as_ref().is_some_and(|a| attempt.is(a)) {
                if e.to_string().starts_with("TIDAL did not sign you in") {
                    *held = None;
                } else if let Some(a) = held.as_mut() {
                    a.spent = false;
                }
            }
            Err(e)
        }
    }
}

/// Finishes a waiting sign-in with anything the listener brought out of the browser: the whole
/// address, the part of it behind a `#`, or the code alone.
pub fn paste_sign_in(data: &Path, link: &str) -> Result<Account> {
    let Some(attempt) = held() else {
        // A moment before an address is pasted the browser very often brings the answer back by
        // itself, and then there is nothing left to spend: the sign-in is over because it worked.
        match Account::load(data) {
            Some(a) if !a.access.is_empty() => bail!("Rillune is signed in to TIDAL already. That address was used up."),
            _ => bail!("No sign-in is waiting. Press Sign in, sign in on TIDAL's page, and paste the address afterwards."),
        }
    };
    let (code, state) = pasted(link)?;
    spend(data, &attempt, &code, state.as_deref())
}

/// Waits for a sign-in that has already started. The answer usually comes back to this computer
/// alone, on the page Rillune answers itself; when it does not — TIDAL has no page at the address
/// it redirects to, or a proxy or another program is in the way — the listener can finish it by
/// pasting the address into the window, which is why waiting here gives up only when the
/// sign-in itself is over, and not when the address could not be answered.
pub fn wait_for_sign_in(data: &Path) -> Result<Account> {
    use std::io::{BufRead, BufReader, Read, Write};
    let attempt = held().context("No sign-in is waiting.")?;
    // Bound only to answer the address. When something else already has it, the sign-in goes on
    // waiting all the same, because a pasted address needs no port of its own. A sign-in started
    // over finds the address held by the wait it left behind for a moment, so it asks a few times
    // before going without a page of its own.
    let mut listener = None;
    for _ in 0..20 {
        match std::net::TcpListener::bind(DESKTOP_ADDRESS) {
            Ok(bound) => {
                listener = Some(bound);
                break;
            }
            // Somebody else holds the address for good: no point asking again.
            Err(e) if e.kind() != std::io::ErrorKind::AddrInUse || !attempt.waits() => break,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
    if let Some(listener) = &listener {
        listener.set_nonblocking(true).ok();
    }
    let page = |stream: &mut std::net::TcpStream, words: &str| {
        let page = format!("<!doctype html><meta charset=utf-8><title>Rillune</title><body style=\"font:16px system-ui;margin:4em auto;max-width:34em;text-align:center\"><p>{words}</p>");
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
    };
    loop {
        if held().is_none() {
            // Finished while this waited: the listener pasted the address, or gave up on it.
            return Account::load(data).context("The TIDAL sign-in was not finished.");
        }
        // Started over: the address is the new sign-in's to answer.
        anyhow::ensure!(attempt.waits(), "The TIDAL sign-in was started over.");
        if attempt.began.elapsed() >= WAIT {
            attempt.give_up();
            bail!("Rillune waited for TIDAL's page and heard nothing. Sign in again, and if its page still does not come back, paste the address from the browser's bar.");
        }
        let Some(listener) = &listener else {
            std::thread::sleep(std::time::Duration::from_millis(150));
            continue;
        };
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(std::time::Duration::from_millis(150));
            continue;
        };
        stream.set_nonblocking(false).ok();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
        let mut line = String::new();
        if BufReader::new((&stream).take(16 * 1024)).read_line(&mut line).unwrap_or(0) == 0 {
            continue;
        }
        let target = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
        if !target.starts_with("/tidal") {
            // A browser fetching the little pictures it expects next to a page.
            page(&mut stream, "");
            continue;
        }
        let (_, state, _) = read_back(&target);
        if target.contains("error=") {
            let why = pasted(&target).err().map(|e| e.to_string()).unwrap_or_else(|| "TIDAL did not sign you in.".to_owned());
            // An answer for an earlier sign-in says nothing about this one.
            if state.as_deref().is_none_or(|s| s == attempt.pkce.state) {
                page(&mut stream, "Rillune could not finish the sign-in. This tab can be closed.");
                attempt.give_up();
                return Err(anyhow::anyhow!(why));
            }
            page(&mut stream, "This answer was not for Rillune.");
            continue;
        }
        match pasted(&target) {
            // Any page can send the browser here. TIDAL always gives back the state it was sent
            // with, so a code without this sign-in's is somebody else's, and the wait goes on.
            Ok((_, state)) if state.as_deref() != Some(attempt.pkce.state.as_str()) => page(&mut stream, "This answer was not for Rillune."),
            Ok((code, state)) => {
                let account = spend(data, &attempt, &code, state.as_deref());
                page(&mut stream, if account.is_ok() { "You are signed in to TIDAL. This tab can be closed." } else { "Rillune could not finish the sign-in. You may close this tab." });
                // A paste may have won the race a moment before, in which case there is an
                // account to give back even though this attempt was already spent.
                return match account {
                    Ok(account) => Ok(account),
                    Err(e) => Account::load(data).map(Ok).unwrap_or(Err(e)),
                };
            }
            Err(e) => {
                page(&mut stream, &e.to_string());
                if held().is_none() {
                    return Err(e);
                }
            }
        }
    }
}

/// One renewal at a time. Home, a search and the song about to play all ask for
/// a sign-in at once when it runs out; each renewing it with the same refresh token would have
/// TIDAL refuse all but the first, and a refused renewal signs the listener out.
static RENEWING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A sign-in that is still good, renewed when it is nearly over.
pub fn fresh(data: &Path) -> Result<Account> {
    let old = Account::load(data).context("Sign in to TIDAL first.")?;
    if crate::integrations::unix_now() < old.until {
        return Ok(old);
    }
    let _one = RENEWING.lock().unwrap_or_else(|p| p.into_inner());
    // Renewed while this waited for its turn, or signed out because TIDAL refused it.
    let old = Account::load(data).context("TIDAL asks you to sign in again.")?;
    if crate::integrations::unix_now() < old.until {
        return Ok(old);
    }
    renew_now(data, &old)
}

/// A new access token now. What TIDAL gives the app (previews or whole songs) is written in
/// the token, so a token from before TIDAL raised it keeps giving previews until it is renewed.
pub fn renew(data: &Path, old: &Account) -> Result<Account> {
    let _one = RENEWING.lock().unwrap_or_else(|p| p.into_inner());
    renew_now(data, old)
}

fn renew_now(data: &Path, old: &Account) -> Result<Account> {
    let answer = line()
        .post(token().as_ref())
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form(&[("grant_type", "refresh_token"), ("client_id", old.client.as_str()), ("refresh_token", old.refresh.as_str())]))
        .send()
        .map_err(|e| not_renewed(unreached(e)))?;
    let status = answer.status().as_u16();
    // Signed out, or in as somebody else, while TIDAL was answering: what it says is of a
    // sign-in that is no longer here, and neither brings it back nor ends the new one.
    let still = || Account::load(data).is_some_and(|kept| kept.refresh == old.refresh);
    if status == 400 || status == 401 {
        // The sign-in was taken back (signed out everywhere, a changed password, the plan
        // ended), or it ran out: it is no good any more, and saying so is all there is to do.
        let _one = KEEPING.lock().unwrap_or_else(|p| p.into_inner());
        if still() {
            Account::clear(data, Some(Trouble::Ended));
        }
        bail!("TIDAL asks you to sign in again.");
    }
    if status != 200 {
        return Err(not_renewed(Refused::of(status).into()));
    }
    let v: Value = read(answer).map_err(not_renewed)?;
    let new = with_country(read_token(&v, Some(old)).map_err(not_renewed)?);
    let _one = KEEPING.lock().unwrap_or_else(|p| p.into_inner());
    anyhow::ensure!(still(), "Rillune was signed out of TIDAL.");
    new.write(data)?;
    Ok(new)
}

/// What is the matter with the sign-in, for a window to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// TIDAL ended it: only signing in again helps, and Rillune is signed out.
    Ended,
    /// It ran out and could not be renewed just now, and why. It is kept, and tried again the
    /// next time TIDAL is asked for something.
    NotRenewed(String),
}
fn not_renewed(e: anyhow::Error) -> anyhow::Error {
    state(|s| s.trouble = Some(Trouble::NotRenewed(e.to_string())));
    e
}
/// What went wrong with the sign-in and has not been put right since. Signing in, signing out
/// and a renewal that works each clear it.
pub fn trouble() -> Option<Trouble> {
    state(|s| s.trouble.clone())
}

/// After TIDAL turned an access token away while it should still be good (it was taken back,
/// or ran out early): the sign-in renewed, or the one another thread renewed meanwhile. None
/// when there is no sign-in here to renew.
pub(super) fn renewed_after(data: &Path, refused: &str) -> Option<Result<Account>> {
    let _one = RENEWING.lock().unwrap_or_else(|p| p.into_inner());
    let kept = Account::load(data)?;
    if kept.access != refused {
        return Some(Ok(kept));
    }
    Some(renew_now(data, &kept))
}

/// Whether a listener is signed in to TIDAL on this device. Asked while windows draw, so the
/// file is read once.
pub fn signed_in() -> bool {
    if !OFFERED {
        return false;
    }
    if let Some(known) = state(|s| s.signed_in) {
        return known;
    }
    let yes = Account::load(&crate::store::data_dir()).is_some();
    state(|s| *s.signed_in.get_or_insert(yes))
}

/// The tests that start a sign-in take turns: there is one waiting sign-in in the whole app.
#[cfg(test)]
pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ALONE.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
mod tests {
    use super::super::api::fake::{self, Answer, Tidal};
    use super::super::{DESKTOP_REDIRECT, resolve::manifest, search};
    use super::*;
    use serde_json::json;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rillune-auth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn account(until: i64) -> Account {
        Account { access: "old-access".into(), refresh: "old-refresh".into(), until, user: "7".into(), country: "NL".into(), client: "InventedForATest01".into(), ..Account::default() }
    }
    fn tokens(access: &str, refresh: &str) -> Answer {
        fake::json(200, json!({"access_token": access, "refresh_token": refresh, "expires_in": 3600, "user_id": 7}))
    }
    fn later() -> i64 {
        crate::integrations::unix_now() + 3600
    }

    /// From TIDAL's page back to a kept account: the code goes to TIDAL once, with the proof
    /// that belongs to it and no secret, and what comes back is kept in the folder.
    #[test]
    fn a_sign_in_is_finished_and_kept() {
        let _alone = alone();
        let dir = folder("sign-in");
        let tidal = Tidal::new(|asked, _| if asked.starts_with("POST /token") { tokens("new", "fresh") } else { fake::json(200, json!({"data": {"attributes": {"country": "NL"}}})) });
        begin_sign_in("InventedForATest01", DESKTOP_REDIRECT, |_| {});
        let state = held().unwrap().pkce.state;
        let verifier = held().unwrap().pkce.verifier;
        let a = paste_sign_in(&dir, &format!("{DESKTOP_REDIRECT}?code=the-code&state={state}")).unwrap();
        assert_eq!((a.access.as_str(), a.country.as_str(), a.client.as_str()), ("new", "NL", "InventedForATest01"));
        let kept = Account::load(&dir).unwrap();
        assert_eq!((kept.refresh.as_str(), kept.home()), ("fresh", dir.clone()));
        assert!(!dir.join("tidal.json.part").exists() && sign_in_page().is_none() && trouble().is_none());
        let asked = tidal.asked();
        for part in ["grant_type=authorization_code", "code=the-code", "client_id=InventedForATest01", &format!("code_verifier={verifier}"), "redirect_uri=http%3A%2F%2F127.0.0.1%3A47812%2Ftidal"] {
            assert!(asked[0].contains(part), "{part} in {}", asked[0]);
        }
        assert!(!asked[0].contains("secret"));
        // The country is asked once, with the new token.
        assert_eq!(asked.len(), 2);
        assert!(asked[1].starts_with("GET /users/me") && asked[1].contains("Bearer new"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Started over (the row's "Start again"): the wait of the first sign-in ends and lets go of
    /// the address, a code meant for the first does not use up the second, and the first running
    /// out of time does not end the second either.
    #[test]
    fn a_sign_in_started_over_leaves_the_first_behind() {
        let _alone = alone();
        let dir = folder("over");
        let tidal = Tidal::new(|_, _| tokens("first", "first"));
        begin_sign_in("InventedForATest01", DESKTOP_REDIRECT, |_| {});
        let mut first = held().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let here = dir.clone();
        std::thread::spawn(move || tell.send(wait_for_sign_in(&here).map_err(|e| e.to_string())));
        std::thread::sleep(std::time::Duration::from_millis(400));
        cancel_sign_in();
        begin_sign_in("InventedForATest01", DESKTOP_REDIRECT, |_| {});
        let second = held().unwrap().pkce.state;
        let ended = told.recv_timeout(std::time::Duration::from_secs(3));
        let state = first.pkce.state.clone();
        let late = spend(&dir, &first, "the-code", Some(&state)).map(|_| ()).map_err(|e| e.to_string());
        let untouched = held().is_some_and(|a| a.pkce.state == second && !a.spent);
        first.began = std::time::Instant::now().checked_sub(WAIT).unwrap();
        let _ = spend(&dir, &first, "the-code", Some(&state));
        let waits = held().is_some_and(|a| a.pkce.state == second);
        cancel_sign_in();
        assert!(ended.is_ok_and(|e| e.is_err()), "the first wait goes on");
        assert!(late.unwrap_err().contains("sign-in is over") && untouched, "the first code used up the second sign-in");
        assert!(waits, "the first ended the second");
        assert!(tidal.asked().is_empty() && Account::load(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Given up in Rillune (or the client ID changed) while TIDAL was answering: nobody ends
    /// up signed in.
    #[test]
    fn a_sign_in_given_up_while_tidal_answers_keeps_nothing() {
        let _alone = alone();
        let dir = folder("given-up");
        let _tidal = Tidal::new(|asked, _| {
            if asked.starts_with("POST") {
                cancel_sign_in();
            }
            tokens("new", "fresh")
        });
        begin_sign_in("InventedForATest01", DESKTOP_REDIRECT, |_| {});
        assert!(paste_sign_in(&dir, "http://127.0.0.1:47812/tidal?code=the-code").unwrap_err().to_string().contains("sign-in is over"));
        assert!(Account::load(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in that ran out is renewed with the client ID it was given to, once, and the new
    /// tokens take the place of the old.
    #[test]
    fn an_expired_sign_in_is_renewed() {
        let dir = folder("expired");
        account(1).save(&dir).unwrap();
        let tidal = Tidal::new(|_, _| tokens("new", "newer"));
        assert_eq!(fresh(&dir).unwrap().access, "new");
        assert_eq!(fresh(&dir).unwrap().access, "new", "good now, and not asked again");
        let kept = Account::load(&dir).unwrap();
        assert_eq!((kept.refresh.as_str(), kept.country.as_str(), kept.client.as_str()), ("newer", "NL", "InventedForATest01"));
        assert!(kept.until > crate::integrations::unix_now());
        let asked = tidal.asked();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("grant_type=refresh_token") && asked[0].contains("refresh_token=old-refresh") && asked[0].contains("client_id=InventedForATest01"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TIDAL refuses to renew: the sign-in is over, its file is gone, and Rillune can say so.
    #[test]
    fn a_refused_renewal_signs_out_and_says_so() {
        let dir = folder("refused");
        account(1).save(&dir).unwrap();
        let _tidal = Tidal::new(|_, _| fake::json(400, json!({"error": "invalid_grant"})));
        assert_eq!(fresh(&dir).unwrap_err().to_string(), "TIDAL asks you to sign in again.");
        assert!(!dir.join("tidal.json").exists());
        assert_eq!(trouble(), Some(Trouble::Ended));
        // Signing in again puts it right.
        account(later()).save(&dir).unwrap();
        assert_eq!(trouble(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TIDAL in trouble is no reason to sign anyone out: the sign-in is kept, Rillune says what
    /// is the matter, and the next time it works.
    #[test]
    fn a_renewal_that_does_not_get_through_keeps_the_sign_in() {
        let dir = folder("trouble");
        account(1).save(&dir).unwrap();
        let _tidal = Tidal::new(|_, n| if n == 0 { fake::json(503, json!({})) } else { tokens("new", "newer") });
        assert!(fresh(&dir).is_err());
        assert!(matches!(trouble(), Some(Trouble::NotRenewed(why)) if why.contains("having trouble")));
        assert_eq!(Account::load(&dir).unwrap().refresh, "old-refresh");
        assert_eq!(fresh(&dir).unwrap().access, "new");
        assert_eq!(trouble(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A token TIDAL turns away before its time (taken back) is renewed and the question asked
    /// once more; if the new one is turned away too, that is the answer.
    #[test]
    fn an_invalid_token_is_renewed_once() {
        let dir = folder("invalid");
        account(later()).save(&dir).unwrap();
        let tidal = Tidal::new(|asked, n| match (asked.starts_with("POST /token"), n) {
            (true, _) => tokens("new", "newer"),
            (_, 0) => fake::json(401, json!({})),
            _ => fake::json(200, json!({"data": [], "included": []})),
        });
        assert!(search(&fresh(&dir).unwrap(), "anything").unwrap().is_empty());
        let asked = tidal.asked();
        assert_eq!(asked.len(), 3, "asked, renewed, asked again");
        assert!(asked[0].contains("Bearer old-access") && asked[2].contains("Bearer new"));
        assert_eq!(Account::load(&dir).unwrap().access, "new", "kept where the account was, and nowhere else");
        drop(tidal);

        let tidal = Tidal::new(|asked, _| if asked.starts_with("POST /token") { tokens("again", "again") } else { fake::json(401, json!({})) });
        assert_eq!(manifest(&fresh(&dir).unwrap(), "77", crate::source::Quality::Low, true).unwrap_err().to_string(), "TIDAL asks you to sign in again.");
        assert_eq!(tidal.asked().len(), 3, "and no more than that");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Signing out leaves nothing of the sign-in on the device, and nothing brings it back: not
    /// a file left by a save cut short, and not a renewal that was under way.
    #[test]
    fn signing_out_clears_the_sign_in_for_good() {
        let dir = folder("out");
        account(1).save(&dir).unwrap();
        std::fs::write(dir.join("tidal.json.part"), "left behind").unwrap();
        let there = dir.clone();
        let _tidal = Tidal::new(move |_, _| {
            Account::forget(&there);
            tokens("new", "newer")
        });
        assert!(fresh(&dir).unwrap_err().to_string().contains("signed out"));
        assert!(Account::load(&dir).is_none());
        assert!(!dir.join("tidal.json").exists() && !dir.join("tidal.json.part").exists());
        assert_eq!(fresh(&dir).unwrap_err().to_string(), "Sign in to TIDAL first.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whatever is printed or logged of an account, its tokens are not in it.
    #[test]
    fn an_account_is_never_printed_with_its_tokens() {
        let said = format!("{:?}", account(later()));
        assert!(!said.contains("old-access") && !said.contains("old-refresh"), "{said}");
    }
}
