//! Songs kept from TIDAL, as TIDAL's approval (case DEV-2026-40912) allows them: for
//! subscribers, with the plan looked at when the listener signs in and once a day after; a
//! kept song waits while there is no plan, and its plays reach TIDAL as play logs, offline
//! ones once Rillune is online again.
//!
//! TIDAL's interface has no question for "has this listener a plan". Its answer for a song
//! has it: a whole song is played for a plan, and without one the answer is a preview with
//! the reason `FULL_REQUIRES_SUBSCRIPTION`. Any other answer says nothing about the plan, and
//! changes nothing.
//!
//! A kept song is known by the TIDAL id in its own tags (`render::tidal_id_of`), wherever
//! the file is and whatever it is called.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const STATE: &str = "tidal-plan.json";
/// How often the plan is looked at: once a day, as the approval asks.
pub const DAY: i64 = 24 * 60 * 60;
/// A song asked about when none has been kept yet, one TIDAL has everywhere.
const PROBE: &str = "164866043";

/// Said when a kept song waits for a plan.
pub const LAPSED: &str = "This song was kept from TIDAL, and plays while you have a TIDAL plan. TIDAL says there is none on your account just now.";
/// Said when a kept song waits for the listener to sign in.
pub const SIGN_IN: &str = "This song was kept from TIDAL. Sign in to TIDAL with your plan to hear it.";

/// What is known of the listener's plan, and since when.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// Whose plan it is: another listener's answer is not this one's.
    pub user: String,
    /// When TIDAL last answered (Unix seconds), 0 before it has.
    pub checked: i64,
    /// Yes, no, or not known.
    pub active: Option<bool>,
    /// A song kept on this device, to ask about.
    #[serde(default)]
    pub probe: String,
}

/// What TIDAL's answer for a song says of the plan: a whole song, there is one; a preview for
/// want of a subscription, there is none; anything else, not known.
pub fn judged(preview: Option<&str>) -> Option<bool> {
    match preview {
        None => Some(true),
        Some("FULL_REQUIRES_SUBSCRIPTION") => Some(false),
        Some(_) => None,
    }
}

/// Whether the plan is to be looked at now: never yet for this listener, a day since, or a
/// clock set back.
pub fn due(plan: &Plan, user: &str, now: i64) -> bool {
    plan.user != user || plan.checked == 0 || now - plan.checked >= DAY || now < plan.checked
}

/// Whether a kept song may play, from what is known: signed in, and no answer that there is
/// no plan. Not known yet (offline since signing in, or an app TIDAL gives only previews)
/// is not a no: the approval asks for a look at sign-in and each day, not for a song to stop
/// because the network did.
pub fn may(plan: &Plan, signed_in: Option<&str>) -> Result<(), &'static str> {
    let Some(user) = signed_in else { return Err(SIGN_IN) };
    if plan.user == user && plan.active == Some(false) {
        return Err(LAPSED);
    }
    Ok(())
}

static FILE: Mutex<()> = Mutex::new(());

