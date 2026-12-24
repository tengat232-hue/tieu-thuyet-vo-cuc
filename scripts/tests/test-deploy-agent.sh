#!/usr/bin/env bash
# M0-22: runs the deploy agent's scripts for real against a simulated Docker engine and a throwaway HOME.
# shellcheck disable=SC2012,SC2015,SC2016  # our own file names; `fail` ends the script; the fake commands expand their variables themselves
set -euo pipefail
cd "$(dirname "$0")/../.."
agent="$PWD/deploy/agent"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
API=ghcr.io/tengat232-hue/vocuc-api; WEB=ghcr.io/tengat232-hue/vocuc-web
REPO_URL=https://github.com/tengat232-hue/tieu-thuyet-vo-cuc
name=start

fail() { echo "FAIL $name: $*" >&2; { echo "-- output"; cat "$tmp/out"; echo "-- engine calls"; cat "$FAKE/calls"; } >&2 || true; exit 1; }
ok() { echo "ok   $name"; }

# ---- the simulated engine ----------------------------------------------------------------------
# $FAKE/tag-api, tag-web   what the tag `main` points to: "<digest> <revision>"
# $FAKE/running            "<service> <image>" per running container
# $FAKE/schema             number of migrations in the database; an image knows the number in $FAKE/knows-<digest>
# $FAKE/config             "<service> <checksum>": the configuration each container was started with
# $FAKE/password           the password the database accepts for VOCUC_APP_PASSWORD
# $FAKE/images             "<repository> <digest> <tag> <hours since it was built>" per local image
# $FAKE/fail               one failing step per line ("hang …": it never ends); $FAKE/calls records what changed something
# $FAKE/attestations       "<digest> issuer=… identity=… repository=… ref=… type=…": what the registry holds; $FAKE/verified: what was proven
# $FAKE/unverified         images that ran without proof
# $FAKE/kill_at            the agent is killed at this step (engine calls and file commands are counted in $FAKE/steps)
# A configuration can be broken for one service, or for one image of it: in .env with the value
# VOCUC_PUBLIC_ORIGIN=broken-<service>, in compose.yml with the line "# broken <service> [<digest>]".
cat > "$tmp/vdocker" <<'S'
#!/usr/bin/env bash
set -euo pipefail
note() { echo "$*" >> "$FAKE/calls"; }
failing() { if grep -qxF -- "hang $1" "$FAKE/fail"; then exec sleep 60; fi; grep -qxF -- "$1" "$FAKE/fail"; }
kill_agent() { kill -9 "$(cat "$FAKE/pid")"; exit 137; }   # not $PPID: that can be `timeout`
. "${FAKE%/*}/step"
digest_of() { sed 's/.*@sha256://' <<< "$1"; }
revision_of() { grep -hE "^$(digest_of "$1") " "$FAKE"/tag-* "$FAKE/old-tags" | head -1 | cut -d' ' -f2; }
local_image() { awk -v r="${1%@*}" -v d="$(digest_of "$1")" '$1 == r && $2 == d { found = 1 } END { exit !found }' "$FAKE/images"; }
resolve() {  # tag or digest of a local image -> repo@sha256:digest
  local full="$1"
  case "$1" in *@sha256:*) ;; *) full="${1%:*}@sha256:$(awk -v r="${1%:*}" -v t="${1##*:}" '$1 == r && $3 == t { print $2 }' "$FAKE/images")" ;; esac
  local_image "$full" || { echo "No such image: $1" >&2; exit 1; }; echo "$full"
}
fetch() {  # fetch REPO@sha256:DIGEST TAG: from the registry
  if failing network; then echo "dial tcp: network is unreachable" >&2; exit 1; fi
  local repo="${1%@*}" digest; digest="$(digest_of "$1")"
  [ "$2" = "<none>" ] || awk -v r="$repo" -v t="$2" '$1 == r && $3 == t { $3 = "<none>" } { print }' "$FAKE/images" > "$FAKE/images.new"
  [ "$2" = "<none>" ] || command -p mv "$FAKE/images.new" "$FAKE/images"
  if local_image "$1"; then sed -i "s|^$repo $digest [^ ]*|$repo $digest $2|" "$FAKE/images"
  else echo "$repo $digest $2 $(cat "$FAKE/age-$digest")" >> "$FAKE/images"; fi
}
drop() { local n; n="$(wc -l < "$FAKE/images")"; awk "$@" "$FAKE/images" > "$FAKE/images.new"; command -p mv "$FAKE/images.new" "$FAKE/images"; [ "$(wc -l < "$FAKE/images")" != "$n" ]; }
in_use() { grep -qE "[@:]$1\$" "$FAKE/running"; }
list_images() {
  local format="" repo="" quiet=no r d t _
  while [ $# -gt 0 ]; do case "$1" in
    --format) format="$2"; shift 2 ;; --format=*) format="${1#*=}"; shift ;;
    --filter|-f) case "$2" in reference=*) repo="${2#*=}" ;; label=org.opencontainers.image.source=*) repo='*/vocuc-*' ;; *) echo "unexpected filter $2" >&2; exit 9 ;; esac; shift 2 ;;
    --filter=reference=*) repo="${1#*=*=}"; shift ;;
    -q|--quiet) quiet=yes; shift ;; --digests|--no-trunc|-a|--all) shift ;;
    -*) echo "unexpected: image ls $1" >&2; exit 9 ;; *) repo="$1"; shift ;; esac; done
  [ $quiet = no ] || format='{{.ID}}'
  [ -n "$format" ] || format='{{.Repository}} {{.Tag}} {{.Digest}} {{.ID}}'
  while read -r r d t _; do
    # shellcheck disable=SC2254  # a pattern on purpose
    [ -z "$repo" ] || case "$r" in $repo) ;; *) case "$r:$t" in $repo) ;; *) continue ;; esac ;; esac
    sed "s|{{ *\.Repository *}}|$r|g; s|{{ *\.Tag *}}|$t|g; s|{{ *\.Digest *}}|sha256:$d|g; s|{{ *\.ID *}}|sha256:id-$d|g; s|\\\\t|\t|g" <<< "$format"
  done < "$FAKE/images"
}
remove_images() {
  local a d code=0
  if failing "image rm"; then exit 1; fi
  for a; do case "$a" in -*) continue ;; *@sha256:*|sha256:id-*|id-*) d="$(sed 's/.*sha256://; s/^id-//' <<< "$a")" ;; *) d="$(digest_of "$(resolve "$a")")" ;; esac
    if in_use "$d"; then echo "conflict: image $a is used by a running container" >&2; code=1; continue; fi
    drop -v d="$d" '$2 != d' || { echo "No such image: $a" >&2; code=1; }; done
  return $code
}
prune_images() {  # like the real one: with -a everything that no container uses
  local all=no force=no ours=no hours=0 r d t age
  while [ $# -gt 0 ]; do case "$1" in -af|-fa) all=yes; force=yes ;; -a|--all) all=yes ;; -f|--force) force=yes ;;
    --filter) shift; case "$1" in label=*) ours=yes ;; until=*h) hours="${1//[!0-9]/}" ;; *) echo "unexpected filter $1" >&2; exit 9 ;; esac ;;
    *) echo "unexpected: image prune $1" >&2; exit 9 ;; esac; shift; done
  [ $force = yes ] || exit 1
  while read -r r d t age; do
    if in_use "$d" || [ "$age" -lt "$hours" ]; then continue; fi
    [ $all = yes ] || [ "$t" = "<none>" ] || continue
    case "$ours $r" in no*|*/vocuc-*) drop -v r="$r" -v d="$d" '!($1 == r && $2 == d)' ;; esac
  done <<< "$(cat "$FAKE/images")"
}
step; case "$*" in *' up '*|*' run '*|*pg_dump*|*' rm '*) trap 'code=$?; step; exit $code' EXIT ;; esac   # killed before or after the call
case "$1" in
  info) case "$*" in *cpu=*) echo "[$(cat "$FAKE/security")] cpu=$(cat "$FAKE/cpu")" ;; *) echo "[$(cat "$FAKE/security")]" ;; esac; exit ;;
  pull) shift; for a; do case "$a" in -*) ;; *) s="$(sed -E 's/.*vocuc-([a-z]+).*/\1/' <<< "$a")"; if failing "pull $s"; then exit 1; fi
    fetch "${a%:*}@sha256:$(cut -d' ' -f1 "$FAKE/tag-$s")" "${a##*:}" ;; esac; done; exit ;;
  images) shift; list_images "$@"; exit ;;
  rmi) shift; remove_images "$@"; exit ;;
  image)
    case "$2" in ls|list) shift 2; list_images "$@"; exit ;; rm|remove) shift 2; remove_images "$@"; exit ;; prune) shift 2; prune_images "$@"; exit ;; esac
    [ "$2" = inspect ] || { echo "unexpected: $*" >&2; exit 9; }
    image="${*: -1}"; case "$image" in *vocuc-*) ;; *) for a; do case "$a" in *vocuc-*) image="$a" ;; esac; done ;; esac
    full="$(resolve "$image")" || exit 1
    case "$*" in *RepoDigests*) echo "$full" ;; *revision*) revision_of "$full" ;; *) echo "unexpected: $*" >&2; exit 9 ;; esac; exit ;;
  compose) shift ;;
  *) echo "unexpected: $*" >&2; exit 9 ;;
