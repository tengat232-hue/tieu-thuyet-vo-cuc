# Command contract (ADR-037, M0-25). Every agent and CI job uses these.
set dotenv-load := false

compose := "docker compose -f compose.dev.yml"

# Install pinned toolchains if their files exist, then fetch dependencies.
setup:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f rust-toolchain.toml ]; then rustup show >/dev/null; fi
    if [ -f .node-version ]; then command -v node >/dev/null; fi
    if [ -f frontend/package.json ]; then (cd frontend && pnpm install); else echo "skip: frontend not present"; fi
    if [ -f backend/Cargo.toml ]; then (cd backend && cargo fetch); else echo "skip: backend not present"; fi

up:
    {{compose}} up -d --wait

down:
    {{compose}} down

db-reset:
    #!/usr/bin/env bash
    set -euo pipefail
    {{compose}} exec -T postgres psql -U vocuc -d postgres \
      -c "DROP DATABASE IF EXISTS vocuc_dev WITH (FORCE)" \
      -c "CREATE DATABASE vocuc_dev OWNER vocuc"
    for f in backend/migrations/*.sql; do
      echo "apply $f"
      {{compose}} exec -T postgres psql -U vocuc -d vocuc_dev -v ON_ERROR_STOP=1 < "$f"
    done

test: test-be test-fe

test-be:
    #!/usr/bin/env bash
    set -euo pipefail
    export VOCUC_TEST_DATABASE_URL="${VOCUC_TEST_DATABASE_URL:-postgres://vocuc:vocuc_dev_only@127.0.0.1:55432/postgres}"
    if [ -f backend/Cargo.toml ]; then (cd backend && cargo test --workspace); else echo "skip: backend not present"; fi

test-fe:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f frontend/package.json ]; then (cd frontend && pnpm vitest run); else echo "skip: frontend not present"; fi

check: check-be check-fe check-drift

check-be:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f backend/Cargo.toml ]; then (cd backend && bad=0; cargo fmt --check || bad=1; cargo clippy --keep-going --workspace --all-targets || bad=1; cargo clippy --keep-going --workspace --all-targets -- -D warnings || bad=1; cargo deny check || bad=1; cargo test -p archtest || bad=1; exit "$bad"); else echo "skip: backend not present"; fi

check-fe:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f frontend/package.json ]; then (cd frontend && pnpm lint && pnpm typecheck && pnpm audit --prod --audit-level high && pnpm build && node scripts/check-budget.mjs); else echo "skip: frontend not present"; fi

check-drift:
    #!/usr/bin/env bash
    set -euo pipefail
    (cd backend && cargo run -q -p server -- openapi > /tmp/openapi.generated.json && diff -u openapi.json /tmp/openapi.generated.json)
    (cd frontend && pnpm check:contracts)

e2e:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -d frontend/e2e ]; then (cd frontend && pnpm playwright test); else echo "skip: e2e not present"; fi
    if [ -n "${VOCUC_TEST_DATABASE_URL:-}" ]; then
      "{{just_executable()}}" e2e-ic
    else
      echo "skip: the integration checkpoints (e2e/ic*/) did not run, VOCUC_TEST_DATABASE_URL is not set"
    fi

# Integration checkpoints on a real server and PostgreSQL (see e2e/README.md).
e2e-ic:
    #!/usr/bin/env bash
    set -euo pipefail
    export VOCUC_TEST_DATABASE_URL="${VOCUC_TEST_DATABASE_URL:-postgres://vocuc:vocuc_dev_only@127.0.0.1:55432/postgres}"
    command -v psql >/dev/null || { echo "e2e-ic needs psql (the PostgreSQL client) on the PATH" >&2; exit 1; }
    if [ -z "${VOCUC_BIN:-}" ]; then
      # Built from backend/: rust-toolchain.toml counts only below that folder.
      cd backend
      cargo build -p server
      VOCUC_BIN="$(realpath "${CARGO_TARGET_DIR:-target}/debug/vocuc")"
      cd ..
    fi
    export VOCUC_BIN
    cd frontend
    pnpm exec vitest run --config ../e2e/vitest.config.ts

seed-test-data:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v vocuc >/dev/null; then vocuc seed --test-data; else echo "skip: vocuc binary not present"; fi

run-api:
    cd backend && cargo run -p server -- serve

run-worker:
    cd backend && cargo run -p server -- worker

# Build both container images for linux/arm64 (M0-19).
images:
    docker build --platform linux/arm64 -t vocuc-api:local backend
    docker build --platform linux/arm64 -t vocuc-web:local frontend

compose_full := "docker compose -f deploy/compose.yml --env-file .env.full"

# Full production-shaped stack (M0-20): postgres, migrate, then all healthy.
up-full:
    {{compose_full}} up -d --wait postgres
    {{compose_full}} --profile tools run --rm migrate
    {{compose_full}} up -d --wait

down-full:
    {{compose_full}} down

ps:
    {{compose_full}} ps

# Every load scenario with 5 users for 30 s against the stack of `just up-full` on this machine (load/README.md).
load-smoke:
    node load/smoke.mjs
