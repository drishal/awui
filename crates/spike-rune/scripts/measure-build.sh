#!/usr/bin/env bash
# Time a build and report the peak memory of its whole process tree.
#
# This box has no /usr/bin/time, and cargo's own VmHWM excludes the rustc
# children, so sample four times a second. `/proc/<pid>/task/<pid>/children` is
# empty on this kernel, so the tree is walked from PPid over every
# /proc/<pid>/status instead. The figure is a sampled peak, not an exact
# high-water mark.
set -u
out=${1:?usage: measure-build.sh <log> <command...>}
shift
start=$(date +%s.%N)
"$@" >"$out" 2>&1 &
root=$!
peak=0
while kill -0 "$root" 2>/dev/null; do
  # One awk pass over every status file: pid -> ppid, rss. `FNR==1` reads the pid from the
  # path; mawk has no ENDFILE, so this is the one portable way to do it in a single process.
  map=$(awk 'FNR==1 { n = split(FILENAME, a, "/"); pid = a[n-1] } /^PPid:/ { pp[pid] = $2 } /^VmRSS:/ { rs[pid] = $2 } END { for (p in pp) print p, pp[p], rs[p] }' /proc/[0-9]*/status 2>/dev/null)
  total=$(awk -v root="$root" '
    { ppid[$1] = $2; rss[$1] = $3 }
    END {
      keep[root] = 1
      # A process can appear before its parent in the pass; settle the tree with a
      # few rounds so order never matters.
      for (round = 0; round < 6; round++) {
        for (p in ppid) if (!(p in keep) && (ppid[p] in keep)) keep[p] = 1
      }
      for (p in keep) sum += rss[p]
      printf "%.0f\n", sum
    }' <<<"$map")
  [ "${total:-0}" -gt "$peak" ] && peak=$total
  sleep 0.25
done
wait "$root"
status=$?
end=$(date +%s.%N)
awk -v s="$start" -v e="$end" -v p="$peak" -v st="$status" 'BEGIN{
  printf "wall_seconds=%.1f peak_tree_rss_mib=%.0f exit=%d\n", e-s, p/1024, st
}'
exit "$status"
