//! A build without a TIDAL client ID shows nothing of TIDAL and asks nothing of it, whatever
//! an earlier build left behind: a sign-in that is still good, a client ID in the settings,
//! TIDAL chosen for the search, a song of TIDAL's in the queue.
//!
//! A program of its own, so that it can have its own folder. Built with a client ID it checks
//! the other side: TIDAL is there.

use rillune_core::{
    model::{Settings, Track},
    provider::{self, Tools},
    source::{Quality, tidal},
    work::Ticket,
};
use std::path::Path;

const LEFT: &str = "LeftFromAnEarlierBuild1";

fn left_behind(data: &Path) -> Settings {
    std::fs::create_dir_all(data).unwrap();
    tidal::Account { access: "invented".into(), refresh: "invented".into(), until: i64::MAX, user: "nobody".into(), country: "NL".into(), client: LEFT.into(), ..Default::default() }.save(data).unwrap();
    Settings { tidal_client: LEFT.into(), music_source: tidal::SOURCE.into(), ..Settings::default() }
}

#[test]
fn a_build_without_a_client_id_shows_nothing_of_tidal() {
    let data = std::env::temp_dir().join(format!("rillune-no-tidal-{}", std::process::id()));
    // SAFETY: the other test of this program looks at no variable. Nothing listens
    // at that address: what is asked of a service fails here, and never reaches it.
    unsafe {
        std::env::set_var("RILLUNE_DATA_DIR", &data);
        std::env::set_var("HTTPS_PROXY", "http://127.0.0.1:9");
        std::env::set_var("HTTP_PROXY", "http://127.0.0.1:9");
    }
    let settings = left_behind(&data);
    assert_eq!(rillune_core::store::data_dir(), data);
    if tidal::OFFERED {
        assert!(tidal::signed_in());
        assert_eq!(tidal::client_id(&settings.tidal_client).as_deref(), Some(LEFT));
        assert_eq!(provider::current_source(&settings.music_source), tidal::SOURCE);
        let _ = std::fs::remove_dir_all(&data);
        return;
    }
    // What the windows ask before they show anything of it.
    assert!(!tidal::signed_in(), "the sign-in that was left is not one here");
    assert_eq!(tidal::client_id(&settings.tidal_client), None);
    assert!(tidal::active_client(&settings.tidal_client).is_none());
    assert!(tidal::trouble().is_none() && tidal::sign_in_page().is_none() && tidal::sign_in_waited().is_none());
    assert_eq!(provider::current_source(&settings.music_source), provider::MUSIC, "the search goes to YouTube Music");

    // A song of it that is still in a list: nothing is asked of TIDAL for it, and what is said
    // names no service this build does not have.
    let song = Track { id: "tidal:track:1".into(), source_id: "1".into(), source: tidal::SOURCE.into(), title: "Low Tide".into(), artist: "Marlow Vane".into(), location: "https://tidal.com/browse/track/1".into(), ..Track::default() };
    let e = provider::prepare(&Tools::default(), &song, &data.join("cache"), false, Quality::Max, &|| false).err().expect("it does not play").to_string();
    assert_eq!(e, provider::ABSENT);
    let e = provider::search(&Tools::default(), "low tide", tidal::SOURCE, &Ticket::detached()).err().map(|e| e.to_string()).unwrap_or_default();
    for said in [provider::ABSENT, &e] {
        assert!(!said.to_lowercase().contains("tidal"), "{said}");
    }
    // The sign-in was not used, renewed or thrown away: a build that has TIDAL finds it again.
    assert_eq!(tidal::Account::load(&data).unwrap().access, "invented");
    let _ = std::fs::remove_dir_all(&data);
}

/// Every place the performance mode's window and the phone's player speak of TIDAL without
/// being asked first whether this build has it is a mistake waiting to be seen: the groups of
/// settings, the first screens and the phone's sign-in are behind `OFFERED`, and the rest
/// behind `signed_in`, which is never true here.
#[test]
fn the_windows_ask_whether_tidal_is_there() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // Without the spaces and the ends of the lines, which are nobody's business here.
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap().split_whitespace().collect::<String>();
    let prefs = read("rillune-slim/src/prefs.rs");
    assert!(prefs.contains(r#"ifsource::tidal::OFFERED{out.push(group("TIDAL",tidal_rows(app)));"#));
    assert_eq!(prefs.matches("tidal_rows(app)").count(), 1, "the TIDAL settings are drawn in one place");
    assert!(prefs.contains("iftidal_in{sources.push((source::tidal::SOURCE,source::tidal::SOURCE));"));
    assert!(read("rillune-slim/src/home.rs").contains("app.searched()==rillune_core::source::tidal::SOURCE&&rillune_core::source::tidal::signed_in()"));
    // The first screens and What is new say nothing of it, in any build; the phone's asks first.
    assert!(!read("rillune-slim/ui/welcome.slint").to_lowercase().contains("tidal"));
    let phone = read("../mobile/lib/welcome.dart");
    let named = phone.matches("item('tidal'").count();
    assert_eq!(named, phone.matches("if(App.it.phone['tidal_offered']==true)item('tidal'").count(), "the phone asks before it names it");
    assert!(read("rillune-mobile/src/player.rs").contains(r#""tidal":{"offered":rillune_core::source::tidal::OFFERED"#));
}
