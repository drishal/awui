#!/usr/bin/env bash
# Prove, in clean containers (docker or podman), the two things a computer with devenv cannot show about Linux:
#
#   scripts/check-linux.sh build arch|debian [--rune]
#       awui builds and installs from this checkout with the distribution's ordinary tools: the packages
#       docs/install.md names, a normal user, then ./setup.sh itself. --rune builds the desktop client too
#       and renders one screen with it.
#   scripts/check-linux.sh package <awui-serve-….tar.gz> [image…]
#       a package starts, serves its page and carries its terminal client on other distributions, from
#       glibc 2.28 (Debian 10) to today's. The images run side by side.
#
# AWUI_CHECK_RUST names the toolchain Debian's build uses (default stable; 1.96 proves the floor in Cargo.toml).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGES=(debian:10 ubuntu:20.04 ubuntu:22.04 debian:stable fedora:latest archlinux:latest)

die() { printf 'error: %s\n' "$*" >&2; exit 1; }
usage() { sed -n '2,/^[^#]/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; }
engine() { command -v docker 2>/dev/null || command -v podman 2>/dev/null || die "docker or podman is needed"; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/awui-check-linux.XXXXXX")
trap 'rm -rf -- "${WORK:?}"' EXIT

# Shared by both modes: start the server $1 on a free state folder and ask it for its health and its page. Written for
# bash alone (/dev/tcp), because a bare image has no curl.
cat > "$WORK/serves.sh" <<'IN'
serves() {
  mkdir -p /tmp/awui-ws
  PORT=4790 AWUI_CONFIG_DIR= WORKSPACE_ROOTS=/tmp/awui-ws XDG_STATE_HOME=/tmp/awui-state AWUI_HERDR=0 "$1" > /tmp/awui.log 2>&1 &
  local server=$! try answer=""
  for try in $(seq 100); do
    { exec 3<> /dev/tcp/127.0.0.1/4790; } 2>/dev/null && break
    sleep 0.2
  done
  printf 'GET /api/health HTTP/1.0\r\nHost: 127.0.0.1:4790\r\n\r\n' >&3 && answer=$(head -1 <&3)
  { exec 3<> /dev/tcp/127.0.0.1/4790; } 2>/dev/null
  printf 'GET / HTTP/1.0\r\nHost: 127.0.0.1:4790\r\n\r\n' >&3 && page=$(tr -d '\0' <&3)
  kill "$server"
  case "$answer" in *" 200 "*) ;; *) echo "no health answer: $answer"; cat /tmp/awui.log; return 1 ;; esac
  case "$page" in *'/assets/'*) ;; *) echo "the page names no asset"; return 1 ;; esac
}
IN

# ---- build ---------------------------------------------------------------------------------

check_build() {
  local distro="${1:-}" rune="" image
  [ "${2:-}" = --rune ] && rune=1
  case "$distro" in arch) image=archlinux:latest ;; debian) image=debian:stable ;; *) usage >&2; exit 2 ;; esac
  # The working tree as git sees it, uncommitted edits included, and nothing it ignores (target, node_modules, dist).
  git -C "$ROOT" -c core.fsmonitor=false ls-files -z --cached --others --exclude-standard \
    | (cd "$ROOT" && while IFS= read -r -d '' file; do [ -e "$file" ] && printf '%s\0' "$file"; done) \
    | tar -C "$ROOT" --null --files-from=- -czf "$WORK/src.tgz"

  cat > "$WORK/arch.sh" <<'IN'
pacman -Syu --noconfirm --needed git curl base-devel nodejs npm rust zig ${RUNE:+alsa-lib wayland libxkbcommon vulkan-icd-loader vulkan-swrast fontconfig ttf-dejavu} > /tmp/packages.log 2>&1 || { tail -20 /tmp/packages.log; exit 1; }
IN
  cat > "$WORK/debian.sh" <<'IN'
