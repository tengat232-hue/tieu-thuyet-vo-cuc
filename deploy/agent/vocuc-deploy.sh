#!/usr/bin/env bash
# Pull-based deploy agent (ADR-046, M0-22). Runs as an ordinary user on that user's rootless Docker engine.
#   vocuc-deploy             install the newest release (api + web of one commit)
#   vocuc-deploy --rollback  go back to the release before the current one
# state.env names the last release that became healthy and is written last, so a crash never pins a bad one.
# shellcheck disable=SC2012,SC2015
set -euo pipefail

die() { echo "vocuc-deploy: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root"
umask 077
case "${1:-}" in ""|--rollback) ;; *) die "usage: vocuc-deploy [--rollback]" ;; esac

docker() { "$HOME/vocuc/bin/vdocker" "$@"; }
case "$(docker info --format '{{.SecurityOptions}}' 2>/dev/null)" in
  *name=rootless*) ;;
  *) die "the rootless Docker engine is not available" ;;
esac

ROOT="$HOME/vocuc/prod"
STATE="$ROOT/state.env"; HISTORY="$ROOT/history"; BAD="$ROOT/bad-releases"; LOG="$ROOT/deploy.log"; DUMPS="$ROOT/dumps"
MARGIN=5000000000   # bytes that stay free after a dump

log() { local m; m="$(date -u +%FT%TZ) $*"; echo "$m"; echo "$m" >> "$LOG"; }
stop() { log "$*"; exit 1; }

mode="$(stat -c %a "$ROOT/.env")" || die "$ROOT/.env is missing"
[ "$mode" = 600 ] || die "$ROOT/.env has mode $mode, not 600"
exec 9>"${XDG_RUNTIME_DIR:?}/vocuc-deploy.lock"
flock -n 9 || { [ -z "${1:-}" ] && exit 0; die "a deploy is running"; }

# shellcheck source=/dev/null
source "$ROOT/agent.conf"
: "${IMAGE_api:?missing in agent.conf}" "${IMAGE_web:?missing in agent.conf}" "${WAIT_TIMEOUT:=180}" "${KEEP_DUMPS:=5}"
touch "$STATE" "$HISTORY" "$BAD"; mkdir -p "$DUMPS"
cd "$ROOT"
candidate="$(mktemp "$ROOT/.release.XXXX")"; partial="$DUMPS/.partial"
trap 'rm -f "$candidate" "$partial"' EXIT

