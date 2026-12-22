#!/usr/bin/env bash
# Pull-based deploy agent for the test site (ADR-046).
# Runs as an ordinary user, on that user's rootless Docker engine, from a systemd user unit.
# It refuses to run as root or on a root engine. Nothing pushes into the server:
# it only pulls public images from GHCR and recreates a service when its digest changed.
# Rollback: if the new container is not healthy within the timeout, the previous digest is restored.
set -euo pipefail

die() { echo "vocuc-deploy: $*" >&2; exit 1; }
[ "$(id -u)" -ne 0 ] || die "do not run as root"
umask 077

docker() { "$HOME/vocuc/bin/vdocker" "$@"; }
case "$(docker info --format '{{.SecurityOptions}}' 2>/dev/null)" in
  *name=rootless*) ;;
  *) die "the rootless Docker engine is not available" ;;
esac

ROOT="$HOME/vocuc/test"
CONF="$ROOT/agent.conf"        # SERVICES="web", IMAGE_web=ghcr.io/...:main, WAIT_TIMEOUT=120
STATE="$ROOT/state.env"        # VOCUC_WEB_IMAGE=ghcr.io/...@sha256:...  (digest pins, written only here)
LOG="$ROOT/deploy.log"

log() { local m; m="$(date -u +%FT%TZ) $*"; echo "$m"; echo "$m" >> "$LOG"; }

exec 9>"${XDG_RUNTIME_DIR:?}/vocuc-test-deploy.lock"
flock -n 9 || exit 0             # a deploy is already running

# shellcheck source=/dev/null
source "$CONF"
: "${SERVICES:?}" "${WAIT_TIMEOUT:=120}"
touch "$STATE"
cd "$ROOT"

compose() { docker compose -f "$ROOT/compose.yml" --env-file "$CONF" --env-file "$STATE" "$@"; }

get_pin() { grep -E "^$1=" "$STATE" | tail -1 | cut -d= -f2- || true; }
set_pin() {  # set_pin VAR VALUE  (atomic rewrite)
  local tmp; tmp="$(mktemp "$ROOT/.state.XXXX")"
  grep -vE "^$1=" "$STATE" > "$tmp" || true
  echo "$1=$2" >> "$tmp"
  chmod 600 "$tmp"; mv "$tmp" "$STATE"
}

for svc in $SERVICES; do
  ref_var="IMAGE_${svc}"; ref="${!ref_var:?missing $ref_var in agent.conf}"
  pin_var="VOCUC_${svc^^}_IMAGE"
  repo="${ref%:*}"

  if ! docker pull -q "$ref" > /dev/null 2>&1; then
    # journal only (not deploy.log), so a long outage does not grow the file every minute
    echo "$svc: pull of $ref failed (network, or the GHCR package is not public)"; continue
  fi
  new="$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$ref" | grep -F "$repo@" | head -1)"
  [ -n "$new" ] || { log "$svc: no digest for $ref"; continue; }
  old="$(get_pin "$pin_var")"
  running="$(compose ps -q "$svc" 2>/dev/null || true)"
  if [ "$new" = "$old" ] && [ -n "$running" ]; then continue; fi
  if [ -n "$running" ] && grep -qxF "$new" "$ROOT/bad-digests" 2>/dev/null; then continue; fi

  rev="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$new" 2>/dev/null || echo '?')"
  log "$svc: deploying ${new##*@} (revision $rev), previous ${old##*@}"
  set_pin "$pin_var" "$new"
  if compose up -d --wait --wait-timeout "$WAIT_TIMEOUT" "$svc" >> "$LOG" 2>&1; then
    log "$svc: healthy on revision $rev"
  else
    log "$svc: NOT healthy within ${WAIT_TIMEOUT}s"
    if [ -n "$old" ] && [ "$old" != "$new" ]; then
      set_pin "$pin_var" "$old"
      if compose up -d --wait --wait-timeout "$WAIT_TIMEOUT" "$svc" >> "$LOG" 2>&1; then
        log "$svc: rolled back to ${old##*@}"
      else
        log "$svc: ROLLBACK FAILED, manual action needed"
      fi
    fi
    # Remember the bad digest so the agent does not retry it every minute.
    echo "$new" >> "$ROOT/bad-digests"
  fi
done

# Keep disk use bounded: remove unused images of this project older than 10 days.
docker image prune -af \
  --filter "label=org.opencontainers.image.source=https://github.com/tengat232-hue/tieu-thuyet-vo-cuc" \
  --filter "until=240h" > /dev/null 2>&1 || true
