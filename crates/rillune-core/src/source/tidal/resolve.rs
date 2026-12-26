//! From a song's id to something that can be played: asking TIDAL's official `trackManifests`
//! for its manifest, and deciding what may be played of it. Today that is TIDAL's previews
//! (`PreviewResolver`); see `PlaybackResolver` for where another way would go.

use super::api::{Refused, ask};
use super::auth::Account;
use super::decode::{Sound, segments, sound_of, timeline};
use super::state::state;
use anyhow::{Result, bail};
use base64::Engine as _;
use serde_json::Value;
use std::path::Path;

/// How a song is to be played, as TIDAL's interface says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub uri: String,
    pub formats: Vec<String>,
    /// A licence is needed to play it: only with the one TIDAL provides.
    pub encrypted: bool,
    /// A short preview instead of the song: the listener's plan does not include it.
    pub preview: Option<String>,
    pub replay_gain: Option<f32>,
    /// The manifest itself, when TIDAL sent it in the answer (`uriScheme=DATA`).
    pub mpd: String,
}

/// Whether TIDAL gives Rillune's app 30-second previews. TIDAL decides it for the app, not for
/// the listener; false too while TIDAL has not said.
pub fn previews_only() -> bool {
    state(|s| s.whole) == Some(false)
}

/// Asks TIDAL once what it gives the app, with one song's manifest, so that the window can
/// say it before anything is played. Nothing of the song is fetched.
pub fn learn_access(account: &Account, id: &str) {
    if state(|s| s.whole).is_none() {
        let _ = manifest(account, id, crate::source::Quality::Low, true);
    }
}

pub fn manifest_of(v: &Value) -> Manifest {
    let a = &v["data"]["attributes"];
    Manifest {
        uri: a["uri"].as_str().unwrap_or_default().to_owned(),
        formats: a["formats"].as_array().map(|f| f.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default(),
        // "Absence implies no DRM", says TIDAL: anything there means there is.
        encrypted: !a["drmData"].is_null() && a["drmData"].as_object().is_none_or(|d| !d.is_empty()),
        preview: (a["trackPresentation"] == "PREVIEW").then(|| a["previewReason"].as_str().unwrap_or("PREVIEW").to_owned()),
        replay_gain: a["trackAudioNormalizationData"]["replayGain"].as_f64().map(|g| g as f32),
        mpd: a["uri"]
            .as_str()
            .and_then(|u| u.strip_prefix("data:"))
            .and_then(|u| u.split_once(";base64,"))
            .and_then(|(_, data)| base64::engine::general_purpose::STANDARD.decode(data.trim()).ok())
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default(),
    }
}

/// The song's manifest, in the best quality the listener's plan has: TIDAL leaves out of
/// `formats` what the account may not play, so asking for all of them is asking for theirs.
/// What each quality asks TIDAL for, best first; TIDAL answers with the best of them the
/// listener's plan allows.
pub fn formats(quality: crate::source::Quality) -> &'static str {
    use crate::source::Quality;
    match quality {
        Quality::Max => "FLAC_HIRES,FLAC,AACLC,HEAACV1",
        Quality::High => "FLAC,AACLC,HEAACV1",
        Quality::Medium => "AACLC,HEAACV1",
        Quality::Low => "HEAACV1",
    }
}

/// How each quality is called and what it is, as the picker at the top says it.
pub fn quality_names(quality: crate::source::Quality) -> (&'static str, &'static str) {
    use crate::source::Quality;
    match quality {
        Quality::Max => ("Max", "FLAC up to 24-bit/192 kHz"),
        Quality::High => ("Lossless", "FLAC 16-bit/44.1 kHz"),
        Quality::Medium => ("High", "AAC 320 kbps"),
        Quality::Low => ("Low", "AAC 96 kbps"),
    }
}

/// The song's manifest. A preview is given only when `preview` allows it: a song asked for
/// from TIDAL may play as one, marked as such; a song from elsewhere never turns into one.
pub fn manifest(account: &Account, id: &str, quality: crate::source::Quality, preview: bool) -> Result<Manifest> {
    judge(asked(account, id, quality)?, preview)
}

