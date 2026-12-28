//! One search over everything the phone can play. Each service is asked on a thread of its own,
//! and nobody waits for the slowest of them: `find` answers after a moment with what is here
//! and what has come, and says what is still on its way; `find_more` waits for the next of it.
//!
//! Every search has a turn. A newer turn ends the older ones at once: whoever waits for one is
//! answered, and its threads, which cannot be stopped in the middle of a request, find nobody
//! to tell. Their waiting is done here and nowhere else, never by joining a thread.

use crate::player::{Inner, hold, text};
use anyhow::{Context, Result, bail};
use rillune_core::{
    model::Track,
    source::{Card, Filter, Kind, archive, soundcloud, subsonic, tidal, ytm},
    work::Ticket,
};
use serde_json::{Value, json};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// The first answer of a search comes after this at the latest, with whatever is there.
const FIRST: Duration = Duration::from_millis(300);
/// What comes this soon after something else is told together with it, so the page moves once.
const TOGETHER: Duration = Duration::from_millis(80);
/// A service that has not answered by then is not waited for any longer.
const DEADLINE: Duration = Duration::from_secs(12);
/// What an older search is answered with; nobody is there to read it.
const OLD: &str = "Canceled";

/// Who is asked for a part of the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// YouTube Music's songs, and what else it has: artists, records and playlists.
    Songs,
    Cards,
    Server,
    SoundCloud,
    Archive,
    Tidal,
}
impl Part {
    /// The name the app knows it by.
    fn key(self) -> &'static str {
        match self {
            Self::Songs => "songs",
            Self::Cards => "cards",
            Self::Server => "server",
            Self::SoundCloud => "cloud",
            Self::Archive => "archive",
            Self::Tidal => "tidal",
        }
    }
    fn service(self) -> &'static str {
        match self {
            Self::Songs | Self::Cards => "YouTube Music",
            Self::Server => "Your music server",
            Self::SoundCloud => soundcloud::SOURCE,
            Self::Archive => "The Internet Archive",
            Self::Tidal => tidal::SOURCE,
        }
    }
}

/// What one of them answered with.
#[derive(Clone, Debug, Default)]
pub(crate) struct Got {
    pub tracks: Vec<Track>,
    pub cards: Vec<Card>,
    /// Where YouTube Music's songs go on.
    pub next: String,
}
type Answer = Result<Got, String>;

#[derive(Clone)]
struct Asked {
    part: Part,
    answer: Option<Answer>,
    /// The app has it.
    told: bool,
}

/// A search that goes on: its words, what is here for them, and who was asked.
#[derive(Clone)]
struct Search {
    turn: u64,
    query: String,
    filter: String,
    mine: Vec<Track>,
    lists: Vec<Value>,
    asked: Vec<Asked>,
    /// When it is given up, and when something came that the app was not told yet.
    ends: Instant,
    news: Option<Instant>,
}
impl Search {
    fn waits(&self) -> bool {
        self.asked.iter().any(|a| a.answer.is_none())
    }
    fn got(&self, part: Part) -> Option<&Got> {
        self.asked.iter().find(|a| a.part == part).and_then(|a| a.answer.as_ref()?.as_ref().ok())
    }
}

/// How long a call stays for a search.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stay {
    /// A moment, whatever has come by then.
    First,
    /// Until there is something the app was not told yet.
    News,
    /// Until all of it is there.
    Whole,
}

