#!/usr/bin/env bash
# M0-22: runs the deploy agent's scripts for real against a simulated Docker engine and a throwaway HOME.
# shellcheck disable=SC2012,SC2015,SC2016  # our own file names; `fail` ends the script; the fake commands expand their variables themselves
set -euo pipefail
cd "$(dirname "$0")/../.."
agent="$PWD/deploy/agent"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
API=ghcr.io/tengat232-hue/vocuc-api; WEB=ghcr.io/tengat232-hue/vocuc-web
name=start

fail() { echo "FAIL $name: $*" >&2; { echo "-- output"; cat "$tmp/out"; echo "-- engine calls"; cat "$FAKE/calls"; } >&2 || true; exit 1; }
ok() { echo "ok   $name"; }

# ---- the simulated engine ----------------------------------------------------------------------
# $FAKE/tag-api, tag-web   what the tag `main` points to: "<digest> <revision>"
# $FAKE/running            "<service> <image>" per running container
# $FAKE/schema             number of migrations in the database; an image knows the number in $FAKE/knows-<digest>
# $FAKE/fail               one failing step per line; $FAKE/calls records what changed something
cat > "$tmp/vdocker" <<'S'
#!/usr/bin/env bash
set -euo pipefail
note() { echo "$*" >> "$FAKE/calls"; }
failing() { grep -qxF -- "$1" "$FAKE/fail"; }
digest_of() { sed 's/.*@sha256://' <<< "$1"; }
revision_of() { grep -hE "^$(digest_of "$1") " "$FAKE"/tag-* "$FAKE/old-tags" | head -1 | cut -d' ' -f2; }
resolve() {  # tag or digest -> repo@sha256:digest
  case "$1" in *@sha256:*) echo "$1" ;; *vocuc-api:*) echo "${1%:*}@sha256:$(cut -d' ' -f1 "$FAKE/tag-api")" ;;
    *vocuc-web:*) echo "${1%:*}@sha256:$(cut -d' ' -f1 "$FAKE/tag-web")" ;; *) echo "unknown image $1" >&2; exit 1 ;; esac
}
case "$1" in
  info) case "$*" in *cpu=*) echo "[$(cat "$FAKE/security")] cpu=$(cat "$FAKE/cpu")" ;; *) echo "[$(cat "$FAKE/security")]" ;; esac; exit ;;
  pull) shift; for a; do case "$a" in -*) ;; *) if failing "pull $(sed -E 's/.*vocuc-([a-z]+).*/\1/' <<< "$a")"; then exit 1; fi ;; esac; done; exit ;;
  image)
    [ "$2" = prune ] && exit
    [ "$2" = inspect ] || { echo "unexpected: $*" >&2; exit 9; }
    image="${*: -1}"; case "$image" in *vocuc-*) ;; *) for a; do case "$a" in *vocuc-*) image="$a" ;; esac; done ;; esac
    full="$(resolve "$image")"
    case "$*" in *RepoDigests*) echo "$full" ;; *revision*) revision_of "$full" ;; *) echo "unexpected: $*" >&2; exit 9 ;; esac; exit ;;
  compose) shift ;;
  *) echo "unexpected: $*" >&2; exit 9 ;;
esac

# docker compose: values come from the env files only, the last file wins
api=""; web=""; files=0
while [ $# -gt 0 ]; do case "$1" in
  --env-file|--env-file=*)
    if [ "$1" = --env-file ]; then f="$2"; shift; else f="${1#*=}"; fi; files=$((files+1))
    [ -r "$f" ] || { echo "no env file $f" >&2; exit 1; }
    v="$(sed -n 's/^VOCUC_API_IMAGE=//p' "$f" | tail -1)"; [ -z "$v" ] || api="$v"
    v="$(sed -n 's/^VOCUC_WEB_IMAGE=//p' "$f" | tail -1)"; [ -z "$v" ] || web="$v"
    ! grep -q '^VOCUC_APP_PASSWORD=.' "$f" || secrets=yes; shift ;;
  -f|--file|--profile|-p|--project-name|--project-directory|--progress|--ansi) shift 2 ;;
  -*) shift ;;
  *) break ;; esac; done
