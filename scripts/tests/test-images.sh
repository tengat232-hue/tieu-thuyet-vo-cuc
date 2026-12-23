#!/usr/bin/env bash
# Builds both images for this machine and checks them (M0-19).
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -f backend/Dockerfile ] || exit 0
API=vocuc-api:test WEB=vocuc-web:test DB=vocuc-images-db-$$ NET=vocuc-images-$$
docker build -q -t "$API" backend >/dev/null
docker build -q -t "$WEB" frontend >/dev/null
docker network create "$NET" >/dev/null
cleanup() { docker rm -f "$DB" "$DB-api" "$DB-web" >/dev/null 2>&1 || true; docker network rm "$NET" >/dev/null 2>&1 || true; }
trap cleanup EXIT
wait_200() { for _ in $(seq 60); do [ "$(curl -s -o /dev/null -w '%{http_code}' "$1")" = 200 ] && return 0; sleep 0.5; done; return 1; }

size_limits() {
  local a w
  a=$(docker image inspect --format '{{.Size}}' "$API"); w=$(docker image inspect --format '{{.Size}}' "$WEB")
  echo "sizes: api=$a web=$w"
  [ "$a" -lt 80000000 ] && [ "$w" -lt 350000000 ]
}
non_root() {
  local u
  for i in "$API" "$WEB"; do u=$(docker image inspect --format '{{.Config.User}}' "$i"); case "${u%%:*}" in ""|0|root) return 1 ;; esac; done
}
api_health_200() {
  docker run -d --name "$DB" --network "$NET" -e POSTGRES_PASSWORD=x postgres:18 >/dev/null
  for _ in $(seq 60); do docker exec "$DB" pg_isready -h 127.0.0.1 -U postgres >/dev/null 2>&1 && break; sleep 0.5; done
  docker run -d --name "$DB-api" --network "$NET" --read-only --tmpfs /tmp -p 127.0.0.1:8129:8080 \
    -e VOCUC_BIND=0.0.0.0:8080 -e VOCUC_DATABASE_URL="postgres://postgres:x@$DB:5432/postgres" -e VOCUC_PUBLIC_ORIGIN=https://t.example "$API" serve >/dev/null
  wait_200 http://127.0.0.1:8129/health
}
web_home_200() {
  docker run -d --name "$DB-web" --network "$NET" --read-only --tmpfs /tmp --tmpfs /app/.next/cache:mode=1777 -p 127.0.0.1:3129:3000 \
    -e VOCUC_INTERNAL_API_URL="http://$DB-api:8080" -e REVALIDATE_SECRET=x "$WEB" >/dev/null
  wait_200 http://127.0.0.1:3129/
}
read_only_root_ok() { ! docker logs "$DB-web" 2>&1 | grep -E 'EROFS|EACCES'; }
no_env_files_inside() {
  local c found
  for i in "$API" "$WEB"; do
    c=$(docker create "$i"); found=$(docker export "$c" | tar -t | grep -E '(^|/)\.env' || true); docker rm "$c" >/dev/null
    [ -z "$found" ] || { echo "$found"; return 1; }
  done
}
failed=0
for t in size_limits non_root api_health_200 web_home_200 read_only_root_ok no_env_files_inside; do
  if "$t"; then echo "ok $t"; else echo "FAILED $t"; failed=1; fi
done
exit "$failed"
