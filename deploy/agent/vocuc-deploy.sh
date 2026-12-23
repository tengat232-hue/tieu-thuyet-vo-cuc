#!/usr/bin/env bash
# Pull-based deploy agent (ADR-046, M0-22). Runs as an ordinary user on that user's rootless Docker engine.
#   vocuc-deploy             install the newest release (api + web of one commit) and the live configuration
#   vocuc-deploy --rollback  go back to the release before the current one
# state.env names the last release and configuration that became healthy, and is written last.
# shellcheck disable=SC2012,SC2015
set -euo pipefail

die() { echo "vocuc-deploy: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root"
umask 077
case "${1:-}" in ""|--rollback) ;; *) die "usage: vocuc-deploy [--rollback]" ;; esac

STEP_TIMEOUT=1800
docker() { timeout -k 10 "$STEP_TIMEOUT" "$HOME/vocuc/bin/vdocker" "$@" 9>&-; }
case "$(docker info --format '{{.SecurityOptions}}' 2>/dev/null)" in
  *name=rootless*) ;;
  *) die "the rootless Docker engine is not available" ;;
esac

ROOT="${HOME:?}/vocuc/prod"; SAVED="$ROOT/saved"; DUMPS="$ROOT/dumps"
STATE="$ROOT/state.env"; HISTORY="$ROOT/history"; BAD="$ROOT/bad-releases"; LOG="$ROOT/deploy.log"
NOT_APPLIED="$ROOT/not-applied"; IN_PROGRESS="$ROOT/in-progress"
MARGIN=5000000000   # bytes that stay free after a dump
KEEP_RELEASES=5
COSIGN_VERSION=v3.1.7

log() { local m; m="$(date -u +%FT%TZ) $*"; echo "$m"; echo "$m" >> "$LOG"; }
stop() { log "$*"; tell; exit 1; }

mode="$(stat -c %a "$ROOT/.env")" || die "$ROOT/.env is missing"
[ "$mode" = 600 ] || die "$ROOT/.env has mode $mode, not 600"
exec 9>"${XDG_RUNTIME_DIR:?}/vocuc-deploy.lock"
flock -n 9 || { [ -z "${1:-}" ] && exit 0; die "a deploy is running"; }

# shellcheck source=/dev/null
source "$ROOT/agent.conf"
: "${IMAGE_api:?missing in agent.conf}" "${IMAGE_web:?missing in agent.conf}" "${WAIT_TIMEOUT:=180}" "${KEEP_DUMPS:=5}"
touch "$STATE" "$HISTORY" "$BAD"; mkdir -p "$DUMPS" "$SAVED"; chmod 700 "$SAVED"
cd "$ROOT"
candidate="$ROOT/.release"; partial="$DUMPS/.partial"

