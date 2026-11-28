//! The sidebar's "Your Library": playlists, the artists and records a listener
//! keeps, liked songs and the whole collection, each with the covers that stand for
//! it, how many of its songs are on the disk, and when it was last played.
//!
//! It is read in one pass over the catalogue on a worker thread, because covers for
//! hundreds of artists one query at a time would stall a frame, and rebuilt only
//! when the library changes, not when a page is drawn.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// At most this many covers stand for one item: the 2×2 mosaic.
const MOSAIC: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Liked,
    Songs,
    Playlist(i64),
    Artist,
    Album,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub kind: Kind,
    pub name: String,
    /// The artist a record is by; empty for everything else.
    pub artist: String,
    pub count: usize,
    /// Songs whose audio is on this computer.
    pub offline: usize,
    /// Up to four different covers, in list order.
    pub covers: Vec<PathBuf>,
    /// When something in it was last played, as Unix seconds, zero for never.
    pub recent: i64,
    /// When it was made or its newest song arrived, for "Recently added".
    pub added: i64,
}
impl Item {
    pub fn key(&self) -> String {
        match &self.kind {
            Kind::Liked => "liked".into(),
            Kind::Songs => "songs".into(),
            Kind::Playlist(id) => format!("playlist-{id}"),
            Kind::Artist => format!("artist-{}", self.name),
            Kind::Album => format!("album-{}-{}", self.name, self.artist),
        }
    }
    /// The words under the name, the way Spotify's library writes them.
    pub fn subtitle(&self) -> String {
        let songs = if self.count == 1 {
            "1 song".to_string()
        } else {
            format!("{} songs", self.count)
        };
        match &self.kind {
            Kind::Liked => format!("Playlist · {songs}"),
            Kind::Songs => format!("On this computer · {songs}"),
            Kind::Playlist(_) => format!("Playlist · {songs}"),
            Kind::Artist => "Artist".into(),
            Kind::Album if self.artist.is_empty() => "Album".into(),
            Kind::Album => format!("Album · {}", self.artist),
        }
    }
    /// Every song of it can play with no connection.
    pub fn downloaded(&self) -> bool {
        self.count > 0 && self.offline == self.count
    }
    pub fn round(&self) -> bool {
        self.kind == Kind::Artist
    }
}

/// What the build needs to know, handed to the worker.
#[derive(Clone)]
pub(crate) struct Request {
    pub database: PathBuf,
    pub downloads: PathBuf,
}

/// One song as far as the library list cares.
#[derive(Clone, Debug, Default)]
pub(crate) struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<PathBuf>,
    /// The service's picture, for when no cover file is kept.
    pub thumbnail: String,
    pub liked: bool,
    pub local: bool,
    pub modified: i64,
}

/// Read the catalogue and build the list. A database that cannot be read gives an
/// empty list rather than an error, because the sidebar still has to draw.
/// The key a group's cover is kept under.
pub(crate) fn group_key(kind: &str, name: &str) -> String {
    format!("{kind}\u{1}{}", name.trim())
}

/// The picture that stands for an artist or a record: a cover file kept on disk,
/// or else the address of the service's picture, to be fetched when it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GroupArt {
    pub cover: Option<PathBuf>,
    pub thumbnail: String,
}

/// Every artist and record in the library with the first picture that stands for
/// it, for the Artists and Albums pages, which list all of them.
pub(crate) fn group_covers(songs: &[Song]) -> HashMap<String, GroupArt> {
    let mut art: HashMap<String, GroupArt> = HashMap::new();
    let mut checked: HashMap<PathBuf, bool> = HashMap::new();
    for song in songs {
        for key in [group_key("Artist", &song.artist), group_key("Album", &song.album)] {
            let entry = art.entry(key).or_default();
            if entry.cover.is_none()
                && let Some(cover) = &song.cover
                && *checked.entry(cover.clone()).or_insert_with(|| cover.is_file())
            {
                entry.cover = Some(cover.clone());
            }
            if entry.thumbnail.is_empty() && song.thumbnail.starts_with("http") {
                entry.thumbnail = song.thumbnail.clone();
            }
        }
    }
    art
}