[ "${secrets:-}" = yes ] || { echo "required variable VOCUC_APP_PASSWORD is missing" >&2; exit 1; }
cmd="$1"; shift
short() { digest_of "$1"; }
case "$cmd" in
  ps)
    want=""; services_only=no; prev=""
    for a; do case "$a" in --services) services_only=yes ;; -*) ;; running) ;; *) [ "$prev" = --format ] || want="$a" ;; esac; prev="$a"; done
    while read -r svc image; do [ -z "$want" ] || [ "$want" = "$svc" ] || continue
      if [ $services_only = yes ]; then echo "$svc"; else echo "cid-$svc"; fi; done < "$FAKE/running" ;;
  up)
    services=""; while [ $# -gt 0 ]; do case "$1" in --wait-timeout|--timeout|-t|--pull) shift 2 ;; -*) shift ;; *) services="$services $1"; shift ;; esac; done
    [ -n "$services" ] || services=" postgres api worker web"
    [ -n "$api" ] && [ -n "$web" ] || { echo "required variable VOCUC_*_IMAGE is missing" >&2; exit 1; }
    for svc in $services; do
      case $svc in postgres) image=postgres ;; web) image="$web" ;; *) image="$api" ;; esac
      grep -qxF "$svc $image" "$FAKE/running" || note "up $svc $(short "$image")"
      sed -i "/^$svc /d" "$FAKE/running"; echo "$svc $image" >> "$FAKE/running"
      if failing "kill $svc $(short "$image")"; then kill -9 "$PPID"; exit 1; fi
      if failing "up $svc" || failing "up $svc $(short "$image")"; then exit 1; fi
    done ;;
  run)
    svc=""; while [ $# -gt 0 ]; do case "$1" in -*) shift ;; *) svc="$1"; shift; break ;; esac; done
    [ "$svc" = migrate ] || { echo "unexpected: run $svc" >&2; exit 9; }
    grep -q '^postgres ' "$FAKE/running" || { echo "check failed: database unreachable" >&2; exit 1; }
    knows="$(cat "$FAKE/knows-$(short "$api")")"; mode="${1:-migrate}"; [ "$mode" != vocuc ] || mode="$2"
    case "$mode" in
      check) if failing check; then echo "check failed: database unreachable" >&2; exit 1; fi
             [ "$(cat "$FAKE/schema")" -ge "$knows" ] || { echo "check failed: pending migrations" >&2; exit 1; }; echo "check ok" ;;
      migrate) note "migrate $(short "$api")"; if failing migrate; then exit 1; fi; echo "$knows" > "$FAKE/schema" ;;
      *) echo "unexpected: run migrate $*" >&2; exit 9 ;;
    esac ;;
  exec)
    [ "$(tr ' ' '\n' <<< "$*" | grep -cx postgres)" -ge 1 ] || { echo "unexpected: exec $*" >&2; exit 9; }
    case "$*" in
      *pg_dump*) note dump; echo "PGDMP schema $(cat "$FAKE/schema")"; if failing dump; then exit 1; fi; if ! failing "dump truncated"; then echo END; fi ;;
      *pg_restore*) input="$(cat)"; [ "$(tail -1 <<< "$input")" = END ] || { echo "pg_restore: error: could not read" >&2; exit 1; }; echo "; Archive" ;;
      *pg_database_size*) echo 1000000000 ;;
      *) echo "unexpected: exec $*" >&2; exit 9 ;;
    esac ;;
  *) echo "unexpected: compose $cmd $*" >&2; exit 9 ;;
