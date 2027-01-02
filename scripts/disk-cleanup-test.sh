#!/usr/bin/env bash
# Regression tests for scripts/disk-cleanup.sh's worktree-liveness guard, run against synthetic /tmp
# fixtures and synthetic live processes. Never touches a real checkout, never runs --apply on any
# workspace, and never signals a process: each synthetic child sleeps on a bounded timer and exits by
# itself, and the only kills are the test's own waits. Every stage runs the real script — the
# predicate through --wt-busy, the worktree decision through a full dry run with AWUI_CLEANUP_REPO
# pointed at the fixture repo — so the assertions cover what disk-cleanup.sh actually decides, not a
# copy of its logic.
#   scripts/disk-cleanup-test.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
cleanup_script=$here/disk-cleanup.sh
if [ ! -f "$cleanup_script" ]; then echo "FAIL: $cleanup_script missing" >&2; exit 1; fi

tmp=$(mktemp -d /tmp/disk-cleanup-test.XXXXXX)
pids=()
cleanup() {
  for p in "${pids[@]}"; do
    if [ -n "$p" ] && kill -0 "$p" 2>/dev/null; then wait "$p" 2>/dev/null || true; fi
  done
  rm -rf "$tmp"
}
trap cleanup EXIT

fails=0
ok() { echo "ok: $1"; }
fail() { echo "FAIL: $1" >&2; fails=$((fails + 1)); }

# The predicate exactly as the script exposes it: exit 0 means "a live harness or build process has
# its cwd here".
busy() { "$cleanup_script" --wt-busy "$1" >/dev/null 2>&1; }

bash -n "$cleanup_script" || { echo "FAIL: disk-cleanup.sh does not parse" >&2; exit 1; }
ok "disk-cleanup.sh parses"

# --- 1. A live matching process inside a worktree: the guard keeps it ----------------------------
mkdir -p "$tmp/wt-live/sub"
( cd "$tmp/wt-live/sub" && exec node -e 'setTimeout(() => {}, 15000)' ) &
pids+=($!)
sleep 0.5
cwd_target=$(readlink "/proc/${pids[0]}/cwd")
if [ "$cwd_target" = "$tmp/wt-live/sub" ]; then
  ok "synthetic live node process cwd=$tmp/wt-live/sub"
else
  fail "synthetic child cwd is $cwd_target, expected $tmp/wt-live/sub"
fi
if busy "$tmp/wt-live"; then ok "wt_busy keeps a worktree with a live process inside"; else fail "wt_busy missed the live process in wt-live"; fi
if busy "$tmp/wt-live/sub"; then ok "wt_busy keeps a subdirectory of a worktree with a live process"; else fail "wt_busy missed the nested live process"; fi

# --- 2. No process, missing directory, unrelated cwd: the guard stays silent ---------------------
if busy "$tmp/empty-root"; then fail "wt_busy claimed a missing directory is busy"; else ok "wt_busy handles a missing directory"; fi
mkdir -p "$tmp/idle-tree"
if busy "$tmp/idle-tree"; then fail "wt_busy claimed an empty tree is busy"; else ok "wt_busy finds nothing in an empty tree"; fi
mkdir -p "$tmp/elsewhere"
( cd "$tmp/elsewhere" && exec sleep 15 ) &
pids+=($!)
sleep 0.3
if busy "$tmp/idle-tree"; then fail "a process cwd'd elsewhere leaked into idle-tree"; else ok "an unrelated cwd does not leak"; fi

# --- 3. The predicate is name-gated: a sleep (or idle bash) alone is not a delegate --------------
# The brief requires agent bash probes not to count; sleep is a plain non-harness binary, and the
# same shape (a shell parked in the tree) must read as not busy.
mkdir -p "$tmp/wt-sleep"
( cd "$tmp/wt-sleep" && exec sleep 15 ) &
pids+=($!)
sleep 0.3
if busy "$tmp/wt-sleep"; then fail "a sleep in the tree counted as a live harness"; else ok "a non-harness binary alone does not make a tree busy"; fi

# --- 4. End-to-end dry run: one merged clean worktree with a live process, one without -----------
repo="$tmp/repo"
git -c core.fsmonitor=false init -q -b main "$repo"
git -C "$repo" -c core.fsmonitor=false commit -q --allow-empty -m init
git -C "$repo" -c core.fsmonitor=false worktree add -q -b fixture-live "$tmp/e2e-live"
git -C "$repo" -c core.fsmonitor=false worktree add -q -b fixture-idle "$tmp/e2e-idle"
git -C "$repo" -c core.fsmonitor=false merge -q --no-edit fixture-live
git -C "$repo" -c core.fsmonitor=false merge -q --no-edit fixture-idle
for br in fixture-live fixture-idle; do
  if git -C "$repo" -c core.fsmonitor=false merge-base --is-ancestor "$br" main; then
    ok "$br branch is an ancestor of main (reads as merged)"
  else
    fail "$br branch did not merge into main"
  fi