esac

# docker compose: values come from the env files only, the last file wins
api=""; web=""; files=0; compose_file=""; project=""; env_files=()
while [ $# -gt 0 ]; do case "$1" in
  --env-file|--env-file=*)
    if [ "$1" = --env-file ]; then f="$2"; shift; else f="${1#*=}"; fi; files=$((files+1))
    [ -r "$f" ] || { echo "no env file $f" >&2; exit 1; }
    bad="$(grep -nvE '^[[:space:]]*(#.*)?$|^[[:space:]]*(export )?[A-Za-z_][A-Za-z0-9_]*[[:space:]]*=' "$f" | head -1)" || true
    [ -z "$bad" ] || { echo "failed to read $f: line ${bad%%:*}: unexpected character in variable name \"${bad#*:}\"" >&2; exit 1; }
    env_files+=("$f")
    v="$(sed -n 's/^VOCUC_API_IMAGE=//p' "$f" | tail -1)"; [ -z "$v" ] || api="$v"
    v="$(sed -n 's/^VOCUC_WEB_IMAGE=//p' "$f" | tail -1)"; [ -z "$v" ] || web="$v"
    ! grep -q '^VOCUC_APP_PASSWORD=.' "$f" || secrets=yes; shift ;;
  -f|--file) compose_file="$2"; shift 2 ;; --file=*) compose_file="${1#*=}"; shift ;;
  --project-directory) project="$2"; shift 2 ;; --project-directory=*) project="${1#*=}"; shift ;;
  --profile|-p|--project-name|--progress|--ansi) shift 2 ;;
  -*) shift ;;
  *) break ;; esac; done
