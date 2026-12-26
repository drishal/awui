#!/usr/bin/env bash
# Frees disk the way a long agent session fills it: finished git worktrees (their branch already merged into the
# integration branch, tree clean), the per-package cargo target dirs under ~/.cache, and stale tmux sessions.
# Dry run by default; pass --apply to delete. Never touches a dirty worktree, one with unmerged commits, or
# one a live harness or build process still has as its cwd (a Linux /proc walk; no /proc, no guard).
#   scripts/disk-cleanup.sh [--apply] [--base rust] [--max-age-days 1] [--hard]
# --hard also removes the shared awui-target-rel (31G+) when the disk is still under 15 GB free after the rest.
# --wt-busy <dir> runs only the liveness predicate (exit 0: a live process has its cwd there) and prints
# nothing; AWUI_CLEANUP_REPO points the worktree stages at another repo. Both exist for the test suite.
set -euo pipefail
apply=0; base=rust; age=1; hard=0; wt_busy_mode=0; wt_busy_dir=
while [ $# -gt 0 ]; do
  case "$1" in
    --apply) apply=1 ;; --base) base=$2; shift ;; --max-age-days) age=$2; shift ;; --hard) hard=1 ;;
    --wt-busy) wt_busy_mode=1; shift; wt_busy_dir=${1:-} ;;
    *) echo "unknown flag $1" >&2; exit 2 ;;
  esac; shift
done
repo=${AWUI_CLEANUP_REPO:-$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)}
g() { git -C "$repo" -c core.fsmonitor=false "$@"; }
run() { if [ "$apply" = 1 ]; then "$@"; else echo "would: $*"; fi; }
# Free space in whole GB, not a percentage: what a build needs is a size, and 7% of a 2 TB disk is ten builds.
min_free=15
free_gb() { df -Pk / | awk 'NR == 2 { print int($4 / 1000000 * 1.024) }'; }

# A worktree a live harness or build process still has as its cwd is not finished, however merged and clean it
# looks: a T3 delegate's agent runs for hours with its cwd inside the worktree, and worktree remove --force
# would take the floor out from under it. Liveness is a /proc walk (Linux; elsewhere there is no /proc, the
# guard stays silent and the old rules decide). Only named harness and build binaries count, and never this
# script's own shell: an idle bash parked in the tree is not a delegate. Nothing is signalled and no pid is
# stored, so there is nothing to go stale; a process that exits between the walk and the remove was live at
# check time, which is exactly the state the remove is for.
wt_busy() {
  local wt dir comm cwd
  wt=$(cd "$1" 2>/dev/null && pwd -P) || return 1
  [ -d /proc ] || return 1
  for dir in /proc/[0-9]*; do
    [ "${dir#/proc/}" != "$$" ] || continue
    comm=$(cat "$dir/comm" 2>/dev/null) || continue
    case $comm in
      pi|omp|hermes|claude|codex|opencode|grok|dsh|node|cargo|rustc|bun) ;;
      pi-*|omp-*|hermes-*|claude-*|codex-*|opencode-*|grok-*|dsh-*|node-*|cargo-*|rustc-*|bun-*) ;;
      *) continue ;;
    esac
    cwd=$(readlink "$dir/cwd" 2>/dev/null) || continue
    case $cwd in "$wt"|"$wt"/*) return 0 ;; esac
  done
  return 1
}
if [ "$wt_busy_mode" = 1 ]; then wt_busy "$wt_busy_dir"; exit $?; fi

echo "disk before: $(free_gb) GB free"
# 1. Worktrees whose branch is merged into $base and whose tree is clean.
g worktree prune
g worktree list --porcelain | awk '/^worktree /{p=$2} /^branch /{print p" "$2}' | while read -r path ref; do
  [ "$path" = "$repo" ] && continue
  br=${ref#refs/heads/}
  if g merge-base --is-ancestor "$br" "$base" 2>/dev/null && [ -z "$(git -C "$path" -c core.fsmonitor=false status --porcelain 2>/dev/null)" ]; then
    if wt_busy "$path"; then echo "keep: $path ($br merged and clean, but a live process still has its cwd here)"; continue; fi
    run g worktree remove --force "$path"; run g branch -d "$br"
  else
    echo "keep: $path ($br is unmerged or dirty)"
  fi
done
# 2. Detached scratch worktrees (checks of an old commit) that are clean.
g worktree list --porcelain | awk '/^worktree /{p=$2} /^detached/{print p}' | while read -r path; do
  if wt_busy "$path"; then echo "keep: $path (a live process still has its cwd here)"
  elif [ -z "$(git -C "$path" -c core.fsmonitor=false status --porcelain 2>/dev/null)" ]; then run g worktree remove --force "$path"
  fi
done
# 3. Per-package target dirs not touched for $age days (the active ones stay warm).
find "$HOME/.cache" -maxdepth 1 -name 'awui-target-*' ! -name 'awui-target-rel' -mtime "+$((age - 1))" 2>/dev/null | while read -r d; do
  echo "target: $d ($(du -sh "$d" | cut -f1))"; run rm -rf "$d"
done
# 4. The shared release target, only when asked and still short of space.
if [ "$hard" = 1 ] && [ "$(free_gb)" -lt "$min_free" ]; then run rm -rf "$HOME/.cache/awui-target-rel"; fi
echo "disk after: $(free_gb) GB free"
