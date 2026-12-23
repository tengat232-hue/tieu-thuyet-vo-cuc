# IC-4 — Checkpoint: 1,000 beacons → 60 s flush → exact deduplicated counts

- Status: PASS
- Agent: claude-coder-ic-4 / Claude Opus 5.6
- Date: 2026-12-23
- Branch / commit: `module/ic-4-ic4-beacons` @ `721705d` (tests; the only later commit adds this report and the done line) — CI: checks of PR #274

## Summary
- The checkpoint passes: read counts are exact after a flush, after sending everything again, and across a SIGTERM restart. No finished module had to change.
- The only product of this module is the acceptance test `e2e/ic4/reads.test.ts`, installed unchanged.
- All 15 runs with the unchanged product on the test machine passed 4/4. Four deliberate faults in the product each made the test fail.

## Interface (the only section future agents read — keep it exact)
```
e2e/ic4/reads.test.ts   run by `just e2e-ic` (and `just e2e` when VOCUC_TEST_DATABASE_URL is set)
```
Nothing else: no function, endpoint, variable or command is new.

## Acceptance criteria → tests
| # | Criterion (short) | Test name(s) | Result |
|---|---|---|---|
| 1 | Database counts equal the expected unique reads | `ic4 > exact_unique_counts`, per chapter in `ic4 > story_chapter_sums_agree` | pass |
| 2 | Sending the same beacons again adds 0 | `ic4 > resend_adds_zero` | pass |
| 3 | A graceful restart loses no accepted read | `ic4 > graceful_restart_no_loss` | pass |
| 4 | Story sums equal chapter sums | `ic4 > story_chapter_sums_agree` | pass |

## Expected and actual numbers
Sum of `stats.chapter_stats_daily.reads`, from five runs with the unchanged product. For these runs the numbers were recorded from outside the test: a wrapper around `psql` and one around `fetch`, both only inside the test job.

| Step | Expected | Run 1 | Run 2 | Run 3 | Run 4 | Run 5 |
|---|---|---|---|---|---|---|
| 1,000 beacons, one flush | 600 | 600 | 600 | 600 | 600 | 600 |
| the same 1,000 again | 600 (+0) | 600 | 600 | 600 | 600 | 600 |
| third batch, SIGTERM in the middle: answered 204 / no answer | | 540 / 460 | 525 / 475 | 520 / 480 | 543 / 457 | 544 / 456 |
| distinct reads among the answered ones | | 402 | 394 | 393 | 403 | 404 |
| newly stored after the stop | at least the line above, at most 600 | 402 | 394 | 393 | 403 | 404 |
| whole third batch again after the restart | 1,200 | 1,200 | 1,200 | 1,200 | 1,200 | 1,200 |

The test itself also asserts exit code 0 after SIGTERM, 1,200 split correctly over the 20 chapters, and 0 rows where story and chapter sums differ.

## The test can fail
"Red first" was not possible in the usual way: M0-31 and IC-1 are already on `main`. Before the install, `packs.py run IC-4` in the clone, which has no toolchain, reported all four tests as MISSING; that proves nothing about the product. So the product was broken on purpose, one line at a time, inside a job on the test machine. None of these changes was committed.

| Fault | Result | What the test said |
|---|---|---|
| Rows refused by `stats.read_dedupe` are counted too | 3 failed, 1 passed | `resend_adds_zero`: expected 1200 to be 600 |
| No flush at the stop | 2 failed, 2 passed | `graceful_restart_no_loss`: expected 0 to be greater than or equal to 403 |
| Reader key uses the whole address, not the /24 network | 4 failed | `exact_unique_counts`: expected 999 to be 600 |
| Story count is 1 per flush instead of the sum | 1 failed, 3 passed | `story_chapter_sums_agree`: expected '5' to be '0' |