/// What the worker hands back: the library list and the group pictures.
pub(crate) type Built = (Vec<Item>, HashMap<String, GroupArt>);

pub(crate) fn build(request: &Request) -> Result<Built, String> {
    let connection = rusqlite::Connection::open_with_flags(
        &request.database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    let _ = connection.busy_timeout(std::time::Duration::from_secs(2));
    let songs = read_songs(&connection).map_err(|e| e.to_string())?;
    let played: HashMap<String, i64> = connection
        .prepare("SELECT id, played FROM history")
        .and_then(|mut st| {
            st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
                .collect()
        })
        .unwrap_or_default();
    let playlists: Vec<(i64, String, Vec<String>)> = connection
        .prepare("SELECT id, name, tracks FROM playlists ORDER BY id")
        .and_then(|mut st| {
            st.query_map([], |r| {
                let ids: String = r.get(2)?;
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    serde_json::from_str(&ids).unwrap_or_default(),
                ))
            })?
            .collect()
        })
        .unwrap_or_default();
    let downloaded = rillune_core::download::index(&request.downloads);
    let covers = group_covers(&songs);
    let items = assemble(&songs, &played, &playlists, &|song: &Song| {
        song.local
            || downloaded.contains_key(
                &format!(
                    "{} - {}",
                    rillune_core::download::sanitize(&song.artist, "unknown artist"),
                    rillune_core::download::sanitize(&song.title, "untitled")
                )
                .to_lowercase(),
            )
    });
    Ok((items, covers))
}

fn read_songs(connection: &rusqlite::Connection) -> rusqlite::Result<Vec<Song>> {
    let mut statement = connection.prepare(
        "SELECT id, title, artist, album, modified,
                json_extract(data,'$.cover'), coalesce(json_extract(data,'$.liked'),0),
                json_extract(data,'$.source'), json_extract(data,'$.location'),
                json_extract(data,'$.thumbnail')
         FROM tracks WHERE coalesce(json_extract(data,'$.blocked'),0)=0",
    )?;
    let rows = statement.query_map([], |r| {
        let source: Option<String> = r.get(7)?;
        let location: Option<String> = r.get(8)?;
        let cover: Option<String> = r.get(5)?;
        Ok(Song {
            id: r.get(0)?,
            title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            artist: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            album: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            modified: r.get::<_, Option<i64>>(4)?.unwrap_or_default(),
            cover: cover.filter(|c| !c.is_empty()).map(PathBuf::from),
            thumbnail: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            liked: r.get::<_, i64>(6)? != 0,
            local: source.as_deref() == Some("Local")
                && location.as_deref().is_some_and(|l| Path::new(l).is_file()),
        })
    })?;
    rows.collect()
}