esac
S
mkdir "$tmp/bin" "$tmp/rootbin"
{
printf '#!/bin/sh\necho "$*" >> "$FAKE/systemctl"\n' > "$tmp/bin/systemctl"
printf '#!/bin/sh\ncat "$FAKE/linger"\n' > "$tmp/bin/loginctl"
printf '#!/bin/sh\n[ "$1" = -u ] && echo 0 || echo root\n' > "$tmp/rootbin/id"
}
cat > "$tmp/bin/df" <<'S'
#!/usr/bin/env bash
# understands `df --output=avail [-B1] PATH` and `df -P [-k|-B1] PATH`
avail="$(cat "$FAKE/avail")"; case "$*" in *-B1*|*--block-size=1*) unit=1 ;; *) unit=1024 ;; esac
case "$*" in *--output=avail*) echo Avail; echo $((avail / unit)) ;;
  *) echo "Filesystem blocks Used Available Capacity Mounted on"; echo "/dev/fake $((2 * avail / unit)) 0 $((avail / unit)) 50% /" ;; esac
S
cat > "$tmp/bin/curl" <<'S'
#!/usr/bin/env bash
for a; do case "$a" in http*) url="$a" ;; esac; done
echo "${url#http://}" >> "$FAKE/warmed"
if grep -qx warm "$FAKE/fail"; then exit 22; fi
case "$url" in */truyen/*) echo story ;; *) for i in $(seq 1 30); do printf '<a href="/truyen/s%s">a</a><a href="/truyen/s%s/chuong-1">b</a>' "$i" "$i"; done ;; esac
S
chmod +x "$tmp/vdocker" "$tmp"/bin/* "$tmp"/rootbin/*
export PATH="$tmp/bin:$PATH"

reset() {  # a new user with a healthy rootless engine
  name="$1"; export HOME="$tmp/home-$1" FAKE="$tmp/fake-$1" XDG_RUNTIME_DIR="$tmp/run-$1"
  P="$HOME/vocuc/prod"
  mkdir -p "$HOME" "$FAKE" "$XDG_RUNTIME_DIR"; : > "$tmp/out"
  echo "name=seccomp,profile=builtin name=rootless" > "$FAKE/security"
  echo true > "$FAKE/cpu"; echo yes > "$FAKE/linger"; echo 100000000000 > "$FAKE/avail"; echo 0 > "$FAKE/schema"
  local f; for f in running fail calls systemctl warmed old-tags; do : > "$FAKE/$f"; done
}
install_agent() { VOCUC_VDOCKER="$tmp/vdocker" bash "$agent/install.sh" "$@" > "$tmp/out" 2>&1; }
installed() {
  install_agent || fail "install failed"
  cp "$tmp/vdocker" "$HOME/vocuc/bin/vdocker"
  printf 'IMAGE_api=%s:main\nIMAGE_web=%s:main\nWAIT_TIMEOUT=5\nKEEP_DUMPS=3\n' "$API" "$WEB" > "$P/agent.conf"
  (umask 077; printf 'VOCUC_APP_PASSWORD=s3cret-app\nVOCUC_PG_SUPERUSER_PASSWORD=s3cret-root\nWEB_PORT=3999\n' > "$P/.env")
}
publish() {  # publish <release> <migrations it knows>: api and web of one commit
  cat "$FAKE"/tag-* >> "$FAKE/old-tags" 2>/dev/null || true
  echo "api$1 rev$1" > "$FAKE/tag-api"; echo "web$1 rev$1" > "$FAKE/tag-web"; echo "$2" > "$FAKE/knows-api$1"
}
deploy() { : > "$FAKE/calls"; bash "$HOME/vocuc/bin/vocuc-deploy" "$@" > "$tmp/out" 2>&1; }
deployed() { deploy "$@" || fail "vocuc-deploy $* failed"; }
refused() { if deploy "$@"; then fail "vocuc-deploy $* exited 0"; fi; }
calls() { [ "$(paste -sd, "$FAKE/calls")" = "$1" ] || fail "expected the calls: $1"; }
pinned() { [ "$(grep -E '^VOCUC_(API|WEB)_IMAGE=' "$P/state.env" | sort | cut -d: -f2 | paste -sd,)" = "api$1,web$1" ] || fail "state.env does not pin release $1: $(cat "$P/state.env")"; }
runs() { [ "$(sort "$FAKE/running" | sed 's/ .*:/ /' | paste -sd,)" = "api api$1,postgres postgres,web web$1,worker api$1" ] || fail "not running release $1: $(cat "$FAKE/running")"; }
breaks() { printf '%s\n' "$@" > "$FAKE/fail"; }
releases() { awk '{print $2}' "$P/history" | paste -sd,; }

# ---- installation ------------------------------------------------------------------------------
reset every_script_refuses_root
installed; publish 1 1
for s in install.sh uninstall.sh vocuc-deploy.sh vdocker; do
  if PATH="$tmp/rootbin:$PATH" VOCUC_VDOCKER="$tmp/vdocker" bash "$agent/$s" > "$tmp/out" 2>&1; then fail "$s ran as root"; fi
  grep -q "not run as root" "$tmp/out" || fail "$s failed for another reason"
done
calls ""
[ -f "$HOME/vocuc/bin/vocuc-deploy" ] || fail "uninstall removed files as root"
ok

reset install_checks_before_changing_anything
for case in security:name=seccomp cpu:false linger:no; do
  f="${case%%:*}"; good="$(cat "$FAKE/$f")"; echo "${case#*:}" > "$FAKE/$f"
  if install_agent; then fail "installed although $case"; fi
  [ -z "$(ls -A "$HOME")" ] || fail "changed the home folder although $case"
  echo "$good" > "$FAKE/$f"
done
ok

reset install_is_private_and_manual
install_agent || fail "install failed"
[ "$(stat -c %a "$HOME/vocuc" "$P" "$P/agent.conf" "$P/compose.yml" | paste -sd' ')" = "700 700 600 600" ] || fail "wrong modes"
if grep -q -- '--user enable' "$FAKE/systemctl"; then fail "the timer was enabled"; fi
if grep -qv '^--user' "$FAKE/systemctl"; then fail "a system unit was touched"; fi
cmp -s deploy/compose.yml "$P/compose.yml" || fail "not the compose file of M0-20"
diff -r deploy/postgres "$P/postgres" > /dev/null || fail "deploy/postgres is not installed"
grep -qE '^IMAGE_api=.*/vocuc-api:main$' "$P/agent.conf" && grep -qE '^IMAGE_web=.*/vocuc-web:main$' "$P/agent.conf" || fail "agent.conf does not name both images"
installed; sed -i 's/^WAIT_TIMEOUT=.*/WAIT_TIMEOUT=77/' "$P/agent.conf"; before="$(cat "$P/.env")"
install_agent || fail "update failed"
grep -q '^WAIT_TIMEOUT=77$' "$P/agent.conf" || fail "an update overwrote agent.conf"
[ "$(cat "$P/.env")" = "$before" ] || fail "an update changed .env"
install_agent --auto || fail "install --auto failed"
grep -qx -- '--user enable --now vocuc-deploy.timer' "$FAKE/systemctl" || fail "--auto did not enable the timer"
ok