/// What TIDAL answers for a song (`GET /trackManifests/{id}`), before anything is made of it.
fn asked(account: &Account, id: &str, quality: crate::source::Quality) -> Result<Manifest> {
    // An id goes into the address as it is: only what an id is made of.
    anyhow::ensure!(!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "TIDAL does not have that here.");
    let formats = formats(quality);
    let query = [("manifestType", "MPEG_DASH"), ("formats", formats), ("uriScheme", "DATA"), ("usage", "PLAYBACK"), ("adaptive", "false")];
    let v = ask(account, &format!("/trackManifests/{id}"), &query, true).map_err(|e| {
        if e.downcast_ref::<Refused>().is_some_and(|r| r.status >= 500) {
            state(|s| s.failed = true);
            anyhow::anyhow!("TIDAL could not give this song just now.")
        } else {
            e
        }
    })?;
    Ok(manifest_of(&v))
}

/// What an answer says of what TIDAL gives the app.
fn learn(m: &Manifest) {
    match m.preview.as_deref() {
        None => state(|s| s.whole = Some(true)),
        Some("FULL_REQUIRES_HIGHER_ACCESS_TIER") => state(|s| s.whole = Some(false)),
        Some(_) => {}
    }
}

/// Whether a manifest TIDAL gave can be used at all, and what it says of what TIDAL gives the
/// app. For `manifest` only, which asks what TIDAL gives the app (`learn_access`); what is
/// played is decided by the `PlaybackResolver`, and nothing is kept.
pub fn judge(m: Manifest, preview: bool) -> Result<Manifest> {
    learn(&m);
    if let Some(why) = &m.preview
        && !preview
    {
        bail!(match why.as_str() {
            "FULL_REQUIRES_SUBSCRIPTION" => "TIDAL plays only a preview of this without a subscription.",
            "FULL_REQUIRES_HIGHER_ACCESS_TIER" => "TIDAL gives Rillune 30-second previews for now.",
            _ => "TIDAL offers only a preview of this.",
        });
    }
    if m.encrypted {
        // It could be opened only with a licence and a method from TIDAL, which Rillune does
        // not have. Never in any other way.
        bail!("TIDAL sends this song encrypted, and Rillune does not have TIDAL's licence for it yet.");
    }
    anyhow::ensure!(!m.uri.is_empty(), "TIDAL gave no address for this song.");
    Ok(m)
}

/// Whether TIDAL gave this app a song this session: once it has said it does not, the
/// listener's songs are not sent there again and again only to come back.
pub fn plays() -> bool {
    state(|s| !s.failed)
}

/// A song as it is to be played: its manifest, the addresses of its pieces, how it sounds,
/// and whether it is FLAC. What a `PlaybackResolver` gives, and all that `decode` needs.
#[derive(Clone, Debug)]
pub struct ResolvedStream {
    pub m: Manifest,
    pub urls: Vec<String>,
    pub sound: Sound,
    pub flac: bool,
}

/// The pieces of a song and how it sounds, as its manifest says.
pub fn stream_of(m: Manifest, mpd: &str) -> Result<ResolvedStream> {
    let base = if m.mpd.is_empty() { m.uri.rsplit_once('/').map_or("", |(b, _)| b) } else { "" };
    let urls = segments(mpd, base)?;
    let sound = sound_of(mpd);
    let flac = mpd.contains("codecs=\"flac\"");
    Ok(ResolvedStream { m, urls, sound, flac })
}

/// The DASH manifest itself: in the answer, or fetched from where the answer says it is.
pub fn dash(m: &Manifest) -> Result<String> {
    if !m.mpd.is_empty() {
        return Ok(m.mpd.clone());
    }
    let fetched = super::api::line().get(&m.uri).send().and_then(reqwest::blocking::Response::error_for_status);
    fetched.ok().and_then(|r| crate::source::http::body(r, 8 * 1024 * 1024).ok()).map(|b| crate::outside::text(&b)).ok_or_else(|| anyhow::anyhow!("TIDAL could not give this song just now."))
}

// ---- Playing: the one place that decides what of TIDAL's is played ----