sum() { sha256sum < "$1" | cut -d' ' -f1; }
save() {  # save FILE EXTENSION: a copy named by its content; prints the name
  local name; install -m 600 "$1" "$SAVED/.new"; name="$(sum "$SAVED/.new")"
  mv "$SAVED/.new" "$SAVED/$name.$2"; echo "$name"
}
state() { sed -n "s/^$1=//p" "$STATE" | tail -1; }
write_state() { printf 'VOCUC_API_IMAGE=%s\nVOCUC_WEB_IMAGE=%s\nVOCUC_ENV_SHA256=%s\nVOCUC_COMPOSE_SHA256=%s\n' "$@"; }
compose() {  # compose STATE_FILE ...: with the images and the copies that this file names
  local f="$1" e c; shift
  e="$(sed -n 's/^VOCUC_ENV_SHA256=//p' "$f")"; c="$(sed -n 's/^VOCUC_COMPOSE_SHA256=//p' "$f")"
  docker compose --project-directory "$ROOT" -f "$SAVED/$c.yml" --env-file "$SAVED/$e.env" --env-file "$f" "$@"
}
digest() { docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$1" | grep -F "${1%:*}@" | head -1; }
revision() { docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"; }
all_running() {
  local up; up="$(compose "$STATE" ps --status running --services 2>/dev/null)" || return 1
  local s; for s in postgres api worker web; do grep -qx "$s" <<< "$up" || return 1; done
}
up() { local f="$1"; shift; compose "$f" up -d --wait --wait-timeout "$WAIT_TIMEOUT" "$@" >> "$LOG" 2>&1; }
start() { up "$1" postgres && up "$1" api worker && up "$1" web; }
tell() {  # which live files are not in use
  local e c; e="$(state VOCUC_ENV_SHA256)"; c="$(state VOCUC_COMPOSE_SHA256)"
  [ -n "$e" ] || return 0
  [ "$(sum "$ROOT/.env")" = "$e" ] || echo "the live .env is not in use: the site runs on a saved copy"
  [ "$(sum "$ROOT/compose.yml")" = "$c" ] || echo "the live compose.yml is not in use: the site runs on a saved copy"
}
note_history() {  # the release in state.env has its line
  local line; line="$(state VOCUC_API_IMAGE) $(state VOCUC_WEB_IMAGE) $(state VOCUC_COMPOSE_SHA256)"
  [ "$(tail -1 "$HISTORY" | cut -d' ' -f3-)" = "$line" ] || echo "$(date -u +%FT%TZ) $1 $line" >> "$HISTORY"
}

prove() {  # prove REPO@sha256:DIGEST: signed by release.yml on main of this repository
  local cosign="$HOME/vocuc/bin/cosign" repo=tengat232-hue/tieu-thuyet-vo-cuc out
  [ -x "$cosign" ] || stop "origin not proven: $1: $cosign is missing, install $COSIGN_VERSION (deploy/README.md)"
  timeout -k 10 60 "$cosign" version 2>/dev/null 9>&- | grep -qE "GitVersion: +$COSIGN_VERSION\$" || stop "origin not proven: $1: cosign is not $COSIGN_VERSION"
  out="$(timeout -k 10 "$STEP_TIMEOUT" "$cosign" verify-attestation --type slsaprovenance1 \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    --certificate-identity "https://github.com/$repo/.github/workflows/release.yml@refs/heads/main" \
    --certificate-github-workflow-repository "$repo" --certificate-github-workflow-ref refs/heads/main \
    "$1" 2>&1 >/dev/null 9>&-)" || stop "origin not proven: $1: $(tail -1 <<< "$out")"
}
backup() {
  local size free name
  size="$(compose "$running" exec -T postgres psql -U postgres -d vocuc -Atc "select pg_database_size('vocuc')" < /dev/null)" || stop "cannot read the size of the database"
  free="$(df --output=avail -B1 "$DUMPS" | tail -1 | tr -d ' ')"
  [ "$free" -ge $((size + MARGIN)) ] || stop "not enough disk space for a dump: $free bytes free, database $size bytes"
  name="$DUMPS/$(date -u +%Y%m%dT%H%M%SZ)-${rev:0:12}.dump"
  install -m 600 /dev/null "$partial"   # a folder with default ACLs ignores the umask
  if ! { compose "$running" exec -T postgres pg_dump -U postgres -Fc vocuc < /dev/null > "$partial" 2>> "$LOG" \
      && compose "$running" exec -T postgres pg_restore --list < "$partial" > /dev/null 2>> "$LOG"; }; then
    rm -f "${DUMPS:?}/.partial"; stop "the dump failed or cannot be read back, nothing was changed"
  fi
  mv "$partial" "$name"; log "dump: $name"
}
blame() {  # write down what is not tried again, before anything else happens
  if [ "$env_sum $yml_sum" = "$old_env $old_yml" ]; then echo "$api $web" >> "$BAD"
  else echo "$api $web $env_sum $yml_sum" > "$NOT_APPLIED"; fi
}
migrate_if_needed() {
  local out old
  if out="$(compose "$candidate" run --rm --no-deps -T migrate check < /dev/null 2>&1)"; then return; fi
  grep -q "pending migrations" <<< "$out" || stop "vocuc check failed, nothing was changed: $(tail -1 <<< "$out")"
  backup
  log "migrating"
  if ! compose "$candidate" run --rm --no-deps -T migrate < /dev/null >> "$LOG" 2>&1; then
    blame; stop "the migration of $rev failed; the old release was not touched"
  fi
  ls -1 "$DUMPS" | sort -r | tail -n "+$((KEEP_DUMPS + 1))" | while read -r old; do rm -f "${DUMPS:?}/${old:?}"; done
}
warm() {
  local base page path
  base="http://127.0.0.1:$(sed -n 's/^WEB_PORT=//p' "$SAVED/$env_sum.env" | tail -1 | grep . || echo 3000)"
  page="$(curl -fsS --max-time 20 "$base/")" || { log "warming failed"; return; }
  # sed reads everything, so grep never stops on a closed pipe
  for path in $(grep -oE '"/truyen/[a-z0-9-]+"' <<< "$page" | tr -d '"' | awk '!seen[$0]++' | sed -n 1,20p); do
    curl -fsS --max-time 20 -o /dev/null "$base$path" || { log "warming $path failed"; return; }
  done
}
clean_up() {
  local keep repo f image list
  keep="$(state VOCUC_API_IMAGE) $(state VOCUC_WEB_IMAGE) $(state VOCUC_COMPOSE_SHA256)
$(tac "$HISTORY" | while read -r _ _ a w y; do grep -qxF "$a $w" "$BAD" || echo "$a $w $y"; done \
    | awk -v n="$KEEP_RELEASES" '!seen[$1 " " $2]++ { left++ } left <= n')"
  # shellcheck disable=SC2045,SC2013  # our own names
  for f in $(ls -A "$SAVED"); do
    case "$f" in "$(state VOCUC_ENV_SHA256)".env) continue ;; *.yml) if grep -qF "${f%.yml}" <<< "$keep"; then continue; fi ;; esac
    rm -f "${SAVED:?}/${f:?}"
  done
  for repo in "${IMAGE_api%:*}" "${IMAGE_web%:*}"; do
    list="$(docker image ls --digests --format '{{.Repository}}@{{.Digest}}' "$repo")" || { log "clean up failed"; return; }
    # shellcheck disable=SC2013
    for image in $(sort -u <<< "$list"); do
      case "$image" in *@sha256:*) ;; *) continue ;; esac
      grep -qF "$image" <<< "$keep" || docker image rm "$image" > /dev/null 2>&1 || log "could not delete $image"
    done
  done
}
go_back() {  # every service from one complete state
  if start "$STATE"; then rm -f "${ROOT:?}/in-progress"; return; fi
  stop "GOING BACK FAILED, manual action needed"
}
activate() {  # start the release in $candidate, or bring the old one back
  log "starting $rev (api ${api##*@}, web ${web##*@})"
  echo "$rev" > "$IN_PROGRESS"
  if start "$candidate"; then
    chmod 600 "$candidate"; mv "$candidate" "$STATE"
    note_history "$rev"; rm -f "${ROOT:?}/in-progress"
    log "healthy on $rev"; return
  fi
  log "$rev is NOT healthy"
  [ -n "$old_api" ] || stop "no other release to go back to, manual action needed"
  if [ -n "${rollback:-}" ]; then echo "$api $web" >> "$BAD"; else blame; fi
  go_back; stop "back on the release and the configuration before"
}

