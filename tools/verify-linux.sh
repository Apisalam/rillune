#!/usr/bin/env bash
# What a Linux desktop asks of a player, proven by running the window on a screen, a bus and a
# network of its own: nothing of the session at hand is touched, no sound is made, nothing is
# asked of the network, and the library is an invented one.
#
#   BINARY=target/release/rillune tools/verify-linux.sh      needs Xvfb, dbus, python3, x11-utils
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
if [ -z "${RILLUNE_INSIDE:-}" ]; then
  binary=${BINARY:-${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}/release/rillune}
  [ -x "$binary" ] || { echo "missing $binary; build it first, or name it with BINARY"; exit 1; }
  unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS XDG_SESSION_TYPE
  export RILLUNE_INSIDE=1 BINARY=$(readlink -f "$binary")
  # Without rights for a network of its own, the settings alone keep it offline.
  net=(unshare -rn); [ "$(id -u)" = 0 ] && net=(unshare -n); "${net[@]}" true 2>/dev/null || net=()
  exec "${net[@]}" xvfb-run -a -s "-screen 0 1600x1000x24 -nolisten tcp" dbus-run-session -- bash "$0" "$@"
fi
work=$(mktemp -d); pids=(); bad=0
trap 'kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null; rm -rf "$work"' EXIT
say() { if [ "$1" = 0 ]; then echo "ok    $2"; else echo "FAIL  $2${3:+: $3}"; bad=$((bad + 1)); fi; }
is() { [ "$2" = "$3" ]; say $? "$1" "is '$2', should be '$3'"; }
has() { [[ "$2" == *"$3"* ]]; say $? "$1" "'$2' has no '$3'"; }

# The sound of this computer stays reachable: the window plays into it, muted.
mkdir -p "$work/home"; [ -f "$HOME/.asoundrc" ] && cp "$HOME/.asoundrc" "$work/home/"
if [ -S "${XDG_RUNTIME_DIR:-/none}/pulse/native" ]; then export PULSE_SERVER=${PULSE_SERVER:-unix:$XDG_RUNTIME_DIR/pulse/native}; fi
export PIPEWIRE_RUNTIME_DIR=${PIPEWIRE_RUNTIME_DIR:-${XDG_RUNTIME_DIR:-}}
export HOME=$work/home XDG_DATA_HOME=$work/share RILLUNE_MUTE=1
export XDG_RUNTIME_DIR=$work/run
mkdir -p "$XDG_DATA_HOME" "$work/music" && mkdir -m 700 "$XDG_RUNTIME_DIR"
unset RILLUNE_NO_SYSTEM RILLUNE_DATA_DIR
data=$XDG_DATA_HOME/Rillune-GPUI
mkdir -p "$data/covers" && chmod 755 "$data"
python3 - "$data" "$work/music" "$here" <<'PY'
import json, os, shutil, sqlite3, struct, sys, wave
data, music, here = sys.argv[1:]
cover = f'{data}/covers/a.png'; shutil.copy(f'{here}/assets/hicolor/256x256/apps/rillune.png', cover)
tracks = []
for n, name in enumerate(('Lantern Hill', 'Paper Boats', 'Night Ferry', 'Zwölf & Drei')):
    path = f'{music}/{name}.wav'; w = wave.open(path, 'wb'); w.setparams((2, 2, 44100, 0, 'NONE', '')); w.writeframes(bytes(4 * 44100 * 60)); w.close()
    if n < 3: tracks.append(dict(id=f'local:{n}', title=name, artist='Mira Solenne', album='Paper Moons', source='Local', location=path, cover=cover, duration=60., codec='WAV', bitrate=1411200, sample_rate=44100, bit_depth=16, liked=False, modified=1780000000))
db = sqlite3.connect(f'{data}/library.sqlite')
db.executescript('CREATE TABLE tracks(id TEXT PRIMARY KEY,title TEXT,artist TEXT,album TEXT,local INTEGER,modified INTEGER,data TEXT);CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);')
for t in tracks: db.execute('INSERT INTO tracks VALUES(?,?,?,?,1,?,?)', (t['id'], t['title'], t['artist'], t['album'], t['modified'], json.dumps(t)))
state = dict(settings=dict(first_run=False, auto_update=False, offline=True, discord_presence=False, look_up=False, autoplay=False, volume=.4, keep_in_tray=True), slim=dict(seen='99.0.0', update_told='99.0.0'), queue=dict(tracks=tracks, current=0))
for k, v in state.items(): db.execute('INSERT INTO state VALUES(?,?)', (k, json.dumps(v)))
db.commit()
PY

