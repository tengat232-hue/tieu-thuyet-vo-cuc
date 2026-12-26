# Roadmap: Walking Skeleton and MVP Scope

Status: DRAFT for owner approval. The architecture (ARCHITECTURE.md and linked documents) describes the **complete** system. This document decides the **order**: first a walking skeleton that proves the architecture on the real server (ADR-026), then a smaller first release (MVP, ADR-025), then the rest. The design does not change; only what is built first.

## 1. Why

- Capacity numbers in the architecture (cache hit ratio, Next.js throughput, memory budget) are **estimates**. Measuring them only in Phase 5, after most of the system exists, makes a wrong estimate expensive.
- The full design is ~10 modules and ~70 endpoints. Built as micro-modules, that is a long road before a reader sees a page. A smaller first release gets real feedback sooner.

## 2. Milestone M0 — Walking skeleton

**Goal:** the thinnest end-to-end slice through every layer, deployed on the test site and load-tested, so the architecture is validated with measurements in the first weeks.

**When:** right after the architecture is approved, **in parallel with Phase 1** (it does not need Figma; its screens are unstyled and behind basic auth, so it is an explicit, limited exception to "design before code").

### 2.1 What it contains

| Area | Included | Not included |
|---|---|---|
| Repository | monorepo layout (`backend/`, `frontend/`, `deploy/`), CI building `linux/arm64` images to GHCR, `deploy/env.example` | everything else from ADR-017 can come later |
| Backend | `kernel`, minimal `platform` (config, db pool, migration runner, job queue + worker loop), `server` binary with `serve`, `worker`, `migrate`, `seed --test-data` | auth, permissions, all other modules |
| Module `catalog` (minimal) | tables `stories`, `chapters`, `chapter_revisions` (block documents with paragraph IDs); `GET /stories/{slug}`, `GET /stories/{slug}/chapters/{number}`; internal "publish" CLI command that enqueues `chapter.published` | Studio, review states, genres, tags |
| Module `stats` (minimal) | `POST /reads` with in-memory aggregation and the 60 s batch flush into `read_dedupe` + `chapter_stats_daily` (validates ADR-011) | counters, rankings |
| Worker | `chapter.published` → Next.js revalidation → page warm-up (validates ADR-009 and rule 6.1-3) | notifications, CDN purge (no CDN on the test site) |
| Frontend | Next.js app with story page and chapter page (ISR, on-demand revalidation, block renderer, `reading` typography only), revalidation endpoint, read beacon | design system, other pages |
| Deploy | Compose file per DEPLOYMENT.md §5 (limits, health checks, log rotation, 127.0.0.1 ports), nginx server block for the test site with micro-cache and basic auth **[server change — owner approval]** | Cloudflare, backups automation (manual dump is enough for M0) |
| Test data | seed of **500 stories × 100 chapters** (≈ 3,000 words each, ≈ 50,000 chapters) so cache misses and database size are realistic | |

The skeleton is **kept**, not thrown away: it becomes the foundation that Phase 4 modules extend.

### 2.2 What it measures

Load generator: k6 running **outside** the test site (for example a GitHub Actions runner or another machine), never against the production VPS (DEPLOYMENT §13), so the test does not steal CPU from the system under test. Server metrics from Performance Co-Pilot and `docker stats`.

| # | Scenario | Measured | Pass bar |
|---|---|---|---|
| L1 | Origin-only reading: ramp to 300 concurrent readers, 80% popular chapters / 20% rarely read | p95 page time, error rate, CPU and RAM per container | three runs of 10 min; p95 < 800 ms, errors < 0.1%, no container over its memory limit or over 70% of its CPU limit |
| L2 | Same as L1, ramp to 1,000 | where it breaks and why | informational: shows how much the CDN must carry |
| L3 | Cold rendering: requests for chapters never rendered before | Next.js renders per second on its 1-core limit | informational: input for the CDN/ISR strategy |
| L4 | New-chapter spike: publish, then 2,500 requests for that chapter within 60 s | p95, number of renders (expect 1, thanks to warm-up + micro-cache lock) | p95 < 800 ms, exactly one render |
| L5 | Beacon load: three times the beacon rate of 1,000 readers, for 10 min | API CPU, flush duration, counts correct | p95 < 5 ms in the API's own log (`latency_ms`; from outside, the network alone takes longer), counts match expected |
| L6 | Restart under load: restart `next`, then `api` | errors seen by readers | stale pages served, no 5xx burst longer than 5 s |

### 2.3 Decisions after M0

Results go to `reports/M0-walking-skeleton.md`, with an action for any failed bar, for example:

| Finding | Possible action (decided by the owner, recorded as an ADR) |
|---|---|
| L1 fails on Next.js CPU | longer micro-cache TTL; raise `next` CPU limit; reduce per-page work; revisit ADR-004 only as a last resort |
| Memory over budget | adjust limits within the shared-host margin; cap the agent gateway (DEPLOYMENT §12) |
| L4 renders more than once | fix warm-up ordering or micro-cache lock before building more |
| L5 slow | larger flush batches or longer flush interval |

**Gate:** the owner reviews the M0 report before Phase 4 module work starts in earnest.

## 3. Release 1 — MVP scope

The MVP is the smallest release that is a real, safe reading and publishing site **and** delivers every feature in REQUIREMENTS.md §§3–5 plus the approved screens (DESIGN-DIRECTION). Updated 2026-12-19 from the owner's requirements (report 01); everything else stays designed and comes in Release 2+.

### 3.1 Backend modules and features

