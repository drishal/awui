#!/usr/bin/env bash
# Build the native awui from this checkout and install it for this user.
#
#   ./setup.sh            ask, then build awui-serve and awui-tui, link ~/.local/bin/awui, and enable
#                         the user service (Linux)
#   ./setup.sh --update   ask up front whether to restart, then git pull, rebuild, relink, restart, and rebuild awui-rune when installed
#   ./setup.sh --debug    build the debug profile instead of release (with install or --update)
#   ./setup.sh --fast     use the fast release-codegen profile for awui-rune (no cross-crate LTO)
#   ./setup.sh --rune     also build the desktop client and link ~/.local/bin/awui-rune (with install or
#                         --update); when awui is already installed, builds and links only the client
#   ./setup.sh --no-devenv  build with the tools on your PATH even where devenv is installed
#
# Both build the release profile (including thin LTO for awui-rune) unless --debug or --fast is given.
#
# The desktop client is awui-rune, its own cargo workspace: only --rune installs it, and once it is
# installed (~/.local/bin/awui-rune or awui-rune on PATH) --update rebuilds and relinks it too.
#
# Where devenv is installed (NixOS), every build runs in `devenv shell` for its toolchain. Anywhere else it
# uses the system's own Node, Rust, Zig and C compiler: a missing or old one is named before anything is
# built, with the line that installs it on Arch and Debian. docs/install.md has the full list.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

LOCAL_BIN="$HOME/.local/bin"
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/awui"

bold=$'\e[1m' dim=$'\e[2m' yellow=$'\e[33m' red=$'\e[31m' green=$'\e[32m' reset=$'\e[0m'
[ -t 1 ] || bold='' dim='' yellow='' red='' green='' reset=''
say() { printf '%s==>%s %s\n' "$bold" "$reset" "$*"; }
warn() { printf '%swarning:%s %s\n' "$yellow" "$reset" "$*" >&2; }
die() { printf '%serror:%s %s\n' "$red" "$reset" "$*" >&2; exit 1; }

# A yes/no question; $2 is the answer an empty reply means (y or n). Read from the terminal, so a pipe
# into the script cannot answer for you; without one, stdin is read (and EOF takes the default).
ask() {
  local prompt="$1" default="$2" hint reply
  hint=$([ "$default" = y ] && echo "[Y/n]" || echo "[y/N]")
  if [ -r /dev/tty ] && { : < /dev/tty; } 2>/dev/null; then
    read -r -p "$prompt $hint " reply < /dev/tty || reply=""
  else
    read -r reply || reply=""
  fi
  reply="${reply:-$default}"
  [[ "$reply" =~ ^[Yy] ]]
}

usage() {
  sed -n '2,/^[^#]/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
}

# ---- the arguments -----------------------------------------------------------------------

MODE=install
DEBUG=0
FAST=0
RUNE=0
DEVENV=1
while [ $# -gt 0 ]; do
  case "$1" in
    --update) MODE=update ;;
    --debug) DEBUG=1 ;;
    --fast) FAST=1 ;;
    --rune) RUNE=1 ;;
    --no-devenv) DEVENV=0 ;;
    -h | --help) usage; exit 0 ;;
    *)
      usage >&2
      exit 2
      ;;
  esac
  shift
done

# ---- the toolchain ----------------------------------------------------------------------

use_devenv() { [ "$DEVENV" = 1 ] && command -v devenv >/dev/null 2>&1 && [ -f "$ROOT/devenv.nix" ] && [ -z "${DEVENV_ROOT:-}" ]; }

# Run one shell command line with the build toolchain: in devenv when this checkout has one.
in_toolchain() {
  if use_devenv; then devenv shell -- bash -c "$1"; else bash -c "$1"; fi
}

version_at_least() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

# The terminal engine (libghostty-vt) builds only with this Zig series; the oldest Rust is the workspace's own claim.
ZIG_SERIES=0.17
rust_min() { sed -n 's/^rust-version = "\([0-9.]*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n1; }

# The family of distribution this is, for the install line: arch, debian (Ubuntu and Mint too), nixos, or other.
distro() {
  local ids
  ids=$(. /etc/os-release 2>/dev/null && echo "${ID:-} ${ID_LIKE:-}") || ids=""
  case " $ids " in
    *" nixos "*) echo nixos ;;
    *" arch "*) echo arch ;;
    *" debian "* | *" ubuntu "*) echo debian ;;
    *) echo other ;;
  esac
}

# How to install what is missing here. Debian's own Node and Rust are too old and it has no Zig, so those come from their makers.
install_hint() {
  local rune=""
  case "$(distro)" in
    nixos) echo "  run this in \`devenv shell\`, or install devenv and run it again" ;;
    arch)
      has_rune && rune=" alsa-lib"
      echo "  sudo pacman -S --needed git curl base-devel nodejs npm rust zig$rune"
      ;;
    debian)
      has_rune && rune=" pkg-config libasound2-dev"
      echo "  sudo apt install git curl xz-utils build-essential rustup$rune && rustup default stable"
      echo "  Node 24:  https://nodejs.org/en/download (Debian's own is too old)"
      echo "  Zig $ZIG_SERIES: https://ziglang.org/download (unpack it and put its folder on your PATH)"
      ;;
    *)
      echo "  Node 24:  https://nodejs.org/en/download"
      echo "  Rust:     https://rustup.rs"
      echo "  Zig $ZIG_SERIES: https://ziglang.org/download"
      echo "  a C compiler, git and curl from your system's packages"
      ;;
  esac
  echo "  docs/install.md has the exact commands"
}

