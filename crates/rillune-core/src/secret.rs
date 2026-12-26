//! Keeps what opens a listener's accounts out of what is written down and shown: tokens,
//! authorization codes, the values of a PKCE sign-in, and the signed parts of an address.
//!
//! An error is passed on by many hands before somebody reads it, and each of them only knows
//! that it is text. So the text itself is looked at, where it is printed or put on screen. It
//! is closed by default: of an address only the parameters known to be harmless are kept, and
//! a long word that looks drawn by lot is hidden whatever it is called.

/// What stands in the place of a secret.
const HIDDEN: &str = "…";

/// What an address may say about itself: which song, which list, which kind of sound.
const HARMLESS: [&str; 15] = ["v", "id", "list", "itag", "mime", "range", "clen", "dur", "format", "quality", "limit", "offset", "page", "countrycode", "prettyprint"];

/// Names whose value is a secret however it is written.
const SECRET: [&str; 28] = [
    "access_token", "accesstoken", "refresh_token", "refreshtoken", "id_token", "client_secret", "code_verifier", "code_challenge", "track_authorization",
    "authorization", "proxy-authorization", "cookie", "set-cookie", "password", "passwd", "api_key", "apikey", "x-goog-visitor-id", "visitordata", "x-tidal-token", "x-emby-token",
    "signature", "lsig", "secret", "verifier", "challenge", "potoken", "sessionid",
];
/// Names that are also plain words: "code: 5" is no secret, "code=…" and "\"code\":\"…\"" are.
const PERHAPS: [&str; 13] = ["code", "state", "token", "sig", "salt", "key", "pass", "policy", "access", "refresh", "nonce", "pot", "expire"];

/// Prints a line for whoever started Rillune from a terminal, without the secrets in it.
pub fn log(line: impl std::fmt::Display) {
    eprintln!("{}", clean(&line.to_string()));
}

/// The text without the secrets in it, and without the name of who uses this computer.
pub fn clean(text: &str) -> String {
    static HOME: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| ways_to_write(&std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default()));
    let text = &*nobodys(text, &HOME);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(middle) = rest.find("://") {
        let start = rest[..middle].rfind(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '.' | '-')).map_or(0, |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        let end = rest[middle..].find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '|' | '`' | '\\' | '{' | '}')).map_or(rest.len(), |i| middle + i);
        // The full stop or bracket behind an address belongs to the sentence.
        let end = middle + 3 + rest[middle + 3..end].trim_end_matches(['.', ',', ';', ':', '!', ')', ']']).len();
        words(&rest[..start], &mut out);
        address(&rest[start..end], &mut out);
        rest = &rest[end..];
    }
    words(rest, &mut out);
    out
}

/// The folder of who uses this computer, as errors name it.
fn ways_to_write(home: &str) -> Vec<String> {
    let home = home.trim_end_matches(['/', '\\']);
    // The root of a disk, or of the system, is nobody's.
    if home.matches(['/', '\\']).count() < 2 {
        return Vec::new();
    }
    let mut ways = vec![home.to_owned(), home.replace('\\', "/"), home.replace('\\', "\\\\")];
    ways.dedup();
    ways
}

/// The text with `~` for that folder.
fn nobodys<'a>(text: &'a str, home: &[String]) -> std::borrow::Cow<'a, str> {
    let mut text = std::borrow::Cow::Borrowed(text);
    for way in home {
        // As long as the text itself: of the letters only the plain ones are folded.
        let fold = |s: &str| if cfg!(windows) { s.to_ascii_lowercase() } else { s.to_owned() };
        let (all, way) = (fold(&text), fold(way));
        let mut out = String::new();
        let mut from = 0;
        for (at, _) in all.match_indices(&way) {
            let end = at + way.len();
            // "C:\\Users\\Al" is not whose folder "C:\\Users\\Alma" is.
            if all[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_')) {
                continue;
            }
            out.push_str(&text[from..at]);
            out.push('~');
            from = end;
        }
        if from > 0 {
            out.push_str(&text[from..]);
            text = out.into();
        }
    }
    text
}

