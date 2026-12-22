#!/usr/bin/env bash
# M0-24: runs scripts/collect-metrics.sh against a simulated server (fake /proc, cgroups and engine).
set -euo pipefail
cd "$(dirname "$0")/../.."
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL $*" >&2; cat "$tmp/out.csv" "$tmp/err" >&2 || true; exit 1; }
P="$tmp/proc"; C="$tmp/cgroup"; mkdir -p "$P" "$C"

container() {  # container <id> <pid> <service> <cpu_usec> <throttled_usec> <nr_throttled>
  local cg="user.slice/docker-$1.scope"; mkdir -p "$P/$2" "$C/$cg"
  echo "0::/$cg" > "$P/$2/cgroup"
  printf 'usage_usec %s\nuser_usec 1\nsystem_usec 1\nnr_periods 100\nnr_throttled %s\nthrottled_usec %s\n' "$4" "$6" "$5" > "$C/$cg/cpu.stat"
  echo "70000 100000" > "$C/$cg/cpu.max"
  echo 400000000 > "$C/$cg/memory.current"; printf 'anon 1\nactive_file 5\ninactive_file 100000000\n' > "$C/$cg/memory.stat"
  echo 536870912 > "$C/$cg/memory.max"; printf 'low 0\noom 3\noom_kill 2\noom_group_kill 0\n' > "$C/$cg/memory.events"
  echo "$1 $2 $3" >> "$tmp/containers"
}
cat > "$tmp/docker" <<'S'
#!/usr/bin/env bash
set -euo pipefail
case "$1" in
  ps) case "$*" in *"label=com.docker.compose.project=vocuc"*) ;; *) echo "no project filter: $*" >&2; exit 9 ;; esac
      cut -d' ' -f1 "$FAKE/containers" ;;
  inspect) shift 3; for id; do grep "^$id " "$FAKE/containers" | cut -d' ' -f2,3 || { echo "No such object: $id" >&2; gone=1; }; done; exit "${gone:-0}" ;;
  *) echo "unexpected: $*" >&2; exit 9 ;;
esac
S
chmod +x "$tmp/docker"; : > "$tmp/containers"
container aaa 11 api 5000000 70000 9
container bbb 22 web 9000000 0 0
echo "max 100000" > "$C/user.slice/docker-bbb.scope/cpu.max"; echo max > "$C/user.slice/docker-bbb.scope/memory.max"
printf 'cpu  1000 200 300 90000 400 50 60 0 0 0\ncpu0 1 0 0 0 0 0 0 0 0 0\ncpu1 1 0 0 0 0 0 0 0 0 0\ncpu2 1 0 0 0 0 0 0 0 0 0\nintr 5\n' > "$P/stat"
printf 'MemTotal:       24000000 kB\nMemFree:         1000000 kB\nMemAvailable:   20000000 kB\n' > "$P/meminfo"

run() { FAKE="$tmp" VOCUC_DOCKER="$tmp/docker" VOCUC_PROC="$P" VOCUC_CGROUP="$C" METRICS_INTERVAL=1 \
  bash scripts/collect-metrics.sh "$1" "$tmp/out.csv" 2> "$tmp/err"; }
row() { awk -F, -v n="$1" '$2 == n' "$tmp/out.csv" | sed -n "$2p" | cut -d, -f2-; }

start="$(date +%s%3N)"
run 4 & pid=$!
sleep 1.6
# the web container is restarted: gone for a moment, then back with new counters and a new process
sed -i '/web$/d' "$tmp/containers"; rm -r "$P/22" "$C/user.slice/docker-bbb.scope"
sleep 1; container bbb 33 web 1000 0 0
wait "$pid" || fail "the collector failed"
took=$(( $(date +%s%3N) - start ))
[ "$took" -ge 3000 ] && [ "$took" -le 7000 ] || fail "ran $took ms instead of about 4 s"

[ "$(head -1 "$tmp/out.csv")" = "time_ms,name,cpu_usec,cpu_limit,memory_bytes,memory_limit,throttled_usec,nr_throttled,oom_kills" ] || fail "header"
[ "$(row api 1)" = "api,5000000,0.7,300000000,536870912,70000,9,2" ] || fail "api: $(row api 1)"
# user + nice + system + irq + softirq, in 1/100 s; without idle and iowait
[ "$(row host 1)" = "host,16100000,3,4096000000,24576000000,0,0,0" ] || fail "host: $(row host 1)"
[ "$(row web 1 | cut -d, -f1-3)" = "web,9000000,3" ] || fail "web without a limit: $(row web 1)"
[ "$(row web 1 | cut -d, -f5)" = 24576000000 ] || fail "web without a memory limit: $(row web 1)"
web_last="$(awk -F, '$2 == "web"' "$tmp/out.csv" | tail -1 | cut -d, -f3)"
[ "$web_last" = 1000 ] || fail "the restarted container was not found again"
hosts="$(awk -F, '$2 == "host"' "$tmp/out.csv" | wc -l)"; webs="$(awk -F, '$2 == "web"' "$tmp/out.csv" | wc -l)"
[ "$hosts" -ge 3 ] && [ "$hosts" -le 6 ] && [ "$webs" -lt "$hosts" ] || fail "rows: host $hosts, web $webs"
if awk -F, 'NF != 9' "$tmp/out.csv" | grep -q .; then fail "a row has not 9 columns"; fi
awk -F, -v s="$start" 'NR > 1 && ($1 < s - 1000 || $1 > s + 10000) { exit 1 }' "$tmp/out.csv" || fail "time_ms is not milliseconds since 1970"
if FAKE="$tmp" VOCUC_DOCKER="$tmp/docker" bash scripts/collect-metrics.sh > /dev/null 2>&1; then fail "ran without arguments"; fi
echo "collect metrics ok"
