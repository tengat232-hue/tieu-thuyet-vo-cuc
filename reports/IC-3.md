# IC-3 — Checkpoint: publish → event → revalidate → warm → new chapter visible, one render

- Status: PASS, with one gap: the CI log does not show the measured timeline or the render counts (see "Run for real")
- Agent: claude-coder-ic-3 / Claude Opus 5.6
- Date: 2026-12-24
- Branch / commit: `module/ic-3-publish-visible` @ `0d64d56` (installed pack), tested by CI together with `main` @ `addccdc` — [CI run](https://github.com/tengat232-hue/tieu-thuyet-vo-cuc/actions/runs/51489476761). The later commit only adds this report and the done line; the result of its run is in PR #294.

## Summary
- The checkpoint passes, 9 of 9 tests, on the first run. A chapter published with `vocuc publish` appears on the story page through nginx within the 10 s limit, and is rendered once.
- No product code was added and no finished module had to change.
- The tests check the times and render counts against limits, but the exact values are not in the CI log.

## Interface (the only section future agents read — keep it exact)
```
frontend/e2e-stack/ic3.test.ts, ic3.config.ts   Vitest suite: the whole stack of M0-20 behind the nginx of M0-21
  (installed from acceptance/packs/IC-3/; uses stack.ts of IC-2)
  run: python3 scripts/acceptance/packs.py run IC-3     needs Docker, just, openssl, about 6 GB of memory
  ports: 80, 443, 3000, 8008, 8080. Never run it on the shared server
```

## Acceptance criteria → tests
| # | Criterion (short) | Test name(s) | Result |
|---|---|---|---|
| 1 | Visible on the story page within 10 s; its page returns 200 after an earlier 404 | `ic3 > visible_within_10s`, `ic3 > early_404_replaced` | pass |
| 2 | One render of the new chapter, also under 200 concurrent requests | `ic3 > single_render_after_warm`, `ic3 > single_render_under_200_concurrent` | pass |
| 3 | Next link of the previous chapter updated through nginx, after both publishes | `ic3 > prev_chapter_next_link_updated`, `ic3 > second_publish_updates_both_clients` | pass |
| 4 | Handler finished, no dead jobs | `ic3 > no_dead_jobs` | pass |
| 5 | A hidden chapter returns 404 through nginx | `ic3 > hidden_chapter_gone_through_nginx` | pass |
| 6 | One publish in a 100-chapter story: at most 3 renders | `ic3 > publish_keeps_other_chapters_cached` | pass |

## Definition of Done (AGENTS.md §5) — paste real output
Everything ran in GitHub CI. Nothing was run locally: the pack needs Docker and ports that are in use on the shared server.

| # | Check | Command (one line) | Result |
|---|---|---|---|
| 1 | Tests failed first | — | does not apply: a checkpoint adds no code, so there is no state without it. No failing run was made |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | `python3 scripts/acceptance/packs.py run IC-3` | `9/9 acceptance tests passed` |
| 4 | Full regression | CI jobs `acceptance`, `backend`, `frontend`, `e2e` | every pack of a finished module passed in full; 416 Rust, 260 Vitest and 39 Playwright tests passed |
| 5 | Static checks | CI jobs `backend`, `frontend` | clean. `just check-drift` not run by me: no contract file changed |
| 6 | Run for real | same command as 3 | below |
| 7 | Mutation | CI mutation jobs | both skipped themselves: no Rust and no `frontend/src` file changed |
| 8 | Commands via `just` recipes | `just up-full` | the pack starts the stack with it |
| 9 | Scope | `git diff --stat origin/main` | below |
| 10 | CI green | CI run above | 12 of 12 checks green @ `0d64d56`; required again on the final commit before the PR is marked ready |

### Run for real
All the output of the IC-3 suite in the CI log, without the install lines:
```
02:37:40 $ (cd frontend && pnpm exec vitest run --reporter=json --outputFile=<tmp>/vitest-results.json --config e2e-stack/ic3.config.ts)
02:41:21 JSON report written to <tmp>/vitest-results.json
test ic3 > visible_within_10s ... ok
test ic3 > early_404_replaced ... ok
test ic3 > single_render_after_warm ... ok
test ic3 > single_render_under_200_concurrent ... ok
test ic3 > prev_chapter_next_link_updated ... ok
test ic3 > second_publish_updates_both_clients ... ok
test ic3 > hidden_chapter_gone_through_nginx ... ok
test ic3 > publish_keeps_other_chapters_cached ... ok
test ic3 > no_dead_jobs ... ok
== IC-3: 9/9 acceptance tests passed
```

**Timeline: not available.** The spec asks for publish time → job done → page visible. The test prints `published, visible after … ms, job finished … ms later`, but this line is not in the CI log. Neither are the container logs the pack prints at the end. `packs.py` runs Vitest with only the JSON reporter, and nothing the tests write to the console reaches the log. The suite took 3 min 41 s in total, image builds included; that says nothing about the publish.

**What the passed assertions prove.** These are limits from the test code, not measured values:

| Quantity | Checked limit |
|---|---|
| First publish: story page lists the chapter, and the job is finished | both within 10 s, counted from the return of the publish command |
| Second publish; hidden chapter; publish in the old story: job finished | within 10 s each |
| Renders of the first new chapter, after the warm-up | exactly 1 |
| The same after 200 concurrent requests through nginx and 200 directly to the web server | still exactly 1 |
| Renders of the second new chapter | exactly 1 |
| Renders after a publish in the 100-chapter story, all 101 pages requested again | 2 or 3; the log does not show which |
| `catalog.revalidate_pages` jobs at the end | exactly 4, and no job of any kind dead or with an error |

**Scope**
```
 frontend/e2e-stack/ic3.config.ts |   8 ++
 frontend/e2e-stack/ic3.test.ts   | 231 +++++++++++++++++++++++++++++++++++++++
 2 files changed, 239 insertions(+)
```
plus this report and `work/done/IC-3.md`. The two files are byte for byte those of the pack.

## Out-of-scope findings
- **The console output of Vitest packs is lost in CI** (`scripts/acceptance/packs.py`, `run_vitest`: `--reporter=json` only). Besides the missing timeline, a failure of this pack would come without the container logs it tries to print. Adding a second reporter that prints to the console should fix it; I did not try it.

## Remaining risks
- How close a publish comes to the 10 s limit is unknown until the timeline is visible.
- The suite ran once on this commit. One run does not show whether the timing is stable.
