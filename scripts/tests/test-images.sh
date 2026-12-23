#!/usr/bin/env bash
# M0-19 image tests: build both images for the native platform and
# verify size, non-root, health, read-only root, and no .env files.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
API_IMAGE="vocuc-api:test"
WEB_IMAGE="vocuc-web:test"
DB_URL="${VOCUC_DATABASE_URL:-postgres://vocuc:vocuc_dev_only@vocuc-test-postgres:5432/vocuc_dev}"
ORIGIN="${VOCUC_PUBLIC_ORIGIN:-http://localhost:3000}"

cleanup() {
    docker rm -f vocuc-api-test vocuc-web-test vocuc-test-postgres >/dev/null 2>&1 || true
    docker network rm vocuc-test-net >/dev/null 2>&1 || true
}
trap cleanup EXIT

wait_http() {
    local url="$1"
    for _ in $(seq 1 60); do
        if curl -fsS "$url" >/dev/null 2>&1; then
            return 0
        fi
        sleep 1
    done
    echo "FAIL: $url did not return 200" >&2
    docker logs vocuc-api-test >&2 2>&1 || true
    docker logs vocuc-web-test >&2 2>&1 || true
    return 1
}

docker network create vocuc-test-net >/dev/null 2>&1 || true
docker rm -f vocuc-test-postgres >/dev/null 2>&1 || true
docker run -d --name vocuc-test-postgres --network vocuc-test-net \
    -e POSTGRES_USER=vocuc -e POSTGRES_PASSWORD=vocuc_dev_only -e POSTGRES_DB=vocuc_dev \
    postgres:18 >/dev/null
for _ in $(seq 1 60); do
    docker exec vocuc-test-postgres pg_isready -U vocuc -d vocuc_dev >/dev/null 2>&1 && break
    sleep 1
done
docker build -t "$API_IMAGE" "$ROOT/backend"
docker build -t "$WEB_IMAGE" "$ROOT/frontend"

size_limits() {
    local api_size web_size
    api_size="$(docker image inspect --format '{{.Size}}' "$API_IMAGE")"
    web_size="$(docker image inspect --format '{{.Size}}' "$WEB_IMAGE")"
    echo "api size: $api_size bytes (limit 80000000)"
    echo "web size: $web_size bytes (limit 350000000)"
    [ "$api_size" -lt 80000000 ]
    [ "$web_size" -lt 350000000 ]
}

non_root() {
    local api_user web_uid
    api_user="$(docker image inspect --format '{{.Config.User}}' "$API_IMAGE")"
    [ -n "$api_user" ] && [ "$api_user" != "0" ] && [ "$api_user" != "root" ]
    web_uid="$(docker run --rm --entrypoint id "$WEB_IMAGE" -u)"
    [ "$web_uid" != "0" ]
}

api_health_200() {
    docker run --rm --network vocuc-test-net \
        -e VOCUC_DATABASE_URL="$DB_URL" -e VOCUC_PUBLIC_ORIGIN="$ORIGIN" \
        "$API_IMAGE" migrate
    docker run -d --name vocuc-api-test --network vocuc-test-net \
        -e VOCUC_DATABASE_URL="$DB_URL" \
        -e VOCUC_PUBLIC_ORIGIN="$ORIGIN" \
        -e VOCUC_BIND=0.0.0.0:3001 -p 127.0.0.1:13001:3001 \
        "$API_IMAGE" serve >/dev/null
    wait_http "http://127.0.0.1:13001/health"
    docker rm -f vocuc-api-test >/dev/null
}

web_home_200() {
    docker run -d --name vocuc-web-test -p 127.0.0.1:13000:3000 "$WEB_IMAGE" >/dev/null
    wait_http "http://127.0.0.1:13000/"
    docker rm -f vocuc-web-test >/dev/null
}

read_only_root_ok() {
    docker run -d --name vocuc-api-test --read-only --tmpfs /tmp \
        --network vocuc-test-net \
        -e VOCUC_DATABASE_URL="$DB_URL" \
        -e VOCUC_PUBLIC_ORIGIN="$ORIGIN" \
        -e VOCUC_BIND=0.0.0.0:3001 -p 127.0.0.1:13001:3001 \
        "$API_IMAGE" serve >/dev/null
    wait_http "http://127.0.0.1:13001/health"
    docker rm -f vocuc-api-test >/dev/null

    docker run -d --name vocuc-web-test --read-only --tmpfs /tmp \
        --tmpfs /app/.next/cache:mode=1777 \
        -p 127.0.0.1:13000:3000 "$WEB_IMAGE" >/dev/null
    wait_http "http://127.0.0.1:13000/"
    docker rm -f vocuc-web-test >/dev/null
}

no_env_files_inside() {
    local found
    found="$(docker run --rm --entrypoint find "$WEB_IMAGE" /app -name '.env*' -print)"
    [ -z "$found" ]
    local cid
    cid="$(docker create "$API_IMAGE")"
    if docker export "$cid" | tar -tf - | grep -E '(^|/)\.env' >/dev/null; then
        docker rm "$cid" >/dev/null
        echo "FAIL: .env file inside api image" >&2
        return 1
    fi
    docker rm "$cid" >/dev/null
}

size_limits
non_root
api_health_200
web_home_200
read_only_root_ok
no_env_files_inside
echo "test-images: all checks passed"
