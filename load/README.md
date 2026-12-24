# Load tests L1–L6

k6 scenarios for [ROADMAP §2.2](../docs/ROADMAP.md), and the program that computes the verdicts
([ALGORITHMS-MATH §14](../docs/ALGORITHMS-MATH.md)).

**Never run them against the production site.** The scripts refuse its name, but they cannot know its IP address. They
run against the test site, from another machine, and only in a window that the owner has agreed to (M0-24).

| File | What it is |
|---|---|
| `lib/plan.js` | the k6 options of all scenarios, and the number of samples they give |
| `lib/traffic.js` | who reads what, and the settings |
| `k6.js` | requests and summary; the only shared file that needs k6 |
| `l1-origin-300.js` … `l6-restart.js` | the scenarios |
| `verdict.mjs` | pass or fail from the raw samples |
| `smoke.mjs` | `just load-smoke` |
| `seed-manifest.json` | the stories of the site under test, written by `vocuc seed` |

## Settings

All four are needed. A script stops at once when one is missing, and names it.

| Variable | Value |
|---|---|
| `BASE_URL` | scheme, host and port of the test site, no path |
| `BASIC_AUTH` | `user:password` of the test site |
| `LOAD_TEST_KEY` | the key in nginx's `load-test-key.conf` (M0-21); without it nginx refuses most of the load |
| `CACHE_STATE` | `cold` or `warm`: what you did to the caches before the run. It is only written into the summary |

`l4-spike.js` also needs `PUBLISH_AT`, a time with its zone, at most 25 minutes away.

Keep the values in the environment. Never put them into a file or a command line.

## Run one scenario

```bash
k6 run --quiet --no-usage-report --out json=raw.jsonl load/l1-origin-300.js
```

- `raw.jsonl` holds the full address of every request. Do not publish it.
- Every request has the tag `endpoint`: `story`, `chapter`, `reads`, `bot` (crawlers) or `setup` (questions to the API
  before the start). Only the first three are judged.
- At the start the scripts ask the API for every story of the manifest. They stop when the site does not know one of them.
- At the end k6 prints one JSON object. `failed` counts wrong answers; `notSent` counts requests that k6 could not
  start in time. If `notSent` is not 0, the load was lower than planned.
- k6 exits with 99 when a threshold was missed. The verdict comes from `verdict.mjs`, not from the threshold.

| | Before and during the run |
|---|---|
| L1 | three runs, all with the same `CACHE_STATE`. Warm: make one more run first and throw it away |
| L2 | last, because it is meant to overload the site |
| L3 | first, with empty page caches (web and nginx). It walks through the chapters in a fixed order, so a second run needs empty caches again. `answersFromACache` in the summary must be 0 |
| L4 | start k6 a few minutes before `PUBLISH_AT`. At that time publish one chapter of the **first** story in the manifest: `vocuc publish --story <slug> …`. The spike starts when the API shows the chapter |
| L5 | `expectedReads` in the summary is the number of new reads the database must show after the next flush. It is also `uniqueReads(n)` in `lib/traffic.js`, with `n` = number of `reads` samples. It is exact only when `failed` is 0 |
| L6 | restart `web` at minute 3 and `api` at minute 6 |

Readers choose a chapter evenly from all chapters of their story. Real readers gather at the first and newest ones, so
the caches help less here than in real life.

## Verdict

```bash
node load/verdict.mjs --help
node load/verdict.mjs --bar 800 --cpu 0.42 --endpoint story --endpoint chapter run1.jsonl run2.jsonl run3.jsonl
node load/verdict.mjs --bar 5 --cpu 0.42 --route /api/v1/reads api.log
```

`--cpu` is the highest share of its CPU limit that any container used. A stage passes only when it has at least 2,000
samples, both intervals of the p95 end below the bar, and the CPU share is at most 0.7.

## `just load-smoke`

Runs every script with 5 users for 30 s against the stack on this machine (`just up-full`), and checks that no request
failed and that every sample has its endpoint. It needs k6 and Node 24, takes about 5 minutes and accepts only
addresses on `127.0.0.1` or `localhost`. It measures nothing.

- In `.env.full`, set `VOCUC_PUBLIC_ORIGIN=http://localhost:3000` before `just up-full`. `vocuc seed` refuses every
  address that is not a test address, also the `https://example.com` of `.env.full.example`.
- If you changed `WEB_PORT` or `API_PORT` there, set `SMOKE_WEB_URL` and `SMOKE_API_URL` to match.
- Without `load/seed-manifest.json` it stores 10 small stories in the database, which must be empty, and writes the file.
- With the file, the database must hold those stories. If it holds others, move the file away and start with an empty
  database.
- It publishes one chapter in each run.

| Variable | Default |
|---|---|
| `SMOKE_WEB_URL`, `SMOKE_API_URL` | `http://127.0.0.1:3000`, `http://127.0.0.1:8080` |
| `SMOKE_VOCUC` | the `vocuc` program inside the `api` container of `just up-full` |
| `K6` | `k6` |

## Tests

```bash
node --test load/test/*.test.mjs
cd load && VOCUC_REPO_ROOT="$(dirname "$PWD")" ../frontend/node_modules/.bin/stryker run   # after `just setup`
```
