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
#   TARGET_DIR   cargo target directory containing the binaries; default p2d's shared cache
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TAG="${TAG:-p2d}"
PORT="${PORT:-49211}"
TARGET_DIR="${TARGET_DIR:-/home/drishal/.cache/awui-target-p2d/debug}"
OUT_BASE="/home/drishal/awui/.todo/out/${TAG}"
SCENARIO="${1:?scenario name}"
OUT_DIR="${2:-$OUT_BASE/live-$SCENARIO}"
SCRIPT="${HERE}/${SCENARIO}.json"
STATE_DIR="$(mktemp -d /tmp/awui-p2d-state.XXXXXX)"
SERVE_PID=""
RUNE_PID=""
# Make the script-local PNGs reachable by the absolute paths the .json scenarios reference.
cp -f "$HERE/composer-red.png" /tmp/p2d-red.png 2>/dev/null || true
cp -f "$HERE/composer-paste-big.txt" /tmp/p2d-paste-big.txt 2>/dev/null || true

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
AWUI_FAKE_DELAY_MS="${AWUI_FAKE_DELAY_MS:-200}" \
AWUI_CONFIG_DIR="" \
XDG_CONFIG_HOME="$STATE_DIR/config" \
"$TARGET_DIR/awui-serve" --port "$PORT" --host 127.0.0.1 \
  > "$OUT_DIR/serve.log" 2>&1 &
SERVE_PID=$!

for _ in $(seq 1 50); do
  if curl -fs "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
curl -fs "http://127.0.0.1:$PORT/api/health" && echo ""

# Pre-create a chat on the slow model so the composer has a long-running prompt to steer into.
# The single curl-sent prompt both warms the run and marks the session as worked-in for the inbox.
if [ "${SEED_SLOW:-0}" = "1" ]; then
  WORKSPACE=$(curl -fs -X POST "http://127.0.0.1:$PORT/api/workspaces/open" -H 'Content-Type: application/json' -d "{\"path\":\"$PWD\"}")
  WORKSPACE_ID=$(echo "$WORKSPACE" | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')
  echo "workspace: $WORKSPACE_ID"
  CREATED=$(curl -fs -X POST "http://127.0.0.1:$PORT/api/chats" -H 'Content-Type: application/json' -d "{\"harnessId\":\"fake\",\"workspaceId\":\"$WORKSPACE_ID\",\"model\":\"fake/slow\"}")
  CHAT_ID=$(echo "$CREATED" | python3 -c 'import sys,json;print(json.load(sys.stdin)["chatId"])')
  echo "pre-created chat: $CHAT_ID"
  # A prompt makes the session worked-in (inbox filter) and starts a long fake run to steer into.
  curl -fs -X POST "http://127.0.0.1:$PORT/api/chats/$CHAT_ID/messages" -H 'Content-Type: application/json' -d '{"text":"showcase slow"}' >/dev/null
fi

echo "== running awui-rune --live"
HOME="$STATE_DIR/home" \
XDG_STATE_HOME="$STATE_DIR/xdg-state" \
XDG_CONFIG_HOME="$STATE_DIR/xdg-config" \
AWUI_SPIKE_DEBUG=1 \
"$TARGET_DIR/awui-rune" \
  --live "http://127.0.0.1:$PORT" \
  --realtime \
  --script "$SCRIPT" \
  --snap "$OUT_DIR/final.png" \
  --tree "$OUT_DIR/final.tree.json" \
  --tree-at 1.0,2.0,3.0,4.0 \
  --size 1280x860 \
  > "$OUT_DIR/rune.log" 2>&1 &
RUNE_PID=$!

wait "$RUNE_PID" 2>/dev/null || true
RUNE_PID=""
# Capture the post-run state by reading sessions and chasing whatever is still live. The just-created
# chat may still be open (chatId) or already disposed with a native sessionId we can resume.
if [ -n "${CHAT_ID:-}" ]; then
  curl -fs "http://127.0.0.1:$PORT/api/chats/$CHAT_ID" > "$OUT_DIR/chat-final.json" 2>&1 || true
fi
# Talking to the listing JSON gets us session ids even after a chat's in-memory handle is gone.
LISTING=$(curl -fs "http://127.0.0.1:$PORT/api/sessions" 2>/dev/null || true)
echo "$LISTING" > "$OUT_DIR/sessions-final.json"
NEW_CHAT_ID=$(echo "$LISTING" | python3 -c 'import sys,json
try: o=json.load(sys.stdin)
except Exception: print(""); sys.exit(0)
ss=o.get("sessions",[])
ss=[s for s in ss if s.get("liveChatId")]
if ss:
  ss.sort(key=lambda s: s.get("updatedAt") or "", reverse=True)
  print(ss[0]["liveChatId"])
' 2>/dev/null)
if [ -n "${NEW_CHAT_ID:-}" ]; then
  curl -fs "http://127.0.0.1:$PORT/api/chats/$NEW_CHAT_ID" > "$OUT_DIR/chat-final.json" 2>&1 || true
fi
echo "== outputs in $OUT_DIR"
