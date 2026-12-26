//! What the phone's pages ask for beside playing: Home and where the listener stopped, one
//! search over everything, playlists that can be worked with, the outline of a song, other
//! devices, downloads, and how the app looks.

use crate::player::{Inner, at, hold, number, text, tracks, whole};
use anyhow::{Context, Result, bail};
use rillune_core::{
    audio::{Command, State},
    bare,
    devices::{self, Device, Looks, Stage},
    integrations::unix_now,
    library,
    lyrics::{self, translate},
    mixes,
    model::{Track, digest},
    playlist, provider,
    render::{self, Options},
    source::{Card, Filter, Kind, Quality, Shelf, archive, soundcloud, subsonic, ytm},
    spectrum, stats, storage, theme,
    transfers::{Item, Place, Stage as Step, Transfers},
    work::Ticket,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

/// Something the listener was in, and how far they got.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Back {
    pub kind: String,
    pub key: String,
    pub title: String,
    pub art: String,
    pub song: String,
    pub at: usize,
    pub of: usize,
    pub seconds: f64,
    pub long: f64,
}
/// What the phone keeps beside the settings every edition has.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Phone {
    pub back_in: Vec<Back>,
    pub hidden: Vec<String>,
    pub order: Vec<String>,
    pub pinned: Vec<String>,
    pub pictures: HashMap<String, String>,
    pub searched: Vec<Value>,
    pub welcomed: bool,
    pub seen: String,
    /// A song may change the accent, of the whole app.
    pub follow: bool,
    /// No shadows, washes or motion.
    pub plain: bool,
    pub words_size: f64,
    pub words_font: String,
    pub text_size: f64,
    pub translated: bool,
    pub wifi_only: bool,
    pub grid: bool,
    pub sorted: String,
    pub download: Options,
    pub with_sound: bool,
    /// The service Search looks in, chosen under Play from; nothing for everywhere.
    pub source: String,
}
impl Default for Phone {
    fn default() -> Self {
        Self {
            back_in: Vec::new(),
            hidden: Vec::new(),
            order: Vec::new(),
            pinned: vec!["liked:".into(), "downloads:".into()],
            pictures: HashMap::new(),
            searched: Vec::new(),
            welcomed: false,
            seen: String::new(),
            follow: false,
            plain: false,
            words_size: 1.,
            words_font: "Sans".into(),
            text_size: 1.,
            translated: false,
            wifi_only: true,
            grid: false,
            sorted: "Last played".into(),
            download: Options::default(),
            with_sound: false,
            source: String::new(),
        }
    }
}

/// A list the music is played from: its kind, its key, its name and cover, and its songs.
#[derive(Clone, Default)]
pub(crate) struct From {
    kind: String,
    key: String,
    title: String,
    art: String,
    ids: Vec<String>,
}
#[derive(Default)]
pub(crate) struct More {
    pub phone: Mutex<Phone>,
    from: Mutex<Option<From>>,
    noted: AtomicU64,
    /// Playlists as they were before something was done to them.
    undo: Mutex<Vec<(i64, String, String)>>,
    /// Suggestions that were shown, for each playlist.
    shown: Mutex<HashMap<i64, HashSet<String>>>,
    found: Mutex<Vec<Device>>,
    looking: AtomicBool,
    /// The song whose outline is wanted now.
    outlined: Mutex<String>,
    pub transfers: Mutex<Option<Transfers>>,
    /// Where downloads go, as Android says it, and whether the network costs nothing.
    folder: Mutex<PathBuf>,
    wifi: AtomicBool,
    bars: Mutex<Vec<f32>>,
}
const BARS: usize = 40;
const OUTLINE: usize = 96;

pub(crate) fn artwork(t: &Track) -> String {
    if !t.thumbnail.is_empty() { t.thumbnail.clone() } else { t.cover.as_ref().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default() }
}
fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