/// Said, with a way to open the song in TIDAL, when only the whole song would do.
pub const NEEDS_AUTHORIZATION: &str = "The whole song needs TIDAL's authorization, which Rillune does not have. Open it in TIDAL.";
/// Said when a song comes encrypted. It is refused, never opened.
pub const ENCRYPTED: &str = "This song comes encrypted, and Rillune does not play encrypted songs. Open it in TIDAL.";

/// Whether an error the player says is one of these two, so that a window offers TIDAL itself.
pub fn plays_in_tidal(said: &str) -> bool {
    said == NEEDS_AUTHORIZATION || said == ENCRYPTED
}

/// Whether what plays of TIDAL here is only its previews: by how Rillune plays its songs, or by
/// what TIDAL gives the app.
pub fn plays_previews() -> bool {
    !resolver().whole_tracks() || previews_only()
}

/// Why a song was not resolved.
#[derive(Debug)]
pub enum Unresolved {
    /// TIDAL has no preview to give, and Rillune may not play the whole song.
    NeedsAuthorization,
    /// It needs a licence Rillune does not have. It is refused, and nothing of it is fetched.
    Encrypted,
    /// Anything else: no line, a sign-in that ended, a song TIDAL does not have.
    Failed(anyhow::Error),
}
impl std::fmt::Display for Unresolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsAuthorization => f.write_str(NEEDS_AUTHORIZATION),
            Self::Encrypted => f.write_str(ENCRYPTED),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Unresolved {}
impl From<anyhow::Error> for Unresolved {
    fn from(e: anyhow::Error) -> Self {
        Self::Failed(e)
    }
}

/// How a TIDAL song becomes something to play. The catalogue, the windows, the queue and the
/// engine know only this trait, so that another way of playing can be put in without any of
/// them being written again.
///
/// There is one implementation, `PreviewResolver`. The place of a second one is kept open and
/// is deliberately EMPTY: an `AuthorizedFullResolver`, written if and when TIDAL authorizes
/// Rillune to play whole songs, by whatever method and with whatever licence TIDAL then
/// provides. It would implement this trait, say `true` to `whole_tracks`, and be returned by
/// `resolver`; what an encrypted stream needs would go into `decode`. There is no code for it,
/// no setting and no hidden switch: nothing in Rillune plays a whole song from TIDAL.
pub trait PlaybackResolver: Send + Sync {
    /// The song `track_id` of TIDAL's, for the account kept in `data`.
    fn resolve(&self, data: &Path, track_id: &str, quality: crate::source::Quality) -> Result<ResolvedStream, Unresolved>;
    /// Whether whole songs play. While they do not, a song from another service is never
    /// played from TIDAL instead, and the windows say that TIDAL plays previews.
    fn whole_tracks(&self) -> bool;
}

/// Plays TIDAL's own previews, up to 30 seconds, from its official `trackManifests`, and
/// nothing else. It is closed by default: what does not plainly say that it is a preview, is
/// not encrypted and is no longer than one is not played.
pub struct PreviewResolver;

/// The longest a preview may be, in seconds: TIDAL's thirty, and the rest of a last piece.
const LONGEST: f64 = 32.;

impl PreviewResolver {
    /// Whether what TIDAL answered may be played as a preview at all.
    fn may(m: &Manifest) -> Result<(), Unresolved> {
        if m.encrypted {
            return Err(Unresolved::Encrypted);
        }
        // FULL, or no word of what it is.
        if m.preview.is_none() {
            return Err(Unresolved::NeedsAuthorization);
        }
        if m.uri.is_empty() {
            return Err(anyhow::anyhow!("TIDAL gave no address for this song.").into());
        }
        Ok(())
    }

    /// The preview's pieces, if its manifest is that of one: nothing in it is encrypted, it is
    /// as short as a preview by both the length it says and the pieces it lists, and every
    /// piece comes over a safe line.
    fn pieces(m: Manifest, mpd: &str) -> Result<ResolvedStream, Unresolved> {
        if mpd.contains("ContentProtection") {
            return Err(Unresolved::Encrypted);
        }
        let stream = stream_of(m, mpd)?;
        let long = stream.sound.seconds.max(timeline(mpd));
        if long > LONGEST {
            return Err(Unresolved::NeedsAuthorization);
        }
        if long <= 0. || !stream.urls.iter().all(|u| u.starts_with("https://")) {
            return Err(anyhow::anyhow!("TIDAL's preview of this song could not be read.").into());
        }
        Ok(stream)
    }
}