P=org.mpris.MediaPlayer2
get() { busctl --user --json=short get-property $P.rillune /org/mpris/MediaPlayer2 "$1" "$2" 2>/dev/null | python3 -c 'import json,sys; v=json.load(sys.stdin)["data"]; print({k: x["data"] for k,x in v.items()} if isinstance(v,dict) else v)' 2>/dev/null; }
player() { get $P.Player "$1"; }
call() { busctl --user call $P.rillune /org/mpris/MediaPlayer2 "$@" >/dev/null; sleep 0.7; }
put() { busctl --user set-property $P.rillune /org/mpris/MediaPlayer2 $P.Player "$@"; sleep 0.7; }
windows() { xwininfo -root -tree | grep -cE '"Rillune".* [0-9]{3,}x[0-9]{3,}\+'; }
seen() { local w; w=$(xwininfo -root -tree | grep -E '"Rillune".* [0-9]{3,}x[0-9]{3,}\+' | awk '{print $1; exit}'); [ -n "$w" ] && xwininfo -id "$w" | grep -q IsViewable && echo yes || echo no; }
name() { for _ in $(seq 60); do busctl --user list 2>/dev/null | grep -q "$P.rillune" && return; sleep 0.25; done; }

# A panel that shows icons, as KDE's is: it only has to be there and write down who comes.
python3 - "$work/tray" <<'PY' & pids+=($!)
import sys
from gi.repository import Gio, GLib
xml = '<node><interface name="org.kde.StatusNotifierWatcher"><method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method><method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method><property name="IsStatusNotifierHostRegistered" type="b" access="read"/><property name="ProtocolVersion" type="i" access="read"/><property name="RegisteredStatusNotifierItems" type="as" access="read"/><signal name="StatusNotifierHostRegistered"/></interface></node>'
def call(c, sender, path, i, method, args, inv):
    if method.endswith('Item'): open(sys.argv[1], 'w').write(sender + ' ' + args.unpack()[0])
    inv.return_value(None)
prop = lambda c, s, p, i, n: GLib.Variant('b', True) if n.startswith('Is') else GLib.Variant('i', 0) if n.startswith('P') else GLib.Variant('as', [])
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.register_object('/StatusNotifierWatcher', Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0], call, prop, None)
Gio.bus_own_name_on_connection(bus, 'org.kde.StatusNotifierWatcher', 0, None, None); GLib.MainLoop().run()
PY
sleep 1

"$BINARY" > "$work/log" 2>&1 & app=$!; pids+=($app)
name; sleep 2
echo "-- the window and its folder"
is "one window" "$(windows)" 1
is "the data folder is its owner's alone" "$(stat -c %a "$data")" 700
props=$(xprop -id "$(xwininfo -root -tree | grep -E '"Rillune".* [0-9]{3,}x[0-9]{3,}\+' | awk '{print $1; exit}')" WM_CLASS)
has "the desktop knows whose window it is" "$props" ', "rillune"'

echo "-- media keys and the media card"
is "Identity" "$(get $P Identity)" Rillune
is "DesktopEntry" "$(get $P DesktopEntry)" rillune
is "CanQuit, CanRaise" "$(get $P CanQuit) $(get $P CanRaise)" "True True"
call $P.Player Play
is "Play plays" "$(player PlaybackStatus)" Playing
meta=$(player Metadata)
has "title" "$meta" "Lantern Hill"; has "artist" "$meta" "Mira Solenne"; has "album" "$meta" "Paper Moons"
has "length" "$meta" "'mpris:length': 60000000"; has "picture" "$meta" "file://$data/covers/a.png"
a=$(player Position); sleep 1; b=$(player Position); [ $((b - a)) -gt 700000 ] && [ $((b - a)) -lt 1500000 ]; say $? "the position moves on" "$a, a second later $b"
dbus-monitor --session "type='signal',interface='$P.Player',member='Seeked'" > "$work/seeked" 2>/dev/null & watch=$!; pids+=($watch); sleep 0.5
call $P.Player Seek x 20000000; c=$(player Position); [ "$c" -gt $((b + 19000000)) ]; say $? "Seek jumps ahead" "from $b to $c"
id=$(python3 -c "import sys,ast; print(ast.literal_eval(sys.argv[1])['mpris:trackid'])" "$meta")
call $P.Player SetPosition ox "$id" 5000000; c=$(player Position); [ "$c" -ge 5000000 ] && [ "$c" -lt 7500000 ]; say $? "SetPosition" "$c"
call $P.Player SetPosition ox /another/track 40000000; c=$(player Position); [ "$c" -lt 9000000 ]; say $? "SetPosition for another song does nothing" "$c"
grep -q Seeked "$work/seeked"; say $? "Seeked is told"; kill $watch
call $P.Player Next; has "Next" "$(player Metadata)" "Paper Boats"
call $P.Player Previous; has "Previous" "$(player Metadata)" "Lantern Hill"
put Volume d 0.7; is "Volume" "$(player Volume)" 0.7
put Shuffle b true; is "Shuffle" "$(player Shuffle)" True; put Shuffle b false; is "Shuffle off" "$(player Shuffle)" False
put LoopStatus s Track; is "LoopStatus" "$(player LoopStatus)" Track; put LoopStatus s None
call $P.Player PlayPause; is "PlayPause pauses" "$(player PlaybackStatus)" Paused
a=$(player Position); sleep 1; is "a paused position stands still" "$(player Position)" "$a"