/// Where an address leads, without who is signed in there and what it was signed with.
fn address(text: &str, out: &mut String) {
    let (scheme, behind) = text.split_once("://").unwrap_or(("", text));
    out.push_str(if by_lot(scheme) { HIDDEN } else { scheme });
    out.push_str("://");
    let (place, asked) = behind.find(['?', '#']).map_or((behind, ""), |i| behind.split_at(i));
    let (host, path) = place.find('/').map_or((place, ""), |i| place.split_at(i));
    if let Some((_, host)) = host.rsplit_once('@') {
        out.push_str(HIDDEN);
        out.push('@');
        out.push_str(if by_lot(host) { HIDDEN } else { host });
    } else {
        out.push_str(if by_lot(host) { HIDDEN } else { host });
    }
    // Some addresses carry their signature as /sig/…/ in the path.
    let mut named = false;
    for (i, part) in path.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        out.push_str(if !part.is_empty() && (named || by_lot(part)) { HIDDEN } else { part });
        named = is_secret(part) || PERHAPS.contains(&part.to_ascii_lowercase().as_str());
    }
    let mut from = 0;
    while from < asked.len() {
        let end = asked[from + 1..].find(['&', '#', '?', ';']).map_or(asked.len(), |i| from + 1 + i);
        let pair = &asked[from..end];
        match pair.split_once('=') {
            Some((name, value)) => {
                out.push_str(&name[..1]);
                out.push_str(if by_lot(&name[1..]) { HIDDEN } else { &name[1..] });
                out.push('=');
                let known = HARMLESS.contains(&name[1..].to_ascii_lowercase().as_str());
                out.push_str(if value.is_empty() || known && !by_lot(value) { value } else { HIDDEN });
            }
            None if pair.len() > 1 => {
                out.push_str(&pair[..1]);
                out.push_str(HIDDEN);
            }
            None => out.push_str(pair),
        }
        from = end;
    }
}

fn is_secret(name: &str) -> bool {
    SECRET.contains(&name.to_ascii_lowercase().as_str())
}
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '~' | '+' | '/' | '%' | '.')
}

/// Text that is no address: names with their values, and words that look like a secret.
fn words(text: &str, out: &mut String) {
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let Some(first) = rest.chars().next() else { break };
        if !in_word(first) {
            out.push(first);
            at += first.len_utf8();
            continue;
        }
        let end = rest.find(|c: char| !in_word(c)).unwrap_or(rest.len());
        let word = &rest[..end];
        let behind = &rest[end..];
        // A piece of an address without its beginning: "/callback?code=…", "&t=…".
        let asked = text[..at].ends_with(['?', '&', '#']) && behind.starts_with('=');
        let lower = word.to_ascii_lowercase();
        let certain = is_secret(word) || asked && !HARMLESS.contains(&lower.as_str());
        if certain || PERHAPS.contains(&lower.as_str()) {
            let (between, value) = value_of(behind, matches!(lower.as_str(), "authorization" | "proxy-authorization" | "cookie" | "set-cookie"));
            // Said with = or in quotes, it is a value. After a colon it may be a sentence.
            let sure = certain || between.contains('=') || between.ends_with(['"', '\'']);
            if !between.is_empty() && !value.is_empty() && (sure || drawn(value)) {
                out.push_str(if by_lot(word) { HIDDEN } else { word });
                out.push_str(between);
                out.push_str(HIDDEN);
                at += end + between.len() + value.len();
                continue;
            }
        }
        if matches!(lower.as_str(), "bearer" | "basic" | "oauth") {
            let space = behind.len() - behind.trim_start_matches(' ').len();
            let value = &behind[space..];
            let value = &value[..value.find(|c: char| !in_word(c) && c != '=').unwrap_or(value.len())];
            if space > 0 && value.len() >= 6 && (lower == "bearer" || drawn(value)) {
                out.push_str(word);
                out.push_str(&behind[..space]);
                out.push_str(HIDDEN);
                at += end + space + value.len();
                continue;
            }
        }
        at += end;
        // An address put inside another one is written this way, with all that is in it.
        if lower.contains("%3d") || lower.starts_with("eyj") && word.len() >= 20 {
            out.push_str(HIDDEN);
        } else {
            for (i, part) in word.split('/').enumerate() {
                if i > 0 {
                    out.push('/');
                }
                out.push_str(if by_lot(part) { HIDDEN } else { part });
            }
        }
        if out.ends_with(HIDDEN) {
            // The = signs a secret is filled up with.
            at += text[at..].len() - text[at..].trim_start_matches('=').len();
        }
    }
}

/// What stands between a name and its value, and the value.
fn value_of(behind: &str, line: bool) -> (&str, &str) {
    let mut from = 0;
    let mut sign = false;
    let mut quote = None;
    for c in behind.chars() {
        match c {
            '=' | ':' if !sign => sign = true,
            // The quote that closes the name, or the one that opens the value; \" inside a text in quotes.
            '"' | '\'' if sign => quote = Some(c),
            '"' | '\'' | '\\' => {}
            ' ' => {}
            _ => break,
        }
        from += c.len_utf8();
        if quote.is_some() {
            break;
        }
    }
    if !sign {
        return ("", "");
    }
    let value = &behind[from..];
    let end = match quote {
        Some(q) => value.find([q, '\\', '\n']),
        None if line => value.find(['\n', '\r']),
        None => value.find(|c: char| c.is_whitespace() || matches!(c, '&' | ';' | ',' | '"' | '\'' | ')' | ']' | '}' | '<' | '>')),
    };
    (&behind[..from], &value[..end.unwrap_or(value.len())])
}

