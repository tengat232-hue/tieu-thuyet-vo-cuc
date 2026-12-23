#!/usr/bin/env bash
# M0-19: builds both images for the machine it runs on and checks them in real containers.
# It starts its own PostgreSQL on its own network, and at the end removes what it created and nothing else.
set -euo pipefail
cd "$(dirname "$0")/../.."
run="vocuc-images-$$-$RANDOM"   # the prefix of every name and the label of every container
tmp="$(mktemp -d)"
name=build

fail() { echo "FAIL $name: $*" >&2; exit 1; }
cleanup() {
  status=$?
  trap - EXIT
  set +e
  if [ "$status" -ne 0 ]; then
    echo "test-images failed in: $name" >&2
    for c in $(docker ps -aq --filter "label=$run"); do
      docker inspect --format '-- log of {{.Name}} ({{.State.Status}}, exit code {{.State.ExitCode}})' "$c"
      docker logs --tail 100 "$c"
    done >&2 2>&1
  fi
  for c in $(docker ps -aq --filter "label=$run"); do docker rm -fv "$c"; done >/dev/null 2>&1
  docker network rm "$run" >/dev/null 2>&1
  docker image rm "$run-api" "$run-web" >/dev/null 2>&1
  rm -rf "$tmp"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

start() {  # <container> <docker run arguments>
  local c="$1"; shift
  docker run -d --name "$run-$c" --label "$run" --network "$run" "$@" >/dev/null
}
start_api() { start api -p 127.0.0.1::8080 "${api_env[@]}" "$@" "$run-api" serve; }
start_web() { start web -p 127.0.0.1::3000 -e "VOCUC_INTERNAL_API_URL=http://$run-api:8080/api/v1" "$@" "$run-web"; }
stop() { docker stop -t 15 "$run-$1" >/dev/null; }
wait_200() {  # <container> <port in the container> <path>: status 200, asked from the host
  local address code=none
  address="$(docker port "$run-$1" "$2/tcp")"
  for _ in $(seq 60); do
    code="$(curl -sS -o /dev/null --max-time 5 -w '%{http_code}' "http://$address$3" 2>/dev/null)" || code="none ($code)"
    [ "$code" != 200 ] || return 0
    sleep 1
  done
  fail "$1: GET $3 did not answer 200 in 60 tries; last status: $code"
}

size_limits() {  # decimal megabytes
  local api web
  api="$(docker history --human=false --format '{{.Size}}' "$run-api" | awk '{s+=$1} END {print s}')"
  web="$(docker history --human=false --format '{{.Size}}' "$run-web" | awk '{s+=$1} END {print s}')"
  echo "api: $api bytes (limit 80000000), web: $web bytes (limit 350000000)"
  [ "$api" -lt 80000000 ] || fail "the api image has $api bytes; it must be below 80000000"
  [ "$web" -lt 350000000 ] || fail "the web image has $web bytes; it must be below 350000000"
}

non_root() {
  local user uid
  user="$(docker image inspect --format '{{.Config.User}}' "$run-api")"   # no shell and no `id` in this image
  case "${user%%:*}" in ''|0|root) fail "the api image runs as root (User is '$user')" ;; esac
  uid="$(docker run --rm --label "$run" --entrypoint id "$run-web" -u)"
  case "$uid" in ''|0|*[!0-9]*) fail "the web image runs as uid '$uid'" ;; esac
}

api_health_200() {
  docker run --rm --label "$run" --network "$run" "${api_env[@]}" "$run-api" migrate
  start_api
  wait_200 api 8080 /health
}

web_home_200() {
  start_web
  wait_200 web 3000 /
  # A health check runs inside the container and asks 127.0.0.1. Next's server listens on $HOSTNAME only, and
  # Docker sets that to the container's own name, so the image has to set HOSTNAME=0.0.0.0.
  docker exec "$run-web" node -e '
    fetch("http://127.0.0.1:3000/", { redirect: "manual", signal: AbortSignal.timeout(10000) }).then(
      (r) => { console.log("inside the container: status", r.status); process.exit(r.status === 200 ? 0 : 1); },
      (e) => { console.error(String(e.cause ?? e)); process.exit(1); })' ||
    fail "web: no 200 on 127.0.0.1:3000 inside the container (is HOSTNAME=0.0.0.0 set in the image?)"
  stop web; stop api
}

read_only_root_ok() {
  local c
  docker rm -v "$run-web" "$run-api" >/dev/null
  start_api --read-only --tmpfs /tmp
  wait_200 api 8080 /health
  start_web --read-only --tmpfs /tmp --tmpfs /app/.next/cache:mode=1777
  wait_200 web 3000 /
  for c in web api; do
    stop "$c"   # first, so that the log is complete
    docker logs "$run-$c" > "$tmp/log" 2>&1
    # The API is written in Rust, which prints the message and not the name of the error.
    if grep -E 'EACCES|EROFS|Permission denied|Read-only file system' "$tmp/log" >&2; then
      fail "$c: tried to write where it may not"
    fi
  done
}

no_env_files_inside() {
  local image
  for image in api web; do
    docker create --name "$run-files-$image" --label "$run" "$run-$image" >/dev/null
    docker export -o "$tmp/files.tar" "$run-files-$image"
    tar -tf "$tmp/files.tar" > "$tmp/files"
    [ -s "$tmp/files" ] || fail "$image: the file list is empty"
    if grep -E '(^|/)\.env[^/]*/?$' "$tmp/files" >&2; then fail "$image: .env files inside the image"; fi
  done
}

docker build -t "$run-api" backend
docker build -t "$run-web" frontend
docker run --rm --read-only --label "$run" --entrypoint sh "$run-web" -c 'cd /app/node_modules/.pnpm/sharp@*/node_modules/sharp && node -e "require(\".\")({create:{width:8,height:8,channels:3,background:\"red\"}}).webp().toBuffer().then(b=>console.log(\"ok   sharp on\",process.arch,b.length,\"bytes\"))"; touch /app/server.js 2>&1; ls -ld /app/server.js /app/.next/cache'

name=database
docker network create "$run" >/dev/null
start db -e POSTGRES_USER=vocuc -e POSTGRES_PASSWORD=throwaway -e POSTGRES_DB=vocuc postgres:18
api_env=(-e "VOCUC_DATABASE_URL=postgres://vocuc:throwaway@$run-db:5432/vocuc" -e VOCUC_PUBLIC_ORIGIN=http://localhost:3000)
# Over TCP: while the image prepares the database, a first server answers on the socket only.
for i in $(seq 60); do
  if docker exec "$run-db" pg_isready -q -h 127.0.0.1 -U vocuc -d vocuc; then break; fi
  [ "$i" -lt 60 ] || fail "PostgreSQL is not ready after 60 tries"
  sleep 1
done

for name in size_limits non_root api_health_200 web_home_200 read_only_root_ok no_env_files_inside; do
  "$name"
  echo "ok   $name"
done
