#!/usr/bin/env bash
# Samples the kernel's CPU and memory counters of the project's containers and of the host (M0-24).
#   scripts/collect-metrics.sh <seconds> <out.csv>
set -euo pipefail
seconds="${1:?usage: collect-metrics.sh <seconds> <out.csv>}"; out="${2:?usage: collect-metrics.sh <seconds> <out.csv>}"
DOCKER="${VOCUC_DOCKER:-$HOME/vocuc/bin/vdocker}"; PROC="${VOCUC_PROC:-/proc}"; CGROUP="${VOCUC_CGROUP:-/sys/fs/cgroup}"
cores="$(grep -c '^cpu[0-9]' "$PROC/stat")"; hz="$(getconf CLK_TCK)"
value() { awk -v k="$2" '$1 == k { print $2 }' "$1"; }
total() { echo $(($(value "$PROC/meminfo" MemTotal:) * 1024)); }

host() {
  local cpu; cpu="$(awk -v hz="$hz" '$1 == "cpu" { printf "%.0f", ($2 + $3 + $4 + $7 + $8) * 1000000 / hz }' "$PROC/stat")"
  echo "$1,host,$cpu,$cores,$(($(total) - $(value "$PROC/meminfo" MemAvailable:) * 1024)),$(total),0,0,0"
}
container() {  # a container can disappear at any point: then it has no row
  local cg cpu max current cache limit throttled nr oom
  cg="$CGROUP$(cut -d: -f3 "$PROC/$2/cgroup")" || return 0
  cpu="$(value "$cg/cpu.stat" usage_usec)" && throttled="$(value "$cg/cpu.stat" throttled_usec)" \
    && nr="$(value "$cg/cpu.stat" nr_throttled)" && max="$(awk -v n="$cores" '{ print ($1 == "max" ? n : $1 / $2) }' "$cg/cpu.max")" \
    && current="$(cat "$cg/memory.current")" && cache="$(value "$cg/memory.stat" inactive_file)" \
    && limit="$(cat "$cg/memory.max")" && oom="$(value "$cg/memory.events" oom_kill)" || return 0
  [ "$limit" != max ] || limit="$(total)"
  echo "$1,$3,$cpu,$max,$((current - cache)),$limit,$throttled,$nr,$oom"
}

echo "time_ms,name,cpu_usec,cpu_limit,memory_bytes,memory_limit,throttled_usec,nr_throttled,oom_kills" > "$out"
end=$((SECONDS + seconds))
while [ "$SECONDS" -lt "$end" ]; do
  now="$(date +%s%3N)"
  ids="$("$DOCKER" ps -q --filter label=com.docker.compose.project=vocuc)" || ids=""
  {
    host "$now"
    # shellcheck disable=SC2086  # one argument per id
    [ -z "$ids" ] || { "$DOCKER" inspect -f '{{.State.Pid}} {{index .Config.Labels "com.docker.compose.service"}}' $ids 2> /dev/null || true; } \
      | while read -r pid name; do container "$now" "$pid" "$name" 2> /dev/null; done
  } >> "$out"
  sleep "${METRICS_INTERVAL:-5}"
done