echo "-- the tray"
item=$(cat "$work/tray" 2>/dev/null); say "$([ -n "$item" ]; echo $?)" "an icon is there"
owner=${item%% *}
is "its name" "$(busctl --user get-property "$owner" /StatusNotifierItem org.kde.StatusNotifierItem Id 2>/dev/null)" 's "rillune"'
toggle() { busctl --user call "$owner" /StatusNotifierItem org.kde.StatusNotifierItem Activate ii 0 0 >/dev/null 2>&1; sleep 1.2; }
toggle; is "a press puts the window away" "$(seen)" no
toggle; is "and brings it back" "$(seen)" yes
toggle; call $P Raise; is "Raise brings it back too" "$(seen)" yes

echo "-- a second start"
toggle; "$BINARY"; is "it leaves by itself" "$?" 0; sleep 1
is "the window that is there comes back" "$(seen)" yes; is "and is the only one" "$(windows)" 1
"$BINARY" "$work/music/Night Ferry.wav" "file://$work/music/Zw%C3%B6lf%20%26%20Drei.wav" /no/such.mp3; sleep 1.5
has "a song it is given plays in the first" "$(player Metadata)" "Night Ferry"; is "at once" "$(player PlaybackStatus)" Playing
call $P.Player Next; has "and the second after it, from a link" "$(player Metadata)" "Zwölf & Drei"
(cd "$work/music" && "$BINARY" "Paper Boats.wav"); sleep 1.5; has "also by a relative path" "$(player Metadata)" "Paper Boats"

echo "-- closing"
call $P Quit; for _ in $(seq 30); do kill -0 $app 2>/dev/null || break; sleep 0.1; done
kill -0 $app 2>/dev/null; is "Quit ends it" "$?" 1
is "it said nothing" "$(grep -vE 'ALSA lib|xdg desktop settings|^$' "$work/log")" ""

echo "-- without a D-Bus, started with a song"
( unset DBUS_SESSION_BUS_ADDRESS; exec env DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere "$BINARY" "$work/music/Night Ferry.wav" ) > "$work/log2" 2>&1 & app=$!; pids+=($app)
sleep 5; is "the window is there" "$(seen)" yes
is "it said nothing" "$(grep -vE 'ALSA lib|xdg desktop settings|^$' "$work/log2")" ""
kill $app; wait $app 2>/dev/null

echo "-- without a sound card"
ALSA_CONFIG_PATH=/dev/null "$BINARY" > "$work/log3" 2>&1 & app=$!; pids+=($app)
name; sleep 2; call $P.Player Play; sleep 1
kill -0 $app 2>/dev/null; say $? "it goes on running"
[ "$(player PlaybackStatus)" != Playing ]; say $? "and does not claim to play" "$(player PlaybackStatus)"
kill $app; wait $app 2>/dev/null

now=$(python3 -c "import json,sqlite3,sys; q=json.loads(sqlite3.connect(sys.argv[1]).execute(\"SELECT data FROM state WHERE key='queue'\").fetchone()[0]); print(q['tracks'][q['current']]['title'])" "$data/library.sqlite")
echo "      (kept queue: $now)"
[ $bad = 0 ] && echo "all of it holds" || { echo "$bad did not hold"; echo "--- said:"; head -20 "$work"/log*; exit 1; }
