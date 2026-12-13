#!/usr/bin/env bash
# Presses "Update now" in a Rillune that says it is 0.3.0, and sees what is there afterwards:
# the release everybody gets.  update.sh <bundle|appimage|deb> <folder for what it finds>
set -x
kind=$1; out=$2; mkdir -p "$out"; out=$(cd "$out" && pwd); data=$(mktemp -d)
mac() { [ "$(uname)" = Darwin ]; }
shot() { if mac; then screencapture -x "$out/$1.png"; else import -window root "$out/$1.png"; fi; }
sqlite3 "$data/library.sqlite" "CREATE TABLE state(key TEXT PRIMARY KEY,data TEXT);INSERT INTO state VALUES('settings','{\"first_run\":false,\"auto_update\":true,\"offline\":false}');INSERT INTO state VALUES('slim','{\"seen\":\"0.3.0\"}');"
export RILLUNE_DATA_DIR="$data" RILLUNE_MUTE=1
running() { if mac; then pgrep -x rillune; else pgrep -f "rillune( |$)" | while read -r p; do [ "$(readlink "/proc/$p/exe" | grep -c rillune)" = 1 ] && echo "$p"; done; fi | head -1; }
version() {
  case $kind in
    bundle) plutil -extract CFBundleShortVersionString raw -o - /Applications/Rillune.app/Contents/Info.plist ;;
    deb) dpkg-query -W -f '${Version}' rillune ;;
    appimage) (cd "$(mktemp -d)" && "$HOME/Apps/My Rillune.AppImage" --appimage-extract usr/bin/rillune > /dev/null && strings -n 5 squashfs-root/usr/bin/rillune | grep -oE "Rillune/0\.[0-9]+\.[0-9]+" | sort -u | head -1) ;;
  esac
}
case $kind in
  bundle) open -n --env RILLUNE_DATA_DIR="$data" --env RILLUNE_MUTE=1 --stderr "$out/app.log" /Applications/Rillune.app ;;
  appimage) "$HOME/Apps/My Rillune.AppImage" > "$out/app.log" 2>&1 & ;;
  deb) rillune > "$out/app.log" 2>&1 & ;;
esac
curl -s -o /dev/null -w "interface answers %{http_code}
" https://api.github.com/repos/Apisalam/rillune/releases/latest; echo "before: $(version)" | tee "$out/said.txt"
sleep 16; first=$(running); shot 1-offered
if mac; then
  osascript -e 'tell application "System Events" to get {position, size} of window 1 of (first process whose unix id is '"$first"')' | tr -c '0-9\n-' ' ' | tr -s ' ' > "$out/window.txt"
  read -r X Y W H < "$out/window.txt"
else
  for w in $(xdotool search --name "^Rillune$"); do eval "$(xdotool getwindowgeometry --shell "$w")"; [ "$WIDTH" -gt 300 ] && break; done; W=$WIDTH; H=$HEIGHT; echo "$X $Y $W $H" > "$out/window.txt"
fi
# "Update now": at the right, at the foot of a sheet that stands in the middle.
w=$((W - 48 < 580 ? W - 48 : 580)); h=$((H - 32 < 560 ? H - 32 : 560))
bx=$((X + W / 2 + w / 2 - 90)); by=$((Y + H / 2 + h / 2 - 44))
echo "button at $bx,$by" | tee -a "$out/said.txt"
if mac; then cliclick "c:$bx,$by"; else xdotool mousemove "$bx" "$by" click 1; fi
for i in 2 3 4 5 6 7; do sleep 2; shot "$i-going"; done
for _ in $(seq 1 40); do sleep 2; now=$(running); [ -n "$now" ] && [ "$now" != "$first" ] && break; done
sleep 12; shot 9-after
{
  echo "after: $(version)"
  echo "process $first is now $now"
  if mac; then ls -la /Applications | grep -i rillune; ps -o command= -p "$now"; codesign --verify --deep --strict /Applications/Rillune.app && echo "signature good"; xattr -l /Applications/Rillune.app | head -3; mount | grep -i rillune
  else readlink "/proc/$now/exe"; ls -la "$HOME/Apps" "$data/update" 2>/dev/null; fi
} 2>&1 | tee -a "$out/said.txt"
tail -n 5 "$out/app.log"
kill "$now"; sleep 1
# Whatever everybody gets now: the newest release.
# The release page, where it leads: the interface allows a machine only so many questions.
latest=$(curl -sI https://github.com/Apisalam/rillune/releases/latest | grep -i '^location:' | grep -oE '[0-9]+\.[0-9]+\.[0-9]+')
echo "latest release: $latest" | tee -a "$out/said.txt"
case $kind in appimage) want=Rillune/$latest ;; *) want=$latest ;; esac
[ "$(version)" = "$want" ] && [ -n "$now" ] && [ "$now" != "$first" ]