/// Eight characters or more with a figure among letters: no word of a sentence.
fn drawn(value: &str) -> bool {
    value.len() >= 8 && value.bytes().any(|b| b.is_ascii_digit()) && value.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Whether a word looks drawn by lot, as a token is, and not written by a person.
fn by_lot(word: &str) -> bool {
    word.split(|c: char| c == '.' || !c.is_ascii()).any(|w| {
        let w = w.trim_matches(['~', '+', '%']);
        if w.len() < 20 {
            return false;
        }
        let has = |f: fn(&u8) -> bool| w.bytes().any(|b| f(&b));
        let (upper, lower, digit) = (has(u8::is_ascii_uppercase), has(u8::is_ascii_lowercase), has(u8::is_ascii_digit));
        // Names a person gave are words with dashes between them; a drawn one mixes inside.
        let mixed = w.split(['-', '_']).any(|p| p.len() >= 8 && p.bytes().any(|b| b.is_ascii_digit()) && p.bytes().any(|b| b.is_ascii_alphabetic()));
        digit && (upper && lower || mixed || (upper || lower) && w.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::tidal;

    /// Everything a listener's accounts are opened with, made up here.
    const TOKEN: &str = "eyJraWQiOiJ2OU1GbFhqWSJ9.eyJ0eXBlIjoibzJfYWNjZXNzIn0.c2lnbmF0dXJlLW9mLWl0";
    const REFRESH: &str = "rt9Zk3vQpLx7TnB2wYdC5sHfGj8MaUe4";
    const CODE: &str = "Qm7xV2pLr9TzK4wNb8Yc";
    const SALT: &str = "c19b2d";
    const HASHED: &str = "26719a1196d2a940705a59634eb18eab";
    const SIGNED: &str = "AJfQdSswRQIhAKx2mZ0c1vYw3Lk9Pq";

    #[test]
    fn known_secrets_never_appear_however_they_are_said() {
        let pkce = tidal::Pkce::new();
        let page = tidal::sign_in_url("InventedForATest01", "rillune://tidal", &pkce);
        let secrets = [TOKEN, REFRESH, CODE, HASHED, SIGNED, &pkce.verifier, &pkce.challenge, &pkce.state, "hunter2!", "tr0ub4dor"];
        let mut said = vec![
            page.clone(),
            format!("Could not open {page}."),
            format!("{:?}", page),
            format!("http://127.0.0.1:47812/callback?code={CODE}&state={}", pkce.state),
            format!("GET /callback?code={CODE}&state={} HTTP/1.1", pkce.state),
            format!("GET /rest/stream?u=me&t={HASHED}&s={SALT}&id=12"),
            format!("rillune://tidal#code={CODE}"),
            format!("https://me:hunter2!@music.home:4533/rest/ping?u=me&t={HASHED}&s={SALT}"),
            format!("https://rr3---sn-4g5e6nz7.googlevideo.com/videoplayback?expire=1766500000&ei=abc&ip=10.0.0.1&id=o-AB&itag=140&sig={SIGNED}&lsig={SIGNED}&pot={TOKEN}"),
            format!("https://manifest.googlevideo.com/api/manifest/hls/expire/1766500000/sig/{SIGNED}/file/index.m3u8"),
            format!("error sending request for url (https://cf-media.sndcdn.com/a.128.mp3?Policy={TOKEN}&Signature={SIGNED}&Key-Pair-Id=APKA)"),
            format!("https%3A%2F%2F127.0.0.1%2Fcallback%3Fcode%3D{CODE}%26state%3D{}", pkce.state),
        ];
        for secret in secrets {
            said.extend([
                format!("Authorization: Bearer {secret}"),
                format!("authorization: Basic {secret}==\nnext"),
                format!("{{\"access_token\":\"{secret}\",\"expires_in\":3600}}"),
                format!("{{\"refresh_token\" : \"{secret}\"}}"),
                format!("body: \"{{\\\"refresh_token\\\":\\\"{secret}\\\"}}\""),
                format!("Account {{ access: \"{secret}\", user: \"12\" }}"),
                format!("Pkce {{ verifier: \"{secret}\", challenge: \"{secret}\", state: \"{secret}\" }}"),
                format!("grant_type=authorization_code&code={secret}&code_verifier={secret}"),
                format!("X-Goog-Visitor-Id: {secret}"),
                format!("Cookie: SID={secret}; HSID={secret}"),
                format!("password={secret}"),
                format!("Password: {secret}"),
            ]);
        }
        // Said without a name, by a service that repeats what it was sent.
        for secret in [TOKEN, REFRESH, CODE, HASHED, SIGNED, &pkce.verifier, &pkce.challenge] {
            said.extend([format!("The grant {secret} is not valid."), format!("no such thing: '{secret}'"), format!("({secret})"), secret.to_owned()]);
        }
        for text in &said {
            let shown = clean(text);
            for secret in secrets {
                assert!(!shown.contains(secret), "{text}\n  shows as {shown}");
            }
            assert!(!shown.contains(SALT) && !shown.contains("1766500000"), "{shown}");
            assert_eq!(clean(&shown), shown, "said twice it stays the same");
        }
    }

    #[test]
    fn what_is_no_secret_stays_as_it_was() {
        for text in [
            "",
            crate::stream::EXPIRED,
            "The music service stopped answering (503).",
            "exit code: 1",
            "code 403: Forbidden",
            "The state: unknown. The key: a word",
            "The service answered with an error (418).",
            "ERROR: [youtube] dQw4w9WgXcQ: Video unavailable. This video is private",
            "Could not open C:\\Music\\Kid A\\01 Everything in Its Right Place.flac: Access is denied. (os error 5)",
            "/home/me/Music/2024-12-01 Live at the Hall/01.flac: No such file or directory",
            "Der Schlüssel fehlt – “Björk”, 東京",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVM",
            "https://archive.org/download/gd1977-05-08.sbd.hicks.4982/d1t01.flac.",
            "Basic information about supercalifragilisticexpialidocious",
            "rillune-lossless-boundary-december-2026",
        ] {
            assert_eq!(clean(text), text);
        }
        assert_eq!(clean("See http://music.home:4533/rest/ping?u=me&f=json, or not."), "See http://music.home:4533/rest/ping?u=…&f=…, or not.");
    }

    #[test]
    fn nobody_is_named_by_their_folder() {
        let home = ways_to_write(if cfg!(windows) { "C:\\Users\\Al" } else { "/home/al" });
        for (said, shown) in if cfg!(windows) {
            [("open C:\\Users\\Al\\Music\\a.mp3: no", "open ~\\Music\\a.mp3: no"), ("\"c:\\\\users\\\\al\\\\x\" and file:///C:/Users/Al/x", "\"~\\\\x\" and file:///~/x"), ("C:\\Users\\Alma\\x, C:\\Users\\Al", "C:\\Users\\Alma\\x, ~")]
        } else {
            [("open /home/al/Music/a.mp3: no", "open ~/Music/a.mp3: no"), ("\"/home/al/x\"", "\"~/x\""), ("/home/alma/x, /home/al", "/home/alma/x, ~")]
        } {
            assert_eq!(nobodys(said, &home), shown);
        }
        assert!(ways_to_write("/root").is_empty() && ways_to_write("").is_empty() && ways_to_write("C:\\").is_empty());
        if let Ok(own) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
            assert!(!clean(&format!("Could not open {own}/Music/a.mp3")).contains(&own));
        }
    }

    #[test]
    fn broken_text_is_looked_through_as_well() {
        let good = ["https://me:hunter2!@music.home:4533/rest/ping?u=me&t=26719a1196d2a940705a59634eb18eab#x", "{\"access_token\":\"abc\",\"code\":1} Cookie: a=b; c", "Bearer x.y.z C:\\Users\\Al\\x"];
        crate::outside::broken::all("secret", 10_000, &good.map(str::as_bytes), |b| drop(clean(&String::from_utf8_lossy(b))));
    }

    /// Any text at all is looked through without a stumble.
    #[test]
    fn no_text_is_too_odd() {
        let bits = ["://", "code", "=", ":", "\"", "\\", "…", "ü", "?", "&", "#", "@", "/", " ", "Bearer ", "a1B2c3D4e5F6g7H8i9J0k", "%3D", "'", "\n", "東", "."];
        let mut rng = fastrand::Rng::with_seed(7);
        for _ in 0..20_000 {
            let text: String = (0..rng.usize(0..12)).map(|_| bits[rng.usize(0..bits.len())]).collect();
            assert!(!clean(&text).contains("a1B2c3D4e5F6g7H8i9J0k"), "{text:?} shows as {:?}", clean(&text));
        }
    }
}