reset refuses_root_engine
installed; publish 1 1; echo "name=seccomp" > "$FAKE/security"; refused; calls ""
ok

reset needs_a_private_env_file
installed; publish 1 1; chmod 644 "$P/.env"; refused; calls ""
rm "$P/.env"; refused; calls ""
ok

# ---- a release ---------------------------------------------------------------------------------
reset first_release_in_order
installed; publish 1 2; deployed
calls "up postgres postgres,dump,migrate api1,up api api1,up worker api1,up web web1"
pinned 1; runs 1; [ "$(releases)" = rev1 ] || fail "history: $(cat "$P/history")"
grep -qE '^[0-9]{4}-?[0-9]{2}-?[0-9]{2}T[0-9:]+Z rev1 [^ ]*sha256:api1 [^ ]*sha256:web1$' "$P/history" || fail "history line: $(cat "$P/history")"
[ "$(stat -c %a "$P/state.env")" = 600 ] || fail "state.env is readable by others"
ok

reset same_release_changes_nothing
installed; publish 1 1; deployed; cp "$P/state.env" "$tmp/state"; lines="$(wc -l < "$P/deploy.log")"; : > "$FAKE/warmed"
deployed; calls ""; [ ! -s "$FAKE/warmed" ] || fail "warmed again"
cmp -s "$tmp/state" "$P/state.env" && [ "$(releases)" = rev1 ] && [ "$(wc -l < "$P/deploy.log")" = "$lines" ] || fail "something was written"
sed -i '/^worker /d' "$FAKE/running"; deployed; calls "up worker api1"; runs 1
ok