# Everything a build needs, checked together, so one run names all that is missing instead of one thing at a time.
check_prereqs() {
  if use_devenv; then
    command -v git >/dev/null 2>&1 || die "git is not installed"
    say "Building inside devenv shell"
    return
  fi
  local missing=() found tool min
  for tool in git curl cc; do
    command -v "$tool" >/dev/null 2>&1 || missing+=("$([ "$tool" = cc ] && echo "a C compiler (cc)" || echo "$tool")")
  done
  if ! command -v node >/dev/null 2>&1; then
    missing+=("Node 22.19 or later")
  else
    found=$(node -p 'process.versions.node')
    version_at_least "$found" 22.19.0 || missing+=("Node 22.19 or later (this is $found)")
  fi
  command -v npm >/dev/null 2>&1 || missing+=("npm")
  min=$(rust_min)
  if ! command -v cargo >/dev/null 2>&1; then
    missing+=("Rust $min or later")
  elif ! found=$(rustc --version 2>/dev/null | cut -d' ' -f2) || [ -z "$found" ]; then
    missing+=("a Rust toolchain (rustup has none yet: rustup default stable)")
  else
    version_at_least "$found" "$min" || missing+=("Rust $min or later (this is $found)")
  fi
  if ! command -v zig >/dev/null 2>&1; then
    missing+=("Zig $ZIG_SERIES")
  else
    found=$(zig version)
    case "$found" in "$ZIG_SERIES".*) ;; *) missing+=("Zig $ZIG_SERIES (this is $found; the terminal engine builds with no other series)") ;; esac
  fi
  # The desktop client records a dictation through ALSA, found by pkg-config. Its window libraries load when it starts.
  if [ "$(uname -s)" = Linux ] && has_rune; then
    if ! command -v pkg-config >/dev/null 2>&1; then
      missing+=("pkg-config (for the desktop client)")
    elif ! pkg-config --exists alsa; then
      missing+=("ALSA's development files (for the desktop client)")
    fi
  fi
  [ "${#missing[@]}" -eq 0 ] && return
  printf '%serror:%s awui cannot be built here yet. Missing:\n' "$red" "$reset" >&2
  printf '  - %s\n' "${missing[@]}" >&2
  printf 'To install them:\n%s\n' "$(install_hint)" >&2
  exit 1
}

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
if [ "$DEBUG" = 1 ]; then
  BIN="${AWUI_SERVE_BIN:-$TARGET_DIR/debug/awui-serve}"
  RUNE_BIN="$ROOT/crates/awui-rune/target/debug/awui-rune"
elif [ "$FAST" = 1 ]; then
  BIN="${AWUI_SERVE_BIN:-$TARGET_DIR/release/awui-serve}"
  RUNE_BIN="$ROOT/crates/awui-rune/target/fast/awui-rune"
else
  BIN="${AWUI_SERVE_BIN:-$TARGET_DIR/release/awui-serve}"
  RUNE_BIN="$ROOT/crates/awui-rune/target/release/awui-rune"
fi

# ---- the steps ----------------------------------------------------------------------------

# Dependencies and the native package in one toolchain session.
build() {
  say "Installing dependencies and building the native package"
  mkdir -p "$LOCAL_BIN"
  if [ "$DEBUG" = 1 ]; then
    in_toolchain "npm ci --no-audit --no-fund && npm run build:binary -- --binary '$BIN'"
  else
    in_toolchain "npm ci --no-audit --no-fund && npm run build:binary"
  fi
  [ -x "$BIN" ] || die "the build wrote no native server at $BIN (set AWUI_SERVE_BIN if your cargo target dir is elsewhere)"
}

# The desktop client is a separate cargo workspace, so the server build never touches it. Rebuild it
# only when asked (--rune) or the user has the client installed, so a server-only install needs no desktop toolchain.
has_rune() { [ "$RUNE" = 1 ] || [ -e "$LOCAL_BIN/awui-rune" ] || command -v awui-rune >/dev/null 2>&1; }

build_rune() {
  has_rune || return 0
  local profile="--release"
  [ "$FAST" = 1 ] && profile="--profile fast"
  [ "$DEBUG" = 1 ] && profile=""
  say "Building the desktop client (awui-rune)"
  in_toolchain "cd crates/awui-rune && cargo build $profile"
  [ -x "$RUNE_BIN" ] || die "the build wrote no desktop client at $RUNE_BIN"
}

