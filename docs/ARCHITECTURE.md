# Tiểu Thuyết Vô Cực v2 — System Architecture

Status: DRAFT for owner approval. No code until approved. v2 is designed from scratch; v1 code is reference only (ADR-022).
Language rule: project artifacts in English; website UI and content in Vietnamese.

This is the overview. Details live in:

| Document | Contents |
|---|---|
| [REQUIREMENTS.md](REQUIREMENTS.md) | owner requirements — **what** the product must do (input to everything below) |
| [DESIGN-DIRECTION.md](DESIGN-DIRECTION.md) + `prototypes/` | approved visual direction and screen set (Infinity Orbit) |
| [DECISIONS.md](DECISIONS.md) | every architecture decision with alternatives and reasons (ADR-001…043) |
| [DOMAIN.md](DOMAIN.md) | business modules, lifecycles, capabilities, business rules |
| [DATA-MODEL.md](DATA-MODEL.md) | PostgreSQL schema, ownership, indexes, roles, size estimate |
| [API.md](API.md) | endpoint catalogue with access, rate limits, cache policy |
| [INTEGRATION.md](INTEGRATION.md) | **how modules connect**: channels, dependency graph, kernel, facades, events, transactions, frontend–backend contract, integration tests |
| [BACKEND.md](BACKEND.md) | Rust workspace, module template, request pipeline, jobs, config |
| [FRONTEND-ARCHITECTURE.md](FRONTEND-ARCHITECTURE.md) | Next.js structure, rendering, data access, state, auth |
| [FRONTEND-PLAN.md](FRONTEND-PLAN.md) + [frontend/](frontend/) | components, screens, reader, copy (palette/type superseded by DESIGN-DIRECTION, ADR-028) |
| [SECURITY.md](SECURITY.md) | threats, controls, privacy |
| [DEPLOYMENT.md](DEPLOYMENT.md) | the real VPS, nginx, budgets, CI/CD, backups, test site |
| [ROADMAP.md](ROADMAP.md) | build order: walking skeleton (M0), MVP scope (Release 1), later releases |
| [WORKFLOW.md](WORKFLOW.md) | phases, gates, micro-module loop, tests, Git rules |
| [../AGENTS.md](../AGENTS.md) + [../work/](../work/BOARD.md) | **agent entry point**, work board, done list, module specs, report/verify templates (ADR-034) |

## 1. Goals and constraints

| Item | Decision |
|---|---|
| Product | Vietnamese novel reading and publishing platform; free first, monetize later |
| Roles | Reader, Author, Staff (capability bundles), Admin; the owner is a protected admin (DOMAIN §2, ADR-030) |
| Load target | 1,000 concurrent users at peak, read-heavy: ≈ 18 page views/s, bursts of 50/s at our own server, 150/s only behind the CDN (ALGORITHMS §1) |
| Hosting | one shared Oracle VPS ARM: 3 cores / 16 GB (≈ 9.7 GB free; project budget ≈ 6 GB) / 136 GB disk |
| Performance | p95 chapter page < 800 ms under load; chapter first-party JS < 50 KB gzipped on top of the runtime |
| Qualities | **security, stability, evolvability** — each with mechanisms and automatic checks in §1.1 |

### 1.1 Quality goals — how the architecture guarantees them

The owner's three non-negotiable qualities. Each is delivered by structure (so it does not depend on developers remembering) and verified by an automatic check in CI or in production.

**Security**

