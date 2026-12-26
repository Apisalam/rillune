//! What went wrong when a service was asked for sound, and whether asking again helps.
//!
//! Three kinds, told apart once and in one place:
//! - The service says no (not found, not allowed, not understood). Asking again brings the same
//!   answer, so it is not asked again.
//! - The address is no longer good. Asking there again does not help; a new address may.
//! - Something passing: a line that dropped, a service that is busy. It is asked again a few
//!   times, a little later each time and never at quite the same moment as everybody else. A
//!   service that says how long to wait is not asked before then.

use super::source::http;
use reqwest::{StatusCode, blocking::Response, header::HeaderMap};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The longest a service may have a song wait. One that asks for longer is taken at its word:
/// it is not asked again, and the listener is told.
pub const LONGEST: Duration = Duration::from_secs(30);
/// How long all the waiting for one place in a song may take together.
const TOGETHER: Duration = Duration::from_secs(60);
/// How many times one place in a song is asked for.
const TRIES: u32 = 5;
const FIRST: Duration = Duration::from_millis(300);

#[derive(Debug, PartialEq)]
pub enum Fault {
    /// The service says no, and why.
    Refused(String),
    /// The address is not good any more.
    Expired,
    /// It may work in a moment: what to say if it does not, and how long the service asks to wait.
    Passing(String, Option<Duration>),
}

/// An answer that has what was asked for in it, or what is the matter.
pub fn answered(sent: reqwest::Result<Response>) -> Result<Response, Fault> {
    match sent {
        Ok(r) if r.status().is_success() => Ok(r),
        Ok(r) => Err(of_status(r.status(), r.headers())),
        // An address that is none, or one that leads round in circles, stays so.
        Err(e) if e.is_builder() || e.is_redirect() => Err(Fault::Refused(http::explain(&e))),
        Err(e) => Err(Fault::Passing(http::explain(&e), None)),
    }
}

fn of_status(status: StatusCode, headers: &HeaderMap) -> Fault {
    match status.as_u16() {
        401 | 403 | 410 => Fault::Expired,
        429 => Fault::Passing(http::words(429), retry_after(headers)),
        code @ (408 | 425 | 500 | 502..=504 | 506..=599) => Fault::Passing(format!("The music service stopped answering ({code})."), retry_after(headers)),
        code => Fault::Refused(http::words(code)),
    }
}

/// How long the service asks to be left alone (`Retry-After`), in seconds or until a moment.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let text = |name: &str| headers.get(name)?.to_str().ok().map(str::trim);
    let asked = text("retry-after")?;
    if !asked.is_empty() && asked.bytes().all(|b| b.is_ascii_digit()) {
        // More digits than a number holds is still a very long time.
        return Some(Duration::from_secs(asked.parse().unwrap_or(u64::from(u32::MAX))));
    }
    // By the service's own clock where it says it: the one here may be wrong.
    let now = text("date").and_then(moment).or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs()))?;
    Some(Duration::from_secs(moment(asked)?.saturating_sub(now)))
}

/// A moment as HTTP writes it, "Sun, 06 Nov 1994 08:49:37 GMT", in Unix seconds.
fn moment(text: &str) -> Option<u64> {
    let rest = text.split_once(", ")?.1.strip_suffix(" GMT")?;
    let mut parts = rest.split(' ');
    let day: i64 = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| *m == name)? as i64 + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':').map(|n| n.parse::<i64>().ok());
    let (h, m, s) = (clock.next()??, clock.next()??, clock.next()??);
    if !(1970..=9999).contains(&year) || !(1..=31).contains(&day) || !(0..24).contains(&h) || !(0..60).contains(&m) || !(0..=60).contains(&s) {
        return None;
    }
    // Days since 1970, with the year begun in March so that a leap day comes last.
    let (y, m0) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m0 + 2) / 5 + day - 1 - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + m * 60 + s).ok()
}