/// The list itself, from songs already read. Kept apart from the database so the
/// rules can be tested on their own.
pub(crate) fn assemble(
    songs: &[Song],
    played: &HashMap<String, i64>,
    playlists: &[(i64, String, Vec<String>)],
    offline: &dyn Fn(&Song) -> bool,
) -> Vec<Item> {
    let by_id: HashMap<&str, &Song> = songs.iter().map(|s| (s.id.as_str(), s)).collect();
    // A cover is only worth naming if the file is still there.
    let mut cover_ok: HashMap<PathBuf, bool> = HashMap::new();
    let mut usable = |path: &PathBuf| -> bool {
        *cover_ok.entry(path.clone()).or_insert_with(|| path.is_file())
    };
    let mut gather = |members: &mut dyn Iterator<Item = &Song>| -> Item {
        let mut item = Item {
            kind: Kind::Songs,
            name: String::new(),
            artist: String::new(),
            count: 0,
            offline: 0,
            covers: Vec::new(),
            recent: 0,
            added: 0,
        };
        for song in members {
            item.count += 1;
            if offline(song) {
                item.offline += 1;
            }
            item.recent = item.recent.max(played.get(&song.id).copied().unwrap_or(0));
            item.added = item.added.max(song.modified);
            if item.covers.len() < MOSAIC
                && let Some(cover) = &song.cover
                && !item.covers.contains(cover)
                && usable(cover)
            {
                item.covers.push(cover.clone());
            }
        }
        item
    };
    let mut items = Vec::new();

    let mut liked = gather(&mut songs.iter().filter(|s| s.liked));
    liked.kind = Kind::Liked;
    liked.name = "Liked songs".into();
    items.push(liked);
    // The files on this computer, which is what the Library page lists. Like
    // Spotify's Local Files, it is only shown once there are some.
    let mut local = gather(&mut songs.iter().filter(|s| s.local));
    local.kind = Kind::Songs;
    local.name = "Local files".into();
    if local.count > 0 {
        items.push(local);
    }

    for (id, name, ids) in playlists {
        let mut item = gather(&mut ids.iter().filter_map(|i| by_id.get(i.as_str()).copied()));
        // A playlist counts what it lists, even a song since removed from the library.
        item.count = ids.len();
        item.kind = Kind::Playlist(*id);
        item.name = name.clone();
        // Playlists are numbered as they are made, so a newer one sorts as newer.
        item.added = item.added.max(*id);
        items.push(item);
    }

    let mut artists: HashMap<String, Vec<&Song>> = HashMap::new();
    let mut albums: HashMap<(String, String), Vec<&Song>> = HashMap::new();
    // An artist or a record is the listener's through a song they kept: liked, filed
    // in a playlist, or on this computer. Everything autoplay ever played is in the
    // catalogue too, and none of that was saved by anyone.
    let filed: std::collections::HashSet<&str> =
        playlists.iter().flat_map(|(_, _, ids)| ids.iter().map(String::as_str)).collect();
    for song in songs.iter().filter(|s| s.liked || s.local || filed.contains(s.id.as_str())) {
        let artist = song.artist.trim();
        if !artist.is_empty() {
            artists.entry(artist.to_string()).or_default().push(song);
        }
        let album = song.album.trim();
        if !album.is_empty() {
            albums
                .entry((album.to_string(), artist.to_string()))
                .or_default()
                .push(song);
        }
    }
    let mut groups: Vec<Item> = Vec::new();
    for (name, members) in artists {
        let mut item = gather(&mut members.into_iter());
        item.kind = Kind::Artist;
        item.name = name;
        item.covers.truncate(1);
        groups.push(item);
    }
    for ((name, artist), members) in albums {
        let mut item = gather(&mut members.into_iter());
        item.kind = Kind::Album;
        item.name = name;
        item.artist = artist;
        item.covers.truncate(1);
        groups.push(item);
    }
    // A stable order to start from; the sidebar sorts it the way the listener asked.
    groups.sort_by(|a, b| a.key().cmp(&b.key()));
    items.extend(groups);
    items
}