| Mechanism | Where | Automatic check |
|---|---|---|
| Deny by default: every endpoint declares its access (public / session / capability / 2FA) in the route table; a route without a row in the access table fails the CI (PL-02) | `server` router, `kernel::Actor` | test enumerates all routes from OpenAPI and asserts each has an access rule; per-endpoint 403 tests |
| Capabilities + ownership checked in the backend application layer, never in the UI | each module's `app` layer | capability matrix test generated from DOMAIN §4 |
| Opaque server sessions (`__Host-` cookie, HttpOnly, SameSite=Lax), CSRF double-submit, 2FA for all staff/admin, re-auth for sensitive actions | `identity` | integration tests; session revocation test (ban → next request 401) |
| No stored HTML: chapters and comments are structured text rendered by React → no stored XSS path; CSP with nonces on protected pages (SECURITY §4), no third-party scripts or fonts except the captcha | `catalog`, frontend | CSP header test; lint bans `dangerouslySetInnerHTML` |
| Uploads: size/type sniffing, re-encode with metadata stripped, random names, served with `nosniff` | `media` | malicious-file test corpus |
| Least privilege in the database: separate DB roles for the server (API and worker share one until payments exist), migrations, reading and backups; audit log is insert-only for the app | DATA-MODEL §12 | migration test asserts grants |
| Every staff/admin write is audit-logged in the same transaction as the change | `governance::audit` called from `app` layer | test: each A-marked endpoint (API.md) produces exactly one audit row |
| Rate limits per IP-prefix **and** per account, generous for CGNAT | `platform::RateLimitStore` | load scenario with many users behind one IP |
| Secrets only from environment, never in the repo; dependency audit | config, CI | GitHub secret scanning refuses the push; `cargo audit`/`cargo deny`, `pnpm audit` block the merge |

**Stability**

| Mechanism | Where | Automatic check |
|---|---|---|
| Cached-first reading: chapters and story pages are served from CDN / nginx micro-cache / ISR, so a slow or restarting API does not take reading down (stale-if-error) | ARCHITECTURE §7 | M0 load scenario L6 (restart under load) |
| Hard resource limits per container; PostgreSQL connection pool caps; request timeouts and body-size limits everywhere | DEPLOYMENT §4, `platform::db` | Compose config test; timeout tests |
| Reader writes never touch hot rows: reads/presence buffered in memory and flushed in batches; counters updated by jobs | `stats` | L5 beacon load scenario |
| Background work in a durable Postgres job queue with retries, back-off, idempotent handlers and a dead-letter state | `platform::jobs` | each job handler has a "run twice" test |
| Graceful degradation: Redis-less fallbacks (ADR-027 rule 4), feature flags as kill switches for comments, uploads, registration | `governance` | flag-off tests per feature |
| Health/readiness endpoints, graceful shutdown, zero-downtime deploy with automatic rollback when health fails | `server`, DEPLOYMENT §6 | deploy script dry-run in CI |
| Backups nightly + WAL to off-site storage, restore drill before launch and quarterly | DEPLOYMENT §11 | restore drill report |
| Observability: structured logs with request IDs, metrics, alerts on error rate, p95, disk, memory | `platform::telemetry` | alert test in staging |

**Evolvability (inheritance and change)**

| Mechanism | Where | Automatic check |
|---|---|---|
| Vertical business modules with one public API each; no module reads another module's tables | `crates/modules/*` | `cargo deny`/architecture test on the crate graph; DB grants per schema |
| Modules talk by calling public facades or by emitting domain events through the transactional outbox (jobs inserted in the same transaction, ADR on jobs) — new features subscribe to events instead of editing existing modules (e.g. notifications, stats, future monetization) | `platform::jobs`, module facades | each event type has a typed payload in `kernel` and a documented schema; handlers idempotent |
| Every external system behind a port (§10); swapping storage, search, cache, mail or CDN is an adapter + config | `platform` | review rule; adapter contract test suite shared by all adapters |
| Contract-first API: OpenAPI generated from the code, TypeScript client generated from OpenAPI, versioned under `/api/v1`, additive changes only within a version | `server`, frontend | CI fails if the generated client differs from the committed one; breaking-change diff check |
| Expand → migrate → contract database migrations; every migration reversible or explicitly marked | `migrations/` | migration up/down test on a copy of seed data |
| Extension points reserved now: chapter block types (`image` for illustrations and comics, designed in [MEDIA.md](MEDIA.md)), feature flags (monetization), capability bundles (new staff roles), notification channels (email/push), ranking kinds | DOMAIN, DATA-MODEL | — |
| Decisions recorded (ADR), module specs + test reports per micro-module; any agent or developer can take over from the docs alone | `docs/`, `reports/` | WORKFLOW gates |

## 2. Architecture at a glance

