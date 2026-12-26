#!/usr/bin/env bash
# What the window costs on Linux: how fast it starts, and its memory and processor time at rest
# and while a song with words plays. On a screen of its own, muted, away from the desktop.
#
#   tools/measure-linux.sh <folder with a library>       RUNS=3  SECONDS_EACH=15  SIZE=1440x900
#   BINARY=target/release/rillune names the program; needs Xvfb and python3
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
binary=$(readlink -f "${BINARY:-${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}/release/rillune}")
library=${1:?a folder with library.sqlite, which is copied and not touched}
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
if [ -z "${RILLUNE_INSIDE:-}" ]; then
  unset WAYLAND_DISPLAY DISPLAY XDG_SESSION_TYPE
  export RILLUNE_INSIDE=1
  exec xvfb-run -a -s "-screen 0 1920x1200x24 -nolisten tcp" bash "$0" "$@"
fi
runs=${RUNS:-3} each=${SECONDS_EACH:-15}
export RILLUNE_MUTE=1 RILLUNE_NO_SYSTEM=1 RILLUNE_SLIM_SIZE=${SIZE:-1440x900}
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
fresh() { rm -rf "$work/data"; mkdir "$work/data"; cp "$library"/*.sqlite "$work/data/"; export RILLUNE_DATA_DIR=$work/data; }
mb() { awk -v n="$1:" '$1 == n {printf "%.1f", $2 / 1024}' "/proc/$2/smaps_rollup"; }
ticks() { awk '{sub(/.*\) /, ""); print $12 + $13}' "/proc/$1/stat"; }
for _ in $(seq "$runs"); do
  fresh
  RILLUNE_SLIM_MEASURE=start "$binary" --slim 2>/dev/null | awk '/the first picture|it answers/ {printf "%s %s ms  ", ($4 == "the" ? "picture" : "answers"), $2} END {print ""}' | sed 's/^/start    /'
done
one() { # name, seconds until it has come to rest, more environment
  local name=$1 wait=$2 pid a b; shift 2
  fresh
  env "$@" "$binary" --slim > /dev/null 2>&1 & pid=$!
  sleep "$wait"; a=$(ticks $pid); sleep "$each"; b=$(ticks $pid)
  printf '%-8s own %s MB  shared out %s MB  resident %s MB  processor %s%% of a core  threads %s\n' "$name" \
    "$(mb Private_Dirty $pid)" "$(mb Pss $pid)" "$(mb Rss $pid)" "$(awk "BEGIN{printf \"%.2f\", ($b - $a) / $(getconf CLK_TCK) / $each * 100}")" "$(ls /proc/$pid/task | wc -l)"
  kill $pid; wait $pid 2>/dev/null || true
}
# After fifteen seconds what only the start needed is given back.
for _ in $(seq "$runs"); do one rest 19; one playing 19 RILLUNE_PLAY=1; done
echo "load: $(cut -d' ' -f1-3 /proc/loadavg), $(nproc) processors"