/// The searches of one kind of asker: the one that is wanted, and who waits for it.
#[derive(Default)]
pub(crate) struct Finding {
    latest: Arc<AtomicU64>,
    now: Mutex<Option<Search>>,
    came: Condvar,
}
impl Finding {
    /// A new turn: everything older is over, and whoever waits for it hears so at once.
    pub(crate) fn turn(&self) -> u64 {
        let mut now = hold(&self.now);
        *now = None;
        let turn = self.latest.fetch_add(1, Ordering::AcqRel) + 1;
        self.came.notify_all();
        turn
    }
    fn is_over(&self, turn: u64) -> bool {
        self.latest.load(Ordering::Acquire) != turn
    }
    fn ticket(&self, turn: u64) -> Ticket {
        Ticket::from_flag(self.latest.clone(), turn)
    }
    /// Asks everybody, each on a thread of its own.
    fn begin(self: &Arc<Self>, search: Search, ask: impl Fn(Part, &Ticket) -> Result<Got> + Send + Sync + 'static) -> Result<()> {
        let (turn, parts) = (search.turn, search.asked.iter().map(|a| a.part).collect::<Vec<_>>());
        {
            let mut now = hold(&self.now);
            if self.is_over(turn) {
                bail!(OLD);
            }
            *now = Some(search);
        }
        let ask = Arc::new(ask);
        for part in parts {
            let (me, ask) = (self.clone(), ask.clone());
            let begun = std::thread::Builder::new().name("rillune-find".into()).spawn(move || {
                let ticket = me.ticket(turn);
                if ticket.canceled() {
                    return;
                }
                let answer = catch_unwind(AssertUnwindSafe(|| ask(part, &ticket))).unwrap_or_else(|_| Err(anyhow::anyhow!("The search broke off.")));
                me.put(turn, part, answer.map_err(|e| format!("{e:#}")));
            });
            if begun.is_err() {
                self.put(turn, part, Err("The search could not begin. Try again.".into()));
            }
        }
        Ok(())
    }
    fn put(&self, turn: u64, part: Part, answer: Answer) {
        let mut now = hold(&self.now);
        if let Some(s) = now.as_mut().filter(|s| s.turn == turn)
            && let Some(a) = s.asked.iter_mut().find(|a| a.part == part && a.answer.is_none())
        {
            a.answer = Some(answer);
            s.news.get_or_insert_with(Instant::now);
            self.came.notify_all();
        }
    }
    /// What a search has by now, and which of it is new to the app.
    fn wait(&self, turn: u64, stay: Stay) -> Result<(Search, Vec<Part>)> {
        let came = Instant::now();
        let mut now = hold(&self.now);
        loop {
            let s = now.as_mut().filter(|s| s.turn == turn).context(OLD)?;
            let at = Instant::now();
            if at >= s.ends {
                for a in s.asked.iter_mut().filter(|a| a.answer.is_none()) {
                    a.answer = Some(Err(format!("{} took too long to answer. Check the connection and try again.", a.part.service())));
                }
            }
            let until = match (stay, s.news) {
                (Stay::First, _) => came + FIRST,
                (Stay::News, Some(news)) => news + TOGETHER,
                (Stay::News, None) | (Stay::Whole, _) => s.ends,
            }
            .min(s.ends);
            if !s.waits() || at >= until {
                s.news = None;
                let new = s.asked.iter_mut().filter(|a| a.answer.is_some() && !a.told).map(|a| { a.told = true; a.part }).collect();
                return Ok((s.clone(), new));
            }
            now = self.came.wait_timeout(now, until - at).unwrap_or_else(|p| p.into_inner()).0;
        }
    }
    /// Something else that belongs to a turn, such as its next page: waited for in the same way.
    fn apart<T: Send + 'static>(self: &Arc<Self>, turn: u64, work: impl FnOnce(&Ticket) -> Result<T> + Send + 'static) -> Result<T> {
        let (me, slot, ends) = (self.clone(), Arc::new(Mutex::new(None)), Instant::now() + DEADLINE);
        let into = slot.clone();
        std::thread::Builder::new().name("rillune-find".into()).spawn(move || {
            let done = catch_unwind(AssertUnwindSafe(|| work(&me.ticket(turn)))).unwrap_or_else(|_| Err(anyhow::anyhow!("The search broke off.")));
            let _now = hold(&me.now);
            *hold(&into) = Some(done);
            me.came.notify_all();
        })?;
        let mut now = hold(&self.now);
        loop {
            if self.is_over(turn) {
                bail!(OLD);
            }
            if let Some(done) = hold(&slot).take() {
                return done;
            }
            let at = Instant::now();
            if at >= ends {
                bail!("The service took too long to answer. Check the connection and try again.");
            }
            now = self.came.wait_timeout(now, ends - at).unwrap_or_else(|p| p.into_inner()).0;
        }
    }
}