compose() { local env="$1"; shift; docker compose -f "$ROOT/compose.yml" --env-file "$ROOT/.env" --env-file "$env" "$@" 9>&-; }
state() { sed -n "s/^$1=//p" "$STATE" | tail -1; }
config_sum() { cat "$ROOT/compose.yml" "$ROOT/.env" | sha256sum | cut -d' ' -f1; }
digest() { docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$1" | grep -F "${1%:*}@" | head -1; }
revision() { docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"; }
all_running() {
  local up; up="$(compose "$STATE" ps --status running --services 2>/dev/null)" || return 1
  local s; for s in postgres api worker web; do grep -qx "$s" <<< "$up" || return 1; done
}
start() {  # start ENV_FILE: api and worker first, web only when they are healthy
  compose "$1" up -d --wait --wait-timeout "$WAIT_TIMEOUT" api worker >> "$LOG" 2>&1 \
    && compose "$1" up -d --wait --wait-timeout "$WAIT_TIMEOUT" web >> "$LOG" 2>&1
}

backup() {
  local size free name
  size="$(compose "$candidate" exec -T postgres psql -U postgres -d vocuc -Atc "select pg_database_size('vocuc')" < /dev/null)" || stop "cannot read the size of the database"
  free="$(df --output=avail -B1 "$DUMPS" | tail -1 | tr -d ' ')"
  [ "$free" -ge $((size + MARGIN)) ] || stop "not enough disk space for a dump: $free bytes free, database $size bytes"
  name="$DUMPS/$(date -u +%Y%m%dT%H%M%SZ)-${rev:0:12}.dump"
  install -m 600 /dev/null "$partial"   # a folder with default ACLs ignores the umask
  compose "$candidate" exec -T postgres pg_dump -U postgres -Fc vocuc < /dev/null > "$partial" 2>> "$LOG" || stop "the dump failed, nothing was changed"
  compose "$candidate" exec -T postgres pg_restore --list < "$partial" > /dev/null 2>> "$LOG" || stop "the dump cannot be read back, nothing was changed"
  mv "$partial" "$name"; log "dump: $name"
}

migrate_if_needed() {
  local out
  if out="$(compose "$candidate" run --rm --no-deps -T migrate check < /dev/null 2>&1)"; then return; fi
  grep -q "pending migrations" <<< "$out" || stop "vocuc check failed, nothing was changed: $(tail -1 <<< "$out")"
  backup
  log "migrating"
  if ! compose "$candidate" run --rm --no-deps -T migrate < /dev/null >> "$LOG" 2>&1; then
    echo "$api $web" >> "$BAD"
    stop "the migration of $rev failed; the old release was not touched"
  fi
  # shellcheck disable=SC2012  # names are ours: time and revision
  ls -1 "$DUMPS" | sort -r | tail -n "+$((KEEP_DUMPS + 1))" | while read -r old; do rm -f "$DUMPS/$old"; done
}

warm() {
  local base page path
  base="http://127.0.0.1:$(sed -n 's/^WEB_PORT=//p' "$ROOT/.env" | tail -1 | grep . || echo 3000)"
  page="$(curl -fsS --max-time 20 "$base/")" || { log "warming failed"; return; }
  # sed reads everything, so grep never stops on a closed pipe
  for path in $(grep -oE '"/truyen/[a-z0-9-]+"' <<< "$page" | tr -d '"' | awk '!seen[$0]++' | sed -n 1,20p); do
    curl -fsS --max-time 20 -o /dev/null "$base$path" || { log "warming $path failed"; return; }
  done
}

activate() {  # start the release in $candidate, or bring the old one back
  log "starting $rev (api ${api##*@}, web ${web##*@})"
  if start "$candidate"; then
    printf 'VOCUC_API_IMAGE=%s\nVOCUC_WEB_IMAGE=%s\n# configuration %s\n' "$api" "$web" "$(config_sum)" > "$candidate"
    mv "$candidate" "$STATE"
    [ "$(tail -1 "$HISTORY" | cut -d' ' -f3-)" = "$api $web" ] || echo "$(date -u +%FT%TZ) $rev $api $web" >> "$HISTORY"
    log "healthy on $rev"; warm; return
  fi
  log "$rev is NOT healthy"
  if [ "$api $web" = "$old_api $old_web" ] || [ -z "$old_api" ]; then stop "no other release to go back to, manual action needed"; fi
  echo "$api $web" >> "$BAD"
  if start "$STATE"; then stop "rolled back to the release before"; fi
  stop "ROLLBACK FAILED, manual action needed"
}

old_api="$(state VOCUC_API_IMAGE)"; old_web="$(state VOCUC_WEB_IMAGE)"

if [ "${1:-}" = --rollback ]; then
  target="$(tac "$HISTORY" | while read -r _ r a w; do
    if [ "$a $w" != "$old_api $old_web" ] && ! grep -qxF "$a $w" "$BAD"; then echo "$r $a $w"; break; fi; done)"
  [ -n "$target" ] || die "there is no earlier release"
  read -r rev api web <<< "$target"
  echo "$old_api $old_web" >> "$BAD"
  printf 'VOCUC_API_IMAGE=%s\nVOCUC_WEB_IMAGE=%s\n' "$api" "$web" > "$candidate"
  activate; exit 0
fi

for ref in "$IMAGE_api" "$IMAGE_web"; do
  # journal only, so a long outage does not grow the log
  docker pull -q "$ref" > /dev/null 2>&1 || { echo "pull of $ref failed (network, or the package is not public)"; exit 0; }
done
api="$(digest "$IMAGE_api")"; web="$(digest "$IMAGE_web")"; rev="$(revision "$IMAGE_api")"
[ -n "$api" ] && [ -n "$web" ] || die "an image has no digest"
[ -n "$rev" ] && [ "$rev" = "$(revision "$IMAGE_web")" ] || { echo "the two images are not from the same commit yet"; exit 0; }
if grep -qxF "$api $web" "$BAD"; then
  [ -n "$old_api" ] || { echo "$rev failed before; waiting for a new release"; exit 0; }
  api="$old_api"; web="$old_web"; rev="$(tail -1 "$HISTORY" | cut -d' ' -f2)"
fi
if [ "$api $web" = "$old_api $old_web" ] && grep -qx "# configuration $(config_sum)" "$STATE" && all_running; then exit 0; fi

printf 'VOCUC_API_IMAGE=%s\nVOCUC_WEB_IMAGE=%s\n' "$api" "$web" > "$candidate"
compose "$candidate" up -d --wait --wait-timeout "$WAIT_TIMEOUT" postgres >> "$LOG" 2>&1 || stop "postgres is not healthy"
migrate_if_needed
activate

# Keep disk use bounded: remove unused images of this project older than 10 days.
docker image prune -af \
  --filter "label=org.opencontainers.image.source=https://github.com/tengat232-hue/tieu-thuyet-vo-cuc" \
  --filter "until=240h" > /dev/null 2>&1 || true
