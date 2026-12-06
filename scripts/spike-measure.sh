#!/usr/bin/env bash
# Total process-tree resource measurement for a spike. PSS comes from
# /proc/<pid>/smaps_rollup (shared pages counted once), RSS from VmRSS, and CPU
# from utime+stime deltas in /proc/<pid>/stat. The tree includes helpers and
# sidecars, so a running Chromium is counted and reported explicitly.
set -euo pipefail

PID=""
CMD=""
SECONDS_TO_SAMPLE=30
LABEL=""
while (($#)); do
  case "$1" in
    --cmd) CMD="${2:?--cmd needs a quoted command}"; shift 2 ;;
    --seconds) SECONDS_TO_SAMPLE="${2:?--seconds needs a number}"; shift 2 ;;
    --label) LABEL="${2:?--label needs a name}"; shift 2 ;;
    --*) printf 'unknown option: %s\n' "$1" >&2; exit 2 ;;
    *) PID="${1:?give a pid or --cmd}"; shift ;;
  esac
done
if [[ -z "$PID" && -z "$CMD" ]]; then printf 'usage: spike-measure.sh <pid|--cmd "..."> [--seconds N] [--label X]\n' >&2; exit 2; fi
if [[ -n "$CMD" ]]; then
  bash -c "$CMD" >/dev/null 2>&1 &
  PID=$!
fi
[[ -d "/proc/$PID" ]] || { printf 'no such process: %s\n' "$PID" >&2; exit 2; }