/// Who is asked under a filter. All of it takes two requests of YouTube Music.
fn parts(filter: &str) -> Vec<Part> {
    let server = subsonic::signed_in().then_some(Part::Server);
    match filter {
        "" | "All" => [Part::Songs, Part::Cards, Part::SoundCloud].into_iter().chain(server).collect(),
        "Songs" => std::iter::once(Part::Songs).chain(server).collect(),
        "Archive" => vec![Part::Archive],
        f if f == soundcloud::SOURCE => vec![Part::SoundCloud],
        // The listener's own TIDAL, as their subscription has it.
        f if f == tidal::SOURCE => vec![Part::Tidal],
        _ => vec![Part::Cards],
    }
}

/// Asks one of them, and waits for as long as it takes.
fn ask(part: Part, query: &str, filter: &str, data: &Path, ticket: &Ticket) -> Result<Got> {
    let songs = |tracks: Vec<Track>| Got { tracks, ..Got::default() };
    Ok(match part {
        Part::Songs => {
            let (tracks, next) = ytm::search_first(query, Filter::Songs, ticket)?;
            Got { tracks, next: next.unwrap_or_default(), ..Got::default() }
        }
        Part::Cards => {
            let cards = match filter {
                "Albums" => ytm::search(query, Filter::Albums, ticket)?.cards,
                "Artists" => ytm::search(query, Filter::Artists, ticket)?.cards,
                "Playlists" => ytm::search(query, Filter::Playlists, ticket)?.cards,
                _ => ytm::overview(query, ticket)?,
            };
            Got { cards, ..Got::default() }
        }
        Part::Server => songs(subsonic::search(query, ticket)?),
        Part::SoundCloud => songs(soundcloud::search(query, ticket)?),
        Part::Archive => songs(archive::search(query, ticket)?),
        Part::Tidal => {
            let tidal = tidal::catalogue();
            // Songs, and artists, records and playlists, asked at the same time. This is a
            // thread of the search's own: nobody waits for it but the two of them.
            let (tracks, cards) = std::thread::scope(|s| {
                let cards = s.spawn(|| tidal.cards(data, query).unwrap_or_default());
                (tidal.search(data, query), cards.join().unwrap_or_default())
            });
            Got { tracks: tracks?, cards, ..Got::default() }
        }
    })
}

