#!/usr/bin/env bash
# Drive awui-rune against a fresh awui-serve (fake harness) in isolated state, run a --script,
# then tear everything down. Captures the final frame as a PNG plus the element tree.
#
# Usage: live-script.sh <scenario> [outdir]
#   scenario: one of the JSON files in this directory (without the .json suffix).
#
# Globals (overridable):
#   TAG          subdir of /home/drishal/awui/.todo/out; default "p2d"
#   PORT         port for awui-serve; default 49211 (the second p2d dedicated port)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TAG="${TAG:-p2d}"
PORT="${PORT:-49211}"
OUT_BASE="/home/drishal/awui/.todo/out/${TAG}"
SCENARIO="${1:?scenario name}"
OUT_DIR="${2:-$OUT_BASE/live-$SCENARIO}"
SCRIPT="${HERE}/${SCENARIO}.json"
STATE_DIR="$(mktemp -d /tmp/awui-p2d-state.XXXXXX)"
SERVE_PID=""
RUNE_PID=""

cleanup() {
  [ -n "$RUNE_PID" ] && kill "$RUNE_PID" 2>/dev/null || true
  [ -n "$SERVE_PID" ] && kill "$SERVE_PID" 2>/dev/null || true
  [ -d "$STATE_DIR" ] && rm -rf "$STATE_DIR"
}
trap cleanup EXIT

nix_lib() { nix build --no-link --print-out-paths "nixpkgs#$1" | tail -1; }
LP=""
for p in libxkbcommon vulkan-loader wayland xorg.libX11 xorg.libXcursor xorg.libXrandr xorg.libXi; do
  LP="$LP:$(nix_lib "$p")/lib"
done
MESA=$(nix_lib mesa)
export LD_LIBRARY_PATH="${LP#:}" VK_ICD_FILENAMES="$(ls "$MESA/share/vulkan/icd.d/lvp_icd"*.json | head -1)"

mkdir -p "$OUT_DIR"
echo "== starting awui-serve on $PORT with state $STATE_DIR"
AWUI_STATE_DIR="$STATE_DIR" \
AWUI_HARNESSES="fake,fake-b" \
AWUI_HERDR=0 \
AWUI_CONFIG_DIR="" \
XDG_CONFIG_HOME="$STATE_DIR/config" \
/home/drishal/.cache/awui-target-p2d/debug/awui-serve --port "$PORT" --host 127.0.0.1 \
  > "$OUT_DIR/serve.log" 2>&1 &
SERVE_PID=$!

for _ in $(seq 1 50); do
  if curl -fs "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
curl -fs "http://127.0.0.1:$PORT/api/health" && echo ""

echo "== running awui-rune --live"
HOME="$STATE_DIR/home" \
XDG_STATE_HOME="$STATE_DIR/xdg-state" \
XDG_CONFIG_HOME="$STATE_DIR/xdg-config" \
/home/drishal/.cache/awui-target-p2d/debug/awui-rune \
  --live "http://127.0.0.1:$PORT" \
  --script "$SCRIPT" \
  --snap "$OUT_DIR/final.png" \
  --tree "$OUT_DIR/final.tree.json" \
  --size 1280x860 \
  > "$OUT_DIR/rune.log" 2>&1 &
RUNE_PID=$!

wait "$RUNE_PID" 2>/dev/null || true
RUNE_PID=""
echo "== outputs in $OUT_DIR"
