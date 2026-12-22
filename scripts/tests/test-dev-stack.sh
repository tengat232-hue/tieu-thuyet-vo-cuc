#!/usr/bin/env bash
# M0-25 run-for-real test: dev stack up, healthy, localhost-only, log rotation.
set -euo pipefail
cd "$(dirname "$0")/../.."

pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; exit 1; }

# skip_rules: a missing part prints a skip line and exits 0. Only the missing
# parts are run here: the real backend/frontend suites need PostgreSQL and run
# in the CI jobs backend, acceptance and frontend (ADR-048).
if [ ! -f backend/Cargo.toml ]; then
  out="$(just test-be)"; echo "$out"
  grep -q "skip: backend not present" <<<"$out" || fail "skip_rules backend"
fi
if [ ! -f frontend/package.json ]; then
  out="$(just test-fe)"; echo "$out"
  grep -q "skip: frontend not present" <<<"$out" || fail "skip_rules frontend"
fi
pass "skip_rules"

# localhost_only + log_rotation from rendered compose config
config="$(docker compose -f compose.dev.yml config)"
grep -q "0.0.0.0" <<<"$config" && fail "localhost_only: 0.0.0.0 binding present"
pass "localhost_only"
grep -q "max-size: 10m" <<<"$config" || fail "log_rotation max-size"
grep -q "max-file: \"3\"" <<<"$config" || grep -q "max-file: '3'" <<<"$config" || grep -q "max-file: 3" <<<"$config" || fail "log_rotation max-file"
pass "log_rotation"

# up_healthy
just up
for svc in postgres mailpit; do
  cid="$(docker compose -f compose.dev.yml ps -q "$svc")"
  [ -n "$cid" ] || fail "up_healthy: $svc not running"
  health="$(docker inspect -f '{{.State.Health.Status}}' "$cid")"
  [ "$health" = "healthy" ] || fail "up_healthy: $svc health=$health"
done
pass "up_healthy"

# pg_version_18
url="${VOCUC_DATABASE_URL:-postgres://vocuc:vocuc_dev_only@127.0.0.1:55432/vocuc_dev}"
version="$(docker compose -f compose.dev.yml exec -T postgres psql -U vocuc -d vocuc_dev -tAc 'select version()')"
echo "$version"
grep -q "PostgreSQL 18" <<<"$version" || fail "pg_version_18"
pass "pg_version_18"

just down
echo "ALL PASS"