impl PlaybackResolver for PreviewResolver {
    fn resolve(&self, data: &Path, track_id: &str, quality: crate::source::Quality) -> Result<ResolvedStream, Unresolved> {
        let m = asked(&super::auth::fresh(data)?, track_id, quality)?;
        learn(&m);
        Self::may(&m)?;
        let mpd = dash(&m)?;
        Self::pieces(m, &mpd)
    }
    fn whole_tracks(&self) -> bool {
        false
    }
}

static RESOLVER: std::sync::OnceLock<&'static dyn PlaybackResolver> = std::sync::OnceLock::new();

/// The way TIDAL's songs are played.
pub fn resolver() -> &'static dyn PlaybackResolver {
    *RESOLVER.get_or_init(|| &PreviewResolver)
}

/// Puts another one in, before any song is played: a stand-in, for looking at the windows
/// without TIDAL. False when one is in use already.
pub fn use_resolver(r: &'static dyn PlaybackResolver) -> bool {
    RESOLVER.set(r).is_ok()
}

#[cfg(test)]
mod tests {
    use super::super::api::fake;
    use super::*;
    use crate::source::Quality;
    use serde_json::json;

    /// A manifest of a FLAC in pieces of four seconds.
    fn mpd(says: &str, pieces: u32, inside: &str) -> String {
        format!(
            r#"<MPD mediaPresentationDuration="{says}"><Period><AdaptationSet>{inside}<Representation id="FLAC,44100,16" codecs="flac" bandwidth="899149" audioSamplingRate="44100"><SegmentTemplate timescale="44100" initialization="https://sp.tidal.test/0.mp4" media="https://sp.tidal.test/$Number$.mp4" startNumber="1"><SegmentTimeline><S d="176400" r="{}"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#,
            pieces - 1
        )
    }
    fn answer(presentation: Option<&str>, mpd: &str, drm: Option<Value>) -> Value {
        let uri = format!("data:application/dash+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(mpd));
        let mut a = json!({"uri": uri, "formats": ["FLAC"]});
        if let Some(p) = presentation {
            a["trackPresentation"] = p.into();
            if p == "PREVIEW" {
                a["previewReason"] = "FULL_REQUIRES_HIGHER_ACCESS_TIER".into();
            }
        }
        if let Some(d) = drm {
            a["drmData"] = d;
        }
        json!({"data": {"id": "77", "type": "trackManifests", "attributes": a}})
    }
    /// Resolves song 77 for a signed-in listener, with TIDAL answering `status` and `body`.
    fn resolved(name: &str, status: u16, body: Value) -> (Result<ResolvedStream, Unresolved>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("rillune-resolve-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Account { access: "a".into(), refresh: "r".into(), country: "NL".into(), until: i64::MAX, ..Account::default() }.save(&dir).unwrap();
        let tidal = fake::Tidal::new(move |_, _| fake::json(status, body.clone()));
        let out = PreviewResolver.resolve(&dir, "77", Quality::Max);
        let _ = std::fs::remove_dir_all(&dir);
        (out, tidal.asked())
    }

    /// The whole way: TIDAL's official interface is asked once, with the listener's token, and
    /// its preview comes back as pieces for the engine.
    #[test]
    fn a_preview_is_resolved_from_the_official_manifest() {
        let (stream, asked) = resolved("preview", 200, answer(Some("PREVIEW"), &mpd("PT29.907S", 7, ""), None));
        let stream = stream.unwrap();
        assert_eq!((stream.urls.len(), stream.flac, stream.sound.seconds), (8, true, 29.907));
        assert!(!asked[0].to_lowercase().contains("session"), "nothing that tells one listen from another goes along");
        assert_eq!(asked.len(), 1);
        let first = asked[0].lines().next().unwrap();
        assert!(first.starts_with("GET /trackManifests/77?") && first.contains("usage=PLAYBACK") && first.contains("countryCode=NL"), "{first}");
        assert!(asked[0].to_lowercase().contains("authorization: bearer a"));
        assert!(asked[0].to_lowercase().contains("user-agent: rillune/"), "Rillune says who it is");
        assert!(previews_only() && plays_previews() && !resolver().whole_tracks());
    }

    /// A whole song is not played, not even when TIDAL offers one, and nor is an answer that
    /// does not say what it is.
    #[test]
    fn a_whole_song_needs_authorization_and_is_not_played() {
        let whole = mpd("PT3M48S", 57, "");
        for (name, presentation) in [("full", Some("FULL")), ("unsaid", None)] {
            let (stream, _) = resolved(name, 200, answer(presentation, &whole, None));
            let why = stream.unwrap_err();
            assert!(matches!(why, Unresolved::NeedsAuthorization), "{name}: {why:?}");
            // A window says these very words, and offers TIDAL beside them.
            let said = crate::provider::explain(&anyhow::Error::from(why).to_string());
            assert!(said == NEEDS_AUTHORIZATION && plays_in_tidal(&said) && said.contains("Open it in TIDAL"));
        }
    }

    /// Something as long as a song is not a preview, whatever it calls itself: by the length it
    /// says, or by the pieces it really has.
    #[test]
    fn a_preview_as_long_as_a_song_is_not_one() {
        for (name, says, pieces) in [("says", "PT3M48S", 7), ("lists", "PT29.907S", 57)] {
            let (stream, _) = resolved(name, 200, answer(Some("PREVIEW"), &mpd(says, pieces, ""), None));
            assert!(matches!(stream, Err(Unresolved::NeedsAuthorization)), "{name}");
        }
        // "Again until the end" says nothing of how long that is.
        let on_and_on = mpd("PT29S", 7, "").replace(r#"r="6""#, r#"r="-1""#);
        assert!(on_and_on.contains(r#"r="-1""#));
        assert!(matches!(resolved("on", 200, answer(Some("PREVIEW"), &on_and_on, None)).0, Err(Unresolved::NeedsAuthorization)));
        let no_length = mpd("PT29S", 7, "").replace(r#" mediaPresentationDuration="PT29S""#, "").replace(r#"d="176400""#, "");
        assert!(matches!(resolved("unknown", 200, answer(Some("PREVIEW"), &no_length, None)).0, Err(Unresolved::Failed(_))));
        let bare = mpd("PT29S", 7, "").replace("https://", "http://");
        assert!(matches!(resolved("bare", 200, answer(Some("PREVIEW"), &bare, None)).0, Err(Unresolved::Failed(_))));
    }

    /// Encrypted, as the answer says or as the manifest does: refused, a preview too, and only
    /// the manifest was ever asked for.
    #[test]
    fn an_encrypted_song_is_refused() {
        let short = mpd("PT29.907S", 7, "");
        let locks = [json!({"drmSystem": "WIDEVINE", "licenseUrl": "https://x/l"}), json!({"licenseUrl": "https://x/l"}), json!("WIDEVINE"), json!([{"drmSystem": "WIDEVINE"}])];
        let protected = mpd("PT29.907S", 7, r#"<ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc"/>"#);
        let answers = locks.map(|d| answer(Some("PREVIEW"), &short, Some(d))).into_iter().chain([answer(Some("PREVIEW"), &protected, None), answer(Some("FULL"), &short, Some(json!({"drmSystem": "FAIRPLAY"})))]);
        for (i, a) in answers.enumerate() {
            let (stream, asked) = resolved(&format!("locked{i}"), 200, a);
            assert!(matches!(stream, Err(Unresolved::Encrypted)), "{i}: {stream:?}");
            assert_eq!(asked.len(), 1);
        }
    }

    #[test]
    fn what_goes_wrong_is_said_in_words() {
        assert_eq!(resolved("none", 404, json!({})).0.unwrap_err().to_string(), "TIDAL does not have that here.");
        assert_eq!(resolved("trouble", 503, json!({})).0.unwrap_err().to_string(), "TIDAL could not give this song just now.");
        let nobody = std::env::temp_dir().join("rillune-resolve-nobody-is-here");
        assert_eq!(PreviewResolver.resolve(&nobody, "77", Quality::Max).unwrap_err().to_string(), "Sign in to TIDAL first.");
        // An id that is not one never becomes part of an address.
        assert!(asked(&Account::default(), "77/../../users/me", Quality::Low).is_err());
    }
}