export DEBIAN_FRONTEND=noninteractive
{ apt-get update && apt-get install -y git curl ca-certificates xz-utils build-essential rustup ${RUNE:+pkg-config libasound2-dev libwayland-client0 libxkbcommon0 libvulkan1 mesa-vulkan-drivers fontconfig fonts-dejavu-core}; } > /tmp/packages.log 2>&1 || { tail -20 /tmp/packages.log; exit 1; }
arch=$(uname -m)
node=$(curl -fsSL https://nodejs.org/dist/latest-v24.x/SHASUMS256.txt | grep -o "node-v24[^ ]*linux-$([ "$arch" = aarch64 ] && echo arm64 || echo x64).tar.xz")
curl -fsSL "https://nodejs.org/dist/latest-v24.x/$node" | tar xJ -C /usr/local --strip-components=1
curl -fsSL "https://ziglang.org/download/0.17.1/zig-$arch-linux-0.17.1.tar.xz" | tar xJ -C /opt
ln -s "/opt/zig-$arch-linux-0.17.1/zig" /usr/local/bin/zig
IN
  cat > "$WORK/user.sh" <<'IN'
set -euo pipefail
. /home/me/serves.sh
cd ~/awui && git init -q .
if command -v rustup >/dev/null; then rustup default "$RUST" 2>&1 | tail -1; fi
echo "node $(node --version), $(rustc --version), zig $(zig version), $(ldd --version | head -1)"
export PATH="$HOME/.local/bin:$PATH"
./setup.sh ${RUNE:+--rune --fast} < /dev/null 2>&1 | grep -vE '^\s*(Compiling|Downloaded|Downloading) '
serves awui || exit 1
AWUI_TUI_BIN= awui tui --help | head -2
if [ -n "$RUNE" ]; then
  awui-rune --scene chat-items --size 1280x800 --settle --snap /tmp/chat.png
  [ -s /tmp/chat.png ] || { echo "the desktop client drew nothing"; exit 1; }
fi
IN
  "$(engine)" run --rm --name "awui-check-$distro" -e RUNE="$rune" -e RUST="${AWUI_CHECK_RUST:-stable}" -v "$WORK:/check:ro" "$image" bash -c "
    set -euo pipefail
    . /check/$distro.sh
    useradd -m -s /bin/bash me
    install -d -o me /home/me/awui
    tar xzf /check/src.tgz -C /home/me/awui && chown -R me /home/me/awui
    # The host temp folder is private and its UID can differ from the build user.
    install -m 0644 /check/serves.sh /check/user.sh /home/me/
    exec su me -c 'RUNE=\"$rune\" RUST=\"${AWUI_CHECK_RUST:-stable}\" bash /home/me/user.sh'"
  echo "awui builds, installs and runs on plain $distro${rune:+, desktop client included}"
}

# ---- package -------------------------------------------------------------------------------

check_package() {
  local archive="${1:-}" image failed=0 pids=() at
  [ -f "$archive" ] || { usage >&2; exit 2; }
  shift
  [ $# -gt 0 ] && IMAGES=("$@")
  mkdir "$WORK/package"
  tar xzf "$archive" -C "$WORK/package"
  cat > "$WORK/package.sh" <<'IN'
. /etc/os-release; . /check/serves.sh
libc=$(ldd --version 2>&1 | head -1 | grep -oE '[0-9]+\.[0-9]+$')
serves /check/package/awui-serve || { echo "FAILED on $PRETTY_NAME (glibc $libc)"; exit 1; }
# Copied away from the client beside it, so what answers is the one inside the server.
mkdir /tmp/alone && cp /check/package/awui-serve /tmp/alone/ && cd /tmp/alone && HOME=/tmp/alone ./awui-serve tui --help > /tmp/tui.log 2>&1 || { echo "FAILED on $PRETTY_NAME: no terminal client"; head -5 /tmp/tui.log; exit 1; }
echo "ok  $PRETTY_NAME (glibc $libc)"
IN
  for image in "${IMAGES[@]}"; do
    "$(engine)" run --rm -v "$WORK:/check:ro" "$image" bash /check/package.sh > "$WORK/${image//[:\/]/-}.log" 2>&1 &
    pids+=("$!")
  done
  for at in "${!pids[@]}"; do
    wait "${pids[$at]}" || failed=1
    grep -vE '^(Unable to find|Pulling|Digest|Status|[a-z]+: Pulling|[0-9a-f]{12}:|latest:|stable:)' "$WORK/${IMAGES[$at]//[:\/]/-}.log"
  done
  return "$failed"
}

case "${1:-}" in
  build) shift; check_build "$@" ;;
  package) shift; check_package "$@" ;;
  -h | --help) usage ;;
  *) usage >&2; exit 2 ;;
esac