pub fn load(data: &Path) -> Plan {
    std::fs::read(data.join(STATE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
fn save(data: &Path, plan: &Plan) {
    if let Ok(b) = serde_json::to_vec_pretty(plan) {
        let path = data.join(STATE);
        let part = path.with_extension("json.part");
        if std::fs::write(&part, b).is_ok() {
            let _ = std::fs::rename(&part, &path);
        }
    }
}

/// Signed out: what was known of the plan goes with the account.
pub fn forget(data: &Path) {
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_file(data.join(STATE));
}

/// A song was kept: it is the one asked about from now on.
pub fn kept(data: &Path, id: &str) {
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut plan = load(data);
    plan.probe = id.to_owned();
    save(data, &plan);
}

/// Looks at the plan if it is due, with one song's manifest; nothing of the song is fetched.
/// What is known afterwards.
pub fn check_if_due(data: &Path) -> Plan {
    let plan = load(data);
    let Some(account) = super::tidal::Account::load(data) else { return plan };
    let now = crate::integrations::unix_now();
    if !due(&plan, &account.user, now) {
        return plan;
    }
    let Ok(account) = super::tidal::fresh(data) else { return plan };
    let probe = if plan.probe.is_empty() { PROBE.to_owned() } else { plan.probe.clone() };
    let Ok(m) = super::tidal::manifest(&account, &probe, crate::source::Quality::Low, true) else { return plan };
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut next = load(data);
    if next.user != account.user {
        next = Plan { probe: next.probe, ..Plan::default() };
    }
    next.user = account.user.clone();
    next.checked = now;
    if let Some(yes) = judged(m.preview.as_deref()) {
        next.active = Some(yes);
    }
    save(data, &next);
    next
}

/// The TIDAL id of a kept song, by its file; read once for each file and kept while it is
/// the same file.
pub fn id_of(file: &Path) -> Option<String> {
    static SEEN: Mutex<Option<HashMap<PathBuf, (Option<std::time::SystemTime>, Option<String>)>>> = Mutex::new(None);
    let changed = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashMap::new);
    if let Some((when, id)) = seen.get(file)
        && *when == changed
    {
        return id.clone();
    }
    let id = crate::render::tidal_id_of(file);
    if seen.len() > 4096 {
        seen.clear();
    }
    seen.insert(file.to_owned(), (changed, id.clone()));
    id
}

/// A song of the listener's own is about to play: if it was kept from TIDAL, it plays only as
/// the approval allows, and its listen goes to TIDAL's play log like any other.
pub fn before_playing(t: &crate::model::Track) -> anyhow::Result<()> {
    if !super::tidal::OFFERED {
        return Ok(());
    }
    let Some(id) = id_of(Path::new(&t.location)) else { return Ok(()) };
    let data = crate::store::data_dir();
    let user = super::tidal::Account::load(&data).map(|a| a.user);
    may(&load(&data), user.as_deref()).map_err(|e| anyhow::anyhow!(e))?;
    let quality = super::tidal_log::quality_of(&t.codec, u32::from(t.bit_depth), t.bitrate);
    super::tidal_log::prepared(&t.id, super::tidal_log::Played { session: super::tidal_log::uuid(), product: id, quality, presentation: "FULL" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_song_or_a_want_of_subscription_says_anything_of_the_plan() {
        assert_eq!(judged(None), Some(true));
        assert_eq!(judged(Some("FULL_REQUIRES_SUBSCRIPTION")), Some(false));
        assert_eq!(judged(Some("FULL_REQUIRES_HIGHER_ACCESS_TIER")), None);
        assert_eq!(judged(Some("PREVIEW")), None);
    }

    #[test]
    fn the_plan_is_looked_at_on_signing_in_and_once_a_day() {
        let now = 1_800_000_000;
        let plan = Plan { user: "a".into(), checked: now - 60, active: Some(true), probe: String::new() };
        assert!(!due(&plan, "a", now));
        assert!(due(&plan, "b", now), "another listener signed in");
        assert!(due(&Plan { checked: now - DAY, ..plan.clone() }, "a", now), "a day later");
        assert!(due(&Plan { checked: now + 600, ..plan.clone() }, "a", now), "the clock went back");
        assert!(due(&Plan::default(), "a", now), "never yet");
    }

    #[test]
    fn a_kept_song_plays_for_a_subscriber_only() {
        let plan = |active| Plan { user: "a".into(), checked: 1, active, probe: String::new() };
        assert_eq!(may(&plan(Some(true)), Some("a")), Ok(()));
        assert_eq!(may(&plan(Some(false)), Some("a")), Err(LAPSED));
        assert_eq!(may(&plan(Some(true)), None), Err(SIGN_IN), "signed out");
        // Not known yet, or known of someone else: it plays until TIDAL says otherwise.
        assert_eq!(may(&plan(None), Some("a")), Ok(()));
        assert_eq!(may(&plan(Some(false)), Some("b")), Ok(()));
    }

    /// Keeps the song TIDAL was told of, if it can, into a scratch folder that is then
    /// emptied: whole, or refused as a preview, never kept as one.
    #[test]
    #[ignore = "asks TIDAL, signed in"]
    fn live_a_song_is_kept_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("rillune-keep-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = crate::model::Track { id: format!("tidal:{PROBE}"), source: super::super::tidal::SOURCE.into(), source_id: PROBE.into(), ..Default::default() };
        match crate::provider::keep_tidal(&t, &dir, crate::source::Quality::Max) {
            Err(e) => {
                println!("not kept: {e}");
                assert_eq!(e.to_string(), super::super::tidal::NOT_KEPT);
                assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing of a preview is written");
            }
            Ok((track, p)) => {
                p.wait_for(u64::MAX, std::time::Duration::from_secs(300), &|| false).unwrap();
                let size = std::fs::metadata(&p.done_path).unwrap().len();
                println!("kept whole: {} {}-bit {} Hz, {size} bytes", track.codec, track.bit_depth, track.sample_rate);
                assert!(size > 1_000_000);
            }
        }
        let data = crate::store::data_dir();
        let plan = check_if_due(&data);
        println!("plan: checked {} active {:?}", plan.checked, plan.active);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_known_of_the_plan_is_kept_and_forgotten() {
        let dir = std::env::temp_dir().join(format!("rillune-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir), Plan::default());
        kept(&dir, "42");
        assert_eq!(load(&dir).probe, "42");
        forget(&dir);
        assert_eq!(load(&dir), Plan::default());
        let _ = std::fs::remove_dir_all(dir);
    }
}