```
  Readers · Authors · Staff
          │ HTTPS
          ▼
  Cloudflare (production only): cache for public pages + media, DDoS, bot filter
          │ cache misses + personal calls
  ┌───────▼──────────────── Oracle VPS (shared) ─────────────────────────────┐
  │ host nginx (shared with other sites): TLS, real IP, limits, micro-cache, │
  │            security headers, media cache                                 │
  │     │ /                      │ /api/v1                                    │
  │     ▼                        ▼                                            │
  │  next (Next.js) ──internal──▶ api (vocuc serve) ──┐                       │
  │   ISR page cache              in-process caches,  │                       │
  │        ▲                      rate limits, read   ▼                       │
  │        │ revalidate           counters        PostgreSQL                  │
  │        └──────────── worker (vocuc worker) ◀──▶ (data, jobs, search,      │
  │                       jobs, scheduler, media      rankings)               │
  │                       processing, emails                                  │
  └──────────────────────────────────────────────────────────────────────────┘
          │ encrypted backups (WAL + daily base)       │ email (SMTP)
          ▼                                            ▼
     Cloudflare R2                                transactional email provider
```

Four containers (`next`, `api`, `worker`, `postgres`) plus the host's nginx. **No Redis in v1** (ADR-005).

## 3. Key decisions (summary — full reasoning in DECISIONS.md)

1. **Modular monolith**: one Rust binary (`serve`, `worker`, `cli`) + one Next.js app (ADR-001).
2. **Vertical business modules** in the backend: identity, catalog, library, community, moderation, governance, stats, discovery, notify, media (ADR-002).
3. **PostgreSQL only**: data, job queue, search, rankings; in-process caches and rate limits (ADR-005, 009, 012, 013).
4. **Server-side sessions** with opaque HttpOnly cookies, CSRF tokens, 2FA for staff (ADR-006, 024).
5. **Same-origin API** under `/api/v1`, contract generated as OpenAPI, TypeScript types generated from it (ADR-007, 018).
6. **Structured chapter content** with stable paragraph IDs; no HTML stored anywhere (ADR-008).
7. **Cached-first reading**: Cloudflare → nginx micro-cache → Next.js ISR → API; reads counted by beacon (ADR-011).
8. **Capabilities, not role ladders**; four roles, staff bundles, owner is a protected admin created by CLI (ADR-019, 030).
9. **Approved Infinity Orbit design** with accessibility corrections; signature motion isolated and lazily loaded (ADR-028, 029).
10. **MVP = REQUIREMENTS §§3–5**, text novels only, live control room by polling (ADR-025, 031–033).

## 4. Components

| Component | Runs as | Responsibility | Budget (DEPLOYMENT §4) |
|---|---|---|---|
| nginx | host service (shared) | TLS, routing, real client IP, rate limits, micro-cache, headers, media cache | shared |
| `next` | container | server rendering, ISR cache, revalidation endpoint | 1.0 CPU, 1.5 GB |
| `api` | container (`vocuc serve`) | HTTP API, sessions, permissions, read aggregation, `/media/` files | 0.7 CPU, 512 MB |
| `worker` | container (`vocuc worker`) | jobs, schedules, image processing, emails, rankings | 0.3 CPU, 384 MB |
| `postgres` | container | system of record | 0.7 CPU, 3 GB |

## 5. Main flows

**Anonymous reader opens a chapter**
1. Cloudflare returns the cached page (most requests end here).
2. On a miss: nginx micro-cache (30 s) → Next.js ISR cache → only if the page was never built, Next.js calls `GET /stories/{slug}/chapters/{n}` on the API and caches the result until the chapter changes.
3. After paint: the browser fetches comment counts (shared, cached 30 s); at 70% it prefetches the next chapter; when the chapter counts as read it sends a beacon to `POST /reads` (memory only on the API).

**Logged-in reader opens a story page**: cached HTML as above + one `GET /me/story-state/{id}` call (shelf, follow, rating, progress, read markers).

**Author publishes a chapter**
1. `POST /studio/chapters/{id}/publish` → transaction: chapter state, number, `jobs` row `chapter.published`.
2. Worker: revalidate Next.js tags → purge Cloudflare URLs → warm the pages → enqueue follower notifications in batches over 1–2 minutes.
3. Readers arriving from notifications hit ready, cached pages.

**Reader comments on a paragraph**: `POST /comments` (verified, CSRF, `write` limit) → insert + counters job → the paragraph count updates within 30 s for everyone (shared cache TTL).

**Staff handles a report**: `POST /reports` attaches to an open case → staff member (`staff-moderation`) claims (soft lock) → decides with a reason → target state changes, audit entry, notification to the author, revalidation if visibility changed.