/// Letters and digits alone, so that "AC/DC" is found by "acdc".
fn plain(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

impl Inner {
    /// The searches of the app's own page, and those of a car and a voice, which want one whole
    /// answer and do not end what is written in the app meanwhile.
    pub(crate) fn finds(&self, what: &str, v: &Value) -> Result<Value> {
        let page = &self.more.finding;
        match what {
            "find_turn" => Ok(json!(page.turn())),
            "find" => self.find(page, v, Stay::First),
            "find_whole" => self.find(&self.more.spoken, v, Stay::Whole),
            "find_more" => self.found(page.wait(v["turn"].as_u64().unwrap_or_default(), Stay::News)?),
            _ => {
                let (turn, next) = (v["turn"].as_u64().unwrap_or_default(), text(v, "next").to_owned());
                if next.is_empty() {
                    bail!("That is all of it.");
                }
                let (tracks, next) = page.apart(turn, move |ticket| ytm::search_more(&next, ticket))?;
                let _ = hold(&self.store).ingest_all(&tracks);
                Ok(json!({"tracks": self.known(tracks), "next": next.unwrap_or_default()}))
            }
        }
    }

    /// Everything that answers to some words: the best match, songs, cards and what is here.
    fn find(&self, finding: &Arc<Finding>, v: &Value, stay: Stay) -> Result<Value> {
        let (query, filter) = (text(v, "query").trim().to_owned(), text(v, "filter").to_owned());
        // The app takes its turn before it asks, past the line its searches stand in: one that
        // comes to be asked after a newer turn was taken is over before it begins.
        let turn = match v["turn"].as_u64() {
            Some(turn) if finding.is_over(turn) => bail!(OLD),
            Some(turn) => turn,
            None => finding.turn(),
        };
        if query.is_empty() {
            return Ok(json!({}));
        }
        let offline = hold(&self.settings).offline;
        let (mine, lists) = {
            let store = hold(&self.store);
            let words = query.to_lowercase();
            let lists: Vec<Value> = store.playlist_picks()?.into_iter().filter(|(_, n, _)| n.to_lowercase().contains(&words)).take(6).map(|(id, name, n)| json!({"id": id, "name": name, "count": n})).collect();
            if filter == "Yours" || offline {
                let all = store.page(&query, "", "Title", 0, 60)?;
                return Ok(json!({"turn": turn, "waiting": [], "failed": [], "tracks": all, "mine": [], "lists": lists, "albums": [], "artists": [], "playlists": []}));
            }
            let mine = if matches!(filter.as_str(), "" | "All") { store.page(&query, "Local", "Title", 0, 4)? } else { Vec::new() };
            // One other service alone has nothing to do with what is here.
            (mine, if filter == tidal::SOURCE || filter == soundcloud::SOURCE { Vec::new() } else { lists })
        };
        if v["again"].as_bool() == Some(true) {
            ytm::ask_again();
        }
        let asked = parts(&filter).into_iter().map(|part| Asked { part, answer: None, told: false }).collect();
        let search = Search { turn, query: query.clone(), filter: filter.clone(), mine, lists, asked, ends: Instant::now() + DEADLINE, news: None };
        let data = self.data.clone();
        #[cfg(test)]
        let instead = hold(&self.more.instead).clone();
        finding.begin(search, move |part, ticket| {
            #[cfg(test)]
            if let Some(instead) = &instead {
                return instead(part, &query);
            }
            ask(part, &query, &filter, &data, ticket)
        })?;
        self.found(finding.wait(turn, stay)?)
    }

    /// A search as the app shows it, with what is still on its way and what did not come.
    fn found(&self, (s, new): (Search, Vec<Part>)) -> Result<Value> {
        let everything = matches!(s.filter.as_str(), "" | "All");
        let empty = Got::default();
        let of = |part: Part| s.got(part).unwrap_or(&empty);
        for part in new {
            // What TIDAL has is played, and never kept.
            if part != Part::Tidal {
                let _ = hold(&self.store).ingest_all(&of(part).tracks);
            }
        }
        let mut list: Vec<Track> = of(Part::Server).tracks.iter().take(5).cloned().collect();
        list.extend([Part::Songs, Part::Archive, Part::Tidal].into_iter().flat_map(|p| of(p).tracks.iter().cloned()));
        // Beside everything else SoundCloud is a few songs of its own; asked alone, it is the list.
        let mut cloud = of(Part::SoundCloud).tracks.clone();
        if everything {
            cloud.truncate(6);
        } else {
            list.append(&mut cloud);
        }
        let from = if s.filter == tidal::SOURCE { of(Part::Tidal) } else { of(Part::Cards) };
        let cards = |kinds: &[Kind], few: usize| from.cards.iter().filter(|c| kinds.contains(&c.kind)).take(if everything { few } else { 40 }).cloned().collect::<Vec<Card>>();
        let (albums, artists, playlists) = (cards(&[Kind::Album, Kind::Single], 10), cards(&[Kind::Artist], 8), cards(&[Kind::Playlist], 8));
        let waiting: Vec<&str> = s.asked.iter().filter(|a| a.answer.is_none()).map(|a| a.part.key()).collect();
        let nothing = list.is_empty() && cloud.is_empty() && s.mine.is_empty() && s.lists.is_empty() && albums.is_empty() && artists.is_empty() && playlists.is_empty();
        // A server or SoundCloud that is silent beside everything else is no loss worth a word.
        let extra = |p: Part| p == Part::Server || everything && p == Part::SoundCloud;
        let mut failed: Vec<(Part, &str)> = s.asked.iter().filter_map(|a| Some((a.part, a.answer.as_ref()?.as_ref().err()?.as_str()))).collect();
        failed.sort_by_key(|(p, _)| extra(*p));
        if nothing && waiting.is_empty() && let Some((_, why)) = failed.first() {
            bail!("{why}");
        }
        let mut said: Vec<Value> = Vec::new();
        for (part, why) in failed.into_iter().filter(|(p, _)| !extra(*p)) {
            if !said.iter().any(|f| f["name"] == part.service()) {
                said.push(json!({"name": part.service(), "why": why}));
            }
        }
        // The best of it is chosen when all it is chosen from is there: it does not change
        // under a finger.
        let undecided = s.asked.iter().any(|a| a.answer.is_none() && matches!(a.part, Part::Songs | Part::Cards));
        let words = plain(&s.query);
        let best = if !everything || undecided {
            Value::Null
        } else if let Some(a) = artists.first().filter(|a| plain(&a.title) == words || list.first().is_none_or(|t| plain(&t.title) != words && plain(&a.title).starts_with(&words))) {
            json!({"card": a})
        } else {
            list.first().map_or(Value::Null, |t| json!({"track": t}))
        };
        let mut answer = json!({
            "turn": s.turn, "waiting": waiting, "failed": said, "best": best, "tracks": self.known(list), "next": of(Part::Songs).next, "cloud": self.known(cloud),
            "mine": s.mine, "lists": s.lists, "albums": albums, "artists": artists, "playlists": playlists,
        });
        if s.filter == tidal::SOURCE {
            answer["tidal"] = json!(true);
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;
    use rillune_core::model::Credit;

    fn player(name: &str) -> Player {
        let dir = std::env::temp_dir().join(format!("rillune-find-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Player::bare(dir).unwrap()
    }
    fn song(id: &str, title: &str) -> Track {
        Track { id: id.into(), title: title.into(), artist: "Ada".into(), source: "YouTube Music".into(), duration: 200., ..Track::default() }
    }
    fn card(kind: Kind, title: &str) -> Card {
        Card { kind, id: format!("c {title}"), title: title.into(), ..Card::default() }
    }
    /// The services answer as this does, and nothing is asked of the network.
    fn services(p: &Player, answer: impl Fn(Part, &str) -> Result<Got> + Send + Sync + 'static) {
        *hold(&p.0.more.instead) = Some(Arc::new(answer));
    }
    fn sleep(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    /// Longer than a test may take, and shorter than the deadline.
    const SLOW: u64 = 6000;

    #[test]
    fn a_newer_search_ends_the_older_one_at_once() {
        let p = player("newer");
        services(&p, |part, query| {
            sleep(if query == "old" { SLOW } else { 0 });
            Ok(if part == Part::Songs { Got { tracks: vec![song("n", query)], ..Got::default() } } else { Got::default() })
        });
        // One that waits for its first answer, and one that waits for the rest of it.
        for more in [false, true] {
            let q = Player(p.0.clone());
            let (told, began) = std::sync::mpsc::channel();
            let old = std::thread::spawn(move || {
                let turn = q.call(&json!({"do": "find_turn"})).unwrap();
                told.send(()).unwrap();
                let first = q.call(&json!({"do": "find", "query": "old", "turn": turn}));
                let last = if more { q.call(&json!({"do": "find_more", "turn": turn})) } else { first };
                (Instant::now(), last)
            });
            began.recv().unwrap();
            sleep(if more { 600 } else { 100 });
            let asked = Instant::now();
            let new = p.call(&json!({"do": "find", "query": "new"})).unwrap();
            assert_eq!((new["tracks"][0]["title"].as_str(), new["waiting"].as_array().map(Vec::len)), (Some("new"), Some(0)), "{new}");
            let (over, answer) = old.join().unwrap();
            assert_eq!(answer.unwrap_err().to_string(), OLD);
            assert!(over.duration_since(asked) < Duration::from_millis(200), "it waited {:?} for what nobody wants", over.duration_since(asked));
        }
    }

    #[test]
    fn a_search_that_stood_in_line_is_over_before_it_begins() {
        let p = player("line");
        let asked = Arc::new(AtomicU64::new(0));
        let n = asked.clone();
        services(&p, move |_, _| {
            n.fetch_add(1, Ordering::Relaxed);
            Ok(Got::default())
        });
        let old = p.call(&json!({"do": "find_turn"})).unwrap();
        p.call(&json!({"do": "find_turn"})).unwrap();
        for what in ["find", "find_more", "find_page"] {
            assert_eq!(p.call(&json!({"do": what, "query": "x", "next": "y", "turn": old})).unwrap_err().to_string(), OLD, "{what}");
        }
        assert_eq!(asked.load(Ordering::Relaxed), 0, "nobody was asked for it");
    }

    #[test]
    fn what_is_here_does_not_wait_for_a_slow_service() {
        let p = player("here");
        hold(&p.0.store).ingest_all(&[Track { id: "/m/tide.flac".into(), location: "/m/tide.flac".into(), source: "Local".into(), ..song("", "Low Tide") }]).unwrap();
        p.call(&json!({"do": "playlist_save", "name": "Tides", "tracks": []})).unwrap();
        services(&p, |part, _| match part {
            Part::SoundCloud => Ok(Got { tracks: vec![song("s", "Tide by the sea")], ..Got::default() }),
            Part::Songs => {
                sleep(900);
                Ok(Got { tracks: vec![song("y", "Tide")], next: "further".into(), ..Got::default() })
            }
            _ => {
                sleep(930);
                Ok(Got { cards: vec![card(Kind::Artist, "Somebody"), card(Kind::Single, "Tide"), card(Kind::Song, "Not a record")], ..Got::default() })
            }
        });
        let began = Instant::now();
        let first = p.call(&json!({"do": "find", "query": "tide", "filter": "All"})).unwrap();
        assert!(began.elapsed() < Duration::from_millis(700), "{:?}", began.elapsed());
        assert_eq!((first["mine"][0]["title"].as_str(), first["lists"][0]["name"].as_str(), first["cloud"][0]["id"].as_str()), (Some("Low Tide"), Some("Tides"), Some("s")), "{first}");
        assert_eq!((&first["waiting"], &first["best"]), (&json!(["songs", "cards"]), &Value::Null), "the best is not chosen before it is all there");
        // The two that come together are told together, in one answer more.
        let rest = p.call(&json!({"do": "find_more", "turn": first["turn"]})).unwrap();
        assert_eq!((&rest["waiting"], &rest["failed"]), (&json!([]), &json!([])));
        assert_eq!((rest["tracks"][0]["id"].as_str(), rest["best"]["track"]["id"].as_str(), rest["next"].as_str()), (Some("y"), Some("y"), Some("further")), "{rest}");
        assert_eq!((rest["albums"].as_array().unwrap().len(), rest["artists"][0]["title"].as_str()), (1, Some("Somebody")), "a single is with the albums, and a song's card with none");
        assert_eq!(rest["cloud"], first["cloud"], "what was there stays");
        // Asked again when nothing is on its way, it answers at once.
        let began = Instant::now();
        assert_eq!(p.call(&json!({"do": "find_more", "turn": first["turn"]})).unwrap()["waiting"], json!([]));
        assert!(began.elapsed() < Duration::from_millis(100));
        // A car wants all of it in one answer.
        assert_eq!(p.call(&json!({"do": "find_whole", "query": "tide"})).unwrap()["tracks"][0]["id"], "y");
    }

    #[test]
    fn a_service_that_fails_is_named_beside_what_the_others_found() {
        let p = player("fails");
        services(&p, |part, query| match part {
            Part::SoundCloud if query == "tide" => Ok(Got { tracks: vec![song("s", "Tide")], ..Got::default() }),
            Part::SoundCloud => bail!("SoundCloud is silent."),
            _ => bail!("YouTube Music says no."),
        });
        let some = p.call(&json!({"do": "find", "query": "tide"})).unwrap();
        assert_eq!((some["cloud"][0]["id"].as_str(), &some["failed"]), (Some("s"), &json!([{"name": "YouTube Music", "why": "YouTube Music says no."}])), "said once: {some}");
        assert_eq!(p.call(&json!({"do": "find", "query": "nothing"})).unwrap_err().to_string(), "YouTube Music says no.");
        services(&p, |part, _| if part == Part::SoundCloud { bail!("SoundCloud is silent.") } else { Ok(Got { tracks: vec![song("y", "Tide")], ..Got::default() }) });
        assert_eq!(p.call(&json!({"do": "find", "query": "tide"})).unwrap()["failed"], json!([]), "SoundCloud beside YouTube is no loss worth a word");
        // Nothing found is not a failure.
        services(&p, |_, _| Ok(Got::default()));
        assert_eq!(p.call(&json!({"do": "find", "query": "tide"})).unwrap()["tracks"], json!([]));
        services(&p, |_, _| panic!("a service that cannot be read"));
        assert_eq!(p.call(&json!({"do": "find", "query": "tide", "filter": "Songs"})).unwrap_err().to_string(), "The search broke off.");
    }

    #[test]
    fn a_service_that_never_answers_is_given_up() {
        let finding = Arc::new(Finding::default());
        let turn = finding.turn();
        let asked = [Part::Songs, Part::SoundCloud].map(|part| Asked { part, answer: None, told: false }).to_vec();
        let search = Search { turn, query: "x".into(), filter: String::new(), mine: Vec::new(), lists: Vec::new(), asked, ends: Instant::now() + Duration::from_millis(400), news: None };
        finding.begin(search, |part, _| {
            sleep(if part == Part::Songs { SLOW } else { 0 });
            Ok(Got::default())
        }).unwrap();
        let began = Instant::now();
        let (s, new) = finding.wait(turn, Stay::Whole).unwrap();
        assert!(began.elapsed() < Duration::from_secs(1) && !s.waits());
        assert_eq!(new.len(), 2);
        assert!(s.asked[0].answer.as_ref().unwrap().as_ref().unwrap_err().starts_with("YouTube Music took too long"), "{:?}", s.asked[0].answer);
        // A page that is on its way is over with its search too.
        let me = finding.clone();
        let page = std::thread::spawn(move || (me.apart(turn, |_| { sleep(SLOW); Ok(()) }), Instant::now()));
        sleep(100);
        let asked = Instant::now();
        finding.turn();
        let (answer, over) = page.join().unwrap();
        assert!(answer.unwrap_err().to_string() == OLD && over.duration_since(asked) < Duration::from_millis(200));
    }

    #[test]
    fn a_list_that_goes_on_is_asked_for_by_where_it_goes_on() {
        let p = player("rest");
        assert_eq!(p.call(&json!({"do": "rest", "more": {"id": "", "params": "", "token": ""}})).unwrap_err().to_string(), "That is all of it.");
        assert_eq!(p.call(&json!({"do": "rest", "more": 5})).unwrap_err().to_string(), "That does not lead anywhere.");
        // What it answers is in the words the app reads.
        let liked = song("a", "Zebra");
        p.call(&json!({"do": "like", "track": liked})).unwrap();
        let part = rillune_core::source::Rest { tracks: vec![liked, song("b", "Moon")], cards: vec![card(Kind::Album, "Tide")], more: rillune_core::source::More { token: "on".into(), ..Default::default() } };
        let told = p.0.part(part);
        assert_eq!((&told["tracks"][0]["liked"], &told["tracks"][1]["liked"], &told["cards"][0]["kind"], &told["more"]["token"]), (&json!(true), &json!(false), &json!("Album"), &json!("on")), "{told}");
    }

    #[test]
    fn an_artist_is_not_cut_at_a_comma() {
        let p = player("comma");
        let by = |id: &str, artist: &str, credits: &[&str]| Track { artist: artist.into(), credits: credits.iter().map(|n| Credit { name: (*n).into(), id: String::new() }).collect(), ..song(id, id) };
        let kept = [by("1", "Tyler, The Creator", &[]), by("2", "Ada, Bo", &["Ada", "Bo"]), by("3", "Cy, Di", &[]), by("4", "Cy", &[])];
        p.call(&json!({"do": "playlist_save", "name": "Mine", "tracks": kept})).unwrap();
        let groups = p.call(&json!({"do": "groups", "kind": "Artist"})).unwrap();
        let names: Vec<_> = groups.as_array().unwrap().iter().map(|g| (g["name"].as_str().unwrap(), g["count"].as_u64().unwrap())).collect();
        assert_eq!(names, [("Ada", 1), ("Cy", 2), ("Tyler, The Creator", 1)]);
        // The page of each has the songs it was counted with; a guest finds theirs too.
        for (name, many) in names.into_iter().chain([("Bo", 1)]) {
            assert_eq!(p.call(&json!({"do": "songs_of", "kind": "artist", "key": name})).unwrap().as_array().unwrap().len() as u64, many, "{name}");
        }
    }
}