[ "${secrets:-}" = yes ] || { echo "required variable VOCUC_APP_PASSWORD is missing" >&2; exit 1; }
[ -r "$compose_file" ] || { echo "no compose file $compose_file" >&2; exit 1; }
[ "$(cd "${project:-$(dirname "$compose_file")}" && pwd)" = "$HOME/vocuc/prod" ] || { echo "mounts: ./postgres/postgresql.conf not found in the project directory" >&2; exit 1; }
cmd="$1"; shift
proven() { local i; for i; do grep -qxF "$(digest_of "$i")" "$FAKE/verified" || echo "$i" >> "$FAKE/unverified"; done; }
short() { digest_of "$1"; }
value() { cat "${env_files[@]}" | sed -n "s/^$1=//p" | tail -1; }
sum="$(config-sum "$compose_file" "${env_files[@]}")"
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
    if [ "$(value VOCUC_APP_PASSWORD)" != "$(cat "$FAKE/password")" ]; then wrong_password=yes; fi
    proven "$api" "$web"
    for svc in $services; do
      case $svc in postgres) image=postgres ;; web) image="$web" ;; *) image="$api" ;; esac
      [ $svc = postgres ] || local_image "$image" || fetch "$image" "<none>"
      grep -qxF "$svc $image" "$FAKE/running" && grep -qxF "$svc $sum" "$FAKE/config" || note "up $svc $(short "$image")"
      sed -i "/^$svc /d" "$FAKE/running" "$FAKE/config"; echo "$svc $image" >> "$FAKE/running"; echo "$svc $sum" >> "$FAKE/config"
      step
      if failing "kill $svc $(short "$image")"; then kill_agent; fi
      if failing "edit .env during up $svc"; then echo WEB_PORT=4999 >> "$HOME/vocuc/prod/.env"; fi
      if failing "up $svc" || failing "up $svc $(short "$image")"; then exit 1; fi
      if [ "$(value VOCUC_PUBLIC_ORIGIN)" = "broken-$svc" ] || grep -qxE "# broken $svc( $(short "$image"))?" "$compose_file"; then exit 1; fi
      if [ "$svc ${wrong_password:-}" = "api yes" ]; then exit 1; fi
    done ;;
  config)
    case " $* " in *" -q "*|*" --quiet "*) ;; *) cat "${env_files[@]}" "$compose_file" ;; esac ;;
  run)
    svc=""; while [ $# -gt 0 ]; do case "$1" in -*) shift ;; *) svc="$1"; shift; break ;; esac; done
    [ "$svc" = migrate ] || { echo "unexpected: run $svc" >&2; exit 9; }
    grep -q '^postgres ' "$FAKE/running" || { echo "check failed: database unreachable" >&2; exit 1; }
    local_image "$api" || fetch "$api" "<none>"
    proven "$api"; knows="$(cat "$FAKE/knows-$(short "$api")")"; mode="${1:-migrate}"; [ "$mode" != vocuc ] || mode="$2"
    case "$mode" in
      check) if failing check; then echo "check failed: database unreachable" >&2; exit 1; fi
             [ "$(value VOCUC_APP_PASSWORD)" = "$(cat "$FAKE/password")" ] || { echo "check failed: password authentication failed for user vocuc_app" >&2; exit 1; }
             [ "$(cat "$FAKE/schema")" -ge "$knows" ] || { echo "check failed: pending migrations" >&2; exit 1; }; echo "check ok" ;;
      migrate) note "migrate $(short "$api")"; if failing migrate; then exit 1; fi; echo "$knows" > "$FAKE/schema" ;;
      *) echo "unexpected: run migrate $*" >&2; exit 9 ;;
    esac ;;
  exec)
    [ "$(tr ' ' '\n' <<< "$*" | grep -cx postgres)" -ge 1 ] || { echo "unexpected: exec $*" >&2; exit 9; }
    case "$*" in
      *pg_dump*) note dump; echo "PGDMP schema $(cat "$FAKE/schema")"; if failing dump; then exit 1; fi; if ! failing "dump truncated"; then echo END; fi ;;
      # As the real one (measured with PostgreSQL 18): --list reads only the head of a dump, so it accepts one that is cut off.
      *pg_restore*) if failing restore; then exit 1; fi; input="$(cat)"
        case " $* " in *" -d "*|*" --dbname"*|*" -d"[a-z]*) echo "unexpected: the agent restores a dump: $*" >&2; exit 9 ;; esac
        case " $* " in *" --list "*|*" -l "*) echo "; Archive"; exit 0 ;; *" -f"*|*" --file"*) ;;
          *) echo "pg_restore: error: one of -d/--dbname and -f/--file must be specified" >&2; exit 1 ;; esac
        [ "$(tail -1 <<< "$input")" = END ] || { echo "pg_restore: error: could not read from input file: end of file" >&2; exit 1; } ;;
      *pg_database_size*) echo 1000000000 ;;
      *) echo "unexpected: exec $*" >&2; exit 9 ;;
    esac ;;
  *) echo "unexpected: compose $cmd $*" >&2; exit 9 ;;
