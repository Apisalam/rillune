#!/usr/bin/env bash
# Long lists have to be reachable to the end, and each one has to say what it is a page
# of. Three shapes are seeded into stores the way the importer leaves them — a catalogue,
# a catalogue of one song per artist, and a long playlist — and the state probe reports
# the page, the offset, the songs read, the groups read and the total behind them.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
export WINIT_UNIX_BACKEND=wayland
build=${BUILD:-debug}
binary="$CARGO_TARGET_DIR/$build/rillune"
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
tracks=${TRACKS:-1200}
liked=${LIKED:-700}
mkdir -p evidence
catalogue=$(mktemp -d)
crowd=$(mktemp -d)

seed() {
  # seed <dir> <spread>: "few" spreads the songs over forty artists and twelve records,
  # "each" gives every song its own artist.
  local dir=$1 spread=$2
  python3 - "$dir" "$tracks" "$liked" "$spread" <<'PY'
import json, os, sqlite3, sys
data, tracks, liked, spread = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
os.makedirs(data, exist_ok=True)
connection = sqlite3.connect(os.path.join(data, "library.sqlite"))
connection.executescript(
    """
    CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);
    CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);
    CREATE TABLE playlists(id INTEGER PRIMARY KEY,name TEXT UNIQUE,tracks TEXT);
    CREATE TABLE history(id TEXT PRIMARY KEY,played INTEGER,count INTEGER DEFAULT 0,skips INTEGER DEFAULT 0);
    """
)
ids = []
for index in range(tracks):
    artist = f"Artist {index}" if spread == "each" else f"Artist {index % 40}"
    # In the crowd every song has its own artist but the records are shared, so a
    # record holds more than one page of songs.
    album = f"Record {index % 2}" if spread == "each" else f"Record {index % 12}"
    track = {
        "id": f"seed-{index}",
        "title": f"Song {index:04d}",
        "artist": artist,
        "album": album,
        "source": "Local",
        "location": f"/music/Song {index:04d}.flac",
        "duration": 200.0,
        "codec": "FLAC",
        "liked": index < liked,
        "blocked": False,
        "modified": 1_700_000_000 + index,
    }
    ids.append(track["id"])
    connection.execute(
        "INSERT INTO tracks VALUES(?,?,?,?,?,?,?)",
        (track["id"], track["title"], track["artist"], track["album"], 1, track["modified"], json.dumps(track)),
    )
# A playlist holding the whole catalogue, so its own pages can be counted.
connection.execute("INSERT INTO playlists VALUES(?,?,?)", (1, "Everything", json.dumps(ids)))
connection.commit()
connection.close()
PY
}
seed "$catalogue" few
seed "$crowd" each

probe() {
  local label=$1 data=$2
  shift 2
  env RILLUNE_OFFLINE=1 RILLUNE_DATA_DIR="$data" RILLUNE_STATE="$data/$label.json" RILLUNE_WINDOW=1000x700 "$@" \
    timeout 25 "$binary" >"$data/$label.log" 2>&1
  printf '%-22s exit=%s log=%s\n' "$label" "$?" "$(wc -c <"$data/$label.log")"
}
probe first-page "$catalogue" RILLUNE_PAGE=library
probe second-page "$catalogue" RILLUNE_PAGE=library RILLUNE_OFFSET=500
probe last-page "$catalogue" RILLUNE_PAGE=library RILLUNE_OFFSET=1000
probe liked-first "$catalogue" RILLUNE_PAGE=liked
probe liked-last "$catalogue" RILLUNE_PAGE=liked RILLUNE_OFFSET=500
probe past-the-end "$catalogue" RILLUNE_PAGE=liked RILLUNE_OFFSET=5000
probe playlist-first "$catalogue" RILLUNE_PAGE=playlist=1
probe playlist-last "$catalogue" RILLUNE_PAGE=playlist=1 RILLUNE_OFFSET=1000
probe artists "$catalogue" RILLUNE_PAGE=artists
probe albums "$catalogue" RILLUNE_PAGE=albums
probe many-artists "$crowd" RILLUNE_PAGE=artists
probe many-artists-tail "$crowd" RILLUNE_PAGE=artists RILLUNE_OFFSET=1160
probe artist-open "$catalogue" "RILLUNE_PAGE=artist:Artist 0"
probe album-open "$catalogue" "RILLUNE_PAGE=album:Record 3"
probe record-open "$crowd" "RILLUNE_PAGE=album:Record 0"
probe record-open-tail "$crowd" "RILLUNE_PAGE=album:Record 0" RILLUNE_OFFSET=500

