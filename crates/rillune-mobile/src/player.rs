//! What the app can ask for, and the thread that keeps the player going on its own:
//! plays are recorded, the music carries on past the end of the list, the sleep timer
//! runs, and the queue is saved, whether or not a screen is there to see it.

use crate::more::More;
use anyhow::{Context, Result, bail};
use rillune_core::{
    audio::{Command, Engine, State},
    imports,
    integrations::{lastfm, sleep::SleepTimer, unix_now},
    library, lyrics, mixes,
    model::{self, Queue, Settings, Track},
    provider::{self, Tools},
    recommend, remote,
    source::{self, Filter, archive, soundcloud, subsonic, ytm},
    stats,
    store::Store,
    update,
    work::Ticket,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub(crate) struct Inner {
    pub(crate) engine: Engine,
    pub(crate) store: Mutex<Store>,
    pub(crate) settings: Mutex<Settings>,
    sleep: Mutex<SleepTimer>,
    /// This session's plays and skips, newest first, for the recommendations.
    session: Mutex<Vec<(Track, bool)>>,
    pub(crate) data: PathBuf,
    lastfm: lastfm::Lastfm,
    fm: Mutex<Fm>,
    /// The day's playlists, and who is making them.
    pub(crate) mixes: Mutex<mixes::Kept>,
    /// A computer this phone steers, and what it last said.
    steer: Mutex<Option<(rillune_core::remote::Link, rillune_core::remote::Now, String)>>,
    /// The DJ's set that plays, and the last line it said (with a count, so each is said once).
    dj: Mutex<(rillune_core::dj::Playing, u64, String)>,
    /// A TIDAL sign-in waiting for TIDAL's page to send the listener back.
    tidal: Mutex<Option<rillune_core::source::tidal::Pkce>>,
    pub(crate) more: More,
    making: Mutex<()>,
    /// How far the update's download is: bytes so far, and in all.
    fetched: Mutex<(u64, u64)>,
    /// Raised whenever there is something new to show.
    version: Mutex<u64>,
    changed: Condvar,
}
pub struct Player(pub(crate) Arc<Inner>);

/// What Last.fm said last.
#[derive(Default)]
struct Fm {
    user: Option<String>,
    note: String,
    /// The page the listener approves Rillune on.
    link: String,
}

pub(crate) fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
pub(crate) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
pub(crate) fn number(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or_default()
}
pub(crate) fn at(v: &Value, key: &str) -> usize {
    v[key].as_u64().unwrap_or_default() as usize
}
pub(crate) fn tracks(v: &Value) -> Result<Vec<Track>> {
    serde_json::from_value(v.clone()).context("That is not a list of songs")
}

impl Inner {
    pub(crate) fn raise(&self) {
        *hold(&self.version) += 1;
        self.changed.notify_all();
    }
    pub(crate) fn tools(&self) -> Tools {
        Tools::discover("", "")
    }
    fn save_queue(&self, st: &State) {
        let mut q = st.queue.as_ref().clone();
        q.position = st.position;
        let _ = hold(&self.store).save_state("queue", &q);
    }
    fn heard(&self, track: &Track, skipped: bool) {
        let seconds = f64::from(self.engine.state().duration);
        {
            let store = hold(&self.store);
            let _ = store.heard(track, skipped);
            store.learn_length(&track.id, seconds);
        }
        if !skipped {
            stats::log_play(&stats::log_path(&self.data), &track.id, unix_now());
        }
        let mut session = hold(&self.session);
        session.insert(0, (track.clone(), skipped));
        session.truncate(60);
    }
    /// What Last.fm's thread said since the last look.
    fn hear_lastfm(&self) {
        while let Ok(report) = self.lastfm.reports.try_recv() {
            let mut fm = hold(&self.fm);
            match report {
                lastfm::Report::Approve(link) => {
                    fm.note = "Approve Rillune on Last.fm's page, then come back.".into();
                    fm.link = link;
                }
                lastfm::Report::Connected(name) => *fm = Fm { user: Some(name), ..Fm::default() },
                lastfm::Report::Disconnected => *fm = Fm::default(),
                lastfm::Report::Note(note) => {
                    fm.note = note;
                    fm.link.clear();
                }
            }
        }
    }
    /// Songs as the library knows them: liked, and with the cover that was found.
    pub(crate) fn known(&self, list: Vec<Track>) -> Vec<Track> {
        let store = hold(&self.store);
        list.into_iter()
            .map(|mut t| {
                if let Ok(Some(saved)) = store.get(&t.id) {
                    t.liked = saved.liked;
                    if t.thumbnail.is_empty() {
                        t.thumbnail = saved.thumbnail;
                    }
                }
                t
            })
            .collect()
    }
    fn state(&self) -> Value {
        // Taken once: one lock may not be held twice in one breath.
        let (dj_said, dj_line) = {
            let dj = hold(&self.dj);
            (dj.1, dj.2.clone())
        };
        let st = self.engine.state();
        let q = &st.queue;
        let current = q.current().cloned().map(|mut t| {
            if let Ok(Some(saved)) = hold(&self.store).get(&t.id) {
                t.liked = saved.liked;
                if t.thumbnail.is_empty() {
                    t.thumbnail = saved.thumbnail;
                }
            }
            t
        });
        let sleep = hold(&self.sleep);
        json!({
            "version": *hold(&self.version),
            "filled": rillune_core::musicbrainz::filled(),
            "track": current,
            "position": st.position,
            "duration": if st.duration > 0. { f64::from(st.duration) } else { q.current().map_or(0., |t| t.duration) },
            "playing": st.playing,
            "loading": st.loading,
            "status": st.status,
            "index": q.current,
            "length": q.tracks.len(),
            "shuffle": q.shuffle,
            "smart": q.shuffle && q.smart,
            "repeat": q.repeat,
            "volume": hold(&self.settings).volume,
            "elsewhere": self.elsewhere(&st),
            "under_way": self.under_way(),
            "continued": q.continued,
            "sleep_left": sleep.remaining(Instant::now()).map(|d| d.as_secs()),
            "dj_said": dj_said,
            "dj_line": dj_line,
            "sleep_whole": sleep.minutes().map(|m| m * 60),
            "sleep": if sleep.is_set() { sleep.label(Instant::now()) } else { String::new() },
        })
    }
    pub(crate) fn queue_change(&self, change: impl FnOnce(&mut Queue)) {
        let mut q = self.engine.state().queue.as_ref().clone();
        change(&mut q);
        let _ = self.engine.send(Command::Queue(q));
    }
}

impl Player {
    pub fn start(dir: PathBuf) -> Result<Self> {
        let p = Self::bare(dir)?;
        p.0.open_transfers();
        Ok(p)
    }
    /// The player without its downloads, which need to know where they go first.
    pub(crate) fn bare(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)?;
        // SAFETY: the player starts once, before any thread of its own runs.
        unsafe { std::env::set_var("RILLUNE_DATA_DIR", &dir) };
        let store = Store::open(&dir.join("library.sqlite"))?;
        let mut settings: Settings = store.state("settings").unwrap_or_default();
        // The quality is the listener's own, chosen under Play from: YouTube plays in AAC on a
        // phone whatever it says (provider::prompt), TIDAL and SoundCloud as it says.
        // A phone has a volume of its own, which is the one that is set; the player gives it
        // the song as loud as it is. (It played at a third of that, quieter than other apps.)
        settings.volume = 1.;
        let mut queue: Queue = store.state("queue").unwrap_or_default();
        queue.tracks.truncate(5000);
        queue.current = queue.current.filter(|i| *i < queue.tracks.len());
        queue.resume_playing = false;
        subsonic::load(&dir);
        source::spotify::forget_sign_in(&dir);
        let engine = Engine::new(settings.clone(), queue, dir.join("audio-cache"));
        if !settings.offline {
            ytm::warm();
        }
        let (settings_key, settings_secret) = (settings.lastfm_key.clone(), settings.lastfm_secret.clone());
        let more = More::default();
        *hold(&more.phone) = store.state("phone").unwrap_or_default();
        let inner = Arc::new(Inner {
            more,
            engine,
            store: Mutex::new(store),
            settings: Mutex::new(settings),
            sleep: Mutex::new(SleepTimer::default()),
            session: Mutex::default(),
            lastfm: lastfm::Lastfm::start(dir.clone(), &settings_key, &settings_secret),
            fm: Mutex::new(Fm { user: lastfm::saved_session(&dir).map(|s| s.name), ..Fm::default() }),
            fetched: Mutex::default(),
            mixes: Mutex::new(mixes::Kept::load(&dir)),
            steer: Mutex::new(None),
            dj: Mutex::new(Default::default()),
            tidal: Mutex::new(None),
            making: Mutex::default(),
            data: dir,
            version: Mutex::new(1),
            changed: Condvar::new(),
        });
        let keeper = inner.clone();
        std::thread::Builder::new().name("rillune-keeper".into()).spawn(move || keep(&keeper))?;
        Ok(Self(inner))
    }

    /// What plays, as soon as it differs from `since`, or after a second.
    pub fn wait(&self, since: u64) -> Value {
        let version = hold(&self.0.version);
        let (version, _) = self
            .0
            .changed
            .wait_timeout_while(version, Duration::from_secs(1), |v| *v == since)
            .unwrap_or_else(|p| p.into_inner());
        drop(version);
        self.0.state()
    }

    pub fn call(&self, v: &Value) -> Result<Value> {
        let p = &*self.0;
        let ticket = Ticket::detached();
        let done = |r: Result<()>| r.map(|_| Value::Bool(true));
        let answer = match text(v, "do") {
            "state" => Ok(p.state()),
            // ---- playing
            "play" => {
                let list = tracks(&v["tracks"])?;
                if list.is_empty() {
                    bail!("There is nothing to play.");
                }
                let _ = hold(&p.store).ingest_all(&list);
                let index = at(v, "index").min(list.len() - 1);
                p.played_from(v, &list);
                done(p.engine.send(Command::Choose(list, index)))
            }
            "toggle" => done(p.engine.send(Command::Toggle)),
            "resume" => done(p.engine.send(Command::Play)),
            "pause" => done(p.engine.send(Command::Pause)),
            "renew" => done(p.engine.send(Command::Renew)),
            "stop" => done(p.engine.send(Command::Stop)),
            "previous" => done(p.engine.send(Command::Previous)),
            "next" => {
                if let Some(track) = p.engine.state().queue.current().cloned() {
                    p.heard(&track, true);
                }
                done(p.engine.send(Command::Next))
            }
            "select" => done(p.engine.send(Command::Select(at(v, "index")))),
            "seek" => done(p.engine.send(Command::Seek(number(v, "to").max(0.) as f32))),
            "volume" => {
                let to = number(v, "to").clamp(0., 1.) as f32;
                hold(&p.settings).volume = to;
                done(p.engine.send(Command::Volume(to)))
            }
            "shuffle" => {
                let store = hold(&p.store);
                let settings = hold(&p.settings).clone();
                p.queue_change(|q| {
                    q.cycle_shuffle();
                    recommend::fill_smart(q, &store, &settings);
                });
                Ok(json!(true))
            }
            "repeat" => {
                p.queue_change(|q| q.repeat = (q.repeat + 1) % 3);
                Ok(json!(true))
            }
            "queue" => Ok(json!(p.known(p.engine.state().queue.tracks.clone()))),
            "queue_next" => {
                let list = tracks(&v["tracks"])?;
                let _ = hold(&p.store).ingest_all(&list);
                p.queue_change(|q| list.into_iter().rev().for_each(|t| q.push_next(t)));
                Ok(json!(true))
            }
            "queue_add" => {
                let list = tracks(&v["tracks"])?;
                let _ = hold(&p.store).ingest_all(&list);
                done(p.engine.send(Command::Append(list)))
            }
            "queue_remove" => {
                let i = at(v, "index");
                let playing = p.engine.state().queue.current == Some(i);
                p.queue_change(|q| {
                    q.remove(i);
                });
                if playing {
                    let _ = p.engine.send(Command::Stop);
                }
                Ok(json!(true))
            }
            "queue_move" => {
                p.queue_change(|q| q.move_track(at(v, "from"), at(v, "to")));
                Ok(json!(true))
            }
            "queue_clear" => {
                let _ = p.engine.send(Command::Stop);
                p.queue_change(|q| {
                    q.clear();
                });
                Ok(json!(true))
            }
            // ---- the library
            "like" => {
                let mut t: Track = serde_json::from_value(v["track"].clone())?;
                let store = hold(&p.store);
                t.liked = !store.get(&t.id)?.map_or(t.liked, |s| s.liked);
                store.upsert(&t)?;
                Ok(json!(t.liked))
            }
            "library" => {
                let store = hold(&p.store);
                let sort = match text(v, "sort") {
                    "" => "Added (newest)",
                    s => s,
                };
                Ok(json!({
                    "tracks": store.page(text(v, "query"), text(v, "kind"), sort, at(v, "offset"), 200)?,
                    "count": store.count_kind(text(v, "query"), text(v, "kind"))?,
                }))
            }
            "history" => Ok(json!(hold(&p.store).history()?)),
            "groups" => {
                let store = hold(&p.store);
                let kind = text(v, "kind");
                // What the listener kept, as on the desktop: through a liked song, a
                // playlist or a file of their own.
                let mut kept = store.page("", "Liked", "Title", 0, 2000)?;
                kept.extend(store.page("", "Local", "Title", 0, 2000)?);
                for (id, _) in store.playlists()? {
                    kept.extend(store.playlist(id)?);
                }
                let mut groups: Vec<(String, String, usize)> = Vec::new();
                for t in recommend::unique(recommend::unique_ids(kept)) {
                    // Whoever else sings on a song is not an artist of their own.
                    let name = if kind == "Album" { t.album.as_str() } else { t.artist.split(", ").next().unwrap_or_default() };
                    if name.trim().is_empty() || name.eq_ignore_ascii_case("unknown") {
                        continue;
                    }
                    let art = crate::more::artwork(&t);
                    match groups.iter_mut().find(|(n, ..)| n == name) {
                        Some(group) => {
                            group.2 += 1;
                            if group.1.is_empty() {
                                group.1 = art;
                            }
                        }
                        None => groups.push((name.to_owned(), art, 1)),
                    }
                }
                groups.sort_by_key(|(name, ..)| name.to_lowercase());
                Ok(json!(groups.into_iter().map(|(name, art, count)| json!({"name": name, "thumbnail": art, "count": count})).collect::<Vec<_>>()))
            }
            "group" => Ok(json!(hold(&p.store).group_songs(text(v, "kind"), text(v, "name"))?)),
            "playlists" => {
                let store = hold(&p.store);
                let mut out = Vec::new();
                for (id, name, count) in store.playlist_picks()? {
                    let art = store.playlist_page(id, 0, 8)?.iter().map(crate::more::artwork).find(|t| !t.is_empty());
                    out.push(json!({"id": id, "name": name, "count": count, "thumbnail": art.unwrap_or_default()}));
                }
                Ok(json!({"playlists": out, "liked": store.count_kind("", "Liked")?}))
            }
            "playlist" => Ok(json!(hold(&p.store).playlist(v["id"].as_i64().unwrap_or_default())?)),
            "playlist_save" => {
                let list = tracks(&v["tracks"]).unwrap_or_default();
                let mut store = hold(&p.store);
                let base = match text(v, "name").trim() {
                    "" => "My playlist",
                    name => name,
                };
                let taken = store.playlists()?;
                let mut name = base.to_owned();
                let mut n = 2;
                while taken.iter().any(|(_, t)| t.eq_ignore_ascii_case(&name)) {
                    name = format!("{base} ({n})");
                    n += 1;
                }
                Ok(json!(store.save_playlist(None, &name, &list)?))
            }
            "playlist_add" => {
                let t: Track = serde_json::from_value(v["track"].clone())?;
                Ok(json!(hold(&p.store).add_to_playlist(v["id"].as_i64().unwrap_or_default(), &t)?))
            }
            "playlist_remove" => Ok(json!(hold(&p.store).remove_from_playlist(v["id"].as_i64().unwrap_or_default(), text(v, "track"))?)),
            // ---- the services
            "search" => {
                let query = text(v, "query");
                let found = match text(v, "source") {
                    s if s == archive::SOURCE => archive::search(query, &ticket).map(|t| json!({"tracks": p.known(t), "cards": []})),
                    s if s == subsonic::SOURCE => subsonic::search(query, &ticket).map(|t| json!({"tracks": p.known(t), "cards": []})),
                    s if s == soundcloud::SOURCE => soundcloud::search(query, &ticket).map(|t| json!({"tracks": p.known(t), "cards": []})),
                    s if s == rillune_core::source::tidal::SOURCE => {
                        use rillune_core::source::tidal;
                        let account = tidal::fresh(&p.data)?;
                        // The songs, and the artists, records and playlists, asked at the same time.
                        let (songs, cards) = std::thread::scope(|s| {
                            let cards = s.spawn(|| tidal::search_cards(&account, query).unwrap_or_default());
                            (tidal::search(&account, query), cards.join().unwrap_or_default())
                        });
                        songs.map(|t| json!({"tracks": p.known(t), "cards": cards}))
                    }
                    "Local" => Ok(json!({"tracks": hold(&p.store).page(query, "", "Title", 0, 60)?, "cards": []})),
                    _ => {
                        let filter = Filter::from_chip(text(v, "chip"));
                        let songs = if filter == Filter::All { Filter::Songs } else { filter };
                        ytm::search(query, songs, &ticket).map(|f| json!({"tracks": p.known(f.tracks), "cards": f.cards}))
                    }
                };
                if let Ok(v) = &found
                    && let Ok(list) = tracks(&v["tracks"])
                {
                    let _ = hold(&p.store).ingest_all(&list);
                }
                found
            }
            "home" => {
                let offline = hold(&p.settings).offline;
                let mut shelves = if offline { Vec::new() } else { ytm::home(&ticket)? };
                shelves.retain(|s| s.cards.len() >= 4);
                shelves.truncate(6);
                for s in &mut shelves {
                    s.cards.truncate(14);
                }
                let mut all = json!(shelves);
                // The listener's own TIDAL, first: one row, its cards marked as TIDAL's.
                if !offline && rillune_core::source::tidal::signed_in() {
                    use rillune_core::source::tidal;
                    let mine = tidal::fresh(&p.data).map(|a| tidal::yours(&a)).unwrap_or_default();
                    let mut list: Vec<Value> = mine.iter().map(|s| json!(s)).collect();
                    list.extend(all.as_array().cloned().unwrap_or_default());
                    all = json!(list);
                }
                Ok(all)
            }
            // The playlists made for today, made if they are not yet. `offset` is how far
            // the phone's clock is from UTC, in seconds.
            "mixes" => {
                let offset = v["offset"].as_i64().unwrap_or_default().clamp(-50_400, 50_400);
                let local = unix_now() + offset;
                let _one = hold(&p.making);
                let (online, blocked) = {
                    let s = hold(&p.settings);
                    (!s.offline, s.blocked_artists.clone())
                };
                let kept = hold(&p.mixes).clone();
                if kept.due(local, online) {
                    let (listener, pool) = {
                        let store = hold(&p.store);
                        (mixes::Listener::read(&store, &p.data, &blocked, offset), store.radio_pool(1500).unwrap_or_default())
                    };
                    if !listener.heard.is_empty() || !kept.picked.is_empty() {
                        let mut made = if online { mixes::build(&listener, &kept, &mixes::Online) } else { mixes::build(&listener, &kept, &mixes::Library(pool.clone())) };
                        // The services did not answer: the library does, and they are asked again later.
                        if online && made.mixes.iter().all(|m| m.fresh == 0) && !listener.heard.is_empty() {
                            made = mixes::build(&listener, &kept, &mixes::Library(pool));
                        }
                        let mut now = hold(&p.mixes);
                        // What was refused or picked while they were made stays so.
                        made.not_songs.clone_from(&now.not_songs);
                        made.not_artists.clone_from(&now.not_artists);
                        made.followed.clone_from(&now.followed);
                        if made.picked != now.picked {
                            made.picked.clone_from(&now.picked);
                            made.day = 0;
                        }
                        made.save(&p.data);
                        *now = made;
                    }
                }
                let kept = hold(&p.mixes).clone();
                Ok(json!(
                    kept.shown(local)
                        .into_iter()
                        .map(|m| json!({"key": m.key, "title": m.title, "why": m.why, "note": m.note, "fresh": m.fresh, "tracks": p.known(m.tracks.clone())}))
                        .collect::<Vec<_>>()
                ))
            }
            "page" => match text(v, "id") {
                id if id.starts_with("tidal:") => rillune_core::source::tidal::fresh(&p.data).and_then(|a| rillune_core::source::tidal::page(&a, id)),
                id => ytm::page(id, &ticket),
            }
            .map(|mut page| {
                page.tracks = p.known(std::mem::take(&mut page.tracks));
                let mut kept = hold(&p.mixes);
                // A new record that is opened is no longer new.
                if kept.out.iter().any(|r| r.id == page.id && !r.opened) {
                    kept.opened(&page.id);
                    kept.save(&p.data);
                }
                let following = kept.follows(&page.id, "");
                let mut j = json!(page);
                j["following"] = json!(following);
                j
            }),
            // Follow an artist, or stop: by the service's id, or by name for one of the phone's own.
            "follow" => {
                let (id, name) = (text(v, "id").to_owned(), text(v, "name").to_owned());
                let mut kept = hold(&p.mixes);
                let on = v["on"].as_bool().unwrap_or_else(|| !kept.follows(&id, &name));
                let artist = mixes::Followed { id, name, thumbnail: text(v, "thumbnail").to_owned(), since: rillune_core::integrations::unix_now() };
                kept.follow(artist, on);
                kept.save(&p.data);
                Ok(json!(on))
            }
            "following" => Ok(json!(hold(&p.mixes).follows(text(v, "id"), text(v, "name")))),
            // ---- the DJ
            // The DJ is off everywhere until its voice is good enough.
            "dj_sets" if !rillune_core::dj::ON => Ok(json!([])),
            "dj_sets" => {
                let kept = hold(&p.mixes).clone();
                let heard = hold(&p.store).listening(3000).unwrap_or_default();
                Ok(json!(rillune_core::dj::sets(&kept, &heard, rillune_core::integrations::unix_now())
                    .into_iter()
                    .map(|s| json!({"key": s.key, "title": s.title, "note": s.note, "tracks": p.known(s.tracks.clone())}))
                    .collect::<Vec<_>>()))
            }
            "dj_play" => {
                let kept = hold(&p.mixes).clone();
                let heard = hold(&p.store).listening(3000).unwrap_or_default();
                let set = rillune_core::dj::sets(&kept, &heard, rillune_core::integrations::unix_now()).into_iter().find(|s| s.key == text(v, "key")).context("That set is not there any more.")?;
                let _ = hold(&p.store).ingest_all(&set.tracks);
                p.engine.send(Command::Choose(set.tracks.clone(), 0))?;
                hold(&p.dj).0.start(set);
                Ok(json!(true))
            }
            // ---- steering a computer
            "computers" => {
                let found = remote::find(Duration::from_millis(number(v, "wait").clamp(500., 4000.) as u64));
                let known = Computers::load(&p.data);
                Ok(json!({"found": found, "known": known.list}))
            }
            "steer_open" => {
                let (address, port, name) = (text(v, "address").to_owned(), number(v, "port") as u16, text(v, "name").to_owned());
                let known = Computers::load(&p.data);
                let token = known.list.iter().find(|c| c.address == address || (!name.is_empty() && c.name == name)).map(|c| c.token.clone()).unwrap_or_default();
                let link = remote::Link::open(&address, port, text(v, "phone"), &token)?;
                let first = link.heard.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow::anyhow!("The computer did not answer."))?;
                let state = match first {
                    remote::Heard::Welcome => "steering",
                    remote::Heard::WantsCode => "code",
                    remote::Heard::Refused(why) => bail!(why),
                    _ => bail!("The computer answered something else."),
                };
                *hold(&p.steer) = Some((link, remote::Now::default(), format!("{address}:{port}:{name}")));
                Ok(json!(state))
            }
            "steer_code" => {
                let guard = hold(&p.steer);
                let (link, _, place) = guard.as_ref().context("No computer is waiting for a code.")?;
                link.code(text(v, "code"))?;
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    match link.heard.recv_timeout(Duration::from_millis(300)) {
                        Ok(remote::Heard::Token(token)) => {
                            let mut parts = place.splitn(3, ':');
                            let (address, port, name) = (parts.next().unwrap_or_default().to_owned(), parts.next().unwrap_or_default().parse().unwrap_or(0), parts.next().unwrap_or_default().to_owned());
                            let mut known = Computers::load(&p.data);
                            known.list.retain(|c| c.address != address);
                            known.list.insert(0, Computer { name, address, port, token });
                            known.save(&p.data);
                            return Ok(json!("steering"));
                        }
                        Ok(remote::Heard::Wrong { left }) => return Ok(json!({"wrong": left})),
                        Ok(remote::Heard::Refused(why)) => bail!(why),
                        _ => {}
                    }
                }
                bail!("The computer did not answer.")
            }
            "steer_now" => {
                let mut guard = hold(&p.steer);
                let Some((link, now, _)) = guard.as_mut() else { return Ok(Value::Null) };
                let mut gone = false;
                for h in link.heard.try_iter() {
                    match h {
                        remote::Heard::Now(n) => *now = *n,
                        remote::Heard::Gone => gone = true,
                        _ => {}
                    }
                }
                if gone {
                    *guard = None;
                    return Ok(json!({"gone": true}));
                }
                Ok(json!(now))
            }
            "steer_do" => {
                let ask: remote::Ask = serde_json::from_value(v["ask"].clone())?;
                hold(&p.steer).as_ref().context("No computer is being steered.")?.0.ask(&ask)?;
                Ok(json!(true))
            }
            "steer_close" => {
                *hold(&p.steer) = None;
                Ok(json!(true))
            }
            "radio" => {
                let t: Track = serde_json::from_value(v["track"].clone())?;
                let id = ytm::parse_video(&t.id).context("There is no radio for that song.")?;
                let (list, _) = ytm::radio(&id, &ticket)?;
                Ok(json!(p.known(list)))
            }
            "lyrics" => {
                let t: Track = serde_json::from_value(v["track"].clone())?;
                let source = hold(&p.settings).lyrics_source.clone();
                let mut found = lyrics::fetch(&t, &p.data.join("lyrics"), &source, &ticket)?;
                found.estimate_words(t.duration);
                Ok(json!({
                    "lines": found.lines, "words": found.words, "synchronized": found.synchronized, "instrumental": found.instrumental,
                    "credit": found.credit, "offset": hold(&p.settings).offset_for(&t.id),
                }))
            }
            "nudge" => {
                let settings = {
                    let mut s = hold(&p.settings);
                    s.nudge_lyrics(text(v, "id"), number(v, "by"));
                    s.clone()
                };
                hold(&p.store).save_state("settings", &settings)?;
                Ok(json!(settings.offset_for(text(v, "id"))))
            }
            "cover" => {
                let t = Track { id: text(v, "art").into(), thumbnail: text(v, "art").into(), ..Track::default() };
                Ok(json!(library::thumbnail(&t, &p.data.join("covers"), &ticket)?.map(|f| f.to_string_lossy().into_owned())))
            }
            "import" => {
                let list = match text(v, "file") {
                    "" => ("Imported playlist".to_owned(), provider::playlist(&p.tools(), text(v, "link"), &ticket)?),
                    file => imports::playlist_file(std::path::Path::new(file))?,
                };
                Ok(json!({"name": list.0, "tracks": list.1}))
            }
            "server" => {
                let account = subsonic::sign_in(text(v, "server"), text(v, "user"), text(v, "password"))?;
                Ok(json!({"server": account.server, "user": account.user}))
            }
            "server_out" => {
                subsonic::sign_out();
                Ok(json!(true))
            }
            // TIDAL, on its own page in the browser; the page sends the listener back to the app.
            "tidal" => {
                use rillune_core::source::tidal;
                let client = tidal::client_id(&hold(&p.settings).tidal_client).ok_or_else(|| anyhow::anyhow!("This build has no TIDAL client ID. Put yours in the settings."))?;
                let pkce = tidal::Pkce::new();
                let url = tidal::sign_in_url(&client, tidal::PHONE_REDIRECT, &pkce);
                *hold(&p.tidal) = Some(pkce);
                Ok(json!(url))
            }
            "tidal_finish" => {
                use rillune_core::source::tidal;
                let (code, state) = tidal::returned(text(v, "link")).ok_or_else(|| anyhow::anyhow!("TIDAL did not sign you in."))?;
                let pkce = hold(&p.tidal).take().filter(|k| k.state == state).ok_or_else(|| anyhow::anyhow!("This answer was not for this sign-in. Try again."))?;
                let client = tidal::client_id(&hold(&p.settings).tidal_client).unwrap_or_default();
                let account = tidal::finish_sign_in(&client, tidal::PHONE_REDIRECT, &code, &pkce)?;
                account.save(&p.data)?;
                Ok(json!(true))
            }
            "tidal_out" => {
                rillune_core::source::tidal::Account::forget(&p.data);
                Ok(json!(true))
            }
            "accounts" => {
                p.hear_lastfm();
                let fm = hold(&p.fm);
                let settings = hold(&p.settings);
                Ok(json!({
                    "server": subsonic::account().map(|a| json!({"server": a.server, "user": a.user})),
                    "tidal": {"offered": rillune_core::source::tidal::OFFERED, "in": rillune_core::source::tidal::signed_in(), "ready": rillune_core::source::tidal::client_id(&settings.tidal_client).is_some(),
                        "about": rillune_core::source::tidal::ABOUT, "previews": rillune_core::source::tidal::previews_only()},
                    "lastfm": {"user": fm.user, "note": fm.note, "link": fm.link,
                        "ready": !settings.lastfm_key.is_empty() && !settings.lastfm_secret.is_empty()},
                }))
            }
            "lastfm" => {
                let settings = hold(&p.settings);
                *hold(&p.fm) = Fm { note: "Asking Last.fm for a sign-in page…".into(), ..Fm::default() };
                p.lastfm.send(lastfm::Job::Account {
                    key: settings.lastfm_key.clone(),
                    secret: settings.lastfm_secret.clone(),
                });
                p.lastfm.send(lastfm::Job::Connect);
                Ok(json!(true))
            }
            "lastfm_out" => {
                p.lastfm.send(lastfm::Job::Cancel);
                p.lastfm.send(lastfm::Job::Disconnect);
                *hold(&p.fm) = Fm::default();
                Ok(json!(true))
            }
            // ---- files on the phone
            "scan" => {
                let paths: Vec<PathBuf> = v["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(PathBuf::from).filter(|p| p.is_dir()).collect();
                let settings = {
                    let mut s = hold(&p.settings);
                    paths.iter().for_each(|f| s.watch(f));
                    s.clone()
                };
                hold(&p.store).save_state("settings", &settings)?;
                // Asked for nothing in particular, the folders found before are read again.
                let paths = if v["paths"].is_null() { settings.watched_now() } else { paths };
                let (_, changed, failed) = library::scan(
                    library::Scan { paths, database: p.data.join("library.sqlite"), covers: p.data.join("covers") },
                    &ticket,
                )?;
                rillune_core::better::forget();
                Ok(json!({"added": changed, "failed": failed, "count": hold(&p.store).count_kind("", "Local")?}))
            }
            // ---- updates
            "update" => {
                let found = update::latest();
                let now = {
                    let mut s = hold(&p.settings);
                    s.update_looked(found.is_ok(), unix_now());
                    s.clone()
                };
                hold(&p.store).save_state("settings", &now)?;
                Ok(json!({"running": update::current(), "found": found?.map(|r| json!({"version": r.version, "notes": r.notes, "page": r.page, "file": r.here(), "url": r.installer.as_ref().map(|i| i.url.clone()).unwrap_or_default()}))}))
            }
            "update_due" => {
                let s = hold(&p.settings);
                Ok(json!(s.auto_update && !s.offline && s.update_due(unix_now(), v["starting"].as_bool().unwrap_or(false))))
            }
            "update_get" => {
                let found = update::latest()?.context("Rillune is up to date.")?;
                let file = update::download(&found, &p.data.join("update"), |so_far, all| {
                    *hold(&p.fetched) = (so_far, all);
                    true
                })?;
                Ok(json!(file.to_string_lossy()))
            }
            "update_progress" => {
                let (so_far, all) = *hold(&p.fetched);
                Ok(json!(if all > 0 { so_far as f64 / all as f64 } else { 0. }))
            }
            // ---- settings
            "settings" => {
                let mut s = serde_json::to_value(&*hold(&p.settings))?;
                s["linked"] = json!(hold(&p.settings).linked());
                // Keys and secrets are written from the app and never read back into it.
                for hidden in ["lastfm_secret", "deepl_key"] {
                    s[hidden] = json!("");
                }
                Ok(s)
            }
            "set" => {
                let mut settings = hold(&p.settings);
                let mut all = serde_json::to_value(&*settings)?;
                // Speed and pitch are one control, moved as every edition moves them.
                let values = v["values"].as_object().context("Nothing to set")?;
                let sound = ["speed", "pitch", "linked", "preset"];
                for (key, value) in v["values"].as_object().context("Nothing to set")? {
                    if sound.contains(&key.as_str()) && !(key == "speed" && !value.is_number()) {
                        continue;
                    }
                    if all.get(key).is_none() {
                        bail!("There is no setting called {key}");
                    }
                    all[key] = value.clone();
                }
                let mut next: Settings = serde_json::from_value(all).context("That setting does not take that value")?;
                if let Some(on) = values.get("linked").and_then(Value::as_bool) {
                    next.set_linked(on);
                }
                if let Some(to) = values.get("speed").and_then(Value::as_f64) {
                    next.set_speed(to as f32);
                }
                if let Some(to) = values.get("pitch").and_then(Value::as_f64) {
                    next.set_pitch(to as f32);
                }
                if let Some(p) = values.get("preset") {
                    next.apply_preset(&serde_json::from_value(p.clone()).context("That is not a preset")?);
                }
                *settings = next.clone();
                hold(&p.store).save_state("settings", &next)?;
                done(p.engine.send(Command::Settings(next)))
            }
            "storage" => {
                use rillune_core::storage;
                Ok(json!(storage::used(&p.data).into_iter().map(|(k, n)| json!({"name": k.name(), "bytes": n, "size": storage::size(n)})).collect::<Vec<_>>()))
            }
            "clear" => {
                let q = p.engine.state().queue;
                let keep: Vec<String> = q.tracks.iter().skip(q.current.unwrap_or(0)).take(3).map(|t| t.id.clone()).collect();
                let kind = rillune_core::storage::Kind::from_name(text(v, "name"));
                Ok(json!(rillune_core::storage::size(rillune_core::storage::clear(&p.data, kind, &keep))))
            }
            "presets" => {
                let s = hold(&p.settings);
                let all: Vec<Value> = model::built_in_presets().into_iter().chain(s.presets.clone()).map(|p| json!({"on": s.sounds_like(&p), "name": p.name, "preset": p})).collect();
                Ok(json!(all))
            }
            "sleep" => {
                let mut sleep = hold(&p.sleep);
                match text(v, "to") {
                    "end" => {
                        let id = p.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
                        sleep.end_of_track(&id);
                    }
                    "queue" => sleep.end_of_queue(),
                    "plus" => sleep.add_five(Instant::now()),
                    minutes => match minutes.parse() {
                        Ok(m) => sleep.set_minutes(m, Instant::now()),
                        Err(_) => sleep.cancel(),
                    },
                }
                if !sleep.is_set() {
                    let volume = hold(&p.settings).volume;
                    let _ = p.engine.send(Command::Volume(volume));
                }
                Ok(json!(sleep.is_set()))
            }
            "save" => {
                p.save_queue(&p.engine.state());
                Ok(json!(true))
            }
            other => match p.more(other, v, &ticket) {
                Some(answer) => answer,
                None => bail!("There is nothing called {other}"),
            },
        };
        p.raise();
        answer
    }
}

