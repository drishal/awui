#!/usr/bin/env bash
# Frees disk the way a long agent session fills it: finished git worktrees (their branch already merged into the
# integration branch, tree clean), the per-package cargo target dirs under ~/.cache, and stale tmux sessions.
# Dry run by default; pass --apply to delete. Never touches a dirty worktree or one with unmerged commits.
#   scripts/disk-cleanup.sh [--apply] [--base rust] [--max-age-days 1] [--hard]
# --hard also removes the shared awui-target-rel (31G+) when the disk is still above 85% after the rest.
set -euo pipefail
apply=0; base=rust; age=1; hard=0
while [ $# -gt 0 ]; do
  case "$1" in
    --apply) apply=1 ;; --base) base=$2; shift ;; --max-age-days) age=$2; shift ;; --hard) hard=1 ;;
    *) echo "unknown flag $1" >&2; exit 2 ;;
  esac; shift
done
repo=$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)
g() { git -C "$repo" -c core.fsmonitor=false "$@"; }
run() { if [ "$apply" = 1 ]; then "$@"; else echo "would: $*"; fi; }
pct() { df --output=pcent / | tail -1 | tr -dc 0-9; }

echo "disk before: $(pct)% used"
# 1. Worktrees whose branch is merged into $base and whose tree is clean.
g worktree prune
g worktree list --porcelain | awk '/^worktree /{p=$2} /^branch /{print p" "$2}' | while read -r path ref; do
  [ "$path" = "$repo" ] && continue
  br=${ref#refs/heads/}
  if g merge-base --is-ancestor "$br" "$base" 2>/dev/null && [ -z "$(git -C "$path" -c core.fsmonitor=false status --porcelain 2>/dev/null)" ]; then
    run g worktree remove --force "$path"; run g branch -d "$br"
  else
    echo "keep: $path ($br is unmerged or dirty)"
  fi
done
# 2. Detached scratch worktrees (checks of an old commit) that are clean.
g worktree list --porcelain | awk '/^worktree /{p=$2} /^detached/{print p}' | while read -r path; do
  [ -z "$(git -C "$path" -c core.fsmonitor=false status --porcelain 2>/dev/null)" ] && run g worktree remove --force "$path"
done
# 3. Per-package target dirs not touched for $age days (the active ones stay warm).
find "$HOME/.cache" -maxdepth 1 -name 'awui-target-*' ! -name 'awui-target-rel' -mtime "+$((age - 1))" 2>/dev/null | while read -r d; do
  echo "target: $d ($(du -sh "$d" | cut -f1))"; run rm -rf "$d"
done
# 4. The shared release target, only when asked and still short of space.
if [ "$hard" = 1 ] && [ "$(pct)" -ge 85 ]; then run rm -rf "$HOME/.cache/awui-target-rel"; fi
echo "disk after: $(pct)% used"