esac
S
cat > "$tmp/step" <<'S'
step() {
  [ -s "$FAKE/kill_at" ] || return 0
  local n; n=$(($(cat "$FAKE/steps") + 1)); [ $n -le "$(cat "$FAKE/kill_at")" ] || return 0   # already dead
  echo $n > "$FAKE/steps"
  if [ $n = "$(cat "$FAKE/kill_at")" ]; then kill -9 "$(cat "$FAKE/pid")"; exit 137; fi
}
S
cat > "$tmp/cosign" <<'S'
#!/usr/bin/env bash
# the simulated cosign: only the command that the spec names
. "${FAKE%/*}/step"; step
if [ "$1" = version ]; then v="$(cat "$FAKE/cosign-version")"; case "$*" in *json*) echo "{\"gitVersion\": \"$v\"}" ;; *) echo "GitVersion:    $v" ;; esac; exit; fi
[ "$1" = verify-attestation ] || { echo "unexpected: cosign $*" >&2; exit 9; }; shift
if grep -qx "hang cosign" "$FAKE/fail"; then exec sleep 60; fi
if grep -qxE "cosign|network" "$FAKE/fail"; then echo "Error: Get \"https://ghcr.io/v2/\": network is unreachable" >&2; exit 1; fi
issuer=""; identity=""; repository=""; ref=""; type=custom; image=""
while [ $# -gt 0 ]; do
  case "$1" in --*=*) flag="${1%%=*}"; value="${1#*=}"; shift ;; --*) flag="$1"; value="$2"; shift 2 ;; *) [ -z "$image" ] || exit 9; image="$1"; shift; continue ;; esac
  case "$flag" in --certificate-oidc-issuer) issuer="$value" ;; --certificate-identity) identity="$value" ;; --type) type="$value" ;;
    --certificate-github-workflow-repository) repository="$value" ;; --certificate-github-workflow-ref) ref="$value" ;;
    *) echo "unexpected flag $flag" >&2; exit 9 ;; esac
done
[ -n "$issuer" ] && [ -n "$identity" ] || { echo "Error: --certificate-identity and --certificate-oidc-issuer are required" >&2; exit 1; }
case "$image" in *@sha256:*) ;; *) echo "Error: $image is not a digest" >&2; exit 9 ;; esac
[ "$type" != slsaprovenance1 ] || type=https://slsa.dev/provenance/v1
digest="${image##*@sha256:}"; found=no
while read -r d i s r b t; do
  [ "$d" = "$digest" ] && [ "$i" = "issuer=$issuer" ] && [ "$s" = "identity=$identity" ] && [ "$t" = "type=$type" ] || continue
  { [ -z "$repository" ] || [ "$r" = "repository=$repository" ]; } && { [ -z "$ref" ] || [ "$b" = "ref=$ref" ]; } || continue
  found=yes
done < "$FAKE/attestations"
[ $found = yes ] || { echo "Error: no matching attestations: none of the expected identities matched what was in the certificate" >&2; exit 1; }
echo "$digest" >> "$FAKE/verified"; echo '{"payloadType":"application/vnd.in-toto+json"}'
S
mkdir "$tmp/bin" "$tmp/rootbin"
for c in mv rm cp install ln; do   # the real command, with a step before and after it
  printf '#!/usr/bin/env bash\n. "${FAKE%%/*}/step"\nstep; code=0; command -p %s "$@" || code=$?; step; exit $code\n' $c > "$tmp/bin/$c"