/// How often, and for how long, one place in a song has been waited for.
#[derive(Default)]
pub struct Patience {
    tried: u32,
    waited: Duration,
}
impl Patience {
    /// How long to wait before asking again, or nothing when it is time to give up.
    pub fn again(&mut self, asked: Option<Duration>) -> Option<Duration> {
        self.tried += 1;
        if self.tried >= TRIES || asked.is_some_and(|a| a > LONGEST) {
            return None;
        }
        // Twice as long each time, give or take a quarter.
        let own = FIRST.mul_f64(f64::from(1 << (self.tried - 1)) * (0.75 + fastrand::f64() * 0.5));
        // Never sooner than the service said, and a little scattered after it.
        let wait = asked.map_or(own, |a| own.max(a + Duration::from_millis(fastrand::u64(0..250))));
        self.waited += wait;
        (self.waited <= TOGETHER).then_some(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(list: &[(&'static str, &str)]) -> HeaderMap {
        list.iter().map(|(k, v)| (reqwest::header::HeaderName::from_static(k), v.parse().unwrap())).collect()
    }

    #[test]
    fn a_refusal_is_told_from_a_passing_fault() {
        let none = HeaderMap::new();
        let of = |code: u16| of_status(StatusCode::from_u16(code).unwrap(), &none);
        for code in [400, 404, 405, 406, 416, 451, 501, 505] {
            assert!(matches!(of(code), Fault::Refused(_)), "{code}");
        }
        for code in [401, 403, 410] {
            assert_eq!(of(code), Fault::Expired, "{code}");
        }
        for code in [408, 425, 429, 500, 502, 503, 504, 520] {
            assert!(matches!(of(code), Fault::Passing(_, None)), "{code}");
        }
    }

    #[test]
    fn a_wait_is_read_in_seconds_and_as_a_moment() {
        let of = |list: &[(&'static str, &str)]| retry_after(&headers(list)).map(|d| d.as_secs());
        assert_eq!(of(&[("retry-after", "7")]), Some(7));
        assert_eq!(of(&[("retry-after", " 0 ")]), Some(0));
        assert_eq!(of(&[("retry-after", "99999999999999999999999")]), Some(u64::from(u32::MAX)));
        assert_eq!(moment("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
        assert_eq!(moment("Thu, 29 Feb 2024 00:00:00 GMT"), Some(1_709_164_800));
        assert_eq!(moment("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        let date = ("date", "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(of(&[("retry-after", "Sun, 06 Nov 1994 08:49:49 GMT"), date]), Some(12));
        assert_eq!(of(&[("retry-after", "Sun, 06 Nov 1994 08:00:00 GMT"), date]), Some(0), "a moment that has passed");
        for odd in ["soon", "-3", "1.5", "", "Sun, 99 Foo 1994 08:49:37 GMT"] {
            assert_eq!(of(&[("retry-after", odd)]), None, "{odd}");
        }
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn waits_grow_are_scattered_and_come_to_an_end() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            let mut p = Patience::default();
            let waits: Vec<_> = std::iter::from_fn(|| p.again(None)).collect();
            assert_eq!(waits.len() as u32, TRIES - 1);
            for (n, w) in waits.iter().enumerate() {
                let middle = FIRST * (1 << n);
                assert!(*w >= middle * 3 / 4 && *w <= middle * 5 / 4, "{n}: {w:?}");
            }
            assert!(waits.windows(2).all(|w| w[0] < w[1]), "{waits:?}");
            seen.insert(waits[0]);
        }
        assert!(seen.len() > 20, "everybody would come back at the same moment");
    }

    #[test]
    fn a_service_is_never_asked_sooner_than_it_said() {
        for seconds in [0, 1, 5, 30] {
            let asked = Duration::from_secs(seconds);
            let wait = Patience::default().again(Some(asked)).unwrap();
            assert!(wait >= asked && wait <= asked + Duration::from_millis(400), "{seconds}: {wait:?}");
        }
        assert_eq!(Patience::default().again(Some(LONGEST + Duration::from_secs(1))), None, "a wait nobody would sit through");
        // Short waits asked for again and again end as well.
        let mut p = Patience::default();
        assert!(std::iter::from_fn(|| p.again(Some(Duration::from_secs(25)))).count() <= 2);
    }
}