# ~/.local/bin/awui-rune as a link to the freshly built client, like awui below.
link_rune() {
  has_rune || return 0
  local link="$LOCAL_BIN/awui-rune"
  mkdir -p "$LOCAL_BIN"
  if [ -L "$link" ] && [ "$(readlink -f "$link")" = "$(readlink -f "$RUNE_BIN")" ]; then
    say "$link already links to $RUNE_BIN"
    return
  fi
  if [ -e "$link" ] && [ ! -L "$link" ]; then
    mv -f "$link" "$link.bak"
    warn "moved the copied $link aside to $link.bak"
  fi
  ln -sfn "$RUNE_BIN" "$link"
  say "Linked $link → $RUNE_BIN"
}

# ~/.local/bin/awui as a link to this checkout's binary. A copied binary (an older `install service`
# without --link) is kept as awui.bak, so a rebuild is what the link, and so the service, runs.
link_awui() {
  local link="$LOCAL_BIN/awui"
  mkdir -p "$LOCAL_BIN"
  if [ -L "$link" ] && [ "$(readlink -f "$link")" = "$(readlink -f "$BIN")" ]; then
    say "$link already links to $BIN"
    return
  fi
  if [ -e "$link" ] && [ ! -L "$link" ]; then
    mv -f "$link" "$link.bak"
    warn "moved the copied $link aside to $link.bak"
  fi
  ln -sfn "$BIN" "$link"
  say "Linked $link → $BIN"
}

has_user_systemd() { command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; }

service_active() { has_user_systemd && systemctl --user is-active --quiet awui.service; }

# The user service, enabled and started, running the linked binary (so --update's rebuild is live after a restart).
install_service() {
  if ! has_user_systemd; then
    warn "no systemd user session here: start awui yourself (awui), or see docs/install.md for autostart"
    return
  fi
  say "Enabling the awui user service"
  "$BIN" install service --link
}

# The port the running server published in the state folder; empty when it has published none.
server_port() {
  sed -n 's/.*"port"[[:space:]]*:[[:space:]]*\([0-9]*\).*/\1/p' "$STATE_DIR/server.json" 2>/dev/null | head -n1 || true
}

# How many chats the running server has live, from the port it published; empty when it cannot tell.
live_chats() {
  local port sessions
  port=$(server_port)
  port="${port:-4783}"
  sessions=$(curl -fsS --max-time 5 "http://127.0.0.1:$port/api/sessions" 2>/dev/null) || return 0
  # grep finds nothing when no chat is live, and exits 1: that is a count of 0, not a failure.
  { printf '%s' "$sessions" | grep -o '"liveChatId"' || true; } | wc -l | tr -d ' '
}

# Asked before the pull and build, not after, so the person can step away and the update finishes on its own.
# Restarting stops every live chat's harness: with chats live the answer defaults to no (and is no when it cannot ask).
RESTART=0
decide_restart() {
  service_active || return 0
  local live
  live=$(live_chats)
  if [ "${live:-0}" -gt 0 ] || [ -z "$live" ]; then
    local what="${live:+$live live chat(s)}"
    what="${what:-chats that may be live}"
    [ -t 0 ] && ask "The awui service has $what; restart it once the update is built (this stops them)?" n && RESTART=1
  elif ! [ -t 0 ] || ask "Restart the awui service once the update is built?" y; then
    RESTART=1
  fi
  return 0
}

restart_service() {
  service_active || return 0
  if [ "$RESTART" != 1 ]; then
    warn "service not restarted: run \`systemctl --user restart awui\` when your chats are done"
    return
  fi
  say "Restarting the awui service"
  systemctl --user restart awui.service
}

path_hint() {
  case ":$PATH:" in
    *":$LOCAL_BIN:"*) ;;
    *) warn "$LOCAL_BIN is not on your PATH: add it to your shell's profile to run awui by name" ;;
  esac
}

done_hint() {
  local port
  port=$(server_port)
  printf '\n%sawui is ready:%s http://127.0.0.1:%s  %s(awui doctor checks the harnesses)%s\n' "$green" "$reset" "${port:-4783}" "$dim" "$reset"
}

# ---- the modes ----------------------------------------------------------------------------

cmd_install() {
  local existing
  if existing=$(command -v awui 2>/dev/null); then
    if [ "$RUNE" = 1 ]; then
      say "awui is already installed ($existing): adding only the desktop client"
      check_prereqs
      build_rune
      link_rune
      path_hint
      exit 0
    fi
    warn "awui is already installed ($existing): run ./setup.sh --update to update it"
    exit 0
  fi
  ask "Install awui (build the native server, link ~/.local/bin/awui, and run it as a user service)?" y || exit 0
  check_prereqs
  build
  link_awui
  build_rune
  link_rune
  install_service
  path_hint
  done_hint
}

cmd_update() {
  check_prereqs
  [ -d "$ROOT/.git" ] || die "$ROOT is not a git checkout"
  decide_restart
  say "Pulling the latest changes"
  git -C "$ROOT" pull --ff-only
  build
  link_awui
  build_rune
  link_rune
  restart_service
  path_hint
  say "Updated to $(git -C "$ROOT" log -1 --format='%h %s')"
}

if [ "$MODE" = update ]; then
  cmd_update
else
  cmd_install
fi
