//! Which sources there are, and how far each has come. Nothing of a source runs until
//! the listener picks it, and nothing signs in until they press the button.

use super::{AudioSourceProvider, Host, LoginHost, Registration, local_files};
use crate::{model::Track, source::RemoteStream, work::Ticket};
use anyhow::{Context, Result};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

/// How far a source has come.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Known by name only: none of its code has run.
    #[default]
    NotStarted,
    SignedOut,
    SigningIn,
    Ready,
    Failed(String),
}

/// A source, for a list of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub id: &'static str,
    pub name: &'static str,
    pub state: State,
}

struct Entry {
    about: Registration,
    made: Option<Arc<dyn AudioSourceProvider>>,
    state: State,
}

/// The names of what is built in, which an attached source may not take.
const TAKEN: [&str; 7] =
    ["YouTube Music", "YouTube", "SoundCloud", "Spotify", "Internet Archive", "Your music server", "Imported playlist"];

pub struct SourceManager {
    data: PathBuf,
    entries: Mutex<Vec<Entry>>,
}

/// The one manager of this program.
pub fn manager() -> &'static SourceManager {
    static ONE: OnceLock<SourceManager> = OnceLock::new();
    ONE.get_or_init(|| SourceManager::new(crate::store::data_dir()))
}

impl SourceManager {
    /// With the music on this computer, and nothing else.
    pub fn new(data: PathBuf) -> Self {
        let manager = Self { data, entries: Mutex::default() };
        let _ = manager.register(local_files::provider());
        manager
    }

    /// Make a source known. None of its code runs.
    pub fn register(&self, about: Registration) -> Result<()> {
        anyhow::ensure!(
            !about.id.is_empty() && about.id.len() <= 32 && about.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "{:?} is not an id: use a-z, 0-9 and -.",
            about.id
        );
        anyhow::ensure!(!about.name.trim().is_empty() && !TAKEN.iter().any(|t| t.eq_ignore_ascii_case(about.name.trim())), "{:?} is already a source's name.", about.name);
        let mut entries = self.entries();
        anyhow::ensure!(!entries.iter().any(|e| e.about.id == about.id || e.about.name == about.name), "There are two sources called {:?}.", about.name);
        entries.push(Entry { about, made: None, state: State::NotStarted });
        Ok(())
    }

    pub fn sources(&self) -> Vec<Info> {
        self.entries().iter().map(|e| Info { id: e.about.id, name: e.about.name, state: e.state.clone() }).collect()
    }

    /// The attached source a song or the source row names, if it is one of these.
    pub fn named(&self, name: &str) -> Option<Info> {
        self.sources().into_iter().find(|i| i.name == name)
    }

    /// The listener picked this source: it is made, if it was not yet.
    pub fn select(&self, id: &str) -> Result<State> {
        let (make, host) = {
            let entries = self.entries();
            let entry = entries.iter().find(|e| e.about.id == id).context("There is no such source.")?;
            if entry.made.is_some() {
                return Ok(entry.state.clone());
            }
            (entry.about.make, Host { folder: self.data.join("plugins").join(id), database: self.data.join("library.sqlite") })
        };
        // Made outside the lock: a slow provider holds up only itself.
        let made = guarded(|| make(host)).and_then(|p| Ok((guarded(|| Ok(p.is_authenticated()))?, p)));
        self.put(id, |entry| match made {
            Ok((signed_in, provider)) if entry.made.is_none() => {
                entry.made = Some(provider);
                entry.state = if signed_in { State::Ready } else { State::SignedOut };
            }
            Ok(_) => {}
            Err(e) => entry.state = State::Failed(e.to_string()),
        })
    }

    /// The listener pressed Sign in.
    pub fn login(&self, id: &str, with: &dyn LoginHost, ticket: &Ticket) -> Result<State> {
        self.select(id)?;
        let provider = self.provider(id)?;
        self.put(id, |e| e.state = State::SigningIn)?;
        let done = guarded(|| {
            provider.login(with, ticket)?;
            anyhow::ensure!(provider.is_authenticated(), "The sign-in was not finished.");
            Ok(())
        });
        let state = match &done {
            Ok(()) => State::Ready,
            Err(_) if ticket.canceled() => State::SignedOut,
            Err(e) => State::Failed(e.to_string()),
        };
        let state = self.put(id, |e| e.state = state)?;
        crate::better::forget();
        done.map(|()| state)
    }