reset half_published_release_waits
installed; publish 1 1; deployed; publish 2 2; echo "web1 rev1" > "$FAKE/tag-web"
deployed; calls ""; pinned 1; runs 1
publish 2 2; breaks "pull api"; deployed; calls ""; breaks "pull web"; deployed; calls ""
breaks ""; deployed; pinned 2; runs 2
ok

reset migrates_only_when_needed
installed; publish 1 1; deployed; publish 2 1; deployed
calls "up api api2,up worker api2,up web web2"; pinned 2; runs 2; [ "$(releases)" = rev1,rev2 ] || fail "history: $(releases)"
ok

reset dumps_are_private_checked_and_few
installed; for i in 1 2 3 4 5; do publish $i $i; deployed; sleep 1.1; done
[ "$(ls "$P/dumps" | wc -l)" = 3 ] || fail "kept: $(ls "$P/dumps")"
[ "$(stat -c %a "$P"/dumps/* | sort -u)" = 600 ] || fail "a dump is readable by others"
ls "$P/dumps" | sort | tail -1 | grep -qE '^[0-9TZ:-]+-rev5\.dump$' || fail "names: $(ls "$P/dumps")"
grep -q 'schema 4' "$P"/dumps/*rev5.dump || fail "the newest dump is not from before the migration"
ok

reset nothing_changes_without_a_good_dump
installed; publish 1 1; deployed; publish 2 2
for problem in dump "dump truncated"; do
  breaks "$problem"; refused; calls dump; pinned 1; runs 1; [ "$(cat "$FAKE/schema")" = 1 ] || fail "migrated"
done
breaks ""; echo 5900000000 > "$FAKE/avail"; refused; calls ""; runs 1
[ "$(ls "$P/dumps" | wc -l)" = 1 ] || fail "a broken dump was kept: $(ls "$P/dumps")"
echo 6200000000 > "$FAKE/avail"; deployed; pinned 2; runs 2
ok

reset a_failed_check_is_not_a_migration
installed; publish 1 1; deployed; publish 2 2; breaks check; refused; calls ""; pinned 1; runs 1
breaks ""; deployed; pinned 2
ok

reset failed_migration_keeps_the_old_release_running
installed; publish 1 1; deployed; publish 2 2; breaks migrate; refused
calls "dump,migrate api2"; pinned 1; runs 1
breaks ""; deployed; calls ""; pinned 1
ok

reset unhealthy_release_goes_back_completely
for svc in "api api2" "worker api2" "web web2"; do
  reset "unhealthy_${svc%% *}"
  installed; publish 1 1; deployed; publish 2 1; breaks "up $svc"; refused; pinned 1; runs 1
  if [ "$svc" != "web web2" ] && grep -q 'web2' "$FAKE/calls"; then fail "web was replaced before the API was healthy"; fi
  [ "$(releases)" = rev1 ] || fail "history: $(releases)"
  breaks ""; deployed; calls ""; runs 1
  publish 3 1; deployed; pinned 3; runs 3
done
name=unhealthy_release_goes_back_completely; ok

reset a_failed_return_is_reported
installed; publish 1 1; deployed; publish 2 1; breaks "up web"; refused; pinned 1
grep -qi "manual action" "$P/deploy.log" || fail "the log does not ask for help"
ok

reset killed_agent_never_pins_an_unproven_release
for at in "api api2" "web web2"; do
  reset "killed_${at%% *}"
  installed; publish 1 1; deployed; publish 2 2; breaks "kill $at"
  refused; pinned 1; [ "$(releases)" = rev1 ] || fail "history: $(releases)"
  breaks ""; deployed; pinned 2; runs 2; [ "$(releases)" = rev1,rev2 ] || fail "history: $(releases)"
done
name=killed_agent_never_pins_an_unproven_release; ok

reset changed_configuration_is_applied
installed; publish 1 1; deployed; : > "$FAKE/running"; echo "postgres postgres" > "$FAKE/running"
sed 's/^WEB_PORT=.*/WEB_PORT=4001/' "$P/.env" > "$tmp/env"; cat "$tmp/env" > "$P/.env"; : > "$FAKE/warmed"
deployed; runs 1; grep -q ':4001/' "$FAKE/warmed" || fail "the new .env is not used"
: > "$FAKE/warmed"; echo "# changed" >> "$P/compose.yml"; deployed; [ -s "$FAKE/warmed" ] || fail "the new compose.yml was ignored"
: > "$FAKE/warmed"; deployed; [ ! -s "$FAKE/warmed" ] || fail "applied twice"
ok