done
cat > "$tmp/bin/config-sum" <<'S'
#!/usr/bin/env bash
# config-sum COMPOSE_FILE ENV_FILE...: what a container's configuration depends on
compose="$1"; shift
{ cat "$compose"; for v in VOCUC_APP_PASSWORD VOCUC_PG_SUPERUSER_PASSWORD VOCUC_PUBLIC_ORIGIN WEB_PORT; do cat "$@" | grep "^$v=" | tail -1; done; } | sha256sum | cut -d' ' -f1
S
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
chmod +x "$tmp/vdocker" "$tmp/cosign" "$tmp"/bin/* "$tmp"/rootbin/*
export PATH="$tmp/bin:$PATH"

reset() {  # a new user with a healthy rootless engine
  name="$1"; export HOME="$tmp/home-$1" FAKE="$tmp/fake-$1" XDG_RUNTIME_DIR="$tmp/run-$1"
  P="$HOME/vocuc/prod"
  mkdir -p "$HOME" "$FAKE" "$XDG_RUNTIME_DIR"; : > "$tmp/out"
  echo "name=seccomp,profile=builtin name=rootless" > "$FAKE/security"
  echo true > "$FAKE/cpu"; echo yes > "$FAKE/linger"; echo 100000000000 > "$FAKE/avail"; echo 0 > "$FAKE/schema"
  echo s3cret-app > "$FAKE/password"; echo 0 > "$FAKE/steps"; echo v3.1.7 > "$FAKE/cosign-version"
  local f; for f in running config fail calls systemctl warmed old-tags kill_at attestations verified unverified; do : > "$FAKE/$f"; done
  # images of the engine's other users, old and unused
  printf '%s 9000\n' "postgres pg17 17" "ghcr.io/else/shop shop1 latest" "ghcr.io/else/shop shop0 <none>" "ghcr.io/tengat232-hue/other-app other1 main" > "$FAKE/images"
}
install_agent() { VOCUC_VDOCKER="$tmp/vdocker" bash "$agent/install.sh" "$@" > "$tmp/out" 2>&1; }
installed() {
  install_agent || fail "install failed"
  cp "$tmp/vdocker" "$tmp/cosign" "$HOME/vocuc/bin/"
  printf 'IMAGE_api=%s:main\nIMAGE_web=%s:main\nWAIT_TIMEOUT=5\nSTEP_TIMEOUT=30\nKEEP_DUMPS=3\n' "$API" "$WEB" > "$P/agent.conf"
  (umask 077; printf 'VOCUC_APP_PASSWORD=s3cret-app\nVOCUC_PG_SUPERUSER_PASSWORD=s3cret-root\nWEB_PORT=3999\n' > "$P/.env")
}
attest() {  # attest DIGEST [FIELD=VALUE]: what release.yml on main signs, with one field changed
  local f line="$1" other="${2:-}"
  for f in issuer=https://token.actions.githubusercontent.com "identity=$REPO_URL/.github/workflows/release.yml@refs/heads/main" \
      repository=tengat232-hue/tieu-thuyet-vo-cuc ref=refs/heads/main type=https://slsa.dev/provenance/v1; do
    [ "${other%%=*}" != "${f%%=*}" ] || f="$other"; line="$line $f"; done
  echo "$line" >> "$FAKE/attestations"
}
publish() {  # publish <release> <migrations it knows>: api and web of one commit
  cat "$FAKE"/tag-* >> "$FAKE/old-tags" 2>/dev/null || true
  echo "api$1 rev$1" > "$FAKE/tag-api"; echo "web$1 rev$1" > "$FAKE/tag-web"; echo "$2" > "$FAKE/knows-api$1"
  echo "${AGE:-1}" | tee "$FAKE/age-api$1" > "$FAKE/age-web$1"; attest "api$1"; attest "web$1"
}
deploy() {
  local code=0
  : > "$FAKE/calls"
  { bash -c 'echo $$ > "$FAKE/pid"; exec bash "$HOME/vocuc/bin/vocuc-deploy" "$@"' agent "$@" > "$tmp/out" 2>&1; } 2> /dev/null || code=$?   # no "Killed"
  : > "$FAKE/kill_at"; : > "$FAKE/pid"   # nothing else is ever killed
  return $code
}
deployed() { deploy "$@" || fail "vocuc-deploy $* failed"; }
refused() { if deploy "$@"; then fail "vocuc-deploy $* exited 0"; fi; }
calls() { [ "$(paste -sd, "$FAKE/calls")" = "$1" ] || fail "expected the calls: $1"; }
pinned() { [ "$(grep -E '^VOCUC_(API|WEB)_IMAGE=' "$P/state.env" | sort | cut -d: -f2 | paste -sd,)" = "api$1,web$1" ] || fail "state.env does not pin release $1: $(cat "$P/state.env")"; }
runs() { [ ! -s "$FAKE/unverified" ] || fail "started without a proof of origin: $(cat "$FAKE/unverified")"
  [ "$(sort "$FAKE/running" | sed 's/ .*:/ /' | paste -sd,)" = "api api$1,postgres postgres,web web$1,worker api$1" ] || fail "not running release $1: $(cat "$FAKE/running")"; }
breaks() { printf '%s\n' "$@" > "$FAKE/fail"; }
releases() { awk '{print $2}' "$P/history" | paste -sd,; }
state() { sed -n "s/^$1=//p" "$P/state.env" | tail -1; }
keep() { command -p cp "$P/.env" "$tmp/$1.env"; command -p cp "$P/compose.yml" "$tmp/$1.yml"; }   # keep NAME: remember the live files
live() { cat "$tmp/$1.env" > "$P/.env"; cat "$tmp/$2.yml" > "$P/compose.yml"; }                   # live ENV COMPOSE: make remembered files live
in_use() {  # in_use ENV COMPOSE: state.env names good copies of these two, and nothing in them was changed
  local e c; e="$(state VOCUC_ENV_SHA256)"; c="$(state VOCUC_COMPOSE_SHA256)"
  cmp -s "$tmp/$1.env" "$P/saved/$e.env" && cmp -s "$tmp/$2.yml" "$P/saved/$c.yml" || return 1
  [ "$e $c" = "$(sha256sum < "$P/saved/$e.env" | cut -d' ' -f1) $(sha256sum < "$P/saved/$c.yml" | cut -d' ' -f1)" ]
}
runs_with() {  # runs_with ENV COMPOSE: state.env names them and all four containers were started with them
  [ "$(cut -d' ' -f2 "$FAKE/config" | sort | uniq -c | tr -s ' ')" = " 4 $(config-sum "$tmp/$2.yml" "$tmp/$1.env")" ] || fail "not every container runs with $1.env and $2.yml: $(cat "$FAKE/config")"
  in_use "$1" "$2" || fail "state.env does not name good copies of $1.env and $2.yml: $(cat "$P/state.env"; ls -l "$P/saved")"
}
says() { grep -qF "the live $1 is not in use" "$tmp/out" || fail "does not say that the live $1 is not in use"; }
silent() { if grep -q "is not in use" "$tmp/out"; then fail "says that a live file is not in use"; fi; }
unleaked() {  # secrets are only in .env and its copies
  if grep -q s3cret "$tmp/out"; then fail "a secret was printed"; fi
  if grep -rlF s3cret "$P" | grep -vE '/(\.env|saved/[0-9a-f]{64}\.env)$' > "$tmp/leaks"; then fail "a secret was written to: $(cat "$tmp/leaks")"; fi
}
break_file() {  # break_file FILE SERVICE [DIGEST]: the owner makes a mistake in a live file
  case "$1" in .env) echo "VOCUC_PUBLIC_ORIGIN=broken-$2" >> "$P/.env" ;; *) echo "# broken $2${3:+ $3}" >> "$P/compose.yml" ;; esac
}
images_of() { awk -v r="$1" '$1 == r { print $2 }' "$FAKE/images" | sort | paste -sd,; }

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
grep -qx 'STEP_TIMEOUT=1800' "$P/agent.conf" || fail "agent.conf does not limit each step"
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

reset systemd_never_cuts_the_agent_off
installed; unit="$HOME/.config/systemd/user/vocuc-deploy.service"
grep -qx 'Type=oneshot' "$unit" || fail "not a oneshot unit"
[ "$(sed -n 's/^TimeoutStartSec=//p' "$unit" | tail -1)" = infinity ] || fail "TimeoutStartSec is not infinity: the longest path has no fixed length (agent.conf)"
if grep -E '^(TimeoutSec|RuntimeMaxSec|JobTimeoutSec|JobRunningTimeoutSec)=' "$unit"; then fail "another limit"; fi
ok

# ---- a release ---------------------------------------------------------------------------------
reset first_release_in_order
installed; publish 1 2; deployed
calls "up postgres postgres,dump,migrate api1,up api api1,up worker api1,up web web1"
pinned 1; runs 1; [ "$(releases)" = rev1 ] || fail "history: $(cat "$P/history")"
grep -qE '^[0-9]{4}-?[0-9]{2}-?[0-9]{2}T[0-9:]+Z rev1 [^ ]*sha256:api1 [^ ]*sha256:web1 [0-9a-f]{64}$' "$P/history" || fail "history line: $(cat "$P/history")"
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

# ---- the configuration goes back too -----------------------------------------------------------
reset a_broken_configuration_goes_back
for file in .env compose.yml; do for svc in postgres api worker web; do
  reset "broken_${svc}_in_$file"
  installed; publish 1 1; keep good; deployed; silent
  break_file "$file" "$svc"; keep typo; : > "$FAKE/warmed"
  refused; pinned 1; runs 1; runs_with good good; says "$file"; unleaked
  [ ! -s "$P/bad-releases" ] || fail "the release was marked as bad"
  cmp -s "$tmp/typo.env" "$P/.env" && cmp -s "$tmp/typo.yml" "$P/compose.yml" || fail "a live file was changed"
  refused; calls ""; says "$file"; runs_with good good   # not tried again, and not hidden
  sed -i '/^worker /d' "$FAKE/running"; refused; calls "up worker api1"; runs 1; runs_with good good
  live good good; if [ "$file" = .env ]; then echo "WEB_PORT=4001" >> "$P/.env"; else echo "# better" >> "$P/compose.yml"; fi
  keep fixed; deployed; silent; pinned 1; runs 1; runs_with fixed fixed
  deployed; calls ""
done; done
name=a_broken_configuration_goes_back; ok

reset a_mixed_failure_does_not_blame_the_release
installed; publish 1 1; keep good; deployed
publish 2 1; break_file .env web; refused; pinned 1; runs 1; runs_with good good; says .env
refused; calls ""
live good good; echo "WEB_PORT=4001" >> "$P/.env"; keep fixed; deployed; pinned 2; runs 2; runs_with fixed fixed
# the release was broken all along: with the configuration in use, that is clear
publish 3 1; breaks "up web web3"; echo "WEB_PORT=4002" >> "$P/.env"; refused; runs 2; runs_with fixed fixed
live fixed fixed; refused; runs 2; silent; breaks ""; deployed; calls ""; pinned 2
# a bad release does not block a new configuration
echo "WEB_PORT=4003" >> "$P/.env"; keep newer; deployed; pinned 2; runs 2; runs_with newer newer
ok

reset a_failed_migration_with_a_new_configuration
installed; publish 1 1; keep good; deployed; publish 2 2; echo "WEB_PORT=4001" >> "$P/.env"; breaks migrate; refused
calls "dump,migrate api2"; pinned 1; runs 1; runs_with good good; says .env
breaks ""; refused; calls ""
echo "WEB_PORT=4002" >> "$P/.env"; keep fixed; deployed; pinned 2; runs 2; runs_with fixed fixed
ok

reset a_wrong_database_password_changes_nothing
installed; publish 1 1; keep good; deployed; sed -i 's/s3cret-app/s3cret-new/' "$P/.env"; keep new
refused; calls ""; runs_with good good; says .env; unleaked
echo s3cret-new > "$FAKE/password"   # ALTER ROLE, forgotten before
deployed; runs 1; runs_with new new; silent
ok

reset an_unreadable_env_file_is_not_quoted
installed; publish 1 1; keep good; echo "VOCUC APP_PASSWORD=s3cret-typo" >> "$P/.env"
refused; calls ""; unleaked; live good good; deployed; publish 2 2
echo "VOCUC APP_PASSWORD=s3cret-typo" >> "$P/.env"; refused; calls ""; pinned 1; runs 1; runs_with good good; says .env; unleaked
live good good; deployed; pinned 2; runs 2
ok

reset a_first_deploy_has_nothing_to_go_back_to
installed; publish 1 1; keep good
printf 'VOCUC_WEB_IMAGE=%s@sha256:web0\n' "$WEB" > "$P/state.env"; chmod 600 "$P/state.env"   # the placeholder's
break_file .env api; refused; grep -qi "manual action needed" "$P/deploy.log" || fail "the log does not ask for help"
[ ! -s "$P/bad-releases" ] && [ ! -s "$P/not-applied" ] && [ ! -s "$P/history" ] || fail "something was marked"
if grep -q '^VOCUC_API_IMAGE=' "$P/state.env"; then fail "an unproven release was pinned"; fi
refused; if grep -qx "up web web1" "$FAKE/calls"; then fail "web was started"; fi
live good good; deployed; pinned 1; runs 1; runs_with good good
ok

reset copies_are_private_and_few
installed; chmod 644 "$P/compose.yml"; publish 1 1; keep a; deployed; runs_with a a
[ "$(stat -c %a "$P/saved" "$P"/saved/* | sort | uniq -c | tr -s ' ' | paste -sd,)" = " 2 600, 1 700" ] || fail "modes: $(ls -la "$P/saved")"
for i in 1 2 3; do echo "WEB_PORT=400$i" >> "$P/.env"; keep b; deployed; runs_with b b; done
[ "$(ls -A "$P/saved" | sed 's/.*\.//' | sort | paste -sd,)" = env,yml ] || fail "old copies were kept: $(ls -A "$P/saved")"
unleaked
ok

reset only_the_proven_configuration_is_saved
installed; publish 1 1; keep proven; breaks "edit .env during up web"; deployed; runs_with proven proven
breaks ""; keep edited; deployed; runs_with edited edited
ok

reset rollback_uses_the_compose_file_of_the_release
installed; publish 1 1; keep one; deployed
publish 2 1; break_file compose.yml api api1; echo "WEB_PORT=4001" >> "$P/.env"; keep two; deployed
echo "VOCUC_PUBLIC_ORIGIN=broken-api" >> "$P/.env"; keep edited   # not deployed yet
deployed --rollback; pinned 1; runs 1; runs_with two one; says .env; says compose.yml; unleaked
cmp -s "$tmp/edited.env" "$P/.env" && cmp -s "$tmp/edited.yml" "$P/compose.yml" || fail "a live file was changed"
refused; calls ""; runs_with two one; says compose.yml   # stays, and not with the new compose.yml
live two two; publish 3 1; deployed; pinned 3; runs 3; runs_with two two; silent
deployed --rollback; pinned 1; runs 1; runs_with two one
ok

reset killed_at_any_step
first="one one"   # the copies that release 1 runs with
kill_everywhere() {  # kill_everywhere CHECK ARGS...: from the prepared state, kill the agent at step 1, 2, 3 … until it finishes
  local check="$1" at=0 killed=0 home="$HOME" fake="$FAKE" case="$name"; shift
  while :; do
    at=$((at + 1)); name="$case, step $at"
    export HOME="$home-$at" FAKE="$fake-$at" XDG_RUNTIME_DIR="$tmp/run-$case-$at"; P="$HOME/vocuc/prod"   # a fresh copy each time
    mkdir "$XDG_RUNTIME_DIR"; command -p cp -a "$home" "$HOME"; command -p cp -a "$fake" "$FAKE"
    echo 0 > "$FAKE/steps"; echo "$at" > "$FAKE/kill_at"
    deploy "$@" || true
    [ "$(cat "$FAKE/steps")" -ge "$at" ] || break
    killed=$((killed + 1))
    # the last command of the killed agent may still be ending
    for _ in $(seq 100); do if ! pgrep -f "$HOME/vocuc/bin/vdocker" > /dev/null; then break; fi; sleep 0.05; done
    # shellcheck disable=SC2086  # two names
    if [ "$(state VOCUC_API_IMAGE)" = "$API@sha256:api1" ]; then in_use $first || fail "release 1 with another configuration"; pinned 1
    else in_use two two || fail "release 2 with another configuration"; pinned 2; fi
    if ls "$P"/dumps/*.dump > /dev/null 2>&1; then for d in "$P"/dumps/*.dump; do [ "$(tail -1 "$d")" = END ] || fail "a broken dump looks like a good one"; done; fi
    "$check"
    unleaked
  done
  echo "     $case: killed at $killed steps"
  [ "$killed" -ge 15 ] || fail "killed only $killed times"
}
completes_the_deploy() {
  deployed; pinned 2; runs 2; runs_with two two; [ "$(releases)" = rev1,rev2 ] || fail "history: $(cat "$P/history")"
  deployed; calls ""
}
completes_the_return() {  # the release is broken: one more start may try it once more
  deploy || true; deploy || true; pinned 1; runs 1; runs_with one one; [ "$(releases)" = rev1 ] || fail "history: $(cat "$P/history")"
  deploy || true; calls ""
}
completes_the_rollback() {
  deploy || true
  if [ "$(state VOCUC_API_IMAGE)" = "$API@sha256:api2" ]; then runs 2; runs_with two two; deployed --rollback; fi
  pinned 1; runs 1; runs_with two one; [ "$(releases)" = rev1,rev2,rev1 ] || fail "history: $(cat "$P/history")"
  deploy || true; calls ""; pinned 1
}
installed; publish 1 1; keep one; deployed; echo "WEB_PORT=4001" >> "$P/.env"; echo "# two" >> "$P/compose.yml"; keep two; publish 2 2
kill_everywhere completes_the_deploy
reset killed_while_going_back
installed; publish 1 1; keep one; deployed; publish 2 1; breaks "up web web2"; kill_everywhere completes_the_return
reset killed_while_the_configuration_goes_back
installed; publish 1 1; keep one; deployed; break_file .env web; kill_everywhere completes_the_return
reset killed_while_rolling_back
installed; publish 1 1; keep one; deployed; echo "WEB_PORT=4001" >> "$P/.env"; echo "# two" >> "$P/compose.yml"; keep two; publish 2 1; deployed
first="two one"; kill_everywhere completes_the_rollback --rollback
name=killed_at_any_step; ok

# ---- the origin of an image --------------------------------------------------------------------
reset an_image_of_unknown_origin_is_never_started
installed; publish 1 1; : > "$FAKE/attestations"; refused; calls ""; [ ! -s "$FAKE/running" ] || fail "something was started"
attest api1; attest web1; deployed; runs 1; grep -q rev1 "$tmp/out" || fail "does not print the revision"
n=1
for wrong in none "repository=other/repo" "identity=$REPO_URL/.github/workflows/ci.yml@refs/heads/main" "identity=$REPO_URL/.github/workflows/release.yml@refs/heads/dev" \
    "identity=https://github.com/other/repo/.github/workflows/release.yml@refs/heads/main" "ref=refs/heads/dev" "issuer=https://issuer.example" "type=https://example.com/other"; do
  for part in api web; do
    n=$((n + 1)); name="unknown_origin_${part}_$wrong"; publish $n $n; sed -i "/^$part$n /d" "$FAKE/attestations"
    [ "$wrong" = none ] || attest "$part$n" "$wrong"
    refused; calls ""; pinned 1; runs 1; [ "$(releases)" = rev1 ] || fail "history: $(releases)"
    grep -F "origin not proven" "$tmp/out" | grep -qF "$part@sha256:$part$n" || fail "does not say which image and why"
    [ ! -s "$P/bad-releases" ] || fail "the release was marked as bad"
    refused; calls ""; grep -qF "origin not proven" "$tmp/out" || fail "silent the second time"
  done
done
name=an_image_of_unknown_origin_is_never_started; attest "web$n"; deployed; pinned $n; runs $n
ok

reset without_a_working_cosign_nothing_new_starts
installed; publish 1 1; deployed; publish 2 2; cosign="$HOME/vocuc/bin/cosign"
unproven() { refused; calls ""; pinned 1; runs 1; grep -qF "origin not proven" "$tmp/out" || fail "does not say why"; [ ! -s "$P/bad-releases" ] || fail "the release was marked as bad"; }
chmod -x "$cosign"; mv "$cosign" "$cosign.away"; unproven; mv "$cosign.away" "$cosign"; chmod +x "$cosign"
echo v3.1.6 > "$FAKE/cosign-version"; unproven; echo v3.1.7 > "$FAKE/cosign-version"
breaks cosign; unproven
sed -i 's/^STEP_TIMEOUT=.*/STEP_TIMEOUT=2/' "$P/agent.conf"; breaks "hang cosign"; start=$SECONDS; unproven; [ $((SECONDS - start)) -lt 25 ] || fail "waited for cosign"
# what already runs needs no new proof
mv "$cosign" "$cosign.away"; breaks ""; publish 1 1; echo "WEB_PORT=4001" >> "$P/.env"; keep new; deployed; runs 1; runs_with new new
mv "$cosign.away" "$cosign"; publish 2 2; deployed; pinned 2; runs 2
mv "$cosign" "$cosign.away"; breaks network; deployed --rollback; pinned 1; runs 1
ok

