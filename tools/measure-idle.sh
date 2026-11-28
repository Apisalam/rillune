#!/usr/bin/env bash
# What Rillune costs when nobody is touching it. The same window is run twice: once
# wide enough that the now playing panel is up — with its bars reading the analyser
# thirty times a second — and once narrow enough that the panel is gone and the
# reading loop has stopped. The difference is what the moving parts cost. One five
# second sample moves by more than the thing being measured, so every case runs
# several times and the middle of those runs is what gets reported.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here" || exit 1
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}
export PATH=$HOME/.cargo/bin:$PATH
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
export WINIT_UNIX_BACKEND=wayland
seconds=${IDLE_SECONDS:-8}
runs=${RUNS:-3}
build=${BUILD:-release}
binary="$CARGO_TARGET_DIR/$build/rillune"
[ -x "$binary" ] || { echo "missing $binary; build it first"; exit 1; }
mkdir -p evidence
sample() {
  local pid ticks
  "$@" "$binary" >/dev/null 2>&1 &
  pid=$!
  sleep "$seconds"
  ticks=$(awk '{print $14 + $15}' "/proc/$pid/stat" 2>/dev/null || echo 0)
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
  python3 -c "print(round($ticks / 100, 3))"
}
case_runs() {
  local out=()
  for _ in $(seq 1 "$runs"); do out+=("$(sample "$@")"); done
  local IFS=,
  echo "${out[*]}"
}
panel=$(case_runs env RILLUNE_WINDOW=1440x900)
quiet=$(case_runs env RILLUNE_WINDOW=900x640)
karaoke=$(case_runs env RILLUNE_KARAOKE=1 RILLUNE_WINDOW=1440x900)
wave=$(case_runs env RILLUNE_KARAOKE=1 RILLUNE_VIZ_STYLE=wave RILLUNE_WINDOW=1440x900)
python3 - "$build" "$seconds" "$runs" "$panel" "$quiet" "$karaoke" "$wave" <<'PY' >evidence/idle-cost.json
import json, statistics, sys
build, seconds, runs, panel, quiet, karaoke, wave = sys.argv[1:8]
read = lambda text: [float(part) for part in text.split(",")]
def block(samples):
    return {
        "runsSeconds": samples,
        "medianCpuSeconds": round(statistics.median(samples), 3),
        "spreadSeconds": round(max(samples) - min(samples), 3),
    }
panel, quiet, karaoke, wave = (block(read(text)) for text in (panel, quiet, karaoke, wave))
print(json.dumps({
    "build": build,
    "windowSeconds": int(seconds),
    "runs": int(runs),
    "measured": "process CPU time while nothing is being touched",
    "withPanelAndBars": panel,
    "panelHidden": quiet,
    "karaoke": karaoke,
    "karaokeWave": wave,
    "barsAndPanelCostSeconds": round(panel["medianCpuSeconds"] - quiet["medianCpuSeconds"], 3),
    "karaokeCostSeconds": round(karaoke["medianCpuSeconds"] - quiet["medianCpuSeconds"], 3),
    "karaokeWaveCostSeconds": round(wave["medianCpuSeconds"] - quiet["medianCpuSeconds"], 3),
    "waveAgainstBarsSeconds": round(wave["medianCpuSeconds"] - karaoke["medianCpuSeconds"], 3),
    "note": "the middle of the runs, because a single sample moves by more than the difference",
}, indent=1))
PY
echo "exit=$?"
python3 -m json.tool evidence/idle-cost.json | sed -n '1,30p'