impl Inner {
    pub(crate) fn keep_phone(&self) {
        let phone = hold(&self.more.phone).clone();
        let _ = hold(&self.store).save_state("phone", &phone);
    }
    /// Music that begins is remembered with what it is played from.
    pub(crate) fn played_from(&self, v: &Value, list: &[Track]) {
        let f = &v["from"];
        let from = (!text(f, "kind").is_empty()).then(|| From {
            kind: text(f, "kind").into(),
            key: text(f, "key").into(),
            title: text(f, "title").into(),
            art: match text(f, "art") {
                "" => list.iter().map(artwork).find(|a| !a.is_empty()).unwrap_or_default(),
                a => a.to_owned(),
            },
            ids: list.iter().map(|t| t.id.clone()).collect(),
        });
        *hold(&self.more.from) = from;
    }
    /// Another song has come on: it is what the listener is in, or the list it is from is.
    pub(crate) fn came(&self, track: &Track) {
        let new = {
            let mut from = hold(&self.more.from);
            // After a restart the queue goes on with the list it was.
            if from.is_none()
                && let Some(b) = hold(&self.more.phone).back_in.first().filter(|b| b.kind != "song").cloned()
            {
                let ids: Vec<String> = self.engine.state().queue.tracks.iter().map(|t| t.id.clone()).collect();
                if ids.contains(&b.song) && ids.contains(&track.id) {
                    *from = Some(From { kind: b.kind, key: b.key, title: b.title, art: b.art, ids });
                }
            }
            match from.as_ref().and_then(|f| f.ids.iter().position(|i| *i == track.id).map(|at| (f.clone(), at))) {
                Some((f, at)) => Back { kind: f.kind, key: f.key, title: f.title, art: f.art, song: track.id.clone(), at, of: f.ids.len(), ..Back::default() },
                None => {
                    *from = None;
                    Back { kind: "song".into(), key: track.id.clone(), title: track.title.clone(), art: artwork(track), song: track.id.clone(), long: track.duration, ..Back::default() }
                }
            }
        };
        let mut phone = hold(&self.more.phone);
        phone.back_in.retain(|b| (&b.kind, &b.key) != (&new.kind, &new.key) && !(b.kind == "song" && b.key == new.song));
        phone.back_in.insert(0, new);
        phone.back_in.truncate(24);
        drop(phone);
        self.keep_phone();
    }
    /// How far the song is, every few seconds.
    pub(crate) fn note_place(&self, st: &State) {
        let second = (st.position / 5.) as u64;
        if self.more.noted.swap(second, Ordering::Relaxed) == second {
            return;
        }
        if let (Some(b), Some(t)) = (hold(&self.more.phone).back_in.first_mut(), st.queue.current())
            && b.song == t.id
        {
            (b.seconds, b.long) = (f64::from(st.position), f64::from(st.duration));
        }
        if second % 6 == 0 {
            self.keep_phone();
        }
    }
    fn songs_of(&self, kind: &str, key: &str) -> Vec<Track> {
        let store = hold(&self.store);
        match kind {
            "album" => store.group_songs("Album", key).unwrap_or_default(),
            "artist" => store.group_songs("Artist", key).unwrap_or_default(),
            "liked" => whole(&store, "Liked", "Added (newest)", 2000).unwrap_or_default(),
            "local" => whole(&store, "Local", "Title", 5000).unwrap_or_default(),
            "playlist" => store.playlist(key.parse().unwrap_or_default()).unwrap_or_default(),
            "mix" => {
                drop(store);
                hold(&self.mixes).mix(key).map(|m| m.tracks.clone()).unwrap_or_default()
            }
            "song" => store.get(key).ok().flatten().into_iter().collect(),
            _ => Vec::new(),
        }
    }
    /// Downloads wait: the listener is offline, or on a network that costs something.
    fn held_back(&self) -> bool {
        let offline = hold(&self.settings).offline;
        offline || hold(&self.more.phone).wifi_only && !self.more.wifi.load(Ordering::Relaxed)
    }
    /// Where a download goes and what it may use.
    fn place(&self) -> Place {
        let lyrics_source = hold(&self.settings).lyrics_source.clone();
        Place {
            tools: self.tools(),
            folder: hold(&self.more.folder).clone(),
            cache: self.data.join("audio-cache"),
            covers: self.data.join("covers"),
            lyrics: self.data.join("lyrics"),
            database: self.data.join("library.sqlite"),
            lyrics_source,
            quality: Quality::Medium,
            offline: self.held_back(),
        }
    }
    pub(crate) fn open_transfers(&self) {
        let t = Transfers::open(&self.data, self.place(), crate::woken);
        *hold(&self.more.transfers) = Some(t);
    }
    fn transfers<T>(&self, work: impl FnOnce(&Transfers) -> T) -> Result<T> {
        hold(&self.more.transfers).as_ref().map(work).context("Downloads have not started.")
    }
    pub(crate) fn elsewhere(&self, st: &State) -> Value {
        st.elsewhere.as_ref().map_or(Value::Null, |e| {
            let (stage, why) = match &e.stage {
                Stage::Starting => ("starting", ""),
                Stage::Playing => ("playing", ""),
                Stage::Resting => ("resting", ""),
                Stage::Stopped => ("stopped", ""),
                Stage::Lost(why) => ("lost", why.as_str()),
            };
            json!({"id": e.id, "name": e.name, "stage": stage, "why": why, "volume": e.volume})
        })
    }
    pub(crate) fn under_way(&self) -> Value {
        hold(&self.more.transfers).as_ref().map_or(json!([0, 0]), |t| json!(t.under_way()))
    }
    fn found_devices(&self) -> Value {
        json!(
            hold(&self.more.found)
                .iter()
                .map(|d| json!({"id": d.id, "name": d.name, "model": d.model, "way": d.way.name(), "looks": match d.looks { Looks::Tv => "tv", Looks::Headphones => "headphones", Looks::Computer => "computer", Looks::Speaker => "speaker" }}))
                .collect::<Vec<_>>()
        )
    }
    fn before(&self, id: i64) -> Result<()> {
        let kept = hold(&self.store).kept_playlist(id)?;
        let mut undo = hold(&self.more.undo);
        undo.push((id, kept.0, kept.1));
        let many = undo.len().saturating_sub(20);
        undo.drain(..many);
        Ok(())
    }
    /// What a playlist's page shows.
    fn playlist_page(&self, id: i64) -> Result<Value> {
        let (name, list) = {
            let store = hold(&self.store);
            let name = store.playlists()?.into_iter().find(|(i, _)| *i == id).map(|(_, n)| n).context("That playlist is not there any more.")?;
            (name, store.playlist(id)?)
        };
        let seconds: f64 = list.iter().map(|t| t.duration.max(0.)).sum();
        let picture = hold(&self.more.phone).pictures.get(&id.to_string()).cloned().unwrap_or_default();
        Ok(json!({"id": id, "name": name, "seconds": seconds, "picture": picture, "doubles": playlist::doubles(&list), "tracks": list, "undo": hold(&self.more.undo).iter().any(|u| u.0 == id)}))
    }
    /// The outline of the song that plays, 0 to 100, if its recording is on the phone.
    fn outline(&self, t: &Track) -> Result<Value> {
        let dir = self.data.join("outlines");
        let name = digest(t.id.as_bytes());
        let file = dir.join(&name);
        if let Ok(bytes) = std::fs::read(&file)
            && bytes.len() == OUTLINE
        {
            return Ok(json!(bytes));
        }
        (*hold(&self.more.outlined)).clone_from(&t.id);
        // The best copy is what plays, so it is what is drawn.
        let played = rillune_core::better::find(t, true).unwrap_or_else(|| t.clone());
        let cache = self.data.join("audio-cache");
        let Some(path) = provider::kept(&played, &cache).or_else(|| provider::kept(t, &cache)) else { return Ok(Value::Null) };
        let wanted = || *hold(&self.more.outlined) == t.id;
        let levels = match bare::outline(&path, OUTLINE, &|| !wanted()) {
            Ok(l) => l,
            // What the player's own decoders cannot read, FFmpeg can.
            Err(e) => {
                let ffmpeg = self.tools().ffmpeg;
                if !wanted() || !ffmpeg.is_file() {
                    return Err(e);
                }
                render::outline(&ffmpeg, &path, OUTLINE)?
            }
        };
        let bytes: Vec<u8> = levels.iter().map(|l| (l * 100.).round().clamp(0., 100.) as u8).collect();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&file, &bytes);
        // A thousand of them are a hundred kilobytes. The oldest go.
        let mut all: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        if all.len() > 1000 {
            all.sort();
            for (_, old) in all.iter().take(all.len() - 900) {
                let _ = std::fs::remove_file(old);
            }
        }
        Ok(json!(bytes))
    }
    fn look(&self, dark: bool, mode: &str) -> Value {
        let mut s = hold(&self.settings).clone();
        // For a picture of how another mode would look.
        if !mode.is_empty() {
            s.color_mode = mode.into();
        }
        let phone = hold(&self.more.phone).clone();
        if phone.follow
            && let Some(t) = self.engine.state().queue.current()
            && let Some(c) = self.accent_of(t)
        {
            s.accent = format!("#{c:06X}");
        }
        let light = match s.color_mode.as_str() {
            "Light" => true,
            "Dark" => false,
            _ => !dark,
        };
        let p = theme::of(&s, light);
        let [page, panel, foot, bar, end] = theme::washes(&p, light, !phone.plain);
        let (top, bottom) = theme::brand(p.accent);
        // As faint as it can still be read where the page is tinted, which is at its top.
        let faint = (0..=22).rev().map(|n| theme::blend(p.muted, p.background, n as f32 / 100.)).find(|c| theme::contrast(*c, page) >= 4.5).unwrap_or(p.muted);
        let (corner, density) = theme::shape(&s.corner_style, &s.density);
        json!({
            "light": light, "ground": hex(p.lowest), "page": hex(p.background), "panel": hex(p.low), "raised": hex(p.raised), "high": hex(p.highest),
            "text": hex(p.foreground), "muted": hex(p.muted), "faint": hex(faint), "line": hex(p.border), "danger": hex(p.danger),
            "accent": hex(p.accent), "on_accent": hex(p.on_accent), "lit": hex(theme::lit(p.accent, page)), "box": hex(p.accent_container), "on_box": hex(p.on_accent_container),
            "wash": hex(page), "wash_panel": hex(panel), "wash_foot": hex(foot), "bar": hex(bar), "bar_end": hex(end), "brand": hex(top), "brand_foot": hex(bottom),
            "corner": corner, "density": density, "plain": phone.plain, "still": s.reduced_motion, "text_size": phone.text_size,
        })
    }
    /// The colour of a cover, for an app that may wear it.
    fn accent_of(&self, t: &Track) -> Option<u32> {
        let dir = self.data.join("covers");
        // A streamed song's cover is drawn by the app from its address and never kept here:
        // it is fetched for this, once.
        let file = t.cover.clone().filter(|c| c.is_file()).or_else(|| library::kept_thumbnail(t, &dir)).or_else(|| library::thumbnail(t, &dir, &rillune_core::work::Ticket::detached()).ok().flatten())?;
        library::cover_vivid(&file)
    }
    fn shelf_of(cards: Vec<Card>, title: &str) -> Shelf {
        Shelf { title: title.into(), cards, more: String::new() }
    }

    /// The requests of this file; `None` is one it does not know.
    pub(crate) fn more(&self, what: &str, v: &Value, ticket: &Ticket) -> Option<Result<Value>> {
        let ok = || Ok(json!(true));
        let id = || v["id"].as_i64().unwrap_or_default();
        Some((|| -> Result<Value> {
            match what {
                // ---- how it looks, and what the phone keeps
                "look" => Ok(self.look(v["dark"].as_bool().unwrap_or(true), text(v, "mode"))),
                "phone" => {
                    let mut p = serde_json::to_value(&*hold(&self.more.phone))?;
                    p["back_in"] = Value::Null;
                    // Said on every TIDAL page, in the core's words.
                    p["tidal_about"] = rillune_core::source::tidal::ABOUT.into();
                    p["tidal_offered"] = rillune_core::source::tidal::OFFERED.into();
                    Ok(p)
                }
                "phone_set" => {
                    let next: Phone = {
                        let mut all = serde_json::to_value(&*hold(&self.more.phone))?;
                        for (key, value) in v["values"].as_object().context("Nothing to set")? {
                            if all.get(key).is_none() {
                                bail!("There is no setting called {key}");
                            }
                            all[key] = value.clone();
                        }
                        serde_json::from_value(all).context("That setting does not take that value")?
                    };
                    *hold(&self.more.phone) = next;
                    self.keep_phone();
                    let place = self.place();
                    let _ = self.transfers(|t| t.configure(place));
                    ok()
                }
                "network" => {
                    self.more.wifi.store(v["wifi"].as_bool().unwrap_or(true), Ordering::Relaxed);
                    if !text(v, "folder").is_empty() {
                        *hold(&self.more.folder) = text(v, "folder").into();
                    }
                    let place = self.place();
                    let _ = self.transfers(|t| t.configure(place));
                    ok()
                }
                // ---- Home
                "front" => {
                    let back = hold(&self.more.phone).back_in.clone();
                    let mut jump = Vec::new();
                    for b in back {
                        // A list that is empty or gone is nothing to come back to.
                        if b.kind != "song" && !matches!(b.kind.as_str(), "remote" | "liked") && self.songs_of(&b.kind, &b.key).is_empty() {
                            continue;
                        }
                        let of = hold(&self.store).get(&b.song).ok().flatten().unwrap_or_default();
                        let drawn = artwork(&of);
                        let (song, artist) = (of.title, of.artist);
                        let share = if b.kind == "song" { if b.long > 0. { b.seconds / b.long } else { 0. } } else if b.of > 0 { (b.at as f64 + if b.long > 0. { b.seconds / b.long } else { 0. }) / b.of as f64 } else { 0. };
                        let mut one = serde_json::to_value(&b)?;
                        (one["song_title"], one["artist"], one["share"]) = (json!(song), json!(artist), json!(share));
                        // A list without a picture of its own wears the song's.
                        if b.art.is_empty() && b.kind != "mix" && b.kind != "liked" {
                            one["art"] = json!(drawn);
                        }
                        if b.kind == "playlist"
                            && let Some(p) = hold(&self.more.phone).pictures.get(&b.key)
                        {
                            one["art"] = json!(p);
                        }
                        jump.push(one);
                        if jump.len() == 8 {
                            break;
                        }
                    }
                    // Before anything was remembered there is the history.
                    if jump.is_empty() {
                        jump = hold(&self.store).history()?.into_iter().filter(|t| !t.blocked).take(6).map(|t| json!({"kind": "song", "key": t.id, "title": t.title, "art": artwork(&t), "song": t.id, "artist": t.artist, "song_title": t.title, "share": 0})).collect();
                    }
                    let mut artists: Vec<(String, usize)> = hold(&self.store).groups("Artist", 0, 20_000)?;
                    artists.retain(|(n, _)| !n.trim().is_empty() && !n.eq_ignore_ascii_case("unknown"));
                    artists.sort_by(|a, b| b.1.cmp(&a.1));
                    let artists: Vec<Value> = artists
                        .into_iter()
                        .take(14)
                        .map(|(name, n)| {
                            let art = hold(&self.store).group_page("Artist", &name, "Title", 0, 6).unwrap_or_default().iter().map(artwork).find(|a| !a.is_empty()).unwrap_or_default();
                            json!({"name": name, "count": n, "thumbnail": art})
                        })
                        .collect();
                    let out = hold(&self.mixes).out.clone();
                    Ok(json!({"jump": jump, "artists": artists, "out": out}))
                }
                "come_back" => {
                    let (kind, key) = (text(v, "kind"), text(v, "key"));
                    let back = hold(&self.more.phone).back_in.iter().find(|b| b.kind == kind && b.key == key).cloned().unwrap_or_else(|| Back { kind: kind.into(), key: key.into(), song: key.into(), ..Back::default() });
                    let mut list = self.songs_of(kind, key);
                    if list.is_empty() && kind == "remote" {
                        list = self.known(ytm::page(key, ticket)?.tracks);
                        let _ = hold(&self.store).ingest_all(&list);
                    }
                    if list.is_empty() {
                        bail!("There is nothing to play.");
                    }
                    let at = list.iter().position(|t| t.id == back.song).unwrap_or(0);
                    self.played_from(&json!({"from": if kind == "song" { Value::Null } else { json!({"kind": kind, "key": key, "title": back.title, "art": back.art}) }}), &list);
                    self.engine.send(Command::Choose(list, at))?;
                    if back.seconds > 10. && back.long > 0. && back.seconds < back.long - 20. {
                        self.engine.send(Command::Seek(back.seconds as f32))?;
                    }
                    ok()
                }
                "songs_of" => {
                    let kind = text(v, "kind");
                    let list = self.songs_of(kind, text(v, "key"));
                    // The library's own songs are known as they are; a mix was made earlier.
                    Ok(json!(if kind == "mix" { self.known(list) } else { list }))
                }
                "mix_refuse" => {
                    let t: Track = serde_json::from_value(v["track"].clone())?;
                    let mut kept = hold(&self.mixes);
                    kept.refuse(&t);
                    kept.save(&self.data);
                    ok()
                }
                "mix_drop" => {
                    let mut kept = hold(&self.mixes);
                    kept.refuse_mix(text(v, "key"));
                    kept.save(&self.data);
                    ok()
                }
                "taste" => {
                    let query = text(v, "query");
                    let artists = |cards: Vec<Card>| -> Vec<Card> {
                        let mut all: Vec<Card> = Vec::new();
                        for c in cards.into_iter().filter(|c| c.kind == Kind::Artist) {
                            if !all.iter().any(|x| x.id == c.id) {
                                all.push(c);
                            }
                        }
                        all
                    };
                    let list = if query.trim().is_empty() {
                        let of = |country: &str| artists(ytm::charts(country, ticket).unwrap_or_default().into_iter().flat_map(|s| s.cards).collect());
                        let here = match text(v, "country") {
                            c if c.len() == 2 => of(c),
                            _ => Vec::new(),
                        };
                        // A country without charts of its own is answered with the world's.
                        let first = |a: &[Card]| a.iter().take(8).map(|c| c.id.clone()).collect::<Vec<_>>();
                        if here.is_empty() || first(&here) == first(&of("ZZ")) { of("US") } else { here }
                    } else {
                        artists(ytm::search(query, Filter::Artists, ticket)?.cards)
                    };
                    Ok(json!({"cards": list, "picked": hold(&self.mixes).picked}))
                }
                "taste_set" => {
                    let names: Vec<String> = serde_json::from_value(v["names"].clone())?;
                    let mut kept = hold(&self.mixes);
                    if kept.picked != names {
                        kept.picked = names;
                        // Today's are made again, from them.
                        kept.day = 0;
                        kept.save(&self.data);
                    }
                    ok()
                }
                // ---- finding
                "find" => self.find(text(v, "query").trim(), text(v, "filter"), ticket),
                "around" => {
                    let shelves = match text(v, "what") {
                        "Charts" => {
                            let here = match text(v, "country") {
                                c if c.len() == 2 => ytm::charts(c, ticket).unwrap_or_default(),
                                _ => Vec::new(),
                            };
                            if here.iter().all(|s| s.cards.is_empty()) { ytm::charts("US", ticket)? } else { here }
                        }
                        "New this week" => {
                            let out = hold(&self.mixes).out.clone();
                            let mine: Vec<Card> = out.into_iter().map(|r| Card { kind: Kind::Album, id: r.id, title: r.title, subtitle: r.artist, thumbnail: r.thumbnail, track: None }).collect();
                            let words = "new music this week";
                            let mut all = vec![Self::shelf_of(mine, "From your artists")];
                            all.push(Self::shelf_of(ytm::search(words, Filter::Playlists, ticket)?.cards, "Playlists of new music"));
                            all
                        }
                        mood => {
                            let found = |words: &str, f: Filter| ytm::search(words, f, ticket).map(|f| f.cards).unwrap_or_default();
                            vec![
                                Self::shelf_of(found(&format!("{mood} music"), Filter::Playlists), &format!("{mood}: playlists")),
                                Self::shelf_of(found(&format!("{mood} songs mix"), Filter::Playlists), "More like it"),
                            ]
                        }
                    };
                    Ok(json!(shelves.into_iter().filter(|s| !s.cards.is_empty()).collect::<Vec<_>>()))
                }
                // ---- playlists
                "playlist_page" => self.playlist_page(id()),
                "playlist_rename" => {
                    self.before(id())?;
                    hold(&self.store).rename_playlist(id(), text(v, "name").trim())?;
                    ok()
                }
                "playlist_move" => {
                    self.before(id())?;
                    let from: Vec<usize> = serde_json::from_value(v["from"].clone())?;
                    hold(&self.store).move_in_playlist(id(), &from, at(v, "to"))?;
                    ok()
                }
                "playlist_drop" => {
                    self.before(id())?;
                    let places: Vec<usize> = serde_json::from_value(v["places"].clone())?;
                    hold(&self.store).drop_from_playlist(id(), &places)?;
                    ok()
                }
                "playlist_sort" => {
                    self.before(id())?;
                    let store = hold(&self.store);
                    let list = store.playlist(id())?;
                    let mut places: Vec<usize> = (0..list.len()).collect();
                    let low = |s: &str| s.to_lowercase();
                    match text(v, "by") {
                        "Title" => places.sort_by_key(|i| low(&list[*i].title)),
                        "Artist" => places.sort_by_key(|i| (low(&list[*i].artist), low(&list[*i].album))),
                        "Album" => places.sort_by_key(|i| (low(&list[*i].album), low(&list[*i].title))),
                        "Length" => places.sort_by(|a, b| list[*a].duration.total_cmp(&list[*b].duration)),
                        "Turned round" => places.reverse(),
                        _ => fastrand_shuffle(&mut places),
                    }
                    store.order_playlist(id(), &places)?;
                    ok()
                }
                "playlist_undo" => {
                    let last = {
                        let mut undo = hold(&self.more.undo);
                        let at = undo.iter().rposition(|u| u.0 == id()).context("There is nothing to take back.")?;
                        undo.remove(at)
                    };
                    hold(&self.store).put_playlist(last.0, &last.1, &last.2)?;
                    ok()
                }
                "playlist_delete" => {
                    let kept = hold(&self.store).kept_playlist(id())?;
                    hold(&self.store).delete_playlist(id())?;
                    hold(&self.more.undo).push((id(), kept.0, kept.1));
                    hold(&self.more.phone).back_in.retain(|b| !(b.kind == "playlist" && b.key == id().to_string()));
                    self.keep_phone();
                    ok()
                }
                "playlist_add_all" => {
                    self.before(id())?;
                    let list = tracks(&v["tracks"])?;
                    let mut store = hold(&self.store);
                    let _ = store.ingest_all(&list);
                    let mut n = 0;
                    for t in &list {
                        n += usize::from(store.add_to_playlist(id(), t)?);
                    }
                    Ok(json!(n))
                }
                "playlist_ideas" => {
                    let (list, pool, name) = {
                        let store = hold(&self.store);
                        let name = store.playlists()?.into_iter().find(|(i, _)| *i == id()).map(|(_, n)| n).unwrap_or_default();
                        (store.playlist(id())?, store.radio_pool(300).unwrap_or_default(), name)
                    };
                    let s = hold(&self.settings).clone();
                    let seeds = if list.is_empty() { hold(&self.store).history()?.into_iter().take(4).collect() } else { playlist::seeds(&list, &mut rng()) };
                    let lists = playlist::gather(list.is_empty().then_some(name.as_str()), &seeds, &pool, !s.offline, ticket);
                    let shown = hold(&self.more.shown).get(&id()).cloned().unwrap_or_default();
                    let mut round = playlist::pick(lists.clone(), &list, &shown, &s.blocked_artists, playlist::IDEAS);
                    let again = round.is_empty() && !shown.is_empty();
                    if again {
                        round = playlist::pick(lists, &list, &HashSet::new(), &s.blocked_artists, playlist::IDEAS);
                    }
                    let mut all = hold(&self.more.shown);
                    if all.len() > 12 && !all.contains_key(&id()) {
                        all.clear();
                    }
                    let shown = all.entry(id()).or_default();
                    if again {
                        shown.clear();
                    }
                    shown.extend(round.iter().map(playlist::mark));
                    drop(all);
                    Ok(json!(self.known(round)))
                }
                "playlist_text" => {
                    let (name, list) = {
                        let store = hold(&self.store);
                        (store.playlists()?.into_iter().find(|(i, _)| *i == id()).map(|(_, n)| n).unwrap_or_default(), store.playlist(id())?)
                    };
                    Ok(json!(playlist::as_text(&name, &list)))
                }
                "playlist_picture" => {
                    let from = PathBuf::from(text(v, "file"));
                    let key = id().to_string();
                    let old = hold(&self.more.phone).pictures.remove(&key);
                    if let Some(old) = old {
                        let _ = std::fs::remove_file(old);
                    }
                    if from.is_file() {
                        let dir = self.data.join("pictures");
                        std::fs::create_dir_all(&dir)?;
                        let to = dir.join(format!("{}-{}.jpg", key, unix_now()));
                        library::square(&from, &to, 640)?;
                        hold(&self.more.phone).pictures.insert(key, to.to_string_lossy().into_owned());
                    }
                    self.keep_phone();
                    ok()
                }
                "queue_drop" => {
                    let mut places: Vec<usize> = serde_json::from_value(v["places"].clone())?;
                    places.sort_unstable();
                    self.queue_change(|q| {
                        for i in places.into_iter().rev() {
                            if q.current != Some(i) {
                                q.remove(i);
                            }
                        }
                    });
                    ok()
                }
                // ---- the song that plays
                "outline" => self.outline(&serde_json::from_value(v["track"].clone())?),
                "translate" => {
                    let t: Track = serde_json::from_value(v["track"].clone())?;
                    let s = hold(&self.settings).clone();
                    let words = lyrics::fetch(&t, &self.data.join("lyrics"), &s.lyrics_source, ticket)?;
                    let lines: Vec<String> = words.lines.iter().map(|(_, l)| l.clone()).collect();
                    let to = match text(v, "to") {
                        "" => s.translate_to.as_str(),
                        to => to,
                    };
                    let got = translate::translate(&lines, to, &s.deepl_key, ticket)?;
                    if got.same_language(to) {
                        bail!("These lyrics are already in {}.", translate::language_name(to));
                    }
                    Ok(json!(got.lines))
                }
                "bars" => {
                    spectrum::watch();
                    let levels = self.engine.levels();
                    let playing = self.engine.state().playing;
                    let mut bars = hold(&self.more.bars);
                    bars.resize(BARS, 0.);
                    for (i, bar) in bars.iter_mut().enumerate() {
                        let edge = |i: usize| (((spectrum::BINS as f32).powf(i as f32 / BARS as f32) - 1.) as usize).min(spectrum::BINS - 1);
                        let (from, to) = (edge(i), edge(i + 1).max(edge(i) + 1).min(spectrum::BINS));
                        let now = if playing { (f32::from(levels.bins[from..to].iter().copied().max().unwrap_or(0)) / 255.).powf(1.3) } else { 0. };
                        *bar = if now > *bar { *bar + (now - *bar) * 0.6 } else { *bar * 0.78 };
                    }
                    Ok(json!(bars.iter().map(|b| (b * 100.).round() as u8).collect::<Vec<_>>()))
                }
                // ---- other devices
                "devices" => {
                    if v["look"].as_bool() == Some(true) && !self.more.looking.swap(true, Ordering::AcqRel) {
                        hold(&self.more.found).clear();
                        std::thread::Builder::new().name("rillune-look".into()).spawn(|| crate::with(|p| p.look_around()))?;
                    }
                    Ok(json!({"found": self.found_devices(), "looking": self.more.looking.load(Ordering::Acquire), "elsewhere": self.elsewhere(&self.engine.state())}))
                }
                "play_on" => {
                    let device = match text(v, "id") {
                        "" => None,
                        id => Some(Box::new(hold(&self.more.found).iter().find(|d| d.id == id).cloned().context("That device does not answer any more.")?)),
                    };
                    self.engine.send(Command::PlayOn(device))?;
                    ok()
                }
                "volume_there" => {
                    self.engine.send(Command::VolumeThere(number(v, "to").clamp(0., 1.) as f32))?;
                    ok()
                }
                // ---- downloads
                "download" => {
                    let list = tracks(&v["tracks"])?;
                    let mut options: Options = if v["options"].is_null() { hold(&self.more.phone).download.clone() } else { serde_json::from_value(v["options"].clone()).context("That is not a way to save a song")? };
                    if v["with_sound"].as_bool().unwrap_or_else(|| hold(&self.more.phone).with_sound) {
                        options.sound = Some(render::Shape::now(&hold(&self.settings)));
                    }
                    let (n, why) = self.transfers(|t| t.add(&list, &options))?;
                    Ok(json!({"added": n, "why": why}))
                }
                "downloads" => {
                    let list = self.transfers(|t| t.list())?;
                    let used: u64 = list.iter().filter(|i| i.stage == Step::Done).map(|i| i.size).sum();
                    let held = self.held_back() && list.iter().any(|i| i.stage == Step::Waiting);
                    Ok(json!({"items": list.iter().map(item).collect::<Vec<_>>(), "size": storage::size(used), "done": list.iter().filter(|i| i.stage == Step::Done).count(), "held": held, "under_way": self.under_way()}))
                }
                "download_news" => Ok(json!(self.transfers(|t| t.news())?.iter().map(|(i, ok)| json!({"title": i.track.title, "ok": ok, "error": i.error, "files": i.files})).collect::<Vec<_>>())),
                "download_turn" => {
                    let one = v["id"].as_u64();
                    self.transfers(|t| match text(v, "to") {
                        "pause" => t.pause(one),
                        "go" => t.go_on(one),
                        "again" => t.again(one),
                        "remove" => t.remove(one.unwrap_or_default()),
                        _ => t.forget_finished(),
                    })?;
                    ok()
                }
                "download_about" => {
                    let mut t: Track = serde_json::from_value(v["track"].clone())?;
                    // A song of the radio comes without its length; the one that plays has it.
                    if t.duration <= 0. {
                        let state = self.engine.state();
                        if state.queue.current().is_some_and(|c| c.id == t.id) {
                            t.duration = f64::from(state.duration);
                        } else {
                            t.duration = hold(&self.store).get(&t.id).ok().flatten().map_or(0., |k| k.duration);
                        }
                    }
                    let s = hold(&self.settings).clone();
                    let formats: Vec<Value> = if self.tools().ffmpeg.is_file() { &["same", "flac", "mp3-320", "aac-256", "opus-160", "wav"][..] } else { &["same", "flac", "wav"] }
                        .iter()
                        .map(|k| {
                            let f = render::format(k);
                            let bytes = render::estimate(&t, &Options { format: f.key.into(), ..Options::default() });
                            json!({"key": f.key, "name": f.name, "note": f.note, "bytes": bytes})
                        })
                        .collect();
                    Ok(json!({"may": render::may(&t).err(), "formats": formats, "sound": render::Shape::now(&s).words(), "speed": s.speed, "have": self.transfers(|d| d.of(&t.id))?.as_ref().map(item)}))
                }
                // ---- what was played
                "stats" => {
                    let offset = v["offset"].as_i64().unwrap_or_default().clamp(-50_400, 50_400);
                    let range = match text(v, "range") {
                        "This year" => "6 months",
                        r => r,
                    };
                    let r = stats::report(&self.data, range, unix_now());
                    let reach = stats::RANGES.iter().find(|(n, _)| *n == range).and_then(|(_, r)| *r);
                    let plays = stats::plays_since(&stats::log_path(&self.data), reach.map_or(0, |r| unix_now() - r));
                    let mut hours = [0u32; 24];
                    let mut days: HashSet<i64> = HashSet::new();
                    for (_, at) in &plays {
                        hours[((at + offset).rem_euclid(86_400) / 3600) as usize] += 1;
                        days.insert(mixes::day_of(at + offset));
                    }
                    let today = mixes::day_of(unix_now() + offset);
                    let first = if days.contains(&today) { today } else { today - 1 };
                    let streak = (0..).take_while(|n| days.contains(&(first - n))).count();
                    let songs: Vec<Value> = r.songs.iter().map(|(t, n)| json!({"track": t, "plays": n})).collect();
                    let art = |name: &str| r.songs.iter().find(|(t, _)| t.artist.trim() == name).map(|(t, _)| artwork(t)).unwrap_or_default();
                    let artists: Vec<Value> = r.artists.iter().map(|(name, n, _)| json!({"name": name, "plays": n, "thumbnail": art(name)})).collect();
                    Ok(json!({"plays": r.plays, "seconds": r.seconds, "songs": songs, "artists": artists, "song_count": r.distinct_songs, "artist_count": r.distinct_artists, "hours": hours, "streak": streak}))
                }
                _ => bail!("\u{0}"),
            }
        })())
        .filter(|r| !r.as_ref().is_err_and(|e| e.to_string() == "\u{0}"))
    }

    fn look_around(&self) {
        devices::look(Duration::from_secs(5), |d| {
            let mut found = hold(&self.more.found);
            if !found.iter().any(|f| f.id == d.id) {
                found.push(d);
                found.sort_by_key(|d| d.name.to_lowercase());
                drop(found);
                self.raise();
            }
        });
        self.more.looking.store(false, Ordering::Release);
        self.raise();
    }

    /// Everything that answers to some words: the best match, songs, cards and what is here.
    fn find(&self, query: &str, filter: &str, ticket: &Ticket) -> Result<Value> {
        if query.is_empty() {
            return Ok(json!({}));
        }
        let offline = hold(&self.settings).offline;
        let mine = hold(&self.store).page(query, "Local", "Title", 0, 30)?;
        let listed: Vec<Value> = hold(&self.store).playlist_picks()?.into_iter().filter(|(_, n, _)| n.to_lowercase().contains(&query.to_lowercase())).take(6).map(|(id, name, n)| json!({"id": id, "name": name, "count": n})).collect();
        if filter == "Yours" || offline {
            let all = hold(&self.store).page(query, "", "Title", 0, 60)?;
            return Ok(json!({"tracks": all, "mine": [], "lists": listed, "albums": [], "artists": [], "playlists": []}));
        }
        // The listener's own TIDAL, as their subscription has it.
        if filter == rillune_core::source::tidal::SOURCE {
            use rillune_core::source::{Kind, tidal};
            let tidal = tidal::catalogue();
            // Songs, artists, records and playlists, asked at the same time.
            let (found, cards) = std::thread::scope(|s| {
                let cards = s.spawn(|| tidal.cards(&self.data, query).unwrap_or_default());
                (tidal.search(&self.data, query), cards.join().unwrap_or_default())
            });
            let of = |k: Kind| cards.iter().filter(|c| c.kind == k).cloned().collect::<Vec<Card>>();
            return Ok(json!({"tracks": self.known(found?), "mine": [], "lists": [], "albums": of(Kind::Album), "artists": of(Kind::Artist), "playlists": of(Kind::Playlist), "tidal": true}));
        }
        if filter == soundcloud::SOURCE {
            let found = soundcloud::search(query, ticket)?;
            let _ = hold(&self.store).ingest_all(&found);
            return Ok(json!({"tracks": self.known(found), "mine": [], "lists": [], "albums": [], "artists": [], "playlists": []}));
        }
        let wants = |f: &str| filter.is_empty() || filter == "All" || filter == f;
        let ask = |f: Filter, on: bool| if on { ytm::search(query, f, ticket) } else { Ok(Default::default()) };
        let (songs, albums, artists, playlists, server, archive, cloud) = std::thread::scope(|s| {
            let songs = s.spawn(|| ask(Filter::Songs, wants("Songs")));
            let albums = s.spawn(|| ask(Filter::Albums, wants("Albums")));
            let artists = s.spawn(|| ask(Filter::Artists, wants("Artists")));
            let playlists = s.spawn(|| ask(Filter::Playlists, wants("Playlists")));
            let server = s.spawn(|| if subsonic::signed_in() && wants("Songs") { subsonic::search(query, ticket).unwrap_or_default() } else { Vec::new() });
            let old = s.spawn(|| match filter {
                "Archive" => archive::search(query, ticket).unwrap_or_default(),
                _ => Vec::new(),
            });
            let cloud = s.spawn(|| if filter.is_empty() || filter == "All" { soundcloud::search(query, ticket).unwrap_or_default() } else { Vec::new() });
            let none = || Err(anyhow::anyhow!("The search broke off."));
            (songs.join().unwrap_or_else(|_| none()), albums.join().unwrap_or_else(|_| none()), artists.join().unwrap_or_else(|_| none()), playlists.join().unwrap_or_else(|_| none()), server.join().unwrap_or_default(), old.join().unwrap_or_default(), cloud.join().unwrap_or_default())
        });
        // What is here is an answer even when the service gives none.
        let all = [&songs, &albums, &artists, &playlists];
        if all.iter().all(|r| r.is_err()) && mine.is_empty() && server.is_empty() && listed.is_empty() && archive.is_empty() && cloud.is_empty() {
            return songs.map(|_| Value::Null);
        }
        let (mut list, cards) = (songs.unwrap_or_default().tracks, |r: Result<rillune_core::source::Found>, n: usize| r.unwrap_or_default().cards.into_iter().take(n).collect::<Vec<Card>>());
        let many = !filter.is_empty() && filter != "All";
        let (albums, artists, playlists) = (cards(albums, if many { 40 } else { 10 }), cards(artists, if many { 40 } else { 8 }), cards(playlists, if many { 40 } else { 8 }));
        list.splice(0..0, server.into_iter().take(5));
        list.extend(archive);
        let cloud: Vec<Track> = cloud.into_iter().take(6).collect();
        let _ = hold(&self.store).ingest_all(&list);
        let _ = hold(&self.store).ingest_all(&cloud);
        let plain = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let words = plain(query);
        let best = if many {
            Value::Null
        } else if let Some(a) = artists.first().filter(|a| plain(&a.title) == words || list.first().is_none_or(|t| plain(&t.title) != words && plain(&a.title).starts_with(&words))) {
            json!({"card": a})
        } else {
            list.first().map_or(Value::Null, |t| json!({"track": t}))
        };
        Ok(json!({"best": best, "tracks": self.known(list), "cloud": self.known(cloud), "mine": if many { Vec::new() } else { mine.into_iter().take(4).collect::<Vec<_>>() }, "lists": listed, "albums": albums, "artists": artists, "playlists": playlists}))
    }
}

