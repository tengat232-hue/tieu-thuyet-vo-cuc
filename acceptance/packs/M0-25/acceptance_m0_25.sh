#!/usr/bin/env bash
# Retroactive acceptance test for M0-25 (dev stack config, env, gitignore, justfile).
# Live up/down/pg_version_18 runs in CI job `script-tests` via scripts/tests/test-dev-stack.sh
# (port 55432 is occupied by CI's postgres service container inside `acceptance`).
set -euo pipefail
cd "${VOCUC_REPO_ROOT:-$(dirname "$0")/../../..}"

# 1. Validate compose.dev.yml rendered JSON: images, localhost-only ports, mem limits,
#    healthchecks, named volume, and json-file log rotation.
config_json="$(docker compose -f compose.dev.yml config --format json)"
python3 - "$config_json" <<'PY'
import json, sys

cfg = json.loads(sys.argv[1])
services = cfg.get("services", {})
assert set(services) >= {"postgres", "mailpit"}, services.keys()

pg = services["postgres"]
assert pg["image"] == "postgres:18", pg["image"]
assert int(pg["mem_limit"]) == 512 * 1024 * 1024, pg["mem_limit"]
assert pg["logging"]["driver"] == "json-file", pg["logging"]
assert str(pg["logging"]["options"]["max-size"]) == "10m", pg["logging"]
assert str(pg["logging"]["options"]["max-file"]) == "3", pg["logging"]
assert "pg_isready" in " ".join(pg["healthcheck"]["test"]), pg["healthcheck"]
assert any(p.get("published") == "55432" and p.get("target") == 5432 and p.get("host_ip") == "127.0.0.1" for p in pg["ports"]), pg["ports"]
assert any(v.get("type") == "volume" and v.get("source") for v in pg.get("volumes", [])), pg.get("volumes")

mp = services["mailpit"]
assert int(mp["mem_limit"]) == 64 * 1024 * 1024, mp["mem_limit"]
assert mp["logging"]["driver"] == "json-file", mp["logging"]
assert str(mp["logging"]["options"]["max-size"]) == "10m", mp["logging"]
assert str(mp["logging"]["options"]["max-file"]) == "3", mp["logging"]
assert mp.get("healthcheck"), "mailpit missing healthcheck"
mp_ports = {(str(p.get("published")), int(p.get("target")), p.get("host_ip")) for p in mp["ports"]}
assert ("58025", 8025, "127.0.0.1") in mp_ports, mp_ports
assert ("51025", 1025, "127.0.0.1") in mp_ports, mp_ports

for name, svc in services.items():
    for p in svc.get("ports", []):
        assert p.get("host_ip") == "127.0.0.1", f"{name} port not localhost-only: {p}"
assert "0.0.0.0" not in sys.argv[1], "0.0.0.0 binding present in compose.dev.yml"
print("PASS: compose.dev.yml contract")
PY

# 2. .env.dev.example and .gitignore
grep -q '^POSTGRES_PASSWORD=' .env.dev.example
grep -q '^VOCUC_DATABASE_URL=postgres://.*127\.0\.0\.1:55432/' .env.dev.example
grep -qE '^\.env\.dev$' .gitignore
echo "PASS: env example and gitignore"

# 3. Required justfile recipes
for recipe in setup up down db-reset test test-be test-fe check check-be check-fe check-drift e2e seed-test-data; do
  grep -qE "^${recipe}:" justfile || { echo "FAIL: missing justfile recipe ${recipe}"; exit 1; }
done
echo "PASS: justfile recipes"

# 4. Run-for-real script exists and covers required assertions
test -f scripts/tests/test-dev-stack.sh
for label in up_healthy pg_version_18 localhost_only log_rotation skip_rules; do
  grep -q "$label" scripts/tests/test-dev-stack.sh || { echo "FAIL: test-dev-stack.sh missing $label"; exit 1; }
done
echo "PASS: M0-25 acceptance pack"