# ---- limits and clean up -----------------------------------------------------------------------
reset a_step_that_never_ends_has_failed
quick() { sed -i 's/^STEP_TIMEOUT=.*/STEP_TIMEOUT=2/; s/^WAIT_TIMEOUT=.*/WAIT_TIMEOUT=1/' "$P/agent.conf"; }
ends() { local start=$SECONDS; deploy || code=$?; [ $((SECONDS - start)) -lt 25 ] || fail "waited for a step that never ends"; }
for at in "pull web" check dump restore migrate "up web web2"; do
  reset "never_ending_${at%% *}"
  installed; quick; publish 1 1; deployed; publish 2 2; breaks "hang $at"; code=0; ends; pinned 1; runs 1
  if [ "$at" = "pull web" ]; then [ $code = 0 ] || fail "exit $code"; else [ $code != 0 ] || fail "exit 0"; fi
  breaks ""; deployed; case "$at" in migrate|up*) calls ""; pinned 1 ;; *) pinned 2; runs 2 ;; esac
done
name=a_step_that_never_ends_has_failed; ok

reset rollback_needs_no_network
installed; AGE=500 publish 1 1; deployed; AGE=400 publish 2 1; deployed; breaks network
deployed --rollback; pinned 1; runs 1
ok

reset clean_up_keeps_five_releases_and_everything_of_others
others="$(cat "$FAKE/images")"; installed
for i in 1 2 3; do AGE=900 publish $i 1; echo "# $i" >> "$P/compose.yml"; deployed; done
AGE=900 publish 4 1; breaks "up web web4"; refused; breaks ""
for i in 5 6 7; do AGE=900 publish $i 1; echo "# $i" >> "$P/compose.yml"; deployed; done
[ "$(images_of "$API") $(images_of "$WEB")" = "api2,api3,api5,api6,api7 web2,web3,web5,web6,web7" ] || fail "images: $(cat "$FAKE/images")"
[ "$(ls "$P"/saved/*.yml | wc -l)" = 5 ] && [ "$(ls "$P"/saved/*.env | wc -l)" = 1 ] || fail "copies: $(ls "$P/saved")"
[ "$(grep -v '/vocuc-' "$FAKE/images")" = "$others" ] || fail "the images of others were changed: $(cat "$FAKE/images")"
publish 8 1; breaks "image rm"; deployed; pinned 8; runs 8; breaks ""
breaks network; for i in 7 6 5 3; do deployed --rollback; pinned $i; runs $i; done
ok

reset secrets_stay_out_of_the_log
installed; publish 1 1; deployed; publish 2 2; breaks "up web web2"; refused; breaks ""; deploy --rollback || true
if grep -rq 's3cret' "$P/deploy.log" "$tmp/out" "$P/history" "$P/state.env"; then fail "a secret was written"; fi
ok

echo "deploy agent ok"