Summary of the first fault:
```
 ✓ ic4/reads.test.ts > ic4 > exact_unique_counts 5128ms
 × ic4/reads.test.ts > ic4 > resend_adds_zero 3463ms
   → expected 1200 to be 600 // Object.is equality
 × ic4/reads.test.ts > ic4 > graceful_restart_no_loss 5725ms
   → expected 2206 to be 1800 // Object.is equality
 × ic4/reads.test.ts > ic4 > story_chapter_sums_agree 38ms
   → expected { …(20) } to deeply equal { …(20) }
      Tests  3 failed | 1 passed (4)
```
`exact_unique_counts` alone does not notice this fault: the repeats of one batch are already removed in memory. `resend_adds_zero` does.

## Repeated runs
Whole file, unchanged product, on the test machine (slow disk, other jobs running, load 3 to 5):

| Runs | Result | Duration of each |
|---|---|---|
| 6 in a row | 4/4 each | 26.0, 16.0, 15.7, 15.8, 15.7, 15.5 s |
| 5 in a row, numbers recorded (table above) | 4/4 each | 17.1, 30.4, 18.1, 16.2, 15.7 s |
| 4 single ones: `packs.py run`, a recorded run, after the faults were undone, inside `just e2e` | 4/4 each | not shown by `packs.py`; 18.1 s; 17.1 s; 24.3 s (tests only) |

No time limit was reached. The slowest single test took 6.7 s; the limits are 60 and 90 s.

## Definition of Done (AGENTS.md §5) — paste real output
| # | Check | Command (one line) | Result |
|---|---|---|---|
| 1 | Tests failed first | see "The test can fail" | not possible in the usual way; four faults detected |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | `VOCUC_BIN=<path> python3 scripts/acceptance/packs.py run IC-4` | `4/4 acceptance tests passed`, on the test machine and in CI |
| 4 | Full regression | CI jobs `backend`, `frontend`, `acceptance`, `e2e` | 381 Rust tests, 163 Vitest tests and 33 Playwright tests passed; every pack of a finished module passed |
| 5 | Static checks | CI: `just check-be`, `just check-fe` | clean. `just check-drift` not run: no contract file changed |
| 6 | Run for real | `just e2e` | below |
| 7 | Mutation | CI mutation jobs | nothing to mutate: no Rust and no `frontend/src` file changed |
| 8 | Commands via `just` recipes | `just e2e` | below |
| 9 | Scope | `git diff --stat origin/main` | below |
| 10 | CI green | PR #274 | 12 of 12 checks green @ `721705d`; required again on the final commit before the PR is marked ready |

No container image was built: none is touched.

**`just e2e`** on the test machine, `VOCUC_TEST_DATABASE_URL` set, `VOCUC_BIN` not set:
```
  33 passed (21.4s)
 ✓ ic1/api.test.ts (6 tests) 18273ms
 ✓ ic4/reads.test.ts (4 tests) 24301ms
     ✓ exact_unique_counts  6656ms
     ✓ resend_adds_zero  3584ms
     ✓ graceful_restart_no_loss  5758ms
 Test Files  2 passed (2)
      Tests  10 passed (10)
just e2e: exit 0
```
An earlier `just e2e` ended with exit 1 before it reached these suites: I had installed Chromium only, so the 9 WebKit tests could not start. Afterwards no `vocuc_ic*` database was left.

**Scope**
```
 e2e/ic4/reads.test.ts | 281 ++++++++++++++++++++++++++++++++++++++++++++++++++
 1 file changed, 281 insertions(+)
```
plus this report and `work/done/IC-4.md`.

## Out-of-scope findings
- **The pack leaves `seed-manifest.json` in the repository root.** It runs `vocuc seed` there, and the file is not in `.gitignore`, so it could be committed by accident.

## Remaining risks
- A run that crosses midnight in Vietnam (17:00 UTC) should fail: reads are deduplicated per day, so beacons sent again after midnight count again. This follows from the code; no run was made at that time.
- The flush interval in the test is 2 s, as the spec says. The 60 s of the title is only the default setting and is not waited for here.