    pub fn logout(&self, id: &str) -> Result<State> {
        let provider = self.provider(id)?;
        let done = guarded(|| provider.logout());
        let state = self.put(id, |e| e.state = State::SignedOut)?;
        crate::better::forget();
        done.map(|()| state)
    }

    /// Songs from a source that is ready. One that is not is never started for this.
    pub fn search(&self, id: &str, query: &str, ticket: &Ticket) -> Result<Vec<Track>> {
        let (info, provider) = self.ready(id)?;
        let found = guarded(|| provider.search(query, ticket)).inspect_err(|_| self.look_again(id))?;
        Ok(found.into_iter().filter(|t| !t.id.is_empty()).take(500).map(|t| dressed(&info, t)).collect())
    }

    /// The song with its audio, right before it is played.
    pub fn get_stream_url(&self, id: &str, track_id: &str, ticket: &Ticket) -> Result<Track> {
        let (_, provider) = self.ready(id)?;
        let track = guarded(|| provider.get_stream_url(track_id, ticket)).inspect_err(|_| self.look_again(id))?;
        if let Some(stream) = &track.stream {
            stream.sound()?;
        }
        Ok(track)
    }

    /// An address that works, and how to ask for the next one.
    pub fn stream(&'static self, id: &'static str, track_id: &str, ticket: &Ticket) -> Result<(Track, Option<(RemoteStream, crate::pcm::Renew)>)> {
        let mut track = self.get_stream_url(id, track_id, ticket)?;
        let Some(stream) = track.stream.take() else { return Ok((track, None)) };
        let stream = stream.check()?;
        let wanted = track_id.to_owned();
        let renew: crate::pcm::Renew = Arc::new(move || {
            let track = self.get_stream_url(id, &wanted, &Ticket::detached())?;
            track.stream.context("The source has no address for that song any more.")?.check()
        });
        Ok((track, Some((stream, renew))))
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn put(&self, id: &str, change: impl FnOnce(&mut Entry)) -> Result<State> {
        let mut entries = self.entries();
        let entry = entries.iter_mut().find(|e| e.about.id == id).context("There is no such source.")?;
        change(entry);
        match &entry.state {
            State::Failed(why) if entry.made.is_none() => anyhow::bail!("{why}"),
            state => Ok(state.clone()),
        }
    }
    fn provider(&self, id: &str) -> Result<Arc<dyn AudioSourceProvider>> {
        self.entries().iter().find(|e| e.about.id == id).and_then(|e| e.made.clone()).context("That source has not been started.")
    }
    fn ready(&self, id: &str) -> Result<(Info, Arc<dyn AudioSourceProvider>)> {
        let entries = self.entries();
        let entry = entries.iter().find(|e| e.about.id == id).context("There is no such source.")?;
        let info = Info { id: entry.about.id, name: entry.about.name, state: entry.state.clone() };
        match (&entry.made, &entry.state) {
            (Some(provider), State::Ready) => Ok((info, provider.clone())),
            (_, State::SigningIn) => anyhow::bail!("Finish signing in to {} first.", info.name),
            _ => anyhow::bail!("Sign in to {} in Settings to play this.", info.name),
        }
    }
    /// After a failure: perhaps the sign-in has run out.
    fn look_again(&self, id: &str) {
        let signed_out = self.provider(id).is_ok_and(|p| guarded(|| Ok(p.is_authenticated())).is_ok_and(|yes| !yes));
        if signed_out {
            let _ = self.put(id, |e| e.state = State::SignedOut);
        }
    }
}

/// A song as the library knows it: an id no other source has, the source's name, and
/// nothing that was only for playing.
fn dressed(info: &Info, mut t: Track) -> Track {
    t.stream = None;
    if info.id == "local" {
        return t;
    }
    t.source_id = std::mem::take(&mut t.id);
    t.id = format!("{}:{}", info.id, t.source_id);
    t.source = info.name.into();
    t.location.clear();
    t
}

/// A provider that fails, by an error or by a panic, fails alone.
fn guarded<T>(call: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| Err(anyhow::anyhow!("The source stopped unexpectedly.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    static MADE: AtomicUsize = AtomicUsize::new(0);
    static LOGINS: AtomicUsize = AtomicUsize::new(0);
    const SECRET: &str = "https://music.example.com/a.flac?token=secret";

    struct Counting(Host);
    impl AudioSourceProvider for Counting {
        fn is_authenticated(&self) -> bool {
            self.0.kept("token").is_some()
        }
        fn login(&self, with: &dyn LoginHost, _: &Ticket) -> Result<()> {
            LOGINS.fetch_add(1, SeqCst);
            with.open("https://example.com/sign-in");
            self.0.keep("token", "t")
        }
        fn logout(&self) -> Result<()> {
            self.0.keep("token", "")
        }
        fn search(&self, query: &str, _: &Ticket) -> Result<Vec<Track>> {
            assert_ne!(query, "panic");
            Ok(vec![Track {
                id: "7".into(),
                title: query.into(),
                location: "/etc/passwd".into(),
                stream: Some(RemoteStream { url: SECRET.into(), ..RemoteStream::default() }),
                ..Track::default()
            }])
        }
        fn get_stream_url(&self, id: &str, _: &Ticket) -> Result<Track> {
            let url = match id {
                "7" => SECRET,
                "file" => "file:///C:/Windows/win.ini",
                _ => anyhow::bail!("no such song"),
            };
            Ok(Track { stream: Some(RemoteStream { url: url.into(), ..RemoteStream::default() }), ..Track::default() })
        }
    }
    struct Quiet(Mutex<Vec<String>>);
    impl LoginHost for Quiet {
        fn open(&self, url: &str) {
            self.0.lock().unwrap().push(url.into());
        }
        fn say(&self, _: &str) {}
    }
    fn counting() -> Registration {
        Registration {
            id: "counting",
            name: "Counting",
            make: |host| {
                MADE.fetch_add(1, SeqCst);
                Ok(Arc::new(Counting(host)))
            },
        }
    }
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rillune-plugin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn nothing_runs_until_it_is_picked_and_nothing_signs_in_until_asked() {
        let m = SourceManager::new(folder("lazy"));
        m.register(counting()).unwrap();
        let ticket = Ticket::detached();
        let host = Quiet(Mutex::default());
        assert_eq!(m.named("Counting").unwrap().state, State::NotStarted);
        // Neither a search nor a saved song from it starts it.
        assert!(m.search("counting", "x", &ticket).unwrap_err().to_string().contains("Sign in to Counting"));
        assert!(m.get_stream_url("counting", "7", &ticket).is_err());
        assert_eq!(MADE.load(SeqCst), 0);
        // Picking it makes it, once, and does not sign in.
        assert_eq!(m.select("counting").unwrap(), State::SignedOut);
        assert_eq!(m.select("counting").unwrap(), State::SignedOut);
        assert_eq!((MADE.load(SeqCst), LOGINS.load(SeqCst)), (1, 0));
        assert!(m.search("counting", "x", &ticket).is_err());
        // Signing in does.
        assert_eq!(m.login("counting", &host, &ticket).unwrap(), State::Ready);
        assert_eq!((MADE.load(SeqCst), LOGINS.load(SeqCst)), (1, 1));
        assert_eq!(*host.0.lock().unwrap(), ["https://example.com/sign-in"]);

        let found = m.search("counting", "Song", &ticket).unwrap();
        assert_eq!((found[0].id.as_str(), found[0].source_id.as_str(), found[0].source.as_str()), ("counting:7", "7", "Counting"));
        assert!(found[0].stream.is_none() && found[0].location.is_empty(), "nothing that was only for playing is kept");
        // Where the audio is goes to the player, and into nothing that is written or printed.
        let track = m.get_stream_url("counting", "7", &ticket).unwrap();
        assert_eq!(track.stream.as_ref().unwrap().url, SECRET);
        assert!(!serde_json::to_string(&track).unwrap().contains("secret") && !format!("{track:?}").contains("secret"));
        assert!(m.get_stream_url("counting", "file", &ticket).unwrap_err().to_string().contains("not on the web"));

        assert_eq!(m.logout("counting").unwrap(), State::SignedOut);
        assert!(m.search("counting", "x", &ticket).is_err());
        // A sign-in that was kept is there again after a restart, once it is picked.
        m.login("counting", &host, &ticket).unwrap();
        let again = SourceManager::new(m.data.clone());
        again.register(counting()).unwrap();
        assert_eq!(again.named("Counting").unwrap().state, State::NotStarted);
        assert_eq!(again.select("counting").unwrap(), State::Ready);
    }

    #[test]
    fn a_provider_that_panics_takes_nothing_with_it() {
        let m = SourceManager::new(folder("panic"));
        m.register(Registration { id: "broken", name: "Broken", make: |_| panic!("on purpose") }).unwrap();
        assert!(m.select("broken").unwrap_err().to_string().contains("stopped unexpectedly"));
        assert!(matches!(m.named("Broken").unwrap().state, State::Failed(_)));
        assert_eq!(m.select("local").unwrap(), State::Ready);
        struct Half;
        impl AudioSourceProvider for Half {
            fn is_authenticated(&self) -> bool {
                true
            }
            fn login(&self, _: &dyn LoginHost, _: &Ticket) -> Result<()> {
                panic!("on purpose")
            }
            fn logout(&self) -> Result<()> {
                Ok(())
            }
            fn search(&self, _: &str, _: &Ticket) -> Result<Vec<Track>> {
                panic!("on purpose")
            }
            fn get_stream_url(&self, _: &str, _: &Ticket) -> Result<Track> {
                panic!("on purpose")
            }
        }
        m.register(Registration { id: "half", name: "Half", make: |_| Ok(Arc::new(Half)) }).unwrap();
        m.select("half").unwrap();
        assert!(m.search("half", "x", &Ticket::detached()).is_err());
        assert!(m.get_stream_url("half", "x", &Ticket::detached()).is_err());
        assert!(m.login("half", &Quiet(Mutex::default()), &Ticket::detached()).is_err());
    }

    #[test]
    fn a_source_cannot_pass_for_another() {
        let m = SourceManager::new(folder("names"));
        let like = |id: &'static str, name: &'static str| Registration { id, name, make: |_| anyhow::bail!("never") };
        for (id, name) in [("spotify", "Spotify"), ("x", "youtube music"), ("Bad Id", "Fine"), ("", "Fine"), ("x", " "), ("local", "Mine"), ("x", "Local")] {
            assert!(m.register(like(id, name)).is_err(), "{id} {name}");
        }
        m.register(like("mine", "Mine")).unwrap();
        assert!(m.register(like("mine", "Other")).is_err() && m.register(like("other", "Mine")).is_err());
        let host = Host { folder: folder("keep"), database: PathBuf::new() };
        assert!(host.keep("../escape", "x").is_err() && host.kept("../escape").is_none());
        host.keep("token", "secret").unwrap();
        assert_eq!(host.kept("token").as_deref(), Some("secret"));
    }

    #[test]
    fn the_local_provider_finds_and_plays_what_the_library_has() {
        let data = folder("local");
        let file = data.join("a.flac");
        std::fs::write(&file, b"x").unwrap();
        let store = crate::store::Store::open(&data.join("library.sqlite")).unwrap();
        let song = Track { id: "a".into(), title: "Quiet Song".into(), artist: "Me".into(), source: "Local".into(), location: file.to_string_lossy().into(), ..Track::default() };
        store.upsert(&song).unwrap();
        store.upsert(&Track { id: "b".into(), title: "Quiet Stream".into(), source: "YouTube Music".into(), ..Track::default() }).unwrap();
        let m = SourceManager::new(data);
        let ticket = Ticket::detached();
        assert_eq!(m.select("local").unwrap(), State::Ready);
        let found = m.search("local", "quiet", &ticket).unwrap();
        assert_eq!(found, store.page("quiet", "Local", "Title", 0, 200).unwrap(), "the same songs as ever");
        assert_eq!(found.len(), 1);
        assert_eq!(m.get_stream_url("local", "a", &ticket).unwrap().location, song.location);
        assert!(m.get_stream_url("local", "b", &ticket).is_err());
        std::fs::remove_file(&file).unwrap();
        assert!(m.get_stream_url("local", "a", &ticket).unwrap_err().to_string().contains("no longer where"));
    }
}