fn item(i: &Item) -> Value {
    let stage = match i.stage {
        Step::Waiting => "waiting",
        Step::Running => "running",
        Step::Paused => "paused",
        Step::Done => "done",
        Step::Failed => "failed",
    };
    json!({"id": i.id, "track": i.track, "stage": stage, "done": i.done, "doing": i.doing, "left": i.left, "files": i.files, "size": storage::size(i.size), "error": i.error, "at": i.at,
        "format": render::format(&i.options.format).name, "sound": i.options.sound.is_some()})
}
fn rng() -> fastrand::Rng {
    fastrand::Rng::new()
}
fn fastrand_shuffle(list: &mut [usize]) {
    rng().shuffle(list);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;

    fn tone(path: &std::path::Path, seconds: u32) {
        let n = 8000 * seconds;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n * 2).to_le_bytes());
        b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        b.extend(8000u32.to_le_bytes());
        b.extend(16000u32.to_le_bytes());
        b.extend(b"\x02\0\x10\0data");
        b.extend((n * 2).to_le_bytes());
        b.extend((0..n).flat_map(|i| (((i as f32 * 0.3).sin() * 9000.) as i16).to_le_bytes()));
        std::fs::write(path, b).unwrap();
    }
    fn call(p: &Player, v: Value) -> Value {
        p.call(&v).unwrap_or_else(|e| json!({"error": e.to_string()}))
    }
    #[test]
    #[ignore = "reaches TIDAL with the account signed in on this computer"]
    fn live_the_phone_shows_your_tidal() {
        let dir = std::env::temp_dir().join(format!("rillune-phone-tidal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let signed = std::path::Path::new(&std::env::var("LOCALAPPDATA").unwrap()).join("Rillune-GPUI").join("tidal.json");
        std::fs::copy(signed, dir.join("tidal.json")).unwrap();
        let p = Player::start(dir.clone()).unwrap();
        let home = call(&p, json!({"do": "home"}));
        let first = &home[0];
        println!("first on Home: {} with {} cards, the first {} ({})", first["title"], first["cards"].as_array().map_or(0, Vec::len), first["cards"][0]["title"], first["cards"][0]["subtitle"]);
        assert_eq!((first["title"].as_str(), first["cards"][0]["id"].as_str(), first["more"].as_str()), (Some("Your collection"), Some("tidal:favourites"), Some("tidal:collection")));
        assert_eq!(home.as_array().unwrap().iter().filter(|s| s["more"].as_str().is_some_and(|m| m.starts_with("tidal:"))).count(), 1, "one row");
        let found = call(&p, json!({"do": "find", "query": "sweater weather", "filter": "TIDAL"}));
        assert_eq!(found["tidal"], true);
        assert_eq!(found["tracks"][0]["source"], "TIDAL", "{found}");
        let page = call(&p, json!({"do": "page", "id": "tidal:collection"}));
        assert!(page["shelves"].as_array().is_some_and(|s| !s.is_empty()), "the playlists and albums are on it");
        println!("favourites: {} songs; search: {}", page["tracks"].as_array().map_or(0, Vec::len), found["tracks"][0]["title"]);
        assert!(page["tracks"].as_array().is_some_and(|t| !t.is_empty()));
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pages_of_the_phone_are_answered() {
        let dir = std::env::temp_dir().join(format!("rillune-more-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Player::start(dir.clone()).unwrap();
        call(&p, json!({"do": "set", "values": {"offline": true}}));
        let song = |id: &str, title: &str, artist: &str, long: f64| json!({"id": id, "title": title, "artist": artist, "album": "Rec", "source": "YouTube Music", "duration": long, "thumbnail": format!("https://x/{id}")});
        let all = json!([song("a", "Zebra", "Ada", 100.), song("b", "Apple", "Bo", 300.), song("c", "Moon", "Ada", 200.)]);

        // the look is the window's own, light and dark
        let (dark, light) = (call(&p, json!({"do": "look", "dark": true})), call(&p, json!({"do": "look", "dark": false})));
        assert!(dark["light"] == false && dark["accent"].as_str().unwrap().starts_with('#'));
        call(&p, json!({"do": "set", "values": {"color_mode": "System"}}));
        let system = call(&p, json!({"do": "look", "dark": false}));
        assert!(system["light"] == true && system["accent"] == "#d49c83" || light["light"] == true, "{system}");
        assert_eq!(call(&p, json!({"do": "phone_set", "values": {"plain": true, "words_size": 1.2}})), json!(true));
        assert!(call(&p, json!({"do": "phone_set", "values": {"nonsense": 1}}))["error"].is_string());
        assert!(call(&p, json!({"do": "phone"}))["plain"] == true);

        // a playlist can be put in order, and everything taken back
        let id = call(&p, json!({"do": "playlist_save", "name": "Mine", "tracks": all}));
        let names = |p: &Player| call(p, json!({"do": "playlist_page", "id": id}))["tracks"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(names(&p), ["Zebra", "Apple", "Moon"]);
        call(&p, json!({"do": "playlist_sort", "id": id, "by": "Title"}));
        assert_eq!(names(&p), ["Apple", "Moon", "Zebra"]);
        call(&p, json!({"do": "playlist_sort", "id": id, "by": "Length"}));
        assert_eq!(names(&p), ["Zebra", "Moon", "Apple"]);
        call(&p, json!({"do": "playlist_move", "id": id, "from": [2], "to": 0}));
        assert_eq!(names(&p), ["Apple", "Zebra", "Moon"]);
        call(&p, json!({"do": "playlist_drop", "id": id, "places": [0, 2]}));
        assert_eq!(names(&p), ["Zebra"]);
        for wanted in [vec!["Apple", "Zebra", "Moon"], vec!["Zebra", "Moon", "Apple"], vec!["Apple", "Moon", "Zebra"], vec!["Zebra", "Apple", "Moon"]] {
            call(&p, json!({"do": "playlist_undo", "id": id}));
            assert_eq!(names(&p), wanted);
        }
        assert!(call(&p, json!({"do": "playlist_undo", "id": id}))["error"].is_string());
        call(&p, json!({"do": "playlist_rename", "id": id, "name": "Other"}));
        assert_eq!(call(&p, json!({"do": "playlist_page", "id": id}))["name"], "Other");
        assert_eq!(call(&p, json!({"do": "playlist_add_all", "id": id, "tracks": [song("d", "Dew", "Cy", 90.), song("a", "Zebra", "Ada", 100.)]})), 1);
        assert!(call(&p, json!({"do": "playlist_text", "id": id})).as_str().unwrap().contains("Dew"));
        call(&p, json!({"do": "playlist_delete", "id": id}));
        assert!(call(&p, json!({"do": "playlist_page", "id": id}))["error"].is_string());
        call(&p, json!({"do": "playlist_undo", "id": id}));
        assert_eq!(names(&p).len(), 4, "a deleted playlist comes back whole");

        // where the listener stopped
        let list = tracks(&all).unwrap();
        p.0.played_from(&json!({"from": {"kind": "playlist", "key": id.to_string(), "title": "Other"}}), &list);
        p.0.came(&list[1]);
        let front = call(&p, json!({"do": "front"}));
        assert_eq!((front["jump"][0]["title"].as_str(), front["jump"][0]["at"].as_u64(), front["jump"][0]["song_title"].as_str()), (Some("Other"), Some(1), Some("Apple")), "{front}");
        assert!(front["jump"][0]["share"].as_f64().unwrap() > 0.3);
        assert_eq!(front["artists"][0]["name"], "Ada");
        p.0.came(&tracks(&json!([song("d", "Dew", "Cy", 90.)])).unwrap()[0]);
        assert_eq!(call(&p, json!({"do": "front"}))["jump"][0]["kind"], "song", "a song that is not of the list stands alone");

        // offline the search finds what is here, and says nothing went wrong
        let found = call(&p, json!({"do": "find", "query": "apple", "filter": "All"}));
        assert_eq!(found["tracks"][0]["title"], "Apple", "{found}");
        assert!(call(&p, json!({"do": "find", "query": "oth"}))["lists"][0]["name"] == "Other");

        // downloads wait for Wi-Fi, and are told what may be saved
        assert_eq!(call(&p, json!({"do": "network", "wifi": false, "folder": dir.join("music").to_string_lossy()})), json!(true));
        let asked = call(&p, json!({"do": "download", "tracks": [song("a", "Zebra", "Ada", 100.), {"id": "s", "title": "S", "source": "Spotify"}]}));
        assert!(asked["added"] == 1 && asked["why"].as_str().unwrap().contains("Spotify"), "{asked}");
        let list = call(&p, json!({"do": "downloads"}));
        assert!(list["items"][0]["stage"] == "waiting" && list["held"] == true, "{list}");
        call(&p, json!({"do": "download_turn", "to": "pause"}));
        assert_eq!(call(&p, json!({"do": "downloads"}))["items"][0]["stage"], "paused");
        let about = call(&p, json!({"do": "download_about", "track": song("a", "Zebra", "Ada", 100.)}));
        assert!(about["may"].is_null() && about["formats"].as_array().unwrap().len() == if p.0.tools().ffmpeg.is_file() { 6 } else { 3 }, "{about}");
        call(&p, json!({"do": "download_turn", "to": "remove", "id": list["items"][0]["id"]}));
        assert_eq!(call(&p, json!({"do": "downloads"}))["items"], json!([]));

        // a song that is here has an outline, one that is not has none yet
        let wav = dir.join("own.wav");
        tone(&wav, 4);
        let own = json!({"id": "w", "title": "W", "source": "Local", "location": wav.to_string_lossy()});
        let outline = call(&p, json!({"do": "outline", "track": own}));
        assert_eq!(outline.as_array().map(Vec::len), Some(OUTLINE), "{outline}");
        assert_eq!(call(&p, json!({"do": "outline", "track": own})), outline, "kept for the next time");
        assert!(call(&p, json!({"do": "outline", "track": song("a", "Zebra", "Ada", 1.)})).is_null());

        // Coming back to something plays that, whatever is on.
        assert_eq!(call(&p, json!({"do": "come_back", "kind": "playlist", "key": "nothing"}))["error"], "There is nothing to play.");
        assert!(p.call(&json!({"do": "resume"})).is_ok());

        let stats = call(&p, json!({"do": "stats", "range": "4 weeks", "offset": 3600}));
        assert_eq!((stats["hours"].as_array().unwrap().len(), stats["streak"].as_u64()), (24, Some(0)));
        assert_eq!(call(&p, json!({"do": "bars"})).as_array().unwrap().len(), BARS);
        assert!(call(&p, json!({"do": "play_on", "id": "nobody"}))["error"].is_string());
        assert_eq!(call(&p, json!({"do": "taste_set", "names": ["Ada"]})), json!(true));
        assert!(call(&p, json!({"do": "a dance"}))["error"].as_str().unwrap().contains("a dance"));
    }
}