| Module | In MVP | Deferred (Release 2+) |
|---|---|---|
| `identity` | register, login, logout, email verification, password reset, CSRF, sessions, owner bootstrap CLI, four roles + staff capability bundles (ADR-030), **2FA for staff and admin**, account deletion | session management UI, 2FA for readers/authors, Turnstile only if abuse appears (flag ready) |
| `catalog` | public story/chapter reads, author profile, Studio story CRUD + submit, chapter CRUD + autosave + **publish now**, revisions with paragraph IDs, two-level genres, free tags, **story thread milestones** | scheduled publishing (REQUIREMENTS: "a plus"), volumes, draft reordering UI |
| `media` | cover upload + processing | avatars (initials fallback is designed) |
| `library` | living shelf (5 recent) + full library with server-side search/sort, progress sync, read markers, **bookmarks**, guest progress + merge on login | — |
| `community` | story, chapter and **paragraph comments** (replies, hide, delete, **author replies with badge**), ratings (score only), story **and author** follows | comment likes, written reviews, spoiler toggle |
| `stats` | read beacons, dedupe, daily stats, counters, **per-chapter reads + re-reads (reader heat)**, readers-online presence | retention drop-off chart |
| `discovery` | diacritic-insensitive search + suggestions, rankings: hot, weekly, **monthly, all-time with movement**, new | top-rated ranking, recommendations ("related stories" uses same-genre fallback in MVP), admin weight tuning |
| `notify` | in-app "new chapter" notifications for story and author followers | reply/like notifications, email digests, preferences UI |
| `moderation` | reports, moderation queue with in-place approve/reject, pre-review policy (ADR-031), decisions with reasons, suspend/ban, **copyright takedown** | soft-lock UI polish, author history panel |
| `governance` | audit log (mandatory), feature flags, **announcement banner**, `moderation.prereview` setting, **control-room KPIs, 24 h chart, activity feed** (ADR-032) | other settings screens (defaults from config) |

### 3.2 Screens

| Area | In MVP | Deferred |
|---|---|---|
| Reader | home (Infinity Orbit), genre constellation, tag browse, story detail (story thread), chapter reader (infinity thread, Giấy/Vàng/Đêm, font size, paragraph comments, bookmark), search, rankings, auth pages, living bookshelf, notifications, profile (basic), copyright request form, legal pages | latest-updates page (covered by home), author public page polish |
| Studio | living writing desk: story list, story form, chapter manager, chapter editor (word goal, autosave, publish), stats (reads today + trend, new followers, comments, reader heat), comments inbox with replies, milestones | full stats page with retention |
| Staff | control room limited to their capabilities, moderation queue | — |
| Admin | control room (KPIs, 24 h chart, activity feed, queue), users (search, sanction, roles and staff bundles), audit log, feature flags, announcement | roles editor UI (seeded bundles suffice), other settings, ranking config |

### 3.3 Exit criteria for Release 1

1. All MVP flows pass end-to-end tests: sign up → verify → read → comment on a paragraph; author publishes → staff approves first story → story visible → followers notified; staff hides a comment → audit entry exists; copyright takedown hides content and notifies the author.
2. Load test: origin-only (test site) passes L1; with Cloudflare on the production domain, 1,000 concurrent readers pass the ARCHITECTURE §6 bar.
3. Backups to R2 working and one restore drill completed.
4. Security checklist (SECURITY.md) reviewed for every MVP endpoint.
5. Privacy policy and terms published (SECURITY.md §8), consistent with the law in force (SECURITY.md §8).
6. Every approved screen passes the owner's anti-imitation review and the motion checks (ADR-029); Vietnamese text renders in the chosen fonts with no fallback glyphs. Personal data export is handled on request by an admin until the self-service export ships in Release 2.
7. ~~Legal gate (ADR-036)~~ — deferred by the owner (2026-12-19): Decree 147/2024 obligations (phone authentication, licensing) will be handled when the project becomes a company.
8. Runbook written, alerts reach the owner, RTO/RPO proven by the restore drill (ADR-039).

## 4. After Release 1

- **When the owner forms a company:** Decree 147/2024 compliance — phone verification before posting (ADR-036 design), licensing review with a lawyer.

| Release | Contents |
|---|---|
| Release 2 | everything deferred above, ordered by reader and author feedback |
| Release 3+ | monetization (DOMAIN §6), mobile app on the same API, Meilisearch / R2 / second instance when the scale-out triggers in ARCHITECTURE §9 fire |

### 4.1 Future Redis (ADR-027)

Redis is planned, not rejected. It is added when the first trigger fires: a second API or Next.js instance, measured problems with in-process caches, or real-time features. Until then the code follows the Redis-ready rules in ADR-027, so adding it is:

1. Choose Redis 8 or Valkey (new ADR).
2. Build the Redis adapters for `Cache`, `RateLimitStore`, `CounterStore`, `PubSub` and run the existing adapter test suite against them.
3. Add the container to Compose (256–512 MB, no published ports, persistence off) — owner approval, as it uses memory on the shared host.
4. Switch adapters by configuration on the test site, load-test, then production.
5. Optional follow-ups: shared Next.js page cache, live ranking sorted sets.

## 5. Open question: who produces the Figma designs?

WORKFLOW requires approved Figma designs before screens are coded. If no designer is available, Phase 1 blocks everything after M0. Options for the owner:

| Option | Trade-off |
|---|---|
| A. A designer produces Figma frames from `docs/frontend/` | best visual result; needs a person and time |
| B. **Coded prototypes**: agents build screens from the written specs (tokens, components, wireframes) as unconnected pages on the test site; the owner approves them in the browser on phone and laptop; approved prototypes replace Figma as the visual reference | fastest; approval happens on the real thing; changes the "Figma first" rule into "approved prototype first" (needs a WORKFLOW change) |
| C. Mix: Figma only for the home page (already done) and the reader; coded prototypes for the rest | keeps the most important screens hand-designed |

Recommendation: **C** if a designer is available for the reader, otherwise **B**.
