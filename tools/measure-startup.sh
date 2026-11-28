#!/usr/bin/env bash
# Measure how long a cold Rillune takes to build its first frame, in the debug and
# the release build, and write the numbers to evidence/startup.json. Every run gets
# a private data folder, so nothing is read from a warmed library.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WINIT_UNIX_BACKEND=wayland
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
if [ ! -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]; then
  echo "a Wayland display is needed to time a first frame"
  exit 1
fi
mkdir -p evidence
runs=${RUNS:-3}
declare -A numbers sizes
for build in debug release; do
  binary="$CARGO_TARGET_DIR/$build/rillune"
  if [ ! -x "$binary" ]; then
    echo "missing $binary; build it first"
    exit 1
  fi
  got=''
  for _ in $(seq "$runs"); do
    scratch=$(mktemp -d)
    timeout 20 env XDG_DATA_HOME=$scratch RILLUNE_STARTUP=$scratch/startup.json \
      RILLUNE_WINDOW=1440x900 "$binary" >/dev/null 2>&1
    code=$?
    value=$(sed -n 's/.*"startupMs":\([0-9.]*\).*/\1/p' "$scratch/startup.json" 2>/dev/null)
    if [ -z "$value" ]; then
      echo "$build produced no measurement (exit=$code)"
      rm -rf "$scratch"
      exit 1
    fi
    got="$got $value"
    rm -rf "$scratch"
  done
  numbers[$build]=$got
  sizes[$build]=$(stat -c %s "$binary")
done
RUNS_DEBUG=${numbers[debug]} RUNS_RELEASE=${numbers[release]} \
  BYTES_DEBUG=${sizes[debug]} BYTES_RELEASE=${sizes[release]} RUNS=$runs \
  python3 - <<'PY' >evidence/startup.json
import json, os, statistics
def runs(text):
    return [round(float(x), 1) for x in text.split()]
out = {
    "measured": "process entry to the end of the first render call, at 1440x900 with a private data folder",
    "runs": int(os.environ["RUNS"]),
}
for build, key in (("debug", "DEBUG"), ("release", "RELEASE")):
    values = runs(os.environ["RUNS_" + key])
    out[build] = {
        "runsMs": values,
        "medianMs": round(statistics.median(values), 1),
        "fastestMs": min(values),
        "bytes": int(os.environ["BYTES_" + key]),
    }
print(json.dumps(out, indent=1))
PY
echo "exit=$?"
python3 -m json.tool evidence/startup.json
