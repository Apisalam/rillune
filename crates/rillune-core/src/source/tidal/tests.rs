use super::api::unreached;
use super::auth::DESKTOP_ADDRESS;
use super::catalogue::{favourites_count, followers};
use super::*;
use base64::Engine as _;
use serde_json::json;

#[test]
fn pkce_is_as_the_standard_says() {
    // RFC 7636, appendix B.
    assert_eq!(challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    let p = Pkce::new();
    assert!(p.verifier.len() >= 43 && p.verifier.len() <= 128 && challenge_of(&p.verifier) == p.challenge);
    assert_ne!(Pkce::new().verifier, p.verifier);
    let u = sign_in_url("abc", "http://127.0.0.1:47812/tidal", &p);
    assert!(u.starts_with("https://login.tidal.com/authorize?") && u.contains("code_challenge_method=S256") && u.contains("client_id=abc") && !u.contains("secret"));
    assert!(u.contains("scope=user.read+playback+search.read+collection.read+playlists.read&"), "nothing more is asked for than is used: {u}");
}

/// The address the phone's app is opened for, and a code that carries a `+`.
#[test]
fn the_answer_of_tidals_page_is_read() {
    let (code, state) = pasted("rillune://tidal?code=a%2Bb&state=s").unwrap();
    assert_eq!((code.as_str(), state.as_deref()), ("a+b", Some("s")));
    assert!(pasted("rillune://tidal?error=access_denied").unwrap_err().to_string().contains("left before signing in"));
}

/// An address out of a browser's bar comes back in more shapes than one, and the sign-in
/// has to read all of them: TIDAL lands the browser on an address with no page behind it,
/// so the listener copies what is left in the bar.
#[test]
fn an_address_from_a_browser_is_read_however_it_comes() {
    let (code, state) = pasted("https://tidal.com/android/login/auth?code=Ab9-_x&state=s1").unwrap();
    assert_eq!((code.as_str(), state.as_deref()), ("Ab9-_x", Some("s1")));
    // Written behind a `#` instead, and with the quotes a browser puts around a selection.
    assert_eq!(pasted("https://tidal.com/login/auth#code=xy123456&state=s2").unwrap().0, "xy123456");
    assert_eq!(pasted("  \"http://127.0.0.1:47812/tidal?code=q1&state=s3\" ").unwrap().0, "q1");
    // The code inside an address that was itself put into a query.
    assert_eq!(pasted("https://tidal.com/go?redirect_uri=https%3A%2F%2Ftidal.com%2Fcb%3Fcode%3Ddeep42%26state%3Ds4").unwrap().0, "deep42");
    // The code alone, which is what is left when only part of an address was copied.
    assert_eq!(pasted("onlycode1234").unwrap(), ("onlycode1234".into(), None));
    // TIDAL's page saying no, and a bar with nothing of the sign-in in it.
    assert!(pasted("http://127.0.0.1:47812/tidal?error=access_denied&state=s5").unwrap_err().to_string().contains("left before signing in"));
    assert!(pasted("https://tidal.com/android/login/auth").is_err());
    assert!(pasted("   ").is_err());
}

/// A sign-in that started can be finished by a pasted address, and one code is spent once.
#[test]
fn a_pasted_address_finishes_the_sign_in_that_started() {
    let _alone = alone();
    let dir = std::env::temp_dir().join(format!("rillune-tidal-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let opened = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let page = begin_sign_in("cid", DESKTOP_REDIRECT, |url| *opened.lock().unwrap_or_else(|p| p.into_inner()) = url.to_owned());
    assert!(opened.lock().unwrap_or_else(|p| p.into_inner()).contains("client_id=cid"));
    assert_eq!(sign_in_page().as_deref(), Some(page.as_str()));
    assert!(sign_in_waited().is_some());
    // An answer of an earlier sign-in is turned away before anything reaches TIDAL.
    let why = paste_sign_in(&dir, "https://tidal.com/android/login/auth?code=nope&state=not-mine").unwrap_err().to_string();
    assert!(why.contains("earlier sign-in"), "{why}");
    cancel_sign_in();
    assert!(sign_in_page().is_none() && sign_in_waited().is_none());
    assert!(paste_sign_in(&dir, "code=nope").unwrap_err().to_string().contains("No sign-in is waiting"));
    // An address pasted after the browser brought the answer back says so, instead of looking broken.
    Account { access: "a".into(), refresh: "r".into(), ..Account::default() }.save(&dir).unwrap();
    let why = paste_sign_in(&dir, "code=nope").unwrap_err().to_string();
    assert!(why.contains("already"), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The little page Rillune answers the browser on, and what the wait gives back when the
/// listener gives up on the sign-in instead. Its own address, so it waits for a run alone.
#[test]
#[ignore = "wants 127.0.0.1:47812 to itself"]
fn the_page_answers_on_its_own_address() {
    use std::io::{Read, Write};
    let dir = std::env::temp_dir().join(format!("rillune-tidal-page-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    begin_sign_in("cid", DESKTOP_REDIRECT, |_| {});
    let waited = std::thread::spawn({
        let here = dir.clone();
        move || wait_for_sign_in(&here)
    });
    // The page itself is asked for, with no code in it, so nothing reaches TIDAL: what comes
    // back is Rillune saying there was no code, and the sign-in waiting on afterwards.
    let mut answer = String::new();
    for _ in 0..30 {
        if let Ok(mut here) = std::net::TcpStream::connect(DESKTOP_ADDRESS) {
            let _ = here.write_all(b"GET /tidal HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
            let mut all = String::new();
            if here.read_to_string(&mut all).is_ok() && all.contains("200 OK") {
                answer = all;
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(answer.contains("No code could be found"), "the page did not answer: {answer}");
    // Giving up ends the wait, with no account to give back.
    cancel_sign_in();
    let why = waited.join().unwrap().unwrap_err().to_string();
    assert!(why.contains("not finished"), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page somewhere can send the browser to Rillune's address with a code of its own, and an
/// earlier sign-in's tab can still answer. Neither is taken for this sign-in, and neither ends it.
#[test]
#[ignore = "wants 127.0.0.1:47812 to itself"]
fn an_answer_that_is_not_for_this_sign_in_is_passed_over() {
    use std::io::{Read, Write};
    let _alone = alone();
    let dir = std::env::temp_dir().join(format!("rillune-tidal-stray-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    begin_sign_in("cid", DESKTOP_REDIRECT, |_| {});
    let waited = std::thread::spawn({
        let here = dir.clone();
        move || wait_for_sign_in(&here)
    });
    for stray in ["/tidal?code=somebody-elses", "/tidal?code=somebody-elses&state=another"] {
        let mut answer = String::new();
        for _ in 0..30 {
            if let Ok(mut here) = std::net::TcpStream::connect(DESKTOP_ADDRESS) {
                let _ = here.write_all(format!("GET {stray} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes());
                if here.read_to_string(&mut answer).is_ok() && !answer.is_empty() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(answer.contains("not for Rillune"), "{stray}: {answer}");
        assert!(!waited.is_finished() && sign_in_page().is_some(), "{stray} ended the sign-in");
    }
    cancel_sign_in();
    assert!(waited.join().unwrap().unwrap_err().to_string().contains("not finished"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_search_answer_becomes_songs() {
    let v = json!({
        "data": {"id": "q", "type": "searchResults"},
        "included": [
            {"id": "77", "type": "tracks", "attributes": {"title": "Late Trains", "duration": "PT3M48S", "isrc": "XX123", "explicit": false, "mediaTags": ["LOSSLESS", "HIRES_LOSSLESS"]},
             "relationships": {"artists": {"data": [{"id": "5", "type": "artists"}]}, "albums": {"data": [{"id": "9", "type": "albums"}]}}},
            {"id": "5", "type": "artists", "attributes": {"name": "The Low Suns"}},
            {"id": "9", "type": "albums", "attributes": {"title": "Late Trains"}, "relationships": {"coverArt": {"data": [{"id": "a1", "type": "artworks"}]}}},
            {"id": "a1", "type": "artworks", "attributes": {"files": [{"href": "https://resources.tidal.com/x/160.jpg", "meta": {"width": 160}}, {"href": "https://resources.tidal.com/x/640.jpg", "meta": {"width": 640}}, {"href": "https://resources.tidal.com/x/1280.jpg", "meta": {"width": 1280}}]}}
        ]
    });
    let t = &tracks_of(&v)[0];
    assert_eq!((t.id.as_str(), t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("tidal:77", "Late Trains", "The Low Suns", "Late Trains"));
    assert_eq!((t.duration, t.isrc.as_str(), t.thumbnail.as_str()), (228., "XX123", "https://resources.tidal.com/x/640.jpg"));
    assert!(is_tidal(t) && t.quality.contains("HIRES"));
    assert_eq!(seconds("PT1H2M3S"), 3723.);
}

#[test]
fn a_preview_or_an_encrypted_song_is_not_passed_off_as_the_song() {
    let full = manifest_of(&json!({"data": {"attributes": {"uri": "https://x/m.mpd", "formats": ["FLAC"], "trackPresentation": "FULL", "trackAudioNormalizationData": {"replayGain": -7.5}}}}));
    assert_eq!((full.preview.is_none(), full.encrypted, full.replay_gain), (true, false, Some(-7.5)));
    let preview = manifest_of(&json!({"data": {"attributes": {"uri": "https://x/m.mpd", "trackPresentation": "PREVIEW", "previewReason": "FULL_REQUIRES_SUBSCRIPTION"}}}));
    assert_eq!(preview.preview.as_deref(), Some("FULL_REQUIRES_SUBSCRIPTION"));
    let locked = manifest_of(&json!({"data": {"attributes": {"uri": "https://x/m.mpd", "drmData": {"drmSystem": "WIDEVINE", "licenseUrl": "https://x/l"}}}}));
    assert!(locked.encrypted);
}

#[test]
fn a_dash_manifest_gives_its_pieces_in_order() {
    let mpd = r#"<MPD><Period><AdaptationSet><Representation id="FLAC"><SegmentTemplate timescale="44100" initialization="https://sp/0.mp4?token=a&amp;b=1" media="https://sp/$Number$.mp4?token=a" startNumber="1"><SegmentTimeline><S d="176128" r="2"/><S d="90000"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
    let s = segments(mpd, "https://sp").unwrap();
    assert_eq!(s, ["https://sp/0.mp4?token=a&b=1", "https://sp/1.mp4?token=a", "https://sp/2.mp4?token=a", "https://sp/3.mp4?token=a", "https://sp/4.mp4?token=a"]);
    assert!(segments("<MPD/>", "").is_err());
}

#[test]
fn a_collection_keeps_its_own_order_and_pictures() {
    let art = |id: &str, w: i64| json!({"type": "artworks", "id": id, "attributes": {"files": [{"href": format!("https://resources.tidal.com/{id}/{w}"), "meta": {"width": w}}, {"href": format!("https://resources.tidal.com/{id}/80"), "meta": {"width": 80}}]}});
    let track = |id: &str, title: &str| json!({"type": "tracks", "id": id, "attributes": {"title": title, "duration": "PT3M"}, "relationships": {"artists": {"data": [{"id": "a1"}]}, "albums": {"data": [{"id": "al1"}]}}});
    let v = json!({
        "data": [{"id": "2", "type": "tracks"}, {"id": "1", "type": "tracks"}],
        "included": [track("1", "Older"), track("2", "Newer"), {"type": "artists", "id": "a1", "attributes": {"name": "Somebody"}},
            {"type": "albums", "id": "al1", "attributes": {"title": "Record"}, "relationships": {"coverArt": {"data": [{"id": "c1"}]}}}, art("c1", 640)]
    });
    let songs = tracks_in_order(&v);
    assert_eq!(songs.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Newer", "Older"]);
    assert_eq!((songs[0].artist.as_str(), songs[0].album.as_str(), songs[0].thumbnail.as_str()), ("Somebody", "Record", "https://resources.tidal.com/c1/640"));
}

#[test]
#[ignore = "reaches TIDAL with the account signed in on this computer"]
fn live_your_tidal_is_read() {
    let account = fresh(&crate::store::data_dir()).unwrap();
    let shelves = yours(&account);
    for s in &shelves {
        println!("{}: {} ({})", s.title, s.cards.len(), s.cards.iter().filter(|c| !c.thumbnail.is_empty()).count());
    }
    assert_eq!(shelves.len(), 1, "one row");
    let row = &shelves[0];
    assert_eq!((row.title.as_str(), row.cards[0].id.as_str(), row.more.as_str()), ("Your collection", "tidal:favourites", "tidal:collection"));
    println!("  first: {} ({})", row.cards[0].title, row.cards[0].subtitle);
    let keys = [row.more.clone(), row.cards[0].id.clone(), row.cards[1].id.clone(), row.cards.last().unwrap().id.clone()];
    for key in keys {
        let p = page(&account, &key).unwrap();
        println!("  {key}: {} by {}, {} songs, {} shelves, picture {}", p.title, p.subtitle, p.tracks.len(), p.shelves.len(), !p.thumbnail.is_empty());
        assert!(!p.tracks.is_empty() && !p.title.is_empty());
    }
}

#[test]
#[ignore = "reaches TIDAL with the account signed in on this computer"]
fn live_a_search_opens_artists_and_records() {
    let account = fresh(&crate::store::data_dir()).unwrap();
    let found = search_cards(&account, "hozier").unwrap();
    for k in [crate::source::Kind::Artist, crate::source::Kind::Album, crate::source::Kind::Playlist] {
        let of: Vec<_> = found.iter().filter(|c| c.kind == k).collect();
        println!("{}: {} ({} with pictures) {:?}", k.label(), of.len(), of.iter().filter(|c| !c.thumbnail.is_empty()).count(), of.iter().take(3).map(|c| (&c.title, &c.subtitle)).collect::<Vec<_>>());
        assert!(!of.is_empty(), "{}", k.label());
    }
    let artist = found.iter().find(|c| c.kind == crate::source::Kind::Artist).unwrap();
    let p = page(&account, &artist.id).unwrap();
    println!("{}: {} | {} songs | {:?}", p.title, p.subtitle, p.tracks.len(), p.shelves.iter().map(|s| (&s.title, s.cards.len())).collect::<Vec<_>>());
    assert!(!p.tracks.is_empty() && p.shelves.len() == 2 && !p.thumbnail.is_empty());
    // A song of theirs leads on to its record and its artist, on TIDAL.
    let song = &p.tracks[0];
    assert!(song.album_id.starts_with("tidal:album:") && song.artist_id.starts_with("tidal:artist:"), "{song:?}");
    let record = page(&account, &song.album_id).unwrap();
    println!("{} -> {} ({} songs)", song.title, record.title, record.tracks.len());
    assert!(!record.tracks.is_empty());
}

/// A build without Rillune's client ID shows nothing of TIDAL, whatever is set or stored.
#[test]
fn a_build_without_the_client_id_has_no_tidal() {
    if !OFFERED {
        assert_eq!(client_id("typed-in-settings"), None);
        assert!(!signed_in());
    } else {
        // One built with an ID has it; one built with another word in its place asks for it.
        let built = checked(option_env!("RILLUNE_TIDAL_CLIENT_ID").unwrap_or_default()).ok();
        assert_eq!(client_id(""), built);
        assert_eq!(client_id("InventedForATest01").as_deref(), Some("InventedForATest01"));
    }
}

#[test]
fn pages_open_on_tidal_itself() {
    assert_eq!(web("tidal:album:12").as_deref(), Some("https://tidal.com/browse/album/12"));
    assert_eq!(web("tidal:artist:5048458").as_deref(), Some("https://tidal.com/browse/artist/5048458"));
    assert_eq!(web("tidal:playlist:ab-cd").as_deref(), Some("https://tidal.com/browse/playlist/ab-cd"));
    assert_eq!(web("tidal:favourites"), None);
    assert_eq!(web("tidal:collection"), None);
    assert_eq!(web("MPREb_x"), None);
}

#[test]
fn tidal_shares_a_queue_with_own_files_only() {
    let song = |id: &str, source: &str| Track { id: id.into(), source: source.into(), ..Track::default() };
    let list = vec![song("yt1", "YouTube Music"), song("f1", "Local"), song("tidal:1", "TIDAL"), song("sc1", "SoundCloud"), song("tidal:2", "TIDAL")];
    // Starting on a TIDAL song: other services leave, the listener's file stays.
    let (kept, at, gone) = apart(list.clone(), 2);
    assert_eq!(kept.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["f1", "tidal:1", "tidal:2"]);
    assert_eq!((kept[at].id.as_str(), gone), ("tidal:1", 2));
    // Starting on another service: TIDAL leaves.
    let (kept, at, gone) = apart(list.clone(), 3);
    assert_eq!(kept.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["yt1", "f1", "sc1"]);
    assert_eq!((kept[at].id.as_str(), gone), ("sc1", 2));
    // On one's own file, the first service in the list decides.
    let (kept, _, _) = apart(list, 1);
    assert!(kept.iter().all(|t| !is_tidal(t)));
    // Nothing to part: nothing changes.
    let own = vec![song("f1", "Local"), song("f2", "Local")];
    assert_eq!(apart(own, 1).2, 0);
    // A queue keeps the playing song's side, and where it is.
    let mut q = crate::model::Queue { tracks: vec![song("yt1", "YouTube Music"), song("tidal:1", "TIDAL"), song("f1", "Local"), song("yt2", "YouTube Music")], current: Some(1), ..Default::default() };
    assert_eq!(q.keep_apart(), 2);
    assert_eq!(q.current().map(|t| t.id.as_str()), Some("tidal:1"));
}

#[test]
fn it_says_that_it_is_a_service_and_not_a_copy() {
    assert!(ABOUT.contains("TIDAL service") && ABOUT.contains("not a local copy"), "{ABOUT}");
}

#[test]
fn followers_are_said_in_words() {
    assert_eq!(followers(0), "");
    assert_eq!(followers(1), "1 follower");
    assert_eq!(followers(412), "412 followers");
    assert_eq!(followers(8_412), "8,412 followers");
    assert_eq!(followers(84_120), "84K followers");
    assert_eq!(followers(1_000_000), "1M followers");
    assert_eq!(followers(1_240_000), "1.2M followers");
}

#[test]
fn favourites_are_counted_in_words() {
    assert_eq!([favourites_count(1, false), favourites_count(40, false), favourites_count(100, true), favourites_count(1, true)], ["1 song", "40 songs", "100+ songs", "1+ songs"]);
}

#[test]
#[ignore = "reaches TIDAL with the account signed in on this computer"]
fn live_whole_tracks_and_their_quality() {
    let data = crate::store::data_dir();
    let account = renew(&data, &fresh(&data).unwrap()).unwrap();
    let t = search(&account, "sweater weather the neighbourhood").unwrap().into_iter().next().unwrap();
    let id = t.id.trim_start_matches("tidal:");
    for q in [crate::source::Quality::Max, crate::source::Quality::High] {
        let m = manifest(&account, id, q, true).unwrap();
        println!("{:?}: {} (track {id}) presented {:?}, formats {:?}, encrypted {}, {:?}", q, t.title, m.preview.as_deref().unwrap_or("FULL"), m.formats, m.encrypted, sound_of(&m.mpd));
    }
}

/// What went wrong with TIDAL is said in words, never as a status and an address: no line,
/// a sign-in taken back, a plan without it, too many questions, TIDAL itself in trouble.
#[test]
fn tidal_says_what_went_wrong_in_plain_words() {
    let said = |status| Refused::of(status).to_string();
    assert_eq!(said(401), "TIDAL asks you to sign in again.");
    assert_eq!(said(403), "Your TIDAL plan does not include this.");
    assert!(said(429).contains("wait a moment"));
    assert!(said(503).contains("having trouble"));
    assert_eq!(said(418), "TIDAL could not answer that just now.");
    // A song is turned away for TIDAL's trouble by its status, not by "500" in the address.
    let e: anyhow::Error = Refused::of(502).into();
    assert!(e.downcast_ref::<Refused>().is_some_and(|r| r.status >= 500));
    // No line at all: nothing listens on port 9 here.
    let offline = crate::source::http::client().get("http://127.0.0.1:9/v2/searchResults").send().map_err(unreached).unwrap_err().to_string();
    assert!(offline.starts_with("TIDAL could not be reached") || offline.starts_with("TIDAL took too long"), "{offline}");
    for e in [offline, said(403), said(401)] {
        assert!(!e.contains("http") && !e.contains("tidal.com"), "{e}");
        // The words a window shows for an error are these words, untouched.
        assert_eq!(crate::provider::explain(&e), e);
    }
}

#[test]
fn flac_is_taken_out_of_its_mp4_pieces() {
    let b = |kind: &[u8], inside: &[u8]| -> Vec<u8> { [&((inside.len() + 8) as u32).to_be_bytes()[..], kind, inside].concat() };
    let info = [&[0x80u8, 0, 0, 3][..], b"abc"].concat();
    let dfla = b(b"dfLa", &[&[0u8; 4][..], &info].concat());
    let init = [b(b"ftyp", b"iso6"), b(b"moov", &b(b"fLaC", &[&[0u8; 28][..], &dfla].concat()))].concat();
    assert_eq!(flac_of_piece(0, init).unwrap(), [&b"fLaC"[..], &info].concat());
    let media = [b(b"styp", b"msdh"), b(b"moof", b"x"), b(b"mdat", b"FRAMES")].concat();
    assert_eq!(flac_of_piece(1, media).unwrap(), b"FRAMES");
    assert!(flac_of_piece(2, b(b"moof", b"x")).is_err());
}

#[test]
fn a_manifest_sent_in_the_answer_is_read_with_its_sound() {
    let mpd = r#"<MPD mediaPresentationDuration="PT29.907S"><Period><AdaptationSet><Representation id="FLAC,44100,16" codecs="flac" bandwidth="899149" audioSamplingRate="44100"><SegmentTemplate initialization="https://sp/0.mp4" media="https://sp/$Number$.mp4"><SegmentTimeline><S d="1"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
    let uri = format!("data:application/dash+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(mpd));
    let m = manifest_of(&json!({"data": {"attributes": {"uri": uri, "trackPresentation": "PREVIEW", "previewReason": "FULL_REQUIRES_HIGHER_ACCESS_TIER"}}}));
    assert_eq!(m.mpd, mpd);
    assert_eq!(sound_of(&m.mpd), Sound { seconds: 29.907, sample_rate: 44100, bit_depth: 16, kbps: 899 });
    assert_eq!(segments(&m.mpd, "").unwrap().len(), 2);
}

/// Every address of TIDAL's that the program names is one that `docs/tidal/endpoints.md` tells
/// a reviewer of: its web interface, signing in, its site and its pictures, and no other.
#[test]
fn only_the_addresses_a_reviewer_is_told_of_are_in_the_program() {
    fn look(dir: &std::path::Path, found: &mut std::collections::BTreeSet<String>) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
            if f.is_dir() {
                look(&f, found);
            } else if f.extension().is_some_and(|e| e == "rs" || e == "slint" || e == "dart") {
                let text = std::fs::read_to_string(&f).unwrap_or_default();
                for (at, _) in text.match_indices(".tidal.com") {
                    let name = text[..at].rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '-').next().unwrap_or_default();
                    if !name.is_empty() {
                        found.insert(name.to_owned());
                    }
                }
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = std::collections::BTreeSet::new();
    for part in ["src", "crates", "mobile/lib"] {
        look(&root.join(part), &mut found);
    }
    // `listen` is only refused (`download`).
    assert_eq!(found.into_iter().collect::<Vec<_>>(), ["auth", "developer", "listen", "login", "openapi", "resources"]);
}