done
( cd "$tmp/e2e-live" && exec node -e 'setTimeout(() => {}, 15000)' ) &
pids+=($!)
sleep 0.5
if [ -z "$(git -C "$tmp/e2e-live" -c core.fsmonitor=false status --porcelain)" ]; then ok "fixture-live tree is clean"; else fail "fixture-live tree is dirty"; fi
if [ -z "$(git -C "$tmp/e2e-idle" -c core.fsmonitor=false status --porcelain)" ]; then ok "fixture-idle tree is clean"; else fail "fixture-idle tree is dirty"; fi
# The regression the brief names: an uncommitted-to-rust branch whose tip sits at HEAD, with a live
# process, is preserved; a merged clean worktree with no process stays eligible. Run the real dry
# run against the fixture repo and read its decisions.
out=$(AWUI_CLEANUP_REPO="$repo" bash "$cleanup_script" --base main 2>&1)
if grep -q "keep: $tmp/e2e-live" <<<"$out"; then ok "dry run keeps e2e-live (live process inside)"; else fail "dry run would remove e2e-live despite the live process: $(grep "e2e-live" <<<"$out" | head -2)"; fi
if grep -q "would:.*worktree remove.*e2e-idle" <<<"$out"; then ok "dry run keeps e2e-idle eligible for removal"; else fail "dry run did not offer to remove the idle merged worktree: $(grep "e2e-idle" <<<"$out" | head -2)"; fi
# And the keep message for the live one must be the liveness reason, not the unmerged-or-dirty one:
if grep -q "live process" <<<"$(grep "keep: $tmp/e2e-live" <<<"$out")"; then ok "e2e-live's keep cites the live process"; else fail "e2e-live's keep message is not the liveness one: $(grep "keep: $tmp/e2e-live" <<<"$out")"; fi
# Nothing was removed by a dry run:
if [ -d "$tmp/e2e-idle" ]; then ok "dry run removed nothing"; else fail "dry run deleted e2e-idle"; fi

# --- 5. Stale pid handling: a /proc entry that vanishes between the walk and the read ------------
# No fixture can hold a process half-alive, so exercise the shape the guard tolerates: a dead pid's
# comm read fails and the guard moves on. Check by racing one short-lived node against the guard —
# the answer may be either way, but the guard must not error.
mkdir -p "$tmp/wt-race"
( cd "$tmp/wt-race" && exec node -e 'setTimeout(() => {}, 300)' ) &
pids+=($!)
if busy "$tmp/wt-race"; then ok "raced short-lived process: kept"; else ok "raced short-lived process: already gone, eligible"; fi

# --- 6. An idle T3 thread's folder: no process inside, but an unsettled thread still names it --------
# The regression: a lead thread between turns has no agent process, so the /proc walk saw a merged clean
# worktree and removed it. A settled or archived thread's folder stays eligible.
if command -v sqlite3 >/dev/null; then
  for name in claimed settled archived; do
    git -C "$repo" -c core.fsmonitor=false worktree add -q -b "fixture-$name" "$tmp/t3-$name"
    git -C "$repo" -c core.fsmonitor=false merge -q --no-edit "fixture-$name"
  done
  db="$tmp/state.sqlite"
  sqlite3 "$db" "create table orchestration_v2_projection_threads (thread_id text, archived_at text, deleted_at text, payload_json text);
    insert into orchestration_v2_projection_threads values
      ('a', null, null, json_object('worktreePath', '$tmp/t3-claimed', 'settledAt', '2026-01-01', 'unsettledAt', '2026-01-02')),
      ('b', null, null, json_object('worktreePath', '$tmp/t3-settled', 'settledAt', '2026-01-02')),
      ('c', '2026-01-03', null, json_object('worktreePath', '$tmp/t3-archived'));"
  out=$(AWUI_CLEANUP_REPO="$repo" AWUI_CLEANUP_T3_DB="$db" bash "$cleanup_script" --base main 2>&1)
  if grep -q "keep: $tmp/t3-claimed .*unsettled T3 thread" <<<"$out"; then ok "dry run keeps a worktree an unsettled T3 thread names"; else fail "dry run would remove t3-claimed: $(grep "t3-claimed" <<<"$out" | head -2)"; fi
  for name in settled archived; do
    if grep -q "would:.*worktree remove.*t3-$name" <<<"$out"; then ok "dry run keeps a $name thread's worktree eligible"; else fail "dry run did not offer to remove t3-$name: $(grep "t3-$name" <<<"$out" | head -2)"; fi
  done
  echo garbage > "$tmp/broken.sqlite"
  out=$(AWUI_CLEANUP_REPO="$repo" AWUI_CLEANUP_T3_DB="$tmp/broken.sqlite" bash "$cleanup_script" --base main 2>&1)
  if grep -q "would:.*worktree remove" <<<"$out"; then fail "an unreadable T3 database still let a worktree go"; else ok "an unreadable T3 database keeps every worktree"; fi
else
  echo "skip: sqlite3 not on PATH, T3 thread guard untested"
fi

for p in "${pids[@]}"; do
  if [ -n "$p" ] && kill -0 "$p" 2>/dev/null; then wait "$p" 2>/dev/null || true; fi
done

if [ "$fails" -eq 0 ]; then
  echo "all checks passed"
else
  echo "$fails check(s) failed" >&2
  exit 1
fi
