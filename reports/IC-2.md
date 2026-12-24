# IC-2 — Checkpoint: Next.js renders from the real API and serves from ISR

- Status: PASS
- Agent: claude-coder-ic-2 / Claude Opus 5.6
- Date: 2026-12-24
- Branch / commit: `module/ic-2-pages-from-api` @ `9f77b5a` (installed pack), tested by CI together with `main` @ `ef7e6fb` (M0-20 merged) — [CI run](https://github.com/tengat232-hue/tieu-thuyet-vo-cuc/actions/runs/51469634685). Later commits only merge `main` @ `202b263` (M0-34) and add this report and the done line; the result of their run is in PR #291.

## Summary
- The checkpoint passes, 10 of 10 tests, on the first run: the images of `main`, started with `just up-full`, render story and chapter pages from the real API, serve them again without an API call, forward no cookie, and accept the read beacon.
- No product code was added and no finished module had to change.

## Interface (the only section future agents read — keep it exact)
```
frontend/e2e-stack/   Playwright suites against the whole stack of M0-20 (installed from acceptance/packs/IC-2/)
  run: python3 scripts/acceptance/packs.py run IC-2     needs Docker, just, about 6 GB of memory
  ports: API 8121, web 3121, front server 3122 (/api/v1/ to the API, the rest to the web server)
```

## Acceptance criteria → tests
Every test ran on both profiles, `laptop-1440` and `pixel7-chromium`.

| # | Criterion (short) | Test name(s) | Result |
|---|---|---|---|
| 1 | Rendered content equals API content | `ic2 > story_matches_api`, `ic2 > chapter_matches_api` | pass |
| 2 | Second requests: 0 API calls | `ic2 > second_request_isr` | pass |
| 3 | No cookie forwarded by server rendering | `ic2 > no_cookie_forwarded` | pass |
| 4 | Beacon accepted (204) from a browser | `ic2 > beacon_204` | pass |

## Definition of Done (AGENTS.md §5) — paste real output
Everything ran in GitHub CI. Nothing was run locally: the pack needs Docker.

| # | Check | Command (one line) | Result |
|---|---|---|---|
| 1 | Tests failed first | — | does not apply: a checkpoint adds no code, so there is no state without it. No failing run was made |
| 2 | Criteria mapped | table above | all mapped |
| 3 | Module tests | `python3 scripts/acceptance/packs.py run IC-2` | `10/10 acceptance tests passed` |
| 4 | Full regression | CI jobs `acceptance`, `backend`, `frontend`, `e2e` | every pack of a finished module passed in full; 386 Rust, 260 Vitest and 39 Playwright tests passed |
| 5 | Static checks | CI jobs `backend`, `frontend` | clean. `just check-drift` not run by me: no contract file changed |
| 6 | Run for real | same command as 3 | below |
| 7 | Mutation | CI mutation jobs | nothing to mutate: no Rust and no `frontend/src` file changed |
| 8 | Commands via `just` recipes | `just up-full` | the pack starts the stack with it |
| 9 | Scope | `git diff --stat origin/main` | below |
| 10 | CI green | CI run above | 12 of 12 checks green @ `9f77b5a`; required again on the final commit before the PR is marked ready |

**Summary of the run**
```
  10 passed (3.9m)
test ic2 > story_matches_api [laptop-1440] ... ok
test ic2 > chapter_matches_api [laptop-1440] ... ok
test ic2 > second_request_isr [laptop-1440] ... ok
test ic2 > no_cookie_forwarded [laptop-1440] ... ok
test ic2 > beacon_204 [laptop-1440] ... ok
test ic2 > story_matches_api [pixel7-chromium] ... ok
test ic2 > chapter_matches_api [pixel7-chromium] ... ok
test ic2 > second_request_isr [pixel7-chromium] ... ok
test ic2 > no_cookie_forwarded [pixel7-chromium] ... ok
test ic2 > beacon_204 [pixel7-chromium] ... ok
== IC-2: 10/10 acceptance tests passed
```

**API log.** The pack prints only the last 40 lines of each container, so this excerpt starts near the end of `second_request_isr` on the laptop profile; what came before is not in the CI log. These are all 40 lines, shortened to time, method, route, status and `has_cookie`. The log does not name tests: the headings are mine, from the order of the tests and their requests.
```
# laptop: second_request_isr, end of the second round, then the one request of the test itself
00:29:39.839 POST /api/v1/reads                             204 has_cookie=true
00:29:39.881 POST /api/v1/reads                             204 has_cookie=true
00:29:39.903 POST /api/v1/reads                             204 has_cookie=true
00:29:39.948 POST /api/v1/reads                             204 has_cookie=true
00:29:39.970 POST /api/v1/reads                             204 has_cookie=true
00:29:40.013 POST /api/v1/reads                             204 has_cookie=true
00:29:40.035 POST /api/v1/reads                             204 has_cookie=true
00:29:40.080 POST /api/v1/reads                             204 has_cookie=true
00:29:40.099 GET  /api/v1/stories/{slug}                    200 has_cookie=false
# laptop: no_cookie_forwarded, two pages rendered, then the control request with a cookie
00:29:41.317 GET  /api/v1/stories/{slug}                    200 has_cookie=false
00:29:41.414 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:42.035 GET  /api/v1/stories/{slug}                    200 has_cookie=true
00:29:42.456 POST /api/v1/reads                             204 has_cookie=true
# laptop: beacon_204
00:29:44.343 POST /api/v1/reads                             204 has_cookie=false
# health check
00:29:45.877 GET  /ready                                    200 has_cookie=false
# phone: story_matches_api, the 5 requests of the test itself
00:29:46.063 GET  /api/v1/stories/{slug}                    200 has_cookie=false
00:29:46.235 GET  /api/v1/stories/{slug}                    200 has_cookie=false
00:29:46.315 GET  /api/v1/stories/{slug}                    200 has_cookie=false
00:29:46.376 GET  /api/v1/stories/{slug}                    200 has_cookie=false
00:29:46.436 GET  /api/v1/stories/{slug}                    200 has_cookie=false
# phone: chapter_matches_api, the 15 requests of the test itself
00:29:46.545 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.695 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.752 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.796 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.857 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.905 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.948 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:46.991 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.037 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.083 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.128 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.176 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.220 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.271 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:47.317 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
# phone: second_request_isr, 30 page views, only the one request of the test itself
00:29:48.888 GET  /api/v1/stories/{slug}                    200 has_cookie=false
# phone: no_cookie_forwarded, two pages rendered, then the control request with a cookie
00:29:50.109 GET  /api/v1/stories/{slug}                    200 has_cookie=false
00:29:50.203 GET  /api/v1/stories/{slug}/chapters/{number}  200 has_cookie=false
00:29:50.830 GET  /api/v1/stories/{slug}                    200 has_cookie=true
# phone: beacon_204
00:29:52.151 POST /api/v1/reads                             204 has_cookie=false
```
- **Second request = 0 API calls.** The phone profile is complete in the excerpt: 30 page views (two rounds of 15) and one `GET`, sent by the test. For the laptop profile the count before the second round is outside the excerpt; there the proof is the passed assertion (`after - before` = 1).
- **`has_cookie` is false** for all four server-side fetches of `no_cookie_forwarded`, although the browser sent two cookies. The control requests show `true`, so the log does report cookies.
- **Each chapter was rendered once.** The log of the web server is complete (22 lines) and has 17 `render chapter` lines with 17 different IDs: 5 stories × 3 chapters, plus one chapter per profile in `no_cookie_forwarded`.

**Scope**
```
 frontend/e2e-stack/ic2.config.ts |  17 ++++++
 frontend/e2e-stack/ic2.setup.ts  |  39 +++++++++++++
 frontend/e2e-stack/ic2.spec.ts   | 118 +++++++++++++++++++++++++++++++++++++++
 frontend/e2e-stack/stack.ts      | 105 ++++++++++++++++++++++++++++++++++
 4 files changed, 279 insertions(+)
```
plus this report and `work/done/IC-2.md`. The four files are byte for byte those of the pack.

## Out-of-scope findings
- **On a laptop screen a short chapter counts as read without scrolling.** The laptop part of `second_request_isr` never scrolls, yet the log shows 8 beacons within 0.25 s. This matches the rule of M0-16 (scroll position + window height ≥ 80% of the page) for the 400-word test chapters. The phone profile sent none without scrolling. Whether such a view should count is a product question.
- For the same reason `beacon_204` proves the scroll only on the phone profile; on the laptop the beacon would probably be sent without it.

## Remaining risks
- The phone profile runs second, so its content tests read pages already stored by the laptop profile. Pages rendered for a phone first are covered only by `no_cookie_forwarded`, which does not compare content.
- The CI log keeps 40 lines per container. If the pack fails one day, the start of the API log will be missing.
