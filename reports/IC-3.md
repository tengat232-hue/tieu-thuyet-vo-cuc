# IC-3 — Checkpoint: publish → event → revalidate → warm → new chapter visible, one render

- Status: PASS
- Agent: claude-coder-ic-3 / Claude Opus 5.6
- Date: 2026-12-24
- Branch / commit: `module/ic-3-publish-visible` @ `3a8eee2` (installed pack, `main` @ `e870aff` merged) — [CI run](https://github.com/tengat232-hue/tieu-thuyet-vo-cuc/actions/runs/51519527234). The later commit only updates this report; the result of its run is in PR #294.

## Summary
- The checkpoint passes, 9 of 9 tests. A chapter published with `vocuc publish` was on the story page, seen through nginx, after 929 ms, and was rendered once.
- No product code was added and no finished module had to change.
- Two earlier CI runs of this branch (`ea0bffc`, `be4bcd2`) failed in the setup with 0 of 9. The cause was in the pack, not in a module: port 443 was partly in use on GitHub's machine and nginx could not start; #296 reproduced and fixed it.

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
| 1 | Tests failed first | — | does not apply: a checkpoint adds no code, so there is no state without it |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | `python3 scripts/acceptance/packs.py run IC-3` | `9/9 acceptance tests passed` |
| 4 | Full regression | CI jobs `acceptance`, `backend`, `frontend`, `e2e` | every pack of a finished module passed in full; 416 Rust, 260 Vitest and 39 Playwright tests passed |
| 5 | Static checks | CI jobs `backend`, `frontend` | clean. `just check-drift` not run by me: no contract file changed |
| 6 | Run for real | same command as 3 | below |
| 7 | Mutation | CI mutation jobs | both skipped themselves: no Rust and no `frontend/src` file changed |
| 8 | Commands via `just` recipes | `just up-full` | the pack starts the stack with it |
| 9 | Scope | `git diff --stat origin/main` | below |
| 10 | CI green | CI run above | all checks green @ `3a8eee2`; required again on the final commit before the PR is marked ready |

### Run for real
**Timeline** of the first publish, printed by `visible_within_10s`:
```
published, visible after 929 ms, job finished 89 ms later
```
The clock starts when the publish command returns, and the test looks every 100 ms. So the page was visible before the test saw the job finished, about 1.0 s after the publish; the limit is 10 s.

**Render counts**

| Situation | Renders | Source |
|---|---|---|
| First new chapter, after the warm-up | 1 | assertion |
| The same after 200 concurrent requests through nginx and 200 directly to the web server | still 1 | assertion |
| Second new chapter | 1 | assertion |
| 100-chapter story: one publish, then all 101 pages requested again | 2 | log below; the limit is 3 |

The end of the web server's log, which is the publish in the 100-chapter story:
```
{"msg":"render chapter","chapterId":"01a2a696-211d-7232-90d7-45a0e675bcfd"}      last of the 100 pages, before the publish
revalidate: 5 tags in 0ms
{"msg":"render chapter","chapterId":"01a2a696-466d-738a-86fc-d66162cc8791"}      a new ID: chapter 101
{"msg":"render chapter","chapterId":"01a2a696-211d-7232-90d7-45a0e675bcfd"}      chapter 100 again, for its next link
```
The notes on the right are mine. The worker's warm-up requests in the nginx log for this publish were `/`, chapter 101, chapter 100 and the story page.

**Hidden chapter**, nginx log: first the worker's refresh, then the two kinds of client (compressed and plain).
```
172.31.78.3 [05:46:34] "GET /truyen/din-cuac-choio/chuong-7 HTTP/1.1" 404 6817
127.0.0.1   [05:46:34] "GET /truyen/din-cuac-choio/chuong-7 HTTP/1.1" 404 1966
127.0.0.1   [05:46:34] "GET /truyen/din-cuac-choio/chuong-7 HTTP/1.1" 404 6817
```

**Summary of the run**
```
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

**Scope**
```
 frontend/e2e-stack/ic3.config.ts |   8 ++
 frontend/e2e-stack/ic3.test.ts   | 240 +++++++++++++++++++++++++++++++++++++++
```
plus this report and `work/done/IC-3.md`. The two files are byte for byte those of the pack.

## Out-of-scope findings
- None.

## Remaining risks
- The times come from an idle stack on a CI machine with two small stories. They say nothing about a loaded server; load is M0-24.
- The pack changes the two public `listen` lines of the site file to 127.0.0.1. The rest of the file is used as it is.