/// What the sidebar shows: the items the pill and the search let through, pinned
/// playlists first, then in the order asked for. Liked songs stays on top the way
/// Spotify keeps it, unless a filter leaves it out.
pub(crate) fn visible<'a>(
    items: &'a [Item],
    filter: &str,
    query: &str,
    sort: &str,
    pinned: &[i64],
) -> Vec<&'a Item> {
    let query = query.trim().to_lowercase();
    let mut shown: Vec<&Item> = items
        .iter()
        .filter(|item| match filter {
            "Artists" => item.kind == Kind::Artist,
            "Albums" => item.kind == Kind::Album,
            "Local files" => item.kind == Kind::Songs,
            _ => matches!(item.kind, Kind::Playlist(_) | Kind::Liked),
        })
        .filter(|item| {
            query.is_empty()
                || item.name.to_lowercase().contains(&query)
                || item.artist.to_lowercase().contains(&query)
        })
        .collect();
    let pin_rank = |item: &Item| -> (u8, usize) {
        match item.kind {
            Kind::Liked => (0, 0),
            Kind::Playlist(id) => match pinned.iter().position(|p| *p == id) {
                Some(at) => (1, at),
                None => (3, 0),
            },
            Kind::Songs => (2, 0),
            _ => (3, 0),
        }
    };
    shown.sort_by(|a, b| {
        pin_rank(a).cmp(&pin_rank(b)).then_with(|| match sort {
            "Alphabetical" => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            "Recently added" => b.added.cmp(&a.added).then_with(|| a.name.cmp(&b.name)),
            // Recents: what was played last comes first, and anything never played
            // keeps to the order it was made in, newest first.
            _ => b
                .recent
                .cmp(&a.recent)
                .then_with(|| b.added.cmp(&a.added))
                .then_with(|| a.name.cmp(&b.name)),
        })
    });
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, artist: &str, album: &str, liked: bool, local: bool) -> Song {
        Song {
            id: id.into(),
            title: format!("Song {id}"),
            artist: artist.into(),
            album: album.into(),
            cover: None,
            thumbnail: String::new(),
            liked,
            local,
            modified: id.parse().unwrap_or(0),
        }
    }

    fn library() -> Vec<Item> {
        let songs = vec![
            song("1", "Kai", "First", true, true),
            song("2", "Kai", "First", false, true),
            song("3", "Kai", "First", false, true),
            song("4", "Zara", "Second", true, false),
            song("5", "Zara", "Second", false, false),
            song("6", "Lone", "Single", false, false),
        ];
        let mut played = HashMap::new();
        played.insert("5".to_string(), 500);
        played.insert("1".to_string(), 100);
        let playlists = vec![
            (1, "Morning".to_string(), vec!["1".into(), "2".into()]),
            (2, "Zed mix".to_string(), vec!["5".into(), "4".into(), "gone".into()]),
        ];
        assemble(&songs, &played, &playlists, &|s: &Song| s.local)
    }

    #[test]
    fn only_artists_and_records_a_listener_keeps_are_listed() {
        let items = library();
        let artists: Vec<&str> = items
            .iter()
            .filter(|i| i.kind == Kind::Artist)
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(artists, vec!["Kai", "Zara"], "Lone was played and never kept");
        assert!(items.iter().any(|i| i.kind == Kind::Album && i.name == "First" && i.artist == "Kai"));
    }

    #[test]
    fn a_playlist_counts_what_it_lists_and_knows_when_it_was_played() {
        let items = library();
        let zed = items.iter().find(|i| i.kind == Kind::Playlist(2)).unwrap();
        assert_eq!(zed.count, 3);
        assert_eq!(zed.recent, 500);
        assert_eq!(zed.offline, 0);
        let morning = items.iter().find(|i| i.kind == Kind::Playlist(1)).unwrap();
        assert!(morning.downloaded());
        let liked = items.iter().find(|i| i.kind == Kind::Liked).unwrap();
        assert_eq!(liked.count, 2);
    }

    #[test]
    fn pills_filter_and_pins_lead() {
        let items = library();
        let playlists = visible(&items, "Playlists", "", "Recents", &[]);
        assert!(playlists.iter().all(|i| matches!(i.kind, Kind::Playlist(_) | Kind::Liked)));
        assert_eq!(playlists[0].kind, Kind::Liked, "Liked songs stays on top");
        assert_eq!(playlists[1].kind, Kind::Playlist(2), "played last comes first");
        let pinned = visible(&items, "Playlists", "", "Recents", &[1]);
        assert_eq!(pinned[1].kind, Kind::Playlist(1), "a pin outranks recency");
        assert_eq!(visible(&items, "", "", "Recents", &[]), playlists, "playlists are where it opens");
        let local = visible(&items, "Local files", "", "Alphabetical", &[]);
        assert!(!local.is_empty() && local.iter().all(|i| i.kind == Kind::Songs));
    }

    #[test]
    fn search_matches_name_or_artist_and_sorts_alphabetically() {
        let items = library();
        let named = |filter: &str| -> Vec<String> {
            visible(&items, filter, "kai", "Alphabetical", &[]).iter().map(|i| i.name.clone()).collect()
        };
        assert_eq!(named("Albums"), ["First"], "a record is found by its artist");
        assert_eq!(named("Artists"), ["Kai"]);
        assert!(visible(&items, "", "nothing like this", "Recents", &[]).is_empty());
    }

    #[test]
    fn subtitles_read_like_a_library() {
        let items = library();
        let album = items.iter().find(|i| i.kind == Kind::Album).unwrap();
        assert_eq!(album.subtitle(), "Album · Kai");
        let one = Item { count: 1, ..items[0].clone() };
        assert_eq!(one.subtitle(), "Playlist · 1 song");
    }
}
