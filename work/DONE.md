# Done modules (archive)

Agents do **not** read this file in full. Use it only to check that a dependency ID is done and to find its report, then read only that report's **Interface** section.

A line is added by the PR that completes a module; merging that PR is what marks it done. Format, one line per module, newest last:

`<ID> | <title> | PR #<n> | reports/<ID>.md | provides: <one-line summary of the interface>`

---

M0-01 | Repository layout; v1 code moved to `legacy/` | PR #16 | reports/M0-01.md | provides: backend/ frontend/ deploy/ homes, legacy/v1-backend (history kept), tag v1-backend-final, scripts/check-layout.sh, .gitignore/.editorconfig
M0-25 | Local dev stack + just command contract | PR #21 | reports/M0-25.md | provides: just setup|up|down|db-reset|test|check|e2e|seed-test-data; PostgreSQL 18 at 127.0.0.1:55432 (VOCUC_DATABASE_URL in .env.dev.example); Mailpit 127.0.0.1:58025/51025; CI script-tests runs scripts/tests/test-*.sh
M0-02 | Rust workspace, toolchain, backend CI, kernel core types | PR #22 | reports/M0-02.md | provides: kernel ids (UUIDv7 x8, serde/sqlx), Timestamp UTC-Z, Clock/SystemClock/FixedClock, AppError; CI check-backend (PG18, VOCUC_TEST_DATABASE_URL) + mutation-backend
M0-27 | Kernel: Actor, Capability, Ctx, pagination | PR #23 | reports/M0-27.md | provides: Capability x30 (DOMAIN §4) + CapabilitySet, Actor require 401/403, Ctx/RequestId, Cursor/PageRequest/Page
M0-28 | Kernel: validation/slugs, CacheTag, Event trait | PR #24 | reports/M0-28.md | provides: normalize_vi, slugify, char_len_between, CacheTag+RankingKind, Event/is_valid_event_kind
M0-03 | platform config from env + telemetry | PR #37 | reports/M0-03.md | provides: platform Config/ConfigError/Mode/Secret, init_telemetry/json_subscriber, deploy/env.example
M0-04 | platform DB pool, migrations, schemas, test databases | PR #39 | reports/M0-04.md | provides: platform Db/with_tx/migrate/MigrateReport, testing::TestDb, migration 0001 schemas
