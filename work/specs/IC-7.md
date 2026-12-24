# IC-7 — Checkpoint: numbers and rankings

- Layer: e2e
- Depends on: ST-02, ST-03, ST-04, ST-05, ST-06, DS-02, DS-03, DS-04, CO-02, CT-03, CT-04, CM-05, LB-03, LB-04, LB-05, UI-01, UI-03, UI-04, UI-05, UI-10, UI-13, UI-24, UI-29
- Status: draft (the owner approves it by merging the Release 1 spec set)
- Size check: one folder or file

## Goal
Reads, comments and follows arrive in statistics, rankings and control room.

## Context pack (the ONLY things the agent reads besides this spec)
- `docs/INTEGRATION.md` §9
- `docs/ROADMAP.md` §3.3

## Interfaces you can use
**ST-02** — Trusted reads: Counting rule and weights in the aggregator (part `trusted`); reads mark chapters through `library::api::mark_read`.

**ST-03** — Counts from comments, follows and ratings: Handlers for the four community events (part `votes`).

**ST-04** — Readers online and samples: `POST /presence`, body of `readers_online`, job that stores a sample every 5 minutes (part `presence`).

**ST-05** — Studio statistics and reader heat: Handler of the part `studio_stats`, body of `chapter_heat`.

**ST-06** — Unusual traffic: Checks each minute and each hour, body of `unusual` (part `anomaly`).

**DS-02** — Rankings with movement: Job `discovery.rankings_compute` and `GET /rankings/{kind}` (part `rankings`).

**DS-03** — Search endpoint: Handler of the part `search`.

**DS-04** — Suggestions while typing: Handler of the part `suggest`, table in memory.

**CO-02** — Control room: activity: Part `activity`: decisions, audit rows, new chapters, new accounts as one list.

**CT-03** — Genres and popular tags: Handlers of the part `genres`; the genre tree as seed data.

**CT-04** — Story list with filters and sorting: Handler of the part `list`.

**CM-05** — Ratings: `PUT` and `DELETE /stories/{id}/rating` (part `ratings`).

**LB-03** — Bookshelf: `GET /me/library`, `/recent`, `PUT` and `DELETE /me/library/{storyId}` (part `shelf`).

**LB-04** — One personal call per story page: The endpoint in the `server` crate, because it joins `library` and `community`: `{shelf, following, followingAuthor, myRating, progress, readBitmap}`.

**LB-05** — Bookmarks: Handlers of the part `bookmarks`.

**UI-01** — Home page: Route `/`.

**UI-03** — Genre stars and browsing: Routes `/the-loai`, `/the-loai/[genre]`, `/the/[tag]`.

**UI-04** — Search: Search field in the header, full screen on phones, page `/tim-kiem`.

**UI-05** — Rankings page: Route `/bang-xep-hang/[ky]`, with `RankingList` of FE-05.

**UI-10** — Reader: progress, thread, read signals: `ReadingProgress`, `ReadBeacon` with the strict rule, presence.

**UI-13** — Bookshelf: Route `/tu-sach`, guest shelf in the browser, merge after login, bookmarks.

**UI-24** — Studio: statistics: Route `/studio/thong-ke`, cards for `/studio`.

**UI-29** — Control room: Route `/quan-tri`: numbers, 24-hour chart, activity, unusual traffic.

## What to provide
One test with real server, worker, database and browser; a report.

## Maths and design
- A generated day of traffic with a known result, including one attacker with changing cookies.

## File scope (only these paths may change, plus tests and reports/IC-7.md)
- `frontend/e2e/ic-7.spec.ts`
- `frontend/e2e/ic-7/**`
- `reports/IC-7.md`

## Acceptance criteria (each must map to at least one test)
1. Displayed numbers equal the generated ones.
2. The attacker's story is not in the top 10, and it is listed as unusual.
3. The totals in Studio, ranking and control room fit together.

## Required tests
- The run described under "Maths and design".

## Spec-specific checks (Definition of Done item 7)
- The report contains the raw numbers and the commit that was tested.

## Out of scope
- New features. A failure becomes an issue for the module that causes it.

## Decisions already made (do not reopen)
- File ownership, parts and slots: docs/RELEASE-1.md §3. A missing signature is `BLOCKED: contract`, never a private workaround.