## 6. Capacity plan and peak rules

Read math: 1,000 concurrent readers ≈ 18 page views/s, and the server alone is designed for bursts of 50/s (ALGORITHMS §1). Bursts up to 150/s need the CDN: with Cloudflare at an indicative 90% hit ratio, the VPS then sees ≈ 15 page requests/s, mostly answered by the nginx micro-cache or ISR; the API sees mainly personal calls, beacons, comments and auth. The hit ratio is an estimate until measured in Phase 5. The project uses ≈ 5.4 GB RAM and 2.7 CPU of the shared host (DEPLOYMENT §4).

### 6.1 Peak-time rules (the real bottleneck is the single Next.js process)
1. **CDN first.** Public pages and media are cacheable at Cloudflare; anything personal comes from separate API calls.
2. **No automatic link prefetch on lists**; hover/touch prefetch; the reader prefetches only the next chapter at 70%.
3. **New-chapter spike handling**: revalidate → purge → warm → then notify followers in batches over 1–2 minutes.
4. **One personal request per page, none for guests**; shared data (comment counts, rating summary) is publicly cacheable.
5. **Write less**: progress sync at most every 60 s + on page hide; reads aggregated in memory and flushed every 60 s; counters updated by jobs.
6. **Origin must survive without the CDN**: load test also runs directly against an origin without a CDN at a reduced target (indicative 300 concurrent). It runs on the test site, a machine similar to the VPS, never on the VPS itself (DEPLOYMENT §13).

Load-test pass bar (Phase 5): 1,000 concurrent simulated readers, p95 chapter page < 800 ms, error rate < 0.1%, no container out-of-memory. Profile: new-chapter spike, logged-in progress syncing, mobile latency, hover prefetch, ~10% bot traffic, plus the origin-only run.

## 7. Caching layers

| Layer | What | TTL / invalidation |
|---|---|---|
| Browser | static assets (hashed file names), media | 1 year immutable |
| Cloudflare (production) | public HTML, media, assets, public API GETs | follows `Cache-Control`; purged per URL by the worker on publish/edit |
| nginx micro-cache | public HTML when Cloudflare misses | 30 s, serve-stale on errors, request collapsing |
| Next.js ISR | rendered pages | time-based for listings (60–300 s); on-demand tags for stories/chapters |
| API in-process | sessions, settings, flags, genres, comment counts, suggestions | 30 s – 5 min (BACKEND §7) |
| PostgreSQL | shared buffers 1 GB | — |

## 8. Search, rankings and recommendations

Exact algorithms, formulas and their cost on this machine: [ALGORITHMS.md](ALGORITHMS.md) (ADR-044).

**Search** (ADR-013): `tsvector` on title (A), pen name (B), tags (C), synopsis (D) with `simple` + `unaccent` ("vo cuc" finds "Vô Cực"); similarity word by word on the title when full-text finds few results ("kiem ton" ~ "Kiếm Tôn"); ranking = text relevance × log(popularity) × freshness, exact title match first; suggestions = prefix match, top 8, cached 60 s, < 50 ms target. Upgrade to Meilisearch behind the same port past ~50,000 stories or p95 > 200 ms.

**Hot ranking** (worker, every 10 min, ADR-012): exponentially decayed engagement with a 12-hour half-life, `hot = Σ_k ω_k · Σ_events w·2^(−age/12h)` over reads (1), follows (5), comments (3), ratings (4) and qualifying chapters (30), kept as log-domain sums updated at each flush (ALGORITHMS-MATH §3).
- A chapter counts only if it has ≥ 1,000 words, and at most once per 6 hours, which bounds its total influence to 3.41 × its weight (stops gaming with tiny chapters).
- Reads are deduplicated (one per reader per chapter per day, ADR-011); new stories get a prior event of weight 50 that fades with the same half-life; staff can pin or exclude; weights are admin settings with a preview.
- Weekly/monthly = reads + weighted engagement over the window; top-rated = Bayesian average whose prior strength is estimated nightly (ALGORITHMS-MATH §4).

**Recommendations** (nightly): "readers of this also read" from co-reading in `story_reads`, blended with same-genre hot stories; top 10 per story. Embedding-based recommendations later behind a port.