python3 - "$build" "$tracks" "$liked" "$catalogue" "$crowd" <<'PY' > evidence/paging.json
import json, os, sys
build, tracks, liked, catalogue, crowd = (
    sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5])
cases = {
    "first-page": catalogue, "second-page": catalogue, "last-page": catalogue,
    "liked-first": catalogue, "liked-last": catalogue, "past-the-end": catalogue,
    "playlist-first": catalogue, "playlist-last": catalogue,
    "artists": catalogue, "albums": catalogue,
    "many-artists": crowd, "many-artists-tail": crowd,
    "artist-open": catalogue, "album-open": catalogue,
    "record-open": crowd, "record-open-tail": crowd,
}
read, logs = {}, {}
for case, data in cases.items():
    path = os.path.join(data, f"{case}.json")
    read[case] = json.load(open(path)) if os.path.exists(path) else None
    logs[case] = open(os.path.join(data, f"{case}.log")).read().strip()
def at(case):
    state = read[case] or {}
    return (state.get("page"), state.get("offset"), state.get("rows"),
            state.get("groups"), state.get("total"))
def group(case):
    state = read[case] or {}
    return (state.get("page"), state.get("groupKind"), state.get("groupName"),
            state.get("rows"), state.get("total"))
checks = {
    "libraryOpensOnTheFirstPage": at("first-page") == ("library", 0, 500, 0, tracks),
    "secondPageIsTheNextFiveHundred": at("second-page") == ("library", 500, 500, 0, tracks),
    "lastPageIsPartial": at("last-page") == ("library", 1000, tracks - 1000, 0, tracks),
    "favouritesAreCountedAsFavourites": at("liked-first") == ("liked", 0, 500, 0, liked),
    "favouritesHaveAPartialLastPage": at("liked-last") == ("liked", 500, liked - 500, 0, liked),
    "pastTheEndIsAnEmptyPageNotACrash": at("past-the-end") == ("liked", 5000, 0, 0, liked),
    "playlistOpensOnTheFirstPage": at("playlist-first") == ("playlist", 0, 500, 0, tracks),
    "playlistHasAPartialLastPage": at("playlist-last") == ("playlist", 1000, tracks - 1000, 0, tracks),
    "artistsAreCountedOverTheCatalogue": at("artists") == ("artists", 0, 0, 40, 40),
    "recordsAreCountedOverTheCatalogue": at("albums") == ("albums", 0, 0, 12, 12),
    "aPageOfNamesIsFiftyNotFiveHundred": at("many-artists") == ("artists", 0, 0, 50, tracks),
    "theLastPageOfArtistsIsPartial": at("many-artists-tail") == ("artists", 1160, 0, tracks - 1160, tracks),
    "anArtistOpensOnItsSongs": group("artist-open") == ("group", "Artist", "Artist 0", 30, 30),
    "anAlbumOpensOnItsSongs": group("album-open") == ("group", "Album", "Record 3", 100, 100),
    "aLongRecordPages": group("record-open") == ("group", "Album", "Record 0", 500, 600),
    "theLastPageOfARecordIsPartial": group("record-open-tail") == ("group", "Album", "Record 0", 100, 600),
    "everyRunClean": all(log == "" for log in logs.values()) and all(read[c] for c in cases),
}
print(json.dumps({
    "build": build,
    "seededTracks": tracks,
    "seededLiked": liked,
    "pages": {case: read[case] for case in cases},
    "checks": checks,
    "logs": {case: log[:160] for case, log in logs.items()},
}, indent=1))
PY
status=$?
rm -rf "$catalogue" "$crowd"
echo "exit=$status"
python3 - <<'PY'
import json, sys
report = json.load(open('evidence/paging.json'))
bad = [name for name, held in report['checks'].items() if not held]
if bad:
    sys.exit('paging checks that did not hold: ' + ', '.join(bad))
for case, state in report['pages'].items():
    print(
        "%-20s %-8s offset %5d  rows %4d  groups %4d  of %d"
        % (case, state['page'], state['offset'], state['rows'], state['groups'], state['total'])
    )
PY
[ $? = 0 ] || status=1
exit $status
