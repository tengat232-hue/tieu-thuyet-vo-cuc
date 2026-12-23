# IC-1 — Checkpoint: seeded data through the API matches the contract

- Status: PASS
- Agent: claude-coder-ic-1 / Claude Opus 5.6
- Date: 2026-12-23
- Branch / commit: `module/ic-1-ic1-api` @ `1ef4ce9` (code; the only later commit adds this report and the done line) — CI: checks of PR #253

## Summary
- The checkpoint passes: migrations, seed, catalog, HTTP, error envelope and `openapi.json` fit together on a real PostgreSQL. No finished module had to change.
- `just e2e-ic` runs every suite in `e2e/ic*/`. `just e2e` runs them after Playwright when `VOCUC_TEST_DATABASE_URL` is set, and otherwise prints that they were skipped.

## Interface (the only section future agents read — keep it exact)
```
just e2e-ic    every suite in e2e/ic*/, one file after another; needs psql on the PATH and frontend/node_modules
  VOCUC_TEST_DATABASE_URL  default: the database of `just up`
  VOCUC_BIN                absolute path of the vocuc program; default: built from backend/
just e2e       Playwright, then `just e2e-ic` if VOCUC_TEST_DATABASE_URL is set, else a "skip:" line

e2e/vitest.config.ts   root e2e/, environment node, include ic*/**/*.test.ts, testTimeout 30 s
```
- A new checkpoint adds `e2e/ic<n>/*.test.ts` and changes nothing else. Other folders of `e2e/` are not collected and need a config of their own.

## Acceptance criteria → tests
| # | Criterion (short) | Test name(s) | Result |
|---|---|---|---|
| 1 | 20 stories × 5 chapters: 120 schema-valid responses | `ic1 > all_stories_schema_valid`, `ic1 > all_chapters_schema_valid` | pass |
| 2 | `prev`/`next` complete, no gap, no cycle | `ic1 > prev_next_chain` | pass |
| 3 | 404 and 422 envelopes with matching request ID | `ic1 > not_found_envelope`, `ic1 > bad_number_envelope`, `ic1 > request_id_matches_header` | pass |
| 4 | Same result every time, under 60 s | repeated runs below | pass, 5.2 to 5.5 s |

## Definition of Done (AGENTS.md §5) — paste real output
Local runs were made on the test machine (Intel, 4 cores), in a container with the pinned toolchains and PostgreSQL 18. Its image has no `psql`, so the client was installed in the container for each run.

| # | Check | Command (one line) | Result |
|---|---|---|---|
| 1 | Tests failed first | `python3 scripts/acceptance/packs.py run IC-1` | `0/6 acceptance tests passed` before the config existed |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | `VOCUC_BIN=<path> python3 scripts/acceptance/packs.py run IC-1` | test machine: `6/6 acceptance tests passed`; CI: `6/6 acceptance tests passed` in about 6 s |
| 4 | Full regression | CI jobs `backend`, `frontend`, `acceptance`, `e2e` | 273 Rust tests, 62 Vitest tests and 21 Playwright tests passed; the 20 packs of finished modules passed in full |
| 5 | Static checks | CI: `just check-be`, `just check-fe` | clean. `just check-drift` not run: no contract file changed |
| 6 | Run for real | `just e2e-ic` | below |
| 7 | Mutation | CI mutation jobs | nothing to mutate: no Rust and no `frontend/src` file changed |
| 8 | Commands via `just` recipes | `just e2e`, `just e2e-ic` | below |
| 9 | Scope | `git diff --stat origin/main` | below |
| 10 | CI green | PR #253 | required on the final commit before the PR is marked ready |

No container image was built: none is touched.

**`just e2e-ic`**, `VOCUC_BIN` not set, server already compiled:
```
 ✓ ic1/api.test.ts (6 tests) 5252ms
     ✓ all_chapters_schema_valid  1441ms
     ✓ prev_next_chain  2597ms

 Test Files  1 passed (1)
      Tests  6 passed (6)
   Duration  5.46s (transform 56ms, setup 0ms, import 77ms, tests 5.25s, environment 0ms)
real	0m6.438s
```
- Two more runs, one of them with `VOCUC_BIN` set: 6 passed, 5.24 s and 5.32 s. The first compilation of the server comes on top (87 s on this machine) and is not part of these times.
- Afterwards no `vocuc_ic1_*` database, no temporary folder and no `vocuc` process was left.
- A `VOCUC_BIN` that does not exist, and a missing `psql`, both end with exit code 1.
- With a throwing `e2e/nginx/x.test.ts` in place, `vitest list` shows only `ic1/api.test.ts`.

**`just e2e`** on the test machine, with Playwright replaced by a stub, to check the recipe:
```
VOCUC_TEST_DATABASE_URL not set:
  skip: the integration checkpoints (e2e/ic*/) did not run, VOCUC_TEST_DATABASE_URL is not set     exit 0
set:                       Tests  6 passed (6)                                                     exit 0
Playwright fails:          the recipe stops                                                        exit 1
```
The real thing in the Playwright-only CI job:
```
  21 passed (11.1s)
skip: the integration checkpoints (e2e/ic*/) did not run, VOCUC_TEST_DATABASE_URL is not set
```

**Scope**
```
 e2e/README.md        |  43 +++++
 e2e/ic1/api.test.ts  | 503 +++++++++++++++++++++++++++++++++++++++++++++++++++
 e2e/package.json     |   9 +
 e2e/vitest.config.ts |  14 ++
 justfile             |  22 +++
 reports/IC-1.md      |  84 +++++++++
 work/done/IC-1.md    |   1 +
 7 files changed, 676 insertions(+)
```

## Out-of-scope findings
- **The pack ignores `CARGO_TARGET_DIR`.** Run directly without `VOCUC_BIN`, it looks for the program in `backend/target/debug` only, and fails with `vocuc migrate failed: undefined` when Cargo writes elsewhere. It also starts Cargo from the repository root, where `backend/rust-toolchain.toml` does not count. CI and `just e2e-ic` set `VOCUC_BIN`, so neither is affected.
- When `psql` is missing, the pack says only `psql failed (null): undefined`. `just e2e-ic` checks for it first.

## Remaining risks
- No CI job runs `just e2e-ic` itself. CI runs the same test file with the same config through the `acceptance` job.
