# Run the four checks that need the internet, writing a report each.
# Usage: tools/verify-network.sh
cd "$(dirname "$0")/.." || exit 1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/rillune-target}"
export PATH="$HOME/.cargo/bin:$PATH"
BIN="${CARGO_TARGET_DIR}/debug/rillune"
[ -x "$BIN" ] || cargo build || exit 1
"$BIN" --verify-tools    evidence/tools-network.json; echo "TOOLS_EXIT=$?"
"$BIN" --verify-online   "daft punk get lucky" evidence/online-music.json; echo "ONLINE_EXIT=$?"
"$BIN" --verify-download evidence/download-music.json; echo "DOWNLOAD_EXIT=$?"
"$BIN" --verify-services evidence/services-check.json; echo "SERVICES_EXIT=$?"