WORK=$(mktemp -d)
cleanup() {
  if [[ -n "$CMD" ]]; then
    for p in $({ printf '%s\n' "$PID"; children_of "$PID"; } 2>/dev/null | sort -nu); do kill -TERM "$p" 2>/dev/null || true; done
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

children_of() {
  local parent="$1" child
  declare -A parents=()
  local stat pid rest state ppid
  # One pass over /proc with bash builtins: spawning awk per process would take
  # seconds and would stretch the one-second sampling interval.
  for stat in /proc/[0-9]*/stat; do
    [[ -r "$stat" ]] || continue
    pid="${stat#/proc/}"; pid="${pid%/stat}"
    IFS= read -r rest <"$stat" || continue
    rest="${rest##*) }"
    read -r state ppid _ <<<"$rest"
    parents[$pid]="$ppid"
  done
  for child in "${!parents[@]}"; do
    if [[ "${parents[$child]}" == "$parent" ]]; then
      printf '%s\n' "$child"
      children_of "$child"
    fi
  done
}

ticks_of() { awk 'BEGIN { RS=")" } NR==2 { n=split($0,a," "); print a[12]+a[13] }' "/proc/$1/stat" 2>/dev/null || echo 0; }
pss_of() { awk '/^Pss:/ {print $2; exit}' "/proc/$1/smaps_rollup" 2>/dev/null || echo 0; }
rss_of() { awk '/^Rss:/ {print $2; exit}' "/proc/$1/smaps_rollup" 2>/dev/null || awk '/^VmRSS:/ {print $2; exit}' "/proc/$1/status" 2>/dev/null || echo 0; }

HZ=$(getconf CLK_TCK)
START_MS=$(date +%s%3N)
for ((i=1; i<=SECONDS_TO_SAMPLE; i++)); do
  SAMPLE_START_MS=$(date +%s%3N)
  mapfile -t PIDS < <({ printf '%s\n' "$PID"; children_of "$PID"; } | sort -nu)
  for p in "${PIDS[@]}"; do
    printf '%s\t%s\t%s\t%s\t%s\n' "$i" "$p" "$(pss_of "$p")" "$(rss_of "$p")" "$(ticks_of "$p")" >>"$WORK/samples"
  done
  if ((i < SECONDS_TO_SAMPLE)); then
    SAMPLE_END_MS=$(date +%s%3N)
    REMAINING=$((1000 - SAMPLE_END_MS + SAMPLE_START_MS))
    if ((REMAINING > 0)); then sleep "$(awk -v ms="$REMAINING" 'BEGIN {printf "%.3f", ms/1000}')"; fi
  fi
done
END_MS=$(date +%s%3N)
ELAPSED=$(awk -v a="$START_MS" -v b="$END_MS" 'BEGIN { d=(b-a)/1000; print (d > 0 ? d : 1) }')


# One row per process: last PSS/RSS, peak PSS, average CPU over the window.
# One row per process: last PSS/RSS, peak PSS, average CPU over the window.
awk -F '\t' -v hz="$HZ" -v elapsed="$ELAPSED" '
  $1 == 1 { base[$2] = $5 }
  { pss[$2] = $3; rss[$2] = $4; ticks[$2] = $5; if ($3 > peak[$2]) peak[$2] = $3; sum[$2] += $3; count[$2]++; seen[$2] = 1 }
  END {
    for (p in seen) printf "%s\t%d\t%d\t%d\t%.2f\t%.0f\n", p, pss[p], rss[p], peak[p], (ticks[p] - base[p]) * 100 / hz / elapsed, sum[p] / count[p]
  }
' "$WORK/samples" | sort -t $'\t' -k1,1n >"$WORK/per-process"

: >"$WORK/processes.jsonl"
TOTAL_PSS=0; TOTAL_RSS=0; TOTAL_CPU=0; PEAK_TOTAL=0
while IFS=$'\t' read -r p pss rss peak cpu mean; do
  [[ "$p" =~ ^[0-9]+$ ]] || continue
  if [[ -r "/proc/$p/cmdline" ]]; then cmdline=$(tr '\0' ' ' <"/proc/$p/cmdline" 2>/dev/null || true); else cmdline=""; fi
  if [[ -n "$cmdline" ]]; then cmdline="${cmdline:0:500}"; else cmdline="[exited]"; fi
  jq -nc --argjson pid "$p" --argjson pss_kb "$pss" --argjson rss_kb "$rss" --argjson peak_pss_kb "$peak" --argjson cpu_percent "$cpu" --argjson mean_pss_kb "$mean" --arg cmdline "${cmdline:0:500}" '{pid:$pid,pss_kb:$pss_kb,rss_kb:$rss_kb,peak_pss_kb:$peak_pss_kb,mean_pss_kb:$mean_pss_kb,cpu_percent:$cpu_percent,cmdline:$cmdline}' >>"$WORK/processes.jsonl"
  TOTAL_PSS=$((TOTAL_PSS + pss)); TOTAL_RSS=$((TOTAL_RSS + rss))
  TOTAL_CPU=$(awk -v a="$TOTAL_CPU" -v b="$cpu" 'BEGIN { printf "%.2f", a+b }')
done <"$WORK/per-process"

PEAK_TOTAL=$(awk -F '\t' '{s[$1]+=$3} END {for (k in s) if (s[k]>m) m=s[k]; print m+0}' "$WORK/samples")
CHROMIUM=false
for dir in /proc/[0-9]*; do
  comm=$(cat "$dir/comm" 2>/dev/null || true)
  if [[ "$comm" =~ ^(chrome|chromium|headless_shell|chrome-headless-shell)$ ]]; then CHROMIUM=true; break; fi
done
ROOT_CMD=""
if [[ -r "/proc/$PID/cmdline" ]]; then ROOT_CMD=$(tr '\0' ' ' <"/proc/$PID/cmdline" 2>/dev/null || true); fi

jq -n \
  --arg label "$LABEL" --argjson pid "$PID" --arg root_cmd "${ROOT_CMD:0:500}" \
  --argjson seconds "$SECONDS_TO_SAMPLE" --argjson elapsed "$ELAPSED" --argjson sample_count "$SECONDS_TO_SAMPLE" \
  --argjson total_pss_kb "$TOTAL_PSS" --argjson total_rss_kb "$TOTAL_RSS" --argjson peak_total_pss_kb "$PEAK_TOTAL" \
  --argjson cpu_percent "$TOTAL_CPU" --argjson chromium_running "$CHROMIUM" --slurpfile processes "$WORK/processes.jsonl" \
  '{label:$label,pid:$pid,root_cmd:$root_cmd,seconds:$seconds,elapsed:$elapsed,samples:$sample_count,
    total_pss_kb:$total_pss_kb,total_rss_kb:$total_rss_kb,peak_total_pss_kb:$peak_total_pss_kb,
    cpu_percent:$cpu_percent,chromium_running:$chromium_running,processes:$processes}'