## 9. Scale-out path (no rewrite)

| Trigger | Step |
|---|---|
| CPU of `next` saturated at peak | raise Cloudflare hit ratio first; then a second Next.js copy with a shared ISR cache handler (requires Redis, ADR-027) |
| API CPU saturated | second `api` copy behind nginx; move rate limits and caches to Redis (same interfaces, ADR-027) |
| Database reads dominate | PostgreSQL read replica for public catalog queries |
| Catalog > 50,000 stories or search p95 > 200 ms | Meilisearch adapter + reindex job |
| Disk > 60% | media to Cloudflare R2 (configuration change) |
| Shared host contention | move the project (or the other workloads) to its own VM; the Compose project moves unchanged |
| Monetization | enable flag; tables and payment adapter added by migration (DOMAIN §6) |
| Mobile app | same `/api/v1` + OpenAPI; push notifications as a `notify` channel |

## 10. Replaceability (ports)

| Component | Port | Now | Later options | Switch cost |
|---|---|---|---|---|
| Object storage | `ObjectStore` | local disk | Cloudflare R2, any S3 | configuration + file sync |
| Search | `SearchIndex` | PostgreSQL FTS | Meilisearch, Typesense | new adapter + reindex |
| Cache / rate limits / counters / pub-sub | `Cache`, `RateLimitStore`, `CounterStore`, `PubSub` | in-process | Redis 8 or Valkey (planned, ADR-027) | new adapter, no module changes |
| Email | `Mailer` | SMTP | any provider API | configuration or small adapter |
| Captcha | `Captcha` | Turnstile | hCaptcha | small adapter |
| SMS one-time codes (deferred) | `SmsSender` | not built in Release 1 | Vietnamese SMS/OTP provider | new port + adapter when ADR-036 is activated |
| Alerts | `Alerter` | Telegram bot | email, other chat | small adapter (ADR-039) |
| AI moderation | `ModerationAi` | stub | any LLM API, local model | new adapter |
| CDN purge | `CdnPurger` | Cloudflare / no-op | other CDN | small adapter |
| Payments (future) | `PaymentProvider` | none | Vietnamese gateways, Stripe | new adapter when monetizing |
| Database | module repositories | PostgreSQL | — | not a goal: PostgreSQL features (FTS, `SKIP LOCKED`, JSONB, partitioning) are used deliberately; changing database means rewriting each module's `infra` layer |

Rule: no direct calls to systems outside the database except through `platform` adapters. A module that bypasses a port fails review.

## 11. Open decisions for the owner

| # | Decision | Recommendation |
|---|---|---|
| 1 | Approve this architecture set (gate a/c in WORKFLOW) | — |
| 2 | Production domain for Cloudflare | register a `.vn` or `.com` domain (DEPLOYMENT §3.1) |
| 3 | Email provider for verification and reset | any SMTP transactional provider with a free tier |
| 4 | Cloudflare R2 account for backups | needed before launch |
| 5 | FRONTEND-PLAN §8 design questions (hero particles, reader themes, placeholder covers) | — |
| 6 | Approve the MVP scope and the walking skeleton (ROADMAP.md, ADR-025/026) | — |
| 7 | ~~Who produces screen designs~~ | **decided 2026-12-19:** coded prototypes (DESIGN-DIRECTION) |
| 8 | ~~Comics after launch~~ | **decided 2026-12-19:** yes, v1 text only (ADR-033) |
| 9 | ~~Default pre-moderation policy~~ | **decided 2026-12-19:** `untrusted` (ADR-031) |
| 10 | ~~Display font~~ | **decided 2026-12-19:** Noto Serif Display replaces Instrument Serif (ADR-028) |
| 11 | Monetization timing (REQUIREMENTS §7) | after launch, behind the `monetization` flag |
| 12 | ~~Decree 147/2024 obligations~~ | **decided 2026-12-19:** deferred until the project becomes a company (ADR-036) |
| 13 | Branch protection on `main` once CI exists (ADR-038) | enable at M0-02 |
| 14 | ~~Alert channel~~ | **decided 2026-12-19:** Telegram bot (ADR-039) |
| 15 | Cloudflare Web Analytics on production (ADR-042) | optional |
| 16 | ~~v1 data migration~~ | **decided 2026-12-19:** no migration; v1 data is ignored |
