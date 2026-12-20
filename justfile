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
    if [ -f backend/Cargo.toml ]; then echo "migrations: run via backend (M0-04)"; else echo "skip: backend not present"; fi

test: test-be test-fe

test-be:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f backend/Cargo.toml ]; then (cd backend && cargo test --workspace); else echo "skip: backend not present"; fi

test-fe:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f frontend/package.json ]; then (cd frontend && pnpm vitest run); else echo "skip: frontend not present"; fi

check: check-be check-fe check-drift

check-be:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f backend/Cargo.toml ]; then (cd backend && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo deny check); else echo "skip: backend not present"; fi

check-fe:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f frontend/package.json ]; then (cd frontend && pnpm lint && pnpm typecheck && pnpm audit --prod --audit-level high && pnpm build && node scripts/check-budget.mjs); else echo "skip: frontend not present"; fi

check-drift:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -f scripts/check-drift.sh ]; then bash scripts/check-drift.sh; else echo "skip: drift check not present"; fi

e2e:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -d frontend/e2e ]; then (cd frontend && pnpm playwright test); else echo "skip: e2e not present"; fi

seed-test-data:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v vocuc >/dev/null; then vocuc seed --test-data; else echo "skip: vocuc binary not present"; fi