/// The player's own clockwork, for as long as the app lives.
fn keep(p: &Inner) {
    let mut seen = 0;
    // Coming back to the song it was closed on is not another play of it.
    let mut played = p.engine.state().queue.current().map(|t| t.id.clone()).unwrap_or_default();
    let mut refill = recommend::Refill::default();
    let mut saved = Instant::now();
    let mut scale = 1f32;
    let mut clock = lastfm::Clock::default();
    let mut looked = Instant::now();
    loop {
        p.hear_lastfm();
        let elapsed = looked.elapsed().as_secs_f64();
        looked = Instant::now();
        let st = p.engine.state();
        if st.revision != seen {
            seen = st.revision;
            p.raise();
        }
        if let Some(track) = st.queue.current().cloned() {
            clock.track(&track.id, unix_now());
            let duration = if st.duration > 0. { f64::from(st.duration) } else { track.duration };
            let due = clock.advance(elapsed, st.playing, f64::from(st.position), duration, unix_now());
            if let Some(due) = due
                && hold(&p.settings).lastfm_scrobble
                && hold(&p.fm).user.is_some()
            {
                let song = lastfm::Song::tidy(&track.title, &track.artist, &track.album, duration);
                p.lastfm.send(match due {
                    lastfm::Due::NowPlaying => lastfm::Job::NowPlaying(song),
                    lastfm::Due::Scrobble(started) => lastfm::Job::Scrobble(song, started),
                });
            }
            if st.playing {
                p.note_place(&st);
            }
            if st.playing && st.position >= 1. && played != track.id {
                played = track.id.clone();
                p.heard(&track, false);
                p.came(&track);
                p.save_queue(&st);
                let s = hold(&p.settings).clone();
                if !s.offline && let Some(next) = st.queue.next(true).and_then(|i| st.queue.tracks.get(i)) {
                    lyrics::prefetch(next, &p.data.join("lyrics"), &s.lyrics_source);
                }
                let picks = recommend::smart_picks(&st.queue, &hold(&p.store), &hold(&p.settings));
                if !picks.is_empty() {
                    let _ = p.engine.send(Command::Suggest(picks));
                }
            }
            let settings = hold(&p.settings).clone();
            let ends = hold(&p.sleep).at_end_of_queue();
            // Autoplay, as in every edition: at once when a song is chosen, and again if nothing came.
            let add = {
                let session = hold(&p.session).clone();
                let store = hold(&p.store);
                refill.step(&st, &store, &session, &settings, ends)
            };
            if let Some(add) = add {
                let _ = p.engine.send(Command::Continue(add));
            }
            // The DJ: a new line when its song begins, said by the app in the phone's voice
            // over the music turned down; the music back up after it.
            {
                let mut dj = hold(&p.dj);
                if let Some(line) = dj.0.due(&st.queue) {
                    dj.1 += 1;
                    dj.2 = line.clone();
                    dj.0.low_until = Some(Instant::now() + Duration::from_secs_f32(rillune_core::dj::seconds(&line) + 1.));
                    let _ = p.engine.send(Command::Volume(settings.volume * 0.35));
                    p.raise();
                }
                if dj.0.low_until.is_some_and(|t| Instant::now() >= t) {
                    dj.0.low_until = None;
                    let _ = p.engine.send(Command::Volume(settings.volume));
                }
            }
            let step = {
                let mut sleep = hold(&p.sleep);
                sleep.is_last(st.queue.current.is_none_or(|i| i + 1 >= st.queue.tracks.len()));
                sleep.set_fade(settings.sleep_fade);
                (sleep.is_set() && st.playing)
                    .then(|| sleep.step(Instant::now(), &track.id, f64::from(st.position), f64::from(st.duration)))
            };
            if let Some(step) = step {
                if step.pause {
                    let _ = p.engine.send(Command::Pause);
                    let _ = p.engine.send(Command::Volume(settings.volume));
                    scale = 1.;
                    p.raise();
                } else if (step.scale - scale).abs() >= 0.01 {
                    scale = step.scale;
                    let _ = p.engine.send(Command::Volume(settings.volume * scale));
                }
            }
        }
        if st.playing && saved.elapsed() > Duration::from_secs(20) {
            saved = Instant::now();
            p.save_queue(&st);
        }
        if st.playing {
            std::thread::sleep(Duration::from_millis(400));
        } else if p.engine.updates.recv_blocking().is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// A song of the phone's own plays through the phone's engine. Needs a sound device;
    /// `RILLUNE_MUTE=1 cargo test -p rillune-mobile -- --ignored a_song_of_its_own`.
    #[test]
    #[ignore = "needs a sound device"]
    fn a_song_of_its_own_plays() {
        let dir = std::env::temp_dir().join(format!("rillune-mobile-play-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        let data: Vec<u8> = (0..44_100 * 8).flat_map(|i| { let v = ((i as f32 * 440. * 6.2832 / 44_100.).sin() * 6000.) as i16; [v.to_le_bytes(), v.to_le_bytes()].concat() }).collect();
        let mut file = Vec::from(*b"RIFF");
        file.extend((36 + data.len() as u32).to_le_bytes());
        file.extend(*b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, 44_100, 176_400, 0x0010_0004] { file.extend(v.to_le_bytes()); }
        file.extend(*b"data");
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(data);
        std::fs::write(&wav, file).unwrap();
        let call = |v: serde_json::Value| crate::call(&v.to_string());
        assert_eq!(crate::start(dir.join("data").to_str().unwrap())["ok"], true);
        let song = json!({"id": wav.to_string_lossy(), "title": "Tone", "artist": "Test", "source": "Local", "location": wav.to_string_lossy(), "duration": 8.0});
        assert_eq!(call(json!({"do": "play", "tracks": [song], "index": 0}))["ok"], true);
        let began = std::time::Instant::now();
        let mut last = json!(null);
        while began.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            last = call(json!({"do": "state"}))["ok"].clone();
            if last["playing"] == true && last["position"].as_f64().unwrap_or(0.) > 1. {
                println!("playing after {:?}: {}", began.elapsed(), last["position"]);
                return;
            }
        }
        panic!("it did not play: {last}");
    }

    #[test]
    fn the_bridge_answers_every_kind_of_request() {
        let dir = std::env::temp_dir().join(format!("rillune-mobile-{}", std::process::id()));
        // Process ids come round again, and what an earlier run left behind is not this one's.
        let _ = std::fs::remove_dir_all(&dir);
        let call = |v: serde_json::Value| crate::call(&v.to_string());
        assert!(call(json!({"do": "state"}))["error"].is_string(), "nothing works before the player starts");
        assert_eq!(crate::start(dir.to_str().unwrap())["ok"], true);
        assert_eq!(crate::start("/somewhere/else")["ok"], true, "a second start changes nothing");
        assert!(crate::call("{")["error"].is_string());
        assert!(call(json!({"do": "a dance"}))["error"].as_str().unwrap().contains("a dance"));

        let song = |id: &str, artist: &str| json!({"id": id, "title": format!("Song {id}"), "artist": artist, "album": "Rec", "source": "YouTube Music", "duration": 200.0});
        // Added rather than played, so the test asks nothing of the network.
        assert_eq!(call(json!({"do": "queue_add", "tracks": [song("a", "A"), song("b", "B"), song("c", "C")]}))["ok"], true);
        let length = || call(json!({"do": "queue"}))["ok"].as_array().unwrap().len();
        let until = |n: usize| (0..100).any(|_| { std::thread::sleep(std::time::Duration::from_millis(20)); length() == n });
        assert!(until(3));
        // What the app reads many times a second answers every time: it once waited on itself.
        for _ in 0..3 {
            assert!(call(json!({"do": "state"}))["ok"].is_object());
        }
        assert_eq!(call(json!({"do": "like", "track": song("a", "A")}))["ok"], true);
        assert_eq!(call(json!({"do": "queue"}))["ok"][0]["liked"], true, "a heart shows wherever the song does");
        assert_eq!(call(json!({"do": "groups", "kind": "Artist"}))["ok"], json!([{"name": "A", "thumbnail": "", "count": 1}]));
        call(json!({"do": "queue_remove", "index": 1}));
        assert!(until(2));

        let id = call(json!({"do": "playlist_save", "name": "Mine", "tracks": [song("a", "A")]}))["ok"].as_i64().unwrap();
        call(json!({"do": "playlist_save", "name": "mine"}));
        assert_eq!(call(json!({"do": "playlist_add", "id": id, "track": song("b", "B")}))["ok"], true);
        assert_eq!(call(json!({"do": "playlist", "id": id}))["ok"].as_array().unwrap().len(), 2);
        let lists = call(json!({"do": "playlists"}))["ok"].clone();
        assert_eq!((lists["liked"].as_u64(), lists["playlists"].as_array().unwrap().len()), (Some(1), 2));
        assert_eq!(lists["playlists"][1]["name"], "mine (2)");

        call(json!({"do": "set", "values": {"speed": 1.25, "lastfm_secret": "hush", "offline": true}}));
        let settings = call(json!({"do": "settings"}))["ok"].clone();
        assert_eq!((settings["speed"].as_f64(), settings["lastfm_secret"].as_str()), (Some(1.25), Some("")));
        assert!(call(json!({"do": "set", "values": {"spede": 1}}))["error"].is_string());
        assert!(call(json!({"do": "set", "values": {"speed": "fast"}}))["error"].is_string());
        let report = call(json!({"do": "stats", "range": "All time"}))["ok"].clone();
        assert_eq!((report["plays"].as_u64(), report["songs"].as_array().unwrap().len()), (Some(0), 0));
        assert_eq!(call(json!({"do": "scan", "paths": ["/nowhere"]}))["ok"], json!({"added": 0, "failed": 0, "count": 0}));
        let accounts = call(json!({"do": "accounts"}))["ok"].clone();
        assert!(accounts["server"].is_null() && accounts["lastfm"]["user"].is_null());
        assert_eq!(accounts["lastfm"]["ready"], false);
        assert_eq!(call(json!({"do": "update_due"}))["ok"], false, "nothing is asked of the network offline");
        assert_eq!(call(json!({"do": "sleep", "to": "15"}))["ok"], true);
        assert!(!crate::wait(0)["sleep"].as_str().unwrap().is_empty());
        assert_eq!(call(json!({"do": "sleep", "to": "off"}))["ok"], false);

        // What is pressed outside the app goes past it.
        assert!(!crate::control("format", 0));
        for (what, at) in [("pause", 0), ("play", 0), ("seek", 1500), ("seek", -5), ("pause", 0)] {
            assert!(crate::control(what, at));
        }

        let version = crate::wait(0)["version"].as_u64().unwrap();
        let waiting = std::thread::spawn(move || (std::time::Instant::now(), crate::wait(version)));
        std::thread::sleep(std::time::Duration::from_millis(100));
        call(json!({"do": "repeat"}));
        let (from, state) = waiting.join().unwrap();
        assert!(from.elapsed() < std::time::Duration::from_millis(3000), "a change wakes whoever waits");
        assert!(state["version"].as_u64().unwrap() > version);
    }
}

/// The computers this phone has paired with, and the token each gave it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Computers {
    list: Vec<Computer>,
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Computer {
    name: String,
    address: String,
    port: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    token: String,
}
impl Computers {
    fn load(data: &std::path::Path) -> Self {
        std::fs::read(data.join("computers.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, data: &std::path::Path) {
        if let Ok(b) = serde_json::to_vec(self) {
            let _ = std::fs::write(data.join("computers.json"), b);
        }
    }
}