env_sum="$(save "$ROOT/.env" env)"; yml_sum="$(save "$ROOT/compose.yml" yml)"
old_api="$(state VOCUC_API_IMAGE)"; old_web="$(state VOCUC_WEB_IMAGE)"; old_env="$(state VOCUC_ENV_SHA256)"; old_yml="$(state VOCUC_COMPOSE_SHA256)"
[ -n "$old_web" ] && [ -n "$old_env" ] && [ -n "$old_yml" ] || old_api=""
running="$STATE"; [ -n "$old_api" ] || running="$candidate"
revision_in_use() { { grep -F " $old_api $old_web " "$HISTORY" || true; } | tail -1 | cut -d' ' -f2; }

if [ "${1:-}" = --rollback ]; then
  rollback=yes
  target="$(tac "$HISTORY" | while read -r _ r a w y; do
    if [ "$a $w" != "$old_api $old_web" ] && ! grep -qxF "$a $w" "$BAD" && [ -f "$SAVED/$y.yml" ]; then echo "$r $a $w $y"; break; fi; done)"
  [ -n "$old_api" ] && [ -n "$target" ] || die "there is no earlier release"
  read -r rev api web y <<< "$target"
  echo "$old_api $old_web" >> "$BAD"
  [ "$env_sum $yml_sum" = "$old_env $y" ] || echo "$api $web $env_sum $yml_sum" > "$NOT_APPLIED"
  write_state "$api" "$web" "$old_env" "$y" > "$candidate"
  activate; tell; exit 0
fi

write_state "$IMAGE_api" "$IMAGE_web" "$env_sum" "$yml_sum" > "$candidate"
compose "$candidate" config --quiet > /dev/null 2>&1 || stop "Compose cannot read .env or compose.yml, nothing was changed (check them by hand)"
for ref in "$IMAGE_api" "$IMAGE_web"; do
  # journal only, so a long outage does not grow the log
  docker pull -q "$ref" > /dev/null 2>&1 || { echo "pull of $ref failed (network, or the package is not public)"; tell; exit 0; }
done
api="$(digest "$IMAGE_api")"; web="$(digest "$IMAGE_web")"; rev="$(revision "$IMAGE_api")"
[ -n "$api" ] && [ -n "$web" ] || die "an image has no digest"
[ -n "$rev" ] && [ "$rev" = "$(revision "$IMAGE_web")" ] || { echo "the two images are not from the same commit yet"; tell; exit 0; }
new_rev="$rev"
if grep -qxF "$api $web" "$BAD"; then
  [ -n "$old_api" ] || { echo "$rev failed before; waiting for a new release"; exit 0; }
  api="$old_api"; web="$old_web"; rev="$(revision_in_use)"
fi
if [ -n "$old_api" ] && [ "$api" = "$old_api" ]; then note_history "${rev:-$new_rev}"; fi   # killed between state.env and history
blocked=no
if [ "$api $web $env_sum $yml_sum" = "$(cat "$NOT_APPLIED" 2>/dev/null)" ]; then
  [ -n "$old_api" ] || die "this release and configuration failed before; change one of them, or delete not-applied"
  blocked=yes
elif [ "$api $web $env_sum $yml_sum" != "$old_api $old_web $old_env $old_yml" ]; then
  if [ "$api $web" != "$old_api $old_web" ]; then prove "$api"; prove "$web"; fi
  write_state "$api" "$web" "$env_sum" "$yml_sum" > "$candidate"
  up "$running" postgres || stop "postgres is not healthy, nothing was changed"
  migrate_if_needed
  activate; warm; clean_up || log "clean up failed"
  exit 0
fi
if [ -f "$IN_PROGRESS" ] || ! all_running; then log "starting every service of the release in use"; go_back; warm; fi
if [ $blocked = yes ]; then echo "this release and configuration failed before and are not tried again (or delete not-applied)"; tell; exit 1; fi