reset warms_home_and_twenty_stories
installed; publish 1 1; deployed
grep -qE '^(127\.0\.0\.1|localhost):3999/$' "$FAKE/warmed" || fail "home page: $(cat "$FAKE/warmed")"
[ "$(grep -cE ':3999/truyen/s[0-9]+$' "$FAKE/warmed")" = 20 ] && [ "$(sort -u "$FAKE/warmed" | wc -l)" = 21 ] || fail "warmed: $(cat "$FAKE/warmed")"
publish 2 1; breaks warm; deployed; pinned 2
ok

# ---- going back --------------------------------------------------------------------------------
reset rollback_goes_back_one_release
installed; for i in 1 2 3; do publish $i $i; deployed; done
deployed --rollback; calls "up api api2,up worker api2,up web web2"; pinned 2; runs 2
[ "$(cat "$FAKE/schema")" = 3 ] || fail "the database was changed"
deployed; calls ""; pinned 2
deployed --rollback; pinned 1; runs 1; [ "$(releases)" = rev1,rev2,rev3,rev2,rev1 ] || fail "history: $(releases)"
refused --rollback; calls ""; pinned 1; runs 1
publish 4 3; deployed; pinned 4; runs 4
ok

reset rollback_needs_an_earlier_release
installed; publish 1 1; refused --rollback; calls ""; deployed; refused --rollback; calls ""; pinned 1; runs 1
deployed; calls ""; publish 2 1; deployed; pinned 2
ok

reset failed_rollback_keeps_the_current_release
installed; for i in 1 2; do publish $i 1; deployed; done
breaks "up web web1"; refused --rollback; pinned 2; runs 2
ok

reset one_at_a_time
installed; publish 1 1; deployed; publish 2 1; deployed; publish 3 1
sed -i 's/^WAIT_TIMEOUT=.*/WAIT_TIMEOUT=6/' "$P/agent.conf"
mkfifo "$tmp/hold"; cp "$HOME/vocuc/bin/vdocker" "$tmp/plain"
printf '#!/usr/bin/env bash\ncase "$*" in pull*) echo started > "$FAKE/started"; read -r _ < %q ;; esac\nexec %q "$@"\n' "$tmp/hold" "$tmp/plain" > "$HOME/vocuc/bin/vdocker"
bash "$HOME/vocuc/bin/vocuc-deploy" > "$tmp/first" 2>&1 & first=$!
for _ in $(seq 100); do [ -s "$FAKE/started" ] && break; sleep 0.05; done
cp "$tmp/plain" "$HOME/vocuc/bin/vdocker.new"; mv "$HOME/vocuc/bin/vdocker.new" "$HOME/vocuc/bin/vdocker"; chmod +x "$HOME/vocuc/bin/vdocker"
deployed; calls ""; refused --rollback; calls ""; pinned 2
echo go > "$tmp/hold"; wait "$first" || fail "the first deploy failed: $(cat "$tmp/first")"
pinned 3; runs 3
ok

reset secrets_stay_out_of_the_log
installed; publish 1 1; deployed; publish 2 2; breaks "up web web2"; refused; breaks ""; deploy --rollback || true
if grep -rq 's3cret' "$P/deploy.log" "$tmp/out" "$P/history" "$P/state.env"; then fail "a secret was written"; fi
ok

echo "deploy agent ok"
